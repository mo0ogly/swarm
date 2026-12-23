# C07 — Private personal batch commitment

Internal source proposal, inactive. The [module](../../rust/crates/swarm-enrollment-authority/src/authenticated_startup/hybrid/commitment.rs) stays private. The [current path](AGENT-IDENTITY-CONTRACT.md) retains classical startup and the v1 personal journal. Never send the private body to `hybrid::grant_body`, which copies the body into the request.

## Proposed encoding

The protected caller supplies the 32-byte project, full hybrid journal public key, grant and positive grant generation, lot, non-genesis v2 head H0 with room for two increments and the verified active bootstrap at H0. Grant and lot must be nonblank and free of control characters. Strings are exact UTF-8 bytes. F prefixes each field with its big-endian u64 byte length. I encodes a big-endian i64. NUL is one zero byte. H0.digest is canonical hexadecimal text.

    D = SHA-512("swarm-personal-account-body-v1" || NUL || F(body))
    C = SHA-512("swarm-personal-batch-v1" || NUL ||
        F(current::PROTOCOL) || F(project) || F(authority.public_bytes()) ||
        F(grant) || I(generation) || F(lot) || I(H0.sequence) || F(H0.digest) ||
        F(encode_bootstrap(bootstrap)) ||
        F("revoke") || F(BOOTSTRAP_ID) || F("") ||
        F("enroll") || F(ACCOUNT_ID) || F(D))
    M = "swarm-personal-batch-signature-v1" || NUL || C

`Batch::commit` rejects a noncanonical account or a mismatch with the bootstrap installation, principal, human generation or Argon2id parameters. Grant generation is separate. Salt and verifier enter D via the original body. No second copy goes into the grant. Protect C and the originals. Never log these values.

`verify_commitment` requires Ed25519 **and** ML-DSA-65 over M under an independently pinned hybrid issuer key. The detached signature is a proposed contract without an established operational issuer. `verify_pair` also requires each frame's native v2 hybrid signatures. Only a verified bootstrap revocation at H0 yields H1. Account enrollment must extend H1 and its body must satisfy the detached signature. H2 is a prediction. On refusal only the outer label is suitable for diagnostics. Keep typed causes private.

## Transaction boundary

After a valid control, the source regression changes only `proof_commitment`, requires rejection of the detached signature, then checks that the originals yield H2 again without printing private digests.

No production caller uses this module. The reservation in `hybrid::Signer::propose` ends before the B2 transaction. Byte verification therefore guarantees neither freshness nor unspent authority. Before signing and at the point of effect, the future consumer must check the independent anchor, delegation and active parent. Serialize this check with the effect. Prior revocation of the parent alone, unresolved concurrent ordering or an unknown anchor must prevent the write.

On uncertain outcome, retain the intent and both original frames. Reconcile the head, exact batch and receipt under independent authority. At matching H2 observe without reissuing. At H0 require established absence of effect and current rights before atomic application. At H1 or on divergence stop for reconciliation. The source test covers pure readback only. It cannot establish this transaction, rollback resistance or PRE-02.

## Isolated module recipe

The [Linux private batch recipe](../../tools/verification/recipes/pq01-isolated-c07-commitment.json) selects only the library test `authenticated_startup::hybrid::commitment::tests::private_pair_binding_and_readback` by its exact name. It requires the named success, one pass, no failure and no ignored test. [Grant rotation](../../tools/verification/recipes/pq01-isolated-c07.json) remains independent.

Once compilation is authorized, admit the external Cargo target, cache and scratch directories on SWARM2, retain both host and volume reserves after output and verify the evidence with the recipe reader. The synthetic control and refusals cover in-memory bytes only. They do not establish parent authority at commit time, a SQLite transaction or live recovery.

The library test target embeds `tests/fixtures/paea_provisioning_request.json` in three provisioning tests at compile time. Keep it in the source inventory even when filtering to one test.

## Local parent reservation

The private `with_reserved_effect` contract requires a pinned classical parent journal, an independent expected head and a grant whose entire body is C (64 bytes). This experimental format leaves v1 grants unchanged. After checking both frames and detached hybrid approval, `with_active` reserves the journal for writing and checks the head, active grant, generation and C before passing H0, the originals and predicted H2 to a synchronous action. A competing writer must wait for release or receive a contention error.

