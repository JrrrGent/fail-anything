# Offline reports

Use Fail Anything 0.5.0 or newer to export saved results.

```sh
fail-anything report --html
fail-anything report --junit
fail-anything report --source verify --html --junit --github-summary
```

Open `.fail-anything/report.html` in a browser with JavaScript enabled. The single file works offline, including from a different directory. No browser opens automatically. Exporting reads saved evidence without running your application or an agent.

| Flag | File under `.fail-anything/` |
| --- | --- |
| `--html` | `report.html` with embedded data and controls |
| `--junit` | `junit.xml` with one test case per experiment |
| `--github-summary` | `summary.md` with the outcome and numeric counts |

Each export replaces that format's previous file. Use `--cwd PROJECT` to choose another project. The default source is the original test. Choose `--source replay`, `--source verify` or `--source baseline-error` to inspect the last saved result of that type. Replay and verification must belong to the current suite. Results from older binaries without suite identifiers cannot be linked reliably. Run a fresh verification to start a history.

Plain `report` still renders text. Adding `--json` prints the full selected session to stdout, including captured output. A successful export returns 0 regardless of the recorded verdict. Keep the original test or verify exit status in automation.

## Read the evidence

- **Experiments** groups trials under the saved case ID. Filter by outcome, then search by fault, path, exception or ID. The initial selection shows the trial that determined the case verdict. Switch trials to check whether the result repeated.
- **Confirmed injections** counts completed hook deliveries across all trials. Applied process conditions, unfinished delays and missed triggers are distinct. A failed trial shows measured behavior. Whether an error violates the application's contract depends on the checks you choose.
- **State diff** compares [checked outputs](verification.md) with the clean run. Expand a digest to inspect it. Older results may lack the changed file's digest. Only data recorded during execution is available.
- **Timeline** orders controls, clean traces and individual fault trials. The top strip adds measured process durations. Rows compare each run to the longest one. Select a trial to inspect it. Copying, checkers, idle time and the exact instant of injection are outside this time scale.
- **Verification** shows the last 50 saved verification summaries and per-case outcomes for this suite. The latest full evidence and compact history share `verify.json`. A new test starts a new suite even if its command is identical. Replays never count as verifications.

A copied replay command targets the saved suite and reruns the case with its original repeat count. It uses the project directory supplied when exporting. Run it from the same directory with the matching build on PATH. An exported HTML file alone cannot reproduce a run. Only execute commands from projects and saved reports you trust.

## Capture and sharing

HTML and JUnit omit captured stdout and stderr by default. Names, file digests, exceptions, failure descriptions and replay paths can still reveal project details. Review reports before sharing. Add `--verbose` to include process output. Avoid sharing the complete report directory, which also holds your private environment key.

To see small JSON values side by side, explicitly enable capture when testing and request a verbose HTML export.

```sh
fail-anything test --cwd examples/checkout --capture-json -- python checkout.py
fail-anything report --cwd examples/checkout --html --verbose
```

The example intentionally returns 1 from the test. Its first fault changes the total from 1299 to 0, deletes the cache and violates a foreign key. See the [repair walkthrough](verification.md#reproduce-a-failed-checkout).

Capture stores complete UTF-8 text for files selected by `--check-json`, a schema or a JSON invariant. It includes invalid JSON when available. Limits are 4 KiB per file and 16 KiB per run. Larger or non-UTF-8 values are omitted. The setting persists on replay and verify, so the local JSON reports and MCP responses can include sensitive values. JUnit never embeds these snapshots.

## GitHub Actions

The [composite action](../action.yml) uses an existing local binary. It exports both files and appends a counts-only Markdown table to the job summary. It never runs the target, installs dependencies or uploads evidence. The [repository workflow](../.github/workflows/ci.yml) tests it against a known failure. The following steps assume a checked-out copy of this repository, Rust and Python on the runner.

```yaml
- run: cargo build --locked
- id: experiment
  run: target/debug/fail-anything test --cwd examples/checkout -- python checkout.py
- name: Export saved evidence
  if: always() && steps.experiment.outcome != 'skipped'
  uses: ./
  with:
    binary: target/debug/fail-anything
    directory: examples/checkout
    source: test
```

The example keeps the failing step red. Use a fresh workspace for each job so a failed launch cannot expose stale evidence. For an invalid clean run, select `baseline-error` explicitly. For a verification job, select `verify`. If you choose to upload reports, select only `report.html` and `junit.xml` and account for the hidden parent directory.

JUnit maps failed cases to failures, inconclusive cases to skipped and handled cases to passes. An invalid baseline emits one error. An empty plan emits one skipped case. Durations are seconds summed over the trials of each case. The suite properties contain the recorded exit code, confirmed injections and applied conditions. A CI parser that ignores skips cannot enforce the full verification contract on its own.

## Browser regression test

Rust integration tests exercise exports and parse JUnit with Python's XML parser. For the optional offline browser check, make Chrome and `playwright-core` available to Node, build the binary and run `node tests/report-ui.cjs target/debug/fail-anything`. The check creates a disposable project and exercises both desktop and narrow layouts. Neither Chrome nor Playwright is a runtime dependency of the CLI.
