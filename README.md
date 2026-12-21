<p align="center">
  <img src="https://raw.githubusercontent.com/JrrrGent/fail-anything/v0.5.0/docs/assets/wordmark.png" width="446" alt="Fail Anything">
</p>

What happens when a write stops halfway through and your app still exits successfully? Fail Anything runs your command in fresh project copies, injects one fault at a time and saves the evidence. Replay the failure and verify your repair locally. No account, API key or agent required.

![Recorded Windows terminal session showing the keyboard menu, a missing input, replay and verified recovery](https://raw.githubusercontent.com/JrrrGent/fail-anything/main/docs/assets/demo.gif)

## Install

Choose one command. [pip](https://pypi.org/project/fail-anything/) and [npm](https://www.npmjs.com/package/fail-anything) install the native Rust executable for Windows x64, macOS or glibc Linux. macOS and Linux support x64 and ARM64. [Cargo](https://crates.io/crates/fail-anything) builds from source.

```sh
pip install fail-anything
npm install -g fail-anything
cargo install fail-anything --locked
```

Prefer a standalone download? Extract the matching [release archive](https://github.com/JrrrGent/fail-anything/releases/latest) and add its directory to PATH. See the [installation guide](docs/install.md) for requirements and troubleshooting.

## Quick start

```sh
fail-anything doctor
fail-anything demo
```

Doctor checks your workspace, PATH and adapters. The demo removes a ledger input, catches a wrong total despite exit zero and verifies recovery from a backup. It needs no Python installation or repository checkout.

Run `fail-anything` alone for the keyboard menu. For scripts and CI, use explicit commands with `--json`.

## Test your project

Pick a repeatable command that finishes on its own. Skip the middle step for manual repairs.

```sh
fail-anything test -- python app.py
fail-anything fix --agent codex --launch
fail-anything verify
```

Inspect a failure with `fail-anything replay 001 --verbose`. A missed trigger or changed baseline blocks verification.

Run `fail-anything report --html` to compare trials in an [offline report](docs/reporting.md).

Python discovers file, network, environment and subprocess calls. Try experimental [JavaScript and TypeScript](docs/node.md) tracing with `fail-anything test -- node app.js` or `fail-anything test -- tsx app.ts`.

Use `--without config.json` with any executable. To catch silent damage, put `--check-json totals.json` before `--` or define a [schema or assertion](docs/cli.md#state-checks).

> Use trusted commands and disposable data. Copies run with your permissions by default. [Limit copied files](docs/cli.md#choose-files-to-copy) or try the [experimental OS sandbox](docs/isolation.md).

## Connect a coding agent with MCP

Choose one registration command in PowerShell or Bash from your project root.

```sh
# Codex (user-wide, points to this project)
codex mcp add fail-anything -- fail-anything mcp --cwd "$PWD"

# Claude Code (local to this project)
claude mcp add --transport stdio fail-anything -- fail-anything mcp --cwd "$PWD"
```

Ask your agent to explain the first failure. MCP defaults to read-only access. The [agent guide](docs/agents.md) covers `--allow-run`, JSON configuration and Claude Code repairs.

## What survived a fault?

The source build ran six workloads on Windows x64. All 32 case comparisons matched across two unchanged reruns.

| Workload | Injections | Observed result |
| --- | ---: | --- |
| Python-Markdown | 3 | Empty or partial HTML |
| Prettier | 8 | Two interrupted writes left invalid JSON |
| TypeScript compiler | 2 | Both rejected inputs preserved the last build |
| Three local apps | 3 | All exited zero with damaged state. All three repairs verified |

These are forced conditions. The [benchmarks](docs/benchmarks.md#cross-language-results) distinguish expected errors from broken output requirements. See why [`12` once passed for `1234`](docs/benchmarks.md#the-false-pass).

[First run](docs/first-run.md) · [CLI reference](docs/cli.md) · [Verification rules](docs/verification.md) · [Supported faults and safety](docs/engine.md) · [Roadmap](docs/roadmap.md)

Inspired by [EL4CTEO’s Fast Anything](https://github.com/EL4CTEO/fast-anything). Licensed under [Apache 2.0](LICENSE).
