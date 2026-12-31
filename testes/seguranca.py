#!/usr/bin/env python3
"""Testa só a interpretação das respostas e argumentos dos ajudantes, sem tocar no firewall ou discos."""
from pathlib import Path
import json
import runpy
import subprocess
import tempfile
from unittest import TestCase, main
from unittest.mock import patch

ROOT = Path(__file__).resolve().parents[1]
FIRE = runpy.run_path(ROOT / "data/atualizar/wind-firewall")
SMART = runpy.run_path(ROOT / "data/atualizar/wind-saude")
classify = FIRE["classify"]
parse = SMART["parse"]


def own():
    base = {"family": "inet"}
    details = base | {"table": FIRE["TABLE"]}
    return [{"table": base | {"name": FIRE["TABLE"], "handle": 12}},
            {"chain": details | {"name": "wind_input", "type": "filter", "hook": "input", "policy": "drop", "prio": 0}},
            *[{"rule": details | {"chain": "wind_input", "comment": c,
                                 "expr": [{"match": {"left": c, "op": "==", "right": 1}}, {v: None}]}}
              for c, v in zip(FIRE["COMMENTS"], FIRE["VERDICTS"])] ]


class Firewall(TestCase):
    def test_external_tables_and_modified_rules(self):
        ext = {"table": {"family": "ip", "name": "foreign", "handle": 2}}
        mark = FIRE["fingerprint"](own())
        self.assertEqual(classify({"nftables": []}, False, None), "off")
        self.assertEqual(classify({"nftables": []}, True, None), "external")
        self.assertEqual(classify({"nftables": [ext]}, False, mark), "external")
        self.assertEqual(classify({"nftables": own()}, False, None), "external")
        self.assertEqual(classify({"nftables": own()}, False, mark), "on")
        self.assertEqual(classify({"nftables": own() + [ext]}, False, mark), "on_external")
        modified = own()
        modified[1]["chain"]["policy"] = "accept"
        self.assertEqual(classify({"nftables": modified}, False, mark), "external")
        self.assertEqual(classify({"nftables": own() + own()[-1:]}, False, mark), "external")
        # Mesmo comentário e mesmo resultado, mas expressão alterada:
        modified = own()
        modified[2]["rule"]["expr"][0]["match"]["right"] = 2
        self.assertEqual(classify({"nftables": modified}, False, mark), "external")

    def test_delete_only_recognized_table_handle(self):
        calls = []
        ext = {"table": {"family": "ip", "name": "foreign", "handle": 2}}
        def cmd(*args):
            calls.append(args)
            return subprocess.CompletedProcess(args, 0, json.dumps({"nftables": own() + [ext]}), "")
        with tempfile.TemporaryDirectory() as t:
            marker = Path(t) / "fingerprint"
            with patch.dict(FIRE["remove_rules"].__globals__, {"cmd": cmd, "MARK": marker}):
                self.assertFalse(FIRE["remove_rules"]())  # sem marca, não apaga
                self.assertNotIn("delete", calls[-1])
                marker.write_text(FIRE["fingerprint"](own()))
                self.assertTrue(FIRE["remove_rules"]())
                self.assertFalse(marker.exists())
        self.assertEqual(calls[-1], (FIRE["NFT"], "delete", "table", "inet", "handle", "12"))

    def test_refuses_to_load_if_external_rules_exist(self):
        def fail(*args):
            self.fail(f"command not expected: {args}")
        with patch.dict(FIRE["load_rules"].__globals__, {"status": lambda: "external", "cmd": fail}):
            self.assertFalse(FIRE["load_rules"]())


class Health(TestCase):
    def test_reading_is_not_a_diagnosis_if_unavailable(self):
        self.assertEqual(parse({}, 2)["state"], "unavailable")
        self.assertEqual(parse({"smart_support": {"available": False}}, 2)["state"], "unsupported")
        self.assertEqual(parse({"power_mode": "STANDBY"}, 3)["state"], "sleeping")
        self.assertEqual(parse({}, 3)["state"], "unavailable")
        self.assertEqual(parse({"smart_status": {"passed": True}}, 0)["state"], "healthy")
        self.assertEqual(parse({"smart_status": {"passed": True}}, 4)["state"], "partial")
        self.assertEqual(parse({"smart_status": {"passed": False}}, 8)["state"], "warning")

    def test_nvme_critical_warning_and_wear(self):
        n = {"nvme_smart_health_information_log": {"critical_warning": 0, "temperature": 40, "percentage_used": 10}}
        self.assertEqual(parse(n, 0), {"state": "healthy", "temperature": 40, "wear": 10})
        n["nvme_smart_health_information_log"]["critical_warning"] = 1
        self.assertEqual(parse(n, 0)["state"], "warning")


if __name__ == "__main__":
    main()
