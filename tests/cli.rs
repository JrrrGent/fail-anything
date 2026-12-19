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
            "--memory-mb",
            "512",
        ],
        3,
    );
    assert_eq!(
        r["baseline"]["stdout"].as_str().unwrap().trim(),
        "True True"
    );
    let cases = r["cases"].as_array().unwrap();
    assert_eq!(cases.len(), 3);
    for c in cases {
        assert_eq!(c["run"]["delivery"], "condition_applied");
    }
    assert_eq!(
        cases[0]["run"]["stdout"].as_str().unwrap().trim(),
        "False True"
    );
    assert_eq!(
        cases[2]["run"]["stdout"].as_str().unwrap().trim(),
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
        assert_eq!(replies.len(), 5);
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
