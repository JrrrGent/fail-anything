use anyhow::{Context, Result, bail, ensure};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Component, Path, PathBuf};
use tempfile::{NamedTempFile, TempDir};
use walkdir::WalkDir;

pub const STORE: &str = ".fail-anything";
const SKIP: &[&str] = &[
    ".git",
    STORE,
    ".venv",
    "venv",
    "__pycache__",
    "target",
    ".env",
    ".ssh",
    ".aws",
];
const MAX_BYTES: u64 = 512 * 1024 * 1024;

pub fn relative(s: &str) -> Result<()> {
    ensure!(
        Path::new(s)
            .components()
            .all(|c| matches!(c, Component::Normal(_) | Component::CurDir))
            && !s.is_empty()
            && !s.contains(':'),
        "expected a relative path inside the copy: {s}"
    );
    Ok(())
}

pub fn linked(meta: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        meta.file_attributes() & 0x400 != 0
    }
    #[cfg(not(windows))]
    meta.is_symlink()
}

// Reject links at each component, including Windows directory junctions.
pub fn file_inside(base: &Path, name: &str) -> Result<PathBuf> {
    relative(name)?;
    ensure!(!linked(&base.symlink_metadata()?), "linked base directory");
    let mut path = base.to_owned();
    for c in Path::new(name).components() {
        path.push(c);
        ensure!(!linked(&path.symlink_metadata()?), "link in {name}");
    }
    ensure!(path.is_file(), "{name} is not a regular file");
    ensure!(
        path.canonicalize()?.starts_with(base.canonicalize()?),
        "path outside project"
    );
    Ok(path)
}

fn excluded(name: &std::ffi::OsStr) -> bool {
    let name = name.to_string_lossy().to_ascii_lowercase();
    SKIP.contains(&name.as_str()) || name.starts_with(".env.") || name.ends_with(".pyc")
}

// Exact file paths and their ancestors only. Never descend into an
// unrelated subtree or let an explicit selection override an exclusion.
fn selection(root: &Path, files: &[String]) -> Result<BTreeSet<PathBuf>> {
    let mut selected = BTreeSet::new();
    for file in files {
        relative(file)?;
        let mut path = root.to_owned();
        for component in Path::new(file).components() {
            if let Component::Normal(name) = component {
                ensure!(!excluded(name), "excluded --include path: {file}");
                path.push(name);
                selected.insert(path.clone());
            }
        }
        file_inside(root, file).with_context(|| format!("invalid --include file {file:?}"))?;
    }
    Ok(selected)
}

pub struct Snapshot {
    dir: TempDir,
    pub digest: String,
    pub skipped_links: usize,
}

impl Snapshot {
    pub fn file(&self, name: &str) -> Result<PathBuf> {
        file_inside(self.dir.path(), name)
    }

    pub fn dependencies(&self) -> Result<std::collections::BTreeMap<String, String>> {
        let mut hashes = std::collections::BTreeMap::new();
        for name in [
            "requirements.txt",
            "pyproject.toml",
            "poetry.lock",
            "uv.lock",
            "Pipfile.lock",
            "pdm.lock",
            "Cargo.lock",
            "package.json",
            "tsconfig.json",
            "npm-shrinkwrap.json",
            "package-lock.json",
            "pnpm-lock.yaml",
            "yarn.lock",
        ] {
            let path = self.dir.path().join(name);
            if path.is_file() {
                let mut hash = Sha256::new();
                io::copy(&mut File::open(path)?, &mut hash)?;
                hashes.insert(name.into(), format!("{:x}", hash.finalize()));
            }
        }
        Ok(hashes)
    }

