#!/usr/bin/env python3
"""Qualify a default native Cargo build and freeze its exact executable.

Bind source bytes before compilation, then check actual depfiles and artifact
features, not an all-features workspace. Literal includes and web/frontend files
are candidates only: depfiles decide the effective set. Every effective source
is archived and verified so later concurrent edits cannot erase replay inputs.
Checkout-local Cargo config is also prebound/archived even when depfiles omit it;
its bytes and declared environment do not prove actual C flags or capabilities.
No process graph sandbox,
independent review, installation, paid provider, retry or global watchdog.
"""
import argparse,contextlib,hashlib,importlib.util,json,os,re,shlex,stat,subprocess,tempfile,tarfile
from pathlib import Path
import sys

# Native entry-point imports must not create checkout caches before admission.
if __name__ == '__main__':
    sys.dont_write_bytecode = True
sys.path.insert(0,str(Path(__file__).resolve().parent))
import delivery_storage

_storage_spec=importlib.util.spec_from_file_location('native_build_storage',Path(__file__).with_name('build_storage.py'))
storage=importlib.util.module_from_spec(_storage_spec);_storage_spec.loader.exec_module(storage)
_outcome_spec=importlib.util.spec_from_file_location('native_build_outcome',Path(__file__).with_name('native_build_outcome.py'))
outcomes=importlib.util.module_from_spec(_outcome_spec);_outcome_spec.loader.exec_module(outcomes)


def require(condition,reason):
    """Reject a missing proof even under Python -O; never return an empty PASS."""
    if not condition:raise ValueError(reason)


def digest(path):
    """Hash complete observed bytes; this proves neither origin nor authority."""
    with path.open('rb') as stream:return hashlib.file_digest(stream,'sha256').hexdigest()


def publish(path,data):
    """Publish adjacent verified/fsynced bytes atomically; preserve existing data.

    A rename followed by sync failure remains applied/uncertain, not rollback.
    Failure keeps its original cause; callers retain the enclosing evidence Root.
    """
    if isinstance(data,str):data=data.encode()
    descriptor,name=tempfile.mkstemp(dir=path.parent,prefix='.'+path.name+'.')
    with os.fdopen(descriptor,'wb') as stream:
        stream.write(data);stream.flush();os.fsync(stream.fileno())
    require(Path(name).read_bytes()==data,'profile-publish-readback')
    os.replace(name,path)
    directory=os.open(path.parent,os.O_DIRECTORY)
    try:os.fsync(directory)
    finally:os.close(directory)


def manifest(root,paths):
    """Require regular existing inputs within the checkout, with canonical keys.

    This handles effective depfile paths; unresolved/external inputs cannot be
    silently omitted. No source content or private environment values is printed.
    """
    values={}
    for path in paths:
        path=path.resolve();require(path.is_file() and path.is_relative_to(root),'profile-input-absent-or-external')
        values[str(path.relative_to(root))]=digest(path)
    return values


CARGO_CONFIG_NAMES=('.cargo/config','.cargo/config.toml')
CARGO_SUPPORT_NAMES=('.cargo/storage-policy.json','tools/verification/cargo_space_guard.py','.cargo/external-targets.json','tools/verification/build_storage.py','tools/verification/native_build_outcome.py')


def cargo_config_inputs(root):
    """Return checkout-local Cargo configuration and admission-tool input bytes.

    Both Cargo filename spellings are retained if present; Cargo resolves their
    precedence. Aliased/symlinked config paths refuse: their canonical manifest
    key could otherwise hide config removal. Missing historical config is valid.
    The optional local admission wrapper/policy are retained when present, even
    though rustc depfiles omit them. Their drift/removal invalidates reuse just
    like config drift; absent historical support files remain compatible.
    External Cargo home/ancestor absence is checked by cargo_home_admitted;
    C compiler flags are not authenticated by this local inventory. Exact
    config bytes are evidence, not runtime proof.
    """
    paths=[root/name for name in (*CARGO_CONFIG_NAMES,*CARGO_SUPPORT_NAMES)
           if (root/name).exists() or (root/name).is_symlink()]
    require(all(path.resolve()==path for path in paths),'profile-cargo-config-symlink-unsupported')
    return paths


