# Native worker completion and retry

### Attach a control after submission

For an already submitted managed worker, `task update WORK --input FILE --json`
can complete an authorized `human` policy with no controls. The request carries
the task ID, expected revision, `validation_policy` with the first controls,
`confirm_contract_revision: true`, `expected_contract` (current task-contract
digest), and `contract_revision_reason`. A request that also changes status,
criteria, or ownership still follows the ordinary contract-edit rules.

The engine requires an active mission, an open scope with no holder and no active worker in the mission, and a task with no active controller or reviewer and no current validation evidence. It rereads
the submission and latest completed attempt, then checks the retained report
bytes before authorizing the controls under the Admin policy. It preserves
the submission, criteria, attempts, caps, and human mode. The new control
authorization records the time and actor of the operation. A new event cannot
overwrite the already attached controls.

```mermaid
flowchart LR
    A["Managed submission and retained report"] --> B["Explicit revision and control confirmation"]
    B --> C["Candidate and control execution"]
    C --> D["Evidence pending human validation"]
    D --> E["Independent review and guarded publication"]
```

`task validation-candidate` verifies Git provenance again, then
`task validate` runs the declared controls on the candidate. A passing
human-mode control provides auxiliary evidence. Independent review and the
human decision remain required before publication. A refused attachment leaves
the submission intact. If execution records failed or incomplete controls, the
engine retains the report and blocks the task with
`controls-failed-or-incomplete`. Recovery requires an explicit decision before
preparing another validation candidate.

### Reopening the controls of a completed submission

When the attempt is `completed` and only the control failed, a planner `retry`
is refused: it requires a failed attempt and would redo the whole production.
The operator then reopens the controls of the same submission with
`task update`:

```json
{"schema_version":1,"event_id":"…","expected_revision":N,"id":"TASK",
 "status":"submitted","confirm_contract_revision":true,
 "expected_contract":"…","contract_revision_reason":"reason of 16 to 2,000 bytes"}
```

The request must carry no other field. The engine requires a managed
repository, an active mission, planning neither paused nor stopped, and a
`blocked` worker task with exactly `controls-failed-or-incomplete`, in an open
scope that no planner holds. It refuses if the task carries a retry signal, a
review, a gate, an override, a revalidation or a recovery state. The policy
must be `human`: an `automatic` policy also records a gate with the failure,
which this reopening does not retract. The last attempt must be `completed`. The
recorded validation must be the published receipt of a recorded control job of
this task, with no live controller or worker. The submission, its completed
producer and the report bytes must be unchanged. The contract digest must be
current.

Effect: the task returns to `submitted`; its blocker, stale-evidence reason
and recorded validation are cleared. A `restarts` entry keeps the event id, the
reason, the operator and time observed by the engine, the completed attempt,
the failed candidate and the previous blocker; it shows in the task's
adjustments. Attempts, report, policy, the `next` hand-off and contract do not
change. The failed job, its receipts and the event that recorded it stay in
history. Nothing is
executed, reviewed or accepted: the next steps remain
`task validation-candidate` then `task validate`. An identical replay changes
nothing; a second reopening is refused until new controls have failed.

| Refusal | Cause |
| --- | --- |
| `managed-controls-reopen-repository-required` | Work without a managed repository |
| `task-validation-mission-inactive` | Mission inactive |
| `task-validation-policy-unauthorized` | Operator or time not observed |
| `managed-controls-reopen-task-missing` | Task absent or duplicated |
| `managed-controls-reopen-scope-unavailable` | Scope closed or held by a planner |
| `managed-controls-reopen-human-policy-required` | `automatic` policy |
| `managed-controls-reopen-planning-inactive` | Planning paused or stopped |
| `managed-controls-reopen-state-invalid` | Task not in this blocked state, or carrying another state |
| `managed-controls-reopen-completed-attempt-required` | Last attempt did not complete |
| `managed-controls-reopen-validation-required` | No recorded validation on the task |
| `managed-controls-reopen-recorded-job-required` | Validation without a matching recorded job |
| `task-validation-controller-active` | A controller is still live |
| `contract-digest-stale`, `contract-reason-invalid`, `managed-controls-reopen-contract` | Stale or uncomputable digest, reason out of bounds |
| `task-validation-submission-required`, `task-validation-report-changed` | Submission absent or report changed |

Limit: this decision does not go through the levelled structured emitter; its
trace is the `task.update` event and the task's `restarts` entry.

Controls run again with their own `timeout_seconds`. That value is frozen into
each control when it is attached: `validation_default_timeout_seconds` only
fills controls attached afterwards, and this reopening does not change it.

The deadline covers the control's command, not its preparation. The engine
first starts a private helper (`_validation_gate`) that reopens the Root,
re-observes the candidate and prepares I0 confinement. The deadline starts
when that helper's private channel closes, at the actual command start or at
the helper's end. The engine notices that closure at its next observation: at
most one saved supervision interval (`agent_supervision_poll_interval_ms`) plus
the duration of one periodic owner and source check, which re-observes the
candidate. This delay only lengthens the command's window. It also delays by as
much the stop of an overlong command.

Preparation has its own bound, the Admin setting
`validation_preparation_timeout_seconds` (600 s at installation), counted from
the start of the control until the command starts. The engine notices expiry at
its next observation, with the same possible delay; the control then
fails with the refusal `task-validation-preparation-expired` and its process
group is stopped. Without a cap, or on an older installation that has not yet
adopted this setting, only an interruption stops preparation: the periodic check
detects a change, not slowness. The recorded wall duration still spans
preparation and command. Before this fix the deadline
started before preparation: on a 1.1 GB candidate (BIBA T1.06 and T2.04), a
0.1 s command exceeded 60 s.

