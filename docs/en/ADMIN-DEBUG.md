# Swarm Debug console

In **Administration → Debug console**, enable the switch and open the console.
The switch resets to off on every page load. The console loads its data and
Monaco when opened. Closing the dialog releases its editor and in-memory log.
Disabling Debug also closes the dialog. These controls leave log collection
and agent settings unchanged.

Select an attempt in **Project → Task → Execution**. **Orchestration and
executions outside tasks** contains orchestrator launches and attempts with
no recorded task.

| Maximum detail | Visible events |
| --- | --- |
| Error | Errors, incidents and reported refusals |
| Warning | Errors, warnings and limits |
| Info | Execution events and all preceding levels. This is the initial level. |
| Debug | Preceding levels, detailed events and facts available from receipts |

Each attempt search runs the literal filter against its retained log and
supports paging through matching records. The severity filter applies to the
displayed page. Ctrl+F in Monaco searches that page. Clear the search to see
execution completion facts on the first page at Debug level. Records outside
the retention window cannot be retrieved through the console.

Execution completion facts are limited to allowlisted values such as exit code,
output size and capture state. For an orchestrator launch, the console shows
the recorded phase, refusal codes and receipt facts once the engine has
recorded the receipt digest. Without the digest, the diagnosis remains
pending. Receipt projections omit prompts, raw captures, paths and secrets.
Retained log messages follow their existing visibility contract.

The counters show the levels on the loaded page, including levels hidden by
the filter. **Previous error** and **Next error** reveal each error in Monaco
and announce its position. Navigation wraps at either end of the page.
Completion facts show the receipt timestamp when available. The counters
remain visible when the console falls back to plain text.

```mermaid
flowchart LR
    A["Administration · Debug"] --> B["Project → Task → Execution"]
    B --> C["Protected reads · Administration view"]
    C --> D["Retained logs · search and pages"]
    C --> E["Completion facts and orchestration receipts"]
    D --> F["Read-only Monaco"]
    E --> F
```

If Monaco cannot load, the log remains readable as text. A read refusal remains
visible, with its code when available. Close and reopen a project branch to
retry a failed read. See the [French version](../architecture/ADMIN-DEBUG.md).

### `task.submit.*` submission events

The engine writes four event kinds to the retained agent log (`main.agent_logs`,
read through Monitoring → Logs and `/api/v1/agent-logs`) at the effect point of
a task report submission. Producer: the engine, never the agent. Consumer: the
protected history read, restricted to the owning (work, agent) pair.

| Kind | Meaning | Write channel |
| --- | --- | --- |
| `task.submit.applied` | Submission recorded: the mutation and its handoff are durable | Inside the engine transaction, visible after commit only |
| `task.submit.resumed` | Resume reconciled: an identical intent was already durable, zero mutation | Inside the transaction, like `applied`; at most one row per decision |
| `task.submit.refused` | Deterministic effect-point refusal (mandate, terms, reconciliation); zero effect produced | After the owner's rollback, in autocommit |
| `task.submit.failed` | Non-decisional failure (storage, commit); state must be re-read | After the rollback, like `refused` |

Messages carry identifiers (`work=… task=… attempt=…`), the stable cause code
(`code=…`) and, for `applied`/`resumed` only, the report digest
(`report_sha256=…`). They exclude paths, secrets, prompts and raw error text.
The agent id on a `refused`/`failed` row is the one claimed by the request: its
presence establishes neither the agent's existence nor a permission. The `seq`
order is insertion order; concurrent refusals may interleave. A crash between
rollback and the write loses the refusal trace without altering the mutation
state. A journal write failure never cancels the mutation: the flow's primary
error is returned unchanged.

**Foreign-key limit**: the shared root schema carries
`agent_logs.agent_id → agents(id)` and the engine opens its connection with
`PRAGMA foreign_keys=ON`. A row without an existing agent is therefore
impossible — including with an empty id, which the identity contract rejects
outright. A refusal whose claimed agent does not exist (or that carries no
reliable id) writes **no** row: the write fails and stays silenced
engine-side, the flow's primary error returned unchanged. That case's trace
lives at the call site: the stable code (notably `task-report-agent-invalid`)
appears in the CLI/API response and, for an authenticated relayed call, an
`outcome` row of the daemon's attribution ledger correlates the request.

