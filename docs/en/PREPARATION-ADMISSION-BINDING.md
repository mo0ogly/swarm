# Preparation admission binding — C1a

Status: source written, **UNCOMPILED / UNTESTED / UNWIRED**.
Nine unit tests are defined; zero executed. The public Rust module
`swarm_engine::preparation_admission_binding` is a pure data codec, not a new
command, admission operation or emission gate.

## Data contract

Exactly three required strings: `admission_id`, `principal`, and
`captured_request_hash`. Unknown, missing, null, duplicate and wrong-type fields
refuse. Decoding uses strict UTF-8 JSON, without Go-style lossy normalization.
The reference reuses the existing `ba-` plus lowercase digest representation;
the hash reuses `swarm_identity_contract::digest`. The principal reuses the
nonempty opaque text contract excluding controls and surrounding whitespace;
this is neither an authentication format nor an operator-policy cap.

Fields remain private and accessors borrow values. Encoding uses the existing
ordered Go-escaped JSON encoder. This format replaces no historical event hash
and migrates no native envelope. The captured hash identifies the existing
intent, not the complete receipt. A future consumer must compare the complete
authoritative capture and verify authenticated principal, instance, sources,
revisions, policy and actual destination. Valid data grants no authority.

The IO caller must apply its saved input-size policy before this allocating
codec. No timeout, retry, budget, provider, client ceiling, filesystem/network
access, submission, budget reservation or context disclosure is introduced.

## Errors, logs, console and UX

`BindingError` exposes a fixed `preparation-admission-binding-invalid` code,
a value-free structural category and fixed FR/EN messages. Display/Debug redact
inputs. The original typed JSON cause remains available through `source()` for
controlled diagnostics; its text may include an untrusted member name and must
not be published as a raw cause chain.

Safe text is available for future log/console/UI consumers. **This pure codec
does not emit actual logs or console messages.** Wiring real consumers, served
translations and known/unknown outcomes remains an open C1b requirement. A codec
failure proves nothing about effects of an unrelated outer operation.

## Verification and next stage

The source recipe `tools/verification/recipes/preparation-admission-binding.json`
targets the nine named module tests with `cargo test --lib`. It was not run
during the human compilation deferral. Tests define valid controls before
refusal variants, fresh-input recovery, escaped duplicates, grammar checks,
invalid JSON/UTF-8, typed cause retention and safe diagnostics.

C1b must cover Native v4/send versioning, persistence, full capture comparison,
reader, dispatch/claim, API/CLI, withdrawal, recovery and restoration as one
coherent candidate. No existing emission path changes here. Actual CLI recipient,
business authorities and consumed key are not established. Source review,
execution, effective profile/features, installation and acceptance stay distinct.

## C1b — Replaying a send

Web and CLI use the engine to record the turn and request dispatch only after a
confirmed insertion. Replaying the same event returns the recorded turn under
the existing reader checks, including when the turn is pending and unclaimed.
The response shape stays the same. A dispatch failure after recording retains
the turn reference and the original cause. An interrupted send that leaves a
pending turn requires explicit recovery, whose supported path still needs
qualification. Mandatory admission wiring remains open.

The `native_pending_replay_does_not_dispatch_or_reserve_again` regression is
defined in the Rust `preparation_calls` fixture and awaits execution.


Review counterexample retained (source reasoning, not executed): a derived Serde struct accepts a full positional array as well as a map. The decoder now first requires an object root after JSON whitespace, then performs its complete typed parse without a Value intermediate. This preserves duplicate detection. Non-object input has an Object structural violation without a parser cause; actual parser failures retain their original typed cause. A ninth test defines full positional arrays, padded arrays and recovery with a padded valid object.

## C1b / BF25 — Linux-only v2 binding

Uncompiled, untested, inactive source increment.
`preparation_admission_binding::v2::Linkage::prepare` takes the inner intent
bytes, independently authenticated principal and admission event. It reuses
the existing send validator and ordered encoder. The full BF25 turn key
`pt2-` uses preparation and send event. The separate `ba2-` admission key
uses principal, preparation and admission event.

The four required fields are `version` (2), `admission_id`, `principal` and
`captured_intent` (BF25 Intent reference object). `verify_record` checks the
private binding, turn key, provider and decoded intent reference. Historical
forms, substitutions and mixed domains fail without fallback to C1a. Where
available, the original private error is retained. Only safe diagnostics
may be rendered. The pure calculation emits no logs, console or UI messages.

