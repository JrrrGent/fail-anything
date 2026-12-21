"""Replay the released 0.1.2 false pass against a second Fail Anything binary."""
import hashlib
import json
from pathlib import Path
import platform
import subprocess
import sys
import tempfile


def compare(binary):
    exe = Path(binary).resolve(strict=True)
    version = subprocess.check_output([exe, "--version"], text=True).strip()
    with tempfile.TemporaryDirectory() as work:
        Path(work, "app.py").write_text(
            'with open("total.json", "w") as out:\n    out.write("1234")\n', encoding="utf-8"
        )
        results = []
        for args in (["test", "--fault", "interrupt-write", "--check-json", "total.json",
                      "--", sys.executable, "app.py"], ["verify"]):
            p = subprocess.run([exe, "--json", *args], cwd=work, capture_output=True, timeout=60)
            if p.returncode not in (0, 1):
                raise RuntimeError(f"{version} returned {p.returncode}: {p.stderr!r}")
            report = json.loads(p.stdout)
            case, = report["cases"]
            run = case["run"]
            if (not report["stable"] or report["baseline_matches"] is False
                    or run["delivery"] != "injected" or run["exit_code"] != 86
                    or report["baseline"]["json_sha256"]["total.json"] != hashlib.sha256(b"1234").hexdigest()
                    or run["json_sha256"]["total.json"] != hashlib.sha256(b"12").hexdigest()):
                raise RuntimeError(f"{version} did not reproduce the same interrupted write")
            results.append((args[0], case["verdict"], p.returncode))
        return {"version": version, "clean": 1234, "interrupted": 12, "results": results}


if __name__ == "__main__":
    if len(sys.argv) != 3:
        raise SystemExit("Pass paths to fail-anything 0.1.2 and a fixed executable")
    old, new = map(compare, sys.argv[1:])
    print(json.dumps({"os": platform.system(), "python": platform.python_version(),
                      "before": old, "after": new}, indent=2))
    if (old["version"] != "fail-anything 0.1.2"
            or old["results"] != [("test", "handled", 0), ("verify", "handled", 0)]
            or new["results"] != [("test", "failed", 1), ("verify", "failed", 1)]):
        raise SystemExit("Verdicts did not match the documented regression")
