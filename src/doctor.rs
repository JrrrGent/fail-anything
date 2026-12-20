use crate::{
    Action, Cli, find_program,
    session::Session,
    workspace::{self, STORE},
};
use anyhow::{Context, Result, ensure};
use clap::Parser;
use serde::Serialize;
use std::{fs, path::Path};

#[derive(Serialize)]
struct Check {
    name: &'static str,
    required: bool,
    ok: bool,
    detail: String,
}

fn workspace_check(root: &Path) -> Result<String> {
    let root = root
        .canonicalize()
        .context("choose an existing project with --cwd")?;
    fs::read_dir(&root)?;
    let reports = root.join(STORE);
    let probe = if reports.try_exists()? {
        ensure!(
            !workspace::linked(&reports.symlink_metadata()?) && reports.is_dir(),
            "unsafe .fail-anything directory"
        );
        reports
    } else {
        root.clone()
    };
    tempfile::NamedTempFile::new_in(probe)?.close()?;
    Ok(format!("read/write {}", root.display()))
}

fn python_probe() -> Result<String> {
    let dir = tempfile::tempdir()?;
    fs::write(dir.path().join("input"), "ok")?;
    let Action::Scan(opts) = Cli::try_parse_from([
        "fail-anything",
        "scan",
        "--timeout-ms",
        "4000",
        "--",
        "python",
        "-c",
        "import sys; print(sys.implementation.name,*sys.version_info[:2]); open('input').read()",
    ])?
    .action
    else {
        unreachable!()
    };
    let scan = Session::start(dir.path(), opts, "scan", None)?;
    let version = scan.baseline.stdout.trim();
    ensure!(
        scan.stable
            && scan
                .baseline
                .observations
                .iter()
                .any(|s| s.op == "read" && s.target == "input"),
        "adapter probe failed. Check Python sitecustomize and interpreter flags"
    );
    let minor = version
        .strip_prefix("cpython 3 ")
        .and_then(|v| v.parse::<u8>().ok());
    ensure!(
        minor.is_some_and(|m| (11..=15).contains(&m)),
        "{version} outside tested CPython 3.11–3.15 range"
    );
    Ok(format!(
        "{} / confirmed file tracing",
        scan.baseline
            .runtime
            .context("missing runtime version")?
            .split(" (")
            .next()
            .unwrap_or(version)
    ))
}

pub fn run(root: &Path, json: bool) -> Result<i32> {
    let mut checks = vec![];
    let mut check = |name, required, result: Result<String>| {
        checks.push(Check {
            name,
            required,
            ok: result.is_ok(),
            detail: result.unwrap_or_else(|e| format!("{e:#}")),
        });
    };
    let platform = format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH);
    let exe = std::env::current_exe()?;
    check(
        "Platform",
        true,
        if cfg!(any(windows, target_os = "linux")) {
            Ok(format!(
                "{} / {}",
                platform,
                if cfg!(target_arch = "x86_64") {
                    "supported"
                } else {
                    "source build, untested architecture"
                }
            ))
        } else {
            Err(anyhow::anyhow!("unsupported platform {platform}"))
        },
    );
    check(
        "Workspace",
        true,
        workspace_check(root).context("check --cwd and .fail-anything permissions"),
    );
    check(
        "Temporary files",
        true,
        (|| {
            let temp = tempfile::tempdir()?;
            ensure!(
                !temp
                    .path()
                    .canonicalize()?
                    .starts_with(root.canonicalize()?),
                "temporary directory inside project. Set TEMP or TMPDIR outside it"
            );
            temp.close()?;
            Ok("writable".into())
        })()
        .context("check TEMP or TMPDIR"),
    );
    check(
        "CLI on PATH",
        false,
        (|| {
            let found = find_program("fail-anything")
                .context("add the install directory to PATH or use the full executable path")?;
            if found.canonicalize()? != exe.canonicalize()? {
                return Ok(format!(
                    "{} (different path or launcher, check --version)",
                    found.display()
                ));
            }
            Ok(found.display().to_string())
        })(),
    );
    let python = python_probe();
    let traced = python.is_ok();
    check("Python adapter", false, python);
    for (name, program) in [
        ("Node.js (process mode)", "node"),
        ("Codex", "codex"),
        ("Claude Code", "claude"),
    ] {
        check(
            name,
            false,
            find_program(program)
                .map(|p| p.display().to_string())
                .context("not found on PATH"),
        );
    }
    let mut capabilities = vec![
        "Process / missing input, omitted variable, deadlines, memory limit (experimental)",
        "State / JSON equality and offline schema",
    ];
    if traced {
        capabilities.push("Python / file errors, partial and interrupted writes, replace, delay, loopback network, HTTP 503, environment, subprocess, assertions");
    }
    let ok = checks.iter().all(|c| !c.required || c.ok);
    let version = env!("CARGO_PKG_VERSION");
    if json {
        println!(
            "{}",
            serde_json::json!({"version":version,"platform":platform,"executable":exe,"checks":checks,"capabilities":capabilities,"ok":ok})
        );
    } else {
        println!(
            "Fail Anything {version}   /   {platform}\n{}",
            exe.display()
        );
        for required in [true, false] {
            println!("\n{}", if required { "Required" } else { "Optional" });
            for c in checks.iter().filter(|c| c.required == required) {
                println!(
                    "  {:<6} {:<23} {}",
                    if c.ok {
                        "ok"
                    } else if required {
                        "error"
                    } else {
                        "check"
                    },
                    c.name,
                    c.detail
                );
            }
        }
        println!("\nCapabilities\n  {}", capabilities.join("\n  "));
        println!(
            "\n{}",
            if ok {
                "Try  fail-anything demo"
            } else {
                "Resolve required errors and rerun  fail-anything doctor"
            }
        );
    }
    Ok(if ok { 0 } else { 2 })
}
