"""Benchmark a source build against pinned CLIs and three application repairs."""
import argparse
from hashlib import sha256
import json
from pathlib import Path
import platform
import shutil
import subprocess
import sys
import tempfile
import time

from measurement import execution_count, extra_ms
from scenarios import NAMES, PACKAGES, stage


def digest(data):
    return sha256(data).hexdigest()


def command(root, args, expected=(0,)):
    start = time.perf_counter()
    p = subprocess.run(args, cwd=root, capture_output=True, timeout=180)
    ms = round(1000 * (time.perf_counter() - start), 1)
    if p.returncode not in expected:
        raise RuntimeError(f"{args[0]} exited {p.returncode}: {p.stderr[:500]!r} {p.stdout[:500]!r}")
    return ms, p


def suite(root, binary, *args):
    ms, p = command(root, [binary, "--json", *args], (0, 1, 3))
    data = json.loads(p.stdout)
    if (not data["stable"] or not data["cases"] or data["baseline"]["trace_overflow"]
            or data["mode"] != args[0]
            or data["summary"]["exit_code"] != p.returncode
            or (args[0] == "verify" and data["baseline_matches"] is not True)):
        raise ValueError(f"{args[0]}: unstable, incomplete, empty or changed suite")
    # These workloads schedule one trial per case. Count and compare every trial.
    if any(c.get("other_trials") for c in data["cases"]):
        raise ValueError("Unexpected additional trials")
    return ms, data


def file_hash(run, output):
    return run["json_sha256"].get(output) or run["state"].get("files_sha256", {}).get(output)


