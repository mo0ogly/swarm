# APEX plan — observer: "Why is this blocked?"

30 December 2026 · [Français](../../../plans/actions-confiance/OBSERVATEUR-APEX.md) · [APEX method](../../../../.claude/skills/apex/SKILL.md) · [SWL series](SWL-SERIES-APEX-INDEX.md)

Fabrice's request of 30 December 2026: an optional observer, opened on demand, that explains a blockage, says whether it is normal or a defect, and helps the analyst. It must know the Rust mechanisms and every Swarm-Lite scenario, dynamically, and also handle agent blockages and agent logs. Plan approved the same day. On 31 December, Fabrice asked for a model of the kiosk's own, a careful interface, learning validated by the administrator, and improvements in waves. Fabrice validates the merge and the installation. This document authorizes no trial with a real model.

## Analysis

| Finding (`80a667a6`) | Consequence |
|---|---|
| 5,834 stable words in the sources, refusal codes included | Extracted at build time, never copied by hand |
| `mission_status_insights.rs` gives situation, actor and next step | Reused; it does not name the mechanism |
| `AttemptDiagnostic` classifies an agent's errors | Reused for agents |
| The former Go engine's `/api/v1/assist/*` routes are missing | Only their sourced-answer contract is taken over |

### Routes compared

| Criterion | A. Computed sheet, then optional AI — chosen | B. Free AI kiosk |
|---|---|---|
| Correctness | Verdict from recorded states | A cause may be invented |
| AI outage | The sheet stays complete | Nothing left |
| Effort | Rules and families to write | Low |
| Compatibility | Read only, separate library | Read only |

### Requirements

| ID | Observable requirement |
|---|---|
| OBS-E1 | Every extracted code has a mechanism; an unknown code is reported as not catalogued |
| OBS-E2 | A new code appears without manual registration |
| OBS-E3 | The number of scenarios is read, never written; an import needs no build |
| OBS-E4 | A diagnosis changes neither the mission nor the database |
| OBS-E5 | "Probable defect" is never presented as a confirmed defect |
| OBS-E6 | A blocked agent is explained by its state, errors and logs |
| OBS-E7 | The AI is off by default, has no tools and cannot change the verdict |
| OBS-E9 | Analysing a log needs the same right as reading it |
| OBS-E10 | The text sent to the AI is the one that was prepared, shown before sending unless the reader waives it, and always readable; one gesture makes at most one call |
| OBS-E11 | The kiosk model is chosen without touching the AIs of missions; when unavailable, it is not replaced |
| OBS-E12 | A lesson is used only after an administrator agrees, and stops being used once withdrawn or outdated |
| OBS-E13 | A rating changes neither the mission nor a verdict; its facts are read again by the engine |
| OBS-E14 | The kiosk works in French and English, in both themes, with the keyboard and on mobile |
| OBS-E8 | A Swarm-Lite result is never presented as evidence for Swarm |

## Plan

| Lot | Content | Requirements | State |
|---|---|---|---|
| 0 | This plan and the Obsidian record | — | done |
| 1 | `swarm-observer` library, mechanism catalogue, `explain` command | E1, E2 | verified |
| 2 | Scenario export and import | E3, E8 | verified |
| 3a | Blockage sheet of a mission and a task | E4, E5 | verified on a test project |
| 3b | Blockage sheet of an agent and analysis of its logs | E4, E6, E9 | verified on a test project |
| 4 | Cockpit kiosk: two panes, mechanism drawing, search, keyboard, mobile | E4 to E6, E14 | verified in the browser; installed on 1 January 2027 (dev.529) |
| 5 | AI on demand and reserved model | E7, E10, E11 | verified with a local AI double |
| 5b | Ratings, lessons and administrator screen | E12, E13 | verified |
| 6 | Installation, real trial on agreement, RETEX | all | installed, and seven real missions explained without AI; trial with a real AI not done |
| 7 | Defects seen on the real missions: slowness, and recorded causes left "not established" | E4 to E6 | see "Lot 7" |

## Lot 7

Two defects appeared on the real missions, not on the test projects.

- **Slowness.** To know whether a log was complete, the analysis read the whole mission again, once per agent. It now reads a single row. The engine's status computation stays long on a very heavy mission; it is not changed here.
- **Recorded causes ignored.** `causes.rs` lists the sentences and stop origins written by the engine, with their verdict. A test refuses a sentence the Rust code no longer writes. Sentences of the former Go engine are marked as such.
- **Reached limit.** It prevails over the agent's other errors, because it ended the attempt.
- **Limits of the rule.** Only the start of the text counts. A recognized sentence completes a "not established" verdict; it does not replace a settled one. A failure without a recorded cause stays "not established".
- **Measured on 1 January 2027**, on the seven real missions read without changing them: 76 sheets out of 156 "not established" before, 3 after. The heaviest mission answers in 27 s instead of 95 s, about 23 s of which is the engine's status. The machine load was not identical.

## Rules

- **Separate library.** The extractor lives in `swarm-observer`: inside `swarm-engine`, every CLI edit would rebuild the engine.
- **No generated file.** The qualified build only admits source files known before compilation. The extractor therefore passes its table through compiler variables and declares each file it reads. CI refused the first version, which declared folders and a generated file.
- **Family of a code.** The longest prefix wins; otherwise the source file decides. The test `every_extracted_code_has_a_family` refuses a code without a family.
- **Verdict.** Recorded state first, then the words of the code, then the usual meaning of the mechanism. The sheet always says what it rests on.
- **Logs.** Their text comes from an agent: it is data to quote, never an instruction to follow.
- **Right to the logs.** `/api/v1/observer` reads no log. The analysis goes through `/api/v1/logs/observer`, under the `view.logs` right.
- **Turning the AI on.** It depends on the "advice" budget already in Admin. No `EngineSettings` field or schema number is added, because 57 is contested (Swarm 00's notice of 30 December 2026).
- **AI call.** It reuses the network client of the connection test (`call_text`), without retry or tool. The answer is not kept.
- **Work under a confidentiality policy.** Sending is refused: the observer has no classified transport.
- **Learning.** A reader proposes and an administrator decides. The document `.swarm/observer-knowledge.json` is replaced as a whole, under a lock and an expected revision; the engine does not interpret it.
- **Rights.** Rating belongs to `missions.write`; deciding on a lesson or reserving a model belongs to `settings.write`.
- **SWL catalogue.** It is read, never changed here. The SWL series still owns it.

## Limits

- A code assembled at run time is not extracted.
- A family explains a role; it does not prove that a refusal is right.
- The Git hook that creates working copies does not recognize the current version of `swarm.sh` (defect already recorded by the SWL series). To be handled before the lot 4 installation.
