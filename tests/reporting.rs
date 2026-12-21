use serde_json::{Value, json};
use std::{fs, process::Command};
use tempfile::{TempDir, tempdir};

fn fixture(code: &str) -> TempDir {
    let dir = tempdir().unwrap();
    fs::write(dir.path().join("app.py"), code).unwrap();
    fs::write(dir.path().join("input"), "contents").unwrap();
    dir
}

fn cli(dir: &TempDir, args: &[&str], status: i32) -> Value {
    let output = Command::new(env!("CARGO_BIN_EXE_fail-anything"))
        .current_dir(dir.path())
        .arg("--json")
        .args(args)
        .output()
        .unwrap();
    let result: Value = serde_json::from_slice(&output.stdout)
        .unwrap_or_else(|_| panic!("{args:?}: {}", String::from_utf8_lossy(&output.stderr)));
    assert_eq!(output.status.code(), Some(status), "{args:?}: {result}");
    result
}

fn file(dir: &TempDir, name: &str) -> String {
    fs::read_to_string(dir.path().join(".fail-anything").join(name)).unwrap()
}

fn payload(dir: &TempDir) -> Value {
    let html = file(dir, "report.html");
    let json = html
        .split_once(r#"id="evidence">"#)
        .unwrap()
        .1
        .split_once("</script>")
        .unwrap()
        .0;
    serde_json::from_str(json).unwrap()
}

fn xml(dir: &TempDir) -> Value {
    let output = Command::new("python")
        .args([
            "-I",
            "-c",
            r#"
from xml.etree import ElementTree as ET
import json
s=ET.parse('.fail-anything/junit.xml').getroot()
assert s.tag=='testsuite' and int(s.get('tests'))==len(s.findall('testcase'))
for tag in ['failure','error','skipped']:
    assert len(s.findall('testcase/'+tag))==int(s.get(tag if tag=='skipped' else tag+'s'))
print(json.dumps(s.attrib))
"#,
        ])
        .current_dir(dir.path())
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

const ARGS: &[&str] = &[
    "test",
    "--baseline-runs",
    "2",
    "--fault",
    "missing",
    "--",
    "python",
    "app.py",
];
const EXPORT: &[&str] = &["report", "--html", "--junit", "--github-summary"];

#[test]
fn export_is_read_only_and_treats_target_output_as_data() {
    let dir = fixture(
        r#"
print('log-secret </script><script>window.pwned=1</script> & "quotes" \x00')
open('input').read()
"#,
    );
    let r = cli(&dir, ARGS, 1);
    let original = file(&dir, "report.json");
    fs::remove_file(dir.path().join("app.py")).unwrap();
    assert_eq!(r, cli(&dir, EXPORT, 0));
    assert_eq!(original, file(&dir, "report.json"));
    for name in ["report.html", "junit.xml", "summary.md"] {
        let text = file(&dir, name);
        assert!(!text.contains("log-secret"));
        assert!(!text.contains(r["baseline"]["environment_hmac_sha256"].as_str().unwrap()));
    }
    let h = payload(&dir);
    assert_eq!(
        h["cases"][0]["trials"][0]["run"]["exceptions"],
        json!(["FileNotFoundError"])
    );
    assert_eq!(
        h["cases"][0]["replay"],
        "fail-anything replay 001 --verbose"
    );
    assert_eq!(xml(&dir)["failures"], "1");
    assert!(file(&dir, "summary.md").contains("| 1 | 1 | 0 | 0 | 1 | 1 | 0 |"));
    cli(&dir, &["report", "--verbose", "--html", "--junit"], 0);
    let html = file(&dir, "report.html");
    assert!(html.contains("Content-Security-Policy"));
    assert!(!html.contains("<script>window.pwned"));
    assert!(
        payload(&dir)["clean"][0]["stdout"]
            .as_str()
            .unwrap()
            .contains("</script><script>")
    );
    assert_eq!(xml(&dir)["failures"], "1");
    assert!(file(&dir, "junit.xml").contains("&lt;/script&gt;"));
}

#[test]
fn history_follows_the_original_test_and_cannot_leak_to_next_suite() {
    let dir = fixture("open('input')");
    let first = cli(&dir, ARGS, 1);
    cli(&dir, &["replay", "001"], 1);
    cli(&dir, &["report", "--source", "replay", "--junit"], 0);
    assert_eq!(xml(&dir)["failures"], "1");
    cli(&dir, &["verify"], 1);
    fs::write(
        dir.path().join("app.py"),
        "try: open('input')\nexcept FileNotFoundError: pass",
    )
    .unwrap();
    let fixed = cli(&dir, &["verify"], 0);
    assert_eq!(
        fixed["verification_history"][0]["outcomes"]["001"],
        "failed"
    );
    assert_eq!(
        fixed["verification_history"][1]["outcomes"]["001"],
        "handled"
    );
    assert_eq!(fixed["suite_id"], first["suite_id"]);
    cli(&dir, EXPORT, 0);
    assert_eq!(payload(&dir)["history"].as_array().unwrap().len(), 2);
    assert_eq!(xml(&dir)["failures"], "1");
    cli(
        &dir,
        &["report", "--source", "verify", "--html", "--junit"],
        0,
    );
    assert_eq!(xml(&dir)["failures"], "0");
    assert_eq!(payload(&dir)["source"], "verify");
    assert_ne!(cli(&dir, ARGS, 0)["suite_id"], first["suite_id"]);
    cli(&dir, EXPORT, 0);
    assert_eq!(payload(&dir)["history"], json!([]));
    for name in ["verify", "replay"] {
        let result = cli(&dir, &["report", "--source", name, "--html"], 2);
        assert!(
            result["error"]
                .as_str()
                .unwrap()
                .contains("different suite")
        );
    }
}

#[test]
fn repeated_json_evidence_preserves_precision_and_is_opt_in() {
    let dir =
        fixture("try: open('out.json','w').write('1234567890123456789')\nexcept OSError: pass");
    let args = [
        "test",
        "--fault",
        "partial-write",
        "--check-json",
        "out.json",
        "--repeat",
        "2",
        "--",
        "python",
        "app.py",
    ];
    let normal = cli(&dir, &args, 1);
    assert!(normal["baseline"].get("json_text").is_none());
    let mut capture = args.to_vec();
    capture.insert(1, "--capture-json");
    let result = cli(&dir, &capture, 1);
    assert_eq!(
        result["baseline"]["json_text"]["out.json"],
        "1234567890123456789"
    );
    cli(&dir, EXPORT, 0);
    assert!(!file(&dir, "report.html").contains("1234567890123456789"));
    assert_eq!(xml(&dir)["tests"], "1");
    assert!(file(&dir, "junit.xml").contains("Trial 2"));
    cli(&dir, &["report", "--html", "--verbose"], 0);
    let report = payload(&dir);
    let trials = report["cases"][0]["trials"].as_array().unwrap();
    assert_eq!(trials.len(), 2);
    for (i, t) in trials.iter().enumerate() {
        assert_eq!(t["number"], i + 1);
        assert_eq!(t["run"]["jsonText"]["out.json"], "123456789");
    }
}

#[test]
fn state_diff_has_real_before_after_digests_and_conditions_are_not_injections() {
    let dir = fixture(
        "from pathlib import Path\nif not Path('input').exists(): Path('item').write_bytes(b'changed')",
    );
    fs::write(dir.path().join("item"), "stable").unwrap();
    cli(
        &dir,
        &[
            "test",
            "--without",
            "input",
            "--watch",
            ".",
            "--adapter",
            "process",
            "--",
            "python",
            "app.py",
        ],
        1,
    );
    cli(&dir, EXPORT, 0);
    let h = payload(&dir);
    let after = &h["cases"][0]["trials"][0]["run"]["state"];
    assert_eq!(after["changes"]["item"], "modified");
    assert_eq!(after["changed_sha256"]["item"].as_str().unwrap().len(), 64);
    assert_ne!(
        h["clean"][1]["state"]["files_sha256"]["item"],
        after["changed_sha256"]["item"]
    );
    assert!(file(&dir, "summary.md").contains("| 1 | 1 | 0 | 0 | 1 | 0 | 1 |"));
}

#[test]
fn inconclusive_empty_and_baseline_error_are_never_passes_in_junit() {
    let dir = fixture("try: open('input')\nexcept FileNotFoundError: print('changed')");
    cli(&dir, ARGS, 3);
    cli(&dir, EXPORT, 0);
    assert_eq!(xml(&dir)["skipped"], "1");
    fs::write(dir.path().join("app.py"), "pass").unwrap();
    cli(&dir, ARGS, 3);
    cli(&dir, EXPORT, 0);
    assert_eq!(xml(&dir)["skipped"], "1");
    assert_eq!(payload(&dir)["cases"], json!([]));
    fs::write(dir.path().join("app.py"), "raise RuntimeError('invalid')").unwrap();
    cli(&dir, ARGS, 2);
    cli(
        &dir,
        &["report", "--source", "baseline-error", "--html", "--junit"],
        0,
    );
    assert_eq!(xml(&dir)["errors"], "1");
    assert_eq!(payload(&dir)["source"], "baseline-error");
}

#[test]
fn legacy_suite_has_no_fake_history_or_injected_shell_arguments() {
    let dir = fixture("open('input')");
    let mut old = cli(&dir, ARGS, 1);
    for key in ["started_ms", "suite_id"] {
        old.as_object_mut().unwrap().remove(key);
    }
    old["cases"][0]["id"] = json!("001;not-a-command");
    old["cases"][0]["fault"]["site"]["target"] = json!("<b> '& \" @everyone");
    fs::write(
        dir.path().join(".fail-anything/report.json"),
        old.to_string(),
    )
    .unwrap();
    cli(&dir, EXPORT, 0);
    let h = payload(&dir);
    assert!(h["started"].is_null());
    assert!(h["cases"][0]["replay"].is_null());
    assert_eq!(h["history"], json!([]));
    assert!(!file(&dir, "summary.md").contains("@everyone"));
    assert_eq!(xml(&dir)["failures"], "1");
}

#[test]
fn exports_do_not_replace_existing_directories_or_require_a_browser() {
    let dir = fixture("open('input')");
    cli(&dir, &["report", "--html"], 2);
    cli(&dir, ARGS, 1);
    let path = dir.path().join(".fail-anything/report.html");
    fs::create_dir(&path).unwrap();
    assert!(
        cli(&dir, &["report", "--html"], 2)["error"]
            .as_str()
            .unwrap()
            .contains("unsafe")
    );
    assert!(path.is_dir());
}
