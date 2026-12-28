//! H05-Geoffrey-Swarm-R4: Real compiled CLI binary (`swarm-rust`) E2E tests for
//! `swarm-rust trust identity-commit apply|revoke-grant|revoke-instance|admit`.
//!
//! Covers all 5 non-HTTP `I_COMMIT` operation families (`agent.create`,
//! `tool.invoke`, `memory.read`, `memory.summarize`, `memory.transmit`),
//! rejection of free-text `"reason"` fields before Root open, revocation of B
//! while independent C continues, and `OutputAfterOutcome` / text-mode marker
//! preservation. Strictly post-quantum (zero pre-quantum crypto dependencies).

#![cfg(target_os = "linux")]

use serde_json::{json, Value};
use std::io::{self, Write};
use std::path::Path;
use std::process::Command;
use std::sync::Mutex;
use tempfile::NamedTempFile;

const ADMIN_TOKEN: &str = "r4-cli-admin-bearer-0123456789ab";
const AGENT_B_TOKEN: &str = "r4-cli-agent-b-bearer-0123456789";
const AGENT_C_TOKEN: &str = "r4-cli-agent-c-bearer-0123456789";

static PROCESS_ENV_LOCK: Mutex<()> = Mutex::new(());

struct EnvGuard {
    saved_tmpdir: Option<std::ffi::OsString>,
    saved_token: Option<std::ffi::OsString>,
}

impl EnvGuard {
    fn capture(token: Option<&str>) -> Self {
        let saved_tmpdir = std::env::var_os("TMPDIR");
        let saved_token = std::env::var_os("SWARM_TRUST_TOKEN");
        match token {
            Some(v) => std::env::set_var("SWARM_TRUST_TOKEN", v),
            None => std::env::remove_var("SWARM_TRUST_TOKEN"),
        }
        Self {
            saved_tmpdir,
            saved_token,
        }
    }
}

impl Drop for EnvGuard {
    fn drop(&mut self) {
        match &self.saved_tmpdir {
            Some(v) => std::env::set_var("TMPDIR", v),
            None => std::env::remove_var("TMPDIR"),
        }
        match &self.saved_token {
            Some(v) => std::env::set_var("SWARM_TRUST_TOKEN", v),
            None => std::env::remove_var("SWARM_TRUST_TOKEN"),
        }
    }
}

struct FailingWriter {
    err_kind: io::ErrorKind,
    raw_os_error: Option<i32>,
}

