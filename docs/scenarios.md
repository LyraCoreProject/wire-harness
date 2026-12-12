# Scenarios

A scenario is TOML. It names one Behavior, Fixture Verbs, typed client packets, checkpoints and
Equivalence Rules. TOML keeps ordered steps readable in diffs and matches the Feature Ledger's
format. Unknown fields fail, so a typo cannot silently change a recording. This is the format
choice for LyraCore ADR 0005.

## Check strictness before a PR

After recording a Golden Trace and registering it in `src/catalogue.rs`, run
`vanilla-wire strictness SCENARIO`. Add `--json` for machine-readable output. The command uses the
committed scenario and raw decoded trace; it does not connect to a server. It changes decoded
fields, packet presence and order, checkpoints, recipients, and arrival times at named timing
bounds. It sends each candidate through the conformance comparator. It injects recorded opcodes with
Character and creature subjects where the decoded packet has a GUID. It also injects declared
packets labelled opening at connection checkpoints to check the opening exemption.

The report counts each distinct candidate once, then lists detected mutations, survivors explained
by a named Equivalence Rule, and unexplained survivors. In-process callers can use
`wire_client::strictness::analyze(&GoldenTrace)`. Inspect each survivor and tighten the scenario or
rule before opening a PR.
New catalogue scenarios must have zero unexplained survivors. `vanilla-wire strictness-gate` checks
the whole catalogue against `strictness_allowlist.json`, one scenario per core, largest trace
first. That file records existing gaps with a
reason for each mutation id. CI checks that the entries match the current report exactly.
For pull requests, CI also rejects entries absent from the allowlist at the merge base with main.
The pull request introducing the file establishes the initial approved entries. Later additions
need a maintainer to change the base allowlist in its own reviewed pull request.
The report also names the built-in `time_tolerance_ms` and `stream_interleaving` rules.
An excusal counts only when the mutation fits the rule's opcode, field, Character, checkpoint, and
subject intent. For an unexpected-packet rule without `subject_guid_high`, the analyzer derives
allowed subject GUID high bits from packets observed under that rule in the Golden Trace. It allows
packets without a decoded subject only when the Golden Trace records one under that rule. The
report marks mutations outside that intent unexplained.

`--json` emits one object with `schema_version: 2`, `scenario`, `behavior`, `mutations`,
`detected`, `detected_mutations` as ids, `excused_by_rule` as a name-to-count map,
`excused_mutations` as name-to-id lists, `rule_intents` as concrete selector descriptions, and
`unexplained_survivors` as objects with stable `id` and short `description`. Keys and arrays have
deterministic order. Mutation ids use indices in the raw Golden Trace, so a trace revision can
change them. The measure tests this finite set of wrong results, not every possible packet change.

`schema_version = 3` requires an opening phase, 1 through 256 fixtures and 1 through 256 steps.
Identifiers use lowercase letters, digits and underscores. The first fixture must be the only
Character. Its name has 2 through 12 ASCII letters, with only the first capitalized. The adapter
requires that name to be absent and checks race, class, level and position after setup. Reset that
disposable fixture before rerunning. Accounts are provisioned separately. Credentials never
belong in a scenario.

## Named Characters

`schema_version = 4` declares 1 through 16 `[[characters]]`. Each has a lowercase `id` and a
`fixtures` array. Its first Fixture Verb is `character`; later verbs apply only to that Character.
The `race` in each Character fixture selects its faction. The adapters prepare every Character on
a separate Account. Set `WIRE_PEER_ACCOUNTS` to the additional Account names in Character order,
separated by commas. Send their passwords on stdin after the first Account password. The vmangos
adapter reads the GM password after those peer passwords. Accounts and passwords stay outside TOML.

Each step names its acting `character` and has exactly one `send` packet or `action`. A packet may
target the actor with `target = "character"`, another Character with
`target = { named_character = "watcher" }`, or one of the actor's fixtures. Session actions
are `connect`, `disconnect` and `reconnect`. `initially_connected = false` on a Character delays its
World Session until a `connect` step. Every checkpoint lists each Character once under
`[[steps.checkpoint.characters]]`. Each entry has its own ordered `replies`, named `broadcasts`,
field `expect` assertions and optional `creates` assertions. A `creates` name requires a CREATE
object update for that Character in that recipient's stream.

A `CMSG_QUESTGIVER_STATUS_QUERY` can name a world database spawn directly with
`target = { spawn = { entry = 16107, guid = 3494, gameobject = false } }`. Use the template
entry and low GUID from the pinned database. Both are nonzero 24-bit values. Set
`gameobject = true` for a GameObject. To check that an event removes a spawn, query the
same GUID in both states. The absent state requires a silent checkpoint with the ordered
name-query reply. A missing CREATE alone does not establish absence.

`walk` moves the actor from its current scenario position to `to` at `speed` yards per second,
at most 7. It sends start, heartbeat every 200 ms, and stop packets. The runner receives from all
connected Characters between sends. Its checkpoint window must exceed the walk duration.
The same runner accepts a virtual-clock `MultiTransport`; `receive` advances that shared clock
when it has no packet. A core tier 1 Transport can use one fixture connection per Character and
route each delivery instruction to the recipient's stream.

A request the server answers only to other Characters, such as a guild invite or a minimap ping,
needs no assertion for the actor when another Character in the checkpoint expects a packet.

Guild petition requests take no handle: the runner uses the charter, petition id and guild id last
sent to any Character in the scenario, since signers never receive the charter themselves. It reads the charter from an object update of entry 5863, the petition id from
`SMSG_PETITION_SHOW_SIGNATURES` and the guild id from the actor's own guild id field.

### Social requests

Chat (`CMSG_MESSAGECHAT`, `CMSG_CHAT_IGNORED`, both emote requests), `CMSG_WHO`, the friend and
ignore requests, the Chat Channel requests, `CMSG_INSPECT` and the duel answers are typed. Request
strings hold 1 through 64 bytes on one line, and chat text cannot start with `.` or `!`, which the
Reference Server reads as a command. `CMSG_DUEL_ACCEPTED` and `CMSG_DUEL_CANCELLED` take no
argument: the runner names the flag of the last `SMSG_DUEL_REQUESTED` the acting Character received.
The same string limit holds for `CMSG_TELEPORT_TO_UNIT`, the party, guild and petition requests,
and the names in `CMSG_CHAR_CREATE` and `CMSG_CHAR_RENAME`. `CMSG_UPDATE_ACCOUNT_DATA` text may span
lines or be empty, up to 4,096 bytes with no NUL.

