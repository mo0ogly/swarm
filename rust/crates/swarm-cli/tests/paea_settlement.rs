//! Two-phase real CLI fixture for the guarded PAEA fictitious settlement call:
//! one actual project Root with a real plan and Trust configuration, one
//! physically separate ledger Root initialized for the fixture's declared
//! project, then the CLI's own preparation event answered by an out-of-band
//! provisioned protected declaration and a private stdin frame. Fictitious
//! SQLite effects only; no protected daemon, real payment, UID separation,
//! human presence or accepted service is claimed.
#![cfg(target_os = "linux")]
#[path = "../../swarm-enrollment-authority/tests/common/authenticated_fixture.rs"]
mod fixture;
use serde_json::{json, Value};
use std::{
    fs,
    io::{BufRead, BufReader, Read, Write},
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};
use swarm_engine::{RootStore, SystemEnvironment};
use swarm_identity_contract::Scope;
use swarm_protection_contract::Proposal;

const PIN: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";

/// Canonical interchange fixture remains declared data, never admission
/// evidence; the same document feeds the ledger initialization and the CLI's
/// `--input` request file.
fn document() -> (Proposal, swarm_protection_contract::AdmissionContext, Vec<u8>) {
    let raw: &[u8] = include_bytes!("../../../../web/paea-examples/v1/payment-document.json");
    let doc = swarm_protection_contract::decode_document(raw).unwrap();
    (doc.proposal, doc.context, raw.to_vec())
}

/// Create one owned native Root; no existing user/project database is opened.
fn root() -> (tempfile::TempDir, RootStore) {
    // The CLI child reads the operator declaration through
    // authenticated_startup::open → open_private_directory, which refuses
    // group/other-writable ancestors (checkout is 775): the private fallback
    // area is required here.
    let dir = tempfile::tempdir_in(swarm_engine::fallback_area()).unwrap();
    fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o700)).unwrap();
    let store = RootStore::initialize(dir.path(), &mut SystemEnvironment).unwrap();
    (dir, store)
}

/// Actual public work.create and persisted plan stamp, no fabricated generation.
fn project() -> (tempfile::TempDir, RootStore, Scope) {
    let (dir, mut store) = root();
    let work = store
        .execute_external(
            "",
            "work.create",
            br#"{"schema_version":1,"event_id":"create","expected_revision":0,"title":"Settlement plan","objective":"Exact fictitious effect","scope":"Fixture","criteria":["No duplicate invoice"]}"#,
            &mut SystemEnvironment,
        )
        .unwrap()
        .result
        .work
        .id;
    let config = json!({
        "schema_version":1,"event_id":"effect-config","expected_revision":0,
        "reason":"Explicit fixture effect role",
        "policy":{"mandate_ttl_seconds":3600,"unknown_reconcile_seconds":0,"evidence_retention_days":365,"require_separation":false},
        "identities":[
            {"subject":"enrolled-effect","integrity":3,"roles":["admin","effect"],"enrollment_principal":{"principal_id":"operator","principal_kind":"human","issuer":"https://fixture.invalid","subject":"stable-person"}},
            {"subject":"requester","token":"fixture-requester-token","integrity":1,"roles":["requester"]},
            {"subject":"approver","token":"fixture-approver-token","integrity":2,"roles":["approver"]}
        ]
    });
    store
        .trust("config-apply", &serde_json::to_vec(&config).unwrap(), "")
        .unwrap_or_else(|e| panic!("explicit fixture config refused: {}", e.code()));
    let fixture_scope = scope(dir.path(), &work);
    (dir, store, fixture_scope)
}

