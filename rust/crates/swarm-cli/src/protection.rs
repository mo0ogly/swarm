//! Offline PAEA & PQ03–PQ06 contract utility. No Root, configuration, network
//! or effect IO.
use crate::{write_output, Arguments, CliError};
use serde::Deserialize;
use std::{
    io::{self, Write},
    path::Path,
};
use swarm_protection_contract::{
    canonicalize, check_approval_documents, check_receipt_documents, check_receipt_transition,
    compare_documents, decode_document, decode_receipt, decode_strict_json,
    effect_ordering::{
        evaluate_commitment_order, reconcile_independent_effect, AgreementBinding,
        CommitmentOrderObservation, IndependentLedgerEntry,
    },
    inspect_document,
    output_disclosure::{
        evaluate_output_disclosure, DestinationBinding, OutputEnvelope, ReaderClearance,
    },
    resolve_payment_documents,
    restoration_protocol::{evaluate_restoration_case, RestorationCaseInput},
    trace_conservation::{
        reconcile_trace_receipt, verify_role_separation, verify_trace_chain, ReceiptArrival,
        RoleAssignment, TraceEntry,
    },
    Error as ContractError, State, SCHEMA_VERSION,
};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Pq03DisclosureInput {
    envelope: OutputEnvelope,
    clearance: ReaderClearance,
    destination: DestinationBinding,
    current_policy_revision: u64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Pq04ReconcileInput {
    expected: AgreementBinding,
    before_seq: u64,
    after_seq: u64,
    entries: Vec<IndependentLedgerEntry>,
    observation_complete: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Pq06TraceChainInput {
    entries: Vec<TraceEntry>,
    expected_tail_seq: u64,
    expected_tail_digest: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Pq06ReceiptInput {
    expected_intent_id: String,
    arrival: ReceiptArrival,
}

/// Read bounded documents through the existing CLI input mechanism and emit
/// canonical bytes/digests, exact action inspection, supplied approval binding,
/// a comparison, payment resolution, proposed receipt transition, exact-input
/// report, or PQ03–PQ06 offline contract evaluations. All supplied
/// context/receipt/state/sink data remain untrusted, explicitly marked in
/// output. Reject incompatible runtime/root/server/output options; no Root is
/// opened, no credential is read and no policy is saved. Input/parse/encode/
/// output/flush and structural contract errors propagate with their safe typed
/// causes and cannot imply a protected effect.
pub(super) fn execute(a: &Arguments, out: &mut dyn Write) -> Result<u8, CliError> {
    if a.root != "."
        || a.server
        || !a.output.is_empty()
        || !a.task.is_empty()
        || a.phase != "delivery"
    {
        return Err(CliError::Usage);
    }
    if a.pos.len() == 6
        && matches!(a.pos[1].as_str(), "check-receipt" | "receipt-report")
        && a.input.is_empty()
    {
        return check_receipt(a, out);
    }
    if a.pos.len() == 4 && a.pos[1] == "resolve-payment" && a.input.is_empty() {
        return resolve_payment(a, out);
    }
    if a.pos.len() == 4 && a.pos[1] == "check-approval" && a.input.is_empty() {
        return check_approval(a, out);
    }
    if a.pos.len() == 4 && a.pos[1] == "compare" && a.input.is_empty() {
        // Two named files avoid ambiguous ownership/framing of a shared stdin.
        // No project is opened; the existing regular-file/transport rules apply.
        if a.pos[2] == "-" || a.pos[3] == "-" {
            return Err(CliError::Usage);
        }
        let before = swarm_engine::read_command_file(Path::new(&a.pos[2]))
            .map_err(CliError::CommandInput)?;
        let after = swarm_engine::read_command_file(Path::new(&a.pos[3]))
            .map_err(CliError::CommandInput)?;
        let comparison = compare_documents(&before, &after).map_err(CliError::Protection)?;
        let value = serde_json::json!({
            "schema_version": SCHEMA_VERSION, "scope": "offline-data-only", "comparison": comparison
        });
        let bytes = serde_json::to_vec(&value)
            .map_err(|e| CliError::Protection(ContractError::Json(e)))?;
        write_output(out, &bytes)?;
        return Ok(0);
    }
    if a.pos.len() == 2
        && matches!(
            a.pos[1].as_str(),
            "pq03-disclosure"
                | "pq04-order"
                | "pq04-reconcile"
                | "pq05-restoration"
                | "pq06-trace-chain"
                | "pq06-receipt"
                | "pq06-roles"
        )
        && !a.input.is_empty()
    {
        return execute_pq_contract(a, out);
    }
    if a.pos.len() != 2
        || !matches!(a.pos[1].as_str(), "canonicalize" | "inspect")
        || a.input.is_empty()
    {
        return Err(CliError::Usage);
    }
    let raw = read_input(&a.input)?;
    if a.pos[1] == "inspect" {
        let report = inspect_document(&raw).map_err(CliError::Protection)?;
        let bytes = serde_json::to_vec(&report)
            .map_err(|e| CliError::Protection(ContractError::Json(e)))?;
        write_output(out, &bytes)?;
        return Ok(0);
    }
    let document = decode_document(&raw).map_err(CliError::Protection)?;
    let action =
        canonicalize(&document.proposal, &document.context).map_err(CliError::Protection)?;
    let canonical = std::str::from_utf8(action.bytes())
        .map_err(|e| CliError::Input(io::Error::new(io::ErrorKind::InvalidData, e)))?;
    let value = serde_json::json!({
        "schema_version":SCHEMA_VERSION, "canonicalization":"paea-json-v1", "canonical":canonical,
        "action_digest":action.digest(), "intent_id":action.intent_id(),
        "authority":"not-established", "scope":"offline-data-only"
    });
    let bytes =
        serde_json::to_vec(&value).map_err(|e| CliError::Protection(ContractError::Json(e)))?;
    write_output(out, &bytes)?;
    Ok(0)
}

fn read_input(input: &str) -> Result<Vec<u8>, CliError> {
    (if input == "-" {
        swarm_engine::read_command_document(&mut io::stdin().lock())
    } else {
        swarm_engine::read_command_file(Path::new(input))
    })
    .map_err(CliError::CommandInput)
}

/// Evaluate one of the seven explicit offline PQ03–PQ06 contract commands.
///
/// Strict JSON decoding (`decode_strict_json`) rejects duplicate keys, floats,
/// unknown fields and trailing input before evaluation; structural contract
/// errors return `Err(CliError::Protection(Error::Invalid(code)))` with zero
/// stdout. Valid policy/protocol verdicts — including refusals and `Unknown`
/// outcomes — are serialized as structured JSON with `scope: "offline-data-only"`
/// and `operational_authority_established: false` (exit 0, matching
/// `check-approval`). No Root, clock, credential or effect service is touched.
fn execute_pq_contract(a: &Arguments, out: &mut dyn Write) -> Result<u8, CliError> {
    let raw = read_input(&a.input)?;
    let value = match a.pos[1].as_str() {
        "pq03-disclosure" => {
            let req: Pq03DisclosureInput =
                decode_strict_json(&raw).map_err(CliError::Protection)?;
            match evaluate_output_disclosure(
                &req.envelope,
                &req.clearance,
                &req.destination,
                req.current_policy_revision,
            ) {
                Ok(verdict) => serde_json::json!({
                    "schema_version": SCHEMA_VERSION,
                    "scope": "offline-data-only",
                    "contract": "pq03-output-disclosure",
                    "allowed": true,
                    "verdict": verdict,
                    "operational_authority_established": false
                }),
                Err(refusal) => serde_json::json!({
                    "schema_version": SCHEMA_VERSION,
                    "scope": "offline-data-only",
                    "contract": "pq03-output-disclosure",
                    "allowed": false,
                    "refusal_code": refusal.code(),
                    "operational_authority_established": false
                }),
            }
        }
        "pq04-order" => {
            let obs: CommitmentOrderObservation =
                decode_strict_json(&raw).map_err(CliError::Protection)?;
            let verdict = evaluate_commitment_order(&obs)
                .map_err(|e| CliError::Protection(ContractError::Invalid(e.code())))?;
            serde_json::json!({
                "schema_version": SCHEMA_VERSION,
                "scope": "offline-data-only",
                "contract": "pq04-commitment-order",
                "verdict": verdict,
                "operational_authority_established": false
            })
        }
        "pq04-reconcile" => {
            let req: Pq04ReconcileInput =
                decode_strict_json(&raw).map_err(CliError::Protection)?;
            let verdict = reconcile_independent_effect(
                &req.expected,
                req.before_seq,
                req.after_seq,
                &req.entries,
                req.observation_complete,
            )
            .map_err(|e| CliError::Protection(ContractError::Invalid(e.code())))?;
            serde_json::json!({
                "schema_version": SCHEMA_VERSION,
                "scope": "offline-data-only",
                "contract": "pq04-e1-reconcile",
                "verdict": verdict,
                "operational_authority_established": false
            })
        }
        "pq05-restoration" => {
            let req: RestorationCaseInput =
                decode_strict_json(&raw).map_err(CliError::Protection)?;
            let outcome = evaluate_restoration_case(&req)
                .map_err(|e| CliError::Protection(ContractError::Invalid(e.code())))?;
            serde_json::json!({
                "schema_version": SCHEMA_VERSION,
                "scope": "offline-data-only",
                "contract": "pq05-restoration-rec-14",
                "outcome": outcome
            })
        }
        "pq06-trace-chain" => {
            let req: Pq06TraceChainInput =
                decode_strict_json(&raw).map_err(CliError::Protection)?;
            let report = verify_trace_chain(
                &req.entries,
                req.expected_tail_seq,
                req.expected_tail_digest.as_deref(),
            )
            .map_err(|e| CliError::Protection(ContractError::Invalid(e.code())))?;
            serde_json::json!({
                "schema_version": SCHEMA_VERSION,
                "scope": "offline-data-only",
                "contract": "pq06-trace-chain",
                "report": report
            })
        }
        "pq06-receipt" => {
            let req: Pq06ReceiptInput = decode_strict_json(&raw).map_err(CliError::Protection)?;
            let report = reconcile_trace_receipt(&req.expected_intent_id, &req.arrival)
                .map_err(|e| CliError::Protection(ContractError::Invalid(e.code())))?;
            serde_json::json!({
                "schema_version": SCHEMA_VERSION,
                "scope": "offline-data-only",
                "contract": "pq06-receipt-reconcile",
                "report": report
            })
        }
        "pq06-roles" => {
            let req: RoleAssignment = decode_strict_json(&raw).map_err(CliError::Protection)?;
            let report = verify_role_separation(&req)
                .map_err(|e| CliError::Protection(ContractError::Invalid(e.code())))?;
            serde_json::json!({
                "schema_version": SCHEMA_VERSION,
                "scope": "offline-data-only",
                "contract": "pq06-role-separation",
                "report": report
            })
        }
        _ => return Err(CliError::Usage),
    };
    let bytes =
        serde_json::to_vec(&value).map_err(|e| CliError::Protection(ContractError::Json(e)))?;
    write_output(out, &bytes)?;
    Ok(0)
}

/// Compare two named regular files after the common incompatible-option gate.
/// Shared strict decoding precedes output; a valid mismatch is a negative report
/// with exit0, not authority. Stdin is refused to avoid ambiguous framing.
/// Existing bounded file reads, JSON encode, write and flush preserve causes;
/// sequential reads establish no atomic snapshot. No Root, approval or effect.
fn check_approval(a: &Arguments, out: &mut dyn Write) -> Result<u8, CliError> {
    if a.pos[2] == "-" || a.pos[3] == "-" {
        return Err(CliError::Usage);
    }
    let document = swarm_engine::read_command_file(Path::new(&a.pos[2]))
        .map_err(CliError::CommandInput)?;
    let approval = swarm_engine::read_command_file(Path::new(&a.pos[3]))
        .map_err(CliError::CommandInput)?;
    let report = check_approval_documents(&document, &approval).map_err(CliError::Protection)?;
    let bytes =
        serde_json::to_vec(&report).map_err(|e| CliError::Protection(ContractError::Json(e)))?;
    write_output(out, &bytes)?;
    Ok(0)
}

/// Read registry/request from two named regular files after the common runtime
/// option gate. Stdin is excluded to avoid ambiguous framing. All strict parsing
/// and resolution precede output; reads/serialization/write/flush retain causes.
/// Sequential reads establish no atomic snapshot or freshness. No Root, protected
/// registry or effect is opened; partial output after IO failure grants no rights.
fn resolve_payment(a: &Arguments, out: &mut dyn Write) -> Result<u8, CliError> {
    if a.pos[2] == "-" || a.pos[3] == "-" {
        return Err(CliError::Usage);
    }
    let registry =
        swarm_engine::read_command_file(Path::new(&a.pos[2])).map_err(CliError::CommandInput)?;
    let request =
        swarm_engine::read_command_file(Path::new(&a.pos[3])).map_err(CliError::CommandInput)?;
    let report = resolve_payment_documents(&registry, &request).map_err(CliError::Protection)?;
    let bytes =
        serde_json::to_vec(&report).map_err(|e| CliError::Protection(ContractError::Json(e)))?;
    write_output(out, &bytes)?;
    Ok(0)
}

/// Consume two named regular files and explicit expected sink/prior-state data
/// through the existing input and pure receipt checker contracts. Invalid framing
/// or state refuses before file reads; stdin is deliberately excluded. A valid
/// State label is case-sensitive and parsed with the shared serde representation.
/// The caller must first check six positional arguments and incompatible runtime
/// options, including an empty --input; this private helper relies on that dispatch.
/// Decode/validation/canonicalization/serialization/output/flush errors retain
/// typed causes. All JSON is prepared before writing; failed write/flush may have
/// exposed partial or complete output, never a project mutation or protected effect.
/// Sequential file reads provide no atomic snapshot, freshness or authenticity.
/// A successful report proposes an untrusted state only and grants no authority.
/// receipt-report emits explicit schema v2 with raw input hashes; check-receipt
/// keeps its existing nine-field schema-v1 output without additional properties.
fn check_receipt(a: &Arguments, out: &mut dyn Write) -> Result<u8, CliError> {
    if a.pos[2] == "-" || a.pos[3] == "-" {
        return Err(CliError::Usage);
    }
    let previous: State = serde_json::from_value(serde_json::Value::String(a.pos[5].clone()))
        .map_err(|e| CliError::Protection(ContractError::Json(e)))?;
    let raw_action =
        swarm_engine::read_command_file(Path::new(&a.pos[2])).map_err(CliError::CommandInput)?;
    let raw_receipt =
        swarm_engine::read_command_file(Path::new(&a.pos[3])).map_err(CliError::CommandInput)?;
    if a.pos[1] == "receipt-report" {
        let report = check_receipt_documents(&raw_action, &raw_receipt, &a.pos[4], previous)
            .map_err(CliError::Protection)?;
        let bytes = serde_json::to_vec(&report)
            .map_err(|e| CliError::Protection(ContractError::Json(e)))?;
        write_output(out, &bytes)?;
        return Ok(0);
    }
    let document = decode_document(&raw_action).map_err(CliError::Protection)?;
    let action =
        canonicalize(&document.proposal, &document.context).map_err(CliError::Protection)?;
    let receipt = decode_receipt(&raw_receipt).map_err(CliError::Protection)?;
    let proposed = check_receipt_transition(&action, &receipt, &a.pos[4], previous)
        .map_err(CliError::Protection)?;
    let value = serde_json::json!({
        "schema_version": SCHEMA_VERSION, "scope": "offline-data-only",
        "action_digest": action.digest(), "intent_id": action.intent_id(),
        "previous_state": previous, "proposed_state": proposed,
        "authority": "not-established", "receipt_authenticity": "not-established",
        "effect": "not-established"
    });
    let bytes =
        serde_json::to_vec(&value).map_err(|e| CliError::Protection(ContractError::Json(e)))?;
    write_output(out, &bytes)?;
    Ok(0)
}