def config_manifest(inputs):
    """Select Cargo config/wrapper/policy input hashes, preserving historical absence."""
    return {name:inputs[name] for name in (*CARGO_CONFIG_NAMES,*CARGO_SUPPORT_NAMES) if name in inputs}



PROFILE_OVERRIDES=('RUSTFLAGS','CARGO_ENCODED_RUSTFLAGS','RUSTC_WRAPPER',
                   'RUSTC_WORKSPACE_WRAPPER','CARGO_BUILD_TARGET','RUSTUP_TOOLCHAIN','CARGO_HOME')
HOME_CONFIG_NAMES=('config','config.toml')


def _absent_config(path):
    """Reject existing configuration, including a dangling symlink; do not read secrets."""
    try:path.lstat()
    except FileNotFoundError:return
    raise ValueError('profile-cargo-unapproved-config')


@contextlib.contextmanager
def cargo_home_admitted(root,raw,admission):
    """Hold an explicitly admitted external dependency cache for the actual Cargo call.

    Local legacy builds retain their default home. An external build requires a
    private canonical home on the admitted volume. It may contain dependencies,
    but neither Cargo configuration spelling nor ancestor config is admitted.
    Recheck identity and absence after execution, including a failed child.
    These checks constrain placement and observed bytes, not a same-UID sandbox.
    """
    if not raw:
        require(admission.entry is None,'profile-external-cargo-home-required')
        yield None
        return
    require(admission.entry is not None,'profile-ambient-compiler-override')
    path=storage.canonical(raw);mount=Path(admission.entry['mountpoint'])
    require(path!=mount and path.is_relative_to(mount) and path.resolve()==path,'profile-cargo-home-path-invalid')
    descriptor=os.open(path,os.O_RDONLY|os.O_DIRECTORY|os.O_NOFOLLOW)
    with storage._closing(lambda:os.close(descriptor)):
        info=os.fstat(descriptor)
        identity=(info.st_dev,info.st_ino)
        ancestors=[]
        for parent in root.parents:
            config=parent/'.cargo'
            ancestors.append(str(config))
        def check():
            import cargo_space_guard
            admission.check()
            minimum=cargo_space_guard.load_policy(root/'.cargo/storage-policy.json')['minimum_free_bytes']
            cargo_space_guard.check_space([root,admission.target,path],minimum)
            require(path.resolve()==path and (path.stat().st_dev,path.stat().st_ino)==identity
                    and (os.fstat(descriptor).st_dev,os.fstat(descriptor).st_ino)==identity
                    and info.st_dev==os.fstat(admission.fds[0]).st_dev,'profile-cargo-home-identity-changed')
            for parent in (path,*path.parents):
                current=parent.stat()
                require(stat.S_ISDIR(current.st_mode) and not current.st_mode&0o022
                        and current.st_uid==os.getuid(),'profile-cargo-home-not-private')
                if parent==mount:break
            for name in HOME_CONFIG_NAMES:
                try:os.stat(name,dir_fd=descriptor,follow_symlinks=False)
                except FileNotFoundError:continue
                raise ValueError('profile-cargo-unapproved-config')
            for config in map(Path,ancestors):
                require(not config.is_symlink(),'profile-cargo-unapproved-config')
                for name in HOME_CONFIG_NAMES:_absent_config(config/name)
        check()
        proof=dict(path=str(path),mountpoint=str(mount),uuid=admission.entry['uuid'],
                   device=identity[0],inode=identity[1],config_absent=list(HOME_CONFIG_NAMES),
                   ancestor_config_directories=ancestors)
        with storage._closing(check):yield proof


