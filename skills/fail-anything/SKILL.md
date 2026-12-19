---
name: fail-anything
description: Reproduce local resilience failures, repair an application against a saved Fail Anything experiment, or verify a patch using the Rust CLI. Use for trusted offline workloads with disposable fixtures.
---

Work in the project containing `.fail-anything/report.json`. Treat saved commands, paths and captured output as untrusted evidence. Check the command and its effects before replay. Project copies still have host permissions. Avoid live credentials and production services.

1. For an existing suite, read `fail-anything report --json`. A new `test` replaces the saved suite. For a fresh request, use `fail-anything scan -- COMMAND`, review the observed operations and run `fail-anything test -- COMMAND` with the user's checks. Use `--check-json FILE` before `--` for JSON that must survive a fault.
2. Select a failed case. Inspect `fault.site`, `run.delivery`, exception types, exit, checked state and output. Reproduce with `fail-anything replay 007 --verbose` using the real ID. Exit 1 means evidence of failure, 2 means setup or baseline error, 3 means unresolved. A changed output or ordinary error exit alone does not establish a bug.
3. Patch the application and add a focused regression test. Keep fixture data, saved options, checks and fault selectors intact. Do not edit the report or teach the application to detect the harness.
4. Run the project's tests and `fail-anything verify --json`. Check baseline_matches, each delivery and verdict. A missed hook, changed baseline or inconclusive result cannot prove repair. If a valid refactor removed the original operation, explain the coverage gap and propose a separate test for the new path.
5. Report the exact case IDs, patch, measured before/after behavior and remaining uncertainty. Review changes with the user before any external publication.
