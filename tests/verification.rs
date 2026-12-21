use serde_json::{Value, json};
use std::{fs, process::Command};
use tempfile::{TempDir, tempdir};

fn fixture(code: &str) -> TempDir {
    let dir = tempdir().unwrap();
    fs::write(dir.path().join("input"), "stable").unwrap();
    fs::write(dir.path().join("app.py"), code).unwrap();
    dir
}

fn cli(dir: &TempDir) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_fail-anything"));
    cmd.current_dir(dir.path());
    cmd
}
fn run(dir: &TempDir, args: &[&str], status: i32) -> Value {
    let output = cli(dir).arg("--json").args(args).output().unwrap();
    let result: Value = serde_json::from_slice(&output.stdout)
        .unwrap_or_else(|_| panic!("{args:?}: {}", String::from_utf8_lossy(&output.stderr)));
    assert_eq!(output.status.code(), Some(status), "{args:?}: {result}");
    result
}

fn process(dir: &TempDir, opts: &[&str], status: i32) -> Value {
    let mut args = vec!["test", "--adapter", "process", "--without", "input"];
    args.extend_from_slice(opts);
    args.extend(["--", "python", "app.py"]);
    run(dir, &args, status)
}

#[test]
fn catches_creation_deletion_and_mutation_but_not_the_injected_absence() {
    let dir = fixture(
        r#"
from pathlib import Path
if not Path('input').exists():
    Path('lost').unlink()
    Path('out').write_bytes(b'\x00\xff')
    Path('extra').touch()
"#,
    );
    for name in ["lost", "out"] {
        fs::write(dir.path().join(name), "safe").unwrap();
    }
    let r = process(&dir, &["--watch", "."], 1);
    let case = &r["cases"][0];
    assert_eq!(case["state_changed"], true);
    assert_eq!(
        case["run"]["state"]["changes"],
        json!({"out":"modified","lost":"deleted","extra":"created"})
    );
    assert_eq!(fs::read(dir.path().join("lost")).unwrap(), b"safe");
    assert!(!dir.path().join("extra").exists());
    let report = cli(&dir).arg("report").output().unwrap();
    assert!(String::from_utf8_lossy(&report.stdout).contains("deleted \"lost\""));
    let clean = fixture("pass");
    process(&clean, &["--watch", "."], 0);
    // Explicit requirements still apply to the targeted file.
    process(&clean, &["--check-file", "input"], 1);
}

#[test]
fn pins_file_contract_and_replays_every_trial() {
    let dir = fixture(
        "from pathlib import Path\nPath('out').write_bytes(b'abc' if Path('input').exists() else b'xyz')",
    );
    let r = process(&dir, &["--check-file", "out", "--repeat", "3"], 1);
    assert_eq!(r["schema"], 4);
    assert_eq!(r["summary"]["trials"], 3);
    assert_eq!(r["cases"][0]["other_trials"].as_array().unwrap().len(), 2);
    assert_eq!(run(&dir, &["replay", "001"], 1)["summary"]["trials"], 3);
    fs::write(dir.path().join("app.py"), "open('out','wb').write(b'xyz')").unwrap();
    assert_eq!(run(&dir, &["verify"], 3)["baseline_matches"], false);
    fs::write(dir.path().join("app.py"), "open('out','wb').write(b'abc')").unwrap();
    let repaired = run(&dir, &["verify"], 0);
    assert_eq!(repaired["summary"]["handled"], 1);
    assert_eq!(repaired["summary"]["trials"], 3);
}

