# Field proposals in Swarm

Source status. The graph uses N0 for manual import. Compilation and browser checks are pending.
New API: web/field-proposals.js. N0 adds no browser or HTTP integration.

The consumer supplies an explicit allowlist of authorized descriptive fields:
free description or descriptive choice from attested values. Other types
refuse. A schema declaration establishes no authority: exclude secrets,
identifiers, evidence, permissions, budgets, endpoints, consent and authority
decisions. Do not discover this list from the DOM or automatically send
the snapshot to a provider.

Every field declares name, kind, labels.fr/en, choices and explicit maxLength.
null means no such local constraint; otherwise the unit is JavaScript UTF-16
code units. This replaces neither engine byte limits nor engine validation.
Only '' denotes empty; existing whitespace remains protected against overwrite.

A snapshot contains entity, opaque revision, safe integer generation, unique
request and values for every declared field. Advance generation on every edit,
including an edit undone to its old value, and on schema, selection or authority
changes. Excluded fields stay outside this module, but their changes must
also invalidate the generation.

createFieldProposalSession copies the schema and snapshot.
preview validates the complete response and freshness before returning initial
and proposed values plus missing information. Occupied rows cannot be applied.
A missing-only response is displayable but permits no filling.

apply requires an explicit unique selection of proposed empty fields.
It checks the complete snapshot again before returning a new draft.
Failure returns no partial application. The consumer must apply the result
without an intervening asynchronous wait, within its local form transaction,
then invalidate the session. N0 handles no actual form and submits or saves
nothing.

cancelFieldProposals returns state with request=null, which the consumer must
adopt immediately. This pure function cannot revoke an old caller-retained
copy and does not stop a provider. Recovery uses a new request/session and
the current generation.

Inputs are already-decoded JSON data: strict shapes, ordinary prototypes,
no accessors or additional properties. Duplicate field entries across lists
refuse; duplicate JSON keys already discarded by a parser cannot be detected.
Hostile Proxies and modified JavaScript intrinsics are outside this contract;
this module is not a sandbox.

Exceptions contain fixed codes only. fieldProposalMessage supplies FR/EN
messages. No context, secret, provider diagnostic or native cause is logged.
Overview values remain private local data: display them only on an authorized
surface, as text.

Still open: per-form schemas, effective generation integration, Rust validation,
classification and disclosure authority, routing/budgets, provider failures,
actual stopping, accessible FR/EN rendering, embedded/served assets,
executed recipes and independent review. An URL, hash, admin status,
destination_actor or HTTP credential establishes neither cryptographic
recipient identity nor permission to emit.

## Native preparation — contextual help

Need, Method, Documents and Conversation open local help in French or English.
When the chat form is available, Documents and Conversation offer an editable
brief request in an empty message. Existing input, even whitespace, is kept.
The draft uses fixed text and reads no document content. Sending is explicit
through the existing dialogue controls. Help never submits, saves or applies
model output. N0 remains separate. The preparation journey checks focus,
occupied drafts and the absence of POST requests before sending.

### AI engine in preparation help

In Documents or AI conversation for a saved preparation, choose a provider,
model and level from “AI engine”. Each row represents a combination allowed
by the loaded capabilities. The configured level determines the model.
The current choice is shown when available. Closing without drafting keeps
the settings. Drafting updates the conversation selection and its empty
message, leaving Admin unchanged. Only explicit send uses the usual server
path and its permission checks.

During refresh, after an error or with no eligible engine, check the connection
and reopen help. Replacing the list invalidates an open choice. Refusal keeps
both text and settings. The rust_preparation_calls_ui scenario covers cancel,
empty choice, restoring the engine from help, draft preservation and no
implicit send.

The fr-etat scenario holds one capabilities read before opening help.
The selector and draft button must remain disabled when the response arrives.
Reopening help must allow a fresh selection. This case does not simulate
a server-side permission withdrawal.

## Graph — add or edit a task

Open “Task help and suggestions” for guidance and an optional generic prompt.
The link opens Preparation in a separate tab without copying mission data.
Use a dedicated preparation and check the documents and engine before sending.
The graph makes no AI calls and cannot attest the origin of pasted text.

Paste for example `{"title":"Verify the invoice","deliverable":"Verification report"}`.
Either field alone is sufficient. Duplicate or unknown keys, blank values
and line breaks are rejected. Preview shows literal text. Check each value
to insert. Even one existing space protects an input. Only selected empty
fields change. Identifiers, criteria and dependencies stay manual. Saving
or adding to the draft remains a separate action.

Editing, closing help or submitting the form invalidates the preview.
Review the content and preview again. If the graph has been replaced,
preserve edits and reopen the task. Local revision does not prove current
permission. The server still checks writes. Manual input and guidance remain
available if the module fails to load. The rust-graph-business scenario covers
refusal, recovery and no implicit submission on creation, and preservation of
an existing title during editing. Workspace preview cannot qualify embedded assets.
