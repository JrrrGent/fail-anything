"""Per-interpreter instrumentation for trusted, disposable Python workloads."""
import builtins
import errno
import functools
import http.client
import io
import ipaddress
import json
import os
import socket
import subprocess
import sys
import threading
import time


def install():
    journal = os.environ.pop("FAIL_ANYTHING_JOURNAL")
    fault = json.loads(os.environ.pop("FAIL_ANYTHING_FAULT"))
    env_keys = set(json.loads(os.environ.pop("FAIL_ANYTHING_KEYS")))
    os.environ.pop("PYTHONPATH", None)  # Do not instrument grandchildren.
    root = os.path.realpath(os.getcwd())
    sandbox = os.path.dirname(root)
    original_open = builtins.open
    lock = threading.RLock()
    counts = {}
    total = 0

    def emit(**evidence):
        with lock, original_open(journal, "a", encoding="utf-8") as log:
            log.write(json.dumps(evidence, ensure_ascii=True) + "\n")

    def hit(op, target):
        nonlocal total
        with lock:
            key = (op, target)
            n = counts.get(key, 0) + 1
            counts[key] = n
            total += 1
            site = {"op": op, "target": target, "occurrence": n}
            if total <= 1024:
                emit(event="observed", site=site)
            elif total == 1025:
                emit(event="overflow")
            if fault.get("site") == site:
                return fault["kind"]
        return None

    def fired():
        emit(event="injected", fault=fault)

    def delay():
        emit(event="delay_started", fault=fault)
        time.sleep(fault["value"] / 1000)
        fired()

    def inside(path, base):
        try:
            return os.path.commonpath([path, base]) == base
        except ValueError:
            return False

    def local_name(path):
        if isinstance(path, int):
            return None
        path = os.path.realpath(os.fsdecode(path))
        if inside(path, root):
            return os.path.relpath(path, root).replace(os.sep, "/")
        return None

    # Tripwires for common accidental writes. Native extensions, inherited
    # descriptors and child programs still have the user's OS permissions.
    def audit(event, args):
        if event == "open":
            path, _, flags = args
            if flags & (os.O_WRONLY | os.O_RDWR | os.O_CREAT | os.O_TRUNC | os.O_APPEND):
                check_write(path)
        elif event in ("os.remove", "os.rmdir", "os.mkdir", "os.chmod", "os.truncate", "os.utime"):
            check_write(args[0])
        elif event in ("os.rename", "os.link"):
            check_write(args[0])
            check_write(args[1])
        elif event == "os.symlink":
            raise PermissionError("Fail Anything blocks symlink creation")
        elif event == "socket.connect" and isinstance(args[1], tuple):
            try:
                allowed = ipaddress.ip_address(args[1][0]).is_loopback
            except ValueError:
                allowed = False
            if not allowed:
                raise PermissionError("use a loopback test service with Fail Anything")

    def check_write(path):
        if isinstance(path, int) or os.fsdecode(path) == os.devnull:
            return
        if not inside(os.path.realpath(os.fsdecode(path)), sandbox):
            raise PermissionError("Fail Anything blocked a write outside the temporary directory")

    class WatchedWriter:
        # Never put a bound method back on the stream. That forms a cycle
        # and a temporary open(...).write(...) can stay buffered until GC.
        __slots__ = ("_stream", "_target", "__weakref__")

        def __init__(self, stream, target):
            object.__setattr__(self, "_stream", stream)
            object.__setattr__(self, "_target", target)

        @property
        def __class__(self):
            return self._stream.__class__

        def __getattr__(self, name):
            return getattr(self._stream, name)

        def __setattr__(self, name, value):
            setattr(self._stream, name, value)

        def __delattr__(self, name):
            delattr(self._stream, name)

        def __enter__(self):
            self._stream.__enter__()
            return self

        def __exit__(self, *exc):
            return self._stream.__exit__(*exc)

        def __iter__(self):
            iter(self._stream)
            return self

        def __next__(self):
            return next(self._stream)

        def __repr__(self):
            return repr(self._stream)

        def write(self, data, /):
            stream = self._stream
            target = self._target
            original = stream.write
            if stream.closed or not isinstance(data, (str, bytes, bytearray, memoryview)) or not data:
                return original(data)
            if isinstance(stream, io.TextIOBase) != isinstance(data, str):
                return original(data)
            kind = hit("write", target)
            if kind == "disk-full":
                fired()
                raise OSError(errno.ENOSPC, "injected disk full", target)
            if kind in ("partial-write", "interrupt-write"):
                if isinstance(data, memoryview):
                    if not data.c_contiguous:
                        return original(data)
                    data = data.cast("B")
                if len(data) < 2:
                    return original(data)
                size = len(data) // 2
                if original(data[:size]) != size:
                    raise OSError("could not write prefix")
                stream.flush()
                fired()
                if kind == "interrupt-write":
                    os._exit(86)
                raise OSError(errno.EIO, "injected interruption after prefix", target)
            if kind == "delay":
                delay()
            return original(data)

    def wrap_open(original):
        @functools.wraps(original)
        def traced(file, mode="r", *args, **kwargs):
            target = local_name(file)
            if target is None:
                return original(file, mode, *args, **kwargs)
            writing = any(c in mode for c in "wax+")
            kind = hit("open-write" if writing else "read", target)
            if kind == "missing":
                fired()
                raise FileNotFoundError(errno.ENOENT, "injected missing file", target)
            if kind == "denied":
                fired()
                raise PermissionError(errno.EACCES, "injected access denied", target)
            if kind == "delay":
                delay()
            stream = original(file, mode, *args, **kwargs)
            return WatchedWriter(stream, target) if writing else stream
        return traced

    replace = os.replace

    @functools.wraps(replace)
    def replace_file(src, dst, **kwargs):
        target = local_name(dst)
        if target and hit("replace", target) == "replace-error":
            fired()
            raise OSError(errno.EIO, "injected replace failure", target)
        return replace(src, dst, **kwargs)

    connect = socket.socket.connect

    @functools.wraps(connect)
    def connect_socket(sock, address):
        if isinstance(address, tuple):
            kind = hit("connect", str(address[0]))
            if kind == "reset":
                fired()
                raise ConnectionResetError(errno.ECONNRESET, "injected reset")
            if kind == "timeout":
                fired()
                raise socket.timeout("injected connection timeout")
            if kind == "delay":
                delay()
        return connect(sock, address)

    response = http.client.HTTPConnection.getresponse

    @functools.wraps(response)
    def get_response(conn, *args, **kwargs):
        result = response(conn, *args, **kwargs)
        if hit("response", conn.host) == "http-503":
            result.status = result.code = 503
            result.reason = "Service Unavailable"
            fired()
        return result

    popen = subprocess.Popen.__init__

    @functools.wraps(popen)
    def start_child(self, args, *rest, **kwargs):
        if isinstance(args, (tuple, list)) and args:
            target = os.path.basename(os.fsdecode(args[0]))
        else:
            target = "<command>"
        if hit("spawn", target) == "missing-executable":
            fired()
            raise FileNotFoundError(errno.ENOENT, "injected unavailable dependency", target)
        popen(self, args, *rest, **kwargs)

    getitem = type(os.environ).__getitem__

    def lookup(mapping, key):
        value = getitem(mapping, key)
        if mapping is os.environ and key in env_keys and hit("env", key) == "unset":
            fired()
            raise KeyError(key)
        return value

    previous = sys.excepthook
    thread_hook = threading.excepthook

    def exception(typ, value, tb):
        emit(event="uncaught", detail=typ.__name__)
        previous(typ, value, tb)

    def thread_exception(args):
        if args.exc_type is not SystemExit:
            emit(event="uncaught", detail=args.exc_type.__name__)
        thread_hook(args)

    sys.addaudithook(audit)
    sys.excepthook = exception
    threading.excepthook = thread_exception
    runtime = f"{sys.implementation.name} {sys.version}"
    if fault.get("control"):
        emit(event="ready", protocol=1, adapter="python", detail=runtime)
        return
    builtins.open = wrap_open(builtins.open)
    io.open = wrap_open(io.open)
    os.replace = replace_file
    socket.socket.connect = connect_socket
    http.client.HTTPConnection.getresponse = get_response
    subprocess.Popen.__init__ = start_child
    type(os.environ).__getitem__ = lookup
    emit(event="ready", protocol=1, adapter="python", detail=runtime)


if "FAIL_ANYTHING_JOURNAL" in os.environ:
    try:
        install()
    except Exception as error:
        print("Fail Anything adapter startup failed:", error, file=sys.stderr)
        os._exit(87)
