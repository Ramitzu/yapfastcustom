"""Apply this checkout's local Windows package, with a verified rollback copy."""
import argparse
from contextlib import closing
from datetime import datetime
import hashlib
import json
import os
from pathlib import Path, PurePosixPath
import shutil
import sqlite3
import struct
import subprocess
import tempfile
import zipfile

from release_package import ROOT, digest


def stream_digest(stream):
    return hashlib.file_digest(stream, 'sha256').hexdigest()


def checked_files(directory):
    for path in directory.rglob('*'):
        if path.is_symlink() or path.is_junction():
            raise ValueError('A backup folder contains a link; nothing will be replaced.')
        if path.is_file():
            yield path


def backup(installation, data, destination):
    expected = {}
    with zipfile.ZipFile(destination, 'x', zipfile.ZIP_DEFLATED, compresslevel=1,
                         strict_timestamps=False) as archive:
        for label, directory in [('app', installation), ('data', data)]:
            for path in checked_files(directory):
                name = label + '/' + path.relative_to(directory).as_posix()
                expected[name] = digest(path)
                with path.open('rb') as stream:
                    sqlite = stream.read(16) == b'SQLite format 3\x00'
                if sqlite:
                    with closing(sqlite3.connect(path.as_uri() + '?mode=ro', uri=True)) as database:
                        if database.execute('PRAGMA integrity_check').fetchall() != [('ok',)]:
                            raise ValueError('Database integrity check failed; nothing will be replaced.')
                archive.write(path, name)
        archive.writestr('backup-manifest.json', json.dumps(expected, indent=2))
    with zipfile.ZipFile(destination) as archive:
        if archive.testzip() is not None or 'app/yapfast.exe' not in expected:
            raise ValueError('Backup verification failed; nothing will be replaced.')
        for name, checksum in expected.items():
            with archive.open(name) as stream:
                if stream_digest(stream) != checksum:
                    raise ValueError('Backup hash mismatch; nothing will be replaced.')
    destination.with_suffix('.sha256').write_text(digest(destination) + '\n', encoding='utf-8')


def prepare(package, staging):
    checksums = dict(line.split('  ', 1)[::-1] for line in (package / 'SHA256SUMS.txt').read_text().splitlines())
    portable = [name for name in checksums if name.endswith('-windows-x64.zip')]
    if len(portable) != 1:
        raise ValueError('Expected exactly one local portable package.')
    for name, checksum in checksums.items():
        if Path(name).name != name or digest(package / name) != checksum:
            raise ValueError('Local package checksum mismatch; nothing will be changed.')
    with zipfile.ZipFile(package / portable[0]) as archive:
        names = archive.namelist()
        roots = {PurePosixPath(name).parts[0] for name in names}
        if len(roots) != 1 or archive.testzip() is not None:
            raise ValueError('Invalid local package.')
        for name in names:
            if '\\' in name or ':' in name or '..' in PurePosixPath(name).parts or name.startswith('/'):
                raise ValueError('Unsafe path in local package.')
        archive.extractall(staging)
    payload = staging / roots.pop()
    build = json.loads((payload / 'BUILD.json').read_text())
    source = package / f"Yapfast-{build['version']}-source.zip"
    if (not build.get('unpublished_local_build') or build.get('flavour') != 'discord'
            or digest(source) != build['source_archive_sha256']
            or digest(payload / 'yapfast.exe') != build['executable_sha256']):
        raise ValueError('The package does not match its local build metadata.')
    for name in ['SOURCE.txt', 'LICENSE.txt', 'THIRD-PARTY.json', 'licenses']:
        if not (payload / name).exists():
            raise ValueError('Required source or dependency notices are missing.')
    with (payload / 'yapfast.exe').open('rb') as stream:
        header = stream.read(64)
        if header[:2] != b'MZ':
            raise ValueError('Expected a Windows executable.')
        stream.seek(struct.unpack_from('<I', header, 60)[0])
        if stream.read(6) != b'PE\x00\x00\x64\x86':
            raise ValueError('Expected a Windows x64 executable.')
    return payload, build


