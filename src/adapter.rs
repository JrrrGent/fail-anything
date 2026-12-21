//! Runtime selection, bootstrap and the shared JSON-lines evidence protocol.
use crate::{
    execution::{Delivery, Phase, Run},
    plan::{Fault, Kind, Options, Site},
    workspace,
};
use anyhow::{Context, Result, ensure};
use clap::ValueEnum;
use serde::{Deserialize, Serialize};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};

#[derive(Clone, Copy, Debug, Serialize, Deserialize, ValueEnum, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum Adapter {
    Auto,
    Python,
    Node,
    Process,
}

impl Adapter {
    pub fn resolve(self, command: &[String]) -> Self {
        if self != Self::Auto {
            return self;
        }
        let exe = Path::new(&command[0])
            .file_stem()
            .unwrap_or_default()
            .to_string_lossy()
            .to_ascii_lowercase();
        match exe.as_str() {
            "node" | "nodejs" | "tsx" => Self::Node,
            "npm"
                if matches!(
                    command.get(1).map(String::as_str),
                    Some("test" | "t" | "run" | "run-script" | "start")
                ) =>
            {
                Self::Node
            }
            "py" => Self::Python,
            name if name
                .strip_prefix("python")
                .is_some_and(|s| s.chars().all(|c| c == '.' || c.is_ascii_digit())) =>
            {
                Self::Python
            }
            _ => Self::Process,
        }
    }

    /// Keep the planner in sync with what each hook can actually deliver.
    pub fn kinds(self, op: &str) -> &'static [Kind] {
        use Kind::*;
        match (self, op) {
            (Self::Process | Self::Auto, _) => &[],
            (_, "read") => &[Missing, Denied, Delay],
            (Self::Python, "open-write") => &[Denied, Delay],
            (Self::Python, "write") => &[DiskFull, PartialWrite, InterruptWrite, Delay],
            (Self::Node, "write") => &[Denied, DiskFull, PartialWrite, InterruptWrite, Delay],
            (_, "replace") => &[ReplaceError],
            (_, "connect") => &[Reset, Timeout, Delay],
            (_, "response") => &[Http503],
            (_, "spawn") => &[MissingExecutable],
            (_, "env") => &[Unset],
            _ => &[],
        }
    }
}

pub struct Journal {
    root: PathBuf,
    adapter: Adapter,
}

impl Journal {
    pub fn attach(
        cmd: &mut Command,
        dir: &Path,
        opts: &Options,
        phase: &Phase<'_>,
    ) -> Result<Option<Self>> {
        let adapter = opts.runtime();
        if adapter == Adapter::Process {
            return Ok(None);
        }
        let folder = dir.join("instrumentation");
        fs::create_dir(&folder)?;
        fs::create_dir(dir.join("events"))?;
        let path = dir.join("events/events.jsonl");
        fs::write(&path, [])?;
        let fault = match phase {
            Phase::Control => r#"{"control":true}"#.into(),
            Phase::Trace => "{}".into(),
            Phase::Experiment(f) => serde_json::to_string(f)?,
        };
        cmd.env("FAIL_ANYTHING_JOURNAL", &path)
            .env("FAIL_ANYTHING_KEYS", serde_json::to_string(&opts.env)?)
            .env("FAIL_ANYTHING_FAULT", fault);
        match adapter {
            Adapter::Python => {
                fs::write(
                    folder.join("sitecustomize.py"),
                    include_str!("../adapters/sitecustomize.py"),
                )?;
                cmd.env("PYTHONPATH", folder);
            }
            Adapter::Node => {
                let script = folder.join("preload.cjs");
                fs::write(&script, include_str!("../adapters/node.cjs"))?;
                let quoted =
                    serde_json::to_string(script.to_str().context("non-UTF8 Node adapter path")?)?;
                // AppContainer cannot lstat the drive root during Node's realpath
                // walk. The snapshot already rejects symbolic links.
                let flags = if cfg!(windows) && !opts.isolation.inactive() {
                    "--preserve-symlinks --preserve-symlinks-main "
                } else {
                    ""
                };
                cmd.env("NODE_OPTIONS", format!("{flags}--require={quoted}"));
            }
            _ => unreachable!(),
        }
        Ok(Some(Self {
            root: dir.to_owned(),
            adapter,
        }))
    }
}

#[derive(Deserialize)]
#[serde(tag = "event", rename_all = "snake_case")]
enum Event {
    Ready {
        protocol: u32,
        adapter: Adapter,
        detail: String,
    },
    Observed {
        site: Site,
    },
    DelayStarted {
        fault: Fault,
    },
    Injected {
        fault: Fault,
    },
    Overflow,
    Uncaught {
        detail: String,
    },
    Multiple,
}

#[derive(Default)]
struct Evidence {
    runtime: Option<String>,
    observations: Vec<Site>,
    overflow: bool,
    exceptions: Vec<String>,
    delivery: Option<Delivery>,
}