Public send adapters, Native 4, manifest 2, capture and receipt 2, current
authority and actual destination, durable historical transition, recovery,
refusals, consumer diagnostics and independent evidence remain open.
Existing runtime paths are unchanged.

The pure `Linkage::from_envelope` calculation requires exactly `version` (2),
`admission_id` and `intent`. Duplicate, case-aliased, null or unknown fields
fail before historical projection. The admission event comes from the verified
receipt and the principal from authentication. The calculation also checks the
receipt binding to reject changed intent. The consumer must still compare the
entire authoritative capture.

## C1b — Historical BF25 projection on Linux

`preparation_admission_binding::v2::project_historical_prompt_bf25` takes
v1 manifest bytes, the exact prompt and independently recovered historical
inputs. The caller must bound inputs and protect the output. The function
rebuilds the prompt and the producer’s canonical manifest. Even for identical
text, shifting the boundary between project and instructions changes the
manifest and returns `preparation-historical-manifest-mismatch`. Equivalent
JSON encoded differently is also refused.

After verification, private v2 JSON carries the BF25 reference for the prompt
(Prompt domain) and each UTF-8 range [start, end) (Slice), retaining origin
and offsets. Technical errors retain private causes. No prompt or manifest
is logged. No storage access, dispatch, BLP reclassification or v1 fallback.
Storage and dispatch still require integration.

## C1b — Direct v2 manifest production

`preparation_admission_binding::v2::assemble_prompt_bf25` returns the prompt
and private v2 JSON given context, nonempty instructions, optional plan contract
and nine data fields. This function shares the v1 producer’s UTF-8 layout.
The direct path computes only BF25 references. The caller must bound inputs
and protect outputs. Missing or unknown fields, empty instructions or encoding
errors prevent partial output. The result grants no authority.

Recipe `preparation-bf25-projection` includes the six historical tests and
six BF25 tests. It requires twelve passes, including a byte comparison of both
paths for identical inputs and preservation of metadata and missing labels in
`historical_labels_preserve_metadata_and_absence`. Actual turns still use the
historical producer.

## C1b — Strict v2 manifest reader

`preparation_admission_binding::v2::verify_prompt_bf25` takes raw JSON, the
exact prompt and independently recovered inputs. The caller bounds inputs
and protects private causes. The reader accepts reordered JSON members.
It rejects arrays in place of objects, duplicates, unknown or missing fields
and null values. Only a data origin carries a field name. Slice order matters.
The reader rebuilds text, ranges and origins, then recomputes Prompt and Slice
digests without using unverified offsets.

A mismatch fails without v1 fallback. Public diagnostics expose a code.
No writes or admission occur. Success establishes consistency with supplied
inputs. Input authenticity, classification and native turn integration remain
open.

## C1b — Isolated check of the private Native 4 object

The candidate reader `preparation_call::native4::verify_native4` compares
the raw object with independent evidence supplied by its caller. It requires
version 4, the v2 admission binding and v2 provenance. The requested level
is explicit and empty for automatic routing. Root, policy, project and monitor
notice must match compact producer bytes. This proposal represents an absent
project or notice as a present null field. Missing or duplicate keys fail.

Checks include the validated intent, principal, turn ID, revision, provider,
question and prompt origins. Errors expose a code and retain private technical
causes. No SQL access, read authority, receipt lookup or dispatch. Historical
versions retain their reader. Integration awaits v2 capture and receipt,
transition and authority checks. Recipe `preparation-native4` defined,
seven tests, zero executed.

## C1b — Comparing a v2 admission capture

Once the turn and provenance have been checked, the private Native 4 reader
builds an expected capture. The caller must compare it with the independent
receipt’s bounded raw capture. Mandatory `capture_version` is 2. The eleven
required components are preparation ID, source revision, provider, provider
source, level, target, context mode, intent reference, settings digest,
prompt and provenance.

`intent_reference` holds the BF25 Intent reference from the verified join.
The v2 manifest must retain its exact bytes even though its separate reader
accepts reordered members. Any mismatch fails without fallback. Only the
code is public. Encoded captures contain the private prompt and must stay
out of diagnostics.

Recipe `preparation-native4` adds two refusal and recovery tests. Receipt
lookup, current rights, classification and comparison inside the transaction
before reservation still require integration. Comparison alone authorizes
neither renewal nor dispatch.

