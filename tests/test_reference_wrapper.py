import fcntl
import os
from pathlib import Path
import socket
import subprocess
import sys
import tempfile
import time
import unittest


ROOT = Path(__file__).resolve().parents[1]


class ReferenceWrapperTests(unittest.TestCase):
    def setUp(self):
        scratch = Path.home() / '.cache/lyracore-scratch/conformance/harness/wrapper-tests'
        scratch.mkdir(parents=True, exist_ok=True)
        self.directory = tempfile.TemporaryDirectory(dir=scratch)
        self.addCleanup(self.directory.cleanup)
        self.root = Path(self.directory.name)
        self.home = self.root / 'home'
        self.bin = self.root / 'bin'
        self.bin.mkdir()
        self.reference = self.home / '.cache/lyracore-scratch/reference-server'
        (self.reference / 'credentials').mkdir(parents=True)
        (self.reference / 'credentials/player-password').write_text('player\n')
        (self.reference / 'credentials/gm-password').write_text('gm\n')
        (self.reference / 'provenance.json').write_text('{}\n')
        self.scenario = self.root / 'scenario.toml'
        self.scenario.write_text("[[fixtures]]\nverb = 'character'\nname = 'Fixture'\n")
        self.output = self.root / 'trace.json'
        self.ports = []
        for _ in range(2):
            self.ports.append(self._free_port_pair())
        adapter = self.root / 'adapter'
        adapter.mkdir()
        self.script = adapter / 'reference.sh'
        source = (ROOT / 'adapters/vmangos/reference.sh').read_text()
        for old, port in zip(('13724', '18085'), self.ports):
            source = source.replace(old, str(port))
        self._write_executable(self.script, source)
        self._write_executable(
            self.bin / 'docker',
            """#!/usr/bin/env python3
import os
from pathlib import Path
import sys
import time
with Path(os.environ['DOCKER_LOG']).open('a') as log:
    log.write(' '.join(sys.argv[1:]) + '\\n')
if 'up' in sys.argv and os.environ.get('WAIT_FOR_PORTS') == '1':
    Path(os.environ['UP_STARTED']).touch()
    deadline = time.monotonic() + 5
    while not Path(os.environ['PORTS_READY']).exists():
        if time.monotonic() > deadline:
            raise SystemExit(1)
        time.sleep(0.01)
if 'ps' in sys.argv:
    raise SystemExit(0)
if 'down' in sys.argv:
    raise SystemExit(1)
""",
        )
        self.wire = self.bin / 'wire'
        self._write_executable(
            self.wire,
            """#!/usr/bin/env python3
from pathlib import Path
import sys
if sys.argv[1] == 'record':
    with Path(sys.argv[4]).open('x') as output:
        output.write('{}\\n')
    if Path(sys.argv[2]).stem == 'broken':
        raise SystemExit(1)
elif sys.argv[1] == 'compare':
    print('{}')
""",
        )

    def _listen_for_reference(self):
        for port in self.ports:
            listener = socket.socket()
            self.addCleanup(listener.close)
            listener.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
            listener.bind(('127.0.0.1', port))
            listener.listen()

    def _free_port_pair(self):
        # Instance 2 listens 10 above instance 1, so keep both ports free.
        while True:
            with socket.socket() as first, socket.socket() as second:
                first.bind(('127.0.0.1', 0))
                port = first.getsockname()[1]
                if {port, port + 10} & {p + d for p in self.ports for d in (0, 10)}:
                    continue
                try:
                    second.bind(('127.0.0.1', port + 10))
                except (OSError, OverflowError):
                    continue
                return port

    def _write_executable(self, path, source):
        path.write_text(source)
        path.chmod(0o700)

    def _environment(self):
        return dict(os.environ, HOME=str(self.home), WIRE_BIN=str(self.wire),
                    DOCKER_LOG=str(self.root / 'docker.log'),
                    PATH=f'{self.bin}:{Path(sys.executable).parent}:/usr/bin:/bin')

    def _command(self):
        return ['/bin/bash', str(self.script), 'record-checked',
                str(self.scenario), str(self.output)]

    def test_failed_shutdown_rejects_and_removes_recording(self):
        up_started = self.root / 'up-started'
        ports_ready = self.root / 'ports-ready'
        env = dict(self._environment(), WAIT_FOR_PORTS='1', UP_STARTED=str(up_started),
                   PORTS_READY=str(ports_ready))
        with subprocess.Popen(self._command(), env=env, stdout=subprocess.PIPE,
                              stderr=subprocess.PIPE, text=True) as process:
            deadline = time.monotonic() + 5
            while not up_started.exists() and process.poll() is None:
                if time.monotonic() > deadline:
                    break
                time.sleep(0.01)
            self.assertTrue(up_started.exists())
            self._listen_for_reference()
            ports_ready.touch()
            _, stderr = process.communicate(timeout=10)

        self.assertNotEqual(process.returncode, 0, stderr)
        self.assertIn('stop failed; run reference.sh down', stderr)
        self.assertFalse(self.output.exists())

    def test_busy_ports_never_start_or_stop_another_reference_server(self):
        self._listen_for_reference()
        result = subprocess.run(self._command(), env=self._environment(),
                                capture_output=True, text=True, timeout=10)
        self.assertEqual(result.returncode, 3, result.stderr)
        self.assertIn('ports are in use', result.stderr)
        commands = (self.root / 'docker.log').read_text().splitlines()
        self.assertTrue(commands)
        self.assertTrue(all(' ps ' in command for command in commands), commands)
        self.assertFalse(self.output.exists())

    def test_several_pairs_share_one_server_and_continue_after_a_failure(self):
        self._write_executable(
            self.bin / 'docker',
            """#!/bin/sh
echo "$*" >> "$DOCKER_LOG"
case " $* " in *" ps "*) printf 'auth\\ndatabase\\nworld\\n';; esac
""",
        )
        self._listen_for_reference()
        broken = self.root / 'broken.toml'
        broken.write_text(self.scenario.read_text())
        outputs = [self.root / f'{name}.json' for name in ('first', 'second', 'third')]
        command = self._command()[:3]
        for scenario, output in zip((self.scenario, broken, self.scenario), outputs):
            command += [str(scenario), str(output)]
        result = subprocess.run(command, env=self._environment(),
                                capture_output=True, text=True, timeout=10)

        self.assertEqual(result.returncode, 1, result.stderr)
        self.assertEqual([output.exists() for output in outputs], [True, False, True])
        self.assertEqual(
            [line for line in result.stderr.splitlines()
             if line.startswith(('[reference] PASS ', '[reference] FAIL '))],
            [f'[reference] PASS {self.scenario}', f'[reference] FAIL {broken}',
             f'[reference] PASS {self.scenario}'],
        )
        commands = (self.root / 'docker.log').read_text().splitlines()
        self.assertTrue(all(' ps ' in command for command in commands), commands)

    def test_a_bad_later_pair_records_nothing(self):
        command = self._command() + [str(self.root / 'absent.toml'), str(self.root / 'other.json')]
        result = subprocess.run(command, env=self._environment(),
                                capture_output=True, text=True, timeout=10)

        self.assertEqual(result.returncode, 2, result.stderr)
        self.assertFalse((self.root / 'docker.log').exists())
        self.assertFalse(self.output.exists())

    def test_checked_recording_rejects_held_reference_lock(self):
        env = self._environment()
        with (self.reference / '.audit.lock').open('w') as lock:
            fcntl.flock(lock, fcntl.LOCK_EX)
            result = subprocess.run(
                ['/bin/bash', str(self.script), 'record-checked',
                 str(self.scenario), str(self.output)],
                env=env, capture_output=True, text=True,
            )

        self.assertEqual(result.returncode, 3, result.stderr)
        self.assertIn('another recording or audit holds the lock', result.stderr)
        self.assertFalse(self.output.exists())

    def test_spell_roll_check_records_once_and_cleans_all_characters(self):
        self.scenario.write_text("[spell_rolls]\nreference_characters = 16\n")
        for peer in range(2, 17):
            (self.reference / f'credentials/peer{peer}-password').write_text('peer\n')
        (self.script.parent / 'setup.py').write_text('import sys\n')
        self._write_executable(
            self.bin / 'docker',
            "#!/bin/sh\nprintf 'auth\\ndatabase\\nworld\\n'\n",
        )
        self._write_executable(
            self.wire,
            """#!/usr/bin/env python3
import os
from pathlib import Path
import sys
with Path(os.environ['WIRE_LOG']).open('a') as log:
    log.write(' '.join(sys.argv[1:]) + '\\n')
if sys.argv[1] == 'record':
    Path(sys.argv[4]).write_text('{}\\n')
""",
        )
        self._listen_for_reference()
        log = self.root / 'wire.log'
        result = subprocess.run(
            self._command(), env=dict(self._environment(), WIRE_LOG=str(log)),
            capture_output=True, text=True, timeout=10,
        )
        self.assertEqual(result.returncode, 0, result.stderr)
        calls = log.read_text().splitlines()
        self.assertEqual(sum(call.startswith('record ') for call in calls), 1)
        self.assertFalse(any(call.startswith('compare ') for call in calls))
        resets = [call for call in calls if call.startswith('scenario char-delete ')]
        self.assertEqual(len(resets), 32)
        self.assertTrue(any('--account CONFORMANCE16 --character Rollpi' in call
                            for call in resets))
        self.assertTrue(self.output.exists())

    def test_second_instance_records_with_its_own_runtime_ports_and_project(self):
        instance = self.reference / 'instances/2'
        (instance / 'credentials').mkdir(parents=True)
        (instance / 'credentials/player-password').write_text('player\n')
        (instance / 'credentials/gm-password').write_text('gm\n')
        (instance / 'provenance.json').write_text('{}\n')
        self._write_executable(
            self.bin / 'docker',
            """#!/bin/sh
echo "$COMPOSE_PROJECT_NAME $REFERENCE_ROOT $REFERENCE_SHARED $*" >> "$DOCKER_LOG"
printf 'auth\\ndatabase\\nworld\\n'
""",
        )
        self._write_executable(
            self.wire,
            """#!/usr/bin/env python3
import os
from pathlib import Path
import sys
with Path(os.environ['WIRE_LOG']).open('a') as log:
    log.write(' '.join(sys.argv[1:]) + '\\n')
if sys.argv[1] == 'record':
    Path(sys.argv[4]).write_text('{}\\n')
elif sys.argv[1] == 'compare':
    print('{}')
""",
        )
        self.ports = [port + 10 for port in self.ports]
        self._listen_for_reference()
        log = self.root / 'wire.log'
        result = subprocess.run(
            self._command(),
            env=dict(self._environment(), WIRE_LOG=str(log), REFERENCE_INSTANCE='2'),
            capture_output=True, text=True, timeout=10,
        )
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertTrue((instance / '.audit.lock').exists())
        self.assertFalse((self.reference / '.audit.lock').exists())
        commands = (self.root / 'docker.log').read_text().splitlines()
        self.assertTrue(commands)
        self.assertTrue(all(command.startswith(f'lyracore-reference-2 {instance} {self.reference} ')
                            for command in commands), commands)
        calls = log.read_text().splitlines()
        ports = f'--logon-port {self.ports[0]} --world-port {self.ports[1]}'
        self.assertTrue(calls)
        self.assertTrue(all(ports in call for call in calls if not call.startswith('compare ')), calls)
        self.assertTrue(any(f'{instance}/provenance.json' in call for call in calls), calls)
        self.assertTrue(self.output.exists())

    def test_invalid_instance_is_refused(self):
        for instance in ['0', '10', '01', 'a']:
            with self.subTest(instance=instance):
                result = subprocess.run(
                    self._command(), env=dict(self._environment(), REFERENCE_INSTANCE=instance),
                    capture_output=True, text=True, timeout=10,
                )
                self.assertEqual(result.returncode, 2, result.stderr)
                self.assertIn('REFERENCE_INSTANCE must be 1 through 9', result.stderr)

    def test_first_instance_keeps_the_callers_compose_project(self):
        self._write_executable(
            self.bin / 'docker',
            '#!/bin/sh\necho "${COMPOSE_PROJECT_NAME-unset}" >> "$DOCKER_LOG"\n',
        )
        base = self._environment()
        base.pop('COMPOSE_PROJECT_NAME', None)
        base.pop('REFERENCE_INSTANCE', None)
        cases = [({}, 'unset'), ({'REFERENCE_INSTANCE': '1'}, 'unset'),
                 ({'COMPOSE_PROJECT_NAME': 'lyracore-audit-x'}, 'lyracore-audit-x'),
                 ({'COMPOSE_PROJECT_NAME': 'lyracore-audit-x', 'REFERENCE_INSTANCE': '1'},
                  'lyracore-audit-x')]
        for extra, _ in cases:
            subprocess.run(['/bin/bash', str(self.script), 'ps'], env=dict(base, **extra),
                           check=True, capture_output=True, timeout=10)
        self.assertEqual((self.root / 'docker.log').read_text().splitlines(),
                         [expected for _, expected in cases])


if __name__ == '__main__':
    unittest.main()
