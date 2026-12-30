//! Guarded two-phase CLI consumer of the engine's PAEA Git transfer call.
//! The prepared call keeps both physical root witnesses alive inside this
//! process while the operator provisions its exact permission out of band;
//! the private stdin frame then supplies the protected declaration pin and
//! personal password. No auto-grant, ref effect, remote adoption or accepted
//! service exists here: the prepared operation is always Reconcile (pure
//! native observation, no ref write), because `paea_git_transfer_call` binds
//! Operation::Reconcile at preparation time and consumption recompares it.
use super::{personal_secret_frame, Arguments, CliError};
use std::{
    io::{self, IsTerminal, Read, Write},
    path::Path,
};
use swarm_engine::RootStore;
use swarm_enrollment_authority::{
    authenticated_control::Context as UseContext, authenticated_startup,
};
use swarm_enrollment_state::Context;

/// Fixed private framing version shared with the Trust enrollment adapter. The
/// packet layout is `swarm-trust-source-v1\n<pin64>\n<password>`; the pin names
/// the protected declaration of this call's operator, never the Git journal pin
/// passed as a public argument. The password stays inside the Zeroizing packet
/// and is dropped before any result line is emitted.
const HEADER: &[u8] = b"swarm-trust-source-v1\n";

/// Dispatch the guarded `paea transfer-call SERVICE PROJECT WORK CHILD PIN
/// STAGING DECLARATION --input REQUESTFILE` command. Both roots are opened
/// writable (the separated-root check is contractual and runs at preparation),
/// the request file is a strict `{proposal, context}` document, DECLARATION is
/// the operator's provisioned protected source (validated only at startup,
/// after the prepared event), and stdin must not be a terminal: the private
/// frame arrives after the prepared event, mirroring the Trust enrollment
/// handshake. Every refusal closes all acquired owners and retains their close
/// causes; observation proves neither acceptance nor authority and grants no
/// permission.
pub(super) fn execute(a: &Arguments, out: &mut dyn Write) -> Result<u8, CliError> {
    if a.pos.len() != 9
        || a.pos[1] != "transfer-call"
        || a.input.is_empty()
        || a.input == "-"
        || !a.output.is_empty()
        || a.server
        || !a.task.is_empty()
        || a.phase != "delivery"
        || io::stdin().is_terminal()
    {
        return Err(CliError::Usage);
    }
    let raw = swarm_engine::read_command_file(Path::new(&a.input))
        .map_err(CliError::CommandInput)?;
    run(a, out, &mut io::stdin().lock(), &raw)
}

