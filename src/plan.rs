use crate::workspace::relative;
use anyhow::{Result, ensure};
use clap::{Args, ValueEnum};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

#[derive(Clone, Debug, Serialize, Deserialize, ValueEnum, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum Adapter {
    Auto,
    Python,
    Process,
}

#[derive(Clone, Debug, Serialize, Deserialize, Args)]
pub struct Options {
    /// Select instrumentation. Auto recognizes python, python3 and versioned Python.
    #[arg(long, value_enum, default_value = "auto")]
    pub adapter: Adapter,
    /// Per-execution deadline in milliseconds
    #[arg(long, default_value_t = 10000)]
    pub timeout_ms: u64,
    /// Maximum scheduled experiments
    #[arg(long, default_value_t = 24)]
    pub max: usize,
    /// Include only these fault kinds (comma-separated)
    #[arg(long, value_delimiter = ',', value_enum)]
    pub fault: Vec<Kind>,
    /// Inject into this occurrence of each operation and target
    #[arg(long, default_value_t = 1)]
    pub occurrence: u32,
    /// Duration of the delay fault
    #[arg(long, default_value_t = 150)]
    pub delay_ms: u64,
    /// Pass a named variable from the parent and test its absence
    #[arg(long = "env", value_name = "NAME")]
    pub env: Vec<String>,
    /// Test the physical absence of a copied input (repeatable)
    #[arg(long, value_name = "PATH")]
    pub without: Vec<String>,
    /// Add a run with a per-process memory ceiling in MiB
    #[arg(long)]
    pub memory_mb: Option<u64>,
    /// Require this JSON value to equal the clean baseline after every run
    #[arg(long, value_name = "PATH")]
    pub check_json: Vec<String>,
    /// Validate a JSON output against a local JSON Schema (repeatable)
    #[arg(long, value_name = "OUTPUT=SCHEMA")]
    #[serde(default)]
    pub schema: Vec<String>,
    /// Run a trusted Python assertion script against each disposable result
    #[arg(long = "assert", value_name = "CHECK.py")]
    #[serde(default)]
    pub assertion: Option<String>,
    /// Reproducibly shuffle candidates within scheduling priorities
    #[arg(long)]
    #[serde(default)]
    pub seed: Option<u64>,
    /// Treat a deliberate error exit as a handled response (repeatable)
    #[arg(long, value_name = "CODE")]
    pub accept_exit: Vec<i32>,
    /// Permit changed stdout on successful fault runs
    #[arg(long)]
    pub allow_output_change: bool,
    /// Command and arguments, passed directly without a shell
    #[arg(last=true,required=true,num_args=1..,value_name="COMMAND")]
    pub command: Vec<String>,
}

impl Options {
    pub fn validate(&self) -> Result<()> {
        ensure!(
            !self.command.is_empty() && !self.command[0].is_empty(),
            "supply a command after --"
        );
        ensure!(
            (1..=600000).contains(&self.timeout_ms) && (1..=60000).contains(&self.delay_ms),
            "timeout must be 1..600000 ms and delay 1..60000 ms"
        );
        ensure!(
            (1..=256).contains(&self.max) && (1..=1024).contains(&self.occurrence),
            "max must be 1..256 and occurrence 1..1024"
        );
        ensure!(
            self.memory_mb.is_none_or(|n| (8..=65536).contains(&n)),
            "memory must be 8..65536 MiB"
        );
        ensure!(
            self.accept_exit.iter().all(|n| (1..=255).contains(n)),
            "accepted exits must be 1..255"
        );
        for name in self.without.iter().chain(&self.check_json) {
            relative(name)?;
        }
        for mapping in &self.schema {
            let (output, schema) = mapping
                .split_once('=')
                .ok_or_else(|| anyhow::anyhow!("expected --schema OUTPUT=SCHEMA"))?;
            relative(output)?;
            relative(schema)?;
        }
        if let Some(name) = &self.assertion {
            relative(name)?;
        }
        for k in &self.env {
            let upper = k.to_ascii_uppercase();
            ensure!(
                !k.is_empty()
                    && k.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
                    && ![
                        "PATH",
                        "HOME",
                        "TMP",
                        "TEMP",
                        "TMPDIR",
                        "USERPROFILE",
                        "APPDATA",
                        "LOCALAPPDATA",
                        "SYSTEMROOT",
                        "WINDIR",
                        "COMSPEC",
                        "PATHEXT",
                        "PWD"
                    ]
                    .contains(&upper.as_str())
                    && !["PYTHON", "FAIL_ANYTHING_", "LD_", "DYLD_"]
                        .iter()
                        .any(|prefix| upper.starts_with(prefix)),
                "invalid or reserved --env name: {k}"
            );
            ensure!(
                std::env::var_os(k).is_some(),
                "--env {k} is absent in the parent environment"
            );
        }
        Ok(())
    }

