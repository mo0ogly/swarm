"""Refusals of tools/swl_scenarios.py on a small Swarm-Lite double. No repository, no write, no network.

Run: python3 -B tests/swl_scenarios_test.py. Every fault follows the same valid witness.
"""
import json
import re
import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1] / "tools"))
import swl_scenarios as swl

COMMIT = "a" * 64


def double(change=lambda matrix, series: None):
    """Reader of a Lite folder with one case, two variants, one trap, both invoice studies and the GW study."""
    matrix = {"H01": {"adapter": ["À adapter", "To adapt"], "variants": [
        {"name": "H01b", "state": "measured"},
        {"name": "H01-revue : seconde revue / H01-revue: second review", "state": "queued"}]}}
    series = [{"id": i, "lines": [line]} for i, line in (("duplicate-invoice", "FAC"), ("silent-payer", "FAC"), ("four-arm-gw", "GW"))]
    change(matrix, series)
    files = {"case_matrix.json": json.dumps(matrix), "series.json": json.dumps({"series": series}), "anomalies.json": '{"anomalies": []}',
             "schemas/cas-1.fr.md": "## H01 — Prêt ?\n", "schemas/cas-1.md": "## H01 — Ready?\n",
             "schemas/mast-1.fr.md": "## 1.1 — Consigne\n", "schemas/mast-1.md": "## 1.1 — Instructions\n"}
    return lambda path: files.get(path, "")


def catalogue(found):
    """A catalogue text holding every scenario of ``found``, in the layout the tool writes."""
    return '{\n  "modules": [\n' + ",\n".join(swl.entry(c, v, COMMIT) for c, v in found.items()) + "\n  ]\n}\n"


class Scenarios(unittest.TestCase):
    def setUp(self):
        self.found = swl.scenarios(double())
        self.raw = catalogue(self.found)

    def refused(self, change, reason):
        self.assertEqual(len(swl.scenarios(double())), 7)
        with self.assertRaisesRegex(ValueError, reason):
            swl.scenarios(double(change))

    def test_witness_counts_each_scenario_once(self):
        self.assertEqual(set(self.found), {"H01", "H01b", "H01-revue", "MAST 1.1", "FAC duplicate-invoice", "FAC silent-payer", "GW"})
        self.assertEqual(self.found["H01-revue"][:4], ("SWL_H01_REVUE", "Seconde revue", "Second review", "running"))
        self.assertEqual(swl.merged(self.raw, self.found, COMMIT), (self.raw, 0, 0))

    def test_a_missing_study_is_refused(self):
        self.refused(lambda m, s: s.pop(), "no GW study")
        self.refused(lambda m, s: s.pop(0), "unexpected FAC studies")

    def test_an_unreadable_or_unknown_variant_is_refused(self):
        self.refused(lambda m, s: m["H01"]["variants"].append({"name": "sans code", "state": "measured"}), "unreadable variant")
        self.refused(lambda m, s: m["H01"]["variants"][0].update(state="won"), "unknown state")
        self.refused(lambda m, s: m["H01"]["variants"].append({"name": "H01b : encore / H01b: again", "state": "measured"}), "declared twice")

    def test_a_scenario_never_disappears_in_silence(self):
        for case in self.found:
            rest = {c: v for c, v in self.found.items() if c != case}
            with self.assertRaisesRegex(ValueError, "modules without a scenario"):
                swl.merged(self.raw, rest, COMMIT)

    def test_a_new_scenario_is_added_and_a_state_follows(self):
        less = {c: v for c, v in self.found.items() if c != "GW"}
        raw, added, moved = swl.merged(catalogue(less), self.found, COMMIT)
        self.assertEqual((len(json.loads(raw)["modules"]), added, moved), (7, 1, 0))
        done = dict(self.found)
        done["H01-revue"] = (*done["H01-revue"][:3], "listed", done["H01-revue"][4])
        raw, added, moved = swl.merged(self.raw, done, "b" * 64)
        entry = next(m for m in json.loads(raw)["modules"] if m["id"] == "SWL_H01_REVUE")
        self.assertEqual((added, moved, entry["lite"]["state"], entry["revision"], entry["origin"]["commit"]), (0, 1, "listed", 2, "b" * 64))

    def test_a_quoted_result_is_left_to_a_person(self):
        raw = self.raw.replace('"state": "running"', '"state": "measured"')
        self.assertEqual(swl.merged(raw, self.found, COMMIT), (raw, 0, 0))


class Attachments(unittest.TestCase):
    def test_each_quoted_code_is_required_by_a_test_of_its_recipe(self):
        """The literal code, not only its typed variant, appears in the tests the recipe runs. It does not run them."""
        checked = 0
        for module in swl.load()[1]:
            if module["stage"] == "candidate":
                continue
            texts = []
            for step in json.loads((swl.ROOT / module["recipe"]).read_text(encoding="utf-8"))["steps"]:
                command = step["command"]
                if "--test" in command:
                    path = swl.ROOT / "rust/crates" / command[command.index("-p") + 1] / "tests" / f"{command[command.index('--test') + 1]}.rs"
                    texts.append(path.read_text(encoding="utf-8"))
                    texts += [(path.parent / p).read_text(encoding="utf-8") for p in re.findall(r'#\[path = "([^"]+)"\]', texts[-1])]
                elif "--lib" in command:
                    texts.append((swl.ROOT / module["control"]["source"]).read_text(encoding="utf-8").split("mod tests", 1)[1])
            for code in module["control"]["refusals"]:
                self.assertTrue(any(f'"{code}"' in t for t in texts), f"{module['id']}: {code} is not required by {module['recipe']}")
                checked += 1
        self.assertGreater(checked, 0)


if __name__ == "__main__":
    unittest.main()
