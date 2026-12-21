use crate::{
    Cli,
    execution::Run,
    session::{Session, VerificationRecord},
};
use anyhow::Result;
use serde_json::{Value, json};

fn evidence(run: &Run, base: &Run, verbose: bool) -> Value {
    // Whitelist the evidence used by the viewer. Keep command arguments,
    // inherited environment fingerprints and config values out of the export.
    json!({
        "duration":run.duration_ms,"delivery":run.delivery,
        "exit":run.exit_code,"signal":run.signal,"timeout":run.timed_out,
        "exceptions":run.exceptions,"assertion":run.assertion,
        "jsonErrors":run.json_errors,"json":run.json_value_sha256,"raw":run.json_sha256,
        "jsonText":verbose.then_some(&run.json_text),
        "state":run.state,"truncated":run.truncated,"nonUtf8":run.non_utf8,
        "stdoutChanged":run.stdout!=base.stdout,"stderrChanged":run.stderr!=base.stderr,
        "stdout":verbose.then_some(&run.stdout),"stderr":verbose.then_some(&run.stderr),
        "ready":run.adapter_ready,"clean":run.clean()
    })
}

pub fn render(s: &Session, history: &[VerificationRecord], cli: &Cli) -> Result<String> {
    let base = &s.baseline;
    let clean = s
        .control
        .iter()
        .chain(std::iter::once(base))
        .chain(&s.additional_baselines)
        .map(|r| evidence(r, base, cli.verbose))
        .collect::<Vec<_>>();
    let cases = s
        .cases
        .iter()
        .map(|case| {
            let trials = case
                .trials()
                .into_iter()
                .map(|(number, verdict, reason, run)| {
                    json!({"number":number,"verdict":verdict,"reason":reason,
                    "run":evidence(run,base,cli.verbose)})
                })
                .collect::<Vec<_>>();
            json!({
                "id":case.id,"fault":case.fault,"verdict":case.verdict,
                "replay":super::replay(&case.id,&cli.cwd),"trials":trials,
                "selected":case.representative_trial,"mixed":case.mixed_outcomes
            })
        })
        .collect::<Vec<_>>();
    let data = json!({
        "source":if s.mode=="test" && !base.clean() {"baseline-error"}else{&s.mode},
        "version":s.version,"started":s.started_ms,"platform":s.platform,
        "isolation":base.isolation.map(|p| p.to_string()),
        "runtime":base.runtime,"adapter":s.options.runtime(),"summary":s.summary,
        "stable":s.stable,"matches":s.baseline_matches,"issues":s.baseline_issues,
        "history":history,"clean":clean,"base":usize::from(s.control.is_some()),
        "cases":cases,"verbose":cli.verbose,"overflow":base.trace_overflow,
        "operations":base.observations.len(), "available":s.available,
    });
    // The HTML tokenizer still recognizes </script> inside JSON strings.
    // Substitute the serialized payload last so template tokens stay inert.
    let safe = serde_json::to_string(&data)?
        .replace('&', r"\u0026")
        .replace('<', r"\u003c")
        .replace('>', r"\u003e");
    let mut random = [0; 16];
    getrandom::fill(&mut random).map_err(|e| anyhow::anyhow!("creating report nonce ({e})"))?;
    let nonce = format!("{:032x}", u128::from_le_bytes(random));
    Ok(include_str!("viewer.html")
        .replace("/* VIEWER_CSS */", include_str!("viewer.css"))
        .replace("/* VIEWER_JS */", include_str!("viewer.js"))
        .replace("__NONCE__", &nonce)
        .replacen("__EVIDENCE__", &safe, 1))
}
