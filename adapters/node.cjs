'use strict';

// Loaded via NODE_OPTIONS. Launchers must pass the preload through to the
// application. A suite describes one process, never an interleaved trace.
const fs = require('node:fs');
const path = require('node:path');
const { fileURLToPath } = require('node:url');
const { getCallSites } = require('node:util');
const entry = (process.argv[1] || '').replaceAll('\\', '/');
const npm = /\/(?:npm|npm-(?:cli|prefix)\.js)$/.test(entry);
// A disposable home has no update-check cache. Avoid contacting the registry
// on every control, trace and experiment just to check the launcher version.
if (npm && process.env.FAIL_ANYTHING_JOURNAL) process.env.npm_config_update_notifier = 'false';
const launcher = npm || /\/(?:tsx|tsx\/dist\/cli\.mjs)$/.test(entry) ||
  (process.execArgv.includes('--test') && !process.env.NODE_TEST_CONTEXT &&
    !process.execArgv.includes('--test-isolation=none'));

if (process.env.FAIL_ANYTHING_JOURNAL && !launcher &&
    require('node:worker_threads').isMainThread) {
  install();
}

function install() {
  const log = process.env.FAIL_ANYTHING_JOURNAL;
  const fault = JSON.parse(process.env.FAIL_ANYTHING_FAULT);
  const keys = new Set(JSON.parse(process.env.FAIL_ANYTHING_KEYS));
  for (const key of ['FAIL_ANYTHING_JOURNAL', 'FAIL_ANYTHING_KEYS',
                     'FAIL_ANYTHING_FAULT', 'NODE_OPTIONS']) delete process.env[key];

  const fd = fs.openSync(log, 'a');
  const write = fs.writeSync;
  const emit = event => write(fd, JSON.stringify(event) + '\n');
  try {
    fs.closeSync(fs.openSync(log + '.owner', 'wx'));
  } catch (error) {
    if (error.code !== 'EEXIST') throw error;
    emit({ event: 'multiple' });
    process.exit(87);
  }
  const occurrences = new Map();
  let total = 0;
  function hit(op, target) {
    const key = JSON.stringify([op, target]);
    const occurrence = (occurrences.get(key) || 0) + 1;
    occurrences.set(key, occurrence);
    if (++total <= 1024) emit({ event: 'observed', site: { op, target, occurrence } });
    else if (total === 1025) emit({ event: 'overflow' });
    const site = fault.site;
    if (site && site.op === op && site.target === target && site.occurrence === occurrence)
      return fault.kind;
  }
  const fired = () => emit({ event: 'injected', fault });
  function delay(resume) {
    emit({ event: 'delay_started', fault });
    setTimeout(() => { fired(); resume(); }, fault.value);
  }
  function failure(code, syscall, target) {
    return Object.assign(new Error(code + ': injected ' + syscall + ' failure, ' + target),
                         { code, syscall, path: target });
  }
  process.on('uncaughtExceptionMonitor', error => {
    if (!process.listenerCount('uncaughtException') && !process.hasUncaughtExceptionCaptureCallback())
      emit({ event: 'uncaught', detail: String(error?.name || 'Error') });
  });

  // Best-effort guards apply to control runs too. These are not a sandbox.
  // npm scripts may change directory before starting Node. Neither cwd nor
  // a launcher-supplied HOME defines the boundary of the disposable copy.
  const project = path.join(path.dirname(path.dirname(log)), 'project');
  const root = process.platform === 'win32' ? project : fs.realpathSync.native(project);
  const home = path.join(path.dirname(path.dirname(log)), 'home');
  const inside = (base, file) => {
    const rel = path.relative(base, file);
    return !path.isAbsolute(rel) && rel !== '..' && !rel.startsWith('..' + path.sep);
  };
  function local(file) {
    if (!file) return false;
    const base = [root, home].find(dir => inside(dir, file));
    if (!base) return false;
    // Refuse to shorten a write through a link, including dangling links.
    for (let p = file; path.relative(base, p); p = path.dirname(p)) {
      if (fs.lstatSync(p, { throwIfNoEntry: false })?.isSymbolicLink()) return false;
      if (path.dirname(p) === p) return false;
    }
    return true;
  }
  function filename(value) {
    if (value instanceof URL) value = fileURLToPath(value);
    if (Buffer.isBuffer(value)) value = value.toString();
    if (typeof value === 'string' && value) return path.resolve(value);
  }
  const net = require('node:net');
  const connect = net.Socket.prototype.connect;
  function checkHost(host) {
    if (!host || /^(localhost|::1|\[::1\])$/i.test(host) ||
        (net.isIPv4(host) && host.startsWith('127.'))) return;
    throw failure('EACCES', 'non-loopback connection', host);
  }
  net.Socket.prototype.connect = function (...args) {
    const [opt, host] = Array.isArray(args[0]) ? args[0] : args;
    checkHost(opt && typeof opt === 'object' ? opt.host : typeof host === 'string' ? host : null);
    return Reflect.apply(connect, this, args);
  };

  function hookFile(api, name, op, mode) {
    const original = api[name];
    const callback = mode === 'callback';
    const sync = mode === 'sync';
    api[name] = function wrapped(...args) {
      const call = () => Reflect.apply(original, this, args);
      const done = args.at(-1);
      if (callback && typeof done !== 'function') return call();
      const file = filename(args[op === 'replace' ? 1 : 0]);
      if (!file) return call(); // descriptor or FileHandle
      if (op !== 'read' && (!local(file) || (op === 'replace' && !local(filename(args[0])))))
        throw failure('EACCES', 'write outside disposable workspace', file);
      if (fault.control || !inside(root, file)) return call();
      // Node loads modules via readFileSync and implements appendFile using
      // writeFile. Exclude these internal calls without filtering user paths.
      let frame;
      if (getCallSites) {
        frame = getCallSites(2)[1]?.scriptName;
      } else {
        const caller = {};
        Error.captureStackTrace(caller, wrapped);
        frame = String(caller.stack).split('\n', 2)[1];
      }
      if (/\bnode:(?:internal\/(?:modules|fs)\/|fs\b)|[\\/]tsx[\\/]dist[\\/]/.test(frame)) return call();
      const target = path.relative(root, file).split(path.sep).join('/');
      const kind = hit(op, target);
      if (!kind) return call();
      if (kind === 'delay') {
        if (sync) {
          emit({ event: 'delay_started', fault });
          Atomics.wait(new Int32Array(new SharedArrayBuffer(4)), 0, 0, fault.value);
          fired();
          return call();
        }
        // A caller can change cwd while the timer is pending.
        args[0] = file;
        if (callback) {
          delay(call);
          return;
        }
        return new Promise(resolve => delay(resolve)).then(call);
      }
      const code = { missing: 'ENOENT', denied: 'EACCES', 'disk-full': 'ENOSPC',
                     'replace-error': 'EIO' }[kind];
      if (code) {
        const error = failure(code, name, target);
        if (callback) {
          // An immediate process.exit() can cancel the pending notification.
          process.nextTick(() => { fired(); done(error); });
          return;
        }
        fired();
        if (sync) throw error;
        return Promise.reject(error);
      }
      if (kind !== 'partial-write' && kind !== 'interrupt-write') return call();
      const data = args[1], options = args[2];
      const encoding = typeof options === 'string' ? options : options?.encoding;
      const bytes = typeof data === 'string' ? Buffer.from(data, encoding || 'utf8') :
        ArrayBuffer.isView(data) ? Buffer.from(data.buffer, data.byteOffset, data.byteLength) : null;
      if (!bytes || bytes.length < 2) return call();
      args[1] = bytes.subarray(0, Math.floor(bytes.length / 2));
      function complete() {
        // Only a successful prefix write counts as delivery.
        fired();
        if (kind === 'interrupt-write') process.reallyExit(86);
        const error = failure('EIO', name, target);
        if (callback) return done(error);
        throw error;
      }
      if (callback) {
        args[args.length - 1] = err => err ? done(err) : complete();
        return call();
      }
      if (!sync) return call().then(complete);
      call();
      complete();
    };
  }
  for (const [name, op] of Object.entries({
    readFile: 'read', writeFile: 'write', appendFile: 'write', rename: 'replace'
  })) {
    hookFile(fs, name + 'Sync', op, 'sync');
    hookFile(fs, name, op, 'callback');
    hookFile(fs.promises, name, op, 'promise');
  }

  if (!fault.control) {
    if (keys.size) {
      process.env = new Proxy(process.env, {
        get(env, key) {
          if (keys.has(key) && hit('env', key) === 'unset') {
            fired();
            return undefined;
          }
          return env[key];
        }
      });
    }
    const cp = require('node:child_process');
    const missing = path.join(__dirname, 'missing-executable');
    function replaceExecutable(file) {
      return typeof file === 'string' && !/[\\/]esbuild(?:\.exe)?$/.test(file) &&
        hit('spawn', path.basename(file)) === 'missing-executable';
    }
    // spawn and execFile share this path. Observe ENOENT without installing an
    // error listener, which would suppress Node's unhandled error behavior.
    const spawn = cp.ChildProcess.prototype.spawn;
    cp.ChildProcess.prototype.spawn = function (options) {
      if (!replaceExecutable(options.file)) return spawn.call(this, options);
      const emitChild = this.emit;
      this.emit = function (event, ...args) {
        if (event === 'error' && args[0]?.code === 'ENOENT') fired();
        return Reflect.apply(emitChild, this, [event, ...args]);
      };
      return spawn.call(this, { ...options, file: missing });
    };
    for (const name of ['spawnSync', 'execFileSync']) {
      const original = cp[name];
      cp[name] = function (file, ...args) {
        const options = Array.isArray(args[0]) ? args[1] : args[0];
        if (options?.shell || !replaceExecutable(file)) return original(file, ...args);
        try {
          const result = original(missing, ...args);
          if (result?.error?.code === 'ENOENT') fired();
          return result;
        } catch (error) {
          if (error.code === 'ENOENT') fired();
          throw error;
        }
      };
    }
  }

  const networkCode = { reset: 'ECONNRESET', timeout: 'ETIMEDOUT' };
  const fetch = globalThis.fetch;
  if (fetch) globalThis.fetch = async function (input, init) {
    const url = new URL(input instanceof Request ? input.url : input);
    if (!['http:', 'https:'].includes(url.protocol)) return fetch(input, init);
    const host = url.hostname;
    checkHost(host);
    if (fault.control) return fetch(input, init);
    const kind = hit('connect', host);
    if (networkCode[kind]) {
      const cause = failure(networkCode[kind], 'connect', host);
      fired();
      throw new TypeError('fetch failed', { cause });
    }
    if (kind === 'delay') await new Promise(resolve => delay(resolve));
    const response = await fetch(input, init);
    if (hit('response', host) !== 'http-503') return response;
    const altered = new Response(response.body, {
      status: 503, statusText: 'Service Unavailable', headers: response.headers
    });
    fired();
    return altered;
  };

  if (!fault.control) {
    // HTTP and HTTPS share ClientRequest, including the get() convenience API.
    const proto = require('node:http').ClientRequest.prototype;
    const onSocket = proto.onSocket, originalEmit = proto.emit;
    proto.onSocket = function (socket, error) {
      if (error || !socket || this.socketPath) return onSocket.call(this, socket, error);
      const host = this.host || 'localhost';
      const kind = hit('connect', host);
      if (kind === 'delay') {
        delay(() => onSocket.call(this, socket));
        return;
      }
      if (networkCode[kind]) {
        const err = failure(networkCode[kind], 'connect', host);
        this.destroy(err);
        fired();
      }
      return onSocket.call(this, socket);
    };
    proto.emit = function (event, ...args) {
      if (event === 'response' && hit('response', this.host || 'localhost') === 'http-503') {
        args[0].statusCode = 503;
        args[0].statusMessage = 'Service Unavailable';
        fired();
      }
      return Reflect.apply(originalEmit, this, [event, ...args]);
    };
  }
  require('node:module').syncBuiltinESMExports();
  emit({ event: 'ready', protocol: 1, adapter: 'node', detail: 'node ' + process.version });
}
