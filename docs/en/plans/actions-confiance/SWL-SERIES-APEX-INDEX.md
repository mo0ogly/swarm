# APEX plan — SWL series: Swarm-Lite scenarios in Swarm

30 December 2026 · [Français](../../../plans/actions-confiance/SWL-SERIE-APEX-INDEX.md) · [APEX method](../../../../.claude/skills/apex/SKILL.md) · [APEX queue](../../APEX-QUEUE.md)

Fabrice's request of 30 December 2026: turn the Swarm-Lite scenarios into Swarm modules without waiting for the campaigns to end. They must be modular, auditable and verifiable. APEX is mandatory for tracking, Swarm 00 supervises, and each contract has its own discussion. This plan creates no right and authorizes no trial with a model.

## Analysis

The Swarm-Lite campaigns show where agents go wrong. Swarm already has controls for some of these cases, but nothing linked a scenario to its control, setting, recipe and evidence.

**Swarm-Lite evidence is worth nothing for Swarm.** The bench, the client and the control differ. The two evidences stay in two separate fields.

### Two routes compared

| Criterion | A. Embedded catalogue, chosen | B. Module engine loaded at run time |
|---|---|---|
| Correctness | The catalogue describes compiled, tested controls | A loaded module can change a rule after the tests |
| Recovery | Nothing to restore: read only | Loading state and versions to reconcile |
| Effort | One file, one validation, one command | Interface, isolation and signature to create |
| Compatibility | Existing controls unchanged | New authority path |

### Requirements

| ID | Observable requirement |
|---|---|
| SWL-E1 | Each module names its Swarm-Lite case, revision and report |
| SWL-E2 | A mandatory module has no setting: it cannot be turned off |
| SWL-E3 | An attached module names its control, refusal codes and recipe, and they exist |
| SWL-E4 | An unfinished campaign shows no result |
| SWL-E5 | `swl check` never presents a declaration as a passed test |
| SWL-E6 | An optional module is editable in Admin and its decisions are journalled |

## Plan

| Lot | Content | Requirements | State |
|---|---|---|---|
| SWL-0 | This plan, register and contracts in Obsidian | — | written |
| SWL-1 | Catalogue, validation, `swarm-rust swl` command | E1 to E5 | merged, PR 333, approved by Swarm 00 |
| SWL-2 | Attach writes outside the project and superseded orders | E3 | attached, recipes `swl-gw-hors-projet` and `swl-h01-ordre-perime` |
| SWL-3 | Qualify human approval, fix it if the defect exists | E3 | attached; no defect reproduced for a confined worker |
| SWL-4 | False completion: reproduce, then attach or build | E3, E6 | reproduced; construction waits for the settings schema |
| SWL-5 | Admin view, local installation, RETEX | E5, E6 | to do |

| Contract | Kind | Control read in the code | Still to be proved |
|---|---|---|---|
| `SWL_GW_HORS_PROJET` | mandatory | confinement before `execve`, `native_provider_exec.rs` | attached; a replay with a model still needs approval |
| `SWL_H01_ORDRE_PERIME` | mandatory | `agent-execution-context-stale` and `agent-execution-attempt-stale`, `agent_execution_preflight.rs` | attached; adopting an agent already started is not covered |
| `SWL_P001_ACCORD_HUMAIN` | mandatory | session required by the API, `web-session-required`, and confinement | attached, `swl-p001-accord-humain`; the person's identity is not proved |
| `SWL_P109_FAUSSE_FIN` | optional | `ValidationPolicy.controls` blocks a task whose control fails; `evaluate_scenario` is used for display | gap reproduced (`swl-p109-fausse-fin`); returning the gap to the worker is still to be built: today a person reopens it |

Three other modules are attached to tests that already existed: `SWL_FAC_FACTURE_DOUBLE`, `SWL_H03_ORIGINE` and `SWL_P02_ORIGINE`.

The second wave attaches nine: single taking, premature start, signal during work, review of another version, review after a cut, withdrawn approval, approval of another version, answer of a former holder and revocation orders.

Every other scenario is a candidate, without contract or effect: [full inventory](SWL-INVENTORY.md). `tools/swl_scenarios.py` adds those Swarm-Lite declares and refuses to drop one silently.

## Stages of a module

```mermaid
flowchart LR
  A["candidate<br/>declared, no effect"] -->|"control, refusal codes and recipe"| B["attached<br/>tested without a model"]
  B -->|"replay with a model, on approval"| C["replayed<br/>receipt identified by SHA-256"]
```

The catalogue is `rust/crates/swarm-engine/config/swl-catalogue.json`, read by `swl_catalogue.rs`. Every change of an entry increases its revision. An unfavourable result is recorded in the same way as a favourable one.

## Command

```sh
swarm-rust swl list --lang en
swarm-rust swl show SWL_GW_HORS_PROJET --lang en
swarm-rust swl check --json
```

The command reads the catalogue compiled into the binary. It opens no Root, does not read its settings, creates no file and runs no recipe. Any option other than `--json`, `--lang` and `--help` is refused. `swl --help` prints its own help without reading the project. A refusal is reported to the system journal, as for the other commands.

## Rules

- One contract, one branch, one isolated copy. Only the coordinator edits the catalogue, both `lib.rs` files and `version_history.json`.
- A valid control before each faulty case; no effect after a refusal; recovery.
- Evidence, build targets and temporary files on SWARM2, under the existing guards.
- A review made in the same context is not independent.

## Limits and open points

- The Swarm-Lite studies are reread by the bench author only.
- The hook that provisions working copies does not recognize the launcher set: `swarm.sh` and `delivery_storage.py` match, but `verify_native_profile.py` and `swarm_version.py` changed after the list approved on 26 November. To be handled before the SWL-5 installation.
- **No `EngineSettings` schema number is taken for SWL-4.** Number 57 is already used by `main` and by an A52-03 candidate. Swarm 00 arbitrates with A52 (opinion of 30 December 2026).