Attachment starts no execution. An already authorized mission driver may
select the submission for a later control.

### Declare a managed task's policy before it starts

The same confirmed, `validation_policy`-only `task update` request also
applies to a managed worker task that is still `todo`. The engine requires an
active mission, unpaused planning, an open unheld scope, no attempt, review,
recovery, gate or recorded validation, no active control or reviewer on the
task, and no open launch lock. No agent may be active anywhere in the Work: a
worker running on another task is enough to refuse the update. Declare these
policies before starting the mission driver or while its workers are stopped.
The contract digest must be current and the reason must be 16 to 2,000 bytes
long.

The current policy must declare no control. The supplied policy may be
`human` or `automatic`; it must declare at least one control, pass
normalization under the Admin limits and cover the criteria.
In `automatic` mode every criterion must be covered and every planned check
(`plan_checks`) needs a control with the same identifier; otherwise the
refusal is `policy-criterion-uncovered` or `policy-plan-check-unauthorized`. Only
`validation_policy` changes, stamped with the operation's time and actor.
A second change is refused with
`managed-unstarted-policy-first-policy-required`. State refusals carry a
`managed-unstarted-policy-*` code; shared checks keep their own codes
(`contract-digest-stale`, `contract-reason-invalid`,
`task-validation-mission-inactive`, normalization and `policy-*`). All of
them leave the Work intact. The operation starts no control, review or worker and accepts
nothing. In `automatic` mode, successful controls replace the human gate;
independent review and `task publish` are still required. Recipe:
`tests/rust_managed_unstarted_policy.py`.

```mermaid
flowchart LR
    A["Managed todo task, policy without controls"] --> B["Confirmed task update: policy only"]
    B --> C["human or automatic policy with controls"]
    C --> D["Worker execution then controls"]
    D --> E["Independent review then task publish"]
```

### Read a completed worker's journal

The original journal retains the last live action snapshot. Worker settlement
clears that projection from the terminal record. Journal replay applies the
same clearing before comparing the expected and recorded terminal states.
The managed controls recipe checks this path by reopening an isolated mission
after its first worker completes on the candidate binary. It compares the
original journal with the terminal record. The historical comparison mode
checks refusal on the previous binary in a separate run.

### Correct a task's agent for its next attempt

`swarm-rust task correct WORK --root ROOT --input FILE --json` records an
operator instruction for the task's **latest attempt**
(`{"schema_version":1,"event_id":…,"expected_revision":…,"task_id":…,"text":…}`).
A task without an attempt refuses (`operator-correction-no-attempt`); only one
instruction may wait per task (`operator-correction-already-pending`); the text
may not exceed the saved `agent_launch_context_max_bytes` setting, since it will
enter that prompt. Replaying the same `event_id` records nothing.

When the next attempt is created, in the same transaction, the engine delivers
the instruction **once** if it addressed the replaced attempt: it appears in an
"operator correction for this attempt" section, before any summary attachment,
and the row becomes `delivered` with the new attempt's identifier. If another
attempt replaced it meanwhile, it becomes `stale` without delivery. A launch
preview shows the section without consuming the instruction; an instruction
recorded between preview and launch changes the prompt and the launch refuses
`agent-launch-context-hash-changed` until a new preview.

`swarm-rust task correct-withdraw` (`correction_id`, `expected_sequence`)
withdraws an instruction that is still waiting; a stale sequence refuses
(`operator-correction-state-changed`) without change.

Limits: the instruction grants no right, scope, budget or provider; its delivery
proves it was written into the prompt, not that it was read or applied. The text
is kept in the `operator_corrections` register and in the recorded event request
(`events`), not in the application log. The displayed receipt and the interface modal are not
delivered yet. Linux engine only.

### Cost of candidate rechecks

Before and after a managed control runs, Swarm verifies candidate inputs
and digests. The local binary uses Cargo's `dev` profile. That profile
optimizes the `sha2` dependencies used for these reads, including large
candidates. Validation still uses the same paths, bytes, algorithms,
permission checks, and configured deadlines.

To measure an improvement on a host, compare the same inputs and digests,
then observe the result of a native control. Hashing time alone establishes
neither a control result nor an upper bound on its runtime.

During manual startup of a managed worker, `agent run` can refresh an expired
preflight by observing the route, command, workspace and environment under the
current policy. The scope must match the retained admission. Every startup
boundary rechecks the attempt, reservation, workspace copy evidence and process
identities. Refresh preserves the original, the attempt and the reservation.
The applicable guard still refuses drift, cancellation or an already-owned
intent. Other paths retain their existing preflight selection.

`task retain-handoff WORK --root ROOT --input FILE --json` retains a completed
manual managed worker's report. The JSON document contains `schema_version: 1`,
`event_id`, `expected_revision` and `task_id`. The engine resolves the producer
and latest attempt, checks terminal and workspace provenance, and retains the
report bytes and Git reference. Pass the returned producer, relative path and
SHA-256 to `task submit`. Retention keeps the task status unchanged. Managed
storage is opened from the owned Root descriptor and its association to the
datastore is rechecked before returning the receipt. An error
after retention may leave evidence present. Read back the revision before submitting.

Linux implementation verified on isolated native fixtures in migration lot169. The existing terminal completion journal is a private local trust boundary, not cryptographic actor identity or hostile same-UID writer protection. A dead/missing PID, expired lease or end-event message is never enough to authorize retry.

The readonly observer shares the existing recovery terminal Agent/reservation projection; it does not call recovery, write state or refund an attempt. It checks the original Root identity, full terminal row, normalized ownership, native snapshot/context, recorded kernel reap, workspace release and explicit gate/output disposition. Unknown wait/release or unresolved/draining execution refuses. Known logical output failure can be described for correction, never quality acceptance. A known helper refusal is distinguished from possible provider start; no provider execution is guessed.

