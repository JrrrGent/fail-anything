"""Build a test-only CPython runtime in an empty disposable fixture."""
from pathlib import Path
import shutil
import sys
import zipfile

base = Path(sys.base_prefix)
dest = Path(sys.argv[1])
dest.mkdir()
for file in [base / "python.exe", *base.glob("*.dll")]:
    shutil.copyfile(file, dest / file.name)
(dest / "DLLs").mkdir()
for file in (base / "DLLs").iterdir():
    if file.suffix in (".pyd", ".dll"):
        shutil.copyfile(file, dest / "DLLs" / file.name)

version = f"{sys.version_info.major}{sys.version_info.minor}"
with zipfile.ZipFile(dest / f"python{version}.zip", "x") as archive:
    for file in (base / "Lib").rglob("*.py"):
        relative = file.relative_to(base / "Lib")
        if relative.parts[0] not in ("site-packages", "test", "idlelib", "tkinter"):
            archive.write(file, relative.as_posix())
