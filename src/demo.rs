use crate::{
    Action, Cli,
    execution::Delivery,
    session::{Session, Verdict},
    workspace::Store,
};
use anyhow::{Context, Result, ensure};
use clap::Parser;
use serde_json::json;
use std::{
    fs,
    io::{ErrorKind, Write},
};

// A small native workload so a standalone installation needs no interpreter.
// Never overwrite a pre-existing output, even if invoked outside the demo.
pub fn worker() -> Result<i32> {
    let orders = match fs::read("orders.json") {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == ErrorKind::NotFound => {
            if fs::read_to_string("policy.txt")?.trim() == "backup" {
                fs::read("backup.json")?
            } else {
                b"[]".to_vec()
            }
        }
        Err(e) => return Err(e.into()),
    };
    let total = serde_json::from_slice::<Vec<u64>>(&orders)?
        .into_iter()
        .sum::<u64>();
    let mut output = fs::File::create_new("total.json")?;
    write!(output, "{total}")?;
    println!("{total}");
    Ok(0)
}

fn measured(session: &Session, expected: Verdict) -> Result<&str> {
    let case = session.cases.first().context("missing demo experiment")?;
    ensure!(
        session.stable
            && session.baseline_matches != Some(false)
            && case.run.delivery == Delivery::ConditionApplied
            && case.run.exit_code == Some(0)
            && case.verdict == expected
            && case.state_changed == (expected == Verdict::Failed)
            && case.run.json_value_sha256.contains_key("total.json"),
        "demo did not confirm the expected outcome for {}. Run fail-anything doctor",
        session.mode
    );
    Ok(case.run.stdout.trim())
}

pub fn run(json: bool) -> Result<i32> {
    let dir = tempfile::tempdir().context("demo needs a writable temporary directory")?;
    let root = dir.path();
    let store = Store::open(root)?;
    fs::write(root.join("orders.json"), "[450, 784]")?;
    fs::copy(root.join("orders.json"), root.join("backup.json"))?;
    let policy = root.join("policy.txt");
    fs::write(&policy, "empty")?;
    let exe = std::env::current_exe()?;
    let Action::Test(opts) = Cli::try_parse_from([
        "fail-anything",
        "test",
        "--without",
        "orders.json",
        "--check-json",
        "total.json",
        "--",
        exe.to_str().context("non-UTF8 executable path")?,
        "demo-worker",
    ])?
    .action
    else {
        unreachable!()
    };
    if !json {
        println!(
            "Fail Anything   /   demo   /   disposable ledger\n\n  Test     Remove orders.json from the working copy"
        );
    }
    let test = Session::start(&store, opts, "test", None)?;
    let first = measured(&test, Verdict::Failed)?;
    let clean = test.baseline.stdout.trim();
    test.save(&store)?;
    let saved = Session::read(&store)?;
    if !json {
        println!("  Failed   total.json changed from {clean} to {first} despite exit 0");
    }
    let replay = Session::start(
        &store,
        saved.options.clone(),
        "replay",
        Some((&saved, Some(1))),
    )?;
    let again = measured(&replay, Verdict::Failed)?;
    ensure!(
        first == again
            && test.cases[0].run.json_value_sha256 == replay.cases[0].run.json_value_sha256,
        "demo failure did not reproduce"
    );
    if !json {
        println!(
            "  Replay   {} reproduced the same total of {again}",
            replay.cases[0].id
        );
        println!("  Repair   Read backup.json when the primary input is missing");
    }
    fs::write(policy, "backup")?;
    let verify = Session::start(
        &store,
        saved.options.clone(),
        "verify",
        Some((&saved, None)),
    )?;
    let repaired = measured(&verify, Verdict::Handled)?;
    ensure!(
        verify.summary.exit_code == 0 && clean == repaired,
        "demo verification incomplete"
    );
    if json {
        println!("{}", json!({"test":test,"replay":replay,"verify":verify}));
    } else {
        println!(
            "  Verified Same missing input, total restored to {repaired}\n\nTry your project   fail-anything test -- python app.py"
        );
    }
    Ok(0)
}
