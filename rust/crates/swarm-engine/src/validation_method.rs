//! Provisional native method data, never execution or independent authority.
//!
//! Version 1 remains inactive. Version 2 describes operator source and a declared
//! runtime; actual authority requires canonical Root provenance and held custody.
//! It does not infer arbitrary imports or semantic immunity from candidate code.
//! Historical Go generators and archive shapes do not define this extension.
use serde::{
    de::{Error as _, MapAccess, Visitor},
    Deserialize, Deserializer, Serialize,
};
use std::{
    collections::{btree_map::Entry, BTreeMap},
    fmt,
};

/// Operator-supplied method declaration; representation alone grants no authority.
///
/// `entry` must name a file in `files`; keys are canonical relative slash paths
/// and values retain exact UTF-8 source text. No host/candidate file is read.
/// Decoding rejects unknown fields/types and duplicate file names. Callers must
/// validate representation and actual Root origin/custody: these bytes alone
/// grant no rights, method installation or semantic security guarantee.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ValidationMethod {
    pub version: u32,
    pub entry: String,
    #[serde(deserialize_with = "unique_files")]
    pub files: BTreeMap<String, String>,
    /// Explicit operator revision; version 2 requires a positive value.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub revision: u64,
    /// Version 2 runtime declaration; values are observed privately at admission.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub runtime: Option<MethodRuntime>,
}
fn is_zero(value: &u64) -> bool {
    *value == 0
}

/// Operator-selected runtime closure, not a permission or inferred dependency list.
/// Read paths are canonicalized/observed outside candidate/Root by the store;
/// environment names must be allowed by current persisted launch policy. Values
/// come from the admitting operator process, stay in the private source record,
/// and are never inherited afresh by the evaluator. No PATH fallback is implied.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MethodRuntime {
    pub read_paths: Vec<String>,
    pub environment: Vec<String>,
}

/// Decode all file entries without JSON map overwrite, preserving text exactly.
/// Duplicate keys, non-string values and non-map input return safe codec errors;
/// no IO, normalization, policy ceiling or partial application occurs.
fn unique_files<'de, D: Deserializer<'de>>(d: D) -> Result<BTreeMap<String, String>, D::Error> {
    struct Files;
    impl<'de> Visitor<'de> for Files {
        type Value = BTreeMap<String, String>;
        fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
            f.write_str("a map of unique relative paths to UTF-8 source text")
        }
        fn visit_map<M: MapAccess<'de>>(self, mut map: M) -> Result<Self::Value, M::Error> {
            let mut files = BTreeMap::new();
            while let Some((name, text)) = map.next_entry::<String, String>()? {
                match files.entry(name) {
                    Entry::Vacant(e) => {
                        e.insert(text);
                    }
                    Entry::Occupied(_) => return Err(M::Error::custom("method-file-duplicate")),
                }
            }
            Ok(files)
        }
    }
    d.deserialize_map(Files)
}

/// Check only the method representation, never authority or closure completeness.
/// Versions 1/2 are transport invariants. Paths forbid aliases/NUL and ancestor
/// file conflicts; entry must exist. No source bytes are changed, executed or
/// persisted and no new operator limit is introduced. Success is insufficient
/// for admission: version1 refuses; version2 requires verified Root custody.
impl ValidationMethod {
    /// Validate version, entry and nonaliasing file paths without IO or grants.
    /// Returns a static representation cause; a valid value alone grants no consumer.
    pub(crate) fn validate(&self) -> Result<(), &'static str> {
        fn path(s: &str) -> bool {
            !s.contains('\0') && s.split('/').all(|c| !c.is_empty() && c != "." && c != "..")
        }
        if self.version != 1 && self.version != 2 {
            return Err("policy-method-version-unsupported");
        }
        if !path(&self.entry) || !self.files.contains_key(&self.entry) {
            return Err("policy-method-entry-invalid");
        }
        for name in self.files.keys() {
            if !path(name) {
                return Err("policy-method-path-invalid");
            }
            for (pos, _) in name.match_indices('/') {
                if self.files.contains_key(&name[..pos]) {
                    return Err("policy-method-file-conflict");
                }
            }
        }
        if self.version == 2 {
            let runtime = self
                .runtime
                .as_ref()
                .ok_or("policy-method-runtime-required")?;
            if self.revision == 0 || runtime.read_paths.is_empty() {
                return Err("policy-method-runtime-required");
            }
            let mut names = std::collections::BTreeSet::new();
            for name in &runtime.environment {
                if name.is_empty()
                    || name.contains('=')
                    || name.contains('\0')
                    || !names.insert(name)
                {
                    return Err("policy-method-environment-invalid");
                }
            }
            let mut paths = std::collections::BTreeSet::new();
            for name in &runtime.read_paths {
                if !std::path::Path::new(name).is_absolute()
                    || name.contains('\0')
                    || !paths.insert(name)
                {
                    return Err("policy-method-runtime-path-invalid");
                }
            }
        }
        Ok(())
    }

    /// Whether this representation requests the bounded held-runtime contract.
    /// A true result alone grants no admission: stored source and current rights
    /// still need independent verification by the Root and native execution gate.
    pub(crate) fn supported(&self) -> bool {
        self.version == 2
    }
}