/// Keep the owned prepared call alive through external permission provisioning,
/// then consume the one-shot native preparation under actual held authority.
/// Every early refusal closes the acquired roots and, once prepared, the call
/// itself; all close failures stay typed beside the primary cause, never
/// dropped and never invented into a separate success.
fn run(a: &Arguments, out: &mut dyn Write, input: &mut dyn Read, raw: &[u8]) -> Result<u8, CliError> {
    let root = |e| CliError::Root(Box::new(e));
    let project = RootStore::open(Path::new(&a.pos[3]), true).map_err(root)?;
    let service = match RootStore::open(Path::new(&a.pos[2]), true) {
        Ok(service) => service,
        Err(cause) => {
            // The project root is already opened: its close outcome joins the
            // primary failure whether it succeeds or refuses (never dropped).
            return Err(failed(
                Ok(()),
                project.close(),
                CliError::Root(Box::new(cause)),
                Vec::new(),
            ));
        }
    };
    let prepare = (|| {
        let document = swarm_protection_contract::decode_document(raw)
            .map_err(|e| CliError::Protection(e))?;
        let prepared = service
            .paea_git_transfer_call(
                &project,
                &document.proposal,
                &document.context,
                &a.pos[4],
                &a.pos[5],
                &a.pos[6],
                &a.pos[7],
            )
            .map_err(root)?;
        let request = prepared.request();
        // Public preparation event: the operator provisions exactly this
        // permission out of band before answering on private stdin. No
        // authority is established and this process must stay alive; the
        // prepared witnesses are memory-only and restart-destroyed.
        let event = serde_json::json!({
            "schema_version":1,
            "event":"paea-transfer-prepared",
            "service":"repository.promote",
            "operation":"reconcile",
            "root_digest":request.root_digest(),
            "action_digest":request.action_digest(),
            "permission":request.permission(),
            "authority":false,
            "restart_reusable":false
        });
        line(out, &event).map_err(root)?;
        Ok(prepared)
    })();
    let mut closes: Vec<swarm_engine::RootStoreError> = Vec::new();
    let prepared = match prepare {
        Ok(prepared) => prepared,
        Err(primary) => {
            return Err(failed(service.close(), project.close(), primary, closes));
        }
    };
    let packet = match personal_secret_frame::read_packet(input) {
        Ok(packet) => packet,
        Err(_) => {
            closes.extend(prepared.close().err());
            return Err(failed(
                service.close(),
                project.close(),
                CliError::Root(Box::new(swarm_engine::RootStoreError::Refused(
                    "paea-transfer-call-input",
                ))),
                closes,
            ));
        }
    };
    // The frame is HEADER + pin64 + '\n' + nonempty personal password (the
    // transfer call always carries a password, unlike the serve-only
    // enrollment frame): a bare pin or missing separator refuses here, before
    // any declaration is opened and before any preparation is consumed.
    let cut = HEADER.len() + 64;
    let pin = if packet.len() > cut + 1
        && packet.starts_with(HEADER)
        && packet[cut] == b'\n'
    {
        std::str::from_utf8(&packet[HEADER.len()..cut])
            .ok()
            .filter(|pin| swarm_identity_contract::digest(pin.as_bytes()))
    } else {
        None
    };
    let pin = match pin {
        Some(pin) => pin,
        None => {
            closes.extend(prepared.close().err());
            return Err(failed(
                service.close(),
                project.close(),
                CliError::Root(Box::new(swarm_engine::RootStoreError::Refused(
                    "paea-transfer-call-frame",
                ))),
                closes,
            ));
        }
    };
    // Independently provisioned protected declaration for this exact operator:
    // the CLI creates no account, adopts no remote source and mints no grant.
    let opened = authenticated_startup::open(&Context::new(), &a.pos[8], pin);
    let (app, head) = match opened {
        Ok(opened) => opened,
        Err(_) => {
            closes.extend(prepared.close().err());
            return Err(failed(
                service.close(),
                project.close(),
                CliError::Root(Box::new(swarm_engine::RootStoreError::Refused(
                    "paea-transfer-call-startup",
                ))),
                closes,
            ));
        }
    };
    let result = service
        .call_paea_git_transfer(
            &project,
            &prepared,
            &app,
            &UseContext::new(),
            &head,
            &packet[cut + 1..],
        )
        .map_err(|e| CliError::PaeaTransfer(Box::new(e)));
    drop(packet);
    // The receipt escapes only as the final JSON line; every retained owner is
    // checked-closed on every outcome and each close failure stays retained.
    // The authority close cause is a distinct typed kernel error, retained as
    // its own Refused witness rather than a dropped or invented success.
    if let Err(_) = app.close() {
        closes.push(swarm_engine::RootStoreError::Refused(
            "paea-transfer-call-authority-close",
        ));
    }
    closes.extend(prepared.close().err());
    closes.extend(project.close().err());
    closes.extend(service.close().err());
    let result = match result {
        Ok(result) => result,
        Err(primary) => return Err(failed(Ok(()), Ok(()), primary, closes)),
    };
    finish_transfer_output(out, &result, closes)
}

