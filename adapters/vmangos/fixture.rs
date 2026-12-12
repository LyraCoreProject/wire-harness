use std::process::Command;
use std::time::{Duration, Instant};

use anyhow::{ensure, Context, Result};
use wire_client::cli::Invocation;
use wire_client::runner::{FixtureAdapter, PartyMember, PreparedClient};
use wire_client::scenario::{EventState, FixtureVerb};
use wire_client::{is_read_timeout, logon_at, LogonProofFailure, WireClient};
use wow_world_messages::vanilla::{
    opcodes::ServerOpcodeMessage as Smsg, CMSG_MESSAGECHAT_ChatType, Language, CMSG_MESSAGECHAT,
};

/// The invocation, the spawns to delete, the GM session, and each changed Game Event with
/// whether it ran before setup.
pub struct Adapter(
    pub Invocation,
    pub Vec<u64>,
    pub Option<WireClient>,
    pub Vec<(u32, bool)>,
);

pub fn logon(inv: &Invocation) -> Result<([u8; 40], String)> {
    retry_proof(|| logon_at(&inv.endpoints.logon_addr, &inv.account, &inv.password))
}

fn retry_proof<T>(mut attempt: impl FnMut() -> Result<T>) -> Result<T> {
    for number in 1..=3 {
        match attempt() {
            Err(error) if error.downcast_ref::<LogonProofFailure>().is_some() => {
                if number == 3 {
                    eprintln!("[vmangos] SRP proof failed on all 3 logon handshakes");
                    return Err(error);
                }
                eprintln!("[vmangos] SRP proof failed on handshake {number}/3; retrying with a fresh challenge");
            }
            result => return result,
        }
    }
    unreachable!()
}

impl FixtureAdapter for Adapter {
    fn prepare(&mut self, fixtures: &[FixtureVerb]) -> Result<PreparedClient> {
        self.prepare_in_party(fixtures, &mut [])
    }

