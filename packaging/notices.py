"""Collect the license texts for Rust dependencies on every release target."""
from collections import defaultdict
import json
from pathlib import Path
import subprocess

licenses = defaultdict(set)
for target in ["x86_64-pc-windows-msvc", "x86_64-unknown-linux-gnu",
               "aarch64-unknown-linux-gnu", "aarch64-apple-darwin", "x86_64-apple-darwin"]:
    metadata = json.loads(subprocess.check_output([
        "cargo", "metadata", "--locked", "--format-version", "1", "--filter-platform", target
    ]))
    resolved = {node["id"] for node in metadata["resolve"]["nodes"]}
    for dep in metadata["packages"]:
        if dep["id"] not in resolved or not dep["source"]:
            continue
        name = f"{dep['name']} {dep['version']}"
        if "MIT" not in dep["license"] and dep["license"] not in ("Zlib", "Apache-2.0", "BSD-3-Clause"):
            raise ValueError(f"Review license for {name}")
        root = Path(dep["manifest_path"]).parent
        files = {path.name.upper(): path for path in root.iterdir()}
        license_file = next((files[k] for k in ("LICENSE-MIT", "LICENSE.MIT", "LICENSE", "LICENSE.TXT") if k in files), None)
        if not license_file and dep["name"].startswith("jsonschema-"):
            # These workspace members share the root crate's MIT license.
            parent = next(p for p in metadata["packages"] if p["name"] == "jsonschema"
                          and p["repository"] == dep["repository"] and p["license"] == dep["license"])
            license_file = Path(parent["manifest_path"]).with_name("LICENSE")
        if not license_file and name in ("uuid-simd 0.8.0", "vsimd 0.8.0"):
            # https://github.com/Nugine/simd/blob/d74c030d9dc4f3cae02146d1f497ff62726ef09a/LICENSE
            license_file = Path(__file__).parent / "licenses" / "simd-LICENSE"
        if not license_file:
            raise ValueError(f"Missing license for {name}")
        notices = [license_file]
        if "Unicode-3.0" in dep["license"]:
            notices.append(files["LICENSE-UNICODE"])
        for path in notices:
            licenses[path.read_text(encoding="utf-8").strip()].add(name)

with Path("THIRD_PARTY_LICENSES.txt").open("w", encoding="utf-8", newline="\n") as out:
    for text, crates in sorted(licenses.items(), key=lambda entry: min(entry[1])):
        print(", ".join(sorted(crates)), text, "", sep="\n\n", file=out)