impl Journal {
    pub fn collect(&self, fault: Option<&Fault>, run: &mut Run) -> Result<()> {
        let path = workspace::file_inside(&self.root, "events/events.jsonl")?;
        let bytes = workspace::read_bounded(&path, 8 * 1024 * 1024)?;
        let evidence = self.adapter.parse(&bytes, fault)?;
        run.adapter_ready = evidence.runtime.is_some();
        run.runtime = evidence.runtime;
        run.observations = evidence.observations;
        run.exceptions = evidence.exceptions;
        run.trace_overflow = evidence.overflow;
        if let Some(delivery) = evidence.delivery {
            run.delivery = delivery;
        }
        Ok(())
    }
}

impl Adapter {
    fn parse(self, bytes: &[u8], expected: Option<&Fault>) -> Result<Evidence> {
        let mut result = Evidence::default();
        let mut matched = false;
        for line in bytes.split(|&b| b == b'\n').filter(|line| !line.is_empty()) {
            let item: Event = serde_json::from_slice(line).context("invalid adapter journal")?;
            match item {
                Event::Multiple => anyhow::bail!(
                    "multiple Node entry points. Run one script at a time or use --adapter process"
                ),
                Event::Ready {
                    protocol,
                    adapter,
                    detail,
                } => {
                    ensure!(
                        result.runtime.is_none(),
                        "multiple instrumented processes in one run"
                    );
                    ensure!(
                        protocol == 1 && adapter == self && !detail.is_empty(),
                        "incompatible adapter handshake"
                    );
                    result.runtime = Some(detail);
                }
                Event::Observed { site } => {
                    let kinds = self.kinds(&site.op);
                    ensure!(
                        result.runtime.is_some() && site.occurrence > 0 && !kinds.is_empty(),
                        "invalid observed operation"
                    );
                    if let Some(f) = expected {
                        matched |= site == f.site && kinds.contains(&f.kind);
                    } else {
                        result.observations.push(site);
                    }
                }
                // A receipt alone is insufficient. The same process must first
                // observe the scheduled site, and delays must actually finish.
                Event::DelayStarted { fault }
                    if matched && expected == Some(&fault) && fault.kind == Kind::Delay =>
                {
                    result.delivery = Some(Delivery::DelayStarted);
                }
                Event::Injected { fault }
                    if matched
                        && expected == Some(&fault)
                        && (fault.kind != Kind::Delay
                            || result.delivery == Some(Delivery::DelayStarted)) =>
                {
                    result.delivery = Some(Delivery::Injected);
                }
                Event::DelayStarted { .. } | Event::Injected { .. } => (),
                Event::Overflow => result.overflow = true,
                Event::Uncaught { detail } => result.exceptions.push(detail),
            }
        }
        Ok(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn auto_selection_respects_overrides_and_does_not_instrument_package_installers() {
        for (command, expected) in [
            ("python3.14 -m app", Adapter::Python),
            ("py.exe app.py", Adapter::Python),
            ("node.exe app.cjs", Adapter::Node),
            ("nodejs app.mjs", Adapter::Node),
            ("tsx.cmd app.ts", Adapter::Node),
            ("npm.cmd run build", Adapter::Node),
            ("npm install", Adapter::Process),
            ("runner app.ts", Adapter::Process),
        ] {
            let args = command
                .split_whitespace()
                .map(str::to_owned)
                .collect::<Vec<_>>();
            assert_eq!(Adapter::Auto.resolve(&args), expected);
            assert_eq!(Adapter::Process.resolve(&args), Adapter::Process);
        }
    }

    #[test]
    fn refuses_wrong_protocol_adapter_and_multiple_owners() {
        for input in [
            r#"{"event":"ready","protocol":2,"adapter":"node","detail":"v1"}"#,
            r#"{"event":"ready","protocol":1,"adapter":"python","detail":"v1"}"#,
            r#"{"event":"multiple"}"#,
            r#"{"event":"observed","site":{"op":"write","target":"file","occurrence":1}}"#,
            r#"{"event":"ready""#,
        ] {
            assert!(Adapter::Node.parse(input.as_bytes(), None).is_err());
        }
    }

    #[test]
    fn delivery_needs_an_observation_and_exact_completion() {
        let fault = Fault {
            kind: Kind::Delay,
            site: Site {
                op: "read".into(),
                target: "input".into(),
                occurrence: 1,
            },
            value: Some(50),
        };
        let ready = json!({"event":"ready","protocol":1,"adapter":"node","detail":"node v24"});
        let seen = json!({"event":"observed","site":fault.site});
        let started = json!({"event":"delay_started","fault":fault});
        let done = json!({"event":"injected","fault":fault});
        let parse = |events: &[&serde_json::Value]| {
            let text = events
                .iter()
                .map(|e| e.to_string())
                .collect::<Vec<_>>()
                .join("\n");
            Adapter::Node
                .parse(text.as_bytes(), Some(&fault))
                .unwrap()
                .delivery
        };
        assert_eq!(parse(&[&ready, &started, &done]), None);
        assert_eq!(parse(&[&ready, &seen, &done]), None);
        let mut other = done.clone();
        other["fault"]["site"]["occurrence"] = json!(2);
        assert_eq!(
            parse(&[&ready, &seen, &started, &other]),
            Some(Delivery::DelayStarted)
        );
        assert_eq!(
            parse(&[&ready, &seen, &started, &done]),
            Some(Delivery::Injected)
        );
    }
}
