//! Signed definition package v1: one validated mission plan carried from a
//! definition Root to an execution Root.
//!
//! Hybrid signature only. Every package carries two signatures of the same
//! bytes, Ed25519 and ML-DSA-65 (FIPS 204), and both must verify. There is no
//! way to seal or open a package with a single algorithm: a classical-only or
//! post-quantum-only package is refused. The `ml-dsa` implementation has not
//! been independently audited according to its own documentation; requiring
//! the Ed25519 signature as well is what bounds that risk today.
//!
//! Pure data and signature checks. A package that opens successfully proves
//! only that these exact bytes were signed by the pinned publication key and
//! that the envelope is one this engine understands. It carries no right: it
//! authenticates no operator, adopts no plan, creates no Work, releases no
//! task and starts no provider. Plan validation against the execution Root's
//! own policy, requirement checks, replay refusal and conversion belong to the
//! import step, which is not implemented here.
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use ml_dsa::{KeyInit, Keypair, MlDsa65};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{error::Error, fmt};

/// Only package format this engine reads or writes. A protocol constant, not
/// an operator setting: another value refuses instead of being interpreted.
pub const DEFINITION_PACKAGE_FORMAT: i64 = 1;

/// Only signature scheme this engine reads or writes: both signatures are
/// mandatory. A protocol constant, never an operator choice or a fallback list.
pub const DEFINITION_PACKAGE_ALGORITHM: &str = "ed25519+ml-dsa-65";

/// Byte length of an Ed25519 public key inside a hybrid publication key.
const ED25519_PUBLIC_BYTES: usize = 32;

/// Hybrid publication key pair. Holding it is what allows publishing; the
/// engine never stores it. Both seeds are secrets and are not retained beyond
/// the keys derived from them. `Debug` is deliberately not implemented.
pub struct DefinitionSigningKey {
    ed25519: SigningKey,
    ml_dsa: ml_dsa::SigningKey<MlDsa65>,
}
impl DefinitionSigningKey {
    /// Derive both key pairs deterministically from two independent 32-byte
    /// seeds supplied by the caller. No randomness is drawn here; using the
    /// same seed for both halves is the caller's mistake to avoid.
    pub fn from_seeds(ed25519: &[u8; 32], ml_dsa: &[u8; 32]) -> Self {
        Self {
            ed25519: SigningKey::from_bytes(ed25519),
            ml_dsa: ml_dsa::SigningKey::<MlDsa65>::from_seed(&ml_dsa::Seed::from(*ml_dsa)),
        }
    }
    /// Public half, to pin in an execution Root's settings.
    pub fn verifying_key(&self) -> DefinitionVerifyingKey {
        DefinitionVerifyingKey {
            ed25519: self.ed25519.verifying_key(),
            ml_dsa: self.ml_dsa.verifying_key(),
        }
    }
}

/// Hybrid publication public key: the Ed25519 key followed by the ML-DSA-65
/// key. It verifies packages and grants nothing else.
#[derive(Clone, Debug, PartialEq)]
pub struct DefinitionVerifyingKey {
    ed25519: VerifyingKey,
    ml_dsa: ml_dsa::VerifyingKey<MlDsa65>,
}
impl DefinitionVerifyingKey {
    /// Decode the exact concatenation produced by [`Self::to_bytes`]. Any
    /// other length, an invalid or weak Ed25519 key, or an ML-DSA key of the
    /// wrong size refuses `definition-package-key-invalid`. An Ed25519 key
    /// alone is therefore never accepted as a publication key.
    pub fn from_bytes(raw: &[u8]) -> Result<Self, DefinitionPackageError> {
        let invalid = || DefinitionPackageError::refuse("definition-package-key-invalid");
        if raw.len() <= ED25519_PUBLIC_BYTES {
            return Err(invalid());
        }
        let (classical, post_quantum) = raw.split_at(ED25519_PUBLIC_BYTES);
        let classical: [u8; ED25519_PUBLIC_BYTES] = classical.try_into().map_err(|_| invalid())?;
        let ed25519 = VerifyingKey::from_bytes(&classical).map_err(|_| invalid())?;
        if ed25519.is_weak() {
            return Err(invalid());
        }
        let ml_dsa = ml_dsa::VerifyingKey::<MlDsa65>::new_from_slice(post_quantum).map_err(|_| invalid())?;
        Ok(Self { ed25519, ml_dsa })
    }
    /// Ed25519 public key bytes followed by the encoded ML-DSA-65 public key.
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut bytes = self.ed25519.to_bytes().to_vec();
        bytes.extend_from_slice(&self.ml_dsa.encode());
        bytes
    }
}

