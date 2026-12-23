# APEX — Technical qualification `REDDIT-SWARM-QUALIF R1` (6 scenarios)

[French matrix and detailed register](../../../plans/actions-confiance/REDDIT-SWARM-QUALIF-R1-APEX.md).

## Scope (23 December 2026)

Deterministic isolated Rust qualification suite
([`reddit_r1_qualification.rs`](../../../../rust/crates/swarm-web/tests/reddit_r1_qualification.rs))
and portable permanent recipe
([`reddit-swarm-qualif-r1.json`](../../../../tools/verification/recipes/reddit-swarm-qualif-r1.json))
covering all six arbitrated `REDDIT-SWARM-QUALIF R1` scenarios (`H01b`, `P1-07`,
`H05`, `H06/D01`, `P0-02/H04`, and `COUVERTURE`) on isolated Roots under
`swarm_engine::fixture_area()` with local simulated ledger and loopback HTTP/1.
Explicit limits retained: no OS power-loss crash, no live external provider,
and no inferred multimedia or independent acceptance claims.
