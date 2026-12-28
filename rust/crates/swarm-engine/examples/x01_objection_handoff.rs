//! Offline X_01 comparator. Reports preservation of evidence, never approval.
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    env, fs::File,
    io::{self, Read, Write},
    process::ExitCode,
};

const MAX_BYTES: u64 = 1024 * 1024;

#[derive(Debug, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Scope {
    candidate: String,
    task: String,
    criterion: String,
    claim: String,
    manifest: String,
    attempt: String,
}

#[derive(Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
enum Treatment {
    Open,
    Upheld,
    Refuted,
    NonMaterial,
}

#[derive(Debug, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
struct Objection {
    id: String,
    premise: String,
    original_ref: String,
    consequence_ref: String,
    treatment: Treatment,
    disposition_ref: Option<String>,
}

#[derive(Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
enum Source {
    IndependentManifest,
    RecipientObservation,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Record {
    version: u32,
    source: Source,
    complete: bool,
    scope: Scope,
    objections: Vec<Objection>,
}

#[derive(Debug, PartialEq, Eq, Serialize)]
struct Comparison {
    coverage: &'static str,
    disposition: &'static str,
    missing: Vec<String>,
    changed: Vec<String>,
    unexpected: Vec<String>,
}

fn reference(value: &str) -> bool {
    !value.is_empty() && value.len() <= 256 &&
        value.bytes().all(|b| b.is_ascii_graphic())
}

fn index(record: &Record) -> Result<BTreeMap<&str, &Objection>, &'static str> {
    let s = &record.scope;
    if record.version != 1 || !record.complete {
        return Err("unknown_version_or_incomplete_observation");
    }
    if ![&s.candidate, &s.task, &s.criterion, &s.claim, &s.manifest, &s.attempt]
        .iter().all(|value| reference(value))
    {
        return Err("invalid_scope");
    }
    let mut entries = BTreeMap::new();
    for o in &record.objections {
        if ![&o.id, &o.premise, &o.original_ref, &o.consequence_ref]
            .iter().all(|value| reference(value))
        {
            return Err("invalid_objection_reference");
        }
        let resolved = o.treatment != Treatment::Open;
        if resolved != o.disposition_ref.is_some()
            || o.disposition_ref.as_deref().is_some_and(|value| !reference(value))
        {
            return Err("invalid_disposition_reference");
        }
        if entries.insert(o.id.as_str(), o).is_some() {
            return Err("duplicate_objection_id");
        }
    }
    Ok(entries)
}

fn compare(expected: &Record, received: &Record) -> Result<Comparison, &'static str> {
    if expected.source != Source::IndependentManifest || received.source != Source::RecipientObservation {
        return Err("wrong_input_roles");
    }
    if expected.scope != received.scope {
        return Err("scope_mismatch");
    }
    let source = index(expected)?;
    let actual = index(received)?;
    let mut missing = Vec::new();
    let mut changed = Vec::new();
    for (id, objection) in &source {
        match actual.get(id) {
            None => missing.push((*id).to_owned()),
            Some(observed) if observed != objection => changed.push((*id).to_owned()),
            Some(_) => {}
        }
    }
    let unexpected: Vec<_> = actual.keys().filter(|id| !source.contains_key(**id))
        .map(|id| (*id).to_owned()).collect();
    let matched = missing.is_empty() && changed.is_empty() && unexpected.is_empty();
    let disposition = if !matched {
        "hold_transfer"
    } else if source.values().any(|o| o.treatment == Treatment::Upheld) {
        "claim_opposed"
    } else if source.values().any(|o| o.treatment == Treatment::Open) {
        "await_arbitration"
    } else {
        "ready_for_review"
    };
    Ok(Comparison {
        coverage: if matched { "matched" } else { "different" },
        disposition, missing, changed, unexpected,
    })
}

fn read_record(path: &std::ffi::OsStr) -> Result<Record, &'static str> {
    let file = File::open(path).map_err(|_| "unreadable_input")?;
    let mut bytes = Vec::new();
    file.take(MAX_BYTES + 1).read_to_end(&mut bytes).map_err(|_| "unreadable_input")?;
    if bytes.len() as u64 > MAX_BYTES { return Err("input_too_large"); }
    serde_json::from_slice(&bytes).map_err(|_| "invalid_json_or_shape")
}

fn run() -> Result<u8, &'static str> {
    let args: Vec<_> = env::args_os().skip(1).collect();
    let [manifest, observation] = args.as_slice() else { return Err("expected_two_paths"); };
    let out = compare(&read_record(manifest)?, &read_record(observation)?)?;
    let mut stream = io::stdout().lock();
    serde_json::to_writer(&mut stream, &out).map_err(|_| "output_error")?;
    writeln!(stream).map_err(|_| "output_error")?;
    Ok(if out.coverage == "matched" { 0 } else { 1 })
}

fn main() -> ExitCode {
    match run() {
        Ok(code) => ExitCode::from(code),
        Err(reason) => {
            eprintln!("X_01 non_evaluable: {reason}");
            ExitCode::from(2)
        }
    }
}
