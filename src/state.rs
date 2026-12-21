//! Post-execution checks on the disposable project, before any assertion script runs.
use crate::{
    plan::{Fault, Kind, Options},
    workspace::{linked, relative},
};
use anyhow::{Context, Result, ensure};
use rusqlite::{Connection, ErrorCode, OpenFlags};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::File,
    io::{self, Read},
    path::{Path, PathBuf},
    time::{Duration, Instant},
};
use walkdir::WalkDir;

const MAX_BYTES: u64 = 512 * 1024 * 1024;
type Files = BTreeMap<String, String>;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct State {
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub files_sha256: Files,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub changes: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub changed_sha256: BTreeMap<String, String>,
    #[serde(default)]
    pub changed_files: usize,
    #[serde(default)]
    pub files_incomplete: bool,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub sqlite: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub violations: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub errors: Vec<String>,
}

// Distinguish an absent result from an unreadable one. Never follow links,
// even for the parent directories of a database or one of its sidecars.
fn locate(root: &Path, name: &str) -> Result<Option<PathBuf>> {
    relative(name)?;
    ensure!(!linked(&root.symlink_metadata()?), "linked workspace");
    let mut path = root.to_path_buf();
    for component in Path::new(name).components() {
        path.push(component);
        match path.symlink_metadata() {
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e.into()),
            Ok(m) => ensure!(
                !linked(&m) && (m.is_dir() || m.is_file()),
                "link or special file in {name:?}"
            ),
        }
    }
    Ok(Some(path))
}

fn key(p: &Path) -> Result<String> {
    Ok(p.components()
        .filter(|c| matches!(c, std::path::Component::Normal(_)))
        .map(|c| c.as_os_str().to_str().context("non-UTF8 file name"))
        .collect::<Result<Vec<_>>>()?
        .join("/"))
}

fn record(root: &Path, p: &Path, files: &mut Files, remaining: &mut u64) -> Result<()> {
    let name = key(p.strip_prefix(root)?)?;
    if files.contains_key(&name) {
        return Ok(());
    }
    ensure!(files.len() < 4096, "watch exceeds 4096 files");
    ensure!(
        p.metadata()?.len() <= *remaining,
        "watched files exceed 512 MiB"
    );
    let mut hash = Sha256::new();
    let size = io::copy(&mut File::open(p)?.take(*remaining + 1), &mut hash)?;
    ensure!(size <= *remaining, "watched files exceed 512 MiB");
    *remaining -= size;
    files.insert(name, format!("{:x}", hash.finalize()));
    Ok(())
}

impl State {
    pub fn clean(&self) -> bool {
        self.errors.is_empty() && self.violations.is_empty() && self.changed_files == 0
    }

    fn collect_files(&mut self, root: &Path, opts: &Options) -> Result<()> {
        let v = &opts.verification;
        let mut budget = MAX_BYTES;
        for name in &v.check_file {
            match locate(root, name)? {
                Some(p) if p.is_file() => record(root, &p, &mut self.files_sha256, &mut budget)?,
                _ => self
                    .violations
                    .push(format!("missing required file {name:?}")),
            }
        }
        let mut visited = 0;
        for name in &v.watch {
            let Some(dir) = locate(root, name)?.filter(|p| p.is_dir()) else {
                self.violations
                    .push(format!("missing watched directory {name:?}"));
                continue;
            };
            for entry in WalkDir::new(dir).follow_root_links(false) {
                visited += 1;
                ensure!(visited <= 50_000, "watch exceeds 50000 entries");
                let p = entry?.into_path();
                let meta = p.symlink_metadata()?;
                ensure!(
                    !linked(&meta) && (meta.is_file() || meta.is_dir()),
                    "link or special file in watched directory {name:?}"
                );
                if meta.is_file() {
                    record(root, &p, &mut self.files_sha256, &mut budget)?;
                }
            }
        }
        Ok(())
    }

    pub fn capture(root: &Path, opts: &Options) -> Self {
        let mut state = Self::default();
        if let Err(e) = state.collect_files(root, opts) {
            state.files_sha256.clear();
            state.files_incomplete = true;
            state.errors.push(format!("file checks incomplete ({e})"));
        }
        for name in &opts.verification.check_sqlite {
            let outcome = match database(root, name, opts.timeout_ms) {
                Ok(None) => "ok",
                Ok(Some(issue)) => {
                    state.violations.push(format!("SQLite {name:?} {issue}"));
                    issue
                }
                Err(e) => {
                    state
                        .errors
                        .push(format!("SQLite {name:?} could not be checked ({e})"));
                    "inconclusive"
                }
            };
            state.sqlite.insert(name.clone(), outcome.into());
        }
        state
    }