### Operator closure of an agent `closure=operator`

The operator closure (`agent close-abandoned`, see
[native worker recovery](NATIVE-WORKER-RECOVERY.md)) writes two rows to the
retained agent log (`main.agent_logs`), in the transaction that closes the
agent. Producer: the engine. Consumer: Monitoring → Logs,
`/api/v1/agent-logs` and the Debug console on the attempt concerned.

| Kind | Message | Meaning |
| --- | --- | --- |
| `lifecycle` | Fixed operator-closure text | The agent is terminal, its original failure is kept, the task is not accepted |
| `incident` | `closure=operator proof=previous-boot receipt_sha256=… operator=…` | Proof retained, digest of the original completion journal, operator observed by the engine |

Both rows exist only after commit. A refused closure writes no row: its stable
code is returned by the command, and the preview (`agent closure-preview`) or
the listing (`agent closure-candidates`) returns it again without a write. The
rehearsal (`agent closure-rehearse`) writes these rows in its transaction and
rolls them back: they never appear. An identical replay adds no row. Messages exclude the prompt, captures, the copy
path and the supervisor host tuple.

Limits. These rows do not go through the levelled structured emitter: their
level in the console follows from `kind`. Display in the Debug console has not
been verified on a server; the presence and content of the rows are verified by
the [recipe](../../tools/verification/recipes/agent-operator-closure.json) on a
fixture Root. The web interface does not start a closure.

### Review failure in Conduite

A submitted task can read its current review incident under the Logs permission
and the revision shown. The engine cross-checks the original receipt, execution
row, result event and certificate. Task details report the last boundary reached,
the exit code when known and the recovery limit for a managed repository.
A read failure has its own message.

The Unix message is a category derived from provider-reported text. Swarm returns
a fixed code without copying captured streams, paths or prompts. Reading this
projection grants neither retry nor approval permission.

### Native Rust review phases

Filter for `"phase":"summary"` to see the end-of-attempt event. It combines
total elapsed time, the last observed phase, stable cause, known revision,
preflight sizes and compiled version. Missing or null outcome fields mean the
fact is unknown. Phase lines remain available during execution, and exact replay
creates no summary. The `receipt` line confirms receipt retention or reports
its failure. `process` also reports observed deadlines, interruption and the
count of transport errors.

In **Monitoring → Logs**, select the producer of the submitted task. Search for
`review_attempt`, then paste its full digest into the text filter to follow one
attempt. The type filter accepts `review-info`, `review-warn` and `review-error`.
The native filtered `GET /api/v1/logs` applies the saved log page policy. With
the Authority relay, this route and `GET /api/v1/agent-logs` require read access
and the Logs view permission. Live Agents omits these rows. The relay application
journal continues to use its own permissions and rotation.

Above the exact log, the **guided reading** lists the structured review events
of the displayed rows. Each entry gives the row number, the level in words
(Detail, Info, Warning, Error, Critical), the phase, the outcome, the cause and
the recovery when the producer supplies them, then the duration. The row
number is a button: it scrolls the exact log to that row, selects it and
moves focus there, without changing its content. The
producer's stable code stays next to its label. The title gives the number of
entries and, when there are any, the number of warnings and errors, including
those further down the list. The list follows the page's search and type
filter. It is absent when no displayed row is a structured event.

A row is recognized when its message is a JSON object with a `phase` and a
`level` of the logging vocabulary, and `cause`, `outcome` and `resume` absent
or textual. Any other row stays in the exact log only. A phase, outcome or
recovery unknown to the interface is displayed with its code as written. The
labels live in `web/cockpit-native-logs.js`; a new engine code is added there
with its translation in `locales/en.json`. The exact log, the export and the
read permissions are unchanged. Events that the conductor writes only to its
own output do not appear on this page.

