use std::collections::BTreeMap;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use anyhow::{ensure, Context, Result};

use crate::decode::Field;
use crate::scenario::{
    ClientPacket, FixtureVerb, Observation, Position, Scenario, SessionAction, AUCTION_ID_HANDLE,
    CHARTER_HANDLE, DUEL_FLAG, GUILD_ID_HANDLE, MAIL_ID_HANDLE, MAIL_TEXT_HANDLE,
    PETITION_ID_HANDLE, PET_GUID, PET_NUMBER, ROLL_GUID, ROLL_SLOT,
};
use crate::{is_read_timeout, WireClient};

pub trait FixtureAdapter {
    /// Returns a connected client after fixture setup and the adapter's checks succeed.
    fn prepare(&mut self, fixtures: &[FixtureVerb]) -> Result<PreparedClient>;
    /// `prepare` for a Character whose `party` fixture names Characters prepared before it.
    /// `members` holds them in the fixture's order.
    fn prepare_in_party(
        &mut self,
        fixtures: &[FixtureVerb],
        members: &mut [PartyMember<'_>],
    ) -> Result<PreparedClient> {
        ensure!(members.is_empty(), "adapter cannot form a party");
        self.prepare(fixtures)
    }
    fn reconnect(&mut self, _fixture: &FixtureVerb) -> Result<PreparedClient> {
        anyhow::bail!("adapter does not support reconnect")
    }
    fn cleanup(&mut self) -> Result<()> {
        Ok(())
    }
}

/// A connected Character that a `party` fixture names.
pub struct PartyMember<'a> {
    pub name: String,
    pub client: &'a mut WireClient,
}

pub struct PreparedClient {
    pub client: WireClient,
    pub fixtures: BTreeMap<String, u64>,
    pub opening: Vec<Observation>,
}

pub trait Transport {
    /// Monotonic time; receive must advance it when no packet arrives.
    fn now(&self) -> Duration {
        static START: OnceLock<Instant> = OnceLock::new();
        START.get_or_init(Instant::now).elapsed()
    }

    fn fixture_guids(&self) -> BTreeMap<String, u64> {
        BTreeMap::new()
    }
    fn take_opening(&mut self) -> Vec<Observation> {
        Vec::new()
    }
    fn character_guid(&self) -> u64;
    fn send(&mut self, opcode: u32, body: &[u8]) -> Result<()>;
    /// Returns None when the receive deadline expires; other failures must propagate.
    fn receive(&mut self, timeout: Duration) -> Result<Option<(u16, Vec<u8>)>>;
}

impl Transport for PreparedClient {
    fn fixture_guids(&self) -> BTreeMap<String, u64> {
        self.fixtures.clone()
    }
    fn take_opening(&mut self) -> Vec<Observation> {
        std::mem::take(&mut self.opening)
    }
    fn character_guid(&self) -> u64 {
        self.client.self_guid
    }
    fn send(&mut self, opcode: u32, body: &[u8]) -> Result<()> {
        self.client.send_raw(opcode, body)
    }
    fn receive(&mut self, timeout: Duration) -> Result<Option<(u16, Vec<u8>)>> {
        self.client.receive(timeout)
    }
}

impl Transport for WireClient {
    fn character_guid(&self) -> u64 {
        self.self_guid
    }
    fn send(&mut self, opcode: u32, body: &[u8]) -> Result<()> {
        self.send_raw(opcode, body)
    }
    fn receive(&mut self, timeout: Duration) -> Result<Option<(u16, Vec<u8>)>> {
        self.set_recv_timeout(timeout)?;
        match self.recv_raw() {
            Ok(packet) => Ok(Some(packet)),
            Err(error) if is_read_timeout(&error) => Ok(None),
            Err(error) => Err(error),
        }
    }
}

pub struct Run {
    pub character_guid: u64,
    pub observations: Vec<Observation>,
}

pub fn run(scenario: &Scenario, adapter: &mut dyn FixtureAdapter) -> Result<Run> {
    scenario.validate()?;
    ensure!(
        scenario.schema_version == 3,
        "single-Character runner requires schema 3"
    );
    let mut client = adapter.prepare(&scenario.fixtures)?;
    let character_guid = client.client.self_guid;
    let result = run_on(scenario, &mut client);
    drop(client);
    let cleanup = adapter.cleanup();
    let observations = result?;
    cleanup?;
    Ok(Run {
        character_guid,
        observations,
    })
}