/// Domain separation for the signed preimage, so a signature over a package
/// body can never be replayed as another Swarm signed document.
const DOMAIN: &[u8] = b"swarm-definition-package-v1\n";

/// Where the plan was approved. Audit information only: none of these fields
/// is authenticated beyond the package signature, and none grants a right.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DefinitionOrigin {
    /// Publication instant supplied by the publisher; not a trusted clock.
    pub approved_at: String,
    /// Identifier of the preparation whose validated plan is carried.
    pub preparation: String,
    /// Positive preparation revision at publication.
    pub revision: i64,
    /// Identifier of the definition Root, as that Root names itself.
    pub root: String,
}

/// The signed part of a package. Fields are declared in alphabetical order:
/// the wire form and the signed preimage are the compact JSON encoding with
/// sorted keys, and any other byte representation refuses at opening.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DefinitionPackageBody {
    /// Exact adopted brief text the plan was validated against.
    pub brief: String,
    /// Lowercase hex SHA-256 of `brief` bytes.
    pub brief_sha256: String,
    /// Must equal [`DEFINITION_PACKAGE_FORMAT`].
    pub format_version: i64,
    /// Preparation method the plan was validated under.
    pub method: String,
    /// Digest of the method sources observed by the definition Root. The
    /// execution Root must observe the same digest for the same method.
    pub method_sha256: String,
    /// Lowest engine settings schema able to run this definition. The
    /// execution engine refuses when its own schema is lower.
    pub min_settings_schema: i64,
    /// Exact need text the brief was written from; empty when none was recorded.
    pub need: String,
    /// Audit origin.
    pub origin: DefinitionOrigin,
    /// Exact validated plan text. Never normalized or re-encoded here.
    pub plan: String,
    /// Lowercase hex SHA-256 of `plan` bytes; the same digest the engine
    /// records as the plan hash at conversion and checks at release.
    pub plan_sha256: String,
    /// Preparation title, shown to the execution operator.
    pub title: String,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Envelope {
    /// Must equal [`DEFINITION_PACKAGE_ALGORITHM`].
    algorithm: String,
    body: DefinitionPackageBody,
    /// Unpadded URL-safe base64 SHA-256 of the hybrid public key bytes.
    key_id: String,
    /// Unpadded URL-safe base64 Ed25519 signature of the domain-separated body.
    signature_ed25519: String,
    /// Unpadded URL-safe base64 ML-DSA-65 signature of the same bytes.
    signature_ml_dsa: String,
}

/// Typed refusal with a stable content-free code and the original cause when
/// one exists. No plan text, key material or signature bytes appear in it.
#[derive(Debug)]
pub struct DefinitionPackageError {
    code: &'static str,
    cause: Option<Box<dyn Error + Send + Sync>>,
}
impl DefinitionPackageError {
    fn refuse(code: &'static str) -> Self {
        Self { code, cause: None }
    }
    fn caused(code: &'static str, cause: impl Error + Send + Sync + 'static) -> Self {
        Self { code, cause: Some(Box::new(cause)) }
    }
    /// Stable diagnostic code, safe to log and to show an operator.
    pub fn code(&self) -> &'static str {
        self.code
    }
}
impl fmt::Display for DefinitionPackageError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.code)
    }
}
impl Error for DefinitionPackageError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        self.cause.as_deref().map(|e| e as &(dyn Error + 'static))
    }
}

/// Identifier of a publication key: what an execution Root pins and what a
/// package declares. A digest of public bytes, never a secret or a credential.
pub fn definition_key_id(public_key: &DefinitionVerifyingKey) -> String {
    URL_SAFE_NO_PAD.encode(Sha256::digest(public_key.to_bytes()))
}

/// Lowercase hex SHA-256 of plan text, identical to the engine's plan hash.
pub fn definition_plan_sha256(plan: &str) -> String {
    format!("{:x}", Sha256::digest(plan.as_bytes()))
}

