<p align="center">
  <img src="https://raw.githubusercontent.com/JrrrGent/fail-anything/main/docs/assets/wordmark.svg" width="420" alt="Fail Anything">
</p>

What happens when a write stops halfway through and your app still exits successfully? Fail Anything runs your command in fresh project copies, injects one fault at a time and saves the evidence. Replay a failure, repair the application and verify the same experiment.

The Rust CLI works locally without an account, API key or coding agent.

![Recorded Windows terminal session showing the keyboard menu, a missing input, replay and verified recovery](https://raw.githubusercontent.com/JrrrGent/fail-anything/main/docs/assets/demo.gif)

## Install

Choose one command. [pip](https://pypi.org/project/fail-anything/) and [npm](https://www.npmjs.com/package/fail-anything) install the native executable for Windows or glibc Linux x86-64. [Cargo](https://crates.io/crates/fail-anything) builds from source.

```sh
pip install fail-anything
npm install -g fail-anything
cargo install fail-anything --locked
```

Prefer a standalone download? Extract the [Windows ZIP](https://github.com/JrrrGent/fail-anything/releases/latest/download/fail-anything-windows-x86_64.zip) or [Linux tarball](https://github.com/JrrrGent/fail-anything/releases/latest/download/fail-anything-linux-x86_64.tar.gz) and add its directory to PATH. See the [installation guide](docs/install.md) for requirements and troubleshooting.

## Quick start

```sh
fail-anything doctor
fail-anything demo
```

Doctor checks your workspace, PATH and available adapters. The demo removes a ledger input in a temporary copy. The app writes zero instead of 1234 and exits successfully. Watch the CLI detect the wrong value, replay the failure and verify recovery from a backup. The demo needs no Python installation or repository checkout.

Run `fail-anything` alone for the keyboard menu. Use the arrow keys and Enter, or press a number. For scripts and CI, use explicit commands with `--json`.

## Test your project

Pick a repeatable command that finishes on its own. Run these steps from the project root. The middle step is optional if you prefer to patch the application yourself.

```sh
fail-anything test -- python app.py
fail-anything fix --agent codex --launch
fail-anything verify
```

Use the reported case ID to inspect a failure, for example `fail-anything replay 001 --verbose`. A missed trigger or changed baseline prevents verification from passing.

Python discovers supported file, network, environment and subprocess calls. Other programs can use explicit process conditions such as `--without config.json`. To catch silent damage, put `--check-json totals.json` before `--` or define a [schema or assertion](docs/cli.md#state-checks).

> Use trusted commands and disposable data. Project copies run with your permissions and can reach external files and services.

## Connect a coding agent with MCP

Choose one registration command in PowerShell or Bash from your project root.

```sh
# Codex (user-wide, points to this project)
codex mcp add fail-anything -- fail-anything mcp --cwd "$PWD"

# Claude Code (local to this project)
claude mcp add --transport stdio fail-anything -- fail-anything mcp --cwd "$PWD"
```

Ask your agent to explain the first failure. MCP defaults to read-only access. The [agent guide](docs/agents.md) covers `--allow-run`, JSON configuration and Claude Code repairs.

## Measured results

| Workload | Confirmed injections | Failed | Handled | Matched reruns |
| --- | ---: | ---: | ---: | ---: |
| Python-Markdown | 5 | 5 | 0 | 10/10 |
| CPython zipfile | 5 | 4 | 1 | 10/10 |
| CPython json.tool | 5 | 5 | 0 | 10/10 |

Windows x64, CPython 3.14.7. Failures include expected errors under forced faults. None were inconclusive. See [measurements, limitations and the separate repair experiment](docs/benchmarks.md).

[First run](docs/first-run.md) · [CLI reference](docs/cli.md) · [Supported faults and safety](docs/engine.md) · [Roadmap](docs/roadmap.md)

Inspired by [EL4CTEO’s Fast Anything](https://github.com/EL4CTEO/fast-anything). Licensed under [Apache 2.0](LICENSE).