/// Projection default for an absent/null optional proposal, matching legacy DTO
/// null semantics. This is not a method default, grant or fallback implementation.
pub(crate) fn absent() -> serde_json::Value {
    serde_json::Value::Null
}

/// Preserve a non-null method through strict native request projection.
/// Validate raw bytes before converting to Value, so duplicate/unknown members
/// cannot be dropped by Go object projection or map overwrite. Errors retain the
/// typed codec cause without contents. No persistence/execution/authority occurs;
/// policy normalization and actual Root custody remain separate requirements.
pub(crate) fn project(
    raw: &[u8],
) -> Result<Option<serde_json::Value>, swarm_wire_json::projection::Error> {
    use swarm_wire_json::projection::Error;
    let value: ValidationMethod = serde_json::from_slice(raw).map_err(Error::Json)?;
    value.validate().map_err(Error::Invalid)?;
    serde_json::to_value(value).map(Some).map_err(Error::Json)
}

/// Raw object members preserve every occurrence before legacy Go-style merging.
/// Keys are decoded by the shared wire codec; values remain syntax-checked raw
/// JSON. This examines only policy/controls or checks/controls contract paths.
struct Members(Vec<(String, Box<serde_json::value::RawValue>)>);
impl<'de> Deserialize<'de> for Members {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct Object;
        impl<'de> Visitor<'de> for Object {
            type Value = Members;
            fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
                f.write_str("an object")
            }
            fn visit_map<M: MapAccess<'de>>(self, mut map: M) -> Result<Members, M::Error> {
                let mut members = Vec::new();
                while let Some(pair) = map.next_entry()? {
                    members.push(pair);
                }
                Ok(Members(members))
            }
        }
        d.deserialize_map(Object)
    }
}

/// Walk one controls array without overwriting duplicate control members.
/// Version1 refuses; version2 rejects ambiguous control members, including a
/// later parent/member that would erase it. Null/absence retain existing semantics;
/// malformed JSON/types keep their original codec cause. No IO or mutation.
fn guard_controls(raw: &[u8]) -> Result<bool, serde_json::Error> {
    let controls: Option<Vec<Box<serde_json::value::RawValue>>> = swarm_wire_json::decode(raw)?;
    let mut any = false;
    for control in controls.into_iter().flatten() {
        let fields: Option<Members> = swarm_wire_json::decode(control.get().as_bytes())?;
        let mut seen = std::collections::BTreeSet::new();
        let mut duplicate = false;
        let mut native = false;
        for (key, value) in fields.into_iter().flat_map(|m| m.0) {
            let key = crate::model_wire::fold(&key);
            duplicate |= !seen.insert(key.clone());
            if key == "METHOD" && value.get() != "null" {
                let method: ValidationMethod = serde_json::from_str(value.get())?;
                method.validate().map_err(serde_json::Error::custom)?;
                if !method.supported() {
                    return Err(serde_json::Error::custom(
                        "policy-method-consumer-unavailable",
                    ));
                }
                native = true;
            }
        }
        if native && duplicate {
            return Err(serde_json::Error::custom("policy-method-ambiguous-control"));
        }
        any |= native;
    }
    Ok(any)
}