`attempt_ended` is matched exactly to the current/prior original attempt, agent outcome and owning scope. Safe `worker_completions` in the selected model context contain event/task/attempt/agent IDs, outcome, original SHA and observed output/start flags; they contain no raw prompt, capture or host/PID stamps. Their bytes participate in the existing context hash and result freshness fence. Older events retain the existing historical acknowledgement-only contract.

Only explicit supervisor retry with a new correction and saved task attempt capacity can set the persisted signal. Original completion and canonical decision/input acknowledgement are rechecked before admission and before native execution after the new attempt is recorded. Previous review recovery remains distinct; an unrelated older review cannot authorize retry after a later failed worker. No new task or counter reset bypass is permitted. Lot169 evidence separates the exit0 control, actual exit17, native supervisor decision, second exit0 worker and submitted report. Five pre-model faults (wait, gate, terminal projection, invalid JSON and missing original), then unknown wait at preflight refuse without mutation/call/reservation/execution; exact restoration runs the same queued agent. History and originals are preserved, and the new report stays submitted and unaccepted. Interruption, known pre-exec refusal and known logical output failure are represented by the contract, without claiming a positive native scenario for those variants here. No installed delivery or autonomous scheduling is claimed.

```mermaid
sequenceDiagram
    participant X as Owned worker
    participant J as Original completion journal
    participant S as Scope supervisor
    participant W as WorkEngine
    participant G as Native admission and preflight
    X->>J: Known wait and original terminal facts
    J->>S: Verified owned completion metadata in context
    S->>W: Explicit same-task retry and changed correction
    W->>J: Recheck original and exact end event
    W->>W: Atomic decision, acknowledgement and signal
    G->>J: Match original, canonical input and correction
    G->>X: New bounded attempt under actual process guard
```

Fixture constructors now create their evidence directory and publish unique Root birth attribution before CLI initialization. Binary/output accept path or string; the binary hash is read before temporary Root creation. The marker authenticates no actor and grants no permission. An initialization failure retains its Root path and original channels; an empty temporary directory can remain if the birth-marker write itself fails. This applies to future imports/invocations, not already running Python processes or old unattributed roots; never adopt/delete a root merely by prefix or mtime.

Evidence: [normal profile16](../plans/migration-rust/evidence/20261022-169/normal16/result.json), [full retry19](../plans/migration-rust/evidence/20261022-169/control19/result.json), [refusal/restoration23](../plans/migration-rust/evidence/20261022-169/faults23/result.json), [public recovery21](../plans/migration-rust/evidence/20261022-169/completion21/result.json), [29 tests/Clippy/Rustdoc17](../plans/migration-rust/evidence/20261022-169/quality17/result.json). The permanent recipe is `tools/verification/recipes/native-worker-failure-retry.json`. Tests use inert local programs; authenticated semantic actors, hostile same-UID writers, full concurrent-checkout integration and final cutover remain separate requirements.

Binary qualification: lot170 builds the current shared checkout without the historical telemetry exclusion in a fresh target, then verifies the retry flows above and protected HTTP actions on the same binary. Prior depfiles never preauthorize paths: declared current source/resource producers define candidates; the actual closure must remain identical before/after and be archived. Cargo reporting a cache as fresh does not prove that binding. Recipe: `native-profile-cache-integrity.json`, with a synthetic origin guard reproduced red then green, separate from the actual native build. This proves neither console/telemetry visual behavior, installed delivery nor full parity.

## Candidate1232: conductor lease-fenced completion recovery
CLI/web conductors may inspect registered automatic workers without a local
child handle; they never relaunch them. Missing receipts and a live original
supervisor return explicit waiting with retained typed causes; invalid originals
remain errors. Recovery rechecks original proof and actual owner departure, then
checks the current lease inside the shared Agent/Work/reservation/FIFO settlement
transaction. Terminal success/replay proves neither a new commit nor acceptance.
Continuation is reobserved before dispatch. Generic queued cancellation is never
called. Owned workers retain their original lifecycle; its failure is not hidden.
This ports native completion journal recovery, not planning.repository managed
settlement, which remains explicitly refused. Public qualification is pending;
no installation, restart or independent acceptance is established.

```mermaid
sequenceDiagram
  participant C as Leased conductor
  participant J as Original journal
  participant T as Settlement transaction
  C->>J: Unowned registered automatic worker
  alt Missing original or live owner
    J-->>C: Waiting and typed cause, no action
  else Valid original and departed owner
    C->>T: Recheck proof and current lease fence
    T->>T: Same Agent/Work/reservation/FIFO settlement
    T-->>C: Verified terminal state or complete error
    C->>C: Reobserve before dispatch
  end
```

Lease-guarded settlement also records provenance for the new task.update event
and rechecks the lease after readback, within the same transaction. No new
operator policy: cadence, storage retry and lease use existing persisted settings.
The terminal Agent is boxed as a Rust representation, with no JSON change.
The maintained `mission-worker-completion-recovery.json` recipe covers a real
healthy control, SQL refusal, missing original, kernel_reaped=false, incomplete
output, wrong Agent/version and exact restoration. Historical HTTP status still
refuses blocked/completed pairs without a current review; HTTP show and native CLI
status are distinct readable surfaces. Repository settlement, acceptance and
installation are not established by this evidence.

Local verification1256: [evidence and limits](../plans/migration-rust/evidence/20261024-worker-recovery1230/decision1253/result.json).
202 targeted Rust tests pass (one additional optional test is ignored because its
dedicated ledger fixture was not supplied); engine/CLI/web Clippy and Rustdoc pass.
Recovery/registered/web recipes pass with verified evidence archives. Normal
profile1249 has no fixture feature; no installation or independent acceptance.
A departed original supervisor and present journal never suffice: the settlement
producer revalidates the entire Agent and its resources before mutation. Waiting
authenticates no owner and grants no permission.