Several of these requests answer with different packets, or with none, so they need no `expect`
assertion: the checkpoint's exact reply list and its broadcasts state the outcome. A Refusal that
vmangos does not answer is a checkpoint that declares nothing.

## Generated variants

Keep the base TOML and Golden Trace unchanged. A companion `variants/<base-id>.toml` declares
the axes for that scenario. `cargo run --bin generate_variants` writes derived TOML to
`scenarios/generated/`; `cargo run --bin generate_variants -- --check` fails if a generated file
is stale. The catalogue test makes the same check. The generated text includes the base file's
SHA-256, and its own bytes are the `scenario_sha256` in the Golden Trace. A base edit therefore
requires new generated files and checked recordings. Do not edit generated TOML by hand.

Each `[[variants]]` has one `axis`. The generated id is `<base-id>__<axis>`. Axes use one actor
named `actor`; observer axes also use `viewer`. The actor keeps the base fixtures, packets,
checkpoints and Equivalence Rules. For an observer, the generator adds an object-update stream to
the viewer's checkpoints. If the base has a Character scope, the generated rule includes both
named Characters so the viewer can compare the actor's updates. This is the only change to an
inherited rule by default. `scope_packets` may add subject paths when a new viewer stream needs
the base Character scope. The taxi late observer declares the teleport subject at opcode 197.
The viewer's ambient creature movement stays under the base scenario's
unexpected-packet rule if one exists. Other packets remain strict.

| Axis | Declaration | Generated action |
| --- | --- | --- |
| `observer` | `viewer` Character fixture | Viewer stays connected through every step. |
| `late_observer` | `viewer`, `step`, `after_ms` | Viewer connects during that step. Its checkpoint requires the actor's CREATE. |
| `reconnect` | `step`, `after_ms` | Actor disconnects and reconnects during that step, retaining its GUID. |
| `opposite_faction` | Opposite `race`, optional `at`; `character` for schema 4 | Replays the base with that Character's race and position. Choose fixtures that accept both factions. |
| `spawn_beside_viewer` | `viewer`; base must spawn a creature | Prepares the viewer first. Opening checks require the actor's creature CREATE in the viewer's stream. |

The first, second, third and fifth axes accept schema-3 bases and derive schema 4. The faction
axis preserves the base schema. Each declaration yields one variant; axes are not combined.
The generator refuses unknown fields, duplicate axes, absent event steps and invalid event times.

Timed axes produce `[[steps.events]]` with `after_ms`, `character` and a `connect` or `reconnect`
`action`. Only packet steps accept events. Times increase and fall inside the checkpoint window.
The runner collects all connected Characters until each event, changes that World Session, then
continues to the original checkpoint deadline. It keeps declared replies and broadcasts from the
new connection in that checkpoint. Undeclared login packets use the opening stream for
`opening.window_ms` after the connection returns. Malformed declared packets remain differences.

Variant declarations may add rules where the new situation requires them. `scope_packets` adds
subject paths; timed variants accept `identities`, `clocks`, `tolerances` and `packet_timing`.
The late observer accepts `watcher_movement` and `viewer_broadcasts` for its new streams and
`exclude_self_for` to omit the viewer's own object updates. Both timed variants accept
`unexpected_packets` for subject-filtered ambient opcodes. Reconnect `replies` must retain every base reply in order;
it may add packets replayed during login. `values_only_assertions` restricts inherited object
field assertions to VALUES updates so the reconnect CREATE does not count as a second purchase
or state change. The comparator still compares the CREATE fields with the Golden Trace.
Faction variants accept `unexpected_packets` and
`unexpected_subjects`, which can add a subject selector to an inherited exception that lacks one.
A variant cannot remove an inherited rule.

The committed declarations make these comparison changes. Both taxi variants also permit
creature emotes during the node query, restricted by subject GUID type.

- The taxi late viewer connects at 40,000 ms near Sentinel Hill and sees the rider before landing.
  The viewer's own login state is outside this check. The actor's VALUES, the viewer's peer VALUES,
  and both recipients' peer CREATE fields remain compared. CREATE clocks and GUID words use
  named clock and identity rules. Position sampling allows 8 units per coordinate, corresponding to 250 ms at
  32 units per second. Elapsed spline time allows 250 ms and orientation allows 0.1 radians.
  The spline points, destination, flags, mount and duration remain checked.
- Taxi reconnect also occurs at 40,000 ms. It adds the resumed taxi packets to the reply sequence.
  Only the resumed spline's start position and remaining duration receive the 8-unit and 250-ms
  sampling bounds. The original spline stays under the base rules. The unit-flags VALUES delivery
  bound accounts for one 1000-ms zone poll. Landing and dismount allow 400 ms,
  covering 250 ms login time, a 100-ms landing tick and 50 ms delivery jitter. Fare and other
  VALUES keep their inherited timing bounds.
  The new login snapshot also includes seven allocated item GUID words, covered by identity rules.
  `exclude_create_values` names only its skill-slot fields 718 through 1101, whose order changes
  between logins. This range follows the build-5875 skill array, 128 slots of three words. It does
  not cover mount, unit flags, money, movement or any VALUES update. Skill conformance needs a
  separate scenario that compares skills by id.
- The faction variant changes the arriving human warrior to an orc. Its inherited transport-notice
  exception now decodes and requires a Character subject. A separate exception permits creature
  emotes during that connection. Peer CREATE assertions remain required.
- The bank observer adds no field exceptions. The spawn variant additionally requires exactly one
  CREATE for the banker in the viewer's opening packets and compares its GUID, kind and object type.
  The actor's opening packets bind that fixture by creature entry. Other opening fields stay
  outside comparison. Bank-open replies must name the banker identified during opening in both
  the base and generated scenarios.

Record each generated file with `adapters/vmangos/reference.sh record-checked SCENARIO OUTPUT`.
That command writes two independent scrubbed samples and compares them before retaining the
Golden Trace. Register it in `src/catalogue.rs`. The catalogue test checks generated files,
recorded hashes and membership; `strictness-gate` then measures every variant.