## C1b — Expected v2 receipt and isolated verification

`native4::receipt::ExpectedReceipt` reconstructs a private receipt from
the verified turn and supplied witnesses. The caller must authenticate the
principal, bound inputs, hold the Trust guard and resolve each Slice reference
against the current project and policy. Missing attribution or a stale revision
fails. The output label comes from `ExecutionDomain::prepare`.

The candidate uses `trust::encoded` for the policy and typed v2 request
(event, revisions and validated intent). AdmissionRequest binds, in order,
`blp-preparation-admit`, the principal and these request bytes. Policy covers
the policy bytes. The reader requires exact compact subobjects for the root,
both references and classification. It checks the eleven capture components
separately. Errors must never display the private receipt.

Two additional tests are defined in `preparation-native4`. The test resolver
is simulated. Storage, the actual request producer, transition, BLP v2
attributions and point-of-effect checks still require integration.
This comparison grants no rights.

### V2 request and receipt name (isolated candidate)

Given bounded input, `Snapshot::prepare_request` expects a version 2 object
with an admission event, policy and Trust revisions and an inner v1 intent.
The principal comes from the authenticated context. Parsing preserves
duplicate intent keys until strict validation. Stale revisions, duplicate
or foreign fields fail without writing. Initial production and reconstruction
share a single reference encoder.

`ExpectedReceipt::filename` derives the name from the recomputed admission ID
alone. `verify_named` requires the exact name before comparing content.
Even a different valid v2 name fails. No supplied path is opened.
Two cases in `preparation-native4` cover refusals and recovery.
Public routing, protected reads and transaction integration remain open.
The historical version is never a fallback.

### Private v2 receipt read (isolated candidate)

With the caller holding the current Trust guard, `verify_stored` compares
directory and connected database identity before and after the read.
It opens only the recomputed name relative to the directory descriptor.
The shared `with_bound_root` guard requires the caller’s open `RootBinding`
descriptors. A foreign binding must fail even when the connected store and
expected receipt agree. A byte-identical receipt copied into another root
must also fail when the store and binding agree but the expected root differs.
The isolated scenario specifies both refusals and local recovery. It has not run.
Native SR1 framing checks file extent and integrity. Its historical SHA-256
provides neither BF25 identity nor authentication.

Only a missing file at open without a secondary failure yields
`blp-admission-not-found`. Truncated framing retains its storage cause.
A different principal fails even with intact framing. The isolated test
`receipt2_reads_private_frame_and_recovers` specifies these cases and
recovery on the original root. Reading publishes nothing. Transaction
integration, actual guard ownership and destination checks remain open.

### BF25 slice attribution (in-memory candidate)

The candidate `SliceIndex` reads only slices already separated by a trusted
producer. Each object requires `attribution_version: 2`, a Slice-domain
`canonical_reference`, project path bytes, policy revision, level,
compartments, actor, timestamp and reason. Adding a historical digest
invalidates the object.

Within one revision a reference and project pair must be unique. History
starts at 1 and stays contiguous. An empty revision removes access for this
lookup without erasing the previous minimum level or compartments. A later
label must dominate its predecessor. Only the last revision feeds receipt
reconstruction. A different project or a missing slice refuses that operation.

The `preparation-native4` recipe specifies rejection and recovery with the
original inputs. The isolated reader cannot establish completeness or actor
identity. The historical record remains unchanged. Protected record integration,
cross-format mappings, the transaction and destination checks remain open.

### Historical classification projection (candidate source)

`project_historical_labels` rebuilds the text and original manifest from
producer inputs. An origin change fails even for identical text. For each
verified slice the reader recomputes the historical digest and BF25 reference
over the same bytes. Ambiguous mappings within this set fail. Identical
repetitions share an attribution for the same project and revision.

The private projection keeps rows grouped by revision, including empty
groups, preserving actor, timestamp, reason, project and classification.
A slice with no attribution anywhere in the supplied history fails.
An old row grants no current rights. This in-memory operation rewrites no
record and establishes neither source completeness nor durable transition.
The recipe covers changed origins with equal text, distinct line endings,
a foreign project and recovery on the original inputs.

