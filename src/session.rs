use crate::{
    execution::{Delivery, Phase, Run, execute},
    plan::{Fault, Kind, Options, schedule},
    workspace::{Snapshot, Store},
};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Verdict {
    Handled,
    Failed,
    Inconclusive,
}

#[derive(Serialize, Deserialize)]
pub struct Case {
    pub id: String,
    pub fault: Fault,
    pub verdict: Verdict,
    pub reason: String,
    pub stdout_changed: bool,
    pub stderr_changed: bool,
    pub state_changed: bool,
    pub run: Run,
}

fn classify(opts: &Options, base: &Run, fault: &Fault, run: &Run) -> (Verdict, &'static str) {
    use Verdict::*;
    if run.delivery == Delivery::Missed || !run.adapter_ready {
        return (Inconclusive, "trigger not confirmed");
    }
    if run.delivery == Delivery::DelayStarted {
        return (Inconclusive, "delay began but did not complete before exit");
    }
    if !run.json_errors.is_empty() {
        return (Failed, "required JSON is missing or invalid");
    }
    if run.timed_out {
        if fault.kind == Kind::Delay && opts.delay_ms + base.duration_ms >= opts.timeout_ms {
            return (Inconclusive, "deadline overlaps the injected delay");
        }
        return (Failed, "execution exceeded deadline");
    }
    if fault.kind == Kind::InterruptWrite && run.exit_code == Some(86) {
        return if opts.check_json.is_empty() {
            (
                Inconclusive,
                "deliberate stop; add --check-json to assess state",
            )
        } else {
            (Handled, "required JSON survived interruption")
        };
    }
    if !run.exceptions.is_empty() {
        return (Failed, "uncaught exception");
    }
    if run.crash() {
        return (Failed, "process crashed");
    }
    if run.exit_code.is_some_and(|n| opts.accept_exit.contains(&n)) {
        return (Handled, "declared error exit");
    }
    if run.exit_code != Some(0) {
        return (Inconclusive, "unclassified nonzero exit");
    }
    if run.truncated || run.non_utf8 {
        return (Inconclusive, "output truncated or non-UTF-8");
    }
    if run.stdout != base.stdout && !opts.allow_output_change {
        return (Inconclusive, "stdout changed");
    }
    if run.json_sha256 != base.json_sha256 {
        return (Inconclusive, "valid JSON differs from baseline");
    }
    (Handled, "completed within declared checks")
}

#[derive(Serialize, Deserialize, Default)]
pub struct Summary {
    pub failed: usize,
    pub handled: usize,
    pub inconclusive: usize,
    pub exit_code: i32,
}

#[derive(Serialize, Deserialize)]
pub struct Session {
    pub schema: u32,
    pub version: String,
    pub platform: String,
    pub mode: String,
    #[serde(default)]
    pub summary: Summary,
    pub source_sha256: String,
    pub skipped_links: usize,
    pub options: Options,
    pub baseline: Run,
    pub control: Option<Run>,
    pub stable: bool,
    pub baseline_matches: Option<bool>,
    pub available: usize,
    pub plan: Vec<Fault>,
    pub cases: Vec<Case>,
}

impl Session {
    pub fn read(store: &Store) -> Result<Self> {
        let mut data: Self = store.read("report.json")?;
        ensure!(
            data.schema == 1 && data.mode == "test" && !data.options.command.is_empty(),
            "incompatible session"
        );
        data.summarize();
        Ok(data)
    }

    pub fn start(
        root: &Path,
        opts: Options,
        mode: &str,
        previous: Option<(&Self, Option<usize>)>,
    ) -> Result<Self> {
        opts.validate()?;
        if let Some((old, id)) = previous {
            ensure!(
                old.cases
                    .iter()
                    .any(|case| id.is_none_or(|i| case.id == format!("{i:03}"))),
                "no matching saved experiments"
            );
        }
        let source = Snapshot::new(root)?;
        // Compare a no-fault run without operation wrappers to the trace.
        // Also catches nonrepeatable stdout and state in process mode.
        let control = execute(&source, &opts, Phase::Control)?;
        let (control, base) = if control.clean() {
            (Some(control), execute(&source, &opts, Phase::Trace)?)
        } else {
            (None, control)
        };
        let stable = control.as_ref().is_some_and(|run| {
            base.clean()
                && run.stdout == base.stdout
                && run.json_sha256 == base.json_sha256
                && !run.truncated
                && !base.truncated
                && !run.non_utf8
                && !base.non_utf8
        });
        let mut matches = None;
        let mut jobs: Vec<(String, Fault)> = vec![];
        let (plan, available) = if let Some((old, id)) = previous {
            matches = Some(
                stable
                    && old.stable
                    && old.baseline.stdout == base.stdout
                    && old.baseline.json_sha256 == base.json_sha256,
            );
            for case in &old.cases {
                if id.is_none_or(|i| case.id == format!("{i:03}")) {
                    jobs.push((case.id.clone(), case.fault.clone()));
                }
            }
            (jobs.iter().map(|(_, f)| f.clone()).collect(), jobs.len())
        } else {
            let mut plan = schedule(&opts, &base.observations);
            let available = plan.len();
            plan.truncate(opts.max);
            if mode == "test" {
                jobs = plan
                    .iter()
                    .enumerate()
                    .map(|(i, f)| (format!("{:03}", i + 1), f.clone()))
                    .collect();
            }
            (plan, available)
        };
        let mut cases = vec![];
        if base.clean() {
            for (id, fault) in jobs {
                let run = execute(&source, &opts, Phase::Experiment(&fault))
                    .with_context(|| format!("experiment {id}"))?;
                let (verdict, reason) = if stable {
                    classify(&opts, &base, &fault, &run)
                } else {
                    (Verdict::Inconclusive, "baseline is unstable or incomplete")
                };
                cases.push(Case {
                    id,
                    fault,
                    verdict,
                    reason: reason.into(),
                    stdout_changed: run.stdout != base.stdout,
                    stderr_changed: run.stderr != base.stderr,
                    state_changed: run.json_sha256 != base.json_sha256,
                    run,
                });
            }
        }
        let mut session = Self {
            schema: 1,
            version: env!("CARGO_PKG_VERSION").into(),
            platform: format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH),
            mode: mode.into(),
            summary: Summary::default(),
            source_sha256: source.digest,
            skipped_links: source.skipped_links,
            options: opts,
            baseline: base,
            control,
            stable,
            baseline_matches: matches,
            available,
            plan,
            cases,
        };
        session.summarize();
        Ok(session)
    }

    fn summarize(&mut self) {
        let mut result = Summary::default();
        for case in &self.cases {
            match case.verdict {
                Verdict::Failed => result.failed += 1,
                Verdict::Handled => result.handled += 1,
                Verdict::Inconclusive => result.inconclusive += 1,
            }
        }
        result.exit_code = if !self.baseline.clean() {
            2
        } else if self.mode == "scan" {
            0
        } else if result.failed > 0 {
            1
        } else if self.cases.is_empty()
            || self.baseline_matches == Some(false)
            || result.inconclusive > 0
        {
            3
        } else {
            0
        };
        self.summary = result;
    }

    pub fn save(&self, store: &Store) -> Result<()> {
        let filename = match self.mode.as_str() {
            "test" if !self.baseline.clean() => "baseline-error.json",
            "test" => "report.json",
            "scan" => "scan.json",
            "verify" => "verify.json",
            "replay" => "replay.json",
            _ => anyhow::bail!("invalid mode"),
        };
        store.write(filename, &serde_json::to_vec_pretty(self)?)
    }
}