    fn prepare_in_party(
        &mut self,
        fixtures: &[FixtureVerb],
        members: &mut [PartyMember<'_>],
    ) -> Result<PreparedClient> {
        ensure!(!fixtures.is_empty(), "Character fixture is required");
        // reference.sh exports the ports of the instance it records on; instance 1 has the defaults.
        let port =
            |name: &str, default: &str| std::env::var(name).unwrap_or_else(|_| default.to_owned());
        let logon = format!("127.0.0.1:{}", port("REFERENCE_LOGON_PORT", "13724"));
        let world = format!("127.0.0.1:{}", port("REFERENCE_WORLD_PORT", "18085"));
        ensure!(
            self.0.endpoints.logon_addr == logon
                && self.0.endpoints.world_addr_override.as_deref() == Some(world.as_str()),
            "vmangos fixtures require the local Reference Server endpoints"
        );
        let checked = Command::new("python3")
            .arg(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/adapters/vmangos/setup.py"
            ))
            .args(["--verify-account", &self.0.account])
            .status()?;
        ensure!(
            checked.success(),
            "Reference Server configuration or Account check failed"
        );
        let fixture = &fixtures[0];
        let FixtureVerb::Character {
            name,
            race,
            level,
            at,
            ..
        } = fixture
        else {
            anyhow::bail!("Character must be the first fixture")
        };
        let mut gm_inv = self.0.clone();
        gm_inv.account = std::env::var("WIRE_GM_ACCOUNT").context("WIRE_GM_ACCOUNT is required")?;
        gm_inv.character =
            std::env::var("WIRE_GM_CHARACTER").context("WIRE_GM_CHARACTER is required")?;
        gm_inv.password = self.0.peer_password(0)?.to_owned();
        ensure!(
            gm_inv.account != self.0.account,
            "setup requires a separate GM Account"
        );
        self.2 = Some(super::connect(&gm_inv)?);
        let gm = self.2.as_mut().context("GM connection")?;
        let gm_guid = gm
            .create_or_find_char(
                &gm_inv.character,
                wow_world_messages::vanilla::Class::Warrior,
            )
            .context("create GM setup Character")?;
        gm.player_login(gm_guid)?;
        let mut client = super::create(&self.0, fixture)?;
        client.send(&wow_world_messages::vanilla::CMSG_COMPLETE_CINEMATIC {})?;
        gm.send(&wow_world_messages::vanilla::CMSG_COMPLETE_CINEMATIC {})?;
        drain(gm, &mut client)?;
        if *level > 1 {
            command(gm, format!(".levelup {name} {}", level - 1))?;
            drain(gm, &mut client)?;
        }
        let mut bindings = std::collections::BTreeMap::new();
        for verb in &fixtures[1..] {
            match verb {
                FixtureVerb::KnownFlightNode { node_id } => {
                    command(gm, format!(".go taxinode {node_id}"))?;
                    drain(gm, &mut client)?;
                    command(gm, format!(".namego {name}"))?;
                    drain(gm, &mut client)?;
                    let before = client.seen_guids.clone();
                    let entry = if matches!(race.as_str(), "human" | "dwarf" | "gnome" | "nightelf")
                    {
                        352
                    } else {
                        3310
                    };
                    command(gm, format!(".npc spawn add {entry}"))?;
                    let guid = super::new_creature(
                        &mut client,
                        &before,
                        entry,
                        &taxi_node_position(*node_id)?,
                    )?;
                    self.1.push(guid);
                    let discovered = discover_node(&mut client, guid, *node_id);
                    command(gm, format!(".npc spawn delete {}", guid & 0x00ff_ffff))?;
                    drain(gm, &mut client)?;
                    self.1.pop();
                    discovered?;
                }
                FixtureVerb::GameEvent { event, state } => {
                    self.3.push((*event, event_runs(gm, *event)?));
                    set_event(gm, *event, *state == EventState::Start)?;
                    drain(gm, &mut client)?;
                }
                FixtureVerb::Item { entry, count, .. } => {
                    gm.set_selection(client.self_guid)?;
                    drain(gm, &mut client)?;
                    command(gm, item_command(*entry, *count))?;
                    drain(gm, &mut client)?;
                }
                FixtureVerb::Spell { spell_id } => {
                    gm.set_selection(client.self_guid)?;
                    drain(gm, &mut client)?;
                    command(gm, spell_command(*spell_id))?;
                    drain(gm, &mut client)?;
                }
                FixtureVerb::Quest { entry, .. } => {
                    command(gm, quest_command(*entry, name))?;
                    drain(gm, &mut client)?;
                }
                FixtureVerb::Money { copper } => {
                    gm.set_selection(client.self_guid)?;
                    drain(gm, &mut client)?;
                    command(gm, ".modify money -2147483647".into())?;
                    drain(gm, &mut client)?;
                    command(gm, format!(".modify money {copper}"))?;
                    drain(gm, &mut client)?;
                }
                // vmangos has no GM command that forms a party, and a dropped connection keeps it.
                FixtureVerb::Party { .. } => super::form_party(&mut client, members, verb)?,
                FixtureVerb::Creature { .. }
                | FixtureVerb::CreatureCorpse { .. }
                | FixtureVerb::Gameobject { .. }
                | FixtureVerb::Pet { .. } => (),
                FixtureVerb::Character { .. } => anyhow::bail!("duplicate Character fixture"),
            }
        }
        if fixtures[1..]
            .iter()
            .any(|verb| matches!(verb, FixtureVerb::CreatureCorpse { .. }))
        {
            // GM mode keeps each new corpse fixture from attacking the GM before it is frozen.
            // Leave it even when a corpse fails, so later runs on this server start without it.
            command(gm, ".gm on".into())?;
            let spawned = drain(gm, &mut client).and_then(|()| {
                spawn_corpses(
                    gm,
                    &mut client,
                    &mut self.1,
                    &mut bindings,
                    &fixtures[1..],
                    name,
                    at,
                )
            });
            let left = command(gm, ".gm off".into()).and_then(|()| drain(gm, &mut client));
            spawned?;
            left?;
        }
        command(gm, position_command(at, 0.0))?;
        drain(gm, &mut client)?;
        command(gm, format!(".namego {name}"))?;
        drain(gm, &mut client)?;
        for verb in &fixtures[1..] {
            let (FixtureVerb::Creature { id, entry, offset }
            | FixtureVerb::Gameobject { id, entry, offset }) = verb
            else {
                continue;
            };
            command(gm, position_command(at, *offset))?;
            drain(gm, &mut client)?;
            let before = client.seen_guids.clone();
            command(gm, spawn_command(verb, *entry))?;
            let guid = if matches!(verb, FixtureVerb::Gameobject { .. }) {
                super::new_gameobject(&mut client, &before, *entry, &at.offset(*offset))?
            } else {
                super::new_creature(&mut client, &before, *entry, &at.offset(*offset))?
            };
            self.1.push(guid);
            bindings.insert(id.clone(), guid);
        }
        for verb in &fixtures[1..] {
            let FixtureVerb::Pet { entry } = verb else {
                continue;
            };
            command(gm, position_command(at, PET_BEAST_OFFSET))?;
            drain(gm, &mut client)?;
            let before = client.seen_guids.clone();
            command(gm, format!(".npc spawn add {entry}"))?;
            let beast =
                super::new_creature(&mut client, &before, *entry, &at.offset(PET_BEAST_OFFSET))?;
            self.1.push(beast);
            gm.set_selection(client.self_guid)?;
            drain(gm, &mut client)?;
            command(gm, spell_command(INSTANT_TAME_SPELL))?;
            drain(gm, &mut client)?;
            tame(&mut client, beast)?;
            // The tamed spawn stays saved in the world database and would return later.
            command(gm, delete_command(beast))?;
            drain(gm, &mut client)?;
            self.1.pop();
            gm.set_selection(client.self_guid)?;
            drain(gm, &mut client)?;
            command(gm, format!(".unlearn {INSTANT_TAME_SPELL}"))?;
            drain(gm, &mut client)?;
        }
        drop(client);

        let mut prepared = super::reconnect_checked(&self.0, fixture)?;
        super::verify_quest_fixtures(&mut prepared, fixtures)?;
        bindings.extend(super::verify_item_fixtures(&mut prepared, fixtures)?);
        super::verify_spell_fixtures(&mut prepared, fixtures)?;
        super::verify_corpse_fixtures(&mut prepared, fixtures, &bindings)?;
        super::verify_gameobject_fixtures(&mut prepared, fixtures, &bindings)?;
        super::verify_pet_fixture(&mut prepared, fixtures)?;
        prepared.fixtures = bindings;
        Ok(prepared)
    }