/// Inspect ordinary policy paths before legacy merge can erase or change a
/// native method. All occurrences/casefolded keys are retained. Version 1 remains
/// unavailable; version 2 requires unambiguous control/policy parents. Legacy
/// null/absence and unrelated strings/objects retain their existing semantics.
/// Original syntax/type errors propagate; no IO, mutation or authority occurs.
pub(crate) fn guard_request(raw: &[u8]) -> Result<(), serde_json::Error> {
    let fields: Option<Members> = swarm_wire_json::decode(raw)?;
    let mut policy_count = 0;
    let mut any = false;
    let mut ambiguous = false;
    for (key, value) in fields.into_iter().flat_map(|m| m.0) {
        if crate::model_wire::fold(&key) != "VALIDATION_POLICY" {
            continue;
        }
        policy_count += 1;
        let policy: Option<Members> = swarm_wire_json::decode(value.get().as_bytes())?;
        let mut seen = std::collections::BTreeSet::new();
        for (key, value) in policy.into_iter().flat_map(|m| m.0) {
            let key = crate::model_wire::fold(&key);
            ambiguous |= !seen.insert(key.clone());
            if key == "CONTROLS" {
                any |= guard_controls(value.get().as_bytes())?;
            }
        }
    }
    if any && (policy_count > 1 || ambiguous) {
        return Err(serde_json::Error::custom("policy-method-ambiguous-policy"));
    }
    Ok(())
}