    pub fn new(root: &Path, files: &[String]) -> Result<Self> {
        let selected = selection(root, files)?;
        let dir = tempfile::tempdir()?;
        ensure!(
            !dir.path().canonicalize()?.starts_with(root.canonicalize()?),
            "temp directory is inside project; choose a smaller project or change TMPDIR/TEMP"
        );
        let mut hash = Sha256::new();
        let mut total = 0;
        let skipped_links = std::cell::Cell::new(0);
        for (i, item) in WalkDir::new(root)
            .sort_by_file_name()
            .into_iter()
            .filter_entry(|e| {
                if e.depth() > 0
                    && (excluded(e.file_name())
                        || (!selected.is_empty() && !selected.contains(e.path())))
                {
                    return false;
                }
                if e.path()
                    .symlink_metadata()
                    .is_ok_and(|m| linked(&m) || !(m.is_dir() || m.is_file()))
                {
                    skipped_links.set(skipped_links.get() + 1);
                    return false;
                }
                true
            })
            .enumerate()
        {
            ensure!(
                i < 50000,
                "project exceeds 50,000 entries; select a smaller --cwd"
            );
            let e = item?;
            let src = e.path();
            let m = src.symlink_metadata()?;
            ensure!(
                !linked(&m) && (m.is_dir() || m.is_file()),
                "file changed during snapshot"
            );
            let name = src.strip_prefix(root)?;
            let dest = dir.path().join(name);
            hash.update(name.as_os_str().as_encoded_bytes());
            hash.update([0, m.is_file() as u8]);
            if m.is_dir() {
                fs::create_dir_all(dest)?;
            } else {
                total += m.len();
                ensure!(
                    total <= MAX_BYTES,
                    "project exceeds 512 MiB; select a smaller --cwd"
                );
                fs::copy(src, &dest).with_context(|| format!("copying {name:?}"))?;
                hash.update(fs::metadata(&dest)?.len().to_le_bytes());
                io::copy(&mut File::open(dest)?, &mut hash)?;
            }
        }
        for name in files {
            file_inside(dir.path(), name).with_context(|| {
                format!("--include file not copied: {name:?}. Check spelling and case")
            })?;
        }
        Ok(Self {
            dir,
            digest: format!("{:x}", hash.finalize()),
            skipped_links: skipped_links.get(),
        })
    }

    pub fn populate(&self, dest: &Path) -> Result<()> {
        for entry in WalkDir::new(self.dir.path()) {
            let e = entry?;
            let dst = dest.join(e.path().strip_prefix(self.dir.path())?);
            if e.file_type().is_dir() {
                fs::create_dir_all(dst)?;
            } else {
                fs::copy(e.path(), dst)?;
            }
        }
        Ok(())
    }
}

pub fn read_bounded(path: &Path, max: u64) -> Result<Vec<u8>> {
    let mut bytes = vec![];
    File::open(path)?.take(max + 1).read_to_end(&mut bytes)?;
    ensure!(bytes.len() as u64 <= max, "file exceeds {max} bytes");
    Ok(bytes)
}

pub struct Store {
    pub path: PathBuf,
    _lock: File,
}

impl Store {
    pub fn root(&self) -> &Path {
        self.path
            .parent()
            .expect("store is a child of the workspace")
    }

    // Kept out of reports and snapshot copies. The store lock serializes
    // creation. A replacement key can never validate a previous environment.
    pub fn environment_key(&self) -> Result<[u8; 32]> {
        let name = "environment.key";
        if self.path.join(name).try_exists()? {
            let bytes = read_bounded(&file_inside(&self.path, name)?, 32)?;
            return bytes
                .try_into()
                .map_err(|_| anyhow::anyhow!("invalid environment key length"));
        }
        let mut key = [0u8; 32];
        getrandom::fill(&mut key)
            .map_err(|e| anyhow::anyhow!("environment key generation failed: {e}"))?;
        let mut temp = NamedTempFile::new_in(&self.path)?;
        temp.write_all(&key)?;
        temp.as_file().sync_all()?;
        temp.persist_noclobber(self.path.join(name))?;
        Ok(key)
    }

