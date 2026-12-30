//! Explicit v5 hybrid authenticated startup declaration parsing and guarded
//! hybrid signer loading. Strictly distinct from v3 (`open_lifecycle`): no
//! classical 32-byte personal fallback, no journal/service open, no operational
//! PRE-02 governance claim.
use super::super::Error;
use crate::{
    personal,
    protected_signer::{self, ProtectedHybridSigner},
};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use std::{
    fmt,
    path::{Path, PathBuf},
};
use swarm_enrollment_bootstrap::{self as bootstrap, HybridAuthenticatedDocument};
use swarm_enrollment_config::AuthorityPin;
use swarm_enrollment_state::{current, Head};

/// Decode 64 lowercase hex characters into a 32-byte project digest.
fn hex32(value: &str) -> Result<[u8; 32], Error> {
    if value.len() != 64 {
        return Err(Error::Binding);
    }
    let mut out = [0u8; 32];
    for (index, byte) in out.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&value[index * 2..index * 2 + 2], 16).map_err(Error::Project)?;
    }
    Ok(out)
}

/// Decode a canonical Ed25519 + ML-DSA-65 base64url pin into raw bytes.
fn paired_key(value: &str) -> Result<[u8; swarm_hybrid_signature::PUBLIC_KEY_BYTES], Error> {
    URL_SAFE_NO_PAD
        .decode(value)
        .map_err(Error::Key)?
        .try_into()
        .map_err(|_| Error::Binding)
}

/// Independently validated startup inputs parsed from a closed v5 hybrid
/// declaration. Private fields prevent unchecked mutation; Debug redacts all
/// keys, digests, paths and identity material. Never implies live authority.
pub struct HybridStartupInputs {
    expected: personal::Expected,
    personal_authority: current::Authority,
    issuer_authority: current::Authority,
    personal_project: [u8; 32],
    bootstrap_head: current::Head,
    parent_key: [u8; swarm_hybrid_signature::PUBLIC_KEY_BYTES],
    parent_project: [u8; 32],
    parent_head: Head,
    grant_id: String,
    grant_generation: i64,
    business_key: [u8; swarm_hybrid_signature::PUBLIC_KEY_BYTES],
    business_project: [u8; 32],
    business_head: Head,
    service_uid: u32,
    controller_uid: u32,
    personal_journal_path: PathBuf,
    pending_directory: PathBuf,
    parent_journal_path: PathBuf,
}

impl fmt::Debug for HybridStartupInputs {
    /// Fixed redacted representation; omits keys, digests, paths and principals.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("HybridStartupInputs { <private> }")
    }
}