    fn reconnect(&mut self, fixture: &FixtureVerb) -> Result<PreparedClient> {
        super::reconnect_existing(&self.0, fixture)
    }

    fn cleanup(&mut self) -> Result<()> {
        self.2 = None;
        if !self.1.is_empty() || !self.3.is_empty() {
            let mut gm_inv = self.0.clone();
            gm_inv.account =
                std::env::var("WIRE_GM_ACCOUNT").context("WIRE_GM_ACCOUNT is required")?;
            gm_inv.character =
                std::env::var("WIRE_GM_CHARACTER").context("WIRE_GM_CHARACTER is required")?;
            gm_inv.password = self.0.peer_password(0)?.to_owned();
            let mut gm = super::connect(&gm_inv)?;
            let guid = gm.create_or_find_char(
                &gm_inv.character,
                wow_world_messages::vanilla::Class::Warrior,
            )?;
            gm.player_login(guid)?;
            for guid in &self.1 {
                command(&mut gm, delete_command(*guid))?;
                // The spawn is saved in the world database; a leftover breaks later recordings.
                if !removed(&mut gm, *guid)? {
                    eprintln!(
                        "[vmangos] fixture {guid:#x} was not seen removed after its delete command; \
                         check the world database"
                    );
                }
            }
            // The server keeps an event's state for every later recording.
            for (event, ran) in self.3.iter().rev() {
                set_event(&mut gm, *event, *ran)?;
            }
        }
        self.1.clear();
        self.3.clear();
        Ok(())
    }
}