## Historical status of an unsubmitted result (candidate1263)
A nonmanaged planned blocked task with a completed Agent can now be presented
without a current review, excluding incomplete delivery. Historical CLI/HTTP
status observes Root docs reports, matching Go; it does not substitute the Agent
workspace. A single nonempty sufficiently recent candidate is attributable, with
no authorship or quality proof. Missing/old/ambiguous candidates remain unproven
results with explicit reasons; path/IO/close failures remain errors.
The margin uses persisted, validated agent_report_clock_skew_seconds, editable
through existing Admin/API/CLI settings. Zero requires mtime at/after start;
a larger value may admit an older report. Status never submits a report, changes
a task or grants execution. Reviews, incomplete deliveries and repositories
retain their own contracts/refusals. This port supersedes the1256 completed/blocked
limitation above; qualification is pending and nothing is installed. Historical
1256 evidence is preserved.

```mermaid
flowchart LR
  C[CLI or HTTP read] --> R[Root and saved settings]
  R --> V[Observe current review]
  V -->|Not applicable, ordinary completed / blocked| D[proven_report: Root/docs]
  D --> M[Nonempty size and time with saved margin]
  M -->|One candidate| A[Attributable, submission and checks still required]
  M -->|Zero or multiple| U[Unproven result and reason]
  D -->|Path / IO / close error| E[Refusal preserving cause]
  A --> J[Historical JSON without mutation]
  U --> J
```

Local verification1283: [evidence and limits](../plans/migration-rust/evidence/20261024-status-unsubmitted1260/decision1281/result.json).
105 engine status tests and44CLI tests, Clippy and engine/CLI/web Rustdoc pass.
Two public recipes (recovery+attribution and reviews/explicit acceptance) pass
with verified evidence integrity. Ten CLI/HTTP reads prove result classification
and saved margin0→2 without mutation. Public mission stop quiesces the fixture
before these reads: a concurrent heartbeat may still refuse the coherent snapshot,
as retained1269 demonstrates. Normal profile1279 has no fixture feature and is
not installed; independent/global review remains open.


## Two successive tasks using a saved parent profile

The permanent `native-two-task-mission` recipe launches two real inert processes
through the Rust HTTP server, without manual Agent preparation. Public planning
explicitly delegates two tasks; `mission start` saves the parent profile and
`resume` reuses it. The fixture uses one slot and a shared workspace: this proves
controlled sequential execution, not concurrent workers. Planning is paused using
its public operation.

For each task the test authenticates the Unix peer, processes and Root, pauses
the mission, stops its owning server, and releases the worker with a distinct
nonce. It requires one completed attempt, the retained estimated reservation,
exactly one FIFO release, and a completion original bound to the same
Agent/task/attempt/lease. The remaining task must still be `todo` without an
attempt before `resume`. A final paused reopen preserves both Agents without a
third launch. Local provider markers are retained byte for byte before removing
those fixture files for the next cycle; no consumption or business state resets.

Both tasks remain `blocked`: process completion and resource settlement establish
neither delivery of declared deliverables, submission, review nor acceptance.
Reports are fixture markers. Provider-reported inert cost is neither an invoice
nor model authentication. No paid call, SQL write, global watchdog, Go or
installation is used. The test reuses normal1279 with unchanged effective build
inputs. Evidence and exact state: [increment1300](../plans/migration-rust/evidence/20261024-two-task1300/PLAN.md).

```mermaid
sequenceDiagram
  participant T as Public recipe
  participant W as Owning Rust server
  participant A as Independent worker
  participant D as State and originals
  T->>W: start with parent profile and slot1
  W->>A: First eligible task
  T->>W: pause then stop server
  T->>A: Release nonce
  A->>D: Completion and FIFO release
  T->>W: Paused reopen then resume
  W->>A: Other eligible task, distinct Agent
  T->>W: pause then stop server
  T->>A: Distinct release nonce
  A->>D: Distinct original and retained settlement
  T->>D: Two attempts, no acceptance
```


## Managed repository bootstrap: recorded commit only (candidate1317)

On Linux, public `planning enable` accepts `repository: {"path":"source",
"committed_only":true}` with absent/empty `include_dirty`. Server and CLI share
the same Root mutation. After full candidate validation, the engine reads HEAD
and copies objects into `.swarm/managed/<work>/repository.git` without checkout,
source/index writes or inclusion of uncommitted files. The pure in-memory API
still refuses: only Root observes the actual repository. Initial `base_commit`
and `candidate_commit` identify the same observed commit.

`repository.json.pending` precedes no-replace bare publication and final
`repository.json`. Reuse requires matching request/paths, coherent manifests and
actual canonical commit objects. A missing final manifest can be restored from
its pending original when the bare exists and validates. Pending without bare,
orphan repository, divergent proofs or missing objects refuse with originals
retained; no replacement clone discards prior evidence. Filesystem preparation
survives SQL rollback; public recovery revalidates it. Already recorded SQL events
replay before any IO. Private directories are opened without following symlinks,
held by descriptors and locked; this is not confinement against the same UID.

Git uses saved `git_command_timeout_seconds` and existing Admin/API/CLI validation,
without an inherited90second deadline. Commands are local, with hooks, fsmonitor
and inherited Git variables disabled. Typed errors retain private outputs without
public rendering. No new operator ceiling is introduced. Post-rename sync errors
preserve publication uncertainty; these barriers alone do not prove hardware
crash durability.

