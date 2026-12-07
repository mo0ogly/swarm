//! Lot 50 (Q05): `prepare dialogue-diagnostics` behind the dialogue reader
//! control. The delivered-shape binary is run as a separate process for each
//! reader, because the reader credential is read from `SWARM_TRUST_TOKEN`.
//!
//! The classified-dialogue fixture mirrors the engine suite
//! `swarm-engine/tests/preparation_dialogue_readers.rs` (BF-16a): explicit
//! trust identities, one BLP policy, attributed sources, one admission and an
//! admitted turn. No provider is contacted; the Root lives under the
//! repository fixture area, never `/tmp`.
#![cfg(target_os = "linux")]
use rusqlite::{params, Connection};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::Write,
    os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt},
    path::{Path, PathBuf},
    process::{Command, Output},
};
use swarm_engine::{
    EngineSettingsChange, EngineSettingsValues, RootStore, SettingCount, SupervisorIdentity,
    SystemEnvironment,
};

/// Stable failure code recorded for the admitted turn. It is private to the
/// dialogue: neither a refusal nor the counter summary may repeat it.
const PRIVATE_FAILURE: &str = "lot50-private-turn-failure";
/// Private need text of the preparation; never part of the diagnostics.
const PRIVATE_NEED: &str = "Lot50 private fixture need";

/// Apply a complete explicit settings change through preview and CAS.
fn settings(root: &RootStore, change: impl FnOnce(&mut EngineSettingsValues)) {
    let doc = root.settings().unwrap();
    let mut values = doc.values;
    change(&mut values);
    let mut request = EngineSettingsChange {
        schema_version: values.schema_version(),
        event_id: format!("settings-{}", doc.revision.0),
        expected_revision: doc.revision,
        values,
        reason: "Owned inert dialogue-diagnostics fixture".into(),
        preview_token: String::new(),
    };
    request.preview_token = root.preview_settings(&request).unwrap().preview_token;
    root.apply_settings(&request, &mut SystemEnvironment).unwrap();
}

/// Run one trust operation as the principal owning `token`; a refusal here is
/// a fixture construction failure.
fn trust(root: &RootStore, operation: &str, body: Value, token: &str) -> Value {
    let raw = serde_json::to_vec(&body).unwrap();
    let reply = root
        .trust_as_principal(operation, &raw, token)
        .unwrap_or_else(|error| panic!("fixture trust call {operation} refused: {error}"));
    serde_json::from_slice(&reply.bytes).unwrap()
}

