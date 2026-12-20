"""Combine the two tested archives into a self-contained npm package."""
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
    with tarfile.open(dist / "fail-anything-linux-x86_64.tar.gz") as archive:
        linux = binaries / "fail-anything"
        linux.write_bytes(archive.extractfile("./fail-anything").read())
        linux.chmod(0o755)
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
