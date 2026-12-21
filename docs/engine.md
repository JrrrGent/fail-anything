# How experiments work

## Scope and safety

Use a trusted project with disposable inputs. By default a test executes the supplied command multiple times with the current user's OS permissions. An [experimental OS sandbox](isolation.md) is available on Windows and Linux. A saved report contains an executable command. Only replay reports you trust.

- The runner creates a snapshot of the directory named by `--cwd`, then populates a new temporary directory from it for every execution. No hard links back to the source are used. Relative program paths containing a directory component are resolved in the copy. Absolute program paths and arguments are passed through. Use relative arguments for fixtures and outputs.
- The snapshot skips links, special files, `.git`, `.fail-anything`, `.env`, `.env.*`, `.venv`, `venv`, `.ssh`, `.aws`, `target`, `__pycache__` and Python bytecode. Other files, including untracked files and credentials stored under other names, may be copied. The project limit is 512 MiB and fewer than 50,000 entries. Use a smaller fixture directory if needed. For a virtual environment, invoke its installed interpreter by absolute path.
- With `--include`, only the named regular files and their parent directories are copied. The exclusions still apply. The selection is saved and reused during replay. [See examples and limitations](cli.md#choose-files-to-copy).
- Environment inheritance is restricted to PATH, selected OS and locale variables and names explicitly requested with `--env`. Home, application data and temporary directories point into the disposable directory. Python runs with a fixed hash seed, unbuffered UTF-8 output, no user site and no bytecode writes. Stdin is closed. No shell is added.
- The CPython adapter installs a best-effort audit hook to block common writes outside the temporary directory and non-loopback IP connects. It cannot police all APIs, native code, DNS, subprocesses or inherited handles. Without OS isolation, process mode has no filesystem or network filter. Shell commands and absolute paths can still change the host. Keep untrusted code in a dedicated VM.
- Windows creates the command suspended, assigns a [Job Object](https://learn.microsoft.com/en-us/windows/win32/procthread/job-objects), and resumes it. Linux and experimental macOS builds start a dedicated process group. The runner stops the group on deadline and cleans up remaining descendants after the command exits. A detached process can escape a Unix group. An abrupt shutdown of the runner may leave temporary files or child processes.
- The only intended project writes from the runner are under `.fail-anything/`. Reports contain command arguments, captured output, file names and exception details. Environment values are never deliberately recorded, but a command can print them. The directory has a local Git ignore rule. Never put secrets in command arguments or commit reports without review.

## Measurement

A control run keeps the runtime guards and exception hooks active with observation and injection disabled. After a successful control, the first trace records up to 1,024 operations. A failed control or first trace stops the suite. By default another clean trace checks that the operation sequence repeats. Differences in stdout, required JSON values or watched files, incomplete capture, non-UTF-8 streams or inconsistent clean runs prevent definitive verdicts. See [repeated evidence](verification.md#repeated-evidence). Stderr changes are reported separately because diagnostics commonly change during expected error handling.

The planner selects the first occurrence of each operation and target. Use `--occurrence 2` for the second and `--fault missing,denied` to filter fault kinds. A full plan follows observation order. When the candidate count exceeds `--max` (default 24, maximum 256), the planner rotates through operation families, prioritizing process conditions and damaging writes. It visits distinct sites before adding variants. `--seed 42` enables deterministic shuffling within priorities. Replay always uses the saved selectors. Each trial runs alone on a fresh copy. Set `--timeout-ms` to change the 10,000 ms per-process deadline.

An adapter fault matches the operation type, relative path or endpoint name, and occurrence. A separate event confirms intervention. A one-byte write cannot be split into a nonempty prefix and remainder, so a partial write on it is marked missed. A delay records completion after sleeping. If the process times out during the delay, the result stays inconclusive.

### Shared adapter contract

Rust resolves the adapter once and saves it with the suite. Process mode has no preload. CPython uses an embedded sitecustomize module. [Node.js](node.md) uses an embedded CommonJS preload through NODE_OPTIONS. Both use a private JSON-lines journal separate from program output. The hooks remove startup variables before running the application.

Protocol 1 starts with `ready`, naming the adapter and runtime version. Each `observed` event names an operation, target and one-based occurrence. Rust validates the operation against that adapter's supported fault kinds. To confirm delivery it needs both the matching observation and an `injected` receipt carrying the exact scheduled fault. A delay also needs `delay_started`. Overflow, uncaught exceptions and missing or incompatible startup evidence remain distinct from delivery. This is a contract for trusted workloads. A program with access to the journal can falsify evidence.

## Fault reference

The table covers process conditions and CPython. See [Node.js coverage](node.md#coverage) for the corresponding JavaScript and TypeScript APIs and limits.

| Kind | Trigger and effect | Status |
| --- | --- | --- |
| `without` | `--without FILE` removes one regular file from the copied project before launch | Process condition |
| `unset` | `--env NAME` omits an inherited variable in process mode or raises KeyError at one selected Python lookup | Process condition or Python hook |
| `memory` | `--memory-mb N` limits per-process committed memory on Windows or address space on Linux. Unavailable on macOS | Experimental process condition |
| `missing`, `denied` | Raise FileNotFoundError on read or PermissionError on open | Python |
| `disk-full` | Raise ENOSPC on write after the file opened | Python |
| `replace-error` | Raise EIO before os.replace | Python |
| `missing-executable` | Raise FileNotFoundError on subprocess.Popen | Python |
| `partial-write` | Flush half the supplied characters or bytes, then raise EIO | Experimental Python |
| `interrupt-write` | Flush the prefix and stop the process with exit 86 | Experimental Python |
| `delay` | Sleep before open, write or connect, default 150 ms, configurable with `--delay-ms` | Experimental Python |
| `reset`, `timeout` | Raise ConnectionResetError or socket.timeout at socket.connect | Experimental Python |
| `http-503` | Override the status and reason of a real http.client response, retaining its body | Experimental Python |

`condition_applied` means the process started under that condition. It does not show whether an input was needed or a limit reached. `injected` indicates delivery at a matching operation. These application-level hooks do not emulate kernel faults or exhaust real disk space. Delay affects timing without controlling thread scheduling.

The embedded sitecustomize module covers the first CPython interpreter, builtins.open, io.open and the specific APIs above. A forwarding wrapper for writable streams preserves temporary-file lifetimes and intercepts direct write calls. Exact type identity differs. Native code, writes through raw buffers and writelines can bypass the hook. A child Python process does not automatically load it. Alternate runtimes, custom exception hooks and interpreter options like `-S` or `-I` can bypass observation. Missing startup confirmation invalidates the baseline. Use `--adapter process` to turn Python hooks off or `--adapter python` for a custom interpreter name.

## Verdicts and persistence

- Output stores the last 16 KiB per stream with temporary directory names normalized. Incomplete text cannot establish output equality. Execution time includes process startup and excludes copying. Timing differences alone do not fail a case.
- Repeat `--check-json FILE` for each output that must equal its clean value. Whitespace and object order are ignored. Array order and numeric representation can matter. Inputs must be regular files containing JSON with unique keys, at most 8 MiB each. Reports include raw and parsed SHA-256 digests. A schema alone can permit alternative values. See [state checks](cli.md#state-checks).
- An uncaught Python or Node.js exception, recognized crash, deadline violation or broken state check supplies failure evidence. Intentional exit 86 during `interrupt-write` needs a check on the affected file or an explicit application assertion. An unrelated JSON check leaves it inconclusive. `--accept-exit` and `--allow-output-change` cannot waive a broken state check.
- `report.json` holds the version, platform, source digest, command, options, control, baseline trace, plan, cases and evidence. A failed baseline writes `baseline-error.json` without replacing the saved test. `scan.json`, `replay.json` and `verify.json` preserve the latest result of each action. A per-project file lock prevents concurrent local writers.
- Replay and verification reuse the saved command and selectors with the current source. Verification requires matching normal stdout, checked JSON values, platform, reported adapter runtime, effective environment digest and root dependency file hashes. These cover requirements.txt, pyproject.toml, package.json, tsconfig.json, npm-shrinkwrap.json and common Python, Rust and JavaScript lockfiles. Only copied dependency files contribute to this check. The fingerprint cannot detect every installed dependency change.
- A schema or assertion script edit requires a new test. A missed trigger cannot prove a fix.

### Report compatibility and privacy

The [offline viewer](reporting.md) reads saved evidence without running the workload. Optional fields include a suite identifier, a start time, bounded verification history and changed file digests. The CLI captures checked JSON text only with explicit `--capture-json`. Treat reports, exports and MCP responses as sensitive.

Version 0.5.0 writes format 3 for standard runs, format 4 for explicit [verification options](verification.md) or project configuration, and format 5 for [sandboxed runs](isolation.md). The format changes keep older readers from silently omitting checks or OS restrictions.

`environment_hmac_sha256` authenticates the effective inherited environment before applying a fault. Random per-run paths are excluded. The key is generated locally and stored in `.fail-anything/environment.key`, separate from the JSON report and excluded from snapshots. Protect the key like a secret. Do not send the entire directory to a reviewer. An exported report can reveal whether two environments matched, and captured output can still contain sensitive data.

Moving a report without its key, losing the key or changing the environment prevents a successful verification. Preserve the old report and run a fresh test on the original code before a repair. Formats 1 and 2, including format 2 from the 0.3.0 release, are readable and replayable. Their unkeyed environment evidence cannot establish a fix. Opening old reports does not rewrite files already on disk.