    pub fn compare(&mut self, base: &State, fault: &Fault) {
        // Keep the clean manifest once. Trial evidence contains a bounded diff.
        let files = std::mem::take(&mut self.files_sha256);
        if self.files_incomplete {
            return;
        }
        let removed = (fault.kind == Kind::Without)
            .then(|| key(Path::new(&fault.site.target)).ok())
            .flatten();
        for name in files
            .keys()
            .chain(base.files_sha256.keys())
            .collect::<BTreeSet<_>>()
        {
            let change = match (base.files_sha256.get(name), files.get(name)) {
                (Some(a), Some(b)) if a != b => "modified",
                (None, Some(_)) => "created",
                (Some(_), None)
                    if !removed.as_ref().is_some_and(|p| {
                        p == name || (cfg!(windows) && p.eq_ignore_ascii_case(name))
                    }) =>
                {
                    "deleted"
                }
                _ => continue,
            };
            self.changed_files += 1;
            if self.changes.len() < 100 {
                self.changes.insert(name.clone(), change.into());
                if let Some(after) = files.get(name) {
                    self.changed_sha256.insert(name.clone(), after.clone());
                }
            }
        }
    }
}

fn database(root: &Path, name: &str, timeout_ms: u64) -> Result<Option<&'static str>> {
    let Some(db) = locate(root, name)?.filter(|p| p.is_file()) else {
        return Ok(Some("missing database"));
    };
    if db.metadata()?.len() < 100 {
        return Ok(Some("empty or truncated database"));
    }
    // Isolate SQLite's implicit sidecar access. Copy committed WAL frames too,
    // but let SQLite reconstruct its own shared-memory index in scratch space.
    let scratch = tempfile::tempdir()?;
    let mut budget = MAX_BYTES;
    for suffix in ["", "-wal", "-journal"] {
        let Some(path) = locate(root, &format!("{name}{suffix}"))? else {
            continue;
        };
        ensure!(path.is_file(), "invalid SQLite sidecar");
        let mut input = File::open(path)?;
        if suffix == "-journal" {
            let mut magic = [0u8; 8];
            let len = input.metadata()?.len().min(8) as usize;
            input.read_exact(&mut magic[..len])?;
            ensure!(magic == [0; 8], "pending rollback journal");
            continue;
        }
        let mut output = File::create(scratch.path().join(format!("check.db{suffix}")))?;
        let bytes = io::copy(&mut input.take(budget + 1), &mut output)?;
        ensure!(bytes <= budget, "SQLite copy exceeds 512 MiB");
        budget -= bytes;
    }
    let check = || -> rusqlite::Result<Option<&'static str>> {
        let db = Connection::open_with_flags(
            scratch.path().join("check.db"),
            OpenFlags::SQLITE_OPEN_READ_ONLY,
        )?;
        db.busy_timeout(Duration::ZERO)?;
        db.execute_batch("PRAGMA trusted_schema=OFF; PRAGMA query_only=ON;")?;
        let limit = Instant::now() + Duration::from_millis(timeout_ms);
        db.progress_handler(1000, Some(move || Instant::now() >= limit));
        let integrity: String = db.query_row("PRAGMA integrity_check(1)", [], |r| r.get(0))?;
        if integrity != "ok" {
            return Ok(Some("integrity check failed"));
        }
        if db.prepare("PRAGMA foreign_key_check")?.exists([])? {
            return Ok(Some("foreign key violation"));
        }
        Ok(None)
    };
    match check() {
        Err(e)
            if matches!(
                e.sqlite_error_code(),
                Some(ErrorCode::DatabaseCorrupt | ErrorCode::NotADatabase)
            ) =>
        {
            Ok(Some("invalid database image"))
        }
        other => Ok(other?),
    }
}

#[test]
fn watch_budget_is_shared_and_overlapping_files_count_once() {
    let dir = tempfile::tempdir().unwrap();
    let a = dir.path().join("first");
    let b = dir.path().join("second");
    std::fs::write(&a, b"abc").unwrap();
    std::fs::write(&b, b"de").unwrap();
    let mut budget = 4;
    let mut files = Files::new();
    for _ in 0..2 {
        record(dir.path(), &a, &mut files, &mut budget).unwrap();
    }
    assert_eq!(budget, 1);
    assert!(record(dir.path(), &b, &mut files, &mut budget).is_err());
    assert!(!files.contains_key("second"));
}