pub fn run_on(scenario: &Scenario, transport: &mut impl Transport) -> Result<Vec<Observation>> {
    scenario.validate()?;
    ensure!(
        scenario.schema_version == 3,
        "single-Character runner requires schema 3"
    );
    ensure!(
        transport.character_guid() != 0,
        "scenario requires a Character"
    );
    let mut observations = transport.take_opening();
    ensure!(
        observations.len() <= 4096,
        "opening exceeded 4096 received frames"
    );
    let deadline = transport.now() + Duration::from_millis(scenario.opening.window_ms);
    while let Some(remaining) = deadline.checked_sub(transport.now()) {
        if remaining.is_zero() {
            break;
        }
        let Some((opcode, body)) = transport.receive(remaining)? else {
            break;
        };
        ensure!(
            observations.len() < 4096,
            "opening exceeded 4096 received frames"
        );
        observations.push(Observation::opening(opcode, &body));
    }
    let mut fixtures = transport.fixture_guids();
    let mut movement_flags = 0;
    for step in &scenario.steps {
        bind_pet(&observations, &mut fixtures);
        let send = step.send.as_ref().context("step needs a packet")?;
        let (opcode, mut body) = send.encode(transport.character_guid(), &fixtures)?;
        let sent_at = transport.now();
        send.finish(
            &mut body,
            sent_at.as_millis() as u32,
            pending_run_speed(&observations, None, transport.character_guid()),
        )?;
        transport.send(opcode, &body)?;
        if step.checkpoint.silent {
            let (opcode, body) = ClientPacket::silence_barrier(transport.character_guid());
            transport.send(opcode, &body)?;
        }
        let deadline = transport.now() + Duration::from_millis(step.checkpoint.window_ms);
        let mut previous_sample = sent_at;
        let mut frames = 0;
        while let Some(remaining) = deadline.checked_sub(transport.now()) {
            if remaining.is_zero() {
                break;
            }
            let Some((opcode, body)) = transport.receive(remaining)? else {
                break;
            };
            frames += 1;
            ensure!(frames <= 4096, "checkpoint exceeded 4096 received frames");
            let mut observation = Observation::from_frame_with_rules(
                step,
                opcode,
                &body,
                &scenario.rules.unexpected_packets,
            );
            let received_at = transport.now();
            ensure!(
                received_at >= previous_sample,
                "transport clock moved backwards"
            );
            previous_sample = received_at;
            observation.received_after_ms = Some(
                received_at
                    .checked_sub(sent_at)
                    .context("transport clock moved backwards")?
                    .as_millis()
                    .try_into()?,
            );
            if opcode == 0x00c7 {
                let fields = &observation.packet.fields;
                if let (
                    Some(Field::Guid(guid)),
                    Some(Field::Unsigned(counter)),
                    Some(Field::Unsigned(timestamp)),
                ) = (
                    fields.get("guid"),
                    fields.get("counter"),
                    fields.get("timestamp"),
                ) {
                    if *guid == transport.character_guid() {
                        let mut ack = guid.to_le_bytes().to_vec();
                        ack.extend(u32::try_from(*counter)?.to_le_bytes());
                        ack.extend(u32::try_from(*timestamp)?.to_le_bytes());
                        transport.send(0x00c7, &ack)?;
                    }
                }
            }
            if let Some(stand) = &scenario.acknowledge_movement {
                if let Some((opcode, ack)) = stand.acknowledge(
                    &observation.packet,
                    transport.character_guid(),
                    &mut movement_flags,
                    received_at.as_millis() as u32,
                )? {
                    transport.send(opcode, &ack)?;
                }
            }
            observations.push(observation);
        }
    }
    Ok(observations)
}