def evidence(case, baseline, output, clean_bytes):
    r = case["run"]
    state = r["state"]
    if (state.get("errors") or state["files_incomplete"] or r["truncated"]
            or r["non_utf8"] or r["trace_overflow"]):
        raise ValueError(f"Incomplete evidence for {case['id']}")
    if output in baseline["json_value_sha256"]:
        after = r["json_sha256"].get(output)
    elif output in state.get("changes", {}):
        after = state.get("changed_sha256", {}).get(output)
    else:
        after = file_hash(baseline, output)
    status = "changed"
    if after is None:
        status = "absent-or-unreadable"
    elif after == digest(clean_bytes):
        status = "intact"
    elif after == digest(b""):
        status = "empty"
    elif after == digest(clean_bytes[:len(clean_bytes) // 2]):
        status = "half-prefix"
    elif (output in r["json_value_sha256"]
          and r["json_value_sha256"][output] == baseline["json_value_sha256"].get(output)):
        status = "equivalent-json"
    valid_changed = (output in r["json_value_sha256"] and
                     r["json_value_sha256"][output] != baseline["json_value_sha256"].get(output))
    return dict(id=case["id"], fault=case["fault"], delivery=r["delivery"],
                verdict=case["verdict"], reason=case["reason"], exit=r["exit_code"],
                signal=r["signal"], timeout=r["timed_out"], exceptions=r["exceptions"],
                stdout_sha256=digest(r["stdout"].encode()), state=state,
                json_errors=r["json_errors"], values=r["json_value_sha256"],
                output_sha256=after, output_state=status, valid_json_changed=valid_changed)


def compare(original, repeat):
    if [(c["id"], c["fault"]) for c in original] != [(c["id"], c["fault"]) for c in repeat]:
        raise ValueError("Replay selector changed")
    return [a["id"] for a, b in zip(original, repeat) if a["delivery"] == "injected" and a == b]


def repaired(original, fixed):
    compare(original, fixed)  # Reject a changed selector before comparing outcomes.
    for a, b in zip(original, fixed):
        if (a["delivery"] != "injected" or b["delivery"] != "injected"
                or a["verdict"] != "failed" or a["exit"] != 0 or b["verdict"] != "handled"
                or a["output_state"] in ("intact", "equivalent-json")
                or b["exit"] != 0 or b["output_state"] != "intact"):
            raise ValueError("Repair did not restore the clean output under the same fault")


def measure(name, binary, tools, root):
    fixture = root / "fixture"
    fixture.mkdir()
    spec = stage(name, fixture, tools)
    if name == "tsc":
        # Seed the last good build. An input error must preserve these bytes.
        command(fixture, spec.command)
    initial = fixture / spec.output
    before = digest(initial.read_bytes()) if initial.exists() else None
    direct, outputs = [], []
    for i in range(3):
        work = shutil.copytree(fixture, root / str(i))
        direct.append(command(work, spec.command)[0])
        outputs.append((work / spec.output).read_bytes())
    clean = outputs[0]
    if not clean or any(b != clean for b in outputs):
        raise ValueError(f"{name}: inconsistent direct executions")

    elapsed, original = suite(fixture, binary, "test", *spec.flags, "--", *spec.command)

    def cases(report):
        if (report["suite_id"] != original["suite_id"]
                or file_hash(report["baseline"], spec.output) != digest(clean)
                or file_hash(report["control"], spec.output) != digest(clean)
                or any(file_hash(r, spec.output) != digest(clean) for r in report["additional_baselines"])):
            raise ValueError(f"{name}: clean output differs from direct execution or suite changed")
        return [evidence(c, report["baseline"], spec.output, clean) for c in report["cases"]]

    first = cases(original)
    hits = [c for c in first if c["delivery"] == "injected"]
    if not hits:
        raise ValueError(f"{name}: no confirmed injections")
    reruns = []
    for _ in range(2):
        duration, repeat = suite(fixture, binary, "verify")
        second = cases(repeat)
        matched = compare(first, second)
        reruns.append(dict(ms=duration, matched=matched,
                           differences=[c for c in second if c["id"] not in matched]))

    clean_runs = [original["control"], original["baseline"], *original["additional_baselines"]]
    result = dict(name=name, runtime=original["baseline"]["runtime"],
                  source_sha256=original["source_sha256"], output=spec.output,
                  initial_sha256=before, clean_sha256=digest(clean), clean_bytes=len(clean),
                  clean_values=original["baseline"]["json_value_sha256"], direct_ms=direct,
                  suite_ms=elapsed, executions=execution_count(original),
                  clean_ms=[r["duration_ms"] for r in clean_runs],
                  extra_ms_per_execution=extra_ms(original, elapsed, direct),
                  scheduled=len(first), confirmed=len(hits),
                  outcomes={v: sum(c["verdict"] == v for c in hits)
                            for v in ("handled", "failed", "inconclusive")},
                  reproduced=sum(len(r["matched"]) for r in reruns), comparisons=len(hits) * len(reruns),
                  cases=first, reruns=reruns)
    if spec.repair:
        if result["reproduced"] != result["comparisons"] or len(hits) != len(first):
            raise ValueError(f"{name}: unstable failure before repair")
        spec.apply_repair(fixture)
        duration, fixed = suite(fixture, binary, "verify")
        changed = cases(fixed)
        repaired(first, changed)
        if fixed["summary"]["exit_code"] != 0 or fixed["source_sha256"] == original["source_sha256"]:
            raise ValueError("Unexpected verify status")
        result["repair"] = dict(ms=duration, baseline_matches=fixed["baseline_matches"],
                                source_sha256=fixed["source_sha256"], cases=changed)
    return result


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("binary", type=Path)
    parser.add_argument("--tools", type=Path, default=Path("target/phase6-tools"))
    parser.add_argument("--only", choices=NAMES, action="append", help="Repeat to select workloads")
    parser.add_argument("--output", type=Path, help="Write UTF-8 evidence after the last workload")
    args = parser.parse_args()
    binary = args.binary.resolve(strict=True)
    results = []
    for name in dict.fromkeys(args.only or NAMES):
        print(f"Measuring {name}...", file=sys.stderr, flush=True)
        with tempfile.TemporaryDirectory() as tmp:
            results.append(measure(name, binary, args.tools.resolve(), Path(tmp)))
    packages = {"markdown": ("Markdown", "3.10"), "prettier": ("prettier", PACKAGES["prettier"]),
                "tsc": ("typescript", PACKAGES["typescript"]), "jobs": ("yaml", PACKAGES["yaml"])}
    report = dict(tool=subprocess.check_output([binary, "--version"], text=True).strip(),
                  binary_sha256=digest(binary.read_bytes()), os=platform.system(), machine=platform.machine(),
                  python=platform.python_version(), dependencies=dict(packages[r["name"]] for r in results
                                                                    if r["name"] in packages),
                  workloads=results)
    text = json.dumps(report, indent=2)
    if args.output:
        args.output.write_text(text + "\n", encoding="utf-8")
        for r in results:
            print(r["name"], r["confirmed"], r["outcomes"],
                  f"{r['reproduced']}/{r['comparisons']}", r["suite_ms"], r["extra_ms_per_execution"],
                  "verified" if "repair" in r else "")
    else:
        print(text)


if __name__ == "__main__":
    main()