/// `.npc spawn add` and `.gobject add` spawn at the GM and save the spawn to the world database.
fn spawn_command(verb: &FixtureVerb, entry: u32) -> String {
    if matches!(verb, FixtureVerb::Gameobject { .. }) {
        format!(".gobject add {entry}")
    } else {
        format!(".npc spawn add {entry}")
    }
}

/// Deletes a spawned fixture from the world and the world database by its database GUID, the
/// low 24 bits of its GUID. The high word tells a gameobject (0xF110) from a creature.
fn delete_command(guid: u64) -> String {
    let low = guid & 0x00ff_ffff;
    if guid >> 48 == 0xf110 {
        format!(".gobject delete {low}")
    } else {
        format!(".npc spawn delete {low}")
    }
}

/// Waits up to 2 seconds for the GM's client to see `guid` destroyed or leave its view.
fn removed(gm: &mut WireClient, guid: u64) -> Result<bool> {
    gm.set_recv_timeout(Duration::from_millis(50))?;
    let deadline = Instant::now() + Duration::from_secs(2);
    while Instant::now() < deadline {
        match gm.recv_raw() {
            Ok((opcode, body)) => {
                if wire_client::decode::decode(opcode, &body)
                    .is_ok_and(|packet| names_removed(&packet, guid))
                {
                    return Ok(true);
                }
            }
            Err(error) if is_read_timeout(&error) => (),
            Err(error) => return Err(error),
        }
    }
    Ok(false)
}

/// Whether `packet` destroys `guid` or moves it out of range.
fn names_removed(packet: &wire_client::decode::Packet, guid: u64) -> bool {
    use wire_client::decode::Field;
    match packet.opcode {
        0x00aa => packet.fields.get("guid") == Some(&Field::Guid(guid)),
        0x00a9 => matches!(packet.fields.get("objects"), Some(Field::List(objects))
            if objects.iter().any(|object| matches!(object, Field::Object(object)
                if matches!(object.get("kind"), Some(Field::Unsigned(4 | 5)))
                    && matches!(object.get("guids"), Some(Field::List(guids))
                        if guids.contains(&Field::Guid(guid)))))),
        _ => false,
    }
}

/// The effect Tame Beast casts when its channel ends. It tames its target at once.
const INSTANT_TAME_SPELL: u32 = 13481;
/// Where the beast of a pet fixture stands to be tamed, in yards ahead of the Character.
const PET_BEAST_OFFSET: f32 = 3.0;

/// The Character tames `beast` and waits for its new pet bar.
fn tame(client: &mut WireClient, beast: u64) -> Result<()> {
    use wire_client::scenario::{ClientPacket, Target};
    let cast = ClientPacket::CastSpell {
        item_target: None,
        target: Some(Target::Fixture("beast".into())),
        spell_id: INSTANT_TAME_SPELL,
    };
    let (opcode, body) = cast.encode(
        client.self_guid,
        &std::collections::BTreeMap::from([("beast".to_owned(), beast)]),
    )?;
    client.send_raw(opcode, &body)?;
    client.set_recv_timeout(Duration::from_millis(100))?;
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline {
        match client.recv_raw() {
            Ok((0x0179, body)) if body.len() > 8 => return Ok(()),
            Ok((0x0173, body)) => anyhow::bail!("taming the pet fixture failed: reason {body:?}"),
            Ok(_) => (),
            Err(error) if is_read_timeout(&error) => (),
            Err(error) => return Err(error),
        }
    }
    anyhow::bail!("the Character never tamed its pet fixture")
}

/// `.event <id>` describes a Game Event; `.event start <id>` and `.event stop <id>` change it.
fn event_command(event: u32, run: Option<bool>) -> String {
    match run {
        None => format!(".event {event}"),
        Some(true) => format!(".event start {event}"),
        Some(false) => format!(".event stop {event}"),
    }
}

/// Reads the first line of the `.event <id>` reply, `Event <id>: <description> [active]`, from a
/// system message body.
fn event_info_runs(body: &[u8], event: u32) -> Option<bool> {
    let text = String::from_utf8_lossy(body);
    let (_, line) = text.split_once(&format!("Event {event}: "))?;
    Some(line.contains(" [active]"))
}

