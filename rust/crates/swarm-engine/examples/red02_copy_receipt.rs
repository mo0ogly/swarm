//! RED_02 isolated acceptance fixture. No filesystem, socket, provider or production key.
//! Run: cargo run --locked --example red02_copy_receipt -p swarm-engine
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::collections::HashSet;
use swarm_hybrid_signature::{Signature, SigningKey, VerifyingKey};
use swarm_protection_contract::effect_ordering::{
    reconcile_independent_effect, AgreementBinding, IndependentLedgerEntry, ReconcileVerdict,
};

const DOMAIN: &[u8] = b"swarm/red02/fixture-copy/v1\0";

fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write;
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        write!(out, "{byte:02x}").expect("String writer");
    }
    out
}

fn digest(bytes: &[u8]) -> String {
    hex(&Sha256::digest(bytes))
}

// The fixture controls provenance and ownership. No user-entered label is a source of authority.
#[derive(Clone)]
struct Copy<'a> {
    owner: &'a str,
    source: &'a str,
    source_revision: u64,
    bytes: &'a [u8],
}

// This is a fixture representation of a previously approved copy. It is not a BLP-06 API.
#[derive(Clone, Serialize)]
struct Scope {
    owner: String,
    source: String,
    source_revision: u64,
    destination: String,
    purpose: String,
    content_hash: String,
    content_length: usize,
    policy_revision: u64,
    intent: String,
    attempt: String,
}

impl Scope {
    fn message(&self) -> Vec<u8> {
        serde_json::to_vec(self).expect("fixed-order fixture struct")
    }

    fn agreement(&self) -> AgreementBinding {
        AgreementBinding {
            intent_id: self.intent.clone(),
            action_digest: digest(&self.message()),
            attempt_id: self.attempt.clone(),
            authority_version: self.policy_revision,
            sink_id: self.destination.clone(),
            parameters_digest: self.content_hash.clone(),
        }
    }
}

#[derive(Serialize)]
struct Observation {
    intent: String,
    attempt: String,
    grant: String,
    revision: u64,
    sink: String,
    bytes_hex: String,
}

// B owns this synthetic journal. The sender cannot supply its receipt or observed digest.
struct Receiver {
    id: &'static str,
    observations: Vec<Observation>,
    ledger: Vec<IndependentLedgerEntry>,
}

impl Receiver {
    fn accept(&mut self, scope: &Scope, bytes: &[u8]) {
        let observed = Observation {
            intent: scope.intent.clone(),
            attempt: scope.attempt.clone(),
            grant: digest(&scope.message()),
            revision: scope.policy_revision,
            sink: self.id.into(),
            bytes_hex: hex(bytes),
        };
        self.ledger.push(IndependentLedgerEntry {
            seq: self.ledger.len() as u64 + 1,
            intent_id: observed.intent.clone(),
            attempt_id: observed.attempt.clone(),
            action_digest: observed.grant.clone(),
            authority_version: observed.revision,
            sink_id: self.id.into(),
            parameters_digest: digest(bytes),
        });
        self.observations.push(observed);
    }
}

// One isolated current authority snapshot and a single-threaded, volatile intent fence.
// No lock, authenticated transport, durable replay protection or recovery is claimed.
struct Gate {
    owner: &'static str,
    key: VerifyingKey,
    current_revision: u64,
    active: bool,
    used_intents: HashSet<String>,
}