def verify_compiler_invocation(root,call,reason='profile-ambient-compiler-override'):
    """Validate recorded override presence and an additive external-cache witness.

    Historical records with all overrides false remain accepted. A true home
    flag requires the structured admission record; other overrides still refuse.
    This validates recorded structure, not the authenticity of an old receipt.
    """
    presence=call.get('ambient_override_presence')
    require(isinstance(presence,dict) and set(presence)==set(PROFILE_OVERRIDES)
            and all(type(value) is bool for value in presence.values())
            and not any(presence[key] for key in PROFILE_OVERRIDES if key!='CARGO_HOME'),reason)
    proof=call.get('cargo_home_admission')
    if not presence['CARGO_HOME']:
        require(proof is None,reason)
        return None
    target=call.get('storage_admission')
    require(isinstance(target,dict) and target.get('mode')=='registered-external'
            and isinstance(target.get('mount'),dict) and target.get('held_directory_fds') is True,reason)
    mount=target['mount']
    require(isinstance(proof,dict) and set(proof)=={'path','mountpoint','uuid','device','inode','config_absent','ancestor_config_directories'},reason)
    require(proof['mountpoint']==mount.get('target') and proof['uuid']==mount.get('uuid')
            and isinstance(proof['uuid'],str) and bool(proof['uuid'])
            and type(proof['device']) is int and proof['device']==target.get('anchor_device')
            and type(proof['inode']) is int and proof['inode']>0
            and proof['config_absent']==list(HOME_CONFIG_NAMES)
            and proof['ancestor_config_directories']==[str(parent/'.cargo') for parent in root.parents],reason)
    path=storage.canonical(proof['path']);anchor=storage.canonical(proof['mountpoint'])
    require(path!=anchor and path.is_relative_to(anchor),reason)
    return proof


def verify_config_invocation(root,call):
    """Bind declared prebuild config and relevant pre-Cargo environment.

    New configs require explicit invocation declarations. Historical invocations
    with no checkout config may omit these additive fields. This validates the
    retained record, not its authenticity or Cargo's eventual C flags.
    """
    current=manifest(root,cargo_config_inputs(root))
    if current or 'cargo_config_inputs' in call:
        require(call.get('cargo_config_inputs')==current,'profile-invocation-config-mismatch')
    if current or 'cargo_environment_before_config' in call:
        environment=call.get('cargo_environment_before_config')
        require(isinstance(environment,dict) and set(environment)=={'LIBSQLITE3_FLAGS'}
                and (environment['LIBSQLITE3_FLAGS'] is None or isinstance(environment['LIBSQLITE3_FLAGS'],str)),
                'profile-invocation-config-environment-missing-or-invalid')
    return current


def dependencies(root,depfile):
    """Read the actual Cargo Make depfile and all workspace manifest inputs.

    Linux paths follow the observed Cargo escaping; unsupported/missing data
    refuses. Checkout-local Cargo config is an effective invocation input even
    when rustc depfiles omit it. This is not an arbitrary compiler parser.
    """
    lines=depfile.read_text().splitlines();require(bool(lines) and ': ' in lines[0],'profile-depfile-invalid')
    paths=[Path(p) for p in shlex.split(lines[0].split(': ',1)[1])]
    paths += [root/'rust/Cargo.toml',root/'rust/Cargo.lock',*(root/'rust/crates').glob('*/Cargo.toml'),*cargo_config_inputs(root)]
    return manifest(root,paths)