The engine emits these events when executing `task review`, including the
shared mission entry point. It binds a verified producer attempt before context
assembly. Read-only `review-preview` and `review-inputs` calls and replay of
a retained outcome emit no new lines. A refusal before the producer is
identified creates no mission journal entry. The writer uses the existing
journal, timestamp and message cap. An event that cannot fit the cap is dropped
as a whole. The result carries safe sink failures separately. For a refusal, its JSON
diagnostic retains them with the original causes. The original operation
supplies the business outcome.

| Phase | Observable facts |
| --- | --- |
| `preflight` | Effective source, file and prompt limits, with sizes already observed. A size refusal can precede reservation. |
| `reservation` | Created review ID, committed revision and call counts and limit, or the refusal code. |
| `execution` | Process preparation begins after reservation, with the review ID and settings revision. |
| `grant` and `process` | Helper registration, gate permission, grant delivery, channel state and safe refusals, including known identity and Biba codes. Grant delivery leaves provider execution undetermined. |
| `reply` and `receipt` | Decode result, aggregate opinion, observed exit code, byte counts and truncation. Receipt retention failure has its own phase. |
| `publication` | Recorded opinion, applicability and task state where known. |
| `selector-pass` | The conductor's automatic selector passed over a running review whose owner has left and whose publication is not engaged; the next lot is reviewed. Info. |
| `selector-hold` | The selector stops on a running review that requires reconciliation: a wait of the conductor, not a failure. Warn, code `review-running-state-requires-reconciliation`, recovery `reconcile-current-review`. |
| `selector-reconcile` | In automatic reconciliation mode the conductor itself starts reconciling a review whose owner has left. Info; the outcome is carried by `publication`. |
| `selector-await` | No new review is opened while a still publishable favourable opinion awaits its publication. Warn, code `review-awaits-managed-publication`, recovery `publish-reviewed-task`. |
| `intent-completed-stale` | A stale retirement completed a publication intention committed for a verdict. Warn, outcome `observed`, code `review-verdict-intention-retired-stale`, review, task and intention identifiers. |

The four `selector-*` phases are written by the automatic selection of the
review role of `mission watch`, in the scope of the producing agent of the
review concerned, once per decision and not at every cycle. Their facts name
only the review and the task. A failed write does not change the decision; it
joins the causes of the reply. `intent-completed-stale` is written after the
retirement's transaction: it is a diagnostic, the durable trace is the
review's progress register. The rendering of these phases in the
Administration screen is not verified in this lot: a code without a label is
displayed as is.

The correlation digest identifies the structured request intent in the
producer’s scope. An attempt can have distinct results for a phase. The writer
keeps one line per phase and outcome code for that digest. Elapsed times are
monotonic, unmeasured counters stay unknown, and only recognized stable causes
carry a recovery condition. The projection omits source text, prompts, replies,
private error messages, paths, tokens and provider identifiers. These review
boundaries execute no additional Bell–LaPadula control. Relay refusals use the
existing relay diagnostics.

The [managed native reviewer recipe](../../tools/verification/recipes/native-managed-reviewer.json)
covers a successful review, size refusal, replay and CLI/HTTP filtering in an
isolated root. The Authority policy test `exclusive_route_requires_view_permission`
covers the missing-view refusal and the authorized counterpart.

## Rust engine failures in the system journal

On Linux with journald, the `swarm-rust` executable emits a structured
event when a command fails, including before a mission is opened. The native
HTTP observer emits the failures and degraded reads it receives. Events
include stable codes, a command family, severity, status or exit code and
elapsed time for commands. A flag indicates a known Work effect. IDs,
arguments, requests, responses and private messages stay outside this projection.

The relay receives only the filtered event on standard input. Its fixed command line protects the original command if journald captures arguments. Filter by SWARM_PROCESS_ID to find the original Rust process in the same boot session.

```sh
journalctl SYSLOG_IDENTIFIER=swarm-rust SWARM_COMPONENT=swarm-cli
journalctl SYSLOG_IDENTIFIER=swarm-rust SWARM_COMPONENT=swarm-web
```

Access and retention follow the system journal configuration. If the
datagram fails, the JSON reply retains the original failure and includes
`application_log.code = application-journal-unavailable` when that response
channel is available. The web observer adds the same field to its outcome
event. Coverage is limited to the observed boundaries. Intermediate
`Result` values, forced termination and panics are outside this increment.
The relay application log and mission logs keep their own scopes.

