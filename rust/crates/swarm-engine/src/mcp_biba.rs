//! Strict Biba gates for trusted MCP adapters. This module owns neither MCP
//! transport, identity discovery, business approval nor a durable effect journal.

pub use crate::tool_diagnostics::ToolWriteDiagnosticErrors;
use crate::tool_diagnostics::write_tool_diagnostics;
use crate::{AgentGuardError, BibaAccess, Integrity, check_biba};
use sha2::{Digest, Sha256};
use swarm_identity_contract::{name, text};
use time::OffsetDateTime;

/// An exact, transport-attributed tool invocation. The instance identifies
/// the authenticated server session, independently of JSON returned by it.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct CallBinding<'a> {
    pub project: &'a str,
    pub actor: &'a str,
    pub call_id: &'a str,
    pub server_instance: &'a str,
    pub tool: &'a str,
    pub arguments_sha256: [u8; 32],
}

/// The receiver and object that may change, at the exact revision approved.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct WriteTarget<'a> {
    pub receiver_instance: &'a str,
    pub object: &'a str,
    pub revision: u64,
    pub integrity: Integrity,
}

/// A trusted current authority record. The adapter resolves these labels and
/// the read-only capability from its registry, outside provider input. Its
/// revision must change when any authority in the record changes.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Mandate<'a> {
    pub id: &'a str,
    pub revision: u64,
    pub expires_at: OffsetDateTime,
    pub actor_integrity: Integrity,
    pub tool_integrity: Integrity,
    pub tool_read_only: bool,
    pub call: CallBinding<'a>,
    pub target: WriteTarget<'a>,
    pub effect_id: &'a str,
}

/// Reply bytes with independent transport attribution. Construct this only
/// after authenticating the peer and resolving the source label independently
/// of the response body. The hash is over the bytes actually received.
pub struct AttributedReply<'a> {
    pub call: CallBinding<'a>,
    pub integrity: Integrity,
    pub bytes: &'a [u8],
    pub sha256: [u8; 32],
}

/// A trusted approval of the exact effect body under the current mandate.
/// A valid mandate alone does not approve data from a tool.
pub struct WriteApproval<'a> {
    pub current_mandate: Mandate<'a>,
    pub payload_sha256: [u8; 32],
}

/// Atomic receiver result. A transport or observation failure is uncertain;
/// the adapter may report NoEffect only with authoritative negative evidence.
#[must_use]
pub enum WriteOutcome {
    /// The revision and digest observed at the bound receiver.
    Applied {
        revision: u64,
        payload_sha256: [u8; 32],
    },
    NoEffect,
    Uncertain,
}

/// A locally admitted response. Private fields bind it to the originating
/// mandate and bytes. This value is consumed by the last-use guard.
#[must_use]
pub struct AdmittedReply<'a> {
    mandate: Mandate<'a>,
    bytes: &'a [u8],
    sha256: [u8; 32],
}

/// Invoke only an exact, currently mandated read-only tool. The dispatch
/// adapter owns authenticated server selection and verifies the call binding
/// when sending, with current authority fenced across dispatch. Verify the
/// correlated response and its Biba read level before
/// releasing an admitted reply. The dispatch callback runs at most once.
pub fn invoke<'a>(
    authority: Mandate<'a>,
    requested: CallBinding<'a>,
    arguments: &[u8],
    now: OffsetDateTime,
    dispatch: impl FnOnce(CallBinding<'a>, &[u8]) -> Result<AttributedReply<'a>, AgentGuardError>,
) -> Result<AdmittedReply<'a>, AgentGuardError> {
    validate_mandate(&authority, now)?;
    if !authority.tool_read_only {
        return Err(AgentGuardError::refused("mcp-tool-mutation-not-admitted"));
    }
    if requested != authority.call || digest(arguments) != requested.arguments_sha256 {
        return Err(AgentGuardError::refused("mcp-call-binding-mismatch"));
    }
    check_biba(
        authority.actor_integrity,
        authority.tool_integrity,
        BibaAccess::Invoke,
    )
    .map_err(|cause| AgentGuardError::caused("mcp-invoke-denied", cause))?;

    let reply = dispatch(requested, arguments)
        .map_err(|cause| AgentGuardError::caused("mcp-dispatch-unavailable", cause))?;
    if reply.call != requested || digest(reply.bytes) != reply.sha256 {
        return Err(AgentGuardError::refused("mcp-reply-binding-mismatch"));
    }
    check_biba(authority.actor_integrity, reply.integrity, BibaAccess::Read)
        .map_err(|cause| AgentGuardError::caused("mcp-read-denied", cause))?;
    Ok(AdmittedReply {
        mandate: authority,
        bytes: reply.bytes,
        sha256: reply.sha256,
    })
}