/// Emit and flush the public v2 `paea-transfer-result` line, then decide the
/// final CLI outcome without ever dropping close failures.
///
/// Preconditions: `result` is the completed transfer receipt and `closes` holds
/// every independent authority/prepared/root close failure observed after the
/// transfer call.
/// Outputs: `Ok(0)` only when BOTH receipt publication/flush AND every close
/// succeeded.
/// Errors:
/// - If writing/flushing the receipt fails, returns `Err` with
///   `paea-transfer-call-output` as primary cause and every close error chained
///   under `CliError::RootCleanup`.
/// - If writing/flushing the receipt succeeds (leaving `paea-transfer-result`
///   visible and flushed on `out`) AND `closes` is non-empty, returns `Err`
///   (non-zero CLI exit code) with the first close failure as primary
///   `CliError::Root` and any additional close failures chained under
///   `CliError::RootCleanup`. A transfer receipt plus close failure never exits
///   `0`, and the already-emitted receipt stays visible on stdout.
fn finish_transfer_output(
    out: &mut dyn Write,
    result: &swarm_engine::PaeaGitTransferReceipt,
    closes: Vec<swarm_engine::RootStoreError>,
) -> Result<u8, CliError> {
    let root = |e| CliError::Root(Box::new(e));
    let written = line(
        out,
        &serde_json::json!({
            "schema_version": result.schema_version,
            "event": "paea-transfer-result",
            "candidate": result.candidate,
            "pack_bytes": result.pack_bytes,
            "pack_digest": result.pack_digest
        }),
    )
    .map_err(root);
    match written {
        Ok(()) => {
            let mut iter = closes.into_iter();
            match iter.next() {
                None => Ok(0),
                Some(first) => Err(failed(
                    Ok(()),
                    Ok(()),
                    CliError::Root(Box::new(first)),
                    iter.collect(),
                )),
            }
        }
        Err(primary) => Err(failed(Ok(()), Ok(()), primary, closes)),
    }
}

/// Emit and flush one public JSON line; bytes contain no credential or pin.
fn line(out: &mut dyn Write, value: &impl serde::Serialize) -> Result<(), swarm_engine::RootStoreError> {
    serde_json::to_writer(&mut *out, value)
        .map_err(|_| swarm_engine::RootStoreError::Refused("paea-transfer-call-output"))?;
    out.write_all(b"\n")
        .and_then(|()| out.flush())
        .map_err(|_| swarm_engine::RootStoreError::Refused("paea-transfer-call-output"))
}

/// Join a primary failure with two pending root closes, then every retained
/// close cause; a failed close never downgrades or hides the primary cause.
fn failed(
    service: Result<(), swarm_engine::RootStoreError>,
    project: Result<(), swarm_engine::RootStoreError>,
    primary: CliError,
    mut closes: Vec<swarm_engine::RootStoreError>,
) -> CliError {
    closes.extend(project.err());
    closes.extend(service.err());
    let mut tail = primary;
    for close in closes {
        tail = CliError::RootCleanup {
            primary: Box::new(tail),
            cleanup: Box::new(close),
        };
    }
    tail
}

#[cfg(test)]
mod tests {
    use super::*;

    struct FailingWriter {
        fail_on_write: bool,
        fail_on_flush: bool,
    }

