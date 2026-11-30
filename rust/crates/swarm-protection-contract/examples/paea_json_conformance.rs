//! Offline conformance check for the PAEA JSON document decoder.
//! Reads only compiled-in fixtures and reports static failure codes to stdout.

use serde_json::{json, Value};
use std::{
    collections::BTreeMap,
    io::{self, Write},
    process::ExitCode,
};
use swarm_protection_contract::{canonicalize, decode_document};

const VECTORS: &str = include_str!("../../../../tests/fixtures/paea/contract-v1.json");

#[derive(Default)]
struct Report {
    checked: usize,
    failed: usize,
    groups: BTreeMap<&'static str, Failure>,
}

struct Failure {
    first: String,
    repeats: usize,
    last: String,
}

impl Report {
    /// Record a named fixture check. Failure codes identify repeated outcomes.
    fn record(&mut self, context: String, result: Result<(), &'static str>) {
        self.checked += 1;
        if let Err(code) = result {
            self.failed += 1;
            self.groups
                .entry(code)
                .and_modify(|failure| {
                    failure.repeats += 1;
                    failure.last.clone_from(&context);
                })
                .or_insert_with(|| Failure {
                    first: context.clone(),
                    repeats: 0,
                    last: context,
                });
        }
    }

    /// Write aggregate outcomes without printing input documents.
    fn finish(&self, out: &mut impl Write) -> io::Result<()> {
        for (code, failure) in &self.groups {
            writeln!(
                out,
                "error={code} first={} repeats={} last={}",
                failure.first, failure.repeats, failure.last
            )?;
        }
        let verdict = if self.passed() { "PASS" } else { "FAIL" };
        writeln!(
            out,
            "verdict={verdict} checked={} failed={}",
            self.checked, self.failed
        )
    }

    /// An empty run and any failed check both fail qualification.
    fn passed(&self) -> bool {
        self.checked > 0 && self.failed == 0
    }
}

/// Match the independent canonical bytes and digest for a known valid document.
fn matches_vector(raw: &[u8], vector: &Value) -> Result<(), &'static str> {
    let doc = decode_document(raw).map_err(|error| error.code())?;
    let canonical = canonicalize(&doc.proposal, &doc.context).map_err(|error| error.code())?;
    let bytes_match = vector["canonical"].as_str().map(str::as_bytes) == Some(canonical.bytes());
    let digest_matches = vector["action_digest"].as_str() == Some(canonical.digest());
    if bytes_match && digest_matches {
        Ok(())
    } else {
        Err("canonical-vector-mismatch")
    }
}

/// Check the valid vector, two schema refusals and recovery on the same witness.
fn check_vector(report: &mut Report, index: usize, vector: &Value) {
    let mut document = json!({"proposal": vector["proposal"], "context": vector["context"]});
    let valid = document.to_string();
    let control = matches_vector(valid.as_bytes(), vector);
    report.record(format!("vector-{index}/control"), control);
    if control.is_err() {
        return;
    }

    let mut unknown_field = document.clone();
    unknown_field["unexpected"] = json!(true);
    document["proposal"]["schema_version"] = Value::Null;
    for (label, invalid) in [("unknown-field", unknown_field), ("null-version", document)] {
        let result = match decode_document(invalid.to_string().as_bytes()) {
            Ok(_) => Err("invalid-document-accepted"),
            Err(error) if error.code() == "protection-document-invalid" => Ok(()),
            Err(error) => Err(error.code()),
        };
        report.record(format!("vector-{index}/{label}"), result);
        report.record(
            format!("vector-{index}/{label}/recovery"),
            matches_vector(valid.as_bytes(), vector),
        );
    }
}

/// Run the built-in corpus. Invalid or empty corpus is an explicit failure.
fn run(out: &mut impl Write) -> io::Result<bool> {
    writeln!(out, "stage=paea-json-conformance")?;
    let mut report = Report::default();
    match serde_json::from_str::<Value>(VECTORS) {
        Ok(corpus) => match corpus["vectors"].as_array() {
            Some(vectors) if !vectors.is_empty() => {
                for (index, vector) in vectors.iter().enumerate() {
                    check_vector(&mut report, index + 1, vector);
                }
            }
            _ => report.record("corpus".into(), Err("missing-vectors")),
        },
        Err(_) => report.record("corpus".into(), Err("invalid-corpus")),
    }
    report.finish(out)?;
    out.flush()?;
    Ok(report.passed())
}

/// Surface failure to callers even when the output stream cannot be flushed.
fn main() -> ExitCode {
    match run(&mut io::stdout().lock()) {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(_) => {
            let _ = writeln!(io::stderr().lock(), "verdict=FAIL error=report-output");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Assert corpus coverage, including recovery after both refusals per vector.
    #[test]
    fn bundled_vectors_report_seventy_checks() {
        let mut out = Vec::new();
        assert!(run(&mut out).unwrap());
        let log = String::from_utf8(out).unwrap();
        assert!(log.contains("verdict=PASS checked=70 failed=0"));
    }

    /// Retain the first and last contexts with the number of repeats.
    #[test]
    fn repeated_failure_keeps_first_count_and_last() {
        let mut report = Report::default();
        for label in ["first", "middle", "last"] {
            report.record(label.into(), Err("wrong-verdict"));
        }
        let mut out = Vec::new();
        report.finish(&mut out).unwrap();
        assert!(!report.passed());
        assert_eq!(
            String::from_utf8(out).unwrap(),
            "error=wrong-verdict first=first repeats=2 last=last\nverdict=FAIL checked=3 failed=3\n"
        );
    }
}
