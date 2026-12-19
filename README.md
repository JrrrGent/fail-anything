# Fail Anything

[![Tests](https://github.com/JrrrGent/fail-anything/actions/workflows/ci.yml/badge.svg)](https://github.com/JrrrGent/fail-anything/actions/workflows/ci.yml)
[![MIT](https://img.shields.io/badge/license-MIT-34675c)](LICENSE)

**Find the failure. Replay it. Verify the fix.**

Give Fail Anything a command and disposable test data. It records the program's normal behavior, runs one fault per fresh project copy and saves what happened. Detection runs locally without an LLM, account or API key.

```sh
fail-anything test -- python app.py
fail-anything replay 007 --verbose
fail-anything verify
```

The [ledger example](examples/ledger) catches a write error, prints “Keeping previous totals” and exits successfully. Experiment `007` shows why that message is wrong.

```text
007  failed  partial-write  write "totals.json" #1
     required JSON is missing or invalid
     EOF while parsing a value at line 1 column 14
     exit 0
     Keeping previous totals
```

## Install

Download the Windows or Linux x86-64 archive from [GitHub Releases](https://github.com/JrrrGent/fail-anything/releases), extract it and place the executable on your PATH. The Python adapter ships inside the executable. Use Python 3.11–3.14 for the examples.

To build from source with Rust 1.89+ and a native linker, run the following in a checkout.

```sh
cargo install --path . --locked
fail-anything --help
```

## Try a real failure

From the checkout or extracted archive, run the ledger against its bundled fixtures.

```sh
cd examples/ledger
fail-anything scan -- python ledger.py
fail-anything test --check-json totals.json -- python ledger.py
fail-anything replay 007 --verbose
fail-anything report --json
```

The test and replay intentionally return exit 1. Inspect the original `totals.json` afterward. All writes in this demo happened in disposable copies.

The [HTTP example](examples/client) starts a loopback inventory service. Try `fail-anything test --cwd examples/client -- python client.py` from the repository root. Watch the client fall back to cached stock on connection errors and raise on HTTP 503.

> **Use trusted commands and disposable data.** A temporary project copy still runs with your permissions. External programs, absolute paths, native code and services can reach host resources. Use a disposable VM or container for stronger isolation. Never supply production credentials. [Safety and limits](docs/engine.md)

## On your project

Pick a short, deterministic command that finishes on its own. Run from the project directory or pass `--cwd PATH`. Use paths relative to that directory.

| Command | Purpose |
| --- | --- |
| `fail-anything scan -- python app.py` | Check the baseline and preview targets without injecting faults |
| `fail-anything test --fault missing,denied -- python app.py` | Limit the run to selected faults |
| `fail-anything test --without config.json -- node app.js` | Run any command with a copied input removed |
| `fail-anything test --env REGION --memory-mb 256 -- ./worker` | Test an existing variable's absence and a separate memory ceiling |
| `fail-anything report --verbose` | Read saved evidence, including captured output |
| `fail-anything replay 007` | Rerun one saved experiment on current source |
| `fail-anything fix --agent codex` | Prepare a local repair brief. Add `--launch` to open an agent |
| `fail-anything verify` | Rerun the saved suite and compare normal behavior with the original |
| `fail-anything mcp --config` | Print connection settings for an agent |

Use `--json` for machine-readable results and `test --help` for all fault names and limits. A new successful-baseline `test` replaces the current suite in `.fail-anything/report.json`. Replay, scan and verify write separate files.

### What gets tested

| Scope | Capabilities |
| --- | --- |
| Any executable | Copied input removal, environment omission, timeouts, process-tree cleanup, memory limits, output comparison and JSON integrity checks |
| CPython | Observed file opens, permission and missing-file errors, failed writes, failed replacements, selected environment lookups and missing child executables |
| Experimental CPython | Partial writes, sudden termination during writes, operation delays, loopback connect resets and timeout exceptions, HTTP 503 |
| Outside current coverage | Kernel-wide interception, arbitrary native operations, packet-level faults, exhaustive thread schedules and automatic proof of semantic correctness |

Process conditions must be requested explicitly. The tool distinguishes a condition applied to the process from a hook that actually fired. It never counts an unobserved hook as a successful test.

### Reading a result

- **Failed** means evidence such as an uncaught exception, crash, deadline violation or broken declared state check. Decide whether the observed behavior violates your application's contract.
- **Handled** means the observed response satisfied the configured checks. Declare expected error codes with `--accept-exit 7`.
- **Inconclusive** covers cases such as a missed trigger, a changed output, an unstable baseline or an unexplained nonzero exit. Use `--allow-output-change` only when differing stdout is expected.

For test, replay and verify, exit codes are `0` for all handled, `1` for a failure, `2` for setup or baseline errors and `3` for unresolved results or no experiments. Failures take priority over unresolved results. A successful scan or report returns `0`.

## Work with agents

[Codex and Claude Code guide](docs/agents.md) · [Shared agent skill](skills/fail-anything/SKILL.md) · [Engine and limitations](docs/engine.md) · [Open-source benchmarks](docs/benchmarks.md) · [Roadmap](docs/roadmap.md)

## Develop

```sh
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked -- --test-threads=3
```

Tests require `python` on PATH. The Rust executable orchestrates real subprocesses and embeds the standard-library Python adapter. The test suite uses temporary fixtures and a local HTTP server.

Inspired by [EL4CTEO's Fast Anything](https://github.com/EL4CTEO/fast-anything). Released under the [MIT license](LICENSE).
