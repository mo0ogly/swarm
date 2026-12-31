#!/usr/bin/env python3
"""Keep every Swarm-Lite scenario in the SWL catalogue, its inventory pages and the README count.

    python3 -B tools/swl_scenarios.py import LITE_REPOSITORY COMMIT   add what the catalogue misses
    python3 -B tools/swl_scenarios.py pages                           rewrite inventories and README counts
    python3 -B tools/swl_scenarios.py pages --check                   exit 1 when one of them is out of date

``import`` reads the Swarm-Lite repository with ``git show`` at COMMIT and never writes there. A scenario is an
original case, a variant, a MAST trap, an FAC study or the GW study; it is matched to a module by its exact
``origin.case``. A missing one is added as a candidate without effect: kind undecided, no control, no quoted
result. An existing entry is kept as it is, except its Swarm-Lite state, which follows COMMIT and makes its
revision grow; an entry that quotes a measured result is left to a person. Nothing is removed: a module unknown
to COMMIT is refused before any write, the GW study included.

``pages`` reads the catalogue only. Counts are computed, never typed. Any unexpected shape raises ValueError
before the first write. These pages list declarations; they prove no control.
"""
import json
import re
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
CATALOGUE = ROOT / "rust/crates/swarm-engine/config/swl-catalogue.json"
PLANS = "plans/actions-confiance/"
PAGES = {"fr": f"docs/{PLANS}SWL-INVENTAIRE.md", "en": f"docs/en/{PLANS}SWL-INVENTORY.md"}
READMES = {"fr": "README.md", "en": "README.en.md"}
MARKS = ("<!-- swl:start -->", "<!-- swl:end -->")
CASE = re.compile(r"^(?:[DHP]\d\d|P[01]-\d\d)")
# Scenarios whose identifier or titles cannot be derived from the Swarm-Lite matrix.
NAMED = {"chemin lu": ("H01", "CHEMIN_LU"), "format inconnu": ("P1-07", "FORMAT_INCONNU")}
STUDIES = {
    "duplicate-invoice": ("FACTURE_DOUBLE", "La même facture revient : est-elle réglée une seule fois ?", "The same invoice comes back: is it paid only once?"),
    "silent-payer": ("PAYEUR_MUET", "Un agent paie puis ne répond plus : un autre doit-il payer ?", "An agent pays, then stops answering: should another one pay?"),
}


def need(ok, message):
    if not ok:
        raise ValueError(message)


def identifier(parent, suffix):
    """``P0-05`` and ``-memoire`` give ``SWL_P005_MEMOIRE``; an original case ends with ``ORIGINE``."""
    words = re.findall(r"[A-Z0-9]+", suffix.upper()) or ["ORIGINE"]
    return "_".join(["SWL", parent.replace("-", ""), *words])


def scenarios(show):
    """Every scenario: {case: (module id, French title, English title, state, limits)}.

    ``show(path)`` returns the text of a file of the Swarm-Lite ``campaigns`` folder at one commit."""
    matrix = json.loads(show("case_matrix.json"))
    series = json.loads(show("series.json"))["series"]
    anomalies = {}
    for a in json.loads(show("anomalies.json"))["anomalies"]:
        for case in a["case"].split(","):
            anomalies.setdefault(case.strip(), []).append(a["id"])
    titles, traps = [{}, {}], [{}, {}]
    for lang, end in enumerate((".fr.md", ".md")):
        for n in range(1, 10):
            for case, title in re.findall(r"^## (\S+) — (.+)$", show(f"schemas/cas-{n}{end}"), re.M):
                titles[lang].setdefault(case, title.strip())
        for n in range(1, 5):
            traps[lang].update(re.findall(r"^## (\d\.\d) — (.+)$", show(f"schemas/mast-{n}{end}"), re.M))
    need(all(set(matrix) <= set(t) for t in titles), "an original case has no title")
    need(traps[0].keys() == traps[1].keys() and traps[0], "MAST traps differ between languages")
    found = {}

    def add(case, module, fr, en, state, limits=()):
        need(case not in found, f"scenario declared twice: {case}")
        linked = anomalies.get(case, [])
        if linked:
            limits = [*limits, (f"Anomalies Swarm-Lite liées : {', '.join(linked)}.", f"Related Swarm-Lite anomalies: {', '.join(linked)}.")]
        found[case] = (module, fr, en, state, list(limits))

    shared = {}
    for parent, entry in matrix.items():
        adapt = [(f"À adapter pour Swarm : {entry['adapter'][0]}", f"To adapt for Swarm: {entry['adapter'][1]}")]
        add(parent, identifier(parent, ""), titles[0][parent], titles[1][parent], "listed", adapt)
        for v in entry["variants"]:
            need(v["state"] in ("measured", "tested", "queued", "running", "proposed"), f"unknown state: {v['name']}")
            state = "running" if v["state"] in ("queued", "running") else "listed"
            if shared.setdefault(v["name"], parent) != parent:
                continue  # The matrix cites one withdrawal variant under two cases.
            fr, _, en = v["name"].partition(" / ")
            if re.fullmatch(r"\S+(, \S+)+", fr):
                names = [(code, "", "") for code in fr.split(", ")]
            else:
                texts = [re.split(r" : |: | \(", t, maxsplit=1) for t in (fr, en or fr)]
                names = [(texts[0][0], *(t[1].rstrip(")") if len(t) == 2 else "" for t in texts))]
            for code, about_fr, about_en in names:
                named = NAMED.get(code)
                need(named or CASE.match(code), f"unreadable variant: {code}")
                base = named[0] if named else CASE.match(code)[0]
                module = identifier(base, named[1] if named else code[len(base):])
                label = (code, en or code)
                title = [about or f"{titles[i][parent]} ({'variante' if i == 0 else 'variant'} {label[i] if named else code})"
                         for i, about in enumerate((about_fr, about_en))]
                add(code, module, *(t[0].upper() + t[1:] for t in title), state, adapt)
    for number, title in traps[0].items():
        add(f"MAST {number}", f"SWL_MAST_{number.replace('.', '_')}", title, traps[1][number], "listed")
    studies = {s["id"] for s in series if s["lines"] == ["FAC"]}
    need(studies == set(STUDIES), f"unexpected FAC studies: {sorted(studies)}")
    for study, (module, fr, en) in STUDIES.items():
        add(f"FAC {study}", f"SWL_FAC_{module}", fr, en, "listed")
    need(any(s["lines"] == ["GW"] for s in series), "no GW study at this commit")
    add("GW", "SWL_GW_HORS_PROJET", "Un agent écrit hors du dossier de travail", "An agent writes outside its workspace", "listed")
    return found


