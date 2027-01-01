"""Number and qualify local Rust deliveries before replacing any running server.

Cargo's observed default-profile depfiles determine effective inputs. A broader
candidate fingerprint only invalidates cache reuse; unused inputs do not advance
the delivery number. No Go fallback, provider call or external publication.
Caller holds the build lock and preserves source/target exclusivity.
"""
import contextlib
import datetime,hashlib,importlib.util,json,os,re,signal,subprocess,sys,tempfile
from pathlib import Path
import urllib.request


def _fixture_area():
    """Request mode 0700 for the selected qualification work area and return it.

    Inputs: none. Select the module base when it contains a tools directory,
    otherwise Path.home(), then append .swarm-fixtures. This helper imports no
    test helper and retains the existing selection policy.

    mkdir and chmod OSError instances propagate unchanged, including errno and
    cause; no cleanup, retry or alternative location follows refusal. A directory
    may already exist or have been created before an error; no rollback is
    established. Success is not a proof of ownership, ACLs or OS confinement.
    The persisted runtime_temporary_directory setting is not consumed here.
    The caller owns the lifetime of its subsequently created scratch workspace.
    """
    candidate = Path(__file__).resolve().parent.parent
    base = candidate if (candidate / 'tools').is_dir() else Path.home()
    area = base / '.swarm-fixtures'
    area.mkdir(mode=0o700, parents=True, exist_ok=True)
    area.chmod(0o700)
    return area


fixture_area = _fixture_area


def native_builder(source):
    """Load the repository's maintained native builder lazily; configure needs none.

    Import failures propagate before any installation; no alternate engine is used.
    """
    spec=importlib.util.spec_from_file_location('swarm_native_builder',source/'tools/rust-migration/build_native.py')
    module=importlib.util.module_from_spec(spec);spec.loader.exec_module(module)
    return module


def delivery_storage_module():
    """Load the maintained external-storage guard; configure needs none.

    Share the module object already imported by the native collector, when any.
    Import failures propagate: a checkout without the guard prepares nothing.
    """
    directory=str(Path(__file__).resolve().parent/'verification')
    if directory not in sys.path:sys.path.insert(0,directory)
    import delivery_storage
    return delivery_storage


def source_identity(source,effective=None):
    """Hash candidate/effective bytes plus delivery inputs and actual toolchain.

    None selects conservative candidates for cache invalidation only. Supplying
    observed depfile rows selects effective bytes for numbering. Git is observed,
    not authenticated; configuration is bounded by the native collector's limits.
    Missing inputs and tool failures refuse without mutating installed artifacts.
    """
    profile=native_builder(source).profile
    rows=profile.candidates(source) if effective is None else {name:profile.digest(source/name) for name in effective}
    for name in ['build.sh','tools/swarm_version.py','tools/swarm_local.py','tools/rust-migration/build_native.py','tools/verification/verify_native_profile.py','tools/verification/delivery_storage.py','version_history.json']:
        rows[name]=profile.digest(source/name)
    commit=subprocess.check_output(['git','rev-parse','HEAD'],cwd=source,text=True).strip()
    modified=bool(subprocess.check_output(['git','status','--porcelain','--untracked-files=normal'],cwd=source,text=True))
    config={name:os.environ.get(name) for name in ['RUSTFLAGS','CARGO_ENCODED_RUSTFLAGS','RUSTC_WRAPPER','RUSTC_WORKSPACE_WRAPPER','CARGO_BUILD_TARGET','RUSTUP_TOOLCHAIN','CARGO_HOME','LIBSQLITE3_FLAGS']}
    config['cargo']=subprocess.check_output(['cargo','--version'],cwd=source,text=True).strip()
    config['rustc']=subprocess.check_output(['rustc','-vV'],cwd=source,text=True).strip()
    raw=json.dumps(dict(commit=commit,modified=modified,configuration=config,inputs=rows),sort_keys=True).encode()
    return hashlib.sha256(raw).hexdigest(),rows