The [targeted recipe](../../tools/verification/recipes/pq01-isolated-c07-reservation.json) uses two connections and a probe action. A stale head, another correctly signed batch and withdrawal prevent entry. Only an absent action proves this invocation never entered it. Keep the action and reservation outcomes separate even on late cancellation. No automatic replay or production caller. B2 still needs to check H0 and the bootstrap, establish external freshness and finish its write inside this scope. A local lock cannot order events across systems.

## pq01-isolated-c07-durable (Linux, `journal-test-fixtures`)

Two private WAL journals. The test writes the pair to the second under reservation of the first, cancels after the write, closes and confirms the same bytes twice after reopening. No reapplication. The fixture requires an admitted temporary directory. This does not establish cross-database atomicity, crash recovery, independent authority or installation.

For the C07 pair, `replace_active` checks inside the SQLite transaction that the revocation target is active and contains the exact approved bootstrap. A different commitment, even if signed, fails before insertion. This local check proves neither external freshness nor knowledge of the secret.

The fixture opens a dedicated enrollment parent. Its public key and project pair must differ from the business journal and optional Trust parent pins. The test retains the same valid file and rejects role overlap and a mismatched pin. Enrollment reserves its parent before the personal journal. The existing business path reserves the personal journal before Trust and business grants. Never nest a business call in the enrollment reservation. Actual startup must still supply independent pins and establish file separation outside the backup.

After reopening, `reconcile_terminal` verifies the originals and hybrid approval again, then compares the observed H2 with the witness commitment and head. Missing or divergent data never permits replay. The fixture uses synthetic witness values and does not prove independence.

In the fixture, the verifier supplies the observer pin and a 32-byte challenge. Both receipt signatures cover SHA-512 of challenge || C || I(H2.sequence) || F(H2.digest) under `swarm-personal-observed-v1` followed by NUL. Sharing either key component with the journal or approval signer refuses. Challenge freshness and observer privileges remain unproven in operation.

In the C07 fixture, `ObservationRequest::issue` obtains an OS challenge without fallback and retains the observer pin, C and H2. `finish` consumes it before verification, even on refusal. A new observation needs a new challenge without reapplying the batch. Pure comparison remains repeatable. This local guard does not cover process copies or memory rollback and has no live service caller.

The durable C07 test injects a single partial draw failure on its own thread after a valid observation. It requires the original random error, no request or challenge, and successful verification on a new issuance without reapplying the batch. Production uses only the OS. This does not simulate an actual OS outage.

## Recovering the private hybrid intent

This proposed internal format is separate from the v1 checkpoint. ASCII `swarm-personal-pending-v2` followed by NUL precedes three fields in order, revocation, enrollment and detached approval. Each field contains a big-endian u64 length followed by the original bytes. Encoding and readback both verify the pair and approval against independently supplied context and issuer. Reject truncation, invalid substitution and trailing bytes. Never log the private record.

The [targeted recipe](../../tools/verification/recipes/pq01-isolated-c07-intent.json) requires a positive control before refusals, one reserved write and, after late cancellation, private file readback and H2 confirmation on reopen. Computed H2 remains a prediction. Atomic checkpoint publication, independent receipt verification and CLI integration remain open. No automatic write retry.

## Read-only B2 confirmation

The private C07 reader `Batch::confirm_intent` checks the originals and approval before calling `confirm_current_pair` without requiring fixture features. The caller independently supplies an absolute path protected against substitution, authorities, project and H0. SQLite opens the existing WAL journal read-only, rejects a final symlink and may maintain WAL sidecars. One deferred snapshot checks history and the exact pair at H2. Writers retain immediate reservations. Read, cancellation and close errors never imply success or permit another write.

The [recipe](../../tools/verification/recipes/pq01-isolated-c07-confirm.json) uses a synthetic journal, verifies H2, rejects H0, altered approval, absent file, cancellation and symlink, then confirms H2 again. Local observation establishes neither independent freshness nor operational authority. The personal CLI remains on v1.

## Protected on-disk `pending-v2` checkpoint