/// Build a Root holding one preparation whose only turn is admitted with a
/// `secret` classification and ended as failed. Identities: `sender` is
/// cleared, `reader` authenticates but holds no clearance. Returns the Root
/// path and the preparation id, with the Root closed.
fn classified_failed_dialogue() -> (PathBuf, String) {
    let base = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../.swarm-fixtures");
    fs::create_dir_all(&base).unwrap();
    let path = base.join(format!(
        "lot50-dialogue-diagnostics-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    fs::DirBuilder::new().mode(0o700).create(&path).unwrap();
    let mut marker = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path.join("fixture-birth.json"))
        .unwrap();
    marker
        .write_all(
            &serde_json::to_vec(&json!({"root":path,"owner":"lot50-dialogue-diagnostics","fixture":true,"live":false}))
                .unwrap(),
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
        fs::set_permissions(path.join(".swarm").join(file), fs::Permissions::from_mode(0o600)).unwrap();
    }
    let created = root
        .preparation_command(
            &serde_json::to_vec(&json!({"version":1,"action":"create","event_id":"create","expected_revision":0,"text":PRIVATE_NEED})).unwrap(),
            &mut SystemEnvironment,
            None,
        )
        .unwrap()
        .value;
    let preparation = root
        .preparation_command(
            &serde_json::to_vec(&json!({
                "version":1,"action":"budget","event_id":"budget","preparation_id":created.id,
                "expected_revision":created.revision,
                "budget":{"limit_usd":10,"reserve_per_launch_usd":0.5,"estimate_source":"Owned fixture","reference_date":"2026-10-27"}
            }))
            .unwrap(),
            &mut SystemEnvironment,
            None,
        )
        .unwrap()
        .value;
    trust(&root, "config-apply", json!({"schema_version":1,"event_id":"init","expected_revision":0,"reason":"owned fixture",
        "policy":{"mandate_ttl_seconds":3600,"unknown_reconcile_seconds":0,"evidence_retention_days":365,"require_separation":true},
        "identities":[{"subject":"admin","integrity":3,"roles":["admin"],"token":"fixture-admin-token"},
        {"subject":"sender","integrity":1,"roles":["requester"],"token":"fixture-sender-token"},
        {"subject":"reader","integrity":1,"roles":["requester"],"token":"fixture-reader-token"}]}), "");
    trust(&root, "blp-policy-apply", json!({"schema_version":1,"event_id":"policy","expected_revision":0,
        "expected_trust_revision":1,"reason":"explicit fixture policy",
        "policy":{"schema_version":1,"levels":[{"id":"public","name_fr":"Public","name_en":"Public"},{"id":"secret","name_fr":"Secret","name_en":"Secret"}],
        "compartments":["a","b"],"clearances":{"admin":{"level":"secret","compartments":["a","b"]},"sender":{"level":"secret","compartments":["a","b"]}}}}),
        "fixture-admin-token");
    let capability = root.preparation_call_capabilities().unwrap();
    let provider = capability.providers.iter().find(|p| p.name == "api-local").unwrap();
    let intent = json!({"version":1,"preparation_id":preparation.id,"expected_revision":preparation.revision,
        "event_id":"intent","provider":"api-local","capability_hash":provider.digest,"message":"Owned fixture"});
    let attribute = |index: usize| json!({"schema_version":1,"event_id":format!("input-{index}"),
        "expected_revision":1,"expected_trust_revision":1,"intent":intent,"source_index":index,
        "classification":{"level":"secret","compartments":["a","b"]},"reason":"explicit source decision"});
    let first = trust(&root, "blp-preparation-input-attribute", attribute(0), "fixture-admin-token");
    for index in 1..first["source_count"].as_u64().unwrap() as usize {
        // Sources already covered by an earlier attribution refuse with a
        // typed conflict; only those two codes are tolerated here.
        let raw = serde_json::to_vec(&attribute(index)).unwrap();
        if let Err(error) = root.trust_as_principal("blp-preparation-input-attribute", &raw, "fixture-admin-token") {
            let text = format!("{error}:{:?}", std::error::Error::source(&error).map(ToString::to_string));
            assert!(
                text.contains("blp-attribution-conflict") || text.contains("blp-preparation-attribute-invalid"),
                "unexpected attribution failure: {text}"
            );
        }
    }
    let admitted = trust(&root, "blp-preparation-admit", json!({"schema_version":1,"event_id":"admission","expected_revision":1,
        "expected_trust_revision":1,"intent":intent}), "fixture-sender-token");
    assert_eq!(admitted["principal"], "sender");
    let turn = root
        .preparation_send(&serde_json::to_vec(&intent).unwrap(), &mut SystemEnvironment, Some("fixture-sender-token"))
        .unwrap();
    // Explicit fixture injection of this test's kernel identity as the owned
    // worker of the turn; not production enrollment evidence.
    let db = Connection::open(path.join(".swarm/state.db")).unwrap();
    let raw: Vec<u8> = db
        .query_row("SELECT CAST(body AS BLOB) FROM preparation_turns WHERE id=?", [&turn.id], |r| r.get(0))
        .unwrap();
    let mut body: Value = serde_json::from_slice(&raw).unwrap();
    let own = SupervisorIdentity::current().unwrap();
    body["supervisor_pid"] = own.pid().into();
    body["supervisor_stamp"] = own.process_stamp().into();
    body["host"] = own.host().into();
    let worker_token = format!("{:x}", Sha256::digest(body["_native"]["nonce"].as_str().unwrap().as_bytes()));
    db.execute("UPDATE preparation_turns SET body=? WHERE id=?", params![serde_json::to_vec(&body).unwrap(), turn.id])
        .unwrap();
    drop(db);
    root.preparation_worker_claim(&turn.id, &worker_token).unwrap();
    root.preparation_worker_finish(&turn.id, None, None, PRIVATE_FAILURE, &mut SystemEnvironment)
        .unwrap();
    root.close().unwrap();
    (path, preparation.id)
}

/// Select the binary under test. By default the Cargo-built binary of this
/// workspace. When the test environment designates a delivered binary with
/// `SWARM_PAEA_DELIVERED_BIN` (same convention as the delivered settlement
/// suite), that exact file is used and its SHA-256 must equal the mandatory
/// `SWARM_PAEA_DELIVERED_BIN_SHA256` at every spawn; the witness line is
/// printed. Test-environment selection only: it does not establish how that
/// file was built nor that it is the installed one.
fn binary() -> Command {
    match std::env::var_os("SWARM_PAEA_DELIVERED_BIN") {
        None => Command::new(env!("CARGO_BIN_EXE_swarm-rust")),
        Some(path) => {
            let expected = std::env::var("SWARM_PAEA_DELIVERED_BIN_SHA256")
                .expect("SWARM_PAEA_DELIVERED_BIN_SHA256 must accompany SWARM_PAEA_DELIVERED_BIN");
            let actual = format!("{:x}", Sha256::digest(fs::read(&path).expect("designated delivered binary readable")));
            assert_eq!(actual, expected, "designated delivered binary hash mismatch: {path:?}");
            println!("delivered-binary-witness path={} sha256={actual}", path.to_string_lossy());
            Command::new(path)
        }
    }
}

/// Run the CLI read as one reader. `token` None is a bare session: the
/// variable is removed, never inherited from the test environment.
fn diagnostics(root: &Path, id: &str, token: Option<&str>, json: bool) -> Output {
    let mut command = binary();
    command.args(["prepare", "dialogue-diagnostics", id, "--root"]).arg(root);
    if json {
        command.arg("--json");
    }
    command.env("LANG", "en_US.UTF-8").env_remove("SWARM_TRUST_TOKEN");
    if let Some(token) = token {
        command.env("SWARM_TRUST_TOKEN", token);
    }
    command.output().unwrap()
}

/// Assert a refused read: failure exit, no stdout byte, the expected typed
/// cause on stderr and nothing of the dialogue or of the credential.
fn assert_refused(output: &Output, cause: &str, token: Option<&str>) {
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert_ne!(output.status.code(), Some(0), "refused read exited 0: {stderr}");
    assert!(output.stdout.is_empty(), "refused read wrote stdout: {:?}", String::from_utf8_lossy(&output.stdout));
    assert!(stderr.contains(cause), "expected {cause} in: {stderr}");
    for private in [PRIVATE_FAILURE, PRIVATE_NEED, "failed", "interrupted"] {
        assert!(!stderr.contains(private), "refusal disclosed {private:?}: {stderr}");
    }
    if let Some(token) = token {
        assert!(!stderr.contains(token), "refusal repeated the reader credential");
    }
}

/// A classified dialogue is counted only for a cleared reader. A bare session,
/// an unknown credential and an authenticated reader without clearance are
/// each refused before any counter is produced: stdout stays empty, so even
/// the number of failed turns is not disclosed. The cleared reader then gets
/// exactly the counters (one failed turn) and none of the turn content. The
/// database bytes are identical before and after all five reads.
///
/// Scope: fixture Root built by this workspace's engine, read by the binary
/// selected by `binary()`; the worker identity of the turn is injected by the
/// fixture. This is not a qualification of an installed instance.
#[test]
fn classified_dialogue_counters_require_a_cleared_reader() {
    let (root, id) = classified_failed_dialogue();
    let database = root.join(".swarm/state.db");
    let before = fs::read(&database).unwrap();

    assert_refused(&diagnostics(&root, &id, None, true), "blp-dialogue-authentication-required", None);
    assert_refused(&diagnostics(&root, &id, Some("lot50-no-such-token"), true), "authorization_required", Some("lot50-no-such-token"));
    assert_refused(&diagnostics(&root, &id, Some("fixture-reader-token"), true), "blp-dialogue-access-denied", Some("fixture-reader-token"));
    assert_eq!(fs::read(&database).unwrap(), before, "a refused read changed the database");

    let cleared = diagnostics(&root, &id, Some("fixture-sender-token"), true);
    assert_eq!(cleared.status.code(), Some(0), "{}", String::from_utf8_lossy(&cleared.stderr));
    assert!(cleared.stderr.is_empty());
    assert_eq!(
        serde_json::from_slice::<Value>(&cleared.stdout).unwrap(),
        json!({"schema_version":1,"failed":1,"interrupted":0})
    );
    let text = diagnostics(&root, &id, Some("fixture-sender-token"), false);
    assert_eq!(text.status.code(), Some(0));
    let line = String::from_utf8(text.stdout).unwrap();
    assert!(line.contains('1') && line.contains('0') && line.ends_with('\n') && line.lines().count() == 1, "{line}");
    assert!(!line.contains(PRIVATE_FAILURE) && !line.contains(PRIVATE_NEED));
    assert_eq!(fs::read(&database).unwrap(), before, "an authorized read changed the database");

    fs::remove_dir_all(&root).ok();
}
