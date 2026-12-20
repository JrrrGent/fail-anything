# Measured workload checks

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
