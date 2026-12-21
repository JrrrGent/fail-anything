# Experimental OS isolation

Available in Fail Anything 0.5.0 on Windows and Linux. Use trusted commands, disposable data and a small [file selection](cli.md#choose-files-to-copy). Keep untrusted code in a dedicated VM. The runner, report generation, MCP server and any repair agent still run with your permissions.

Start with a scan. If the clean command needs to write output, use `--sandbox` and omit `--read-only`.

```sh
fail-anything scan --read-only -- node app.js
fail-anything test --sandbox --check-json out.json -- node app.js
fail-anything replay 001
fail-anything verify
```

| Option on scan or test | Project copy | Network |
| --- | --- | --- |
| No isolation options | Writable | Host, subject to adapter guards |
| `--sandbox` or `--network isolated` | Writable | Isolated |
| `--read-only` | Read-only | Isolated |
| `--sandbox --network host` (Linux only) | Writable unless paired with `--read-only` | Host, subject to adapter guards |

You can also put `sandbox = true` or `read-only = true` at the top of `fail-anything.toml`. A CLI restriction still applies if the config says false. Use `--no-config` for a separate suite without project settings. Host network sharing needs an explicit CLI request.

Each control, trace and trial gets a fresh workspace. Python assertions run with the same OS restrictions as the workload. Temporary storage and the adapter journal stay writable. A read-only project can invalidate an ordinary write-heavy baseline. An isolated network can make a host service unreachable before injection. Inspect the clean run first.

Sandbox startup errors stop execution without falling back to an ordinary command. Format 5 reports store the options and each run's backend, network mode and project access. Replay and verification reuse these settings, including through MCP. They reject missing policy data or a different backend. The report records the selected OS controls. It cannot certify every filesystem or network operation.

## Windows

[AppContainer](https://learn.microsoft.com/en-us/windows/win32/secauthz/implementing-an-appcontainer) uses a temporary per-execution profile with zero capabilities. The runner checks the suspended process token and profile SID before resuming the process in a Job Object. It modifies file permissions only in the disposable workspace. Windows can still expose resources accessible to packaged apps. No loopback exemption is created. Do not rely on a local server being reachable.

- Use a native `.exe` that packaged apps can access. Try a system-wide runtime or a portable runtime inside the project. Per-user Python installations may fail to load DLLs. Launch Node scripts directly instead of using an npm `.cmd` shim.
- The Node adapter sets `--preserve-symlinks` and `--preserve-symlinks-main` so module resolution can run without inspecting the drive root. This can change module identity. Snapshot links are already excluded.
- Run in a normal desktop session. An outer sandbox can prevent profile creation. The runner removes its temporary profile on normal exit and reports cleanup errors. Forced termination can leave a profile behind.

## Linux

Requires [bubblewrap](https://manpages.debian.org/trixie/bubblewrap/bwrap.1.en.html) at `/usr/bin/bwrap` with `--disable-userns` and `--json-status-fd`, plus permission to create user namespaces. The launcher requests private PID, IPC, UTS, mount and user namespaces. Isolated networking adds a private network namespace. A server inside it cannot use the host's loopback interface.

The filesystem exposes read-only system runtimes under `/usr`, standard binary and library paths, selected resolver files, private temporary storage, a device tree, procfs and the disposable copy. Home-directory runtimes, virtual environments outside the copy and host sockets may be unavailable. Try `/usr/bin/python3`. Bubblewrap reports child status separately. Signal exits can appear as shell-style exit codes. Memory ceilings also affect the launcher.

## Reproduce the checks

```sh
cargo test --locked --all-targets
cargo test --locked --test isolation -- --ignored --test-threads=1
```

The second command requires a native host with system Node.js and CPython. It checks read-only writes, an external sentinel, writable scratch space, a live host loopback listener, argument handling, deadlines, genuine partial-write delivery, replay and repair. Windows also stages a temporary CPython runtime to exercise assertions. Linux checks explicit host networking and a restricted assertion.

Windows x64 passed the native probes locally. Linux has compile and launch-plan coverage only pending native validation. macOS rejects sandbox requests. Ordinary runs remain available.
