"""Combine the tested native archives into one offline npm package."""
import json
from pathlib import Path
import shutil
import subprocess
import tarfile
import tempfile
import tomllib
import zipfile

dist = Path("dist").resolve()
with tempfile.TemporaryDirectory() as work:
    package = Path(work)
    binaries = package / "bin"
    binaries.mkdir()
    with zipfile.ZipFile(dist / "fail-anything-windows-x86_64.zip") as archive:
        archive.extractall(package)
    (package / "fail-anything.exe").rename(binaries / "fail-anything.exe")
    for target, name in [
        ("linux-x86_64", "linux-x64"), ("linux-aarch64", "linux-arm64"),
        ("macos-x86_64", "darwin-x64"), ("macos-aarch64", "darwin-arm64"),
    ]:
        with tarfile.open(dist / f"fail-anything-{target}.tar.gz") as archive:
            program = binaries / f"fail-anything-{name}"
            program.write_bytes(archive.extractfile("./fail-anything").read())
            program.chmod(0o755)
    here = Path(__file__).parent
    shutil.copy(here / "cli.cjs", package)
    (package / "cli.cjs").chmod(0o755)
    manifest = json.loads((here / "package.json").read_text())
    version = tomllib.loads(Path("Cargo.toml").read_text())["package"]["version"]
    if not (dist / f"fail_anything-{version}-py3-none-win_amd64.whl").is_file():
        raise ValueError(f"Missing Windows wheel for {version}")
    manifest["version"] = version
    (package / "package.json").write_text(json.dumps(manifest, indent=2))
    subprocess.run([shutil.which("npm"), "pack", "--ignore-scripts", "--pack-destination", str(dist)],
                   cwd=package, check=True)
    (dist / f"jrrrgent-fail-anything-{manifest['version']}.tgz").replace(dist / "fail-anything.tgz")
