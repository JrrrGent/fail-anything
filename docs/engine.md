# How experiments work

## Scope and safety

Use a trusted project with disposable inputs. A test executes the supplied command multiple times with the current user's OS permissions. A saved report contains an executable command. Only replay reports you trust.

- The runner creates a snapshot of the directory named by `--cwd`, then populates a new temporary directory from it for every execution. No hard links back to the source are used. Relative program paths containing a directory component are resolved in the copy. Absolute program paths and arguments are passed through. Use relative arguments for fixtures and outputs.
- The snapshot skips links, special files, `.git`, `.fail-anything`, `.env`, `.env.*`, `.venv`, `venv`, `.ssh`, `.aws`, `target`, `__pycache__` and Python bytecode. Other files, including untracked files and credentials stored under other names, may be copied. The project limit is 512 MiB and fewer than 50,000 entries. Use a smaller fixture directory if needed. For a virtual environment, invoke its installed interpreter by absolute path.
- Environment inheritance is restricted to PATH, selected OS and locale variables and names explicitly requested with `--env`. Home, application data and temporary directories point into the disposable directory. Python runs with a fixed hash seed, unbuffered UTF-8 output, no user site and no bytecode writes. Stdin is closed. No shell is added.
- The CPython adapter installs a best-effort audit hook to block common writes outside the temporary directory and non-loopback IP connects. It cannot police all APIs, native code, DNS, subprocesses or inherited handles. Process mode has no filesystem or network filter. Shell commands and absolute paths can still change the host. For untrusted code, use a separate sandbox.
- Windows creates the command suspended, assigns a [Job Object](https://learn.microsoft.com/en-us/windows/win32/procthread/job-objects), and resumes it. Linux starts a dedicated process group. The runner stops the group on deadline and cleans up remaining descendants after the command exits. A detached process can escape a Unix group. An abrupt shutdown of the runner may leave temporary files or child processes.
- The only intended project writes from the runner are under `.fail-anything/`. Reports contain command arguments, captured output, file names and exception details. Environment values are never deliberately recorded, but a command can print them. The directory has a local Git ignore rule. Never put secrets in command arguments or commit reports without review.

## Measurement

A control run uses no fault wrappers. CPython keeps the audit and exception hooks. After a successful control, a second no-fault run records up to 1,024 operations. A broken baseline stops the suite. Differences in stdout or required JSON values between controls, incomplete capture or non-UTF-8 streams prevent definitive verdicts. Stderr changes are reported separately because diagnostics commonly change during expected error handling.

The planner selects the first occurrence of each operation and target. Use `--occurrence 2` for the second and `--fault missing,denied` to filter fault kinds. A full plan follows observation order. When the candidate count exceeds `--max` (default 24, maximum 256), the planner rotates through operation families, prioritizing process conditions and damaging writes. It visits distinct sites before adding variants. `--seed 42` enables deterministic shuffling within priorities. Replay always uses the saved selectors. Each experiment runs alone on a fresh copy. Set `--timeout-ms` to change the 10,000 ms per-process deadline.

A Python fault matches the operation type, relative path or endpoint name, and occurrence. A separate event confirms intervention. A one-byte write cannot be split into a nonempty prefix and remainder, so a partial write on it is marked missed. A delay records completion after sleeping. If the process times out during the delay, the result stays inconclusive.

## Fault reference

| Kind | Trigger and effect | Status |
| --- | --- | --- |
| `without` | `--without FILE` removes one regular file from the copied project before launch | Process condition |
| `unset` | `--env NAME` omits an inherited variable in process mode or raises KeyError at one selected Python lookup | Process condition or Python hook |
| `memory` | `--memory-mb N` limits per-process committed memory on Windows or address space on Linux | Experimental process condition |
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
- An uncaught Python exception, recognized crash, deadline violation or broken state check supplies failure evidence. Intentional exit 86 during `interrupt-write` needs a check on the affected file or an explicit application assertion. An unrelated JSON check leaves it inconclusive. `--accept-exit` and `--allow-output-change` cannot waive a broken state check.
- `report.json` holds the version, platform, source digest, command, options, control, baseline trace, plan, cases and evidence. A failed baseline writes `baseline-error.json` without replacing the saved test. `scan.json`, `replay.json` and `verify.json` preserve the latest result of each action. A per-project file lock prevents concurrent local writers.
- Replay and verification reuse the saved command and selectors with the current source. Verification requires matching normal stdout, checked JSON values, platform, reported Python runtime, effective environment digest and root dependency file hashes. These cover requirements.txt, pyproject.toml and common Python, Rust and JavaScript lockfiles. The fingerprint cannot detect every installed dependency change. Environment hashes can expose guessable values. Use disposable inputs and keep reports private.
- A schema or assertion script edit requires a new test. Version 0.2 writes report format 2. Older suites can still be replayed to expose failures, but lack the runtime evidence needed to prove a repair. Save a copy and run a fresh test before starting a repair. A missed trigger cannot prove a fix.