impl<'a> AdmittedReply<'a> {
    /// Apply the existing last-use guard once, then write and flush its safe
    /// result to caller-authorized journal and console streams. The caller
    /// must authorize both recipients to observe the operation outcome.
    /// The original result and the two reporting errors are independent.
    /// An uncertain outcome requires reconciliation. Reporting never retries.
    #[must_use]
    pub fn apply_with_diagnostics(
        self,
        approval: WriteApproval<'_>,
        now: OffsetDateTime,
        compare_and_apply: impl FnOnce(
            &'a str,
            WriteTarget<'a>,
            &'a [u8],
        ) -> Result<WriteOutcome, AgentGuardError>,
        journal: &mut impl std::io::Write,
        console: &mut impl std::io::Write,
    ) -> (
        Result<WriteOutcome, AgentGuardError>,
        ToolWriteDiagnosticErrors,
    ) {
        let result = self.apply(approval, now, compare_and_apply);
        let (header, message) = match &result {
            Ok(WriteOutcome::Applied { .. }) => ("INFO biba-mcp-write", "mcp-write-applied"),
            Ok(WriteOutcome::NoEffect) => ("INFO biba-mcp-write", "mcp-write-no-effect"),
            Ok(WriteOutcome::Uncertain) => (
                "WARN biba-mcp-write",
                "mcp-write-effect-uncertain: reconcile the receiver and intent before retry",
            ),
            Err(error) if error.code() == "mcp-write-effect-uncertain" => (
                "ERROR biba-mcp-write",
                "mcp-write-effect-uncertain: reconcile the receiver and intent before retry",
            ),
            Err(error) => ("WARN biba-mcp-write", error.code()),
        };
        let diagnostics = write_tool_diagnostics(header, message, journal, console);
        (result, diagnostics)
    }

    /// Consume the admitted reply and authorize its exact bytes at last use.
    /// The receiver must atomically match its own instance, object, revision
    /// and deduplicate the effect ID in the same transaction as the write.
    /// The caller resolves the current mandate and locks or fences authority
    /// across that transaction. Errors from the receiver mean uncertain
    /// effect and are preserved. No retry or durable observation is performed.
    pub fn apply(
        self,
        approval: WriteApproval<'_>,
        now: OffsetDateTime,
        compare_and_apply: impl FnOnce(
            &'a str,
            WriteTarget<'a>,
            &'a [u8],
        ) -> Result<WriteOutcome, AgentGuardError>,
    ) -> Result<WriteOutcome, AgentGuardError> {
        validate_mandate(&approval.current_mandate, now)?;
        if approval.current_mandate != self.mandate || approval.payload_sha256 != self.sha256 {
            return Err(AgentGuardError::refused("mcp-write-binding-mismatch"));
        }
        let target = self.mandate.target;
        check_biba(
            self.mandate.actor_integrity,
            target.integrity,
            BibaAccess::Write,
        )
        .map_err(|cause| AgentGuardError::caused("mcp-write-denied", cause))?;
        let outcome = compare_and_apply(self.mandate.effect_id, target, self.bytes)
            .map_err(|cause| AgentGuardError::caused("mcp-write-effect-uncertain", cause))?;
        match outcome {
            WriteOutcome::Applied {
                revision,
                payload_sha256,
            } if revision <= target.revision || payload_sha256 != self.sha256 => {
                Ok(WriteOutcome::Uncertain)
            }
            outcome => Ok(outcome),
        }
    }
}

