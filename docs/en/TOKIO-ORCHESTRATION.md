# Tokio orchestration in Swarm

[Français](../architecture/TOKIO-ORCHESTRATION.md) · [Biba plan](../plans/actions-confiance/BIBA-TRANSVERSE-APEX.md) · [Focused qualification](#replay-the-focused-qualification) · [D11 evidence on dev.380](#evidence-references-for-dev-380)

## Admission order in the mission conductor

The conductor attempts ready worker admission first. After starting a worker,
it reads current state and waits for startup to cross its revision-bound gate
before attempting the next admission under the same authority. The engine
preserves queue order, task dependencies, workspace
exclusion and configured capacity. A new planner activation waits for a pass
with no admission, valid mission permission and no retained worker context.
Recovering a previously admitted worker preserves its identity. Controls and
review remain separate operations on evidence from the submitted result.

When a native child proposal is refused on scope authority, the original
stays in the child's scope. The same write records a notice for the root
orchestrator. The notice carries the scope identifier and refusal code.
The rejected operation, proposal and attachments stay in the child's
diagnostic. A new claim for that child waits for a root decision to
acknowledge the notice. Resumption uses the existing revision, consent,
authority and budget checks.

## Choose the boundary

Use Tokio for asynchronous coordination between cooperating Rust components that can share process privileges. A typed channel fits when a task must send an operation to one owner or receive a single result. Reuse the existing transport when the operation already has an owner and an admission rule.

A CLI provider or native command that needs a privilege boundary stays in a separate process with the appropriate execution controls. The engine owns the turn and any adoption decision. Messages carry data and references. The authorized consumer verifies the Root instance, identity, revision, applicable labels and decision at the point of effect.

## Apply the model

1. Assign ownership of the resource and the point of mutation. Model requests and outcomes with explicit variants and correlate each request with its attempt.
2. Define the capacity of a new internal queue or identify the existing upstream bound. Choose waiting, refusal or retry according to the caller’s contract. Bind every operator policy to persisted settings, shared validation and the actual consumer.
3. Use `oneshot` for a single response. Preserve durable, queryable state when an operation can outlive its requester. An acknowledgment, a recorded effect and adoption are distinct events.
4. Define termination events for each owner. Specify the effects of channel closure, business cancellation and service shutdown. Verify resource release and how accepted operations settle.
5. Bind assertions to the source revision, profile and exercised binary. Use observable barriers and read back the receiver’s public state. Retain safe raw outputs, event order, identities, digests, errors and limits.

## Native Web preparation

The transport uses an unbounded `mpsc` channel, Root and Admin permits, and a `oneshot` HTTP response. The server acquires its permit before collecting the body. The response to `/api/v1/preparations/send` describes the admitted turn. The CLI provider runs in a separate process. The engine records a candidate response and the dialogue exposes it for readback. Adoption is a separate operation. [Transport](../../rust/crates/swarm-web/src/service/transport.rs#L235) · [Route](../../rust/crates/swarm-web/src/service/preparations.rs#L206).

```mermaid
flowchart LR
  Client["HTTP requester"] --> Transport["Tokio and Root permit"]
  Transport --> Engine["Engine and persistent turn"]
  Engine --> Provider["Separate CLI provider"]
  Provider -->|Output| Engine
  Engine --> Candidate["Candidate available in dialogue"]
  Client -->|Separate command| Adoption["Engine-controlled adoption"]
  Engine -->|Oneshot acknowledgment| Transport
  Transport --> Client
```

The engine source resolves a race between stop and finalization through the order of writes to the turn. If stop recorded `stopping` first, finalization records `interrupted` and discards the response. If finalization recorded a terminal state first, stop serves the terminal state under the applicable read control. [Finalization](../../rust/crates/swarm-engine/src/root_store/preparation_call.rs#L1192-L1225) · [Stop](../../rust/crates/swarm-engine/src/root_store/preparation_call.rs#L1336-L1412).

On dev.380, inert-provider fixtures verified nominal completion, cancellation with provider output held, saturation refusal with explicit recovery, and persistence after disconnection. The focused qualification also observed stop preserving an already recorded candidate, and stop interrupting a turn after provider bytes had drained but before candidate publication. Queue drainage leaves parser completion and the last check before commit unobserved. General D11 coverage requires evidence specific to each boundary. [D11 evidence on dev.380](#evidence-references-for-dev-380).

A worker finishing without an answer records a failure diagnostic in the
dialogue. A blank diagnostic becomes the stable `preparation-call-failed`
code. Replay preserves the original terminal outcome and its diagnostic.

`swarm-rust prepare dialogue-diagnostics ID --root ROOT` prints counts of
failed and interrupted turns after applying the `prepare dialogue` reader
check. Add `--json` to capture a structured summary in a journal. The command
does not publish individual turn data. A refusal emits no summary, and an
output failure leaves the dialogue unchanged.
The CLI fixture also checks the separation between a summary flush failure
on stdout and a diagnostic write failure on stderr. The launcher retains both
causes and the summary bytes remain limited to the counts.
A separate CLI test (`preparation_dialogue_diagnostics`) runs the Cargo-built
binary against a classified dialogue: a bare session, an unknown credential and
an authenticated reader without clearance are each refused with empty stdout,
so the counts themselves are not disclosed; the cleared reader gets the counts
only, and the database bytes are unchanged. This is fixture evidence, not a
qualification of an installed instance.

## Replay the focused qualification

The [preparation-web-stop-order recipe](../../tools/verification/recipes/preparation-web-stop-order.json) selects these two orders. Prepare a qualified native executable, an isolated checkout or source copy with a valid fixture area, and an admitted private output directory. The driver uses Linux, Python 3 and iproute2’s `ss`. Set `SWARM_PREPARATION_UI_BINARY`, `SWARM_PREPARATION_STOP_ORDER_SHA256`, `SWARM_PREPARATION_STOP_ORDER_PARENT` and `SWARM_PREPARATION_STOP_ORDER_RESERVE_BYTES` before using the [recipe runner](../../tools/verification/README.md). Retain the build identity, recipe receipt and HTTP and CLI evidence directory.

## P1.1 qualification on 22 November 2026

Normal binary `v0.1.1-dev.390`, SHA-256
`99433f0f8274cf2bd45b4db43cbb7b11f1bd7b1acad4a51d318a0b5d3a042ec2`,
declared commit `71e84be8b49dad2e6868aec9cdfb5293ece36c58`, `modified:true`.
The rows below concern this image and local inert programs. The declared
commit identifies the Swarm image. ORCH-06 identifies the worker-produced
candidate commit separately.

| Criterion | Result and scope |
| --- | --- |
| ORCH-01 | PASS. Two startup grants in separate workspaces while the competing root planning input remains pending. |
| ORCH-02 | PASS in the fixture. The conductor plans without an eligible worker. With unchanged state, the planning command returns `idle` without a new launch or execution of the configured control. The positive control witness produces the expected marker. |
| ORCH-03 | PASS in the fixture. Pause, authorized resume and consent withdrawal were observed. A resume request after withdrawal returned `mission-consent-required` and the Work readback was identical. |
| ORCH-04 | PASS in the fixture. With two slots the independent workers are active together. With one slot the second is refused with `mission-agent-slots-occupied` until the first completes. C declares A as its predecessor. The effective sources bind C’s review refusal to the check of that dependency. A two-slot variant returns a FIFO blocker for overlapping workspaces until the first worker exits. |
| ORCH-05 | PASS in the fixture. Two scopes make decisions. The second scope’s authority refusal reaches the root, then the child resumes under its original mandate. |
| ORCH-06 | PASS in the fixtures. For candidate `955bc170be7bcd6b141d49e0071448de57c1ed5a`, drift refusal and replay add no review or reservation. For candidate `c2af453b3dc15d18e85e8cc4e530806db4dd115b`, an effective input change invalidates the first review. Fresh controls cover the changed input and a new review permits publication. Replay returns the recorded publication. |

Receipts are under `/run/media/fpizzi/SWARM/swarm-evidence/` in
`p11-multitask-20261122.9xRb0b/orchestration-external`,
`p11-slot-comparison-20261122.6avhlZ` and
`p11-orch06-20261122.iiLg7L`. In the last archive,
`publication-i0/valid-current-original.stdout` binds the commit, validation
receipt, review ID and context digest. The prepublication fixture uses the
shared reader for the marker in the review claim’s I0 leaf.
The first failure on the historical Root-level marker remains in
`publication/failure.json`. The focused witnesses are
`p11-idle-controls-20261122.kUx4T0/run/result.json` and
`p11-overlap-20261122.FPARps/run/capacity-refusal.json`.

The revalidation flow is in
`p11-requalification-20261122.DViR0e/requalification-only`.
`profile-reuse.json` confirms all 787 effective profile inputs.
`new-controls-work.stdout`, `publish-r2.stdout` and
`publish-r2-replay.stdout` bind the result to the fresh review.
The revalidation witness uses the review-focused preparation option.
The first failure in the preparation queue remains archived.

## Rust boundary between stop and recording

The engine integration test `preparation_stop_and_finish_preserve_the_first_terminal_outcome`
exercises both orders on an inert fixture without a provider or network. A stop
recorded before finalization interrupts the turn and drops the candidate. A
finalization recorded before stop preserves the proposal and its completion time.
Readback checks that no preparation document was adopted in either case. This
covers the engine transaction. Tokio scheduling, transport drainage and HTTP
response delivery remain outside the test's scope.

## Evidence references for dev 380

The exercised native binary has SHA-256 `f0e92ce3749855bee14f2b6ea68037c0e5532ac58308e36988f76ad6b46678a1`. In the saturation fixture, the harness records provider launches using a marker corroborated by the PID, its start ticks, and a pidfd. Public CLI reads establish the visible dialogue, turns, budget, and adopted brief. At the HTTP 503 refusal, the harness observed zero launches and the public snapshots before and after the refusal matched. The SHA-256 values below identify the manifests retained in the local research register.

| Observed scope | Manifest SHA-256 |
| --- | --- |
| Nominal completion and stop with output held | `22dde8eb9423105e3f319982a3f2b62c2cf23c388478998d8fba806ac3954fec` |
| Saturation and explicit recovery | `b434df4a8cd6fe90289bd1c508d6b46e1805f7a41b1334214862bd03b1c763c3` |
| Disconnection after admission | `bdab361351aa8af8660bdfc4cefba9b9c9f1d717d133980164ca0448ab46597e` |
| Driver and recipe qualification on the PR base | `4998f37a68257d6b4f576a4cc4364e1efad28160a19cee251a3a039452db6c1d` |

[Tokio channels](https://tokio.rs/tokio/tutorial/channels) · [Graceful shutdown](https://tokio.rs/tokio/topics/shutdown)

## Automatic startup diagnostics in Dispatch

In current mode, **Dispatch** shows the reasons the Rust engine observes for
blocked automatic worker starts. The protected
`GET /api/v1/mission?work=…&action=launch-diagnostics` read returns the mission
revision, affected tasks and engine codes. Missing consent appears at mission
level. A prerequisite, unavailable provider, occupied slot or workspace conflict
appears against the affected task.

The engine reuses the driver's readiness rules and projects FIFO order without
registering a turn. Host checks use metadata and access information. Actual
admission still verifies the workspace write and executable bytes. The read
creates no resource reservation or attempt, and invokes no provider. Actual
admission applies its checks at the current revision. The response excludes paths
and other missions’ data. In history mode, the recorded pause remains visible
without evaluating these checks. The current cockpit also reports when mission
status observes no active driver. Use **Refresh** after resolving the cause.

The [cockpit-launch-diagnostics recipe](../../tools/verification/recipes/cockpit-launch-diagnostics.json)
uses a qualified native binary (`SWARM_LAUNCH_DIAGNOSTICS_BINARY`) and an inert agent
in an isolated Root. It checks the API and the served UI in Chromium with the
native HTTP service running without a conductor (Cargo example
`cockpit_launch_http_fixture`, supplied as `SWARM_LAUNCH_DIAGNOSTICS_HTTP_FIXTURE`).

### Concurrent status reads at attempt completion

The current status reader rechecks its inputs before publishing. When an attempt
ends, the Work, Agent list or occupied workspaces can change between observations.
If the guards report only changed inputs, the engine discards the projection and
the protected `mission?…&action=status` route returns HTTP 409 with
`mission-status-observation-changed`. The cockpit asks the operator to refresh.
The next read recalculates the status from recorded state. The engine retains the
change causes and ancillary diagnostics. Independent storage, identity or closure
failures keep their error diagnostics. The read introduces no provider launch or
new retry policy.

The [cockpit-status-completion recipe](../../tools/verification/recipes/cockpit-status-completion.json)
exercises the Web conductor with inert agents. It retains HTTP responses and,
when a read overlaps agent completion, the observed CLI causes. The Rust test
also covers cause classification independently of scheduling.
