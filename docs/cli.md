# CLI reference

Pick a short, deterministic command that finishes on its own. Run from the project directory or pass `--cwd PATH`. Use paths relative to that directory.

| Command | Purpose |
| --- | --- |
| `fail-anything` | Open the [interactive menu](first-run.md#keyboard-menu) or print help in automation |
| `fail-anything doctor` | Check required workspace access and optional runtimes, adapters and agents |
| `fail-anything demo` | Test, replay and verify an embedded disposable workload |
| `fail-anything scan -- python app.py` | Check the baseline and preview targets without injecting faults |
| `fail-anything scan --read-only -- node app.js` | Try a read-only project and isolated networking in the [experimental OS sandbox](isolation.md) |
| `fail-anything test --sandbox -- python app.py` | Keep writes in the disposable project available and isolate networking |
| `fail-anything test --fault missing,denied -- python app.py` | Limit the run to selected faults |
| `fail-anything test --without config.json -- node app.js` | Run any command with a copied input removed |
| `fail-anything test --env REGION --memory-mb 256 -- ./worker` | Test an existing variable's absence and a separate memory ceiling |
| `fail-anything report --verbose` | Read saved evidence, including captured output |
| `fail-anything report --html --junit` | Export a [standalone viewer and JUnit XML](reporting.md) under `.fail-anything/` |
| `fail-anything report --source verify --html` | Inspect the latest verification and its history |
| `fail-anything replay 007` | Rerun one saved experiment on current source |
| `fail-anything fix --agent codex` | Prepare a local repair brief. Add `--launch` to open an agent |
| `fail-anything verify` | Rerun the saved suite and compare normal behavior with the original |
| `fail-anything mcp --config` | Print connection settings for an agent |

Use `--json` for machine-readable results and `test --help` for all fault names and limits. A new successful-baseline `test` replaces the current suite in `.fail-anything/report.json`. Replay, scan and verify write separate files.

### What gets tested

| Scope | Capabilities |
| --- | --- |
| Any executable | Copied input removal, environment omission, timeouts, process-tree cleanup, memory limits on Windows and Linux, output comparison and JSON integrity checks |
| CPython | Observed file opens, permission and missing-file errors, failed writes, failed replacements, selected environment lookups and missing child executables |
| [Experimental Node.js](node.md) | CommonJS, ESM and TypeScript via Node or tsx. Trace file operations, loopback HTTP and fetch, selected environment reads and child processes |
| Experimental CPython | Partial writes, sudden termination during writes, operation delays, loopback connect resets and timeout exceptions, HTTP 503 |
| Outside current coverage | Kernel-wide interception, arbitrary native operations, packet-level faults, exhaustive thread schedules and automatic proof of semantic correctness |

Process conditions must be requested explicitly. The tool distinguishes a condition applied to the process from a hook that actually fired. It never counts an unobserved hook as a successful test.

### Choose files to copy

Repeat `--include FILE` to copy only the exact files the experiment needs.

```sh
fail-anything test --include app.py --include data/orders.json --check-json totals.json -- python app.py
```

List every required module, fixture, checker, schema and dependency file you want compared. Outputs created at runtime need no entry. Paths are relative to `--cwd`. Directories, missing files, links, traversal and [excluded paths](engine.md#scope-and-safety) are rejected. There are no wildcard patterns. Without this option, the existing snapshot behavior includes untracked files outside the exclusions.

File selection controls copying only. An absolute path, installed library or child process can still access the host. Use trusted commands. A saved suite reuses its file selection on replay and verify.

### State checks

Put checks before `--` or define [project rules in fail-anything.toml](verification.md). Fail Anything reads that file automatically from the project root for scan and test. Pass `--no-config` to ignore it.

- `--check-file receipt.bin` compares exact bytes. `--watch output` checks a directory for changed, created and deleted files.
- `--check-sqlite orders.db` checks SQLite integrity and foreign keys, including committed WAL data.
- `--repeat 5` runs each fault five times. `--baseline-runs 4` requests four clean runs. All trials must pass to verify a repair.
- `--check-json totals.json` requires the same JSON value as the clean run. A partial write that changes `1234` to `12` fails.
- `--capture-json` stores small checked files in local evidence. Use only with non-sensitive fixtures. See [capture and sharing](reporting.md#capture-and-sharing).
- `--schema totals.json=rules.json` accepts any output matching a local JSON Schema. For example, `{"enum":[1000,1234]}` permits either a rollback to 1000 or a complete update. External references are disabled. Combine both flags to require both rules.
- `--assert check.py` runs your trusted Python script after each execution in the disposable working directory. Use relative paths for the data. A normal return passes, an AssertionError fails, and other exceptions, early exits or timeouts leave a fault unresolved. A broken checker on the clean run stops the suite. The script runs with your permissions, without fault hooks or Python audit restrictions. It uses the command's Python executable in Python mode or `python` on PATH in Node and process modes.

Try the [SQLite transfer](../examples/accounts) from a checkout or release archive.

```sh
fail-anything test --cwd examples/accounts --fault disk-full --assert check.py -- python transfer.py
```

The app commits a debit before writing a receipt. A failed write skips the credit and the app exits zero. The checker verifies database integrity and the total balance. The second assertion fails.

Schemas and scripts are read from the initial snapshot and their hashes are saved. Changing one requires a new suite. A permissive check can miss damage, so assert the properties that matter to your application.

### Reading a result

- **Failed** means evidence such as an uncaught exception, crash, deadline violation or broken declared state check. Decide whether the observed behavior violates your application's contract.
- **Handled** means the observed response satisfied the configured checks. Declare expected error codes with `--accept-exit 7`.
- **Inconclusive** covers cases such as a missed trigger, a changed output, an unstable baseline or an unexplained nonzero exit. Use `--allow-output-change` only when differing stdout is expected.

For test, replay and verify, exit codes are `0` for all handled, `1` for a failure, `2` for setup or baseline errors and `3` for unresolved results or no experiments. Failures take priority over unresolved results. A successful scan or report returns `0`.

## Development

```sh
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked -- --test-threads=3
```

For the full suite, put CPython, Node 22.18+ or 24, npm and tsx on PATH. The Node integration tests automatically exercise native TypeScript when enabled and tsx when available. Set `FA_REQUIRE_TSX=1` to require tsx. Use `cargo test --locked --test node` for only the Node suite. The Rust executable embeds both adapters. The tests use temporary fixtures and loopback HTTP servers.