To record at the same time as someone else on one machine, use your own Reference Server instance:
`REFERENCE_INSTANCE=N adapters/vmangos/reference.sh record-checked SCENARIO OUTPUT`. See
[several instances](../adapters/vmangos/README.md#several-instances).

Core tier 1 must pin a harness revision containing these entries and add each variant id to its
Behavior's Feature Ledger `scenarios`. Add a tier 1 test for each id in
`module/tests/conformance/tier1.rs` using `run_multi_scenario`, which calls
`runner::run_multi_on`. `MultiOperatorTransport` in the adjacent `transport.rs` must prepare
one fixture connection per named Character, keep its shared virtual clock across timed
`connect` and `reconnect` events, and deliver packets to every connected recipient. The taxi
test must read the actor's schema-4 fixtures when it builds the route and flight master. The
bank test must install the friendly banker template used by the base test. Run each new tier 1
test, then `./conformance/baseline <scenario>` to add its id, harness revision, scenario hash and rule
signatures to `conformance/tier1-baseline.json`. The audit and scoreboard iterate the catalogue
after the pin and ledger update. These harness recordings make no core tier 1 pass claim.
For `spawn_beside_viewer`, core must connect the viewer before `prepare_fixtures` spawns the
actor's creatures and retain the viewer's CREATE in its opening observations. The current
`MultiOperatorTransport::prepare` prepares all fixtures before connecting Characters, so it
needs that ordering change before this axis can pass tier 1.
For the visibility faction variant, `seed_visibility_world` must accept the orc warrior fixture
and install its start items as well as the human warrior's. It currently requires both Characters
to be human warriors.

```toml
[[steps]]
id = "arrival"
character = "arriving"
action = { kind = "connect" }

[steps.checkpoint]
window_ms = 3000

[[steps.checkpoint.characters]]
character = "watcher"
creates = ["arriving"]
broadcasts = [{ opcode = 169, stream = "objects" }]

[[steps.checkpoint.characters]]
character = "arriving"
creates = ["watcher"]
broadcasts = [{ opcode = 169, stream = "objects" }]
```

Schema 4 traces carry `header.characters`, a map from Character id to GUID, and a `character` on
each packet. The comparator keeps a separate stream for each recipient and one GUID bijection for
the whole trace. A Character GUID first seen by one recipient must keep that mapping when another
recipient sees it. Unlisted opcodes remain errors. During `connect` and `reconnect`, undeclared
packets from the connecting Character are recorded as opening packets and excluded from comparison;
declared opcodes in that checkpoint still compare. `rules.character_scope` may set
`all_characters = true` to retain object updates for every named Character. The
`creates_only = true` option keeps full CREATE updates for peer Characters and excludes own login
and other object updates from comparison. Use it when a scenario checks peer visibility. The raw
scrubbed packets remain in the trace. Schema 3 files and traces keep their existing bytes and hashes.

Random, identity, clock, data-field, packet-timing and unexpected-packet rules may name one
`character`. With no selector, a rule applies to every Character. Identity and clock origins
remain separate per recipient; GUID mapping remains shared across all recipients.

## Fixture Verbs

| Verb | Fields | Meaning |
| --- | --- | --- |
| `character` | `name`, `race`, `class`, `level`, `at` | Create the Character; `at` has map, x/y/z in yards and orientation in radians. |
| `item` | `id`, `entry`, `count` | Grant one backpack stack, with nonzero entry and count from 1 through 255; entries and binding ids are unique. Setup fails if the item template cannot hold this count in one stack. |
| `spell` | `spell_id` | Learn a spell from 1 through 65535; no duplicates. Both adapters require it in the final login spell list. |
| `money` | `copper` | Set the exact balance, from 0 through 2,147,483,647; at most once. |
| `party` | `members`, `loot_method`, `loot_threshold` | Form a Party led by this Character from 1 through 4 earlier, initially connected Characters, before any corpse fixture; at most once, and each Character is in one Party. Schema 4 only. Naming either loot field sets both, from `loot_method` 0 through 4 (default 3, group loot) and `loot_threshold` 0 through 6 (default 2); under master loot the leader is the master looter. Both adapters form it from the Characters' own requests and require the confirming `SMSG_GROUP_LIST`. A Party outlives a disconnect, so the scenario must end it with `CMSG_GROUP_DISBAND`. |
| `quest` | `entry`, `state = "incomplete"` or `"complete"` | Add a quest to the next log slot, with no objective progress or timer. The normal grant path must produce the declared state. Entries are nonzero and unique; at most 20. |
| `pet` | `entry` | Give a Hunter a pet tamed from a creature of `entry`, nonzero; at most once. Both adapters require the pet bar and the pet's CREATE in the final login. |
| `game_event` | `event`, `state = "start"` or `"stop"` | Hold a Game Event running or stopped from 1 through 65535, whatever its calendar says; events are unique. Events are server-wide, so cleanup hands each back. On vmangos, cleanup restores whether the event runs, not its calendar: `.event start` and `.event stop` rewrite the event's start time in memory, and vmangos subtracts leap days when it checks a yearly event, so an event that cleanup stopped can start again at the next check (Children's Week for about two days). Record a scenario with this verb last in a session, or restart the Reference Server after it. |
| `known_flight_node` | `node_id` | Learn one node, from 1 through 256; no duplicates. |
| `creature` | `id`, `entry`, `offset` | Spawn a creature at a signed forward offset in yards, at most 100 from the Character. |
| `creature_corpse` | `id`, `entry`, `offset` | Spawn a creature like `creature`, then leave it dead and tapped by the Character so the Character has loot rights. Both adapters require health 0 and the tapped-by-player dynamic flag in the final login CREATE. The vmangos adapter gives each a one-hour respawn delay, and holds corpses of one entry on their spawn points, which is how the opening tells them apart. |
| `gameobject` | `id`, `entry`, `offset` | Spawn the world template of `entry` at a signed forward offset, at most 100 yards, facing the Character's orientation. Entries are unique. Both adapters require its gameobject CREATE in the final login. |