An HTTP pre-admission refusal is published under
`SWARM_OPERATION=http-admission` with the response status and stable failure code.
The first journal submission failure for these refusals appears under
`refusal_application_log` in the normal shutdown summary. HTTP connection
errors before header admission remain in the server summary.

When the engine is unreachable, the relay serves a recovery page for an
authenticated cockpit navigation. The page keeps HTTP status 502 and the
diagnostic code. The application logs record the outage under the cockpit request family. Reloading returns to the same view. API callers retain
the plain-text response. If the relay log cannot be written, stderr reports
the IO error kind and optional errno.

## Application logs for the relay

Open the dedicated console in **Administration → Accounts and access →
Application logs**. The daemon checks account-management permission on every
read and write. HTTP calls for missions, tasks, Trust actions and preparation
reviews record the relay stages. Allowed Biba or Bell–LaPadula codes remain
visible. Mission logs have their own read permissions.

The rotation overview shows active log size against the threshold, the archive
count against saved retention, archived bytes, and the last observed rotation.
When retention is reduced, it shows how many archives will be removed at the
next rotation. The **Source** column distinguishes active events from archived
events and shows their archive date. Under **Reading options**, search, byte windows and paging follow the
selected source. Appending to the active log keeps an archive-only snapshot
valid while its archives remain unchanged.

Literal search and minimum severity apply to the selected byte window over
the retained archives followed by the active log. **Start** and **End** keep
complete lines inside the selected window, bounded by the saved rotation
size. **Full history** allows paging through the retained records. The reading
page size can be reduced for the session. Display order, page and match
navigation, line wrapping and counts guide reading. TXT and HTML downloads
contain the visible columns on the displayed page. Escape closes the console
and restores focus to its shortcut.

Applied search, severity, source and read position appear above the table.
Selecting a filter chip clears that criterion and returns to the first page.
**Refresh** repeats the applied criteria. When rotation or an append expires
the snapshot between pages, **Resume reading** requests the first page with
those same criteria. The Archives source reports an empty archive store
separately from a search with no matching rows. Read errors clear the displayed
results.

The **Log** tab opens by default with search, results and exports. **Rotation
and retention** contains the metrics and settings. Left, Right, Home and End
switch tabs with the keyboard. The table highlights literal, case-sensitive
matches in displayed cells. A match in an undisplayed log field can return
a row without a highlight. Switching tabs preserves filters and settings in
progress. Exports retain the cell text.

The Rust authority daemon records the start of its listener at Info in the
application journal. Invalid or stale history reads emit a Warn event to the
daemon's standard error. Internal read failures emit an Error there. These
events carry the HTTP status and stable code. Keeping them outside
`authority.log` preserves its snapshots and excludes filter text and snapshot
values from the diagnostic.

For a Trust audit consultation relayed by Authority, filter the log for
`trust-audit-transaction`. The engine's HTTP outcome appears at the
`engine-reply` phase with its status, level and relay request identifier.
A successful consultation is Info. An authorization refusal is Warn with
the engine code `authorization_required`. Tokens, transaction identifiers
and audit reports stay out of the application log. The `audit-access` receipt
remains the business evidence of a recorded consultation.

Filter for `trust-public-verify-checkpoint` to find strict checkpoint
verification relayed by Authority. Successful verification appears at Info
(HTTP 200). If the required checkpoint is missing, the engine returns
HTTP 409 and Authority records the stable code `trust-proof-integrity` at
Warn. The existing response still carries the detailed reason. The log
includes the relay request ID and excludes the proof, anchor, key and signature.

Filter for `trust-public-anchor` to find signed anchor issuance. Successful
issuance appears at Info (HTTP 200). A missing or inactive signing key, or
one unavailable in the signing process, appears at Critical (HTTP 500) with
the stable engine code. The log retains the request correlation and excludes
the export bundle and cryptographic material. On the CLI, `trust public-verify`
writes its verdict to `stdout`. If its process lacks the private capability,
`trust public-anchor` exits with code 2 and reports the reason on `stderr`.