The private helpers `Batch::persist_intent` and `Batch::recover_intent` (`commitment/pending_file.rs`) build on the existing `Documents` boundary (`0700` directory, cooperative lock, `0600` regular file, `O_NOFOLLOW`, atomic `NOREPLACE` creation, file and directory `fsync`) using the closed filename `personal-pending-v2.bin`, strictly separate from the v1 `personal-checkpoint.json`. `persist_intent` validates and encodes the intent before touching disk, refuses overwriting an existing file (`Exists`), and retains both the observed `Publication` phase and any independent `finish()` release failure so post-publication cleanup errors never report a durable file as absent. `recover_intent` performs a durable guarded read into zeroizing `PrivateBytes`, finishes the file reservation **before** opening the read-only SQLite WAL, and confirms H2 via `Batch::confirm_intent` without ever writing, signing or retrying automatically.

The [recipe](../../tools/verification/recipes/pq01-isolated-c07-pending-file.json) exercises atomic `0600` creation in a `0700` directory, refusal at H0 before application, repeatable H2 confirmation after late cancellation and reopen, mutation-free refusals (invalid signature, existing file, absent file, v1 JSON, altered byte, symlink, canceled file/journal contexts, injected `Write`, `Unlock`, `Write+Unlock` and `ReadClose` faults), redacted error formatting and clean recovery. No production caller, hybrid startup declaration, external freshness or operational authority is established by this increment.

## Hybrid authenticated v4 declaration

The closed `HybridAuthenticatedDocument` format (`schema_version = 4`, `swarm-enrollment-bootstrap::hybrid_authenticated`) is strictly separate from classical v3 (`AuthenticatedDocument`, preserved unchanged). It binds the existing v2 business control declaration, a dedicated enrollment-parent journal (`EnrollmentParentDeclaration`, 32-byte Ed25519 pin, distinct project, `grant_id`, `grant_generation`, v1 head) and the hybrid personal declaration (`HybridPersonalDeclaration`, two distinct full Ed25519+ML-DSA-65 pins validated through `AuthorityPin::parse` for the journal signer and detached C07 issuer, distinct project, 128-hex SHA3-512 v2 `bootstrap_head`, v2 WAL path and `pending-v2` directory). All six storage roots must be logically non-overlapping and physically distinct (`distinct_root` over held descriptors), and all three journal files are checked as `0600` regular files with `O_NOFOLLOW` by `load_hybrid_authenticated`.

At startup (`authenticated_startup::hybrid::declaration::load_hybrid_startup`), v4 selection is explicit with zero classical v3 fallback: the loader verifies the declaration SHA-256 pin, validates the v4 inputs, and binds two distinct protected seed files (`ed_seed_path`, `ml_seed_path`) against the full declared hybrid key via `protected_signer::load_hybrid` before any journal or lock is opened. Per-half key separation refuses any Ed25519 or ML-DSA-65 overlap between `personal.authority_public_key` and `personal.issuer_public_key` (`encode_hybrid_authenticated`, `HybridStartupInputs::from_document` and `Batch::checked_digest`), as well as any Ed25519 collision against the enrollment-parent or business keys (`HybridStartupInputs::from_document` and `provisioning::hybrid_v4::from_material`). The [recipe](../../tools/verification/recipes/pq01-isolated-c07-declaration.json) (normal test profile, no fixture features) checks the valid v4 control, strict v3/v4 cross-rejection, 32-byte key refusal (`HybridPin(Length)` propagated through `Error::contains_code`), duplicate issuer or shared key-half refusal, v1 64-hex or sequence-0 head refusal, colliding projects, overlapping or symlink-aliased roots, wrong declaration pin, mismatched or aliased seed paths, unknown/non-canonical fields and clean recovery. `PersonalLifecycle` and the personal CLI remain v1/v3; no service, provisioning integration or PRE-02 authority is activated.

## Isolated C07 hybrid enrollment coordinator

`HybridEnrollmentCoordinator` (`authenticated_startup::hybrid::coordinator`) composes `PreparedHybridStartup` (v4), the dedicated `EnrollmentParent`, the protected `Documents` store (`personal-pending-v2.bin`) and the retained existing-only v2 WAL handle `CurrentJournal` (`swarm-enrollment-state`, `O_NOFOLLOW`, no create or migration). `open` rejects any overlap between the enrollment parent pin and the business or optional Trust parent pin before touching storage, and explicitly closes already acquired handles on later failure while retaining cleanup causes. `enroll_once` validates the bootstrap, canonical account body and detached hybrid approval before signing or IO, atomically persists `personal-pending-v2.bin` and finishes the directory lock **before** entering the `EnrollmentParent` lock to call `CurrentJournal::replace_active`. `Progress { intent, journal }` keeps both effects separate (`JournalOutcome::NotAttempted` only when the parent reservation refused prior to child write, `JournalOutcome::Unknown` on any child write error, `JournalOutcome::Acknowledged(H2)` preserved even on late parent cancellation). `recover_committed` reads `personal-pending-v2.bin` durably and confirms H2 read-only without signing or replaying.