This configures the copy only. Dirty snapshots, managed claims/decisions, worker
copies, Git settlement, managed controls and acceptance still refuse. Enablement
launches no model. Planned permanent recipe: `managed-repository-bootstrap`;
source and counterexample: [increment1310](../plans/migration-rust/evidence/20261024-managed-bootstrap1310/PLAN.md).

```mermaid
flowchart LR
  A[Public planning enable] --> B[SQL replay before IO]
  B --> C[Validate candidate and committed-only choice]
  C --> D[Locked private Git copy]
  D --> E[Pending manifest]
  E --> F[No-replace bare publication]
  F --> G[Final manifest]
  G --> H[Record planning.repository in SQL]
  H --> I[Managed claims and execution still refuse]
  H -->|SQL failure| R[Retain originals, checked recovery]
```

Local verification1330:7public CLI/HTTP assertions,2storage tests and6planning tests,
nonmanaged provider bootstrap, Clippy and Rustdoc pass. Final-manifest publication
refusal preserves bare/pending originals; public recovery restores the manifest,
without publishing Work on refusal. SQL trigger1320 was rejected during open and
did not exercise that path; its original proof and PATH-selection fault1323 remain
retained. Normal1319 has no fixture feature, is not installed;
[evidence/limits](../plans/migration-rust/evidence/20261024-managed-bootstrap1310/decision1330/result.json).


## Native planning on a prepared repository (candidate1345)

The planner can now acknowledge inputs, delegate and create tasks on a prepared
managed repository. The engine reobserves manifests/baseline and commit objects
at claim, before call permission and at decision. Scoped context and its freshness
comparison bind the same candidate revision, project subdirectory and implemented
`delegate`/`task` operations. Source/storage paths and unavailable Git list/read
tools are not advertised. Existing budgets, leases, delivered inputs, workflows
and organization guards remain authoritative; matching holder fields is not an
authenticated principal.

This supersedes1330's unported repository claim for this branch only. Other
managed decisions, worker copies/launch, settlement, controls, review and acceptance
still refuse. The operation list describes implemented protocol capability, not
hidden operator policy. Prompt metadata is neither OS access nor future permission.
Local qualification pending: [increment1340](../plans/migration-rust/evidence/20261024-managed-planning1340/PLAN.md).

```mermaid
flowchart LR
  A[Prepared repository and SQL candidate] --> B[Observe originals and Git objects]
  B --> C[Scoped claim and existing reservations]
  C --> D[Context: candidate, subproject, operations]
  D --> E[Check freshness before permission]
  E --> F[Native planner]
  F --> G[Decision bound to actually delivered inputs]
  G --> H[Delegation and todo tasks]
  H --> I[Managed launch still refuses]
```

`included` list equality follows its Go JSON contract: empty and omitted lists
are equivalent; nonempty ordering stays intact. Normalization is in memory and
preserves original manifest bytes. Counterexample1358 showed recovery refusal
with `include_dirty: []`; shared fix1359 also covers equivalent final/pending
manifests. The bare copy contains the parent Git repository's objects/history;
`project_subdir` identifies the project directory within that repository.
Historical Go-prepared repositories still require permission/lock qualification;
the current journey covers Rust-prepared copies without implicit adoption.
See [legacy scope and resumption](../plans/migration-rust/evidence/20261024-managed-planning1340/LEGACY-SCOPE.md).

Local verification1365: both permanent recipes pass (14named assertions), along
with3storage/manifest tests and5scoped tests; Clippy, Rustdoc and nonmanaged preview
pass. The empty list first reproduced refusal on1354;1361 then recovers the same
Root/event/original without replacement mission or proof rewrite. Normal1361 has
no fixture feature and is not installed.
[Exact evidence and limits](../plans/migration-rust/evidence/20261024-managed-planning1340/decision1365/result.json).
Worker copies and their settlement chain remain unported; no independent/global
acceptance follows from these results.

## Initial status of a managed repository mission
Historical status can present the saved automatic profile for initial `todo`
tasks without attempts. Following Go `profileFor`, occupancy uses
`<storage>/copies/<task>-1/<project_subdir>` rather than the parent profile workspace.
The first ordinal is an addressing invariant, not a new attempt limit or timeout.
Existing saved slots, cost, budget, dependency and pause controls remain authoritative.
Invalid path metadata refuses without returning a partial status.

This read neither verifies nor creates the prospective copy, starts a worker, nor
reserves budget. Recorded consent without an active conductor remains visibly
waiting. Historical classification grants no launch permission: managed worker
launch and settlement still refuse. Maintained recipe: `managed-native-planning.json`,
including two actual tasks, absent copies/agents, and unchanged Work, spending and
provider markers. Qualification and limits: [increment1370](../plans/migration-rust/evidence/20261024-managed-status1370/PLAN.md).

## Manual managed worker: first attempt

Manual preparation creates a private candidate copy at
`<storage>/copies/<task>-1/<project_subdir>`, sharing neither objects nor hardlinks.
SQL retains the original request; preflight uses the effective workspace. Native
attribution binds Work/task/Agent coordinates, base commit, request digests and
workspace/`.git` identity observations. These are local same-UID facts, not
cryptographic identity, OS confinement or backup rollback protection.

Attribution precedes no-replace publication. SQL refusal retains files for recovery;
the same event can validate and publish its original staging. Unknown targets
remain untouched and refuse. Attribution keeps the complete prepared-request digest;
a contract digest excludes only `expected_revision` to allow a fresh optimistic
revision after refusal and public budget configuration. SQL guards still verify
current revision and bind every other field. Contract digest calculation refuses
noncanonical input; the execution path also strictly rereads original SQL bytes.