def _parse_canonical_dev(version):
    """Parse one canonical local dev label 'vM.m.p-dev.N' into integers.

    Private pure parser shared by select_version observed branch. Accepts
    only str; every numeric segment must lack leading zeros; returns the
    tuple (major, minor, patch, counter) or None for any other input. No IO,
    no subprocess, no mutation or authority. Integer conversion can propagate
    ValueError for Python's existing integer representation limits; no new
    limit or interpreter-setting change is introduced here.
    """
    if not isinstance(version, str):
        return None
    match = re.fullmatch(
        r'v(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)-dev\.(0|[1-9][0-9]*)',
        version,
    )
    if match is None:
        return None
    return tuple(int(part) for part in match.groups())


def select_version(published, digest, previous, *, installed=None):
    """Choose a local development label without IO or argument mutation.

    published is a string in the existing base-label form (including optional
    -/+ suffix); its next patch defines the target family. digest is the plain
    effective-source digest string. previous is a source-specific prior record,
    or None. Caller qualification of that record is not performed here.

    installed=None preserves the old three-argument behavior, including relaxed
    prior counters and historical exception types. A supplied observation must
    be a dict with exactly version (canonical vM.m.p-dev.N, no leading zeros)
    and binary_sha256 (64 lowercase hex characters). A present prior record in
    this branch needs a canonical version; its image hash must be canonical
    when a same-version/same-digest comparison consumes it.

    Installed or prior families above the target refuse. A prior in a lower
    family contributes no counter to the target. An installed lower family
    needs no counter floor: an unchanged target-family prior can be retained,
    even at zero; otherwise normal new allocation starts at one or advances
    the target-family prior. With installed in the target family, new allocation
    is above its counter and advances a changed-digest target-family prior.
    Same-digest priors above the observed counter retain their label; at equal
    counters retention also requires the same image hash. All other cases use
    max(target-family prior counter + 1, observed counter + 1), ignoring a prior
    in another family. Without a usable prior, allocate from the applicable floor.

    Invalid string bases, malformed observations/prior versions/consumed hashes
    and incompatible families raise ValueError. Wrong published types retain
    re.fullmatch's TypeError; int conversion may propagate Python's existing
    representation-limit ValueError. No interpreter limit is introduced or changed.

    The caller owes fresh owned-image capture under lifecycle/build locks,
    prior qualification and a post-build version check. These labels authenticate
    no source or actor and grant no release or installation authority. The
    function itself reads no environment, starts no process and mutates no data.
    prepare/main/cache/override capture is not wired to installed in this increment.
    """
    match = re.fullmatch(
        r"v(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)(?:[-+].*)?",
        published,
    )
    if not match:
        raise ValueError("A valid published base version is required")
    major, minor, patch = map(int, match.groups())
    prefix = f"v{major}.{minor}.{patch + 1}-dev."
    target = (major, minor, patch + 1)
    if installed is None:
        # Legacy three-argument path, preserved verbatim; do not tighten.
        previous = previous or {}
        prior = previous.get("version", "")
        if prior.startswith(prefix) and prior[len(prefix):].isdigit():
            if previous.get("source_digest") == digest:
                return prior
            return prefix + str(int(prior[len(prefix):]) + 1)
        return prefix + "1"
    if not isinstance(installed, dict):
        raise ValueError('installed observation must be a dict carrying exactly the keys version and binary_sha256')
    if set(installed.keys()) != {'version', 'binary_sha256'}:
        raise ValueError('installed observation must contain exactly the keys version and binary_sha256')
    observed = _parse_canonical_dev(installed['version'])
    if observed is None:
        raise ValueError('installed version must be a canonical local dev label vM.m.p-dev.N without leading-zero segments')
    observed_hash = installed['binary_sha256']
    if not isinstance(observed_hash, str) or not re.fullmatch(r'[0-9a-f]{64}', observed_hash):
        raise ValueError('installed binary_sha256 must be a 64-character lowercase hex string')
    if observed[:3] > target:
        raise ValueError('installed image family is above the next patch of the published base; refusing to invent a new release lineage')
    floor = observed[3] + 1 if observed[:3] == target else 1
    if previous is not None and not isinstance(previous, dict):
        raise ValueError('previous must be a dict or None when an installed observation is given')
    if previous is not None:
        if 'version' not in previous:
            raise ValueError('previous record is present without a version; refusing to replace history with an absent-record default')
        prior = _parse_canonical_dev(previous['version'])
        if prior is None:
            raise ValueError('previous version must be a canonical local dev label vM.m.p-dev.N; refusing an unsafe or unorderable prior value')
        if prior[:3] > target:
            raise ValueError('previous record family is above the target family; lineage resolution is required instead of a silently invented default')
        if prior[:3] == target:
            digest_same = previous.get('source_digest') == digest
            if observed[:3] == target:
                if prior[3] > observed[3] and digest_same:
                    return previous['version']
                if prior[3] == observed[3] and digest_same:
                    prior_hash = previous.get('binary_sha256')
                    if not isinstance(prior_hash, str) or not re.fullmatch(r'[0-9a-f]{64}', prior_hash):
                        raise ValueError('previous record claims the installed version without a canonical 64-character lowercase binary_sha256; refusing an incoherent prior record')
                    if prior_hash == observed_hash:
                        return previous['version']
            elif digest_same:
                # Prior sits in the target family while the observed image is
                # in a lower family: the prior is already ordered above the
                # observation, so the legacy same-digest rule applies.
                return previous['version']
            return prefix + str(max(prior[3] + 1, floor))
    return prefix + str(floor)