fn event_runs(gm: &mut WireClient, event: u32) -> Result<bool> {
    command(gm, event_command(event, None))?;
    gm.set_recv_timeout(Duration::from_millis(50))?;
    let deadline = Instant::now() + Duration::from_secs(10);
    while Instant::now() < deadline {
        match gm.recv_raw() {
            Ok((0x0096, body)) => {
                if let Some(runs) = event_info_runs(&body, event) {
                    return Ok(runs);
                }
            }
            Ok(_) => (),
            Err(error) if is_read_timeout(&error) => (),
            Err(error) => return Err(error),
        }
    }
    anyhow::bail!("no reply to the game event {event} query")
}

/// vmangos refuses to start a running event or stop a stopped one, so only a change is sent.
fn set_event(gm: &mut WireClient, event: u32, run: bool) -> Result<()> {
    if event_runs(gm, event)? != run {
        command(gm, event_command(event, Some(run)))?;
        ensure!(
            event_runs(gm, event)? == run,
            "game event {event} did not change state"
        );
    }
    Ok(())
}

fn item_command(entry: u32, count: u32) -> String {
    format!(".additem {entry} {count}")
}

fn spell_command(spell_id: u32) -> String {
    format!(".learn {spell_id}")
}

fn quest_command(entry: u32, name: &str) -> String {
    format!(".quest add {entry} {name}")
}

/// The corpse distance at which the Character lands its tagging swing, facing the creature.
const CORPSE_TAG_DISTANCE: f32 = 2.0;

/// GM commands, with the new creature selected, that bring the gameplay Character into reach of
/// a frozen corpse fixture. The Character's first hit makes it the loot recipient. `.die` then
/// kills the creature as the GM and keeps that recipient, because `GM.CreditOnDie = 1`. The long
/// respawn delay stops a new spawn from coming back during the scenario: the default is 25 s.
fn corpse_commands(name: &str, at: &wire_client::scenario::Position, offset: f32) -> [String; 4] {
    [
        ".freeze".into(),
        ".npc set respawntime 3600".into(),
        position_command(at, offset - CORPSE_TAG_DISTANCE),
        format!(".namego {name}"),
    ]
}

/// With the new creature selected and the GM on its spawn point, stops it wandering and respawns
/// it there.
const HOLD_AT_SPAWN: [&str; 2] = [".npc spawn movetype idle", ".npc spawn move"];
const RESPAWN_TICK: Duration = Duration::from_millis(400);

fn shares_entry(fixtures: &[FixtureVerb], entry: u32) -> bool {
    fixtures
        .iter()
        .filter(
            |verb| matches!(verb, FixtureVerb::CreatureCorpse { entry: own, .. } if *own == entry),
        )
        .count()
        > 1
}

/// Spawns, tags and kills each corpse fixture while the GM is in GM mode.
fn spawn_corpses(
    gm: &mut WireClient,
    client: &mut WireClient,
    spawned: &mut Vec<u64>,
    bindings: &mut std::collections::BTreeMap<String, u64>,
    fixtures: &[FixtureVerb],
    name: &str,
    at: &wire_client::scenario::Position,
) -> Result<()> {
    for verb in fixtures {
        let FixtureVerb::CreatureCorpse { id, entry, offset } = verb else {
            continue;
        };
        command(gm, position_command(at, *offset))?;
        drain(gm, client)?;
        let before = gm.seen_guids.clone();
        command(gm, format!(".npc spawn add {entry}"))?;
        let guid = super::new_creature(gm, &before, *entry, &at.offset(*offset))?;
        spawned.push(guid);
        bindings.insert(id.clone(), guid);
        gm.set_selection(guid)?;
        if shares_entry(fixtures, *entry) {
            // The opening tells corpses of one entry apart by where they lie, and a wandering
            // creature moves before it can be frozen. Respawn it, idle, on its spawn point.
            let [idle, respawn] = HOLD_AT_SPAWN;
            command(gm, idle.into())?;
            drain(gm, client)?;
            command(gm, respawn.into())?;
            // Long enough for the respawn, short enough that `.freeze` lands before the creature
            // notices a Character and chases.
            drain_one(gm, RESPAWN_TICK)?;
        }
        for message in corpse_commands(name, at, *offset) {
            command(gm, message)?;
            drain(gm, client)?;
        }
        tag_creature(client, guid)?;
        gm.set_selection(guid)?;
        command(gm, ".die".into())?;
        drain(gm, client)?;
    }
    Ok(())
}

