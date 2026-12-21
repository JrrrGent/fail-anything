//! Exports read saved evidence only. No target execution, browser or server.
mod html;
mod junit;

use crate::{Cli, report, session::Session, workspace::Store};
use anyhow::{Context, Result, ensure};
use clap::{Args, ValueEnum};
use std::path::Path;

#[derive(Clone, Copy, Default, PartialEq, Eq, ValueEnum)]
enum Source {
    #[default]
    Test,
    Verify,
    Replay,
    BaselineError,
}

#[derive(Args, Default)]
pub struct Options {
    /// Write a self-contained .fail-anything/report.html
    #[arg(long)]
    html: bool,
    /// Write .fail-anything/junit.xml for CI
    #[arg(long)]
    junit: bool,
    /// Write a counts-only .fail-anything/summary.md for GitHub Actions
    #[arg(long)]
    github_summary: bool,
    /// Choose a saved result. Replay and verification must belong to this suite
    #[arg(long, value_enum, default_value = "test")]
    source: Source,
}

fn load(store: &Store, source: Source) -> Result<Session> {
    let (name, mode) = match source {
        Source::Test => return Session::read(store),
        Source::BaselineError => ("baseline-error.json", "test"),
        Source::Verify => ("verify.json", "verify"),
        Source::Replay => ("replay.json", "replay"),
    };
    let saved =
        Session::read_result(store, name, mode).with_context(|| format!("cannot load {name}"))?;
    if source != Source::BaselineError {
        ensure!(
            saved.suite_id == Session::read(store)?.suite_id,
            "{name} belongs to a different suite or lacks a suite ID. Run {mode} again"
        );
    }
    Ok(saved)
}

// Never turn arbitrary data from a report into a shell command.
fn replay(id: &str, cwd: &Path) -> Option<String> {
    let number = id.parse::<usize>().ok()?;
    if !(1..=256).contains(&number)
        || cwd
            .as_os_str()
            .to_string_lossy()
            .chars()
            .any(char::is_control)
    {
        return None;
    }
    Some(format!(
        "fail-anything replay {number:03} --verbose{}",
        report::cwd_arg(cwd)
    ))
}

pub fn report(store: &Store, opts: &Options, cli: &Cli) -> Result<i32> {
    let s = load(store, opts.source)?;
    if opts.html {
        let history = s.history(store)?;
        let document = html::render(&s, &history, cli)?;
        store.write("report.html", document.as_bytes())?;
    }
    if opts.junit {
        let xml = junit::render(&s, cli)?;
        store.write("junit.xml", xml.as_bytes())?;
    }
    if opts.github_summary {
        let summary = github_summary(&s);
        store.write("summary.md", summary.as_bytes())?;
    }
    if cli.json {
        println!("{}", serde_json::to_string_pretty(&s)?);
    } else if !opts.html && !opts.junit && !opts.github_summary {
        print!("{}", report::render(&s, cli.verbose, &cli.cwd));
    } else {
        for (requested, name) in [
            (opts.html, "report.html"),
            (opts.junit, "junit.xml"),
            (opts.github_summary, "summary.md"),
        ] {
            if requested {
                println!(
                    "Saved  {}",
                    cli.cwd.join(".fail-anything").join(name).display()
                );
            }
        }
        if cli.verbose && (opts.html || opts.junit) {
            println!("Includes captured output. Review it before sharing.");
        }
    }
    Ok(0)
}

// Keep application output, paths and other untrusted text out of Markdown.
fn github_summary(s: &Session) -> String {
    use crate::execution::Delivery;
    let mut total = 0;
    let mut injected = 0;
    let mut conditions = 0;
    for (_, _, _, run) in s.cases.iter().flat_map(|case| case.trials()) {
        total += 1;
        injected += usize::from(run.delivery == Delivery::Injected);
        conditions += usize::from(run.delivery == Delivery::ConditionApplied);
    }
    let status = match s.summary.exit_code {
        0 => "All cases handled",
        1 => "Failures observed",
        2 => "Invalid baseline",
        _ => "Inconclusive",
    };
    format!(
        "## Fail Anything · {status}\n\n| Cases | Failed | Handled | Inconclusive | Trials | Confirmed injections | Conditions applied |\n| ---: | ---: | ---: | ---: | ---: | ---: | ---: |\n| {} | {} | {} | {} | {total} | {injected} | {conditions} |\n\n",
        s.cases.len(),
        s.summary.failed,
        s.summary.handled,
        s.summary.inconclusive
    )
}