impl HybridStartupInputs {
    /// Validate and resolve a closed v5 declaration into typed startup inputs.
    /// Re-runs canonical v5 validation first so unvalidated in-memory structs
    /// receive the same strict refusals (including typed `HybridPin` causes).
    /// Pure: no IO, no key loading, no journal open, no classical v3 fallback.
    pub fn from_document(d: &HybridAuthenticatedDocument) -> Result<Self, Error> {
        bootstrap::encode_hybrid_authenticated(d).map_err(Error::Bootstrap)?;

        let personal_pin = AuthorityPin::parse(&d.personal.authority_public_key)
            .map_err(|e| Error::Bootstrap(bootstrap::Error::HybridPin(e)))?;
        let issuer_pin = AuthorityPin::parse(&d.personal.issuer_public_key)
            .map_err(|e| Error::Bootstrap(bootstrap::Error::HybridPin(e)))?;
        let personal_authority = current::Authority::new(&personal_pin).map_err(|_| Error::Binding)?;
        let issuer_authority = current::Authority::new(&issuer_pin).map_err(|_| Error::Binding)?;
        let (p_ed, p_ml) = personal_authority
            .public_bytes()
            .split_at(swarm_hybrid_signature::ED25519_PUBLIC_BYTES);
        let (i_ed, i_ml) = issuer_authority
            .public_bytes()
            .split_at(swarm_hybrid_signature::ED25519_PUBLIC_BYTES);
        if p_ed == i_ed || p_ml == i_ml {
            return Err(Error::Binding);
        }

        let personal_project = hex32(&d.personal.project_context_digest)?;
        let parent_project = hex32(&d.enrollment_parent.project_context_digest)?;
        let business_project = hex32(&d.control.project_context_digest)?;
        if personal_project == parent_project
            || personal_project == business_project
            || parent_project == business_project
        {
            return Err(Error::Binding);
        }

        let parent_key = paired_key(&d.enrollment_parent.authority_public_key)?;
        let business_key = paired_key(&d.control.installation.pins.public_key)?;
        let (be, bm) = business_key.split_at(swarm_hybrid_signature::ED25519_PUBLIC_BYTES);
        let (pe, pm) = parent_key.split_at(swarm_hybrid_signature::ED25519_PUBLIC_BYTES);
        if be == pe
            || bm == pm
            || [be, pe].iter().any(|&k| k == p_ed || k == i_ed)
            || [bm, pm].iter().any(|&k| k == p_ml || k == i_ml)
        {
            return Err(Error::Binding);
        }
        let bootstrap_head = d
            .personal
            .bootstrap_head
            .to_current_head()
            .map_err(Error::Bootstrap)?;

        let expected = personal::Expected {
            installation_digest: d.control.installation.pins.installation_digest.clone(),
            principal: d.control.installation.pins.principal.clone(),
            generation: d.personal.generation,
        };

        Ok(Self {
            expected,
            personal_authority,
            issuer_authority,
            personal_project,
            bootstrap_head,
            parent_key,
            parent_project,
            parent_head: d.enrollment_parent.expected_head.clone(),
            grant_id: d.enrollment_parent.grant_id.clone(),
            grant_generation: d.enrollment_parent.grant_generation,
            business_key,
            business_project,
            business_head: d.control.authority_head.clone(),
            service_uid: d.control.installation.service_uid,
            controller_uid: d.control.installation.controller_uid,
            personal_journal_path: PathBuf::from(&d.personal.journal_path),
            pending_directory: PathBuf::from(&d.personal.checkpoint_directory),
            parent_journal_path: PathBuf::from(&d.enrollment_parent.journal_path),
        })
    }

    /// Expected personal bootstrap identity from the pinned v5 installation.
    pub fn expected(&self) -> &personal::Expected {
        &self.expected
    }

    /// Validated full Ed25519+ML-DSA-65 authority for the v2 personal journal.
    pub fn personal_authority(&self) -> &current::Authority {
        &self.personal_authority
    }

    /// Independently pinned detached C07 approval issuer (distinct from journal authority).
    pub fn issuer_authority(&self) -> &current::Authority {
        &self.issuer_authority
    }

    /// 32-byte v2 personal journal project context digest.
    pub fn personal_project(&self) -> [u8; 32] {
        self.personal_project
    }

    /// Independently pinned initial v2 bootstrap head H0 (128-hex SHA3-512).
    pub fn bootstrap_head(&self) -> &current::Head {
        &self.bootstrap_head
    }

    /// Dedicated enrollment-parent paired public key.
    pub fn parent_key(&self) -> [u8; swarm_hybrid_signature::PUBLIC_KEY_BYTES] {
        self.parent_key
    }

    /// Dedicated enrollment-parent 32-byte project digest.
    pub fn parent_project(&self) -> [u8; 32] {
        self.parent_project
    }

    /// Independently pinned expected head of the dedicated enrollment parent.
    pub fn parent_head(&self) -> &Head {
        &self.parent_head
    }

    /// Dedicated grant identifier bound to the C07 enrollment batch.
    pub fn grant_id(&self) -> &str {
        &self.grant_id
    }

    /// Positive enrollment sequence of `grant_id` in the enrollment parent.
    pub fn grant_generation(&self) -> i64 {
        self.grant_generation
    }

    /// Business journal paired public key (for role separation verification).
    pub fn business_key(&self) -> [u8; swarm_hybrid_signature::PUBLIC_KEY_BYTES] {
        self.business_key
    }

    /// Business journal 32-byte project digest.
    pub fn business_project(&self) -> [u8; 32] {
        self.business_project
    }

    /// Independently pinned business authority head.
    pub fn business_head(&self) -> &Head {
        &self.business_head
    }

    /// Declared service UID from the pinned installation.
    pub fn service_uid(&self) -> u32 {
        self.service_uid
    }

    /// Declared controller UID from the pinned installation.
    pub fn controller_uid(&self) -> u32 {
        self.controller_uid
    }

