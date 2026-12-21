# Stronger verification

Use Fail Anything 0.5.0 or newer. After upgrading from 0.3.0, start a new suite to record the stronger checks.

## Reproduce a failed checkout

From the repository root, try the [checkout example](../examples/checkout). The fixture uses Python's standard library. The checker uses SQLite embedded in the Rust binary.

```sh
fail-anything test --cwd examples/checkout -- python checkout.py
fail-anything replay 001 --cwd examples/checkout --verbose
```

The program exits successfully even when reading the product fails. It deletes the cached price, writes a zero total and commits an order with no matching product. Each of three trials should show all three problems. The command returns 1.

To try the repair, replace `product = None` in the exception handler with the following line, preserving indentation.

```python
product = json.loads(Path("cache/product.json").read_text())
```

Run `fail-anything verify --cwd examples/checkout`. The same read must fail in all three trials. The cached price must survive, the total must be positive and the references must be valid.

## Project rules

`scan` and `test` read [fail-anything.toml](../examples/checkout/fail-anything.toml) at the root selected by `--cwd`. There is no parent-directory search. Use `--no-config` for a separate suite without that file. Keep the command on the CLI.

```toml
fault = ["missing"]
repeat = 3
baseline-runs = 3
watch = ["cache"]
check-sqlite = ["orders.db"]

[[invariant]]
file = "summary.json"
pointer = "/total"
min = 1
```

The top-level keys above and the optional arrays `check-file`, `check-json`, `schema` and `without` use the corresponding CLI argument values. Place top-level keys before the first invariant. Command-line repeat, baseline count and fault filters override configured defaults. Other lists combine. Unknown fields and invalid ranges stop the command before launch. The config cannot specify shell commands, assertion scripts or inherited secrets.

Each `[[invariant]]` requires a JSON file and a JSON Pointer. Use `""` for the whole document, `/items/0` for the first item, `~1` for a literal slash and `~0` for a tilde. Pick one rule per entry.

| Rule | Meaning |
| --- | --- |
| `equals = "paid"` | Require that exact JSON value and type |
| `min = 1` and/or `max = 5000` | Inclusive signed 64-bit integer bounds |
| `exists = true` or `false` | Require or forbid the referenced field. JSON null counts as present |

Every rule must hold on clean and faulted runs. For alternative valid outputs, use rules or [JSON Schema](cli.md#state-checks). Add `--check-json` when the entire value must also match. Checks use the same duplicate-key rejection and 8 MiB limit. Keep secrets out of rules because their values appear in reports.

Top-level `sandbox = true` or `read-only = true` enables [experimental OS isolation](isolation.md). Only the CLI can request host networking. Configuration is read separately from `--include`. List the inputs your app actually needs. Replay and verification reuse the saved command, checks and repeat count. Editing, adding or removing the config requires a fresh suite unless the original command ignored it. The entire config is fingerprinted, including comments.

## Files and databases

```sh
fail-anything test --watch output --check-file receipts.bin -- node app.js
fail-anything test --check-sqlite orders.db --repeat 5 -- python app.py
```

- `--check-file FILE` requires a regular file matching the clean bytes. `--watch DIR` compares the recursive set of regular files and their SHA-256 digests with the clean run. Each path is relative to the copied project. The directory must exist after a clean run. The report lists created, modified and deleted paths, up to 100 details per trial. Empty subdirectories, timestamps and permission bits are outside coverage.
- Select deterministic outputs. A watch on `.` includes source files, so editing code can change the verification baseline. The deletion deliberately caused by `--without` is excluded from a directory diff. An explicit `--check-file` still requires that file.
- Watches and required files share a 4,096-file, 512 MiB budget. Directory traversal stops after 50,000 entries. Links, special files, unreadable content and exhausted budgets prevent a clean verdict.
- `--check-sqlite FILE` requires a populated SQLite file with a valid header. It checks a private copy with `PRAGMA integrity_check` and `PRAGMA foreign_key_check`, including committed WAL data. A missing, empty, corrupt or inconsistent database fails. An unresolved rollback journal, unsupported schema, read error or checker timeout prevents verification. The database and WAL must fit within 512 MiB combined. SQLite query execution uses the configured deadline with periodic progress checks.
- Structural integrity does not establish a correct balance or transaction history. Use a [custom assertion](../examples/accounts) for business rules that require database queries.

## Repeated evidence

By default, the engine compares one control with two clean traces. Set `--baseline-runs 2` for the earlier control and single trace, or choose up to 10 runs. Inconsistent operation sequences, checked file bytes, required JSON values, stdout, runtimes or environment fingerprints prevent a passing verdict. Diagnostic stderr and elapsed time may vary. Inspect `baseline_issues` and `additional_baselines` in JSON.

`--repeat N` runs each selected fault 1–20 times on independent copies. The default is one trial. The suite limit is 512 trials. Lower `--max` for larger repeats. A single failure makes the case fail. Otherwise a single inconclusive trial makes the case inconclusive. Only unanimous handled results pass. Mixed verdicts are flagged. Repetition can reveal intermittent behavior but cannot guarantee its absence.

The summary counts cases. Repeated suites also report total trials and the number of mixed cases when nonzero. The case's `run` holds the first trial with the most severe verdict. `representative_trial` and the numbered `other_trials` preserve the ordering. File differences and database outcomes are under `run.state`. Reports over 64 MiB are rejected before replacing the saved suite.
