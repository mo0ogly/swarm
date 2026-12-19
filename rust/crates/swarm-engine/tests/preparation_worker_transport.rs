//! Worker-side last-use transport gate on owned inert installations. No
//! provider should be contacted. A workspace blocker guards the CLI cases.
//! Fixtures live under the protected runner area or configured fixture area (never /tmp) and every
//! refusal asserts the exact typed code.
#![cfg(target_os = "linux")]
use rusqlite::{params, Connection};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::Write,
    os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt},
    path::PathBuf,
};
use swarm_engine::{
    EngineSettingsChange, EngineSettingsValues, Preparation, RootStore, SettingCount,
    SupervisorIdentity, SystemEnvironment,
};

struct Fixture {
    provider: &'static str,
    root: RootStore,
    path: PathBuf,
    db: Connection,
    preparation: Preparation,
}

impl Fixture {
    /// Initialize a real Root in the protected runner area or configured fixture area, enable the
    /// preparation call, publish an owned inert provider pair and create one
    /// preparation with an explicit finite budget envelope.
    fn new(label: &str) -> Self {
        // The external runner checks the mount and holds it through child exit.
        // Never create a missing supplied area or fall back on invalid input.
        let base = match std::env::var_os("SWARM_PROTECTED_FIXTURE_AREA") {
            Some(path) => {
                let area = PathBuf::from(path);
                assert!(area.is_absolute() && area.is_dir());
                assert_eq!(area.canonicalize().unwrap(), area);
                area
            }
            None => swarm_engine::fixture_area(),
        };
        let path = base.join(format!(
            "blp-worker-gate-{label}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::DirBuilder::new().mode(0o700).create(&path).unwrap();
        let mut marker = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(path.join("fixture-birth.json"))
            .unwrap();
        marker.write_all(
            serde_json::to_vec(&json!({"root":path,"owner":"blp-worker-gate-integration","fixture":true,"live":false}))
                .unwrap()
                .as_slice(),
        )
        .unwrap();
        marker.sync_all().unwrap();
        drop(marker);
        let root = RootStore::initialize(&path, &mut SystemEnvironment).unwrap();
        settings(&root, |s| {
            s.preparation_write_enabled = Some(SettingCount(1));
            s.preparation_call_enabled = Some(SettingCount(1));
        });
        fs::write(
            path.join(".swarm/providers.json"),
            br#"{"schema_version":1,"providers":{}}"#,
        )
        .unwrap();
        fs::write(
            path.join(".swarm/ai-connections.json"),
            br#"{"local":{"id":"local","label":"Owned fixture","base_url":"https://example.invalid/v1","model":"fixed-model","key":"PRIVATE_FIXTURE_KEY","disabled":false}}"#,
        )
        .unwrap();
        for file in ["providers.json", "ai-connections.json"] {
            std::fs::set_permissions(
                path.join(".swarm").join(file),
                std::fs::Permissions::from_mode(0o600),
            )
            .unwrap();
        }
        let p = root
            .preparation_command(
                br#"{"version":1,"action":"create","event_id":"create","expected_revision":0,"text":"Fixture need"}"#,
                &mut SystemEnvironment,
                None,
            )
            .unwrap()
            .value;
        let preparation = root
            .preparation_command(
                &serde_json::to_vec(&json!({
                    "version":1,"action":"budget","event_id":"budget","preparation_id":p.id,
                    "expected_revision":p.revision,
                    "budget":{"limit_usd":10,"reserve_per_launch_usd":0.5,"estimate_source":"Owned fixture","reference_date":"2026-10-27"}
                }))
                .unwrap(),
                &mut SystemEnvironment,
                None,
            )
            .unwrap()
            .value;
        let db = Connection::open(path.join(".swarm/state.db")).unwrap();
        Self { root, path, db, preparation, provider: "api-local" }
    }

    /// Bind a fresh explicit send intent to the current saved capability.
    fn request(&self, event: &str) -> Value {
        let cap = self.root.preparation_call_capabilities().unwrap();
        let provider = cap.providers.iter().find(|p| p.name == self.provider).unwrap();
        json!({"version":1,"preparation_id":self.preparation.id,"expected_revision":self.preparation.revision,
            "event_id":event,"provider":self.provider,"capability_hash":provider.digest,"message":"Owned fixture"})
    }

    /// Register this test's actual kernel identity in synthetic private data.
    /// This is an explicit fixture injection, not production enrollment evidence.
    fn register(&self, id: &str) -> String {
        let raw: Vec<u8> = self
            .db
            .query_row(
                "SELECT CAST(body AS BLOB) FROM preparation_turns WHERE id=?",
                [id],
                |r| r.get(0),
            )
            .unwrap();
        let mut v: Value = serde_json::from_slice(&raw).unwrap();
        let own = SupervisorIdentity::current().unwrap();
        v["supervisor_pid"] = own.pid().into();
        v["supervisor_stamp"] = own.process_stamp().into();
        v["host"] = own.host().into();
        let token = format!(
            "{:x}",
            Sha256::digest(v["_native"]["nonce"].as_str().unwrap().as_bytes())
        );
        self.db
            .execute(
                "UPDATE preparation_turns SET body=? WHERE id=?",
                params![serde_json::to_vec(&v).unwrap(), id],
            )
            .unwrap();
        token
    }

    /// Return the actual API prompt from the owned worker's claim without sending it.
    fn claim_prompt(&self, id: &str, token: &str) -> String {
        match self.root.preparation_worker_claim(id, token).unwrap() {
            swarm_engine::PreparationWorkerRequest::Api(request) => request.prompt,
            swarm_engine::PreparationWorkerRequest::Cli(_) => panic!("expected API fixture"),
        }
    }

    /// Current trust revision of this Root's saved state.
    fn trust_revision(&self) -> i64 {
        serde_json::from_slice::<Value>(&self.root.trust("show", b"", "").unwrap().bytes)
            .unwrap()["revision"]
            .as_i64()
            .unwrap()
    }

    /// Close the Root while retaining the attributed fixture for later proof.
    fn close(self) {
        self.root.close().unwrap();
    }
}

/// Apply a complete explicit settings change through preview and CAS.
fn settings(root: &RootStore, change: impl FnOnce(&mut EngineSettingsValues)) {
    let doc = root.settings().unwrap();
    let mut values = doc.values;
    change(&mut values);
    let mut r = EngineSettingsChange {
        schema_version: values.schema_version(),
        event_id: format!("settings-{}", doc.revision.0),
        expected_revision: doc.revision,
        values,
        reason: "Owned inert worker-gate fixture".into(),
        preview_token: String::new(),
    };
    r.preview_token = root.preview_settings(&r).unwrap().preview_token;
    root.apply_settings(&r, &mut SystemEnvironment).unwrap();
}

fn call(root: &RootStore, op: &str, body: Value, token: &str) -> Result<Value, swarm_engine::RootStoreError> {
    let raw = serde_json::to_vec(&body).unwrap();
    match root.trust_as_principal(op, &raw, token) {
        Ok(r) => Ok(serde_json::from_slice(&r.bytes).unwrap()),
        Err(e) => { eprintln!("CALL {op} REFUSED: {e}"); Err(e) }
    }
}

/// Flatten an error chain to a searchable string of typed codes.
fn codes(error: swarm_engine::RootStoreError) -> String {
    let mut out = error.to_string();
    let mut source = std::error::Error::source(&error);
    while let Some(e) = source {
        out.push_str(&format!(":{e}"));
        source = e.source();
    }
    out
}

/// Bootstrap the shared fixture trust state: two identities, one explicit BLP
/// policy (no quarantine) and every source attributed for the prepared intent.
fn bootstrap(f: &Fixture) -> Value {
    call(&f.root, "config-apply", json!({"schema_version":1,"event_id":"init","expected_revision":0,"reason":"owned fixture",
        "policy":{"mandate_ttl_seconds":3600,"unknown_reconcile_seconds":0,"evidence_retention_days":365,"require_separation":true},
        "identities":[{"subject":"admin","integrity":3,"roles":["admin"],"token":"fixture-admin-token"},
        {"subject":"sender","integrity":1,"roles":["requester"],"token":"fixture-sender-token"},
        {"subject":"reader","integrity":1,"roles":["requester"],"token":"fixture-reader-token"}]}), "").unwrap();
    call(&f.root, "blp-policy-apply", json!({"schema_version":1,"event_id":"policy","expected_revision":0,
        "expected_trust_revision":1,"reason":"explicit fixture policy",
        "policy":{"schema_version":1,"levels":[{"id":"public","name_fr":"Public","name_en":"Public"},{"id":"secret","name_fr":"Secret","name_en":"Secret"}],
        "compartments":["a","b"],"clearances":{"admin":{"level":"secret","compartments":["a","b"]},"sender":{"level":"secret","compartments":["a","b"]}}}}),
        "fixture-admin-token").unwrap();
    let intent = f.request("intent");
    let admission = json!({"schema_version":1,"event_id":"admission","expected_revision":1,
        "expected_trust_revision":1,"intent":intent});
    let attribute = |index: usize, event: &str| json!({"schema_version":1,"event_id":event,
        "expected_revision":1,"expected_trust_revision":1,"intent":intent,"source_index":index,
        "classification":{"level":"secret","compartments":["a","b"]},"reason":"explicit source decision"});
    let first = call(&f.root, "blp-preparation-input-attribute", attribute(0, "input-0"), "fixture-admin-token").unwrap();
    let count = first["source_count"].as_u64().unwrap() as usize;
    for index in 1..count {
        // Distinct event ids per slice; exact duplicates retain the producer's
        // attribution conflict, but this fixture attributes every distinct slice.
        if let Err(e) = call(&f.root, "blp-preparation-input-attribute", attribute(index, &format!("input-{index}")), "fixture-admin-token") {
            let text = codes(e);
            assert!(text.contains("blp-attribution-conflict") || text.contains("blp-preparation-attribute-invalid"),
                "unexpected attribution failure: {text}");
        }
    }
    let result = call(&f.root, "blp-preparation-admit", admission, "fixture-sender-token").unwrap();
    assert_eq!(result["principal"], "sender");
    result
}

/// Attribute the exact destination (admin echo of the resolved observable
/// account/endpoint) and return the producer reply.
fn attribute_destination(f: &Fixture, event: &str) -> Value {
    call(&f.root, "blp-preparation-destination-attribute", json!({
        "schema_version":1,"event_id":event,"expected_revision":1,"expected_trust_revision":f.trust_revision(),
        "connection":"api-local","classification":{"level":"secret","compartments":["a","b"]},
        "expected_base_url":"https://example.invalid/v1","expected_model":"fixed-model",
        "reason":"explicit destination decision"}), "fixture-admin-token").unwrap()
}

/// Complete one unclassified synthetic turn without transport, leaving a real
/// change in the history assembled by a later capture of the same intent.
fn finish_legacy_turn(f: &Fixture) {
    // Zero-admission turn: event `legacy-event` has NO matching receipt. Send
    // and claim exactly like the real worker journey; the gate must return
    // Ok immediately.
    let unbound = serde_json::to_vec(&f.request("legacy-event")).unwrap();
    let legacy = f.root.preparation_send(&unbound, &mut SystemEnvironment, None).unwrap();
    let legacy_token = f.register(&legacy.id);
    let prompt = f.claim_prompt(&legacy.id, &legacy_token);
    let before = read_reservations(&f.path);
    assert_eq!(
        f.root
            .preparation_worker_transport_gate(&legacy.id, &legacy_token, "https://example.invalid/v1", "fixed-model", &prompt)
            .unwrap(),
        (),
        "zero matching admissions keeps the legacy path exactly Ok"
    );
    assert_eq!(
        read_reservations(&f.path),
        before,
        "the zero-admission fast path must not reserve anything"
    );
    // An unsupported reserved entry must not produce an empty legacy scan.
    let bad = f.path.join(".swarm").join("blp-admission-malformed.receipt");
    drop(fs::OpenOptions::new().write(true).create_new(true).mode(0o600).open(&bad).unwrap());
    let gate = || f.root.preparation_worker_transport_gate(
        &legacy.id, &legacy_token, "https://example.invalid/v1", "fixed-model", &prompt,
    );
    assert!(matches!(gate(), Err(swarm_engine::RootStoreError::Refused("blp-admission-record-invalid"))));
    assert_eq!(read_reservations(&f.path), before);
    fs::remove_file(bad).unwrap();
    gate().unwrap();
    assert_eq!(read_reservations(&f.path), before);
    // End the legacy turn without inventing usage; only one active turn per
    // preparation is allowed.
    f.root
        .preparation_worker_finish(&legacy.id, None, None, "fixture-no-contact", &mut SystemEnvironment)
        .unwrap();
}

/// The worker-side gate reuses the shared admission/destination decision for the
/// turn it owns. A new event with protected history needs its own admission.
/// The legacy zero-admission path still passes with no protected history (straight
/// Ok); an admitted but unattributed destination refuses; a tampered token
/// refuses custody; a matching attribution authorizes with nothing reserved.
#[test]
fn worker_gate_refuses_unauthorized_and_passes_bound_sends() {
    let f = Fixture::new("decision");
    // Trust bootstrap and admission FIRST: capture_in_tx refuses a second
    // capture while any active turn exists, so the admission capsule and its
    // input attributions must be recorded before either turn is sent. The
    // admission intent names event `intent`; request_hash is canonical over
    // the full send struct INCLUDING event_id, so only a turn sent with the
    // SAME event id matches the receipt.
    let admitted = bootstrap(&f);
    let before = read_reservations(&f.path);
    let id = admitted["admission_id"].as_str().unwrap();
    let dir = f.path.join(".swarm");
    let receipt = dir.join(format!("blp-admission-{}.receipt", id.strip_prefix("ba-").unwrap()));
    let companion = dir.join(format!("bf25-original-{id}.receipt"));
    let original = std::fs::read(&companion).unwrap();
    let recorded = std::fs::read(&receipt).unwrap();
    let retry = |intent: Value| call(&f.root, "blp-preparation-admit", json!({
        "schema_version":1,"event_id":"admission","expected_revision":1,
        "expected_trust_revision":1,"intent":intent
    }), "fixture-sender-token");
    assert_eq!(retry(f.request("intent")).unwrap(), admitted);
    std::fs::write(&companion, b"broken frame").unwrap();
    assert!(retry(f.request("intent")).is_err());
    assert_eq!(std::fs::read(&companion).unwrap(), b"broken frame");
    assert_eq!(std::fs::read(&receipt).unwrap(), recorded);
    std::fs::write(&companion, &original).unwrap();
    assert_eq!(retry(f.request("intent")).unwrap(), admitted);
    // Simulate interruption between the two create-only publications.
    std::fs::rename(&receipt, dir.join("held-admission")).unwrap();
    let incomplete = serde_json::to_vec(&f.request("intent")).unwrap();
    assert!(matches!(
        f.root.preparation_send(&incomplete, &mut SystemEnvironment, Some("fixture-sender-token")),
        Err(swarm_engine::RootStoreError::Refused("blp-admission-recovery-required"))
    ));
    assert_eq!(read_reservations(&f.path), before);
    assert!(matches!(
        retry(f.request("another-intent")),
        Err(swarm_engine::RootStoreError::Refused("blp-admission-event-conflict"))
    ));
    assert!(!receipt.exists());
    assert_eq!(std::fs::read(&companion).unwrap(), original);
    assert_eq!(retry(f.request("intent")).unwrap(), admitted);
    assert_eq!(std::fs::read(&receipt).unwrap(), recorded);
    assert_eq!(std::fs::read(&companion).unwrap(), original);
    assert_eq!(read_reservations(&f.path), before);
    // Admitted turn: SAME event id as the admission (`intent`), so the receipt
    // matches (preparation_id, provider, request_hash) exactly.
    let bound = serde_json::to_vec(&f.request("intent")).unwrap();
    let turn = f.root.preparation_send(&bound, &mut SystemEnvironment, Some("fixture-sender-token")).unwrap();
    let token = f.register(&turn.id);
    let prompt = f.claim_prompt(&turn.id, &token);
    // Exercise source integrity after the real producer writes the turn and
    // the worker claims its prompt. The private row supplies only the selector
    // and byte interval, which are checked against the actual claimed copy.
    let raw: Vec<u8> = f.db.query_row(
        "SELECT CAST(body AS BLOB) FROM preparation_turns WHERE id=?",
        [&turn.id], |row| row.get(0),
    ).unwrap();
    let row: Value = serde_json::from_slice(&raw).unwrap();
    let parts = row["_native"]["prompt_provenance"]["parts"].as_array().unwrap();
    let engine_index = parts.iter().position(|p| p["origin"]["kind"] == "engine_instructions").unwrap();
    let engine_slice = &parts[engine_index];
    let start = engine_slice["start"].as_u64().unwrap() as usize;
    let end = engine_slice["end"].as_u64().unwrap() as usize;
    let expected_digest = format!("{:x}", Sha256::digest(prompt[start..end].as_bytes()));
    let observed = call(&f.root, "blp-preparation-check", json!({
        "schema_version":1,"expected_revision":1,"preparation_id":turn.preparation_id,
        "turn_id":turn.id,"engine_source_index":engine_index,
    }), "fixture-sender-token").unwrap();
    assert_eq!(observed["engine_source_integrity"]["sha256"], expected_digest);
    assert_eq!(observed["engine_source_integrity"]["source_revision"], turn.revision.to_string());
    // Wrong custody token: registration identity, never a BLP code.
    let err = codes(
        f.root
            .preparation_worker_transport_gate(&turn.id, "0".repeat(64).as_str(), "https://example.invalid/v1", "fixed-model", &prompt)
            .unwrap_err(),
    );
    assert!(err.contains("preparation-worker-registration-mismatch"), "{err}");
    // Admitted but destination not yet attributed: typed fail-closed refusal.
    let err = codes(
        f.root
            .preparation_worker_transport_gate(&turn.id, &token, "https://example.invalid/v1", "fixed-model", &prompt)
            .unwrap_err(),
    );
    assert!(err.contains("blp-destination-not-attributed"), "{err}");
    // Admin attributes the exact observable destination; a wrong echo refuses.
    let bad_echo = json!({
        "schema_version":1,"event_id":"dest-bad-echo","expected_revision":1,"expected_trust_revision":f.trust_revision(),
        "connection":"api-local","classification":{"level":"secret","compartments":["a","b"]},
        "expected_base_url":"https://attacker.invalid/v1","expected_model":"fixed-model",
        "reason":"explicit destination decision"});
    let err = codes(call(&f.root, "blp-preparation-destination-attribute", bad_echo, "fixture-admin-token").unwrap_err());
    assert!(err.contains("blp-destination-echo-mismatch"), "{err}");
    attribute_destination(&f, "dest-bind");
    // Matching attribution: the gate authorizes the exact observable endpoint
    // the worker will dial. A different base_url/model than the dialled one
    // must refuse (the worker's actual endpoint is the gate's input).
    let err = codes(
        f.root
            .preparation_worker_transport_gate(&turn.id, &token, "https://attacker.invalid/v1", "fixed-model", &prompt)
            .unwrap_err(),
    );
    assert!(err.contains("blp-destination-echo-mismatch"), "{err}");
    let err = codes(
        f.root
            .preparation_worker_transport_gate(&turn.id, &token, "https://example.invalid/v1", "other-model", &prompt)
            .unwrap_err(),
    );
    assert!(err.contains("blp-destination-echo-mismatch"), "{err}");
    let changed_prompt = format!("{prompt} ");
    let err = codes(f.root.preparation_worker_transport_gate(
        &turn.id, &token, "https://example.invalid/v1", "fixed-model", &changed_prompt,
    ).unwrap_err());
    assert!(err.contains("preparation-transport-prompt-mismatch"), "{err}");
    // Gate passes: the actual worker endpoint matches the attributed one.
    f.root
        .preparation_worker_transport_gate(&turn.id, &token, "https://example.invalid/v1", "fixed-model", &prompt)
        .unwrap();
    // Fault injection in the isolated fixture only. Keep the same policy,
    // revision, clearance, capture and destination to isolate sender currency.
    let trust = f.path.join(".swarm/trust-actions.json");
    let original = std::fs::read(&trust).unwrap();
    let gate = || f.root.preparation_worker_transport_gate(
        &turn.id, &token, "https://example.invalid/v1", "fixed-model", &prompt,
    );
    gate().unwrap();
    // Hide the pair only in the owned fixture, then recheck the native worker
    // and the public reader with the publication event still retained.
    let hidden_receipt = dir.join("fixture-hidden-receipt");
    let hidden_companion = dir.join("fixture-hidden-companion");
    let receipt_bytes = fs::read(&receipt).unwrap();
    let companion_bytes = fs::read(&companion).unwrap();
    fs::rename(&receipt, &hidden_receipt).unwrap();
    fs::rename(&companion, &hidden_companion).unwrap();
    let worker_outcome = gate().map(|_| "accepted".to_owned()).unwrap_or_else(codes);
    let reader_outcome = f.root.preparation_dialogue(&f.preparation.id, None)
        .map(|_| "accepted".to_owned()).unwrap_or_else(codes);
    fs::rename(&hidden_receipt, &receipt).unwrap();
    fs::rename(&hidden_companion, &companion).unwrap();
    assert_eq!(fs::read(&receipt).unwrap(), receipt_bytes);
    assert_eq!(fs::read(&companion).unwrap(), companion_bytes);
    println!("DOUBLE_LOSS_WORKER {worker_outcome}");
    println!("DOUBLE_LOSS_READER {reader_outcome}");
    assert!(worker_outcome.contains("blp-admission-recovery-required")
        && reader_outcome.contains("blp-admission-recovery-required"),
        "retained publication must prevent historical fallback");
    gate().unwrap();
    // Even the bound HTTP witness cannot authorize a different transport.
    let blocker = f.path.join("preparation-cli");
    fs::write(&blocker, b"no helper").unwrap();
    let cli = || f.root.preparation_worker_run_cli(&turn.id, &token);
    assert!(matches!(cli(), Err(swarm_engine::RootStoreError::Refused(
        "blp-cli-destination-unverified"
    ))));
    // Keep prompt, principal and receipt fixed. A valid legacy envelope
    // without provenance must not authorize this classified v3 turn.
    let saved: Vec<u8> = f.db.query_row(
        "SELECT CAST(body AS BLOB) FROM preparation_turns WHERE id=?",
        [&turn.id], |row| row.get(0),
    ).unwrap();
    let mut downgraded: Value = serde_json::from_slice(&saved).unwrap();
    let native = downgraded["_native"].as_object_mut().unwrap();
    assert_eq!(native["version"], json!(3));
    assert!(native.remove("prompt_provenance").is_some());
    native.insert("version".into(), json!(1));
    let replace_body = |bytes: &[u8]| assert_eq!(f.db.execute(
        "UPDATE preparation_turns SET body=? WHERE id=?", params![bytes, &turn.id],
    ).unwrap(), 1);
    replace_body(&serde_json::to_vec(&downgraded).unwrap());
    let refused = gate();
    replace_body(&saved);
    assert!(matches!(refused, Err(swarm_engine::RootStoreError::Refused(
        "blp-preparation-provenance-required"
    ))));
    gate().unwrap();
    let pending = dir.join("interrupted-admission");
    std::fs::rename(&receipt, &pending).unwrap();
    let refused = gate();
    std::fs::rename(&pending, &receipt).unwrap();
    assert!(matches!(refused, Err(swarm_engine::RootStoreError::Refused(
        "blp-admission-recovery-required"
    ))));
    gate().unwrap();
    for field in ["disabled", "subject"] {
        let mut changed: Value = serde_json::from_slice(&original).unwrap();
        let sender = changed["identities"].as_array_mut().unwrap().iter_mut()
            .find(|id| id["subject"] == "sender").unwrap();
        sender[field] = if field == "disabled" { json!(true) } else { json!("different-sender") };
        std::fs::write(&trust, serde_json::to_vec(&changed).unwrap()).unwrap();
        let refused = gate();
        let cli_refused = cli();
        std::fs::write(&trust, &original).unwrap();
        assert!(codes(refused.unwrap_err()).contains("blp-access-denied"));
        assert!(matches!(cli_refused, Err(swarm_engine::RootStoreError::Refused("blp-access-denied"))));
        assert!(matches!(cli(), Err(swarm_engine::RootStoreError::Refused(
            "blp-cli-destination-unverified"
        ))));
        gate().unwrap();
    }
    // No reservation was created by any gate observation: exactly the rows
    // the classified turn wrote, never a gate row.
    assert_eq!(
        read_reservations(&f.path),
        before + 1,
        "the gate never reserves"
    );
    let mut environment = SystemEnvironment;
    f.root
        .preparation_worker_finish(&turn.id, None, None, "fixture-no-contact", &mut environment)
        .unwrap();

    // Same preparation and attributed endpoint, new intent without its own
    // admission. Only the prior recorded turn matches the protected receipt.
    let unadmitted = serde_json::to_vec(&f.request("new-transport")).unwrap();
    let later = f.root.preparation_send(
        &unadmitted, &mut environment, Some("fixture-sender-token"),
    ).unwrap();
    let later_token = f.register(&later.id);
    let later_prompt = f.claim_prompt(&later.id, &later_token);
    let before_gate = read_reservations(&f.path);
    let check = || f.root.preparation_worker_transport_gate(
        &later.id, &later_token, "https://example.invalid/v1", "fixed-model", &later_prompt,
    );
    let Err(swarm_engine::RootStoreError::Refused(code)) = check() else {
        panic!("expected an explicit HTTP refusal for protected history");
    };
    assert_eq!(code, "blp-transport-admission-required");
    fs::rename(&receipt, &pending).unwrap();
    let interrupted = check();
    fs::rename(&pending, &receipt).unwrap();
    assert!(matches!(interrupted, Err(swarm_engine::RootStoreError::Refused(
        "blp-admission-recovery-required"
    ))));
    assert!(matches!(check(), Err(swarm_engine::RootStoreError::Refused(
        "blp-transport-admission-required"
    ))));
    assert_eq!(read_reservations(&f.path), before_gate);
    let refused = f.root.preparation_worker_finish(
        &later.id, None, None, code, &mut environment,
    ).unwrap();
    assert_eq!(refused.status, "failed");
    assert_eq!(refused.error, code);
    assert!(refused.answer.is_none());
    let fixture_path = f.path.clone();
    f.close();
    std::fs::remove_dir_all(&fixture_path).ok();
}

/// Claim a real CLI turn with inert fixture metadata. Missing original,
/// interrupted publication and restored evidence must never reach the
/// workspace. A file blocks directory creation even if the gate regresses.
#[test]
fn worker_cli_refuses_unattributed_destination_before_workspace() {
    let mut f = Fixture::new("cli");
    f.provider = "fixture";
    let executable = f.path.join("claude");
    fs::write(&executable, b"#!/bin/sh\nexit 1\n").unwrap();
    fs::set_permissions(&executable, fs::Permissions::from_mode(0o700)).unwrap();
    let catalogue = json!({"schema_version":1,"providers":{"fixture":{
        "command":executable,"args":["--model","fixture-standard"],
        "model_policy":{"version":1,"billing":"external","work_level":"standard",
            "page_level":"simple","levels":{
                "simple":{"model":"fixture-simple","effort":""},
                "standard":{"model":"fixture-standard","effort":""},
                "exigeant":{"model":"fixture-frontier","effort":""}
            }}
    }}});
    let dir = f.path.join(".swarm");
    fs::write(dir.join("providers.json"), serde_json::to_vec(&catalogue).unwrap()).unwrap();
    settings(&f.root, |s| s.agent_allow_unverified_provider_context = Some(SettingCount(1)));
    let admitted = bootstrap(&f);
    let id = admitted["admission_id"].as_str().unwrap();
    let companion = dir.join(format!("bf25-original-{id}.receipt"));
    let receipt = dir.join(format!("blp-admission-{}.receipt", id.strip_prefix("ba-").unwrap()));
    let bound = serde_json::to_vec(&f.request("intent")).unwrap();
    let turn = f.root.preparation_send(&bound, &mut SystemEnvironment, Some("fixture-sender-token")).unwrap();
    let token = f.register(&turn.id);
    assert!(matches!(f.root.preparation_worker_claim(&turn.id, &token).unwrap(),
        swarm_engine::PreparationWorkerRequest::Cli(_)));
    let before = read_reservations(&f.path);
    let blocker = f.path.join("preparation-cli");
    fs::write(&blocker, b"no helper").unwrap();
    let run = || f.root.preparation_worker_run_cli(&turn.id, &token);
    let denied = || assert!(matches!(run(), Err(swarm_engine::RootStoreError::Refused(
        "blp-cli-destination-unverified"
    ))));
    denied();
    let hidden = dir.join("held-for-recovery");
    for (file, expected) in [
        (&companion, "preparation-original-intent-required"),
        (&receipt, "blp-admission-recovery-required"),
    ] {
        fs::rename(file, &hidden).unwrap();
        let result = run();
        fs::rename(&hidden, file).unwrap();
        assert!(matches!(result, Err(swarm_engine::RootStoreError::Refused(code)) if code == expected));
        denied();
    }
    let held_receipt = dir.join("held-receipt-for-recovery");
    let held_companion = dir.join("held-companion-for-recovery");
    fs::rename(&receipt, &held_receipt).unwrap();
    fs::rename(&companion, &held_companion).unwrap();
    let result = run();
    fs::rename(&held_companion, &companion).unwrap();
    fs::rename(&held_receipt, &receipt).unwrap();
    assert!(matches!(result, Err(swarm_engine::RootStoreError::Refused(
        "blp-admission-recovery-required"
    ))));
    denied();
    assert_eq!(fs::read(&blocker).unwrap(), b"no helper");
    assert_eq!(read_reservations(&f.path), before);
    let Err(swarm_engine::RootStoreError::Refused(code)) = run() else {
        panic!("expected an explicit CLI refusal");
    };
    let failed = f.root.preparation_worker_finish(
        &turn.id, None, None, code, &mut SystemEnvironment,
    ).unwrap();
    assert_eq!(failed.status, "failed");
    assert_eq!(failed.error, "blp-cli-destination-unverified");
    assert!(failed.answer.is_none());
    // Changing only the event cannot declassify the preceding turn.
    let next = serde_json::to_vec(&f.request("next-event")).unwrap();
    let later = f.root.preparation_send(
        &next, &mut SystemEnvironment, Some("fixture-sender-token"),
    ).unwrap();
    let next_token = f.register(&later.id);
    assert!(matches!(f.root.preparation_worker_claim(&later.id, &next_token).unwrap(),
        swarm_engine::PreparationWorkerRequest::Cli(_)));
    let Err(swarm_engine::RootStoreError::Refused(code)) =
        f.root.preparation_worker_run_cli(&later.id, &next_token)
    else {
        panic!("expected refusal for protected history");
    };
    assert_eq!(code, "blp-cli-destination-unverified");
    f.root.preparation_worker_finish(
        &later.id, None, None, code, &mut SystemEnvironment,
    ).unwrap();
    let path = f.path.clone();
    f.close();
    fs::remove_dir_all(path).unwrap();
}

/// Matching request identity is insufficient when the real producer has
/// assembled a different prompt. No provider is started by the fixture.
#[test]
fn worker_gate_refuses_changed_admitted_history() {
    let f = Fixture::new("changed-history");
    let admission = bootstrap(&f);
    attribute_destination(&f, "dest-bind");
    finish_legacy_turn(&f);
    let input = serde_json::to_vec(&f.request("intent")).unwrap();
    let turn = f.root.preparation_send(
        &input, &mut SystemEnvironment, Some("fixture-sender-token"),
    ).unwrap();
    let token = f.register(&turn.id);
    let prompt = f.claim_prompt(&turn.id, &token);
    let actual_digest = format!("{:x}", Sha256::digest(prompt.as_bytes()));
    assert_ne!(admission["prompt_sha256"].as_str().unwrap(), actual_digest);
    let before = read_reservations(&f.path);
    let err = codes(f.root.preparation_worker_transport_gate(
        &turn.id, &token, "https://example.invalid/v1", "fixed-model", &prompt,
    ).unwrap_err());
    assert!(err.contains("blp-transport-source-changed"), "{err}");
    assert_eq!(read_reservations(&f.path), before);
    f.root.preparation_worker_finish(
        &turn.id, None, None, "fixture-no-contact", &mut SystemEnvironment,
    ).unwrap();
    let fixture_path = f.path.clone();
    f.close();
    std::fs::remove_dir_all(&fixture_path).ok();
}

/// Read the reservations count from the fixture database.
fn read_reservations(path: &PathBuf) -> i64 {
    let db = rusqlite::Connection::open_with_flags(
        path.join(".swarm/state.db"),
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .unwrap();
    db.query_row("SELECT count(*) FROM preparation_reservations", [], |r| r.get(0))
        .unwrap()
}