The preview borrows the verified historical record. Before indexing rows
read back, it requires byte equality with the expected projection in order,
including empty groups. The projection test covers an omitted final revision,
a repeated row and a change to the actor alone. It distinguishes an initial
label from refusal after withdrawal. The resulting index cannot certify
record freshness or authorization at the point of effect.

The private `lookup_event` reads both physical keys, `pt-` and `pt2-`,
derived from the same validated send. Autocommit, a foreign parent or two
rows cause refusal. It reads no body and writes nothing. The in-memory SQL
test covers recovery to a single row after a conflict. Absence grants no
reservation. The public path must still ensure a guarded immediate transaction,
verify the durable transition receipt and exact intent, then check the reader.

The private `verify_historical_intent` requires independent original send
evidence. Both intents undergo strict decoding. JSON field order may differ,
but canonical bytes must match, including message whitespace. The check binds
the legacy key, hash, preparation, provider, revision, displayed question,
context and target to the recorded turn. Missing originals refuse conversion.
The caller still owes custody, Root, principal and admission event checks.
There is no dispatch or active format change.

The private `historical_link_in_tx` checks both keys and reads the native v3
turn in the same transaction. It requires the expected Root, consistent
provider source, requested level and intent witness. The test covers a missing
row, a changed database identity in the synthetic Root and recovery on the original Root with stored
byte readback. This check decides neither turn status nor replay eligibility.
It publishes nothing and creates no reservation.

The private check also requires SQLite writer state on `main` for this
connection. An idle deferred transaction or read snapshot is refused before
lookup (`preparation-main-writer-required`). SQLite errors propagate.
The check neither starts nor upgrades a transaction. Writer state establishes
neither the initial BEGIN mode nor reader authority. The existing scenario
specifies an immediate witness, both refusals and writer recovery on the
same database. Execution is deferred.

In the preparation broker, key lookup, replay detection, body reads,
insertion, update and readback explicitly target `main.preparation_turns`.
The historical scenario introduces an empty temporary namesake and checks
that insertion leaves it untouched. Other tables and connection privileges
remain unqualified.

Eight neighbouring turn queries also use SQLite main in dialogue, proposal,
reads, historical recovery and both budget modules. Release joins the turn and
reservation in that database. Before moving reserved to estimated, mark_attempt
requires the same preparation ID. A mismatch returns preparation-budget-witness-unmatched
before estimation. The preparation-calls-rust scenario restores the parent on
the same reservation with two temporary namesakes. No budget limits change.
Queries outside these paths remain outside the scope of this check.

The preparation-calls-rust recipe includes the path-linked CLI and
confidentiality test sources and both admission binding modules. Declared
inputs do not establish actual compiler inputs, Cargo features or binary profile.

The private historical reader requires the original intent, its source Root
and the receipt binding together. It checks Root separately and compares the
binding derived for the subject and admission event. Missing evidence, a foreign
Root or conflicting binding fails without writes. The SQL scenario specifies
these refusals and recovery. Independent custody remains required before public
integration. No scenario has run for this change.

The historical reader also compares the exact JSON value of `user_message`
in the v3 prompt with the proposed message, including whitespace. The manifest
checks framing and field names. A mismatch returns `preparation-event-conflict`.
The scenario holds the displayed question constant, changes prompt and manifest
together, then restores both. This internal check proves neither custody of the
full send nor replay authority. The scenario has not run.

Before reading the private v2 receipt, `verify_stored` checks the complete
admission request, authenticated subject, revisions and policy reference
against the expected receipt. A changed message under the same ID or changed
policy at the same revision yields `preparation-receipt2-mismatch`. The
scenario returns to the original inputs after each refusal. Independent
request custody and current source permissions remain caller obligations.
This private path remains untested.

### Replaying a v1 admission

Before returning metadata for a recorded admission, the engine checks current
rights and compares the capture with the validated request. It checks preparation,
revision, provider, target, context mode, level, send digest and the framed
message including whitespace. A mismatch stops replay before success is reported.
Refusal does not rewrite the receipt. Replay input cannot serve as an independent
original for BF25 migration. Runtime verification remains open.

The isolated `blp-preparation-admission-public` recipe specifies a successful
HTTP replay followed by a change to the captured revision alone, retaining the
request and valid framing. It expects HTTP 500 and `blp-admission-record-invalid`
without dispatch or changes to observed counters, then restores the receipt
and checks CLI replay. This scenario has not run.