def stop_app(executable):
    # The installed path, not the process name alone, selects what may stop.
    command = r"""$ErrorActionPreference='Stop'
if (Get-CimInstance Win32_Process -Filter "Name='yapfast.exe'" | Where-Object {
    $_.ExecutablePath -eq $env:YAPFAST_UPDATE_EXE -and $_.CommandLine -match '--data-dir'
}) {throw 'This updater supports the default Yapfast data folder only; nothing was stopped.'}
Get-Process yapfast -ErrorAction SilentlyContinue | Where-Object {$_.Path -eq $env:YAPFAST_UPDATE_EXE} | ForEach-Object {
    Stop-Process -Id $_.Id -Force
    if (!$_.WaitForExit(10000)) {throw 'Yapfast did not stop.'}
}
exit 0"""
    subprocess.run(['powershell.exe', '-NoProfile', '-Command', command], check=True,
                   env=dict(os.environ, YAPFAST_UPDATE_EXE=str(executable)),
                   creationflags=subprocess.CREATE_NO_WINDOW)


def start_app(executable):
    process = subprocess.Popen([str(executable), '--background'], cwd=executable.parent,
                               creationflags=subprocess.CREATE_NO_WINDOW)
    try:
        process.wait(timeout=2)
    except subprocess.TimeoutExpired:
        return
    raise RuntimeError('Yapfast exited during startup. Check its local log before trying again.')


def install(payload, installation, data, backups):
    if any(path.is_symlink() or path.is_junction() for path in (installation, data, backups)):
        raise ValueError('Installation, settings and backup folders must not be links.')
    installation, data, backups = (path.resolve() for path in (installation, data, backups))
    executable = installation / 'yapfast.exe'
    if installation.name != 'Yapfast' or not executable.is_file() or installation.is_junction():
        raise ValueError('Expected an existing Yapfast installation.')
    if data == installation or data.is_relative_to(installation) or backups.is_relative_to(installation) or backups.is_relative_to(data):
        raise ValueError('Installation, settings and backup folders must be separate.')
    files = list(checked_files(payload))
    added = [installation / path.relative_to(payload) for path in files
             if not (installation / path.relative_to(payload)).exists()]
    backups.mkdir(parents=True, exist_ok=True)
    snapshot = backups / ('yapfast-' + datetime.now().strftime('%Y%m%d-%H%M%S-%f') + '.zip')
    stop_app(executable)
    try:
        backup(installation, data, snapshot)
    except BaseException:
        start_app(executable)
        raise
    print(f'Backup verified: {snapshot}', flush=True)
    try:
        for path in files:
            target = installation / path.relative_to(payload)
            target.parent.mkdir(parents=True, exist_ok=True)
            shutil.copy2(path, target)
            if digest(target) != digest(path):
                raise ValueError('Installed file verification failed.')
        start_app(executable)
    except BaseException:
        stop_app(executable)
        with zipfile.ZipFile(snapshot) as archive:
            expected = json.loads(archive.read('backup-manifest.json'))
            for item in archive.infolist():
                for prefix, directory in [('app/', installation), ('data/', data)]:
                    if not item.filename.startswith(prefix):
                        continue
                    target = directory / item.filename.removeprefix(prefix)
                    target.parent.mkdir(parents=True, exist_ok=True)
                    with archive.open(item) as source, target.open('wb') as output:
                        shutil.copyfileobj(source, output)
                    if digest(target) != expected[item.filename]:
                        raise ValueError('Rollback verification failed. Keep the backup and restart manually.')
            for path in checked_files(data):
                if 'data/' + path.relative_to(data).as_posix() not in expected:
                    path.unlink()
        for path in added:
            path.unlink(missing_ok=True)
        start_app(executable)
        raise
    return snapshot


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('package', type=Path)
    args = parser.parse_args()
    current = subprocess.check_output(['git', 'rev-parse', 'HEAD'], cwd=ROOT, text=True).strip()
    local = Path(os.environ['LOCALAPPDATA'])
    work = ROOT / '.local/updates'
    work.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(prefix='apply-', dir=work) as temporary:
        payload, build = prepare(args.package.resolve(), Path(temporary))
        if build['git_commit'] != current:
            raise ValueError('The package is not from this checkout\'s current commit.')
        result = subprocess.run([str(payload / 'yapfast.exe'), '--smoke-test'],
                                creationflags=subprocess.CREATE_NO_WINDOW)
        if result.returncode:
            raise ValueError('The new executable failed its launch check; nothing was changed.')
        install(payload, local / 'Programs/Yapfast', local / 'yapfast/Yapfast/data',
                ROOT / '.local/backups/local-updates')
    print(f"Updated Yapfast {build['version']} from local commit {current[:7]}.")
    print('Yapfast restarted in the tray. Nothing was downloaded from GitHub or published.')


if __name__ == '__main__':
    try:
        main()
    except Exception as error:
        raise SystemExit(str(error)) from None
