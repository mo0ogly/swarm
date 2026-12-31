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

1. **Show what will be sent** displays the exact text, the model and the reserved amount. Nothing leaves.
2. **Send to the AI** sends that text once. If the facts changed, sending is refused and the preview must be made again.

The question holds the sheet, the mechanism, the imported scenarios and, if you analysed it, excerpts of the log. It holds neither the agent's instructions, nor its command, nor its workspace. Reread the excerpts: an agent may have written sensitive data there.

The answer is refused whole if it changes the verdict, cites an absent source or contains markup. It is not kept. The reserved amount stays counted even after a failure, because the provider may have worked. A Work under a confidentiality policy, or a quarantined AI preparation, forbids sending.
