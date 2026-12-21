"""Keep benchmark denominators tied to recorded child executions."""
import statistics


def execution_count(report):
    clean = 1 + int(report.get("control") is not None) + len(report.get("additional_baselines", []))
    trials = sum(1 + len(case.get("other_trials", [])) for case in report["cases"])
    return clean + trials


def extra_ms(report, wall_ms, direct_ms):
    return round(wall_ms / execution_count(report) - statistics.median(direct_ms), 1)
