use serde_json::{Value, json};
use std::fs;
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};
use tempfile::{TempDir, tempdir};

fn cli(dir: &Path) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_fail-anything"));
    cmd.current_dir(dir)
        .env("FA_TEST_KEY", "sample-value")
        .env("FA_PRIVATE", "do-not-inherit");
    cmd
}

fn json_run(dir: &Path, args: &[&str], expected: i32) -> Value {
    let out = cli(dir).arg("--json").args(args).output().unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(
        out.status.code(),
        Some(expected),
        "{args:?}\n{stdout}\n{stderr}"
    );
    serde_json::from_slice(&out.stdout).unwrap_or_else(|_| panic!("{stdout}\n{stderr}"))
}

fn app(text: &str) -> TempDir {
    let tmp = tempdir().unwrap();
    fs::write(tmp.path().join("app.py"), text).unwrap();
    fs::write(tmp.path().join("data.txt"), "original").unwrap();
    tmp
}

fn test(dir: &Path, args: &[&str], code: i32) -> Value {
    let mut cmd = vec!["test"];
    cmd.extend_from_slice(args);
    cmd.extend_from_slice(&["--", "python", "app.py"]);
    json_run(dir, &cmd, code)
}

#[test]
fn temporary_writes_close_promptly_and_stream_semantics_survive_tracing() {
    let tmp = app(r#"
import gc, io
gc.disable()
open("x", "w").write("hello")
print(open("x").read())
write = io.open("y", "wb").write
assert write(b"bytes") == 5
del write
assert open("y", "rb").read() == b"bytes"
f = open("z", "w+")
with f as g:
    assert f is g and isinstance(g, io.TextIOBase) and g.writable()
    assert g.write("a\nb\n") == 4
    g.seek(0)
    assert iter(g) is g and list(g) == ["a\n", "b\n"]
assert f.closed
try:
    f.write("closed")
except ValueError:
    pass
else:
    raise AssertionError
"#);
    let r = json_run(
        tmp.path(),
        &["scan", "--fault", "disk-full", "--", "python", "app.py"],
        0,
    );
    assert_eq!(r["stable"], true);
    assert_eq!(r["control"]["stdout"].as_str().unwrap().trim(), "hello");
    assert_eq!(r["baseline"]["stdout"], r["control"]["stdout"]);
    assert_eq!(r["available"], 3);
    assert!(
        r["baseline"]["runtime"]
            .as_str()
            .unwrap()
            .contains("cpython")
    );
}

#[test]
fn parseable_corruption_fails_on_interrupt_and_accepted_exit() {
    let tmp = app("try: open('x','w').write('1234')\nexcept OSError: raise SystemExit(7)");
    let dir = tmp.path();
    let r = test(
        dir,
        &[
            "--check-json",
            "x",
            "--fault",
            "partial-write,interrupt-write",
            "--accept-exit",
            "7",
            "--accept-exit",
            "86",
        ],
        1,
    );
    assert_eq!(r["summary"]["failed"], 2);
    for (i, code) in [7, 86].iter().enumerate() {
        let run = &r["cases"][i]["run"];
        assert_eq!(run["exit_code"], *code);
        assert_eq!(run["delivery"], "injected");
        assert_eq!(
            run["json_errors"]["x"],
            "JSON value differs from clean baseline"
        );
        assert_ne!(
            run["json_value_sha256"]["x"],
            r["baseline"]["json_value_sha256"]["x"]
        );
    }
    json_run(dir, &["replay", "002"], 1);
    assert_eq!(json_run(dir, &["verify"], 1)["summary"]["failed"], 2);
    fs::write(dir.join("other.json"), "{}").unwrap();
    test(
        dir,
        &[
            "--check-json",
            "other.json",
            "--fault",
            "interrupt-write",
            "--accept-exit",
            "86",
        ],
        3,
    );
    assert!(!dir.join("x").exists());
}

#[test]
fn repaired_partial_write_must_restore_the_original_value_to_verify() {
    let tmp = app("try: open('out','w').write('1234')\nexcept OSError: pass");
    let dir = tmp.path();
    let r = test(dir, &["--fault", "partial-write", "--check-json", "out"], 1);
    assert_eq!(r["cases"][0]["run"]["exit_code"], 0);
    fs::write(
        dir.join("app.py"),
        "try: open('out','w').write('1234')\nexcept OSError: open('out','w').write('1234')",
    )
    .unwrap();
    let v = json_run(dir, &["verify"], 0);
    assert_eq!(v["baseline_matches"], true);
    assert_eq!(v["cases"][0]["run"]["delivery"], "injected");
    assert_eq!(v["cases"][0]["state_changed"], false);
    assert_eq!(v["cases"][0]["verdict"], "handled");
    let mut legacy = r;
    legacy["schema"] = json!(1);
    legacy["baseline"]
        .as_object_mut()
        .unwrap()
        .remove("environment_hmac_sha256");
    legacy["cases"][0]["verdict"] = json!("handled");
    fs::write(dir.join(".fail-anything/report.json"), legacy.to_string()).unwrap();
    assert_eq!(
        json_run(dir, &["report"], 0)["cases"][0]["verdict"],
        "inconclusive"
    );
    json_run(dir, &["verify"], 3);
}

#[test]
fn json_equality_ignores_formatting_but_retains_large_integers_and_array_order() {
    let tmp = app("");
    for (alternate, expected) in [
        (r#"{ "b": [1,2], "a": 123456789012345678901234567890 }"#, 0),
        (r#"{"a":123456789012345678901234567891,"b":[1,2]}"#, 1),
        (r#"{"b":[2,1],"a":123456789012345678901234567890}"#, 1),
    ] {
        let code = format!(
            r#"
try:
    open('data.txt')
    text = '{{"a":123456789012345678901234567890,"b":[1,2]}}'
except FileNotFoundError:
    text = '{alternate}'
open('x','w').write(text)
"#
        );
        fs::write(tmp.path().join("app.py"), code).unwrap();
        let r = test(
            tmp.path(),
            &["--check-json", "x", "--fault", "missing"],
            expected,
        );
        assert_ne!(
            r["baseline"]["json_sha256"],
            r["cases"][0]["run"]["json_sha256"]
        );
        assert_eq!(r["cases"][0]["state_changed"], expected == 1);
    }
}

#[test]
fn offline_schema_permits_explicit_alternatives_and_is_pinned() {
    let tmp = app("open('x','w').write('1234')");
    let dir = tmp.path();
    let schema = dir.join("schema.json");
    let opts = ["--fault", "interrupt-write", "--schema", "x=schema.json"];
    fs::write(&schema, r#"{"type":"integer","minimum":1000}"#).unwrap();
    let r = test(dir, &opts, 1);
    assert!(
        r["cases"][0]["run"]["json_errors"]["x"]
            .as_str()
            .unwrap()
            .contains("minimum")
    );
    fs::write(&schema, r#"{"enum":[1234,12]}"#).unwrap();
    assert!(
        json_run(dir, &["verify"], 2)["error"]
            .as_str()
            .unwrap()
            .contains("changed")
    );
    test(dir, &opts, 0);
    test(
        dir,
        &[
            "--fault",
            "interrupt-write",
            "--schema",
            "x=schema.json",
            "--check-json",
            "x",
        ],
        1,
    );
    fs::write(&schema, r#"{"$ref":"https://example.invalid/blocked"}"#).unwrap();
    assert!(test(dir, &opts, 2)["error"].is_string());
    fs::write(&schema, r#"{"type":"object"}"#).unwrap();
    assert_eq!(test(dir, &opts, 2)["cases"], json!([]));
}

#[test]
fn assertion_detects_incomplete_database_transfer_and_cannot_be_weakened() {
    let tmp = app(include_str!("../examples/accounts/transfer.py"));
    let dir = tmp.path();
    let check = dir.join("check.py");
    fs::write(&check, include_str!("../examples/accounts/check.py")).unwrap();
    let opts = ["--fault", "disk-full", "--assert", "check.py"];
    let r = test(dir, &opts, 1);
    assert_eq!(r["baseline"]["assertion"], "passed");
    assert_eq!(r["cases"][0]["run"]["exit_code"], 0);
    assert_eq!(r["cases"][0]["run"]["assertion"], "failed");
    assert!(!dir.join("accounts.db").exists());
    fs::write(&check, "assert True").unwrap();
    assert!(json_run(dir, &["replay", "001"], 2)["error"].is_string());
    fs::write(&check, "raise SystemExit(0)").unwrap();
    assert_eq!(test(dir, &opts, 2)["baseline"]["assertion"], "error");
    fs::write(&check, "assert False").unwrap();
    assert_eq!(test(dir, &opts, 2)["baseline"]["assertion"], "failed");
    fs::write(
        &check,
        "if not open('receipt.txt').read(): raise RuntimeError",
    )
    .unwrap();
    assert_eq!(test(dir, &opts, 3)["cases"][0]["run"]["assertion"], "error");
}

#[test]
fn replay_detects_dependency_and_environment_changes() {
    let tmp = app("try: open('data.txt')\nexcept OSError: pass");
    let dir = tmp.path();
    let r = test(dir, &["--env", "FA_TEST_KEY", "--fault", "missing"], 0);
    assert!(!r.to_string().contains("sample-value"));
    let changed = cli(dir)
        .env("FA_TEST_KEY", "different")
        .args(["verify", "--json"])
        .output()
        .unwrap();
    assert_eq!(changed.status.code(), Some(3));
    fs::write(dir.join("requirements.txt"), "markdown==3.10").unwrap();
    let v = json_run(dir, &["verify"], 3);
    assert_eq!(v["baseline_matches"], false);
    assert_eq!(v["cases"][0]["verdict"], "inconclusive");
}

#[test]
fn small_budgets_include_late_writes_and_seeded_order_is_reproducible() {
    let tmp = app("open('data.txt')\nopen('app.py')\nopen('x','w').write('1234')");
    let scan = |seed| {
        json_run(
            tmp.path(),
            &[
                "scan", "--max", "2", "--seed", seed, "--", "python", "app.py",
            ],
            0,
        )
    };
    let r = scan("42");
    assert_eq!(r["plan"][0]["kind"], "partial-write");
    assert_eq!(r["plan"][1]["site"]["op"], "read");
    assert_eq!(r["plan"], scan("42")["plan"]);
    assert!(r["available"].as_u64().unwrap() > 2);
}

#[test]
fn discovery_repair_replay_and_strict_verification() {
    let tmp = app("print(open('data.txt').read())");
    let dir = tmp.path();
    let scan = json_run(dir, &["scan", "--max", "1", "--", "python", "app.py"], 0);
    assert_eq!(scan["available"], 3);
    assert_eq!(scan["plan"].as_array().unwrap().len(), 1);
    assert_eq!(scan["cases"], json!([]));
    let suite = test(dir, &["--fault", "missing"], 1);
    let case = &suite["cases"][0];
    assert_eq!(case["run"]["delivery"], "injected");
    assert_eq!(case["run"]["exceptions"][0], "FileNotFoundError");
    let replay = json_run(dir, &["replay", "001"], 1);
    assert_eq!(case["fault"], replay["cases"][0]["fault"]);
    let fix = json_run(dir, &["fix", "--agent", "claude"], 0);
    assert!(fix["brief"].as_str().unwrap().contains("FileNotFoundError"));
    fs::write(
        dir.join("app.py"),
        "try:\n print(open('data.txt').read())\nexcept FileNotFoundError:\n print('original')",
    )
    .unwrap();
    let fixed = json_run(dir, &["verify"], 0);
    assert_eq!(
        fixed["summary"],
        json!({"handled":1,"inconclusive":0,"failed":0,"exit_code":0})
    );
    assert_eq!(fixed["baseline_matches"], true);
    assert_eq!(fixed["cases"][0]["verdict"], "handled");
    assert_eq!(fixed["cases"][0]["run"]["delivery"], "injected");
    assert_ne!(suite["source_sha256"], fixed["source_sha256"]);
    fs::write(dir.join("app.py"), "print('original')").unwrap();
    let missed = json_run(dir, &["verify"], 3);
    assert_eq!(missed["summary"]["exit_code"], 3);
    assert_eq!(missed["cases"][0]["run"]["delivery"], "missed");
    fs::write(
        dir.join("app.py"),
        "print('regression')\ntry:\n open('data.txt')\nexcept OSError: pass",
    )
    .unwrap();
    let changed = json_run(dir, &["verify"], 3);
    assert_eq!(changed["baseline_matches"], false);
    assert_eq!(json_run(dir, &["report"], 0), suite);
}

#[test]
fn unstable_controls_and_invalid_utf8_do_not_prove_a_fix() {
    let tmp = app("import uuid\nprint(uuid.uuid4())\nopen('data.txt')");
    let r = test(tmp.path(), &["--fault", "missing"], 3);
    assert_eq!(r["stable"], false);
    assert_eq!(r["cases"][0]["verdict"], "inconclusive");
    fs::write(
        tmp.path().join("app.py"),
        "import sys\nsys.stdout.buffer.write(bytes([255]))\nopen('data.txt')",
    )
    .unwrap();
    let r = test(tmp.path(), &["--fault", "delay"], 3);
    assert_eq!(r["baseline"]["non_utf8"], true);
}

#[cfg(not(target_os = "macos"))]
#[test]
fn memory_ceiling_restricts_a_real_allocation() {
    let tmp = app("block=bytearray(96*1024*1024)");
    let r = test(tmp.path(), &["--memory-mb", "64", "--fault", "memory"], 1);
    assert_eq!(r["cases"][0]["run"]["exceptions"][0], "MemoryError");
    assert_eq!(r["cases"][0]["run"]["delivery"], "condition_applied");
}

#[test]
fn journal_distinguishes_a_missed_one_byte_prefix() {
    let tmp = app("open('one','w').write('a')");
    let r = test(tmp.path(), &["--fault", "partial-write"], 3);
    assert_eq!(r["cases"][0]["run"]["delivery"], "missed");
}

#[test]
fn corruption_despite_exit_zero_and_deliberate_termination() {
    let tmp = app(include_str!("../examples/ledger/ledger.py"));
    let dir = tmp.path();
    fs::write(
        dir.join("orders.json"),
        include_str!("../examples/ledger/orders.json"),
    )
    .unwrap();
    let original = include_str!("../examples/ledger/totals.json");
    fs::write(dir.join("totals.json"), original).unwrap();
    let r = test(dir, &["--check-json", "totals.json"], 1);
    let cases = r["cases"].as_array().unwrap();
    assert_eq!(cases[6]["id"], "007");
    assert_eq!(cases[6]["fault"]["kind"], "partial-write");
    for i in [5, 6, 7] {
        assert_eq!(cases[i]["verdict"], "failed");
        assert_eq!(cases[i]["run"]["delivery"], "injected");
        assert!(cases[i]["run"]["json_errors"]["totals.json"].is_string());
    }
    assert_eq!(cases[6]["run"]["exit_code"], 0);
    assert_eq!(cases[7]["run"]["exit_code"], 86);
    assert_eq!(
        fs::read_to_string(dir.join("totals.json")).unwrap(),
        original
    );
    let no_check = test(dir, &["--fault", "interrupt-write"], 3);
    assert_eq!(no_check["cases"][0]["verdict"], "inconclusive");
}

#[test]
fn timeout_cleans_up_inherited_pipes() {
    let tmp = app(
        "import subprocess,sys,time\ntry: open('data.txt')\nexcept OSError:\n subprocess.Popen([sys.executable,'-c','import time;time.sleep(20)'])\n print('launched')\n time.sleep(20)",
    );
    let r = test(
        tmp.path(),
        &["--fault", "missing", "--timeout-ms", "3000"],
        1,
    );
    let run = &r["cases"][0]["run"];
    assert_eq!(run["timed_out"], true);
    assert!(run["stdout"].as_str().unwrap().contains("launched"));
}

#[test]
fn unhandled_thread_exception_is_evidence_even_when_main_succeeds() {
    let tmp = app(
        "import threading\nt=threading.Thread(target=lambda: open('data.txt'))\nt.start()\nt.join()",
    );
    let r = test(tmp.path(), &["--fault", "denied"], 1);
    assert_eq!(r["cases"][0]["run"]["exit_code"], 0);
    assert_eq!(r["cases"][0]["run"]["exceptions"][0], "PermissionError");
}

#[test]
fn process_conditions_are_not_claimed_as_hook_hits() {
    let tmp = app(
        "import os\nfrom pathlib import Path\nassert 'FA_PRIVATE' not in os.environ\nassert not Path('.env').exists()\nassert not Path('.fail-anything').exists()\nprint(Path('data.txt').exists(), 'FA_TEST_KEY' in os.environ)",
    );
    fs::write(tmp.path().join(".env"), "private").unwrap();
    let r = test(
        tmp.path(),
        &[
            "--adapter",
            "process",
            "--env",
            "FA_TEST_KEY",
            "--without",
            "data.txt",
            #[cfg(not(target_os = "macos"))]
            "--memory-mb",
            #[cfg(not(target_os = "macos"))]
            "512",
        ],
        3,
    );
    assert_eq!(
        r["baseline"]["stdout"].as_str().unwrap().trim(),
        "True True"
    );
    let cases = r["cases"].as_array().unwrap();
    assert_eq!(cases.len(), if cfg!(target_os = "macos") { 2 } else { 3 });
    for c in cases {
        assert_eq!(c["run"]["delivery"], "condition_applied");
    }
    assert_eq!(
        cases[0]["run"]["stdout"].as_str().unwrap().trim(),
        "False True"
    );
    assert_eq!(
        cases.last().unwrap()["run"]["stdout"]
            .as_str()
            .unwrap()
            .trim(),
        "True False"
    );
    assert!(!r.to_string().contains("sample-value"));
    assert!(tmp.path().join("data.txt").is_file());
    let missing = test(
        tmp.path(),
        &["--adapter", "process", "--without", "unknown"],
        3,
    );
    assert_eq!(missing["cases"][0]["run"]["delivery"], "missed");
}

#[test]
fn launch_uses_an_installed_agent_and_releases_the_suite_lock() {
    let tmp = app("open('data.txt')");
    test(tmp.path(), &["--fault", "missing"], 1);
    let bin = tempdir().unwrap();
    #[cfg(windows)]
    fs::write(bin.path().join("codex.cmd"),"@echo off\r\nif not exist .fail-anything\\repair.md exit /b 4\r\n\"%FA_CLI%\" report > agent-output\r\n").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let stub = bin.path().join("codex");
        fs::write(&stub,"#!/bin/sh\n[ -f .fail-anything/repair.md ] || exit 4\n\"$FA_CLI\" report > agent-output\n").unwrap();
        fs::set_permissions(stub, fs::Permissions::from_mode(0o755)).unwrap();
    }
    let out = cli(tmp.path())
        .env("PATH", bin.path())
        .env("FA_CLI", env!("CARGO_BIN_EXE_fail-anything"))
        .args(["fix", "--agent", "codex", "--launch"])
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    assert!(
        fs::read_to_string(tmp.path().join("agent-output"))
            .unwrap()
            .contains("FileNotFoundError")
    );
}

#[test]
fn unknown_replay_id_rejects_before_launch() {
    let tmp = app("open('data.txt')");
    test(tmp.path(), &["--fault", "missing"], 1);
    let report = tmp.path().join(".fail-anything/report.json");
    let mut json: Value = serde_json::from_slice(&fs::read(&report).unwrap()).unwrap();
    json["options"]["command"][0] = json!("unavailable-command");
    fs::write(report, json.to_string()).unwrap();
    let r = json_run(tmp.path(), &["replay", "999"], 2);
    assert_eq!(r["error"], "no matching saved experiments");
}

#[test]
fn env_lookup_dependency_and_replace_faults_are_real() {
    let tmp = app(
        "import os,subprocess,sys\nassert os.environ['FA_TEST_KEY']\nsubprocess.run([sys.executable,'-c','pass'],check=True)\nos.replace('data.txt','moved')",
    );
    let r = test(tmp.path(), &["--env", "FA_TEST_KEY"], 1);
    let cases = r["cases"].as_array().unwrap();
    assert_eq!(cases.len(), 3);
    for (i, exc) in ["KeyError", "FileNotFoundError", "OSError"]
        .iter()
        .enumerate()
    {
        assert_eq!(cases[i]["run"]["exceptions"][0], *exc);
    }
    assert!(tmp.path().join("data.txt").exists());
    assert!(!tmp.path().join("moved").exists());
}

#[test]
fn nonzero_exit_needs_an_explicit_contract() {
    let tmp = app("import sys\ntry: open('data.txt')\nexcept FileNotFoundError: sys.exit(7)");
    let r = test(tmp.path(), &["--fault", "missing"], 3);
    assert_eq!(r["cases"][0]["verdict"], "inconclusive");
    let ok = test(tmp.path(), &["--fault", "missing", "--accept-exit", "7"], 0);
    assert_eq!(ok["cases"][0]["verdict"], "handled");
}

#[test]
fn test_contracts_and_limits() {
    let tmp = app("open('data.txt')\nopen('data.txt')");
    let r = test(tmp.path(), &["--occurrence", "2", "--max", "1"], 1);
    assert_eq!(r["cases"][0]["fault"]["site"]["occurrence"], 2);
    let old = json_run(tmp.path(), &["report"], 0);
    fs::write(
        tmp.path().join("app.py"),
        "raise RuntimeError('baseline broken')",
    )
    .unwrap();
    let broken = test(tmp.path(), &[], 2);
    assert_eq!(broken["cases"], json!([]));
    assert_eq!(json_run(tmp.path(), &["report"], 0), old);
    let disabled = json_run(tmp.path(), &["test", "--", "python", "-S", "-c", "pass"], 2);
    assert_eq!(disabled["baseline"]["adapter_ready"], false);
    for opts in [
        ["--without", "../unsafe"],
        ["--check-json", "../unsafe"],
        ["--max", "0"],
        ["--env", "PATH"],
    ] {
        assert!(test(tmp.path(), &opts, 2)["error"].is_string());
    }
}

#[test]
fn large_output_is_drained_and_never_used_as_complete_proof() {
    let tmp = app("print('x'*200000)\nopen('data.txt')");
    let r = test(tmp.path(), &["--fault", "delay"], 3);
    assert_eq!(r["baseline"]["truncated"], true);
    assert!(r["baseline"]["stdout"].as_str().unwrap().len() <= 16384);
}

#[test]
fn loopback_service_and_connection_faults() {
    let tmp = app(include_str!("../examples/client/client.py"));
    let r = test(tmp.path(), &[], 1);
    let cases = r["cases"].as_array().unwrap();
    assert_eq!(cases.len(), 4);
    for case in &cases[..3] {
        assert_eq!(case["verdict"], "handled");
    }
    assert_eq!(cases[3]["fault"]["kind"], "http-503");
    assert_eq!(cases[3]["run"]["exceptions"][0], "RuntimeError");
    // Repair only the disposable copy. The same 503 must still be delivered.
    let patched = include_str!("../examples/client/client.py")
        .replace("\r\n", "\n")
        .replace(
            r#"raise RuntimeError(f"unhandled inventory status {response.status}")
        stock = int(response.read())"#,
            "stock = 42\n        else:\n            stock = int(response.read())",
        );
    fs::write(tmp.path().join("app.py"), patched).unwrap();
    let repaired = json_run(tmp.path(), &["verify"], 0);
    assert_eq!(repaired["baseline_matches"], true);
    assert_eq!(repaired["summary"]["handled"], 4);
    assert_eq!(repaired["cases"][3]["run"]["delivery"], "injected");
}

#[test]
fn common_python_writes_outside_copy_are_blocked() {
    let tmp = app("");
    let sentinel = tmp.path().join("sentinel");
    fs::write(&sentinel, "original").unwrap();
    fs::write(
        tmp.path().join("app.py"),
        format!("open({:?},'w').write('changed')", sentinel),
    )
    .unwrap();
    let r = test(tmp.path(), &[], 2);
    assert_eq!(r["baseline"]["exceptions"][0], "PermissionError");
    assert_eq!(fs::read_to_string(sentinel).unwrap(), "original");
}

#[test]
fn mcp_startup_and_execution_are_scoped_to_saved_session() {
    let tmp = app("open('data.txt')");
    test(tmp.path(), &["--fault", "missing"], 1);
    for execute in [false, true] {
        let mut cmd = cli(tmp.path());
        cmd.arg("mcp");
        if execute {
            cmd.arg("--allow-run");
        }
        let mut child = cmd
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut stdin = child.stdin.take().unwrap();
        for m in [
            json!({"method":false,"id":98}),
            json!({"id":99}),
            json!({"method":"initialize","params":{"protocolVersion":"2025-11-25"},"id":1}),
            json!({"method":"notifications/initialized"}),
            json!({"method":"tools/list","id":2}),
            json!({"method":"tools/call","id":3,"params":{"name":"report"}}),
            json!({"method":"tools/call","id":4,"params":{"name":"replay","arguments":{"id":1}}}),
            json!({"method":"tools/call","id":5,"params":{"name":"verify","arguments":{"command":"untrusted"}}}),
        ] {
            let mut msg = m;
            msg["jsonrpc"] = json!("2.0");
            writeln!(stdin, "{msg}").unwrap();
        }
        drop(stdin);
        let output = child.wait_with_output().unwrap();
        assert!(output.status.success());
        let replies: Vec<Value> = std::str::from_utf8(&output.stdout)
            .unwrap()
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect();
        assert_eq!(replies.len(), 7);
        assert_eq!(replies[0]["error"]["code"], -32600);
        assert_eq!(replies[1]["error"]["code"], -32600);
        let replies = &replies[2..];
        assert_eq!(replies[0]["result"]["protocolVersion"], "2025-11-25");
        assert_eq!(
            replies[1]["result"]["tools"].as_array().unwrap().len(),
            if execute { 4 } else { 2 }
        );
        assert_eq!(replies[2]["result"]["isError"], false);
        assert_eq!(replies[3]["result"]["isError"], !execute);
        assert_eq!(replies[4]["result"]["isError"], true);
    }
}

#[cfg(unix)]
#[test]
fn symlinked_inputs_and_report_directory_cannot_redirect_writes() {
    use std::os::unix::fs::symlink;
    let tmp = app("import os\nassert not os.path.exists('link')");
    let outside = tempdir().unwrap();
    symlink(outside.path(), tmp.path().join("link")).unwrap();
    let r = test(tmp.path(), &[], 3);
    assert_eq!(r["skipped_links"], 1);
    let other = tempdir().unwrap();
    symlink(outside.path(), other.path().join(".fail-anything")).unwrap();
    assert!(test(other.path(), &[], 2)["error"].is_string());
    assert_eq!(fs::read_dir(outside.path()).unwrap().count(), 0);
}

#[test]
fn allowlist_and_keyed_fingerprints_survive_verify_without_leaking_keys() {
    let tmp = app(
        "from pathlib import Path\nassert not Path('token.txt').exists()\nassert not Path('.fail-anything').exists()\ntry: open('data.txt')\nexcept FileNotFoundError: pass",
    );
    let dir = tmp.path();
    fs::write(dir.join("token.txt"), "private-fixture").unwrap();
    let opts = [
        "--include",
        "app.py",
        "--include",
        "data.txt",
        "--fault",
        "missing",
        "--env",
        "FA_TEST_KEY",
    ];
    let result = test(dir, &opts, 0);
    assert_eq!(result["schema"], 3);
    assert!(result["baseline"].get("environment_sha256").is_none());
    let tag = result["baseline"]["environment_hmac_sha256"]
        .as_str()
        .unwrap();
    assert_eq!(tag.len(), 64);
    assert!(!result.to_string().contains("sample-value"));
    assert!(!result.to_string().contains("private-fixture"));
    let key = dir.join(".fail-anything/environment.key");
    let bytes = fs::read(&key).unwrap();
    let hex = bytes.iter().map(|b| format!("{b:02x}")).collect::<String>();
    assert!(!result.to_string().contains(&hex));
    assert_eq!(json_run(dir, &["verify"], 0)["baseline_matches"], true);
    fs::remove_file(key).unwrap();
    let drift = json_run(dir, &["verify"], 3);
    assert_eq!(drift["baseline_matches"], false);
    assert_ne!(drift["baseline"]["environment_hmac_sha256"], tag);
    assert_eq!(drift["cases"][0]["verdict"], "inconclusive");
    assert!(test(dir, &["--include", "../unsafe"], 2)["error"].is_string());
}

#[test]
fn legacy_environment_evidence_is_neither_redisplayed_nor_trusted() {
    let tmp = app("try: open('data.txt')\nexcept FileNotFoundError: pass");
    let dir = tmp.path();
    let mut old = test(dir, &["--fault", "missing"], 0);
    old["schema"] = json!(2);
    old["baseline"]
        .as_object_mut()
        .unwrap()
        .remove("environment_hmac_sha256");
    old["baseline"]["environment_sha256"] = json!("legacy-test-value");
    fs::write(dir.join(".fail-anything/report.json"), old.to_string()).unwrap();
    assert!(
        !json_run(dir, &["report"], 0)
            .to_string()
            .contains("legacy-test-value")
    );
    assert_eq!(json_run(dir, &["verify"], 3)["baseline_matches"], false);
}

#[cfg(target_os = "macos")]
#[test]
fn macos_rejects_unenforced_memory_condition() {
    let tmp = app("pass");
    let r = test(tmp.path(), &["--memory-mb", "64"], 2);
    assert!(
        r["error"]
            .as_str()
            .unwrap()
            .contains("unavailable on macOS")
    );
}
