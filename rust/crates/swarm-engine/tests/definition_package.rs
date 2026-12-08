//! Signed definition package between two owned fixture Roots: publish from a
//! validated preparation in one, import into the other. No mission, provider,
//! live datastore or real publication key is involved.
use swarm_engine::{
    definition_body_from_preparation, engine_settings_schema_max, seal_definition_package,
    DefinitionPackageBody, DefinitionSigningKey, DefinitionVerifyingKey, Preparation, RootStore,
    SystemEnvironment,
};

const MAX: usize = 1 << 20;

fn key(seed: u8) -> DefinitionSigningKey {
    DefinitionSigningKey::from_seeds(&[seed; 32], &[seed.wrapping_add(100); 32])
}
fn command(root: &RootStore, value: serde_json::Value) -> Preparation {
    root.preparation_command(&serde_json::to_vec(&value).unwrap(), &mut SystemEnvironment, None).unwrap().value
}
/// Walk the public commands to a ready plan, as an operator would.
fn ready(root: &RootStore) -> Preparation {
    let mut p = command(root, serde_json::json!({"version":1,"action":"create","event_id":"def-create","expected_revision":0,"title":"Lot fictif","text":"need"}));
    p = command(root, serde_json::json!({"version":1,"action":"save","preparation_id":p.id,"event_id":"def-brief","expected_revision":p.revision,"document":"brief","text":"brief"}));
    p = command(root, serde_json::json!({"version":1,"action":"adopt-brief","preparation_id":p.id,"event_id":"def-adopt","expected_revision":p.revision,"sha256":p.documents.as_ref().unwrap()["brief"].sha256}));
    let plan = serde_json::json!({"version":1,"objective":"Fixture plan","assumptions":[],"questions":[],"tasks":[{"id":"t1","title":"Task","role":"worker","scope":"scope","deliverable":"delivery","depends":[],"criteria":["proof"],"proof":"evidence","entry":"entry","validation":"validation","delivery":"delivery","stop":"stop","max_attempts":1,"max_tool_calls":1}]});
    p = command(root, serde_json::json!({"version":1,"action":"save","preparation_id":p.id,"event_id":"def-plan","expected_revision":p.revision,"document":"plan","text":plan.to_string()}));
    command(root, serde_json::json!({"version":1,"action":"validate-plan","preparation_id":p.id,"event_id":"def-valid","expected_revision":p.revision,"sha256":p.documents.as_ref().unwrap()["plan"].sha256}))
}
fn count(path: &std::path::Path, table: &str) -> i64 {
    let db = rusqlite::Connection::open(path.join(".swarm/state.db")).unwrap();
    db.query_row(&format!("SELECT count(*) FROM {table}"), [], |row| row.get(0)).unwrap()
}
fn body(p: &Preparation) -> DefinitionPackageBody {
    definition_body_from_preparation(p, "root-definition", "2026-12-08T18:00:00Z", engine_settings_schema_max()).unwrap()
}

#[test]
fn package_published_from_one_root_imports_as_a_ready_plan_in_another() {
    let definition_path = swarm_engine::fixture_root("swarm-defpkg-def-");
    let execution_path = swarm_engine::fixture_root("swarm-defpkg-exec-");
    let definition = RootStore::initialize(&definition_path, &mut SystemEnvironment).unwrap();
    let execution = RootStore::initialize(&execution_path, &mut SystemEnvironment).unwrap();
    let source = ready(&definition);
    assert!(source.plan_ready);
    let publisher = key(7);
    let pinned = publisher.verifying_key();
    let raw = seal_definition_package(&body(&source), &publisher).unwrap();
    let definition_rows = (count(&definition_path, "preparation_documents"), count(&definition_path, "preparation_commands"));

    // Valid witness first.
    let imported = execution.import_definition_package(&raw, &pinned, MAX, &mut SystemEnvironment, None).unwrap();
    assert!(imported.plan_ready);
    let verdict = imported.verdict.as_deref().unwrap();
    let source_verdict = source.verdict.as_deref().unwrap();
    assert_eq!((&verdict.plan_hash, &verdict.brief_hash, &verdict.method_hash), (&source_verdict.plan_hash, &source_verdict.brief_hash, &source_verdict.method_hash));
    assert_eq!(imported.title, "Lot fictif");
    assert_eq!(imported.method, source.method);
    let documents = imported.documents.as_ref().unwrap();
    let source_documents = source.documents.as_ref().unwrap();
    for kind in ["besoin", "brief", "plan"] {
        assert_eq!(documents[kind].text, source_documents[kind].text, "{kind}");
    }
    // A ready plan only: nothing converted, nothing released, no Work bound.
    assert!(imported.conversion.is_none());
    assert!(imported.work_id.is_empty());
    assert_eq!(execution.preparation_show(&imported.id, None).unwrap().value, imported);
    // The definition Root was not touched by the import.
    assert_eq!((count(&definition_path, "preparation_documents"), count(&definition_path, "preparation_commands")), definition_rows);

    // The same package again is the same preparation, with no new row.
    let rows = (count(&execution_path, "preparation_documents"), count(&execution_path, "preparation_commands"));
    let again = execution.import_definition_package(&raw, &pinned, MAX, &mut SystemEnvironment, None).unwrap();
    assert_eq!(again.id, imported.id);
    assert_eq!(again.verdict, imported.verdict);
    assert_eq!((count(&execution_path, "preparation_documents"), count(&execution_path, "preparation_commands")), rows);
    assert_eq!(execution.preparation_list(None).unwrap().value.preparations.len(), 1);

    definition.close().unwrap();
    execution.close().unwrap();
    std::fs::remove_dir_all(definition_path).unwrap();
    std::fs::remove_dir_all(execution_path).unwrap();
}

