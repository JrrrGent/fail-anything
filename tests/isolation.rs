//! CLI contracts and opt-in native probes. The latter must run outside nested
//! sandboxes, on hosts with the documented runtime and OS prerequisites.
use serde_json::{Value, json};
use std::{fs, process::Command};
use tempfile::{TempDir, tempdir};

fn run(dir: &TempDir, args: &[&str], code: i32) -> Value {
    let output = Command::new(env!("CARGO_BIN_EXE_fail-anything"))
        .current_dir(dir.path())
        .arg("--json")
        .args(args)
        .output()
        .unwrap();
    let result: Value =
        serde_json::from_slice(&output.stdout).unwrap_or_else(|_| panic!("{args:?}: {output:?}"));
    assert_eq!(
        output.status.code(),
        Some(code),
        "{args:?} {result} {}",
        String::from_utf8_lossy(&output.stderr)
    );
    result
}

#[test]
fn rejects_ambiguous_network_before_launch() {
    let dir = tempdir().unwrap();
    let error = run(
        &dir,
        &[
            "scan",
            "--network",
            "host",
            "--",
            "python",
            "-c",
            "print(1)",
        ],
        2,
    );
    assert!(
        error["error"].as_str().unwrap().contains("--network host"),
        "{error}"
    );
}

#[test]
fn old_reports_still_work_and_partial_sandbox_policies_cannot_replay() {
    let dir = tempdir().unwrap();
    fs::write(dir.path().join("input"), "ok").unwrap();
    let mut report = run(
        &dir,
        &[
            "test",
            "--without",
            "input",
            "--adapter",
            "process",
            "--",
            "python",
            "-c",
            "print(1)",
        ],
        0,
    );
    assert!(report["options"].get("isolation").is_none());
    assert!(report["baseline"].get("isolation").is_none());
    assert_eq!(run(&dir, &["report"], 0)["schema"], report["schema"]);
    let path = dir.path().join(".fail-anything/report.json");
    report["schema"] = json!(5);
    fs::write(&path, serde_json::to_vec(&report).unwrap()).unwrap();
    assert!(
        run(&dir, &["verify"], 2)["error"]
            .as_str()
            .unwrap()
            .contains("isolation")
    );
    report["options"]["isolation"] = json!({"sandbox":true,"read_only":true});
    report["baseline"]["isolation"] = json!({"network":"isolated","read_only":false,"backend":if cfg!(windows){"appcontainer"}else{"bubblewrap"}});
    fs::write(&path, serde_json::to_vec(&report).unwrap()).unwrap();
    let error = run(&dir, &["replay", "001"], 2);
    assert!(
        error["error"]
            .as_str()
            .unwrap()
            .contains(if cfg!(target_os = "macos") {
                "unavailable"
            } else {
                "isolation settings"
            }),
        "{error}"
    );
}

#[cfg(not(any(windows, target_os = "linux")))]
#[test]
fn sandbox_unavailable() {
    let dir = tempdir().unwrap();
    let error = run(
        &dir,
        &["scan", "--read-only", "--", "python", "-c", "print(1)"],
        2,
    );
    assert!(error["error"].as_str().unwrap().contains("unavailable"));
}

#[cfg(any(windows, target_os = "linux"))]
mod native {
    use super::*;
    use std::net::TcpListener;

    #[test]
    #[ignore = "needs native sandbox and system Node"]
    fn read_only_scratch_raw_network_and_argument_boundaries() {
        let server = TcpListener::bind("127.0.0.1:0").unwrap();
        let control = std::net::TcpStream::connect(server.local_addr().unwrap()).unwrap();
        drop(server.accept().unwrap());
        drop(control);
        let port = server.local_addr().unwrap().port().to_string();
        let other = tempdir().unwrap();
        let sentinel = other.path().join("external.txt");
        fs::write(&sentinel, "original").unwrap();
        let dir = tempdir().unwrap();
        fs::write(dir.path().join("data"), "ok").unwrap();
        let script = r#"
const fs=require('node:fs'),assert=require('node:assert/strict');
const [port,external,...args]=process.argv.slice(1);
assert.deepEqual(args,['','a b','a"b','end \\','💡']);
assert.equal(fs.readFileSync('data','utf8'),'ok');
for(const file of ['data','new',external]){
    assert.throws(()=>fs.writeFileSync(file,'no'),e=>['EPERM','EACCES','EROFS','ENOENT'].includes(e.code));
}
const scratch=require('node:path').join(process.env.HOME,'ok');
fs.writeFileSync(scratch,'yes');
assert.equal(fs.readFileSync(scratch,'utf8'),'yes');
const socket=require('node:net').connect(+port,'127.0.0.1');
socket.on('connect',()=>process.exit(41));
socket.on('error',e=>{
    assert.ok(['EACCES','EPERM','ECONNREFUSED','ENETUNREACH','EHOSTUNREACH','ETIMEDOUT'].includes(e.code),e.code);
    console.log('blocked');
});
socket.setTimeout(3000,()=>process.exit(42));
"#;
        let r = run(
            &dir,
            &[
                "scan",
                "--read-only",
                "--adapter",
                "process",
                "--",
                "node",
                "-e",
                script,
                &port,
                sentinel.to_str().unwrap(),
                "",
                "a b",
                "a\"b",
                "end \\",
                "💡",
            ],
            0,
        );
        assert_eq!(r["baseline"]["stdout"].as_str().unwrap().trim(), "blocked");
        assert_eq!(r["baseline"]["isolation"]["read_only"], true);
        assert_eq!(r["baseline"]["isolation"]["network"], "isolated");
        assert_eq!(fs::read_to_string(sentinel).unwrap(), "original");
        server.set_nonblocking(true).unwrap();
        assert_eq!(
            server.accept().unwrap_err().kind(),
            std::io::ErrorKind::WouldBlock
        );
    }