Creature, corpse and gameobject ids are unique bindings for packet targets, for example `target = { fixture = "master" }`.
Only `CMSG_GAMEOBJ_USE` may name a gameobject fixture, and it names only one.
`target = "character"` names the Character. An unresolved binding fails before sending its packet.
Item ids bind full item GUIDs for `CMSG_SELL_ITEM` through its `item` field. Both adapters check
the final login snapshot for one backpack stack of the declared entry, owner and exact count.
The LyraCore adapter calls `debug_grant_item(character_guid: u64, entry: u32, count: u32)`; the
vmangos adapter selects the gameplay Character and sends `.additem ENTRY COUNT`.

Both adapters apply Character state before spawning creatures and check each spawn's entry and
position. They reconnect after setup so the opening starts at the final login. Add other verbs
only when a scenario needs them, with both adapters.

To add a Fixture Verb for a new scenario, add one typed variant to `FixtureVerb` in
`src/scenario.rs` and its bounds in `Scenario::validate`. Apply it in
`adapters/lyracore/fixture.rs` and `adapters/vmangos/fixture.rs`; a verb is ready only when both
adapters apply and verify its effect. Add a malformed-input test in `tests/scenario.rs` and a
fixture test for each adapter. Record the scenario through `reference.sh record-checked`, then
review the scrubbed trace. Keep the verb tied to the scenario that first needs it.

