use crate::{report, session::Session, workspace::Store};
use anyhow::{Result, bail, ensure};
use serde_json::{Value, json};
use std::io::{self, BufRead, Write};
use std::path::Path;

fn list(execute: bool) -> Value {
    let empty = json!({"type":"object","properties":{},"additionalProperties":false});
    let mut tools = vec![
        json!({"name":"report","description":"Read the local test report and captured evidence","inputSchema":empty}),
        json!({"name":"repair_brief","description":"Read a repair request for failed cases","inputSchema":empty}),
    ];
    if execute {
        tools.push(json!({"name":"replay","description":"Run a saved experiment against the current trusted project",
            "inputSchema":{"type":"object","properties":{"id":{"type":"integer","minimum":1}},"required":["id"],"additionalProperties":false}}));
        tools.push(json!({"name":"verify","description":"Run all saved experiments against the current trusted project","inputSchema":empty}));
    }
    json!({"tools":tools})
}

fn call(root: &Path, params: &Value, pinned: Option<&Session>) -> Result<String> {
    let store = Store::open(root)?;
    let name = params["name"]
        .as_str()
        .ok_or_else(|| anyhow::anyhow!("missing tool name"))?;
    let empty = json!({});
    let args = params.get("arguments").unwrap_or(&empty);
    ensure!(
        args.is_object() && (name == "replay" || args == &empty),
        "invalid arguments"
    );
    match name {
        "report" => Ok(serde_json::to_string(&Session::read(&store)?)?),
        "repair_brief" => Ok(report::brief(&Session::read(&store)?)),
        "verify" | "replay" => {
            let old = pinned.ok_or_else(|| anyhow::anyhow!("execution disabled"))?;
            ensure!(
                serde_json::to_value(Session::read(&store)?)? == serde_json::to_value(old)?,
                "saved test changed; restart server"
            );
            let id = if name == "replay" {
                let id = args["id"].as_u64().unwrap_or_default();
                ensure!(
                    (1..=256).contains(&id) && args == &json!({"id":id}),
                    "expected one integer id"
                );
                Some(id as usize)
            } else {
                None
            };
            let session = Session::start(&store, old.options.clone(), name, Some((old, id)))?;
            session.save(&store)?;
            Ok(serde_json::to_string(&session)?)
        }
        _ => bail!("unknown tool"),
    }
}

fn error(id: &Value, code: i32, message: &str) -> Value {
    json!({"jsonrpc":"2.0","id":id,"error":{"code":code,"message":message}})
}

pub fn serve(root: &Path, execute: bool) -> Result<()> {
    let pinned = if execute {
        Some(Session::read(&Store::open(root)?)?)
    } else {
        None
    };
    let mut initialized = false;
    let mut stdout = io::stdout().lock();
    for line in io::stdin().lock().lines() {
        let line = line?;
        let msg = serde_json::from_str::<Value>(&line);
        let reply = match msg {
            Err(_) => error(&Value::Null, -32700, "parse error"),
            Ok(m) if m["jsonrpc"] != "2.0" || !m["method"].is_string() => {
                error(&m["id"], -32600, "invalid request")
            }
            Ok(m) if m.get("id").is_none() => continue,
            Ok(m) => {
                let id = &m["id"];
                let ok = |r: Value| json!({"jsonrpc":"2.0","id":id,"result":r});
                match m["method"].as_str() {
                    Some("initialize") => {
                        let requested = m["params"]["protocolVersion"].as_str().unwrap_or_default();
                        let version = match requested {
                            "2024-11-05" | "2025-03-26" | "2025-06-18" | "2025-11-25" => requested,
                            _ => "2025-11-25",
                        };
                        initialized = true;
                        ok(
                            json!({"protocolVersion":version,"capabilities":{"tools":{}},
                            "serverInfo":{"name":"fail-anything","version":env!("CARGO_PKG_VERSION")}}),
                        )
                    }
                    Some("ping") => ok(json!({})),
                    _ if !initialized => error(id, -32600, "initialize first"),
                    Some("tools/list") => ok(list(execute)),
                    Some("tools/call") => {
                        let result = call(root, &m["params"], pinned.as_ref());
                        let failed = result.is_err();
                        let text = result.unwrap_or_else(|e| format!("{e:#}"));
                        ok(json!({"content":[{"type":"text","text":text}],"isError":failed}))
                    }
                    _ => error(id, -32601, "method not found"),
                }
            }
        };
        writeln!(stdout, "{reply}")?;
        stdout.flush()?;
    }
    Ok(())
}