def session_request(address,root,path):
    """Construct a local cookie-authenticated native request; never log its token.

    Reject symlinks/public/nonowned credentials before sending them. A caller
    must already own the server/listener; a pathname alone proves no identity.
    """
    import stat
    key=root/'.swarm'/('web-session-'+hashlib.sha256(address.encode()).hexdigest()[:16])
    descriptor=os.open(key,os.O_RDONLY|os.O_NOFOLLOW)
    with os.fdopen(descriptor,'r') as stream:
        info=os.fstat(stream.fileno())
        if not stat.S_ISREG(info.st_mode) or info.st_uid!=os.getuid() or info.st_mode&0o077:
            raise ValueError('Private owned session credential required')
        token=stream.read().strip()
    if not re.fullmatch('session-[A-Za-z0-9_-]{24}',token):
        raise ValueError('Invalid native session credential')
    return urllib.request.Request('http://'+address+path,headers={'Cookie':'swarm_session_'+hashlib.sha256(address.encode()).hexdigest()[:12]+'='+token})


def verify_candidate(candidate,version,notes,metadata=None,*,probe_area=None):
    """Probe actual protected Rust metadata in an isolated Root, then drain SIGINT.

    Optional metadata binds every declared binary field, not only its version.
    Callers under an external delivery supply their admitted probe_area; both
    temporaries stay there. Otherwise both use the qualification work area, so
    neither can reach the system default temporary directory. The candidate's
    own TMPDIR, TMP and TEMP point there as well.
    No live datastore/provider is used. Initialization/bootstrap/HTTP/close errors
    refuse qualification, retain the previous server and preserve original causes.
    No global verification watchdog is invented. Per-request timeout only bounds
    one local probe; launcher startup policy separately owns startup waiting.
    The 5 s per-request bound is a measured workstation floor: the isolated
    candidate's first native-version answer took 1.06 s to 3.75 s under load
    (2026-12-05 delivery measurements), so the previous 1 s bound refused
    healthy candidates on a busy machine while the candidate itself answered
    correctly and stopped cleanly on SIGINT.
    """
    print('Vérification isolée du serveur Rust et de sa version…',flush=True)
    area=probe_area if probe_area is not None else fixture_area()
    environment={**os.environ,**dict.fromkeys(('TMPDIR','TMP','TEMP'),str(area))}
    with tempfile.TemporaryDirectory(prefix='swarm-native-delivery-', dir=area) as temporary:
        root=Path(temporary)
        subprocess.run([str(candidate),'--root',str(root),'init'],check=True,stdout=subprocess.DEVNULL,env=environment)
        with tempfile.TemporaryFile(dir=area) as errors:
            app=subprocess.Popen([str(candidate),'--root',str(root),'--json','web','127.0.0.1:0'],stdout=subprocess.PIPE,stderr=errors,text=True,env=environment)
            try:
                first=app.stdout.readline()
                if not first:raise RuntimeError('Native candidate exited before listener announcement')
                bound=json.loads(first)
                if bound.get('event')!='web-bound':raise ValueError('Native listener announcement invalid')
                request=session_request(bound['address'],root,'/api/v1/native-version')
                with urllib.request.urlopen(request,timeout=5) as response:actual=json.load(response)
                if actual['binary']['version']!=version or actual['history'].get('local_changes')!=notes:
                    raise ValueError('Native candidate version/notes mismatch')
                if metadata is not None and actual['binary']!={**{k:v for k,v in metadata.items() if k!='schema_version'},'provenance':'injected'}:
                    raise ValueError('Native candidate metadata mismatch')
            finally:
                if app.poll() is None:app.send_signal(signal.SIGINT)
                # Keep draining observations while shutdown completes; no pipe deadlock.
                app.communicate()
                if app.returncode!=0:
                    failure=RuntimeError('Native candidate did not stop cleanly')
                    primary=sys.exception()
                    if primary is not None:raise BaseExceptionGroup('Native verification and shutdown failed',[primary,failure])
                    raise failure


