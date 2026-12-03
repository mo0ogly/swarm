# Q04 Rust invoice draft pilot

[Français](../architecture/Q04-INVOICE-DRAFT-PILOT.md)

Q04 starts from Gemini's question about the use case. The November 22 handoff
chooses an invoice draft for a test recipient. The receiver is implemented by
`swarm_engine::invoice_draft_pilot::InvoiceDraftReceiver`.

The host supplies the recipient, its classification, the authenticated mandate,
the fixed domain attributed to the actual submitted bytes, and the current
policy. The receiver parses a closed JSON record and applies the domain's BLP
check. It then checks the invoice ID, amount in minor units, currency and
recipient against the mandate before appending a draft in memory. Refusals are typed
and contain no invoice details. Tests inspect the receiver before and after
each call, including a same-schema amount refusal and a same-bytes label refusal.

The pilot stays in memory. The host supplies attribution, authentication,
freshness under reservation and control over receiver reads. The module makes
no payment and provides neither transport nor an operator API. PDF preparation,
durability and deduplication of new attempts are outside scope. The pilot uses
no live mission state or budget.

Run the targeted verification from the repository root with the checkout's
Cargo admission policy and an admitted evidence directory.

```sh
cargo test --locked --manifest-path rust/Cargo.toml -p swarm-engine --lib invoice_draft_pilot::tests -- --test-threads=1
```

## T1.10 · Synthetic transcription and Wasmtime submission

`record_transcription` accepts the `Invoice`, `Currency`, and `Amount-cents`
fields. Unknown, duplicate, or missing fields are refused. The pilot serializes
the terms as JSON and lets the host validate that exact byte buffer before
handing it to `record` for the existing mandate and confidentiality checks.
Refusal preserves the drafts already recorded.

The Rust `Debug` representation of the terms omits the invoice ID, amount
and currency. The JSON used for validation and draft delivery still contains
these fields and must remain on the protected path. This type does not
emit console messages or application log entries.

`record_with_diagnostics` reports only the result category. The Rust fixture
checks that one admitted draft is added if the journal or stderr fails. It
also checks that stale policy preserves the typed refusal and existing drafts
if both outputs fail.

`record_transcription_with_diagnostics` applies the same contract to the
transcription path, including parsing and validation refusals. The authorized
journal and console receive only a result code. The function returns their
write and flush failures separately without retrying the attempt.

The `tools/verification/recipes/biba-t110-invoice-wasmtime.json` recipe takes
absolute paths to `pdftotext` and the Wasmtime validator via `T110_PDFTOTEXT`
and `T110_WASM_VALIDATOR`. The test uses synthetic PDF files and an in-memory
receiver. Deployed validation, real document extraction, and operational
admission require their own qualification.

## T2.01 · Typed candidate states

The `record_transcription` path uses separate Rust parameters for the domain
and the host validation verdict. It borrows the prepared domain with the
buffer. The validation transition requires a successful callback over the
immutable bytes. The receiver consumes both states and rechecks the mandate,
recipient, policy, and revision. The recipe checks three compile-time
refusals and runs the invoice path.

`RestitutionChecked` represents byte validation in this pilot. Biba integrity,
classification, and authority remain subject to runtime checks. The existing
`record` entry point retains its trusted-caller contract. Other entry points,
boundary deserialization, and operational qualification remain open.

## T2.02 · Fixture projection authority

The isolated `projection_fixture` pilot is compiled by tests or by the
`test-fixtures` feature. The authority binds a source domain, recipient,
and revision. A grant from a different instance is refused even when the
scope values match. The authority rechecks the domain and current policy
before producing `ReviewRequired`. Only the closed decision is available
from the output, which preserves the input integrity marker.

The `tools/verification/recipes/biba-t202-projection-authority.json` recipe
covers a valid witness and the refusal cases. Real authority provisioning,
business decision projection, and a configured operational recipient
require separate qualification.

## T2.03 · Closed decision with explicit thresholds

