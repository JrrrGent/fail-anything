use crate::execution::{Run, prepare_command};
use crate::plan::Options;
use crate::process;
use crate::workspace::{Snapshot, file_inside, read_bounded};
use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize, de};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

const LIMIT: u64 = 8 * 1024 * 1024;

// Parsing straight into Value would silently discard all but the last
// occurrence of a key. Check nested objects before comparing or compiling.
struct UniqueKeys;

impl<'de> Deserialize<'de> for UniqueKeys {
    fn deserialize<D: de::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        d.deserialize_any(UniqueKeys)
    }
}

impl<'de> de::Visitor<'de> for UniqueKeys {
    type Value = Self;
    fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str("JSON with unique object keys")
    }
    fn visit_map<M: de::MapAccess<'de>>(self, mut map: M) -> Result<Self, M::Error> {
        let mut keys = BTreeSet::new();
        while let Some(key) = map.next_key::<String>()? {
            if !keys.insert(key) {
                return Err(de::Error::custom("duplicate JSON object key"));
            }
            map.next_value::<Self>()?;
        }
        Ok(self)
    }
    fn visit_seq<S: de::SeqAccess<'de>>(self, mut seq: S) -> Result<Self, S::Error> {
        while seq.next_element::<Self>()?.is_some() {}
        Ok(self)
    }
    fn visit_unit<E>(self) -> Result<Self, E> {
        Ok(self)
    }
    fn visit_bool<E>(self, _: bool) -> Result<Self, E> {
        Ok(self)
    }
    fn visit_str<E>(self, _: &str) -> Result<Self, E> {
        Ok(self)
    }
    fn visit_i64<E>(self, _: i64) -> Result<Self, E> {
        Ok(self)
    }
    fn visit_u64<E>(self, _: u64) -> Result<Self, E> {
        Ok(self)
    }
    fn visit_f64<E>(self, _: f64) -> Result<Self, E> {
        Ok(self)
    }
}

fn parse(bytes: &[u8]) -> Result<serde_json::Value> {
    serde_json::from_slice::<UniqueKeys>(bytes)?;
    Ok(serde_json::from_slice(bytes)?)
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Assertion {
    Passed,
    Failed,
    Error,
    Timeout,
}

pub struct Checks {
    pub hashes: BTreeMap<String, String>,
    outputs: BTreeMap<String, Vec<jsonschema::Validator>>,
    script: Option<PathBuf>,
}

fn digest(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

impl Checks {
    // Resolve contracts against the untouched snapshot, never the application's
    // working directory. Reuse compiled schemas across all cases.
    pub fn load(source: &Snapshot, opts: &Options) -> Result<Self> {
        let mut hashes = BTreeMap::new();
        let mut outputs = BTreeMap::<String, Vec<jsonschema::Validator>>::new();
        for name in &opts.check_json {
            outputs.entry(name.clone()).or_default();
        }
        for mapping in &opts.schema {
            let (name, path) = mapping.split_once('=').context("expected OUTPUT=SCHEMA")?;
            let bytes = read_bounded(&source.file(path)?, LIMIT)?;
            let schema = parse(&bytes).with_context(|| format!("invalid JSON in {path}"))?;
            let validator = jsonschema::validator_for(&schema)
                .map_err(|err| anyhow::anyhow!("invalid schema {path}: {err}"))?;
            outputs.entry(name.into()).or_default().push(validator);
            hashes.insert(path.to_string(), digest(&bytes));
        }
        let script = if let Some(name) = &opts.assertion {
            let path = source
                .file(name)
                .with_context(|| format!("missing assertion {name}"))?;
            let bytes = read_bounded(&path, LIMIT)?;
            ensure!(!bytes.is_empty(), "empty assertion script");
            hashes.insert(name.clone(), digest(&bytes));
            Some(path)
        } else {
            None
        };
        Ok(Self {
            hashes,
            outputs,
            script,
        })
    }

    pub fn evaluate(&self, work: &Path, home: &Path, opts: &Options, run: &mut Run) -> Result<()> {
        for (name, validators) in &self.outputs {
            let check = (|| -> Result<()> {
                let bytes = read_bounded(&file_inside(work, name)?, LIMIT)?;
                run.json_sha256.insert(name.clone(), digest(&bytes));
                let value = parse(&bytes)?;
                // serde_json's default BTreeMap orders keys recursively. With
                // arbitrary_precision, large numbers never round through f64.
                run.json_value_sha256
                    .insert(name.clone(), digest(&serde_json::to_vec(&value)?));
                for validator in validators {
                    if let Err(e) = validator.validate(&value) {
                        bail!(
                            "schema {} failed at {:?} (rule {})",
                            e.kind().keyword(),
                            e.instance_path().to_string(),
                            e.schema_path()
                        );
                    }
                }
                Ok(())
            })();
            if let Err(error) = check {
                run.json_errors.insert(name.clone(), error.to_string());
            }
        }
        if let Some(script) = &self.script {
            // A normal return must be observed. sys.exit(0), os._exit(0),
            // an import failure or a checker crash must never count as a pass.
            let python = ["python".to_owned()];
            let interpreter = if opts.python() {
                &opts.command[..1]
            } else {
                &python
            };
            let mut cmd = prepare_command(interpreter, &[], work, home)?;
            cmd.args(["-I", "-B", "-c", include_str!("../adapters/assertion.py")])
                .arg(script);
            let out = process::run(&mut cmd, opts.timeout_ms, None)
                .context("running Python assertion")?;
            run.assertion = Some(if out.timeout {
                Assertion::Timeout
            } else {
                match (out.status.code(), out.stdout.lines().last()) {
                    (Some(0), Some("FAIL_ANYTHING_CHECK_PASSED")) => Assertion::Passed,
                    (Some(1), Some("FAIL_ANYTHING_CHECK_FAILED")) => Assertion::Failed,
                    _ => Assertion::Error,
                }
            });
        }
        Ok(())
    }
}

#[test]
fn nested_ambiguous_values_are_rejected() {
    assert!(parse(br#"[{"total":12,"\u0074otal":1234}]"#).is_err());
    assert!(parse(br#"[null,true,false,-5,2.52,{"total":12},{"total":1234}]"#).is_ok());
}