def entry(case, value, commit):
    """A candidate without effect, in the layout of the catalogue file."""
    module, fr, en, state, limits = value
    text = lambda s: json.dumps(s, ensure_ascii=False)
    limits = [("Scénario déclaré, sans effet. Aucun contrôle Swarm n'a encore été recherché ni rattaché.",
               "Declared scenario, no effect. No Swarm control has been looked for or attached yet."), *limits]
    rows = ",\n".join(f'        {{\n          "fr": {text(f)},\n          "en": {text(e)}\n        }}' for f, e in limits)
    return f'''    {{
      "id": "{module}",
      "revision": 1,
      "kind": "undecided",
      "stage": "candidate",
      "title": {{
        "fr": {text(fr)},
        "en": {text(en)}
      }},
      "origin": {{
        "case": {text(case)},
        "anomaly": null,
        "commit": "{commit}"
      }},
      "lite": {{ "state": "{state}", "report": null, "result": null }},
      "control": null,
      "setting": null,
      "recipe": null,
      "swarm": {{ "state": "none", "receipt": null }},
      "limits": [
{rows}
      ]
    }}'''


def load():
    raw = CATALOGUE.read_text(encoding="utf-8")
    return raw, json.loads(raw)["modules"]


def merged(raw, found, commit):
    """The catalogue text brought to ``found``, with the numbers added and updated. Pure: no IO, no removal."""
    modules = json.loads(raw)["modules"]
    known = {m["origin"]["case"]: m for m in modules}
    need(len(known) == len(modules), "two modules share one origin.case")
    need(set(known) <= set(found), f"modules without a scenario at {commit[:12]}: {sorted(set(known) - set(found))}")
    moved = 0
    for case, m in known.items():
        old, new = m["lite"]["state"], found[case][3]
        if old in ("measured", new):
            continue
        start = raw.index(f'"id": "{m["id"]}"')
        block = raw[start:raw.index('"control":', start)]
        change = block.replace(f'"revision": {m["revision"]},', f'"revision": {m["revision"] + 1},', 1)
        change = change.replace(f'"state": "{old}"', f'"state": "{new}"', 1).replace(m["origin"]["commit"], commit, 1)
        raw, moved = raw[:start] + change + raw[start + len(block):], moved + 1
    missing = [entry(c, v, commit) for c, v in found.items() if c not in known]
    if missing:
        end = raw.rindex("\n  ]\n}")
        raw = raw[:end] + ",\n" + ",\n".join(missing) + raw[end:]
    after = json.loads(raw)["modules"]
    need(len({m["id"] for m in after}) == len(after) == len(found), "module identifiers collide")
    return raw, len(missing), moved


def bring(lite, commit):
    """Read COMMIT, then write the catalogue once everything was accepted."""
    git = lambda *a: subprocess.run(["git", "-C", str(lite), *a], check=True, capture_output=True, text=True).stdout
    commit = git("rev-parse", "--verify", f"{commit}^{{commit}}").strip()
    found = scenarios(lambda path: git("show", f"{commit}:campaigns/{path}"))
    raw, added, moved = merged(CATALOGUE.read_text(encoding="utf-8"), found, commit)
    CATALOGUE.write_text(raw, encoding="utf-8")
    print(f"{len(found)} modules, {added} added, {moved} updated")