Each native permission boundary rechecks original attribution, managed row, physical
copy, standalone Git, candidate and workspace. A reaped process settles against its
original completion/kernel facts and attribution/SQL without depending on mutable
copy content. Cancellation before launch similarly tolerates an unavailable
workspace. Rows are reread after final writes; primary and close errors survive.
A known end blocks the task and settles its reservation under existing rules; it
does not submit, integrate or accept a Git result.

```mermaid
flowchart TD
  A[Original request and SQL revision] --> B[Attributed private candidate copy]
  B --> C[Atomic admission: Agent, task, reservation, managed_attempts]
  C --> D[Recheck at every permission boundary]
  D --> E[Worker process]
  E --> F[Original completion and kernel facts]
  F --> G[Blocked task, settled reservation, retained copy]
  C --> H[Queued cancellation: attribution and SQL]
  H --> I[Blocked task, released estimate, no provider]
  G -.-> J[Git integration and acceptance still unported]
```

For managed requests supported by native admission, `agent preview` checks the
repository and exact intent under a shared lock. It verifies a finalized copy
for that intent against the current candidate. If a copy needs creation or
publication, it returns `managed-worker-copy-preparation-required`. An occupied
slot without proof for this intent returns `managed-worker-unattributed-copy`.
A changed base returns `managed-worker-base-changed`. Preview leaves copy
preparation and attribution intact. After verifying an existing copy, host
preflight may create and remove a temporary write probe. The admission
transaction is rolled back, and launch checks its prerequisites again.
Legacy Go copies remain unqualified. Maintained recipe: `managed-manual-worker.json`,
covering normal/subproject paths, prelaunch attribution/copy refusal and recovery,
Git loss after launch, and cancellation with an unavailable workspace. Local
verification grants no installation, independent approval or global acceptance:
[evidence1390](../plans/migration-rust/evidence/20261024-managed-manual1390/PLAN.md).


A historical first copy can be inspected with
`swarm-rust agent custody-preview WORK TASK EVENT --root ROOT --json`.
Use the original event ID. The read-only observation binds its canonical
manifest, Git HEAD and directory identities to the recorded task and revision.
An existing Agent, event, reservation, overlapping retained attempt, running
integration or standing FIFO turn can refuse the observation. A successful
result supplies historical attribution and the current candidate. The command
leaves storage and the queue intact and grants no admission, execution or
authorization to move a copy.

The development command `agent custody-plan WORK TASK EVENT` prepares a
retirement plan for a historical first copy. It can preserve one unowned
waiting FIFO turn for the exact workspace of the same task.
`agent custody-retire WORK TASK EVENT --input FILE` requires that exact plan
and rechecks it under the native writer transaction and exclusive managed
lane. It journals intent before moving the copy without replacement, preserves
the manifest and the copy bytes, and seals a receipt. An error after the move
requires explicit reconciliation with the same plan. After a visible move,
unrelated revision changes do not prevent sealing the receipt if the original
intent, archive and waiting turn still match. A first move still requires a
current plan. Preparation refuses while
retirement is incomplete, and the retired intent cannot prepare another copy.
The FIFO and SQLite rows are unwritten. Retirement neither reserves nor runs a
new attempt.

## Historical managed-storage aliases

A retained reference can keep an old Root path, such as a compatibility link to
the same project. Reading and the shared storage guard separately open the private
`.swarm` state and `managed/<work>` directories. Their device/inode identities
must match the already opened canonical directories; descriptors stay owned
throughout the operation. Equal paths, manifest contents or UIDs alone do not
suffice. Child symlinks are not followed. Another datastore, missing alias or
invalid path shape refuses; IO and independent close causes remain preserved.

References, manifests, receipts, copies, events, attempts and counters are never
rewritten. Alias equivalence replaces no manifest, commit or worker-attribution
check. A mission read neither resumes it nor accepts anything. A real copy/move
that changes physical identities does not qualify: restore the exact reference
or prepare an explicitly authorized migration with its own evidence. This is not
confinement against a hostile same-UID process. See the
[historical-read report (FR)](../reports/historical-mission-read-20261108.md).

Managed storage locking honors both existing formats: `operation.lock` (Go
producer) and `.engine-settings.lock` (Rust producer). Both are held in that order
when present. Only typed ENOENT permits checking the other format; contention,
permissions, links and close errors refuse. Reads create nothing and refuse when
neither lock exists. Fresh preparation retains the Rust format. This does not
cover an older writer concurrently creating a new lock name after observation.

The cockpit separates recorded reads (`read=history`) from current qualification
(`read=current`). Missions whose saved control is paused open history by default;
the button beside Refresh explicitly selects the other view. This is presentation,
not execution policy. History consumes the existing protected public Work and
panel readers. Each task expands to every saved field, including attempts and
previous reviews. No freshness or activity is inferred; their counts remain
unknown. Current qualification still uses the strict reader and exposes refusals;
history never substitutes for it. Work/control/panel read failures remain blocking.
Logs retain their separate public path. This neither qualifies historical Go
evidence nor restarts agents or migrates data.

## Current qualification and historical Go opinions

Use `work show` or the calculated resume in Resume and OODA
(`/api/v1/work-resume?work=ID&lang=en`). These readers inspect current evidence
through `inspect_work_view` and its validation projection. They remain separate
from recorded summaries and the global operational mission status. Favorable
simple Go reviews retain context, contract, candidate, file and Git-report guards.
An unknown/unfavorable opinion using an unported batch/fragment protocol remains
explicitly unqualified on its task; its receipt fallback is not consumed and it
does not suppress neighboring simple reviews. A favorable opinion using an
unported protocol still refuses. Unknown never becomes PASS, missing evidence
is never repaired, and reading starts no agent. IO failures on consumed evidence
still refuse; restoring originals allows inspection again without rewriting history.
See [Go qualification tracking](../reports/historical-go-qualification-20261108.md).

