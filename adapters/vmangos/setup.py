#!/usr/bin/env python3
import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import secrets
import shutil
import socket
import subprocess
import sys
import tarfile
import time
import zipfile

ADAPTER = Path(__file__).resolve().parent
if (__name__ == '__main__' and os.environ.get('REFERENCE_INSTANCE', '1') not in ('', '1')
        and 'REFERENCE_ROOT' not in os.environ):
    # reference.sh maps REFERENCE_INSTANCE to the runtime directories, ports and compose project.
    os.execv(ADAPTER / 'reference.sh', [str(ADAPTER / 'reference.sh'), 'setup', *sys.argv[1:]])
# reference.sh exports these for the instance it runs; without them this is instance 1, whose
# runtime directory doubles as the shared one. Another instance only has its own ROOT.
ROOT = Path(os.environ.get('REFERENCE_ROOT', Path.home() / '.cache/lyracore-scratch/reference-server'))
SHARED = Path(os.environ.get('REFERENCE_SHARED', ROOT))
LOGON_PORT = int(os.environ.get('REFERENCE_LOGON_PORT', 13724))
WORLD_PORT = int(os.environ.get('REFERENCE_WORLD_PORT', 18085))
PINS = json.loads((ADAPTER / 'pins.json').read_text())
IMAGE = 'ubuntu:24.04@sha256:24737cef17f4e22b1977df7d9a05e77c4e28b7da5b8911f8d8ccda136bf3573c'
ENV = dict(os.environ, REFERENCE_ROOT=str(ROOT), REFERENCE_SHARED=str(SHARED),
           REFERENCE_LOGON_PORT=str(LOGON_PORT), REFERENCE_WORLD_PORT=str(WORLD_PORT),
           REFERENCE_UID=str(os.getuid()), REFERENCE_GID=str(os.getgid()))
COMPOSE = ['docker', 'compose', '-f', str(ADAPTER / 'compose.yml')]


def run(args, **kwargs):
    return subprocess.run(args, check=True, env=ENV, **kwargs)


def secret_file(path, text):
    descriptor = os.open(path, os.O_WRONLY | os.O_CREAT | os.O_TRUNC, 0o600)
    with os.fdopen(descriptor, 'w') as file:
        file.write(text)
    path.chmod(0o600)


def digest(path):
    with path.open('rb') as file:
        return hashlib.file_digest(file, 'sha256').hexdigest()


def asset(kind):
    name = PINS[f'{kind}_asset']
    checksum = PINS[f'{kind}_sha256']
    path = SHARED / 'cache/sha256' / checksum
    path.parent.mkdir(parents=True, exist_ok=True)
    if path.exists():
        if digest(path) != checksum:
            raise RuntimeError(f'{kind} cached archive checksum mismatch')
        return path
    candidates = [SHARED / 'downloads' / name,
                  Path.home() / '.cache/lyracore-scratch/vmangos-db' / name]
    partial = path.with_suffix('.partial')
    try:
        cached = next((candidate for candidate in candidates if candidate.is_file()), None)
        if cached:
            shutil.copyfile(cached, partial)
        else:
            with partial.open('wb') as output:
                run(['gh', 'api', f"repos/vmangos/core/releases/assets/{PINS[f'{kind}_asset_id']}",
                     '-H', 'Accept: application/octet-stream'], stdout=output)
        if digest(partial) != checksum:
            raise RuntimeError(f'{kind} archive checksum mismatch')
        partial.replace(path)
    finally:
        partial.unlink(missing_ok=True)
    return path


def check_pins():
    pin_file = SHARED / 'runtime-pins.json'
    if pin_file.exists():
        old = json.loads(pin_file.read_text())
        if any(old.get(key) != value for key, value in PINS.items() if not key.endswith('_asset_id')):
            raise RuntimeError('runtime pins changed; prepare a fresh Reference Server before recording')
    return pin_file


