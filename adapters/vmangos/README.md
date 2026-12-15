# Reference Server

This adapter runs vmangos's prebuilt Linux amd64 release and MariaDB in Docker. It publishes only
loopback logon port 13724 and world port 18085 ([other instances](#several-instances) use
others). The database has no host port. Runtime files live under
`$HOME/.cache/lyracore-scratch/reference-server/`, including archives, SQL, credentials, extracts
and logs. Keep that directory outside Git.

You need Docker with Compose, Python 3.12 or later, `gh`, the harness binary and a build-5875 client.
The setup script runs `lyracore config` in the specified checkout and reads its `client-data` value.
The command is `config`, without `get`. Use an installed CLI at the checkout's pinned revision.
The script reads the checkout and client files without editing them.

```sh
newgrp docker <<'DOCKER'
python3 adapters/vmangos/setup.py \
  --lyracore-checkout /path/to/LyraCore \
  --lyracore-cli /path/to/installed/lyracore
DOCKER
```

No sudo or vmangos source checkout is needed. Both Docker images are pinned by digest. The script
loads all four MySQL dumps into the Reference Server's MariaDB and creates two Accounts:

| Account | gmlevel | Purpose | Password file under `credentials/` |
| --- | --- | --- | --- |
| `CONFORMANCE` | 0 | Scenario gameplay | `player-password` |
| `CONFORMANCEGM` | 5 | Fixture setup in a separate World Session | `gm-password` |

For a schema 4 scenario, `reference.sh record-checked` provisions one more gameplay Account per
additional Character, named `CONFORMANCE2` through `CONFORMANCE16`. Their password files are
`peer2-password` through `peer16-password`. It resets every named Character before each sample
and after recording. The wrapper supplies all gameplay passwords, followed by the GM password,
on stdin. It starts and stops the Reference Server only when it was down before the command.

Passwords are generated locally, stored with mode 0600 and passed through stdin. Setup writes both
`account.gmlevel` and realm 1's `account_access` entry, removes older grants for these Accounts,
and checks them. An older single-Account runtime retains its gameplay password when migrating.

Setup explicitly sets `GM.LoginState`, `GM.AcceptTickets`, `GM.Chat`, `GM.WhisperingTo` and
`GM.CheatGod` to zero. `GM.Visible = 1` keeps the GM visible rather than applying hidden mode.
`GM.CreditOnDie = 1` pins the vmangos default (`World.cpp` and `mangosd.conf.dist` at the pinned
revision), so earlier runtimes already ran with it. With it, `.die` deals the killing damage as the
GM, and a corpse fixture keeps the Character as its loot recipient.
It reads these values back, then recreates the auth and world containers so the new configuration
is loaded. Before each fixture, the adapter checks the configuration and both gameplay security
levels again. You can run the same read-only check yourself:

```sh
newgrp docker <<'DOCKER'
python3 adapters/vmangos/setup.py --verify-account CONFORMANCE
DOCKER
```

The GM World Session applies the [Fixture Verbs](../../docs/scenarios.md#fixture-verbs).
Its security level 5 is required for `.npc spawn add`, `.npc spawn delete`, `.gobject add` and
`.gobject delete` at the pinned revision; `.modify money` requires level 4.
Corpse fixtures also use `.gm on`, `.freeze` and `.die`.
The final login CREATE cannot show a corpse as lootable at this revision: `Map::Add` sends nearby
objects before `HandlePlayerLogin` registers the Character with `ObjectAccessor`. The adapter
therefore checks for health 0 and the tapped-by-player flag. Gameplay runs on the other Account throughout. The adapter reconnects the scenario Character and checks its
name, race, class, level, position and orientation before capture.
Teleport acknowledgements use a full-width GUID, matching the pinned server's
[packet reader](https://github.com/vmangos/core/blob/d9173eca3ea08dd985c52dabbcc826898d1d0b77/src/game/Server/Packets/Movement.cpp#L16-L23).
The shared client encoder uses a packed GUID, which this server rejects.

## Several instances

Set `REFERENCE_INSTANCE=N` (1 through 9) on `reference.sh` or `setup.py` to run several Reference
Servers on one machine, for example one per author recording at the same time. Unset or 1 is the
instance described above, and keeps a caller's `COMPOSE_PROJECT_NAME`. `reference.sh` maps N to
its ports, Compose project and runtime directory and exports them; `setup.py`, `compose.yml` and
the fixture adapter read them and default to instance 1 without them:

| Instance | Logon port | World port | Compose project | Runtime directory |
| --- | --- | --- | --- | --- |
| 1 | 13724 | 18085 | `lyracore-reference` | `reference-server/` |
| N > 1 | 13724 + 10(N-1) | 18085 + 10(N-1) | `lyracore-reference-N` | `reference-server/instances/N/` |

Every instance uses instance 1's archive cache, binaries, SQL imports and client extracts read-only.
Its own runtime directory holds its database, `db.env`, configuration, credentials, logs,
diagnostics, recordings, `provenance.json` and `.audit.lock`. Provision instance 1 first, then each
other instance; that loads its own database and creates its own Accounts and passwords, without a
second extraction or client checkout:

```sh
REFERENCE_INSTANCE=2 adapters/vmangos/setup.py
REFERENCE_INSTANCE=2 adapters/vmangos/reference.sh record-checked SCENARIO OUTPUT
REFERENCE_INSTANCE=2 adapters/vmangos/reference.sh down
```

Every `reference.sh` command, including `up`, `down`, `ps`, `logs` and `setup`, acts only on the
selected instance. `record` and `record-checked` connect to its ports, and fixture resets and peer
Accounts use its database. To run `vanilla-wire record` on instance N without `reference.sh`, export
its `REFERENCE_LOGON_PORT` and `REFERENCE_WORLD_PORT` too: the fixture adapter accepts only the
instance's endpoints. Each instance needs about 4 GB of memory at its container limits.
Instances do not coordinate: give each concurrent user their own instance, for example by
holding one lock file per instance.

## Archive cache and re-pinning

`pins.json` records source and database commits, release tags, asset names, release asset ids and
archive SHA-256 values. Both archives live in the local content cache:

```text
$HOME/.cache/lyracore-scratch/reference-server/cache/sha256/<archive SHA-256>
```

Setup uses this cache first and checks the checksum on every use. It can migrate a matching archive
from the older `downloads/` directory or `$HOME/.cache/lyracore-scratch/vmangos-db/`. On a cache miss
it downloads the exact release asset id through `gh api`. A changed checksum fails; no newer release
is substituted. Keep both cached archives when cleaning extracted files. They are what permits
rebuilding the pinned runtime after upstream deletes a moving release's assets. Never commit them.

To re-pin:

1. Read `gh api repos/vmangos/core/releases/tags/latest` and the `db_latest` release. Select the
   binary and database assets. Record their ids and names, then resolve both full commit SHAs.
2. Download each selected asset by id, compute its SHA-256 and verify the release's digest when
   present. Review the source/configuration changes at those SHAs. Change all affected fields in
   `pins.json` together.
3. Stop this disposable Reference Server with `reference.sh down`. Retain its archives in a local
   backup, and move its runtime directory aside. Create a fresh runtime with the new archives under
   `cache/sha256/`. Do not reuse a database or client extracts from a different pin.
4. Run setup, check gmlevel 0, record each affected scenario again and review the scrubbed traces.
   Include the pin change and recordings in the harness PR. Never push data or post upstream.

A missing cached archive whose release asset was deleted requires a maintainer's retained copy or
a reviewed re-pin. The script does not build vmangos from source.

## Client extracts and scope

The release's MapExtractor, VMapExtractor and VMapAssembler produce maps, DBCs and vmaps from the
client's MPQs. MoveMapGenerator uses two workers, the release's configuration and off-mesh
connections to build navigation for both continents, instances and transport decks. Allow many
hours for the first run. Follow progress in `logs/MoveMapGenerator.log` under instance 1.
Maps, collision and navigation remain enabled. Areas without walkable geometry can lack tiles.

For an older installation with only the starting tile, stop all instances before running the
instance 1 setup command again. It reuses the client extracts and generates navigation. Other
instances require that step to finish. A successful run writes `data/mmaps/.full` with the
binary pin. Remove that marker before rerunning setup if you delete or replace tiles.
Keep recordings and matching imports on the same snapshot of `data/mmaps`.

The taxi scenario follows a DBC flight spline and does not claim ground-navigation coverage.
The commands are in `setup.py`; tools and logs stay in the runtime directory. A completed run reuses
its extracts for the same binary pin.

The server needs DBCs at `data/5875/dbc`; setup links that path to `data/dbc`.
`StrictVersionCheck = 0` disables the original executable checksum check for the Headless Client.
SRP authentication remains enabled. This setup does not test client executable integrity.
Warden is disabled by the pinned release's default configuration.

## Login and recording

Build with `cargo build --locked --bin vanilla-wire`. If `cargo` is not on `PATH`, run
`source "$HOME/.cargo/env"` first. If the target directory is outside the
checkout, set `WIRE_BIN` to its `debug/vanilla-wire`. The connection scenario fixes the name `Conformant`; the taxi scenario uses `Taxirider`.
The wrapper uses `Conformsetup` for the separate GM Character and supplies both passwords:

```sh
newgrp docker <<'DOCKER'
adapters/vmangos/reference.sh record traces/connection_identity.json
adapters/vmangos/reference.sh record traces/taxi_single_hop.json scenarios/taxi_single_hop.toml
DOCKER
```

For a new Golden Trace, use the checked command. It starts the provisioned Reference Server if
needed, or reuses all three running services. It resets only the scenario Character on the local
`CONFORMANCE` Account, records twice, compares the second sample under the scenario's Equivalence
Rules, and removes that Character. It stops the services only when it started them. The output
must be a new path; it is removed if any step fails. Both samples are written by the recorder,
and the second stays only in the local scratch directory until comparison finishes.

```sh
cargo build --locked --bin vanilla-wire
newgrp docker <<'DOCKER'
adapters/vmangos/reference.sh record-checked \
  scenarios/connection_identity.toml \
  "$HOME/.cache/lyracore-scratch/reference-server/recordings/identity-check.json"
DOCKER
```

To record several scenarios in one Reference Server session, pass more `SCENARIO OUTPUT` pairs:

```sh
newgrp docker <<'DOCKER'
adapters/vmangos/reference.sh record-checked \
  scenarios/time_controls.toml "$HOME/.cache/lyracore-scratch/reference-server/recordings/time.json" \
  scenarios/lottery_requests.toml "$HOME/.cache/lyracore-scratch/reference-server/recordings/lottery.json"
DOCKER
```

Every pair is validated before anything starts, and each needs its own output path. The server starts
at most once. Each pair is then recorded as above. A failed pair loses only its own output, the
remaining pairs still run, and the command ends with a `[reference] PASS <scenario>` or
`[reference] FAIL <scenario>` line per pair. It exits with code 1 if any pair failed or the server
could not be started or stopped. With several pairs, a failed shutdown keeps the outputs that
passed.

Exit code 2 means the command arguments, scenario, output path, missing provenance, or binary need
attention. Exit code 1 means server startup, fixture setup, recording, cleanup, shutdown, or
comparison failed; the last message names the failed step. Any failure removes the output. A partial
running server is left for inspection. Use a fresh output path for another attempt. Only move a
checked trace into `traces/` after review.

Checked recordings hold `.audit.lock` in the Reference Server directory from fixture
setup through both recordings and cleanup. It shares the lock with conformance audits. A checked
recording exits with code 3 and a lock message when either is active; rerun after it finishes.

The output directory must exist, and the output file and scenario Character must be absent.
Before a rerun, delete the previous disposable Character through the protocol and use a fresh
output path. For the local Reference Server only:

```sh
WIRE_CRASH_DIR="$HOME/.cache/lyracore-scratch/reference-server/diagnostics" \
  target/debug/vanilla-wire scenario char-delete \
  --host 127.0.0.1 --logon-port 13724 --world-port 18085 \
  --account CONFORMANCE --character Conformant --password-stdin \
  < "$HOME/.cache/lyracore-scratch/reference-server/credentials/player-password"
```

The recorder hashes packet text before writing. It retains opening and checkpoint opcodes, including
ambient movement covered by named scenario rules. Review the scrubbed trace and its header before
committing. [Trace rules](../../docs/traces.md) describes candidate recording and comparison.

The vmangos adapter retries at most twice after a typed client-proof rejection or server-proof
mismatch and logs each handshake without credentials or proof bytes. A third failure aborts.
Other failures do not retry.
At source revision `d9173eca3ea08dd985c52dabbcc826898d1d0b77`,
[BigNumber](https://github.com/vmangos/core/blob/d9173eca3ea08dd985c52dabbcc826898d1d0b77/src/shared/Crypto/BigNumber.cpp)
serializes at minimal length when no minimum is specified.
[SHA1](https://github.com/vmangos/core/blob/d9173eca3ea08dd985c52dabbcc826898d1d0b77/src/shared/Crypto/Hash/SHA1.cpp)
uses that form for BigNumber input, and
[SRP6](https://github.com/vmangos/core/blob/d9173eca3ea08dd985c52dabbcc826898d1d0b77/src/shared/Crypto/Authentication/SRP6.cpp)
hashes A, B and K through it. A zero most-significant byte therefore changes the proof input relative
to this client's fixed-width hashing. The server proof also hashes M this way. The retry generates
fresh ephemeral values; a third failure aborts. The failure rate has not been measured.
Setup generates a full-width salt to avoid a persistent short-salt mismatch.

```sh
newgrp docker <<'DOCKER'
adapters/vmangos/reference.sh ps
adapters/vmangos/reference.sh logs --tail 30 world
adapters/vmangos/reference.sh down
DOCKER
```

`down` removes this Compose project's containers and network; runtime files and the archive cache
remain. Never use this fixture adapter against a production or shared Realm.

The `game_event` Fixture Verb reads the event with `.event ID`, then sends `.event start ID` or
`.event stop ID` when that changes it, and reads it again. Cleanup restores whether the event
runs, not its calendar. Both commands rewrite the event's start time in memory
(`GameEventMgr::StartEvent` and `StopEvent` with `overwrite`), and `CheckOneGameEvent` subtracts
the leap days counted since the calendar's first year. So a yearly event that cleanup stopped
can start again at the next event check: Children's Week, started and then stopped in December,
runs again for about two days. No command reloads the calendar, so record a scenario with this
verb last in a session, or restart the Reference Server after it; the server reads the calendar
from `game_event` at startup. The commands are `HandleEventInfoCommand`,
`HandleEventStartCommand` and `HandleEventStopCommand` in the pinned
[ServerCommands.cpp](https://raw.githubusercontent.com/vmangos/core/d9173eca3ea08dd985c52dabbcc826898d1d0b77/src/game/Commands/ServerCommands.cpp).

The `quest` Fixture Verb uses `.quest add ENTRY CHARACTER`. The final login snapshot verifies
the declared log entries and incomplete or complete state through the same check as the LyraCore
adapter. Complete state must follow from the normal add command; quest 2158 needs no objectives.
The command is defined by `ChatHandler::HandleQuestAddCommand` in the pinned
[CharacterCommands.cpp](https://raw.githubusercontent.com/vmangos/core/d9173eca3ea08dd985c52dabbcc826898d1d0b77/src/game/Commands/CharacterCommands.cpp).

For `spell_direct_damage_outcomes`, use the [spell roll recorder](../../docs/spell-rolls.md).
The checked wrapper records one 2,000-cast diagnostic per target level under the shared audit lock.
It retains counts and small witnesses, removes its fixtures and does not take a repeat rate sample.

The `item` Fixture Verb selects the gameplay Character and sends `.additem ENTRY COUNT`.
Both adapters verify and bind the owned backpack stack from the final login snapshot before capture.
The command is `ChatHandler::HandleAddItemCommand` in the pinned
[CharacterCommands.cpp](https://raw.githubusercontent.com/vmangos/core/d9173eca3ea08dd985c52dabbcc826898d1d0b77/src/game/Commands/CharacterCommands.cpp).

The `spell` Fixture Verb selects the gameplay Character, drains pending setup frames, then sends
`.learn SPELL`. Selection must settle before a GM command reads it; the same ordering applies to
money setup. Both adapters require each declared spell in the final-login `SMSG_INITIAL_SPELLS`.
The pinned command is `HandleLearnCommand` in
[CharacterCommands.cpp](https://raw.githubusercontent.com/vmangos/core/d9173eca3ea08dd985c52dabbcc826898d1d0b77/src/game/Commands/CharacterCommands.cpp).
