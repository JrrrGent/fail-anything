# Reproductions and measurements

## Cross-language results

The development build leading up to 0.5.0 confirmed **16 of 16 planned injections** on Windows x64. All **32 of 32** comparisons matched across two unchanged reruns. That build still printed `0.3.0`. The published 0.3.0 binary lacks the Node adapter and cannot reproduce these results. The [evidence file](../benchmarks/windows-phase6.json) identifies the measured build by SHA-256 and records the runtime, input snapshot, clean output, case selectors, verdicts, state changes and timings.

A [second local run](../benchmarks/windows-phase6-node22.json) used Node 22.24.0 instead of 24.15.0. All 12 Node cases and both repaired outcomes matched the Node 24 evidence. The tables report only the Node 24 and CPython 3.14.7 run.

### Three unmodified CLIs

| Workload | Confirmed | Handled | Failed | Inconclusive | Matched | Suite ms | Extra ms/run |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| [Python-Markdown 3.10](https://github.com/Python-Markdown/markdown) | 3 | 0 | 3 | 0 | 6/6 | 2740.3 | 108.3 |
| [Prettier 3.6.2](https://github.com/prettier/prettier) | 8 | 1 | 2 | 5 | 16/16 | 2805.8 | 84.8 |
| [TypeScript 5.9.3](https://github.com/microsoft/TypeScript) | 2 | 2 | 0 | 0 | 4/4 | 2167.8 | 138.2 |

These are outcomes under specific output requirements. A failed requirement alone does not establish an upstream defect.

**Prettier.** We minified a copy of this repository's npm manifest, then formatted it in place. The normal output was 584 bytes. A partial write followed by an I/O error left exactly the first 292 bytes and Prettier signaled failure with exit 2. A forced stop left the same invalid JSON with exit 86. Five other cases exited 2 with the original file intact. We kept those inconclusive because the benchmark does not accept every exit 2 as recovery. A missing ignore file was handled.

**TypeScript.** We compiled [a typed pricing function](../benchmarks/fixtures/pricing.ts) once, then used the successful build as the starting state. With `--noEmitOnError`, the compiler rejected a missing or inaccessible source. Both cases met the declared contract of exit 1 and a byte-identical previous build. This measures source reads. The adapter did not observe a compiler output write.

**Python-Markdown.** We converted [the engine guide](engine.md) to HTML. A full disk left an empty file. Both interrupted writes left the first half of the 12,556-byte output. The strict byte comparison failed in all three cases. The CLI signaled an error or the injector stopped execution.

### Three local applications

Each intentionally broken application exited **zero** with damaged state. Only the disposable application code changed before the final `verify`. The same fault had to fire again, normal behavior had to match, and the repaired output had to equal the clean bytes.

| Application | Confirmed | Before → after | Matched before repair | Suite ms | Extra ms/run |
| --- | ---: | --- | ---: | ---: | ---: |
| [Python checkout](../examples/checkout/checkout.py) | 1 | Failed → handled | 2/2 | 806.2 | 110.7 |
| [JavaScript ledger](../examples/node/ledger.js) | 1 | Failed → handled | 2/2 | 468.2 | 37.5 |
| [TypeScript workflow index](../benchmarks/fixtures/jobs.mts) | 1 | Failed → handled | 2/2 | 3791.6 | 730.6 |

- Checkout lost the price, deleted a cache entry and committed an order with a broken SQLite foreign key. Reading the cached product restored the total of 1,299 cents and preserved the cache.
- The ledger saved `12` instead of `1234`. Both values parse. One retry of the original total after the injected I/O error restored the value.
- The typed exporter uses `yaml` 2.9.1 to read this repository's CI workflow. Its first write left a truncated JSON index. Retrying once restored all 289 bytes. The retry examples assume a transient error and a repeatable overwrite.

### Run the comparison

From a full checkout, use a fresh Python environment, CPython 3.14.7 and Node 24.15.0 to match the recorded run. The Node commands below install benchmark dependencies only. The runner uses local modules and commands. No server, registry access or agent is needed during measurement.

```sh
python -m pip install Markdown==3.10
npm install --prefix target/phase6-tools --ignore-scripts --no-audit --no-fund --save-exact prettier@3.6.2 typescript@5.9.3 yaml@2.9.1
cargo build --locked --release
python benchmarks/workloads.py target/release/fail-anything --output target/results.json
python -m unittest discover -s benchmarks
```

On Windows use `target/release/fail-anything.exe`. Repeat `--only` to select workloads, for example `--only tsc --only jobs`. Omit `--output` to print JSON. The unit tests check the saved evidence and accounting offline.

### Counting and timing

The [runner](../benchmarks/workloads.py) stages [six scenarios](../benchmarks/scenarios.py) in temporary directories. Each suite uses one control, two clean traces and one trial per selected fault. The checkout scenario overrides its default repeat count to one. The runner compares each clean output with three direct executions. It runs `verify` twice on unchanged source before applying any repairs. A match requires the same case ID, selector including occurrence, delivery, verdict, reason, exit or signal, timeout, exceptions, stdout digest, checked output and state evidence. Durations and diagnostic stderr are excluded. Only confirmed injections enter outcome and match counts.

Suite time covers the initial `test --json`, including startup, copies, tracing, injections and reporting. Extra ms/run divides suite time by the actual number of clean and faulted executions and subtracts the median direct clean time. Direct runs inherit the parent environment and exclude fixture preparation. The workflow index copies the YAML package into every workspace. The compiler and formatter stay outside their workspaces. File counts, caches, antivirus and early exits all affect these figures. This small sample cannot predict performance or reliability on other systems.

## The false pass

In Fail Anything 0.1.2, a write interrupted after two digits could pass verification. We reproduced the error on Windows x64 with CPython 3.14.7 using the published 0.1.2 crate and the 0.3.0 Windows release. This is a regression in the testing tool itself. It was originally reported by a reviewer.

The application writes `1234` to `total.json`. Both releases confirmed an injected interruption and process exit 86. Both recorded the SHA-256 digest of `1234` on the clean run and `12` after the interruption. The [comparison script](../benchmarks/verdict_regression.py) checks those digests against the known bytes before comparing verdicts.

| Release | State rule | Test | Verify |
| --- | --- | --- | --- |
| 0.1.2 | Parseable JSON survives the stop | Handled (0) | Handled (0) |
| 0.3.0 | JSON value matches the clean run | Failed (1) | Failed (1) |

The numbers in parentheses are CLI exit codes. The application still loses data in both runs. The newer tool correctly identifies the loss. The separate recovery fixture below measures an application repair.

Run from a checkout with both executables in separate directories. On Windows append `.exe` to each binary path.

```sh
cargo install fail-anything --version 0.1.2 --locked --root target/before
cargo install fail-anything --version 0.3.0 --locked --root target/after
python benchmarks/verdict_regression.py target/before/bin/fail-anything target/after/bin/fail-anything
```

## Workload measurements

These earlier measurements use the published 0.3.0 release and its two clean runs. See the [cross-language results](#cross-language-results) for the current checkout.

A forced error can produce exactly the response a command promises. In this table, “failed” counts cases with evidence such as an uncaught exception or a broken output requirement. It does not count confirmed upstream bugs.

Fail Anything 0.3.0, Windows x86-64, CPython 3.14.7. [Raw results](../benchmarks/windows-0.3.0.json) include per-case evidence, repeated outcomes and timings.

| Workload | Confirmed | Failed | Handled | Inconclusive | Matched reruns | Changed valid JSON | Suite ms | Extra ms/run |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| [Python-Markdown 3.10](https://github.com/Python-Markdown/markdown) | 5 | 5 | 0 | 0 | 10/10 | unchecked | 3197.9 | 137.7 |
| [CPython zipfile](https://github.com/python/cpython/tree/3.14/Lib/zipfile) | 5 | 4 | 1 | 0 | 10/10 | unchecked | 1552.2 | 93.7 |
| [CPython json.tool](https://github.com/python/cpython/blob/3.14/Lib/json/tool.py) | 5 | 5 | 0 | 0 | 10/10 | 1 | 1488.2 | 77.1 |
| Local recovery fixture | 1 | 1 | 0 | 0 | 2/2 | 1 | 493.9 | 116.4 |

## Interpretation

- Markdown surfaced exceptions for missing or denied inputs, denied output, a full disk and a partial write. zipfile completed after one denied output open. Neither workload had an output integrity rule, so a handled exit cannot establish file integrity.
- json.tool exited 1 on every injection. Three outputs were missing, one was empty and one was a different valid number. These are responses to forced errors under a strict output requirement. No upstream defect is claimed.
- The separate local fixture swallowed a partial-write error, exited zero and left a different valid number. Retrying the write restored the original value. The saved selector fired again and verification went from one failed to one handled with a matching baseline. No upstream project was modified.

## Method

The [runner](../benchmarks/run.py) stages tiny fixtures in temporary directories. Each suite uses a control, a traced baseline and one fresh execution per fault. Counts include only confirmed hook deliveries. We ran two more full passes with `verify` before any changes. A match requires the same case ID, target, fault kind, delivery, verdict, reason, exit, exceptions, stdout, state changes and checked value digests and errors. The three upstream workloads matched 30 of 30 comparisons (100% in this sample). No claim is made about other inputs, schedules or platforms.

Suite time is wall time around one `test --json`, including startup, copies, tracing, injections and reporting. Extra time per execution is suite time divided by the number of child executions including the two controls, minus the median of three direct clean runs in separate prepared directories. Direct runs inherit the parent environment. Faults can shorten a run. File caches, antivirus and process startup affect these small samples. This estimate cannot isolate instrumentation cost. The raw data also lists control and trace timings separately.

## Reproduce

From the repository with CPython 3.14.7 in a fresh virtual environment, run the following. On Windows append `.exe` to the binary path.

```sh
python -m pip install Markdown==3.10
cargo build --locked --release
python benchmarks/run.py target/release/fail-anything > results.json
```

The runner copies the installed Markdown module into its fixture. No network service, paid API or agent is needed during the experiment.
