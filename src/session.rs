use crate::{
    checks::{Assertion, Checks},
    execution::{Delivery, Phase, Run, execute},
    plan::{Fault, Kind, Options, schedule},
    workspace::{Snapshot, Store},
};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::time::{SystemTime, UNIX_EPOCH};
use std::{collections::BTreeMap, path::Path};

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Verdict {
    Handled,
    Failed,
    Inconclusive,
}

#[derive(Serialize, Deserialize)]
pub struct Trial {
    pub number: usize,
    pub verdict: Verdict,
    pub reason: String,
    pub run: Run,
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
    #[serde(default = "first_trial")]
    pub representative_trial: usize,
    #[serde(default)]
    pub mixed_outcomes: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub other_trials: Vec<Trial>,
    pub run: Run,
}

fn first_trial() -> usize {
    1
}

impl Case {
    pub fn trials(&self) -> Vec<(usize, Verdict, &str, &Run)> {
        let mut trials = vec![(
            self.representative_trial,
            self.verdict,
            self.reason.as_str(),
            &self.run,
        )];
        trials.extend(
            self.other_trials
                .iter()
                .map(|t| (t.number, t.verdict, t.reason.as_str(), &t.run)),
        );
        trials.sort_by_key(|t| t.0);
        trials
    }

    fn aggregate(id: String, fault: Fault, base: &Run, mut trials: Vec<Trial>) -> Self {
        // Never allow a later successful trial to erase a failure or a miss.
        let index = trials
            .iter()
            .position(|t| t.verdict == Verdict::Failed)
            .or_else(|| {
                trials
                    .iter()
                    .position(|t| t.verdict == Verdict::Inconclusive)
            })
            .unwrap_or(0);
        let chosen = trials.remove(index);
        let mixed_outcomes = trials.iter().any(|t| t.verdict != chosen.verdict);
        let run = chosen.run;
        Self {
            id,
            fault,
            verdict: chosen.verdict,
            reason: chosen.reason,
            stdout_changed: run.stdout != base.stdout,
            stderr_changed: run.stderr != base.stderr,
            state_changed: run.json_value_sha256 != base.json_value_sha256
                || run.state.changed_files > 0
                || !run.state.violations.is_empty(),
            representative_trial: chosen.number,
            mixed_outcomes,
            other_trials: trials,
            run,
        }
    }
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
    if !run.state.violations.is_empty() {
        return (Failed, "application invariant failed");
    }
    if run.state.changed_files > 0 {
        return (Failed, "unexpected file changes");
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
    if !run.state.errors.is_empty()
        || matches!(run.assertion, Some(Assertion::Error | Assertion::Timeout))
    {
        return (Inconclusive, "state checker errored or timed out");
    }
    if fault.kind == Kind::InterruptWrite && run.exit_code == Some(86) {
        let target = Path::new(&fault.site.target);
        return if run.assertion == Some(Assertion::Passed)
            || opts
                .verification
                .check_file
                .iter()
                .any(|name| Path::new(name) == target)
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

fn zero(value: &usize) -> bool {
    *value == 0
}

#[derive(Clone, Serialize, Deserialize, Default)]
pub struct Summary {
    #[serde(default, skip_serializing_if = "zero")]
    pub trials: usize,
    #[serde(default, skip_serializing_if = "zero")]
    pub mixed_cases: usize,
    pub failed: usize,
    pub handled: usize,
    pub inconclusive: usize,
    pub exit_code: i32,
}

#[derive(Serialize, Deserialize)]
pub struct VerificationRecord {
    pub started_ms: Option<u64>,
    pub baseline_matches: bool,
    pub summary: Summary,
    pub outcomes: BTreeMap<String, Verdict>,
}

// Only deserialize the small index when reading the previous verification.
#[derive(Deserialize)]
struct History {
    #[serde(default)]
    suite_id: String,
    #[serde(default)]
    verification_history: Vec<VerificationRecord>,
}

#[derive(Serialize, Deserialize)]
pub struct Session {
    #[serde(default)]
    pub started_ms: Option<u64>,
    #[serde(default)]
    pub suite_id: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub verification_history: Vec<VerificationRecord>,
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
    #[serde(default)]
    pub additional_baselines: Vec<Run>,
    #[serde(default)]
    pub baseline_issues: Vec<String>,
    pub stable: bool,
    pub baseline_matches: Option<bool>,
    pub available: usize,
    pub plan: Vec<Fault>,
    pub cases: Vec<Case>,
}

impl Session {
    pub fn read(store: &Store) -> Result<Self> {
        Self::read_result(store, "report.json", "test")
    }

    pub fn read_result(store: &Store, filename: &str, mode: &str) -> Result<Self> {
        let mut data: Self = store.read(filename)?;
        ensure!(
            matches!(data.schema, 1..=5) && data.mode == mode && !data.options.command.is_empty(),
            "incompatible session"
        );
        let sandboxed = !data.options.isolation.inactive();
        ensure!(
            (data.schema == 5) == sandboxed && sandboxed == data.baseline.isolation.is_some(),
            "incomplete isolation policy in saved session"
        );
        if data.suite_id.is_empty() && mode == "test" {
            // Legacy tests have no unique ID. Derive a stable local identity
            // without rewriting their report or trusting old verify files.
            data.suite_id = format!("{:x}", Sha256::digest(serde_json::to_vec(&data)?));
        }
        // Auto-detected Node commands in older reports ran in process mode.
        if data.options.adapter == crate::adapter::Adapter::Auto
            && data.options.runtime() == crate::adapter::Adapter::Node
            && data.baseline.runtime.is_none()
        {
            data.options.adapter = crate::adapter::Adapter::Process;
        }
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

    pub fn history(&self, store: &Store) -> Result<Vec<VerificationRecord>> {
        if self.suite_id.is_empty() || !store.path.join("verify.json").try_exists()? {
            return Ok(vec![]);
        }
        let previous: History = store
            .read("verify.json")
            .context("reading verification history")?;
        if previous.suite_id == self.suite_id {
            Ok(previous.verification_history)
        } else {
            Ok(vec![])
        }
    }

    pub fn start(
        store: &Store,
        mut opts: Options,
        mode: &str,
        previous: Option<(&Self, Option<usize>)>,
    ) -> Result<Self> {
        let started_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .ok()
            .map(|t| t.as_millis() as u64);
        let suite_id = if let Some((old, _)) = previous {
            old.suite_id.clone()
        } else {
            let mut id = [0; 16];
            getrandom::fill(&mut id)
                .map_err(|e| anyhow::anyhow!("creating suite identifier ({e})"))?;
            format!("{:032x}", u128::from_le_bytes(id))
        };
        opts.configure(store.root(), previous.is_some())?;
        opts.validate()?;
        // Persist the selected backend so a later release cannot change a replay.
        opts.adapter = opts.runtime();
        if let Some((old, id)) = previous {
            ensure!(
                opts.isolation.effective()? == old.baseline.isolation,
                "saved isolation settings or platform changed, start a new suite"
            );
            ensure!(
                old.cases
                    .iter()
                    .any(|case| id.is_none_or(|i| case.id == format!("{i:03}"))),
                "no matching saved experiments"
            );
        }
        let source = Snapshot::new(store.root(), &opts.include)?;
        let key = store.environment_key()?;
        let checks = Checks::load(&source, &opts)?;
        if let Some((old, _)) = previous {
            ensure!(
                old.checks_sha256 == checks.hashes,
                "schema or assertion changed since test, start a new suite"
            );
        }
        let dependencies_sha256 = source.dependencies()?;
        let platform = format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH);
        // Compare the control to the trace, then repeat the trace to check
        // site ordering as well as stdout and declared state.
        let control = execute(&source, &key, &opts, &checks, Phase::Control)?;
        let (control, base) = if control.clean() {
            (
                Some(control),
                execute(&source, &key, &opts, &checks, Phase::Trace)?,
            )
        } else {
            (None, control)
        };
        let same_state = |run: &Run| {
            run.state.files_sha256 == base.state.files_sha256
                && opts
                    .check_json
                    .iter()
                    .all(|name| run.json_value_sha256.get(name) == base.json_value_sha256.get(name))
        };
        let same_runtime = |run: &Run| {
            run.runtime == base.runtime
                && run.isolation == base.isolation
                && run.environment_hmac_sha256 == base.environment_hmac_sha256
        };
        let mut baseline_issues = vec![];
        let mut additional_baselines = vec![];
        let mut compare = |run: &Run, label: &str, trace: bool| {
            let mut issue = |s: &str| baseline_issues.push(format!("{label} {s}"));
            if !run.clean() {
                issue("failed a clean run");
            }
            if run.truncated || run.non_utf8 {
                issue("has incomplete output");
            }
            if run.stdout != base.stdout {
                issue("stdout differs");
            }
            if !same_state(run) {
                issue("checked state differs");
            }
            if !same_runtime(run) {
                issue("runtime or environment differs");
            }
            if trace
                && (run.observations != base.observations
                    || run.trace_overflow != base.trace_overflow)
            {
                issue("operation sequence differs");
            }
        };
        compare(&base, "baseline", false);
        if let Some(run) = &control {
            compare(run, "control", false);
        }
        if base.clean() {
            for number in 3..=opts.verification.baselines() {
                let run = execute(&source, &key, &opts, &checks, Phase::Trace)?;
                compare(&run, &format!("clean run {number}"), true);
                additional_baselines.push(run);
            }
        }
        let stable = baseline_issues.is_empty();
        let mut matches = None;
        let mut jobs: Vec<(String, Fault)> = vec![];
        let (plan, available) = if let Some((old, id)) = previous {
            matches = Some(
                stable
                    && old.stable
                    && old.schema >= 3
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
        ensure!(
            jobs.len() * opts.verification.trials() <= 512,
            "suite exceeds 512 trials. Reduce --max or --repeat"
        );
        if base.clean() {
            for (id, fault) in jobs {
                let mut trials = Vec::new();
                for number in 1..=opts.verification.trials() {
                    let mut run = execute(&source, &key, &opts, &checks, Phase::Experiment(&fault))
                        .with_context(|| format!("experiment {id}, trial {number}"))?;
                    run.state.compare(&base.state, &fault);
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
                    trials.push(Trial {
                        number,
                        verdict,
                        reason: reason.into(),
                        run,
                    });
                }
                cases.push(Case::aggregate(id, fault, &base, trials));
            }
        }
        let mut session = Self {
            started_ms,
            suite_id,
            verification_history: vec![],
            // Older readers must not silently skip a new verification contract.
            schema: if !opts.isolation.inactive() {
                5
            } else if opts.verification.state_checks()
                || opts.verification.config_sha256.is_some()
                || opts.verification.repeat.is_some()
                || opts.verification.baseline_runs.is_some()
            {
                4
            } else {
                3
            },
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
            additional_baselines,
            baseline_issues,
            stable,
            baseline_matches: matches,
            available,
            plan,
            cases,
        };
        session.summarize();
        if mode == "verify" {
            // Persist the index and the latest result in one atomic write.
            let mut history = session.history(store)?;
            history.push(VerificationRecord {
                started_ms,
                baseline_matches: matches == Some(true),
                summary: session.summary.clone(),
                outcomes: session
                    .cases
                    .iter()
                    .map(|c| (c.id.clone(), c.verdict))
                    .collect(),
            });
            history.drain(..history.len().saturating_sub(50));
            session.verification_history = history;
        }
        Ok(session)
    }

    fn summarize(&mut self) {
        let mut result = Summary::default();
        for case in &self.cases {
            if self.options.verification.trials() > 1 {
                result.trials += case.other_trials.len() + 1;
            }
            result.mixed_cases += usize::from(case.mixed_outcomes);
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
        let data = serde_json::to_vec_pretty(self)?;
        ensure!(
            data.len() <= 64 * 1024 * 1024,
            "report exceeds 64 MiB. Reduce --max, --watch or --repeat"
        );
        store.write(filename, &data)
    }
}