def prepare():
    if ROOT != SHARED and not (SHARED / 'data/.extracted').exists():
        raise RuntimeError('provision instance 1 first; other instances share its binaries, imports and client extracts')
    for root, names in [(SHARED, ['downloads', 'binaries', 'imports', 'data']),
                        (ROOT, ['config', 'init', 'logs', 'credentials', 'diagnostics'])]:
        root.mkdir(parents=True, exist_ok=True)
        root.chmod(0o700)
        for name in names:
            (root / name).mkdir(exist_ok=True)
    if ROOT != SHARED:
        check_pins()
        return
    check_pins().write_text(json.dumps(PINS, indent=2) + '\n')
    archive = asset('binary')
    if not (SHARED / 'binaries/.verified').exists():
        with tarfile.open(archive) as tar:
            tar.extractall(SHARED / 'binaries', filter='data')
        (SHARED / 'binaries/.verified').write_text(PINS['binary_sha256'])
    elif (SHARED / 'binaries/.verified').read_text() != PINS['binary_sha256']:
        raise RuntimeError('binary pin changed; use a reviewed fresh runtime directory')
    archive = asset('database')
    with zipfile.ZipFile(archive) as zip:
        for name in ['logon', 'mangos', 'characters', 'logs']:
            matches = [n for n in zip.namelist() if Path(n).name == name + '.sql']
            if len(matches) != 1:
                raise RuntimeError(f'database archive does not contain one {name}.sql')
            # Another instance's database may be importing this file; replace it, never rewrite it.
            target = SHARED / 'imports' / f'{name}.sql'
            partial = target.with_suffix('.partial')
            with zip.open(matches[0]) as source, partial.open('wb') as output:
                shutil.copyfileobj(source, output)
            partial.replace(target)


def client_data(args):
    output = run([str(args.lyracore_cli.resolve()), 'config'], cwd=args.lyracore_checkout, capture_output=True, text=True).stdout
    match = re.search(r'^\s*client-data\s+(.+?)\s*$', output, re.MULTILINE)
    if not match:
        raise RuntimeError('lyracore config did not report client-data')
    data = Path(match[1]).resolve()
    if not data.is_dir() or not (data / 'dbc.MPQ').is_file():
        raise RuntimeError('client-data is not a build-5875 Data directory with dbc.MPQ')
    return data


def extractor(executable, args=(), data=None, input_text=None):
    command = ['docker', 'run', '--rm', '--user', f'{os.getuid()}:{os.getgid()}', '--cpus', '2', '--memory', '4g',
               '--mount', f'type=bind,src={SHARED}/binaries/vmangos-linux-amd64,dst=/opt/vmangos,readonly',
               '--mount', f'type=bind,src={SHARED}/data,dst=/work', '-w', '/work', '-e', 'LD_LIBRARY_PATH=/opt/vmangos/lib']
    if data:
        command += ['--mount', f'type=bind,src={data},dst=/work/Data,readonly']
    command += [IMAGE, f'/opt/vmangos/bin/Extractors/{executable}', *args]
    with (ROOT / 'logs' / f'{executable}.log').open('w') as log:
        run(command, input=input_text, text=True, stdout=log, stderr=subprocess.STDOUT)


def extract_client(args):
    marker = SHARED / 'data/.extracted'
    if marker.exists():
        if marker.read_text() != PINS['binary_sha256']:
            raise RuntimeError('extractor pin changed; regenerate client extracts')
        return
    data = client_data(args)
    print('Extracting maps, DBCs and collision models; logs are in the runtime directory.', flush=True)
    extractor('MapExtractor', data=data, input_text='y\nn\n\n')
    buildings = SHARED / 'data/Buildings'
    if buildings.exists():
        shutil.rmtree(buildings)
    extractor('VMapExtractor', data=data, input_text='\n\n')
    (SHARED / 'data/vmaps').mkdir(exist_ok=True)
    extractor('VMapAssembler', ['Buildings', 'vmaps'], input_text='\n\n')
    (SHARED / 'data/5875').mkdir(exist_ok=True)
    dbc = SHARED / 'data/5875/dbc'
    if not dbc.exists():
        dbc.symlink_to('../dbc')
    for relative in ['maps/0004832.map', 'vmaps/000.vmtree', 'vmaps/001.vmtree', '5875/dbc/Map.dbc']:
        if not (SHARED / 'data' / relative).is_file():
            raise RuntimeError(f'extractor did not produce {relative}')
    marker.write_text(PINS['binary_sha256'])


