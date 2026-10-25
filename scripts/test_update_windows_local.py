"""Local update transaction checks; never touches the installed app or account."""
from contextlib import closing
from pathlib import Path
import os
import shutil
import sqlite3
import tempfile
import unittest
from unittest.mock import patch
import zipfile

import update_windows_local as updater


class LocalUpdateTests(unittest.TestCase):
    def setUp(self):
        scratch = updater.ROOT / '.local/updater-tests'
        scratch.mkdir(parents=True, exist_ok=True)
        self.temporary = tempfile.TemporaryDirectory(dir=scratch)
        self.root = Path(self.temporary.name)
        self.app, self.data = self.root / 'Yapfast', self.root / 'data'
        self.app.mkdir()
        self.data.mkdir()
        (self.app / 'yapfast.exe').write_bytes(b'old working app')
        (self.app / 'uninstall.dat').write_bytes(b'keep installer registration')
        (self.data / 'layout.json').write_text('{"binding":"keep"}')
        with closing(sqlite3.connect(self.data / 'state.sqlite')) as db:
            db.execute('CREATE TABLE setting(value TEXT)')
            db.execute("INSERT INTO setting VALUES ('keep')")
            db.commit()
        self.payload = self.root / 'payload'
        self.payload.mkdir()
        (self.payload / 'yapfast.exe').write_bytes(b'new app')
        (self.payload / 'added.txt').write_text('new file')
        (self.payload / 'BUILD.json').write_text('{}')
        self.stop = patch.object(updater, 'stop_app').start()
        self.start = patch.object(updater, 'start_app').start()
        self.addCleanup(patch.stopall)
        self.addCleanup(self.temporary.cleanup)

    def test_update_preserves_settings_and_uninstaller_and_verifies_backup(self):
        saved = updater.install(self.payload, self.app, self.data, self.root / 'backups')
        self.assertEqual((self.app / 'yapfast.exe').read_bytes(), b'new app')
        self.assertEqual((self.app / 'uninstall.dat').read_bytes(), b'keep installer registration')
        self.assertEqual((self.data / 'layout.json').read_text(), '{"binding":"keep"}')
        self.assertEqual(saved.with_suffix('.sha256').read_text().strip(), updater.digest(saved))
        with zipfile.ZipFile(saved) as archive:
            self.assertIsNone(archive.testzip())
            self.assertEqual(archive.read('app/yapfast.exe'), b'old working app')
            self.assertIn('data/state.sqlite', archive.namelist())
        self.stop.assert_called_once_with(self.app / 'yapfast.exe')
        self.start.assert_called_once_with(self.app / 'yapfast.exe')

    def test_partial_copy_failure_restores_old_files_and_removes_added_files(self):
        copy = shutil.copy2
        def fail_after_app_and_added_file(source, target):
            if source.name == 'BUILD.json':
                raise OSError('simulated copy failure')
            return copy(source, target)
        with patch.object(updater.shutil, 'copy2', side_effect=fail_after_app_and_added_file):
            with self.assertRaisesRegex(OSError, 'simulated copy failure'):
                updater.install(self.payload, self.app, self.data, self.root / 'backups')
        self.assertEqual((self.app / 'yapfast.exe').read_bytes(), b'old working app')
        self.assertFalse((self.app / 'added.txt').exists())
        self.assertEqual((self.data / 'layout.json').read_text(), '{"binding":"keep"}')
        self.start.assert_called_once()

    def test_update_backs_up_installed_files_dated_before_1980(self):
        notice = self.app / 'license.txt'
        notice.write_bytes(b'original license notice')
        os.utime(notice, (0, 0))
        saved = updater.install(self.payload, self.app, self.data, self.root / 'backups')
        with zipfile.ZipFile(saved) as archive:
            self.assertEqual(archive.read('app/license.txt'), b'original license notice')
            self.assertIsNone(archive.testzip())
        self.assertEqual((self.app / 'yapfast.exe').read_bytes(), b'new app')
        self.assertEqual(notice.read_bytes(), b'original license notice')

    def test_failed_start_restores_old_app_before_retrying_start(self):
        def fail_after_changing_state(executable):
            if self.start.call_count == 1:
                (self.data / 'layout.json').write_text('{"binding":"broken"}')
                (self.data / 'new-state.txt').write_text('incomplete migration')
                raise OSError('simulated launch failure')
        self.start.side_effect = fail_after_changing_state
        with self.assertRaisesRegex(OSError, 'simulated launch failure'):
            updater.install(self.payload, self.app, self.data, self.root / 'backups')
        self.assertEqual((self.app / 'yapfast.exe').read_bytes(), b'old working app')
        self.assertEqual((self.data / 'layout.json').read_text(), '{"binding":"keep"}')
        self.assertFalse((self.data / 'new-state.txt').exists())
        self.assertEqual(self.start.call_count, 2)

    def test_failed_backup_never_replaces_installed_files(self):
        with patch.object(updater, 'backup', side_effect=OSError('simulated backup failure')):
            with self.assertRaisesRegex(OSError, 'simulated backup failure'):
                updater.install(self.payload, self.app, self.data, self.root / 'backups')
        self.assertEqual((self.app / 'yapfast.exe').read_bytes(), b'old working app')
        self.start.assert_called_once()

    def test_corrupt_database_aborts_before_replacing_app(self):
        (self.data / 'state.sqlite').write_bytes(b'SQLite format 3\x00' + b'invalid database' * 30)
        with self.assertRaises(sqlite3.DatabaseError):
            updater.install(self.payload, self.app, self.data, self.root / 'backups')
        self.assertEqual((self.app / 'yapfast.exe').read_bytes(), b'old working app')

    def test_corrupt_and_escaping_packages_are_rejected(self):
        package = self.root / 'package'
        package.mkdir()
        archive = package / 'fixture-windows-x64.zip'
        with zipfile.ZipFile(archive, 'w') as zipped:
            zipped.writestr('fixture/../../escape.txt', 'never extract')
        manifest = package / 'SHA256SUMS.txt'
        manifest.write_text('0' * 64 + '  ' + archive.name + '\n')
        with self.assertRaisesRegex(ValueError, 'checksum mismatch'):
            updater.prepare(package, self.root / 'staging')
        manifest.write_text(updater.digest(archive) + '  ' + archive.name + '\n')
        with self.assertRaisesRegex(ValueError, 'Unsafe path'):
            updater.prepare(package, self.root / 'staging')
        self.assertFalse((self.root / 'escape.txt').exists())
        self.stop.assert_not_called()


if __name__ == '__main__':
    unittest.main()