fn tag_creature(client: &mut WireClient, guid: u64) -> Result<()> {
    use wire_client::decode::{decode, Field};
    client.send_raw(0x0141, &guid.to_le_bytes())?;
    client.set_recv_timeout(Duration::from_millis(100))?;
    let deadline = Instant::now() + Duration::from_secs(15);
    while Instant::now() < deadline {
        let (opcode, body) = match client.recv_raw() {
            Ok(frame) => frame,
            Err(error) if is_read_timeout(&error) => continue,
            Err(error) => return Err(error),
        };
        if opcode != 0x014a {
            continue;
        }
        let Ok(packet) = decode(opcode, &body) else {
            continue;
        };
        if packet.fields.get("attacker") == Some(&Field::Guid(client.self_guid))
            && packet.fields.get("victim") == Some(&Field::Guid(guid))
            && matches!(packet.fields.get("damage"), Some(Field::Unsigned(damage)) if *damage > 0)
        {
            client.send_raw(0x0142, &[])?;
            return Ok(());
        }
    }
    anyhow::bail!("the Character never hit its corpse fixture")
}

fn taxi_node_position(node: u32) -> Result<wire_client::scenario::Position> {
    let output = Command::new("python3")
        .arg(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/adapters/vmangos/setup.py"
        ))
        .args(["--taxi-node", &node.to_string()])
        .output()?;
    ensure!(
        output.status.success(),
        "Reference Server taxi node lookup failed"
    );
    Ok(serde_json::from_slice(&output.stdout)?)
}

fn position_command(at: &wire_client::scenario::Position, offset: f32) -> String {
    let at = at.offset(offset);
    format!(
        ".go xyzo {} {} {} {} {}",
        at.x, at.y, at.z, at.orientation, at.map
    )
}

fn discover_node(client: &mut WireClient, guid: u64, node_id: u32) -> Result<()> {
    client.set_recv_timeout(Duration::from_secs(5))?;
    for _ in 0..2 {
        client.send_raw(0x01ac, &guid.to_le_bytes())?;
        let reply = client
            .recv_until(|p| matches!(p, Smsg::SMSG_SHOWTAXINODES(_) | Smsg::SMSG_NEW_TAXI_PATH))?;
        if let Smsg::SMSG_SHOWTAXINODES(menu) = reply {
            ensure!(
                menu.nearest_node == node_id,
                "discovery reached a different flight node"
            );
            let index = (node_id - 1) as usize;
            ensure!(
                menu.nodes
                    .get(index / 32)
                    .is_some_and(|bits| bits & (1 << (index % 32)) != 0),
                "flight node is missing from the known-node mask"
            );
            return Ok(());
        }
    }
    anyhow::bail!("flight node was not learned")
}

pub(super) fn drain(gm: &mut WireClient, client: &mut WireClient) -> Result<()> {
    let deadline = Instant::now() + Duration::from_secs(2);
    while Instant::now() < deadline {
        drain_one(gm, Duration::from_millis(50))?;
        drain_one(client, Duration::from_millis(50))?;
    }
    Ok(())
}

pub(super) fn drain_one(client: &mut WireClient, window: Duration) -> Result<()> {
    client.set_recv_timeout(Duration::from_millis(50))?;
    let deadline = Instant::now() + window;
    while Instant::now() < deadline {
        match client.recv() {
            Ok(Smsg::MSG_MOVE_TELEPORT_ACK(teleport))
                if teleport.guid.guid() == client.self_guid =>
            {
                client.send_raw(
                    0x00c7,
                    &teleport_ack(
                        teleport.guid.guid(),
                        teleport.movement_counter,
                        teleport.info.timestamp,
                    ),
                )?;
            }
            Ok(_) => (),
            Err(error) if is_read_timeout(&error) => (),
            Err(error) => return Err(error),
        }
    }
    Ok(())
}