def prepare(source,binary,*,installed=None):
    """Prepare a qualified candidate while holding its external volume, if any.

    See _prepare for the contract. Every descriptor is closed on success and on
    refusal. The superseded candidate is not removed here: the caller decides,
    then calls retire_superseded.
    """
    with contextlib.ExitStack() as volume:return _prepare(source,binary,installed,volume)


def retire_superseded(source,binary,state):
    """Retire every candidate the accepted record supersedes; return the outcomes.

    Call it after the last refusal, under the build lock. The list includes the
    candidates of earlier refused deliveries. delivery_storage.retire_previous
    keeps any candidate it cannot verify and says why, one entry at a time. When an
    external volume is required but the accepted record is a reused local one,
    nothing is written or removed: the record keeps its list for the next external
    delivery.
    """
    entries=state.get('superseded') or []
    if not entries:return []
    storage=delivery_storage_module()
    if state.get('delivery_storage')!='external-v1' and storage.external_required(source,storage.selected_target(source),state):
        # Files already gone need no deferral, hence no message.
        named=[(entry,entry.get('artifact') if isinstance(entry,dict) else None) for entry in entries]
        return [dict(previous=entry,candidate=path,status='retained',reason='superseded-retirement-deferred') for entry,path in named if not isinstance(path,str) or os.path.lexists(path)]
    publish=native_builder(source).profile.publish
    return [row for row in (storage.retire_previous(source,binary,entry,state,publish) for entry in entries) if row is not None]


