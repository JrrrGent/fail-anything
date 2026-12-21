//! Declarative checks only. Discover once, then pin the resolved options on replay.
use crate::{
    plan::{Kind, Options},
    workspace::{file_inside, read_bounded, relative},
};
use anyhow::{Context, Result, ensure};
use clap::Args;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::path::Path;

const NAME: &str = "fail-anything.toml";

#[derive(Clone, Debug, Default, Serialize, Deserialize, Args)]
#[serde(default)]
pub struct Verification {
    /// Save small checked JSON files in local evidence. May include secrets
    #[arg(long)]
    pub capture_json: bool,
    /// Trials per selected fault, each on a fresh copy (1..20, default 1)
    #[arg(long)]
    pub repeat: Option<usize>,
    /// Clean runs including the control (2..10, default 3)
    #[arg(long)]
    pub baseline_runs: Option<usize>,
    /// Require the same file bytes as the clean result (repeatable)
    #[arg(long, value_name = "FILE")]
    pub check_file: Vec<String>,
    /// Check for created, deleted or modified files under a directory
    #[arg(long, value_name = "DIR")]
    pub watch: Vec<String>,
    /// Require a valid SQLite database with no foreign key violations
    #[arg(long, value_name = "FILE")]
    pub check_sqlite: Vec<String>,
    /// Ignore the project's fail-anything.toml
    #[arg(long)]
    pub no_config: bool,
    #[arg(skip)]
    pub invariants: Vec<Invariant>,
    #[arg(skip)]
    pub config_sha256: Option<String>,
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "kebab-case", deny_unknown_fields)]
struct Project {
    sandbox: bool,
    read_only: bool,
    repeat: Option<usize>,
    baseline_runs: Option<usize>,
    check_json: Vec<String>,
    schema: Vec<String>,
    check_file: Vec<String>,
    check_sqlite: Vec<String>,
    watch: Vec<String>,
    without: Vec<String>,
    fault: Vec<Kind>,
    invariant: Vec<Invariant>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Invariant {
    pub file: String,
    pub pointer: String,
    pub equals: Option<serde_json::Value>,
    pub min: Option<i64>,
    pub max: Option<i64>,
    pub exists: Option<bool>,
}

impl Invariant {
    fn validate(&self) -> Result<()> {
        relative(&self.file)?;
        let p = &self.pointer;
        ensure!(
            (p.is_empty() || p.starts_with('/'))
                && p.split('~').skip(1).all(|s| s.starts_with(['0', '1'])),
            "invalid JSON pointer {p:?}"
        );
        let range = self.min.is_some() || self.max.is_some();
        ensure!(
            [range, self.equals.is_some(), self.exists.is_some()]
                .into_iter()
                .filter(|v| *v)
                .count()
                == 1,
            "invariant needs exactly one of equals, exists or an integer min/max range"
        );
        ensure!(
            !matches!((self.min,self.max),(Some(a),Some(b)) if a>b),
            "invariant min exceeds max"
        );
        Ok(())
    }

    pub fn holds(&self, value: &serde_json::Value) -> bool {
        let found = value.pointer(&self.pointer);
        if let Some(exists) = self.exists {
            return exists == found.is_some();
        }
        if let Some(expected) = &self.equals {
            return found == Some(expected);
        }
        found
            .and_then(|v| v.as_i64())
            .is_some_and(|n| self.min.is_none_or(|v| n >= v) && self.max.is_none_or(|v| n <= v))
    }
}

impl Verification {
    pub fn trials(&self) -> usize {
        self.repeat.unwrap_or(1)
    }
    pub fn baselines(&self) -> usize {
        self.baseline_runs.unwrap_or(3)
    }
    pub fn state_checks(&self) -> bool {
        !self.check_file.is_empty()
            || !self.watch.is_empty()
            || !self.check_sqlite.is_empty()
            || !self.invariants.is_empty()
    }
    pub fn validate(&self) -> Result<()> {
        ensure!((1..=20).contains(&self.trials()), "repeat must be 1..20");
        ensure!(
            (2..=10).contains(&self.baselines()),
            "baseline-runs must be 2..10"
        );
        for name in self
            .check_file
            .iter()
            .chain(&self.watch)
            .chain(&self.check_sqlite)
        {
            relative(name)?;
        }
        for rule in &self.invariants {
            rule.validate()?;
        }
        Ok(())
    }
}

impl Options {
    pub fn configure(&mut self, root: &Path, replay: bool) -> Result<()> {
        let v = &mut self.verification;
        if v.no_config {
            return Ok(());
        }
        let bytes = match root.join(NAME).symlink_metadata() {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => return Err(e.into()),
            Ok(_) => Some(read_bounded(&file_inside(root, NAME)?, 256 * 1024)?),
        };
        let digest = bytes.as_ref().map(|b| format!("{:x}", Sha256::digest(b)));
        if replay {
            ensure!(
                digest == v.config_sha256,
                "{NAME} changed since test, start a new suite"
            );
            return Ok(());
        }
        let Some(bytes) = bytes else { return Ok(()) };
        let cfg: Project = toml::from_str(std::str::from_utf8(&bytes)?)
            .with_context(|| format!("invalid {NAME}"))?;
        v.config_sha256 = digest;
        self.isolation.sandbox |= cfg.sandbox;
        self.isolation.read_only |= cfg.read_only;
        v.repeat = v.repeat.or(cfg.repeat);
        v.baseline_runs = v.baseline_runs.or(cfg.baseline_runs);
        v.check_file.extend(cfg.check_file);
        v.watch.extend(cfg.watch);
        v.check_sqlite.extend(cfg.check_sqlite);
        v.invariants = cfg.invariant;
        self.check_json.extend(cfg.check_json);
        self.schema.extend(cfg.schema);
        self.without.extend(cfg.without);
        if self.fault.is_empty() {
            self.fault = cfg.fault;
        }
        Ok(())
    }
}
