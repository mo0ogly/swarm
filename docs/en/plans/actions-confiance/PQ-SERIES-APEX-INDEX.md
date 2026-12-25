# APEX Index — PQ Series (Swarm Post-Quantum Migration)

December 25, 2026 · [Français](../../../plans/actions-confiance/PQ-SERIE-APEX-INDEX.md) · [APEX Queue](../../APEX-QUEUE.md) · [APEX Method](../../../../.claude/skills/apex/SKILL.md)

Read-only navigation index so other Swarm discussions can quickly locate the
canonical plans, rules, threads, branches and documents of the **PQ series**.
This index grants no execution authority, wakes no thread and requalifies no
evidence: before acting, re-read the source plan, the supervision registry and
the actual Git state.

> **Numbering note:** the series has **6 threads (`PQ 01` through `PQ 06`)**.
> There is no `PQ 07` or `PQ 08` thread. The `PQ 0/8` counter used in tracking
> logs refers to the **8 global qualification criteria `C1–C8`** defined in
> [SHA256-IDENTITE-CADRAGE-R1-20261209.md](../../../plans/actions-confiance/SHA256-IDENTITE-CADRAGE-R1-20261209.md).

## 1. APEX Framework Rule for All PQ Work

- **Fabrice’s decision (December 15, 2026)**, message `01a27a35-cfab-7250-a307-b430f43ed66f`:
  every current and future PQ thread applies the APEX skill itself
  ([SKILL.md](../../../../.claude/skills/apex/SKILL.md)) for every assignment and
  resumption. **Swarm 00** (`01a1b540-a5ad-76c2-b0e5-ac4187f04fd4`) supervises,
  verifies handoffs and maintains shared tracking.
- **Canonical entry points to read first:**
  - [PLAN-HARNAIS-RUST-PQ-20261214.md](../../../recherche/PLAN-HARNAIS-RUST-PQ-20261214.md) — “APEX pour tous les lots PQ” rule, `PQ01`, `APEX H-PQ`, `C07` and `BF25 / PQ02` logs.
  - [REPRISE-SUPERVISION-20261115.json](../../../plans/actions-confiance/reprises-veille-x-20261108/REPRISE-SUPERVISION-20261115.json) — `active_work.continuity_recovery.pq_apex` and `pq01_*`, `pq02_*`, `pq03_*`, `pq04_*`, `pq05_*`, `bf25_*` entries.
  - [SUPERVISION-SWARM00-20261215.md](../../../plans/actions-confiance/reprises-veille-x-20261108/SUPERVISION-SWARM00-20261215.md) — active Swarm 00 supervision instructions.
  - [SHA256-IDENTITE-CADRAGE-R1-20261209.md](../../../plans/actions-confiance/SHA256-IDENTITE-CADRAGE-R1-20261209.md) — `ID-HASH-01` framing, `BF25`, `PQ03-C1`, `C05/C11` and **cross-cutting SHA / SR2 APEX**.
  - [ED25519-HYBRID-INVENTAIRE-R1-20261212.md](../../../plans/actions-confiance/ED25519-HYBRID-INVENTAIRE-R1-20261212.md) — Ed25519-only inventory and hybrid slices `H1–H8`.

## 2. The 6 Threads of the PQ Series — Technical Status Merged to `main` (December 25, 2026)

All evidence below covers **isolated synthetic fixtures** verified on `SWARM2`, independently code-reviewed (`approve`), and green in GitHub Actions CI. Classical v1/v3 paths and primary `SR1` writers remain intact; no local binary installation or external third-party governance attestation (`PRE-01..PRE-08`) is claimed.

