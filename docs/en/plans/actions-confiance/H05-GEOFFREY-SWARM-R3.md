# APEX — H05-Geoffrey-Swarm-R3 (Product CLI Surface `trust effect-bridge`, `I_COMMIT` Wiring, and r2 P3 Closure)

[Français](../../../plans/actions-confiance/H05-GEOFFREY-SWARM-R3.md) ·
[Parent lot H05-R2](H05-GEOFFREY-SWARM-R2.md) ·
[Founding lot H05-R1](H05-GEOFFREY-SWARM-R1.md) ·
[Authority diagram](../../../diagrams/identity-authority-en.mmd)

Strictly separate from the experimental Swarm-Lite track (`H05-Geoffrey-Lite-R1`,
tracked independently). Initial Git base: `origin/main`
(`b88a610be53f4118889a7ccc55f9d67cc57d5a4d`, PR #316 merged, post-merge CI
`52160315336` 2/2 `PASS`), unified onto `origin/main` (`bba0ac4d`, PR #318
held-lock `reconcile_unknown_at_revision`), isolated branch
`apex/h05-geoffrey-swarm-r3`.

## Product Gap Reproduced Before Fix

After [H05-Geoffrey-Swarm-R1](H05-GEOFFREY-SWARM-R1.md) (PR #310) and
[H05-Geoffrey-Swarm-R2](H05-GEOFFREY-SWARM-R2.md) (PR #316),
`TrustLoopbackEffectBridge` (`I_COMMIT` at last use, `unknown` reconciliation,
and read-only post-Gap-2 recovery) remained a `swarm-web` library API with no
compiled operator entrypoint in the delivered `swarm-rust` CLI binary:

1. An operator configuring persisted `http_egress` (PR #314) had
   `swarm-rust trust config-apply|mandate-create|request|approve`, but no CLI
   subcommand to run the loopback bridge (`commit` at an exact revision,
   `reconcile`, or `recover-post-sync`).
2. As a direct consequence, bridge logic and `trust-bridge-*` codes were
   dead-code-stripped from the delivered `swarm-rust` binary.
3. Two optional `P3` notes from independent review R2 r2 remained open:
   updating Rustdoc on the three recovery preflight helpers for `peer_port`,
   `require_configured_egress`, and persisted `http_egress`, plus adding direct
   `EgressPortDenied` and `require_idempotency_key_echo` tests on post-Gap-2
   recovery.

Deterministic before-fix reproducer (`repro-before-r3.log`, exit `2`, SHA-256
`b5cde46562c05d295c9996085f17374299d2ab889e09e4cdf4e10e546912a10b`): invoking
`swarm-rust trust effect-bridge recover-post-sync 127.0.0.1:1 --root ... --input
... --json` on `b88a610b` fails with `command_failed` (`USAGE`).

## Architecture Comparison and Decision

- **Route A (rejected)**: expose outbound loopback TCP calls from the live web
  server's `/api/v1/trust-actions` route. Rejected because `service/trust.rs`
  forbids untrusted HTTP requests from selecting outbound sockets/URLs (SSRF
  boundary) and keeps the live web server strictly simulation-only.
- **Route B (selected)**: expose a dedicated local operator CLI subcommand
  (Linux) in `swarm-rust` (`swarm-cli`), backed directly by
  `TrustLoopbackEffectBridge::for_policy_peer` and three new `*_on_root`
  methods sharing the exact same engine/connector admission guards:
  ```
  swarm-rust trust effect-bridge commit|reconcile|recover-post-sync LOOPBACK_ADDR --root ROOT --input FILE|- [--json]
  ```
  - **Fail-closed on persisted `http_egress`**: zero hardcoded IO timeout,
    pre-Root refusal of any non-loopback address
    (`trust-connector-non-loopback-refused`), pre-socket refusal when
    `http_egress` is absent/disabled (`trust-bridge-egress-disabled`, exit `4`)
    or when the port is unlisted (`trust-bridge-egress-port-denied`, exit `4`).
  - **Strict JSON input (`#[serde(deny_unknown_fields)]`)**: `schema_version:
    1`, `event_id`, `action_id`, and `expected_revision` (allowed on `commit`
    and held-lock `reconcile`, refused on `recover-post-sync`). Free-text
    fields (such as `reason`) or credentials in JSON are refused before opening
    Root (`trust-bridge-input-invalid`, exit `2`, `0` TCP).
  - **`effect` credential isolation**: read exclusively from
    `SWARM_TRUST_TOKEN` (zeroized on drop), never accepted in argv/JSON and
    never printed to stdout or stderr.
  - **Preserved structured diagnostics (JSON, text mode, and output failure)**:
    on post-remote failures (`PostRemoteMandateRevoked`,
    `TrustSyncFailedAfterRemote`, `TrustStateUncertain`) or stdout write/flush
    failure after a completed bridge outcome (`OutputAfterOutcome`, preserving
    `storage_unavailable` on `ENOSPC`), JSON output attaches
    `trust_effect_bridge`, `trust_publication`, and
    `trust_state_may_be_recorded: true` via wrapper-safe `typed_causes`
    traversal, while text mode retains safe structured markers
    (`remote_outcome`, `receipt_id`, `trust_publication`,
    `trust_state_may_be_recorded=true`), never claiming rollback or turning a
    denial/output error into an empty success.

```mermaid
flowchart LR
    CLI["swarm-rust trust effect-bridge<br/>(commit | reconcile | recover-post-sync)"] -->|"strict JSON + SWARM_TRUST_TOKEN<br/>+ for_policy_peer(loopback)"| B["TrustLoopbackEffectBridge<br/>(*_on_root)"]
    B -->|"reserve_trust(false) + http_egress<br/>+ expected_revision + Biba I2"| E["RootStore (swarm-engine)"]
    B -->|"commit: POST /effects<br/>reconcile / recover-post-sync: GET /receipts/{key} only"| P["Loopback HTTP/1 peer"]
    B -->|"store.trust_as_principal(commit | reconcile)<br/>(never called when mandate revoked)"| E
    B -->|"Structured JSON + trust_effect_bridge"| OUT["Output / exit codes 0 | 2 | 3 | 4"]
```

## Modified Contracts

- `rust/crates/swarm-engine/src/trust/operations.rs`,
  `rust/crates/swarm-engine/src/root_store/trust_store.rs`,
  `rust/crates/swarm-web/src/service/trust.rs`: Rustdoc updates (closing r2 P3
  #1 for `peer_port`, `require_configured_egress`, and `http_egress`).
- `rust/crates/swarm-web/src/trust_http_connector.rs`: added
  `commit_approved_at_revision_on_root`, `reconcile_unknown_on_root`, and
  `recover_approved_after_sync_failure_on_root`, factoring shared helpers
  (`map_preflight_refusal`, `map_commit_admission`, `map_recovery_preflight`,
  `finalize_*_remote_outcome`, `call_root_trust` preserving
  `trust_publication()`).
- `rust/crates/swarm-cli/src/trust_effect_bridge.rs` and
  `rust/crates/swarm-cli/src/lib.rs`: new Linux subcommand
  `swarm-rust trust effect-bridge`, `CliError::TrustEffectBridge`,
  `safe_causes`/`typed_causes` links, exit codes `2`/`3`/`4`, structured
  `trust_effect_bridge` JSON diagnostic metadata, and updated `USAGE` /
  `HELP_FR` / `HELP_EN`.
- `rust/crates/swarm-cli/tests/h05_geoffrey_swarm_r3.rs`: 4 real-binary E2E
  tests (`CARGO_BIN_EXE_swarm-rust`) + r2 P3 #2 closure.

## Requirement Matrix

| ID | Observable requirement | Check / test | Scope |
| --- | --- | --- | --- |
| H05-R3-01 | Real `swarm-rust trust effect-bridge commit`: pre-socket refusal on non-loopback, free-text `reason`, absent/unlisted `http_egress`, missing token, stale `expected_revision`, and revoked mandate B (`0` TCP), while authorized C commits and persists; zero `SWARM_TRUST_TOKEN` leakage | `h05_r3_01_cli_effect_bridge_enforces_http_egress_strict_input_revision_and_revocation_while_c_commits` | Real CLI binary + loopback peer |
| H05-R3-02 | Real `commit` (TCP drop -> `unknown_recorded`) then held-lock `reconcile` with `expected_revision` and `require_idempotency_key_echo: true` (stale revision refused pre-socket, omitted echo refuses without mutation, exact echo transitions to `reconciled`, `0` second `POST`), plus `expected_revision` rejected on `recover-post-sync` | `h05_r3_02_cli_effect_bridge_tcp_drop_records_unknown_and_reconciles_with_echo_guard` | Real CLI binary + loopback peer |
| H05-R3-03 | Real `recover-post-sync`: (a) Gap 2 concurrent revocation -> exit `3`, `trust-bridge-post-remote-mandate-revoked` + `trust_effect_bridge.remote_outcome` (`Committed`, receipt intact, `0` Trust mutation, `0` second `POST`); (b) transient outage -> `committed` (`replayed: true`, second call refused pre-socket); (c) `404`/`503` -> `still_unknown` (`trust_mutated: false`) | `h05_r3_03_cli_effect_bridge_recover_post_sync_handles_revoked_transient_and_404_without_second_post` | Real CLI binary + loopback peer |
| H05-R3-04 | r2 P3 & r1 review closure: direct `EgressPortDenied` (`0` TCP) and `require_idempotency_key_echo` on recovery; `OutputAfterOutcome` (`BrokenPipe` / `ENOSPC`), wrapper-safe `typed_causes`, and text-mode diagnostics without `--json`; Rustdoc updated (`cargo doc --no-deps` exit `0`) | `h05_r3_04_*` + `h05_r3_05_*` + `trust_effect_bridge::tests` + `cargo doc` | Engine + web bridge + CLI binary |
| H05-R3-05 | Portable recipe `h05-geoffrey-swarm-r3.json` (`check-portability` + `run` + `verify` on isolated storage), H05-R2/R1/IETF-09 (5 tests) regressions, FR/EN docs, `version_history.json`, independent review, merged PR, Obsidian fiches, and local Cyber Show packet (`published: false`) | `recipe.py` + `code-reviewer` + GitHub CI | Repository + Obsidian |

## Explicit Limits

- **Loopback HTTP/1 only** (same UID, no external internet egress enabled, no
  OS confinement against same-UID writers).
- Linux-only subcommand (`#[cfg(target_os = "linux")]`, where `swarm-cli` links
  `swarm-web`).
- Post-TCP Gap 2 remains structurally present by Route B design (H05-R2) and is
  now directly callable/auditable read-only via `recover-post-sync` in the CLI.
- `I_COMMIT` on other operation families (`agent.create`, `tool.invoke`,
  `memory.*`) and local server installation remain tracked separately.
- Local Cyber Show packet (`published: false`) stays outside Git with zero
  external publishing; `H05-Geoffrey-Lite-R1` (Swarm-Lite) stays distinct.