/// Binds the pet or charm named by the last pet bar the Character received, and the pet number
/// from that unit's CREATE. An empty bar names no unit and keeps the earlier binding, so a later
/// request can address a pet that has left.
fn bind_pet(observations: &[Observation], bindings: &mut BTreeMap<String, u64>) {
    let Some(pet) = observations.iter().rev().find_map(Observation::pet_bar) else {
        return;
    };
    bindings.insert(PET_GUID.into(), pet);
    let number = observations.iter().rev().find_map(|observation| {
        let Some(Field::List(objects)) = observation.packet.fields.get("objects") else {
            return None;
        };
        objects.iter().find_map(|object| {
            let Field::Object(object) = object else {
                return None;
            };
            match (object.get("guid"), object.get("values")) {
                (Some(Field::Guid(guid)), Some(Field::Object(values))) if *guid == pet => {
                    // UNIT_FIELD_PETNUMBER.
                    match values.get("field_139") {
                        Some(Field::Unsigned(number)) if *number != 0 => Some(*number),
                        _ => None,
                    }
                }
                _ => None,
            }
        })
    });
    if let Some(number) = number {
        bindings.insert(PET_NUMBER.into(), number);
    }
}

pub trait MultiTransport {
    /// One monotonic clock for every Character; receive advances it when no packet arrives.
    fn now(&self) -> Duration;
    fn character_guid(&self, character: &str) -> Result<u64>;
    fn fixture_guids(&self, character: &str) -> Result<BTreeMap<String, u64>>;
    fn take_opening(&mut self, character: &str) -> Result<Vec<Observation>>;
    fn connected(&self, character: &str) -> bool;
    /// Reopens the same Character; its GUID must remain stable across sessions.
    fn connect(&mut self, character: &str) -> Result<()>;
    fn disconnect(&mut self, character: &str) -> Result<()>;
    fn send(&mut self, character: &str, opcode: u32, body: &[u8]) -> Result<()>;
    fn receive(&mut self, character: &str, timeout: Duration) -> Result<Option<(u16, Vec<u8>)>>;
    /// Returns a ready frame without advancing the shared clock to wait for one.
    fn receive_ready(&mut self, character: &str) -> Result<Option<(u16, Vec<u8>)>> {
        self.receive(character, Duration::ZERO)
    }
}

/// The flag of the last `SMSG_DUEL_REQUESTED` that `character` received.
fn duel_flag(observations: &[Observation], character: &str) -> Option<u64> {
    observations
        .iter()
        .rev()
        .filter(|frame| frame.character.as_deref() == Some(character))
        .filter(|frame| frame.packet.opcode == 0x0167)
        .find_map(|frame| match frame.packet.fields.get("flag") {
            Some(Field::Guid(flag)) => Some(*flag),
            _ => None,
        })
}

/// The corpse and slot under the last Loot Roll offered to `character`.
fn offered_roll(observations: &[Observation], character: &str) -> Option<(u64, u64)> {
    observations
        .iter()
        .rev()
        .filter(|frame| frame.character.as_deref() == Some(character))
        .filter(|frame| frame.packet.opcode == 0x02a1)
        .find_map(|frame| {
            match (
                frame.packet.fields.get("guid"),
                frame.packet.fields.get("slot"),
            ) {
                (Some(Field::Guid(guid)), Some(Field::Unsigned(slot))) => Some((*guid, *slot)),
                _ => None,
            }
        })
}