The recipe requires Python assertions before creating its result directory.
For all five mutations it reads back the bytes before and after refusal.
Even on request failure it attempts restoration if the bytes still match
the injected fault. It reports unexpected contents without replacing them
and preserves both errors if recovery also fails. This requires an isolated
single-writer fixture. It does not cover abrupt termination or concurrent writes.

### Historical send provenance

CLI and HTTP dialogue sends use `preparation_send_and_dispatch`.
The `preparation_commands.request` column receives a `PreparationCommand`
in `preparation_write::apply`. Matching preparation and event keys in this
journal cannot establish custody of a `PreparationSend`. The v1 capture
does not retain the send event, `capability_hash` and `model_policy_hash`
as separate fields.

The private SQL scenario `historical_sql_link_checks_root_and_recovers`
deliberately places identical send bytes in a synthetic command row. It
requires a valid control, rejection with `preparation-original-intent-required`
when independent evidence is absent, recovery with evidence and unchanged
decoy request bytes. This unexecuted scenario uses fixture-supplied evidence.
Actual provenance and read authority remain open.

### Connected database identity during historical reads

The private entry point `historical_link_in_tx` uses the supplied
`RootStore` connection. Before and after reading, it compares the directory
and connected database identity with the caller’s expected binding.
A mismatch refuses the lookup. If the read and final observation both fail,
both causes are retained. The row comparator stays private to this module.
The caller retains the open binding, rights guard and immediate transaction.

The scenario `historical_sql_link_checks_root_and_recovers` also requires
two isolated roots in `SWARM_PROTECTED_FIXTURE_AREA`. On the connected root,
the fixture checks that foreign keys are enabled and inserts the parent
preparation in the transaction before the first turn. After a local control,
both the row and evidence name the second root. Row comparison alone must
succeed while the connection-bound lookup must refuse without changing the
row and then succeed after restoration. A path swap during a successful read yields
`Cleanup` with no primary error and the exact `material-project-instance-changed`
refusal. The next pre-read check returns that refusal directly. The fixture
requires both forms and a successful read after restoring the path. The
identity check supplies neither the original send nor its authorization.

### Private historical turn mapping

After checking the v3 turn and original send, `historical_link_in_tx`
produces a canonical 14-field row in memory. It binds root, principal,
preparation, revision, send and admission events, admission ID, provider
and source, historical ID and request hash, target ID and intent reference,
and the BF25 reference recomputed over the prompt bytes. The prompt text
stays out of the row. `verify_readback` requires identical bytes and returns
`preparation-transition-mapping-mismatch` without displaying the row.

The SQL scenario specifies a mutation per field, a duplicate key and recovery
of the original row after restoration. It has not run. This projection writes
nothing. The transition receipt must still bind project, policy, attributions,
inventory and mapping uniqueness under current authority. No cutover occurs.

For a nonempty batch of recomputed mappings, `verify_mapping_batch` checks
the retained root and uniqueness of both historical and target keys. Each
readback row must match exactly once in any order. The SQL scenario separates
two events with identical messages, rejects replacement of the second row by
the first and restores the pair. This in-memory check cannot detect an item
omitted from both the supplied source set and the readback. Actual inventory
completeness requires separate evidence. The scenario has not run.

### Turn coverage for one v3 preparation

The private candidate `verify_historical_inventory_in_tx` covers one nonempty
preparation consisting entirely of native v3 turns. Under the caller’s guarded
immediate transaction it recomputes mappings from current rows, checks supplied
bytes and compares identifiers with `main.preparation_turns` for that preparation.
Omitting a turn from both supplied lists leaves an unmatched SQL identifier
and yields `preparation-transition-inventory-mismatch`. No row is changed.
Read, SQL finalization and root observation errors remain distinguishable.

The private scenario specifies a complete control, a shared omission, another
parent, a row changed after projection and recovery after restoration. It has
not run. This comparison cannot establish coverage of other preparations or
files, original custody or current authority. It publishes no receipt and does
not cover a mixed-format transition.

### Original historical assembly inputs

The private mapping reader also requires the original context, instructions,
optional plan and assembly data. It rebuilds the prompt and v1 manifest with
the historical producer. It compares the text and the manifest bytes taken
directly from the same SQL row body. Re-encoding the decoded manifest would
mask representation changes. The ordinary reader keeps its signature and
returns no additional SQL body.