def extract(args):
    extract_client(args)
    # Older installations have .extracted but only the starting tile.
    mmaps = SHARED / 'data/mmaps'
    marker = mmaps / '.full'
    if marker.is_file() and marker.read_text() == PINS['binary_sha256']:
        return
    if ROOT != SHARED:
        raise RuntimeError('run setup for instance 1 first to generate shared navigation')
    mmaps.mkdir(exist_ok=True)
    print('Generating navigation for all maps and transports. This can take many hours.', flush=True)
    # With no map or tile selector the generator also builds transport decks.
    extractor('MoveMapGenerator', ['--threads', '2', '--silent',
              '--offMeshInput', '/opt/vmangos/bin/Extractors/offmesh.txt',
              '--configInputPath', '/opt/vmangos/bin/Extractors/config.json'])
    for name in ['000.mmap', '0004832.mmtile', '001.mmap', '036.mmap']:
        if not (mmaps / name).is_file():
            raise RuntimeError(f'MoveMapGenerator did not produce {name}')
    for pattern in ['001????.mmtile', '036????.mmtile', 'go*.mmtile']:
        if not any(mmaps.glob(pattern)):
            raise RuntimeError(f'MoveMapGenerator produced no files matching {pattern}')
    marker.write_text(PINS['binary_sha256'])


GM_CONFIG = {
    'GM.LoginState': '0',
    'GM.Visible': '1',
    'GM.AcceptTickets': '0',
    # Pins the vmangos default: the creature_corpse Fixture Verb kills with .die and needs the kill
    # to keep its tag.
    'GM.CreditOnDie': '1',
    'GM.Chat': '0',
    'GM.WhisperingTo': '0',
    'GM.CheatGod': '0',
}


def verify_configuration():
    text = (ROOT / 'config/mangosd.conf').read_text()
    for key, expected in GM_CONFIG.items():
        values = re.findall(r'^' + re.escape(key) + r'\s*=\s*(.*?)\s*$', text, re.MULTILINE)
        if values != [expected]:
            raise RuntimeError(f'Reference Server requires {key} = {expected}')