pub fn run_multi_on(
    scenario: &Scenario,
    transport: &mut impl MultiTransport,
) -> Result<Vec<Observation>> {
    scenario.validate()?;
    ensure!(
        scenario.schema_version == 4,
        "named Character runner requires schema 4"
    );
    let mut observations = Vec::new();
    for character in &scenario.characters {
        let mut opening = transport.take_opening(&character.id)?;
        for frame in &mut opening {
            frame.character = Some(character.id.clone());
        }
        observations.extend(opening);
    }
    ensure!(
        observations.len() <= 4096 * scenario.characters.len(),
        "opening exceeded frame limit"
    );
    let opening_deadline = transport.now() + Duration::from_millis(scenario.opening.window_ms);
    collect_opening(scenario, transport, opening_deadline, &mut observations)?;
    let mut positions: BTreeMap<String, Position> = scenario
        .characters
        .iter()
        .map(|c| {
            let FixtureVerb::Character { at, .. } = &c.fixtures[0] else {
                unreachable!()
            };
            (c.id.clone(), at.clone())
        })
        .collect();
    for step in &scenario.steps {
        let mut opening_until = BTreeMap::new();
        let actor = step
            .character
            .as_deref()
            .context("step needs a Character")?;
        let started = transport.now();
        let deadline = started + Duration::from_millis(step.checkpoint.window_ms);
        if let Some(send) = &step.send {
            ensure!(transport.connected(actor), "step actor is disconnected");
            let characters = scenario
                .characters
                .iter()
                .map(|character| {
                    Ok((
                        character.id.clone(),
                        transport.character_guid(&character.id)?,
                    ))
                })
                .collect::<Result<BTreeMap<_, _>>>()?;
            let guid = transport.character_guid(actor)?;
            let mut fixtures = transport.fixture_guids(actor)?;
            reply_handles(&observations, actor, guid, &mut fixtures);
            if let Some(flag) = duel_flag(&observations, actor) {
                fixtures.insert(DUEL_FLAG.into(), flag);
            }
            if let Some((guid, slot)) = offered_roll(&observations, actor) {
                fixtures.insert(ROLL_GUID.into(), guid);
                fixtures.insert(ROLL_SLOT.into(), slot);
            }
            let (opcode, mut body) = send.encode_with(guid, &fixtures, &characters)?;
            send.finish(
                &mut body,
                started.as_millis() as u32,
                pending_run_speed(&observations, Some(actor), guid),
            )?;
            transport.send(actor, opcode, &body)?;
        } else if let Some(action) = &step.action {
            match action {
                SessionAction::Connect => {
                    ensure!(
                        !transport.connected(actor),
                        "Character is already connected"
                    );
                    transport.connect(actor)?;
                }
                SessionAction::Disconnect => {
                    ensure!(transport.connected(actor), "Character is disconnected");
                    transport.disconnect(actor)?;
                }
                SessionAction::Reconnect => {
                    ensure!(transport.connected(actor), "Character is disconnected");
                    transport.disconnect(actor)?;
                    transport.connect(actor)?;
                }
                SessionAction::Walk { to, speed } => {
                    ensure!(transport.connected(actor), "walker is disconnected");
                    let from = positions.get(actor).context("walker has no position")?;
                    ensure!(from.map == to.map, "walk cannot change maps");
                    let distance = ((to.x - from.x).powi(2)
                        + (to.y - from.y).powi(2)
                        + (to.z - from.z).powi(2))
                    .sqrt();
                    let duration_ms = ((distance / speed) * 1000.0).ceil() as u64;
                    ensure!(
                        duration_ms > 0 && duration_ms < step.checkpoint.window_ms,
                        "walk exceeds checkpoint window"
                    );
                    let orientation = (to.y - from.y).atan2(to.x - from.x);
                    transport.send(
                        actor,
                        0x00b5,
                        &movement(from, orientation, started.as_millis() as u32, true),
                    )?;
                    let mut elapsed = 200;
                    while elapsed < duration_ms {
                        collect_multi(
                            scenario,
                            step,
                            transport,
                            started + Duration::from_millis(elapsed),
                            started,
                            &mut observations,
                            &opening_until,
                        )?;
                        let fraction = elapsed as f32 / duration_ms as f32;
                        let at = Position {
                            map: from.map,
                            x: from.x + (to.x - from.x) * fraction,
                            y: from.y + (to.y - from.y) * fraction,
                            z: from.z + (to.z - from.z) * fraction,
                            orientation,
                        };
                        transport.send(
                            actor,
                            0x00ee,
                            &movement(&at, orientation, transport.now().as_millis() as u32, true),
                        )?;
                        elapsed += 200;
                    }
                    collect_multi(
                        scenario,
                        step,
                        transport,
                        started + Duration::from_millis(duration_ms),
                        started,
                        &mut observations,
                        &opening_until,
                    )?;
                    transport.send(
                        actor,
                        0x00b7,
                        &movement(to, orientation, transport.now().as_millis() as u32, false),
                    )?;
                    positions.insert(actor.to_owned(), to.clone());
                }
            }
        }
        take_step_opening(step, transport, actor, started, &mut observations)?;
        for event in &step.events {
            collect_multi(
                scenario,
                step,
                transport,
                started + Duration::from_millis(event.after_ms),
                started,
                &mut observations,
                &opening_until,
            )?;
            match event.action {
                SessionAction::Connect => transport.connect(&event.character)?,
                SessionAction::Reconnect => {
                    transport.disconnect(&event.character)?;
                    transport.connect(&event.character)?;
                }
                _ => unreachable!("validated timed event"),
            }
            opening_until.insert(
                event.character.clone(),
                transport.now() + Duration::from_millis(scenario.opening.window_ms),
            );
            take_step_opening(
                step,
                transport,
                &event.character,
                started,
                &mut observations,
            )?;
        }
        collect_multi(
            scenario,
            step,
            transport,
            deadline,
            started,
            &mut observations,
            &opening_until,
        )?;
    }
    Ok(observations)
}

