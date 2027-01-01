# SWARM-AUTHORITY-JOURNAL-HYBRID-R1 — Mandatory Hybrid `Ed25519 + ML-DSA-65` Account, Group, and API Key Journal in `swarm-authority`

French version: [SWARM-AUTHORITY-JOURNAL-HYBRID-R1.md (FR)](../../../plans/actions-confiance/SWARM-AUTHORITY-JOURNAL-HYBRID-R1.md).

## Context and decision

Corrected 28 December 2026 decision (`AGENTS.md`): across Swarm Rust, every signature requires **both Ed25519 AND ML-DSA-65 over the exact same bytes**, with identical domain separation, verifying both signatures before any effect, and refusing any missing, invalid, or different-bytes component without fallback or negotiation, while preserving existing keys, data, and databases.

Previously, `swarm-authority` already signed HTTP cockpit assertions using mandatory hybrid signatures (`assertion.rs`), but its own SQLite journal for accounts, groups, and personal API keys (`accounts.rs`, `keys.rs`) only exposed `Accounts::open` using classical Ed25519 (`Journal::open` + `sign_change`, 32-byte key / 64-byte signature).

## Architecture implemented

```mermaid
flowchart LR
    OP["Accounts::open_paired<br/>(HybridSigningKey · 1984 B key = 32 Ed25519 + 1952 ML-DSA-65)"]
    J["Journal::open_paired<br/>(verifies full history under Ed25519 AND ML-DSA-65)"]
    W["sign_journal_change<br/>(accounts, passwords, profiles, groups, API keys -> sign_change_paired 3373 B)"]
    R["Zero-mutation refusal<br/>(32 B classical DB, forged key/half, Ed25519-only, ML-DSA-only, 1-bit flip, splice)"]
    L["Accounts::open (legacy)<br/>(preserves existing accounts.sqlite without bridging to paired)"]

    OP --> J --> W
    J -->|Classical / tampered DB| R
    L -. "No bridge / no negotiation" .- OP
```

## Contracts modified

- **`rust/crates/swarm-authority/src/accounts.rs`**:
  - Explicit sealed signing mode (`AccountKey::{LegacyClassical, HybridPaired}`) with zero silent conversion or fallback between modes.
  - Added `Accounts::open_paired(ctx, path, key: swarm_hybrid_signature::SigningKey, project, installation)` backed by `Journal::open_paired` (full 1984-byte hybrid public key).
  - Added `Accounts::is_paired(&self) -> bool`.
  - Routed all 7 journal writes in `accounts.rs` (account create, password rotation, profile update, disable, group create/update/rename/delete) through `sign_journal_change` (`sign_change_paired` when paired).
  - Preserved legacy `Accounts::open` intact for non-destructive compatibility with existing `accounts.sqlite` databases.
- **`rust/crates/swarm-authority/src/keys.rs`**:
  - Routed both personal API key writes (`create_key`, `revoke_key`) through `sign_journal_change` so every API key enrolled or revoked on a paired registry carries a mandatory `Ed25519 + ML-DSA-65` signature.

## Requirements matrix

| ID | Requirement | Coverage |
| --- | --- | --- |
| `AJH-01` | Full lifecycle for accounts, password rotation, profiles, groups (effective roles, rename, delete), API keys (`create_key`, `resolve_key`, `revoke_key`), sessions, and reopen persistence on `Accounts::open_paired` (`is_paired() == true`) | `accounts_hybrid::paired_accounts_groups_api_keys_and_sessions_persist_under_mandatory_hybrid` |
| `AJH-02` | Cross-mode refusal without mutation: `Accounts::open_paired` refuses a 32 B classical DB (`context`), `Accounts::open` refuses a 1984 B paired DB (`context`), and wrong or single-half forged keys refuse (`context`) | `accounts_hybrid::cross_mode_and_degraded_hybrid_signatures_refuse_without_mutation` |
| `AJH-03` | Zero-mutation refusal on the paired journal of classical, Ed25519-only (64 B), ML-DSA-only (3309 B), 1-bit flipped either half, cross-body spliced halves, and single-half key-forger proposals | `accounts_hybrid::cross_mode_and_degraded_hybrid_signatures_refuse_without_mutation` |
| `AJH-04` | Non-regression of existing `accounts` and `sessions` suites | `accounts`, `sessions` |

## Portable recipe and explicit limits

- Recipe: `tools/verification/recipes/pq-authority-journal-hybrid-r1.json`.
- Limits: this slice equips `swarm-authority::accounts::Accounts` with a mandatory `Ed25519 + ML-DSA-65` journal without breaking or forcibly migrating live `accounts.sqlite` installations; wiring the daemon CLI (`swarm-authority prepare/init/serve`) and hybrid installation declaration remains a separate follow-up preserving existing keys and data. `ml-dsa = "=0.1.2"` has not undergone an independent third-party cryptographic audit; requiring Ed25519 simultaneously bounds that exposure.
