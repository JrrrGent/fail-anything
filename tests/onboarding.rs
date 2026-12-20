use serde_json::Value;
use std::{fs, path::Path, process::Command};
use tempfile::tempdir;

fn cli(root: &Path) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_fail-anything"));
    cmd.current_dir(root);
    cmd
}

fn json(cmd: &mut Command, code: i32) -> Value {
    let output = cmd.arg("--json").output().unwrap();
    assert_eq!(output.status.code(), Some(code), "{output:?}");
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn no_terminal_means_help_without_prompt_or_store() {
    let tmp = tempdir().unwrap();
    let out = cli(tmp.path()).env_remove("CI").output().unwrap();
    assert!(out.status.success());
    let help = String::from_utf8(out.stdout).unwrap();
    assert!(help.contains("Usage:") && help.contains("doctor") && help.contains("demo"));
    assert!(!help.contains("Arrows") && !help.contains("demo-worker"));
    assert_eq!(tmp.path().read_dir().unwrap().count(), 0);
}

#[test]
fn demo_replays_and_verifies_without_path_or_user_files() {
    let tmp = tempdir().unwrap();
    let root = tmp.path();
    fs::write(root.join("total.json"), "original").unwrap();
    fs::create_dir(root.join(".fail-anything")).unwrap();
    fs::write(root.join(".fail-anything/report.json"), "existing suite").unwrap();
    let result = json(cli(root).arg("demo").env("PATH", ""), 0);
    for mode in ["test", "replay", "verify"] {
        let session = &result[mode];
        assert_eq!(session["stable"], true);
        assert_eq!(
            session["baseline"]["stdout"].as_str().unwrap().trim(),
            "1234"
        );
        let case = &session["cases"][0];
        assert_eq!(case["fault"], result["test"]["cases"][0]["fault"]);
        assert_eq!(case["run"]["delivery"], "condition_applied");
        assert_eq!(case["run"]["exit_code"], 0);
        assert_eq!(case["state_changed"], mode != "verify");
        assert_eq!(
            case["verdict"],
            if mode == "verify" {
                "handled"
            } else {
                "failed"
            }
        );
    }
    assert_eq!(result["verify"]["baseline_matches"], true);
    assert_eq!(result["verify"]["summary"]["exit_code"], 0);
    assert_ne!(
        result["test"]["source_sha256"],
        result["verify"]["source_sha256"]
    );
    assert_eq!(
        fs::read_to_string(root.join("total.json")).unwrap(),
        "original"
    );
    assert_eq!(
        fs::read_to_string(root.join(".fail-anything/report.json")).unwrap(),
        "existing suite"
    );
    assert_eq!(root.read_dir().unwrap().count(), 2);
}

#[test]
fn doctor_distinguishes_optional_programs_and_required_workspace() {
    let tmp = tempdir().unwrap();
    let root = tmp.path();
    let r = json(cli(root).arg("doctor").env("PATH", ""), 0);
    assert_eq!(r["version"], env!("CARGO_PKG_VERSION"));
    assert_eq!(r["ok"], true);
    for check in r["checks"].as_array().unwrap() {
        assert_eq!(check["ok"], check["required"], "{check:?}");
    }
    assert_eq!(root.read_dir().unwrap().count(), 0);
    fs::write(root.join(".fail-anything"), "reserved").unwrap();
    let bad = json(cli(root).arg("doctor").env("PATH", ""), 2);
    assert_eq!(bad["ok"], false);
    assert_eq!(
        fs::read_to_string(root.join(".fail-anything")).unwrap(),
        "reserved"
    );
}

#[test]
fn doctor_confirms_real_adapter_and_command_errors_are_actionable() {
    let tmp = tempdir().unwrap();
    let r = json(cli(tmp.path()).arg("doctor"), 0);
    assert!(
        r["checks"]
            .as_array()
            .unwrap()
            .iter()
            .any(|c| c["name"] == "Python adapter" && c["ok"] == true)
    );
    let out = cli(tmp.path())
        .env("PATH", "")
        .args(["test", "--", "python", "app.py"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(2));
    assert!(
        String::from_utf8(out.stderr)
            .unwrap()
            .contains("fail-anything doctor")
    );
}

#[test]
fn next_steps_retain_workspace_and_explain_state_checks() {
    let tmp = tempdir().unwrap();
    let work = tmp.path().join("my app");
    fs::create_dir(&work).unwrap();
    fs::write(work.join("app.py"), "open('out','w').write('1234')").unwrap();
    let out = cli(tmp.path())
        .args([
            "test",
            "--cwd",
            "my app",
            "--fault",
            "disk-full",
            "--",
            "python",
            "app.py",
        ])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1));
    let text = String::from_utf8(out.stdout).unwrap();
    assert!(text.contains("--check-json FILE"));
    assert!(
        text.contains("fail-anything replay 001 --verbose --cwd 'my app'"),
        "{text}"
    );
}
