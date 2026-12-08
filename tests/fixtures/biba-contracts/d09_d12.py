"""Fixture synthétique Biba D09/D10/D12 — stdlib pur, démo, aucune IO métier.
Jouet pédagogique : pas une preuve de sécurité de production, ni timing, ni rejeu réel."""

import hashlib
import itertools
import json
import unittest


def ch(obj):
    """Hash canonical fixture data with a stable JSON encoding."""
    return hashlib.sha256(
        json.dumps(obj, sort_keys=True, separators=(",", ":")).encode()
    ).hexdigest()


# ---- D09 : audit — entrée/décision/effet reliés par hash canonique ----
EV_D09 = (
    {"type": "entree", "req": "r1", "taille": 16},
    {"type": "decision", "req": "r1", "ok": True},
    {"type": "effet", "req": "r1", "action": "valide"},
)
ATTENDU_D09 = [
    "f6e9c713e34c604a4d2a137426553da8a7bc916353ae2508debffaa187336436",
    "2a1497f5dd3b20824e45689211f68ee261e4934ff3051fb9ca511350afb0f1ca",
    "211b2b18be0b0099b392d72ec7a28309ad84b2da3dd593c245ed67c4f367596e",
]


def chaine(events, h="0" * 64):
    """Chain an ordered fixture event sequence from a fixed genesis."""
    return list(
        itertools.accumulate(
            events,
            lambda h, ev: hashlib.sha256((h + ch(ev)).encode()).hexdigest(),
            initial=h,
        )
    )[1:]


def audit(events, attendu):
    """Refuse a chain whose coverage differs from the retained fixture reference."""
    derives = chaine(events)
    if derives != list(attendu):
        raise ValueError("journal refusé : chaîne dérivée != liste attendue")
    return derives


# ---- D10 : révocation — étiquettes, transitivité avant ranker injecté ----
class Doc:
    """A classified document with an optional fixture parent."""

    def __init__(self, did, niveau, parent=None):
        self.id, self.niveau, self.parent = did, niveau, parent


def derive(parent, did):
    """Carry the parent classification into a new derived document."""
    return Doc(did, parent.niveau, parent.id)


class Espion:
    """Record ranker inputs before returning a deterministic ordering."""

    def __init__(self):
        self.appels = []

    def __call__(self, docs):
        self.appels.append([d.id for d in docs])
        return sorted(((d.niveau, d.id) for d in docs), reverse=True)


def filtre_vers_ranker(docs, plafond, revoques, ranker):
    """Apply a clearance ceiling and descendant revocation before ranking."""
    byid = {d.id: d for d in docs}
    eff, fixe = set(revoques), True
    while fixe:  # fermeture transitive de révocation, AVANT le ranker
        fixe = False
        for d in docs:
            if d.id not in eff and d.parent in eff:
                eff.add(d.id)
                fixe = True
    retenus = []
    for d in docs:
        if d.parent is not None and d.parent not in byid:
            raise ValueError("dérivé orphelin refusé : " + d.id)
        if d.parent is not None and d.niveau != byid[d.parent].niveau:
            raise ValueError("classification dérivée incohérente")
        if d.id not in eff and d.niveau <= plafond:
            retenus.append(d)
    return ranker(retenus)


# ---- D12 : preuve bornée pure — oracle distinct, octets liés au reçu ----
DOMAINE = (0, 1, 2, 3, 4, 5, 6)  # ensemble fini d'exemples
ARTEFACT = b"predicat=p_pair;propriete=parite;borne=7"  # octets liés, non exécutés


def p_pair(x):
    return x % 2 == 0


def oracle_pair(x):
    return (x // 2) * 2 == x  # oracle distinct


def conforme(exemples, pred, oracle):
    """Compare the predicate and independent oracle on only the stated examples."""
    return all(bool(pred(x)) == bool(oracle(x)) for x in exemples)


def sceller(artefact, exemples, pred_id, pred, oracle):
    """Record a finite check bound to fixture descriptor bytes and exact vectors."""
    if not conforme(exemples, pred, oracle):
        raise ValueError("prédicat non conforme à l'oracle")
    return {
        "artefact": hashlib.sha256(artefact).hexdigest(),
        "predicat": pred_id,
        "borne": len(exemples),
        "vecteurs": ch(exemples),
    }


def certifier(recu, artefact, exemples, pred_id, pred, oracle):
    """Refuse changed receipt inputs, then repeat the bounded comparison."""
    if recu["artefact"] != hashlib.sha256(artefact).hexdigest():
        raise ValueError("refus : octets d'artefact != digest lié")
    if (
        recu["predicat"] != pred_id
        or recu["borne"] != len(exemples)
        or recu["vecteurs"] != ch(exemples)
    ):
        raise ValueError("refus : identité de prédicat/borne non liées")
    if not conforme(exemples, pred, oracle):
        raise ValueError("refus : contre-exemple")
    return True


class TestD09(unittest.TestCase):
    def test_d09_chaine_complete_conforme(self):
        self.assertEqual(audit(EV_D09, ATTENDU_D09), ATTENDU_D09)

    def test_d09_refuse_tronque_rechaine(self):
        tronque = [EV_D09[0], EV_D09[2]]  # décision retirée, rechaînée
        self.assertEqual(len(chaine(tronque)), 2)  # rechaînée : cohérente en soi
        with self.assertRaises(ValueError):  # refusée face à l'attendu
            audit(tronque, ATTENDU_D09)


class TestD10(unittest.TestCase):
    def test_d10_filtre_transitivite_spy(self):
        a, c = Doc("A", 2), Doc("C", 1)
        b, d = derive(a, "B"), derive(c, "D")
        self.assertEqual((b.niveau, b.parent), (a.niveau, a.id))
        docs = [a, b, derive(b, "F"), c, d, Doc("Z", 3)]
        espion = Espion()
        filtre_vers_ranker(docs, 2, set(), espion)  # exécution avant révocation
        filtre_vers_ranker(docs, 2, {"A"}, espion)  # après : A révoque B
        self.assertEqual(espion.appels, [["A", "B", "F", "C", "D"], ["C", "D"]])

    def test_d10_refuse_derive_orphelin(self):
        espion = Espion()
        with self.assertRaisesRegex(ValueError, "orphelin"):
            filtre_vers_ranker([Doc("A", 3), Doc("E", 2, parent="X")], 2, set(), espion)
        self.assertEqual(espion.appels, [])


class TestD12(unittest.TestCase):
    def test_d12_conformite_exacte(self):
        recu = sceller(ARTEFACT, DOMAINE, "p_pair", p_pair, oracle_pair)
        self.assertEqual(
            recu,
            {
                "artefact": hashlib.sha256(ARTEFACT).hexdigest(),
                "predicat": "p_pair",
                "borne": 7,
                "vecteurs": ch(DOMAINE),
            },
        )
        self.assertTrue(
            certifier(recu, ARTEFACT, DOMAINE, "p_pair", p_pair, oracle_pair)
        )

    def test_d12_refuse_octets_modifies(self):
        recu = sceller(ARTEFACT, DOMAINE, "p_pair", p_pair, oracle_pair)
        modifie = ARTEFACT[:-1] + bytes([ARTEFACT[-1] ^ 1])
        self.assertTrue(all(p_pair(x) == oracle_pair(x) for x in DOMAINE))
        with self.assertRaisesRegex(ValueError, "octets"):
            # Same predicate and vectors, different artefact bytes.
            certifier(recu, modifie, DOMAINE, "p_pair", p_pair, oracle_pair)


if __name__ == "__main__":
    unittest.main()
