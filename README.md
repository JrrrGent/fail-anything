<h1 align="center">Fail Anything</h1>
<p align="center"><strong>Find the failure. Replay it. Verify the fix.</strong></p>
<p align="center">
  <a href="https://github.com/JrrrGent/fail-anything/releases/latest"><img alt="Latest release" src="https://img.shields.io/github/v/release/JrrrGent/fail-anything?label=release"></a>
  <a href="https://github.com/JrrrGent/fail-anything/actions/workflows/ci.yml"><img alt="Tests" src="https://github.com/JrrrGent/fail-anything/actions/workflows/ci.yml/badge.svg?branch=main"></a>
  <a href="https://pypi.org/project/fail-anything/"><img alt="PyPI" src="https://img.shields.io/pypi/v/fail-anything"></a>
  <a href="https://www.npmjs.com/package/fail-anything"><img alt="npm" src="https://img.shields.io/npm/v/fail-anything"></a>
  <a href="https://crates.io/crates/fail-anything"><img alt="crates.io" src="https://img.shields.io/crates/v/fail-anything"></a>
  <a href="LICENSE"><img alt="Apache 2.0 license" src="https://img.shields.io/badge/license-Apache%202.0-34675c"></a>
  <a href="#install"><img alt="Windows and Linux x64" src="https://img.shields.io/badge/x64-Windows%20%C2%B7%20Linux-555"></a>
</p>

What happens if a write stops halfway through? Fail Anything runs your command in fresh project copies, injects one fault at a time and saves the evidence. It works locally without an account, API key or LLM.

In the [ledger demo](examples/ledger), the app catches the error and exits successfully. Its JSON file tells a different story.

```text
007  failed  partial-write  write "totals.json" #1
     EOF while parsing a value at line 1 column 14
     exit 0
     Keeping previous totals
```

## Install

Choose one command. pip and npm install the prebuilt CLI for Windows or Linux x86-64. Cargo builds it from source.

```sh
pip install fail-anything
npm install -g fail-anything
cargo install fail-anything --locked
```

For the CLI and demo files together, extract the [Windows ZIP](https://github.com/JrrrGent/fail-anything/releases/latest/download/fail-anything-windows-x86_64.zip) or [Linux tarball](https://github.com/JrrrGent/fail-anything/releases/latest/download/fail-anything-linux-x86_64.tar.gz) and put the executable on your PATH. [Install guide](docs/install.md) · [Checksums](https://github.com/JrrrGent/fail-anything/releases/latest/download/SHA256SUMS)

## Quick start

From the repository or extracted archive, run the demo with Python 3.11–3.15.

```sh
cd examples/ledger
fail-anything test --check-json totals.json -- python ledger.py
fail-anything replay 007 --verbose
```

Both commands return exit code 1 because the JSON check caught the damage. The original `totals.json` stays intact.

For your own project, choose a repeatable command that finishes on its own.

```sh
fail-anything scan -- python app.py
fail-anything test -- python app.py
fail-anything report
```

Use `--check-json FILE` for outputs that must match the clean run. It catches a partial write of `1234` even when the remaining `12` is valid JSON. For other recovery rules, use [JSON Schema or Python assertions](docs/cli.md#state-checks).

After a repair, run `fail-anything verify` to repeat the saved experiments. A missed trigger or a changed baseline keeps verification from passing.

> Use trusted commands and disposable data. Project copies run with your permissions and can still reach external files and services.

## Connect a coding agent with MCP

After running `fail-anything test`, register the server from that project’s root. Choose the command for your client in PowerShell or Bash.

```sh
# Codex (user-wide, points to this project)
codex mcp add fail-anything -- fail-anything mcp --cwd "$PWD"

# Claude Code (local to this project)
claude mcp add --transport stdio fail-anything -- fail-anything mcp --cwd "$PWD"
```

Ask your agent to read the report and explain the first failure. The server is read-only by default. See the [agent guide](docs/agents.md#mcp-over-stdio) to enable replay and verification for trusted projects or run `fail-anything mcp --config` for JSON settings.

## What it tests

- **Python** automatically discovers supported file, network, environment and subprocess calls. Try the [HTTP client](examples/client) to see how it handles a reset, timeout and HTTP 503.
- **Other executables** can run with a copied input removed, a missing environment variable or a memory limit. Choose the condition explicitly, for example `fail-anything test --without config.json -- ./worker`.

## Documentation

[CLI reference](docs/cli.md) · [Supported faults](docs/engine.md#fault-reference) · [Safety and limits](docs/engine.md#scope-and-safety) · [Codex and Claude Code](docs/agents.md) · [Benchmarks](docs/benchmarks.md) · [Roadmap](docs/roadmap.md)

Inspired by [EL4CTEO’s Fast Anything](https://github.com/EL4CTEO/fast-anything). Licensed under [Apache 2.0](LICENSE).