The recorded-read banner says “operational status not evaluated”: it does not
contradict evidence qualification separately requested in the calculated Resume
and OODA summary. Global status and evidence qualification are different
observations; neither grants execution authority.

The Git review reader also uses the shared binding guard for historical absolute
Go locators through a root alias. Standard .swarm/managed/Work shape, matching
private State/Work identities and the existing shared lane are required; owned
descriptors stay open during Git inspection of the canonical contained path.
No file or stored locator is rewritten. Another state, missing alias, contention
or Git failure refuses; restoring originals permits the next read. Independent
review and close causes survive together through Root Cleanup. Observations
protocol_verified/authority_verified stay false: this is data consistency, not
acceptance authority or same-UID confinement.


### Historical fixture commit attribution

The root-alias control uses synthetic attribution local to its inert repository (`Fixture`, `fixture@invalid`), matching existing Git fixtures. It neither reads nor changes operator identity or production Git attribution. The `historical-mission-recorded-read` recipe hides global/system Git configuration to check this independence. Alias control/refusal/recovery assertions remain required; a retained SDK must contain the corrected test. This fixture contract establishes neither external-CI qualification nor new product acceptance.


### English catalogue for historical reading

The five historical-read and current-status labels are defined in `locales/en.json`, then generated into `web/i18n-en.js` by `node scripts/i18n/build.cjs`. The Rust `work_view.rs` reader also embeds the source catalogue: changing only the web artifact does not update the engine translation. `node scripts/i18n/build.cjs --check` and `node tests/i18n_test.cjs` check generated bytes and parity. They establish neither an installed rebuild nor validity of the evidence in the mission being read.

### Manual retry of a managed-repository worker

The `agent-state-preserved` diagnostic reports a recorded agent state and
a failed operation. Use the typed cause to distinguish a process registration
refusal from a cleanup failure. Re-read the recorded state before considering
a retry.

A task blocked by a native failure can be retried in its existing scope. If its
attempt ceiling is missing, the operator uses `task update` with the current
revision, `id`, `max_attempts`, `confirm_contract_revision: true`, and
`contract_revision_reason`. The requested ceiling is exactly the number
consumed plus one, within the engine policy. The engine requires the original
native receipt, a pending end event, and an open scope with no lease. The update
preserves the attempts, budgets, and any previously configured positive ceiling.

The current lease holder binds the `retry` operation in `planning decide` to
the end event. `agent prepare` rechecks that decision and prepares a separate
copy at the next ordinal from the managed candidate commit. `agent run` checks
copy attribution and original evidence at execution. Managed retry uses the
manual operator path. The generic preview still refuses managed launches.
Another attempt conveys no validation or acceptance.

Known budget and occupancy refusals precede copy creation. A later refusal
can retain the attributed copy. Reconcile using the same event ID and
parameters after inspecting the refusal.

### Closing an agent whose supervisor vanished with a reboot

After a machine reboot, an agent can stay recorded as active although its
supervisor no longer exists. `agent reconcile` only replays a complete
completion journal observed on the same boot. It therefore refuses these agents
with `agent-completion-output-recovery-required` (incomplete output) or
`agent-completion-supervisor-host-mismatch` (host tuple from an earlier boot).
While an agent stays active, the engine refuses to attach a control to the
mission's tasks (`task-active-agents`).

The operator closure ends such an agent and keeps its original failure. It
takes four commands; the first and the third are optional.

1. `swarm-rust agent closure-candidates --root ROOT --json` opens the Root
   read-only and lists every agent recorded `starting`, `running` or
   `stopping` with the result of its preview: `eligible` and its digest, or
   `refused` and the refusal code. Run it after a reboot rather than waiting
   for a `task-active-agents` refusal. An agent with no completion journal is
   listed as refused with `agent-completion-journal-missing`, whether it is
   running or orphaned: the listing does not tell these two apart. An agent
   that has a journal and a live supervisor is listed with
   `agent-closure-owner-same-boot`. A read error during a preview also shows
   as a refusal, with its code.
2. `swarm-rust agent closure-preview AGENT --root ROOT --json` opens the Root
   read-only and prints the `receipt_sha256` digest of the original completion
   journal, the expected outcome and the proof retained. Nothing is written.
3. `swarm-rust agent closure-rehearse AGENT --root ROOT --input REQUEST.json --json`
   rehearses the closure for the same request: every step runs under the write
   lock, including the writes and their verification, then the transaction is
   rolled back. The output gives the status the closure would record
   (`"rehearsal":true,"applied":false`), or the closure's refusal with its
   code. Nothing is kept.
4. `swarm-rust agent close-abandoned AGENT --root ROOT --input REQUEST.json --json`
   applies the request `{"schema_version":1,"agent_id":"AGENT","receipt_sha256":"…"}`.

The preview runs the closure checks that need no write.

- The journal and the owner proof.
- Mission provenance and the recorded Work.
- For a Work with a managed repository, the after-execution worker check:
  original copy attribution and the `managed_attempts` row. The mutable copy is
  not read. `repository_check` is `verified`, or `not-managed` for a Work
  without a managed repository. This check holds a shared, nonblocking lock on
  the managed lane while it reads.
- The computation of the task transition to `blocked`, then discarded.

A refusal of any of them is returned with its original code instead of a
preview (`managed-worker-…`, `managed-operation-busy`,
`agent-execution-task-transition`). The preview remains an observation: it
does not compare the budget reservation and writes no row, and the state may
change before the closure, which repeats every check in its own transaction.