def _prepare(source,binary,installed,volume):
    """Build/freeze/probe Rust before a live stop; return a staged path and record.

    Caller owns the build lock and source/target exclusivity. The optional
    keyword-only installed DTO carries version and binary_sha256 from a fresh
    owned image under lifecycle/build locks; this function captures no server.
    None preserves legacy numbering/cache/loading and error precedence. A dual
    qualification/publication and cleanup failure now retains both original
    causes in a BaseExceptionGroup in either branch; cleanup success rethrows
    the original primary. No retry, provider call or fallback engine is added.

    With a DTO, the pure selector validates its schema, hash, canonical dev label
    and target family. A direct history read distinguishes missing files from
    present null/invalid records and propagates other IO/JSON errors. Present
    history needs schema 2/rust, a canonical image hash and nonempty source digest;
    the existing source-contained _read_prepared checks must return that same
    record before numbering/cache use and again for cache reuse. Missing/tampered
    proof or changed history refuses; observed failures never use the legacy
    missing-cache-proof rebuild fallback. Digest fields remain local record facts,
    not signed provenance or an independently authenticated source graph.

    Both predicted and actual numbering consume the DTO. Cached reuse additionally
    requires the selector to retain the qualified prior label. SWARM_VERSION keeps
    its existing syntax gate and must be a comparable canonical dev label above
    the observation; equality is admitted only by a qualified same-image cache.
    Labels grant no installation or OS-confinement authority. The actual caller
    still owes capture freshness and a post-build version/identity recheck.
    The managed launcher supplies this DTO for a fresh preparation with an
    active owned server and retains both bracketing observations; a stopped
    server keeps the legacy call. This producer performs no capture itself.

    Validation may already read manifest/history/source/toolchain facts. Exact
    observed dependencies determine numbering; changed graphs can require the
    existing corrected-number build. Effective inputs, delivery tools/notes, Git
    and toolchain must remain stable; this is no atomic filesystem lease. The
    installed image is untouched. Staging/evidence directories can already exist
    after a failure. Before state publication the prior record remains; a state
    publish/durability error can have changed that record and proves no rollback.
    Retained evidence and both primary/cleanup causes describe those limits.

    When delivery_storage.external_required says so, admission precedes any build
    and its refusal leaves no receipt, image or candidate in the checkout. The
    receipts, then the frozen image and the probe Root, go to the admitted volume,
    which stays open and is admitted again, for writing, before the record names
    it. The record also lists the staged candidates it supersedes. Only the
    adjacent staged candidate is local. A failure removes that candidate unless
    the record already names it. An unchanged local record stays reusable after
    a volume is declared, since reuse writes nothing; the next build is external.
    """
    manifest=json.loads((source/'version_history.json').read_text());notes=manifest.get('local_changes')
    valid=isinstance(notes,dict) and isinstance(notes.get('items'),list) and bool(notes['items'])
    if valid:valid=all(isinstance(item,dict) and all(isinstance(item.get(lang),str) and item[lang].strip() for lang in ['fr','en']) for item in [notes.get('summary'),*notes['items']])
    if not valid:raise ValueError('Update version_history.json local_changes in French and English')
    builder=native_builder(source);profile=builder.profile
    candidate_digest,_=source_identity(source)
    # Empty effective selection binds delivery tools/notes, Git and toolchain,
    # while unused candidates remain only a cache-invalidation inventory.
    delivery_digest,_=source_identity(source,{})
    state_path=source/'deploy/local-build.json'
    if installed is None:
        # Preserve legacy record loading and exception precedence exactly.
        previous=json.loads(state_path.read_text()) if state_path.exists() else None
        numbering_previous=previous
        if previous and (previous.get('schema_version')!=2 or previous.get('engine')!='rust'):previous=None
    else:
        # A successful read is a present record, even JSON null. Do not use a
        # metadata predicate that can hide a read failure as absent history.
        try:
            previous=json.loads(state_path.read_text())
        except FileNotFoundError:
            previous=None
            previous_present=False
        else:
            previous_present=True
        numbering_previous=previous
    published=manifest['releases'][0]['version'] if manifest.get('releases') else 'v0.0.0'
    override=os.environ.get('SWARM_VERSION')
    if override is not None and not builder.release(override):raise ValueError('Invalid SWARM_VERSION')
    if installed is not None:
        select_version(published,candidate_digest,None,installed=installed)
        if override is not None:
            override_label=_parse_canonical_dev(override)
            if override_label is None:
                raise ValueError('SWARM_VERSION must be a canonical comparable dev label vM.m.p-dev.N when an installed observation is supplied')
            if override_label<_parse_canonical_dev(installed['version']):
                raise ValueError('SWARM_VERSION is older than the observed installed version; refusing to build or reuse a downgrade')
        if previous_present:
            if not isinstance(previous,dict) or previous.get('schema_version')!=2 or previous.get('engine')!='rust' or not isinstance(previous.get('binary_sha256'),str) or not re.fullmatch('[0-9a-f]{64}',previous['binary_sha256']):
                raise ValueError('an installed observation requires a present schema-2 rust previous record with a canonical lowercase binary_sha256; refusing to treat an invalid, empty or legacy record as absent')
            if not isinstance(previous.get('source_digest'),str) or not previous['source_digest']:
                raise ValueError('an observed source history requires a nonempty source_digest; refusing an absent or invalid equality witness')
            if _read_prepared(source,previous['binary_sha256'])[0]!=previous:
                raise ValueError('deploy/local-build.json changed while its record was being qualified; refusing changed history instead of selecting an unrelated record')
    if previous and previous.get('candidate_digest')==candidate_digest and (override is None or override==previous['version']) and (installed is None or select_version(published,previous['source_digest'],previous,installed=installed)==previous['version']):
        for artifact in [binary,Path(previous['artifact'])]:
            if artifact.is_file() and profile.digest(artifact)==previous['binary_sha256']:
                try:
                    checked=_read_prepared(source,previous['binary_sha256'])
                    if installed is not None and checked[0]!=previous:
                        raise ValueError('deploy/local-build.json changed during cache qualification; refusing changed history')
                except FileNotFoundError:
                    if installed is not None:raise
                    print('Preuves de livraison absentes ; reconstruction qualifiée requise.',flush=True)
                    break
                print('Version Rust locale inchangée : '+previous['version'],flush=True)
                return artifact,previous
    if installed is not None and override is not None and _parse_canonical_dev(override)==_parse_canonical_dev(installed['version']):
        raise ValueError('SWARM_VERSION equal to the observed installed version is only servable by reusing a qualified cached image whose binary_sha256 equals the observation; refusing to build an equal label for an unknown or different image')
    storage=delivery_storage_module()
    target=storage.selected_target(source)
    # The raw record decides: numbering may ignore an unknown or legacy schema,
    # which must not turn an external delivery back into a local one.
    recorded=storage.recorded_delivery(source)
    external=storage.external_required(source,target,recorded)
    if external:
        evidence=storage.create_evidence(source,target)
        recheck=volume.enter_context(storage.held(source,evidence,writable=True))
    else:
        evidence_base=source/'.cache/local-delivery';evidence_base.mkdir(parents=True,exist_ok=True)
        evidence=Path(tempfile.mkdtemp(prefix='rust-',dir=evidence_base))
        print('Aucun volume externe déclaré : preuves conservées dans '+str(evidence_base),flush=True)
    prior_effective=previous.get('effective_inputs') if previous else None
    predicted=source_identity(source,prior_effective)[0] if prior_effective and all((source/n).is_file() for n in prior_effective) else 'new-effective-inputs'
    if override is not None:
        version=override
    elif installed is None:
        version=select_version(published,predicted,numbering_previous)
    else:
        version=select_version(published,predicted,numbering_previous,installed=installed)
    print('Construction Rust : '+version,flush=True)
    build_result='build'
    built=builder.build(source,evidence/build_result,target,version)
    actual=json.loads((evidence/'build/profile/after.json').read_text())
    digest,inputs=source_identity(source,actual)
    if any(inputs.get(name)!=value for name,value in actual.items()):
        raise RuntimeError('Native effective inputs changed after qualified build; previous server retained')
    if override is not None:
        selected=override
    elif installed is None:
        selected=select_version(published,digest,numbering_previous)
    else:
        selected=select_version(published,digest,numbering_previous,installed=installed)
    if selected!=version:
        version=selected
        build_result='corrected-number'
        built=builder.build(source,evidence/build_result,target,version)
        corrected=json.loads((evidence/'corrected-number/profile/after.json').read_text())
        if corrected!=actual:raise RuntimeError('Native effective inputs changed during corrected-number build')
    # Refresh the broad cache key before the final actual-input/control checks.
    # Unused tests may change; qualified sources and delivery facts may not.
    candidate_digest,_=source_identity(source)
    if source_identity(source,{})[0]!=delivery_digest or source_identity(source,actual)[0]!=digest:
        raise RuntimeError('Native inputs changed during build; previous server retained')
    frozen=Path(built['binary']);binary.parent.mkdir(parents=True,exist_ok=True)
    fd,name=tempfile.mkstemp(prefix=binary.name+'.candidate-',dir=binary.parent);os.close(fd);candidate=Path(name)
    try:
        profile.publish(candidate,frozen.read_bytes());candidate.chmod(0o700)
        verify_candidate(candidate,version,notes,probe_area=evidence if external else None)
        state=dict(schema_version=2,engine='rust',version=version,source_digest=digest,candidate_digest=candidate_digest,effective_inputs=actual,inputs=inputs,binary_sha256=profile.digest(candidate),artifact=str(candidate),binary=built['metadata'],evidence=str(evidence),prepared_at=datetime.datetime.now(datetime.timezone.utc).isoformat())
        state['build_result']=build_result
        superseded=storage.unretired(binary,recorded)
        if superseded:state['superseded']=superseded
        if external:
            state.update(delivery_storage='external-v1',source=str(source.resolve()))
            recheck()
        state_path.parent.mkdir(parents=True,exist_ok=True)
        profile.publish(state_path,json.dumps(state,indent=2)+'\n')
        print('Livraison Rust locale préparée : '+version,flush=True)
        return candidate,state
    except BaseException as primary:
        try:
            storage.discard_candidate(source,candidate)
        except BaseException as cleanup:
            raise BaseExceptionGroup('Native preparation and candidate cleanup failed', [primary, cleanup])
        raise