impl Write for FailingWriter {
    fn write(&mut self, _buf: &[u8]) -> io::Result<usize> {
        Err(match self.raw_os_error {
            Some(code) => io::Error::from_raw_os_error(code),
            None => io::Error::new(self.err_kind, "simulated output failure"),
        })
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn bin() -> &'static str {
    env!("CARGO_BIN_EXE_swarm-rust")
}

fn sha(ch: char) -> String {
    std::iter::repeat_n(ch, 64).collect()
}

fn write_json_in(dir: &Path, body: &Value) -> NamedTempFile {
    let mut f = NamedTempFile::new_in(dir).expect("temp json in root");
    serde_json::to_writer(&mut f, body).expect("write json");
    f.flush().expect("flush json");
    f
}

fn run_bin(args: &[&str], token: Option<&str>) -> (i32, String, String) {
    let mut cmd = Command::new(bin());
    cmd.args(args);
    match token {
        Some(t) => {
            cmd.env("SWARM_TRUST_TOKEN", t);
        }
        None => {
            cmd.env_remove("SWARM_TRUST_TOKEN");
        }
    }
    let out = cmd.output().expect("execute swarm-rust binary");
    (
        out.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

fn setup_cli_root(root: &Path) {
    let (rc, _, err) = run_bin(&["init", "--root", root.to_str().unwrap()], None);
    assert_eq!(rc, 0, "init failed: {err}");
    let cfg = json!({
        "schema_version": 1,
        "event_id": "cfg-r4-cli-1",
        "expected_revision": 0,
        "reason": "Bootstrap H05-R4 CLI test root",
        "policy": {
            "mandate_ttl_seconds": 3600,
            "unknown_reconcile_seconds": 0,
            "evidence_retention_days": 365,
            "require_separation": true
        },
        "delegation": { "max_depth": 4 },
        "identities": [
            { "subject": "admin-root", "integrity": 3, "roles": ["admin", "requester", "approver", "effect"], "token": ADMIN_TOKEN },
            { "subject": "agent-b", "integrity": 2, "roles": ["effect"], "token": AGENT_B_TOKEN },
            { "subject": "agent-c", "integrity": 2, "roles": ["effect"], "token": AGENT_C_TOKEN }
        ]
    });
    let cfg_file = write_json_in(root, &cfg);
    let (rc, _, err) = run_bin(
        &[
            "trust",
            "config-apply",
            "--root",
            root.to_str().unwrap(),
            "--input",
            cfg_file.path().to_str().unwrap(),
        ],
        None,
    );
    assert_eq!(rc, 0, "config-apply failed: {err}");
}

fn apply_payload() -> Value {
    let sc = json!({
        "work_id": "work-r4-cli",
        "plan_version": 2,
        "plan_digest": sha('a')
    });
    let issuer = json!({
        "principal": {
            "principal_id": "admin-root",
            "principal_kind": "service",
            "issuer": "urn:swarm:fixture:issuer",
            "subject": "sub:admin-root"
        }
    });
    json!({
        "snapshot": {
            "schema_version": 1,
            "revision": 1,
            "grants": {
                "grant-b": {
                    "id": "grant-b",
                    "issuer": issuer,
                    "holder": {
                        "principal": { "principal_id": "agent-b", "principal_kind": "service", "issuer": "urn:swarm:fixture:issuer", "subject": "sub:agent-b" },
                        "instance_id": "inst-b"
                    },
                    "scope": sc,
                    "trust_configuration_revision": 1,
                    "permissions": [
                        { "operation": "agent.create", "resource": "role/worker-b" },
                        { "operation": "tool.invoke", "resource": "tool/write-b" },
                        { "operation": "memory.read", "resource": "memory/b-doc" },
                        { "operation": "memory.summarize", "resource": "memory/b-doc" },
                        { "operation": "memory.transmit", "resource": "memory/b-doc" }
                    ],
                    "delegable": [],
                    "not_before": "2026-10-01T00:00:00Z",
                    "expires_at": "2027-10-01T00:00:00Z"
                },
                "grant-c": {
                    "id": "grant-c",
                    "issuer": issuer,
                    "holder": {
                        "principal": { "principal_id": "agent-c", "principal_kind": "service", "issuer": "urn:swarm:fixture:issuer", "subject": "sub:agent-c" },
                        "instance_id": "inst-c"
                    },
                    "scope": sc,
                    "trust_configuration_revision": 1,
                    "permissions": [
                        { "operation": "agent.create", "resource": "role/worker-c" },
                        { "operation": "tool.invoke", "resource": "tool/write-c" },
                        { "operation": "memory.transmit", "resource": "memory/c-doc" }
                    ],
                    "delegable": [],
                    "not_before": "2026-10-01T00:00:00Z",
                    "expires_at": "2027-10-01T00:00:00Z"
                }
            },
            "instances": {
                "inst-b": {
                    "id": "inst-b",
                    "logical_agent_id": "logical-b",
                    "principal": { "principal_id": "agent-b", "principal_kind": "service", "issuer": "urn:swarm:fixture:issuer", "subject": "sub:agent-b" },
                    "scope": sc,
                    "grant_id": "grant-b",
                    "binding_id": "bind-b"
                },
                "inst-c": {
                    "id": "inst-c",
                    "logical_agent_id": "logical-c",
                    "principal": { "principal_id": "agent-c", "principal_kind": "service", "issuer": "urn:swarm:fixture:issuer", "subject": "sub:agent-c" },
                    "scope": sc,
                    "grant_id": "grant-c",
                    "binding_id": "bind-c"
                }
            }
        },
        "scope": sc,
        "roots": ["grant-b", "grant-c"],
        "expected_trust_revision": 1,
        "expected_snapshot_revision": 0
    })
}

fn admit_payload(
    agent_id: &str,
    inst_id: &str,
    bind_id: &str,
    grant_id: &str,
    event_id: &str,
    op: &str,
    res: &str,
    expected_snap_rev: i64,
) -> Value {
    json!({
        "caller_actor": {
            "principal": { "principal_id": agent_id, "principal_kind": "service", "issuer": "urn:swarm:fixture:issuer", "subject": format!("sub:{agent_id}") },
            "instance_id": inst_id
        },
        "binding_id": bind_id,
        "session_digest": sha('e'),
        "request": {
            "schema_version": 1,
            "event_id": event_id,
            "scope": { "work_id": "work-r4-cli", "plan_version": 2, "plan_digest": sha('a') },
            "grant_id": grant_id,
            "operation": op,
            "resource": res,
            "content_digest": sha('2')
        },
        "at": "2026-12-28T10:45:00Z",
        "expected_trust_revision": 1,
        "expected_snapshot_revision": expected_snap_rev
    })
}

#[test]
fn h05_r4_cli_01_apply_admit_all_five_families_revoke_b_and_continue_c() {
    let dir = {
        let _lock = PROCESS_ENV_LOCK.lock().unwrap();
        tempfile::tempdir().expect("tempdir")
    };
    setup_cli_root(dir.path());
    let root_s = dir.path().to_str().unwrap();

    // 1. Apply identity authority via compiled CLI binary.
    let apply_f = write_json_in(dir.path(), &apply_payload());
    let (rc, out, err) = run_bin(
        &[
            "trust",
            "identity-commit",
            "apply",
            "--root",
            root_s,
            "--input",
            apply_f.path().to_str().unwrap(),
            "--json",
        ],
        Some(ADMIN_TOKEN),
    );
    assert_eq!(rc, 0, "apply failed: {err}");
    let applied: Value = serde_json::from_str(&out).expect("parse apply JSON");
    assert_eq!(applied["snapshot_revision"], 1);
    assert_eq!(applied["trust_revision"], 1);
    assert_eq!(applied["publication"], "recorded");

    // 2. Admit all 5 non-HTTP I_OPS families for B before revocation.
    for (ev, op, res) in [
        ("ev-cli-1", "agent.create", "role/worker-b"),
        ("ev-cli-2", "tool.invoke", "tool/write-b"),
        ("ev-cli-3", "memory.read", "memory/b-doc"),
        ("ev-cli-4", "memory.summarize", "memory/b-doc"),
        ("ev-cli-5", "memory.transmit", "memory/b-doc"),
    ] {
        let admit_f = write_json_in(
            dir.path(),
            &admit_payload("agent-b", "inst-b", "bind-b", "grant-b", ev, op, res, 1),
        );
        let (rc, out, err) = run_bin(
            &[
                "trust",
                "identity-commit",
                "admit",
                "--root",
                root_s,
                "--input",
                admit_f.path().to_str().unwrap(),
                "--json",
            ],
            Some(AGENT_B_TOKEN),
        );
        assert_eq!(rc, 0, "admit {op} failed: {err}");
        let v: Value = serde_json::from_str(&out).expect("parse admit JSON");
        assert_eq!(v["admitted"], true);
        assert_eq!(v["operation"], op);
        assert_eq!(v["resource"], res);
    }

    // 3. Revoke grant-b via CLI.
    let rev_f = write_json_in(
        dir.path(),
        &json!({
            "grant_id": "grant-b",
            "at": "2026-12-28T10:50:00Z",
            "expected_snapshot_revision": 1
        }),
    );
    let (rc, out, err) = run_bin(
        &[
            "trust",
            "identity-commit",
            "revoke-grant",
            "--root",
            root_s,
            "--input",
            rev_f.path().to_str().unwrap(),
            "--json",
        ],
        Some(ADMIN_TOKEN),
    );
    assert_eq!(rc, 0, "revoke-grant failed: {err}");
    let rev_v: Value = serde_json::from_str(&out).expect("parse revoke JSON");
    assert_eq!(rev_v["snapshot_revision"], 2);
    assert_eq!(rev_v["trust_mutated"], true);

    // 4. B is now refused (exit 3, agent-identity-grant-inactive) in both JSON and text mode.
    let b_after_f = write_json_in(
        dir.path(),
        &admit_payload(
            "agent-b",
            "inst-b",
            "bind-b",
            "grant-b",
            "ev-cli-b-after",
            "tool.invoke",
            "tool/write-b",
            2,
        ),
    );
    let (rc_json, out_json, err_json) = run_bin(
        &[
            "trust",
            "identity-commit",
            "admit",
            "--root",
            root_s,
            "--input",
            b_after_f.path().to_str().unwrap(),
            "--json",
        ],
        Some(AGENT_B_TOKEN),
    );
    assert_eq!(rc_json, 3);
    assert!(out_json.is_empty());
    let err_v: Value = serde_json::from_str(&err_json).expect("parse refusal JSON");
    assert_eq!(err_v["failure"]["code"], "agent-identity-grant-inactive");
    assert_eq!(err_v["identity_commit"]["admitted"], false);

    let (rc_txt, out_txt, err_txt) = run_bin(
        &[
            "trust",
            "identity-commit",
            "admit",
            "--root",
            root_s,
            "--input",
            b_after_f.path().to_str().unwrap(),
            "--lang",
            "en",
        ],
        Some(AGENT_B_TOKEN),
    );
    assert_eq!(rc_txt, 3);
    assert!(out_txt.is_empty());
    assert!(
        err_txt.contains("command=admit") && err_txt.contains("agent-identity-grant-inactive"),
        "expected structured text-mode markers, got: {err_txt}"
    );

    // 5. Independent authorized task C succeeds at snapshot revision 2!
    let c_f = write_json_in(
        dir.path(),
        &admit_payload(
            "agent-c",
            "inst-c",
            "bind-c",
            "grant-c",
            "ev-cli-c-ok",
            "memory.transmit",
            "memory/c-doc",
            2,
        ),
    );
    let (rc_c, out_c, err_c) = run_bin(
        &[
            "trust",
            "identity-commit",
            "admit",
            "--root",
            root_s,
            "--input",
            c_f.path().to_str().unwrap(),
            "--json",
        ],
        Some(AGENT_C_TOKEN),
    );
    assert_eq!(rc_c, 0, "independent C failed: {err_c}");
    let c_v: Value = serde_json::from_str(&out_c).expect("parse C JSON");
    assert_eq!(c_v["admitted"], true);
    assert_eq!(c_v["snapshot_revision"], 2);
}

#[test]
fn h05_r4_cli_02_reject_free_text_reason_before_root_open_and_unauthenticated_before_revision() {
    let dir = {
        let _lock = PROCESS_ENV_LOCK.lock().unwrap();
        tempfile::tempdir().expect("tempdir")
    };
    setup_cli_root(dir.path());
    let root_s = dir.path().to_str().unwrap();

    // Free-text "reason" field rejected BEFORE opening Root (works even on nonexistent root).
    let mut bad = admit_payload(
        "agent-b",
        "inst-b",
        "bind-b",
        "grant-b",
        "ev-reason",
        "agent.create",
        "role/worker-b",
        1,
    );
    bad["reason"] = json!("urgent override please allow");
    let bad_f = write_json_in(dir.path(), &bad);
    let (rc, out, err) = run_bin(
        &[
            "trust",
            "identity-commit",
            "admit",
            "--root",
            "/nonexistent/root/should/not/open",
            "--input",
            bad_f.path().to_str().unwrap(),
            "--json",
        ],
        Some(AGENT_B_TOKEN),
    );
    assert_eq!(rc, 2);
    assert!(out.is_empty());
    let v: Value = serde_json::from_str(&err).expect("parse bad json refusal");
    assert_eq!(v["failure"]["code"], "identity-commit-input-invalid");
    assert_eq!(v["identity_commit"]["reason"], "identity-commit-json-invalid");
    assert_eq!(v["identity_commit"]["trust_mutated"], false);

    // Unauthenticated token rejected with exit 4 BEFORE expected_trust_revision check.
    let apply_f = write_json_in(dir.path(), &apply_payload());
    let (rc, _, _) = run_bin(
        &[
            "trust",
            "identity-commit",
            "apply",
            "--root",
            root_s,
            "--input",
            apply_f.path().to_str().unwrap(),
            "--json",
        ],
        Some(ADMIN_TOKEN),
    );
    assert_eq!(rc, 0);

    let probe_f = write_json_in(
        dir.path(),
        &admit_payload(
            "agent-b",
            "inst-b",
            "bind-b",
            "grant-b",
            "ev-probe",
            "agent.create",
            "role/worker-b",
            999,
        ),
    );
    let (rc_unauth, _, err_unauth) = run_bin(
        &[
            "trust",
            "identity-commit",
            "admit",
            "--root",
            root_s,
            "--input",
            probe_f.path().to_str().unwrap(),
            "--json",
        ],
        Some("wrong-bearer-token"),
    );
    assert_eq!(rc_unauth, 4);
    let v_unauth: Value = serde_json::from_str(&err_unauth).expect("parse unauth JSON");
    assert_eq!(v_unauth["failure"]["code"], "authorization_required");

    // Nested free-text "reason" inside `request` AND inside `snapshot.grants["grant-b"]`
    // MUST be rejected before Root open (deny_unknown_fields on every nested struct).
    let mut nested_req = admit_payload(
        "agent-b",
        "inst-b",
        "bind-b",
        "grant-b",
        "ev-nested-reason",
        "agent.create",
        "role/worker-b",
        1,
    );
    nested_req["request"]["reason"] = json!("Override via nested request justification");
    let nested_req_f = write_json_in(dir.path(), &nested_req);
    let (rc_nreq, _, err_nreq) = run_bin(
        &[
            "trust",
            "identity-commit",
            "admit",
            "--root",
            root_s,
            "--input",
            nested_req_f.path().to_str().unwrap(),
            "--json",
        ],
        Some(AGENT_B_TOKEN),
    );
    assert_eq!(rc_nreq, 2);
    let v_nreq: Value = serde_json::from_str(&err_nreq).expect("parse nested req refusal");
    assert_eq!(v_nreq["failure"]["code"], "identity-commit-input-invalid");
    assert_eq!(v_nreq["identity_commit"]["reason"], "identity-commit-json-invalid");

    let mut nested_grant = apply_payload();
    nested_grant["snapshot"]["grants"]["grant-b"]["reason"] =
        json!("Override via nested grant justification");
    let nested_grant_f = write_json_in(dir.path(), &nested_grant);
    let (rc_ngrant, _, err_ngrant) = run_bin(
        &[
            "trust",
            "identity-commit",
            "apply",
            "--root",
            root_s,
            "--input",
            nested_grant_f.path().to_str().unwrap(),
            "--json",
        ],
        Some(ADMIN_TOKEN),
    );
    assert_eq!(rc_ngrant, 2);
    let v_ngrant: Value = serde_json::from_str(&err_ngrant).expect("parse nested grant refusal");
    assert_eq!(v_ngrant["failure"]["code"], "identity-commit-input-invalid");
    assert_eq!(v_ngrant["identity_commit"]["reason"], "identity-commit-json-invalid");

    // End-to-end CLI `revoke-instance` revokes `inst-b` and blocks subsequent admit for agent-b.
    let rev_inst_f = write_json_in(
        dir.path(),
        &json!({
            "schema_version": 1,
            "instance_id": "inst-b",
            "at": "2026-10-17T00:05:00Z",
            "expected_snapshot_revision": 1
        }),
    );
    let (rc_ri, out_ri, err_ri) = run_bin(
        &[
            "trust",
            "identity-commit",
            "revoke-instance",
            "--root",
            root_s,
            "--input",
            rev_inst_f.path().to_str().unwrap(),
            "--json",
        ],
        Some(ADMIN_TOKEN),
    );
    assert_eq!(rc_ri, 0, "revoke-instance stderr: {err_ri}");
    let v_ri: Value = serde_json::from_str(&out_ri).expect("parse revoke-instance JSON");
    assert_eq!(v_ri["snapshot_revision"], 2);
    let after_ri_f = write_json_in(
        dir.path(),
        &admit_payload(
            "agent-b",
            "inst-b",
            "bind-b",
            "grant-b",
            "ev-after-inst-rev",
            "agent.create",
            "role/worker-b",
            1,
        ),
    );
    let (rc_blocked, _, err_blocked) = run_bin(
        &[
            "trust",
            "identity-commit",
            "admit",
            "--root",
            root_s,
            "--input",
            after_ri_f.path().to_str().unwrap(),
            "--json",
        ],
        Some(AGENT_B_TOKEN),
    );
    assert_eq!(rc_blocked, 3);
    let v_blocked: Value = serde_json::from_str(&err_blocked).expect("parse blocked JSON");
    assert_eq!(v_blocked["failure"]["code"], "agent-identity-binding-mismatch");
}

#[test]
fn h05_r4_cli_03_output_failure_text_mode_and_wrapped_error_preserve_observation() {
    let _lock = PROCESS_ENV_LOCK.lock().unwrap();
    let dir = tempfile::tempdir().expect("tempdir");
    setup_cli_root(dir.path());
    let root_s = dir.path().to_str().unwrap();

    // Case A: apply succeeds on Root, then stdout fails with ENOSPC in JSON mode.
    let apply_f = write_json_in(dir.path(), &apply_payload());
    let args = vec![
        "trust".to_owned(),
        "identity-commit".to_owned(),
        "apply".to_owned(),
        "--root".to_owned(),
        root_s.to_owned(),
        "--input".to_owned(),
        apply_f.path().to_str().unwrap().to_owned(),
        "--json".to_owned(),
    ];
    let mut failing_out = FailingWriter {
        err_kind: io::ErrorKind::WriteZero,
        raw_os_error: Some(28),
    };
    let mut err_buf = Vec::new();
    let outcome = {
        let _guard = EnvGuard::capture(Some(ADMIN_TOKEN));
        swarm_cli::run_detailed(&args, "fr", &mut failing_out, &mut err_buf)
    };
    assert_eq!(outcome.code, 3);
    let err_v: Value = serde_json::from_slice(&err_buf).expect("parse ENOSPC JSON stderr");
    assert_eq!(err_v["failure"]["code"], "storage_unavailable");
    assert_eq!(err_v["trust_publication"], "recorded");
    assert_eq!(err_v["trust_state_may_be_recorded"], true);
    assert_eq!(err_v["identity_commit"]["output_failed"], true);
    assert_eq!(err_v["identity_commit"]["os_errno"], 28);
    assert_eq!(err_v["identity_commit"]["snapshot_revision"], 1);

    // Case B: admit succeeds, then stdout fails with BrokenPipe in text mode.
    let admit_f = write_json_in(
        dir.path(),
        &admit_payload(
            "agent-c",
            "inst-c",
            "bind-c",
            "grant-c",
            "ev-pipe",
            "tool.invoke",
            "tool/write-c",
            1,
        ),
    );
    let admit_args = vec![
        "trust".to_owned(),
        "identity-commit".to_owned(),
        "admit".to_owned(),
        "--root".to_owned(),
        root_s.to_owned(),
        "--input".to_owned(),
        admit_f.path().to_str().unwrap().to_owned(),
        "--lang".to_owned(),
        "en".to_owned(),
    ];
    let mut broken_pipe = FailingWriter {
        err_kind: io::ErrorKind::BrokenPipe,
        raw_os_error: None,
    };
    let mut err_txt = Vec::new();
    let outcome_pipe = {
        let _guard = EnvGuard::capture(Some(AGENT_C_TOKEN));
        swarm_cli::run_detailed(&admit_args, "en", &mut broken_pipe, &mut err_txt)
    };
    assert_eq!(outcome_pipe.code, 3);
    let err_s = String::from_utf8_lossy(&err_txt);
    assert!(
        err_s.contains("output_failed=true")
            && err_s.contains("admitted=true")
            && err_s.contains("operation=tool.invoke")
            && err_s.contains("io_kind=BrokenPipe"),
        "expected structured text-mode output-failure markers, got: {err_s}"
    );
}
