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
- Extended 4-step permanent recipe
  [`biba-http-idempotency.json`](../../../../tools/verification/recipes/biba-http-idempotency.json).

Production internet egress, Admin-persisted TTL/allowlist/TLS policies, and any
opt-in `422` mode on `POST /api/v1/trust-actions?action=request` remain
explicitly unactivated pending a dedicated operator mandate.