/// Check identifiers and explicit expiry before accepting the trusted record.
/// Neither shape nor time validation authenticates the record.
fn validate_mandate(authority: &Mandate<'_>, now: OffsetDateTime) -> Result<(), AgentGuardError> {
    let ids = [
        authority.id,
        authority.effect_id,
        authority.call.project,
        authority.call.actor,
        authority.call.call_id,
        authority.call.server_instance,
        authority.target.receiver_instance,
        authority.target.object,
    ];
    if !ids.iter().all(|id| name(id.as_bytes())) || !text(authority.call.tool.as_bytes()) {
        return Err(AgentGuardError::refused("mcp-mandate-invalid"));
    }
    if now >= authority.expires_at {
        return Err(AgentGuardError::refused("mcp-mandate-expired"));
    }
    Ok(())
}

/// Hash exact bytes without normalization or interpretation.
fn digest(bytes: &[u8]) -> [u8; 32] {
    Sha256::digest(bytes).into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{cell::Cell, error::Error};

    const NOW: OffsetDateTime = OffsetDateTime::UNIX_EPOCH;
    const ARGUMENTS: &[u8] = br#"{"ticket":"ticket-1"}"#;
    const REPLY: &[u8] = b"reviewed text";

    /// Provide a read-only tool and equal-level destination for isolated tests.
    fn mandate() -> Mandate<'static> {
        Mandate {
            id: "mandate-1",
            revision: 1,
            expires_at: NOW + time::Duration::seconds(1),
            actor_integrity: Integrity::I2,
            tool_integrity: Integrity::I1,
            tool_read_only: true,
            call: CallBinding {
                project: "project",
                actor: "actor",
                call_id: "call-1",
                server_instance: "server-1",
                tool: "read.ticket",
                arguments_sha256: digest(ARGUMENTS),
            },
            target: WriteTarget {
                receiver_instance: "receiver-1",
                object: "ticket-1",
                revision: 4,
                integrity: Integrity::I2,
            },
            effect_id: "effect-1",
        }
    }

    /// Produce an attributed reply from the trusted fixture transport.
    fn reply(call: CallBinding<'static>) -> AttributedReply<'static> {
        AttributedReply {
            call,
            integrity: Integrity::I2,
            bytes: REPLY,
            sha256: digest(REPLY),
        }
    }

    /// Approve exactly the bytes returned by the fixture.
    fn approval(current_mandate: Mandate<'static>) -> WriteApproval<'static> {
        WriteApproval {
            current_mandate,
            payload_sha256: digest(REPLY),
        }
    }

    /// Obtain the single-use value through both real admission guards.
    fn admitted(authority: Mandate<'static>) -> AdmittedReply<'static> {
        invoke(authority, authority.call, ARGUMENTS, NOW, |call, args| {
            assert_eq!(args, ARGUMENTS);
            Ok(reply(call))
        })
        .unwrap()
    }

    /// Assert refusal without a Debug implementation for admitted capabilities.
    fn refusal<T>(result: Result<T, AgentGuardError>) -> AgentGuardError {
        match result {
            Err(error) => error,
            Ok(_) => panic!("guard admitted a refused operation"),
        }
    }

    #[test]
    fn invoke_blocks_scope_expiry_mutating_tools_and_integrity_before_dispatch() {
        let grant = mandate();
        let calls = Cell::new(0);
        let dispatch = |call, _: &[u8]| {
            calls.set(calls.get() + 1);
            Ok(reply(call))
        };
        assert!(invoke(grant, grant.call, ARGUMENTS, NOW, dispatch).is_ok());
        assert_eq!(calls.replace(0), 1);
        let cases = [
            (
                Mandate {
                    tool_read_only: false,
                    ..grant
                },
                grant.call,
                ARGUMENTS,
                NOW,
                "mcp-tool-mutation-not-admitted",
            ),
            (
                Mandate {
                    tool_integrity: Integrity::I3,
                    ..grant
                },
                grant.call,
                ARGUMENTS,
                NOW,
                "mcp-invoke-denied",
            ),
            (
                grant,
                grant.call,
                ARGUMENTS,
                grant.expires_at,
                "mcp-mandate-expired",
            ),
            (
                grant,
                CallBinding {
                    server_instance: "server-2",
                    ..grant.call
                },
                ARGUMENTS,
                NOW,
                "mcp-call-binding-mismatch",
            ),
            (
                grant,
                CallBinding {
                    actor: "actor-2",
                    ..grant.call
                },
                ARGUMENTS,
                NOW,
                "mcp-call-binding-mismatch",
            ),
            (
                grant,
                grant.call,
                b"changed",
                NOW,
                "mcp-call-binding-mismatch",
            ),
            (
                Mandate {
                    effect_id: "",
                    ..grant
                },
                grant.call,
                ARGUMENTS,
                NOW,
                "mcp-mandate-invalid",
            ),
        ];
        for (mandate, call, arguments, now, reason) in cases {
            assert_eq!(
                refusal(invoke(mandate, call, arguments, now, dispatch)).code(),
                reason
            );
            assert_eq!(calls.get(), 0);
        }
    }

    #[test]
    fn response_requires_exact_peer_correlation_bytes_and_read_integrity() {
        let grant = mandate();
        let _good = admitted(grant);
        let valid = || reply(grant.call);
        for (reply, reason) in [
            (
                AttributedReply {
                    call: CallBinding {
                        call_id: "other",
                        ..grant.call
                    },
                    ..valid()
                },
                "mcp-reply-binding-mismatch",
            ),
            (
                AttributedReply {
                    call: CallBinding {
                        server_instance: "replacement",
                        ..grant.call
                    },
                    ..valid()
                },
                "mcp-reply-binding-mismatch",
            ),
            (
                AttributedReply {
                    call: CallBinding {
                        tool: "read.other",
                        ..grant.call
                    },
                    ..valid()
                },
                "mcp-reply-binding-mismatch",
            ),
            (
                AttributedReply {
                    bytes: b"replaced",
                    ..valid()
                },
                "mcp-reply-binding-mismatch",
            ),
            (
                AttributedReply {
                    integrity: Integrity::I1,
                    ..valid()
                },
                "mcp-read-denied",
            ),
        ] {
            let error = refusal(invoke(grant, grant.call, ARGUMENTS, NOW, |_, _| Ok(reply)));
            assert_eq!(error.code(), reason);
        }
    }

    #[test]
    fn write_rechecks_approval_and_never_touches_receiver_on_refusal() {
        let grant = mandate();
        let calls = Cell::new(0);
        let receiver = |_, _, _: &[u8]| {
            calls.set(calls.get() + 1);
            Ok(WriteOutcome::Applied {
                revision: 5,
                payload_sha256: digest(REPLY),
            })
        };
        assert!(matches!(
            admitted(grant).apply(approval(grant), NOW, receiver),
            Ok(WriteOutcome::Applied { revision: 5, .. })
        ));
        assert_eq!(calls.replace(0), 1);
        for current in [
            Mandate {
                revision: 2,
                ..grant
            },
            Mandate {
                id: "mandate-2",
                ..grant
            },
            Mandate {
                effect_id: "effect-2",
                ..grant
            },
            Mandate {
                target: WriteTarget {
                    revision: 5,
                    ..grant.target
                },
                ..grant
            },
            Mandate {
                target: WriteTarget {
                    receiver_instance: "receiver-2",
                    ..grant.target
                },
                ..grant
            },
            Mandate {
                target: WriteTarget {
                    object: "ticket-2",
                    ..grant.target
                },
                ..grant
            },
        ] {
            assert_eq!(
                refusal(admitted(grant).apply(approval(current), NOW, receiver)).code(),
                "mcp-write-binding-mismatch"
            );
        }
        let wrong_bytes = WriteApproval {
            payload_sha256: digest(b"other"),
            ..approval(grant)
        };
        assert_eq!(
            refusal(admitted(grant).apply(wrong_bytes, NOW, receiver)).code(),
            "mcp-write-binding-mismatch"
        );
        assert_eq!(
            refusal(admitted(grant).apply(approval(grant), grant.expires_at, receiver)).code(),
            "mcp-mandate-expired"
        );
        let higher = Mandate {
            target: WriteTarget {
                integrity: Integrity::I3,
                ..grant.target
            },
            ..grant
        };
        let denied = refusal(admitted(higher).apply(approval(higher), NOW, receiver));
        assert_eq!(denied.code(), "mcp-write-denied");
        assert!(
            denied
                .source()
                .unwrap()
                .downcast_ref::<crate::BibaDenied>()
                .is_some()
        );
        assert_eq!(calls.get(), 0);
    }

    #[test]
    fn receiver_observation_distinguishes_uncertain_commit_and_repeated_intent() {
        let grant = mandate();
        let mut revision = grant.target.revision;
        let mut applied_effect = None;
        let lost = refusal(
            admitted(grant).apply(approval(grant), NOW, |effect, target, bytes| {
                assert_eq!(target.receiver_instance, "receiver-1");
                assert_eq!(target.object, "ticket-1");
                assert_eq!(bytes, REPLY);
                assert_eq!(revision, target.revision);
                revision += 1;
                applied_effect = Some(effect.to_owned());
                Err(AgentGuardError::refused("fixture-reply-lost"))
            }),
        );
        assert_eq!(lost.code(), "mcp-write-effect-uncertain");
        assert_eq!(lost.source().unwrap().to_string(), "fixture-reply-lost");
        assert_eq!(revision, 5);
        assert_eq!(applied_effect.as_deref(), Some("effect-1"));

        // The fixture uses an atomic revision check and effect ID ledger;
        // it reports the earlier effect rather than dispatching a second write.
        let observed = admitted(grant).apply(approval(grant), NOW, |effect, target, _| {
            assert_ne!(target.revision, revision);
            Ok(if applied_effect.as_deref() == Some(effect) {
                WriteOutcome::Applied {
                    revision,
                    payload_sha256: digest(REPLY),
                }
            } else {
                WriteOutcome::NoEffect
            })
        });
        assert!(matches!(
            observed,
            Ok(WriteOutcome::Applied { revision: 5, .. })
        ));
        assert_eq!(revision, 5);
        assert!(matches!(
            admitted(grant).apply(approval(grant), NOW, |_, target, _| {
                Ok(WriteOutcome::Applied {
                    revision: target.revision,
                    payload_sha256: digest(REPLY),
                })
            }),
            Ok(WriteOutcome::Uncertain)
        ));
        assert!(matches!(
            admitted(grant).apply(approval(grant), NOW, |_, _, _| {
                Ok(WriteOutcome::Applied {
                    revision: 5,
                    payload_sha256: digest(b"different observed content"),
                })
            }),
            Ok(WriteOutcome::Uncertain)
        ));
        assert!(matches!(
            admitted(grant).apply(approval(grant), NOW, |_, target, _| {
                assert_ne!(target.revision, revision);
                Ok(WriteOutcome::NoEffect)
            }),
            Ok(WriteOutcome::NoEffect)
        ));
    }

    #[test]
    fn write_diagnostics_distinguish_receipts_and_preserve_the_original_effect_error() {
        let grant = mandate();
        let calls = Cell::new(0);
        const UNCERTAIN: &str =
            "mcp-write-effect-uncertain: reconcile the receiver and intent before retry";
        let cases = [
            (
                Ok(WriteOutcome::Applied {
                    revision: 5,
                    payload_sha256: digest(REPLY),
                }),
                "INFO",
                "mcp-write-applied",
            ),
            (Ok(WriteOutcome::NoEffect), "INFO", "mcp-write-no-effect"),
            (Ok(WriteOutcome::Uncertain), "WARN", UNCERTAIN),
            (
                Ok(WriteOutcome::Applied {
                    revision: grant.target.revision,
                    payload_sha256: digest(REPLY),
                }),
                "WARN",
                UNCERTAIN,
            ),
            (
                Err(AgentGuardError::caused(
                    "fixture-transport",
                    std::io::Error::other("private synthetic tool reply"),
                )),
                "ERROR",
                UNCERTAIN,
            ),
        ];
        for (outcome, level, message) in cases {
            let mut journal = Vec::new();
            let mut console = Vec::new();
            let (result, outputs) = admitted(grant).apply_with_diagnostics(
                approval(grant),
                NOW,
                |_, _, _| {
                    calls.set(calls.get() + 1);
                    outcome
                },
                &mut journal,
                &mut console,
            );
            assert_eq!(calls.replace(0), 1);
            assert!(outputs.journal.is_none() && outputs.console.is_none());
            assert_eq!(
                journal,
                format!("{level} biba-mcp-write: {message}\n").as_bytes()
            );
            assert_eq!(console, format!("{message}\n").as_bytes());
            if level == "ERROR" {
                let error = refusal(result);
                let transport = error.source().unwrap();
                assert_eq!(
                    transport
                        .source()
                        .unwrap()
                        .downcast_ref::<std::io::Error>()
                        .unwrap()
                        .to_string(),
                    "private synthetic tool reply"
                );
            }
        }

        let mut journal = Vec::new();
        let mut console = Vec::new();
        let (result, outputs) = admitted(grant).apply_with_diagnostics(
            approval(grant),
            grant.expires_at,
            |_, _, _| panic!("expired mandate must not reach receiver"),
            &mut journal,
            &mut console,
        );
        assert_eq!(refusal(result).code(), "mcp-mandate-expired");
        assert!(outputs.journal.is_none() && outputs.console.is_none());
        assert_eq!(journal, b"WARN biba-mcp-write: mcp-mandate-expired\n");
        assert_eq!(console, b"mcp-mandate-expired\n");
    }

    /// A reporting flush failure preserves the receiver receipt, the number
    /// of calls and the exact safe diagnostic written to each output.
    #[test]
    fn write_diagnostics_flush_failures_preserve_applied_receipt() {
        use std::io::{self, Write};

        struct FixtureSink {
            bytes: Vec<u8>,
            fail_flush: bool,
        }

        impl Write for FixtureSink {
            fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
                self.bytes.write(bytes)
            }

            fn flush(&mut self) -> io::Result<()> {
                if self.fail_flush {
                    Err(io::Error::from(io::ErrorKind::BrokenPipe))
                } else {
                    Ok(())
                }
            }
        }

        let grant = mandate();
        let calls = Cell::new(0);
        let receiver = |effect, target, bytes: &[u8]| {
            assert_eq!(effect, grant.effect_id);
            assert!(target == grant.target);
            assert_eq!(bytes, REPLY);
            calls.set(calls.get() + 1);
            Ok(WriteOutcome::Applied {
                revision: 5,
                payload_sha256: digest(REPLY),
            })
        };
        let check_receipt = |result| {
            assert!(matches!(
                result,
                Ok(WriteOutcome::Applied { revision: 5, payload_sha256 })
                    if payload_sha256 == digest(REPLY)
            ));
            assert_eq!(calls.replace(0), 1);
        };

        let expected_journal = b"INFO biba-mcp-write: mcp-write-applied\n";
        let expected_console = b"mcp-write-applied\n";
        let mut journal = tempfile::NamedTempFile::new().unwrap();
        let (result, outputs) = admitted(grant).apply_with_diagnostics(
            approval(grant),
            NOW,
            receiver,
            &mut journal,
            &mut io::stderr().lock(),
        );
        check_receipt(result);
        assert!(outputs.journal.is_none() && outputs.console.is_none());
        assert_eq!(std::fs::read(journal.path()).unwrap(), expected_journal);

        for (journal_failure, console_failure) in [(true, false), (false, true), (true, true)] {
            let mut journal = FixtureSink { bytes: Vec::new(), fail_flush: journal_failure };
            let mut console = FixtureSink { bytes: Vec::new(), fail_flush: console_failure };
            let (result, outputs) = admitted(grant).apply_with_diagnostics(
                approval(grant),
                NOW,
                receiver,
                &mut journal,
                &mut console,
            );
            check_receipt(result);
            assert_eq!(journal.bytes, expected_journal);
            assert_eq!(console.bytes, expected_console);
            assert_eq!(
                outputs.journal.map(|error| error.kind()),
                journal_failure.then_some(io::ErrorKind::BrokenPipe)
            );
            assert_eq!(
                outputs.console.map(|error| error.kind()),
                console_failure.then_some(io::ErrorKind::BrokenPipe)
            );
        }
    }
}
