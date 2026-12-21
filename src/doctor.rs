use crate::{
    Action, Cli,
    adapter::Adapter,
    find_program,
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

fn adapter_probe(adapter: Adapter) -> Result<String> {
    let (program, flag, script) = match adapter {
        Adapter::Node => (
            "node",
            "-e",
            "require('node:fs').readFileSync('input'); console.log(process.features.typescript || 'off')",
        ),
        Adapter::Python => (
            "python",
            "-c",
            "import sys; print(sys.implementation.name,*sys.version_info[:2]); open('input').read()",
        ),
        _ => anyhow::bail!("no runtime probe for {adapter:?}"),
    };
    let dir = tempfile::tempdir()?;
    fs::write(dir.path().join("input"), "ok")?;
    let Action::Scan(opts) = Cli::try_parse_from([
        "fail-anything",
        "scan",
        "--timeout-ms",
        "4000",
        "--",
        program,
        flag,
        script,
    ])?
    .action
    else {
        unreachable!()
    };
    let scan = Session::start(&workspace::Store::open(dir.path())?, opts, "scan", None)?;
    let version = scan.baseline.stdout.trim();
    ensure!(
        scan.stable
            && scan
                .baseline
                .observations
                .iter()
                .any(|s| s.op == "read" && s.target == "input"),
        "adapter probe failed. Check runtime version and startup flags"
    );
    if adapter == Adapter::Node {
        return Ok(format!(
            "{} / confirmed file tracing / native TypeScript {version}",
            scan.baseline.runtime.context("missing Node version")?
        ));
    }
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
        if cfg!(any(windows, target_os = "linux", target_os = "macos")) {
            Ok(format!(
                "{} / {}",
                platform,
                if cfg!(all(
                    target_arch = "x86_64",
                    any(windows, target_os = "linux")
                )) {
                    "supported"
                } else {
                    "experimental platform"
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
    let python = adapter_probe(Adapter::Python);
    let traced = python.is_ok();
    check("Python adapter", false, python);
    let node = adapter_probe(Adapter::Node);
    let node_traced = node.is_ok();
    check("Node.js adapter", false, node);
    for (name, program) in [
        ("tsx", "tsx"),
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
        "Process / missing input, omitted variable, deadlines",
        "State / JSON equality and offline schema",
        "State / file changes, SQLite integrity and foreign keys, JSON invariants",
    ];
    #[cfg(not(target_os = "macos"))]
    capabilities.push("Process / memory limit (experimental)");
    #[cfg(windows)]
    capabilities.push("Sandbox / experimental AppContainer, no network capabilities, optional read-only project (requires accessible .exe)");
    #[cfg(target_os = "linux")]
    capabilities.push(if std::path::Path::new("/usr/bin/bwrap").is_file() {
        "Sandbox / experimental bubblewrap found, requires user namespaces (not probed)"
    } else {
        "Sandbox / unavailable, install bubblewrap at /usr/bin/bwrap"
    });
    if traced {
        capabilities.push("Python / file errors, partial and interrupted writes, replace, delay, loopback network, HTTP 503, environment, subprocess, assertions");
    }
    if node_traced {
        capabilities.push("Node.js / file errors, partial and interrupted writes, rename, delay, loopback HTTP and fetch, environment, subprocess");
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