/// The guild charter item (entry 5863), the petition id its signature list named, the guild the
/// Character's own PLAYER_GUILDID update named, the auction its last accepted sale started and
/// the first mail of the list `actor` last received, from the replies seen so far.
fn reply_handles(
    observations: &[Observation],
    actor: &str,
    guid: u64,
    handles: &mut BTreeMap<String, u64>,
) {
    for observation in observations {
        let fields = &observation.packet.fields;
        if observation.packet.opcode == 0x025b
            && fields.get("action") == Some(&Field::Unsigned(0))
            && fields.get("error") == Some(&Field::Unsigned(0))
        {
            if let Some(Field::Unsigned(id)) = fields.get("auction") {
                handles.insert(AUCTION_ID_HANDLE.into(), *id);
            }
        }
        if observation.packet.opcode == 0x023b && observation.character.as_deref() == Some(actor) {
            if let Some(Field::List(mails)) = fields.get("mails") {
                if let Some(Field::Object(mail)) = mails.first() {
                    for (name, handle) in [("id", MAIL_ID_HANDLE), ("text_id", MAIL_TEXT_HANDLE)] {
                        if let Some(Field::Unsigned(value)) = mail.get(name) {
                            handles.insert(handle.into(), *value);
                        }
                    }
                }
            }
        }
        if observation.packet.opcode == 0x01bf {
            if let Some(Field::Unsigned(id)) = fields.get("petition") {
                handles.insert(PETITION_ID_HANDLE.into(), *id);
            }
        }
        let Some(Field::List(objects)) = fields.get("objects") else {
            continue;
        };
        for object in objects {
            let Field::Object(object) = object else {
                continue;
            };
            let (Some(Field::Guid(subject)), Some(Field::Object(values))) =
                (object.get("guid"), object.get("values"))
            else {
                continue;
            };
            if observation.character.as_deref() == Some(actor)
                && matches!(object.get("kind"), Some(Field::Unsigned(2 | 3)))
                && subject >> 24 == ((0xf110_u64 << 24) | 36727)
            {
                handles.insert("summoning_portal".into(), *subject);
            }
            if values.get("field_3") == Some(&Field::Unsigned(5863)) {
                handles.insert(CHARTER_HANDLE.into(), *subject);
            }
            if let Some(Field::Unsigned(guild)) = values.get("field_191") {
                if *subject == guid && *guild != 0 {
                    handles.insert(GUILD_ID_HANDLE.into(), *guild);
                }
            }
        }
    }
}

/// The counter and speed of the last run speed change `character` was told to apply to itself.
fn pending_run_speed(
    observations: &[Observation],
    character: Option<&str>,
    guid: u64,
) -> Option<(u32, f32)> {
    observations.iter().rev().find_map(|observation| {
        let fields = &observation.packet.fields;
        if observation.packet.opcode != 0x00e2
            || observation.character.as_deref() != character
            || fields.get("guid") != Some(&Field::Guid(guid))
        {
            return None;
        }
        let (Some(Field::Unsigned(counter)), Some(Field::Float(speed))) =
            (fields.get("counter"), fields.get("speed"))
        else {
            return None;
        };
        Some((u32::try_from(*counter).ok()?, *speed as f32))
    })
}

