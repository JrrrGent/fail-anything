use crate::{
    checks::{Assertion, Checks},
    execution::{Delivery, Phase, Run, execute},
    plan::{Fault, Kind, Options, schedule},
    workspace::{Snapshot, Store},
};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, path::Path};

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
        return (Failed, "JSON state check failed");
    }
    if run.assertion == Some(Assertion::Failed) {
        return (Failed, "state assertion failed");
    }
    if run.timed_out {
        if fault.kind == Kind::Delay && opts.delay_ms + base.duration_ms >= opts.timeout_ms {
            return (Inconclusive, "deadline overlaps the injected delay");
        }
        return (Failed, "execution exceeded deadline");
    }
    if !run.exceptions.is_empty() {
        return (Failed, "uncaught exception");
    }
    if run.crash() {
        return (Failed, "process crashed");
    }
    if matches!(run.assertion, Some(Assertion::Error | Assertion::Timeout)) {
        return (Inconclusive, "state checker errored or timed out");
    }
    if fault.kind == Kind::InterruptWrite && run.exit_code == Some(86) {
        let target = Path::new(&fault.site.target);
        return if run.assertion == Some(Assertion::Passed)
            || run.json_value_sha256.keys().any(|name| {
                Path::new(name)
                    .components()
                    .filter(|c| *c != std::path::Component::CurDir)
                    .eq(target.components())
            }) {
            (Handled, "interrupted state passed declared checks")
        } else {
            (
                Inconclusive,
                "interrupted write needs a check on the affected state",
            )
        };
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
    #[serde(default)]
    pub checks_sha256: BTreeMap<String, String>,
    #[serde(default)]
    pub dependencies_sha256: BTreeMap<String, String>,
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
            matches!(data.schema, 1 | 2) && data.mode == "test" && !data.options.command.is_empty(),
            "incompatible session"
        );
        if data.schema == 1 {
            for case in &mut data.cases {
                if case.verdict == Verdict::Handled && case.state_changed {
                    case.verdict = Verdict::Inconclusive;
                    case.reason =
                        "legacy report lacks JSON value evidence, replay to reassess".into();
                }
            }
        }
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
        let checks = Checks::load(&source, &opts)?;
        if let Some((old, _)) = previous {
            ensure!(
                old.checks_sha256 == checks.hashes,
                "schema or assertion changed since test, start a new suite"
            );
        }
        let dependencies_sha256 = source.dependencies()?;
        let platform = format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH);
        // Compare a no-fault run without operation wrappers to the trace.
        // Also catches nonrepeatable stdout and state in process mode.
        let control = execute(&source, &opts, &checks, Phase::Control)?;
        let (control, base) = if control.clean() {
            (
                Some(control),
                execute(&source, &opts, &checks, Phase::Trace)?,
            )
        } else {
            (None, control)
        };
        let same_state = |run: &Run| {
            opts.check_json
                .iter()
                .all(|name| run.json_value_sha256.get(name) == base.json_value_sha256.get(name))
        };
        let same_runtime = |run: &Run| {
            run.runtime == base.runtime && run.environment_sha256 == base.environment_sha256
        };
        let stable = control.as_ref().is_some_and(|run| {
            base.clean()
                && run.stdout == base.stdout
                && same_state(run)
                && same_runtime(run)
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
                    && same_state(&old.baseline)
                    && same_runtime(&old.baseline)
                    && old.platform == platform
                    && old.dependencies_sha256 == dependencies_sha256,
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
                let mut run = execute(&source, &opts, &checks, Phase::Experiment(&fault))
                    .with_context(|| format!("experiment {id}"))?;
                for name in &opts.check_json {
                    if run.json_value_sha256.get(name) != base.json_value_sha256.get(name) {
                        run.json_errors
                            .entry(name.clone())
                            .or_insert_with(|| "JSON value differs from clean baseline".into());
                    }
                }
                let (verdict, reason) = if stable && same_runtime(&run) {
                    match classify(&opts, &base, &fault, &run) {
                        (Verdict::Handled, _) if matches == Some(false) => (
                            Verdict::Inconclusive,
                            "saved baseline or environment differs",
                        ),
                        result => result,
                    }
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
                    state_changed: run.json_value_sha256 != base.json_value_sha256,
                    run,
                });
            }
        }
        let mut session = Self {
            schema: 2,
            version: env!("CARGO_PKG_VERSION").into(),
            platform,
            mode: mode.into(),
            summary: Summary::default(),
            source_sha256: source.digest,
            checks_sha256: checks.hashes,
            dependencies_sha256,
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