    pub fn python(&self) -> bool {
        let exe = Path::new(&self.command[0])
            .file_stem()
            .unwrap_or_default()
            .to_string_lossy()
            .to_lowercase();
        self.adapter == Adapter::Python
            || (self.adapter == Adapter::Auto
                && (exe == "py"
                    || exe
                        .strip_prefix("python")
                        .is_some_and(|s| s.chars().all(|c| c == '.' || c.is_ascii_digit()))))
    }
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, ValueEnum)]
#[serde(rename_all = "kebab-case")]
pub enum Kind {
    Missing,
    Denied,
    DiskFull,
    PartialWrite,
    InterruptWrite,
    ReplaceError,
    Delay,
    Reset,
    Timeout,
    #[value(name = "http-503")]
    #[serde(rename = "http-503")]
    Http503,
    MissingExecutable,
    Unset,
    Without,
    Memory,
}

impl Kind {
    pub fn label(self) -> String {
        self.to_possible_value().unwrap().get_name().to_owned()
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
pub struct Site {
    pub op: String,
    pub target: String,
    pub occurrence: u32,
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Fault {
    pub kind: Kind,
    pub site: Site,
    pub value: Option<u64>,
}

impl Fault {
    pub fn condition(&self) -> bool {
        self.site.op == "process"
    }
}

pub fn schedule(opts: &Options, observed: &[Site]) -> Vec<Fault> {
    use Kind::*;
    let mut plan = vec![];
    let mut add = |kind: Kind, site: Site, value: Option<u64>| {
        let f = Fault { kind, site, value };
        if (opts.fault.is_empty() || opts.fault.contains(&kind)) && !plan.contains(&f) {
            plan.push(f);
        }
    };
    let process_site = |s: &str| Site {
        op: "process".into(),
        target: s.into(),
        occurrence: 1,
    };
    for name in &opts.without {
        add(Without, process_site(name), None);
    }
    if let Some(mb) = opts.memory_mb {
        add(Memory, process_site("memory MiB"), Some(mb));
    }
    if !opts.python() {
        for name in &opts.env {
            add(Unset, process_site(name), None);
        }
    }
    let mut seen = BTreeSet::new();
    for site in observed {
        if site.occurrence != opts.occurrence || !seen.insert(site) {
            continue;
        }
        let kinds: &[Kind] = match site.op.as_str() {
            "read" => &[Missing, Denied, Delay],
            "open-write" => &[Denied, Delay],
            "write" => &[DiskFull, PartialWrite, InterruptWrite, Delay],
            "replace" => &[ReplaceError],
            "connect" => &[Reset, Timeout, Delay],
            "response" => &[Http503],
            "spawn" => &[MissingExecutable],
            "env" => &[Unset],
            _ => &[],
        };
        for &kind in kinds {
            add(kind, site.clone(), (kind == Delay).then_some(opts.delay_ms));
        }
    }
    // Keep existing IDs for complete, unseeded suites. Under a budget,
    // rotate operation families and targets before repeating a fault site.
    if plan.len() > opts.max || opts.seed.is_some() {
        prioritize(&mut plan, opts.seed);
    }
    plan
}

fn prioritize(plan: &mut [Fault], seed: Option<u64>) {
    use Kind::*;
    if let Some(seed) = seed {
        plan.sort_by_cached_key(|f| {
            let mut hash = Sha256::new();
            hash.update(seed.to_le_bytes());
            hash.update(f.site.target.as_bytes());
            hash.update([0]);
            hash.update(f.kind.label());
            hash.finalize()
        });
    }
    // Prefer a partial write over a delay on that same write. A seed
    // permutes equal-priority choices without changing those priorities.
    plan.sort_by_key(|f| match f.kind {
        Delay => 2,
        DiskFull | InterruptWrite => 1,
        _ => 0,
    });
    let mut per_site = BTreeMap::new();
    let mut per_family = BTreeMap::new();
    let mut ranked = Vec::with_capacity(plan.len());
    for fault in plan.iter() {
        let family = match fault.site.op.as_str() {
            "process" => 0,
            "write" => 1,
            "replace" => 2,
            "response" => 3,
            "connect" => 4,
            "spawn" => 5,
            "env" => 6,
            "read" => 7,
            _ => 8,
        };
        let variant = per_site.entry(&fault.site).or_insert(0usize);
        let target = per_family.entry((family, *variant)).or_insert(0usize);
        ranked.push(((*variant, *target, family), fault.clone()));
        *variant += 1;
        *target += 1;
    }
    ranked.sort_by_key(|(key, _)| *key);
    for (slot, (_, fault)) in plan.iter_mut().zip(ranked) {
        *slot = fault;
    }
}