The scenario expects `preparation-historical-manifest-mismatch` for changed
instructions and for one space added inside the manifest JSON object, with
recovery after each restoration. It has not run. This comparison cannot
certify the origin of the inputs provided by the caller.

### Classification history across the whole preparation

After checking every row and closing the SQL cursor,
`verify_historical_inventory_in_tx` uses the open project path.
It collects verified slices of each prompt inside the transaction.
Identical slices coalesce. The private preview retains revision order
and empty groups after withdrawal. The caller must bound total text size,
authenticate the supplied history and compare readback groups through
`HistoricalPreview::verify`. No grant is issued.

The two-turn source scenario uses distinct instructions. Missing coverage
of the second turn or labels from another project must cause
`blp-classification-required`. Omitting the empty revision must cause
`blp-attribution-projection-mismatch`. Each refusal is followed by the complete
control. The scenario has not run. Persistence and cutover remain unqualified.

### Joint readback under the project policy

The private entry point `verify_historical_readback` reads Trust from
the open directory using the existing `MAX_STATE` bound. A missing file
remains a storage error. It validates the state and supported extensions,
then requires the expected policy and Trust revisions. A policy bound to
an earlier authority fails even when the supplied Trust revision matches
the current file. It checks all turn mappings and classification groups,
then rechecks Root identity. It returns no content.

The caller must check the actor and supply independently sourced evidence.
It provides a writable Root without an existing Trust reservation.
The reader rejects an existing transaction before taking the shared Trust
lock, then opens an immediate transaction. It requests rollback even on
success, closes the lock and retains combined failures. The lock file may
be created. If rollback fails, inspect connection state before reuse.
The fixture checks preservation of a caller transaction and restoration
of autocommit after rejection. The isolated
scenario covers inconsistent history, three revision mismatches, a missing
group and a duplicate mapping, each followed by the valid control.
Uncompiled and untested. Evidence persistence, recovery and the public
path remain open.

### Project path and historical classifications

Classifications depend on the project path. Both directory and SQLite
descriptors can remain valid after replacement of `.swarm`. The private
reader therefore also calls `verify_material_path` before and after the
read. Another Root at that path causes `material-project-instance-changed`.
A final error suppresses success and preserves any read error. These two
observations cannot detect a substitution reversed between checks.

The isolated SQL scenario uses two open Roots, substitution during a read,
rejection at the next entry and recovery after restoration. Both existing
recipes list the relevant sources in their declared inventories. No test ran.

### Transition reader identity

For private readback the host supplies the authentication source and the
expected current reader independently of the evidence. Under the Trust
lock, the reader authenticates against the freshly loaded state before
accessing turns. An empty or mismatched expected subject causes an
authorization refusal. The isolated scenario covers reassignment of the
same credential and a disabled identity, restoring the control after each.

This comparison grants no role, mandate or disclosure right. Historical
actors remain unchanged. Authorization at the point of effect and runtime
checks are still outstanding.

### Sender at the worker’s final HTTP check

For every matching admission the worker requires one active sender identity
in the same Trust state used to verify labels. A clearance left behind
after identity removal is insufficient. The generic refusal is
`blp-access-denied`. The CLI retains the egress reservation through HTTP IO.
This establishes neither physical identity nor a business mandate. The
isolated scenario changes or disables the sender with unchanged policy,
then restores the control. Uncompiled and untested.

### BF25 — recovering v1 publication (unexecuted source)

For new admissions the producer retains the consumed JSON intent and v1
receipt body in the private Root. The `bf25-original-<id>.receipt` file
contains sensitive data and excludes the authentication token. The producer
creates it exclusively and reads back the retained bytes before publishing
the ordinary receipt. The exclusive egress reservation precedes definitive
authorization under Trust and excludes cooperating sends during publication.

```mermaid
flowchart TD
  A[Authorized admission] --> B[Original synced and read back]
  B --> C{Identical v1 receipt present}
  C -->|Yes| D[Current consumer checks]
  C -->|Missing| E[Refuse matching send]
  E --> F[Recheck same admission and authority]
  F -->|Identical bytes| B
  F -->|Conflict| G[Refuse without replacement]
  C -->|Different| G
```

After interruption, the send path before reservation, dialogue and worker
refuse matching cases with `blp-admission-recovery-required`. Only an identical
authorized submission can complete publication. Sync failure leaves durability
uncertain. An unreadable companion cannot be scoped and blocks the read.
The cost of scanning all originals in the Root remains unmeasured.

