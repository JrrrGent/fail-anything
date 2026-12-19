"""Collect the license texts for Rust dependencies used by either release target."""
from collections import defaultdict
import json
from pathlib import Path
import subprocess

licenses = defaultdict(set)
for target in ["x86_64-pc-windows-msvc", "x86_64-unknown-linux-gnu"]:
    metadata = json.loads(subprocess.check_output([
        "cargo", "metadata", "--locked", "--format-version", "1", "--filter-platform", target
    ]))
    resolved = {node["id"] for node in metadata["resolve"]["nodes"]}
    for dep in metadata["packages"]:
        if dep["id"] not in resolved or not dep["source"]:
            continue
        name = f"{dep['name']} {dep['version']}"
        if "MIT" not in dep["license"]:
            raise ValueError(f"Review license for {name}")
        root = Path(dep["manifest_path"]).parent
        files = {path.name.upper(): path for path in root.iterdir()}
        notices = [files.get("LICENSE-MIT") or files["LICENSE"]]
        if "Unicode-3.0" in dep["license"]:
            notices.append(files["LICENSE-UNICODE"])
        for path in notices:
            licenses[path.read_text(encoding="utf-8").strip()].add(name)

with Path("THIRD_PARTY_LICENSES.txt").open("w", encoding="utf-8", newline="\n") as out:
    for text, crates in sorted(licenses.items(), key=lambda entry: min(entry[1])):
        print(", ".join(sorted(crates)), text, "", sep="\n\n", file=out)