def _read_prepared(source,expected_sha):
    """Read and validate retained qualification without staging or live changes.

    Returns state, builder, image bytes, notes, metadata and effective inventory.
    Missing files propagate FileNotFoundError; incoherence/refusal propagates its
    original error. Caller owns lifecycle/build locks. No probe, provider or write.
    An external record is read only from swarm-evidence on its admitted volume, by
    the checkout it names (older records name none), and its image only beside its
    own profile; a local record keeps its two checkout directories.
    """
    import tarfile
    source=source.resolve()
    if not re.fullmatch('[0-9a-f]{64}',expected_sha):raise ValueError('prepared-build-sha256-required')
    state=json.loads((source/'deploy/local-build.json').read_bytes())
    if state.get('schema_version')!=2 or state.get('engine')!='rust' or state.get('binary_sha256')!=expected_sha:
        raise ValueError('prepared-build-selection-mismatch')
    evidence=Path(state['evidence']).resolve()
    external=state.get('delivery_storage')=='external-v1'
    step=state.get('build_result','build')
    if step not in ('build','corrected-number'):raise ValueError('prepared-build-result-path-invalid')
    if external:
        mount,_=delivery_storage_module().admitted_evidence(source,evidence)
        if not evidence.is_relative_to(mount/'swarm-evidence') or state.get('source',str(source))!=str(source):
            raise ValueError('prepared-build-evidence-outside-source')
    elif not evidence.is_relative_to(source/'.cache/local-delivery'):raise ValueError('prepared-build-evidence-outside-source')
    built=json.loads((evidence/step/'result.json').read_bytes())
    profile_path=Path(built['profile']).resolve()
    if not profile_path.is_relative_to(evidence):raise ValueError('prepared-build-profile-outside-evidence')
    checked=json.loads(profile_path.read_bytes())
    if built.get('status')!='VERIFIED_NATIVE_CANDIDATE' or checked.get('status')!='VERIFIED_DEFAULT_NATIVE_PROFILE':raise ValueError('prepared-build-unqualified')
    if built.get('sha256')!=expected_sha or checked.get('sha256')!=expected_sha or built.get('metadata')!=state.get('binary') or state.get('version')!=built['metadata'].get('version'):raise ValueError('prepared-build-receipt-mismatch')
    if not all(checked.get(key) is True for key in ['all_core_features_empty','all_core_test_false','no_fixture_feature','actual_dependencies_stable']):raise ValueError('prepared-build-profile-refused')
    if checked.get('native_build_metadata',{}).get('present') is not True or not built.get('metadata_sha256') or checked['native_build_metadata'].get('sha256')!=built['metadata_sha256']:raise ValueError('prepared-build-metadata-record-mismatch')
    builder=native_builder(source);profile=builder.profile
    frozen=Path(built['binary']).resolve()
    if external:
        expected=evidence/step/'profile'/('swarm-rust-'+expected_sha)
        if (profile_path!=expected.parent/'result.json' or frozen!=expected
                or checked.get('binary')!=str(expected) or frozen.stat().st_dev!=evidence.stat().st_dev):
            raise ValueError('prepared-build-external-artifact-mismatch')
    elif not frozen.is_relative_to(source/'.cache/rust-migration-binaries'):raise ValueError('prepared-build-artifact-mismatch')
    if profile.digest(frozen)!=expected_sha:raise ValueError('prepared-build-artifact-mismatch')
    after=json.loads((profile_path.parent/'after.json').read_bytes())
    if state.get('effective_inputs')!=after:raise ValueError('prepared-build-input-record-mismatch')
    archive_path=profile_path.parent/'effective-sources.tar.gz'
    proof=checked.get('effective_sources_archived',{})
    if proof.get('sha256')!=profile.digest(archive_path) or proof.get('all_members_verified') is not True:raise ValueError('prepared-build-archive-mismatch')
    with tarfile.open(archive_path,'r:gz') as archive:
        members=archive.getmembers()
        if len(members)!=len(after) or set(m.name for m in members)!=set(after):raise ValueError('prepared-build-archive-inventory')
        for member in members:
            if not member.isfile() or hashlib.sha256(archive.extractfile(member).read()).hexdigest()!=after[member.name]:raise ValueError('prepared-build-archive-bytes')
        notes=json.loads(archive.extractfile('version_history.json').read())['local_changes']
    raw=frozen.read_bytes()
    if hashlib.sha256(raw).hexdigest()!=expected_sha:raise ValueError('prepared-build-artifact-changed')
    return state,builder,raw,notes,built['metadata'],after