    pub fn open(root: &Path) -> Result<Self> {
        let path = root.join(STORE);
        if !path.try_exists()? {
            fs::create_dir(&path)?;
        }
        ensure!(
            !linked(&path.symlink_metadata()?) && path.is_dir(),
            "unsafe report directory"
        );
        let lock = path.join("lock");
        if let Ok(meta) = lock.symlink_metadata() {
            ensure!(meta.is_file() && !linked(&meta), "invalid report lock");
        }
        let lock = File::options()
            .create(true)
            .read(true)
            .write(true)
            .truncate(false)
            .open(lock)?;
        lock.try_lock()
            .context("another Fail Anything command is active")?;
        let store = Self { path, _lock: lock };
        if !store.path.join(".gitignore").try_exists()? {
            store.write(".gitignore", b"*\n")?;
        }
        Ok(store)
    }

    pub fn read<T: serde::de::DeserializeOwned>(&self, name: &str) -> Result<T> {
        let path =
            file_inside(&self.path, name).context("no saved test; run fail-anything test first")?;
        Ok(serde_json::from_slice(&read_bounded(
            &path,
            64 * 1024 * 1024,
        )?)?)
    }

    pub fn write(&self, name: &str, data: &[u8]) -> Result<()> {
        let dst = self.path.join(name);
        if let Ok(m) = dst.symlink_metadata()
            && (linked(&m) || !m.is_file())
        {
            bail!("unsafe report path")
        }
        let mut tmp = NamedTempFile::new_in(&self.path)?;
        tmp.write_all(data)?;
        tmp.as_file().sync_all()?;
        tmp.persist(dst)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn exact_files_exclude_siblings_and_unrelated_subtrees() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::create_dir(root.join("src")).unwrap();
        fs::write(root.join("src/app.py"), "pass").unwrap();
        fs::write(root.join("src/service-account.json"), "fixture").unwrap();
        fs::write(root.join("other.txt"), "fixture").unwrap();
        let selected = Snapshot::new(root, &["./src/app.py".into()]).unwrap();
        assert_eq!(
            fs::read_to_string(selected.file("src/app.py").unwrap()).unwrap(),
            "pass"
        );
        assert!(selected.file("src/service-account.json").is_err());
        assert!(selected.file("other.txt").is_err());
        fs::write(root.join("other.txt"), "changed").unwrap();
        assert_eq!(
            selected.digest,
            Snapshot::new(root, &["src/app.py".into()]).unwrap().digest
        );
    }

    #[test]
    fn allowlist_rejects_bad_inputs_and_cannot_override_exclusions() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::create_dir(root.join("src")).unwrap();
        fs::write(root.join("src/.ENV.local"), "test").unwrap();
        let store = Store::open(root).unwrap();
        store.environment_key().unwrap();
        for path in [
            "",
            ".",
            "src",
            "../outside",
            "src/../../file",
            "C:/file",
            "/tmp/input",
            "src/missing",
            "src/.ENV.local",
            ".fail-anything/environment.key",
        ] {
            assert!(Snapshot::new(root, &[path.into()]).is_err(), "{path}");
        }
        let full = Snapshot::new(root, &[]).unwrap();
        assert!(full.file("src/.ENV.local").is_err());
        assert!(full.file(".fail-anything/environment.key").is_err());
    }

    #[test]
    fn keys_are_local_and_invalid_lengths_are_rejected() {
        let a = tempfile::tempdir().unwrap();
        let b = tempfile::tempdir().unwrap();
        let first = Store::open(a.path()).unwrap();
        let second = Store::open(b.path()).unwrap();
        let key = first.environment_key().unwrap();
        assert_eq!(key, first.environment_key().unwrap());
        assert_ne!(key, second.environment_key().unwrap());
        fs::write(first.path.join("environment.key"), [1_u8; 31]).unwrap();
        assert!(first.environment_key().is_err());
    }

    #[cfg(unix)]
    #[test]
    fn links_cannot_supply_a_key_or_allowlisted_input() {
        use std::os::unix::fs::symlink;
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let store = Store::open(root).unwrap();
        fs::write(root.join("data"), [0_u8; 32]).unwrap();
        symlink(root.join("data"), store.path.join("environment.key")).unwrap();
        symlink(root.join("data"), root.join("link")).unwrap();
        assert!(store.environment_key().is_err());
        assert!(Snapshot::new(root, &["link".into()]).is_err());
    }
}
