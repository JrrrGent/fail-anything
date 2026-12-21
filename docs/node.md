# JavaScript and TypeScript

The experimental Node adapter ships with Fail Anything 0.5.0. Start a new suite to trace JavaScript or TypeScript. Replaying a process-only suite from 0.3.0 preserves its original adapter.

## Try a real interrupted save

From the repository root, run either example. Both need only Node. Use Node 22.18+ or 24 with native type stripping for the TypeScript version. Run `fail-anything doctor` to check your runtime.

```sh
fail-anything test --cwd examples/node --check-json total.json --fault partial-write -- node ledger.js
fail-anything test --cwd examples/node --check-json total.json --fault partial-write -- node ledger.ts
fail-anything replay 001 --cwd examples/node --verbose
```

[JavaScript](../examples/node/ledger.js) uses synchronous calls. [TypeScript](../examples/node/ledger.ts) awaits promises. Both catch the write error and exit zero. The real prefix write leaves `12` on disk instead of `1234`. Both values parse as JSON. The declared value check catches the difference and the CLI returns 1.

To try a repair, retry the same write once in the catch block of the last example you ran. Then run `fail-anything verify --cwd examples/node`. The first attempt still has to fail, and the final total must match the clean run. If a repair removes or moves the original operation, start a new suite to test the new design. The old trigger remains unverified.

## Test your app

```sh
fail-anything scan -- node main.cjs
fail-anything test --fault missing,denied -- node main.mjs
fail-anything test --check-json output.json -- tsx app.ts
fail-anything test -- npm test
fail-anything test -- node --test --test-reporter=dot app.test.js
```

- Use relative script paths. Install dependencies yourself before testing. The runner never installs Node packages. It copies regular files including `node_modules` within the [snapshot limits](engine.md#scope-and-safety). Linked dependencies and Unix symlink shims can be absent.
- TypeScript runs through Node's native support for erasable syntax, or your own `tsx` installation in the project or on PATH. The adapter does no type checking. For other build pipelines, test the compiled JavaScript.
- Auto selection recognizes `node`, `nodejs`, `tsx` and npm test, start and run scripts. Use `--adapter node` for a renamed runtime. Use `--adapter process` to disable hooks. Older process-only suites retain that mode on replay.
- Prefer one short script. npm and tsx pass the preload to the application. Multiple instrumented entry points invalidate the run. The Node test runner's default timing output can make the baseline unstable. Use one test file and a deterministic reporter.
- Include a [state check](cli.md#state-checks). JSON comparison and schema validation run in Rust. Only `--assert check.py` needs Python.

## Coverage

| API | Scheduled faults |
| --- | --- |
| `fs.readFile` | `missing` (ENOENT), `denied` (EACCES), `delay` |
| `fs.writeFile`, `fs.appendFile` | `denied`, `disk-full` (ENOSPC before writing), `partial-write`, `interrupt-write`, `delay` |
| `fs.rename` | `replace-error` (EIO), selected by destination |
| Loopback `fetch`, HTTP and HTTPS clients | `reset` (ECONNRESET), `timeout` (ETIMEDOUT), `delay`, `http-503` |
| `process.env.NAME` | `unset` returns undefined for one selected lookup of an explicit `--env NAME` |
| `spawn`, `execFile` and synchronous variants | `missing-executable` redirects to an absent executable and requires an ENOENT result |

File hooks cover synchronous, callback and promise forms in CommonJS and ESM. Paths are relative to the project. Errors use the API's throw, callback or rejection channel. A partial write completes half the supplied bytes, rounded down, before EIO. An interrupted write terminates with exit 86 after the prefix. Strings and byte views need at least two bytes. A failed prefix, unsupported payload or absent site cannot confirm delivery.

Network targets use the hostname and occurrence, without URL paths, ports or queries. Fetch faults act at request time. HTTP client faults act at socket assignment, including reused sockets. Timeouts deliver errors immediately. Use `delay` for elapsed time. Status 503 requires a real response and keeps its body. The replacement Fetch response can lose metadata such as its URL.

The adapter instruments one main thread. Streams, file descriptors, FileHandles, native extensions, worker threads, subprocess internals, HTTP/2, raw socket faults and general promise scheduling are outside coverage. Hooks change function identity. Custom loaders and wrappers can bypass discovery. A successful control and trace only establish agreement on the measured outputs.

Use trusted scripts and disposable fixtures. Guards restrict common path-based writes and non-loopback connections in the instrumented process. Other APIs, children and launchers can access the host by default. See [experimental OS isolation](isolation.md) for additional restrictions and Windows module resolution changes.