def configure():
    env_file = ROOT / 'db.env'
    if env_file.exists():
        password = env_file.read_text().strip().removeprefix('MARIADB_ROOT_PASSWORD=')
        if not re.fullmatch(r'[0-9a-f]{32}', password):
            raise RuntimeError('unexpected local database credential format')
    else:
        password = secrets.token_hex(16)
        secret_file(env_file, f'MARIADB_ROOT_PASSWORD={password}\n')
    init = '''#!/bin/bash
set -euo pipefail
export MYSQL_PWD="$MARIADB_ROOT_PASSWORD"
for database in realmd mangos characters logs; do
  mariadb -uroot -e "CREATE DATABASE $database DEFAULT CHARACTER SET utf8;"
  file=$database
  if [[ $database == realmd ]]; then file=logon; fi
  mariadb -uroot "$database" < "/imports/$file.sql"
done
mariadb -uroot <<'SQL'
CREATE USER 'conformance'@'%' IDENTIFIED BY 'DB_PASSWORD';
GRANT ALL ON realmd.* TO 'conformance'@'%';
GRANT ALL ON mangos.* TO 'conformance'@'%';
GRANT ALL ON characters.* TO 'conformance'@'%';
GRANT ALL ON logs.* TO 'conformance'@'%';
INSERT INTO realmd.realmlist (id,name,address,localAddress,port,icon,realmflags,timezone,allowedSecurityLevel,gamebuild_min,gamebuild_max) VALUES (1,'Conformance','127.0.0.1','127.0.0.1',WORLD_PORT,0,0,1,0,5875,5875);
SQL
'''.replace('DB_PASSWORD', password).replace('WORLD_PORT', str(WORLD_PORT))
    (ROOT / 'init/10-import.sh').write_text(init)
    for server in ['realmd', 'mangosd']:
        source = SHARED / f'binaries/vmangos-linux-amd64/etc/{server}.conf.dist'
        text = source.read_text()
        values = {'BindIP': '"0.0.0.0"', 'LogsDir': '"/runtime/logs"'}
        if server == 'realmd':
            values.update({'LoginDatabaseInfo': f'"database;3306;conformance;{password};realmd"', 'StrictVersionCheck': '0'})
        else:
            values.update({'DataDir': '"/runtime/data"', 'Console.Enable': '0', **GM_CONFIG})
            for key, database in [('Login', 'realmd'), ('World', 'mangos'), ('Character', 'characters'), ('Logs', 'logs')]:
                values[key + 'Database.Info'] = f'"database;3306;conformance;{password};{database}"'
        for key, value in values.items():
            text, count = re.subn(r'^' + re.escape(key) + r'\s*=.*$', key + ' = ' + value, text, flags=re.MULTILINE)
            if count != 1:
                raise RuntimeError(f'config key changed: {key}')
        secret_file(ROOT / f'config/{server}.conf', text)
    # MariaDB reads this after switching to its container uid.
    (ROOT / 'init/10-import.sh').chmod(0o644)


def sql(statement):
    return run([*COMPOSE, 'exec', '-T', 'database', 'sh', '-c', 'MYSQL_PWD="$MARIADB_ROOT_PASSWORD" mariadb -uroot -N -B'],
               input=statement, text=True, capture_output=True).stdout.strip()


def account(username, level, filename):
    password_file = ROOT / 'credentials' / (filename + '-password')
    exists = sql(f"SELECT COUNT(*) FROM realmd.account WHERE username='{username}';") == '1'
    if exists:
        if not password_file.exists():
            raise RuntimeError(f'local Account {username} exists but its password file is missing')
    else:
        password = secrets.token_hex(6).upper()
        salt = (secrets.randbits(255) | (1 << 255)).to_bytes(32, 'little')
        identity = hashlib.sha1((username + ':' + password).encode('ascii')).digest()
        exponent = int.from_bytes(hashlib.sha1(salt + identity).digest(), 'little')
        modulus = int('894B645E89E1535BBDAD5B8B290650530801B18EBFBF5E8FAB3C82872A3E9BB7', 16)
        verifier = pow(7, exponent, modulus)
        sql(f"INSERT INTO realmd.account (username,gmlevel,v,s) VALUES ('{username}',{level},'{verifier:X}','{int.from_bytes(salt, 'little'):X}');\n"
            f"INSERT INTO realmd.realmcharacters (realmid,acctid,numchars) SELECT 1,id,0 FROM realmd.account WHERE username='{username}';")
        secret_file(password_file, password + '\n')
    (ROOT / 'credentials' / (filename + '-account')).write_text(username + '\n')
    sql(f"UPDATE realmd.account SET gmlevel={level} WHERE username='{username}';\n"
        f"DELETE FROM realmd.account_access WHERE id=(SELECT id FROM realmd.account WHERE username='{username}');\n"
        f"INSERT INTO realmd.account_access (id,gmlevel,RealmID) SELECT id,{level},1 FROM realmd.account WHERE username='{username}';")
    verify_account(username, level)


