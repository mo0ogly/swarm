# APEX — HTTP idempotency for Trust actions

[French inventory, decision and milestone register](../../../plans/actions-confiance/BIBA-HTTP-IDEMPOTENCY-APEX.md).

## Proposed contract and implementation boundary (22 December 2026)

The Trust HTTP route currently forwards the original JSON to the engine,
whose existing action digest binds the authenticated requester, current
mandate reference, destination/resource, currency, amount, beneficiary,
business key, selected connector and data context. Event replay also checks
its own fingerprint and authority. The corresponding simulated effect and
receipt are recorded in the Root, with a separate reconciliation operation.
The existing route does not consume `Idempotency-Key` in the examined source.

The [IETF HTTPAPI Internet-Draft -09](https://datatracker.ietf.org/doc/draft-ietf-httpapi-idempotency-key-header/09/)
is work in progress. The chosen adapter accepts a single optional quoted
header on `POST /api/v1/trust-actions?action=request`. Its decoded identifier
must equal the existing JSON `idempotency_key` byte for byte and use the
engine's existing name representation. Missing headers retain historical JSON
clients. Duplicate, malformed, incompatible or unsupported-operation headers
are HTTP 400. The engine's conflict status remains HTTP 409. Original JSON
bytes are passed unchanged. The engine continues to verify authority, policy,
mandate and agreement, and to own event replay and durable business state.
`commit` and `reconcile` continue with their protected action and event IDs.
No additional key expiry is introduced. This bounded adapter does not provide
full draft conformance or establish a real external connector's behavior.

The candidate module and protected handler regression are new dedicated
sources. The integration patch is separate because the existing Trust service
and bilingual guides have unrelated dirty changes. Swarm 00 owns integration.
The test uses isolated Roots on the admitted external volume and the simulated
ledger; it sends no remote HTTP requests. It includes a body-only historical
caller, equivalent retries, mismatching keys, amounts and destinations,
session/identity checks, protected approval, uncertain simulated response,
reopening, reconciliation and a second independent Root.

The candidate is uncompiled. The external volume is read-only in this
producer's context. See the French register for the exact mount observation,
remaining storage prerequisites, verification command and status. No build,
installation, independent acceptance or real effect is established.

## Review, fixes, wiring and verified SWARM2 recipe (23 December 2026)

Following Fabrice's explicit request to review, improve, fix and finish the
idempotency slice:

- Fixed unconditional `.keep()` tempdir leak in `trust_http_idempotency.rs` so
  both isolated Roots are cleaned on pass and retained only on failure.
- Tightened refusal assertions to verify exact `failure.code`, `HttpReply.failure`
  and `Error::source()` preservation on JSON decode errors, non-leakage of
  rejected header values (`http-intent-2`, `p=1`), 101-byte / lone-quote /
  missing-key cases, `GET` and `POST reconcile` rejections, and a fresh
  `event_id` retry of `commit` in `unknown` state (`ledger.len() == 1`).
- Added 3 pure unit tests in `idempotency.rs` covering legacy no-header calls,
  1/100-byte identifier bounds, and all refusal/JSON/non-UTF-8/HEAD branches.
- Wired `mod idempotency;` and `idempotency::validate(r, op)?;` into
  `rust/crates/swarm-web/src/service/trust.rs` and updated FR/EN Trust guides,
  preserving all unrelated dirty hunks.
- Executed and verified the two-step permanent recipe on `SWARM2` (`rw`, ext4,
  UUID `569185ea-9043-4407-a987-83c4bb83ac22`): evidence bundle
  `/run/media/fpizzi/SWARM2/swarm-evidence/biba-http-idempotency-20261223T1308Z`,
  `recipe.py verify` = `VERIFIED` / `PASS` (`3 passed; 0 failed` unit tests +
  `1 passed; 0 failed` protected HTTP integration/reconciliation test, zero
  residual `trust-http-*` directories).

Status: H1–H4 **PASS** on the verified SWARM2 recipe; H5 **PARTIAL** (independent
separate-context review, Fabrice acceptance, local delivery/Git integration and
external Obsidian log update remain open). See the French register for exact
SHA-256 hashes and command details.

## Independent review fixes and renewed SWARM2 recipe (23 December 2026)

An independent read-only review (`fe20255c-5f08-4907-b0f4-fdb39daf2a67`) found no
defects in production code (`idempotency.rs` and `trust.rs` wiring) and requested
changes on M1 (workstation-hardcoded SWARM2 mount/UUID/reserve in the default
crate integration test), m1 (stale guide status wording), m2 (mutable APEX plans
in recipe `inputs`), m3 (residual directory check path), and O1 (`trust_actions`
rustdoc). All items were fixed:

- Switched `trust_http_idempotency.rs` to `swarm_engine::fixture_area()` and
  RAII `TempDir` (portable across hosts while resolving to `/run/media/fpizzi/SWARM2/tmp`
  on this workstation; external volume admission remains centralized in
  `recipe.py` / `build_entry.py`).
- Updated `trust_actions` rustdoc and FR/EN Trust guides, and removed mutable
  APEX milestone plans from `biba-http-idempotency.json` `inputs`.
- Re-ran and verified the permanent recipe on `SWARM2`:
  `/run/media/fpizzi/SWARM2/swarm-evidence/biba-http-idempotency-20261223T1325Z`,
  `recipe.py verify` = `VERIFIED` / `PASS` (`3 passed; 0 failed` unit tests +
  `1 passed; 0 failed` integration test; zero residual `trust-http-*` directories
  in `/run/media/fpizzi/SWARM2/tmp` and `runner-tmp`).

Independent re-review (`fe20255c-5f08-4907-b0f4-fdb39daf2a67`) returned **`approve`**
on the final verified hashes (M1, m1–m3, O1 resolved; external SWARM2 receipt
verified by `recipe.py verify` outside the reviewer's read-only sandbox).
Merged into `origin/main` via PR [#293](https://github.com/mo0ogly/swarm/pull/293)
at commit **`89e6edc87648397999aea2588507b336345e7440`** (after aligning
`biba-http-idempotency.json` to `main` recipe conventions in `ed42803d19`), with
`CI/install` (8m 55s) and `CI/checks` (39m 16s) passing in run
[`51334215646`](https://github.com/mo0ogly/swarm/actions/runs/51334215646) and
direct `main`-base SWARM2 recipe proof
`/run/media/fpizzi/SWARM2/swarm-evidence/biba-http-idempotency-pr293-20261223T1343Z`
(`VERIFIED`/`PASS`, `result.json` SHA-256 `78009def…`). Obsidian reports updated
in `Swarm.md` and `BIBA — Validation dans Swarm.md`. Local prebuilt server
(`dev.513`) was not rebuilt or restarted.
