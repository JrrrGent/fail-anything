"""Verify the standalone archive from an empty directory and a minimal PATH."""
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import tomllib
from targets import NATIVE

version = tomllib.loads(Path("Cargo.toml").read_text())["package"]["version"]
archive = NATIVE + (".zip" if os.name == "nt" else ".tar.gz")
with tempfile.TemporaryDirectory() as tmp:
    root = Path(tmp)
    install = root / "install with spaces"
    shutil.unpack_archive(Path("dist") / f"fail-anything-{archive}", install)
    binary = shutil.which("fail-anything", path=str(install))
    assert binary and Path(binary).parent == install
    env = dict(os.environ, PATH=str(install))
    for action in ("doctor", "demo"):
        report = json.loads(subprocess.check_output([binary, action, "--json"], env=env, cwd=root, timeout=60))
        if action == "doctor":
            assert report["version"] == version and report["ok"]
        else:
            assert report["test"]["summary"]["failed"] == 1
            assert report["verify"]["summary"]["exit_code"] == 0
    assert not (root / ".fail-anything").exists()