/// Build the signed part of a package from a preparation whose plan is ready.
///
/// `preparation` must be an observation the caller was allowed to read (for
/// example from `RootStore::preparation_show` under its reader verdict): this
/// function applies no confidentiality control, and its output carries the
/// brief, need and plan texts out of the Root that holds them. It requires a
/// ready plan with a verdict whose three digests equal the current method,
/// adopted brief and plan, and coherent recorded document digests; anything
/// else refuses `definition-package-preparation-not-ready`. `root`,
/// `approved_at` and `min_settings_schema` are supplied by the publisher and
/// are not verified here. Nothing is read from disk or written.
pub fn definition_body_from_preparation(
    preparation: &crate::Preparation,
    root: &str,
    approved_at: &str,
    min_settings_schema: i64,
) -> Result<DefinitionPackageBody, DefinitionPackageError> {
    let not_ready = || DefinitionPackageError::refuse("definition-package-preparation-not-ready");
    let documents = preparation.documents.as_ref().ok_or_else(not_ready)?;
    let plan = documents.get("plan").ok_or_else(not_ready)?;
    let brief = preparation.adopted_brief.as_deref().ok_or_else(not_ready)?;
    let verdict = preparation.verdict.as_deref().ok_or_else(not_ready)?;
    if !preparation.plan_ready
        || !crate::preparation_models::verdict_document_digests_match(preparation)
        || verdict.plan_hash != plan.sha256
        || verdict.brief_hash != brief.sha256
        || verdict.method_hash != preparation.method_hash
    {
        return Err(not_ready());
    }
    let body = DefinitionPackageBody {
        brief: brief.text.clone(),
        brief_sha256: brief.sha256.clone(),
        format_version: DEFINITION_PACKAGE_FORMAT,
        method: preparation.method.clone(),
        method_sha256: preparation.method_hash.clone(),
        min_settings_schema,
        need: documents.get("besoin").map(|d| d.text.clone()).unwrap_or_default(),
        origin: DefinitionOrigin {
            approved_at: approved_at.into(),
            preparation: preparation.id.clone(),
            revision: preparation.revision,
            root: root.into(),
        },
        plan: plan.text.clone(),
        plan_sha256: plan.sha256.clone(),
        title: preparation.title.clone(),
    };
    check_body(&body)?;
    Ok(body)
}

/// Sign `body` with both halves of the publication key and return the
/// package bytes. The ML-DSA signature is the deterministic variant with an
/// empty context; a signing failure refuses `definition-package-signing-failed`
/// and returns no bytes.
///
/// Preconditions checked here: supported format, positive schema and revision,
/// nonempty method, method digest, brief, plan, title and origin fields, and
/// `plan_sha256`/`brief_sha256` matching their texts.
/// The caller alone is responsible for having validated the plan, for the
/// operator's approval and for custody of `key`; this function reads no Root,
/// clock or policy and writes nothing. Errors keep their stable code.
pub fn seal_definition_package(
    body: &DefinitionPackageBody,
    key: &DefinitionSigningKey,
) -> Result<Vec<u8>, DefinitionPackageError> {
    check_body(body)?;
    let message = preimage(body)?;
    let classical = key.ed25519.sign(&message);
    let post_quantum = ml_dsa::signature::Signer::try_sign(&key.ml_dsa, &message)
        .map_err(|_| DefinitionPackageError::refuse("definition-package-signing-failed"))?;
    let envelope = Envelope {
        algorithm: DEFINITION_PACKAGE_ALGORITHM.into(),
        body: body.clone(),
        key_id: definition_key_id(&key.verifying_key()),
        signature_ed25519: URL_SAFE_NO_PAD.encode(classical.to_bytes()),
        signature_ml_dsa: URL_SAFE_NO_PAD.encode(post_quantum.encode()),
    };
    encode(&envelope)
}

fn encode<T: Serialize>(value: &T) -> Result<Vec<u8>, DefinitionPackageError> {
    serde_json::to_vec(value).map_err(|e| DefinitionPackageError::caused("definition-package-encoding", e))
}

fn preimage(body: &DefinitionPackageBody) -> Result<Vec<u8>, DefinitionPackageError> {
    let mut bytes = DOMAIN.to_vec();
    bytes.extend_from_slice(&encode(body)?);
    Ok(bytes)
}

