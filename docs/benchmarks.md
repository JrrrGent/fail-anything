# Open-source workload checks

These are observations of error handling on Windows x86-64 with CPython 3.14.7. Each command ran once without operation wrappers, once with tracing and once per scheduled fault. The controls matched. The table counts delivered experiments, with no extrapolation to untested operations.

| Workload | Observed calls | Confirmed injections | Failed | Handled | Inconclusive |
| --- | ---: | ---: | ---: | ---: | ---: |
| [Python-Markdown 3.10](https://github.com/Python-Markdown/markdown) | 3 | 5 | 5 | 0 | 0 |
| [CPython zipfile](https://github.com/python/cpython/tree/3.14/Lib/zipfile) | 8 | 5 | 4 | 1 | 0 |

Python-Markdown surfaced a missing input, denied input and output opens, full disk and partial write as uncaught exceptions. The archive command completed after the first output open was denied. Its input and write faults surfaced uncaught exceptions. No archive contents were checked. These results measure the behavior of the CLI under this contract, and make no claim of upstream defects.

## Reproduce

From the checkout, use two fresh disposable directories. Install the pinned third-party package only in the Markdown fixture. The second fixture needs only the Python standard library.

```sh
python -m pip install --target target/markdown-fixture Markdown==3.10
python -c "from pathlib import Path; Path('target/markdown-fixture/sample.md').write_text('# Import results\n',encoding='utf-8')"
fail-anything test --cwd target/markdown-fixture --fault missing,denied,disk-full,partial-write -- python -m markdown -f output.html sample.md

python -c "from pathlib import Path; import shutil; p=Path('target/zip-fixture'); p.mkdir(parents=True,exist_ok=True); shutil.copy('examples/ledger/orders.json',p)"
fail-anything test --cwd target/zip-fixture --fault missing,denied,disk-full,partial-write -- python -m zipfile -c orders.zip orders.json
```

Read each fixture's `.fail-anything/report.json` for per-run timings and tracebacks. Exit 1 is expected for these versions. Paths, call order and exception handling can differ by platform or dependency version.
