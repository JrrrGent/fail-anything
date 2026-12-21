# Roadmap

## Done

- Install the native CLI on Windows x64 or on macOS and glibc Linux for x64 and ARM64. Check your setup with `doctor` and try a real failure with `demo`.
- Test CPython file, network and process operations. Run other commands with selected inputs or environment variables removed.
- Catch silent damage with JSON comparisons, schemas and custom assertions. [See the false pass we fixed](benchmarks.md#the-false-pass).
- Replay a saved case and verify a repair locally. Connect Codex or Claude Code through MCP.
- [Compare six workloads](benchmarks.md#cross-language-results) on Windows, including three unmodified CLIs and verified application repairs in Python, JavaScript and TypeScript.

- Use exact file selection, keyed environment comparisons, [experimental Node.js tracing](node.md) and [stronger verification](verification.md). Try repeated trials, file comparisons, SQLite integrity checks and JSON rules in `fail-anything.toml`.
- Export [HTML and JUnit reports](reporting.md) and GitHub Actions summaries.

## Next

- Validate the [experimental sandbox](isolation.md) on native Linux and more Windows installations. Check runtime compatibility and network enforcement before expanding support.
- Repeat the [cross-language benchmarks](benchmarks.md#run-the-comparison) on native Linux and expand [Node.js coverage](node.md) beyond path-based file operations.

## Later

- Track regressions across test suites and commits in continuous integration.

See the [fault reference](engine.md#fault-reference) for current limits. Priorities may change as users share reproducible cases.
