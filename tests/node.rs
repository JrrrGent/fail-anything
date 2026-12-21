//! End-to-end adapter contracts. Every assertion uses the installed Node
//! executable and the public CLI, including control runs and replay.
use serde_json::{Value, json};
use std::{fs, process::Command};
use tempfile::{TempDir, tempdir};

fn available(name: &str) -> bool {
    Command::new(name)
        .arg("--version")
        .output()
        .is_ok_and(|o| o.status.success())
}

fn project(file: &str, source: &str) -> TempDir {
    let dir = tempdir().unwrap();
    fs::write(dir.path().join(file), source).unwrap();
    fs::write(dir.path().join("input"), "original").unwrap();
    dir
}

fn cli(dir: &TempDir) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_fail-anything"));
    cmd.current_dir(dir.path())
        .env("FA_NODE_KEY", "present")
        .arg("--json");
    cmd
}

fn run(dir: &TempDir, args: &[&str], code: i32) -> Value {
    let output = cli(dir).args(args).output().unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    let report: Value = serde_json::from_slice(&output.stdout)
        .unwrap_or_else(|_| panic!("{args:?}: {stdout} {stderr}"));
    assert_eq!(
        output.status.code(),
        Some(code),
        "{args:?}: {report} {stderr}"
    );
    if code != 2 && report["options"]["adapter"] == "node" {
        assert_eq!(report["stable"], true, "{report}");
        assert!(
            report["baseline"]["runtime"]
                .as_str()
                .unwrap()
                .starts_with("node v")
        );
    }
    report
}

fn delivered(report: &Value, count: usize) {
    let cases = report["cases"].as_array().unwrap();
    assert_eq!(cases.len(), count, "{report}");
    for case in cases {
        assert_eq!(case["run"]["delivery"], "injected", "{case}");
    }
}