fn take_step_opening(
    step: &crate::scenario::Step,
    transport: &mut impl MultiTransport,
    character: &str,
    started: Duration,
    observations: &mut Vec<Observation>,
) -> Result<()> {
    for mut observed in transport.take_opening(character)? {
        observed.character = Some(character.to_owned());
        observed.checkpoint = step.id.clone();
        observed.stream = step
            .checkpoint
            .for_character(character)
            .context("missing Character checkpoint")?
            .stream(&step.id, observed.packet.opcode);
        if observed.stream == crate::scenario::Stream::Unexpected {
            observed.stream = crate::scenario::Stream::Opening;
        }
        observed.received_after_ms = Some(
            transport
                .now()
                .checked_sub(started)
                .context("clock moved backwards")?
                .as_millis()
                .try_into()?,
        );
        observations.push(observed);
    }
    Ok(())
}

fn movement(at: &Position, orientation: f32, timestamp: u32, forward: bool) -> Vec<u8> {
    let mut body = Vec::with_capacity(28);
    body.extend((if forward { 1u32 } else { 0 }).to_le_bytes());
    body.extend(timestamp.to_le_bytes());
    for value in [at.x, at.y, at.z, orientation, 0.0] {
        body.extend(value.to_le_bytes());
    }
    body
}

fn collect_opening(
    scenario: &Scenario,
    transport: &mut impl MultiTransport,
    deadline: Duration,
    observations: &mut Vec<Observation>,
) -> Result<()> {
    loop {
        if transport.now() >= deadline {
            break;
        }
        let mut ready = false;
        for character in &scenario.characters {
            if transport.now() >= deadline {
                break;
            }
            if !transport.connected(&character.id) {
                continue;
            }
            let before = transport.now();
            let frame = transport.receive_ready(&character.id)?;
            ensure!(transport.now() >= before, "transport clock moved backwards");
            if let Some((opcode, body)) = frame {
                let mut observed = Observation::opening(opcode, &body);
                observed.character = Some(character.id.clone());
                observations.push(observed);
                ready = true;
            }
        }
        ensure!(
            observations.len() <= 4096 * scenario.characters.len(),
            "opening exceeded frame limit"
        );
        if ready {
            continue;
        }
        if transport.now() >= deadline {
            break;
        }
        let connected = scenario
            .characters
            .iter()
            .filter(|character| transport.connected(&character.id))
            .count();
        ensure!(
            connected > 0,
            "no connected Character can advance the clock"
        );
        let before = transport.now();
        let mut remaining_characters = connected;
        let mut received = false;
        for character in &scenario.characters {
            if !transport.connected(&character.id) {
                continue;
            }
            let remaining = deadline.saturating_sub(transport.now());
            if remaining.is_zero() {
                break;
            }
            let timeout = (remaining / remaining_characters as u32)
                .min(Duration::from_millis(20))
                .max(Duration::from_millis(1));
            remaining_characters -= 1;
            let polled_at = transport.now();
            let frame = transport.receive(&character.id, timeout)?;
            ensure!(
                transport.now() >= polled_at,
                "transport clock moved backwards"
            );
            if let Some((opcode, body)) = frame {
                let mut observed = Observation::opening(opcode, &body);
                observed.character = Some(character.id.clone());
                observations.push(observed);
                received = true;
                break;
            }
        }
        ensure!(
            transport.now() > before || received,
            "transport clock did not advance"
        );
    }
    Ok(())
}