#[test]
fn sqlite_integrity_foreign_keys_and_missing_database() {
    let dir = fixture(
        r#"
import sqlite3
from pathlib import Path
for name in ['broken','foreign','lost','good']:
    db=sqlite3.connect(name)
    db.executescript('PRAGMA foreign_keys=OFF;CREATE TABLE parent(id INTEGER PRIMARY KEY); CREATE TABLE child(fk INTEGER REFERENCES parent(id));')
    if name=='foreign' and not Path('input').exists():
        db.execute('INSERT INTO child VALUES(9)')
    db.commit()
    db.close()
if not Path('input').exists():
    Path('broken').write_bytes(b'X'*512)
    Path('lost').unlink()
"#,
    );
    let r = process(
        &dir,
        &[
            "--check-sqlite",
            "broken",
            "--check-sqlite",
            "foreign",
            "--check-sqlite",
            "lost",
            "--check-sqlite",
            "good",
        ],
        1,
    );
    let case = &r["cases"][0];
    assert_eq!(case["run"]["exit_code"], 0);
    assert_eq!(
        case["run"]["state"]["sqlite"],
        json!({"broken":"invalid database image","foreign":"foreign key violation","lost":"missing database","good":"ok"})
    );
    assert_eq!(
        case["run"]["state"]["violations"].as_array().unwrap().len(),
        3
    );
    assert_eq!(r["baseline"]["state"]["sqlite"]["foreign"], "ok");
}

#[test]
fn sqlite_checks_committed_wal_and_does_not_create_a_missing_database() {
    let dir = fixture(
        r#"
import sqlite3,os
from pathlib import Path
db=sqlite3.connect('orders.db')
db.executescript('PRAGMA journal_mode=WAL; PRAGMA foreign_keys=OFF; CREATE TABLE p(id INTEGER PRIMARY KEY); CREATE TABLE c(x REFERENCES p(id));')
if not Path('input').exists():
    db.execute('INSERT INTO c VALUES(5)')
db.commit()
os._exit(0)
"#,
    );
    let r = process(&dir, &["--check-sqlite", "orders.db"], 1);
    assert_eq!(
        r["cases"][0]["run"]["state"]["sqlite"]["orders.db"],
        "foreign key violation"
    );
    let missing = fixture("pass");
    let bad = process(&missing, &["--check-sqlite", "missing.db"], 2);
    assert_eq!(
        bad["baseline"]["state"]["sqlite"]["missing.db"],
        "missing database"
    );
    assert!(bad["cases"].as_array().unwrap().is_empty());
}

#[test]
fn unreadable_database_is_inconclusive_and_preserves_a_failed_baseline() {
    let dir = fixture(
        r#"
import sqlite3
from pathlib import Path
db=sqlite3.connect('db')
db.execute('CREATE TABLE t(id)')
db.close()
if not Path('input').exists(): Path('db-journal').write_bytes(b'unresolved')
"#,
    );
    let result = process(&dir, &["--check-sqlite", "db"], 3);
    assert_eq!(
        result["cases"][0]["run"]["state"]["sqlite"]["db"],
        "inconclusive"
    );
    fs::write(dir.path().join("app.py"), "open('db','wb').close()").unwrap();
    process(&dir, &["--check-sqlite", "db"], 2);
    assert_eq!(run(&dir, &["report"], 0)["summary"]["inconclusive"], 1);
}

