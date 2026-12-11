# LyraCore adapter

The adapter connects the Headless Client to a local Native Host. The Account must already exist.
It takes its password from stdin, or from `WIRE_PASSWORD_<UPPERCASE_ACCOUNT>` or
`WIRE_FIXTURE_PASSWORD` for a disposable local fixture. It has no default password.

```sh
printf '%s' "$PASSWORD" | adapters/lyracore/wire.sh ACCOUNT Character
```

`wire.sh` keeps the positional Account and Character interface. Further arguments select a legacy
Rust scenario. `WIRE_BIN` selects an existing `vanilla-wire`; otherwise the script builds it from
this repository. `WIRE_HOST`, `WIRE_LOGON_PORT` and `WIRE_WORLD_PORT` select the local listeners.
The host defaults to `127.0.0.1`, logon to `3724`, and world to the realm-list address.
`WIRE_CLASS` and `WIRE_RACE` default to `warrior` and `human` for Character creation.

`adapter-env.sh` provides `resolve_lyracore` for scripts that need the Module. It checks
`LYRACORE_DIR`, or the working directory, for `native-host/`, `module/` and `Cargo.toml`.
Connecting through `wire.sh` needs no source checkout.

To use this checkout from LyraCore's pinned CLI:

```sh
LYRACORE_WIRE_HARNESS_DIR=/path/to/wire-harness ./lyracore dev smoke ACCOUNT Character
```

The CLI builds and runs `vanilla-wire smoke` directly, with the password on stdin. Keep the binary
name, `adapters/lyracore/` directory and `wire.sh` available for CLI consumers. No adapter starts,
restarts or provisions a Realm. Use a local Realm you own.

## Data scenarios

Schema 4 scenarios use one pre-existing Account per named Character. Set `WIRE_PEER_ACCOUNTS` to
the additional Account names in Character order and pass their passwords on later stdin lines.
The adapter prepares each Character's Fixture Verbs and reconnects that Account when a step asks.

The fixture adapter calls these existing debug reducers as the Operator: `debug_set_level(character_guid, level)`,
`debug_teleport(character_guid, map_id, x, y, z, orientation)`,
`debug_set_money(character_guid: u64, copper: u32)` and
`debug_spawn_at_feet(character_guid: u64, creature_entry: u32, offset: f32)`.
The `creature_corpse` verb calls
`debug_spawn_corpse_at_feet(character_guid: u64, creature_entry: u32, offset: f32)`. That reducer
is not in core yet; the adapter needs a core revision that has it. In one transaction it spawns the
creature, records the Character's Loot Tag and kills the creature for the Character, with no threat
or engagement, so the creature never acts. The adapter binds the GUID from the dead creature's
CREATE. Separate `debug_apply_damage` and `debug_kill_creature` calls would leave a hostile creature
live between calls, and the damage reducer leaves it at 1 health or more because armour applies
after its cap.
The `gameobject` verb calls
`debug_spawn_gameobject_at_feet(character_guid: u64, gameobject_entry: u32, offset: f32)`. That
reducer is not in core yet. It spawns the world template of that entry at the Character's forward
offset, on its map and instance and facing its orientation, as vmangos `.gobject add` does from
the GM's position. It refuses an entry without a template. The existing `debug_spawn_gameobject`
takes an absolute position, always faces north and inserts an invented template for an unknown
entry, so a missing template would pass setup unnoticed.
Creature offsets follow the Character's orientation. Captured CREATE updates bind each scenario
creature id to the spawned GUID and verify its entry and position.

The `game_event` verb calls `debug_event_start(event_entry: u32)` or
`debug_event_stop(event_entry: u32)`, which refuse an event the Realm has not imported. Cleanup
calls `debug_event_clear(event_entry: u32)` to hand the event back to its calendar. The core tier 1
Transport must handle `FixtureVerb::GameEvent` at the next pin.

The known-node verb calls the agreed T2d reducer
`debug_learn_taxi_node(character_guid: u64, node_id: u32)`. Core must restrict it to the Operator and
`debug_reducers`, validate the Character and `game_taxi_node`, and use the discovery path to persist
the known node without starting a flight or sending a packet. The adapter's exact call is unit-tested;
live verification of this verb and the complete LyraCore taxi scenario is pending T2d. The other
required reducers already exist. Fixture creatures in LyraCore live for the disposable Realm's
lifetime; use a fresh Realm when resetting them.

The `quest` Fixture Verb uses `debug_grant_quest(character_guid: u64, quest_entry: u32)`.
Both `state = "incomplete"` and `state = "complete"` use the normal grant path. Both adapters verify
every quest slot in the final Character CREATE: declared entries in order, zero objective progress,
no timer, and either zero state flags or exactly the complete flag 0x01000000. A complete fixture
must reach that state through ordinary grant effects, as quest 2158 does without objectives.
Missing quests, the wrong completion state, timers or objective progress fail setup. The core tier 1 Transport
must handle `FixtureVerb::Quest` at the next pin, calling this reducer in fixture order.

The `item` Fixture Verb uses `debug_grant_item(character_guid: u64, entry: u32, count: u32)`.
Both adapters require one owned backpack stack with the declared entry and count in the final
login snapshot, then bind its full GUID to the fixture id for sell requests. Core tier 1 must
apply the verb and populate the same binding at the next harness pin.

The `spell` Fixture Verb calls `debug_learn_spell(character_guid: u64, spell_id: u32)`.
Both adapters check the private final-login `SMSG_INITIAL_SPELLS` list for every declared spell.
Missing spells fail setup. Core tier 1 needs the same verb application and final-login check.
