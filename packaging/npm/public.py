"""Make an unscoped npmjs tarball without changing the GitHub Packages bundle."""
import hashlib
import io
import json
from pathlib import Path
import sys
import tarfile
import tomllib

release = Path(sys.argv[1])
source = release / "fail-anything.tgz"
version = tomllib.loads(Path("Cargo.toml").read_text())["package"]["version"]
expected = hashlib.sha256(source.read_bytes()).hexdigest() + "  " + source.name
if expected not in (release / "SHA256SUMS").read_text().splitlines():
    raise SystemExit("Package checksum mismatch")

out = Path("dist") / f"fail-anything-{version}.tgz"
out.parent.mkdir(exist_ok=True)
with tarfile.open(source) as bundle, tarfile.open(out, "w:gz") as public:
    for member in bundle:
        if not member.isfile() or not member.name.startswith("package/") or ".." in member.name.split("/"):
            raise ValueError(member.name)
        data = bundle.extractfile(member)
        if member.name == "package/package.json":
            manifest = json.load(data)
            if manifest["name"] != "@jrrrgent/fail-anything" or manifest["version"] != version:
                raise ValueError("Unexpected package identity")
            manifest["name"] = "fail-anything"
            manifest["publishConfig"] = {"registry": "https://registry.npmjs.org/", "access": "public"}
            manifest["repository"] = {"type": "git", "url": "git+https://github.com/JrrrGent/fail-anything.git"}
            data = io.BytesIO(json.dumps(manifest, indent=2).encode())
            member.size = len(data.getvalue())
        public.addfile(member, data)
print(out)
