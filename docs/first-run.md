# First run

## Doctor

Run `fail-anything doctor` inside a project or pass `--cwd PATH`. The command checks its version and build target, tests directory access with disposable files and looks for the CLI and optional tools on PATH. It doesn't contact registries or install anything. A different PATH entry may be an npm launcher or an older installation. Compare `--version` with the executable path in the report.

The Python check launches a small temporary workload and looks for a traced file read. This requires CPython 3.11–3.15 with its standard library and startup hooks. The runner tries `python3` if `python` is absent. Doctor also probes a real Node.js file read and shows the runtime's native TypeScript setting. The optional tsx, Codex and Claude Code checks look on PATH. Their presence says nothing about account access. Install the dependencies of your own workload separately. Run `scan` to catch missing imports before a suite.

`doctor --json` exposes the same checks with separate `required` and `ok` fields. Missing optional software does not change the exit status. A failed required check returns 2.

## Demo

`fail-anything demo` runs the embedded ledger with two orders and a backup. The normal total is 1234. The process condition `--without orders.json` removes the primary file from an experiment copy. The first recovery policy treats the missing input as an empty list and writes zero. Although the process exits successfully, `--check-json total.json` catches the mismatch.

The demo reads the saved suite, replays the same case, changes the temporary policy to read the backup and verifies again. It requires a matching baseline, a confirmed removal and restored JSON before it returns 0. No user suite is touched. Use `demo --json` to capture all three reports before the fixture disappears. This exercises process mode and needs no interpreter.

## Keyboard menu

Run `fail-anything` in a terminal. Select with arrows or j/k and Enter, or use a number. Press q to exit. Commands run in the current directory. For a test, enter a command such as `python app.py` and then optional flags such as `--check-json out.json`. Single-quote paths containing spaces or Windows backslashes. Input is split into arguments without running a shell. Pipes, glob expansion and shell variables are unavailable.

Review the saved command before using replay or verify. A new successful test replaces the saved suite. The repair action can save a local brief without launching an agent.

With redirected stdin or stdout, a CI environment variable or TERM=dumb, an argument-free invocation prints help and exits. Explicit commands and MCP never open the menu.