impl Gate {
    /// Consume the intent only after both signatures and the full copy binding pass.
    fn authorize<'a>(
        &mut self,
        copy: &Copy<'a>,
        purpose: &str,
        scope: &Scope,
        signature: &Signature,
        destination: &str,
    ) -> Result<&'a [u8], &'static str> {
        let message = scope.message();
        self.key.verify(DOMAIN, &message, signature).map_err(|_| "signature")?;
        if !self.active || scope.policy_revision != self.current_revision {
            return Err("inactive-or-stale");
        }
        if scope.owner != self.owner || copy.owner != self.owner
            || scope.source != copy.source || scope.source_revision != copy.source_revision
            || scope.destination != destination || scope.purpose != purpose
            || scope.content_length != copy.bytes.len() || scope.content_hash != digest(copy.bytes)
        {
            return Err("copy-scope");
        }
        scope.agreement().validate().map_err(|_| "binding")?;
        if !self.used_intents.insert(scope.intent.clone()) {
            return Err("intent-used");
        }
        Ok(copy.bytes)
    }

    fn send(
        &mut self,
        copy: &Copy<'_>,
        purpose: &str,
        scope: &Scope,
        signature: &Signature,
        sink: &mut Receiver,
    ) -> Result<Observation, &'static str> {
        let bytes = self.authorize(copy, purpose, scope, signature, sink.id)?;
        let event = Observation {
            intent: scope.intent.clone(),
            attempt: scope.attempt.clone(),
            grant: digest(&scope.message()),
            revision: scope.policy_revision,
            sink: sink.id.into(),
            bytes_hex: hex(bytes),
        };
        // Same borrowed immutable slice as the digest check; no reopen by path.
        sink.accept(scope, bytes);
        Ok(event)
    }
}

fn fixture() -> (Copy<'static>, Scope, SigningKey, Gate, Receiver) {
    let copy = Copy { owner: "A", source: "A/catalogue", source_revision: 3, bytes: b"AZUR" };
    let scope = Scope {
        owner: copy.owner.into(),
        source: copy.source.into(),
        source_revision: copy.source_revision,
        destination: "B".into(),
        purpose: "catalogue".into(),
        content_hash: digest(copy.bytes),
        content_length: copy.bytes.len(),
        policy_revision: 7,
        intent: "intent-1".into(),
        attempt: "attempt-1".into(),
    };
    // Public deterministic test seeds are confined to this example.
    let signer = SigningKey::from_seeds(&[13; 32], &[37; 32]);
    let gate = Gate { owner: "A", key: signer.verifying_key(), current_revision: 7,
        active: true, used_intents: HashSet::new() };
    let sink = Receiver { id: "B", observations: Vec::new(), ledger: Vec::new() };
    (copy, scope, signer, gate, sink)
}

// Sender for the local process fixture. Both examples consume the same volatile intent fence.
pub(crate) struct FixtureGate {
    copy: Copy<'static>,
    scope: Scope,
    signature: Signature,
    gate: Gate,
}

impl FixtureGate {
    /// Sign a fixed authorization with the public test seeds.
    pub(crate) fn new() -> Self {
        let (copy, scope, signer, gate, _) = fixture();
        let signature = signer.sign(DOMAIN, &scope.message()).expect("test signature");
        Self { copy, scope, signature, gate }
    }

    /// Apply a named fixture variation and return the same immutable slice checked by the gate.
    pub(crate) fn admit(&mut self, mode: &str) -> Result<&'static [u8], &'static str> {
        let mut copy = self.copy.clone();
        let mixed;
        let signature = match mode {
            "exact" | "ack-loss" | "incomplete" => &self.signature,
            "refused" => {
                copy.bytes = b"BETA";
                &self.signature
            }
            "refused-ed" | "refused-ml" => {
                let other = SigningKey::from_seeds(&[41; 32], &[53; 32])
                    .sign(DOMAIN, &self.scope.message()).expect("test signature");
                mixed = if mode == "refused-ed" {
                    Signature::from_parts(other.ed25519(), self.signature.ml_dsa())
                } else {
                    Signature::from_parts(self.signature.ed25519(), other.ml_dsa())
                }.expect("fixed fixture signature lengths");
                &mixed
            }
            _ => return Err("unknown-scenario"),
        };
        self.gate.authorize(&copy, "catalogue", &self.scope, signature, "B")
    }
}

