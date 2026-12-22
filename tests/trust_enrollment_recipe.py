"""Admit enrollment recipes before the generic runner creates output or scratch.

Use only the operator's registered external target, evidence parent and fixture
area. Hold descriptors for the synchronous children. This is placement checking,
not protection against a hostile process with the same UID.
"""
from contextlib import contextmanager, ExitStack
import json
import os
from pathlib import Path
import subprocess
import sys

ROOT = Path(__file__).resolve().parents[1]
sys.path.insert(0, str(ROOT / 'tools/verification'))
import build_storage
import cargo_space_guard
import fixture_area
import recipe


@contextmanager
def admission(parent):
    """Hold an owned private evidence parent and verify runner scratch before writes.

    A missing or ambiguous path, wrong registered volume or possible fallback
    fails before the evidence child is allocated. Recheck identities on exit.
    """
    parent = Path(parent)
    target = Path(os.environ['CARGO_TARGET_DIR'])
    policy = json.loads((Path.home() / '.config/swarm/recipe-storage.json').read_bytes())
    mount = Path(policy['mountpoint'])
    area = fixture_area.configured_area(ROOT)
    if not parent.is_absolute() or parent.resolve() != parent or not parent.is_dir():
        raise ValueError('invalid enrollment evidence parent')
    # The shared Cargo admission may provision absent target components.
    # Require existing directories, checked policy and capacity first.
    if not target.is_absolute() or target.resolve() != target or not target.is_dir():
        raise ValueError('existing enrollment target required')
    registered, _ = build_storage.load_policy(ROOT)
    entry = next((t for t in registered['targets'] if t['path'] == str(target)), None)
    if not entry or any(entry[k] != policy[k] for k in ('uuid', 'mountpoint', 'fstype')):
        raise ValueError('unregistered enrollment volume')
    observed = build_storage.observe_mount(mount)
    if any(observed[k] != policy[k] for k in ('uuid', 'fstype')):
        raise ValueError('enrollment mount mismatch')
    minimum = max(policy['minimum_free_bytes'], cargo_space_guard.load_policy()['minimum_free_bytes'])
    cargo_space_guard.check_space([ROOT, mount, target, parent, area], minimum)
    with ExitStack() as stack:
        guard = stack.enter_context(build_storage.admitted(ROOT, target))
        if not guard.entry or any(guard.entry[k] != policy[k] for k in ('uuid', 'mountpoint', 'fstype')):
            raise ValueError('enrollment storage policy mismatch')
        stack.enter_context(build_storage.external_environment(ROOT, guard, os.environ))
        held = {}
        for folder, base in [(parent, mount / 'swarm-evidence'), (area, mount / 'tmp')]:
            if (not folder.is_relative_to(base) or folder == base or folder.resolve() != folder
                    or not recipe._ancestor_modes_private(folder)):
                raise ValueError('enrollment destination outside private storage')
            fd = os.open(folder, os.O_RDONLY | os.O_DIRECTORY | os.O_NOFOLLOW)
            stack.callback(os.close, fd)
            held[folder] = fd
        scratch = area / 'runner-tmp'
        if scratch.is_symlink() or (scratch.exists() and not recipe._ancestor_modes_private(scratch)):
            raise ValueError('unsafe enrollment runner scratch')

        def check():
            """Refuse replaced folders, changed ownership, exposed files or stale mounts."""
            guard.check()
            for folder, fd in held.items():
                stat = os.fstat(fd)
                if (stat.st_dev != mount.stat().st_dev or stat.st_uid != os.getuid()
                        or stat.st_mode & 0o077 or not os.path.samestat(stat, folder.stat())):
                    raise ValueError('enrollment directory changed or not private')

        check()
        try:
            yield
        finally:
            check()


def main():
    """Run the selected permanent recipe under admission and propagate its status."""
    name, output = sys.argv[1:]
    if name not in ('trust-enrollment-rust', 'trust-enrollment-transport-rust',
                    'trust-native-enrolled-rust'):
        raise ValueError('unknown enrollment recipe')
    path = Path(output)
    if not path.is_absolute() or path.resolve() != path or path.exists():
        raise ValueError('fresh absolute recipe output required')
    with admission(path.parent):
        subprocess.run([sys.executable, '-B', 'tools/verification/recipe.py', 'run',
                        '--recipe', f'tools/verification/recipes/{name}.json',
                        '--output', str(path)], cwd=ROOT, check=True,
                       env=dict(os.environ, SWARM_ENROLLMENT_OUTPUT=str(path.parent)))


if __name__ == '__main__':
    main()
