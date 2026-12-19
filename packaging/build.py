"""Build the native archive and a matching wheel from the locked Cargo project."""
from pathlib import Path
import os
import shutil
import subprocess
import tempfile
import tomllib
import zipfile

version = tomllib.loads(Path("Cargo.toml").read_text())["package"]["version"]
if os.environ.get("GITHUB_REF_TYPE") == "tag" and os.environ["GITHUB_REF_NAME"] != "v" + version:
    raise SystemExit("Tag does not match Cargo.toml")
for doc in ["README.md", "docs/install.md"]:
    if "expanded_assets/v" + version not in Path(doc).read_text(encoding="utf-8"):
        raise SystemExit(f"Update the pip release link in {doc}")

windows = os.name == "nt"
exe = "fail-anything.exe" if windows else "fail-anything"
platform = "windows" if windows else "linux"
dist = Path("dist")
dist.mkdir(exist_ok=True)
subprocess.run(["maturin", "build", "--release", "--locked", "--out", str(dist),
                *([] if windows else ["--compatibility", "linux"])], check=True)

# The binary in the wheel must be the same build that goes in the archive.
wheel, = dist.glob(f"fail_anything-{version}-*.whl")
with zipfile.ZipFile(wheel) as archive:
    prefix = f"fail_anything-{version}.dist-info/licenses/"
    for name in ["LICENSE", "NOTICE", "THIRD_PARTY_LICENSES.txt"]:
        assert archive.read(prefix + name) == Path(name).read_bytes()
    assert archive.read(f"fail_anything-{version}.data/scripts/{exe}") == Path("target/release", exe).read_bytes()

with tempfile.TemporaryDirectory() as work:
    package = Path(work)
    # Only tracked examples. Never ship a developer's saved experiment reports.
    files = subprocess.check_output(["git", "ls-files", "-z", "--", "skills", "examples", "docs"])
    for filename in files.decode().split("\0"):
        if filename:
            dest = package / filename
            dest.parent.mkdir(parents=True, exist_ok=True)
            shutil.copyfile(filename, dest)
    for name in ["README.md", "LICENSE", "NOTICE", "THIRD_PARTY_LICENSES.txt"]:
        shutil.copyfile(name, package / name)
    shutil.copy(Path("target/release", exe), package / exe)
    shutil.make_archive(str(dist / f"fail-anything-{platform}-x86_64"),
                        "zip" if windows else "gztar", package)
