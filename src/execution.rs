use crate::adapter::Journal;
use crate::checks::{Assertion, Checks};
use crate::isolation::Sandbox;
use crate::plan::{Fault, Kind, Options, Site};
use crate::workspace::{Snapshot, file_inside};
use anyhow::{Context, Result, ensure};
use hmac::{Hmac, Mac};
use serde::{Deserialize, Serialize};
use sha2::Sha256;
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::process::Command;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Delivery {
    Baseline,
    Injected,
    ConditionApplied,
    Missed,
    DelayStarted,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Run {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub isolation: Option<crate::isolation::Evidence>,
    #[serde(default)]
    pub state: crate::state::State,
    pub exit_code: Option<i32>,
    pub signal: Option<i32>,
    pub timed_out: bool,
    pub duration_ms: u64,
    pub stdout: String,
    pub stderr: String,
    pub truncated: bool,
    pub non_utf8: bool,
    pub exceptions: Vec<String>,
    pub json_errors: BTreeMap<String, String>,
    pub json_sha256: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub json_text: BTreeMap<String, String>,
    #[serde(default)]
    pub json_value_sha256: BTreeMap<String, String>,
    #[serde(default)]
    pub assertion: Option<Assertion>,
    #[serde(default)]
    pub runtime: Option<String>,
    #[serde(default)]
    pub environment_hmac_sha256: String,
    pub adapter_ready: bool,
    pub delivery: Delivery,
    pub trace_overflow: bool,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub observations: Vec<Site>,
}

impl Run {
    pub fn clean(&self) -> bool {
        self.exit_code == Some(0)
            && !self.timed_out
            && self.exceptions.is_empty()
            && self.json_errors.is_empty()
            && self.state.clean()
            && matches!(self.assertion, None | Some(Assertion::Passed))
            && self.adapter_ready
    }
    pub fn crash(&self) -> bool {
        // Common Windows exception statuses. An arbitrary negative exit
        // (e.g. exit(-1)) is not sufficient evidence of a fault.
        self.signal.is_some()
            || self.exit_code.is_some_and(|n| {
                matches!(
                    n as u32,
                    0xc0000005
                        | 0xc000001d
                        | 0xc0000094
                        | 0xc00000fd
                        | 0xc0000374
                        | 0xc0000409
                        | 0x80000003
                )
            })
    }
}

pub fn prepare_command(
    args: &[String],
    env: &[String],
    work: &Path,
    home: &Path,
) -> Result<Command> {
    let exe = Path::new(&args[0]);
    let program = if !exe.is_absolute() && exe.components().count() > 1 {
        file_inside(work, &args[0])?
    } else {
        exe.to_owned()
    };
    // Some Linux distributions install only python3. Avoid Windows Store aliases.
    let program = if exe.components().count() == 1
        && matches!(
            args[0].as_str(),
            "python" | "python3" | "python.exe" | "python3.exe"
        ) {
        let name = args[0].trim_end_matches(".exe");
        crate::find_program(name)
            .or_else(|| if args[0]=="python" {crate::find_program("python3")} else {None})
            .context("Python not found. Install CPython 3.11–3.15 on PATH or specify its absolute path. Run fail-anything doctor")?
    } else {
        program
    };
    let mut cmd = if matches!(args[0].as_str(), "tsx" | "npm" | "node" | "nodejs") {
        let name = &args[0];
        let local_tsx = (name == "tsx")
            .then(|| file_inside(work, "node_modules/tsx/dist/cli.mjs").ok())
            .flatten();
        if let Some(script) = local_tsx {
            let mut node =
                Command::new(crate::find_program("node").context("tsx requires Node.js on PATH")?);
            node.arg(script);
            node
        } else {
            Command::new(crate::find_program(name).with_context(|| {
                format!("{name} not found. Install {name} on PATH and run fail-anything doctor")
            })?)
        }
    } else {
        Command::new(program)
    };
    cmd.args(&args[1..]).current_dir(work).env_clear();
    for key in [
        "PATH",
        "SystemRoot",
        "WINDIR",
        "COMSPEC",
        "PATHEXT",
        "LANG",
        "LC_ALL",
        "TZ",
        "SYSTEMDRIVE",
    ] {
        if let Some(value) = std::env::var_os(key) {
            cmd.env(key, value);
        }
    }
    for key in env {
        cmd.env(
            key,
            std::env::var_os(key).context("missing environment variable")?,
        );
    }
    for key in [
        "HOME",
        "USERPROFILE",
        "APPDATA",
        "LOCALAPPDATA",
        "TMP",
        "TEMP",
        "TMPDIR",
        "XDG_CONFIG_HOME",
        "XDG_CACHE_HOME",
    ] {
        cmd.env(key, home);
    }
    cmd.env("PWD", work)
        .env("PYTHONDONTWRITEBYTECODE", "1")
        .env("PYTHONNOUSERSITE", "1")
        .env("PYTHONUTF8", "1")
        .env("PYTHONUNBUFFERED", "1")
        .env("PYTHONHASHSEED", "0");
    Ok(cmd)
}

pub enum Phase<'a> {
    Control,
    Trace,
    Experiment(&'a Fault),
}

pub fn execute(
    snapshot: &Snapshot,
    environment_key: &[u8; 32],
    opts: &Options,
    checks: &Checks,
    phase: Phase<'_>,
) -> Result<Run> {
    let fault = match phase {
        Phase::Experiment(f) => Some(f),
        _ => None,
    };
    let dir = tempfile::tempdir()?;
    let work = dir.path().join("project");
    let home = dir.path().join("home");
    fs::create_dir(&home)?;
    snapshot.populate(&work)?;
    let mut cmd = prepare_command(&opts.command, &opts.env, &work, &home)?;
    // Fingerprint the effective inherited environment before applying faults.
    // Temporary paths vary on every run and must not enter this digest.
    let mut hash = Hmac::<Sha256>::new_from_slice(environment_key)
        .map_err(|_| anyhow::anyhow!("invalid environment key"))?;
    for (name, value) in cmd.get_envs() {
        if let Some(value) = value
            && value != work
            && value != home
        {
            hash.update(name.as_encoded_bytes());
            hash.update(&[0]);
            hash.update(value.as_encoded_bytes());
            hash.update(&[0]);
        }
    }
    let mut memory = None;
    let mut delivery = Delivery::Baseline;
    if let Some(f) = fault {
        delivery = Delivery::Missed;
        if f.condition() {
            match f.kind {
                Kind::Without => {
                    if let Ok(path) = file_inside(&work, &f.site.target) {
                        fs::remove_file(&path)?;
                        ensure!(!path.try_exists()?, "file removal did not take effect");
                        delivery = Delivery::ConditionApplied;
                    }
                }
                Kind::Unset => {
                    if opts.env.contains(&f.site.target) {
                        cmd.env_remove(&f.site.target);
                        delivery = Delivery::ConditionApplied;
                    }
                }
                Kind::Memory => {
                    memory = Some(f.value.context("missing memory limit")?);
                    delivery = Delivery::ConditionApplied;
                }
                _ => anyhow::bail!("unknown process condition"),
            }
        }
    }

    let journal = Journal::attach(&mut cmd, dir.path(), opts, &phase)?;
    if !opts.isolation.inactive() {
        checks.stage(dir.path())?;
    }
    let sandbox = Sandbox::prepare(dir.path(), &opts.isolation)?;
    let out = sandbox.run(&mut cmd, opts.timeout_ms, memory)
        .with_context(|| format!("could not execute {:?}. Check PATH and execute permissions or supply an absolute executable path", opts.command[0]))?;
    #[cfg(unix)]
    let signal = std::os::unix::process::ExitStatusExt::signal(&out.status);
    #[cfg(windows)]
    let signal = None;
    // Normalize only the random directory assigned to this execution.
    let normalize = |s: String| s.replace(dir.path().to_string_lossy().as_ref(), "<temp>");
    let mut run = Run {
        isolation: sandbox.evidence,
        state: crate::state::State::capture(&work, opts),
        exit_code: out.status.code(),
        signal,
        timed_out: out.timeout,
        duration_ms: out.elapsed,
        stdout: normalize(out.stdout),
        stderr: normalize(out.stderr),
        truncated: out.truncated,
        non_utf8: out.non_utf8,
        exceptions: vec![],
        json_errors: BTreeMap::new(),
        json_sha256: BTreeMap::new(),
        json_text: BTreeMap::new(),
        json_value_sha256: BTreeMap::new(),
        assertion: None,
        runtime: None,
        environment_hmac_sha256: format!("{:x}", hash.finalize().into_bytes()),
        adapter_ready: journal.is_none(),
        delivery,
        observations: vec![],
        trace_overflow: false,
    };
    if let Some(journal) = journal {
        journal.collect(fault, &mut run)?;
    }
    checks.evaluate(&work, &home, opts, &mut run, &sandbox)?;
    Ok(run)
}