fn collect_multi(
    scenario: &Scenario,
    step: &crate::scenario::Step,
    transport: &mut impl MultiTransport,
    deadline: Duration,
    started: Duration,
    observations: &mut Vec<Observation>,
    opening_until: &BTreeMap<String, Duration>,
) -> Result<()> {
    let mut frames = 0;
    loop {
        if transport.now() >= deadline {
            break;
        }
        let mut ready = false;
        for character in &scenario.characters {
            if transport.now() >= deadline {
                break;
            }
            if !transport.connected(&character.id) {
                continue;
            }
            let before = transport.now();
            let frame = transport.receive_ready(&character.id)?;
            ensure!(transport.now() >= before, "transport clock moved backwards");
            if let Some(frame) = frame {
                record_multi_frame(
                    scenario,
                    step,
                    transport,
                    started,
                    observations,
                    (&character.id, frame),
                    opening_until,
                )?;
                frames += 1;
                ready = true;
            }
        }
        ensure!(
            frames <= 4096 * scenario.characters.len(),
            "checkpoint exceeded frame limit"
        );
        if ready {
            continue;
        }
        if transport.now() >= deadline {
            break;
        }
        let connected = scenario
            .characters
            .iter()
            .filter(|character| transport.connected(&character.id))
            .count();
        ensure!(
            connected > 0,
            "no connected Character can advance the clock"
        );
        let before = transport.now();
        let mut remaining_characters = connected;
        let mut received = false;
        for character in &scenario.characters {
            if !transport.connected(&character.id) {
                continue;
            }
            let remaining = deadline.saturating_sub(transport.now());
            if remaining.is_zero() {
                break;
            }
            let timeout = (remaining / remaining_characters as u32)
                .min(Duration::from_millis(20))
                .max(Duration::from_millis(1));
            remaining_characters -= 1;
            let polled_at = transport.now();
            let frame = transport.receive(&character.id, timeout)?;
            ensure!(
                transport.now() >= polled_at,
                "transport clock moved backwards"
            );
            if let Some(frame) = frame {
                record_multi_frame(
                    scenario,
                    step,
                    transport,
                    started,
                    observations,
                    (&character.id, frame),
                    opening_until,
                )?;
                frames += 1;
                received = true;
                break;
            }
        }
        ensure!(
            frames <= 4096 * scenario.characters.len(),
            "checkpoint exceeded frame limit"
        );
        ensure!(
            transport.now() > before || received,
            "transport clock did not advance"
        );
    }
    Ok(())
}

fn record_multi_frame(
    scenario: &Scenario,
    step: &crate::scenario::Step,
    transport: &mut impl MultiTransport,
    started: Duration,
    observations: &mut Vec<Observation>,
    (character, (opcode, body)): (&str, (u16, Vec<u8>)),
    opening_until: &BTreeMap<String, Duration>,
) -> Result<()> {
    let mut observation = Observation::from_frame_for_rules(
        step,
        Some(character),
        opcode,
        &body,
        &scenario.rules.unexpected_packets,
    );
    let received_at = transport.now();
    ensure!(received_at >= started, "transport clock moved backwards");
    if opening_until
        .get(character)
        .is_some_and(|until| received_at <= *until)
        && matches!(observation.stream, crate::scenario::Stream::Unexpected)
    {
        observation.stream = crate::scenario::Stream::Opening;
    }
    observation.received_after_ms = Some(
        received_at
            .checked_sub(started)
            .unwrap()
            .as_millis()
            .try_into()?,
    );
    if opcode == 0x00c7 {
        let fields = &observation.packet.fields;
        if let (
            Some(Field::Guid(guid)),
            Some(Field::Unsigned(counter)),
            Some(Field::Unsigned(timestamp)),
        ) = (
            fields.get("guid"),
            fields.get("counter"),
            fields.get("timestamp"),
        ) {
            if *guid == transport.character_guid(character)? {
                let mut ack = guid.to_le_bytes().to_vec();
                ack.extend(u32::try_from(*counter)?.to_le_bytes());
                ack.extend(u32::try_from(*timestamp)?.to_le_bytes());
                transport.send(character, 0x00c7, &ack)?;
            }
        }
    }
    observations.push(observation);
    Ok(())
}

#[cfg(test)]
mod ritual_tests {
    use super::*;

    #[test]
    fn only_the_helper_who_saw_the_portal_can_use_it() {
        let portal = (0xf110_u64 << 48) | (36727 << 24) | 9;
        let mut create = Observation::opening(0x00a9, &[]);
        create.character = Some("left".into());
        create.packet.fields.insert(
            "objects".into(),
            Field::List(vec![Field::Object(BTreeMap::from([
                ("kind".into(), Field::Unsigned(2)),
                ("guid".into(), Field::Guid(portal)),
                ("values".into(), Field::Object(BTreeMap::new())),
            ]))]),
        );
        let mut handles = BTreeMap::new();
        reply_handles(std::slice::from_ref(&create), "right", 1, &mut handles);
        assert!(!handles.contains_key("summoning_portal"));
        reply_handles(&[create], "left", 2, &mut handles);
        assert_eq!(handles["summoning_portal"], portal);
    }
}