    impl Write for FailingWriter {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            if self.fail_on_write {
                Err(io::Error::new(io::ErrorKind::BrokenPipe, "synthetic-write-fail"))
            } else {
                Ok(buf.len())
            }
        }
        fn flush(&mut self) -> io::Result<()> {
            if self.fail_on_flush {
                Err(io::Error::new(io::ErrorKind::BrokenPipe, "synthetic-flush-fail"))
            } else {
                Ok(())
            }
        }
    }

    fn sample_receipt() -> swarm_engine::PaeaGitTransferReceipt {
        swarm_engine::PaeaGitTransferReceipt {
            schema_version: swarm_engine::PAEA_GIT_TRANSFER_RECEIPT_SCHEMA_V2,
            candidate: "a".repeat(40),
            pack_bytes: 13,
            pack_digest: swarm_engine::PackContentDigest::digest_bytes(b"PACK-cli-unit"),
        }
    }

    /// Serialized v2 `paea-transfer-result` round-trips through the strict engine
    /// decoder; write/flush failures surface `paea-transfer-call-output` and keep
    /// independent close causes via `failed`.
    #[test]
    fn transfer_result_wire_roundtrips_and_output_failures_preserve_close_causes() {
        let receipt = sample_receipt();
        let mut buf = Vec::new();
        let code = finish_transfer_output(&mut buf, &receipt, Vec::new()).unwrap();
        assert_eq!(code, 0);
        assert!(buf.ends_with(b"\n"));
        let decoded = swarm_engine::decode_paea_git_transfer_receipt(buf.trim_ascii()).unwrap();
        assert_eq!(decoded.schema_version, 2);
        assert_eq!(decoded.surface, swarm_engine::PaeaGitTransferReceiptSurface::Cli);
        assert_eq!(decoded.candidate, receipt.candidate);
        assert_eq!(decoded.pack_bytes, 13);
        assert_eq!(decoded.pack_digest, receipt.pack_digest);

        let mut fail_write = FailingWriter {
            fail_on_write: true,
            fail_on_flush: false,
        };
        let err_write = finish_transfer_output(&mut fail_write, &receipt, Vec::new()).unwrap_err();
        assert!(matches!(
            err_write,
            CliError::Root(ref e) if matches!(e.as_ref(), swarm_engine::RootStoreError::Refused("paea-transfer-call-output"))
        ));

        let mut fail_flush = FailingWriter {
            fail_on_write: false,
            fail_on_flush: true,
        };
        let err_flush = finish_transfer_output(
            &mut fail_flush,
            &receipt,
            vec![swarm_engine::RootStoreError::Refused(
                "paea-transfer-call-authority-close",
            )],
        )
        .unwrap_err();
        assert!(matches!(err_flush, CliError::RootCleanup { .. }));
        let mut stderr = Vec::new();
        let rendered = super::super::report(err_flush, true, true, &mut stderr);
        assert_ne!(rendered.code, 0);
        let diag = String::from_utf8_lossy(&stderr);
        assert!(diag.contains("paea-transfer-call-output"), "stderr: {diag}");
        assert!(
            diag.contains("paea-transfer-call-authority-close"),
            "stderr: {diag}"
        );
    }

    /// Witness for Astra r1 finding: when transfer succeeds and stdout receipt
    /// write/flush succeeds, any close failure MUST keep the visible v2 receipt
    /// on stdout AND return a non-zero CLI exit code with every close cause
    /// retained on stderr (never silently returning exit code 0).
    #[test]
    fn transfer_success_followed_by_close_failure_emits_receipt_and_exits_nonzero() {
        let receipt = sample_receipt();

        // Case 1: single authority close failure after successful transfer + stdout flush
        let mut stdout_one = Vec::new();
        let err_one = finish_transfer_output(
            &mut stdout_one,
            &receipt,
            vec![swarm_engine::RootStoreError::Refused(
                "paea-transfer-call-authority-close",
            )],
        )
        .unwrap_err();
        let decoded_one =
            swarm_engine::decode_paea_git_transfer_receipt(stdout_one.trim_ascii()).unwrap();
        assert_eq!(decoded_one.schema_version, 2);
        assert_eq!(
            decoded_one.surface,
            swarm_engine::PaeaGitTransferReceiptSurface::Cli
        );
        assert_eq!(decoded_one.pack_digest, receipt.pack_digest);
        let mut stderr_one = Vec::new();
        let outcome_one = super::super::report(err_one, true, true, &mut stderr_one);
        assert_ne!(outcome_one.code, 0);
        let diag_one = String::from_utf8_lossy(&stderr_one);
        assert!(
            diag_one.contains("paea-transfer-call-authority-close"),
            "stderr: {diag_one}"
        );

        // Case 2: multiple close failures (authority + service + project) after receipt flush
        let mut stdout_multi = Vec::new();
        let err_multi = finish_transfer_output(
            &mut stdout_multi,
            &receipt,
            vec![
                swarm_engine::RootStoreError::Refused("paea-transfer-call-authority-close"),
                swarm_engine::RootStoreError::Refused("project-close-fault"),
                swarm_engine::RootStoreError::Refused("service-close-fault"),
            ],
        )
        .unwrap_err();
        assert!(matches!(err_multi, CliError::RootCleanup { .. }));
        let decoded_multi =
            swarm_engine::decode_paea_git_transfer_receipt(stdout_multi.trim_ascii()).unwrap();
        assert_eq!(decoded_multi.pack_digest, receipt.pack_digest);
        let mut stderr_multi = Vec::new();
        let outcome_multi = super::super::report(err_multi, true, true, &mut stderr_multi);
        assert_ne!(outcome_multi.code, 0);
        let diag_multi = String::from_utf8_lossy(&stderr_multi);
        assert!(
            diag_multi.contains("paea-transfer-call-authority-close"),
            "stderr: {diag_multi}"
        );
        assert!(
            diag_multi.contains("project-close-fault"),
            "stderr: {diag_multi}"
        );
        assert!(
            diag_multi.contains("service-close-fault"),
            "stderr: {diag_multi}"
        );
    }
}
