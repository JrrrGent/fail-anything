use crate::adapter::Adapter;
use crate::workspace::relative;
use anyhow::{Result, ensure};
use clap::{Args, ValueEnum};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, Debug, Serialize, Deserialize, Args)]
pub struct Options {
    #[command(flatten)]
    #[serde(default, skip_serializing_if = "crate::isolation::Policy::inactive")]
    pub isolation: crate::isolation::Policy,
    #[command(flatten)]
    #[serde(default)]
    pub verification: crate::config::Verification,
    /// Select instrumentation. Auto recognizes Python, Node.js, tsx and npm scripts.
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
    /// Only copy these project files (repeatable, exact relative paths)
    #[arg(long, value_name = "FILE")]
    #[serde(default)]
    pub include: Vec<String>,
    /// Test the physical absence of a copied input (repeatable)
    #[arg(long, value_name = "PATH")]
    pub without: Vec<String>,
    /// Add a run with a per-process memory ceiling in MiB (Windows and Linux)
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
        self.isolation.effective()?;
        self.verification.validate()?;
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
        #[cfg(target_os = "macos")]
        ensure!(
            self.memory_mb.is_none(),
            "--memory-mb is unavailable on macOS"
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
                    && !(self.runtime() == Adapter::Node
                        && matches!(upper.as_str(), "NODE_OPTIONS" | "NODE_PATH"))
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

    pub fn runtime(&self) -> Adapter {
        self.adapter.resolve(&self.command)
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
    let adapter = opts.runtime();
    if adapter == Adapter::Process {
        for name in &opts.env {
            add(Unset, process_site(name), None);
        }
    }
    let mut seen = BTreeSet::new();
    for site in observed {
        if site.occurrence != opts.occurrence || !seen.insert(site) {
            continue;
        }
        for &kind in adapter.kinds(&site.op) {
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Action, Cli};
    use clap::Parser;

    fn options() -> Options {
        let Action::Test(opts) = Cli::try_parse_from(["fa", "test", "--", "python", "app.py"])
            .unwrap()
            .action
        else {
            unreachable!()
        };
        opts
    }

    fn site(op: &str, target: &str) -> Site {
        Site {
            op: op.into(),
            target: target.into(),
            occurrence: 1,
        }
    }

    #[test]
    fn duplicate_and_unselected_sites_cannot_consume_the_budget() {
        let mut opts = options();
        let first = site("read", "orders");
        let second = Site {
            occurrence: 2,
            ..first.clone()
        };
        opts.occurrence = 2;
        opts.fault = vec![Kind::Denied];
        let jobs = schedule(
            &opts,
            &[first, second.clone(), second.clone(), site("unknown", "x")],
        );
        assert_eq!(
            jobs,
            vec![Fault {
                kind: Kind::Denied,
                site: second,
                value: None
            }]
        );
    }

    #[test]
    fn budget_rotates_families_and_seed_preserves_candidates() {
        let sites = [
            site("read", "a"),
            site("read", "b"),
            site("write", "out"),
            site("connect", "local"),
        ];
        let mut opts = options();
        let all = schedule(&opts, &sites);
        assert_eq!(all[0].kind, Kind::Missing);
        opts.max = 3;
        opts.seed = Some(19);
        let ranked = schedule(&opts, &sites);
        assert_eq!(ranked, schedule(&opts, &sites));
        assert_eq!(ranked.len(), all.len());
        assert!(all.iter().all(|job| ranked.contains(job)));
        assert_eq!(ranked[0].kind, Kind::PartialWrite);
        assert_eq!(ranked[1].site.op, "connect");
        assert_eq!(ranked[2].site.op, "read");
    }

    #[test]
    fn process_conditions_are_unique_and_filterable() {
        let mut opts = options();
        opts.adapter = Adapter::Process;
        opts.without = vec!["data".into(), "data".into()];
        opts.env = vec!["CONFIG".into()];
        opts.fault = vec![Kind::Without];
        let jobs = schedule(&opts, &[]);
        assert_eq!(jobs.len(), 1);
        assert!(jobs[0].condition());
        assert_eq!(jobs[0].site.target, "data");
    }
}