Private historical inventory compares original, receipt, SQLite turn, provider
source, settings, prompt and provenance. Legacy v1 receipts without originals
remain readable but cannot prove migration. Both files share a trust boundary
and lack independent protection against simultaneous rollback. External custody,
historical assembly inputs, public v2 transition and prevention of duplicate
recipient effects remain open. The Rust scenarios for corruption, interruption,
conflict, recovery and missing originals have not run.

### Turn provenance at the final HTTP gate

For every verified matching admission the worker also compares serialized
turn and receipt provenance, target, context mode, requested level and
provider source in both envelopes. Identical text alone is insufficient.
Missing provenance yields `blp-preparation-provenance-required`, differing
fields yield `blp-transport-source-changed`. Encoding errors keep their
cause. The isolated scenario replaces a v3 envelope with v1 lacking
provenance, expects refusal, restores the bytes and checks recovery.
When an HTTP turn has no exact admission but a recorded
turn in this preparation has a receipt, the gate refuses before request
construction with `blp-transport-admission-required`. A new event or provider
cannot authorize that history. Detected incomplete publication still takes
precedence. Reconcile evidence, then submit an authorized intent with its
own admission. Never retry automatically. A successful scan with no matches
retains the legacy path. Loss of both records remains undetectable without
an independent reference. Uncompiled source, unexecuted
scenario, no provider effect established.

### BF25 — checks before handing text to a CLI provider

The parent checks the registered turn before creating a workspace. The helper
checks its parent and repeats the gate on the row supplying the text to
`PreparedExec`. The parent's egress reservation remains required. For an exact
admission, the engine rechecks policy, active sender, provenance and settings
under the Trust lock and requires the original witness with its receipt.
An HTTP grant identifies no CLI account. Executable and arguments alone
cannot authenticate that recipient.

```mermaid
flowchart TD
    A[Turn and process identity] --> B{Admission or protected history}
    B -->|Exact admission| C[Check sender and origin]
    C -->|Missing evidence or withdrawal| D[Refuse with cause]
    C -->|Valid evidence| E[Refuse unverified CLI recipient]
    B -->|History only| E
    B -->|No match| F[Existing CLI checks]
```

Restoring both records still yields `blp-cli-destination-unverified`.
Verify recipient attribution before a new decision. Never remove receipts
or retry automatically. An original alone yields `blp-admission-recovery-required`.
A receipt alone yields `preparation-original-intent-required` for the exact turn.
The worker passes safe codes to turn settlement. An attempted charge remains
estimated. Loss of both records is indistinguishable here from unmatched
legacy input. Resolving that limitation requires an independent reference.

The planned `blp-preparation-worker-gate` recipe covers an inert provider,
sender withdrawal, missing records, recovery and a new event.
`preparation-calls-rust` covers helper error projection. These cases establish
neither actual execution nor a positive CLI grant.

### Refusing overlapping turn names

The legacy producer derives both names from the same validated intent.
Inside the immediate main transaction, any presence of the BF25 name
refuses with `preparation-event-conflict` before replay, capture or
reservation. The historical name alone retains its existing handling.
The presence check does not authorize a transition or Native 4 replay.
The named overlap test uses a synthetic SQL row in an isolated fixture
and verifies the historical reservation.

### Local admission publication witness

A fresh admission retains a minimal Trust evidence commitment after publishing
the companion and before the receipt. Confidentiality decisions, revisions and
rights remain intact; no SQL reservation or provider send occurs. The
`blp-admission-publication-v1` event binds the opaque admission reference and
the digest of the receipt bytes. Historical receipts without an event retain
their replay behavior. If both receipt and companion disappear while the event
remains, readmission refuses with `blp-admission-recovery-required`. Receipt
consumers verify the digest and require the companion when the event exists.
Publication failures preserve their known or uncertain outcome.
The local guard does not establish independent retention outside restoration,
or detection of both missing files by every reader or sender. External checkpoint
and Native 4 integration remain open.

The local witness also carries a digest of the preparation, provider, and
captured request reference. Reader and last-use transport checks consult the
validated journal commitments before taking the historical path. A missing
matching receipt refuses with `blp-admission-recovery-required`, even when
both producer names are absent. The public digest does not publish original
values. Corrupt evidence refuses; a historical Root without a relevant event
retains its existing handling. This still does not establish a checkpoint
independent of a restored Root.

