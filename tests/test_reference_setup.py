import hashlib
import importlib.util
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch

SETUP = Path(__file__).resolve().parents[1] / 'adapters/vmangos/setup.py'
REFERENCE_VARIABLES = ['REFERENCE_INSTANCE', 'REFERENCE_ROOT', 'REFERENCE_SHARED',
                       'REFERENCE_LOGON_PORT', 'REFERENCE_WORLD_PORT']


def load(**variables):
    environment = {k: v for k, v in os.environ.items() if k not in REFERENCE_VARIABLES}
    with patch.dict(os.environ, dict(environment, **variables), clear=True):
        spec = importlib.util.spec_from_file_location('reference_setup', SETUP)
        module = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(module)
    return module


setup = load()


class ReferenceSetup(unittest.TestCase):
    def setUp(self):
        scratch = Path.home() / '.cache/lyracore-scratch/conformance/harness/setup-tests'
        scratch.mkdir(parents=True, exist_ok=True)
        directory = tempfile.TemporaryDirectory(dir=scratch)
        self.addCleanup(directory.cleanup)
        self.root = Path(directory.name)
        for name in ['ROOT', 'SHARED']:
            root = patch.object(setup, name, self.root)
            root.start()
            self.addCleanup(root.stop)

    def test_content_addressed_cache_survives_disappearing_release_assets(self):
        pins = {}
        for kind in ['binary', 'database']:
            payload = (kind + ' archive').encode()
            checksum = hashlib.sha256(payload).hexdigest()
            pins.update({kind + '_asset': 'deleted-' + kind, kind + '_sha256': checksum, kind + '_asset_id': 7})
            cached = self.root / 'cache/sha256' / checksum
            cached.parent.mkdir(parents=True, exist_ok=True)
            cached.write_bytes(payload)
        with patch.object(setup, 'PINS', pins), patch.object(setup.subprocess, 'run', side_effect=AssertionError('network must not be used')):
            for kind in ['binary', 'database']:
                self.assertEqual(setup.asset(kind).read_bytes(), (kind + ' archive').encode())

    def test_corrupt_cache_fails_without_a_network_fallback(self):
        checksum = hashlib.sha256(b'archive').hexdigest()
        cached = self.root / 'cache/sha256' / checksum
        cached.parent.mkdir(parents=True)
        cached.write_bytes(b'corrupted')
        with patch.object(setup, 'PINS', {'binary_asset': 'missing', 'binary_sha256': checksum}), patch.object(setup.subprocess, 'run', side_effect=AssertionError('network must not be used')):
            with self.assertRaisesRegex(RuntimeError, 'cached archive checksum mismatch'):
                setup.asset('binary')

    def test_named_legacy_archive_moves_into_verified_content_cache(self):
        payload = b'archive'
        checksum = hashlib.sha256(payload).hexdigest()
        legacy = self.root / 'downloads/test-archive'
        legacy.parent.mkdir()
        legacy.write_bytes(payload)
        with patch.object(setup, 'PINS', {'binary_asset': legacy.name, 'binary_sha256': checksum}), patch.object(setup.subprocess, 'run', side_effect=AssertionError('network must not be used')):
            cached = setup.asset('binary')
            self.assertEqual(cached, self.root / 'cache/sha256' / checksum)
            self.assertEqual(cached.read_bytes(), payload)

    def test_configuration_check_refuses_enabled_gm_cheats_and_duplicate_settings(self):
        config = self.root / 'config/mangosd.conf'
        config.parent.mkdir()
        valid = ''.join(f'{key} = {value}\n' for key, value in setup.GM_CONFIG.items())
        config.write_text(valid)
        setup.verify_configuration()
        for invalid in [valid.replace('GM.CheatGod = 0', 'GM.CheatGod = 1'), valid.replace('GM.LoginState = 0', 'GM.LoginState = 2'), valid.replace('GM.CreditOnDie = 1', 'GM.CreditOnDie = 0'), valid + 'GM.CheatGod = 0\n']:
            config.write_text(invalid)
            with self.assertRaises(RuntimeError):
                setup.verify_configuration()

    def test_gameplay_account_requires_zero_global_and_realm_security(self):
        for account, grants, valid in [('0', '0', True), ('3', '0', False), ('0', '0\n3', False), ('', '', False)]:
            replies = iter([account, grants])
            with patch.object(setup.subprocess, 'run', side_effect=lambda *a, **kw: setup.subprocess.CompletedProcess(a, 0, next(replies))):
                if valid:
                    setup.verify_account('CONFORMANCE')
                else:
                    with self.assertRaisesRegex(RuntimeError, 'gmlevel 0'):
                        setup.verify_account('CONFORMANCE')

    def test_other_instance_needs_instance_one_extracts_and_keeps_its_own_root(self):
        instance = self.root / 'instances/2'
        with patch.object(setup, 'ROOT', instance):
            with self.assertRaisesRegex(RuntimeError, 'provision instance 1 first'):
                setup.prepare()
            self.assertFalse(instance.exists())
            (self.root / 'data').mkdir()
            (self.root / 'data/.extracted').write_text('pinned')
            setup.prepare()
        self.assertTrue((instance / 'credentials').is_dir())
        self.assertFalse((instance / 'data').exists())
        self.assertFalse((self.root / 'runtime-pins.json').exists())

    def test_without_reference_sh_it_is_instance_one(self):
        # LyraCore's Conformance audit imports or runs setup.py without reference.sh.
        default = Path.home() / '.cache/lyracore-scratch/reference-server'
        module = load()
        self.assertEqual((module.ROOT, module.SHARED), (default, default))
        self.assertEqual((module.LOGON_PORT, module.WORLD_PORT), (13724, 18085))
        self.assertEqual(module.ENV['REFERENCE_SHARED'], str(default))
        module = load(REFERENCE_ROOT=str(self.root))
        self.assertEqual((module.ROOT, module.SHARED), (self.root, self.root))

    def test_configuration_writes_the_instance_world_port_into_the_realm_list(self):
        etc = self.root / 'binaries/vmangos-linux-amd64/etc'
        etc.mkdir(parents=True)
        keys = ['BindIP', 'LogsDir', 'LoginDatabaseInfo', 'StrictVersionCheck', 'DataDir',
                'Console.Enable', *setup.GM_CONFIG,
                *(name + 'Database.Info' for name in ['Login', 'World', 'Character', 'Logs'])]
        for server in ['realmd', 'mangosd']:
            (etc / f'{server}.conf.dist').write_text(''.join(f'{key} = x\n' for key in keys))
        instance = self.root / 'instances/2'
        for name in ['init', 'config']:
            (instance / name).mkdir(parents=True)
        with patch.object(setup, 'ROOT', instance), patch.object(setup, 'WORLD_PORT', 18095):
            setup.configure()
        self.assertIn("'127.0.0.1','127.0.0.1',18095,", (instance / 'init/10-import.sh').read_text())

    def test_direct_run_goes_through_reference_sh_for_another_instance_only(self):
        adapter = self.root / 'adapter'
        adapter.mkdir()
        shutil.copy(SETUP, adapter / 'setup.py')
        shutil.copy(SETUP.with_name('pins.json'), adapter / 'pins.json')
        log = self.root / 'reference.log'
        (adapter / 'reference.sh').write_text(f'#!/bin/sh\necho "$*" > {log}\n')
        (adapter / 'reference.sh').chmod(0o700)
        environment = {k: v for k, v in os.environ.items() if k not in REFERENCE_VARIABLES}
        command = [sys.executable, str(adapter / 'setup.py'), '--verify-account', 'CONFORMANCE']
        subprocess.run(command, env=dict(environment, REFERENCE_INSTANCE='2'), check=True)
        self.assertEqual(log.read_text(), 'setup --verify-account CONFORMANCE\n')
        log.unlink()
        result = subprocess.run(command, env=dict(environment, REFERENCE_LOGON_PORT='0'),
                                capture_output=True, text=True)
        self.assertEqual(result.returncode, 2, result.stderr)
        self.assertIn('must be ports', result.stderr)
        self.assertFalse(log.exists())


if __name__ == '__main__':
    unittest.main()