The [recipe](../../tools/verification/recipes/pq01-isolated-c07-coordinator.json) exercises the full isolated chain: v4 startup → open → pre-IO refusals (altered approval, mismatched bootstrap) → single enrollment to H2 → `Exists` refusal on second call → full reopen and repeatable H2 recovery → Trust pin overlap refusal → revoked parent refusal (`intent=Durable`, `journal=NotAttempted`, `recover_committed` refuses `Head`) → post-publish `Unlock` fault (`intent=Durable`, `journal=NotAttempted`) → explicit close. No CLI caller, `PersonalLifecycle` cutover or operational PRE-02 authority is activated.

## One-shot hybrid observer receipt verification

`HybridEnrollmentCoordinator::issue_observation` and `verify_observation` wire `ObservationRequest` and `Batch::reconcile_terminal` into the isolated coordinator without ever writing the WAL or replaying enrollment. `issue_observation` first rejects any observer sharing either its Ed25519 or ML-DSA-65 key half with the personal journal authority or detached approval issuer, durably reads `personal-pending-v2.bin` into zeroizing `PrivateBytes`, releases the directory lock **before** confirming H2 read-only on the WAL, and draws a 32-byte OS challenge with no fallback (`ObserverChallenge`, non-Clone, redacted `Debug`). `verify_observation` immediately rejects an already spent challenge (`Error::Spent`) with zero disk or SQLite IO, consumes the challenge on every attempt (including read, WAL or signature refusals), and verifies both Ed25519 and ML-DSA-65 observer signatures under `swarm-personal-observed-v1`.

The [recipe](../../tools/verification/recipes/pq01-isolated-c07-observer.json) exercises the valid control after full reopen, `Spent` refusal after success, Ed25519 and ML-DSA-65 bit-flip refusals with challenge consumption, stale challenge response refusal, shared Ed25519/ML-DSA-65 half refusal against both journal authority and issuer, refusal at H0 before application, injected OS entropy failure, and clean recovery on a fresh challenge without WAL writes. Physical observer independence and live read-only privileges remain open under PRE-02 r4.

## Hybrid v4 provisioning producer and service handoff

`provisioning::hybrid_v4` provides a strictly separate producer for the v4 hybrid authenticated declaration (`HybridRequest`, `prepare_hybrid`, `PreparedHybrid`, `HybridServiceArtifact`, `stage_declaration`) while leaving the existing v1/v3 path untouched. `prepare_hybrid` validates the request (`schema_version = 2`, 32-byte enrollment-parent key, independently supplied full hybrid `AuthorityPin` issuer, three distinct project contexts, `grant_generation <= expected_head.sequence`), performs one 128-byte OS entropy draw with no fallback (`business_key`, distinct `personal_ed_seed` / `personal_ml_seed`, installation `proof`), signs the v1 business frame and the v2 hybrid personal bootstrap frame (`current::sign_change` at genesis yielding 128-hex SHA3-512 H0), and builds the canonical six-root v4 declaration. `HybridServiceArtifact` carries only the two hybrid personal seeds, the v4 declaration and the two initial frames — never the operator business key or installation proof — and `decode_private` checks its independent SHA-256 pin in constant time (`ct_eq`) before parsing, then re-verifies the full hybrid public key, v2 H0 signature (preserving `state::Error::CurrentWire`) and bootstrap semantics (`enroll` on `personal::BOOTSTRAP_ID` matching `installation_digest`, `principal` and `generation`). `stage_declaration` enforces `canonical_root` first and rebases only the six storage paths onto a staging root.

The [recipe](../../tools/verification/recipes/pq01-isolated-c07-provisioning-v4.json) (normal test profile, no fixture features) exercises `prepare_hybrid` → operator-private package → `HybridServiceArtifact` (confirming absence of business key and proof) → `stage_declaration` → real loading through `load_hybrid_startup`, plus refusals (32-byte issuer, colliding projects, future grant generation, OS entropy fault, duplicate personal seeds, wrong artifact pin, tampered seed, trailing byte, relative stage root) and clean recovery. Production v4 installation and PRE-02 r4 remain open.