The public legacy producer refuses an inner v2 intent and an envelope without
an independent v2 binding before replay or reservation. The test
`legacy_send_refuses_unbound_v2_before_replay_or_reservation` covers an existing
row and a fresh event. The v2 linkage contract retains a v1 inner intent;
activation requires a verified v2 receipt under custody.

The private candidate constructor `native4_bytes` forms v4 bytes from
actually captured inputs and the receipt binding already verified by its
caller. It rebuilds v2 provenance, preserves canonical raw subdocuments and
refuses before returning bytes if the reader cannot confirm the witness. It
publishes neither a receipt nor a SQL turn. Encode-to-readback and witness
substitutions are covered by `preparation-native4`. Custody and the SQL
hookup remain to be established.

The real `capture_in_tx` producer now provides its internal consumer with
metadata and the borrowed assembly inputs used to build the text within the
same transaction. The v1 path retains its representation and checks. The
callback itself grants neither rights nor a v2 receipt. This prepares Native 4
without reconstructing historical inputs; there is no v4 SQL turn or new grant.

The historical comparator prepares a private internal version 1 projection
binding the observed Root, project, preparation, authenticated reader,
revisions, entire policy record, exact mappings and verified groups. Mappings
are sorted by bytes; groups keep their verified order. The output leaves the
comparator only after successful rollback, lock release and Root recheck.
Readback comparison requires identical bytes. This local projection still
requires an authorized writer and independent retention; no signing,
publication or SQL migration takes place.

The candidate `verify_historical_stored` reader additionally requires a
framed file read from the retained Root directory under the same Trust and
SQL guards. Its technical name is addressed by the projection bytes; exact
comparison is the check, with no new BF25 digest domain. Absence refuses
without recreating anything. Only the fixture publishes, changes and
restores the file to check refusal and recovery; an operational writer and
independent custody authority remain open.

The `blp-preparation-admit` path recognizes a v2 request under the same
current guards. It retains the v1 inner intent as raw JSON, derives linkage
and BF25 keys for actual capture, and projects attributions from the validated
Trust record. Candidate receipt construction takes place inside the rolled-back
read transaction. Until independent publication exists, the path refuses with
`blp-admission-v2-custody-required` before any receipt, event, turn or reservation.
Historical versions keep their flow. The producer test covers access denial,
candidate refusal and unchanged state.

The private v2 companion retains the exact raw request and canonical receipt
using the existing framed, create-only primitives. The candidate refuses
different content and forbids backfilling a companion when the receipt exists,
then verifies request and policy references. The v2 reader requires both
records under the retained Root. Only the fixture exercises this storage;
the public path still refuses v2 publication with HTTP 409, and insufficient
clearance with HTTP 403. Publication custody and independent checkpoint
remain open.

The candidate producer now verifies reconstruction of the private witness
from exact assembly inputs and immutable fields of the actual prospective
row. The public PreparationTurn projection is not a prompt source. This
initial witness does not cover subsequent worker changes. Substituted rows
or inputs refuse. The typed v2 classification AccessDenied follows the
same HTTP 403 path as v1; other technical causes remain distinct.

The private candidate companion uses local format version 3 to retain the initial producer witness as well. Readback compares the actual row and Native4 bytes with reconstruction from that witness. A substituted nonce, foreign row or missing record refuses without opportunistic reconstruction. The checkpoint verifier requires both hybrid signatures, independently supplied pins and a unique event included in the retained prefix. A later event, even signed, is insufficient. These fixture primitives establish no external custody authority and publish no receipt.

The HTTP/CLI send consumer now recognizes a canonical v2 envelope, preserves strict validation of its intent and requires a current local identity under the Egress and Trust guards. Without independent receipt custody it refuses with 409 (or identity refusal with 403) before any record lookup, SQL reservation or launch. The positive path remains to be connected.

The initial witness now reconstructs the prompt bytes, immutable prospective row fields and Native 4 without a new identifier or capture. The public producer compares that reconstruction and the actual row against the same receipt before refusing publication. Custody of the retained witness remains a prerequisite for the future consumer.

Receipt reconstruction binds the retained witness to the current slices in the protected policy history and recomputes classification. The producer compares the entire reconstructed receipt with its original capture receipt. This verification publishes nothing and does not establish trust in the local witness without custody evidence.
