//! P109 r2, Linux. Ordinary storage double for C1, policy parser for C7.
//! Managed validation needs the real CLI and I0 workspace (separate recipe step).
#![cfg(target_os = "linux")]
#[path = "support/task_report.rs"]
mod support;

use serde_json::{json, Value};
use std::fs;
use swarm_engine::{
    normalize_validation_policy, RootStore, SystemEnvironment, ValidationPolicyLimits,
};

/// Compare the same report and explicit operator assertions with only the
/// requested file changed. A report-only PASS is a deliberately blind fixture
/// assertion. Acceptance without the file characterizes the gap, never a rule.
#[test]
fn swl_p109_gap_report_only_gate_can_accept_missing_file() {
    for present in [true, false] {
        let f = support::Fixture::new();
        let path = f.root.join("delivery.txt");
        if present {
            fs::write(&path, b"expected").unwrap();
        }
        assert_eq!(path.try_exists().unwrap(), present);
        let mut s = RootStore::open(&f.root, true).unwrap();
        let edit = json!({"schema_version":1,"event_id":"declare","expected_revision":2,
            "id":"task","deliverable":"delivery.txt"});
        s.execute_external(
            &f.work,
            "task.update",
            &serde_json::to_vec(&edit).unwrap(),
            &mut SystemEnvironment,
        )
        .unwrap();
        let mut submit: Value = serde_json::from_slice(&f.request("submit")).unwrap();
        submit["expected_revision"] = json!(3);
        let w = s
            .execute_external(
                &f.work,
                "task.submit",
                &serde_json::to_vec(&submit).unwrap(),
                &mut SystemEnvironment,
            )
            .unwrap()
            .result
            .work;
        let t = &w.tasks.as_ref().unwrap()[0];
        assert_eq!(t.status, "submitted");
        assert_eq!(t.deliverable, "delivery.txt");
        assert!(t
            .validation_policy
            .as_ref()
            .is_none_or(|p| p.controls.as_ref().is_none_or(Vec::is_empty)));
        assert!(t.automatic_validation.is_none() && t.gate.is_none());
        let accept = |rev: i64, event: &str| {
            serde_json::to_vec(&json!({
            "schema_version":1,"event_id":event,"expected_revision":rev,"id":"task","status":"accepted"
        })).unwrap()
        };
        let refusal = s
            .execute_external(
                &f.work,
                "task.update",
                &accept(w.revision, "no-gate"),
                &mut SystemEnvironment,
            )
            .err()
            .unwrap();
        assert_eq!(refusal.code(), "gate-evidence-invalid");
        assert_eq!(s.read_work(&f.work).unwrap(), w);

        // Same manual gate shape as tests/rust_manual_mission.py::gate.
        let mut checks: Vec<_> = t.plan_checks.as_ref().unwrap().iter().map(|(id,phase)|
            json!({"id":id,"gate":phase,"mandatory":true,"severity":"minor","penalty":1,"max_penalty":100})).collect();
        checks.push(json!({"id":"fixture-blocking","domain":"quality","gate":"delivery","mandatory":true,"severity":"minor","penalty":1,"max_penalty":100}));
        let results: Vec<_> = checks
            .iter()
            .map(|c| json!({"id":c["id"],"status":"PASS","count":0,"evidence":["handoff.md"]}))
            .collect();
        let request = json!({"schema_version":1,"event_id":"gate","expected_revision":w.revision,
            "task_id":"task","phase":"delivery","name":"Report only","document":{
                "method_version":"3","scope_id":"task","artifacts":{"handoff.md":submit["report_sha256"]},
                "domains":{"quality":1},"checks":checks,"results":results}});
        let gated = s
            .execute_external(
                &f.work,
                "gate",
                &serde_json::to_vec(&request).unwrap(),
                &mut SystemEnvironment,
            )
            .unwrap()
            .result
            .work;
        assert_eq!(gated.tasks.as_ref().unwrap()[0].status, "submitted");
        s.execute_external(
            &f.work,
            "task.update",
            &accept(gated.revision, "accept"),
            &mut SystemEnvironment,
        )
        .unwrap();
        let saved = s.read_work(&f.work).unwrap();
        assert_eq!(saved.tasks.as_ref().unwrap()[0].status, "accepted");
        assert_eq!(path.try_exists().unwrap(), present);
        s.close().unwrap();
    }
}

/// Only the control identifier changes. The reserved name is checked after
/// whitespace normalization, independently of CLI parsing and execution.
#[test]
fn swl_p109_reserved_control_id() {
    let limits = ValidationPolicyLimits::legacy_go();
    let policy = |id: &str| {
        serde_json::from_value(json!({"mode":"human","controls":[{
        "id":id,"criteria":[1],"justification":"Check required handoff file",
        "command":["python3","-c","from pathlib import Path; raise SystemExit(not Path('handoff.md').is_file())"]
    }]})).unwrap()
    };
    for id in ["deliverable", " deliverable "] {
        normalize_validation_policy(policy("file-present"), &limits).unwrap();
        assert_eq!(
            normalize_validation_policy(policy(id), &limits)
                .unwrap_err()
                .reason(),
            "policy-control-id-reserved"
        );
    }
}
