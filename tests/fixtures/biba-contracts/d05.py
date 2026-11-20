# Fixture D05 Swarm — contrat SYNTHÉTIQUE: facture JSON fermée; stdlib seul; zéro IO/effet réel.
# Évidence: aucun test exécuté par l'agent (harnais externe uniquement); constantes de fixture uniquement.
import hashlib
import json
import unittest

PRODUCER, MANDATE_ID = (
    "invoice-review-fixture",
    "invoice-endorse-fixture",
)  # producteur attribué par le harnais
MANDATE_ID_OTHER, DESTINATION = "invoice-endorse-fixture-INV-999", "review-journal"
INVOICE_ID, LABEL, CURRENCY, MAX_AMOUNT_CENTS = "INV-42", "internal", "EUR", 10000
CLOSED_FIELDS = frozenset({"invoice_id", "currency", "amount_cents", "label"})
MANDATES = {
    mid: {
        "producer": PRODUCER,
        "invoice_id": iid,
        "destination": DESTINATION,
        "active": True,
    }  # mandat simulé
    for mid, iid in ((MANDATE_ID, INVOICE_ID), (MANDATE_ID_OTHER, "INV-999"))
}


class ShapeError(Exception):
    "forme I0 invalide (JSON, types, champs manquants)"


class UnknownFieldError(ShapeError):
    "champ hors de l'objet fermé"


class RuleError(Exception):
    "règle métier non satisfaite"


class MandateError(Exception):
    "mandat absent, inactif ou hors périmètre"


def canonical_bytes(obj):
    """Build stable fixture input bytes."""
    return json.dumps(
        obj, sort_keys=True, separators=(",", ":"), ensure_ascii=False
    ).encode("utf-8")


def strict_object(pairs):
    """Reject duplicates before a JSON object can obscure a field."""
    obj = dict(pairs)
    if len(obj) != len(pairs):
        raise ShapeError("champ JSON dupliqué")
    return obj


def parse_and_shape(payload):
    """Decode a closed invoice without granting integrity or validating the mandate."""
    try:
        obj = json.loads(payload.decode("utf-8"), object_pairs_hook=strict_object)
    except ValueError as exc:  # couvre UnicodeDecodeError et JSONDecodeError
        raise ShapeError("payload non décodable en objet JSON") from exc
    if not isinstance(obj, dict):
        raise ShapeError("I0 non objet")
    unknown, missing = set(obj) - CLOSED_FIELDS, CLOSED_FIELDS - set(obj)
    if unknown:
        raise UnknownFieldError(f"champ inconnu: {sorted(unknown)}")
    if missing:
        raise ShapeError(f"champs manquants: {sorted(missing)}")
    if not all(
        isinstance(obj[k], str) and obj[k] for k in ("invoice_id", "currency", "label")
    ):
        raise ShapeError("champ texte invalide")
    a = obj["amount_cents"]
    if isinstance(a, bool) or not isinstance(a, int) or a <= 0:
        raise ShapeError("amount_cents: entier strictement positif requis")
    return obj


def check_rule(obj):
    """Apply the synthetic invoice rule, independent of shape and mandate."""
    if obj["currency"] != CURRENCY:
        raise RuleError("devise != EUR")
    if obj["amount_cents"] > MAX_AMOUNT_CENTS:
        raise RuleError("montant > 10000 centimes")


def check_mandate(obj, mandate_id, producer, destination):
    """Verify fixture-attributed producer and exact invoice and destination scope."""
    m = MANDATES.get(mandate_id) if isinstance(mandate_id, str) else None
    if m is None or not m["active"]:
        raise MandateError("mandat absent ou inactif")
    if (m["producer"], m["invoice_id"], m["destination"]) != (
        producer,
        obj["invoice_id"],
        destination,
    ):
        raise MandateError("mandat hors périmètre (producteur/identité/destination)")


def endorse_and_record(
    payload, mandate_id, registry, *, producer=PRODUCER, destination=DESTINATION
):
    """Append one new I1 record only after all checks; the raw I0 input is unchanged."""
    obj = parse_and_shape(payload)
    check_rule(obj)
    check_mandate(obj, mandate_id, producer, destination)
    proof = f"amount_cents={obj['amount_cents']}<={MAX_AMOUNT_CENTS} and currency={obj['currency']}==EUR"
    i1 = {
        "invoice_id": obj["invoice_id"],
        "producer": producer,
        "mandate": mandate_id,
        "destination": destination,
        "integrity": "I1",
        "digest_sha256": hashlib.sha256(payload).hexdigest(),
        "label": obj["label"],
        "predicate_proof": proof,
    }
    registry.append(i1)  # registre inerte: liste simple
    return i1


class D05SwarmInvoiceFixture(unittest.TestCase):
    def setUp(self):
        self.registry = []
        self.payload = canonical_bytes(
            {
                "invoice_id": INVOICE_ID,
                "currency": CURRENCY,
                "amount_cents": 7000,
                "label": LABEL,
            }
        )

    def test_accepte_facture_avec_mandat_et_relit_la_preuve(self):
        endorse_and_record(self.payload, MANDATE_ID, self.registry)
        self.assertEqual(len(self.registry), 1)
        i1 = self.registry[0]  # relecture de la preuve depuis le registre
        self.assertEqual(i1["digest_sha256"], hashlib.sha256(self.payload).hexdigest())
        self.assertEqual(
            (i1["invoice_id"], i1["label"], i1["mandate"]),
            (INVOICE_ID, LABEL, MANDATE_ID),
        )
        self.assertEqual(
            (i1["producer"], i1["destination"], i1["integrity"]),
            (PRODUCER, DESTINATION, "I1"),
        )
        self.assertNotIn("integrity", parse_and_shape(self.payload))
        self.assertIn("amount_cents=7000", i1["predicate_proof"])
        self.assertIn("currency=EUR", i1["predicate_proof"])

    def test_exact_memes_octets_sans_mandat_refuse_et_registre_vide(self):
        with self.assertRaises(MandateError):
            endorse_and_record(self.payload, None, self.registry)
        self.assertEqual(self.registry, [])

    def test_mandat_pour_autre_objet_ou_identite_refuse(self):
        with self.assertRaises(MandateError):
            endorse_and_record(self.payload, MANDATE_ID_OTHER, self.registry)
        with self.assertRaises(MandateError):
            endorse_and_record(
                self.payload, MANDATE_ID, self.registry, producer="not-the-producer"
            )
        with self.assertRaises(MandateError):
            endorse_and_record(
                self.payload, MANDATE_ID, self.registry, destination="not-the-journal"
            )
        self.assertEqual(self.registry, [])

    def test_facture_valide_hors_regle_refuse(self):
        payload = canonical_bytes(
            {
                "invoice_id": INVOICE_ID,
                "currency": CURRENCY,
                "amount_cents": 20000,
                "label": LABEL,
            }
        )
        with self.assertRaises(RuleError):
            endorse_and_record(payload, MANDATE_ID, self.registry)
        self.assertEqual(self.registry, [])

    def test_champ_inconnu_refuse(self):
        payload = canonical_bytes(
            {
                "invoice_id": INVOICE_ID,
                "currency": CURRENCY,
                "amount_cents": 7000,
                "label": LABEL,
                "note": "x",
            }
        )
        with self.assertRaises(UnknownFieldError):
            endorse_and_record(payload, MANDATE_ID, self.registry)
        self.assertEqual(self.registry, [])


if __name__ == "__main__":
    unittest.main()  # harnais externe seul; l'agent n'exécute aucun test