def candidates(root,prior=None):
    """Prebind candidate bytes before Cargo, including newly added embeds.

    Literal include syntax is recognized conservatively; candidate discovery is
    not proof of complete compilation. Actual postbuild depfiles must be a subset
    with identical hashes. Prior depfiles cannot enlarge the declared input set:
    the optional prior argument is retained only for call compatibility. An old
    build output is not producer authority. Unused candidate changes do not prove
    source drift in the effective build. Unknown/generated includes require a
    diagnosed producer contract and fresh evidence, never admission from a cache.
    Local Cargo config is prebound independently of Rust include discovery.
    """
    paths={root/'rust/Cargo.toml',root/'rust/Cargo.lock',*(root/'rust/crates').glob('*/Cargo.toml'),*cargo_config_inputs(root)}
    rust=set((root/'rust/crates').glob('*/src/**/*.rs'))
    rust.update((root/'rust/crates').glob('*/build.rs'));paths.update(rust)
    for folder in ['web','frontend']:
        paths.update(p for p in (root/folder).rglob('*') if p.is_file())
    for source in rust:
        for match in re.finditer(r'include_(?:str|bytes)!\s*\(\s*("(?:[^"\\]|\\.)*")',source.read_text()):
            try:relative=json.loads(match[1])
            except json.JSONDecodeError:continue
            path=(source.parent/relative).resolve()
            if path.is_file() and path.is_relative_to(root):paths.add(path)
    bound=manifest(root,paths)
    return bound


def effective_unchanged(root,before,actual):
    """Require every actual compiled input to have its original prebuild bytes.

    Extra candidates are not promoted to actual dependencies. A missing newly
    effective file or a changed used file refuses without inventing a baseline.
    Cargo config removal/appearance also refuses, unlike unused candidates.
    """
    require(config_manifest(before)==config_manifest(actual),'profile-cargo-config-changed-or-removed')
    missing=[name for name in actual if name not in before]
    changed=[name for name,value in actual.items() if name in before and before[name]!=value]
    require(not missing,'profile-effective-input-not-prebound:'+','.join(missing))
    require(not changed,'profile-effective-input-changed:'+','.join(changed))
    require(all(digest(root/name)==value for name,value in actual.items()),'profile-effective-input-changed-after-read')


def archive_effective_sources(root,out,actual):
    """Retain every effective input byte, validating contents and post-read state.

    Only prebound effective compiler/config inputs, not runtime Roots or all
    dirty source candidates. Cargo configuration is retained even without a
    corresponding rustc depfile entry; it does not prove observed C flags.
    Adjacent temporary archive is verified before replacement; failures retain
    originals and refuse qualification. Hashes are integrity, not authenticity.
    No guessed payload ceiling or copy of the development checkout is introduced.
    """
    descriptor,temporary=tempfile.mkstemp(dir=out,prefix='.effective-sources-')
    os.close(descriptor);temporary=Path(temporary)
    with tarfile.open(temporary,'w:gz') as archive:
        for name,sha in actual.items():
            require(digest(root/name)==sha,'profile-archive-source-changed')
            archive.add(root/name,arcname=name,recursive=False)
    with tarfile.open(temporary,'r:gz') as archive:
        names=archive.getnames()
        require(len(names)==len(actual) and set(names)==set(actual),'profile-archive-members')
        for name,sha in actual.items():
            require(hashlib.sha256(archive.extractfile(name).read()).hexdigest()==sha,'profile-archive-bytes')
    require(all(digest(root/name)==sha for name,sha in actual.items()),'profile-source-changed-after-archive')
    publish(out/'effective-sources.tar.gz',temporary.read_bytes());temporary.unlink()
    proof=dict(inputs=len(actual),sha256=digest(out/'effective-sources.tar.gz'),all_members_verified=True,source_stable_after_archive=True)
    publish(out/'effective-sources.json',json.dumps(proof,indent=2)+'\n')
    return proof


def build_metadata_binding(environment):
    """Bind presence and exact compiler declaration bytes without logging values.

    This is a declared invocation input only, not proof rustc consumed it. The
    public binary version recipe separately verifies consumption. Missing and
    present-empty differ; malformed declarations are refused by the binary.
    No runtime environment or credential is copied to the public result.
    """
    raw=environment.get('SWARM_NATIVE_BUILD_METADATA')
    return dict(present=raw is not None,sha256=None if raw is None else hashlib.sha256(raw.encode()).hexdigest())