The rehearsal (`closure-rehearse`) is the exhaustive form of the preview: it
runs the closure code itself, so no check can be missing from it. It needs a
Root opened for writing and holds the write lock for the transaction. It
changes no data; the bytes of the SQLite file may still differ afterwards,
because a rolled-back transaction leaves other content in free pages. To
establish that nothing changed, compare table content, not the file digest. A
commit failure is not rehearsed.

An agent that failed while registering its process stays `starting`, with no
execution snapshot. It therefore has no frozen cap for log row size: the
closure then uses the cap of the current saved settings. An agent that has a
snapshot keeps its frozen cap.

The engine closes only when all of these hold.

- The original completion journal exists, records a failure or incomplete
  output, and confirms the kernel reaped the process.
- The request digest is the digest of the journal currently on disk.
- The recorded supervisor has the same hostname and PID namespace, with a boot
  identifier different from the current one (proof `previous-boot`).
- The agent is a manual worker, without an automatic mission.
- The agent row is exactly the journal's original, or its quarantine by the
  engine (`stopping`).

The agent becomes `failed` (or `interrupted` when an operator stop was
pending). The execution result stays the one from the original journal. The
task becomes `blocked` and requires review: the closure is neither validation
nor acceptance. Nothing is relaunched, refunded or signalled. The completion
journal is never modified. The agent, the task, the mission event and both
agent log rows are written in one transaction.

Replaying an identical request returns `replayed: true` without a write.

After the closure, the planner, the retry and the attachment read the closed
agent back as a failed attempt. That read verifies the facts of the original
journal, the closure terminal row, the reservation and the presence of exactly
one `incident` row bound to the journal digest. It reports complete output only
if the original journal said so. The `incident` row is therefore the durable
record of the closure: the closure refuses
(`agent-closure-log-cap-insufficient`) rather than write it truncated. The
closure runs this read itself before committing its transaction: if the closed
agent were not readable, it is rolled back with `agent-closure-observation` and
its cause. The rehearsal therefore exercises this check on the real rows too.

| Refusal | Cause |
| --- | --- |
| `agent-closure-request-invalid` | Malformed request or unknown field |
| `agent-closure-request-agent-mismatch` | The request id differs from the command id |
| `agent-closure-receipt-mismatch` | The digest does not match the journal on disk |
| `agent-closure-failed-original-required` | The original journal records a success |
| `agent-closure-reap-not-confirmed` | The journal does not confirm the process was reaped |
| `agent-closure-owner-same-boot` | Supervisor from the current boot: use `agent reconcile` |
| `agent-closure-owner-host-foreign` | Other hostname, other PID namespace or unreadable host |
| `agent-closure-manual-worker-required` | Automatic mission agent or a role other than worker |
| `agent-closure-active-agent-required` | Agent already ended through another path |
| `agent-completion-current-state-changed` | The agent row changed since the journal |
| `agent-completion-journal-missing` | No completion journal: case not covered |
| `agent-closure-log-cap-insufficient` | The log row size cap would cut the closure record |
| `agent-closure-record-required` | When a closed agent is read back: closure record absent or bound to another journal |

Every refusal leaves the agent, the mission, the logs and the events
unchanged. The agent log keeps one `lifecycle` row with the fixed closure text
and one `incident` row shaped
`closure=operator proof=previous-boot receipt_sha256=… operator=…`. Read them
in Monitoring → Logs and through `/api/v1/agent-logs`.

Limits. Two machines sharing a hostname and a Root are not told apart by the
boot proof; the explicit operator request covers that case. An agent without a
completion journal, an automatic mission agent and a successful original from
an earlier boot stay outside this command. The command exists on the command
line; the web interface does not expose it yet.

The [recipe](../../tools/verification/recipes/agent-operator-closure.json)
exercises the valid witness, the quarantine, the `starting` agent without a
snapshot, the replay, the rehearsal, the candidate listing and every refusal
on a fixture Root. For the managed repository, the fixture
carries a worker's original attribution without a copy or Git repository: it
proves that preview and closure refuse for the same cause when that
attribution is altered, and that the check passes when it is intact. A
successful closure on a complete managed-repository Work is not covered by
this fixture.

The protected `GET /api/v1/task-corrections?work=W&task=T` route reads task receipts; `POST` with `action=record` or `action=withdraw` uses the CLI request body. Mutations require the ordinary `missions.write` permission, session and CSRF protection. In the Conduite task dialog, “Correct the agent” records an instruction for the next attempt and shows its receipts. Withdrawal requires the displayed sequence. After a lost reply or failed readback, refresh the mission before another action; there is no automatic retry. Text stays plain text, rights stay unchanged, and the effect stays “not established”. The register and route are Linux only; the request decoder is portable.

Receipts distinguish the dated lifecycle, the engine decision and the agent decision (not established without an explicit acknowledgement; route B remains outside this lot). A citation may be observed in a retained handoff report for the same task and current attempt: the protected reader checks containment, the saved size policy and the digest before looking for its exact identifier as a complete token (the prompt carries `Correction-ID`). Citation, digest and date never prove application. Missing reports and other-attempt reports stay explicit; read or hash failures refuse without empty success. Each register transition writes a structured `operator-correction` activity event in the same transaction, without correction text. Replay and rolled-back preview publish no duplicate. The reader validates fields and preserves task binding.


In Conduite, selecting a task in the graph or Lanes displays its inspector. The inspector’s “Task details” button opens the files/corrections dialog by Work/task identity, including neutral projections such as `intervention`. States and rights remain unchanged. Closing returns focus to the current trigger in the same Work/task; a stale reference never selects a same-ID task in another Work.

The task dialog limits its header to30% of its height and makes that area keyboard-scrollable. This presentation bound limits correction-history expansion, without limiting receipts or operations. The human-review recipe keeps its report-height assertion and requires the approval control within the visible header area.
