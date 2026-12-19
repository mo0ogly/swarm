---
name: swarm-lite-handoff
description: Route an explicitly assigned, ready, read-only Swarm review through Swarm-Lite when the project is configured for it. Not for production actions, automatic thread restart or granting authority.
---

# Swarm-Lite review handoff

- Verify the source decision in Swarm: owner, authorized read-only scope, task, attempt, revision and target conversation. If any fact is missing, stale or not ready, stop the handoff and report why. Do not start another task to avoid the stop.
- Use only a trusted project-local Lite controller with an isolated review ledger. Keep a one-to-one mapping between the source attempt/revision/conversation and the Lite task/revision. Do not turn Lite into a second authority.
- As coordinator, use the installed controller's `prepare` flow after a valid claim. Send only the authorized review context and the token-free envelope to the intended conversation. Do not send a database, token or unrelated records.
- As reviewer, do only the assigned read-only work and return the artifact plus the controller's structured result. As coordinator, open the artifact and check its contents, provenance, source identity and exact revision. Recheck that the source mandate is still ready and authorized just before accepting the review receipt in Lite. If it changed or delivery is uncertain, do not accept or retry blindly.
- Confirm delivery only after checking that exact artifact and a single receipt. Swarm closes its own task through its existing acceptance flow. A hook invocation, reminder, or elapsed timer proves no delivery or resumption.

Project hook examples and rollback: [activation notes](../../../tools/agent-workflows/swarm-lite/README.md).
