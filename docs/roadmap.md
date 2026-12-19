# Starting point and priorities

The initial checkout contained Git metadata only. There was no code, test suite, release pipeline or history to migrate. The reference workflow in [Fast Anything](https://github.com/EL4CTEO/fast-anything) uses a familiar command, a private project copy and repeatable checks. Here the hard problems are attribution, isolating side effects and retaining an experiment across a repair.

1. Execute trusted commands in fresh copies, restrict the inherited environment, manage the process tree and capture bounded evidence. Stop on a broken baseline.
2. Discover actual operations. Schedule one intervention per run. Distinguish observed delivery, imposed conditions and missed triggers. Make differences and uncertain outcomes visible.
3. Save a versioned plan, replay exact targets, and verify against the original baseline and declared invariants. Test failures, recoveries and the harness itself.
4. Expose the same evidence to agents, document limitations, measure real workloads and package Windows and Linux builds.
5. Next up is a shared Node.js adapter for JavaScript and TypeScript. The npm package currently delivers the Rust CLI. Later investigations include stronger OS containment, repeated runs for probabilistic failures and richer application-specific state checks.