def verify_account(username, level=0):
    if not re.fullmatch(r'[A-Z0-9_]{1,16}', username):
        raise RuntimeError('invalid Reference Server Account name')
    actual = sql(f"SELECT gmlevel FROM realmd.account WHERE username='{username}';")
    grants = sql(f"SELECT gmlevel FROM realmd.account_access WHERE id=(SELECT id FROM realmd.account WHERE username='{username}');")
    if actual != str(level) or not grants or any(value != str(level) for value in grants.splitlines()):
        raise RuntimeError(f'Account {username} must have gmlevel {level} in account and account_access')


def wait_for_port(port):
    deadline = time.monotonic() + 120
    while time.monotonic() < deadline:
        try:
            with socket.create_connection(('127.0.0.1', port), timeout=1):
                return
        except OSError:
            time.sleep(0.25)
    raise RuntimeError(f'Reference Server did not open port {port}; inspect compose logs')


def main():
    parser = argparse.ArgumentParser(description='Prepare the disposable build-5875 Reference Server.')
    parser.add_argument('--lyracore-checkout', type=Path)
    parser.add_argument('--lyracore-cli', type=Path)
    parser.add_argument('--verify-account')
    parser.add_argument('--ensure-peers', type=int)
    parser.add_argument('--taxi-node', type=int)
    args = parser.parse_args()
    if not all(0 < port < 65536 for port in (LOGON_PORT, WORLD_PORT)):
        parser.error('REFERENCE_LOGON_PORT and REFERENCE_WORLD_PORT must be ports')
    if args.taxi_node is not None:
        if not 1 <= args.taxi_node <= 256:
            parser.error('taxi node must be 1 through 256')
        row = sql(
            'SELECT map_id,x,y,z FROM mangos.taxi_nodes '
            f'WHERE id={args.taxi_node} AND build<=5875 ORDER BY build DESC LIMIT 1;'
        )
        if not row:
            raise RuntimeError('Reference Server taxi node is absent')
        map_id, x, y, z = row.split('\t')
        print(json.dumps(dict(map=int(map_id), x=float(x), y=float(y), z=float(z), orientation=0.0)))
        return
    if args.verify_account:
        verify_configuration()
        verify_account(args.verify_account)
        print(f'Reference Server GM settings checked; {args.verify_account} has gmlevel 0.')
        return
    if args.ensure_peers is not None:
        if not 1 <= args.ensure_peers <= 15:
            parser.error('peer count must be 1 through 15')
        verify_configuration()
        for peer in range(2, args.ensure_peers + 2):
            account(f'CONFORMANCE{peer}', 0, f'peer{peer}')
        return
    if ROOT == SHARED and (not args.lyracore_checkout or not args.lyracore_cli):
        parser.error('setup requires --lyracore-checkout and --lyracore-cli')
    run(['docker', 'info'], stdout=subprocess.DEVNULL)
    prepare()
    extract(args)
    configure()
    run([*COMPOSE, 'up', '-d', '--wait', '--wait-timeout', '180', 'database'])
    old_account = ROOT / 'credentials/gm-account'
    player_password = ROOT / 'credentials/player-password'
    if not player_password.exists() and old_account.exists() and old_account.read_text().strip() == 'CONFORMANCE':
        secret_file(player_password, (ROOT / 'credentials/gm-password').read_text())
    account('CONFORMANCE', 0, 'player')
    account('CONFORMANCEGM', 5, 'gm')
    verify_configuration()
    run([*COMPOSE, 'up', '-d', '--force-recreate', 'auth', 'world'])
    wait_for_port(LOGON_PORT)
    wait_for_port(WORLD_PORT)
    provenance = {key: PINS[key] for key in ['binary_sha256', 'source_commit', 'database_commit']}
    provenance.update(server='vmangos', binary_release=PINS['binary_tag'] + '/' + PINS['binary_asset'])
    (ROOT / 'provenance.json').write_text(json.dumps(provenance, indent=2) + '\n')
    print(f'Reference Server ready on 127.0.0.1:{LOGON_PORT} and :{WORLD_PORT}. Runtime: {ROOT}')


if __name__ == '__main__':
    main()