/// Read only a fixture plan, finalizing the independent connection before use.
fn scope(dir: &Path, work: &str) -> Scope {
    let db = rusqlite::Connection::open_with_flags(
        dir.join(".swarm/state.db"),
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .unwrap();
    let version: i64 = db
        .query_row(
            "SELECT projection_version FROM agent_identity_plan_heads WHERE work_id=?",
            [work],
            |r| r.get(0),
        )
        .unwrap();
    let projection = match version {
        1 => swarm_engine::IdentityPlanProjection::V1,
        2 => swarm_engine::IdentityPlanProjection::V2,
        _ => panic!("unknown fixture projection"),
    };
    let stamp = swarm_engine::read_identity_plan_stamp(&db, work, projection).unwrap();
    db.close().unwrap();
    Scope {
        work_id: stamp.work_id,
        plan_version: stamp.generation,
        plan_digest: stamp.digest,
    }
}

/// Read the current Trust revision from the project's own bounded state file.
fn current_trust_revision(root: &Path) -> i64 {
    let state: Value =
        serde_json::from_slice(&fs::read(root.join(".swarm/trust-actions.json")).unwrap())
            .unwrap();
    state["revision"].as_i64().expect("fixture Trust revision")
}

/// Count actual durable ledger effects through a separately opened read-only DB.
fn count(dir: &Path) -> i64 {
    let db = rusqlite::Connection::open_with_flags(
        dir.join(".swarm/state.db"),
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .unwrap();
    let n = db
        .query_row("SELECT count(*) FROM paea_settlement_effects", [], |r| {
            r.get(0)
        })
        .unwrap();
    db.close().unwrap();
    n
}

/// Full owned fixture set for one CLI settlement run: the actual project Root
/// (writable, plan scope read, Trust applied), the physically separate ledger
/// Root initialized for the document's declared project, and the exact request
/// document bytes. All owners must be explicitly closed by the caller.
struct Owned {
    project_dir: tempfile::TempDir,
    project: RootStore,
    ledger_dir: tempfile::TempDir,
    ledger: RootStore,
    trust_revision: i64,
    scope: Scope,
    document: Vec<u8>,
}

fn owned() -> Owned {
    let (project_dir, project, fixture_scope) = project();
    let trust_revision = current_trust_revision(project_dir.path());
    let (ledger_dir, ledger) = root();
    let (proposal, context, raw) = document();
    ledger
        .paea_initialize_settlement(
            &context.project_id,
            &"0b".repeat(32),
            std::slice::from_ref(&proposal),
        )
        .unwrap();
    Owned {
        project_dir,
        project,
        ledger_dir,
        ledger,
        trust_revision,
        scope: fixture_scope,
        document: raw,
    }
}

/// Full two-phase CLI invocation: the prepared event names the exact
/// permission, the fixture mints it into a declaration, then the frame answers
/// with the fixture pin and personal password. `bad_frame` replaces the frame
/// with a wrong header so the refusal happens before any consumption.
fn invoke(owned: &Owned, operation: &str, bad_frame: bool) -> (std::process::ExitStatus, String, String) {
    invoke_between(owned, operation, bad_frame, &|| {})
}

/// Same real two-phase invocation with the provisioning window explicitly
/// open: `between` runs in this test process after the child's public prepared
/// event was read and before the private frame is written, while the child
/// holds its prepared witnesses and no ledger transaction. Returns the exit
/// status, the stdout that follows the prepared event, and stderr. Neither
/// stream may carry the startup password or the declaration pin of this call;
/// an empty first stdout line returns the child's own refusal unchanged.
fn invoke_between(
    owned: &Owned,
    operation: &str,
    bad_frame: bool,
    between: &dyn Fn(),
) -> (std::process::ExitStatus, String, String) {
    let project_dir = owned.project_dir.path();
    let ledger_dir = owned.ledger_dir.path();
    let input = ledger_dir.join("settlement-request.json");
    fs::write(&input, &owned.document).unwrap();
    let declaration_dir = ledger_dir.join("operator-declaration");
    fs::create_dir_all(&declaration_dir).unwrap();
    fs::set_permissions(&declaration_dir, fs::Permissions::from_mode(0o700)).unwrap();
    let declaration = declaration_dir.join("declaration.json");
    let mut child = designated_binary()
        .args([
            "--json",
            "paea",
            "settlement-call",
            operation,
            project_dir.to_str().unwrap(),
            ledger_dir.to_str().unwrap(),
            declaration.to_str().unwrap(),
            "--input",
            input.to_str().unwrap(),
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdout = BufReader::new(child.stdout.take().unwrap());
    let mut first = String::new();
    let read = stdout.read_line(&mut first).unwrap();
    if read == 0 {
        let output = child.wait_with_output().unwrap();
        return (
            output.status,
            String::new(),
            String::from_utf8_lossy(&output.stderr).to_string(),
        );
    }
    let prepared: Value = serde_json::from_str(&first).unwrap();
    assert_eq!(prepared["event"], "paea-settlement-prepared");
    assert_eq!(prepared["service"], "payment.settle");
    assert_eq!(prepared["operation"], operation);
    assert_eq!(prepared["authority"], false);
    assert_eq!(prepared["restart_reusable"], false);
    let permission: swarm_identity_contract::Permission =
        serde_json::from_value(prepared["permission"].clone()).unwrap();
    between();
    let f = fixture::Fixture::build_for_trust(permission, owned.scope.clone(), owned.trust_revision);
    if !bad_frame {
        fs::copy(&f.path, &declaration).unwrap();
        fs::set_permissions(&declaration, fs::Permissions::from_mode(0o600)).unwrap();
    }
    let packet = if bad_frame {
        b"wrong-header\n".to_vec()
    } else {
        let mut packet = format!("swarm-trust-source-v1\n{}\n", f.pin).into_bytes();
        packet.extend_from_slice(b"STARTUP_FIXTURE_PASSWORD");
        packet
    };
    child.stdin.take().unwrap().write_all(&packet).unwrap();
    let mut rest = String::new();
    stdout.read_to_string(&mut rest).unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(!rest.contains("STARTUP_FIXTURE_PASSWORD"));
    assert!(!String::from_utf8_lossy(&output.stderr).contains("STARTUP_FIXTURE_PASSWORD"));
    assert!(!rest.contains(f.pin.as_str()), "stdout carried the declaration pin");
    assert!(
        !String::from_utf8_lossy(&output.stderr).contains(f.pin.as_str()),
        "stderr carried the declaration pin"
    );
    f.close();
    (
        output.status,
        rest,
        String::from_utf8_lossy(&output.stderr).to_string(),
    )
}

/// Real authority consumes one exact commitment through the CLI: the durable
/// ledger effect row is recorded once and no frame secret ever escapes.
#[test]
#[ignore = "requires the retained canonical payment document fixture"]
fn settlement_call_cli_commits_once_and_records_effect() {
    let owned = owned();
    let (status, rest, stderr) = invoke(&owned, "commit", false);
    assert!(status.success(), "stderr: {stderr}");
    let reply: Value = serde_json::from_str(rest.trim()).unwrap();
    assert_eq!(reply["event"], "paea-settlement-result");
    assert_eq!(reply["outcome"], "recorded");
    assert_eq!(reply["replayed"], false);
    assert_eq!(reply["invoice_id"], "invoice-17");
    assert!(reply["intent_id"].as_str().unwrap().len() == 64);
    assert!(reply["action_digest"].as_str().unwrap().len() == 64);
    assert_eq!(count(owned.ledger_dir.path()), 1);
    owned.ledger.close().unwrap();
    owned.project.close().unwrap();
}

/// Reconciliation through the CLI before any commitment reports the explicit
/// negative outcome and publishes no durable effect row.
#[test]
#[ignore = "requires the retained canonical payment document fixture"]
fn settlement_call_cli_reconciles_before_commit_reports_not_committed() {
    let owned = owned();
    let (status, rest, stderr) = invoke(&owned, "reconcile", false);
    assert!(status.success(), "stderr: {stderr}");
    let reply: Value = serde_json::from_str(rest.trim()).unwrap();
    assert_eq!(reply["event"], "paea-settlement-result");
    assert_eq!(reply["outcome"], "reconciled_not_committed");
    assert_eq!(reply["invoice_id"], "invoice-17");
    assert!(reply["intent_id"].as_str().unwrap().len() == 64);
    assert_eq!(count(owned.ledger_dir.path()), 0);
    owned.ledger.close().unwrap();
    owned.project.close().unwrap();
}

/// A wrong frame refuses without any preparation consumption and without any
/// business mutation; the project Trust state is unchanged and the ledger has
/// no effect row.
#[test]
#[ignore = "requires the retained canonical payment document fixture"]
fn settlement_call_cli_refuses_bad_frame_without_consumption() {
    let owned = owned();
    let before = fs::read(owned.project_dir.path().join(".swarm/trust-actions.json")).unwrap();
    let (status, rest, stderr) = invoke(&owned, "commit", true);
    assert!(!status.success());
    assert!(rest.is_empty(), "unexpected stdout: {rest}");
    assert!(
        stderr.contains("paea-settlement-call-frame"),
        "stderr: {stderr}"
    );
    let after = fs::read(owned.project_dir.path().join(".swarm/trust-actions.json")).unwrap();
    assert_eq!(before, after);
    assert_eq!(count(owned.ledger_dir.path()), 0);
    owned.ledger.close().unwrap();
    owned.project.close().unwrap();
}

/// Exercise separated payment approval through the real two-phase public CLI.
/// Fixture identities/keys remain explicit doubles; the durable ledger, Trust
/// producers, child executable, refusal and replay are real isolated operations.
#[test]
fn settlement_call_cli_separated_exact_agreement_and_recovery() {
    let mut owned = owned();
    let view: Value = serde_json::from_slice(&owned.project.trust("show", b"{}", "").unwrap().bytes).unwrap();
    let mut ids = view["identities"].clone();
    for id in ids.as_array_mut().unwrap() {
        if id["enrollment_principal"].is_null() {
            id["token"] = format!("fixture-{}-token", id["subject"].as_str().unwrap()).into();
        }
    }
    ids.as_array_mut().unwrap().push(json!({"subject":"agreement-admin","token":"fixture-admin-token","integrity":3,"roles":["admin"]}));
    let mut policy = view["policy"].clone();
    policy["require_separation"] = true.into();
    let change = json!({"schema_version":1,"event_id":"separated-config","expected_revision":owned.trust_revision,
        "reason":"Public CLI exact separated payment fixture","policy":policy,"identities":ids});
    owned.project.trust("config-apply", &serde_json::to_vec(&change).unwrap(), "").unwrap();
    owned.trust_revision += 1;
    let (proposal, context, _) = document();
    let prepared = owned.project.paea_settlement_request(&owned.ledger, &proposal, &context,
        swarm_enrollment_authority::paea_action::Operation::Commit).unwrap();
    let resource = prepared.approval_resource();
    let action: Value = serde_json::from_slice(prepared.canonical().bytes()).unwrap();
    let amount = action["action"]["amount_minor"].as_str().unwrap().parse::<i64>().unwrap();
    let currency = action["action"]["currency"].as_str().unwrap();
    let beneficiary = action["action"]["beneficiary_account_id"].as_str().unwrap();
    let trust = |op: &str, command: Value, token: &str| -> Value {
        serde_json::from_slice(&owned.project.trust(op, &serde_json::to_vec(&command).unwrap(), token).unwrap().bytes).unwrap()
    };
    trust("mandate-create", json!({"schema_version":1,"event_id":"cli-mandate","mandate_id":"cli-mandate",
        "subject":"requester","actions":["settle"],"resource":resource,"max_amount_minor":amount,
        "currency":currency,"beneficiary":beneficiary}), "fixture-admin-token");
    let requested = trust("request", json!({"schema_version":1,"event_id":"cli-request","mandate_id":"cli-mandate",
        "resource":resource,"amount_minor":amount,"currency":currency,"beneficiary":beneficiary,
        "idempotency_key":"cli-key"}),"fixture-requester-token");
    assert_eq!(requested["state"], "pending_approval");
    // This refuses without an agreement, while the retained request and grant
    // are otherwise valid; approval of those exact bytes changes the precondition.
    let (status, _, _) = invoke(&owned, "commit", false);
    assert!(!status.success());
    assert_eq!(count(owned.ledger_dir.path()), 0);
    let approved = trust("approve", json!({"schema_version":1,"event_id":"cli-approve",
        "action_id":requested["id"],"mandate_id":"cli-mandate","content_digest":requested["content_digest"],
        "resource":resource,"amount_minor":amount,"currency":currency,"beneficiary":beneficiary}),"fixture-approver-token");
    assert_eq!(approved["state"], "approved");
    prepared.close().unwrap();
    let (status, output, error) = invoke(&owned, "commit", false);
    assert!(status.success(), "{error}");
    let reply: Value = serde_json::from_str(output.trim()).unwrap();
    assert_eq!(reply["replayed"], false);
    assert_eq!(reply["agreement"]["action_id"], approved["id"]);
    assert_eq!(reply["agreement"]["requester"], "requester");
    assert_eq!(reply["agreement"]["approver"], "approver");
    assert_eq!(count(owned.ledger_dir.path()), 1);
    let original = owned.document.clone();
    let mut changed: Value = serde_json::from_slice(&original).unwrap();
    changed["context"]["instance_id"] = "different-instance".into();
    owned.document = serde_json::to_vec(&changed).unwrap();
    let (status, _, _) = invoke(&owned, "commit", false);
    assert!(!status.success());
    assert_eq!(count(owned.ledger_dir.path()), 1);
    owned.document = original;
    let (status, output, error) = invoke(&owned, "commit", false);
    assert!(status.success(), "{error}");
    let reply: Value = serde_json::from_str(output.trim()).unwrap();
    assert_eq!(reply["replayed"], true);
    assert_eq!(reply["agreement"]["action_id"], approved["id"]);
    assert_eq!(count(owned.ledger_dir.path()), 1);
    owned.ledger.close().unwrap();
    owned.project.close().unwrap();
}

/// Lot 47: a mandate that expires before the first effect refuses the public
/// commitment and writes nothing; a fresh mandate on the same retained request
/// then records exactly one effect.
///
/// The valid control shares the roots, the separated policy, the settlement
/// request document, the terms and the signed grant fixture. It uses its own
/// mandate, Trust request and approval (distinct identifiers and idempotency
/// key, produced by the same closure), and the expired mandate stays in the
/// Trust state: the mandate deadline is the only difference that matters to
/// the agreement selection. The expiry is real: the mandate carries an explicit short
/// `expires_at` and the test waits for that deadline on the system clock, the
/// contract value under test, not a verification timeout. Request and approval
/// run in-process before the deadline; if the host is too slow they fail
/// loudly instead of producing a false refusal witness. Refusal output must
/// carry no fixture token or startup password. Fictitious SQLite effects only;
/// this neither proves a commit-time expiry race (the `timely` recheck before
/// COMMIT stays without a CLI witness) nor an accepted service.
#[test]
fn settlement_call_cli_expired_mandate_refuses_before_first_effect() {
    let mut owned = owned();
    let view: Value = serde_json::from_slice(&owned.project.trust("show", b"{}", "").unwrap().bytes).unwrap();
    let mut ids = view["identities"].clone();
    for id in ids.as_array_mut().unwrap() {
        if id["enrollment_principal"].is_null() {
            id["token"] = format!("fixture-{}-token", id["subject"].as_str().unwrap()).into();
        }
    }
    ids.as_array_mut().unwrap().push(json!({"subject":"agreement-admin","token":"fixture-admin-token","integrity":3,"roles":["admin"]}));
    let mut policy = view["policy"].clone();
    policy["require_separation"] = true.into();
    let change = json!({"schema_version":1,"event_id":"expiry-config","expected_revision":owned.trust_revision,
        "reason":"Lot 47 expired mandate fixture","policy":policy,"identities":ids});
    owned.project.trust("config-apply", &serde_json::to_vec(&change).unwrap(), "").unwrap();
    owned.trust_revision += 1;
    let (proposal, context, _) = document();
    let prepared = owned.project.paea_settlement_request(&owned.ledger, &proposal, &context,
        swarm_enrollment_authority::paea_action::Operation::Commit).unwrap();
    let resource = prepared.approval_resource();
    let action: Value = serde_json::from_slice(prepared.canonical().bytes()).unwrap();
    let amount = action["action"]["amount_minor"].as_str().unwrap().parse::<i64>().unwrap();
    let currency = action["action"]["currency"].as_str().unwrap();
    let beneficiary = action["action"]["beneficiary_account_id"].as_str().unwrap();
    let trust = |op: &str, command: Value, token: &str| -> Value {
        serde_json::from_slice(&owned.project.trust(op, &serde_json::to_vec(&command).unwrap(), token).unwrap().bytes).unwrap()
    };
    // Whole-second deadline a few seconds ahead: mandates store second precision.
    let deadline = time::OffsetDateTime::now_utc().replace_nanosecond(0).unwrap() + time::Duration::seconds(4);
    let expires_at = deadline.format(&time::format_description::well_known::Rfc3339).unwrap();
    let agree = |suffix: &str, expires: Option<&str>| -> Value {
        let mandate = format!("lot47-mandate-{suffix}");
        let mut create = json!({"schema_version":1,"event_id":format!("lot47-mandate-{suffix}"),"mandate_id":mandate,
            "subject":"requester","actions":["settle"],"resource":resource,"max_amount_minor":amount,
            "currency":currency,"beneficiary":beneficiary});
        if let Some(expires) = expires {
            create["expires_at"] = expires.into();
        }
        trust("mandate-create", create, "fixture-admin-token");
        let requested = trust("request", json!({"schema_version":1,"event_id":format!("lot47-request-{suffix}"),"mandate_id":mandate,
            "resource":resource,"amount_minor":amount,"currency":currency,"beneficiary":beneficiary,
            "idempotency_key":format!("lot47-key-{suffix}")}),"fixture-requester-token");
        assert_eq!(requested["state"], "pending_approval");
        let approved = trust("approve", json!({"schema_version":1,"event_id":format!("lot47-approve-{suffix}"),
            "action_id":requested["id"],"mandate_id":mandate,"content_digest":requested["content_digest"],
            "resource":resource,"amount_minor":amount,"currency":currency,"beneficiary":beneficiary}),"fixture-approver-token");
        assert_eq!(approved["state"], "approved");
        approved
    };
    agree("expired", Some(&expires_at));
    assert!(time::OffsetDateTime::now_utc() < deadline, "approval completed after the mandate deadline: no valid expiry witness");
    while time::OffsetDateTime::now_utc() <= deadline {
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    let (status, output, error) = invoke(&owned, "commit", false);
    assert!(!status.success(), "expired mandate reached the effect: {output}");
    assert_eq!(count(owned.ledger_dir.path()), 0);
    for secret in ["fixture-requester-token", "fixture-approver-token", "fixture-admin-token", "STARTUP_FIXTURE_PASSWORD"] {
        assert!(!output.contains(secret) && !error.contains(secret), "refusal output leaked {secret}");
    }
    let refusal: Value = serde_json::from_str(error.trim()).expect("refusal must be one JSON diagnostic");
    assert_eq!(refusal["error"], "paea-settlement-attributed-admission-required");
    println!("lot47-expired-refusal code={}", refusal["error"]);
    // Same request bytes and grant fixture, only a current mandate differs.
    let approved = agree("current", None);
    prepared.close().unwrap();
    let (status, output, error) = invoke(&owned, "commit", false);
    assert!(status.success(), "{error}");
    let reply: Value = serde_json::from_str(output.trim()).unwrap();
    assert_eq!(reply["replayed"], false);
    assert_eq!(reply["agreement"]["action_id"], approved["id"]);
    assert_eq!(count(owned.ledger_dir.path()), 1);
    owned.ledger.close().unwrap();
    owned.project.close().unwrap();
}

/// Decode the single JSON failure document the CLI writes on stderr in
/// `--json` mode and return its fixed code and safe cause labels. Panics when
/// stderr is not exactly one JSON document, so a mixed or plain diagnostic can
/// never be mistaken for a structured refusal.
fn failure(stderr: &str) -> (String, Vec<String>) {
    let document: Value = serde_json::from_str(stderr.trim())
        .unwrap_or_else(|e| panic!("stderr must be one JSON failure document: {e}: {stderr}"));
    let code = document["failure"]["code"].as_str().expect("failure code").to_owned();
    let causes = document["failure"]["causes"]
        .as_array()
        .expect("failure causes")
        .iter()
        .map(|c| c.as_str().expect("cause label").to_owned())
        .collect();
    (code, causes)
}

/// Sorted top-level keys of one CLI result line: the exact public rendering
/// shape, so an added receipt field (principal, scope, canonical action) fails.
fn keys(reply: &Value) -> Vec<&str> {
    let mut keys: Vec<&str> = reply.as_object().expect("result object").keys().map(String::as_str).collect();
    keys.sort_unstable();
    keys
}

/// Refuse the named private fixture values in one operator-visible stream.
/// Bounded to these literals (trust tokens, startup password, the enrolled
/// principal's subject/issuer and, when `terms` is set, the beneficiary and
/// amount of the payment); it does not prove the absence of any other datum.
fn assert_no_private(stream: &str, terms: bool, what: &str) {
    let mut private = vec![
        "fixture-requester-token",
        "fixture-approver-token",
        "STARTUP_FIXTURE_PASSWORD",
        "stable-person",
        "https://fixture.invalid",
    ];
    if terms {
        private.extend(["account-17", "420000", "420001"]);
    }
    for value in private {
        assert!(!stream.contains(value), "{what} exposed {value}: {stream}");
    }
}

/// Lot 47: the public CLI gives three distinct, safe renderings — a refusal
/// before any effect, a confirmed effect, and a refusal that carries a known
/// durable effect — and the durable outcome is re-read without a second write.
///
/// Preconditions: one owned project/ledger pair, default non-separated fixture
/// policy, the same signed grant fixture for every call. One difference per
/// step: only the request amount (`420001` instead of the provisioned
/// `420000`) distinguishes the refused calls from the valid control. The
/// ledger row count is compared before and after each call.
///
/// Proves, through the designated executable: (1) different terms before the
/// first effect refuse with `paea-settlement-debt-incompatible`, the cause
/// label `paea-settlement-commit-not-attempted`, empty stdout and an unchanged
/// row count; (2) the exact terms then record exactly one effect, rendered as
/// one `recorded` line with the exact public key set and empty stderr; (3) the
/// different terms now refuse with `paea-settlement-business-intent-conflict`
/// and the known-outcome label `paea-settlement-replayed`, row count
/// unchanged; (4) `reconcile` with the declared request document re-reads the
/// same durable intent (`recorded`, `replayed: true`) without writing, the
/// engine taking the attributed policy fields from the durable receipt; (4b)
/// a declared context differing in a field the engine does not attribute
/// still refuses with the conflict code and known-effect label; (5)
/// `reconcile` carrying the attributed policy fields explicitly re-reads the
/// same intent. No stream carries the private fixture
/// values checked by `assert_no_private`.
///
/// Does not prove: an uncertain outcome (see the next test), a reply lost
/// after the commit (delivered harness), revocation, expiry, a refused
/// destination, structured engine logs, any UI, real payment, UID separation
/// or an accepted service. Step (5) reads the attributed policy fields from
/// an in-process engine preparation: that a public command shows them to an
/// operator is not established here. Fictitious SQLite effects only.
#[test]
fn settlement_call_cli_renders_refusal_confirmed_effect_and_known_conflict_distinctly() {
    let mut owned = owned();
    let ledger = owned.ledger_dir.path().to_path_buf();
    let original = owned.document.clone();
    let mut changed: Value = serde_json::from_slice(&original).unwrap();
    changed["proposal"]["action"]["amount_minor"] = "420001".into();
    let changed = serde_json::to_vec(&changed).unwrap();
    // (1) Different terms before the first effect: refusal, nothing attempted.
    let before = count(&ledger);
    assert_eq!(before, 0);
    owned.document = changed.clone();
    let (status, output, error) = invoke(&owned, "commit", false);
    assert!(!status.success(), "different terms reached the effect: {output}");
    assert!(output.is_empty(), "refusal wrote a result line: {output}");
    let (code, causes) = failure(&error);
    println!("lot47-render refusal code={code} causes={causes:?}");
    assert_eq!(code, "paea-settlement-debt-incompatible");
    assert!(causes.iter().any(|c| c == "paea-settlement-commit-not-attempted"), "{causes:?}");
    for other in ["paea-settlement-recorded", "paea-settlement-replayed", "paea-settlement-commit-uncertain"] {
        assert!(!causes.iter().any(|c| c == other), "refusal labelled {other}: {causes:?}");
    }
    assert_no_private(&error, true, "refusal stderr");
    assert_eq!(count(&ledger), before);
    // (2) Valid control, same roots and grant fixture, exact terms: one effect.
    owned.document = original.clone();
    let (status, output, error) = invoke(&owned, "commit", false);
    assert!(status.success(), "{error}");
    assert!(error.is_empty(), "confirmed effect wrote a diagnostic: {error}");
    let recorded: Value = serde_json::from_str(output.trim()).unwrap();
    println!("lot47-render confirmed keys={:?}", keys(&recorded));
    assert_eq!(
        keys(&recorded),
        ["action_digest", "agreement", "commit_requested_at", "event", "intent_id", "invoice_id",
            "outcome", "replayed", "schema_version", "trust_revision"]
    );
    assert_eq!(recorded["event"], "paea-settlement-result");
    assert_eq!(recorded["outcome"], "recorded");
    assert_eq!(recorded["replayed"], false);
    assert_eq!(recorded["invoice_id"], "invoice-17");
    assert!(recorded["agreement"].is_null());
    assert_no_private(&output, true, "confirmed stdout");
    assert_eq!(count(&ledger), before + 1);
    // (3) Different terms after the effect: refusal carrying the known effect.
    owned.document = changed;
    let (status, output, error) = invoke(&owned, "commit", false);
    assert!(!status.success(), "different terms replayed the effect: {output}");
    assert!(output.is_empty(), "conflict wrote a result line: {output}");
    let (code, causes) = failure(&error);
    println!("lot47-render conflict code={code} causes={causes:?}");
    assert_eq!(code, "paea-settlement-business-intent-conflict");
    assert!(causes.iter().any(|c| c == "paea-settlement-replayed"), "{causes:?}");
    for other in ["paea-settlement-commit-not-attempted", "paea-settlement-commit-uncertain"] {
        assert!(!causes.iter().any(|c| c == other), "conflict labelled {other}: {causes:?}");
    }
    assert_no_private(&error, true, "conflict stderr");
    assert_eq!(count(&ledger), before + 1);
    // (4) Reconciliation with the operator's declared document: the commit
    // recorded the policy fields the engine attributed itself; reconciliation
    // re-reads them from the durable receipt, so the original document finds
    // its own recorded effect and nothing is written.
    owned.document = original.clone();
    let (status, output, error) = invoke(&owned, "reconcile", false);
    assert!(status.success(), "declared-context reconciliation refused: {error}");
    assert!(error.is_empty(), "declared-context reconciliation wrote a diagnostic: {error}");
    let declared: Value = serde_json::from_str(output.trim()).unwrap();
    println!("lot47-render reconcile-declared outcome={} replayed={}", declared["outcome"], declared["replayed"]);
    assert_eq!(declared["outcome"], "recorded");
    assert_eq!(declared["replayed"], true);
    assert_eq!(declared["intent_id"], recorded["intent_id"]);
    assert_eq!(declared["action_digest"], recorded["action_digest"]);
    assert_no_private(&output, true, "declared reconciliation stdout");
    assert_eq!(count(&ledger), before + 1);
    // (4b) Guard: a declared context that differs in a field the engine does
    // NOT attribute stays a conflict carrying the known effect, no write.
    let mut other: Value = serde_json::from_slice(&original).unwrap();
    other["context"]["instance_id"] = "different-instance".into();
    owned.document = serde_json::to_vec(&other).unwrap();
    let (status, output, error) = invoke(&owned, "reconcile", false);
    assert!(!status.success(), "foreign-context reconciliation succeeded: {output}");
    assert!(output.is_empty(), "foreign-context reconciliation wrote a result line: {output}");
    let (code, causes) = failure(&error);
    println!("lot47-render reconcile-foreign code={code} causes={causes:?}");
    assert_eq!(code, "paea-settlement-business-intent-conflict");
    assert!(causes.iter().any(|c| c == "paea-settlement-replayed"), "{causes:?}");
    assert_no_private(&error, true, "foreign reconciliation stderr");
    assert_eq!(count(&ledger), before + 1);
    // (5) Reconciliation carrying the policy fields the commit attributed
    // (read from the engine's own preparation, never invented): the same
    // durable intent is re-read and nothing is written.
    let (proposal, context, _) = document();
    let attributed = owned.project.paea_settlement_request(&owned.ledger, &proposal, &context,
        swarm_enrollment_authority::paea_action::Operation::Commit).unwrap();
    let mut historical: Value = serde_json::from_slice(&original).unwrap();
    historical["context"]["policy_revision"] = attributed.context().policy_revision.into();
    historical["context"]["policy_digest"] = attributed.context().policy_digest.clone().into();
    attributed.close().unwrap();
    owned.document = serde_json::to_vec(&historical).unwrap();
    let (status, output, error) = invoke(&owned, "reconcile", false);
    assert!(status.success(), "{error}");
    let reread: Value = serde_json::from_str(output.trim()).unwrap();
    assert_eq!(reread["outcome"], "recorded");
    assert_eq!(reread["replayed"], true);
    assert_eq!(reread["intent_id"], recorded["intent_id"]);
    assert_eq!(reread["action_digest"], recorded["action_digest"]);
    assert_eq!(reread["commit_requested_at"], recorded["commit_requested_at"]);
    assert_no_private(&output, true, "reconciled stdout");
    assert_eq!(count(&ledger), before + 1);
    owned.ledger.close().unwrap();
    owned.project.close().unwrap();
}

/// Lot 47: an uncertain commitment is rendered as its own diagnostic by the
/// public CLI, the durable outcome is then re-read, and the retry records the
/// effect exactly once.
///
/// Preconditions: one owned project/ledger pair, default non-separated fixture
/// policy, exact provisioned terms on every call. The ledger's saved
/// `storage_busy_timeout_ms` is set to 0 through the engine settings producer
/// (a saved operator setting of the fixture ledger, as in the engine test
/// `settlement_commit_uncertainty_reconciles_then_recovers`; it is not a test
/// timeout). The single injected difference is a real independent read
/// transaction on the ledger database, opened after the child's prepared
/// event and held until the child exits: SQLite then refuses the child's
/// COMMIT with a real busy error. The valid control is the later commit on
/// the same roots, settings and grant fixture once that reader is released.
/// The ledger row count is compared before and after each call.
///
/// Proves, through the designated executable: the failed commit exits
/// non-zero with code and cause label `paea-settlement-commit-uncertain`, no
/// result line, no `recorded`/`replayed`/`not-attempted` label and none of the
/// private fixture values; `reconcile` then renders exactly
/// `reconciled_not_committed` with its exact public key set and writes
/// nothing; the retried commit records one effect for the same `intent_id`
/// the reconciliation named; a further commit replays it without a second row.
///
/// Does not prove: the opposite uncertain branch, where the commit became
/// durable although an error was reported (this SQLite fixture always rolls
/// back; no test-only way to make a COMMIT both apply and fail exists here),
/// a reply lost after a durable commit (delivered harness), the separated
/// policy on this path, structured engine logs, any UI, real payment, UID
/// separation or an accepted service. Fictitious SQLite effects only.
#[test]
fn settlement_call_cli_uncertain_commit_reconciles_then_records_once() {
    let owned = owned();
    let ledger = owned.ledger_dir.path().to_path_buf();
    let document = owned.ledger.settings().unwrap();
    let mut values = document.values.clone();
    values.storage_busy_timeout_ms = swarm_engine::SettingCount(0);
    let mut change = swarm_engine::EngineSettingsChange {
        schema_version: document.schema_version,
        event_id: "lot47-zero-busy-fixture".into(),
        expected_revision: document.revision,
        values,
        reason: "Lot 47 immediate observable commit contention fixture".into(),
        preview_token: String::new(),
    };
    change.preview_token = owned.ledger.preview_settings(&change).unwrap().preview_token;
    owned.ledger.apply_settings(&change, &mut SystemEnvironment).unwrap();
    let before = count(&ledger);
    assert_eq!(before, 0);
    // Real reader held across the child's effect transaction, nothing mocked.
    let reader: std::cell::RefCell<Option<rusqlite::Connection>> = std::cell::RefCell::new(None);
    let (status, output, error) = invoke_between(&owned, "commit", false, &|| {
        let db = rusqlite::Connection::open_with_flags(
            ledger.join(".swarm/state.db"),
            rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
        )
        .unwrap();
        let mode: String = db.query_row("PRAGMA journal_mode", [], |r| r.get(0)).unwrap();
        assert_eq!(mode, "delete", "real COMMIT contention fixture requires rollback journal");
        db.execute_batch("BEGIN").unwrap();
        let n: i64 = db
            .query_row("SELECT count(*) FROM paea_settlement_effects", [], |r| r.get(0))
            .unwrap();
        assert_eq!(n, before);
        *reader.borrow_mut() = Some(db);
    });
    let held = reader.borrow_mut().take().expect("reader was never opened");
    held.execute_batch("ROLLBACK").unwrap();
    held.close().unwrap();
    assert!(!status.success(), "contended commit reported success: {output}");
    assert!(output.is_empty(), "uncertain outcome wrote a result line: {output}");
    let (code, causes) = failure(&error);
    println!("lot47-render uncertain code={code} causes={causes:?}");
    assert_eq!(code, "paea-settlement-commit-uncertain");
    assert!(causes.iter().any(|c| c == "paea-settlement-commit-uncertain"), "{causes:?}");
    for other in ["paea-settlement-recorded", "paea-settlement-replayed", "paea-settlement-commit-not-attempted"] {
        assert!(!causes.iter().any(|c| c == other), "uncertain outcome labelled {other}: {causes:?}");
    }
    assert_no_private(&error, true, "uncertain stderr");
    assert_eq!(count(&ledger), before);
    // Durable outcome re-read through the public reconciliation: not committed.
    let (status, output, error) = invoke(&owned, "reconcile", false);
    assert!(status.success(), "{error}");
    assert!(error.is_empty(), "reconciliation wrote a diagnostic: {error}");
    let reconciled: Value = serde_json::from_str(output.trim()).unwrap();
    println!("lot47-render reconciled keys={:?}", keys(&reconciled));
    assert_eq!(keys(&reconciled), ["event", "intent_id", "invoice_id", "outcome", "schema_version"]);
    assert_eq!(reconciled["event"], "paea-settlement-result");
    assert_eq!(reconciled["outcome"], "reconciled_not_committed");
    assert_eq!(reconciled["invoice_id"], "invoice-17");
    assert_eq!(reconciled["intent_id"].as_str().unwrap().len(), 64);
    assert_no_private(&output, true, "reconciled stdout");
    assert_eq!(count(&ledger), before);
    // Valid control: same roots, settings and grant fixture, reader released.
    let (status, output, error) = invoke(&owned, "commit", false);
    assert!(status.success(), "{error}");
    let recorded: Value = serde_json::from_str(output.trim()).unwrap();
    assert_eq!(recorded["outcome"], "recorded");
    assert_eq!(recorded["replayed"], false);
    assert_eq!(recorded["intent_id"], reconciled["intent_id"]);
    assert_eq!(count(&ledger), before + 1);
    let (status, output, error) = invoke(&owned, "commit", false);
    assert!(status.success(), "{error}");
    let replay: Value = serde_json::from_str(output.trim()).unwrap();
    assert_eq!(replay["outcome"], "recorded");
    assert_eq!(replay["replayed"], true);
    assert_eq!(replay["intent_id"], recorded["intent_id"]);
    assert_eq!(replay["action_digest"], recorded["action_digest"]);
    assert_eq!(count(&ledger), before + 1);
    owned.ledger.close().unwrap();
    owned.project.close().unwrap();
}

/// Select the designated production image with a mandatory full hash witness at
/// every spawn, or the Cargo test binary when no image is designated. Reuses the
/// retained delivered-settlement harness contract; a wrong pin fails before exec.
fn designated_binary() -> Command {
    match std::env::var_os("SWARM_PAEA_DELIVERED_BIN") {
        None => Command::new(env!("CARGO_BIN_EXE_swarm-rust")),
        Some(path) => {
            use sha2::Digest;
            let expected = std::env::var("SWARM_PAEA_DELIVERED_BIN_SHA256")
                .expect("full SHA256 required with designated image");
            let actual = format!("{:x}", sha2::Sha256::digest(fs::read(&path).unwrap()));
            assert_eq!(actual, expected, "designated delivered binary hash mismatch");
            println!("delivered-binary-witness path={} sha256={actual}", path.to_string_lossy());
            Command::new(path)
        }
    }
}
