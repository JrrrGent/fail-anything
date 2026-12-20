# Install Fail Anything

Pick one installation method. The prebuilt packages target Windows and Linux x86-64. Each contains the Rust executable and embedded Python adapter. To test a Python script, install Python and that script's dependencies separately.

## Native executable

Download the [latest release](https://github.com/JrrrGent/fail-anything/releases/latest). Compare the archive's SHA-256 digest with the release's `SHA256SUMS`, extract it, and add the directory containing the executable to your PATH.

- Windows requires the [Microsoft Visual C++ x64 runtime](https://learn.microsoft.com/en-us/cpp/windows/latest-supported-vc-redist).
- Linux builds target glibc systems. Use Ubuntu 24.04 or a compatible distribution. For other environments, build from source.

## pip

Use a virtual environment with Python 3.11–3.14. pip selects the matching Windows or Linux wheel from [PyPI](https://pypi.org/project/fail-anything/). To install offline, download the matching wheel and pass its local path to `python -m pip install`.

```sh
python -m pip install fail-anything
```

## npm

With Node.js 18 or newer, install [fail-anything from npm](https://www.npmjs.com/package/fail-anything). The package includes both executables and a launcher. JavaScript and TypeScript applications currently use process mode.

```sh
npm install -g fail-anything
```

For offline installation, download [fail-anything.tgz](https://github.com/JrrrGent/fail-anything/releases/latest/download/fail-anything.tgz) and run `npm install -g ./fail-anything.tgz --offline` in the download directory.

## Cargo

Use Rust 1.89 or newer and a native linker. Cargo builds the [published crate](https://crates.io/crates/fail-anything).

```sh
cargo install fail-anything --locked
```

From a local checkout, run `cargo install --path . --locked`.

## Check the installation

Run `fail-anything --version` and `fail-anything test --help`. For the full demo fixtures, use the ZIP, tarball or a source checkout. The [quick start](../README.md#quick-start) demonstrates a real partial write.

## License history

Starting with v0.1.2, Fail Anything is distributed under [Apache 2.0](../LICENSE). The earlier [v0.1.0](https://github.com/JrrrGent/fail-anything/blob/v0.1.0/LICENSE) and [v0.1.1](https://github.com/JrrrGent/fail-anything/blob/v0.1.1/LICENSE) releases remain under their original MIT terms.