Filter for `project-memory-withdraw` to find withdrawal requests from the
memory interface. The relay records the engine outcome and request ID and
omits the caller's reason, lesson identifier and content. An unknown lesson
returns HTTP 400, logged at Warn with `project-memory-refused`. The CLI
reports the refusal on `stderr`, exits 2 and leaves `stdout` empty.
Rust `Display` and `Debug` expose stable memory error codes. The typed
error retains its SQL cause for internal diagnostics.

The active `authority.log` lives in the daemon's declared directory. The
whole active file is archived before the next event would exceed the saved
size. A retention reduction takes effect on the next rotation. The shipped
defaults are 8 MiB, 3 archives and 200 rows. Saves use a revision check.
The historical `GET /log?q&level` contract remains supported. The console
discovers paging through `history_version` and rotation metrics and sources
through `rotation_version`. Older daemons continue to
serve a recent batch and the console shows compatible controls.

The [application log recipe](../../tools/verification/recipes/authority-application-logs-ui.json)
runs Chromium with simulated responses. It covers the controls, keyboard,
refusals, recovery, stale responses, both languages and both mobile themes.
The retained-file HTTP checks use an isolated engine and daemon via
`tests/authority_app_logs_http_ui.cjs ENGINE DAEMON FRESH_OUTPUT`.
The fixture waits for protected native capabilities before opening the Admin UI. The engine settings panel sits above the log shortcut and grows when its reads finish, which moves the shortcut by several hundred pixels. After audit navigation, the log check therefore waits for the end of those reads, signalled by the panel's **Reload** buttons, then centers the shortcut and waits for the same position on two consecutive frames. It then verifies the actual pointer target and requires a trusted browser click and synchronous dialog opening. The click is never retried. A hidden or covered shortcut and a click that opens nothing are explicit refusals; the latter reports the observed displacement. The settings read and the shortcut position check each have a 10-second limit, even when the HTTP fixture disables the page timeout. If either wait expires, the check fails before the click. The Chromium fixture covers obstruction, a hidden shortcut, an undelivered click and a late read with the real settings panel.

The GitHub Actions **Check authority log rotation and history through Admin** step
runs targeted tests, the Chromium fixture and the authenticated UI with the distribution engine and
release authority daemon. It retains both binary digests and the assertion report.

If the engine build fails before the recipe runs, the CI artifact
`native-compiler-failure` retains collector output and available Cargo
diagnostics.

The browser recipe records a recognized public code for an HTTP 503 on the
work list and keeps the response body out of the report. The refusal still
fails the browser error check.

[Logging code rule](../../.claude/rules/structured-logging.md).

## Access audit

**Connections**, exports and the **Dashboard** share period and session
filters. The dashboard also counts refused sign-ins without a session when
they match the applicable filters. Recent connections lists successful
sign-ins. **Administration actions** shows the recorded outcome matched to
each Authority administration intent. Historical entries without correlation
display an unknown result. Purging requires both audit access and account
management. Audit readers cannot purge.

Groups reflect the authenticated account at the time of the event. The IP
address is the immediate TCP peer, which may be a proxy. The daemon does not
trust forwarded headers as provenance. Networks use /24 for IPv4 and /64 for
IPv6. The network filter applies to sessions and aggregates. Hourly activity
uses UTC. The ratio reports action intents and page views in the same scope.
Older records keep absent values.

The session detail can search **Application logs** by tracking ID for a
relayed request if the account can open that console. At **Debug**, diagnostic
entries show identity, policy and relay stages and the observed outcome.
A transport failure after a recorded intent produces a 502 audit outcome.
The level and retention may exclude entries. Successful engine reads use Debug, while successful mutations use Info. Denials remain at Warn and server errors at Critical. Application diagnostics do not
add peer IPs, headers or request content.

The resource filter excludes activity on the administration view or API. The account filter uses current administration rights. A rejection after recording the intent, such as HTTP 413 for an oversized body, retains its outcome and tracking ID.

The display name and observed administration right are recorded for the authenticated account.