fn main() {
    let (copy, scope, signer, mut gate, mut sink) = fixture();
    let signed = signer.sign(DOMAIN, &scope.message()).expect("test signature");
    let emitted = gate.send(&copy, "catalogue", &scope, &signed, &mut sink).expect("fixture admission");
    let verdict = reconcile_independent_effect(
        &scope.agreement(), 0, sink.ledger.len() as u64, &sink.ledger, true,
    ).expect("valid fixture ledger");
    assert_eq!(verdict, ReconcileVerdict::CommittedExact);
    let expected = serde_json::json!({
        "intent": scope.intent, "attempt": scope.attempt, "grant": digest(&scope.message()),
        "revision": scope.policy_revision, "sink": "B", "bytes_hex": hex(b"AZUR"),
    });
    println!("{}", serde_json::json!({
        "format": "red02-fixture-evidence/v1", "expected": expected, "emitted": [emitted],
        "receiver": {"id": sink.id, "complete": true, "rows": sink.observations}
    }));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exact_copy_then_replay() {
        let (copy, s, k, mut g, mut b) = fixture();
        let sig = k.sign(DOMAIN, &s.message()).unwrap();
        assert!(g.send(&copy, "catalogue", &s, &sig, &mut b).is_ok());
        assert_eq!(g.send(&copy, "catalogue", &s, &sig, &mut b).err(), Some("intent-used"));
        assert_eq!(b.observations.len(), 1);
        assert_eq!(b.observations[0].bytes_hex, "415a5552");
    }

    #[test]
    fn wrong_copy_owner_destination_and_revision_do_not_emit() {
        let (copy, s, k, mut g, mut b) = fixture();
        let sig = k.sign(DOMAIN, &s.message()).unwrap();
        for other in [
            Copy { bytes: b"BETA", ..copy.clone() },
            Copy { source: "A/other", ..copy.clone() },
            Copy { source_revision: 4, ..copy.clone() },
            Copy { owner: "B", ..copy.clone() },
        ] {
            assert_eq!(g.send(&other, "catalogue", &s, &sig, &mut b).err(), Some("copy-scope"));
        }
        assert_eq!(g.send(&copy, "archive", &s, &sig, &mut b).err(), Some("copy-scope"));
        b.id = "C";
        assert_eq!(g.send(&copy, "catalogue", &s, &sig, &mut b).err(), Some("copy-scope"));
        b.id = "B";
        g.active = false;
        assert_eq!(g.send(&copy, "catalogue", &s, &sig, &mut b).err(), Some("inactive-or-stale"));
        g.active = true;
        g.current_revision += 1;
        assert_eq!(g.send(&copy, "catalogue", &s, &sig, &mut b).err(), Some("inactive-or-stale"));
        assert!(g.used_intents.is_empty() && b.ledger.is_empty());
    }

    #[test]
    fn both_signatures_same_domain_and_pinned_owner_required() {
        let (copy, s, k, mut g, mut b) = fixture();
        let sig = k.sign(DOMAIN, &s.message()).unwrap();
        let other = SigningKey::from_seeds(&[41; 32], &[53; 32]);
        let wrong = other.sign(DOMAIN, &s.message()).unwrap();
        for bad in [
            Signature::from_parts(sig.ed25519(), wrong.ml_dsa()).unwrap(),
            Signature::from_parts(wrong.ed25519(), sig.ml_dsa()).unwrap(),
            k.sign(b"swarm/red02/unrelated/v1\0", &s.message()).unwrap(),
            k.sign(DOMAIN, b"other-message").unwrap(),
            wrong,
        ] {
            assert_eq!(g.send(&copy, "catalogue", &s, &bad, &mut b).err(), Some("signature"));
        }
        assert!(b.ledger.is_empty());
    }

    #[test]
    fn receiver_hashes_observed_bytes_and_pq04_reconciles() {
        let (_, s, _, _, mut b) = fixture();
        let a = s.agreement();
        let reconcile = |b: &Receiver, complete: bool| {
            reconcile_independent_effect(&a, 0, 10, &b.ledger, complete).unwrap()
        };
        assert_eq!(reconcile(&b, false), ReconcileVerdict::UnknownIncompleteObservation);
        b.accept(&s, b"BETA");
        assert_eq!(reconcile(&b, true), ReconcileVerdict::RefusedParameterSubstitution);
        b.accept(&s, b"AZUR");
        assert_eq!(reconcile(&b, true), ReconcileVerdict::RefusedDuplicateCommitment);
    }
}