`record-checked` also takes several `SCENARIO OUTPUT` pairs and records them in one Reference Server
session. A failed pair loses only its own output and the rest still run. See the
[Reference Server adapter](../adapters/vmangos/README.md#login-and-recording).

The LyraCore adapter calls `debug_set_level`, `debug_teleport`, `debug_set_money`,
`debug_learn_taxi_node(character_guid: u64, node_id: u32)`, `debug_spawn_at_feet` and
`debug_spawn_corpse_at_feet(character_guid: u64, creature_entry: u32, offset: f32)` as the Operator.
The corpse reducer needs a core revision that has it.
Set `WIRE_ADAPTER=lyracore`, `WIRE_REALM_URL=http://127.0.0.1:PORT`, `WIRE_SHARD` and
`WIRE_OPERATOR_TOKEN_FILE`. The Module needs `debug_reducers`; curl receives the token on stdin.
The known-node reducer is the agreed T2d interface; its live verification is pending that slice.
See [the adapter](../adapters/lyracore/README.md).

For `pet` the LyraCore adapter calls `debug_grant_pet(character_guid: u64, creature_entry: u32)`, which
needs a core revision that has it. The vmangos adapter spawns a creature of `entry` 3 yards ahead,
teaches the Character spell 13481 (the instant tame Tame Beast ends with), casts it on the creature,
then deletes the spawn and unlearns the spell.

Pet and stable requests are `CMSG_PET_ACTION` (`data`, the packed button, and an optional `target`),
`CMSG_PET_SET_ACTION` (one or two `buttons` of `position` and `data`), `CMSG_PET_ABANDON`,
`CMSG_PET_RENAME` (`name`), `CMSG_PET_NAME_QUERY`, `CMSG_REQUEST_PET_INFO`,
`MSG_LIST_STABLED_PETS`, `CMSG_STABLE_PET`, `CMSG_UNSTABLE_PET`, `CMSG_BUY_STABLE_SLOT` and
`CMSG_UNLEARN_SKILL` (`skill`). The stable requests name a stable master as `target`. A pet request
addresses the unit on the last pet bar the Character received, which `target = "pet"` also names; the
pet number comes from that unit's CREATE. Only schema 3 scenarios can use them.

The vmangos adapter checks that the gameplay Account's global and realm security levels are zero.
A separate GM World Session uses `WIRE_GM_ACCOUNT`, `WIRE_GM_CHARACTER` and the last stdin password line.
It uses `.levelup`, `.go xyzo`, `.namego` and `.modify money`. To discover a node, it uses
`.go taxinode`, summons the Character, spawns a temporary flight master and queries its menu until
the node's bit is present. It then deletes that creature. Requested creatures use `.npc spawn add`
and are deleted after capture; requested gameobjects use `.gobject add` and `.gobject delete`.
Both commands save the spawn to the world database, so a recording killed before cleanup leaves it
standing. For each corpse it enters GM mode, spawns the creature, selects it and
sends `.freeze`. It then summons the Character 2 yards away, lands one Character melee hit so the
Character becomes the loot recipient, and kills the creature with `.die`. It leaves GM mode even
when a corpse step fails. Setup pins and checks `GM.CreditOnDie = 1`, the vmangos default, so the
kill keeps that recipient; no existing trace changes. Both clients finish the introductory
cinematic before setup and acknowledge setup teleports. Gameplay always uses the ordinary Account.

The commands were checked at vmangos source `d9173eca3ea08dd985c52dabbcc826898d1d0b77` in
[CharacterCommands.cpp](https://github.com/vmangos/core/blob/d9173eca3ea08dd985c52dabbcc826898d1d0b77/src/game/Commands/CharacterCommands.cpp),
[CreatureCommands.cpp](https://github.com/vmangos/core/blob/d9173eca3ea08dd985c52dabbcc826898d1d0b77/src/game/Commands/CreatureCommands.cpp)
and [TeleportCommands.cpp](https://github.com/vmangos/core/blob/d9173eca3ea08dd985c52dabbcc826898d1d0b77/src/game/Commands/TeleportCommands.cpp).
Setup and recording instructions are in [adapters/vmangos/](../adapters/vmangos/README.md).

`CMSG_TELEPORT_TO_UNIT` takes `name`, the Character to move to. vmangos runs it as `.goname NAME`,
so an ordinary Account gets the command Refusal as `SMSG_MESSAGECHAT` and the step declares reply 150.
The command runs on the world thread, so the checkpoint cannot be silent. `world_controls` pairs it
with the unhandled world requests.

Gossip requests are `CMSG_GOSSIP_HELLO`, `CMSG_GOSSIP_SELECT_OPTION` (`index`, the option's
position in the last menu) and `CMSG_NPC_TEXT_QUERY` (`text_id`), each naming a `target`. vmangos
answers nothing when it refuses a hello out of range or an option the menu does not offer, so write
those Refusals as [silent checkpoints](#silent-checkpoints). Every gossip reply that names a
creature must name the step's fixture from opening. If a Character holds two creature fixtures of
one entry, the opening CREATE position tells them apart.

`gossip_menu` walks a condition-free menu and its submenus, then has a level 1 warrior miss a
trainer's level condition. `gossip_conditions` has a level 10 warrior meet that trainer's class and
level conditions and miss a priest trainer's. Option text is strict, so a Realm must carry the
Reference Server's option strings. The first NPC text slot is world data. Menu ids, icons,
language, emotes and the server's filler text in the other seven slots stay strict.

Vendor requests include `CMSG_LIST_INVENTORY`, `CMSG_BUY_ITEM` (`entry`, byte-sized `count`),
`CMSG_BUY_ITEM_IN_SLOT` (`entry`, backpack `slot`, byte-sized `count`), `CMSG_SELL_ITEM` (`item`,
byte-sized `count`, where zero sells the entire stack), and `CMSG_BUYBACK_ITEM` (`slot`). Each
names a vendor `target`. Buy-in-slot uses the acting Character's GUID as the bag GUID. In build
5875 the buyback slots start at 69. Vendor replies and sell Refusals must name their fixtures
from opening. The independent decoders retain offer stock, prices, purchase counts and Refusal reasons.

Loot requests include `CMSG_LOOT` and `CMSG_LOOT_RELEASE`, which each name a corpse `target`,
`CMSG_LOOT_MONEY`, and `CMSG_AUTOSTORE_LOOT_ITEM` (loot window `slot`). Loot and release replies
must name their fixtures from opening. `SMSG_LOOT_RESPONSE` decodes `guid` and `loot_type`, then
either `error` when `loot_type` is 0 or `gold` and `items` (`slot`, `entry`, `count`, `display`,
`unknown`, `random_property`, `slot_type`). `SMSG_LOOT_RELEASE_RESPONSE` decodes `guid` and
`result`, `SMSG_LOOT_REMOVED` decodes `slot`, and `SMSG_LOOT_CLEAR_MONEY` has no fields.

`CMSG_LOOT_ROLL` (`vote` 0 to pass, 1 for need, 2 for greed) answers the acting Character's last
`SMSG_LOOT_START_ROLL`. `CMSG_LOOT_MASTER_GIVE` names the corpse `target`, the loot window `slot`
and the receiving `player`. The roll replies decode their roll byte as `die_roll` when it is 1
through 100 and as `roll_marker` otherwise, so a random rule for die rolls does not excuse a pass
or an announcement. `SMSG_LOOT_MASTER_LIST` decodes its `looters`.

`CMSG_GAMEOBJ_USE` names a gameobject `target`. vmangos answers a use with the object's update
and no reply opcode, so the step must assert an update field, or declare no reply and no broadcast
when vmangos refuses it. A refused use needs a window of at least 1,000 ms, and no
unexpected-packet rule may name it, so any packet in its window is a difference. Every object
update in a use step must name the used fixture from opening. vmangos handles uses in order on the
map queue and sends a gameobject's field changes at the end of the map tick, so a later successful
use catches a late update from a Refusal. `gameobject_interaction` opens an Iron Gate 4.75 yards
away, refuses a gate 5.25 yards away and a second use of the open gate, which has no auto-close
time, then opens a third gate as that barrier. The offsets pin reach to [4.75, 5.25) yards.

`CMSG_NEXT_CINEMATIC_CAMERA` and `CMSG_COMPLETE_CINEMATIC` take no field. vmangos answers
neither, so the camera step declares nothing. Completing a cinematic also checks area
exploration, so the first one on a new map sends `SMSG_EXPLORATION_EXPERIENCE` (`area`,
`experience`) and the Character's explored bit. `SMSG_TRIGGER_CINEMATIC` decodes `sequence`.

### Trade, mail, auction, raid, meeting stone and support requests

The trade requests are typed, and `CMSG_SET_TRADE_ITEM` takes `trade_slot`, `bag` and `slot`. The
mail requests name a mailbox gameobject `target`; `CMSG_GET_MAIL_LIST` may name `"character"`
instead, for the Refusal of a request without a mailbox. A mail request with no `mail_id` uses the
first mail of the list the actor last received, and `CMSG_ITEM_TEXT_QUERY` takes that mail's text
id. `MSG_AUCTION_HELLO` and the other auction requests name an auctioneer creature, `item` names an
item fixture, and a bid or removal names the auction of the last accepted sale. Give each Character
its own entry of auctioneer or mailbox, because a fixture is bound by its entry.

The raid requests, `CMSG_MEETINGSTONE_JOIN` (on a meeting stone gameobject), leave and info, and the
GM ticket requests are typed. `CMSG_BUG` is `STATUS_NEVER` in vmangos, so it takes a silent
checkpoint.

Two of these scenarios leave world state behind if a recording stops early. Deleting the fixture
Characters does not remove it, and the next run fails loudly until it is cleaned up.

- `auction_house` leaves its Linen Cloth (2589) auction in the house, so the next `browse` lists
  two. vmangos has no GM command that removes an auction, and it keeps auctions in memory. Stop the
  Reference Server, then in its characters database run
  `DELETE FROM item_instance WHERE guid IN (SELECT item_guid FROM auction WHERE item_id = 2589);`
  and `DELETE FROM auction WHERE item_id = 2589;`, then start it again.
- `gm_tickets` can leave an open ticket, which changes the server-wide ticket ages. As a GM, find it
  with `.ticket list`, then run `.ticket close <id>` and `.ticket delete <id>`. vmangos deletes only
  closed tickets.

A tier 1 Realm must start without other Linen Cloth auctions or open tickets.

### Inventory, action and query requests

Item requests name bag and slot bytes (the backpack is bag 255). A level 1 starting Character holds
the first granted `item` fixture in slot 25 or later, after its own starting items. `CMSG_USE_ITEM`
sends an empty target mask by default. Set `item_target` to an item fixture ID to use the item
on that fixture, as in `item_sharpening_stone`. The stand state, action button, ammunition, display toggle, page text
and entry queries are typed too. `CMSG_SET_ACTION_BUTTON` and a refused
`CMSG_ITEM_NAME_QUERY` have no reply, so their checkpoints may declare nothing.

### World, preference and connection requests

World and Character requests are `CMSG_PLAYED_TIME`, `CMSG_AREATRIGGER` (`trigger_id`),
`CMSG_ZONEUPDATE` (`zone_id`), `CMSG_BINDER_ACTIVATE` (`target`), `CMSG_LEARN_TALENT`
(`talent_id`, zero-based `rank`) and `MSG_TALENT_WIPE_CONFIRM` (`target`). Preference requests are
`CMSG_SET_FACTION_ATWAR` and `CMSG_SET_FACTION_INACTIVE` (`rep_list_id` with `at_war` or
`inactive`), `CMSG_SET_WATCHED_FACTION` (`rep_list_id`, -1 for none), `CMSG_UPDATE_ACCOUNT_DATA`
(`data_type`, `text`, sent compressed), `CMSG_REQUEST_ACCOUNT_DATA` (`data_type`),
`CMSG_TUTORIAL_FLAG` (`flag`), `CMSG_TUTORIAL_RESET` and `CMSG_SET_ACTIONBAR_TOGGLES` (`bars`).
Connection requests are `CMSG_LOGOUT_REQUEST`, `CMSG_LOGOUT_CANCEL`, `CMSG_CHAR_ENUM`,
`CMSG_CHAR_CREATE` (`name`, `race`, `class`), `CMSG_CHAR_DELETE` (`target`) and `CMSG_CHAR_RENAME`
(`target`, `name`). An accepted bind's `SMSG_PLAYERBOUND` must name the step's innkeeper fixture
from opening.

vmangos refuses an area trigger, bind, talent or faction request without a reply, and stores a zone
update, account data or a tutorial flag without one. Such a step may declare no reply and no
broadcast: `CMSG_AREATRIGGER`, `CMSG_ZONEUPDATE`, `CMSG_BINDER_ACTIVATE`, `CMSG_LEARN_TALENT`,
`CMSG_SET_FACTION_ATWAR`, `CMSG_SET_FACTION_INACTIVE`, `CMSG_UPDATE_ACCOUNT_DATA`,
`CMSG_TUTORIAL_FLAG` and `CMSG_TUTORIAL_RESET`. As for a refused use, its window must be at least
1,000 ms and no unexpected-packet rule may name it. A later reply or a new World Session shows what
was stored. vmangos reads tutorial flags when the Account authenticates, so log out before that new
World Session.

The recorder resets Characters, not Accounts. A scenario that writes Account state, such as
tutorial flags, or state vmangos keeps after a Character is deleted, such as per-Character account
data, clears it in its own steps so that it can run again on the same Reference Server.

vmangos announces a transport to every player of its map when the transport arrives or leaves,
at any time in any window on map 0 or 1. The comparison leaves these updates out everywhere, silent
checkpoints included (see [Comparison](traces.md#comparison)), so a quiet window on a continent needs no
exception for them. Any other object update in a quiet window is still a difference.

### Movement requests

Movement, area trigger and reset requests leave their sender without a reply, so their steps may
declare none. A `movement` table gives `x`, `y`, `z`, `orientation` and an optional `transport`
(`guid` and its own offset); the runner fills in the client time. `MSG_MOVE_HEARTBEAT`,
`MSG_MOVE_FALL_LAND`, `CMSG_MOVE_NOT_ACTIVE_MOVER` (`target` is the old mover) and
`CMSG_FORCE_RUN_SPEED_CHANGE_ACK` take one. The acknowledgement echoes the counter and speed of the
actor's last `SMSG_FORCE_RUN_SPEED_CHANGE`. The others are `CMSG_SET_ACTIVE_MOVER` (`target`),
`CMSG_MOUNTSPECIAL_ANIM` and `CMSG_RESET_INSTANCES`; `CMSG_AREATRIGGER` is above, and an area
trigger step that declares no packet keeps the empty-checkpoint limits. A `reconnect` after a map
transfer finishes it: the Reference Server completes a pending transfer at logout.

`falling = true` sets the falling flag and `fall_time` is how long the mover has fallen: vmangos
measures a fall from the highest falling position to the `MSG_MOVE_FALL_LAND` one, and ignores both
before `CMSG_SET_ACTIVE_MOVER`. A schema 3 `acknowledge_movement` table is where the Character
stands while the runner answers each forced run speed, swim speed, root and water walking change, as
a client does; unanswered, vmangos applies the change itself and sends more packets.

### PvP and battleground requests

`CMSG_TOGGLE_PVP` flips the Character's PvP desire; its steps assert the object update.
`MSG_INSPECT_HONOR_STATS` (`target`) is answered only for a nearby friendly Character.
Battleground requests are `CMSG_BATTLEMASTER_HELLO` (`target`), `CMSG_BATTLEMASTER_JOIN` (`target`,
`map_id`; the Character joins alone, in the first available instance), `CMSG_BATTLEFIELD_STATUS`,
`CMSG_BATTLEFIELD_PORT` (`map_id`, `accept`), `CMSG_LEAVE_BATTLEFIELD` (`map_id`),
`MSG_PVP_LOG_DATA` and `MSG_BATTLEGROUND_PLAYER_POSITIONS`. vmangos answers the status, scoreboard
and position requests with nothing when there is nothing to report, so their steps may declare none.
`MSG_MOVE_WORLDPORT_ACK` finishes the actor's pending map transfer.

The pinned Warsong Gulch starts with four players per side, so a scenario that enters it joins
eight Characters. vmangos averages queue wait times over its last ten invitations for each side and
level bracket, and a restart clears them. Record at most one such scenario in a Reference Server
session: a third match would report a nonzero average wait.

## Opening and checkpoints

`[opening].window_ms` is 1 through 30,000 ms. The adapter retains frames from final player login
through `SMSG_LOGIN_VERIFY_WORLD`; the runner records these and all subsequent frames during the
opening window. They have checkpoint `opening` and stream `opening`. Supported bodies are decoded
and text is scrubbed. Unsupported bodies are discarded, with the opcode retained. Opening packets
are not compared, but they can bind a fixture GUID: `bank_slot_purchase` binds its banker to the
creature first seen in the opening, so an adapter must keep opening observations. Comparison starts
when the first step is sent. A Character that connects after the first step, such as a late
observer, has its own opening; any other opening packet after a step is invalid. The opening has the
same 4,096-frame cap as a checkpoint.

Each step sends a typed packet, then receives for `window_ms`, at most 180,000 ms. `replies` lists
numeric reply opcodes in order, including repeated replies. A broadcast has an opcode and a named
stream. `expect` can require an exact decoded field value and occurrence count; its path is evaluated
after scenario scoping. The recorder checks these assertions before accepting a Golden Trace.
`replies` may be empty when a successful request has no reply. Such a step must assert a declared
broadcast field, except quest-log requests, whose no-op and out-of-range cases have no reply or
state update. An empty quest-log checkpoint compares the absence of updates. A quest-giver query may instead
assert its fieldless gossip-close reply when the giver has no relation to the requested quest. vmangos sends a Character VALUES update, without `SMSG_BUY_BANK_SLOT_RESULT`,
when it sells a bank bag slot. It sends that result opcode for refusals.

### Silent checkpoints

A request that the server must not answer takes a silent checkpoint. A request with no handler
uses the `unhandled` form:

```toml
[[steps]]
id = "macro"
send = { opcode = "unhandled", name = "CMSG_PLAYER_MACRO_OBSOLETE" }
checkpoint = { window_ms = 1000, silent = true, replies = [81] }
```

`name` must be one of the 160 build-5875 client requests in `src/unhandled_requests.rs`. These
are the requests the pinned vmangos dispatch table marks unhandled or invalid. `body` is an
optional fixed byte array of at most 64 bytes; it defaults to empty. A handled request cannot
use this form, so it still needs a typed packet. The `unhandled` form requires `silent = true`.

`silent = true` accepts only requests the pinned vmangos finishes before it reads the barrier:

| Request | Why it is ordered with the barrier |
| --- | --- |
| `unhandled` | Discarded before it reaches a queue. |
| `CMSG_GOSSIP_HELLO` | Queued for the map thread ([`Opcodes.cpp:464`](https://github.com/vmangos/core/blob/d9173eca3ea08dd985c52dabbcc826898d1d0b77/src/game/Server/Protocol/Opcodes.cpp#L464)), as the barrier is. |
| `CMSG_GOSSIP_SELECT_OPTION` | The same queue ([`Opcodes.cpp:465`](https://github.com/vmangos/core/blob/d9173eca3ea08dd985c52dabbcc826898d1d0b77/src/game/Server/Protocol/Opcodes.cpp#L465)). |
| `CMSG_STANDSTATECHANGE` | The same queue ([`Opcodes.cpp:338`](https://github.com/vmangos/core/blob/d9173eca3ea08dd985c52dabbcc826898d1d0b77/src/game/Server/Protocol/Opcodes.cpp#L338)). A refused state returns before it changes anything. |
| `CMSG_PET_SET_ACTION` | The same queue ([`Opcodes.cpp:455`](https://github.com/vmangos/core/blob/d9173eca3ea08dd985c52dabbcc826898d1d0b77/src/game/Server/Protocol/Opcodes.cpp#L455)). It never answers. |
| `CMSG_PET_RENAME` | The same queue ([`Opcodes.cpp:458`](https://github.com/vmangos/core/blob/d9173eca3ea08dd985c52dabbcc826898d1d0b77/src/game/Server/Protocol/Opcodes.cpp#L458)). Silent for a pet that was already renamed. |
| `CMSG_UNLEARN_SKILL` | The same queue ([`Opcodes.cpp:605`](https://github.com/vmangos/core/blob/d9173eca3ea08dd985c52dabbcc826898d1d0b77/src/game/Server/Protocol/Opcodes.cpp#L605)). A refused unlearn reports only to Game Masters. |
| `CMSG_BUG` | Marked `STATUS_NEVER` ([`Opcodes.cpp:543`](https://github.com/vmangos/core/blob/d9173eca3ea08dd985c52dabbcc826898d1d0b77/src/game/Server/Protocol/Opcodes.cpp#L543)), so the session drops it unhandled. |

`CMSG_NPC_TEXT_QUERY` is queued for the database query thread
([`Opcodes.cpp:468`](https://github.com/vmangos/core/blob/d9173eca3ea08dd985c52dabbcc826898d1d0b77/src/game/Server/Protocol/Opcodes.cpp#L468)), so it cannot be silent. Add a
request to the list only after checking its queue and that its refused path sends nothing later:
`CMSG_GAMEOBJ_USE` is also on the map queue, but vmangos sends a gameobject's changes at the end of
the map tick, after the barrier reply, so it cannot be silent. Silent checkpoints are schema 3 only.

After sending the request, the runner sends a `CMSG_NAME_QUERY` for the acting Character. The
checkpoint must declare exactly `replies = [81]`, the barrier's `SMSG_NAME_QUERY_RESPONSE`, and no
broadcasts or `expect` assertions. No unexpected-packet rule may name it. Any other packet in the window, before or after
the barrier reply, is an `unexpected_packet` difference. A missing barrier reply is a
`checkpoint_replies` difference. The barrier reply's fields are compared like any reply, so a
name-query difference shows in every silent scenario. As with every checkpoint, a packet that
arrives after the last step's window is never read.

The barrier is ordered at the pinned vmangos commit. A Ping would not work as a barrier:

- [`WorldSocket.cpp:126-129, 146-148`](https://github.com/vmangos/core/blob/d9173eca3ea08dd985c52dabbcc826898d1d0b77/src/game/Server/WorldSocket.cpp#L126-L148)
  reads the next packet only after the current one is handled.
- [`WorldSocket.cpp:167`](https://github.com/vmangos/core/blob/d9173eca3ea08dd985c52dabbcc826898d1d0b77/src/game/Server/WorldSocket.cpp#L167) answers `CMSG_PING` on the socket
  without queueing it, so a Ping can overtake queued requests.
- [`WorldSession.cpp:344-356`](https://github.com/vmangos/core/blob/d9173eca3ea08dd985c52dabbcc826898d1d0b77/src/game/Server/WorldSession.cpp#L344-L356) discards a request
  with no handler before it reads the body or queues the request.
- [`Opcodes.cpp:161`](https://github.com/vmangos/core/blob/d9173eca3ea08dd985c52dabbcc826898d1d0b77/src/game/Server/Protocol/Opcodes.cpp#L161) queues `CMSG_NAME_QUERY` for the map
  thread.
- [`QueryHandler.cpp:97-105`](https://github.com/vmangos/core/blob/d9173eca3ea08dd985c52dabbcc826898d1d0b77/src/game/Handlers/QueryHandler.cpp#L97-L105) answers it at once for an
  online Character.

An unhandled request is therefore gone before the barrier is read. vmangos keeps a separate
receive queue for each processing type
([`WorldSession.cpp:331`](https://github.com/vmangos/core/blob/d9173eca3ea08dd985c52dabbcc826898d1d0b77/src/game/Server/WorldSession.cpp#L331)) and drains each one in arrival
order ([`WorldSession.cpp:548-552`](https://github.com/vmangos/core/blob/d9173eca3ea08dd985c52dabbcc826898d1d0b77/src/game/Server/WorldSession.cpp#L548-L552),
[`LockedQueue.h:82-95`](https://github.com/vmangos/core/blob/d9173eca3ea08dd985c52dabbcc826898d1d0b77/src/shared/LockedQueue.h#L82-L95)), so a map-thread request is handled
before the name query behind it. In both cases a reply to the request would precede the barrier
reply. A request on another queue has no ordering with this barrier.

Every received opcode is recorded. Undeclared packets normally retain no body and become `unexpected_packet`
differences unless a named scenario rule excuses them. Undeclared object updates keep their body,
so that the comparison can leave out their moving transports. Undecodable declared packets become
`packet_decode` differences. Compressed object updates decode to the same opcode and fields as
uncompressed updates. Missing, extra and reordered replies are reported after capture. Transport
failures and resource limits fail the run. The runner records each packet's elapsed milliseconds
since its step began and acknowledges valid teleport corrections for the Character.

An `[[rules.unexpected_packets]]` entry names a checkpoint and opcode. Set
`subject_guid_high = 61744` to excuse only packets whose decoded subject GUID has `0xF130` in
its upper 16 bits, the creature GUID type. A filtered rule decodes and records the packet fields;
missing subject GUIDs, other GUID types and malformed packets remain differences. A filtered
`SMSG_SPELLLOGEXECUTE` (588) whose effects are well formed up to an effect kind the decoder does
not know keeps only its caster and spell, which is enough for the rule. A truncated or garbled one,
and a declared one with such an effect, are still malformed. Without this field, the rule keeps its existing opcode-wide meaning and undeclared packet bodies stay
discarded.

`runner::FixtureAdapter` owns setup and cleanup. `runner::Transport` owns the wire boundary and
provides the Character GUID, creature bindings and any buffered opening observations.
`runner::run_on` takes an existing transport after setup; `runner::run` also calls the fixture
adapter and returns a `Run` with the Character GUID and observations. In-process callers use the
same typed packets and independent decoder through `Observation::from_frame_with_rules`, passing
the scenario's unexpected-packet rules so subject-filtered exceptions can see the packet's subject.
`Observation::from_frame` passes no rules and suits only scenarios without subject filters. Use `Observation::opening`
for buffered world-entry frames, and fill `received_after_ms` for timing rules.

`compare::check_character_observations` checks checkpoint contracts for a scoped scenario.
`compare::compare_character_observations` compares with a Golden Trace. Both take the actual
Character GUID. Their original unscoped counterparts remain available. Full comparison is
specified in [traces.md](traces.md); [taxi.md](taxi.md) documents the flight scenario.

```sh
WIRE_ADAPTER=vmangos vanilla-wire scenario-file scenarios/connection_identity.toml \
  --host 127.0.0.1 --logon-port 13724 --world-port 18085 \
  --account ACCOUNT --password-stdin
```

`vendor_offers` checks patch-conditioned offer membership, depleted stock and one-unit restocking
from the pinned world. Its elevated Stormwind position keeps nearby ground creatures outside the
fixture's view during the 61-second wait. The scenario makes no movement or collision claim.
The chat decoder checks counted strings and retains sender identity before the recorder hashes text;
the restock wait permits only creature-subject chat and despawns, in addition to creature movement.

Trainer requests are `CMSG_TRAINER_LIST` and `CMSG_TRAINER_BUY_SPELL` (`spell_id`, the offered
spell, which is not always the spell it teaches). Both name a trainer `target`. The
`SMSG_TRAINER_LIST` decoder returns the offered ids in wire order as `order` and each offer's fields
under `offers.<spell id>`, so one differing offer does not shift the others. `trainer_offers` and
`trainer_purchases` use World Source trainers 911 and 914 (warrior), 925 (paladin) and 198 (mage).
Visibility ignores height, so they stand over open sea near GM Island, where no World Source
creature is in view.

`CMSG_CAST_SPELL` takes `spell_id` and an optional `target`. Omit `target` for a self effect
such as Conjure Water; this sends an empty target mask. An explicit target uses the unit mask
and a packed GUID. For an item enchant, set `item_target` to an item fixture ID and omit
`target`. The request uses the item mask and a packed item GUID. `CMSG_CANCEL_CAST` takes `spell_id`. The `cast_and_interrupt` scenario learns
Conjure Water (5504), interrupts it, completes a second cast to create two items 5350, and requires
Fireball (133) on self to fail with bad-target reason 10. Its compared packets have no world-text fields.

`spell_cast_kinds` covers an instant self buff (Demon Skin, 687), a friendly-only spell refused on a
hostile creature (Unending Breath, 5697, reason 10) and a cast-time spell with a fixed periodic
effect (Corruption, 172: 10 shadow damage after 3 s). `spell_cast_channel` covers Mind Flay (15407):
a refusal for a target behind the caster (reason 124, from the spell's face-target custom flag), then
three 25-damage ticks, the slow's speed packets, and the `MSG_CHANNEL_UPDATE` of zero and channel fields that vmangos
sends 1 s after the channel runs out. Both strike a Testing Totem (13838), which never
moves or swings and cannot resist, and compare its object updates, so the debuff, the damage and the
removed channel Aura are part of each Golden Trace. Each stands on its own empty ground in Gilneas.

`spell_direct_damage_outcomes` declares `[spell_rolls]`: sample sizes, pinned spell and Character
inputs, two target levels and five exact rational probabilities per level. The
[spell Roll Conformance contract](spell-rolls.md) defines the context, source derivation,
overlapping partial-resist check, small recording and submission allocation. A scenario may declare
either `[rolls]` or `[spell_rolls]`. Each Golden Trace requires its matching diagnostic recording.
