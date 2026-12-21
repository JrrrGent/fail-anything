"""Run from a checkout. Requires CPython 3.11+ and Markdown 3.10."""
import argparse
import importlib.metadata
import json
from pathlib import Path
import platform
import shutil
import subprocess
import sys
import tempfile
import time
from measurement import extra_ms

parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("binary", type=Path)
args = parser.parse_args()
binary = args.binary.resolve(strict=True)
python = sys.executable
md = importlib.metadata.distribution("Markdown")
if md.version != "3.10":
    raise SystemExit("Install Markdown==3.10 first")
faults = ["--fault", "missing,denied,disk-full,partial-write"]
workloads = [
    ("Markdown", ["-m", "markdown", "-f", "out.html", "sample.md"], faults),
    ("zipfile", ["-m", "zipfile", "-c", "out.zip", "orders.json"], faults),
    ("json.tool", ["-m", "json.tool", "orders.json", "out.json"], faults + ["--check-json", "out.json"]),
    ("recovery fixture", ["app.py"], ["--fault", "partial-write", "--check-json", "out.json"]),
]
before = """try:
    open("out.json", "w").write("1234")
except OSError:
    pass
"""
after = before.replace("pass", 'open("out.json", "w").write("1234")')


def run(directory, *cmd):
    started = time.perf_counter()
    p = subprocess.run(cmd, cwd=directory, capture_output=True, timeout=120)
    elapsed = round(1000 * (time.perf_counter() - started), 1)
    if cmd[0] != binary:
        p.check_returncode()
        return elapsed
    if p.returncode not in (0, 1, 3):
        raise RuntimeError(p.stderr, p.stdout[:500])
    data = json.loads(p.stdout)
    if not data["stable"] or data["baseline_matches"] is False or not data["cases"]:
        raise RuntimeError("Unstable, changed or empty experiment")
    return elapsed, data


def evidence(case):
    r = case["run"]
    return dict(id=case["id"], target=case["fault"]["site"]["target"], kind=case["fault"]["kind"],
                delivery=r["delivery"], verdict=case["verdict"], reason=case["reason"],
                code=r["exit_code"], exceptions=r["exceptions"], errors=r["json_errors"],
                values=r["json_value_sha256"], stdout=r["stdout"], changed=case["state_changed"])


def measure(name, cmd, flags, root):
    fixture = root / "fixture"
    fixture.mkdir()
    (fixture / "orders.json").write_text("1234", encoding="utf-8")
    (fixture / "sample.md").write_text("# Import results\n", encoding="utf-8")
    if name == "Markdown":
        shutil.copytree(md.locate_file("markdown"), fixture / "markdown", ignore=shutil.ignore_patterns("__pycache__"))
    if name == "recovery fixture":
        (fixture / "app.py").write_text(before, encoding="utf-8")
    direct = [run(shutil.copytree(fixture, root / str(i)), python, *cmd) for i in range(3)]
    elapsed, suite = run(fixture, binary, "test", "--json", *flags, "--", python, *cmd)
    repeats = [run(fixture, binary, "verify", "--json")[1] for _ in range(2)]
    cases = list(map(evidence, suite["cases"]))
    trials = [list(map(evidence, replay["cases"])) for replay in repeats]
    hits = [c for c in cases if c["delivery"] == "injected"]
    matched = [sum(case in trial for case in hits) for trial in trials]
    result = dict(name=name, direct_ms=direct, suite_ms=elapsed,
                  extra_ms_per_execution=extra_ms(suite, elapsed, direct),
                  control_ms=[s["control"]["duration_ms"] for s in [suite, *repeats]],
                  trace_ms=[s["baseline"]["duration_ms"] for s in [suite, *repeats]],
                  summary=suite["summary"], injected=len(hits), reproduced=matched,
                  valid_json_changes=sum(any(value != suite["baseline"]["json_value_sha256"].get(path)
                                             for path, value in c["values"].items()) for c in hits),
                  cases=cases, reruns=trials)
    if name == "recovery fixture":
        (fixture / "app.py").write_text(after, encoding="utf-8")
        _, fixed = run(fixture, binary, "verify", "--json")
        result["repair"] = list(map(evidence, fixed["cases"]))
        if fixed["summary"]["exit_code"] or not fixed["baseline_matches"] or not all(
                c["delivery"] == "injected" for c in result["repair"]):
            raise RuntimeError("Unverified repair")
    return result


results = []
for workload in workloads:
    with tempfile.TemporaryDirectory() as tmp:
        results.append(measure(*workload, Path(tmp)))
print(json.dumps(dict(tool=subprocess.check_output([binary, "--version"], text=True).strip(),
                      os=platform.system(), machine=platform.machine(), python=platform.python_version(),
                      markdown=md.version, workloads=results), indent=2))
