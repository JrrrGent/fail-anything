use crate::{
    Cli,
    execution::{Delivery, Run},
    session::{Session, Verdict},
};
use anyhow::Result;
use std::fmt::Write;

// XML 1.0 disallows most control bytes, including terminal escape sequences.
fn xml(text: &str) -> String {
    let mut out = String::new();
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            '\n' | '\t' | '\r' => out.push(c),
            '\u{0}'..='\u{1f}' | '\u{fffe}' | '\u{ffff}' => out.push('\u{fffd}'),
            _ => out.push(c),
        }
    }
    out
}

fn describe(out: &mut String, run: &Run, verbose: bool) -> Result<()> {
    writeln!(
        out,
        "{:?}, {} ms, exit {:?}, signal {:?}, timeout {}",
        run.delivery, run.duration_ms, run.exit_code, run.signal, run.timed_out
    )?;
    for error in &run.exceptions {
        writeln!(out, "Exception {error}")?;
    }
    for (name, reason) in &run.json_errors {
        writeln!(out, "JSON {name}  {reason}")?;
    }
    for (name, status) in &run.state.sqlite {
        writeln!(out, "SQLite {name}  {status}")?;
    }
    if let Some(result) = &run.assertion {
        writeln!(out, "Assertion {result:?}")?;
    }
    crate::report::state_details(out, run);
    if verbose {
        writeln!(out, "stdout\n{}\nstderr\n{}", run.stdout, run.stderr)?;
    }
    Ok(())
}

pub fn render(s: &Session, cli: &Cli) -> Result<String> {
    let baseline_error = !s.baseline.clean();
    let empty = s.cases.is_empty();
    let mut body = String::new();
    let mut elapsed = 0u128;
    let mut injected = 0;
    let mut applied = 0;
    if empty {
        let mut detail = String::new();
        describe(&mut detail, &s.baseline, cli.verbose)?;
        let (tag, message) = if baseline_error {
            ("error", "Invalid baseline")
        } else {
            ("skipped", "No matching experiments")
        };
        elapsed = u128::from(s.baseline.duration_ms);
        writeln!(
            body,
            r#"  <testcase classname="fail_anything" name="Baseline" time="{:.3}"><{tag} message="{message}">{}</{tag}></testcase>"#,
            elapsed as f64 / 1000.,
            xml(&detail)
        )?;
    }
    for case in &s.cases {
        let mut detail = String::new();
        let mut duration = 0u128;
        for (number, verdict, reason, run) in case.trials() {
            duration += u128::from(run.duration_ms);
            injected += usize::from(run.delivery == Delivery::Injected);
            applied += usize::from(run.delivery == Delivery::ConditionApplied);
            writeln!(detail, "Trial {number} {verdict:?}  {reason}")?;
            describe(&mut detail, run, cli.verbose)?;
        }
        if let Some(command) = super::replay(&case.id, &cli.cwd) {
            writeln!(detail, "{command}")?;
        }
        elapsed += duration;
        let site = &case.fault.site;
        let name = format!(
            "{} {} {} {} #{}",
            case.id,
            case.fault.kind.label(),
            site.op,
            site.target,
            site.occurrence
        );
        writeln!(
            body,
            r#"  <testcase classname="fail_anything" name="{}" time="{:.3}">"#,
            xml(&name),
            duration as f64 / 1000.
        )?;
        let tag = match case.verdict {
            Verdict::Failed => "failure",
            Verdict::Inconclusive => "skipped",
            Verdict::Handled => "system-out",
        };
        let why = if case.verdict == Verdict::Handled {
            String::new()
        } else {
            format!(r#" message="{}""#, xml(&case.reason))
        };
        writeln!(
            body,
            "    <{tag}{why}>{}</{tag}>\n  </testcase>",
            xml(&detail)
        )?;
    }
    Ok(format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<testsuite name="Fail Anything" tests="{}" failures="{}" errors="{}" skipped="{}" time="{:.3}">
  <properties>
    <property name="mode" value="{}"/>
    <property name="injections" value="{injected}"/>
    <property name="conditions_applied" value="{applied}"/>
    <property name="exit_code" value="{}"/>
  </properties>
{body}</testsuite>
"#,
        s.cases.len().max(1),
        s.summary.failed,
        usize::from(baseline_error),
        s.summary.inconclusive + usize::from(empty && !baseline_error),
        elapsed as f64 / 1000.,
        xml(&s.mode),
        s.summary.exit_code
    ))
}