/// Inspect all planning checks before Go duplicate/map merge loses proposals.
/// Requirement names are exact map keys; contract names share codec folding.
/// Native methods reject duplicate checks/requirement parents; legacy semantics
/// outside native-method declarations stay unchanged. Syntax/trailing/type errors
/// retain causes, and no unrelated method-named payload is recursively scanned.
pub(crate) fn guard_planning(raw: &[u8]) -> Result<(), serde_json::Error> {
    let fields: Option<Members> = swarm_wire_json::decode(raw)?;
    let mut count = 0;
    let mut any = false;
    let mut ambiguous = false;
    for (key, value) in fields.into_iter().flat_map(|m| m.0) {
        if crate::model_wire::fold(&key) != "CHECKS" {
            continue;
        }
        count += 1;
        let checks: Option<Members> = swarm_wire_json::decode(value.get().as_bytes())?;
        let mut seen = std::collections::BTreeSet::new();
        for (key, value) in checks.into_iter().flat_map(|m| m.0) {
            ambiguous |= !seen.insert(key);
            any |= guard_controls(value.get().as_bytes())?;
        }
    }
    if any && (count > 1 || ambiguous) {
        return Err(serde_json::Error::custom("policy-method-ambiguous-checks"));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ValidationControl, ValidationPolicy, ValidationPolicyLimits};

    /// Explicit synthetic text; no method, file, model or permission is executed.
    fn proposal() -> serde_json::Value {
        serde_json::json!({"version":1,"entry":"ci/check.py","files":{"ci/check.py":"print('exact')\n"}})
    }
    /// Public request codec followed by normalizer; never a supplied success DTO.
    fn request(method: Option<serde_json::Value>) -> Vec<u8> {
        let mut control = serde_json::json!({"id":"control","command":["python3","ci/check.py"],
            "criteria":[1],"justification":"Observe the explicit fixture input"});
        if let Some(v) = method {
            control["method"] = v;
        }
        serde_json::to_vec(&serde_json::json!({"schema_version":1,"event_id":"method-fixture",
            "expected_revision":1,"id":"task","validation_policy":{"mode":"automatic","controls":[control]}})).unwrap()
    }
    #[test]
    fn native_method_legacy_null_witness_and_recovery() {
        let limits = ValidationPolicyLimits::legacy_go();
        let legacy = crate::decode_external_request(&request(None)).unwrap();
        let before = crate::encode_request(&legacy).unwrap();
        let good =
            crate::normalize_validation_policy(legacy.validation_policy.clone().unwrap(), &limits)
                .unwrap();
        let null = crate::decode_external_request(&request(Some(serde_json::Value::Null))).unwrap();
        assert_eq!(crate::encode_request(&null).unwrap(), before);
        assert!(crate::decode_external_request(&request(Some(proposal()))).is_err());
        let proposed: crate::Request = serde_json::from_slice(&request(Some(proposal()))).unwrap();
        assert_eq!(
            proposed
                .validation_policy
                .as_ref()
                .unwrap()
                .controls
                .as_ref()
                .unwrap()[0]
                .method
                .as_ref()
                .unwrap()
                .files["ci/check.py"],
            "print('exact')\n"
        );
        for mode in ["automatic", "human"] {
            let mut policy = proposed.validation_policy.clone().unwrap();
            policy.mode = mode.into();
            assert_eq!(
                crate::normalize_validation_policy(policy, &limits)
                    .unwrap_err()
                    .reason(),
                "policy-method-consumer-unavailable"
            );
        }
        assert_eq!(crate::encode_request(&legacy).unwrap(), before);
        assert_eq!(
            crate::normalize_validation_policy(legacy.validation_policy.unwrap(), &limits).unwrap(),
            good
        );
    }
    #[test]
    fn native_method_unknown_malformed_and_duplicate_never_become_legacy() {
        serde_json::from_value::<ValidationMethod>(proposal()).unwrap();
        let mut unknown = proposal();
        unknown["unexpected"] = true.into();
        let mut wrong_files = proposal();
        wrong_files["files"]["ci/check.py"] = serde_json::json!({"text":"not a string"});
        let mut wrong_version = proposal();
        wrong_version["version"] = "1".into();
        let mut missing = proposal();
        missing.as_object_mut().unwrap().remove("entry");
        for bad in [
            serde_json::json!({}),
            serde_json::json!([]),
            serde_json::json!(true),
            serde_json::json!("method"),
            unknown,
            wrong_files,
            wrong_version,
            missing,
        ] {
            assert!(crate::decode_external_request(&request(Some(bad))).is_err());
        }
        let raw = r#"{"version":1,"entry":"a","files":{"a":"first","a":"last"}}"#;
        assert!(serde_json::from_str::<ValidationMethod>(raw).is_err());
        assert!(project(raw.as_bytes()).is_err());
        crate::decode_external_request(&request(None)).unwrap();
    }
    #[test]
    fn native_method_work_projection_preserves_proposals_and_rejects_unknowns() {
        // Work projection is deliberately Go-compatible elsewhere; this new raw
        // member must retain its complete shape until the strict native decoder.
        let control = serde_json::json!({"id":"control","method":proposal()});
        let decoded: ValidationControl = crate::work::decode(
            &serde_json::to_vec(&control).unwrap(),
            crate::models::shape_validation_control(),
        )
        .unwrap();
        assert_eq!(
            serde_json::to_value(decoded.method.unwrap()).unwrap(),
            proposal()
        );
        let mut bad = control;
        bad["method"]["unknown_nested"] = serde_json::json!({"ignored":true});
        assert!(crate::work::decode::<ValidationControl>(
            &serde_json::to_vec(&bad).unwrap(),
            crate::models::shape_validation_control()
        )
        .is_err());
    }
    #[test]
    fn native_method_paths_and_version_are_representation_not_authority() {
        let good: ValidationMethod = serde_json::from_value(proposal()).unwrap();
        good.validate().unwrap();
        for path in ["", "/a", "../a", "a/../b", "a//b", "a/./b", "a/", "a\0b"] {
            let mut bad = good.clone();
            bad.entry = path.into();
            bad.files.insert(path.into(), String::new());
            assert!(bad.validate().is_err());
        }
        let mut bad = good.clone();
        bad.version = 9;
        assert_eq!(bad.validate(), Err("policy-method-version-unsupported"));
        let mut bad = good.clone();
        bad.files.insert("ci".into(), String::new());
        assert_eq!(bad.validate(), Err("policy-method-file-conflict"));
        let mut bad = good;
        bad.files.clear();
        assert_eq!(bad.validate(), Err("policy-method-entry-invalid"));
    }
    #[test]
    fn native_method_direct_dto_refuses_before_policy_mutation() {
        let method: ValidationMethod = serde_json::from_value(proposal()).unwrap();
        let mut policy = ValidationPolicy {
            mode: "automatic".into(),
            controls: Some(vec![ValidationControl {
                method: Some(method),
                ..Default::default()
            }]),
            actor: "original actor".into(),
            authorized_at: "original timestamp".into(),
        };
        let original = policy.clone();
        assert_eq!(
            crate::normalize_validation_policy(
                policy.clone(),
                &ValidationPolicyLimits::legacy_go()
            )
            .unwrap_err()
            .reason(),
            "policy-method-consumer-unavailable"
        );
        assert_eq!(policy, original);
        policy.controls.as_mut().unwrap()[0]
            .method
            .as_mut()
            .unwrap()
            .version = 9;
        assert_eq!(
            crate::normalize_validation_policy(policy, &ValidationPolicyLimits::legacy_go())
                .unwrap_err()
                .reason(),
            "policy-method-version-unsupported"
        );
    }

    #[test]
    fn native_method_parent_merge_cannot_erase_a_proposed_control() {
        let method = serde_json::to_string(&proposal()).unwrap();
        let control = format!(r#"{{"id":"control","method":{method}}}"#);
        // The first non-null proposal must refuse before later Go-style fields
        // can clear the control, policy, or entire checks list into legacy.
        for raw in [
            format!(
                r#"{{"validation_policy":{{"controls":[{control}]}},"validation_policy":null}}"#
            ),
            format!(r#"{{"validation_policy":{{"controls":[{control}],"controls":null}}}}"#),
            format!(
                r#"{{"validation_policy":{{"controls":[{{"method":{method},"method":null}}]}}}}"#
            ),
        ] {
            assert!(
                crate::decode_request(raw.as_bytes()).is_err(),
                "a method proposal was erased by merge"
            );
        }
        let raw = format!(r#"{{"checks":{{"req-1":[{control}]}},"checks":null}}"#);
        assert!(
            crate::decode_planning_request(raw.as_bytes()).is_err(),
            "planning merge erased the method"
        );
    }

    #[test]
    fn native_method_metadata_refusal_preserves_work_and_legacy_recovery() {
        let mut work = crate::Work {
            id: "work".into(),
            schema_version: 1,
            revision: 1,
            tasks: Some(vec![crate::Task {
                id: "task".into(),
                title: "Task".into(),
                deliverable: "Report".into(),
                status: "todo".into(),
                criteria: Some(vec!["criterion".into()]),
                ..Default::default()
            }]),
            ..Default::default()
        };
        let context = crate::DefinitionContext {
            actor: "fixture-operator",
            authorized_at: "2026-11-09T15:00:00Z",
            task_limits: crate::TaskDefinitionLimits::legacy_go(),
            policy_limits: ValidationPolicyLimits::legacy_go(),
        };
        let before = crate::encode_model(&work).unwrap();
        let r: crate::Request = serde_json::from_slice(&request(Some(proposal()))).unwrap();
        assert_eq!(
            crate::apply_task_metadata(&mut work, &r, &context)
                .unwrap_err()
                .reason(),
            "policy-method-consumer-unavailable"
        );
        assert_eq!(crate::encode_model(&work).unwrap(), before);
        let legacy = crate::decode_external_request(&request(None)).unwrap();
        crate::apply_task_metadata(&mut work, &legacy, &context).unwrap();
        assert!(work.tasks.as_ref().unwrap()[0].validation_policy.is_some());
        assert_eq!(work.revision, 1); // Pure metadata does not record a transaction/event.
    }

    #[test]
    fn native_method_guards_cover_case_escaped_keys_and_both_duplicate_orders() {
        let method = serde_json::to_string(&proposal()).unwrap();
        for key in ["method", "METHOD", r"m\u0065thod"] {
            let control = format!(r#"{{"{key}":{method}}}"#);
            let req = format!(r#"{{"VALIDATION_POLICY":{{"CONTROLS":[{control}]}}}}"#);
            assert!(crate::decode_request(req.as_bytes()).is_err());
            let planning = format!(r#"{{"chec\u006bs":{{"req-1":[{control}]}}}}"#);
            assert!(crate::decode_planning_request(planning.as_bytes()).is_err());
            for fields in [
                format!(r#""method":null,"{key}":{method}"#),
                format!(r#""{key}":{method},"method":null"#),
            ] {
                let req = format!(r#"{{"validation_policy":{{"controls":[{{{fields}}}]}}}}"#);
                assert!(crate::decode_request(req.as_bytes()).is_err());
            }
        }
        for fields in [
            format!(r#""checks":null,"checkſ":{{"req-1":[{{"method":{method}}}]}}"#),
            format!(r#""checKs":{{"req-1":[{{"method":{method}}}]}},"checks":null"#),
            format!(r#""checks":{{"req-1":null,"req-1":[{{"method":{method}}}]}}"#),
            format!(r#""checks":{{"req-1":[{{"method":{method}}}],"req-1":null}}"#),
        ] {
            assert!(crate::decode_planning_request(format!("{{{fields}}}").as_bytes()).is_err());
        }
    }

    #[test]
    fn native_method_guards_preserve_legacy_paths_and_original_json_errors() {
        for raw in [
            br#"{}"#.as_slice(),
            br#"null"#,
            br#"{"validation_policy":null}"#,
            br#"{"validation_policy":{"controls":[{"method":null}]}}"#,
            br#"{"title":"method { not a JSON member }"}"#,
        ] {
            assert!(guard_request(raw).is_ok());
        }
        assert!(guard_request(br#"{"other":{"method":{"not":"a control"}}}"#).is_ok());
        assert!(
            guard_planning(br#"{"other":{"method":true},"checks":{"r":[{"method":null}]}}"#)
                .is_ok()
        );
        for raw in [
            br#"{"checks":[]}"#.as_slice(),
            br#"{"checks":{"r":{}}}"#,
            br#"{"checks":{"r":[{"method":{}}]}}"#,
            br#"{} trailing"#,
            br#"{"checks":"#,
        ] {
            assert!(guard_planning(raw).is_err());
        }
        assert!(guard_request(br#"{} trailing"#).is_err());
        assert!(guard_request(br#"{"validation_policy":{"controls":{}}}"#).is_err());
    }
    #[test]
    fn held_method_v2_public_decode_retains_source_and_refuses_ambiguous_parents() {
        let mut method = proposal();
        method["version"] = 2.into();
        method["revision"] = 1.into();
        method["runtime"] =
            serde_json::json!({"read_paths":["/usr/bin/python3"],"environment":["PATH"]});
        let decoded = crate::decode_external_request(&request(Some(method.clone()))).unwrap();
        assert_eq!(
            serde_json::to_value(
                decoded.validation_policy.unwrap().controls.unwrap()[0]
                    .method
                    .as_ref()
                    .unwrap()
            )
            .unwrap(),
            method
        );
        let m = serde_json::to_string(&method).unwrap();
        for raw in [
            format!(
                r#"{{"validation_policy":{{"controls":[{{"method":{m}}}]}},"validation_policy":null}}"#
            ),
            format!(r#"{{"validation_policy":{{"controls":[{{"method":{m},"METHOD":null}}]}}}}"#),
            format!(r#"{{"validation_policy":{{"controls":[{{"method":{m}}}],"controls":null}}}}"#),
        ] {
            assert!(crate::decode_request(raw.as_bytes()).is_err());
        }
        let raw = format!(r#"{{"checks":{{"r":[{{"method":{m}}}]}},"checks":null}}"#);
        assert!(crate::decode_planning_request(raw.as_bytes()).is_err());
        let raw = format!(r#"{{"checks":{{"r":[{{"method":{m}}}]}}}}"#);
        assert!(crate::decode_planning_request(raw.as_bytes()).is_ok());
        // A refused proposal does not poison a subsequent well-formed request.
        assert!(crate::decode_external_request(&request(Some(method))).is_ok());
    }
}
