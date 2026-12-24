# Install Swarm

**Development toolchain update — December 24, 2026.** [Rust/Cargo 1.101.0](https://blog.rust-lang.org/2026/12/24/Rust-1.101.0/) is the current development target; the toolchain installation, selection and standalone compiler check were verified. This is not a qualification of Swarm on Rust 1.101.0. The historical validated baseline (1.96.0) remains recorded; the Docker build image has not changed.

**Rust installation — October 24, 2026.** Native CLI, source-managed server and Docker image use Rust exclusively. No Go compiler or fallback is required. Validated toolchain: Rust/Cargo 1.96.0, with a C compiler for bundled SQLite; native installation explicitly fetches Cargo.lock dependencies before the offline qualified build. Docker builds its own toolchain environment. Direct Docker source builds without supplied build metadata truthfully report `devel` and unknown commit; they do not fabricate a release. The active migration plan defines available commands; legacy capabilities described below are not proof of Rust availability.


[Français](../../INSTALL.md) · [User guide](USER-GUIDE.md)

The supported installation path is Linux. Choose Docker for a dedicated runtime,
or a native binary to use tools already installed on your machine. The installer
does not request sudo, modify shell profiles or install Docker for you.

## Identity authority — development and pilot

The selected development and pilot target is a **local authority under a separate
system account, with verified agent confinement**. An authority on a separate
machine with separate administration is planned for future installations.
Local/remote describes the authority; it is distinct from Swarm's Docker/native
installation choice below.

**Selected authentication flow, not implemented yet:** no external identity
provider is required. First run will default to creating a personal local human
account, followed by workflow startup once the account and protection prerequisites
are verified. No shared account or password will be preinstalled. Bootstrap must
verify independent installation proof; the first visitor does not become an
administrator. The wizard and Admin will expose “Human authentication”, with an
optional enterprise provider. This differs from “Authority hosting” and the AI
model provider. Unreadable configuration must never reactivate initial enrollment.
This describes the target; the current installer does not provide it yet.

**This separation and its configuration flow are not delivered yet.** The current
installer creates neither a dedicated authority account nor its service; the
current container uses your UID/GID. Successful installation does not establish
identity isolation or control of agent creation.

The planned flow selects the mode at initial setup, then manages it in an Admin
modal: persistent configuration, an explicitly approved trust root, a designated
initial human principal, and effective status separate from the saved choice.
The remote option will remain labelled as planned until implemented; it cannot
be obtained by entering a cockpit URL or reusing the existing Trust client.
Connection failure must never trigger permissive local fallback. See the
[contract and limits](AGENT-IDENTITY-CONTRACT.md) and the
[configuration and migration plan](../plans/actions-confiance/identites-agents-enrolement-IA3c2.md).


The persistence kernel for this configuration is verified in local fixtures;
it is not connected to the installer or Admin modal yet. These checks establish
neither an authority deployment nor agent confinement.

The local coordinator now retains a witness in a separate directory and verifies
interruption recovery in fixtures. This script does not install it. Restoring
configuration and witness together can hide rollback: their protection and backup
strategy remain to be qualified before deployment. See the identity contract above.

A private control adapter now reuses the per-message attributed Linux channel
and the coordinator; its exchanges and refusals can be tested in fixtures. It
still provides neither an installation command nor a running service. Paths,
pins and rights must come from protected bootstrap; no account, cockpit cookie
or first caller automatically becomes the authority.

The private client now verifies the service process from an independently
supplied launcher pidfd and binds replies to a challenge and the exact request
(transport version 2). This neither designates the initial human nor creates a
system service or Admin setting. On-disk configuration retains schema 1; no
history reset is required. See the identity contract for Linux prerequisites and
transport limits.

Private channel handoff can now be tested with two local processes: the launcher
pins the image, verifies attributed startup before the business request and
reaps its child. This internal helper starts no service through the installer;
its fixtures share one account. The initial human, dedicated account, confinement
and Admin flow remain to be supplied. No secret or session cookie is transmitted
by this startup protocol.

Source now provides a bootstrap precheck without opening a project:

```sh
swarm identity bootstrap-check APPROVED_DIGEST --input /absolute/path/bootstrap.json --json
```

Run under the intended service UID, against objects already provisioned through
an authorized flow. The expected digest must come from independent approval;
computing it from the file to accept is not that approval. The identity contract
describes the V1 manifest and private directories. This command creates no
account/service/lock and does not authenticate the declared human: storage_verified
is separate from human_authentication_verified, confinement_verified and
service_started, all false. Actual human bootstrap and account provisioning
remain to be connected.

## Included training resources and branding

After opening the cockpit, choose **Cockpit help → Casa Pizza training**. The reader provides videos, GIF previews, transcripts, a 38-page PDF and a downloadable offline kit. The selected cockpit language chooses French or English resources; the reader language control updates every resource link. Word files remain editable sources.

The logo and browser favicon, reader, PDFs, videos and kits are embedded in the binary. No separate media server or internet connection is needed to consult them after installation. When updating a source checkout, rebuild the binary and restart its managed server after checking that no agent is active: `./swarm.sh build`, then `./swarm.sh restart --root /path/to/project`. A server already running an older binary retains its older assets. Docker users must rebuild their image using their existing installation procedure.

See the [training resources](../training/casa-pizza/README.md). The graph is shown before the detailed mission summary in **Overview**; task evidence and decision controls remain available below it.

The French reader also includes a 63-second graph presentation with an MP4 download. The four training modules remain available in both French and English.

## Docker

Requirements: Git, Bash, a local accessible Docker Engine and Compose v2 with
`up --wait`. Building downloads images and dependencies.

```sh
git clone https://github.com/mo0ogly/swarm.git
cd swarm
mkdir -p "$HOME/projects/my-project"
./install.sh --project "$HOME/projects/my-project"
```

Open the printed loopback address and its `/login` page. Rust no longer prints a credential-bearing session URL. The private key is in the project’s `.swarm/web-session-<address-hash>` file (first16 hexadecimal SHA-256 characters of the exact `host:port`). Read it locally and enter it in the login form; never publish it. Logs are for startup diagnostics:

```sh
docker compose --env-file deploy/install.env logs --tail 20 swarm
```

The image contains the compiled Swarm binary with embedded web assets, Node.js,
Python, Git, curl and TLS certificates. It runs with your UID/GID. The project is
mounted at `/workspace`; `/home/swarm` persists agent tools and authentication.
**No agent program, model weights or AI key is bundled.**

Options:

```sh
./install.sh --project "$HOME/projects/my-project" --port 18788 \
  --agent-home "$HOME/.local/share/swarm/agents-demo"
./install.sh --project "$HOME/projects/my-project" --no-start
docker compose --env-file deploy/install.env up -d --wait
```

`deploy/install.env` is private and ignored by Git. The installer refuses to
replace an active Compose service. Stop missions and agents deliberately before
reinstallation.

### Stable local launcher

For native Linux development, use `./swarm.sh start --root /path/to/project`. The launcher builds the canonical binary, initializes the project and opens the authenticated browser automatically. `start` reuses its existing server; `restart` replaces only its recorded process after checking PID, start time, executable and command. Missions, project data and agents are retained. An unrelated listener is never killed. Stop a legacy server explicitly before the first managed start.

Commands: `start`, `restart`, `stop`, `status`, `logs`, `open`, `build`. Use the same root with every command. The stable default URL is `http://127.0.0.1:18792/`. Options: `--root`, `--address`, `--binary`, `--startup-timeout`, `--stop-timeout`, `--no-open`, `--mask-cifs`. Environment: `SWARM_PROJECT_ROOT`, `SWARM_WEB_ADDRESS`, `SWARM_BINARY`, `SWARM_BROWSER`. Requires Python 3, Rust/Cargo and a C compiler for building, and `xdg-open` for browser launch. `--mask-cifs` needs `bwrap` and only masks the host share inside the server's mount namespace.

`configure --root PROJECT --address ADDRESS` persists the project, address and mount-mask choice in Git-ignored `deploy/local-web.json`; subsequent commands reuse them. `adopt --pid PID --root PROJECT --binary BINARY --address ADDRESS` can take ownership of a known legacy server only when its full process command matches exactly. No name-based process killing or project data deletion occurs.

Authentication remains enabled. `open` opens the native login page; it does not transmit the private key automatically. Cookie lifetime is the persisted Admin setting `web_cookie_max_age_seconds` in `.swarm/engine-settings.json` (initial30days), not the historical `.swarm/web-session.json`. Restart and sign in again after changing the server policy. The key is selected by exact listener address from the private `.swarm` directory. Removing it while stopped revokes that credential; normal restarts preserve it. Origin and CSRF checks remain enforced. Local lifecycle files stay under `.swarm/local-web/`; the launcher stops its server, not agents. Docker remains a separate lifecycle.

### Network access

Swarm listens on loopback only. Compose uses `network_mode: host`, without a
published `ports:` mapping. This recipe targets a local Docker Engine on Linux;
Docker Desktop, Windows and remote Docker engines are not qualified here.
Do not change the listener to `0.0.0.0`: Swarm refuses it.

For a remote Linux server, run this from your workstation:

```sh
ssh -L 18787:127.0.0.1:18787 user@server
```

Then open `http://127.0.0.1:18787/login` locally and use the corresponding private local key. Keep the key private.

## Configure AI providers

For text APIs, open **AI and connections → Add an AI connection**, enter a compatible
`/chat/completions` service URL, exact model ID and any required key. Test and save.
These connections can prepare, plan and review; they do not automatically gain
file editing tools.

![Completed Add an AI connection form, before saving](../screenshots/en/connexion.png)

*Actual capture of the completed form (example local provider, empty key field): neither tested nor saved; "Connection not tested in this form" is shown. No key is visible. Select **Test connection** then **Save connection**; saving does not prove the service responds.*

For implementation, install a tool-enabled agent inside the container and
follow its publisher's authentication instructions:

```sh
docker compose --env-file deploy/install.env exec swarm bash
```

For npm-distributed tools, install the official package and a chosen version with
`npm install -g PACKAGE@VERSION`. The npm prefix `/home/swarm/.local` persists and
its `bin` directory is on PATH. Additional system dependencies belong in a derived
image; installation only in a container's writable layer does not survive recreation.

Host-installed commands are not automatically available in the container.
`providers config init` discovers known commands only when it creates the configuration;
it does not overwrite an existing file. After adding a provider, review and update
`/workspace/.swarm/providers.json`. The GLM launcher model adapter recognizes
that executable when installed and configured; recognition is not installation
or a full qualification test.

```sh
docker compose --env-file deploy/install.env exec swarm swarm --root /workspace providers config show
docker compose --env-file deploy/install.env exec swarm swarm --lang en --root /workspace work list
```

## Native installation

Requirements: Linux, Git, Bash, Python 3, Rust/Cargo (validated: 1.96.0), a C compiler and network access to fetch locked Cargo dependencies. From the checkout:

```sh
./install.sh --mode native --bin-dir "$HOME/.local/bin"
"$HOME/.local/bin/swarm" --root /path/to/project init
"$HOME/.local/bin/swarm" --root /path/to/project providers config init
"$HOME/.local/bin/swarm" --root /path/to/project web 127.0.0.1:18787
```

The native installer builds and installs the binary; it does not start the server.
Agent programs must be installed and authenticated separately. Web assets are
embedded; Node.js is needed to rebuild frontend bundles, not simply to run Swarm.

## Persistence, shutdown and upgrades

Before shutdown or upgrade, inspect active missions and agents. Pausing prevents
new starts but does not stop agents already running. Confirm process termination
before backing up or replacing the environment.

Back up the entire project state, referenced reports/evidence and the persistent
agent home. Exports of individual missions are not a replacement for a full backup
of configuration and authentication. Avoid copying a live SQLite database without
its associated transactional state; use a stopped environment for a filesystem backup.

After stopping mission activity:

```sh
docker compose --env-file deploy/install.env stop swarm
docker compose --env-file deploy/install.env down
```

The bind-mounted project and agent-home directories remain. Do not delete them
as part of a routine restart. To upgrade, back up first, update the checkout and
run the installer again. Storage migrations can prevent older binaries from
opening upgraded state; restore a matching backup rather than forcing a downgrade.

## Troubleshooting and verification

- Docker unavailable: check `docker version` and access to the local engine.
- Port occupied: use another `--port`; do not stop an unrelated service.
- Session refused: open `/login` and use the private key for the exact listener address; no secret URL is printed in logs.
- Agent unavailable: check inside the runtime, not only on the host.
- Permission failure: check actual project ownership and the agent's permissions.
- Empty connection list: add your API or install/configure your agent.

```sh
make build test smoke
make test-install
make test-process
```

`make test-install` runs real native installation and a separate Docker build/runtime recipe on isolated projects. They verify compiled identity, bundled methods, persistence across processes/containers, permissions, protected API reads and absence of Go in the runtime image. Fresh evidence/data stays in `.cache`; no shared `deploy/install.env` is modified. A local Docker Engine, Rust/Cargo, a C compiler and Python 3 are required. Temporary containers are removed; images and isolated evidence/data are retained.

Shell/Compose argument handling uses regression doubles, distinct from the actual image recipe. These checks do not qualify the complete Compose lifecycle, Docker login form, provider authentication or sandboxes. No arbitrary global build/recipe watchdog is added; `compose up --wait` keeps the service health checks. Process fixtures do not invoke paid models.

### SQLite initialization and migrations

No database is shipped in Git or the Docker image. `swarm init` creates a fresh Root and private `PROJECT/.swarm/state.db` with mode0600. Rust currently verifies schema37; old or incompatible schemas refuse without invoking Go or silently replaying its former migrations. `init` is not a general Go mission converter. Keep a complete backup and use a migration procedure explicitly qualified for that schema.

To initialize a new Root only:

```sh
docker compose --env-file deploy/install.env run --rm --no-deps swarm init
# Native installation:
swarm --root /path/to/project init
```

Never change `PRAGMA user_version` to force a database to open. Back up all of
`.swarm/`, not only `state.db`: reports, workspaces and configuration also matter.
Automatic backups from some migrations do not replace a complete backup.

### Verifiable backup and rollback

Take the backup after stopping missions and agents, then stop the server or
container. A mission export does not replace the complete backup: it omits part
of the configuration, authentication and workspaces. This native example keeps
all of `.swarm/` without copying a live SQLite database:

```sh
install -d -m 700 /srv/backups/swarm-before-upgrade
tar -C /path/to/project -cpf \
  /srv/backups/swarm-before-upgrade/project-swarm.tar .swarm
tar -C "$HOME/.local/share/swarm" -cpf \
  /srv/backups/swarm-before-upgrade/agents.tar agents
sha256sum /srv/backups/swarm-before-upgrade/*.tar > \
  /srv/backups/swarm-before-upgrade/SHA256SUMS
```

Adapt the second path to `SWARM_AGENT_HOME` in `deploy/install.env`. Run
`sha256sum -c`, keep the archives outside the project, and only then upgrade.
After installing the new binary, with no old server still active:

```sh
swarm --root /path/to/project init
swarm --root /path/to/project --json work list
swarm --root /path/to/project --json automation list
swarm --root /path/to/project --json version
```

A v26 to v27 migration also creates a private
`.swarm/state-pre-v27-*.db` copy. That automatic file excludes the rest of the
project state and does not replace the complete archive above. An inspection
command rejects old storage with `storage_upgrade_required` instead of silently
migrating it.

For rollback, stop the new server and all its agents. Preserve the failed state
under another name, restore the complete archive, agent home and binary that
belong to the same snapshot, then verify hashes before restart. Never change
`PRAGMA user_version`, and never run an old binary against already migrated data.

### Compatible mission archives

These commands use the public archive format; they are not a full backup:

```sh
swarm --root /path/to/project export WORK_ID --output mission.zip
swarm --root /other/project import --input mission.zip
swarm --root /other/project --json automation list
```

Import refuses to overwrite an existing mission and keeps evidence under
`.swarm/imports/`. Imported programs remain disabled: review their target,
schedule, limits and provider before explicitly enabling them. Archive format 1
(mission without automation state) and format 2 (automation included) are
accepted by this candidate; unknown, altered or unsafe-path archives are rejected.

### Documented-candidate screenshots

D01 screenshots of the graph, conflicts/journal and programs are
[listed with hashes in the D02 dossier](../D02-dossier.md#reused-captures).
They cover French/English and State/dark themes on the October 6, 2026 candidate.
D02 reuses them by hash: it does not claim a new browser run or a qualified real
provider.

## First mission: from requirements to launch

1. Open the link printed by the server, then choose **Prepare a project**.
2. Save your requirements and choose an AI configured under **AI and connections**.
3. Review and adopt the proposed brief, then request a plan. Answer open decisions before checking the plan.
4. Review the planner, workers and independent reviewer, including their project directory, models and limits.
5. Choose how results are accepted. Human review requires acceptance after examining evidence; automatic acceptance requires commands that actually prove each criterion.
6. Run the pre-launch checks and authorize the team. Open the mission dashboard, select the launch action, review its summary and confirm.
7. Confirm that an attempt is active. Saved tasks do not mean an agent is running.

![Actual launch in the French interface](../screenshots/installation/mission-lancee-fr.png)

Actual French-interface capture, September 29, 2026: the Administration mission was launched through the web screens. This demonstrates launch, not completion of all eight tasks. Results still require review.

### Four states not to confuse

| State | What you see | What it proves | Capture |
| --- | --- | --- | --- |
| Completed form | Entered values and a "current values" preview before confirmation | Nothing is written: the revision is unchanged | `admin-en-etat.png`, `admin-en-sombre.png` |
| Saved configuration | Revision 1 in the scope and in the history, with author and reason | Values apply to **future starts** | `admin-saved-en-etat.png`, `admin-saved-en-sombre.png` |
| Actual launch | Task in progress, active attempt on the dashboard | An agent started; no result, no acceptance | `mission-lancee-fr.png` (French UI) |
| Closed mission | All results validated against current evidence, root responsibility closed | Required results were accepted; this is more than process termination | [October 1 capture](../screenshots/en/mission-complete-en.png) |

**Current workflow:** team authorization and dashboard launch are separate steps. If nothing starts, read the reported cause before retrying.


## Configure limits before starting agents

Open **Administration** in the cockpit (switch to expert mode if it is hidden), then select the project, mission, role or task scope. Inherited values differ from explicit scope values: **0 means inherited**, not unlimited.

1. Select **Configure this scope** or **Edit this scope**.
2. Enter delays in seconds, tool-call counts and repetition/error limits. Provide a reason.
3. Review the proposed effect and confirm the save. A filled form is not a saved configuration.
4. Check the new revision in the history. Restoring a previous revision creates a new configuration entry; it does not erase consumed operations.
5. Check effective limits for the task before its next launch. An attempt already running keeps the settings assigned when it started.

![English Administration, light theme: values entered before confirmation](../screenshots/installation/admin-en-etat.png)

*Actual screenshot from an isolated local test: a completed form before confirmation, not proof of persistence or launch.*

![The same form in the dark theme](../screenshots/installation/admin-en-sombre.png)

![English Administration, light theme: configuration saved as revision 1](../screenshots/installation/admin-saved-en-etat.png)

*Actual capture, isolated temporary root, September 30, 2026: after confirmation, revision 1 is read back by the CLI (`run-limits show`) and listed in the history. This is a saved configuration, not a launch. The server version badge is visible in the left rail.*

![Saved configuration, dark theme](../screenshots/installation/admin-saved-en-sombre.png)

When explicitly authorized for a mission, **observation mode** retains counters while removing the execution cutoffs covered by that mode. It does not remove provider quotas, review requirements or acceptance conditions. It cannot bypass a provider 429 response. **AI budgets and costs** distinguishes reported costs from unknown costs; unknown does not mean zero.

### Read the same settings from the CLI

Read-only examples; replace the project path and identifiers with your own:

```sh
swarm --root /path/to/project run-limits show project - -
swarm --root /path/to/project run-limits history project - -
swarm --root /path/to/project run-limits effective MISSION_ID worker TASK_ID
```

A dash represents an empty value. `apply` and `rollback` use a JSON file, an expected revision and an event identifier. See the [user guide](USER-GUIDE.md) for the general workflow. The CLI and web use the same engine rules.

## Server version and links to deleted missions

First inspect the binary without initializing a project or opening SQLite:

```sh
swarm version
swarm --version
swarm --json version
```

The two text commands are aliases. Stable JSON places identity under `binary`:
`version`, full `commit` SHA, `modified`, UTC `build_date` and `provenance`.
`devel` is the truthful value when no verified release tag was injected;
`unknown` in text and `null` in JSON mean unavailable data. Do not turn either
value into an assumed release.

`make build`, `./install.sh --mode native` and the Dockerfile all call
`build.sh`. Check each build path after construction:

```sh
make build
./bin/swarm --json version

./install.sh --mode native --bin-dir "$HOME/.local/bin"
"$HOME/.local/bin/swarm" --json version

./install.sh --project "$HOME/projects/my-project" --no-start
docker compose --env-file deploy/install.env run --rm --no-deps swarm --json version
```

For a source-managed server (`bin/swarm` or `bin/swarm-local`), `swarm.sh`
prepares the binary before stopping the instance and assigns a local prerelease
`vMAJOR.MINOR.PATCH-dev.N`. Its base is the next patch after the latest release
declared in `version_history.json`. Changed effective build inputs increment `N`;
identical inputs retain their number and verified binary. Local tracking persists
in `deploy/local-build.json` (Git-ignored), covering actual Rust compiler inputs, effective Cargo features/dependencies, embedded resources and build settings. A failed build or sources
changing during compilation leaves the previous server running.

Update French/English `local_changes` in `version_history.json`, then use:

```sh
./swarm.sh build
./swarm.sh restart --root /path/to/project
```

Configuration retains the address and binary selection; check agents before
restart. `build` can prepare a candidate while the server remains active;
`restart` installs it after stopping only the managed process. An external
prebuilt `--binary` is reused without rebuilding. `SWARM_VERSION` remains an
explicit override; calling `build.sh` directly still uses the exact tag or
`devel` without that variable. After restart, check **Version and what's new**:
actual number, localized changes, binary commit and uncommitted-change disclosure.
A local prerelease creates no Git tag or GitHub release. Local changes remain
separate from published releases; their Git base is not presented as containing
the uncommitted edits.

An explicit release requires a SemVer version, a 40-character SHA, a known
modified state and a UTC date; `SOURCE_DATE_EPOCH` supports reproducible builds.
The Docker build accepts `SWARM_VERSION`, `SWARM_COMMIT`, `SWARM_MODIFIED` and
`SWARM_BUILD_DATE` arguments. Do not advertise a release until its tag and
metadata have been checked.

**Version and what's new** is available in both cockpit and preparation. The
dialog keeps the **running binary** separate from **local sources**: `*` in the
summary describes the binary at build time, while local checkout dirtiness is a
separate source fact. Comparison makes no network request. The embedded release
list comes from `version_history.json` and contains explicitly declared releases;
the UI says when it is empty and links to the complete GitHub commit history.
Escape closes the dialog and restores
focus to its trigger.

![English cockpit, State theme](../screenshots/version-history/cockpit-en-etat.png)

![English preparation page, dark theme](../screenshots/version-history/prepare-en-sombre.png)

The [ten-capture fingerprint manifest](../screenshots/version-history/manifest.json)
covers cockpit/preparation, FR/EN, State/dark, loading and unavailable states.
These are isolated local-journey captures, not proof of a real mission.

After `make build`, installation or a Docker rebuild, restart the server/container
and inspect `version` again. A `git pull` or build does not replace the binary of
an already running process.

A link to a deleted mission shows a clear message and the **Choose a mission**
action, which opens mission management.

## Read the summary and share a diagnostic

Before authorization, the summary shows the owner, workers, reviewer and their resolved models. Plan and planning/review-role caps are separate from execution settings in Administration. Missing prerequisites explain what you need to complete.

**Check before launch** starts no agent. **View check details** opens technical information after the check; Escape or **Close details** returns to the form. Only the subsequent authorization permits eligible launches.

For an interrupted attempt, **Copy diagnostic** prepares a summary with its cause, attempt identifier, version and available action. Technical traces and session links are excluded from the prepared text. If clipboard access is denied, an explicit message tells you to select and copy the displayed text. Review anything you share.

### When a task stops progressing

| Visible state | Next action |
| --- | --- |
| Provider unavailable or quota 429 | Wait until the reported time or configure another authorized provider; raising Swarm limits does not restore provider quota. |
| Report exists but task is not validated | Examine criteria, executed checks and review; a file alone is not acceptance. |
| Configuration changed after checking | Run launch checks again against the new settings before authorization. |
| Active agent without a final result | Open its session and inspect activity; distinguish activity, a result and validation. |

Administration screenshots come from `tests/run_limits_admin_ui.cjs`. Summary and diagnostic checks are reproducible with `tools/verification/t7_prelaunch.py`. They demonstrate controlled local workflows, not autonomous completion by a real provider.


### Summary and diagnostic screenshots

![Pre-launch summary before choosing a provider](../screenshots/installation/summary-en-etat.png)

*Isolated local test: configuration still incomplete. This is neither a saved team nor an active agent.*

![Detailed launch checks, dark theme](../screenshots/installation/preflight-details-en-sombre.png)

*Technical details are available on demand; closing the dialog returns to the summary.*

![Diagnostic from an interrupted test attempt](../screenshots/installation/diagnostic-en-etat.png)

*Errors are deliberately generated by the test fixture. “Diagnostic copied” uses a mocked OS clipboard in this test; this is not evidence of an external share.*

## Errors encountered and how they were resolved

Actual observations from September 29, 2026 (Administration mission driven from the screens). Details: [RETEX](../RETEX-ADMIN-PREPARATION.md) (French).

| Error or friction | Resolution |
| --- | --- |
| Team authorization does not start agents | Then select **Launch mission** on the dashboard and confirm an attempt is active. |
| Automatic validation refuses the plan | It needs one check command per criterion, documentation criteria included: add real commands or choose human review. No placeholder check. |
| A task reports requirements as "undefined" | The context supplied was incomplete: revise the plan to include the definitions, then resume. Consumed attempts remain counted. |
| Independent review interrupted (quote not found) | This is not a validation. Resume the review from the cockpit on the same report; do not force acceptance. |
| Owner gave no final answer before its deadline | Inspect the session activity; resuming does not silently raise limits. |
| "Submit report" button blocked the review | Engine defect, fixed; repair goes through the same button, without editing the database by hand. |

Never edit `.swarm/state.db` directly to work around an error.

## Choose a method after installation

In **Prepare with AI**, use the methods by their user-facing purpose:

- **Analysis and planning**: clarify requirements and propose a plan.
- **Guided workflow — prepare an improvement**: define a change, its criteria and tasks.
- **Examine and improve — prepare the assessment**: prepare the examination scope, risks and checks.
- **Diagnose and fix a problem**: prepare a diagnosis from known facts.

Preparation performs no correction and launches no agent. **Build the
specification** and **Examine the specification** support requirements writing
and gap analysis in native sessions; they are not two extra preparation buttons.

Check the catalogue in the same project root used by your server:

```sh
swarm --root /path/to/project --json prepare methods
```

All four preparation methods are embedded in the binary and work in an empty
project, in native and Docker installations. Swarm creates no `.claude` directory
in your project. For each file, an existing project-root override replaces the
bundled version; an absent file uses the embedded version. Local files must be
regular UTF-8 text, nonempty and at most 128 KiB. Symbolic links, invalid files
and denied access make the method unavailable rather than silently replacing it.
Changing or removing an override changes the context fingerprint. Preparation
remains restricted to analysis and planning.

In Docker, the project root is `/workspace`. Provider setup and plan authorization
remain separate steps. See the [method catalogue](AGENT-METHODS.md) and the
[fresh installation recipe](FRESH-INSTALL.md).

## Recognize the result after launch

![Actual mission result: eight validated results](../screenshots/en/mission-complete-en.png)

*October 1, 2026 capture after closing the Administration mission with human
interventions. It supplements the historical September 29 launch capture; it
is not a new Docker installation test. User-authored mission names remain in French.*

![Current organization and dependency arrows](../screenshots/en/mission-graph-current-en.png)

*Orchestrator on the left, tasks in the middle and reviewer on the right. Solid
arrows show dependencies; dotted arrows show responsibilities and reviewer
handoffs. The overview reduces zoom to show the whole graph.*

The dated September 30 Administration form captures remain isolated tests of
the states described in their captions. The new completion captures show a
later workflow stage; they do not qualify every provider's operation.

For recovery or revision conflicts, see the [engine recovery conditions](ENGINE-RECOVERY.md).

## Target project instructions

After installation, configure instructions from the target project root: [role-specific project profile](PROJECT-PROFILE.md). Configuration does not start a mission.

## Historical Go agent cache — not used by the Rust engine

An agent may be able to read the global Go cache but not write to it inside its
sandbox. A `read-only file system` error targeting that cache does not prove a
code or test failure: compilation may not have started.

The updated engine prepares a reusable cache at
`<workspace>/.swarm/cache/go-build`, checks write access before starting the
worker and passes `GOCACHE` to the provider. For Codex, it also explicitly sets
this value in the command environment. The agent journal records the prepared
path. This covers execution, terminal and dialogue sessions; planners and
reviewers do not receive this setting.

The global cache is preserved. Symbolic links and files replacing cache
directories are rejected. The local cache survives attempts: allow disk space;
there is no automatic purge.

This fix does not grant additional sandbox permissions or resolve socket,
network or Docker daemon access failures. After updating, restart the Swarm
server and check a new attempt's journal and `go env GOCACHE` in its environment.
A `git pull` or a build alone does not update an already running server.

As of October 2, 2026, the full Go suite and targeted race tests pass in the fix
checkout. The mission server now runs this fix. A real Codex worker confirmed the path
with `go env GOCACHE` and built the candidate without manually adding this
setting. The fix has not been published yet.

### D02 candidate screenshots

The fresh October 6 recipe binds the product candidate to [light graph](../screenshots/graph-delivery-d02/en-etat-graph.png), [dark graph](../screenshots/graph-delivery-d02/en-sombre-graph.png), [light programs](../screenshots/graph-delivery-d02/en-etat-programs.png) and [dark programs](../screenshots/graph-delivery-d02/en-sombre-programs.png). These are isolated journeys with no real provider, following migration and rollback checks. See the [D02 dossier](../D02-dossier.md#captures-d02-fraîches--6-octobre-2026).

## Native Linux launcher and on-premise APIs

The repository ships `swarm.sh` and `tools/swarm_local.py`. Requires Python 3,
Rust/Cargo and a C compiler for building, plus `xdg-open` to open the browser. Run from the repository:

```sh
./swarm.sh configure --root /path/to/project
./swarm.sh start
./swarm.sh restart
./swarm.sh status
./swarm.sh open
./swarm.sh logs
./swarm.sh stop
```

Configuration stays in Git-ignored `deploy/local-web.json`. The native default
port is 18792. Without configuration, keep the same `--root` on each command.
Use `--no-open` on a headless host or `--binary /path/to/swarm` for an existing
binary. Only the recorded server is stopped; unrelated listeners are refused.
Project data and keys are retained. Agents are not stopped by this launcher.
Authentication stays enabled and private browser URLs are not printed.

Docker uses Compose instead. The [on-premise override guide](../ON-PREMISE-AI.md)
(French) covers internal CAs, DNS, proxies, mounts and saved connections.

Native SQLite settings are available in **Configure the engine** through `storage_busy_timeout_ms`, `storage_busy_retries` and `storage_busy_retry_delay_ms`. They are persisted and shared by Admin/API/CLI (`swarm engine-settings show|preview|apply`). The [historical SQLite guide](SQLITE-CONTENTION-RECOVERY.md) describes the former Go engine; its `storage-retry` command is not a Rust command.

A project without Git can read compiled version identity: the optional source candidate is explicitly unavailable. Existing/broken repository markers still use the checked Git observer; its errors are not reclassified as absence.