#[test]
fn toml_merges_with_flags_and_json_rules_are_pinned() {
    let dir = fixture(
        r#"
import json
from pathlib import Path
n=5 if Path('input').exists() else 0
Path('data.json').write_text(json.dumps({'a/b':{'count':n},'active':True,'list':[1]}))
"#,
    );
    let cfg = dir.path().join("fail-anything.toml");
    let content = r#"
repeat = 2
baseline-runs = 4
without = ["input"]
fault = ["without"]
[[invariant]]
file = "data.json"
pointer = "/a~1b/count"
min = 1
max = 7
[[invariant]]
file = "data.json"
pointer = "/active"
equals = true
[[invariant]]
file = "data.json"
pointer = "/list/0"
equals = 1
[[invariant]]
file = "data.json"
pointer = "/invalid"
exists = false
"#;
    fs::write(&cfg, content).unwrap();
    let r = run(
        &dir,
        &["test", "--repeat", "3", "--", "python", "app.py"],
        1,
    );
    assert_eq!(r["summary"]["trials"], 3);
    assert_eq!(r["additional_baselines"].as_array().unwrap().len(), 2);
    assert_eq!(
        r["cases"][0]["run"]["state"]["violations"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert_eq!(run(&dir, &["verify"], 1)["summary"]["trials"], 3);
    fs::write(&cfg, content.replace("min = 1", "min = 0")).unwrap();
    assert!(
        run(&dir, &["verify"], 2)["error"]
            .as_str()
            .unwrap()
            .contains("changed")
    );
    assert_eq!(
        run(&dir, &["test", "--", "python", "app.py"], 0)["summary"]["trials"],
        2
    );
    assert!(process(&dir, &["--no-config"], 0)["summary"]["trials"].is_null());
}

#[test]
fn invalid_checks_and_unsafe_paths_are_rejected_before_launch() {
    let dir = fixture("raise Exception('should not run')");
    for args in [
        ["--check-file", "../secret"],
        ["--watch", "../"],
        ["--check-sqlite", "a/../b"],
        ["--repeat", "0"],
        ["--baseline-runs", "11"],
    ] {
        assert!(process(&dir, &args, 2)["error"].is_string());
    }
    for text in [
        "typo = true",
        "command = 'python app.py'",
        "repeat = 21",
        "[[invariant]]\nfile='x'\npointer='broken'\nexists=true",
        "[[invariant]]\nfile='x'\npointer=''\nmin=5\nmax=2",
    ] {
        fs::write(dir.path().join("fail-anything.toml"), text).unwrap();
        assert!(process(&dir, &[], 2)["error"].is_string());
    }
    assert!(
        !dir.path()
            .join(".fail-anything/baseline-error.json")
            .exists()
    );
}

// A second test-owned temporary directory acts as a deterministic external
// service across otherwise disposable processes. Never touch the project.
fn counter_test(script: &str, status: i32) -> (TempDir, TempDir, Value) {
    let dir = fixture(script);
    let service = tempdir().unwrap();
    let marker = service.path().join("calls");
    let r = run(
        &dir,
        &[
            "test",
            "--adapter",
            "process",
            "--without",
            "input",
            "--repeat",
            "3",
            "--",
            "python",
            "app.py",
            marker.to_str().unwrap(),
        ],
        status,
    );
    (dir, service, r)
}

#[test]
fn intermittent_failure_survives_later_passes_and_replay() {
    let (dir, _service, r) = counter_test(
        r#"
import sys
from pathlib import Path
if not Path('input').exists():
    p=Path(sys.argv[1])
    number=int(p.read_text())+1 if p.exists() else 1
    p.write_text(str(number))
    if number%3==2:
        print("unexpected output")
"#,
        3,
    );
    let case = &r["cases"][0];
    assert_eq!(case["mixed_outcomes"], true);
    assert_eq!(case["representative_trial"], 2);
    assert_eq!(case["verdict"], "inconclusive");
    assert_eq!(case["other_trials"][0]["verdict"], "handled");
    assert_eq!(r["summary"]["mixed_cases"], 1);
    assert_eq!(
        run(&dir, &["replay", "001"], 3)["cases"][0]["mixed_outcomes"],
        true
    );
    let result = cli(&dir).arg("report").output().unwrap();
    assert!(String::from_utf8_lossy(&result.stdout).contains("Mixed outcomes"));
}

#[test]
fn failure_on_one_of_three_trials_blocks_verification() {
    let service = tempdir().unwrap();
    let marker = service.path().join("calls");
    let dir = fixture(
        r#"
import sys
from pathlib import Path
p=Path(sys.argv[1])
if not Path('input').exists():
    n=int(p.read_text())+1 if p.exists() else 1
    p.write_text(str(n))
    if n%3==2: Path('output').write_bytes(b'wrong')
if not Path('output').exists(): Path('output').write_bytes(b'correct')
"#,
    );
    let r = run(
        &dir,
        &[
            "test",
            "--adapter",
            "process",
            "--without",
            "input",
            "--repeat",
            "3",
            "--check-file",
            "output",
            "--",
            "python",
            "app.py",
            marker.to_str().unwrap(),
        ],
        1,
    );
    assert_eq!(r["cases"][0]["representative_trial"], 2);
    assert_eq!(r["summary"]["mixed_cases"], 1);
    assert_eq!(run(&dir, &["verify"], 1)["summary"]["failed"], 1);
    fs::write(
        dir.path().join("app.py"),
        "open('output','wb').write(b'correct')",
    )
    .unwrap();
    assert_eq!(run(&dir, &["verify"], 0)["summary"]["trials"], 3);
}

#[test]
fn third_clean_run_can_invalidate_an_apparently_stable_pair() {
    let (_dir, _service, r) = counter_test(
        r#"
from pathlib import Path
import sys
p=Path(sys.argv[1])
n=int(p.read_text())+1 if p.exists() else 1
p.write_text(str(n))
if n==3:print('unstable')
"#,
        3,
    );
    assert_eq!(r["stable"], false);
    assert_eq!(r["baseline_issues"], json!(["clean run 3 stdout differs"]));
    assert_eq!(r["summary"]["inconclusive"], 1);
    assert_eq!(r["cases"][0]["verdict"], "inconclusive");
}

#[test]
fn changing_operation_targets_are_unstable_even_with_identical_stdout() {
    let dir = fixture("import uuid\ntry:open(str(uuid.uuid4()))\nexcept FileNotFoundError:pass");
    let r = run(
        &dir,
        &["test", "--fault", "missing", "--", "python", "app.py"],
        3,
    );
    assert_eq!(
        r["baseline_issues"],
        json!(["clean run 3 operation sequence differs"])
    );
}

#[test]
fn node_can_use_json_invariants_without_python_assertions() {
    let dir = fixture("pass");
    fs::write(
        dir.path().join("main.js"),
        "try{require('node:fs').writeFileSync('out.json','1234')}catch{}",
    )
    .unwrap();
    fs::write(
        dir.path().join("fail-anything.toml"),
        r#"
fault=["partial-write"]
[[invariant]]
file="out.json"
pointer=""
min=1000
"#,
    )
    .unwrap();
    let r = run(&dir, &["test", "--", "node", "main.js"], 1);
    assert_eq!(r["cases"][0]["run"]["delivery"], "injected");
    assert_eq!(r["cases"][0]["reason"], "application invariant failed");
}

#[test]
fn checkout_example_detects_three_violations_then_verifies_all_retries() {
    let src = include_str!("../examples/checkout/checkout.py");
    let dir = fixture(src);
    fs::create_dir(dir.path().join("cache")).unwrap();
    for (name, data) in [
        (
            "fail-anything.toml",
            include_str!("../examples/checkout/fail-anything.toml"),
        ),
        (
            "product.json",
            include_str!("../examples/checkout/product.json"),
        ),
        (
            "cache/product.json",
            include_str!("../examples/checkout/cache/product.json"),
        ),
    ] {
        fs::write(dir.path().join(name), data).unwrap();
    }
    let test = run(&dir, &["test", "--", "python", "app.py"], 1);
    let case = &test["cases"][0];
    assert_eq!(
        case["run"]["state"]["changes"]["cache/product.json"],
        "deleted"
    );
    assert_eq!(
        case["run"]["state"]["violations"].as_array().unwrap().len(),
        2
    );
    assert_eq!(case["run"]["exit_code"], 0);
    assert_eq!(test["summary"]["trials"], 3);
    fs::write(
        dir.path().join("app.py"),
        src.replace(
            "product = None",
            "product = json.loads(Path('cache/product.json').read_text())",
        ),
    )
    .unwrap();
    let result = run(&dir, &["verify"], 0);
    assert_eq!(result["summary"]["trials"], 3);
    assert_eq!(result["cases"][0]["run"]["delivery"], "injected");
    for t in result["cases"][0]["other_trials"].as_array().unwrap() {
        assert_eq!(t["run"]["delivery"], "injected");
        assert_eq!(t["verdict"], "handled");
    }
}

#[test]
fn missing_required_output_stops_a_clean_run() {
    let dir = fixture("pass");
    let r = process(&dir, &["--check-file", "missing"], 2);
    assert!(!r["stable"].as_bool().unwrap());
    assert_eq!(
        r["baseline"]["state"]["violations"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    assert!(r["cases"].as_array().unwrap().is_empty());
}