| Slice | Title and Codex thread | Technical status on `main` | Merged scope, PR, SHA and recipe references |
| --- | --- | --- | --- |
| **PQ 01** | **Identity, mandate and delegation** (`01a266d1-ee1d-7930-9a20-4903c6225d27`) | `Merged to main (PR #297 & #304)` | **Isolated hybrid v4 chain + 7 explicit CLI v4 commands** (`hybrid-service-{install,resume,reconcile}` + `hybrid-personal-{enroll,observe,recover,resume}`; `personal-confirm-v2` outside this count): [PR #297](https://github.com/mo0ogly/swarm/pull/297) (`5dce6fd9e8`, `personal-pending-v2.bin`, v4 declaration/loader, `CurrentJournal`, `HybridEnrollmentCoordinator` + H0 `resume_pending`, `ObserverChallenge`, `HybridServiceArtifact`, `.paea-stage-v4` disk installer, `hybrid-service-{install,resume,reconcile}` and `hybrid-personal-{recover,resume}`) and [PR #304](https://github.com/mo0ogly/swarm/pull/304) (`c779067712`, `hybrid-personal-{enroll,observe}`, `approve`, CI green). Recipe `pq01-isolated-c07-cli-v4` re-qualified on integrated `main` `d3dfa703` (`r4` `a7cf19af…`, 0 input drift; candidate `r3` `bf11fd98…`). Classical v1/v3 unchanged; historical Draft PR #296 preserved. |
| **PQ 02** | **Provenance and integrity** (`01a266d1-f540-7323-b127-9e675cf08ab9`) | `SR2 reader + writers merged to main (PR #301 & #302)` | **Dual `SR1`/`SR2` SHA3-512 reader** ([PR #301](https://github.com/mo0ogly/swarm/pull/301), `f0198c6a7a`, `VERIFIED_DEFAULT_NATIVE_PROFILE` `e6dbbf08…`, 4/4 unit + 94/94 CLI/HTTP `70786955…`) and **`SR2` writers + BF25 `custody::stage` companion activation** ([PR #302](https://github.com/mo0ogly/swarm/pull/302), `d257e726a1`, recipe `native-receipt-sr2-writers` re-qualified on integrated `main` `d3dfa703` `r5` `3e5fed08…` with 0 input drift and candidate `r4` `8d35d287…`, 6/6 `native_receipt` + 1/1 `custody`, legacy `SR1` readback and primary `SR1` writers preserved). |
| **PQ 03** | **Confidentiality and memory** (`01a266d1-fc23-7f92-8a86-8b6262c06da6`) | `Pure contract merged to main (PR #305)` | **`swarm_protection_contract::output_disclosure`** ([PR #305](https://github.com/mo0ogly/swarm/pull/305), `11c66068df`): fail-closed 7-surface O-D matrix (`ProviderCli`, `ProviderHttp`, `CliReturn`, `WebResponse`, `HistoryDialogue`, `UserDiagnostics`, `InternalTraces`), revision/freshness, canonical destinations, Bell-LaPadula dominance, universal secret/revoked/private-prompt exclusions; recipe `pq03-preparation-outputs` (`r2` `7d00e3c4…`, `r3` `6aedc134…`), `docs/en/PQ03-PQ04-CONTRATS.md`, 2-pass `approve`, 3/3 CI green. |
| **PQ 04** | **Exact agreement and control…** (`01a266d2-00e0-7d11-b566-8806bd2ab7e5`) | `Pure contract merged to main (PR #305)` | **`swarm_protection_contract::effect_ordering`** ([PR #305](https://github.com/mo0ogly/swarm/pull/305), `11c66068df`): `AgreementBinding`, `evaluate_commitment_order` (withdrawal before start vs after confirmed commit vs mandatory unknown for started unconfirmed writes), `reconcile_independent_effect` (full E1 ledger validation, substitution/out-of-window/duplicate/incomplete detection); recipe `pq04-e1-ordering` (`r2` `7cf702a2…`, `r3` `dc1706a7…`), 2-pass `approve`, 3/3 CI green. |
| **PQ 05** | **Replays and resumptions** (`01a266d2-0829-7720-9e3a-21c10c5422d6`) | `REC-01..14 protocol merged to main (PR #306)` | **`swarm_protection_contract::restoration_protocol`** ([PR #306](https://github.com/mo0ogly/swarm/pull/306), `ab52109f6a`): executable post-restoration protocol `REC-01..REC-14` with isolated `REC-03a` and `REC-04a..d`, observed safety failures taking precedence over `Unknown`, three independent conclusions (`suspension_verified`, `effect_known`, `recovery_verified`); recipe `pq05-restoration-rec-14` `r2` (`20285bb0…`, **14/14** `rec_01..rec_14`), `docs/en/PQ05-PQ06-CONTRATS.md`, 2-pass `approve`, 3/3 CI green. |
| **PQ 06** | **Confinement, traces and…** (`01a266d2-0f71-7132-a28f-f7a059353079`) | `Trace conservation merged to main (PR #306)` | **`swarm_protection_contract::trace_conservation`** ([PR #306](https://github.com/mo0ogly/swarm/pull/306), `ab52109f6a`): 3-level proof model (`ActorIntent`, `TransportEvent`, `ReceiverEffect`), domain-separated (`SWARM-PQ06-TRACE-V1\0`) SHA3-512 hash-chain gap/reordering/substitution verification, missing/late receipt reconciliation without replay, `PRE-07` role separation (6 pairs + indirect overlap); recipe `pq06-trace-conservation` `r2` (`5ac3a0f9…`, **3/3**), 2-pass `approve`, 3/3 CI green. |

## 3. Cross-Cutting PQ APEX Plans and Increments

1. **APEX H-PQ (r2 / r3 — December 14, 2026)** — [PLAN-HARNAIS-RUST-PQ-20261214.md](../../../recherche/PLAN-HARNAIS-RUST-PQ-20261214.md)
   Rust post-quantum programming harness (`HP0.1`–`HP0.5`) and **B2** enrollment journal SQLite core.
2. **Cross-cutting SHA / SR2 APEX (December 22–25, 2026)** — [SHA256-IDENTITE-CADRAGE-R1-20261209.md](../../../plans/actions-confiance/SHA256-IDENTITE-CADRAGE-R1-20261209.md)
   Dual `SR1`/`SR2` SHA3-512 reader ([PR #301](https://github.com/mo0ogly/swarm/pull/301), `f0198c6a7a`) and `SR2` writers + BF25 `custody::stage` companion ([PR #302](https://github.com/mo0ogly/swarm/pull/302), `d257e726a1`) merged to `main`; primary `SR1` writers kept intact for full compatibility with existing verification recipes.
3. **Cross-cutting PQ milestones**: `PQ-P1` through `PQ-P7`, `PQ-SITE-01/02`, and historical log [DAT-BIBA-BLP-execution-20261122.md](../../../recherche/biba-blp-swarm-20261119/DAT-BIBA-BLP-execution-20261122.md).

## 4. Notable PQ Series Git Branches

- `pq01/c07-hybrid-v4-main`, `pq/pq01-hybrid-personal-cli-main`, `pq/sr2-native-receipt-reader-main`, `pq/sr2-native-receipt-writers-main`, `pq/pq03-pq04-contracts-main`, `pq/pq05-pq06-contracts-main` — all merged into `main` (PRs #297, #301, #302, #304, #305, #306).
- `claude/operator-correction-receipt` (historical Draft PR #296), `codex/bf25-qualification-r2`, `codex/pq02-lite-rust`, `origin/codex/pq02-swarm-lite-native`.
