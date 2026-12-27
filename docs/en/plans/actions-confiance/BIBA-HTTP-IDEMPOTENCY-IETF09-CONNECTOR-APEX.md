# APEX — IETF HTTPAPI -09 profile and external HTTP connector (`#6` & `#7`)

[French architecture & decision record](../../../plans/actions-confiance/BIBA-HTTP-IDEMPOTENCY-IETF09-CONNECTOR-APEX.md).

## Scope and architectural decision (23 December 2026)

Follow-up to PR #293 (`89e6edc87648397999aea2588507b336345e7440`). Rather than
breaking existing Trust `409 Conflict` clients or opening unguarded internet
egress without Admin-managed policies, this slice delivers and verifies:

- Pure RFC 8941 `Idempotency-Key` formatter/parser and IETF HTTPAPI -09 status
  classifier (`200`/`201` verified receipt -> `Committed`, `409` ->
  `InFlightConcurrent`, `422` -> `FingerprintMismatch`, `400` ->
  `HeaderRejected`, `5xx`/TCP drop/mismatched receipt -> `OutcomeUnknown`) in
  [`trust_http_connector.rs`](../../../../rust/crates/swarm-web/src/trust_http_connector.rs).
- A strictly **loopback-only** HTTP/1.1 client (`LoopbackEffectClient`) with
  explicit caller-supplied timeout (zero hidden timeout policy; non-loopback
  addresses refused before socket creation).
- End-to-end loopback integration test
  [`trust_http_connector_ietf09.rs`](../../../../rust/crates/swarm-web/tests/trust_http_connector_ietf09.rs)
  proving outbound `Idempotency-Key` commit, exact replay, `422` payload
  mismatch, `409` concurrent in-flight refusal, TCP connection drop after
  durable remote commit (`OutcomeUnknown`, never inferred rollback), and
  idempotent `GET /receipts/{key}` reconciliation.
- Extended 5-step permanent recipe
  [`biba-http-idempotency.json`](../../../../tools/verification/recipes/biba-http-idempotency.json).
- **End-to-end Trust ↔ loopback bridge (24 December 2026)**:
  `TrustLoopbackEffectBridge` (`#[cfg(target_os = "linux")]`) connects protected
  `NativeHttpService` Trust transitions (`show`, `commit`, `reconcile`) with
  `LoopbackEffectClient` without bypassing Biba or adding IO to `swarm-engine`:
  refuses non-loopback and non-`approved` actions pre-socket, commits verified
  `200`/`201` receipts, records durable `unknown` (`lose_response: true`) on
  TCP drops / `5xx` / `409` across Root close+reopen, leaves Trust unmutated on
  `422`/`400`, and reconciles `unknown -> reconciled` only on a verified
  `GET /receipts/{key}` match (`trust_loopback_effect_bridge_commit_drop_reopen_reconcile_and_refusals`).
  (Persisted opt-in `http_idempotency.conflict_status` `409`/`422` was already
  merged in PR #295 `84c0af4d42`.)
- **Atomic engine preflight, HTTP/1 & portability hardening (24 December 2026)**:
  - Single-lock read-only engine preflight `RootStore::trust_preflight_effect_bridge`
    (`swarm-engine` → `NativeHttpService::preflight_trust_effect_bridge`) checks
    proof chain, `effect` Biba `I2` authority, `native_admission`, unused
    `event_id`, `role_separation`, `data_policy`, action state, engine
    `active(mandate)` freshness (removing localized display-string coupling),
    connector receipt presence/absence, and `unknown_reconcile_seconds` cooldown
    before any TCP socket.
  - Unified RFC 8941 `Idempotency-Key` parsing across inbound Trust admission
    and outbound loopback connector, strict rejection of malformed HTTP/1 header
    lines missing `:`, and verification of optional echoed `Idempotency-Key`
    response headers (classifying duplicates/mismatches as `OutcomeUnknown`).
  - Added end-to-end regression `trust_loopback_effect_bridge_preflight_guards_409_and_sync_failure`
    (zero-TCP-request preflight guards for role separation, `event_id` reuse,
    and reconcile cooldown; `409 -> unknown -> reconciled`; `TrustSyncFailedAfterRemote`
    retention; echoed header mismatch) and hardened `recipe.py check-portability`
    against hardcoded workstation/temp paths and `..` root escapes
    (`test_recipe_portability.py`, 5/5 tests).
- **H05-Geoffrey-Swarm-R1 hardening (25 December 2026)**: `commit_approved` and
  `commit_approved_at_revision` now execute `POST /effects` inside
  `RootStore::with_trust_effect_bridge_commit` (held shared `reserve_trust(false)`
  spanning PR #303's full preflight + auth-before-revision `expected_revision` +
  bounded TCP exchange, with cleanup/outcome preservation via
  `RefusedWithCleanup`/`CloseFailedAfterUse`). See
  [H05-GEOFFREY-SWARM-R1.md](H05-GEOFFREY-SWARM-R1.md) for evidence and the
  residual post-TCP window.
- **Persisted `http_egress` operator policy & Biba Admin UI (26 December 2026)**:
  - Pure module [`http_egress.rs`](../../../../rust/crates/swarm-engine/src/trust/http_egress.rs)
    persisted in `.swarm/trust-actions.json` (`enabled`, `allowed_loopback_ports`,
    `io_timeout_ms`, `require_idempotency_key_echo`, technical bounds exposed in
    `policy_bounds.http_egress`: max 64 ports, max 300,000 ms, `loopback_only: true`;
    omission preserves historical `ConfigDigest` hashes).
  - Enforced atomically before any TCP socket under held shared reservation by
    `RootStore::with_trust_effect_bridge_commit_for_port` and
    `RootStore::trust_preflight_effect_bridge_for_port`, and consumed directly
    by `TrustLoopbackEffectBridge::for_policy_peer` (fail-closed when omitted
    or disabled, zero hardcoded timeout, strict echoed `Idempotency-Key`
    enforcement when enabled).
  - Editable in Biba Administration (`web/trust-native.{html,js}`,
    `web/trust-workbench.js`, `locales/en.json` → `web/i18n-en.js`) and locked
    in `biba-http-idempotency.json` (6 steps).

Remote non-loopback internet egress remains explicitly unactivated pending a
dedicated TLS host allowlist, certificate pinning, and BLP egress contract.