#[test]
fn refused_packages_leave_the_execution_root_empty() {
    let definition_path = swarm_engine::fixture_root("swarm-defpkg-def-");
    let execution_path = swarm_engine::fixture_root("swarm-defpkg-exec-");
    let definition = RootStore::initialize(&definition_path, &mut SystemEnvironment).unwrap();
    let execution = RootStore::initialize(&execution_path, &mut SystemEnvironment).unwrap();
    let source = ready(&definition);
    let publisher = key(7);
    let pinned = publisher.verifying_key();
    let good = seal_definition_package(&body(&source), &publisher).unwrap();
    let import = |raw: &[u8], key: &DefinitionVerifyingKey, max: usize| {
        execution.import_definition_package(raw, key, max, &mut SystemEnvironment, None).map(|p| p.id).map_err(|e| (e.code(), e.step()))
    };

    // Each defect is derived from the valid package above.
    assert_eq!(import(&good, &key(8).verifying_key(), MAX), Err(("definition-package-key-not-pinned", None)));
    assert_eq!(import(&good, &pinned, good.len() - 1), Err(("definition-package-size", None)));
    let mut altered: serde_json::Value = serde_json::from_slice(&good).unwrap();
    altered["body"]["title"] = "Autre".into();
    assert_eq!(import(&serde_json::to_vec(&altered).unwrap(), &pinned, MAX), Err(("definition-package-signature-invalid", None)));
    let mut newer = body(&source);
    newer.min_settings_schema = engine_settings_schema_max() + 1;
    assert_eq!(import(&seal_definition_package(&newer, &publisher).unwrap(), &pinned, MAX), Err(("definition-package-engine-too-old", None)));
    // Correctly signed, but this Root does not hold the same method sources.
    let mut other_method = body(&source);
    other_method.method_sha256 = "0".repeat(64);
    assert_eq!(import(&seal_definition_package(&other_method, &publisher).unwrap(), &pinned, MAX), Err(("definition-package-method-mismatch", None)));
    let mut unknown_method = body(&source);
    unknown_method.method = "no-such-method".into();
    assert_eq!(import(&seal_definition_package(&unknown_method, &publisher).unwrap(), &pinned, MAX), Err(("definition-package-method-mismatch", None)));

    assert!(execution.preparation_list(None).unwrap().value.preparations.is_empty());
    assert_eq!(count(&execution_path, "preparation_commands"), 0);
    // The valid witness still imports after every refusal.
    assert!(import(&good, &pinned, MAX).is_ok());

    definition.close().unwrap();
    execution.close().unwrap();
    std::fs::remove_dir_all(definition_path).unwrap();
    std::fs::remove_dir_all(execution_path).unwrap();
}