#[test]
fn silent_corruption_replays_and_requires_the_same_trigger_after_repair() {
    let dir = project(
        "app.js",
        r#"
const fs = require('node:fs');
try { fs.writeFileSync('out.json','1234') } catch {}
"#,
    );
    let report = run(
        &dir,
        &[
            "test",
            "--check-json",
            "out.json",
            "--fault",
            "partial-write,interrupt-write",
            "--",
            "node",
            "app.js",
        ],
        1,
    );
    delivered(&report, 2);
    assert_eq!(report["summary"]["failed"], 2);
    assert_eq!(report["cases"][0]["run"]["exit_code"], 0);
    assert_eq!(report["cases"][1]["run"]["exit_code"], 86);
    assert_eq!(
        report["cases"][0]["run"]["json_errors"]["out.json"],
        "JSON value differs from clean baseline"
    );
    assert!(!dir.path().join("out.json").exists());
    let replay = run(&dir, &["replay", "001"], 1);
    assert_eq!(replay["cases"][0]["fault"], report["cases"][0]["fault"]);
    fs::write(
        dir.path().join("app.js"),
        "require('fs').writeFileSync('out.json','1234')",
    )
    .unwrap();
    run(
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
    fs::write(
        dir.path().join("app.js"),
        "const save=()=>require('fs').writeFileSync('out.json','1234'); try{save()}catch{save()}",
    )
    .unwrap();
    let fixed = run(&dir, &["verify"], 0);
    delivered(&fixed, 1);
    assert_eq!(fixed["baseline_matches"], true);
    fs::write(
        dir.path().join("app.js"),
        "require('fs').writeFileSync('other','1234');require('fs').renameSync('other','out.json')",
    )
    .unwrap();
    let missed = run(&dir, &["verify"], 3);
    assert_eq!(missed["cases"][0]["run"]["delivery"], "missed");
}

#[test]
fn esm_promises_urls_rename_and_delay() {
    let dir = project(
        "app.mjs",
        r#"
import {readFile, writeFile, rename} from 'node:fs/promises';
const expected = new Set(['ENOENT','EACCES','ENOSPC','EIO']);
try {
  const data = await readFile(new URL('input', import.meta.url));
  await writeFile('stage',data);
  await rename('stage','result');
} catch (e) { if (!expected.has(e.code)) throw e; console.error(e.code) }
"#,
    );
    let result = run(
        &dir,
        &[
            "test",
            "--fault",
            "missing,denied,disk-full,replace-error,partial-write,delay",
            "--delay-ms",
            "20",
            "--",
            "node",
            "app.mjs",
        ],
        0,
    );
    delivered(&result, 8);
    assert_eq!(
        result["baseline"]["observations"].as_array().unwrap().len(),
        3
    );
    for case in result["cases"].as_array().unwrap() {
        let expected = match case["fault"]["kind"].as_str().unwrap() {
            "missing" => "ENOENT",
            "denied" => "EACCES",
            "disk-full" => "ENOSPC",
            "delay" => "",
            _ => "EIO",
        };
        assert_eq!(case["run"]["stderr"].as_str().unwrap().trim(), expected);
    }
}

#[test]
fn callback_io_is_asynchronous_and_append_is_counted_once() {
    let dir = project(
        "app.cjs",
        r#"
const fs=require('fs');
let sync=true;
fs.readFile('input','utf8',(err,data)=>{
  if(sync) throw Error('synchronous callback');
  if(err) return console.error(err.code);
  fs.appendFile('output', data, err=>{
    if(err) console.error(err.code,fs.existsSync('output')?fs.readFileSync('output','utf8'):'empty')
  });
});
sync=false;
"#,
    );
    let result = run(
        &dir,
        &[
            "test",
            "--fault",
            "missing,disk-full,partial-write,delay",
            "--delay-ms",
            "15",
            "--",
            "node",
            "app.cjs",
        ],
        0,
    );
    delivered(&result, 5);
    assert_eq!(
        result["baseline"]["observations"].as_array().unwrap().len(),
        2
    );
    assert!(
        result["cases"]
            .as_array()
            .unwrap()
            .iter()
            .any(|c| c["run"]["stderr"].as_str().unwrap().contains("EIO orig"))
    );
}

#[test]
fn callback_cancelled_by_exit_cannot_verify_recovery() {
    let dir = project(
        "app.js",
        "require('node:fs').readFile('input', () => {}); process.exit(0)",
    );
    let result = run(
        &dir,
        &["test", "--fault", "missing", "--", "node", "app.js"],
        3,
    );
    assert_eq!(result["cases"][0]["run"]["delivery"], "missed");
    assert_eq!(result["summary"]["inconclusive"], 1);
}

#[test]
fn single_byte_and_failed_prefix_are_not_evidence() {
    let dir = project(
        "app.cjs",
        r#"
const fs=require('fs');
fs.writeFileSync('tiny','1');
try { fs.writeFileSync('input','1234',{flag:'wx'}) } catch {}
"#,
    );
    let result = run(
        &dir,
        &[
            "test",
            "--fault",
            "partial-write,interrupt-write",
            "--",
            "node",
            "app.cjs",
        ],
        3,
    );
    assert_eq!(result["summary"]["inconclusive"], 4);
    for case in result["cases"].as_array().unwrap() {
        assert_eq!(case["run"]["delivery"], "missed");
    }
}

#[test]
fn env_occurrence_and_uncaught_error_evidence() {
    let dir = project(
        "main.js",
        r#"
const fs=require('fs');
for (let i=0;i<2;i++) {
  if(process.env.FA_NODE_KEY===undefined) throw new RangeError('missing variable '+i);
  fs.readFileSync('input');
}
"#,
    );
    let result = run(
        &dir,
        &[
            "test",
            "--env",
            "FA_NODE_KEY",
            "--fault",
            "unset,missing",
            "--occurrence",
            "2",
            "--",
            "node",
            "main.js",
        ],
        1,
    );
    delivered(&result, 2);
    assert_eq!(result["summary"]["failed"], 2);
    assert_eq!(
        result["cases"][0]["run"]["exceptions"],
        json!(["RangeError"])
    );
    assert!(
        result["cases"][0]["run"]["stderr"]
            .as_str()
            .unwrap()
            .contains("missing variable 1")
    );
    assert_eq!(result["cases"][1]["fault"]["site"]["occurrence"], 2);
}

#[test]
fn subprocess_errors_keep_sync_and_event_contracts() {
    let dir = project(
        "child.mjs",
        r#"
import {spawn,spawnSync,execFile,execFileSync} from 'node:child_process';
const args=['-e',''];
const check=e=>{if(e?.code!=='ENOENT')throw e;console.error(e.code)};
const result=spawnSync(process.execPath,args);
if(result.error)check(result.error);
try{execFileSync(process.execPath,args)}catch(e){check(e)}
spawn(process.execPath,args).on('error',check);
execFile(process.execPath,args,e=>{if(e)check(e)});
"#,
    );
    for occurrence in ["1", "2", "3", "4"] {
        let result = run(
            &dir,
            &[
                "test",
                "--fault",
                "missing-executable",
                "--occurrence",
                occurrence,
                "--",
                "node",
                "child.mjs",
            ],
            0,
        );
        delivered(&result, 1);
        assert_eq!(
            result["cases"][0]["run"]["stderr"].as_str().unwrap().trim(),
            "ENOENT"
        );
    }
}

#[test]
fn http_and_fetch_deliver_faults_against_live_loopback_server() {
    for client in ["fetch", "http"] {
        let dir = project(
            "client.mjs",
            &format!(
                "const client='{client}';\n{}",
                r#"
import http from 'node:http';
const server=http.createServer((req,res)=>res.end("ok"));
server.listen(0,'127.0.0.1',async ()=>{
  const url='http://127.0.0.1:'+server.address().port+'/';
  try {
    if(client==='fetch'){
      const res=await fetch(url);
      console.error(res.status,await res.text());
    } else await new Promise((resolve,reject)=>{
      http.get(url,res=>{
        let body='';
        res.on('data',d=>body+=d);
        res.on('end',()=>{console.error(res.statusCode,body);resolve()});
      }).on('error',reject);
    });
  } catch(e){ console.error(e.cause?.code||e.code) }
  finally {server.close();server.closeAllConnections()}
});
"#
            ),
        );
        let result = run(
            &dir,
            &[
                "test",
                "--timeout-ms",
                "4000",
                "--delay-ms",
                "20",
                "--",
                "node",
                "client.mjs",
            ],
            0,
        );
        delivered(&result, 4);
        for case in result["cases"].as_array().unwrap() {
            let expected = match case["fault"]["kind"].as_str().unwrap() {
                "reset" => "ECONNRESET",
                "timeout" => "ETIMEDOUT",
                "delay" => "200 ok",
                "http-503" => "503 ok",
                _ => panic!("{case}"),
            };
            assert_eq!(
                case["run"]["stderr"].as_str().unwrap().trim(),
                expected,
                "{client}: {case}"
            );
        }
    }
}

#[test]
fn guards_block_external_writes_and_remote_fetch_before_delivery() {
    let dir = project(
        "app.mjs",
        r#"
import {writeFileSync} from 'node:fs';
for(const op of [()=>writeFileSync('../outside','no'),()=>fetch('http://invalid.example.invalid/')]){
  try{await op();throw Error('unexpected success')}catch(e){if(e.code!=='EACCES')throw e}
}
"#,
    );
    let result = run(&dir, &["scan", "--", "node", "app.mjs"], 0);
    assert_eq!(result["available"], 0);
}

#[test]
fn process_override_and_legacy_node_reports_stay_process_only() {
    let dir = project(
        "main.js",
        "if(process.env.FA_NODE_KEY)require('fs').readFileSync('input')",
    );
    let mut result = run(
        &dir,
        &[
            "test",
            "--env",
            "FA_NODE_KEY",
            "--adapter",
            "process",
            "--",
            "node",
            "main.js",
        ],
        0,
    );
    assert!(result["baseline"]["runtime"].is_null());
    result["options"]["adapter"] = json!("auto");
    fs::write(
        dir.path().join(".fail-anything/report.json"),
        serde_json::to_vec(&result).unwrap(),
    )
    .unwrap();
    let replay = run(&dir, &["verify"], 0);
    assert_eq!(replay["options"]["adapter"], "process");
    assert_eq!(replay["cases"][0]["run"]["delivery"], "condition_applied");
}

fn native_ts() -> bool {
    Command::new("node")
        .args(["-e", "process.exit(process.features.typescript?0:1)"])
        .status()
        .unwrap()
        .success()
}

const TS: &str = r#"
import {readFileSync} from 'node:fs';
const file:string = 'input';
try { readFileSync(file) } catch(e) { console.error((e as NodeJS.ErrnoException).code) }
"#;

fn launcher(dir: &TempDir, command: &[&str]) {
    // Include startup of the script runner and its child on slow CI hosts.
    let mut args = vec!["test", "--timeout-ms", "30000", "--fault", "missing", "--"];
    args.extend_from_slice(command);
    let result = run(dir, &args, 0);
    delivered(&result, 1);
    assert_eq!(
        result["baseline"]["observations"],
        json!([{"op":"read","target":"input","occurrence":1}])
    );
    assert!(
        result["cases"][0]["run"]["stderr"]
            .as_str()
            .unwrap()
            .contains("ENOENT")
    );
}

#[test]
fn typescript_native_and_tsx() {
    let dir = project("app.ts", TS);
    if let Ok(major) = std::env::var("FA_NODE_MAJOR") {
        let version = Command::new("node").arg("--version").output().unwrap();
        assert!(String::from_utf8_lossy(&version.stdout).starts_with(&format!("v{major}.")));
        assert!(
            native_ts(),
            "native TypeScript must be available in the Node matrix"
        );
    }
    fs::write(dir.path().join("package.json"), r#"{"type":"module"}"#).unwrap();
    if native_ts() {
        launcher(&dir, &["node", "app.ts"]);
    }
    if available(if cfg!(windows) { "tsx.cmd" } else { "tsx" }) {
        launcher(&dir, &["tsx", "app.ts"]);
    } else {
        assert!(std::env::var_os("FA_REQUIRE_TSX").is_none(), "tsx missing");
    }
}

#[test]
fn npm_script_instruments_the_app_once() {
    if !available(if cfg!(windows) { "npm.cmd" } else { "npm" }) {
        assert!(std::env::var_os("FA_NODE_MAJOR").is_none(), "npm missing");
        return;
    }
    let dir = project(
        "app.cjs",
        "try{require('node:fs').readFileSync('input')}catch(e){console.error(e.code)}",
    );
    fs::write(
        dir.path().join("package.json"),
        r#"{"scripts":{"test":"node app.cjs"}}"#,
    )
    .unwrap();
    launcher(&dir, &["npm", "test"]);
    // Targets stay relative to the snapshot even if a launcher changes cwd.
    fs::create_dir(dir.path().join("nested")).unwrap();
    fs::write(
        dir.path().join("nested/main.js"),
        "try{require('node:fs').readFileSync('../input')}catch(e){console.error(e.code)}",
    )
    .unwrap();
    fs::write(
        dir.path().join("package.json"),
        r#"{"scripts":{"test":"cd nested && node main.js"}}"#,
    )
    .unwrap();
    launcher(&dir, &["npm", "test"]);
    fs::write(
        dir.path().join("package.json"),
        r#"{"scripts":{"test":"node app.cjs && node app.cjs"}}"#,
    )
    .unwrap();
    let output = cli(&dir)
        .args(["scan", "--timeout-ms", "30000", "--", "npm", "test"])
        .output()
        .unwrap();
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stdout).contains("multiple Node entry points"));
}