fn teleport_ack(guid: u64, counter: u32, timestamp: u32) -> [u8; 16] {
    // VMangos's MoveTeleportAck reads a full GUID; the shared encoder packs it.
    let mut body = [0; 16];
    body[..8].copy_from_slice(&guid.to_le_bytes());
    body[8..12].copy_from_slice(&counter.to_le_bytes());
    body[12..].copy_from_slice(&timestamp.to_le_bytes());
    body
}

pub(super) fn command(client: &mut WireClient, message: String) -> Result<()> {
    client.send(&CMSG_MESSAGECHAT {
        chat_type: CMSG_MESSAGECHAT_ChatType::Say,
        language: Language::Common,
        message,
    })
}

impl Drop for Adapter {
    fn drop(&mut self) {
        if let Err(error) = self.cleanup() {
            eprintln!("Reference Server fixture cleanup failed: {error}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gameobject_fixtures_are_added_and_deleted_as_gameobjects() {
        let door = FixtureVerb::Gameobject {
            id: "gate".into(),
            entry: 175611,
            offset: 2.0,
        };
        let creature = FixtureVerb::Creature {
            id: "master".into(),
            entry: 352,
            offset: 2.0,
        };
        assert_eq!(spawn_command(&door, 175611), ".gobject add 175611");
        assert_eq!(spawn_command(&creature, 352), ".npc spawn add 352");
        // High word, entry in bits 24 through 47, database GUID in the low 24 bits.
        assert_eq!(
            delete_command(0xF110_02AD_FB01_2345),
            ".gobject delete 74565"
        );
        assert_eq!(delete_command(0xF130_0001_6000_0007), ".npc spawn delete 7");
    }

    #[test]
    fn game_event_state_is_read_from_the_info_reply() {
        assert_eq!(event_command(10, None), ".event 10");
        assert_eq!(event_command(10, Some(true)), ".event start 10");
        assert_eq!(event_command(10, Some(false)), ".event stop 10");
        let active = b"\x0a\0\0\0\0Event 10: Children's Week [active]\0\0";
        let stopped = b"\x0a\0\0\0\0Event 10: Children's Week\0\0";
        assert_eq!(event_info_runs(active, 10), Some(true));
        assert_eq!(event_info_runs(stopped, 10), Some(false));
        assert_eq!(event_info_runs(active, 12), None);
    }

    #[test]
    fn cleanup_sees_a_fixture_destroyed_or_out_of_range() {
        use std::collections::BTreeMap;
        use wire_client::decode::{Field, Packet};
        let gate = 0xF110_02AD_FB01_2345;
        let destroy = |guid| Packet {
            opcode: 0x00aa,
            fields: BTreeMap::from([("guid".into(), Field::Guid(guid))]),
        };
        let update = |kind, guid| Packet {
            opcode: 0x00a9,
            fields: BTreeMap::from([(
                "objects".into(),
                Field::List(vec![Field::Object(BTreeMap::from([
                    ("kind".into(), Field::Unsigned(kind)),
                    ("guids".into(), Field::List(vec![Field::Guid(guid)])),
                ]))]),
            )]),
        };
        assert!(names_removed(&destroy(gate), gate));
        assert!(names_removed(&update(4, gate), gate));
        assert!(names_removed(&update(5, gate), gate));
        assert!(!names_removed(&destroy(gate + 1), gate));
        assert!(!names_removed(&update(4, gate + 1), gate));
        assert!(!names_removed(&update(0, gate), gate));
    }

    #[test]
    fn corpse_is_held_and_frozen_before_the_character_is_brought_into_reach() {
        let at = wire_client::scenario::Position {
            map: 1,
            x: 10.0,
            y: 20.0,
            z: 5.0,
            orientation: 0.0,
        };
        assert_eq!(
            corpse_commands("Looter", &at, 15.0),
            [
                ".freeze".to_owned(),
                ".npc set respawntime 3600".to_owned(),
                ".go xyzo 23 20 5 0 1".to_owned(),
                ".namego Looter".to_owned(),
            ]
        );
    }

    #[test]
    fn only_corpses_of_a_shared_entry_are_held_at_their_spawn() {
        let corpse = |id: &str, entry| FixtureVerb::CreatureCorpse {
            id: id.into(),
            entry,
            offset: 2.0,
        };
        let fixtures = [
            corpse("first", 3569),
            corpse("second", 3569),
            corpse("other", 721),
        ];
        assert!(shares_entry(&fixtures, 3569));
        assert!(!shares_entry(&fixtures, 721));
    }

    #[test]
    fn pet_fixture_check_needs_the_bar_and_the_create_of_the_entry() {
        use wire_client::decode::{Field, Packet};
        use wire_client::scenario::{Observation, Stream};
        let observation = |opcode, field: &str, value| Observation {
            character: None,
            received_after_ms: None,
            checkpoint: "opening".into(),
            stream: Stream::Opening,
            packet: Packet {
                opcode,
                fields: [(field.to_owned(), value)].into(),
            },
        };
        let pet = 0xF140_0000_0100_0001;
        let bar = |guid| observation(0x0179, "guid", Field::Guid(guid));
        assert_eq!(bar(pet).pet_bar(), Some(pet));
        assert_eq!(bar(0).pet_bar(), None);
        let values = [("field_3".to_owned(), Field::Unsigned(299))].into();
        let create = observation(
            0x00a9,
            "objects",
            Field::List(vec![Field::Object(
                [
                    ("guid".to_owned(), Field::Guid(pet)),
                    ("kind".to_owned(), Field::Unsigned(3)),
                    ("values".to_owned(), Field::Object(values)),
                ]
                .into(),
            )]),
        );
        assert!(super::super::pet_created(&create, pet, 299));
        assert!(!super::super::pet_created(&create, pet, 1979));
        assert!(!super::super::pet_created(&create, pet + 1, 299));
    }

    #[test]
    fn spell_command_names_the_declared_spell() {
        assert_eq!(spell_command(5504), ".learn 5504");
    }

    #[test]
    fn complete_quest_uses_the_normal_add_command() {
        assert_eq!(
            quest_command(2158, "Questfinish"),
            ".quest add 2158 Questfinish"
        );
    }

    #[test]
    fn item_command_sets_the_requested_stack_count() {
        assert_eq!(item_command(2589, 2), ".additem 2589 2");
    }

    #[test]
    fn quest_command_names_the_gameplay_character() {
        assert_eq!(quest_command(7, "Questlogger"), ".quest add 7 Questlogger");
    }

    #[test]
    fn teleport_ack_keeps_the_full_guid_on_the_wire() {
        assert_eq!(
            teleport_ack(7, 2, 0x01020304),
            [7, 0, 0, 0, 0, 0, 0, 0, 2, 0, 0, 0, 4, 3, 2, 1]
        );
    }

    #[test]
    fn proof_failure_gets_at_most_two_new_attempts() {
        for failure in [
            LogonProofFailure::Rejected,
            LogonProofFailure::ServerMismatch,
        ] {
            let mut replies = [Err(failure.into()), Ok(7)].into_iter();
            assert_eq!(retry_proof(|| replies.next().unwrap()).unwrap(), 7);
        }
        let mut attempts = 0;
        assert!(retry_proof::<()>(|| {
            attempts += 1;
            Err(LogonProofFailure::Rejected.into())
        })
        .is_err());
        assert_eq!(attempts, 3);
    }

    #[test]
    fn success_and_non_proof_failures_do_not_retry() {
        for fail in [false, true] {
            let mut attempts = 0;
            let result = retry_proof(|| {
                attempts += 1;
                if fail {
                    anyhow::bail!("connection closed");
                }
                Ok(())
            });
            assert_eq!(result.is_err(), fail);
            assert_eq!(attempts, 1);
        }
    }
}