    /// Declared v2 personal WAL path.
    pub fn personal_journal_path(&self) -> &Path {
        &self.personal_journal_path
    }

    /// Declared private `pending-v2` directory path.
    pub fn pending_directory(&self) -> &Path {
        &self.pending_directory
    }

    /// Declared dedicated enrollment-parent journal path.
    pub fn parent_journal_path(&self) -> &Path {
        &self.parent_journal_path
    }
}

/// Owned v5 startup inputs paired with a verified hybrid signing snapshot.
/// Non-Clone and non-Serialize; dropping zeroizes the private signing seeds.
/// Does not open SQLite journals, acquire locks, start a service or grant rights.
pub struct PreparedHybridStartup {
    inputs: HybridStartupInputs,
    signer: ProtectedHybridSigner,
}

impl fmt::Debug for PreparedHybridStartup {
    /// Fixed redacted label only; never prints keys, seeds, paths or digests.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("PreparedHybridStartup { <private> }")
    }
}

impl PreparedHybridStartup {
    /// Borrow the validated v5 declaration inputs.
    pub fn inputs(&self) -> &HybridStartupInputs {
        &self.inputs
    }

    /// Borrow the verified hybrid signing snapshot bound to `personal_authority`.
    pub fn signer(&self) -> &ProtectedHybridSigner {
        &self.signer
    }
}

/// Explicitly load a pinned v5 hybrid declaration (`schema_version = 5`),
/// verify all six non-overlapping private storage roots and three journal files
/// without opening SQLite, then load and pin-bind the two distinct protected
/// hybrid seed files (`ed_seed_path`, `ml_seed_path`) against the declared full
/// Ed25519+ML-DSA-65 `personal.authority_public_key`.
///
/// Never calls v3 `load_authenticated` and never falls back to a classical
/// 32-byte key on refusal. Does not open journals, create checkpoints or start
/// a production service.
pub fn load_hybrid_startup(
    path: &str,
    pin: &str,
    ed_seed_path: &Path,
    ml_seed_path: &Path,
) -> Result<PreparedHybridStartup, Error> {
    let document = bootstrap::load_hybrid_authenticated(path, pin).map_err(Error::Bootstrap)?;
    let inputs = HybridStartupInputs::from_document(&document)?;
    let signer = protected_signer::load_hybrid(
        ed_seed_path,
        ml_seed_path,
        inputs.personal_authority().public_bytes(),
    )
    .map_err(Error::Signing)?;
    Ok(PreparedHybridStartup { inputs, signer })
}

#[cfg(test)]
mod tests {
    use super::*;
    use sha2::{Digest, Sha256};
    use std::os::unix::fs::PermissionsExt;
    use swarm_enrollment_bootstrap::{
        decode_authenticated, decode_hybrid_authenticated, encode_authenticated,
        encode_hybrid_authenticated, AuthenticatedDocument, ControlDocument, Document,
        EnrollmentParentDeclaration, HybridAuthenticatedDocument, HybridHead,
        HybridPersonalDeclaration, PersonalDeclaration,
    };
    use swarm_enrollment_config::{AuthorityPinError, Pins};
    use swarm_hybrid_signature::SigningKey as HybridSigningKey;
    use swarm_identity_contract::{Principal, Scope};