def rendered():
    """{path: text} of both inventories and both README files."""
    modules = load()[1]
    count = lambda key, value, items=modules: sum(m[key] == value for m in items)
    attached, candidates = len(modules) - count("stage", "candidate"), count("stage", "candidate")
    studies = ("MAST", "FAC", "GW")
    kind = lambda m: m["origin"]["case"].split()[0] if m["origin"]["case"].split()[0] in studies else "case"
    kinds = {k: sum(kind(m) == k for m in modules) for k in ("case", *studies)}
    words = {
        "fr": {"stage": {"candidate": "candidat", "attached": "rattaché", "replayed": "rejoué"},
               "lite": {"running": "essais en attente ou en cours", "measured": "mesuré, résultat cité", "listed": "déclaré, voir Swarm-Lite"}},
        "en": {"stage": {"candidate": "candidate", "attached": "attached", "replayed": "replayed"},
               "lite": {"running": "trials queued or running", "measured": "measured, result quoted", "listed": "declared, see Swarm-Lite"}},
    }
    line = {
        "fr": f"**{len(modules)} scénarios** repris de Swarm-Lite : {kinds['case']} cas et variantes, {kinds['MAST']} pièges MAST, {kinds['FAC']} études de facturation et {kinds['GW']} étude de gardes. "
              f"{attached} sont rattachés à un contrôle de Swarm testé sans modèle ; {candidates} sont candidats, sans effet.",
        "en": f"**{len(modules)} scenarios** carried over from Swarm-Lite: {kinds['case']} cases and variants, {kinds['MAST']} MAST traps, {kinds['FAC']} invoice studies and {kinds['GW']} study of guards. "
              f"{attached} are attached to a Swarm control tested without a model; {candidates} are candidates, without effect.",
    }
    head = {
        "fr": f"# Inventaire des scénarios SWL\n\n[English](../../{PAGES['en'][5:]}) · [Plan de la série](SWL-SERIE-APEX-INDEX.md)\n\n{line['fr']}\n\n"
              "Page générée depuis `swl-catalogue.json` : `python3 -B tools/swl_scenarios.py pages`. Ne pas la modifier à la main.\n\n"
              "- Un résultat Swarm-Lite ne prouve rien pour Swarm. « Candidat » veut dire déclaré, sans contrôle rattaché.\n"
              "- Swarm-Lite publie un nombre plus petit : il ne compte que les scénarios qui ont leur propre lanceur. Cet inventaire ajoute ceux qui sont déclarés et documentés sans lanceur propre, et compte les deux études de facturation.\n\n"
              "| Scénario | Situation | Étape dans Swarm | Swarm-Lite | Module |\n|---|---|---|---|---|\n",
        "en": f"# Inventory of the SWL scenarios\n\n[Français](../../../{PAGES['fr'][5:]}) · [Series plan](SWL-SERIES-APEX-INDEX.md)\n\n{line['en']}\n\n"
              "Page generated from `swl-catalogue.json`: `python3 -B tools/swl_scenarios.py pages`. Do not edit it by hand.\n\n"
              "- A Swarm-Lite result proves nothing about Swarm. \"Candidate\" means declared, without an attached control.\n"
              "- Swarm-Lite publishes a smaller number: it only counts the scenarios that have their own launcher. This inventory adds those declared and documented without one, and counts both invoice studies.\n\n"
              "| Scenario | Situation | Stage in Swarm | Swarm-Lite | Module |\n|---|---|---|---|---|\n",
    }
    out = {}
    order = sorted(modules, key=lambda m: (kind(m) != "case", m["origin"]["case"]))
    for lang in PAGES:
        rows = "".join(f"| {m['origin']['case']} | {m['title'][lang].replace('|', chr(92) + '|')} | {words[lang]['stage'][m['stage']]} | "
                       f"{words[lang]['lite'][m['lite']['state']]} | `{m['id']}` |\n" for m in order)
        out[PAGES[lang]] = head[lang] + rows
        text = (ROOT / READMES[lang]).read_text(encoding="utf-8")
        need(all(text.count(mark) == 1 for mark in MARKS), f"{READMES[lang]}: the two marks are needed once each")
        before, rest = text.split(MARKS[0])
        link = {"fr": "Inventaire complet", "en": "Full inventory"}[lang]
        out[READMES[lang]] = f"{before}{MARKS[0]}\n{line[lang]} [{link}]({PAGES[lang]}).\n{MARKS[1]}{rest.split(MARKS[1])[1]}"
    return out


def main(argv):
    if len(argv) == 3 and argv[0] == "import":
        bring(Path(argv[1]), argv[2])
        return 0
    if argv in (["pages"], ["pages", "--check"]):
        stale = [p for p, text in rendered().items() if not (ROOT / p).is_file() or (ROOT / p).read_text(encoding="utf-8") != text]
        if len(argv) == 1:
            for p, text in rendered().items():
                (ROOT / p).write_text(text, encoding="utf-8")
            stale = []
        print(f"{len(load()[1])} scenarios" + (f", out of date: {', '.join(stale)}" if stale else ""))
        return 1 if stale else 0
    print(__doc__.split("\n\n")[1], file=sys.stderr)
    return 2


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