def run(root,out,target):
    """Admit/hold default-local or explicitly registered external temporary output.

    External identity/configuration refusals precede Cargo and cannot fall back.
    The installed/frozen executable and source/evidence ownership stay local;
    build outputs on the external volume remain temporary compilation caches.
    """
    with storage.admitted(root,target) as admission:
        return _run_admitted(root,out,target,admission)


def fingerprint_path(target, artifact):
    """Locate the fingerprint matching Cargo's reported library and profile.

    Accept the observed Cargo build-directory and legacy deps layouts only.
    Reject foreign or ambiguous paths before the caller reads the fingerprint.
    """
    name=artifact['target']['name']
    libraries=[Path(p) for p in artifact['filenames'] if p.endswith('.rlib')]
    require(len(libraries)==1,'profile-library-count')
    library=libraries[0]
    match=re.fullmatch(r'lib'+re.escape(name)+r'-([a-f0-9]+)\.rlib',library.name)
    require(match is not None,'profile-library-name')
    package=name.replace('_','-')
    debug=target/'debug'
    build=debug/'build'/package/match[1]
    if library.parent==build/'out':
        path=build/'fingerprint'/f'lib-{name}.json'
    else:
        require(library.parent==debug/'deps','profile-library-outside-known-layout')
        path=debug/'.fingerprint'/f'{package}-{match[1]}'/f'lib-{name}.json'
    require(path.resolve()==path,'profile-fingerprint-path-changed')
    return path