    fn write_0600(path: &Path, bytes: &[u8]) {
        std::fs::write(path, bytes).unwrap();
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600)).unwrap();
    }

    fn mkdir_0700(root: &Path, name: &str) -> PathBuf {
        let p = root.join(name);
        std::fs::create_dir(&p).unwrap();
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o700)).unwrap();
        p
    }

    fn sha256_hex(bytes: &[u8]) -> String {
        format!("{:x}", Sha256::digest(bytes))
    }

    struct Fixture {
        _root: tempfile::TempDir,
        uid: u32,
        decl_path: PathBuf,
        ed_seed_path: PathBuf,
        ml_seed_path: PathBuf,
        wrong_ed_path: PathBuf,
        doc: HybridAuthenticatedDocument,
        v3_doc: AuthenticatedDocument,
    }

    fn setup() -> Fixture {
        let root = tempfile::tempdir().unwrap();
        std::fs::set_permissions(root.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
        let uid = rustix::process::geteuid().as_raw();

        let decl_dir = mkdir_0700(root.path(), "decl");
        let cfg_dir = mkdir_0700(root.path(), "cfg");
        let witness_dir = mkdir_0700(root.path(), "witness");
        let biz_dir = mkdir_0700(root.path(), "business");
        let parent_dir = mkdir_0700(root.path(), "enrollment-parent");
        let pending_dir = mkdir_0700(root.path(), "pending-v2");
        let personal_dir = mkdir_0700(root.path(), "personal-v2");
        let seed_dir = mkdir_0700(root.path(), "seeds");

        let biz_journal = biz_dir.join("business.sqlite");
        let parent_journal = parent_dir.join("parent.sqlite");
        let personal_journal = personal_dir.join("personal.sqlite");
        write_0600(&biz_journal, b"biz-placeholder");
        write_0600(&parent_journal, b"parent-placeholder");
        write_0600(&personal_journal, b"personal-placeholder");

        let ed_seed = [0x11u8; 32];
        let ml_seed = [0x22u8; 32];
        let wrong_ed_seed = [0x33u8; 32];
        let ed_seed_path = seed_dir.join("ed.seed");
        let ml_seed_path = seed_dir.join("ml.seed");
        let wrong_ed_path = seed_dir.join("wrong-ed.seed");
        write_0600(&ed_seed_path, &ed_seed);
        write_0600(&ml_seed_path, &ml_seed);
        write_0600(&wrong_ed_path, &wrong_ed_seed);

        let personal_key = HybridSigningKey::from_seeds(&ed_seed, &ml_seed);
        let issuer_key = HybridSigningKey::from_seeds(&[0x44u8; 32], &[0x55u8; 32]);
        let personal_pub = URL_SAFE_NO_PAD.encode(personal_key.verifying_key().to_bytes());
        let issuer_pub = URL_SAFE_NO_PAD.encode(issuer_key.verifying_key().to_bytes());

        let biz_ed = swarm_hybrid_signature::SigningKey::from_legacy_ed25519_seed(&[0x66u8; 32]);
        let parent_ed = swarm_hybrid_signature::SigningKey::from_legacy_ed25519_seed(&[0x77u8; 32]);
        let biz_pub = URL_SAFE_NO_PAD.encode(biz_ed.verifying_key().to_bytes());
        let parent_pub = URL_SAFE_NO_PAD.encode(parent_ed.verifying_key().to_bytes());

        let installation = Document {
            schema_version: 1,
            pins: Pins {
                installation_digest: "a".repeat(64),
                public_key: biz_pub.clone(),
                principal: Principal {
                    id: "operator-1".into(),
                    kind: "human".into(),
                    issuer: "urn:swarm:test-issuer".into(),
                    subject: "operator-1".into(),
                },
            },
            service_uid: uid,
            controller_uid: uid.saturating_add(1),
            configuration_directory: cfg_dir.to_str().unwrap().into(),
            witness_directory: witness_dir.to_str().unwrap().into(),
        };
        let control = ControlDocument {
            schema_version: 2,
            installation,
            journal_path: biz_journal.to_str().unwrap().into(),
            project_context_digest: "1".repeat(64),
            authority_head: Head {
                sequence: 1,
                digest: "b".repeat(64),
            },
            enrollment_id: "business-grant".into(),
            generation: 1,
            scope: Scope {
                work_id: "work-1".into(),
                plan_version: 1,
                plan_digest: "f".repeat(64),
            },
            trust_configuration_revision: 1,
        };
        let doc = HybridAuthenticatedDocument {
            schema_version: 5,
            control: control.clone(),
            enrollment_parent: EnrollmentParentDeclaration {
                authority_public_key: parent_pub.clone(),
                project_context_digest: "2".repeat(64),
                journal_path: parent_journal.to_str().unwrap().into(),
                grant_id: "enroll-grant".into(),
                grant_generation: 1,
                expected_head: Head {
                    sequence: 1,
                    digest: "c".repeat(64),
                },
            },
            personal: HybridPersonalDeclaration {
                authority_public_key: personal_pub,
                issuer_public_key: issuer_pub,
                project_context_digest: "3".repeat(64),
                journal_path: personal_journal.to_str().unwrap().into(),
                checkpoint_directory: pending_dir.to_str().unwrap().into(),
                generation: 1,
                bootstrap_head: HybridHead {
                    sequence: 1,
                    digest: "d".repeat(128),
                },
            },
        };
        let mut control = control;
        control.installation.pins.public_key =
            URL_SAFE_NO_PAD.encode(&biz_ed.verifying_key().to_bytes()[..32]);
        let parent_pub = URL_SAFE_NO_PAD.encode(&parent_ed.verifying_key().to_bytes()[..32]);
        let v3_doc = AuthenticatedDocument {
            schema_version: 3,
            control,
            personal: PersonalDeclaration {
                authority_public_key: parent_pub,
                project_context_digest: "4".repeat(64),
                journal_path: personal_journal.to_str().unwrap().into(),
                checkpoint_directory: pending_dir.to_str().unwrap().into(),
                generation: 1,
                bootstrap_head: Head {
                    sequence: 1,
                    digest: "e".repeat(64),
                },
            },
        };

        let decl_path = decl_dir.join("hybrid-v5.json");
        Fixture {
            _root: root,
            uid,
            decl_path,
            ed_seed_path,
            ml_seed_path,
            wrong_ed_path,
            doc,
            v3_doc,
        }
    }

    #[test]
    fn v5_hybrid_declaration_strict_separation_and_startup_binding() {
        let fx = setup();
        let raw_v5 = encode_hybrid_authenticated(&fx.doc).unwrap();
        let raw_v3 = encode_authenticated(&fx.v3_doc).unwrap();
        let pin_v5 = sha256_hex(&raw_v5);
        write_0600(&fx.decl_path, &raw_v5);

        // 1. Valid control: v5 loads, checks all 6 roots + 3 journals, and binds hybrid signer.
        let prepared = load_hybrid_startup(
            fx.decl_path.to_str().unwrap(),
            &pin_v5,
            &fx.ed_seed_path,
            &fx.ml_seed_path,
        )
        .unwrap();
        assert_eq!(prepared.inputs().service_uid(), fx.uid);
        assert_eq!(prepared.inputs().controller_uid(), fx.uid.saturating_add(1));
        assert_eq!(prepared.inputs().grant_id(), "enroll-grant");
        assert_eq!(prepared.inputs().grant_generation(), 1);
        assert_eq!(prepared.inputs().bootstrap_head().sequence(), 1);
        assert_eq!(prepared.inputs().bootstrap_head().digest(), "d".repeat(128));
        assert_eq!(
            prepared.signer().signing_key().verifying_key().to_bytes(),
            prepared.inputs().personal_authority().public_bytes()
        );
        // Debug redaction: no path, digest or key leaked.
        let dbg_prepared = format!("{prepared:?}");
        let dbg_inputs = format!("{:?}", prepared.inputs());
        assert!(!dbg_prepared.contains("enroll-grant"));
        assert!(!dbg_inputs.contains("pending-v2"));
        assert!(!dbg_inputs.contains(&"d".repeat(16)));
        let control_key_id = prepared.inputs().personal_authority().key_id().to_owned();
        drop(prepared);

        // 2. Strict v3/v5 cross-rejection: v3 stays intact for v3, refuses v5; v5 refuses v3.
        assert_eq!(decode_authenticated(&raw_v3).unwrap(), fx.v3_doc);
        assert!(decode_authenticated(&raw_v5).is_err());
        assert!(decode_hybrid_authenticated(&raw_v3).is_err());

        let v3_path = fx.decl_path.with_file_name("classical-v3.json");
        let pin_v3 = sha256_hex(&raw_v3);
        write_0600(&v3_path, &raw_v3);
        assert!(matches!(
            load_hybrid_startup(
                v3_path.to_str().unwrap(),
                &pin_v3,
                &fx.ed_seed_path,
                &fx.ml_seed_path,
            ),
            Err(Error::Bootstrap(bootstrap::Error::Frame(_)))
        ));

        // 3. Classical 32-byte key in personal.authority_public_key refuses HybridPin(Length)
        //    and preserves the nested pin code through `Error::contains_code`.
        let mut classical_key_doc = fx.doc.clone();
        classical_key_doc.personal.authority_public_key = URL_SAFE_NO_PAD.encode([9; 32]);
        let pin_err = encode_hybrid_authenticated(&classical_key_doc).unwrap_err();
        assert!(matches!(
            pin_err,
            bootstrap::Error::HybridPin(AuthorityPinError::Length)
        ));
        assert!(pin_err.contains_code("document"));
        assert!(pin_err.contains_code("authority-pin-length"));

        let mut previous = fx.doc.clone();
        previous.schema_version = 4;
        assert!(encode_hybrid_authenticated(&previous).is_err());
        for half in [&[7u8; 32][..], &[8u8; 1952][..]] {
            let mut bad = fx.doc.clone();
            bad.enrollment_parent.authority_public_key = URL_SAFE_NO_PAD.encode(half);
            assert!(HybridStartupInputs::from_document(&bad).is_err());
            bad = fx.doc.clone();
            bad.control.installation.pins.public_key = URL_SAFE_NO_PAD.encode(half);
            assert!(HybridStartupInputs::from_document(&bad).is_err());
        }
        // 3b. Partial Ed25519 or ML-DSA-65 half overlap between personal and issuer refuses
        //     at both bootstrap encode and HybridStartupInputs::from_document.
        let shared_ed_issuer = HybridSigningKey::from_seeds(&[0x11u8; 32], &[0x91u8; 32]);
        let shared_ml_issuer = HybridSigningKey::from_seeds(&[0x92u8; 32], &[0x22u8; 32]);
        for bad_issuer in [shared_ed_issuer, shared_ml_issuer] {
            let mut overlap = fx.doc.clone();
            overlap.personal.issuer_public_key =
                URL_SAFE_NO_PAD.encode(bad_issuer.verifying_key().to_bytes());
            assert!(matches!(
                encode_hybrid_authenticated(&overlap),
                Err(bootstrap::Error::Document)
            ));
            assert!(matches!(
                HybridStartupInputs::from_document(&overlap),
                Err(Error::Bootstrap(bootstrap::Error::Document))
            ));
        }

        // 3c. Personal or issuer Ed25519 half colliding with parent or business key refuses Binding.
        for bad_ed_seed in [[0x66u8; 32], [0x77u8; 32]] {
            let colliding = HybridSigningKey::from_seeds(&bad_ed_seed, &[0x93u8; 32]);
            let mut bad_personal = fx.doc.clone();
            bad_personal.personal.authority_public_key =
                URL_SAFE_NO_PAD.encode(colliding.verifying_key().to_bytes());
            assert!(matches!(
                HybridStartupInputs::from_document(&bad_personal),
                Err(Error::Binding)
            ));
            let mut bad_issuer = fx.doc.clone();
            bad_issuer.personal.issuer_public_key =
                URL_SAFE_NO_PAD.encode(colliding.verifying_key().to_bytes());
            assert!(matches!(
                HybridStartupInputs::from_document(&bad_issuer),
                Err(Error::Binding)
            ));
        }

        // 4. Identical personal & issuer hybrid keys refuse Document.
        let mut same_issuer = fx.doc.clone();
        same_issuer.personal.issuer_public_key = same_issuer.personal.authority_public_key.clone();
        assert!(matches!(
            encode_hybrid_authenticated(&same_issuer),
            Err(bootstrap::Error::Document)
        ));

        // 5. v1 64-hex digest or sequence 0 in bootstrap_head refuses Document.
        let mut v1_head = fx.doc.clone();
        v1_head.personal.bootstrap_head.digest = "d".repeat(64);
        assert!(matches!(
            encode_hybrid_authenticated(&v1_head),
            Err(bootstrap::Error::Document)
        ));
        let mut future_grant = fx.doc.clone();
        future_grant.enrollment_parent.grant_generation = 2;
        assert!(matches!(
            encode_hybrid_authenticated(&future_grant),
            Err(bootstrap::Error::Document)
        ));
        let mut zero_head = fx.doc.clone();
        zero_head.personal.bootstrap_head = HybridHead {
            sequence: 0,
            digest: String::new(),
        };
        assert!(matches!(
            encode_hybrid_authenticated(&zero_head),
            Err(bootstrap::Error::Document)
        ));

        // 6. Colliding project digests across business / enrollment parent / personal refuse.
        let mut dup_proj = fx.doc.clone();
        dup_proj.enrollment_parent.project_context_digest =
            dup_proj.control.project_context_digest.clone();
        assert!(matches!(
            encode_hybrid_authenticated(&dup_proj),
            Err(bootstrap::Error::Document)
        ));
        let mut dup_proj2 = fx.doc.clone();
        dup_proj2.personal.project_context_digest =
            dup_proj2.enrollment_parent.project_context_digest.clone();
        assert!(matches!(
            encode_hybrid_authenticated(&dup_proj2),
            Err(bootstrap::Error::Document)
        ));

        // 7. Overlapping storage roots refuse Document.
        let mut overlap_doc = fx.doc.clone();
        overlap_doc.personal.checkpoint_directory =
            format!("{}/nested", overlap_doc.control.installation.witness_directory);
        assert!(matches!(
            encode_hybrid_authenticated(&overlap_doc),
            Err(bootstrap::Error::Document)
        ));

        // 8. Unknown field & non-canonical whitespace refuse.
        let mut non_canon = raw_v5.clone();
        non_canon.push(b' ');
        assert!(matches!(
            decode_hybrid_authenticated(&non_canon),
            Err(bootstrap::Error::Document)
        ));
        let with_extra = format!(
            r#"{},"extra":1}}"#,
            std::str::from_utf8(&raw_v5[..raw_v5.len() - 1]).unwrap()
        );
        assert!(matches!(
            decode_hybrid_authenticated(with_extra.as_bytes()),
            Err(bootstrap::Error::Frame(_))
        ));

        // 9. Wrong declaration pin refuses Bootstrap(Pin) before touching seed files.
        let wrong_pin = "0".repeat(64);
        assert!(matches!(
            load_hybrid_startup(
                fx.decl_path.to_str().unwrap(),
                &wrong_pin,
                Path::new("/nonexistent/ed.seed"),
                Path::new("/nonexistent/ml.seed"),
            ),
            Err(Error::Bootstrap(bootstrap::Error::Pin))
        ));

        // 10. Wrong seed or aliased seed paths refuse Signing(Binding) / Signing(Path).
        assert!(matches!(
            load_hybrid_startup(
                fx.decl_path.to_str().unwrap(),
                &pin_v5,
                &fx.wrong_ed_path,
                &fx.ml_seed_path,
            ),
            Err(Error::Signing(protected_signer::Error::Binding))
        ));
        assert!(matches!(
            load_hybrid_startup(
                fx.decl_path.to_str().unwrap(),
                &pin_v5,
                &fx.ed_seed_path,
                &fx.ed_seed_path,
            ),
            Err(Error::Signing(protected_signer::Error::Path))
        ));

        // 11. Physical symlink alias between two storage roots refuses Bootstrap(Path/Protected).
        let alias_link = fx._root.path().join("alias-pending");
        std::os::unix::fs::symlink(
            Path::new(&fx.doc.personal.checkpoint_directory),
            &alias_link,
        )
        .unwrap();
        let mut alias_doc = fx.doc.clone();
        alias_doc.personal.checkpoint_directory = alias_link.to_str().unwrap().into();
        let alias_raw = encode_hybrid_authenticated(&alias_doc).unwrap();
        let alias_pin = sha256_hex(&alias_raw);
        let alias_decl = fx.decl_path.with_file_name("alias-v5.json");
        write_0600(&alias_decl, &alias_raw);
        assert!(matches!(
            load_hybrid_startup(
                alias_decl.to_str().unwrap(),
                &alias_pin,
                &fx.ed_seed_path,
                &fx.ml_seed_path,
            ),
            Err(Error::Bootstrap(
                bootstrap::Error::Path | bootstrap::Error::Protected(_)
            ))
        ));

        // 12. Recovery: valid v5 declaration + valid seed pair still succeeds cleanly.
        let recovered = load_hybrid_startup(
            fx.decl_path.to_str().unwrap(),
            &pin_v5,
            &fx.ed_seed_path,
            &fx.ml_seed_path,
        )
        .unwrap();
        assert_eq!(
            recovered.inputs().personal_authority().key_id(),
            control_key_id
        );
        assert_ne!(
            recovered.inputs().personal_authority().key_id(),
            recovered.inputs().issuer_authority().key_id()
        );
    }
}
