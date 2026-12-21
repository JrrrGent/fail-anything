use crate::{Action, Agent, Cli, Session, Store, Verdict};
use anyhow::{Context, Result, ensure};
use clap::Parser;
use console::{Key, Term, style};
use std::path::Path;

const ITEMS: [&str; 8] = [
    "Run fault-injection tests",
    "View previous results",
    "Replay a failure",
    "Repair with a coding agent",
    "Verify repairs",
    "Run diagnostics",
    "Try the disposable demo",
    "Exit",
];

fn prompt(term: &Term, label: &str) -> Result<String> {
    term.write_str(label)?;
    Ok(term.read_line()?.trim().to_owned())
}

fn choose(term: &Term, selected: &mut usize) -> Result<usize> {
    loop {
        for (i, item) in ITEMS.iter().enumerate() {
            let line = format!(
                "  {}  {}  {item}",
                if i == *selected { ">" } else { " " },
                i + 1
            );
            if i == *selected {
                term.write_line(&style(line).cyan().bold().to_string())?;
            } else {
                term.write_line(&line)?;
            }
        }
        let key = term.read_key_raw()?;
        term.clear_last_lines(ITEMS.len())?;
        match key {
            Key::ArrowUp | Key::Char('k') => {
                *selected = (*selected + ITEMS.len() - 1) % ITEMS.len()
            }
            Key::ArrowDown | Key::Char('j') => *selected = (*selected + 1) % ITEMS.len(),
            Key::Enter => return Ok(*selected),
            Key::Char(c @ '1'..='8') => return Ok(c as usize - '1' as usize),
            Key::CtrlC | Key::Escape | Key::Char('q' | '\u{4}') => return Ok(7),
            _ => (),
        }
    }
}

fn action(term: &Term, index: usize) -> Result<Option<Action>> {
    Ok(Some(match index {
        0 => {
            term.write_line("Trusted commands only. A new suite replaces previous results.")?;
            let command = prompt(term, "Command (e.g. python app.py) > ")?;
            if command.is_empty() {
                return Ok(None);
            }
            let flags = prompt(
                term,
                "Test options (e.g. --check-json out.json), or Enter > ",
            )?;
            let split = |s: &str| {
                shlex::split(s)
                    .context("unclosed quote. Use single quotes for paths containing backslashes")
            };
            let mut args = vec!["fail-anything".to_string(), "test".to_string()];
            let flags = split(&flags)?;
            ensure!(
                !flags
                    .iter()
                    .any(|s| matches!(s.as_str(), "--" | "--cwd" | "--json")
                        || s.starts_with("--cwd=")),
                "enter test options only"
            );
            args.extend(flags);
            args.push("--".into());
            args.extend(split(&command)?);
            Cli::try_parse_from(args)?.action
        }
        1 => Action::Report(Default::default()),
        2 => {
            let session = Session::read(&Store::open(Path::new("."))?)?;
            let failed = session
                .cases
                .iter()
                .filter(|c| c.verdict == Verdict::Failed)
                .collect::<Vec<_>>();
            ensure!(
                !failed.is_empty(),
                "no saved failures. Review previous results for inconclusive cases"
            );
            for case in &failed {
                println!(
                    "  {}  {}  {:?}",
                    case.id,
                    case.fault.kind.label(),
                    case.fault.site.target
                );
            }
            let input = prompt(term, "Trusted suite only. Failure ID (blank cancels) > ")?;
            if input.is_empty() {
                return Ok(None);
            }
            let id = input.parse()?;
            ensure!(
                failed.iter().any(|c| c.id == format!("{id:03}")),
                "choose a listed ID"
            );
            Action::Replay { id }
        }
        3 => {
            let agent = match prompt(term, "Agent [1] Codex  [2] Claude Code  [Enter] cancel > ")?
                .as_str()
            {
                "1" => Agent::Codex,
                "2" => Agent::Claude,
                _ => return Ok(None),
            };
            let launch = prompt(
                term,
                "Launch in this project with normal permissions? [y/N, brief only] > ",
            )?
            .eq_ignore_ascii_case("y");
            Action::Fix { agent, launch }
        }
        4 => Action::Verify,
        5 => Action::Doctor,
        6 => Action::Demo,
        _ => return Ok(None),
    }))
}

pub fn open() -> Result<()> {
    let term = Term::stdout();
    ensure!(term.is_term(), "terminal controls unavailable");
    let mut selected = 0;
    loop {
        println!(
            "\n  {}  /  {}\n  Arrows + Enter    1-8    q quit\n",
            style("FAIL ANYTHING").cyan().bold(),
            env!("CARGO_PKG_VERSION")
        );
        let index = choose(&term, &mut selected)?;
        if index == 7 {
            break;
        }
        selected = index;
        println!("  {}\n", ITEMS[index]);
        let result = action(&term, index).and_then(|action| {
            if let Some(action) = action {
                crate::run(Cli {
                    action,
                    cwd: ".".into(),
                    json: false,
                    verbose: index == 2,
                })?;
            }
            Ok(())
        });
        if let Err(err) = result {
            println!("{err:#}");
        }
        term.write_str("\n  Enter for menu    q quit ")?;
        if matches!(
            term.read_key_raw()?,
            Key::Char('q' | '\u{4}') | Key::CtrlC | Key::Escape
        ) {
            println!();
            break;
        }
        println!();
    }
    Ok(())
}
