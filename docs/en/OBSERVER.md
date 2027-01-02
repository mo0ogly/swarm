# Observer: "Why is this blocked?"

[Français](../OBSERVATEUR.md) · [APEX plan](plans/actions-confiance/OBSERVER-APEX.md) · [Resume a launch](ENGINE-RECOVERY.md)

The observer explains a blockage. It reads Swarm's records and unblocks nothing itself. It opens on demand, in the cockpit or on the command line.

## Reading a sheet

Each sheet covers the mission, a task or an agent's latest attempt. It answers four questions: which mechanism acts, is it normal, who must act, how to move forward.

| Verdict | Meaning |
|---|---|
| Nothing is blocked | Finished, or work under way |
| Normal wait | A prerequisite, a queue or a start is awaited |
| Human decision expected | A validation, a resume or a budget depends on you |
| Intended protection | A control refused, as designed |
| Environment or setting | Machine, access, provider or configuration |
| Probable defect | The records contradict each other, or a function is not ported to Rust yet |
| Not established | The records are not enough; no cause is assumed |

**"Probable defect" is not a confirmed defect.** Only reading the code confirms one. **Copy the analysis file** prepares a text to reread, then hand over to a developer, Claude or Codex. It holds the facts, the refusal codes and the files that emit them.

The sheet states the basis of its verdict: recorded state, name of the refusal code, or usual meaning of the mechanism. The first is the strongest.

When the engine cannot compute the status of a mission, the sheet uses what is recorded:

| Record | Verdict |
|---|---|
| No prerequisite holds the task, but the mission is paused or automatic progress is not authorized | Human decision expected |
| Result delivered, no agent is working on it | Human decision expected |
| Limit reached, stop requested, evidence to examine | Human decision expected |
| Unfavourable review, stop by the guard | Intended protection |
| Machine restart, unreadable Git repository, provider quota | Environment or setting |

If status computation fails and the engine cannot validate the recorded decisions, the sheet marks authorization for automatic progress as unknown. It retains the refusal codes, readable facts and any pause established by the plan. A ready task with no other explanation remains "not established". A successful read with no recorded authorization indicates that a human decision is needed. Access and storage errors still stop the report.

Only the start of a sentence written by the engine counts. An unknown sentence, or one quoted further on in a text, leaves the sheet "not established".

## Agents and logs

An agent's sheet shows its state, the errors classified by the engine, its tools and its limits. **Analyse this agent's log** adds the refusal codes quoted, the repeated messages and the latest events. This analysis needs the "Logs" right. It covers the recent page of the log; the sheet says so when older events were not read.

A long wait is never presented as a proven blockage. Log text comes from an agent: it is displayed, never followed.

## Command line

```sh
swarm-rust observer explain agent-execution-context-stale
swarm-rust observer diagnose WORK --root /path/project
swarm-rust observer diagnose WORK SUBJECT --root /path/project --json
swarm-rust observer dossier WORK SUBJECT --root /path/project
```

`explain` opens no project. `diagnose` and `dossier` apply the Work's reader check.

## Knowledge

- **Mechanisms.** Refusal codes are extracted from the Rust sources at every build, with their file and line. A code assembled at run time is not extracted; it is shown as not catalogued.
- **Swarm-Lite scenarios.** They come from an imported file. Their number follows that file, without rebuilding Swarm.

```sh
python3 -B registre-scenarios.py --json > scenarios.json
swarm-rust observer scenarios import --input scenarios.json --root /path/project
swarm-rust observer scenarios show --root /path/project
```

A refused file leaves the previous one in place. "Same control" means that the SWL catalogue links this scenario to the observed code. "Same theme" only helps reading. A Swarm-Lite result proves nothing about Swarm.

## AI on demand

The AI is **off by default**. An administrator turns it on by setting the "advice" budget in Administration; an active API connection is also needed.

1. Pick a suggested question or write your own. The exact text, the model and the reserved amount are shown. Nothing is sent.
2. **Send to the AI** sends that text once. If the facts or the model changed, sending is refused and the question must be asked again.

**Send directly** skips step 1 until the window is closed. The text sent stays readable. Each question goes alone, without the previous ones.

The question contains the sheet, the mechanism, the accepted lessons, the imported scenarios and, if you analysed it, log excerpts. It contains neither the agent's instructions, nor its command, nor its workspace. Read the excerpts: an agent may have written sensitive data there.

The answer is refused whole if it changes the verdict, cites an absent source or contains markup. A chip under each sentence leads to the cited fact. The reserved amount stays counted even after a failure, because the provider may have worked. A Work under a confidentiality policy, or a quarantined AI preparation, forbids sending.

### Model reserved for the kiosk

In the **Learning** tab, an administrator can reserve a connection and, if needed, another model on it. This choice is independent from the AIs used by missions. The reserved model answers alone: if it is no longer available, the kiosk says so and takes no other one. Without a reserved model, the reader chooses the connection for each question.

## Learning

```mermaid
flowchart LR
  R["Reader<br/>Useful, or Wrong"] -->|"proposed lesson"| A["Administrator<br/>accepts, corrects, refuses"]
  A -->|"accepted"| S["Similar sheets"]
  A -->|"accepted"| Q["Question to the AI"]
  A -->|"withdrawn"| H["History"]
```

- **Reader.** Every sheet and every AI answer can be rated. "Wrong" asks what is wrong and, if possible, the right explanation. A good answer can become a lesson. The right to drive missions is needed.
- **Administrator.** They accept, correct, refuse or withdraw, with a reason. The right to change settings is needed. Nothing is accepted automatically.
- **Use.** A lesson appears when the same refusal code comes back. Without a code, the mechanism and the verdict must both match. It never changes a verdict.
- **Ageing.** If the codes of a lesson disappear from Swarm, it becomes "to review" and is no longer used.
- **Figures.** Useful and wrong ratings are counted by mechanism and by model.

A rating keeps the mechanism, codes and verdict read again by the engine, and the rated answer as the browser sent it. A lesson serves every mission of the project: write no secret or personal data in it. A Work with authorized readers refuses ratings.

```sh
swarm-rust observer feedback --input rating.json --root /path/project
swarm-rust observer knowledge show --root /path/project
swarm-rust observer knowledge apply --input decision.json --root /path/project
```

Decision on a lesson, then choice of the model (`null` removes it):

```json
{"action":"decide","schema_version":1,"expected_revision":4,"id":"L2","status":"accepted","lesson":"Read the task again, then retry.","reason":"Checked"}
{"action":"set_model","schema_version":1,"expected_revision":5,"model":{"connection":"api-kiosk","model":null}}
```

`expected_revision` comes from `knowledge show`. A stale revision is refused and changes nothing. Everything is saved in `.swarm/observer-knowledge.json`.

## Observer records

A refusal, a failure or a discarded AI answer reaches the [application journal](ADMIN-DEBUG.md) with its code, without question, answer or identifier. A success is in the server's `web-outcome` events; spending is in the "advice" budget.