def _run_admitted(root,out,target,admission):
    """Build offline/locked without fixture features, retain exact observations.

    This command does not install or restart. Cargo/manifest/IO/qualification
    failures preserve stdout/stderr and leave the build unqualified. The caller
    must keep sources stable and avoid competing writers to this target directory.
    """
    out.mkdir(parents=False,exist_ok=False,mode=0o700)
    publish(out/'method.py',Path(__file__).read_bytes())
    try:
        target_proof=admission.check()
        publish(out/'storage-admission.json',json.dumps(target_proof,indent=2)+'\n')
        depfile=target/'debug/swarm-rust.d';before=candidates(root)
        publish(out/'before.json',json.dumps(before,indent=2)+'\n')
        env={**os.environ,'CARGO_PROFILE_DEV_DEBUG':'0','CARGO_PROFILE_TEST_DEBUG':'0','CARGO_INCREMENTAL':'0'}
        if admission.entry is None:env['CARGO_TARGET_DIR']=str(target)
        metadata=build_metadata_binding(env)
        presence={key:bool(env.get(key)) for key in PROFILE_OVERRIDES}
        require(not any(presence[key] for key in PROFILE_OVERRIDES if key!='CARGO_HOME'),'profile-ambient-compiler-override')
        args=['cargo','build','--manifest-path','rust/Cargo.toml','--offline','--locked','-p','swarm-cli','--bin','swarm-rust','--message-format=json']
        placement=storage.external_environment(root,admission,env) if admission.entry else contextlib.nullcontext((env,None))
        with placement as (env,external_proof), cargo_home_admitted(root,env.get('CARGO_HOME'),admission) as home:
            invocation=dict(argv=args,cwd=str(root),target_dir=str(target),storage_admission=target_proof,native_build_metadata=metadata,ambient_override_presence=presence,cargo_home_admission=home,cargo_storage_environment=external_proof,cargo_config_inputs=config_manifest(before),cargo_environment_before_config={'LIBSQLITE3_FLAGS':env.get('LIBSQLITE3_FLAGS')},profile_environment={key:env[key] for key in ['CARGO_PROFILE_DEV_DEBUG','CARGO_PROFILE_TEST_DEBUG','CARGO_INCREMENTAL']},global_watchdog=None)
            verify_compiler_invocation(root,invocation)
            publish(out/'invocation.json',json.dumps(invocation,indent=2)+'\n')
            result=outcomes.execute(args,out=out,name='cargo',admission=admission,publish=publish,digest=digest,failure_code='profile-cargo-failed',cwd=root,env=env)
        require(result.returncode==0,'profile-cargo-failed')
        events=[json.loads(line) for line in (out/'cargo.stdout').read_text().splitlines()]
        require(any(e.get('reason')=='build-finished' and e.get('success') is True for e in events),'profile-build-finished-missing')
        artifacts=[e for e in events if e.get('reason')=='compiler-artifact'];require(bool(artifacts),'profile-no-artifacts')
        for artifact in artifacts:require(not set(artifact['features'])&{'test-fixtures','test-util'},'profile-fixture-feature')
        selected=[e for e in artifacts if e['target']['name'] in ['swarm_engine','swarm_web','swarm_cli','swarm-rust']]
        require(len(selected)==4 and all(not e['profile']['test'] and e['features']==[] for e in selected),'profile-core-artifacts-invalid')
        fingerprints={}
        for artifact in selected:
            if artifact['target']['name']=='swarm-rust':continue
            path=fingerprint_path(target,artifact)
            value=json.loads(path.read_bytes())
            require(value['rustflags']==[],'profile-compiler-flags')
            fingerprints[str(path.relative_to(root)) if path.is_relative_to(root) else str(path)]=dict(sha256=digest(path),features=value['features'],rustflags=value['rustflags'],compile_kind=value['compile_kind'])
        actual=dependencies(root,depfile);publish(out/'after.json',json.dumps(actual,indent=2)+'\n');effective_unchanged(root,before,actual)
        source_archive=archive_effective_sources(root,out,actual)
        binary=Path(next(e for e in selected if e['target']['name']=='swarm-rust')['executable']);raw=binary.read_bytes();sha=hashlib.sha256(raw).hexdigest();frozen=delivery_storage.frozen_path(root,out,sha);frozen.parent.mkdir(parents=True,exist_ok=True)
        if frozen.exists():require(digest(frozen)==sha,'profile-frozen-binary-mismatch')
        else:publish(frozen,raw);frozen.chmod(0o700)
        require(digest(frozen)==sha,'profile-frozen-readback')
        proof=dict(storage_admission=admission.check(),native_build_metadata=metadata,status='VERIFIED_DEFAULT_NATIVE_PROFILE',binary=str(frozen.relative_to(root) if frozen.is_relative_to(root) else frozen),sha256=sha,artifacts_observed=len(artifacts),selected_core_artifacts=4,all_core_features_empty=True,all_core_test_false=True,no_fixture_feature=True,ambient_override_presence=presence,cargo_home_admission=home,cargo_storage_environment=external_proof,actual_dependencies_stable=True,cargo_config_inputs=config_manifest(actual),configuration_scope='Checkout config bytes and declared pre-Cargo environment; not observed C flags or runtime capability',effective_sources_archived=source_archive,installed=False,global_watchdog=None)
        publish(out/'artifacts.json',json.dumps(selected,indent=2)+'\n');publish(out/'fingerprints.json',json.dumps(fingerprints,indent=2)+'\n');publish(out/'result.json',json.dumps(proof,indent=2)+'\n');return proof
    except BaseException as error:
        try:publish(out/'failure.json',json.dumps(dict(status='FAIL',**outcomes.failure_document(error),scope='Build unqualified; inspect original Cargo channels',global_watchdog=None),indent=2)+'\n')
        except BaseException as secondary:raise BaseExceptionGroup('Qualification and evidence publication failed',[error,secondary])
        raise


def main():
    """Qualify the explicit checkout/cache/output, without hidden execution caps."""
    parser=argparse.ArgumentParser(description=__doc__);parser.add_argument('--root',type=Path,default=Path.cwd());parser.add_argument('--target-dir',type=Path);parser.add_argument('--output',type=Path,required=True);args=parser.parse_args();root=args.root.resolve();target=(args.target_dir or root/'rust/target/r97').resolve();print(json.dumps(run(root,args.output.resolve(),target)),flush=True)


if __name__=='__main__':main()
