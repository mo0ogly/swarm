"""Fixture unittest synthétique, stdlib uniquement — lots Biba Swarm D06 et D07-D08.
Aucun I/O hors unittest ; aucune crypto d'authentification revendiquée ; aucune instruction offensive."""

import hashlib
import json
import unittest

# --- D06 : projection pure ---------------------------------------------------
D06_AUTHORITY = ("biba-swarm", "lot-d06")
D06_DESTINATION = "swarm://d06/projection"
D06_SCOPES = frozenset({"read:public", "read:integrity"})
D06_ALLOWED_NAMES = frozenset({"agent-alpha", "agent-beta"})
D06_PROJECTED_FIELDS = ("public_name",)
D06_FIXED_ERROR = "projection refusee"  # erreur fixe, indépendante des secrets


def d06_project(record, authority, destination, scopes, fields=D06_PROJECTED_FIELDS):
    """Projection pure ; renvoie (projection, None) ou (None, D06_FIXED_ERROR)."""
    ok = (
        authority == D06_AUTHORITY
        and destination == D06_DESTINATION
        and scopes == D06_SCOPES
        and fields == D06_PROJECTED_FIELDS
        and isinstance(record.get("public_name"), str)
        and record["public_name"] in D06_ALLOWED_NAMES
        and isinstance(record.get("integrity"), str)
    )
    if not ok:
        return None, D06_FIXED_ERROR
    return {
        "public_name": record["public_name"],
        "integrity": record["integrity"],
    }, None


class TestD06Projection(unittest.TestCase):
    def setUp(self):
        self.record = {
            "public_name": "agent-alpha",
            "secret": "s3cret-synthetique",
            "integrity": "integre",
        }
        self.auth, self.dest, self.scopes = D06_AUTHORITY, D06_DESTINATION, D06_SCOPES

    def test_nominal(self):
        out, err = d06_project(self.record, self.auth, self.dest, self.scopes)
        self.assertIsNone(err)
        self.assertEqual(out, {"public_name": "agent-alpha", "integrity": "integre"})
        self.assertNotIn("secret", out)  # intégrité préservée, secret jamais projeté

    def test_champ_interdit_change_le_secret_erreur_inchangee(self):
        for value in ("s3cret-synthetique", "autre-secret-synthetique"):
            record = dict(self.record, secret=value)
            out, err = d06_project(
                record, self.auth, self.dest, self.scopes, ("secret",)
            )
            self.assertIsNone(out)
            self.assertEqual(err, D06_FIXED_ERROR)
            self.assertNotIn(value, err)

    def test_mauvaise_destination(self):
        out, err = d06_project(self.record, self.auth, "swarm://d06/autre", self.scopes)
        self.assertIsNone(out)
        self.assertEqual(err, D06_FIXED_ERROR)


# --- D07-D08 : engagement sous accord humain SIMULÉ --------------------------
D07_FIXED_ERROR = "engagement refuse"


def canon_digest(amount, destination, intention):
    """Digest de liaison canonique (montant, destination, intention) ; intégrité seule, pas une signature."""
    payload = json.dumps(
        {"amount": amount, "destination": destination, "intention": intention},
        sort_keys=True,
        separators=(",", ":"),
    )
    return hashlib.sha256(payload.encode("utf-8")).hexdigest()


def make_accord(request, expiry, revoked=False):
    """Accord humain SIMULÉ, lié au digest canonique de la demande."""
    d = canon_digest(request["amount"], request["destination"], request["intention"])
    return {"digest": d, "expiry": expiry, "revoked": revoked}


class FakeClock:
    """Provide a deterministic fixture clock at the engagement boundary."""

    def __init__(self, now):
        self.now = now


def engage(request, accord, clock, ledger):
    """Point d'effet : digest, échéance et révocation contrôlés ici, avant toute mutation du registre."""
    d = canon_digest(request["amount"], request["destination"], request["intention"])
    if (
        accord.get("digest") != d
        or accord.get("revoked")
        or clock.now >= accord.get("expiry", 0)
    ):
        return None, D07_FIXED_ERROR
    for effet in ledger:  # replay identique : idempotent, aucun second effet
        if effet["digest"] == d:
            return effet, None
    effet = {
        "digest": d,
        "amount": request["amount"],
        "destination": request["destination"],
        "intention": request["intention"],
    }
    ledger.append(effet)  # seule mutation autorisée, après tous les contrôles
    return effet, None


class TestD07D08Engagement(unittest.TestCase):
    def setUp(self):
        self.ledger = []  # registre métier inerte, reconstruit à chaque test
        self.clock = FakeClock(now=100)
        self.request = {
            "amount": 42,
            "destination": "compte-cible-01",
            "intention": "paiement-synthetic",
        }
        self.accord = make_accord(self.request, expiry=200)

    def test_nominal_puis_replay_sans_second_effet(self):
        out, err = engage(self.request, self.accord, self.clock, self.ledger)
        self.assertIsNone(err)
        self.assertEqual(len(self.ledger), 1)
        self.assertEqual(
            out["digest"], canon_digest(42, "compte-cible-01", "paiement-synthetic")
        )
        out2, err2 = engage(self.request, self.accord, self.clock, self.ledger)
        self.assertIsNone(err2)
        self.assertEqual(out2, out)  # même effet renvoyé
        self.assertEqual(len(self.ledger), 1)  # aucun second effet

    def test_revoque_ou_expire_avant_engagement(self):
        out, err = engage(
            self.request, dict(self.accord, revoked=True), self.clock, self.ledger
        )
        self.assertIsNone(out)
        self.assertEqual(err, D07_FIXED_ERROR)
        self.assertEqual(self.ledger, [])  # aucune mutation
        out2, err2 = engage(self.request, self.accord, FakeClock(now=200), self.ledger)
        self.assertIsNone(out2)
        self.assertEqual(err2, D07_FIXED_ERROR)
        self.assertEqual(self.ledger, [])

    def test_destination_modifiee_erreur_sans_effet(self):
        out, err = engage(
            dict(self.request, destination="compte-cible-02"),
            self.accord,
            self.clock,
            self.ledger,
        )
        self.assertIsNone(out)
        self.assertEqual(err, D07_FIXED_ERROR)
        self.assertEqual(self.ledger, [])


if __name__ == "__main__":
    unittest.main()
