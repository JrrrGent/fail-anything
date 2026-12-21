# Install Fail Anything

Pick one installation method. Each prebuilt package contains the Rust executable and embedded instrumentation. Install the runtime and dependencies your application needs separately.

## Platforms

Version 0.5.0 targets Windows x64, glibc Linux x64 and ARM64, and macOS on Intel and Apple silicon. macOS builds reject `--memory-mb` and `--sandbox`. Windows ARM64 and musl Linux have no native release packages.

## Native executable

Download the [latest release](https://github.com/JrrrGent/fail-anything/releases/latest). Compare the archive's SHA-256 digest with the release's `SHA256SUMS`, extract it, and add the directory containing the executable to your PATH.

- Windows requires the [Microsoft Visual C++ x64 runtime](https://learn.microsoft.com/en-us/cpp/windows/latest-supported-vc-redist).
- Linux builds target glibc systems. Use Ubuntu 24.04 or a compatible distribution. For other environments, build from source.

## pip

Use a virtual environment with Python 3.11–3.15. pip selects the matching wheel from [PyPI](https://pypi.org/project/fail-anything/). To install offline, download the matching wheel and pass its local path to `python -m pip install`.

```sh
python -m pip install fail-anything
```

## npm

With Node.js 18 or newer, install [fail-anything from npm](https://www.npmjs.com/package/fail-anything). The package includes native executables and a launcher. For experimental [JavaScript and TypeScript tracing](node.md), use Node 22 or 24. No adapter package or global preload is needed.

```sh
npm install -g fail-anything
```

For offline installation, download [fail-anything.tgz](https://github.com/JrrrGent/fail-anything/releases/latest/download/fail-anything.tgz) and run `npm install -g ./fail-anything.tgz --offline` in the download directory.

## Cargo

Use Rust 1.89 or newer and a native linker. Cargo builds the [published crate](https://crates.io/crates/fail-anything).

```sh
cargo install fail-anything --locked
```

From a local checkout, run `cargo install --path . --locked`. Building this checkout also requires a C compiler for bundled SQLite. The resulting executable requires no separate SQLite installation.

## Check the installation

Run `fail-anything --version`, `fail-anything doctor` and `fail-anything demo`. The built-in demo needs only the native executable. See [first run](first-run.md) for the diagnostic checks and menu.

If the command is missing, reopen the terminal and run `Get-Command fail-anything -All` in PowerShell or `type -a fail-anything` in Bash. Remove older entries from PATH or put the desired location first.

- For an extracted archive, try `.\fail-anything.exe doctor` on Windows or `./fail-anything doctor` on Linux. On Linux, restore execute permission with `chmod +x ./fail-anything` if extraction dropped it.
- For pip, activate the virtual environment used for installation and check `python -m pip show fail-anything`. Its scripts live under Scripts on Windows or bin on Linux.
- For npm, run `npm prefix -g`. Add that directory on Windows or its bin subdirectory on Linux. The npm launcher requires Node.js even though the engine is native.
- For Cargo, check the bin directory inside CARGO_HOME (normally `~/.cargo/bin`).
- If the system reports a missing GLIBC version, the PyPI Linux wheel targets glibc 2.28 or newer. Cargo can also build locally with your system linker.

## License history

Starting with v0.1.2, Fail Anything is distributed under [Apache 2.0](../LICENSE). The earlier [v0.1.0](https://github.com/JrrrGent/fail-anything/blob/v0.1.0/LICENSE) and [v0.1.1](https://github.com/JrrrGent/fail-anything/blob/v0.1.1/LICENSE) releases remain under their original MIT terms.
