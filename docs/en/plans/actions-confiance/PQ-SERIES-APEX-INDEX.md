# APEX Index — PQ Series (Swarm Post-Quantum Migration)

December 23, 2026 · [Français](../../../plans/actions-confiance/PQ-SERIE-APEX-INDEX.md) · [APEX Queue](../../APEX-QUEUE.md) · [APEX Method](../../../../.claude/skills/apex/SKILL.md)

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

## 2. The 6 Threads of the PQ Series

Recorded in `active_work.continuity_recovery.pq_apex.threads_at_decision` of
[REPRISE-SUPERVISION-20261115.json](../../../plans/actions-confiance/reprises-veille-x-20261108/REPRISE-SUPERVISION-20261115.json):

| Slice | Title and Codex thread | APEX status | Scope, branches and source references |
| --- | --- | --- | --- |
| **PQ 01** | **Identity, mandate and delegation** (`01a266d1-ee1d-7930-9a20-4903c6225d27`) | `acknowledged` | `C01/C07/C11`, `PRE-02` (isolated C01/C11 r3 bench validated Dec 14, VM bench r4 reported Dec 16, production open), `B2/C07` wiring (`claude/operator-correction-receipt` branch, `docs/PQ01-C07-ENGAGEMENT.md` on that branch), Python Desktop readers/continuity chain ([PQ01-READBACK.md](../../../../tools/verification/PQ01-READBACK.md), recipes [pq01-desktop-readers.json](../../../../tools/verification/recipes/pq01-desktop-readers.json), [pq01-desktop-measure.json](../../../../tools/verification/recipes/pq01-desktop-measure.json), [pq01-desktop-generation.json](../../../../tools/verification/recipes/pq01-desktop-generation.json)) and graph check case ([boucles-graphe.md](../../../../.claude/skills/reprise-mandat/references/boucles-graphe.md)). |
| **PQ 02** | **Provenance and integrity** (`01a266d1-f540-7323-b127-9e675cf08ab9`) | `pending_next_assignment` | Independent review of the complete **BF25** candidate (SHA3-512 / Native 4 / admission v2 migration; PR #283 tracked through Dec 22 in [PLAN-HARNAIS-RUST-PQ-20261214.md](../../../recherche/PLAN-HARNAIS-RUST-PQ-20261214.md), awaiting independent non-restorable custody and verified CLI destination), PR #282 provenance tracking (`active_work.pq02_provenance_282`), branches `codex/pq02-lite-rust` and `origin/codex/pq02-swarm-lite-native`, `SR1/SR2` and definition-package contracts. |
| **PQ 03** | **Confidentiality and memory** (`01a266d1-fc23-7f92-8a86-8b6262c06da6`) | `pending_next_assignment` | Documentary handbacks `PQ03-N2/N3/N4` integrated; **PQ03-C1** (`C1a` `AdmissionBinding` codec source-reviewed, `C1b` send replay / BF25 binding / Native 4) in [SHA256-IDENTITE-CADRAGE-R1-20261209.md](../../../plans/actions-confiance/SHA256-IDENTITE-CADRAGE-R1-20261209.md); document encryption and ephemeral keys (`PQ-P4/P5`). |
| **PQ 04** | **Exact agreement and control…** (`01a266d2-00e0-7d11-b566-8806bd2ab7e5`) | `pending_next_assignment` | **BF-25 / D** decision for CLI `stdout` and HTTP (“Withdrawal after D” — halt controllable remainder under revoked grant, documentary target in [SHA256-IDENTITE-CADRAGE-R1-20261209.md](../../../plans/actions-confiance/SHA256-IDENTITE-CADRAGE-R1-20261209.md)), receiver ordering, in-memory sealed actions, packs and Git object format. |
| **PQ 05** | **Replays and resumptions** (`01a266d2-0829-7720-9e3a-21c10c5422d6`) | `pending_next_assignment` | Post-restoration protocol **REC-01 to REC-14** (`C05/C11`, 14/14 variants documented and reviewed, 0 executed), `S0` boundary, observer mandates (`O-R`, etc.) in [SHA256-IDENTITE-CADRAGE-R1-20261209.md](../../../plans/actions-confiance/SHA256-IDENTITE-CADRAGE-R1-20261209.md); native receipts `SR1/SR2` and completion journals. |
| **PQ 06** | **Confinement, traces and…** (`01a266d2-0f71-7132-a28f-f7a059353079`) | `pending_next_assignment` | Counter-review of `REC-01…14` and `C05/C11` mandates, `BF-25 / PQ-P1 / PQ-P7` handback in [SHA256-IDENTITE-CADRAGE-R1-20261209.md](../../../plans/actions-confiance/SHA256-IDENTITE-CADRAGE-R1-20261209.md), authority audit chain and local/public anchors. |

## 3. Cross-Cutting PQ APEX Plans and Increments

1. **APEX H-PQ (r2 / r3 — December 14, 2026)** — [PLAN-HARNAIS-RUST-PQ-20261214.md](../../../recherche/PLAN-HARNAIS-RUST-PQ-20261214.md)  
   Rust post-quantum programming harness (`HP0.1`–`HP0.5`): evidence
   reconciliation without restarting Cargo and **B2** receipt (enrollment
   journal SQLite core, 14/14 SQLite cases + 5/5 harness regressions + Swarm 00
   independent readback `HP0.5`).
2. **Cross-cutting APEX — Per-usage SHA migration decisions (December 22–23, 2026)** — [SHA256-IDENTITE-CADRAGE-R1-20261209.md](../../../plans/actions-confiance/SHA256-IDENTITE-CADRAGE-R1-20261209.md)  
   Decision register across **21 contracts** complementing `ID-HASH-01` and
   `H1–H8`, with first prepared increment **SR2 r1 / r2** (dual native receipt
   reader `SR1/SR2`, private patch and archive reviewed by Swarm 00, runtime
   qualification pending).
3. **Cross-cutting PQ milestones**:
   - `PQ-P1` through `PQ-P7` (`PQ-P7` covers SHA-256 dependency removal and is
     distinct from historical `P7`, which was removed from active scope).
   - `PQ-SITE-01/02` (signed procedure custody and rotation with a withdrawal
     source independent of restoration).
   - Historical BIBA/BLP/PQ log: [DAT-BIBA-BLP-execution-20261122.md](../../../recherche/biba-blp-swarm-20261119/DAT-BIBA-BLP-execution-20261122.md).

## 4. Notable PQ Series Git Branches (as of December 23, 2026)

- `claude/operator-correction-receipt` — `PQ01 B2/C07` work and `pq01-isolated-*` recipes (including `docs/PQ01-C07-ENGAGEMENT.md`).
- `codex/bf25-qualification-r2` (and `codex/bf25-*` series) — BF25 qualification increments tied to `PQ02` / PR #283.
- `codex/pq02-lite-rust` and `origin/codex/pq02-swarm-lite-native` — Swarm-Lite work tied to `PQ02`.
