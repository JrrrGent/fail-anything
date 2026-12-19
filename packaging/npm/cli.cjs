#!/usr/bin/env node
const { spawnSync } = require('node:child_process');
const path = require('node:path');

const binary = process.platform === 'win32' ? 'fail-anything.exe' : 'fail-anything';
const result = spawnSync(path.join(__dirname, 'bin', binary), process.argv.slice(2), {
  stdio: 'inherit',
  shell: false,
});
if (result.error) {
  console.error('fail-anything: ' + result.error.message);
}
process.exitCode = result.status ?? 2;