#[test]
fn shipped_examples_detect_wrong_totals_even_when_the_error_was_caught() {
    let dir = project("ledger.js", include_str!("../examples/node/ledger.js"));
    for (name, data) in [
        ("orders.json", include_str!("../examples/node/orders.json")),
        ("ledger.ts", include_str!("../examples/node/ledger.ts")),
        (
            "package.json",
            include_str!("../examples/node/package.json"),
        ),
    ] {
        fs::write(dir.path().join(name), data).unwrap();
    }
    for file in ["ledger.js", "ledger.ts"] {
        if file == "ledger.ts" && !native_ts() {
            continue;
        }
        let result = run(
            &dir,
            &[
                "test",
                "--fault",
                "partial-write",
                "--check-json",
                "total.json",
                "--",
                "node",
                file,
            ],
            1,
        );
        delivered(&result, 1);
        let case = &result["cases"][0];
        assert_eq!(case["run"]["exit_code"], 0);
        assert_eq!(case["state_changed"], true);
        assert_eq!(case["run"]["stderr"].as_str().unwrap().trim(), "EIO");
        assert_eq!(
            case["run"]["json_errors"]["total.json"],
            "JSON value differs from clean baseline"
        );
        assert!(!dir.path().join("total.json").exists());
    }
}

#[test]
fn node_test_and_dependency_changes_are_checked() {
    let dir = project(
        "app.test.cjs",
        r#"
const test=require('node:test');
test('read',()=>{
  try{require('fs').readFileSync('input')}catch(e){if(e.code!=='ENOENT')throw e}
});
"#,
    );
    let config = dir.path().join("tsconfig.json");
    fs::write(&config, "{}").unwrap();
    let result = run(
        &dir,
        &[
            "test",
            "--fault",
            "missing",
            "--",
            "node",
            "--test",
            "--test-reporter=dot",
            "app.test.cjs",
        ],
        0,
    );
    delivered(&result, 1);
    fs::write(config, r#"{"compilerOptions":{"strict":true}}"#).unwrap();
    let verify = run(&dir, &["verify"], 3);
    assert_eq!(verify["baseline_matches"], false);
    assert_eq!(verify["summary"]["inconclusive"], 1);
}

#[test]
fn module_loading_is_not_an_app_read_and_promises_keep_their_contract() {
    let dir = project(
        "main.cjs",
        r#"
const assert = require('node:assert/strict');
const fs = require('node:fs');
const data = require('./data.json');
const read = require('node:util').promisify(fs.readFile);
(async()=>{
  assert.equal(process.env.FAIL_ANYTHING_FAULT, undefined);
  assert.equal(process.env.NODE_OPTIONS, undefined);
  assert.equal(await read('input','utf8'),'original');
  assert.equal(await fs.promises.readFile('input','utf8'),'original');
  fs.appendFileSync('file',data.text);
  assert.equal(fs.readFileSync('file','utf8'),data.text);
  const fd=fs.openSync('input','r');
  try {assert.equal(fs.readFileSync(fd,'utf8'),'original')} finally {fs.closeSync(fd)}
})();
"#,
    );
    fs::write(dir.path().join("data.json"), r#"{"text":"héllo"}"#).unwrap();
    let report = run(&dir, &["scan", "--", "node", "main.cjs"], 0);
    assert_eq!(
        report["baseline"]["observations"],
        json!([
            {"op":"read","target":"input","occurrence":1},
            {"op":"read","target":"input","occurrence":2},
            {"op":"write","target":"file","occurrence":1},
            {"op":"read","target":"file","occurrence":1}
        ])
    );
}
