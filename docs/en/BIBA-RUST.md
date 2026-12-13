# Rust Biba — architecture and technical contract

[Bell-LaPadula: available capabilities and limits](BELL-LAPADULA.md).

Biba is Swarm’s reference integrity rule, confirmed by the user on 26 October
2026. This is the target requirement; current integration covers the local
`trust` core, not every Rust mission. This page describes inspected producers
and consumers without presenting target behavior as delivered functionality.
[Operator guide](actions-confiance-rust.md) ·
[Français](../architecture/BIBA-RUST.md) ·
[dated audit](../plans/migration-rust/evidence/20261026-biba-integration-audit/PLAN.md).

## Model and trust boundary

For an introduction, the distinction from Bell–LaPadula, and customer refund
and supplier invoice examples, see [Biba and AI agents](BIBA-AGENTS.md).
Their diagrams describe a reference architecture, distinct from the simulated
connectors implemented below.

[Separation of duties and audit evidence](BIBA-GOVERNANCE-AUDIT.md) extends that
target, including limits of hash chains, signatures and independent witnesses;
it does not extend the mechanisms delivered by this page.

The contract selects strict Biba with four ordered levels I0–I3. For ordinary
access, `check_biba` permits reading when subject ≤ object, and writing/invoking
when subject ≥ target. This is integrity control, separate from confidentiality,
authentication and Linux confinement. Historical reference: K. J. Biba,
[MTR-3153, 1975](https://seclab.cs.ucdavis.edu/projects/history/papers/biba75.pdf);
the [CERIAS record for the 1977 revision](https://www.cerias.purdue.edu/apps/reports_and_papers/view/2834/)
identifies ESD-TR-76-372. The levels and procedures below are Swarm’s contract,
not external certification.

| Boundary | Actual authority | Limit |
| --- | --- | --- |
| Local CLI / configuration | operator owning the opened root | no business authority derived from `actor` |
| HTTP / configuration | native session, Host/Origin, CSRF and bound root | operator cookie is separate from business bearer |
| Business command | current identity found by stored token digest | supplied `actor` / `integrity` grant no rights |
| Official I2 object | admitted mandate, action, approval and simulated effect | fixed protocol labels, not client classification |
| Business reads | I2 `read-object`, I1 `read-original` | cross the read monitor |
| Operator audit | `show`, `export`, `anchor` | outside the business principal’s read monitor |

Admissions are named trusted procedures: I3 creates a new I2 mandate; an
authenticated request within its terms creates a new pending I2 action. Original
bytes and digest remain retained. This never raises the requester’s level or
permits I1 to invoke an I2 effect directly. Configuration and operator audit are
part of the trusted base; an operator session must not be handed to an agent
expected to be isolated using only its business token.

After root bootstrap, HTTP preview/apply now require a current I3/admin identity under lock, before replay. Local operator CLI remains a separate recovery path. The cookie remains operator authority for other routes: this increment does not qualify global native isolation.

## Implemented integration

**27 October increment**: business returns and historical replays cross `trust/response.rs`. I1/I2 may read an I2 object; I3 receives only a named `trust-status-ack-v1` acknowledgement (identifier and closed state, no parameters or original). This neither relabels the object nor grants authority. Status is not approval or acceptance evidence. Publication and late errors remain attributed. See increment evidence to distinguish source, verified candidate and installed version.

```mermaid
flowchart TD
  UI[trust-actions page and Admin] --> HTTP[Native session and CSRF]
  HTTP --> API[service/trust.rs]
  CLI[Local trust CLI and environment token] --> CLIR[swarm-cli/trust.rs]
  API --> PRINCIPAL[RootStore::trust_as_principal]
  PRINCIPAL --> LOCK
  CLIR --> STORE[RootStore::trust]
  STORE --> LOCK[Opened root and historical flock]
  LOCK --> CFG[Operator configuration]
  LOCK --> AUDIT[Operator audit]
  LOCK --> EXEC[trust/operations.rs]
  EXEC --> AUTH[Supported policy and current identity]
  AUTH --> REPLAY[Replay bound to content and authority]
  REPLAY --> RETURN[trust/response: readable object or acknowledgement]
  RETURN --> PUB
  AUDIT --> PUB
  AUTH --> TRANS[Admission and exact transitions]
  TRANS --> MON[check_biba for read write invoke]
  MON --> SPI[Two fixed simulated connectors]
  TRANS --> STATE
  SPI --> STATE[State and evidence under one lock]
  CFG --> ADMIN[HTTP: current I3 after bootstrap]
  ADMIN --> CONFIG[Operator configuration preview or state]
  CONFIG --> PUB[Typed output; publication on mutation]
  STATE --> RETURN
```

Producers: `swarm-engine/src/biba.rs`, `trust_types.rs`, `trust/command.rs`,
`trust/config.rs`, `trust/operations.rs`, `trust/proof.rs`,
`root_store/trust_store.rs`. Entry points: `swarm-cli/src/trust.rs` and
`swarm-web/src/service/trust.rs`, under `rust/crates/`. Served UI:
`web/trust-native.html`, `.js`, `.css` and embedded i18n assets. The pure guard
alone does not mediate every engine access.

## Admission, approval and effect

```mermaid
sequenceDiagram
  participant A as I3 Admin
  participant R as I1 Requester
  participant M as Owning trust service
  participant V as I2 Approver
  participant E as I2 Effect service
  participant S as Local state and simulated ledger
  A->>M: mandate-create with exact terms
  M->>S: New I2 mandate and attributed evidence
  R->>M: request with bearer, mandate and idempotency key
  M->>S: Retained original and new pending I2 action
  V->>M: approve with exact digest and parameters
  M->>S: Separate approval under current policy
  E->>M: commit with protected action identifier
  Note over M,S: Exclusive lock rechecks identity, mandate, revision, approval and content
  M->>S: Intent, unique native entry and receipt
  alt Simulated response lost
    M-->>E: unknown
    E->>M: reconcile
    M->>S: Read exact native receipt without another effect
    M-->>E: reconciled
  else Known response
    M-->>E: committed
  end
```

A role alone is insufficient: `approve` requires an authorized I2 write and,
when configured, a subject separate from the requester; `commit` requires an
authorized I2 invocation. The level comparison also permits I3, subject to the
required roles. A configuration revision makes earlier mandates stale.
Revocation prevents a new effect; reconciliation may still inspect an existing
effect and does not undo it. Replay returns a historical result to the same
current authority; it does not establish a fresh mandate admission.

The closed version1 connectors are `local-ledger-simulation` and
`local-access-simulation`, sharing the idempotency domain. The latter writes a
simulated access ledger, not OS permissions. No arbitrary provider, executable,
URL or real payment is executed.

## Persistence, policies and errors

Schema1 state lives in `.swarm/trust-actions.json`, including base64 original
bytes; the lock is `trust-actions.lock` and the separate HMAC key is
`trust-actions-proof.key`. The root is bound to its opened instance. Writes use
atomic storage primitives; late close/output errors preserve
`trust_publication`. An error therefore does not prove absence of effect:
inspect the same action and reconcile when needed. Missing key material is
never silently regenerated for configured history. Pending Go initialization
refuses mutation, without an automatic recovery implementation here.

The four policies, units, bounds and zero semantics are listed in the
[guide](actions-confiance-rust.md#public-contract). They follow configuration →
validation → revisioned preview/application → Admin/CLI/API → transitions.
Retention is recorded without purge in this core. Representation bounds
(8MiB state, 16MiB command, 32-byte key) remain separate from operator choices.
Recognized activation of an unported advanced policy refuses operations.
`trust/extensions.rs` rejects unknown names, wrong types and duplicate policy
keys. Configuration cannot edit an unported block: omission/null preserve it;
only identical compact bytes of an existing block may be resubmitted. Historical
inactive blocks remain readable without rewriting, subject to structural checks.
This closes the audit cases without claiming a full port of nested business
validation or its consumers. The 26 October audit remains unchanged.

A business denial returns `state:denied`, attributed evidence and no change to
mandates/actions/effects. Format, authentication and conflicts remain distinct
errors (CLI2/4/3, HTTP400/403/409 by cause). Pure `verify` takes a v2 export,
schema1 HMAC anchor and separately acquired key. Verification establishes neither
third-party time, protection against the same UID nor independent acceptance.

The [P02 vault](P02-TOKEN-VAULT.md) exposes in-memory substitution per batch
and resolution under a mandate in the local Rust API. Q04 invoice preparation
uses this vault to produce a projection and a minimal draft. Draft delivery
belongs to the proposed pilot.

The in-memory receiver's `record_with_diagnostics` reports a refusal or a
recorded draft to the authorized operator journal and console. Neither
output contains invoice terms or recipient details. Each writer or flush
failure is returned separately without changing the record result. A
recorded draft refers only to the in-memory receiver.

## Bell-LaPadula confidentiality — delivered administration, undelivered control

Confidentiality separate from Biba integrity, independent and combinable: a
classification is an ordered level plus compartments; reading requires the
clearance to dominate the source, output requires a destination dominating the
fixed execution domain. The `swarm-confidentiality` crate holds these pure data
contracts, with no private content in diagnostics. Verified (unit and
integration tests dated 31 October 2026): validation and dominance/join, fixed
domain bound to the policy revision, revisioned persisted history with
controlled replays, refusal of unknown subjects and catalogs that relabel
history. Not verified: attribution of real content, file/network/provider
mediation, exact human declassification — hence `runtime_enforced:false` and
`runtime_authorized:false`, kept in every response.

```mermaid
flowchart TD
  ADMIN[Authenticated I3 Admin] --> CLI[trust CLI and trust-actions HTTP]
  CLI --> OPS[trust/confidentiality.rs]
  OPS --> POL[Revisioned history in trust-actions.json]
  POL --> CHECK[blp-check: diagnostic on supplied labels]
  CHECK --> OUT[Computed output classification]
  OUT -. Real-content attribution to build .-> PROD[Protected producers]
  PROD -. Fixed domain per execution to build .-> MON[File network provider monitor]
  MON -. Exact human declassification to build .-> HUM[Human validation of bytes and recipients]
```

Solid edges: verified, non-authorizing administration and diagnostics.
Dotted edges: labeled target, no active control. Responses carry
`runtime_enforced:false`; connecting real producers and consumers is the
activation criterion, never flipping the flags to true. Tracking and criteria:
[BLP-APEX](../plans/actions-confiance/BLP-APEX.md); evidence:
`docs/plans/actions-confiance/verification-blp/`.

## Cross-cutting Biba target — integration not delivered

```mermaid
flowchart TD
  AG[Agents and providers] --> LA[Launch and its own policies]
  LA --> MISS[Missions, tasks, memory and files]
  MISS -. Biba integration to build .-> REF[Identity and object provenance]
  REF -. Mediate each access .-> MON[Common Biba monitor]
  MON -. Named admission when required .-> OBJ[Protected official objects]
  OBJ -. Exact authorization at each effect .-> CON[Authorized connector]
  TRUST[Delivered trust flow] --> MON
```

Dotted edges are a target, not active controls. Inspection of
`agent_launch::prepare`, `agent_launch_preflight` and `mission_start` establishes
their own policy/revision/provider checks, without binding to `trust` Biba
identities and objects. Agents access files according to OS permissions; the
application monitor does not intercept those accesses. Before qualifying Biba
across Swarm, inventory and connect reads, writes, commands, memory,
imports/restores, effects and direct bypass paths.

Observable integration criterion: a low fixture identity cannot write an
official object, invoke a higher effect or pass an unendorsed output as a
protected decision; a high identity cannot read a lower original through a
business read. Denials are attributed without protected effects, including
after replay, withdrawal and restart. Admission creates a new object linked to
its original under named authority. Paths outside the monitor remain gaps even
when the pure guard’s tests pass.

## Reproducible verification and limits

Existing guards live in `tests/rust_trust_biba_unit.py`,
`tests/rust_trust_biba.py`, `tests/rust_trust_biba_ui.cjs`; manifest:
`tools/verification/recipes/trust-biba-rust.json`. Separate current source/test
profile results, the actual production binary and its served embedded bytes.
Concurrent workspace edits prevent automatically treating these as identical.
Installed English catalogue bytes may differ from the workspace catalogue:
retain the byte-comparison refusal and check actual rendered labels separately.

Dated audit results:
`docs/plans/migration-rust/evidence/20261026-biba-integration-audit/`.
Earlier porting results remain historical; neither bounded reuse, this document
nor its diagrams establish global conformance.

## Transversal Linux boundary — candidate in progress

The [BT01–BT05 plan](../plans/actions-confiance/BIBA-TRANSVERSE-APEX.md) retains
proofs, refusals and open criteria. Sources connect agent, planner, reviewer and
CLI preparation to `native_provider_exec`. Failures refuse before exec without
an unconfined fallback; no privilege is increased.

Missing workspace attribution stops the helper before provider execution.
The gate diagnostic frame carries `agent-execution-workspace-witness-required`.
The CLI keeps that code and asks the operator to check the authorized workspace
attribution before retrying, in English and French. The message carries no path
or input content.

If the opened workspace differs from its retained attribution, the helper
refuses with `biba-workspace-instance-changed`. The CLI keeps that code and
asks the operator to check the current attribution before preparing again.
This reason is distinct from missing attribution and executable changes.
A Rust test of the boundary (`workspace_instance`) first prepares the same
instance, then replaces the directory at the same pathname and presents the
earlier attribution: preparation refuses with this code, leaves nothing in
either directory, and repeating the stale attribution stays refused. A fresh
attribution of the instance now present is accepted. The test requires
Landlock ABI 6; without it, it only observes the unavailability refusal and
says so. It runs no provider and covers neither the public refusal journey nor
the operating journal.

The gate supplies the expected workspace inode. `Sandbox::prepare_bound` opens
and pins that inode before inspection; Landlock rules and `fchdir` use the same
FD. Replacement refuses. Every descriptor this crate holds lives above 2
(`biba-path-repin` otherwise): the caller owns 0–2 and may reassign them (stdin
dup2) while the profile lives, which would otherwise close a pinned low FD
behind the crate's back. The Landlock ruleset FD is pinned at creation
(otherwise `landlock_restrict_self` refuses `EBADFD`, stage `biba-restrict`). The CLI preparation parent retains a descriptor for the private workspace
created under `<Root>/preparation-cli/`. Its internal channel carries the
versioned identity observation. The helper checks the parent, token and
actual directory identity before passing that identity to the sandbox. A channel closed before the first witness byte reports
`agent-execution-workspace-witness-required`. An invalid format, including a
truncated nonempty frame, reports `preparation-cli-workspace-witness-invalid` and an
identity mismatch reports `preparation-cli-workspace-identity-changed` in the
preparation diagnostics. A channel read error, before the first byte, inside the
frame or after a complete frame, is never reported as a missing attribution: the
decoder reports `preparation-cli-workspace-witness-read` with the original OS
error, and both the helper diagnostic frame and its parent projection keep the
errno. The parent projects this case under the generic `preparation-cli-helper`
code. This is checked on the decoder and the projection with an in-memory
reader, not on the helper's real channel. A process-level test
(`preparation_cli_gate`) runs the real helper with a socket as input: a
well-formed attribution passes the format gate and reaches the next control,
while eighteen malformed forms (truncated frame, unknown version, trailing byte)
are refused with the format code, even when the Root path does not exist. The
refusal therefore precedes the Root open, and with it preparation and provider
execution. Database and workspace stay unchanged. This test does not exercise
the registered nominal journey up to the provider. The CLI adds its own guidance
to the invalid-format code, in French and English, in text and JSON: have the
engine issue a new attribution before preparing again. It is distinct from the
missing-attribution guidance. A process-level test
(`preparation_cli_attribution_classes`) compares on one base a valid witness,
the missing attribution and the invalid one: distinct codes on the parent
channel, distinct operator guidance, same exit status. The changed instance and
the channel read error are not reachable on this entry with an unregistered turn
and are not compared there. The descriptor stays open through controlled
execution and confirmed cleanup. Cleanup refuses a different instance. The
workspace remains outside `/tmp` and `.swarm`. The parent’s original descriptor
does not cross the internal channel.

Tool-free output lives under `.swarm/biba-i0/planning/<claim_id>` or
`.swarm/biba-i0/reviewer/<event_id>`. The engine opens these relative to its owned
private directory; rechecks never create them. Persisted host scope binds path
and inode. Output remains I0 and never grants authority.

```mermaid
flowchart TD
  G[Private gate: identity, policy, sources] --> W[Workspace witness]
  W --> F[Open and compare expected inode]
  F -->|mismatch or error| R[Refusal with causes and cleanup]
  F --> P[Pinned FD and alias inspection]
  P --> S[Sealed prompt, memfd outside stdio]
  S --> K[FD chdir, Landlock and seccomp]
  K --> I[I0 provider and descendants]
  I --> O[Candidate output in workspace]
  I -->|direct official write| R
  O -. Promotions still to qualify .-> V[Official objects]
```

The profile requires Linux/Landlock ABI6 and a single-threaded helper without
privileged capabilities. There is no fallback. FIOCLEX only sets CLOEXEC; the
memfd is relocated outside 0/1/2 before stdin attachment. Non-stdio descriptors
become CLOEXEC. Keyring syscalls are denied. These invariants introduce no new
operator setting.

`tools/verification/recipes/biba-linux-boundary.json` verifies the native profile,
its refusals and an actual injected inode swap. `tests/rust_biba_stdin_transport.py`
compares real sources in a sparse adapter, not the normal engine profile. The
plan separately retains public journeys on their exact images. Compilation does
not install anything.

Limits: reads outside the private Root and Internet networking are not confined
by this profile; it is not a general vault. It cannot freeze an outside unconfined
same-UID writer or privileged mounts. Other control launchers, HTTP/SSE, memory,
imports and promotions remain open. Changed planner/reviewer journeys, transversal
Admin UX, final candidate review and installation also remain open. Global Biba
is not qualified.

## BLP attribution: a new policy does not declassify

`blp-object-attribute` binds an explicit classification to the canonical digest
and project path under current BLP and Trust revisions. The I3/admin actor must
also have clearance for that label. A second attribution of the same object in
one revision remains refused; the same exact event can replay while current.

Across revisions the new classification must dominate every earlier attribution
for that digest/project: equal/higher level and all previous compartments retained.
Lowering, removing or replacing compartments refuses `blp-declassification-required`
before publication, without journal mutation. Admin clearance or a new policy
revision never substitutes for BLP-06 human consent. Equal/stricter renewal works.

History reads enforce the same invariant. An already-recorded decrease yields
`trust-proof-integrity`, safe cause `blp-attribution-history-downgrade`, before
protected projection. It is neither automatically repaired nor silently served
with a higher replacement label. Preserve originals; never edit a live journal.
An inconsistent historical record requires authorized evidence-preserving recovery
(no repair command is delivered here). The control operator owns that recovery;
declassification requires the future BLP-06 contract.

Scope: persisted PAEA attributions and connected readers. Digest/path alone proves
neither physical source-file identity nor copy lineage. Complete preparation-source
classification and transversal file/network/provider mediation remain pending.
See the [BLP plan](plans/actions-confiance/BLP-APEX.md).

### Explicit attribution through public interfaces

`swarm-rust trust blp-object-attribute --root ROOT --input INTENT.json --json`
(identity in `SWARM_TRUST_TOKEN`) and
`POST /api/v1/trust-actions?action=blp-object-attribute` (session, Host, Origin,
CSRF, then `Authorization: Bearer …`) share the existing engine producer.
A current, appropriately cleared I3/admin supplies `schema_version:1`, `event_id`,
BLP `expected_revision`, `expected_trust_revision`, `canonical_digest`
(64 lowercase hexadecimal characters), absolute UTF-8 `project_path`,
`classification:{level,compartments}` and nonempty `reason`. Both revisions come
from `blp-show`, never guessed values.

The producer checks authority and dominance before publication: identical events
replay without rewriting; a different event for the same object/revision, stale
revisions and downgrades refuse. Readers recompute their actual object's digest
and consult current policy: supplying a digest establishes neither source bytes,
physical lineage nor declassification authority. Admin configures policy and now attributes an existing object (BLP-03):
64-hex digest, absolute path, a level and compartments chosen from the re-read
policy — never invented by the page — and a non-empty reason, in two gestures
(preview, then apply replaying the same event bytes). One gesture covers
exactly one object; no automatic scan of unclassified objects exists. This
adds no implicit preparation-source labels
or transversal control. Publication/close failures retain known outcome; reread
before retrying an uncertain result.

### Preparation-source diagnostic

`swarm-rust trust blp-preparation-check --root ROOT --input CHECK.json --json`
uses `SWARM_TRUST_TOKEN`. Equivalent API:
`POST /api/v1/trust-actions?action=blp-preparation-check`, behind the usual
session, Host, Origin and CSRF protections plus separate Trust authentication.
The strict body contains `schema_version:1`, `expected_revision` (BLP revision),
`preparation_id` and `turn_id`. It accepts no classification, identity or
destination. The readonly diagnostic binds the physical Root and keeps the
Trust reservation across the SQL observation.

The consumer rereads the private native prompt and verifies complete provenance.
Every transmitted slice needs a current control attribution for its exact SHA-256
and this project's exact absolute path: instructions, project context, optional
contract, nine JSON values and all JSON framing. `blp-object-attribute` remains
the I3 Admin attribution producer; source names and clearance never invent labels.
Structured values are attributed together at this stage, without their individual
files/elements. A raw document attribution does not cover its JSON-escaped
representation. Operators must establish digests from the actual recorded slices;
this increment provides no inventory screen.

Success returns only authenticated actor, BLP revision, prompt digest, part count
and joined classification (maximum level, union of compartments), with
`diagnostic_only:true` and `runtime_authorized:false`. Clearance must dominate the
join. No prompt text is returned. Unknown/disabled identity refuses authorization
before row lookup. Missing/stale policy, missing historical provenance, wrong
parent/Root, unattributed source or insufficient clearance explicitly refuses.
An altered prompt refuses `preparation-prompt-provenance-invalid`. Storage, SQL,
rollback and close failures retain causes; no refusal becomes empty success.
The reservation grants no future authority.

Recovery: correct the request/revision or explicitly attribute missing slices
under the current policy, then repeat the observation. Never rewrite historical
rows to manufacture provenance. Policy renewal requires current attributions.
This diagnostic does not protect sending or bind its principal/destination and
leaves `runtime_enforced:false`; mediation and output inheritance remain open.

```mermaid
flowchart LR
  I[API / CLI] --> T[Shared Trust reservation]
  T --> A[Current identity and policy]
  A --> N[Native turn bound to physical Root]
  N --> V[Verified provenance over all bytes]
  V --> C[Current attributions of exact slices]
  C --> J[Join and clearance]
  J --> D[Diagnostic without dispatch authority]
```

Any refusal stops this flow; no edge reaches a provider. The reservation protects
this observation rather than a later use.

HTTP distinguishes 400 (invalid intent), 403 (identity/clearance), 404 (missing turn)
and 409 (missing/stale policy, unattributed source, absent historical provenance
or wrong parent). An ungranted principal refuses before turn lookup. Incoherent
provenance, incompatible private Root and storage/rollback/close failures remain
server errors; client status never masks their cause. The operation explicitly
refuses outside Linux (501), without runtime evidence on those platforms.

## Explicit preparation-send quarantine

Delivered locally in version299 and verified against inert receivers: boolean policy field
`preparation_quarantine` persists through blp-policy-preview/apply and is editable
in Admin policy JSON. Absent/false retains legacy behavior/encoding, not an
authorized classified-send mode. Null, strings and numbers refuse. True blocks
new sends (including replay), pending claims and controlled API/CLI transport:
`blp-preparation-quarantined` (send HTTP403). Capability exposes
`preparation_quarantined`; transversal `runtime_enforced:false` remains truthful.

A dedicated shared preparation-egress reservation covers admission/claim and actual transport. The Trust snapshot lock is released before IO, leaving unrelated business writes available.
Exclusive policy apply waits for engaged emission to finish; it does not cancel
it. Operators can stop the turn or use existing configured provider deadlines.
No new whole-operation timeout, attempt or cap. Invalid/unreadable state refuses
instead of becoming disabled. Stale authority cannot lift recorded quarantine;
explicit lifting requires current policy/control revisions.

Finalizing a refusal before an attempt releases only its unstarted reservation,
never refunds an estimated attempt. If operation succeeds but releasing its lock
fails, preparation-egress-operation-completed and cleanup cause remain visible;
recorded admission also retains its receipt. A late error never proves absence
of contact/remote effect. This lock does not classify sources, inherit response
labels or confine direct access/descendants outside controlled transports.

```mermaid
flowchart LR
  SEND[Admission and claim] --> SH[Shared egress lock]
  API[API or CLI transport] --> SH
  SH --> SNAP[Short Trust snapshot]
  SNAP --> DENY[Quarantine true: refuse before callback]
  SNAP --> LEGACY[Absent or false: legacy operation]
  LEGACY --> RELEASE[Release after controlled operation]
  ADMIN[Admin: config or policy apply] --> EX[Exclusive egress lock]
  EX --> CHECK[Repeat current authentication]
  CHECK --> SAVE[Publish Trust state]
```

This diagram describes quarantine only; the legacy branch does not check a
classified domain. Old binaries and direct access do not participate in this protocol.

## Attribution from a captured preparation source

`blp-preparation-attribute` selects a recorded prompt slice using `preparation_id`,
`turn_id`, `expected_turn_revision` (the DTO's `source_revision`) and zero-based
`source_index`. The body also requires `schema_version:1`, `event_id`, BLP
`expected_revision`, `expected_trust_revision`, an explicit `classification` and
nonempty `reason`. Caller-supplied digest, path or actor fields are rejected.
Example body (replace identifiers, revisions and classification with observed
values and an explicit operator decision; these names are not a shipped catalog):

```json
{"schema_version":1,"event_id":"source-classification-1","expected_revision":1,"expected_trust_revision":1,"preparation_id":"PREPARATION","turn_id":"TURN","expected_turn_revision":2,"source_index":0,"classification":{"level":"confidential","compartments":[]},"reason":"Explicit classification decision"}
```

API/CLI share the mutating Trust operation, requiring an authenticated I3/admin
cleared for the chosen label, checked before row lookup. The engine verifies the
parent, revision, native Root instance and complete provenance, then obtains the
slice digest and opened Root path itself. Existing attribution uniqueness,
monotonicity, journal and replay rules apply. The capture selector participates
in event identity; a changed index, turn or reason cannot replay. Identical byte
slices are one object: a second attribution event refuses even for the same label.

The result adds `producer_captured:true`, preparation/turn IDs, `turn_revision`
(the source_revision as a string), `source_index` and `source_count` to the usual
attribution. It returns no prompt text and provides no visual slice inventory.
Classification remains explicit per slice, including instructions, null values
and framing; missing labels never become public. After attributing every distinct
digest, `blp-preparation-check` can check their join. Historical turns without
provenance refuse without silent migration.

HTTP refusals: malformed intent/label400, identity/role/clearance403, missing
turn/index404, parent/revisions/policy/conflict409. Corrupt provenance, mismatched
Root instance and storage/cleanup failures remain server errors. Source-read or
validation failure publishes no attribution; late publication errors retain the
existing Trust effect semantics. This post-capture control attribution does not
establish admission-time classification, durable physical lineage, allowed
classified egress, output inheritance or protection of every result reader.
Quarantine and `runtime_enforced:false` retain their current meaning.

Post-capture classification neither suspends a provider nor retracts bytes already
sent. This operation does not change preparation_quarantine; explicit quarantine
policy remains the delivered emission block. Successful attribution implies no
recipient authorization.

```mermaid
flowchart LR
  A[Cleared I3/admin intent] --> B[Current policy and revisions]
  B --> C[Read native turn bound to Root]
  C --> D[Full provenance then slice index]
  D --> E[Engine-derived digest and path]
  E --> F[Canonical attribution and Trust journal]
  F --> G[Publication or replay without send authority]
```

## Immutable pre-transport admission

Three Linux API/CLI operations reuse current Trust authentication:

| Operation | Contract |
| --- | --- |
| `blp-preparation-input-attribute` | Cleared I3/admin explicitly chooses a label and assembled prompt slice index; engine-derived digest/path, canonical uniqueness/monotonicity |
| `blp-preparation-admit` | Actual authenticated principal, including a non-admin, must dominate the join of EVERY currently attributed slice; no supplied actor/output label |
| `blp-preparation-admission-show` | Metadata only for the current authenticated owner under still-current recorded policy/Root; Admin does not impersonate the owner |

Admission input: `schema_version:1`, `event_id`, BLP `expected_revision`,
`expected_trust_revision`, and `intent`, the existing `prepare send` intention
(version, preparation/revision, provider, capability_hash, message, context/target,
optional level/policy_hash according to its protocol). Schematic example:

```json
{"schema_version":1,"event_id":"domain-1","expected_revision":1,"expected_trust_revision":1,"intent":{"version":1,"event_id":"unsent-intent","preparation_id":"OBSERVED_ID","expected_revision":2,"provider":"CONFIGURED_PROVIDER","capability_hash":"OBSERVED_HASH","message":"Text to classify","context_mode":"full"}}
```

Pre-admission attribution adds zero-based `source_index`, explicit
`classification` and nonempty `reason`. Each index is captured by the SAME
historical send producer under SQL/settings and material Root snapshots. Capture
creates no turn, reserves no budget and contacts no provider. Existing preparation
activation, limits, source/capability freshness, active-turn and contention checks
apply; no new ceiling/deadline. Role, origin, empty values or maximum clearance
never imply a label. Instructions, null values, JSON framing and history also
require attribution. Identical slices are one object: a second event refuses409
instead of overwriting its label. Missing slice index refuses404.

Admission fixes the actual principal and combined prompt classification before
any possible emission by this path. Unknown sources, insufficient clearance,
stale authority and changed intent under the same event refuse without a capsule.
Private create-only `.swarm/blp-admission-HASH.receipt` records complete captured
bytes/provenance, routing metadata without credentials, observed physical Root,
policy revisions/digest and principal. Native framing checks observed extent/SHA
before allocation; its format is neither an operator cap nor authenticated authority.

Output: `admission_id`, `principal`, preparation/source revision, Trust/BLP
revisions, `prompt_sha256`, `source_count`, `output_classification`,
`state:admitted-no-transport`, `runtime_authorized:false`, `runtime_enforced:false`.
Never prompt/key/gate bytes. Metadata read input contains only `schema_version`,
`admission_id`, `expected_revision`, `expected_trust_revision`. Replay retains the
fixed bytes/domain without recapturing history or reserving costs. Changed context
requires explicit source attribution and a new admission event. A new policy never
refreshes an old capsule implicitly: readmit from currently attributed sources.

`admission-recorded`/`admission-replayed` publication is separate from a Trust
business event and does not rewrite the policy journal. Post-rename sync failure
retains `admission-durability-unknown`; late Root/release/output failures retain
known effects. Err therefore never proves capsule absence. Before publication,
refusals create no capsule/turn/reservation. This increment executes or purges no
capsule; retirement/migration need explicit future history-preserving contracts.

Legacy workers/readers do not enumerate these capsules; an ID does not create a
`PreparationTurn`. The domain covers prompt bytes, not provider credentials or
all trusted-engine memory. It authorizes no recipient/transport/descendant or
future output read. Upstream producer labels still do not automatically inherit
through all transformations. Legacy sending retains its current policy; quarantine
can remain active during local classification/admission. HTTP refusals separate
invalid intent400, authority403, absent object/index404, conflicts409; stored
capsule/provenance/Root corruption and IO remain500. Same-UID confinement, backup
rollback resistance, OS mediation and independent acceptance are unproven. No
real data is automatically reclassified.

```mermaid
flowchart LR
  A[Shared producer local capture] --> B[Explicit I3 admin source labels]
  B --> C[Actual authenticated admitting principal]
  C --> D[Every-source join and clearance]
  D --> E[Immutable private capsule without turn]
  E --> F[Revalidated metadata read]
  E -. No transport authority yet .-> G[Account and recipient integration required]
```

Capsule reads/replay do not recapture the parent or establish current provider/
execution-settings freshness. They prove the immutable observation and current
read authority only; future transport must check those preconditions and actual
rights/budgets.

## Recipient binding and last-use transport

Two Linux API/CLI operations extend the immutable admission to account/endpoint
control, without emitting:

| Operation | Contract |
| --- | --- |
| `blp-preparation-destination-attribute` | Privileged administrator records a destination label for the exact account/endpoint of an `api-` connection: name `api-`+catalogue id, mandatory echo of `base_url` and `model` taken from the current connection, config digest recomputed by the Root (never caller-supplied), key never an input |
| `blp-preparation-transport` | The principal owning an admitted capsule observes a go/no-go decision at last use, under the shared egress lock, without emitting |

The binding records `{policy_revision, provider_name, digest, label, base_url,
model}` in the current policy Entry. It is re-recordable (last write wins, like
a slice attribution) and disappears with the Entry: every `blp-policy-apply`
wipes bindings just like attributions. The canonical digest is
`hash(hash(ai-connections.json) ‖ 0 ‖ hash(providers.json)) ‖ 0 ‖
settings_digest` — the same one the intent admission requires for an `api-`
provider: the binding therefore covers exactly the account/endpoint/capability
pair the capsule references.

The transport decision fully re-verifies the capsule under the egress lock
(current principal, instance, Trust/BLP revisions, policy digest, per-source
join with their bytes, rebuilt output label), then checks freshness since
admission: connection present/enabled with unchanged `base_url`/`model`,
unchanged `provider_source`, unchanged settings digest (otherwise
`blp-transport-connection-changed`, `blp-transport-provider-source-changed`,
`blp-transport-settings-changed`). The current binding must match the exact
digest (`blp-destination-not-attributed` otherwise) and its label must dominate
the output label at last use (`blp-access-denied`, no-write-down). Read-only
budget observation keeps the existing codes
(`preparation-budget-exhausted`, `work-budget-exhausted`).

The fixed reply carries `decision:granted|refused`,
`state:transport-authorized-not-sent`, `runtime_authorized:false`,
`runtime_enforced:false`, the principal, the destination (`connection` =
catalogue id, `provider` = `api-` name, label, `base_url`, `model`, digest) and
`source_count`. It never returns the key or an emission authority. The transport
body carries `schema_version:1`, `admission_id`, `expected_revision` BLP,
`expected_trust_revision` and the `connection`/`expected_base_url`/
`expected_model` echo; it carries no `event_id` — the capsule is the
observation's idempotence key, a replay returns the identical decision with no
new effect. The destination echo is checked against the connection actually
loaded under the lock (`blp-destination-echo-mismatch`, `blp-transport-invalid`
otherwise).

HTTP refusals distinguish grammar400, missing object404
(`blp-destination-not-attributed`, unknown admission), freshness409,
authority403, corruption/IO500. The binding goes through the existing
`blp-object-attribute` producer: `recorded`/`replayed` publication, a
`blp-attribution` journal entry, exact-once uniqueness per
(digest, project, revision) and the anti-declassification guard inherited as
is. The transport decision has no publication at all: a pure observation, with
no state or journal write. No legacy send path is modified: existing workers
ignore these capsules and bindings. The decision does not engage the real
transport, inherits no results, confines no descendants and authorizes no
emission; the real account/endpoint still cannot be read, and independent
acceptance is not established. No real data is classified.

```mermaid
flowchart LR
  A[Admitted immutable capsule] --> B{Shared egress lock}
  B --> C[Capsule re-verification and account freshness]
  C --> D[Current binding for this exact digest]
  D --> E{No-write-down dominance at last use}
  E -->|refusal| F[Fixed refusal without emission]
  E -->|grant| G[Read-only budget observation]
  G --> H[Fixed non-emissive reply transport-authorized-not-sent]
```

Re-recording a binding or renewing the policy invalidates previous
observations; replaying an admitted capsule does not recapture the binding.
Coexistence with the explicit quarantine stays the admission's: enabling local
quarantine during classification does not change this contract.

## Worker emission gate at last use

The Rust worker's Api branch (`_prepare_turn` in
`swarm-cli/src/preparation_worker.rs`) now applies the decision before any
classified emission, through
`RootStore::preparation_worker_transport_gate(id, token, base_url, model, prompt)`,
executed inside the shared egress reservation the worker already holds
(`with_preparation_egress`) and called before the request is built: no socket
opens without a decision.

**Turn custody.** A private accessor `gated_turn(root, id, token)` re-reads
the row under `with_material_read` and requires exactly the `running` state
left by the claim, token equal to SHA256 of the native nonce, and PID/stamp/
host equal to `SupervisorIdentity::current()`
(`preparation-worker-registration-mismatch` otherwise), then unchanged root
(`preparation-root-instance-changed`). It exposes
`TurnCustody{turn, request_level, settings_digest}` without ever exposing
prompt, provenance or nonce. The worker holds no principal: identity comes
from the re-verified admission receipt.

**BF25 candidate, before filtering.** Dialogue and transport ignore only
names outside the reserved `blp-admission-` prefix. The historical reader
rejects malformed reserved names including non-UTF-8 bytes and unsupported
versions including v2 until integration. It checks name, schema and receipt
identity before filtering. Such a failure blocks this root’s scan even for
another preparation. The diagnostic omits file names and identities.
The zero-match path requires a successful scan. The `preparation-native4`
recipe uses the external runner for both paths and requires an existing
protected area. Outside this recipe, tests use the configured area when
the variable is absent.

**Historical path after validation.** The scan looks through `names()` for names of exact
grammar `blp-admission-{64 lowercase hex}.receipt`. Zero match on the triple
(preparation_id, provider, request_hash) → `Ok(())` before any Trust-state
read: turns without admission pay nothing. A validly-formatted candidate
that is unreadable or undecodable refuses with a typed code
(`blp-admission-not-found`, `blp-admission-record-invalid`): never a silent
pass.

**request_hash covers event_id.** The send's canonical hash covers the
`event_id`: two distinct events produce distinct hashes. An admission receipt
therefore matches only the turn emitted for the SAME event_id (same
preparation_id, same provider) — the admission→turn binding is per event,
not merely per preparation.

**Decision at last use.** With ≥1 match: short Trust reservation (after the
scan, never before), re-read of the current Entry, then for each receipt a
full `preparation_admission::verify` (receipt's principal, schema, identity
digest, instance, revisions, policy digest, per-source join, output label);
captured `settings_digest` freshness (`blp-transport-settings-changed`),
destination resolution from the turn's `provider` with mandatory echo of the
worker's actual `base_url`/`model` (`blp-destination-echo-mismatch`) —
closing the claim→send TOCTOU —, attribution for the current destination
digest (`blp-destination-not-attributed`), no-write-down re-derived through
`ExecutionDomain::prepare` under CURRENT policy toward the destination label
(`blp-access-denied`), read-only budget observation. The gate contacts
nothing, reserves nothing in SQL and writes nothing; lock order is egress
(already held) → material read → scan → short Trust reservation → close.

Verification: integration test `preparation_worker_transport.rs`
(bootstrap admission→claimed-then-finished legacy turn→claimed bound turn;
token refusal, unattributed destination, wrong base_url echo, wrong model
echo; exact pass with zero gate reservations; SQL reservation count
before/after) and permanent recipe
`tools/verification/recipes/blp-preparation-worker-gate.json` (gate, neighbor
suites `preparation_calls`/`preparation_transport`, compilation
`cargo check -p swarm-cli`). Verified ordering constraints: attribution must
precede any send (else `preparation-turn-active`), the gate requires the
claim, one active turn per preparation. Scope: the worker's Api branch; the
CLI path keeps its own egress control. BF-16 (result inheritance) and
OS/descendant confinement remain open; not activated in production, not
accepted, Bell-LaPadula not declared finished.

## Rust document encryption pilot — T4.01 and T4.03

A trusted caller constructs a `DocumentCipher` with an explicit capacity.
Each sealing call obtains a fresh 256-bit DEK from the ephemeral vault and
uses it for one AES-256-GCM encryption. The fixed nonce is reserved for that
one encryption under the key. Associated data binds the protocol domain,
complete document identifier and generation. Opening requires those values
again and verifies the authentication tag before returning an owned buffer
that zeroizes on drop.

A revoked or foreign key prevents future opens in this vault. The holder
must revoke keys for abandoned documents to recover their capacity. The
caller owns identifiers, the current generation, authorization and any
copies it makes. This local component persists neither keys nor documents.
The RAG flow, previously served copies, external indexes and physical erasure
remain outside verification. The `biba-t401-document-cipher` recipe covers
refusal and capacity recovery in a fixture. The vault provides distinct
codes for capacity, sequence exhaustion, entropy failure and an unavailable
key. `Debug` prints only the code and `Display` retains a generic message.
Rust callers can inspect the typed entropy cause. The in-process vault
does not publish log events directly. If sealing and withdrawal of its key
both fail, `document-cipher-seal-cleanup` identifies the combined failure.
The caller can inspect the sealing and withdrawal causes separately.
Withdrawal remains unconfirmed.

Sealing checks vault capacity and sequence before reserving its encryption
buffer. The vault issues a key only after the buffer reservation succeeds.

The T4.01 witness exercises explicit writing of the combined code to the operator journal and stderr. It verifies that the console receives the same code when the journal write fails. Both typed causes are still available in the original error after the writes. Operational key custody remains unqualified.

The T4.02 witness also checks the operator journal and stderr after key withdrawal. When an opening is refused for a different object, these two protected outputs receive only document-cipher-access-denied. A journal write failure leaves the console available. Qualification of the operational copy and its receiver remains open.

The T4.03 vault reserves the entry and key buffer before requesting entropy.
A reservation failure returns `ephemeral-key-allocation` and retains its
cause. It leaves issued keys and the vault sequence unchanged.

After a T4.03 vault refusal, an authorized host can write only the stable code to its operator journal and protected console. The two output errors are returned separately. Diagnostics do not read key bytes, the handle, or entropy details. Integration with an operational receiver remains unqualified.

## Bounded guard sequences — T4.04

The Rust harness composes the current Biba and BLP guards over seven
fixture actions and exercises all 343 three-action sequences. Its expected
verdict table is separate from the actual guards. This includes denials for
reading below subject integrity or outside the domain, writing to a lower
classification or under a stale policy revision, and invoking at a higher
integrity. The original domain output classification remains stable at each
step. The `biba-t404-bounded-sequences` recipe also checks recovery after a
revision change. The old domain still returns `blp-policy-changed` when
the labels are unchanged. A freshly prepared domain allows output at the
permitted classification and still rejects output to a lower one.
The bound and labels belong to the fixture. The coverage excludes agent processes,
external effects and arbitrary sequence lengths.

## Passage selection before ranking — T3.08

The engine verifies independently supplied current policy and rejects a
stale domain before using any passage. It excludes unattributed, expired,
out-of-domain and insufficient-integrity passages. An invalid classification
among unexpired passages stops the query before scoring. The scorer sees
only admitted payloads. Equal scores retain input order. The caller supplies
the decision time and result limit. The engine scores each admitted
passage once. When the limit is smaller than the admitted set, it
selects the highest-ranked passages and sorts only those returned.
Source attribution must come from a trusted producer. An external index
transaction and revalidation at context delivery remain to be qualified.

For memory ranking, the Rust diagnostic uses the originating code, such as
`blp-policy-changed` for stale policy or `project-memory-refused` for a
refused source. `Display` and `Debug` emit only this code. The typed cause
remains available to the caller. This internal component does not write
directly to the Admin console.

## Ranking versioned project memories — T3.05

For memory-backed ranking, the Rust engine applies the passage read policy,
then resolves each eligible reference against the supplied current Work and
RETEX verifier, including transitive dependencies. The scorer borrows each
resolved version from the supplied Work. Stale ancestry or a source
verification failure aborts the batch before scoring and preserves the cause.
The caller must supply
trusted labels and a current snapshot. External vector indexes, in-flight
delivery and copies already disclosed remain outside this check.

The T3.05 test checks that a stale domain stops the request before RETEX
verification and scoring. Preparing a fresh domain at the current revision
allows ranking to resume with the same eligible memory.

After a ranking refusal, an authorized host can write only the stable code to its operator journal and protected console. The two output errors are returned separately. The typed cause remains available to trusted in-process callers. The diagnostic emits no score, passage, or memory identifier. Integration with an external index and operational receiver remains unqualified.

## Process-local keys for versioned memories — T3.06

The engine can seal a verified memory body under a per-document DEK. The
canonical memory reference supplies the authenticated object binding. At
open, current read authority and current transitive provenance are required
before key lookup. Withdrawing one ciphertext’s DEK preserves the keys of
other ciphertexts. The caller owns current policy and source snapshots.
This path leaves Work storage, persistent key custody, replicas and previously
returned plaintext outside its scope.

The T3.06 test withdraws a ciphertext’s key and seals the same still-eligible
version again in the local vault. The new ciphertext opens with its own key.
The original ciphertext remains unreadable.

Rust callers can use the stable `DocumentCipherError` code for diagnostics.
`document-cipher-memory-provenance` identifies a provenance refusal before
key access. `document-cipher-key` identifies a vault failure. `Debug` prints
only the code, without object IDs, paths, SQL values or key content. `Display`
keeps the stage message and the typed cause remains available in process.
The component does not write directly to Admin or the terminal.

An authorized host explicitly writes the sealed-memory diagnostic after a refusal. The operator journal and console get only the stage code. Each write or flush error is returned separately. Both destinations stay outside the requester path. This method emits no document bytes, identifiers, or cause details. Integration with an operational receiver remains unqualified.

## Ranking sealed memory candidates — Q01

The in-process ranking entry point filters candidates by current read
authority and expiry. It revalidates provenance and opens each remaining
ciphertext before invoking the scorer. A failed key lookup or source check
stops scoring for the batch. The scorer borrows each plaintext buffer,
which zeroizes on drop when that scorer call returns. Sorting uses scores
and references. The caller owns the candidate inventory, input size and
revalidation before any later delivery.

Eligible project memories are unique by Work and memory ID. A duplicate
refuses the batch before scoring, including separately sealed copies of the
same memory. Expired and denied entries do not participate in this check.

The Rust fixture checks that both paths write `project-memory-selected-twice`
to a fixture journal and stderr. It exercises each output failure separately.
The deployed receiver remains to be qualified.

## Opening an attributed document — T4.02

A trusted producer may bind the identifier, generation, classification,
integrity and expiry to the in-memory ciphertext. Attributed opening checks
the current policy and requested exact version, then uses the same read
decision as passage ranking. A denial precedes any key access. An invalid
tag or withdrawn key then prevents plaintext delivery. Exclusive access
to the cipher serializes withdrawal with opening within the instance.
This does not qualify persistent keys, replicas or delivered copies.
The `biba-t402-guarded-document` recipe compares diagnostics after key
withdrawal. A still-admissible request receives the unavailable-key error.
A different version, expired document or stale policy retains the matching
denial without exposing key state.

The T4.04 witness writes only blp-policy-changed to its journal and stderr. It also checks that the console receives the code when the journal fails. Recovery with a freshly prepared domain and denial of downward flow remain covered.

## Revocation in the dynamic fixture variant — T4.05

The T4.05 witness writes the fixed post-withdrawal refusal code to the operator journal and stderr. It exercises journal failure separately and verifies that the console still receives the code. The output contains no value, identity, or label. The diagnostic is exercised in the fixture. The operational monitor remains unqualified.

The T1.04 research variant now revalidates the policy and revision before a
read or commitment to its in-memory sink. These operations hold the
influence and sink lock across the check. A withdrawn clearance also
denies fresh admission. A clearance restored at a different revision
requires readmission. The recovery test holds a value read under the old
revision. The old session refuses its emission after both withdrawal and
restoration and preserves prior labels and effects. A newly admitted session
emits a value read under current authority. This fixture implements the research variant's invariants.
Adoption in the actual monitor remains a separate decision.

## Isolated output budget ledger — P01

The Rust fixture reads the three validated P01 setting values and registers
an explicit window per scope under the supplied revision. It matches limits
and time bounds on each reservation. An immediate SQLite transaction counts
calls and UTF-8 bytes, reserves them and retains the emission ID and digest.
Exact replay finds the existing charge after reopening without counting it
again. Divergent replay, overlapping windows, new requests outside the
window and exhaustion refuse. A commit error requires rereading the ledger. The Rust `Debug` diagnostic retains
that recovery action and omits the cause details. Trusted callers can
inspect the typed cause through `Error::source`.
The fixture uses its own database. It performs no emission and does not
authenticate scope or receiver. Those proofs belong to the emission point.

## Attested fixture action envelope — T1.01 and T1.03

The Linux fixture issuer owns its HMAC-SHA-256 key. It binds the message
and attempt identity, request, and canonical PAEA digest. The digest covers
the action and ordered source attribution, including revisions, instance
and manifest. The monitor rebuilds these inputs from current context and
checks the tag before returning only the typed action. The fixture produces
no effect or approval, and consumes no mandate. Effective provenance and
the engagement boundary of a deployed flow remain to be qualified.

A caller authorized to observe an envelope refusal can write the fixed
`action-envelope-refused` code to the journal and console. The output exposes
neither the cause nor any envelope data. The two sinks' write or flush
failures remain separate.

## Destination check at last use — T1.05

The fixture opens the attested action and compares the receiver identity
and registry digest. It verifies current policy and requires both
confidentiality dominance and write integrity. It then invokes the effect
callback on that same attributed destination. An admission refusal
preserves the sink. A tool error requires observing its effect before
retry. The result is limited to the pilot's memory sink. Actual registry
attribution and managed-copy operation remain open.

The fixture call site writes the operator message to the authorized journal
and console. Tool details remain in the typed cause. Both outputs are
attempted, with independent write or flush errors. Reporting never replays
the tool action.

### P01 recovery diagnostics

An empty emission ID is an input error. A divergent replay identifies a
stored request with a different window or bytes. When a commit outcome is
unknown, the error names schema installation, window registration or
reservation. The caller rereads that stage and retains the SQLite cause
before resuming.

For a pre-commit lock refusal, the fixture checks the journal and stderr for
the fixed message `P01 ledger operation failed`. The typed `DatabaseBusy`
cause remains available to the caller. The fixture ledger goes from zero to
one reservation after the lock is released.

A concurrency witness presents two requests at once on two zero-wait
connections. Under a one-call ceiling, two distinct identifiers yield one
reservation and one exhaustion refusal; the same identifier presented twice
yields one reservation and one replay, with no second charge. The test's
consumer emits only after a new reservation: a replay does not emit, because
the ledger does not say which presenter was charged. An unconfigured ceiling
or a ledger without tables refuses before any emission. While the witness was
being written, the commit of a reservation was sometimes refused as busy by
the competing presenter: the ledger then reports an unknown commit outcome
although nothing is charged, and presenting the same request again settles
it. This witness covers the test's consumer; no product emitter calls this
ledger.

## MCP integrity gates — Q02

The `apply_with_diagnostics` entry point records the guarded result to the
authorized operator journal and console. It distinguishes refusal, observed
effect, confirmed no effect and uncertainty. For an uncertain result, the
message calls for reconciliation of the receiver and intent before retry.
The original result and the two reporting failures are returned separately.
The Rust fixture checks the journal and stderr for an observed effect.
It exercises flush failures after the bytes have been written and checks
that the receiver result and each output diagnostic remain available.


The Rust `mcp_biba` module supplies three gates for a trusted host adapter.
Before dispatch it checks the exact project, actor, authorized read-only
tool, authenticated server instance, request identifier and argument digest.
The attributed reply must match that invocation and its received bytes,
and satisfy Biba Read. Before writing, the host revalidates the current
mandate and expiry, the explicit approval of the exact payload and Biba Write.

The receiver owns the atomic match on instance, object, revision and effect
identifier. An observed success must report a newer revision and the
approved digest. A transport error or an inconsistent receipt is uncertain. Observe the
receiver and intent before any repeat. The adapter owns authority fencing,
input bounds, transport peer identity and durable deduplication. The
engine fixture covers the gates and observed outcomes. Wiring a specific MCP
server and enforcing its receiver contract remain open.


## Git promotion role handoff — Q03

The `execute_with_diagnostics` entry point writes to the authorized operator
journal and console. It reports either the guard's refusal code or that the
receiver returned. Operators must verify the receiver outcome before claiming a
Git effect. The typed result and both potential reporting failures are
returned separately.
The Rust fixture checks that the receiver result remains available if one
output fails. It also checks that an expired approval triggers no receiver
call even if both outputs fail.


The Rust fixture decodes a Git proposal with the production PAEA decoder.
It requires attributed sources and binds the positive review to the
collector, the SHA-256 of the received bytes, the canonical action and the
review evidence. The collector, reviewer and executor must be distinct.
The approving principal must differ from the collector and executor.

At last use the gate compares the current review, approval expiry and
canonical action recomputed under the current context. A refusal sends
nothing to the receiver. Trusted role and review attribution, authority
fencing, the actual Git transaction and real effect reconciliation remain
responsibilities of the protected host and receiver. The fixture support
is built only with tests or the explicit test-fixtures feature.

## Closed-session diagnostics — T2.07

The in-memory fixture can report its closed-session result through
`write_operator_diagnostics`. It requires the same current grant as the
original diagnostic reader. An absent record and an unauthorized read
both leave the outputs empty. The journal and console state only the
fixture receiver's outcome. Separate writer errors are returned.
Reading diagnostics never calls the receiver or changes the one-byte public receipt.

In the T2.08 in-memory fixture, an authorized host can explicitly call the CadenceRefusal operator method after a refusal. The journal and console get only a fixed code for a zero period, regressed time, or a busy slot. Both sinks must be restricted to operators authorized to distinguish these causes. Write and flush errors are returned per sink. Cadence, decisions, and the public receipt follow the existing path. Integration with an operational host remains unqualified.

## Reference DAT traceability — integrity at the settlement point

Requirement taken from the reference DAT “Biba et Bell–LaPadula dans Swarm”
(position 57 of R233; research document not versioned in this repository): only a subject of sufficient integrity commits the effect.

| Item | Reference |
| --- | --- |
| Rule | Biba, `Invoke` access: subject integrity ≥ target integrity, here I2. `check_biba` in `rust/crates/swarm-engine/src/biba.rs`. |
| Authority | Trust: enrolled, non-disabled identity holding the `effect` role, with its recorded integrity level. |
| Guard | `rust/crates/swarm-engine/src/root_store/paea_settlement/policy.rs`, refusal `paea-settlement-effect-integrity`, Biba cause kept as source. |
| Public operation | PAEA settlement (`call_paea_settlement`, `paea settlement-call commit`). |
| Consumer | SQLite write of the `paea_settlement_effects` ledger, after the guard. |
| Nominal witness | At I2 the request writes exactly one row. |
| Negative witness | At I1 the first settlement is refused, outcome known as not attempted, zero rows, refusal stable on repetition. |
| Test | `settlement_effect_integrity_below_i2_refuses_before_first_effect_then_i2_writes_once`, `rust/crates/swarm-engine/tests/paea_settlement.rs`. |

The test keeps the same principal, role, plan, proposal and ledger; only the
recorded integrity of the subject varies. Limits: fictitious SQLite effects,
delivered binary not exercised, CLI rendering of this refusal not checked.
Confidentiality belongs to a separate BLP contract and stays open: the
classification of the ledger and receipt, the reader's clearance and the
destination during reconciliation have neither an attributed consumer nor a
witness. No other Rust lot is derived from this document.

## Fixed Linux worker stdio sink — candidate under review

Status: source-reviewed private candidate contract; product qualification open.
The dated unit evidence below covers mocks only, with no installation or worker
qualification. Collate it
with the actual FR/EN BIBA-RUST prefixes without replacing foreign sections or
importing the separate declared-method profile.

The existing native gate checks authority and the owned I0 output. Its adapter
calls Sandbox::prepare_bound with the expected device/inode. The candidate also
pins the final /dev/null node with O_PATH|O_NOFOLLOW above stdio, requires the
Linux character device major1/minor3 and adds only READ_FILE|WRITE_FILE for that
inode. Preparation does not enforce confinement; later enforcement is still
required before exec. Proxy/backend descendants inherit the existing boundary.
No role, mandate, Biba level, clearance, private Root access or other output
permission is granted. This nonpersistent sink is not I1 data storage.

Open, repin, metadata, rule and close failures refuse with retained causes. The
open/repin correction explicitly closes the low original and, when necessary,
the duplicate, preserving primary and independent cleanup causes through the
existing finish/into_parts/engine adapter. A close error does not prove successful
release. No retry or unconfined fallback is introduced. Device, mask and descriptor
bound are technical invariants, not new operator policy or Admin/budget/time limits.

The existing380 null_sink_requires_pinned_exact_character_device guard is retained
as source, with a valid real node and wrong-type/node/symlink refusals; it was not
run here and does not prove worker rules enforcement. Future evidence must separate
that guard, the maintained Git I0 witness → protected-output refusal without
mutation → fresh-write recovery, and the exact production profile. Root/CI allocate
only justified checks.64/13 proofs remain380;381 is not qualified. ReadOnly,
prepare_declared and the17 held-method/opinion deltas are excluded.


Source-reviewed descriptor-management candidate follow-up, compiled and exercised
within the dated unit scope below:
the ABI constructor `kernel::ruleset` transfers a raw `OwnedFd`, possibly low.
The private library wrapper uses the same repin transition as `open` before
retaining it in `Sandbox`. Creation refusal keeps `biba-ruleset`; dup refusal
keeps `biba-ruleset-repin` and every independent close cause. If original close
fails after duplication, the duplicate gets one explicit close attempt and its
possible cause stays separate. The production path adds no close retry or low
successful return; a close error never proves release.

The read-leaf operation also owns the descriptor through metadata and rule
addition, followed by `finish` with explicit close even if metadata refuses.
Unchanged `Error::into_parts` and engine conversion retain primary/cleanup
branches without custom-IO hiding. Masks, permissions, authority, budgets and
policies are unchanged.

The six guards in `repin_tests.rs` were compiled and executed within the dated
unit scope below.
They use simulated owned handles/errno without syscalls or real stdio and target
witnesses, refusals, exactly-once close attempts, no implicit Drop and recovery.
A real low-FD path in an isolated child, controlled refusals/injections after a
valid witness and public engine/diagnostic traversal under the delivered profile
still need root/CI qualification. No real close failure, enforcement, installation
or global conformance is established; historical proofs and limits are retained.

### Retained unit evidence — 16 November 2026

Root ran one successful Cargo `--lib --no-run` command (3.022 s observed),
then one `repin_tests::` selection: six named tests passed, zero failed,
zero ignored, one filtered. The old null-sink guard was filtered and is not
counted as PASS. Libtest profile: `test=true`, `features=[]`; 28 effective
inputs archived, image
`2573511df9b7244df91018b7511ed4df33019799ed7da1f9a7d04d0bbbe1aac7`.
The three Rust sources remain identical to the reviewed postimages.

Evidence: `/run/media/fpizzi/SWARM/swarm-evidence/biba-descriptor-unit-root-20261116-u6detosi`,
`six-guards-01/result.json`, SHA256
`10d4f0bb32b84dbcdb963a4fa29002487834a5e1953a4cc6e87515c3431c950e`.
Independent review 09:
`/run/media/fpizzi/SWARM/swarm-evidence/review09-version-cd01-20261116/biba-descriptor-unit/REPORT.json`,
SHA256 `e72319e39d6332906924fc075f9df97238fb42ee5f3b4d316315147e76317e83`,
approving this bounded unit evidence. The original relative-depfile qualification
refusal is retained; path resolution was corrected on the same image without
a second Cargo command. The source packet and its earlier unexecuted state
remain unchanged historical evidence.

Mocks establish no baseline behavioral RED, real owned low FD in an isolated
child, actual close failure or public engine projection of causes. These gates,
the normal production profile, delivered image, Version/FR_EN notes and
installation remain open under root allocation. No enforcement or global
acceptance follows from these results.


## Provenance of retained stdio appendices — 16 November 2026

The following sections retain historical statements from private04 packets.
Their unexecuted statuses describe those increments; see WIP POC06-STDIO-20261116
for later evidence and its fixture scope. The historical claim that the producer
was absent from main230d is incorrect: `native_build_outcome.py` already exists
at230d,8d anddf1f with SHA27b2bf5e… and is preserved unchanged here. All Biba5
bytes above remain intact; stdio evidence does not qualify actual close failures.


### Git/stdio control — recipe definition pending qualification

The qualification delta uses the confined process's real `/dev/null`, then
`/usr/bin/git diff --no-index` on two synthetic I0 output files. A patch containing
the expected data precedes a private synthetic output attempt; the expected refusal
and original channels are retained. The outside observer then checks unchanged
private bytes. Before recovery the I0 patch is replaced by a different sentinel:
restoring the expected bytes with a fresh call requires a new write rather than
an empty success. JSON correlates the three calls. This describes candidate
assertions, not a new execution or product acceptance.

The existing build-driver compiles the library with Cargo offline/locked and
selects its actual artifact, then compiles fixture drivers. Its resolved target
must stay under the source root and the launcher chooses `.cache`: this version
does not directly accept an external DD target. The Cargo guard reads persisted
root/output free-space policy but reserves no bytes and does not cover all direct
`rustc -o` or C compiler calls. Real placement/admission still needs the allocated
window, without relaxing guards or bypassing paths.

The recipe retains its existing component entry, adding no native-agent campaign.
The build-driver also runs existing Internet/workspace-swap controls; workspace-swap
calls the main control again. No Git-only mode exists. Consumed source/import/default
and configuration declarations are included. Active Python assertions
(`sys.flags.optimize == 0`) in the relevant interpreters are a qualification
precondition to observe, not an invariant currently enforced by these drivers.
Inherited Internet IPv6 expectations stay separate from the Git witness. No
component/generation result qualifies the product profile,381 or all closes;
the `kernel::ruleset` limitation remains a separate follow-up.


### Targeted Git/stdio entry — permanent candidate

The candidate adds `--scenario git-stdio` to the existing boundary script.
Omitting the selector preserves the full historical journey. The real null/Git
probe is extracted into one shared function: the targeted entry creates an inert
Root, pins driver bytes before/after and invokes only that probe, without
Internet/workspace-swap or repeated controls. Parent and child explicitly refuse
optimized Python; the witness remains unchanged except for this guard and its
observed effective flag.

The dedicated `biba-git-stdio.json` recipe builds nothing. It consumes a driver
already built and qualified by its build owner through SWARM_BIBA_STDIO_DRIVER,
SWARM_BIBA_STDIO_DRIVER_SHA256 and SWARM_BIBA_STDIO_EVIDENCE_PARENT. A supplied
hash proves no provenance: before execution root must bind driver, rlib, sources,
features/profile, configuration and tools to the selected build record. Reuse an
actually qualified unchanged build; a relevant change justifies at most one
package build and one link of the same driver, not an engine rebuild or legacy
checks. The current aggregate build-driver provides no targeted/external build
route. Producing a new external driver requires the qualified
`build_storage.admitted` lifetime through build/postchecks and host/output reserve.
This test recipe does not implement that builder integration and claims no DD
path, symlink bypass or relaxed guard. No new run or381 qualification in this increment.


### Private negative-evidence revision — not executed

The candidate writes stdout/stderr directly to separate files using
`native_build_outcome.py`. It retains exit/signal and hashes before attempting
a driver-byte postcheck after every process start, including process or receipt
publication failure. Secondary errors propagate together; a failed publication
establishes no rollback. Later failures produce `failure.json` when storage
permits, without erasing receipts. All three Git calls also retain argv, raw
channels and statuses in the synthetic workspace before assertions. The producer
is staged there from the declared source; nested observation grants no rights or
admission. Both recipes declare this module, already present in main230d with SHA256
`27b2bf5ebc57647876c00a338685cde71eaacea89d4bf1b55894fa33da5722ba`.
The cohort must bind these exact bytes to its source pin; no missing-module
prerequisite is established. This revision has not been run, built, installed or qualified.

### Independent JSON-error retention — unexecuted candidate

Root's inert verification of the previous candidate observed two failing methods
(malformed JSON plus driver drift; malformed JSON plus posthash-read refusal),
four failed subassertions among eight methods. No Biba or Git was called. Raw
channels and postcheck failures survived, but collector failure skipped parsing.

This private correction makes `stdio_probe` independently validate stdout after
collector failure only when metadata establishes attempted execution, a known
integer returncode and a recorded SHA256 for stdout. It rereads retained bytes,
compares their hash, then parses JSON. Any read/hash/JSON failure is grouped with
the original error, carrying the same `native_outcome` to the final consumer and
`failure.json`. No original channel or receipt is rewritten. Valid JSON still
propagates the original collector error; unknown completion/output is not parsed
or replaced with an empty success. Business assertions do not accept output
after a collector refusal.

The producer, eight-method harness, doubles, recipes and earlier frozen sources
remain unchanged. Source review and inert execution of both focused cases plus
nonzero/publication/healthy regressions remain required because the caller is
shared. This correction proves no real Biba run, confinement, installation or
global qualification.


## R3a lowFD fixture — retained source state, bounded qualification

This separate fixture consumes two prebuilt Biba drivers and a close shim through
an explicit descriptor. It builds nothing and calls no enforce, engine, provider,
network or service. Artifacts/output paths are required; the permanent
`biba-low-fd-close.json` recipe uses the collector's explicit inputs. Producer
receipts/mappings and hashes bind actual retained Biba/libc bytes without
authenticating the whole toolchain or delivered profile. Core Biba library source
comes from the parent; no engine Rust/config or foreign bootstrap is added with
the six fixture files.

R3a retains collector9956 and guard6132. Separate receipts verified seven inert
retention methods, nineteen producer methods and then six binding methods. These
are doubles/receipt checks, not lowFD children. They do not cover a late refusal
after known successful completion: fsync/validation/publication/cleanup can lose
9956's structured link even when process.json survives. The four R4 post-completion
guards are absent from this source state; keep the defect explicit and open.
None of those stages is replayed for the Git safeguard.

Future use requires exact cohort admission and allocation. The WIP parent has
fixture_area4ece, PR40/f5d has1699, while the observed ten-native bootstrap has25cabd.
These are distinct source hashes, not equivalence proof. Corpus25cabd stays in its
DD evidence, outside this commit. Neither the complete saved recipe/launcher nor
delivered profile, engine conversion or installation is qualified by these results.


### R4 — preserve completion after late refusal, separate evidence

Collector0ad returns the same CompletedProcess carrying the finalized outcome.
invoke attaches known completion to a later primary cause or cleanup-only group;
it avoids duplicating a payload already carried by a cause. Completion0 is not
whole-fixture success; no result is fabricated for pre-completion failure.
Publication outcomes stay separate from observed bytes, without retry or loss
of original causes. The four new3faef guards use simulated completions and private
FDs: fsync+cleanup, cleanup alone, publication refusal and nonempty stdout.
Reception02 retains four expected baseline9956 assertion REDs and four candidate0ad
method PASS results. Earlier7/19/6 stages were not replayed.

Separate native reception02 rehashes146 files and ten prepare/close children:
six healthy controls (four preceding fault variants and two fresh recoveries),
two expected baseline behavioral REDs and two candidate GREENs. All twenty actual
close events had rc0/errno0; EIO/EBADF were injected after successful real close.
No genuine OS close failure, leak or complete release is established. Parent
stdio equality is an executed collector assertion, not independently serialized
after-state. Bootstrap25cabd/configuration remains bound to that specific run,
not the whole saved launcher/recipe on this WIP's4ece bootstrap. Full loader,
toolchain/namespace authentication and public engine projection remain unproven.

Bounded retained evidence, without a new run:
- R3a7/19: `bec52c7f31ac458ebd5c8e6ed8a245c4b25efd0eba14a61d633dbafa671b34a5`.
- Bindings6: `091b25c8219e6cbfc9241acbb3c416031aa2817ba49f3039876cc4487a1ac781`.
- R4 RED/GREEN: `5e24c260553c4492e3232475308a5aed4349cea6cbdacb66c7387c69b03f2191`.
- Ten native: `b7d94ffa6da7787af6380562bed19fbdad879d0f734deaf1d1f2f51fc5d513f0`.
The WIP manifest binds exact paths and source hashes. Root still owns cohort
admission, delivered profile, engine flows and delivery; this safeguard closes
none of those gates or global acceptance.


## BF25 semantic digest codec — integration in progress

The `swarm-protection-contract::DigestReference` candidate adds a pure SHA3-512
reference codec with seven closed domains and their arities, versioned framing
with U64 big-endian lengths, complete lowercase hex and canonical base64url IDs.
`from_json_for_domain` requires the expected domain. Decoding rejects duplicate
and unknown fields, incompatible types, versions and suites. Length validation
precedes hashing; no content is normalized.

This module performs no IO, admission, attribution or key derivation. It does
not migrate persisted formats or replace historical PAEA/Trust SHA-256. A
supplied reference proves neither origin nor authority. Debug redacts the digest;
explicit serialization still requires an entitled recipient. Errors expose a
safe code and retain their causes for internal consumers. Engine/API/CLI, logs,
console and FR/EN UX integration remains to qualify before migration closure.

```mermaid
flowchart LR
  B[Exact bytes and expected domain] --> C[Pure BF25 codec]
  C --> R[Typed reference or error with cause]
  R -. future integration .-> E[Engine transition and consumers]
  E -. checks pending .-> U[Authorized logs, console and UX]
```

[Adopted construction and transition](../plans/actions-confiance/SHA256-IDENTITE-CADRAGE-R1-20261209.md).
The local codec and versioned regression vectors establish neither compilation,
an installed migration nor global post-quantum qualification.


### BF25 — Isolated codec qualification, December 12, 2026

The additive `swarm-protection-contract::semantic_digest` codec compiles with resolved Cargo lock: sha3=0.12.0, checksum `bc9bad02c26382724b2d2692c6f179285e4b54eeecd7968f52a50059c3c11759`. All 21 targeted tests and 22 library tests pass; no-dependency Rustdoc passes with warnings denied. Test profile adds no fixture feature; effective dependency features are retained. Evidence: `/run/media/fpizzi/SWARM2/swarm-evidence/root00-bf25-test-hkqisrcz/locked-result.json` and `extended-result.json`. Admitted external cache/output, held volume descriptor and 10 GiB reserve; original resolution/network failures retained. The pure codec retains safe error codes and causes; consumers must route logs, console and UX. No runtime producer/reader migration, key/pin mutation, installation or global acceptance is established.