#[test]
fn a_plan_this_root_refuses_stops_at_validation_and_grants_nothing() {
    let definition_path = swarm_engine::fixture_root("swarm-defpkg-def-");
    let execution_path = swarm_engine::fixture_root("swarm-defpkg-exec-");
    let definition = RootStore::initialize(&definition_path, &mut SystemEnvironment).unwrap();
    let execution = RootStore::initialize(&execution_path, &mut SystemEnvironment).unwrap();
    let source = ready(&definition);
    // Signed by the pinned key, yet not a plan the execution Root accepts.
    let mut invalid = body(&source);
    invalid.plan = "{}".into();
    invalid.plan_sha256 = swarm_engine::definition_plan_sha256(&invalid.plan);
    let publisher = key(7);
    let raw = seal_definition_package(&invalid, &publisher).unwrap();
    let error = execution.import_definition_package(&raw, &publisher.verifying_key(), MAX, &mut SystemEnvironment, None).unwrap_err();
    assert_eq!(error.step(), Some("validate-plan"));
    assert_eq!(error.code(), "preparation-invalid-plan");
    let listed = execution.preparation_list(None).unwrap().value.preparations;
    assert_eq!(listed.len(), 1, "the earlier commands stay recorded as a draft");
    assert!(!listed[0].plan_ready);
    assert!(listed[0].verdict.is_none());
    assert!(listed[0].conversion.is_none());

    definition.close().unwrap();
    execution.close().unwrap();
    std::fs::remove_dir_all(definition_path).unwrap();
    std::fs::remove_dir_all(execution_path).unwrap();
}

#[test]
fn a_preparation_without_a_current_verdict_is_not_publishable() {
    let path = swarm_engine::fixture_root("swarm-defpkg-def-");
    let root = RootStore::initialize(&path, &mut SystemEnvironment).unwrap();
    let ready = ready(&root);
    // Editing the plan after validation drops the verdict.
    let edited = command(&root, serde_json::json!({"version":1,"action":"save","preparation_id":ready.id,"event_id":"def-edit","expected_revision":ready.revision,"document":"plan","text":"{}"}));
    assert!(edited.verdict.is_none());
    let error = definition_body_from_preparation(&edited, "root-definition", "2026-12-08T18:00:00Z", engine_settings_schema_max()).unwrap_err();
    assert_eq!(error.code(), "definition-package-preparation-not-ready");
    root.close().unwrap();
    std::fs::remove_dir_all(path).unwrap();
}

/// Save the publication key through the settings journal, as the Admin would.
fn pin(root: &RootStore, key: &str, event: &str) {
    let current = root.settings().unwrap();
    let mut values = current.values.clone();
    values.definition_publication_public_key = Some(key.into());
    let mut change = swarm_engine::EngineSettingsChange {
        schema_version: values.schema_version(),
        event_id: event.into(),
        expected_revision: current.revision,
        values,
        reason: "Definition publication key fixture".into(),
        preview_token: String::new(),
    };
    change.preview_token = root.preview_settings(&change).unwrap().preview_token;
    root.apply_settings(&change, &mut SystemEnvironment).unwrap();
}

#[test]
fn import_uses_only_the_key_pinned_in_this_roots_settings() {
    use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
    let definition_path = swarm_engine::fixture_root("swarm-defpkg-def-");
    let execution_path = swarm_engine::fixture_root("swarm-defpkg-exec-");
    let definition = RootStore::initialize(&definition_path, &mut SystemEnvironment).unwrap();
    let execution = RootStore::initialize(&execution_path, &mut SystemEnvironment).unwrap();
    let publisher = key(7);
    let raw = seal_definition_package(&body(&ready(&definition)), &publisher).unwrap();
    let import = || {
        execution.import_pinned_definition_package(&raw, MAX, &mut SystemEnvironment, None).map(|p| p.plan_ready).map_err(|e| e.code())
    };

    // Installation default: no key pinned, nothing can be imported.
    assert_eq!(import(), Err("definition-package-key-not-configured"));
    // Another publisher's key is pinned: this package is not accepted.
    pin(&execution, &URL_SAFE_NO_PAD.encode(key(8).verifying_key().to_bytes()), "pin-other");
    assert_eq!(import(), Err("definition-package-key-not-pinned"));
    assert!(execution.preparation_list(None).unwrap().value.preparations.is_empty());
    // The publisher's key is pinned: the same bytes import.
    pin(&execution, &URL_SAFE_NO_PAD.encode(publisher.verifying_key().to_bytes()), "pin-publisher");
    assert_eq!(import(), Ok(true));
    // The pin is removed: even an already imported package refuses again.
    pin(&execution, "", "pin-removed");
    assert_eq!(import(), Err("definition-package-key-not-configured"));

    definition.close().unwrap();
    execution.close().unwrap();
    std::fs::remove_dir_all(definition_path).unwrap();
    std::fs::remove_dir_all(execution_path).unwrap();
}
