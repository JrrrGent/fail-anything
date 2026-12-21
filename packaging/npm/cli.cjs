#!/usr/bin/env node
const { spawnSync } = require('node:child_process');
const path = require('node:path');

const supported = process.platform === 'win32' ? process.arch === 'x64'
  : ['linux', 'darwin'].includes(process.platform) && ['x64', 'arm64'].includes(process.arch);
if (!supported) {
  console.error(`fail-anything: unsupported ${process.platform}/${process.arch}. Use x64 Windows, or x64/arm64 macOS or glibc Linux. See https://github.com/JrrrGent/fail-anything/blob/main/docs/install.md`);
  process.exit(2);
}
if (process.platform === 'linux' && process.report && !process.report.getReport().header.glibcVersionRuntime) {
  console.error('fail-anything: this Linux binary requires glibc. Try cargo install fail-anything --locked on your machine.');
  process.exit(2);
}
const binary = process.platform === 'win32' ? 'fail-anything.exe'
  : `fail-anything-${process.platform}-${process.arch}`;
const result = spawnSync(path.join(__dirname, 'bin', binary), process.argv.slice(2), {
  stdio: 'inherit',
  shell: false,
});
if (result.error) {
  const hint = result.error.code === 'EACCES'
    ? 'Check execute permissions and whether this volume allows running programs.'
    : 'Reinstall with npm install -g fail-anything or download the standalone binary.';
  console.error('fail-anything: ' + result.error.message + '\n' + hint);
}
process.exitCode = result.status ?? 2;
