"""Offline tests for the benchmark accounting and recorded evidence."""
import json
from pathlib import Path
import unittest

from measurement import execution_count, extra_ms
from scenarios import NAMES
from workloads import compare, digest, evidence, repaired


class Accounting(unittest.TestCase):
    def test_denominator_counts_additional_clean_runs_and_trials(self):
        old = {"control": {}, "baseline": {}, "cases": [{}]}
        self.assertEqual(execution_count(old), 3)
        new = dict(old, additional_baselines=[{}], cases=[{"other_trials": [{}, {}]}])
        self.assertEqual(execution_count(new), 6)
        self.assertEqual(extra_ms(new, 120, [10, 4, 9]), 11)
        self.assertEqual(execution_count(dict(old, control=None, cases=[])), 1)

    def test_matching_requires_actual_delivery_and_full_evidence(self):
        hit = dict(id="001", fault={"kind": "partial-write"}, delivery="injected", exit=0)
        miss = dict(hit, id="002", delivery="missed")
        self.assertEqual(compare([hit, miss], [hit, miss]), ["001"])
        self.assertEqual(compare([hit], [dict(hit, exit=1)]), [])
        with self.assertRaises(ValueError):
            compare([hit], [dict(hit, fault={"kind": "missing"})])

    def test_repair_needs_a_restored_output_and_the_same_fault(self):
        failed = dict(id="001", fault="partial-write", delivery="injected",
                      verdict="failed", exit=0, output_state="half-prefix")
        fixed = dict(failed, verdict="handled", output_state="intact")
        repaired([failed], [fixed])
        for bad in ({"delivery": "missed"}, {"verdict": "inconclusive"}, {"exit": 1},
                    {"output_state": "changed"}, {"fault": "missing"}):
            with self.subTest(bad=bad), self.assertRaises(ValueError):
                repaired([failed], [dict(fixed, **bad)])

    def test_valid_json_changes_exclude_formatting_and_missing_data(self):
        baseline = {"json_value_sha256": {"total": digest(b"1234")}}
        run = dict(state={"files_incomplete": False}, truncated=False, non_utf8=False,
                   trace_overflow=False, delivery="injected", exit_code=0, signal=None,
                   timed_out=False, exceptions=[], stdout="", json_errors={})
        for raw, value, status, changed in (
            (b"1234", b"1234", "intact", False), (b"1234\n", b"1234", "equivalent-json", False),
            (b"12", b"12", "half-prefix", True), (b"", None, "empty", False),
            (None, None, "absent-or-unreadable", False),
        ):
            run["json_sha256"] = {"total": digest(raw)} if raw is not None else {}
            run["json_value_sha256"] = {"total": digest(value)} if value is not None else {}
            case = dict(id="001", run=run, fault={}, verdict="failed", reason="test")
            observed = evidence(case, baseline, "total", b"1234")
            self.assertEqual((observed["output_state"], observed["valid_json_changed"]), (status, changed))


class RecordedEvidence(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        report = json.loads(Path(__file__).with_name("windows-phase6.json").read_bytes())
        cls.rows = {w["name"]: w for w in report["workloads"]}

    def test_totals_match_individual_cases(self):
        self.assertEqual(set(self.rows), set(NAMES))
        for row in self.rows.values():
            hits = [c for c in row["cases"] if c["delivery"] == "injected"]
            self.assertEqual(row["scheduled"], len(row["cases"]))
            self.assertEqual(row["confirmed"], len(hits))
            self.assertEqual(sum(row["outcomes"].values()), len(hits))
            for verdict, count in row["outcomes"].items():
                self.assertEqual(count, sum(c["verdict"] == verdict for c in hits))
            self.assertEqual(row["executions"], len(row["clean_ms"]) + row["scheduled"])
            self.assertEqual(row["comparisons"], len(hits) * len(row["reruns"]))
            self.assertEqual(row["reproduced"], sum(len(r["matched"]) for r in row["reruns"]))
            for rerun in row["reruns"]:
                self.assertCountEqual(rerun["matched"] + [c["id"] for c in rerun["differences"]],
                                      [c["id"] for c in row["cases"]])
            for c in hits:
                value = c["values"].get(row["output"])
                self.assertEqual(c["valid_json_changed"],
                                 value is not None and value != row["clean_values"][row["output"]])

    def test_repair_pairs(self):
        for name in ("checkout", "ledger", "jobs"):
            row = self.rows[name]
            repair = row["repair"]
            self.assertTrue(repair["baseline_matches"])
            self.assertNotEqual(row["source_sha256"], repair["source_sha256"])
            repaired(row["cases"], repair["cases"])
            for c in repair["cases"]:
                self.assertEqual(c["output_sha256"], row["clean_sha256"])
        ledger = self.rows["ledger"]
        self.assertEqual(ledger["clean_sha256"], digest(b"1234"))
        self.assertEqual(ledger["cases"][0]["output_sha256"], digest(b"12"))

    def test_upstream_outputs(self):
        config = self.rows["prettier"]
        for c in config["cases"]:
            if c["fault"]["kind"] in ("partial-write", "interrupt-write"):
                self.assertTrue(c["json_errors"])
                self.assertEqual(c["output_state"], "half-prefix")
            elif c["exit"] == 2:
                self.assertEqual(c["output_sha256"], config["initial_sha256"])
                self.assertEqual(c["verdict"], "inconclusive")
        build = self.rows["tsc"]
        for c in build["cases"]:
            self.assertEqual(c["exit"], 1)
            self.assertEqual(c["output_sha256"], build["initial_sha256"])
            self.assertEqual(c["verdict"], "handled")

    def test_node_versions_agree(self):
        alt = json.loads(Path(__file__).with_name("windows-phase6-node22.json").read_bytes())
        self.assertCountEqual([w["name"] for w in alt["workloads"]], ["prettier", "tsc", "ledger", "jobs"])
        for row in alt["workloads"]:
            original = self.rows[row["name"]]
            self.assertTrue(row["runtime"].startswith("node v22."))
            self.assertTrue(original["runtime"].startswith("node v24."))
            self.assertEqual(row["cases"], original["cases"])
            self.assertEqual(row["reproduced"], row["comparisons"])
            self.assertEqual(row.get("repair", {}).get("cases"), original.get("repair", {}).get("cases"))
