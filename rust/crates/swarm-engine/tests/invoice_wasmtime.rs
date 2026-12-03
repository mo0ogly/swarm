//! Exercise the real validation CLI and the engine's invoice-draft receiver
//! with controlled PDF files. The explicitly selected tools are test inputs.
use sha2::{Digest, Sha256};
use std::path::Path;
use std::process::Command;
use swarm_confidentiality::{Classification, ConfidentialityError, ExecutionDomain, Level, Policy};
use swarm_engine::invoice_draft_pilot::{
    InvoiceDraftMandate, InvoiceDraftReceiver, InvoiceDraftRefusal, InvoiceDraftTerms,
};

const DIR: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/t110/");
const REVISION: u64 = 1;
const RECIPIENT: &str = "test-receiver";

fn label(level: &str) -> Classification {
    Classification {
        level: level.into(),
        compartments: Vec::new(),
    }
}

/// Read one of the checked-in synthetic PDFs. Extractor failures fail the test
/// before candidate creation. Extracted bytes are only test transcription data.
fn extract(extractor: &Path, pdf: &str) -> String {
    let output = Command::new(extractor)
        .arg("-nopgbrk")
        .arg(Path::new(DIR).join(pdf))
        .arg("-")
        .output()
        .expect("run the selected fixture extractor");
    assert!(
        output.status.success(),
        "fixture extractor failed for {pdf}"
    );
    String::from_utf8(output.stdout).expect("UTF-8 transcription")
}

/// Check the exact serialized bytes with the actual CLI. The digest expresses
/// the expected echo, with the mandate still independently checked downstream.
fn verify_echo(
    validator: &Path,
    input: &Path,
    domain_label: &str,
    expected: &[u8],
) -> std::process::Output {
    Command::new(validator)
        .arg("candidate-submit-v1")
        .arg(Path::new(DIR).join("echo.wasm"))
        .args(["t110", domain_label])
        .arg(input)
        .args(["128", "65536", "128"])
        .arg(format!("{:x}", Sha256::digest(expected)))
        .output()
        .expect("run the selected Wasmtime validator")
}

#[test]
#[ignore = "requires explicit fixture binaries; run with the T1.10 verification recipe"]
fn extracted_invoice_crosses_wasmtime_before_the_mandated_draft() {
    let validator = std::env::var_os("T110_WASM_VALIDATOR").expect("set T110_WASM_VALIDATOR");
    let extractor = std::env::var_os("T110_PDFTOTEXT").expect("set T110_PDFTOTEXT");
    let (validator, extractor) = (Path::new(&validator), Path::new(&extractor));
    assert!(validator.is_absolute() && extractor.is_absolute());
    let policy = Policy {
        schema_version: 1,
        levels: ["internal", "restricted"]
            .map(|id| Level {
                id: id.into(),
                name_fr: id.into(),
                name_en: id.into(),
            })
            .into(),
        compartments: Vec::new(),
        clearances: [("pilot".into(), label("restricted"))].into(),
        preparation_quarantine: false,
        provider_internet_denied: false,
    };
    let expected = InvoiceDraftTerms {
        invoice_id: "demo".into(),
        amount_minor: 7000,
        currency: "EUR".into(),
    };
    let mandate = InvoiceDraftMandate {
        terms: &expected,
        recipient: RECIPIENT,
    };
    let mut receiver = InvoiceDraftReceiver::new(RECIPIENT.into(), label("internal"));
    let workspace = tempfile::tempdir().expect("create isolated fixture directory");
    let input = workspace.path().join("candidate.json");
    for (pdf, level, decision, code) in [
        (
            "nominal.pdf",
            "internal",
            Ok(()),
            "invoice-draft-recorded-in-memory",
        ),
        (
            "bad-amount.pdf",
            "internal",
            Err(InvoiceDraftRefusal::MandateMismatch),
            "invoice-draft-mandate-mismatch",
        ),
        (
            "nominal.pdf",
            "restricted",
            Err(InvoiceDraftRefusal::Confidentiality(
                ConfidentialityError::AccessDenied,
            )),
            "blp-access-denied",
        ),
    ] {
        let domain = ExecutionDomain::prepare(&policy, REVISION, "pilot", &[Some(label(level))])
            .expect("attribute the source before extraction");
        let text = extract(extractor, pdf);
        let mut verified = false;
        let (mut journal, mut console) = (Vec::new(), Vec::new());
        let (result, outputs) = receiver.record_transcription_with_diagnostics(
            &text,
            &mandate,
            &domain,
            &policy,
            REVISION,
            |candidate| {
                assert!(!verified, "validator must run once");
                std::fs::write(&input, candidate).expect("write fixture candidate");
                let output = verify_echo(validator, &input, level, candidate);
                assert!(
                    output.status.success(),
                    "validator failed for {pdf} at {level}: {:?}",
                    output.stderr
                );
                assert_eq!(output.stdout, b"WASM_CONTROL_PASS\n");
                assert!(output.stderr.is_empty());
                verified = true;
                Ok(())
            },
            &mut journal,
            &mut console,
        );
        assert_eq!(result, decision);
        assert!(outputs.journal.is_none() && outputs.console.is_none());
        let severity = if decision.is_ok() { "INFO" } else { "WARN" };
        assert_eq!(
            journal,
            format!("{severity} biba-invoice-draft: {code}\n").as_bytes()
        );
        assert_eq!(console, format!("{code}\n").as_bytes());
        assert!(verified);
        assert_eq!(receiver.drafts(), std::slice::from_ref(&expected));
    }

    let domain = ExecutionDomain::prepare(&policy, REVISION, "pilot", &[Some(label("internal"))])
        .expect("attribute the source before extraction");
    let (mut journal, mut console) = (Vec::new(), Vec::new());
    let (result, outputs) = receiver.record_transcription_with_diagnostics(
        &extract(extractor, "nominal.pdf"),
        &mandate,
        &domain,
        &policy,
        REVISION,
        |candidate| {
            std::fs::write(&input, candidate).expect("write fixture candidate");
            let refused = verify_echo(validator, &input, "internal", b"different fixture bytes");
            assert_eq!(refused.status.code(), Some(1));
            assert!(refused.stdout.is_empty());
            assert_eq!(refused.stderr, b"wasm-control-refused\n");
            Err(InvoiceDraftRefusal::ValidatorRefused)
        },
        &mut journal,
        &mut console,
    );
    assert_eq!(result, Err(InvoiceDraftRefusal::ValidatorRefused));
    assert!(outputs.journal.is_none() && outputs.console.is_none());
    assert_eq!(
        journal,
        b"WARN biba-invoice-draft: invoice-draft-validator-refused\n"
    );
    assert_eq!(console, b"invoice-draft-validator-refused\n");

    journal.clear();
    console.clear();
    let (result, outputs) = receiver.record_transcription_with_diagnostics(
        &extract(extractor, "unknown-field.pdf"),
        &mandate,
        &domain,
        &policy,
        REVISION,
        |_| panic!("invalid transcription must not reach the validator"),
        &mut journal,
        &mut console,
    );
    assert_eq!(result, Err(InvoiceDraftRefusal::InvalidCandidate));
    assert!(outputs.journal.is_none() && outputs.console.is_none());
    assert_eq!(
        journal,
        b"WARN biba-invoice-draft: invoice-draft-invalid-candidate\n"
    );
    assert_eq!(console, b"invoice-draft-invalid-candidate\n");
    assert_eq!(receiver.drafts(), std::slice::from_ref(&expected));
}