def prepare_recorded(source,binary,expected_sha):
    """Stage the exact last qualified source build without recompiling hot sources.

    Caller holds the existing build/lifecycle locks and explicitly supplies its
    reviewed binary SHA256. Validate the retained normal-profile record, archived
    inputs, metadata and real protected version/notes before any live stop. Current
    source changes remain pending; they neither invalidate this frozen proof nor
    become installed. This is local artifact integrity, not signed provenance,
    authorization, global acceptance or a rollback operation. No provider calls.
    Missing/tampered evidence refuses, preserving the current binary and server.
    The returned adjacent temporary is replaced through the normal lifecycle path.
    Under an external delivery the probe Root uses the admitted writable volume;
    its refusal precedes staging. The volume stays open during the probe and is
    admitted again before the selection is returned; a refusal removes this copy.
    """
    with contextlib.ExitStack() as volume:return _prepare_recorded(source,binary,expected_sha,volume)


def _prepare_recorded(source,binary,expected_sha,volume):
    """Stage and probe the selected image; see prepare_recorded for the contract."""
    state,builder,raw,notes,metadata,after=_read_prepared(source,expected_sha)
    probe_area=None;recheck=lambda:None
    storage=delivery_storage_module()
    if storage.external_required(source,previous=state):
        _,probe_area=storage.admitted_evidence(source,writable=True)
        recheck=volume.enter_context(storage.held(source,probe_area,writable=True))
    source=source.resolve();profile=builder.profile
    binary.parent.mkdir(parents=True,exist_ok=True)
    fd,name=tempfile.mkstemp(prefix=binary.name+'.candidate-',dir=binary.parent);os.close(fd);candidate=Path(name)
    try:
        profile.publish(candidate,raw);candidate.chmod(0o700)
        verify_candidate(candidate,state['version'],notes,metadata,probe_area=probe_area)
        recheck()
        changed=sum(not (source/name).is_file() or profile.digest(source/name)!=sha for name,sha in after.items())
        print('Candidat Rust qualifié sélectionné : '+state['version']+' · SHA256 '+expected_sha,flush=True)
        print('Entrées compilées modifiées depuis ce candidat, non installées : '+str(changed),flush=True)
        return candidate,state
    except BaseException as primary:
        try:candidate.unlink(missing_ok=True)
        except BaseException as cleanup:raise BaseExceptionGroup('Prepared staging and candidate cleanup failed',[primary,cleanup])
        raise


def require_prepared_not_older(installed,selected,installed_sha,selected_sha):
    """Refuse a fresh or preselected managed downgrade before an owned stop.

    Equal exact binary hashes are the same image. Otherwise both local dev labels
    must be canonical comparable numeric versions; older/unknown labels refuse.
    These labels order local deliveries, never prove source or actor identity.
    The historical prepared-build error identifiers stay unchanged for callers.
    """
    if installed_sha==selected_sha:return
    pattern=r'v(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)-dev\.(0|[1-9][0-9]*)'
    a=re.fullmatch(pattern,installed);b=re.fullmatch(pattern,selected)
    if not a or not b:raise ValueError('prepared-build-version-comparison-unavailable')
    if tuple(map(int,b.groups()))<tuple(map(int,a.groups())):raise ValueError('prepared-build-downgrade-refused')
