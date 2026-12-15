"""Prepare a three-way source sync locally. Never push, run upstream code or publish."""
import os
import re
import subprocess
import tomllib
from pathlib import Path


def git(*args):
    return subprocess.check_output(['git', *args], text=True).strip()


def version():
    return tomllib.loads(Path('Cargo.toml').read_text())['workspace']['package']['version']


def stamp(new):
    old = version()
    manifest = Path('Cargo.toml')
    lock = Path('Cargo.lock')
    text = manifest.read_text().replace(f'[workspace.package]\nversion = "{old}"',
                                         f'[workspace.package]\nversion = "{new}"', 1)
    manifest.write_text(text)
    if version() != new:
        raise ValueError('Unexpected workspace version format')
    # Only source-less workspace packages, never similarly versioned registry crates.
    data = lock.read_text()
    for member in tomllib.loads(text)['workspace']['members']:
        package = tomllib.loads((Path(member) / 'Cargo.toml').read_text())['package']
        if package['version'] != {'workspace': True}:
            continue
        name = re.escape(package['name'])
        pattern = rf'(?m)(^name = "{name}"\nversion = "){re.escape(old)}("\n)(?!source = )'
        data, count = re.subn(pattern, rf'\g<1>{new}\2', data)
        if count != 1:
            raise ValueError(f'Unexpected lockfile entry: {member}')
    lock.write_text(data)
    git('add', 'Cargo.toml', 'Cargo.lock')


def prepare():
    head = git('rev-parse', 'HEAD')
    upstream = git('rev-parse', 'FETCH_HEAD')
    base = git('merge-base', head, upstream)
    if base == upstream:
        print('Upstream is already integrated.')
        return
    if git('status', '--porcelain'):
        raise ValueError('Use a clean disposable checkout')
    major, minor, patch = map(int, version().split('.'))
    new = f'{major}.{minor}.{patch + 1}'
    # Normalize only the fork version before merging. This avoids a recurring
    # conflict when upstream changes the workspace version and all lock entries.
    stamp(tomllib.loads(git('show', f'{base}:Cargo.toml'))['workspace']['package']['version'])
    ours = git('commit-tree', git('write-tree'), '-p', head, '-m', 'Temporary version normalization')
    result = subprocess.run(['git', 'merge-tree', '--write-tree', ours, upstream],
                            text=True, stdout=subprocess.PIPE, check=False)
    if result.returncode not in (0, 1):
        raise RuntimeError('merge-tree failed')
    lines = result.stdout.splitlines()
    conflicts = [line.split('\t', 1)[1] for line in lines[1:] if '\t' in line]
    if result.returncode and (not conflicts or any(not p.startswith('.github/') for p in conflicts)):
        print(result.stdout)
        raise RuntimeError('Source conflict: resolve manually before releasing')
    git('read-tree', '--reset', '-u', lines[0])
    # Fork automation must never be replaced by upstream automation.
    git('restore', '--source=HEAD', '--staged', '--worktree', '.github')
    stamp(new)
    for path, marker in [
        ('crates/rf-app/src/installer.rs', 'https://github.com/OracleP5R/rustyfiles'),
        ('crates/rf-app/src/installer.rs', 'pub const APP_ID: &str = "velopack.rustyfiles";'),
        ('build-installer.ps1', "$packageId='rustyfiles'"),
        ('crates/rf-app/src/shell/desktop/view.rs', 'desktop_flashlight'),
        ('crates/rf-app/src/shell/desktop/view.rs', 'desktop_hide_arrows'),
        ('crates/rf-win/src/switcher/hook.rs', 'route_key('),
        ('crates/rf-win/src/dock/launch.rs', 'post_restore('),
    ]:
        if marker not in Path(path).read_text():
            raise ValueError(f'Fork integration missing in {path}: {marker}')
    # Keep upstream ancestry, but do not include the temporary normalization.
    # Deterministic commit IDs let a failed run reuse the same PR safely.
    os.environ['GIT_AUTHOR_DATE'] = os.environ['GIT_COMMITTER_DATE'] = git('show', '-s', '--format=%cI', upstream)
    candidate = git('commit-tree', git('write-tree'), '-p', head, '-p', upstream,
                    '-m', f'Sync gelenmedya/rustyfiles {upstream} for v{new}')
    with open(os.environ['GITHUB_OUTPUT'], 'a') as out:
        print(f'candidate={candidate}\nupstream={upstream}\nversion={new}', file=out)


if __name__ == '__main__':
    prepare()
