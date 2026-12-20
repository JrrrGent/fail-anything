use anyhow::{Context, Result, bail, ensure};
use sha2::{Digest, Sha256};
use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Component, Path, PathBuf};
use tempfile::{NamedTempFile, TempDir};
use walkdir::{DirEntry, WalkDir};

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

fn included(e: &DirEntry) -> bool {
    let name = e.file_name().to_string_lossy();
    e.depth() == 0
        || !(SKIP.iter().any(|s| name.eq_ignore_ascii_case(s))
            || name.to_ascii_lowercase().starts_with(".env.")
            || name.ends_with(".pyc"))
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

    pub fn new(root: &Path) -> Result<Self> {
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
                if !included(e) {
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