The scoring authority takes two ordered thresholds that define three
nonempty score bands. The same authority instance owns its thresholds
and issues grants. The synthetic dossier owns its typed source and score.
Projection consumes the dossier, applies the existing scope and policy
checks, and exposes exactly one of three decisions.

The recipe exercises thresholds of 30 and 70 in a 0 to 100 representation.
Out-of-range scores, invalid threshold ordering and foreign grants refuse.
These thresholds are test inputs. Operational decision policy, score
attribution, and real delivery require separate qualification.

## T2.04 · Typed fixture recipient

Only a checked source qualifies for a delivery value. The value carries
the closed decision and borrows the exact authority and endpoint instances.
The one-shot receiver consumes it and rechecks the instance, destination, policy
revision, and current policy before appending to its in-memory record.

The recipe verifies routing separately from the receiver's effect. It
observes one append in the valid case and verifies no append for a different
instance, stale revision, or changed policy. Network authentication and
webhook effects require separate qualification.

The refusal retains its typed confidentiality cause for trusted Rust callers.
Generic formatting and the authorized journal and console display the same
`delivery-refused-in-fixture` code for every refusal. An authorized caller
can explicitly inspect the typed cause.
After a direct receiver refusal, that caller can use
`DeliveryRefusal::write_operator_diagnostics` to write the fixed code to the
journal and console. Each output failure is returned independently. Reporting
does not change the refusal or receiver state.

## T2.05 · Public receipt and observation

The receiver separates a closed public acknowledgement from the fixture
host's diagnostic. Recorded and unavailable each have a one-byte
representation. Detailed refusal causes remain in the host report.

The receipt decoder accepts exactly one ASCII byte, `0` or `1`. An invalid
encoding returns `delivery-receipt-invalid` without including received bytes
or producing a completed observation. Format validation does not authenticate
the sender.

The synthetic observation distinguishes completion, absence within a
declared observation window, and an incomplete sample. The witness
supplies the duration. This representation adds no delay or runtime
latency guarantee. Measuring a configured interface remains separate.

After a refused decode, an authorized caller can write the fixed
`delivery-receipt-invalid` code to the journal and console. The output
contains no received bytes and creates no delivery observation. The two
sink failures remain separate.

## T2.06 · Fixture replay and history

The pilot keeps one attempt's report in memory before returning the
public receipt. The exact endpoint can read the original receipt under
current policy without executing delivery again. Reading the detailed
report requires a current grant from the bound authority. Missing and
unauthorized history return the same empty result to the fixture caller.

Trust persistence and diagnostic protection, durable attempt identity,
and deployed interface observables require separate qualification.

The history can write the already recorded outcome to an authorized journal
and console. The same grant and policy checks apply. Refused reads and empty
history produce no output. The two sink errors remain separate. The closed
session keeps its existing journal labels.

## T2.07 · Closing an in-memory session

An active session owns one pending delivery. Aborting consumes the
session and drops the delivery. Running also consumes the session
and retains the receipt or refusal in history. A closed session exposes
read-only history. A receiver with a recorded effect is refused when
opening a new session.

The recipe covers abort before effect, the recorded effect readback,
and receiver reuse refusal. Processes, network queues, and in-flight
service outputs require separate qualification.

A caller authorized to know the open refusal can write the fixed
`delivery-session-receiver-already-used` code to its journal and console. The
code never identifies the receiver. The two output errors remain separate,
and reporting does not open another session.

## T2.08 · Logical fixture cadence

The fixture queues one receipt. The host supplies the origin, period and
monotonic observations. A receipt becomes eligible in the next slot.
A late observation sees the latest slot and counts skipped slots. A
repeated or regressed observation emits no new receipt. Cancellation
drops only the pending receipt.

Generic refusal formatting displays only `delivery-cadence-refused`.
The authorized operator's journal and console retain the reason-specific
code. Formatting produces no receipt and changes no slot.

The 500 ms period is a test input. An actual Tokio schedule, jitter, and
receiving latency require separate qualification.
