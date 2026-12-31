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


def reachable(text, selected):
    """Source of the ``selected`` functions of a formatted Rust file, with the helpers and constants they name.

    A test that is not selected is never followed. The link is lexical: it shows that the code belongs to what the
    recipe runs, not that an assertion compares it. The recipe result is the proof of execution.
    """
    items, tests = {}, set()
    lines = text.split("\n")
    for n, line in enumerate(lines):
        found = re.match(r"^( *)(?:pub(?:\([a-z]+\))? )?(?:async )?(?:unsafe )?(fn|const|static) (\w+)", line)
        if not found:
            continue
        indent, kind, name = found.groups()
        ends = (";",) if kind != "fn" else ("}",)
        last = next((k for k in range(n, len(lines)) if (lines[k] == indent + "}" if kind == "fn" else lines[k].endswith(ends))), n)
        if kind == "fn" and line.endswith("}"):
            last = n
        items[name] = items.get(name, "") + "\n".join(lines[n:last + 1]) + "\n"
        above = n - 1
        while above >= 0 and re.match(r"^ *(#\[|///)", lines[above]):
            if re.match(r"^ *#\[(tokio::)?test\b", lines[above]):
                tests.add(name)
            above -= 1
    missing = [name for name in selected if name not in tests]
    if missing:
        raise ValueError(f"not a test of this file: {missing}")
    todo, seen = list(selected), set()
    while todo:
        name = todo.pop()
        if name in seen:
            continue
        seen.add(name)
        words = set(re.findall(r"\w+", items[name]))
        todo += [w for w in words & items.keys() if w not in tests]
    return "".join(items[name] for name in seen)


def exercised(recipe):
    """What the tests named by ``recipe`` can reach, from its test targets and unit test modules."""
    out = ""
    for step in recipe["steps"]:
        command = step["command"]
        names = [m[1] for m in (re.match(r"^(?:test )?([\w:]+)(?: \.\.\. ok)?$", line) for line in step["required_stdout"]) if m]
        if "-p" not in command or not names:
            continue
        crate = swl.ROOT / "rust/crates" / command[command.index("-p") + 1]
        if "--test" in command:
            path = crate / "tests" / f"{command[command.index('--test') + 1]}.rs"
            text = path.read_text(encoding="utf-8")
            text += "".join("\n" + (path.parent / p).read_text(encoding="utf-8") for p in re.findall(r'#\[path = "([^"]+)"\]', text))
            out += reachable(text, [n.split("::")[-1] for n in names])
        elif "--lib" in command:
            for name in names:
                module, test = name.split("::tests::")
                out += reachable((crate / "src" / (module.replace("::", "/") + ".rs")).read_text(encoding="utf-8"), [test])
    return out


class Attachments(unittest.TestCase):
    def recipe(self, module):
        return json.loads((swl.ROOT / module["recipe"]).read_text(encoding="utf-8"))

    def test_each_quoted_code_belongs_to_a_test_the_recipe_selects(self):
        attached = [m for m in swl.load()[1] if m["stage"] != "candidate"]
        self.assertTrue(attached)
        for module in attached:
            text = exercised(self.recipe(module))
            for code in module["control"]["refusals"]:
                self.assertIn(f'"{code}"', text, f"{module['id']}: no selected test of {module['recipe']} names this code")

    def test_a_code_present_only_in_a_filtered_test_is_not_accepted(self):
        module = next(m for m in swl.load()[1] if m["id"] == "SWL_P01_ORIGINE")
        whole = (swl.ROOT / "rust/crates/swarm-engine/tests/agent_launch.rs").read_text(encoding="utf-8")
        text = exercised(self.recipe(module))
        self.assertIn('"agent-launch-task-already-running"', text)
        self.assertIn('"agent-launch-context-hash-changed"', whole)
        self.assertNotIn('"agent-launch-context-hash-changed"', text)

    def test_helpers_are_followed_and_other_tests_are_not(self):
        rust = """const CODE: &str = "by-constant";
fn helper() {
    check("by-helper", CODE);
}
/// Selected.
#[test]
fn chosen() {
    helper();
}
#[test]
fn filtered() {
    check("only-filtered");
}
"""
        text = reachable(rust, ["chosen"])
        self.assertTrue("by-helper" in text and "by-constant" in text and "only-filtered" not in text)
        with self.assertRaisesRegex(ValueError, "not a test"):
            reachable(rust, ["helper"])


if __name__ == "__main__":
    unittest.main()