/// Format first, then field shape, then the plan digest. Shared by both sides
/// so a publisher cannot emit what an execution Root would refuse on shape.
fn check_body(body: &DefinitionPackageBody) -> Result<(), DefinitionPackageError> {
    if body.format_version != DEFINITION_PACKAGE_FORMAT {
        return Err(DefinitionPackageError::refuse("definition-package-format-unsupported"));
    }
    let origin = &body.origin;
    if body.min_settings_schema < 1
        || origin.revision < 1
        || [&body.method, &body.method_sha256, &body.brief, &body.plan, &body.title,
            &origin.root, &origin.preparation, &origin.approved_at]
            .iter()
            .any(|text| text.is_empty())
    {
        return Err(DefinitionPackageError::refuse("definition-package-field-invalid"));
    }
    if body.plan_sha256 != definition_plan_sha256(&body.plan)
        || body.brief_sha256 != definition_plan_sha256(&body.brief)
    {
        return Err(DefinitionPackageError::refuse("definition-package-plan-hash-mismatch"));
    }
    Ok(())
}

/// Verify package bytes against one pinned publication key and this engine's
/// settings schema, returning the signed body unchanged.
///
/// `max_bytes` is the caller's transport bound and `engine_settings_schema`
/// the running engine's highest settings schema; neither has a default here.
/// Checks run in a fixed order and stop at the first failure, with no partial
/// result: size, strict decoding, algorithm, format, key pin, Ed25519
/// signature, ML-DSA signature, field shape, digests, engine schema. Both
/// signatures are always checked; neither one alone opens a package. Success grants nothing beyond the statement in
/// the module documentation; the caller must still validate the plan under its
/// own policy and refuse a replayed or withdrawn package.
pub fn open_definition_package(
    raw: &[u8],
    pinned_public_key: &DefinitionVerifyingKey,
    engine_settings_schema: i64,
    max_bytes: usize,
) -> Result<DefinitionPackageBody, DefinitionPackageError> {
    if raw.len() > max_bytes {
        return Err(DefinitionPackageError::refuse("definition-package-size"));
    }
    let envelope: Envelope = serde_json::from_slice(raw)
        .map_err(|e| DefinitionPackageError::caused("definition-package-encoding", e))?;
    // One byte representation only: array forms, reordered keys and added
    // whitespace decode to the same value but are not what was published.
    if encode(&envelope)? != raw {
        return Err(DefinitionPackageError::refuse("definition-package-encoding"));
    }
    if envelope.algorithm != DEFINITION_PACKAGE_ALGORITHM {
        return Err(DefinitionPackageError::refuse("definition-package-algorithm-unsupported"));
    }
    let body = envelope.body;
    if body.format_version != DEFINITION_PACKAGE_FORMAT {
        return Err(DefinitionPackageError::refuse("definition-package-format-unsupported"));
    }
    if envelope.key_id != definition_key_id(pinned_public_key) {
        return Err(DefinitionPackageError::refuse("definition-package-key-not-pinned"));
    }
    let invalid = || DefinitionPackageError::refuse("definition-package-signature-invalid");
    let message = preimage(&body)?;
    let classical = URL_SAFE_NO_PAD.decode(&envelope.signature_ed25519).map_err(|_| invalid())?;
    let classical = Signature::from_slice(&classical).map_err(|_| invalid())?;
    pinned_public_key.ed25519.verify_strict(&message, &classical).map_err(|_| invalid())?;
    let post_quantum = URL_SAFE_NO_PAD.decode(&envelope.signature_ml_dsa).map_err(|_| invalid())?;
    let post_quantum = ml_dsa::Signature::<MlDsa65>::try_from(post_quantum.as_slice()).map_err(|_| invalid())?;
    ml_dsa::signature::Verifier::verify(&pinned_public_key.ml_dsa, &message, &post_quantum).map_err(|_| invalid())?;
    check_body(&body)?;
    if engine_settings_schema < body.min_settings_schema {
        return Err(DefinitionPackageError::refuse("definition-package-engine-too-old"));
    }
    Ok(body)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SCHEMA: i64 = 53;
    const MAX: usize = 1 << 20;

    fn key(seed: u8) -> DefinitionSigningKey {
        DefinitionSigningKey::from_seeds(&[seed; 32], &[seed.wrapping_add(100); 32])
    }
    fn body() -> DefinitionPackageBody {
        let plan = r#"{"version":1,"objective":"o","assumptions":[],"questions":[],"tasks":[]}"#;
        DefinitionPackageBody {
            brief: "brief".into(),
            brief_sha256: definition_plan_sha256("brief"),
            format_version: DEFINITION_PACKAGE_FORMAT,
            method: "ks-work".into(),
            method_sha256: "m".into(),
            min_settings_schema: SCHEMA,
            need: String::new(),
            origin: DefinitionOrigin {
                approved_at: "2026-12-08T18:00:00Z".into(),
                preparation: "p-1".into(),
                revision: 3,
                root: "root-definition".into(),
            },
            plan: plan.into(),
            plan_sha256: definition_plan_sha256(plan),
            title: "Titre".into(),
        }
    }
    fn open(raw: &[u8], k: &DefinitionSigningKey) -> Result<DefinitionPackageBody, &'static str> {
        open_definition_package(raw, &k.verifying_key(), SCHEMA, MAX).map_err(|e| e.code())
    }
    /// Rewrite one envelope through a JSON value, keeping every other byte's meaning.
    fn tamper(raw: &[u8], edit: impl FnOnce(&mut serde_json::Value)) -> Vec<u8> {
        let mut v: serde_json::Value = serde_json::from_slice(raw).unwrap();
        edit(&mut v);
        serde_json::to_vec(&v).unwrap()
    }

    #[test]
    fn sealed_package_opens_to_the_same_body_and_is_deterministic() {
        let k = key(7);
        let raw = seal_definition_package(&body(), &k).unwrap();
        assert_eq!(raw, seal_definition_package(&body(), &k).unwrap());
        let envelope: serde_json::Value = serde_json::from_slice(&raw).unwrap();
        let length = |field: &str| URL_SAFE_NO_PAD.decode(envelope[field].as_str().unwrap()).unwrap().len();
        // Ed25519 (64 bytes) and ML-DSA-65 (3309 bytes, FIPS 204).
        assert_eq!((length("signature_ed25519"), length("signature_ml_dsa")), (64, 3309));
        assert_eq!(open(&raw, &k).unwrap(), body());
    }

    #[test]
    fn plan_digest_is_the_engine_plan_hash() {
        // Same construction as the plan document digest recorded at conversion.
        assert_eq!(
            definition_plan_sha256("abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn another_key_is_not_pinned() {
        let raw = seal_definition_package(&body(), &key(7)).unwrap();
        assert_eq!(open(&raw, &key(8)), Err("definition-package-key-not-pinned"));
    }

    #[test]
    fn declared_pinned_key_with_foreign_signature_is_invalid() {
        let pinned = key(7);
        let forged = seal_definition_package(&body(), &key(8)).unwrap();
        let id = definition_key_id(&pinned.verifying_key());
        let raw = tamper(&forged, |v| v["key_id"] = id.into());
        assert_eq!(open(&raw, &pinned), Err("definition-package-signature-invalid"));
    }

    #[test]
    fn any_signed_field_change_invalidates_the_signature() {
        let k = key(7);
        let raw = seal_definition_package(&body(), &k).unwrap();
        let edits: [fn(&mut serde_json::Value); 4] = [
            |v| v["body"]["method"] = "ks-product".into(),
            |v| v["body"]["origin"]["revision"] = 4.into(),
            |v| v["body"]["min_settings_schema"] = 1.into(),
            |v| {
                let plan = "{}";
                v["body"]["plan"] = plan.into();
                v["body"]["plan_sha256"] = definition_plan_sha256(plan).into();
            },
        ];
        for edit in edits {
            assert_eq!(open(&tamper(&raw, edit), &k), Err("definition-package-signature-invalid"));
        }
    }

    #[test]
    fn malformed_signature_text_is_invalid() {
        let k = key(7);
        let raw = seal_definition_package(&body(), &k).unwrap();
        for field in ["signature_ed25519", "signature_ml_dsa"] {
            for bad in ["", "not base64 !", "AAAA"] {
                let altered = tamper(&raw, |v| v[field] = bad.into());
                assert_eq!(open(&altered, &k), Err("definition-package-signature-invalid"), "{field} {bad:?}");
            }
        }
    }

    #[test]
    fn unsupported_format_refuses_on_both_sides() {
        let k = key(7);
        let mut b = body();
        b.format_version = 2;
        assert_eq!(seal_definition_package(&b, &k).unwrap_err().code(), "definition-package-format-unsupported");
        let raw = seal_definition_package(&body(), &k).unwrap();
        let altered = tamper(&raw, |v| v["body"]["format_version"] = 2.into());
        assert_eq!(open(&altered, &k), Err("definition-package-format-unsupported"));
    }

    #[test]
    fn engine_older_than_the_package_refuses_and_equal_or_newer_opens() {
        let k = key(7);
        let raw = seal_definition_package(&body(), &k).unwrap();
        let pinned = k.verifying_key();
        let at = |schema| open_definition_package(&raw, &pinned, schema, MAX).map(|_| ()).map_err(|e| e.code());
        assert_eq!(at(SCHEMA - 1), Err("definition-package-engine-too-old"));
        assert_eq!(at(SCHEMA), Ok(()));
        assert_eq!(at(SCHEMA + 1), Ok(()));
    }

    #[test]
    fn seal_refuses_a_digest_that_does_not_match_the_plan() {
        let mut b = body();
        b.plan_sha256 = definition_plan_sha256("other");
        assert_eq!(seal_definition_package(&b, &key(7)).unwrap_err().code(), "definition-package-plan-hash-mismatch");
        let mut b = body();
        b.brief_sha256 = definition_plan_sha256("other");
        assert_eq!(seal_definition_package(&b, &key(7)).unwrap_err().code(), "definition-package-plan-hash-mismatch");
    }

    #[test]
    fn seal_refuses_empty_or_nonpositive_fields() {
        let cases: [fn(&mut DefinitionPackageBody); 10] = [
            |b| b.method.clear(),
            |b| b.method_sha256.clear(),
            |b| b.title.clear(),
            |b| { b.brief.clear(); b.brief_sha256 = definition_plan_sha256(""); },
            |b| { b.plan.clear(); b.plan_sha256 = definition_plan_sha256(""); },
            |b| b.origin.root.clear(),
            |b| b.origin.preparation.clear(),
            |b| b.origin.approved_at.clear(),
            |b| b.origin.revision = 0,
            |b| b.min_settings_schema = 0,
        ];
        for case in cases {
            let mut b = body();
            case(&mut b);
            assert_eq!(seal_definition_package(&b, &key(7)).unwrap_err().code(), "definition-package-field-invalid");
        }
    }

    #[test]
    fn oversized_input_refuses_before_decoding() {
        let k = key(7);
        let raw = seal_definition_package(&body(), &k).unwrap();
        let pinned = k.verifying_key();
        let got = open_definition_package(&raw, &pinned, SCHEMA, raw.len() - 1).unwrap_err();
        assert_eq!(got.code(), "definition-package-size");
        assert!(open_definition_package(&raw, &pinned, SCHEMA, raw.len()).is_ok());
    }

    #[test]
    fn unknown_duplicate_missing_or_trailing_content_is_an_encoding_refusal() {
        let k = key(7);
        let raw = seal_definition_package(&body(), &k).unwrap();
        let text = String::from_utf8(raw.clone()).unwrap();
        let unknown = tamper(&raw, |v| v["extra"] = 1.into());
        let nested = tamper(&raw, |v| v["body"]["extra"] = 1.into());
        let missing = tamper(&raw, |v| { v.as_object_mut().unwrap().remove("key_id"); });
        // A package without one of the two signatures is not a package.
        let classical_only = tamper(&raw, |v| { v.as_object_mut().unwrap().remove("signature_ml_dsa"); });
        let post_quantum_only = tamper(&raw, |v| { v.as_object_mut().unwrap().remove("signature_ed25519"); });
        let duplicate = text.replacen("{\"algorithm\":", "{\"key_id\":\"x\",\"algorithm\":", 1).into_bytes();
        assert_ne!(duplicate, raw, "the duplicate fixture must differ from the witness");
        let trailing = format!("{text} x").into_bytes();
        for bad in [unknown, nested, missing, classical_only, post_quantum_only, duplicate, trailing, b"".to_vec(), b"[]".to_vec()] {
            let e = open_definition_package(&bad, &k.verifying_key(), SCHEMA, MAX).unwrap_err();
            assert_eq!(e.code(), "definition-package-encoding");
        }
        let e = open_definition_package(b"{", &k.verifying_key(), SCHEMA, MAX).unwrap_err();
        assert!(e.source().is_some(), "decoder cause must be retained");
    }

    #[test]
    fn only_the_published_byte_representation_opens() {
        let k = key(7);
        let raw = seal_definition_package(&body(), &k).unwrap();
        let text = String::from_utf8(raw.clone()).unwrap();
        let v: serde_json::Value = serde_json::from_slice(&raw).unwrap();
        // Same value, other bytes: leading space, pretty form, positional array.
        let spaced = format!(" {text}").into_bytes();
        let pretty = serde_json::to_vec_pretty(&v).unwrap();
        let array = serde_json::to_vec(&serde_json::json!([v["algorithm"], v["body"], v["key_id"], v["signature_ed25519"], v["signature_ml_dsa"]])).unwrap();
        for other in [spaced, pretty, array] {
            assert_ne!(other, raw);
            assert_eq!(open(&other, &k), Err("definition-package-encoding"));
        }
    }

    #[test]
    fn each_signature_alone_is_insufficient() {
        // Same body, two publishers sharing exactly one half of their key.
        let pinned = DefinitionSigningKey::from_seeds(&[7; 32], &[107; 32]);
        let same_classical = DefinitionSigningKey::from_seeds(&[7; 32], &[108; 32]);
        let same_post_quantum = DefinitionSigningKey::from_seeds(&[8; 32], &[107; 32]);
        let good = seal_definition_package(&body(), &pinned).unwrap();
        assert_eq!(open(&good, &pinned).unwrap(), body());
        let id = definition_key_id(&pinned.verifying_key());
        for forger in [same_classical, same_post_quantum] {
            let forged = seal_definition_package(&body(), &forger).unwrap();
            // One of its two signatures verifies under the pinned key.
            let raw = tamper(&forged, |v| v["key_id"] = id.clone().into());
            assert_eq!(open(&raw, &pinned), Err("definition-package-signature-invalid"));
        }
        // Swapping in a valid signature from another package fails as well.
        let mut other = body();
        other.title = "Autre".into();
        let other = seal_definition_package(&other, &pinned).unwrap();
        let other: serde_json::Value = serde_json::from_slice(&other).unwrap();
        for field in ["signature_ed25519", "signature_ml_dsa"] {
            let raw = tamper(&good, |v| v[field] = other[field].clone());
            assert_eq!(open(&raw, &pinned), Err("definition-package-signature-invalid"), "{field}");
        }
    }

    #[test]
    fn no_other_algorithm_label_is_read() {
        let k = key(7);
        let raw = seal_definition_package(&body(), &k).unwrap();
        for label in ["ed25519", "ml-dsa-65", "ml-dsa-65+ed25519", "rsa", ""] {
            let altered = tamper(&raw, |v| v["algorithm"] = label.into());
            assert_eq!(open(&altered, &k), Err("definition-package-algorithm-unsupported"), "{label:?}");
        }
    }

    #[test]
    fn publication_key_bytes_round_trip_and_a_classical_key_alone_is_refused() {
        let public = key(7).verifying_key();
        let bytes = public.to_bytes();
        // Ed25519 (32 bytes) followed by ML-DSA-65 (1952 bytes, FIPS 204).
        assert_eq!(bytes.len(), 32 + 1952);
        assert_eq!(DefinitionVerifyingKey::from_bytes(&bytes).unwrap(), public);
        let weak = [vec![0u8; 32], bytes[32..].to_vec()].concat();
        for bad in [&bytes[..32], &bytes[..bytes.len() - 1], &[bytes.as_slice(), &[0]].concat()[..], &bytes[32..], &weak[..], &[][..]] {
            assert_eq!(DefinitionVerifyingKey::from_bytes(bad).unwrap_err().code(), "definition-package-key-invalid");
        }
    }

    #[test]
    fn error_text_is_only_the_stable_code() {
        let e = open_definition_package(b"{", &key(7).verifying_key(), SCHEMA, MAX).unwrap_err();
        assert_eq!(e.to_string(), e.code());
    }
}
