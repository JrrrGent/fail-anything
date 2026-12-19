use crate::plan::{Fault, Kind, Options, Site};
use crate::process;
use crate::workspace::{self, Snapshot, file_inside};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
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

#[derive(Deserialize)]
struct Event {
    event: String,
    site: Option<Site>,
    fault: Option<Fault>,
    detail: Option<String>,
}

fn read_trace(journal: &Path, fault: Option<&Fault>, run: &mut Run) -> Result<()> {
    for line in workspace::read_bounded(journal, 8 * 1024 * 1024)?.split(|&b| b == b'\n') {
        if line.is_empty() {
            continue;
        }
        let item: Event = serde_json::from_slice(line).context("incomplete adapter journal")?;
        match item.event.as_str() {
            "ready" => run.adapter_ready = true,
            "observed" if fault.is_none() => run
                .observations
                .push(item.site.context("missing operation")?),
            "injected" if fault.is_some() && item.fault.as_ref() == fault => {
                run.delivery = Delivery::Injected
            }
            "delay_started" if fault.is_some() && item.fault.as_ref() == fault => {
                run.delivery = Delivery::DelayStarted
            }
            "overflow" => run.trace_overflow = true,
            "uncaught" => run
                .exceptions
                .push(item.detail.context("missing exception type")?),
            _ => (),
        }
    }
    Ok(())
}

fn prepare_command(opts: &Options, work: &Path, home: &Path) -> Result<Command> {
    let exe = Path::new(&opts.command[0]);
    let program = if !exe.is_absolute() && exe.components().count() > 1 {
        file_inside(work, &opts.command[0])?
    } else {
        exe.to_owned()
    };
    // Prefer a real Python installation over a Windows Store alias on PATH.
    // Launchers in an explicitly selected virtual environment keep priority.
    #[cfg(windows)]
    let program = if exe.components().count() == 1
        && (opts.command[0].to_ascii_lowercase().starts_with("python")
            || opts.command[0].eq_ignore_ascii_case("py"))
    {
        let name = if opts.command[0].to_lowercase().ends_with(".exe") {
            opts.command[0].clone()
        } else {
            format!("{}.exe", opts.command[0])
        };
        std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default())
            .filter(|p| p.is_absolute() && !p.ends_with("WindowsApps"))
            .map(|p| p.join(&name))
            .find(|p| p.is_file())
            .unwrap_or(program)
    } else {
        program
    };
    let mut cmd = Command::new(program);
    cmd.args(&opts.command[1..]).current_dir(work).env_clear();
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
    for key in &opts.env {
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

pub fn execute(snapshot: &Snapshot, opts: &Options, phase: Phase<'_>) -> Result<Run> {
    let fault = match phase {
        Phase::Experiment(f) => Some(f),
        _ => None,
    };
    let dir = tempfile::tempdir()?;
    let work = dir.path().join("project");
    let home = dir.path().join("home");
    fs::create_dir(&home)?;
    snapshot.populate(&work)?;
    let mut cmd = prepare_command(opts, &work, &home)?;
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

    let journal = dir.path().join("events.jsonl");
    if opts.python() {
        let adapter = dir.path().join("instrumentation");
        fs::create_dir(&adapter)?;
        fs::write(
            adapter.join("sitecustomize.py"),
            include_str!("../adapters/sitecustomize.py"),
        )?;
        fs::write(&journal, [])?;
        cmd.env("PYTHONPATH", adapter)
            .env("FAIL_ANYTHING_JOURNAL", &journal)
            .env("FAIL_ANYTHING_KEYS", serde_json::to_string(&opts.env)?)
            .env(
                "FAIL_ANYTHING_FAULT",
                match fault {
                    Some(f) => serde_json::to_string(f)?,
                    None if matches!(phase, Phase::Control) => r#"{"control":true}"#.into(),
                    None => "{}".into(),
                },
            );
    }
    let out = process::run(&mut cmd, opts.timeout_ms, memory)
        .with_context(|| format!("could not execute {:?}", opts.command[0]))?;
    #[cfg(unix)]
    let signal = std::os::unix::process::ExitStatusExt::signal(&out.status);
    #[cfg(windows)]
    let signal = None;
    // Normalize only the random directory assigned to this execution.
    let normalize = |s: String| s.replace(dir.path().to_string_lossy().as_ref(), "<temp>");
    let mut run = Run {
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
        adapter_ready: !opts.python(),
        delivery,
        observations: vec![],
        trace_overflow: false,
    };
    if opts.python() {
        read_trace(&journal, fault, &mut run)?;
    }
    for name in &opts.check_json {
        let checked = (|| -> Result<String> {
            let path = file_inside(&work, name)?;
            let bytes = workspace::read_bounded(&path, 8 * 1024 * 1024)?;
            let _: serde_json::Value = serde_json::from_slice(&bytes)?;
            Ok(format!("{:x}", Sha256::digest(&bytes)))
        })();
        match checked {
            Ok(hash) => {
                run.json_sha256.insert(name.clone(), hash);
            }
            Err(e) => {
                run.json_errors.insert(name.clone(), e.to_string());
            }
        }
    }
    Ok(run)
}