    #[test]
    #[ignore = "needs native sandbox and system Node"]
    fn sandboxed_injection_replay_and_verified_fix() {
        let dir = tempdir().unwrap();
        fs::write(dir.path().join("fail-anything.toml"), "sandbox = true\n").unwrap();
        let app = dir.path().join("app.js");
        fs::write(
            &app,
            "try{require('fs').writeFileSync('out.json','1234')}catch{}",
        )
        .unwrap();
        let test = run(
            &dir,
            &[
                "test",
                "--fault",
                "partial-write",
                "--check-json",
                "out.json",
                "--",
                "node",
                "app.js",
            ],
            1,
        );
        let replay = run(&dir, &["replay", "001"], 1);
        fs::write(&app,"const save=()=>require('fs').writeFileSync('out.json','1234'); try{save()}catch{save()}").unwrap();
        let verify = run(&dir, &["verify"], 0);
        for r in [&test, &replay, &verify] {
            assert_eq!(r["schema"], 5);
            assert_eq!(r["cases"][0]["run"]["delivery"], "injected");
            let p = &r["baseline"]["isolation"];
            assert_eq!(p["network"], "isolated");
            assert_eq!(p["read_only"], false);
            for run in [
                &r["control"],
                &r["additional_baselines"][0],
                &r["cases"][0]["run"],
            ] {
                assert_eq!(run["isolation"], *p);
            }
        }
        assert_eq!(verify["baseline_matches"], true);
        assert!(!dir.path().join("out.json").exists());
    }

    #[test]
    #[ignore = "needs native sandbox and system Node"]
    fn deadlines_are_enforced() {
        let dir = tempdir().unwrap();
        let r = run(
            &dir,
            &[
                "scan",
                "--network",
                "isolated",
                "--timeout-ms",
                "1000",
                "--adapter",
                "process",
                "--",
                "node",
                "-e",
                "setInterval(()=>{},10000)",
            ],
            2,
        );
        assert_eq!(r["baseline"]["timed_out"], true);
    }

    #[cfg(windows)]
    #[test]
    #[ignore = "needs native AppContainer and a standard Windows CPython installation"]
    fn portable_python_and_checker_both_use_the_sandbox() {
        let dir = tempdir().unwrap();
        // A per-user interpreter's DLLs may be inaccessible to packaged apps.
        // Build a minimal portable copy without granting access to the installation.
        let staged = Command::new("python")
            .args(["-I", "-c", include_str!("support/portable_python.py")])
            .arg(dir.path().join("py"))
            .status()
            .unwrap();
        assert!(staged.success());
        fs::write(dir.path().join("app.py"), "print(open('data').read())").unwrap();
        fs::write(dir.path().join("data"), "ok").unwrap();
        fs::write(
            dir.path().join("assert.py"),
            r#"
try:
    open("forbidden", "w")
except PermissionError:
    pass
else:
    assert False
"#,
        )
        .unwrap();
        let result = run(
            &dir,
            &[
                "test",
                "--read-only",
                "--assert",
                "assert.py",
                "--fault",
                "missing",
                "--",
                "py/python.exe",
                "app.py",
            ],
            1,
        );
        assert_eq!(result["baseline"]["assertion"], "passed");
        assert_eq!(result["cases"][0]["run"]["delivery"], "injected");
        assert_eq!(result["cases"][0]["run"]["assertion"], "passed");
    }

    #[cfg(target_os = "linux")]
    #[test]
    #[ignore = "needs native bubblewrap and system Python"]
    fn linux_explicit_host_network_and_restricted_assertion() {
        let dir = tempdir().unwrap();
        let server = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = server.local_addr().unwrap().port().to_string();
        fs::write(dir.path().join("check.py"),"try:\n open('new','w')\nexcept OSError as e:\n assert e.errno==30\nelse:\n assert False\n").unwrap();
        let r = run(
            &dir,
            &[
                "scan",
                "--sandbox",
                "--read-only",
                "--assert",
                "check.py",
                "--network",
                "host",
                "--adapter",
                "process",
                "--",
                "/usr/bin/python3",
                "-c",
                "import socket,sys; socket.create_connection(('127.0.0.1',int(sys.argv[1])),1).close()",
                &port,
            ],
            0,
        );
        assert_eq!(r["baseline"]["isolation"]["network"], "host");
        assert_eq!(r["baseline"]["assertion"], "passed");
    }
}
