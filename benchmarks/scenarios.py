"""Stage only known test data. All changes, including repairs, stay in the fixture."""
from dataclasses import dataclass
from importlib.metadata import distribution
import json
from pathlib import Path
import shutil
import sys

HERE = Path(__file__).resolve().parent
REPO = HERE.parent
NAMES = ("markdown", "prettier", "tsc", "checkout", "ledger", "jobs")
PACKAGES = {"prettier": "3.6.2", "typescript": "5.9.3", "yaml": "2.9.1"}


@dataclass
class Workload:
    command: list[str]
    flags: list[str]
    output: str
    # Patch one location in the disposable copy after the unchanged reruns.
    repair: tuple[str, str, str] | None = None

    def apply_repair(self, root):
        file, old, new = self.repair
        path = root / file
        source = path.read_text(encoding="utf-8")
        if source.count(old) != 1:
            raise ValueError(f"{file}: expected one repair site")
        path.write_text(source.replace(old, new), encoding="utf-8")


def stage(name, root, tools):
    def package(key):
        path = tools / "node_modules" / key
        meta = json.loads((path / "package.json").read_bytes())
        if (meta["name"], meta["version"]) != (key, PACKAGES[key]):
            raise ValueError(f"Expected {key}@{PACKAGES[key]}")
        return path

    python = sys.executable
    examples = REPO / "examples"
    node = shutil.which("node")
    if name not in ("markdown", "checkout") and not node:
        raise RuntimeError("Node.js is required for this workload")
    if name == "markdown":
        md = distribution("Markdown")
        if md.version != "3.10":
            raise ValueError("Install Markdown==3.10")
        shutil.copytree(md.locate_file("markdown"), root / "markdown",
                        ignore=shutil.ignore_patterns("__pycache__"))
        shutil.copyfile(REPO / "docs/engine.md", root / "guide.md")
        return Workload([python, "-m", "markdown", "-f", "guide.html", "guide.md"],
                        ["--fault", "disk-full,partial-write,interrupt-write", "--check-file", "guide.html"],
                        "guide.html")
    if name == "prettier":
        # Force a real format change while preserving the npm manifest's values.
        manifest = json.loads((REPO / "packaging/npm/package.json").read_bytes())
        (root / "app.json").write_text(json.dumps(manifest, separators=(",", ":")), encoding="utf-8")
        (root / "ignore").touch()
        return Workload([node, str(package("prettier") / "bin/prettier.cjs"),
                         "--no-config", "--no-editorconfig", "--ignore-path", "ignore",
                         "--log-level", "silent", "--write", "app.json"],
                        ["--fault", "missing,denied,disk-full,partial-write,interrupt-write",
                         "--check-json", "app.json"], "app.json")
    if name == "tsc":
        shutil.copyfile(HERE / "fixtures/pricing.ts", root / "pricing.ts")
        return Workload([node, str(package("typescript") / "bin/tsc"), "--lib", "es5",
                         "--strict", "--skipLibCheck", "--noEmitOnError", "--pretty", "false",
                         "--target", "ES2022", "--module", "ES2022", "--outDir", "build", "pricing.ts"],
                        ["--fault", "missing,denied", "--accept-exit", "1",
                         "--check-file", "build/pricing.js"], "build/pricing.js")
    if name == "checkout":
        for path in ("checkout.py", "fail-anything.toml", "product.json", "cache/product.json"):
            (root / path).parent.mkdir(exist_ok=True)
            shutil.copyfile(examples / "checkout" / path, root / path)
        return Workload([python, "checkout.py"], ["--repeat", "1", "--check-json", "summary.json"],
                        "summary.json", ("checkout.py", "product = None",
                                         'product = json.loads(Path("cache/product.json").read_text())'))
    if name == "ledger":
        for path in ("ledger.js", "orders.json"):
            shutil.copyfile(examples / "node" / path, root / path)
        return Workload([node, "ledger.js"], ["--fault", "partial-write", "--check-json", "total.json"],
                        "total.json", ("ledger.js", "console.error(error.code);",
                                       "if (error.code !== 'EIO') throw error;\n  writeFileSync('total.json', JSON.stringify(total));"))
    if name == "jobs":
        shutil.copytree(package("yaml"), root / "node_modules/yaml")
        shutil.copyfile(REPO / ".github/workflows/ci.yml", root / "ci.yml")
        shutil.copyfile(HERE / "fixtures/jobs.mts", root / "jobs.mts")
        return Workload([node, "jobs.mts"], ["--fault", "partial-write", "--check-json", "jobs.json"],
                        "jobs.json", ("jobs.mts", "console.error((error as NodeJS.ErrnoException).code);",
                                      "if ((error as NodeJS.ErrnoException).code !== 'EIO') throw error;\n  await save();"))
    raise ValueError(name)
