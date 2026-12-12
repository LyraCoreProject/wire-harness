use std::collections::{BTreeMap, BTreeSet};

use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};

use crate::compare::EquivalenceRules;
use crate::decode::{decode, Packet};

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Scenario {
    pub schema_version: u32,
    pub id: String,
    pub behavior: String,
    pub rules: EquivalenceRules,
    pub opening: Opening,
    #[serde(default)]
    pub fixtures: Vec<FixtureVerb>,
    #[serde(default)]
    pub characters: Vec<ScenarioCharacter>,
    pub steps: Vec<Step>,
    #[serde(default)]
    pub rolls: Option<crate::rolls::Specification>,
    #[serde(default)]
    pub spell_rolls: Option<crate::spell_rolls::Specification>,
    /// Where the Character stands while its client acknowledges forced run speed, swim speed,
    /// root and water walking changes. Schema 3 only.
    #[serde(default)]
    pub acknowledge_movement: Option<Movement>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScenarioCharacter {
    pub id: String,
    #[serde(default = "initially_connected")]
    pub initially_connected: bool,
    pub fixtures: Vec<FixtureVerb>,
}

fn initially_connected() -> bool {
    true
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Opening {
    pub window_ms: u64,
    #[serde(default)]
    pub fixture_creates: Vec<OpeningFixtureCreate>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OpeningFixtureCreate {
    pub recipient: String,
    pub actor: String,
    pub fixture: String,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(tag = "verb", rename_all = "snake_case", deny_unknown_fields)]
pub enum FixtureVerb {
    Character {
        name: String,
        race: String,
        class: String,
        level: u8,
        at: Position,
    },
    Money {
        copper: u32,
    },
    /// A party led by this Character, formed with the named Characters before any corpse fixture.
    /// Naming a loot method or threshold sets both; the other defaults to group loot (3) or
    /// uncommon (2). Under master loot (2) the leader is the master. Schema 4 only.
    Party {
        members: Vec<String>,
        #[serde(default)]
        loot_method: Option<u32>,
        #[serde(default)]
        loot_threshold: Option<u32>,
    },
    /// A Hunter pet tamed from a creature of `entry`, out beside the Character at its final login.
    Pet {
        entry: u32,
    },
    GameEvent {
        event: u32,
        state: EventState,
    },
    Item {
        id: String,
        entry: u32,
        count: u32,
    },
    Spell {
        spell_id: u32,
    },
    Quest {
        entry: u32,
        state: QuestState,
    },
    KnownFlightNode {
        node_id: u32,
    },
    Creature {
        id: String,
        entry: u32,
        offset: f32,
    },
    CreatureCorpse {
        id: String,
        entry: u32,
        offset: f32,
    },
    Gameobject {
        id: String,
        entry: u32,
        offset: f32,
    },
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum EventState {
    Start,
    Stop,
}

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QuestState {
    Incomplete,
    Complete,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Position {
    pub map: u32,
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub orientation: f32,
}

impl Position {
    pub fn offset(&self, distance: f32) -> Self {
        let (sin, cos) = self.orientation.sin_cos();
        Self {
            x: self.x + distance * cos,
            y: self.y + distance * sin,
            ..self.clone()
        }
    }
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Step {
    pub id: String,
    #[serde(default)]
    pub character: Option<String>,
    #[serde(default)]
    pub send: Option<ClientPacket>,
    #[serde(default)]
    pub action: Option<SessionAction>,
    #[serde(default)]
    pub events: Vec<TimedEvent>,
    pub checkpoint: Checkpoint,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TimedEvent {
    pub after_ms: u64,
    pub character: String,
    pub action: SessionAction,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum SessionAction {
    Connect,
    Disconnect,
    Reconnect,
    Walk { to: Position, speed: f32 },
}

/// Where a movement packet says the mover is. The runner fills its timestamp when it sends it.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Movement {
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub orientation: f32,
    /// Sets `MOVEFLAG_ONTRANSPORT` and adds the transport block.
    #[serde(default)]
    pub transport: Option<TransportOffset>,
    /// Sets `MOVEFLAG_FALLINGFAR`.
    #[serde(default)]
    pub falling: bool,
    /// Milliseconds the mover has been falling.
    #[serde(default)]
    pub fall_time: u32,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TransportOffset {
    pub guid: u64,
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub orientation: f32,
}

impl Movement {
    /// The client's answer to a forced movement change of `guid` while it stands here, as opcode
    /// and body. `flags` keeps the root and water walking state across changes.
    pub(crate) fn acknowledge(
        &self,
        packet: &Packet,
        guid: u64,
        flags: &mut u32,
        now_ms: u32,
    ) -> Result<Option<(u32, Vec<u8>)>> {
        const ROOT: u32 = 0x0000_1000;
        const WATER_WALKING: u32 = 0x1000_0000;
        let fields = &packet.fields;
        if fields.get("guid") != Some(&crate::decode::Field::Guid(guid)) {
            return Ok(None);
        }
        // Water and land walking share one acknowledgement, which says whether it applied.
        let (opcode, set, clear, apply) = match packet.opcode {
            0x00e2 => (0x00e3, 0, 0, None),
            0x00e6 => (0x00e7, 0, 0, None),
            0x00e8 => (0x00e9, ROOT, 0, None),
            0x00ea => (0x00eb, 0, ROOT, None),
            0x00de => (0x02d0, WATER_WALKING, 0, Some(1u32)),
            0x00df => (0x02d0, 0, WATER_WALKING, Some(0u32)),
            _ => return Ok(None),
        };
        *flags = (*flags | set) & !clear;
        let Some(crate::decode::Field::Unsigned(counter)) = fields.get("counter") else {
            anyhow::bail!("forced movement change without a counter");
        };
        let mut body = guid.to_le_bytes().to_vec();
        body.extend(u32::try_from(*counter)?.to_le_bytes());
        let movement_at = body.len();
        self.encode(&mut body);
        body[movement_at..movement_at + 4].copy_from_slice(&flags.to_le_bytes());
        body[movement_at + 4..movement_at + 8].copy_from_slice(&now_ms.to_le_bytes());
        if let Some(crate::decode::Field::Float(speed)) = fields.get("speed") {
            body.extend((*speed as f32).to_le_bytes());
        }
        if let Some(apply) = apply {
            body.extend(apply.to_le_bytes());
        }
        Ok(Some((opcode, body)))
    }

    fn encode(&self, body: &mut Vec<u8>) {
        let flags = if self.transport.is_some() {
            0x0200_0000_u32
        } else {
            0
        } | if self.falling { 0x4000 } else { 0 };
        body.extend(flags.to_le_bytes());
        body.extend(0u32.to_le_bytes());
        for value in [self.x, self.y, self.z, self.orientation] {
            body.extend(value.to_le_bytes());
        }
        if let Some(transport) = &self.transport {
            body.extend(transport.guid.to_le_bytes());
            for value in [transport.x, transport.y, transport.z, transport.orientation] {
                body.extend(value.to_le_bytes());
            }
        }
        body.extend(self.fall_time.to_le_bytes());
    }

    fn is_finite(&self) -> bool {
        [self.x, self.y, self.z, self.orientation]
            .into_iter()
            .chain(
                self.transport
                    .iter()
                    .flat_map(|t| [t.x, t.y, t.z, t.orientation]),
            )
            .all(f32::is_finite)
    }
}

#[derive(Clone, Debug, Deserialize)]
#[serde(tag = "opcode", deny_unknown_fields)]
pub enum ClientPacket {
    /// Acknowledges the actor's last `SMSG_FORCE_RUN_SPEED_CHANGE`, echoing its counter and speed.
    #[serde(rename = "CMSG_FORCE_RUN_SPEED_CHANGE_ACK")]
    ForceRunSpeedChangeAck { movement: Movement },
    #[serde(rename = "CMSG_MOUNTSPECIAL_ANIM")]
    MountSpecialAnim,
    #[serde(rename = "CMSG_MOVE_NOT_ACTIVE_MOVER")]
    MoveNotActiveMover { target: Target, movement: Movement },
    #[serde(rename = "CMSG_RESET_INSTANCES")]
    ResetInstances,
    #[serde(rename = "CMSG_SET_ACTIVE_MOVER")]
    SetActiveMover { target: Target },
    #[serde(rename = "MSG_MOVE_HEARTBEAT")]
    MoveHeartbeat { movement: Movement },
    #[serde(rename = "MSG_MOVE_FALL_LAND")]
    MoveFallLand { movement: Movement },
    // Death requests.
    #[serde(rename = "CMSG_REPOP_REQUEST")]
    RepopRequest,
    #[serde(rename = "MSG_CORPSE_QUERY")]
    CorpseQuery,
    #[serde(rename = "CMSG_RECLAIM_CORPSE")]
    ReclaimCorpse { target: Target },
    #[serde(rename = "CMSG_ATTACKSWING")]
    AttackSwing { target: Target },
    #[serde(rename = "CMSG_ATTACKSTOP")]
    AttackStop,
    #[serde(rename = "CMSG_PING")]
    Ping { sequence: u32, latency_ms: u32 },
    #[serde(rename = "CMSG_NAME_QUERY")]
    NameQuery { target: Target },
    #[serde(rename = "CMSG_WHO")]
    Who { name: String },
    #[serde(rename = "CMSG_FRIEND_LIST")]
    FriendList,
    #[serde(rename = "CMSG_ADD_FRIEND")]
    AddFriend { name: String },
    #[serde(rename = "CMSG_DEL_FRIEND")]
    DelFriend { target: Target },
    #[serde(rename = "CMSG_ADD_IGNORE")]
    AddIgnore { name: String },
    #[serde(rename = "CMSG_DEL_IGNORE")]
    DelIgnore { target: Target },
    /// `to` is the whisper's target or the channel; only those two chat types carry it.
    #[serde(rename = "CMSG_MESSAGECHAT")]
    MessageChat {
        chat_type: u32,
        language: u32,
        #[serde(default)]
        to: Option<String>,
        message: String,
    },
    #[serde(rename = "CMSG_JOIN_CHANNEL")]
    JoinChannel {
        channel: String,
        #[serde(default)]
        password: String,
    },
    #[serde(rename = "CMSG_LEAVE_CHANNEL")]
    LeaveChannel { channel: String },
    #[serde(rename = "CMSG_CHANNEL_LIST")]
    ChannelList { channel: String },
    #[serde(rename = "CMSG_CHANNEL_PASSWORD")]
    ChannelPassword { channel: String, password: String },
    #[serde(rename = "CMSG_CHANNEL_SET_OWNER")]
    ChannelSetOwner { channel: String, name: String },
    #[serde(rename = "CMSG_CHANNEL_OWNER")]
    ChannelOwner { channel: String },
    #[serde(rename = "CMSG_CHANNEL_INVITE")]
    ChannelInvite { channel: String, name: String },
    #[serde(rename = "CMSG_CHANNEL_KICK")]
    ChannelKick { channel: String, name: String },
    #[serde(rename = "CMSG_CHANNEL_ANNOUNCEMENTS")]
    ChannelAnnouncements { channel: String },
    #[serde(rename = "CMSG_EMOTE")]
    Emote { emote: u32 },
    #[serde(rename = "CMSG_TEXT_EMOTE")]
    TextEmote {
        text_emote: u32,
        emote_num: u32,
        #[serde(default)]
        target: Option<Target>,
    },
    #[serde(rename = "CMSG_INSPECT")]
    Inspect { target: Target },
    /// Accept and cancel name the flag of the last `SMSG_DUEL_REQUESTED` the acting Character
    /// received.
    #[serde(rename = "CMSG_DUEL_ACCEPTED")]
    DuelAccepted,
    #[serde(rename = "CMSG_DUEL_CANCELLED")]
    DuelCancelled,
    #[serde(rename = "CMSG_CHAT_IGNORED")]
    ChatIgnored { target: Target },
    // PvP flag, honor and battleground requests.
    #[serde(rename = "CMSG_TOGGLE_PVP")]
    TogglePvp,
    #[serde(rename = "MSG_INSPECT_HONOR_STATS")]
    InspectHonorStats { target: Target },
    #[serde(rename = "CMSG_BATTLEMASTER_HELLO")]
    BattlemasterHello { target: Target },
    /// Joins the queue alone: instance 0 (first available) and no Group.
    #[serde(rename = "CMSG_BATTLEMASTER_JOIN")]
    BattlemasterJoin { target: Target, map_id: u32 },
    #[serde(rename = "CMSG_BATTLEFIELD_STATUS")]
    BattlefieldStatus,
    /// `accept` enters the invited battleground; otherwise the Character leaves the queue.
    #[serde(rename = "CMSG_BATTLEFIELD_PORT")]
    BattlefieldPort { map_id: u32, accept: bool },
    #[serde(rename = "CMSG_LEAVE_BATTLEFIELD")]
    LeaveBattlefield { map_id: u32 },
    #[serde(rename = "MSG_PVP_LOG_DATA")]
    PvpLogData,
    #[serde(rename = "MSG_BATTLEGROUND_PLAYER_POSITIONS")]
    BattlegroundPlayerPositions,
    /// Finishes the actor's pending map transfer.
    #[serde(rename = "MSG_MOVE_WORLDPORT_ACK")]
    WorldportAck,
    // World, connection and account preference requests.
    #[serde(rename = "CMSG_PLAYED_TIME")]
    PlayedTime,
    #[serde(rename = "CMSG_SET_SELECTION")]
    SetSelection { target: Target },
    #[serde(rename = "CMSG_GAMEOBJ_USE_SUMMONING_PORTAL")]
    UseSummoningPortal,
    #[serde(rename = "CMSG_FAR_SIGHT")]
    FarSight { enabled: bool },
    #[serde(rename = "CMSG_SUMMON_RESPONSE")]
    SummonResponse { target: Target },
    #[serde(rename = "CMSG_AREATRIGGER")]
    AreaTrigger { trigger_id: u32 },
    #[serde(rename = "CMSG_ZONEUPDATE")]
    ZoneUpdate { zone_id: u32 },
    #[serde(rename = "CMSG_SET_FACTION_ATWAR")]
    SetFactionAtWar { rep_list_id: u32, at_war: bool },
    #[serde(rename = "CMSG_SET_FACTION_INACTIVE")]
    SetFactionInactive { rep_list_id: u32, inactive: bool },
    #[serde(rename = "CMSG_SET_WATCHED_FACTION")]
    SetWatchedFaction { rep_list_id: i32 },
    #[serde(rename = "CMSG_UPDATE_ACCOUNT_DATA")]
    UpdateAccountData { data_type: u32, text: String },
    #[serde(rename = "CMSG_REQUEST_ACCOUNT_DATA")]
    RequestAccountData { data_type: u32 },
    #[serde(rename = "CMSG_TUTORIAL_FLAG")]
    TutorialFlag { flag: u32 },
    #[serde(rename = "CMSG_TUTORIAL_RESET")]
    TutorialReset,
    #[serde(rename = "CMSG_SET_ACTIONBAR_TOGGLES")]
    SetActionBarToggles { bars: u8 },
    #[serde(rename = "CMSG_LOGOUT_REQUEST")]
    LogoutRequest,
    #[serde(rename = "CMSG_LOGOUT_CANCEL")]
    LogoutCancel,
    #[serde(rename = "CMSG_CHAR_ENUM")]
    CharEnum,
    #[serde(rename = "CMSG_CHAR_CREATE")]
    CharCreate { name: String, race: u8, class: u8 },
    #[serde(rename = "CMSG_CHAR_DELETE")]
    CharDelete { target: Target },
    #[serde(rename = "CMSG_CHAR_RENAME")]
    CharRename { target: Target, name: String },
    #[serde(rename = "CMSG_BINDER_ACTIVATE")]
    BinderActivate { target: Target },
    #[serde(rename = "CMSG_LEARN_TALENT")]
    LearnTalent { talent_id: u32, rank: u32 },
    #[serde(rename = "MSG_TALENT_WIPE_CONFIRM")]
    TalentWipeConfirm { target: Target },
    #[serde(rename = "CMSG_GAMEOBJ_USE")]
    GameobjUse { target: Target },
    #[serde(rename = "CMSG_NEXT_CINEMATIC_CAMERA")]
    NextCinematicCamera,
    #[serde(rename = "CMSG_COMPLETE_CINEMATIC")]
    CompleteCinematic,
    #[serde(rename = "CMSG_LOOT")]
    Loot { target: Target },
    #[serde(rename = "CMSG_LOOT_MONEY")]
    LootMoney,
    #[serde(rename = "CMSG_AUTOSTORE_LOOT_ITEM")]
    AutostoreLootItem { slot: u8 },
    #[serde(rename = "CMSG_LOOT_RELEASE")]
    LootRelease { target: Target },
    /// `vote` is 0 to pass, 1 for need and 2 for greed, on the item of the last
    /// `SMSG_LOOT_START_ROLL` the acting Character received.
    #[serde(rename = "CMSG_LOOT_ROLL")]
    LootRoll { vote: u8 },
    /// The master looter gives loot window `slot` of the corpse to `player`.
    #[serde(rename = "CMSG_LOOT_MASTER_GIVE")]
    LootMasterGive {
        target: Target,
        slot: u8,
        player: Target,
    },
    #[serde(rename = "CMSG_USE_ITEM")]
    UseItem {
        bag: u8,
        slot: u8,
        spell_slot: u8,
        #[serde(default)]
        item_target: Option<String>,
    },
    #[serde(rename = "CMSG_READ_ITEM")]
    ReadItem { bag: u8, slot: u8 },
    #[serde(rename = "CMSG_AUTOEQUIP_ITEM")]
    AutoequipItem { bag: u8, slot: u8 },
    /// Wire order is destination first.
    #[serde(rename = "CMSG_SWAP_ITEM")]
    SwapItem {
        destination_bag: u8,
        destination_slot: u8,
        source_bag: u8,
        source_slot: u8,
    },
    #[serde(rename = "CMSG_SWAP_INV_ITEM")]
    SwapInvItem {
        source_slot: u8,
        destination_slot: u8,
    },
    #[serde(rename = "CMSG_SPLIT_ITEM")]
    SplitItem {
        source_bag: u8,
        source_slot: u8,
        destination_bag: u8,
        destination_slot: u8,
        count: u8,
    },
    #[serde(rename = "CMSG_DESTROYITEM")]
    DestroyItem { bag: u8, slot: u8, count: u8 },
    /// Item 0 clears the chosen ammunition.
    #[serde(rename = "CMSG_SET_AMMO")]
    SetAmmo { entry: u32 },
    /// `packed` is the action in the low 24 bits and the button type above it; 0 clears.
    #[serde(rename = "CMSG_SET_ACTION_BUTTON")]
    SetActionButton { button: u8, packed: u32 },
    #[serde(rename = "CMSG_STANDSTATECHANGE")]
    StandStateChange { state: u32 },
    #[serde(rename = "CMSG_SETSHEATHED")]
    SetSheathed { state: u32 },
    #[serde(rename = "CMSG_TOGGLE_HELM")]
    ToggleHelm,
    #[serde(rename = "CMSG_TOGGLE_CLOAK")]
    ToggleCloak,
    #[serde(rename = "CMSG_PAGE_TEXT_QUERY")]
    PageTextQuery { page: u32 },
    #[serde(rename = "CMSG_ITEM_QUERY_SINGLE")]
    ItemQuery { entry: u32 },
    #[serde(rename = "CMSG_ITEM_NAME_QUERY")]
    ItemNameQuery { entry: u32 },
    #[serde(rename = "CMSG_CREATURE_QUERY")]
    CreatureQuery { entry: u32 },
    #[serde(rename = "CMSG_GAMEOBJECT_QUERY")]
    GameobjectQuery { entry: u32 },
    #[serde(rename = "CMSG_QUERY_TIME")]
    QueryTime,
    /// A build-5875 request that the Reference Server discards on receipt, sent by name with a
    /// fixed body. Only a `silent` checkpoint accepts it.
    #[serde(rename = "unhandled")]
    Unhandled {
        name: String,
        #[serde(default)]
        body: Vec<u8>,
    },
    /// The client names a Character to move to.
    #[serde(rename = "CMSG_TELEPORT_TO_UNIT")]
    TeleportToUnit { name: String },
    #[serde(rename = "CMSG_TAXINODE_STATUS_QUERY")]
    TaxiNodeStatusQuery { target: Target },
    #[serde(rename = "CMSG_TAXIQUERYAVAILABLENODES")]
    TaxiQueryAvailableNodes { target: Target },
    /// `nodes` is the whole route, starting with the node at the flight master.
    #[serde(rename = "CMSG_ACTIVATETAXIEXPRESS")]
    ActivateTaxiExpress {
        target: Target,
        total_cost: u32,
        nodes: Vec<u32>,
    },
    #[serde(rename = "CMSG_ACTIVATETAXI")]
    ActivateTaxi {
        target: Target,
        source: u32,
        destination: u32,
    },
    #[serde(rename = "CMSG_BANKER_ACTIVATE")]
    BankerActivate { target: Target },
    #[serde(rename = "CMSG_GOSSIP_HELLO")]
    GossipHello { target: Target },
    #[serde(rename = "CMSG_GOSSIP_SELECT_OPTION")]
    GossipSelectOption { target: Target, index: u32 },
    #[serde(rename = "CMSG_GROUP_INVITE")]
    GroupInvite { name: String },
    #[serde(rename = "CMSG_GROUP_ACCEPT")]
    GroupAccept,
    #[serde(rename = "CMSG_GROUP_DECLINE")]
    GroupDecline,
    #[serde(rename = "CMSG_GROUP_UNINVITE")]
    GroupUninvite { name: String },
    #[serde(rename = "CMSG_GROUP_UNINVITE_GUID")]
    GroupUninviteGuid { target: Target },
    #[serde(rename = "CMSG_GROUP_SET_LEADER")]
    GroupSetLeader { target: Target },
    #[serde(rename = "CMSG_LOOT_METHOD")]
    LootMethod {
        method: u32,
        #[serde(default)]
        target: Option<Target>,
        threshold: u32,
    },
    #[serde(rename = "CMSG_GROUP_DISBAND")]
    GroupDisband,
    #[serde(rename = "CMSG_REQUEST_PARTY_MEMBER_STATS")]
    RequestPartyMemberStats { target: Target },
    #[serde(rename = "MSG_MINIMAP_PING")]
    MinimapPing { x: f32, y: f32 },
    #[serde(rename = "MSG_RANDOM_ROLL")]
    RandomRoll { minimum: u32, maximum: u32 },
    /// The guild id comes from the actor's own PLAYER_GUILDID update.
    #[serde(rename = "CMSG_GUILD_QUERY")]
    GuildQuery,
    #[serde(rename = "CMSG_GUILD_INVITE")]
    GuildInvite { name: String },
    #[serde(rename = "CMSG_GUILD_ACCEPT")]
    GuildAccept,
    #[serde(rename = "CMSG_GUILD_DECLINE")]
    GuildDecline,
    #[serde(rename = "CMSG_GUILD_INFO")]
    GuildInfo,
    #[serde(rename = "CMSG_GUILD_ROSTER")]
    GuildRoster,
    #[serde(rename = "CMSG_GUILD_PROMOTE")]
    GuildPromote { name: String },
    #[serde(rename = "CMSG_GUILD_DEMOTE")]
    GuildDemote { name: String },
    #[serde(rename = "CMSG_GUILD_LEAVE")]
    GuildLeave,
    #[serde(rename = "CMSG_GUILD_REMOVE")]
    GuildRemove { name: String },
    #[serde(rename = "CMSG_GUILD_DISBAND")]
    GuildDisband,
    #[serde(rename = "CMSG_GUILD_LEADER")]
    GuildLeader { name: String },
    #[serde(rename = "CMSG_GUILD_MOTD")]
    GuildMotd { text: String },
    #[serde(rename = "CMSG_GUILD_INFO_TEXT")]
    GuildInfoText { text: String },
    #[serde(rename = "CMSG_GUILD_RANK")]
    GuildRank {
        rank: u32,
        rights: u32,
        name: String,
    },
    #[serde(rename = "CMSG_GUILD_ADD_RANK")]
    GuildAddRank { name: String },
    #[serde(rename = "CMSG_GUILD_DEL_RANK")]
    GuildDelRank,
    #[serde(rename = "CMSG_GUILD_SET_PUBLIC_NOTE")]
    GuildSetPublicNote { name: String, note: String },
    #[serde(rename = "CMSG_GUILD_SET_OFFICER_NOTE")]
    GuildSetOfficerNote { name: String, note: String },
    #[serde(rename = "MSG_TABARDVENDOR_ACTIVATE")]
    TabardVendorActivate { target: Target },
    #[serde(rename = "MSG_SAVE_GUILD_EMBLEM")]
    SaveGuildEmblem {
        target: Target,
        style: u32,
        color: u32,
        border_style: u32,
        border_color: u32,
        background_color: u32,
    },
    #[serde(rename = "CMSG_PETITION_SHOWLIST")]
    PetitionShowList { target: Target },
    #[serde(rename = "CMSG_PETITION_BUY")]
    PetitionBuy { target: Target, name: String },
    /// The charter item and petition id of the petition requests come from earlier replies.
    #[serde(rename = "CMSG_PETITION_SHOW_SIGNATURES")]
    PetitionShowSignatures,
    #[serde(rename = "CMSG_PETITION_QUERY")]
    PetitionQuery,
    #[serde(rename = "CMSG_PETITION_SIGN")]
    PetitionSign,
    #[serde(rename = "MSG_PETITION_DECLINE")]
    PetitionDecline,
    #[serde(rename = "CMSG_OFFER_PETITION")]
    OfferPetition { target: Target },
    #[serde(rename = "CMSG_TURN_IN_PETITION")]
    TurnInPetition,
    #[serde(rename = "MSG_PETITION_RENAME")]
    PetitionRename { name: String },
    #[serde(rename = "CMSG_INITIATE_TRADE")]
    InitiateTrade { target: Target },
    #[serde(rename = "CMSG_BEGIN_TRADE")]
    BeginTrade,
    #[serde(rename = "CMSG_BUSY_TRADE")]
    BusyTrade,
    #[serde(rename = "CMSG_ACCEPT_TRADE")]
    AcceptTrade,
    #[serde(rename = "CMSG_UNACCEPT_TRADE")]
    UnacceptTrade,
    #[serde(rename = "CMSG_CANCEL_TRADE")]
    CancelTrade,
    #[serde(rename = "CMSG_SET_TRADE_ITEM")]
    SetTradeItem { trade_slot: u8, bag: u8, slot: u8 },
    #[serde(rename = "CMSG_CLEAR_TRADE_ITEM")]
    ClearTradeItem { trade_slot: u8 },
    #[serde(rename = "CMSG_SET_TRADE_GOLD")]
    SetTradeGold { copper: u32 },
    /// The mail requests name a mailbox gameobject fixture.
    #[serde(rename = "CMSG_SEND_MAIL")]
    SendMail {
        target: Target,
        receiver: String,
        subject: String,
        #[serde(default)]
        body: String,
        #[serde(default)]
        money: u32,
    },
    #[serde(rename = "CMSG_GET_MAIL_LIST")]
    GetMailList { target: Target },
    /// An absent `mail_id` is the first mail of the list the actor last received.
    #[serde(rename = "CMSG_MAIL_MARK_AS_READ")]
    MailMarkAsRead {
        target: Target,
        #[serde(default)]
        mail_id: Option<u32>,
    },
    #[serde(rename = "CMSG_MAIL_DELETE")]
    MailDelete {
        target: Target,
        #[serde(default)]
        mail_id: Option<u32>,
    },
    #[serde(rename = "CMSG_MAIL_RETURN_TO_SENDER")]
    MailReturnToSender {
        target: Target,
        #[serde(default)]
        mail_id: Option<u32>,
    },
    #[serde(rename = "CMSG_MAIL_TAKE_MONEY")]
    MailTakeMoney {
        target: Target,
        #[serde(default)]
        mail_id: Option<u32>,
    },
    #[serde(rename = "CMSG_MAIL_TAKE_ITEM")]
    MailTakeItem {
        target: Target,
        #[serde(default)]
        mail_id: Option<u32>,
    },
    #[serde(rename = "CMSG_MAIL_CREATE_TEXT_ITEM")]
    MailCreateTextItem {
        target: Target,
        #[serde(default)]
        mail_id: Option<u32>,
    },
    #[serde(rename = "MSG_QUERY_NEXT_MAIL_TIME")]
    QueryNextMailTime,
    /// The text and mail ids are those of the first mail of the list the actor last received.
    #[serde(rename = "CMSG_ITEM_TEXT_QUERY")]
    ItemTextQuery,
    #[serde(rename = "MSG_AUCTION_HELLO")]
    AuctionHello { target: Target },
    #[serde(rename = "CMSG_AUCTION_SELL_ITEM")]
    AuctionSellItem {
        target: Target,
        item: String,
        bid: u32,
        buyout: u32,
        minutes: u32,
    },
    /// The auction id of a remove or bid is the one the last accepted sale named.
    #[serde(rename = "CMSG_AUCTION_REMOVE_ITEM")]
    AuctionRemoveItem { target: Target },
    #[serde(rename = "CMSG_AUCTION_LIST_ITEMS")]
    AuctionListItems { target: Target, name: String },
    #[serde(rename = "CMSG_AUCTION_LIST_OWNER_ITEMS")]
    AuctionListOwnerItems { target: Target },
    #[serde(rename = "CMSG_AUCTION_PLACE_BID")]
    AuctionPlaceBid { target: Target, price: u32 },
    #[serde(rename = "CMSG_AUCTION_LIST_BIDDER_ITEMS")]
    AuctionListBidderItems { target: Target },
    #[serde(rename = "CMSG_GROUP_RAID_CONVERT")]
    GroupRaidConvert,
    #[serde(rename = "CMSG_GROUP_CHANGE_SUB_GROUP")]
    GroupChangeSubGroup { name: String, subgroup: u8 },
    #[serde(rename = "CMSG_GROUP_SWAP_SUB_GROUP")]
    GroupSwapSubGroup { name: String, other: String },
    #[serde(rename = "CMSG_GROUP_ASSISTANT_LEADER")]
    GroupAssistantLeader { target: Target, assistant: bool },
    /// Icon 255 asks for the marked targets and names none.
    #[serde(rename = "MSG_RAID_TARGET_UPDATE")]
    RaidTargetUpdate {
        icon: u8,
        #[serde(default)]
        target: Option<Target>,
    },
    /// Without a state the request starts a ready check; with one it answers it.
    #[serde(rename = "MSG_RAID_READY_CHECK")]
    RaidReadyCheck {
        #[serde(default)]
        state: Option<u8>,
    },
    #[serde(rename = "CMSG_REQUEST_RAID_INFO")]
    RequestRaidInfo,
    #[serde(rename = "CMSG_MEETINGSTONE_JOIN")]
    MeetingStoneJoin { target: Target },
    #[serde(rename = "CMSG_MEETINGSTONE_LEAVE")]
    MeetingStoneLeave,
    #[serde(rename = "CMSG_MEETINGSTONE_INFO")]
    MeetingStoneInfo,
    #[serde(rename = "CMSG_GMTICKET_CREATE")]
    GmTicketCreate {
        category: u8,
        map: u32,
        x: f32,
        y: f32,
        z: f32,
        text: String,
    },
    #[serde(rename = "CMSG_GMTICKET_UPDATETEXT")]
    GmTicketUpdateText { category: u8, text: String },
    #[serde(rename = "CMSG_GMTICKET_GETTICKET")]
    GmTicketGetTicket,
    #[serde(rename = "CMSG_GMTICKET_DELETETICKET")]
    GmTicketDeleteTicket,
    #[serde(rename = "CMSG_GMTICKET_SYSTEMSTATUS")]
    GmTicketSystemStatus,
    /// The Reference Server accepts this from no client, so only a `silent` checkpoint takes it.
    #[serde(rename = "CMSG_BUG")]
    Bug {
        suggestion: u32,
        content: String,
        category: String,
    },
    #[serde(rename = "CMSG_NPC_TEXT_QUERY")]
    NpcTextQuery { target: Target, text_id: u32 },
    #[serde(rename = "CMSG_QUESTGIVER_STATUS_QUERY")]
    QuestgiverStatus { target: Target },
    #[serde(rename = "CMSG_QUESTGIVER_HELLO")]
    QuestgiverHello { target: Target },
    #[serde(rename = "CMSG_QUESTGIVER_QUERY_QUEST")]
    QuestgiverQuery { target: Target, entry: u32 },
    #[serde(rename = "CMSG_QUEST_QUERY")]
    QuestQuery { entry: u32 },
    #[serde(rename = "CMSG_PUSHQUESTTOPARTY")]
    PushQuestToParty { entry: u32 },
    /// The receiver of a shared quest answers its sharer.
    #[serde(rename = "MSG_QUEST_PUSH_RESULT")]
    QuestPushResult { target: Target, message: u8 },
    #[serde(rename = "CMSG_QUESTLOG_SWAP_QUEST")]
    QuestLogSwap { first: u8, second: u8 },
    #[serde(rename = "CMSG_QUESTLOG_REMOVE_QUEST")]
    QuestLogRemove { slot: u8 },
    #[serde(rename = "CMSG_LIST_INVENTORY")]
    ListInventory { target: Target },
    #[serde(rename = "CMSG_BUY_ITEM")]
    BuyItem {
        target: Target,
        entry: u32,
        count: u8,
    },
    #[serde(rename = "CMSG_BUY_ITEM_IN_SLOT")]
    BuyItemInSlot {
        target: Target,
        entry: u32,
        slot: u8,
        count: u8,
    },
    #[serde(rename = "CMSG_SELL_ITEM")]
    SellItem {
        target: Target,
        item: String,
        count: u8,
    },
    #[serde(rename = "CMSG_BUYBACK_ITEM")]
    BuybackItem { target: Target, slot: u32 },
    #[serde(rename = "CMSG_TRAINER_LIST")]
    TrainerList { target: Target },
    #[serde(rename = "CMSG_TRAINER_BUY_SPELL")]
    TrainerBuySpell { target: Target, spell_id: u32 },
    #[serde(rename = "CMSG_QUESTGIVER_COMPLETE_QUEST")]
    QuestgiverComplete { target: Target, entry: u32 },
    #[serde(rename = "CMSG_QUESTGIVER_REQUEST_REWARD")]
    QuestgiverRequestReward { target: Target, entry: u32 },
    #[serde(rename = "CMSG_QUESTGIVER_ACCEPT_QUEST")]
    QuestgiverAccept { target: Target, entry: u32 },
    #[serde(rename = "CMSG_QUESTGIVER_CHOOSE_REWARD")]
    QuestgiverChooseReward {
        target: Target,
        entry: u32,
        choice: u32,
    },
    #[serde(rename = "CMSG_CAST_SPELL")]
    CastSpell {
        #[serde(default)]
        target: Option<Target>,
        #[serde(default)]
        item_target: Option<String>,
        spell_id: u32,
    },
    #[serde(rename = "CMSG_CANCEL_CAST")]
    CancelCast { spell_id: u32 },
    #[serde(rename = "MSG_LIST_STABLED_PETS")]
    ListStabledPets { target: Target },
    #[serde(rename = "CMSG_STABLE_PET")]
    StablePet { target: Target },
    /// Names the pet number of the last pet bar the Character received.
    #[serde(rename = "CMSG_UNSTABLE_PET")]
    UnstablePet { target: Target },
    #[serde(rename = "CMSG_BUY_STABLE_SLOT")]
    BuyStableSlot { target: Target },
    /// `data` is the packed action button; the victim is `target`, or none.
    #[serde(rename = "CMSG_PET_ACTION")]
    PetAction {
        #[serde(default)]
        target: Option<Target>,
        data: u32,
    },
    /// One button change, or two that swap.
    #[serde(rename = "CMSG_PET_SET_ACTION")]
    PetSetAction { buttons: Vec<PetButton> },
    #[serde(rename = "CMSG_PET_ABANDON")]
    PetAbandon,
    #[serde(rename = "CMSG_PET_RENAME")]
    PetRename { name: String },
    #[serde(rename = "CMSG_PET_NAME_QUERY")]
    PetNameQuery,
    #[serde(rename = "CMSG_REQUEST_PET_INFO")]
    RequestPetInfo,
    #[serde(rename = "CMSG_UNLEARN_SKILL")]
    UnlearnSkill { skill: u32 },
    #[serde(rename = "CMSG_BUY_BANK_SLOT")]
    BuyBankSlot { target: Target },
}

/// Handles the runner reads from earlier replies, passed to encoding beside the fixture GUIDs.
pub const AUCTION_ID_HANDLE: &str = "auction_id";
pub const CHARTER_HANDLE: &str = "guild_charter";
pub const GUILD_ID_HANDLE: &str = "guild_id";
pub const MAIL_ID_HANDLE: &str = "mail_id";
pub const MAIL_TEXT_HANDLE: &str = "mail_text_id";
pub const PETITION_ID_HANDLE: &str = "petition_id";

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PetButton {
    pub position: u32,
    pub data: u32,
}

/// The corpse and slot of the last `SMSG_LOOT_START_ROLL` the acting Character received.
pub const ROLL_GUID: &str = "roll:guid";
pub const ROLL_SLOT: &str = "roll:slot";

/// Bindings for the pet or charm the Character controls. The colon keeps them apart from
/// fixture ids.
pub const PET_GUID: &str = "pet:guid";
pub const PET_NUMBER: &str = "pet:number";

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Target {
    /// The pet or charm named by the last pet bar the Character received.
    Pet,
    Character,
    NamedCharacter(String),
    Fixture(String),
    /// A patch-pinned world spawn, including when its event is inactive.
    Spawn {
        entry: u32,
        guid: u32,
        gameobject: bool,
    },
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Checkpoint {
    #[serde(default)]
    pub expect: Vec<Expectation>,
    pub window_ms: u64,
    /// The request has no reply: the runner follows it with a `CMSG_NAME_QUERY` barrier for the
    /// Character, whose reply must be the only packet in the checkpoint.
    #[serde(default)]
    pub silent: bool,
    #[serde(default)]
    pub replies: Vec<u16>,
    #[serde(default)]
    pub broadcasts: Vec<Broadcast>,
    #[serde(default)]
    pub characters: Vec<CharacterCheckpoint>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CharacterCheckpoint {
    pub character: String,
    #[serde(default)]
    pub replies: Vec<u16>,
    #[serde(default)]
    pub broadcasts: Vec<Broadcast>,
    #[serde(default)]
    pub expect: Vec<Expectation>,
    #[serde(default)]
    pub creates: Vec<String>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Expectation {
    #[serde(default)]
    pub values_only: bool,
    pub opcode: u16,
    pub path: Vec<String>,
    pub value: crate::trace::RecordedField,
    pub count: usize,
}

impl Expectation {
    fn validate(&self) -> Result<()> {
        self.value.validate(0)?;
        ensure!(
            self.count > 0
                && self.count <= 4096
                && !self.path.is_empty()
                && self.path.iter().all(|part| identifier(part)),
            "invalid checkpoint assertion"
        );
        ensure!(
            !self.values_only
                || (self.opcode == 169
                    && self.path.len() == 4
                    && self.path[0] == "objects"
                    && self.path[1].parse::<usize>().is_ok()
                    && self.path[2] == "values"),
            "values_only assertion needs an object VALUES field"
        );
        Ok(())
    }
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Broadcast {
    pub opcode: u16,
    pub stream: String,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    content = "id",
    rename_all = "snake_case",
    deny_unknown_fields
)]
pub enum Stream {
    Opening,
    Reply(String),
    Broadcast(String),
    Unexpected,
    Malformed,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Observation {
    pub character: Option<String>,
    pub received_after_ms: Option<u64>,
    pub checkpoint: String,
    pub stream: Stream,
    pub packet: Packet,
}

/// The key under which the runner hands `encode_with` the last duel flag the acting Character saw.
pub const DUEL_FLAG: &str = "duel_flag";

fn cstrings(values: &[&str]) -> Vec<u8> {
    values
        .iter()
        .flat_map(|value| value.bytes().chain([0]))
        .collect()
}

pub fn identifier(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 96
        && value
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
}

impl Scenario {
    pub fn parse(text: &str) -> Result<Self> {
        let scenario: Self = toml::from_str(text).context("scenario TOML")?;
        scenario.validate()?;
        Ok(scenario)
    }

    pub fn validate(&self) -> Result<()> {
        if let Some(rolls) = &self.rolls {
            rolls.validate()?;
        }
        if let Some(rolls) = &self.spell_rolls {
            rolls.validate()?;
            ensure!(self.rolls.is_none(), "one roll context per scenario");
        }
        ensure!(
            matches!(self.schema_version, 3 | 4),
            "unsupported scenario schema"
        );
        if self.schema_version == 4 {
            ensure!(
                self.acknowledge_movement.is_none(),
                "only schema 3 acknowledges movement changes"
            );
            return self.validate_multi();
        }
        if let Some(stand) = &self.acknowledge_movement {
            ensure!(
                stand.is_finite() && stand.transport.is_none() && !stand.falling,
                "an acknowledging Character stands still"
            );
        }
        ensure!(
            self.characters.is_empty(),
            "schema 3 has no named Characters"
        );
        ensure!(
            !self
                .rules
                .character_scope
                .as_ref()
                .is_some_and(|scope| scope.all_characters || scope.creates_only),
            "schema 3 scope cannot name multiple Characters"
        );
        ensure!(
            self.rule_characters().next().is_none(),
            "schema 3 rules cannot name a Character"
        );
        ensure!(
            identifier(&self.id) && identifier(&self.behavior),
            "invalid scenario or Behavior id"
        );
        ensure!(
            !self.fixtures.is_empty()
                && self.fixtures.len() <= 256
                && self
                    .fixtures
                    .iter()
                    .filter(|f| matches!(f, FixtureVerb::Character { .. }))
                    .count()
                    == 1,
            "exactly one Character fixture is required"
        );
        self.rules.validate()?;
        ensure!(
            (1..=30_000).contains(&self.opening.window_ms),
            "opening window must be 1 through 30000 ms"
        );
        ensure!(
            self.opening.fixture_creates.is_empty(),
            "schema 3 has no opening fixture CREATE checks"
        );
        let (fixture_ids, nodes) = validate_fixtures(&self.fixtures)?;
        ensure!(
            !self
                .fixtures
                .iter()
                .any(|fixture| matches!(fixture, FixtureVerb::Party { .. })),
            "schema 3 has no Characters to form a party with"
        );
        ensure!(
            !self.steps.is_empty() && self.steps.len() <= 256,
            "scenario needs 1 through 256 steps"
        );
        let mut ids = BTreeSet::new();
        for step in &self.steps {
            ensure!(
                step.character.is_none() && step.action.is_none() && step.events.is_empty(),
                "schema 3 step must send a packet"
            );
            let send = step.send.as_ref().context("step needs a packet")?;
            ensure!(
                step.checkpoint.characters.is_empty(),
                "schema 3 checkpoint has no named Characters"
            );
            ensure!(
                identifier(&step.id) && step.id != "opening" && ids.insert(&step.id),
                "invalid or duplicate step id"
            );
            let checkpoint = &step.checkpoint;
            ensure!(
                (1..=180_000).contains(&checkpoint.window_ms),
                "checkpoint window must be 1 through 180000 ms"
            );
            ensure!(
                checkpoint.replies.len() <= 256,
                "checkpoint needs bounded replies"
            );
            if let Some(Target::Fixture(id)) = send.target() {
                ensure!(
                    fixture_ids.contains(id),
                    "request names an unknown creature fixture"
                );
            }
            ensure!(
                !matches!(send.target(), Some(Target::NamedCharacter(_))),
                "schema 3 cannot target a named Character"
            );
            ensure!(
                !matches!(
                    send,
                    ClientPacket::LootRoll { .. } | ClientPacket::LootMasterGive { .. }
                ),
                "group loot requests need named Characters"
            );
            if let ClientPacket::ActivateTaxi {
                source,
                destination,
                ..
            } = send
            {
                ensure!(
                    source != destination && nodes.contains(source) && nodes.contains(destination),
                    "taxi endpoints must be distinct known-node fixtures"
                );
            }
            send.validate_route(&nodes)?;
            send.validate_items(&self.fixtures)?;
            send.validate_gameobject_target(&self.fixtures)?;
            send.validate_text()?;
            send.validate_unhandled()?;
            send.validate_movement()?;
            send.validate_pet()?;
            ensure!(
                !checkpoint.silent || send.may_be_silent(),
                "a silent checkpoint needs a request that is ordered with the barrier"
            );
            ensure!(
                checkpoint.silent || !matches!(send, ClientPacket::Unhandled { .. }),
                "an unhandled request needs a silent checkpoint"
            );
            let expected = send.reply_opcode();
            if checkpoint.silent {
                ensure!(
                    checkpoint.replies == [SILENCE_BARRIER_REPLY]
                        && checkpoint.broadcasts.is_empty()
                        && checkpoint.expect.is_empty(),
                    "a silent checkpoint declares only the barrier reply"
                );
            } else if let Some(expected) = expected {
                ensure!(
                    checkpoint.replies.contains(&expected),
                    "checkpoint omits its request's reply opcode"
                );
            } else {
                ensure!(
                    !checkpoint.expect.is_empty()
                        || send.may_go_unanswered()
                        || send.replies_vary()
                        || empty_checkpoint(send, &checkpoint.replies, &checkpoint.broadcasts)
                        // An invalid name is refused with a reply that has no fields.
                        || (matches!(send, ClientPacket::PetRename { .. })
                            && !checkpoint.replies.is_empty()),
                    "request without a success reply needs a checkpoint assertion"
                );
            }
            if empty_checkpoint(send, &checkpoint.replies, &checkpoint.broadcasts) {
                validate_empty_checkpoint(&self.rules, &step.id, checkpoint.window_ms)?;
            }
            ensure!(
                checkpoint.expect.len() <= 256,
                "too many checkpoint assertions"
            );
            for assertion in &checkpoint.expect {
                assertion.validate()?;
                ensure!(
                    checkpoint.stream(&step.id, assertion.opcode) != Stream::Unexpected,
                    "assertion opcode must be declared"
                );
            }
            let mut opcodes = BTreeSet::new();
            for broadcast in &checkpoint.broadcasts {
                ensure!(identifier(&broadcast.stream), "invalid broadcast stream id");
                ensure!(
                    !checkpoint.replies.contains(&broadcast.opcode)
                        && opcodes.insert(broadcast.opcode),
                    "ambiguous broadcast opcode"
                );
            }
        }
        for rule in &self.rules.unexpected_packets {
            let step = self
                .steps
                .iter()
                .find(|step| step.id == rule.checkpoint)
                .context("unexpected packet rule names an unknown checkpoint")?;
            ensure!(
                step.checkpoint.stream(&step.id, rule.opcode) == Stream::Unexpected,
                "unexpected packet rule cannot excuse a declared reply or broadcast"
            );
            ensure!(
                !step.checkpoint.silent,
                "a silent checkpoint excuses no packet"
            );
        }
        Ok(())
    }

    fn validate_multi(&self) -> Result<()> {
        ensure!(
            identifier(&self.id) && identifier(&self.behavior),
            "invalid scenario or Behavior id"
        );
        ensure!(
            self.fixtures.is_empty(),
            "schema 4 uses named Character fixtures"
        );
        ensure!(
            (1..=16).contains(&self.characters.len()),
            "schema 4 needs 1 through 16 Characters"
        );
        ensure!(
            (1..=30_000).contains(&self.opening.window_ms),
            "invalid opening window"
        );
        self.rules.validate()?;
        if let Some(scope) = &self.rules.character_scope {
            ensure!(
                (!scope.creates_only && scope.exclude_self_for.is_empty()) || scope.all_characters,
                "peer scope needs all Characters"
            );
        }
        let mut ids = BTreeSet::new();
        for character in &self.characters {
            ensure!(
                identifier(&character.id) && ids.insert(character.id.clone()),
                "invalid or duplicate Character id"
            );
            let FixtureVerb::Character { name, .. } = character
                .fixtures
                .first()
                .context("Character fixture is required")?
            else {
                anyhow::bail!("named Character must start with a Character fixture")
            };
            ensure!(self.characters.iter().filter(|c| matches!(c.fixtures.first(), Some(FixtureVerb::Character { name: other, .. }) if other == name)).count() == 1, "duplicate Character name");
            validate_fixtures(&character.fixtures)?;
        }
        let mut grouped = BTreeSet::new();
        for (index, character) in self.characters.iter().enumerate() {
            for fixture in &character.fixtures {
                let FixtureVerb::Party { members, .. } = fixture else {
                    continue;
                };
                ensure!(
                    grouped.insert(&character.id)
                        && members.iter().all(|member| {
                            grouped.insert(member)
                                && self.characters[..index].iter().any(|earlier| {
                                    earlier.id == *member && earlier.initially_connected
                                })
                        }),
                    "a party names earlier, connected Characters, each in one party"
                );
            }
        }
        let mut opening_creates = BTreeSet::new();
        for create in &self.opening.fixture_creates {
            ensure!(
                opening_creates.insert((&create.recipient, &create.actor, &create.fixture)),
                "duplicate opening fixture CREATE"
            );
            let recipient = self
                .characters
                .iter()
                .position(|character| character.id == create.recipient)
                .context("opening CREATE recipient")?;
            let actor = self
                .characters
                .iter()
                .position(|character| character.id == create.actor)
                .context("opening CREATE actor")?;
            ensure!(
                recipient < actor && self.characters[recipient].initially_connected,
                "opening fixture CREATE needs a viewer connected before fixture setup"
            );
            ensure!(self.characters[actor].fixtures.iter().any(|fixture| matches!(fixture, FixtureVerb::Creature { id, .. } if *id == create.fixture)), "opening CREATE names an unknown creature fixture");
        }
        ensure!(
            self.rule_characters().all(|id| ids.contains(id)),
            "rule names an unknown Character"
        );
        ensure!(
            !self.steps.is_empty() && self.steps.len() <= 256,
            "scenario needs 1 through 256 steps"
        );
        let mut step_ids = BTreeSet::new();
        let mut connected: BTreeMap<_, _> = self
            .characters
            .iter()
            .map(|character| (character.id.as_str(), character.initially_connected))
            .collect();
        let mut positions: BTreeMap<_, _> = self
            .characters
            .iter()
            .map(|character| {
                let FixtureVerb::Character { at, .. } = &character.fixtures[0] else {
                    unreachable!()
                };
                (character.id.as_str(), at.clone())
            })
            .collect();
        ensure!(
            connected.values().any(|state| *state),
            "opening needs a connected Character"
        );
        for step in &self.steps {
            ensure!(
                identifier(&step.id) && step.id != "opening" && step_ids.insert(&step.id),
                "invalid or duplicate step id"
            );
            let actor = step
                .character
                .as_deref()
                .context("step needs a Character")?;
            ensure!(ids.contains(actor), "step names an unknown Character");
            ensure!(
                step.send.is_some() != step.action.is_some(),
                "step needs one packet or action"
            );
            let active = *connected.get(actor).unwrap();
            match &step.action {
                Some(SessionAction::Connect) => {
                    ensure!(!active, "connect requires a disconnected Character")
                }
                Some(SessionAction::Disconnect | SessionAction::Reconnect)
                | Some(SessionAction::Walk { .. })
                | None => ensure!(active, "step actor is disconnected"),
            }
            if matches!(step.action.as_ref(), Some(SessionAction::Connect)) {
                connected.insert(actor, true);
            }
            if matches!(step.action.as_ref(), Some(SessionAction::Disconnect)) {
                connected.insert(actor, false);
            }
            ensure!(
                step.events.is_empty() || step.send.is_some(),
                "timed events require a packet step"
            );
            ensure!(
                step.events.len() <= 16,
                "checkpoint has too many timed events"
            );
            let mut previous_event = 0;
            for event in &step.events {
                ensure!(
                    ids.contains(&event.character)
                        && event.after_ms > previous_event
                        && event.after_ms < step.checkpoint.window_ms,
                    "timed events need known Characters and increasing times inside the checkpoint"
                );
                previous_event = event.after_ms;
                let connected_now = *connected.get(event.character.as_str()).unwrap();
                match event.action {
                    SessionAction::Connect => {
                        ensure!(
                            !connected_now,
                            "timed connect needs a disconnected Character"
                        );
                        connected.insert(event.character.as_str(), true);
                    }
                    SessionAction::Reconnect => {
                        ensure!(connected_now, "timed reconnect needs a connected Character");
                    }
                    _ => anyhow::bail!("timed events support connect and reconnect"),
                }
            }
            ensure!(
                connected.values().any(|state| *state),
                "checkpoint needs a connected Character"
            );
            ensure!(
                (1..=180_000).contains(&step.checkpoint.window_ms),
                "invalid checkpoint window"
            );
            ensure!(
                step.checkpoint.replies.is_empty()
                    && step.checkpoint.broadcasts.is_empty()
                    && step.checkpoint.expect.is_empty()
                    && !step.checkpoint.silent,
                "schema 4 uses per-Character checkpoints"
            );
            ensure!(
                step.checkpoint.characters.len() == self.characters.len(),
                "checkpoint must declare every Character"
            );
            let mut observed = BTreeSet::new();
            for capture in &step.checkpoint.characters {
                ensure!(
                    ids.contains(capture.character.as_str()) && observed.insert(&capture.character),
                    "invalid or duplicate checkpoint Character"
                );
                ensure!(
                    capture.replies.len() <= 256
                        && capture.broadcasts.len() <= 256
                        && capture.expect.len() <= 256
                        && capture.creates.len() <= 16,
                    "checkpoint declaration exceeds bounds"
                );
                let mut creates = BTreeSet::new();
                ensure!(
                    capture
                        .creates
                        .iter()
                        .all(|id| ids.contains(id.as_str()) && creates.insert(id)),
                    "invalid or duplicate create target"
                );
                ensure!(
                    capture.creates.is_empty()
                        || capture
                            .broadcasts
                            .iter()
                            .any(|broadcast| broadcast.opcode == 0x00a9),
                    "create assertion needs an object update stream"
                );
                let mut opcodes = BTreeSet::new();
                for broadcast in &capture.broadcasts {
                    ensure!(
                        identifier(&broadcast.stream)
                            && !capture.replies.contains(&broadcast.opcode)
                            && opcodes.insert(broadcast.opcode),
                        "ambiguous broadcast opcode"
                    );
                }
                for assertion in &capture.expect {
                    assertion.validate()?;
                    ensure!(
                        capture.stream(&step.id, assertion.opcode) != Stream::Unexpected,
                        "assertion opcode must be declared"
                    );
                }
            }
            if let Some(send) = &step.send {
                ensure!(
                    !matches!(send, ClientPacket::Unhandled { .. }),
                    "an unhandled request needs a schema 3 silent checkpoint"
                );
                ensure!(
                    !send.needs_pet(),
                    "only a schema 3 scenario can address its pet"
                );
                if let Some(Target::NamedCharacter(id)) = send.target() {
                    ensure!(ids.contains(id), "request names an unknown Character");
                }
                if let ClientPacket::LootMasterGive { player, .. } = send {
                    ensure!(
                        match player {
                            Target::Character => true,
                            Target::NamedCharacter(id) => ids.contains(id),
                            Target::Fixture(_) | Target::Pet | Target::Spawn { .. } => false,
                        },
                        "master loot goes to a known Character"
                    );
                }
                if let Some(Target::Fixture(id)) = send.target() {
                    ensure!(
                        self.characters
                            .iter()
                            .find(|c| c.id == actor)
                            .unwrap()
                            .fixtures
                            .iter()
                            .any(|f| matches!(
                                f,
                                FixtureVerb::Creature { id: own, .. }
                                    | FixtureVerb::CreatureCorpse { id: own, .. }
                                    | FixtureVerb::Gameobject { id: own, .. }
                                    if own == id
                            )),
                        "request names an unknown creature fixture"
                    );
                }
                let actor_fixtures = &self
                    .characters
                    .iter()
                    .find(|c| c.id == actor)
                    .context("step actor")?
                    .fixtures;
                send.validate_route(&validate_fixtures(actor_fixtures)?.1)?;
                send.validate_items(actor_fixtures)?;
                send.validate_movement()?;
                send.validate_gameobject_target(actor_fixtures)?;
                send.validate_text()?;
                if let Some(reply) = send.reply_opcode() {
                    ensure!(
                        step.checkpoint
                            .for_character(actor)
                            .unwrap()
                            .replies
                            .contains(&reply),
                        "actor checkpoint omits request reply"
                    );
                } else {
                    let capture = step.checkpoint.for_character(actor).unwrap();
                    ensure!(
                        !capture.expect.is_empty()
                            || send.may_go_unanswered()
                            || matches!(
                                send,
                                ClientPacket::GuildInfoText { .. } | ClientPacket::PetitionDecline
                            )
                            || send.replies_vary()
                            || (send.answers_only_others()
                                && step
                                    .checkpoint
                                    .characters
                                    .iter()
                                    .any(|other| !other.expect.is_empty()))
                            || empty_checkpoint(send, &capture.replies, &capture.broadcasts),
                        "request without a success reply needs a checkpoint assertion"
                    );
                    if empty_checkpoint(send, &capture.replies, &capture.broadcasts) {
                        validate_empty_checkpoint(
                            &self.rules,
                            &step.id,
                            step.checkpoint.window_ms,
                        )?;
                    }
                }
                if let ClientPacket::ActivateTaxi {
                    source,
                    destination,
                    ..
                } = send
                {
                    let fixtures = &self
                        .characters
                        .iter()
                        .find(|character| character.id == actor)
                        .unwrap()
                        .fixtures;
                    let (_, nodes) = validate_fixtures(fixtures)?;
                    ensure!(
                        source != destination
                            && nodes.contains(source)
                            && nodes.contains(destination),
                        "taxi endpoints must be distinct known-node fixtures"
                    );
                }
            }
            if let Some(SessionAction::Walk { to, speed }) = &step.action {
                ensure!(
                    [to.x, to.y, to.z, to.orientation, *speed]
                        .iter()
                        .all(|v| v.is_finite())
                        && (0.1..=7.0).contains(speed),
                    "invalid walk"
                );
                let from = positions.get(actor).unwrap();
                ensure!(from.map == to.map, "walk cannot change maps");
                let distance =
                    ((to.x - from.x).powi(2) + (to.y - from.y).powi(2) + (to.z - from.z).powi(2))
                        .sqrt();
                ensure!(
                    distance > 0.0
                        && (distance / speed * 1000.0).ceil() < step.checkpoint.window_ms as f32,
                    "walk exceeds checkpoint window"
                );
                positions.insert(actor, to.clone());
            }
        }
        for rule in &self.rules.unexpected_packets {
            let step = self
                .steps
                .iter()
                .find(|s| s.id == rule.checkpoint)
                .context("unexpected packet rule names an unknown checkpoint")?;
            ensure!(
                rule.character
                    .as_ref()
                    .map_or(true, |id| ids.contains(id.as_str())),
                "unexpected packet rule names an unknown Character"
            );
            ensure!(
                step.checkpoint.characters.iter().any(|capture| rule
                    .character
                    .as_ref()
                    .map_or(true, |id| *id == capture.character)
                    && capture.stream(&step.id, rule.opcode) == Stream::Unexpected),
                "unexpected packet rule cannot excuse only declared packets"
            );
        }
        Ok(())
    }

    fn rule_characters(&self) -> impl Iterator<Item = &String> {
        self.rules
            .random
            .iter()
            .filter_map(|rule| rule.character.as_ref())
            .chain(
                self.rules
                    .identities
                    .iter()
                    .filter_map(|rule| rule.character.as_ref()),
            )
            .chain(
                self.rules
                    .clocks
                    .iter()
                    .filter_map(|rule| rule.character.as_ref()),
            )
            .chain(
                self.rules
                    .data_fields
                    .iter()
                    .filter_map(|rule| rule.character.as_ref()),
            )
            .chain(
                self.rules
                    .packet_timing
                    .iter()
                    .filter_map(|rule| rule.character.as_ref()),
            )
            .chain(
                self.rules
                    .unexpected_packets
                    .iter()
                    .filter_map(|rule| rule.character.as_ref()),
            )
            .chain(
                self.rules
                    .tolerances
                    .iter()
                    .filter_map(|rule| rule.character.as_ref()),
            )
            .chain(self.rules.character_scope.iter().flat_map(|scope| {
                scope.exclude_self_for.iter().chain(
                    scope
                        .exclude_create_values
                        .iter()
                        .map(|rule| &rule.character),
                )
            }))
    }
}

fn validate_fixtures(fixtures: &[FixtureVerb]) -> Result<(BTreeSet<String>, BTreeSet<u32>)> {
    ensure!(
        !fixtures.is_empty()
            && fixtures.len() <= 256
            && fixtures
                .iter()
                .filter(|f| matches!(f, FixtureVerb::Character { .. }))
                .count()
                == 1,
        "exactly one Character fixture is required"
    );
    let FixtureVerb::Character {
        name,
        race,
        class,
        level,
        at,
    } = &fixtures[0]
    else {
        anyhow::bail!("Character must be the first fixture")
    };
    ensure!(
        (2..=12).contains(&name.len())
            && name.bytes().all(|b| b.is_ascii_alphabetic())
            && name.as_bytes()[0].is_ascii_uppercase()
            && name.as_bytes()[1..].iter().all(u8::is_ascii_lowercase),
        "fixture name must have 2 through 12 letters, with only the first capitalized"
    );
    ensure!(
        matches!(
            race.as_str(),
            "human" | "orc" | "dwarf" | "nightelf" | "undead" | "tauren" | "gnome" | "troll"
        ),
        "invalid Character race"
    );
    ensure!(
        matches!(
            class.as_str(),
            "warrior"
                | "paladin"
                | "hunter"
                | "rogue"
                | "priest"
                | "shaman"
                | "mage"
                | "warlock"
                | "druid"
        ),
        "invalid Character class"
    );
    ensure!(
        (1..=60).contains(level),
        "Character level must be 1 through 60"
    );
    ensure!(
        [at.x, at.y, at.z, at.orientation]
            .iter()
            .all(|v| v.is_finite()),
        "fixture coordinates must be finite"
    );
    let mut fixture_ids = BTreeSet::new();
    let mut nodes = BTreeSet::new();
    let mut money = false;
    let mut pet = false;
    let mut quests = BTreeSet::new();
    let mut spells = BTreeSet::new();
    let mut items = BTreeSet::new();
    let mut binding_ids = BTreeSet::new();
    let mut gameobjects = BTreeSet::new();
    let mut events = BTreeSet::new();
    let mut party = false;
    for fixture in &fixtures[1..] {
        match fixture {
            FixtureVerb::Character { .. } => anyhow::bail!("duplicate Character fixture"),
            FixtureVerb::Spell { spell_id } => {
                ensure!(
                    (1..=65535).contains(spell_id) && spells.insert(*spell_id),
                    "invalid or duplicate spell fixture"
                );
            }
            // vmangos numbers Game Events with 16 bits.
            FixtureVerb::GameEvent { event, .. } => {
                ensure!(
                    (1..=65535).contains(event) && events.insert(*event),
                    "invalid or duplicate game event fixture"
                );
            }
            FixtureVerb::Item { id, entry, count } => {
                ensure!(
                    identifier(id) && binding_ids.insert(id.clone()),
                    "invalid or duplicate fixture id"
                );
                ensure!(
                    *entry != 0 && (1..=255).contains(count) && items.insert(*entry),
                    "invalid or duplicate item fixture"
                );
            }
            FixtureVerb::Quest { entry, .. } => {
                ensure!(
                    *entry != 0 && quests.insert(*entry) && quests.len() <= 20,
                    "invalid, duplicate or overflowing quest fixture"
                );
            }
            FixtureVerb::Money { copper } => {
                ensure!(
                    !money && *copper <= 0x7fff_ffff,
                    "duplicate or overflowing money fixture"
                );
                money = true;
            }
            FixtureVerb::Party {
                members,
                loot_method,
                loot_threshold,
            } => {
                ensure!(
                    !party && (1..=4).contains(&members.len()),
                    "one party fixture names 1 through 4 members"
                );
                ensure!(
                    loot_method.map_or(true, |method| method <= 4)
                        && loot_threshold.map_or(true, |threshold| threshold <= 6),
                    "invalid party loot rule"
                );
                party = true;
            }
            FixtureVerb::Pet { entry } => {
                ensure!(
                    !pet && *entry != 0 && class == "hunter",
                    "a pet fixture needs one Hunter and a nonzero entry"
                );
                pet = true;
            }
            FixtureVerb::KnownFlightNode { node_id } => {
                ensure!(
                    (1..=256).contains(node_id) && nodes.insert(*node_id),
                    "invalid or duplicate flight node"
                );
            }
            FixtureVerb::Creature { id, entry, offset }
            | FixtureVerb::CreatureCorpse { id, entry, offset } => {
                ensure!(
                    identifier(id)
                        && binding_ids.insert(id.clone())
                        && fixture_ids.insert(id.clone()),
                    "invalid or duplicate creature fixture id"
                );
                ensure!(
                    *entry != 0 && offset.is_finite() && offset.abs() <= 100.0,
                    "invalid creature fixture"
                );
            }
            // Comparison binds a gameobject by its entry in the opening, so entries are unique.
            FixtureVerb::Gameobject { id, entry, offset } => {
                ensure!(
                    identifier(id)
                        && binding_ids.insert(id.clone())
                        && fixture_ids.insert(id.clone()),
                    "invalid or duplicate gameobject fixture id"
                );
                ensure!(
                    *entry != 0
                        && gameobjects.insert(*entry)
                        && offset.is_finite()
                        && offset.abs() <= 100.0,
                    "invalid or duplicate gameobject fixture"
                );
            }
        }
    }
    Ok((fixture_ids, nodes))
}

/// A request whose checkpoint declares no packet: vmangos refuses it without a reply, or stores a
/// preference and answers nothing. Any packet in its window is then an unexpected difference.
fn empty_checkpoint(send: &ClientPacket, replies: &[u16], broadcasts: &[Broadcast]) -> bool {
    matches!(
        send,
        ClientPacket::GameobjUse { .. }
            | ClientPacket::NextCinematicCamera
            | ClientPacket::CompleteCinematic
            | ClientPacket::AreaTrigger { .. }
            | ClientPacket::ZoneUpdate { .. }
            | ClientPacket::BinderActivate { .. }
            | ClientPacket::LearnTalent { .. }
            | ClientPacket::SetFactionAtWar { .. }
            | ClientPacket::SetFactionInactive { .. }
            | ClientPacket::TutorialFlag { .. }
            | ClientPacket::TutorialReset
            | ClientPacket::UpdateAccountData { .. }
            | ClientPacket::InspectHonorStats { .. }
            | ClientPacket::BattlefieldStatus
            | ClientPacket::PvpLogData
            | ClientPacket::BattlegroundPlayerPositions
    ) && replies.is_empty()
        && broadcasts.is_empty()
}

/// An empty checkpoint proves its silence only when nothing excuses a packet in its window and
/// the window spans several vmangos map ticks.
fn validate_empty_checkpoint(rules: &EquivalenceRules, step: &str, window_ms: u64) -> Result<()> {
    ensure!(
        window_ms >= 1000,
        "a request with an empty checkpoint needs a window of at least 1000 ms"
    );
    ensure!(
        !rules
            .unexpected_packets
            .iter()
            .any(|rule| rule.checkpoint == step),
        "a request with an empty checkpoint cannot excuse unexpected packets"
    );
    Ok(())
}

impl ClientPacket {
    /// An express route has at least two nodes, each a known-node fixture.
    fn validate_route(&self, known: &BTreeSet<u32>) -> Result<()> {
        if let Self::ActivateTaxiExpress { nodes, .. } = self {
            ensure!(
                (2..=16).contains(&nodes.len()) && nodes.iter().all(|node| known.contains(node)),
                "taxi route must name known-node fixtures"
            );
        }
        Ok(())
    }

    /// A gameobject use, a mailbox request and a meeting stone join name a gameobject fixture,
    /// and no other request does.
    fn validate_spawn(&self, entry: u32, guid: u32) -> Result<()> {
        ensure!(
            matches!(self, Self::QuestgiverStatus { .. })
                && (1..=0xffffff).contains(&entry)
                && (1..=0xffffff).contains(&guid),
            "spawn targets require a status query and nonzero 24-bit entry and GUID"
        );
        Ok(())
    }

    fn validate_gameobject_target(&self, fixtures: &[FixtureVerb]) -> Result<()> {
        let gameobject = |id: &str| {
            fixtures
                .iter()
                .any(|f| matches!(f, FixtureVerb::Gameobject { id: own, .. } if own == id))
        };
        let names_gameobject = matches!(
            self,
            Self::GameobjUse { .. }
                | Self::SendMail { .. }
                | Self::GetMailList { .. }
                | Self::MailMarkAsRead { .. }
                | Self::MailDelete { .. }
                | Self::MailReturnToSender { .. }
                | Self::MailTakeMoney { .. }
                | Self::MailTakeItem { .. }
                | Self::MailCreateTextItem { .. }
                | Self::MeetingStoneJoin { .. }
        );
        match self.target() {
            Some(Target::Spawn { entry, guid, .. }) => self.validate_spawn(*entry, *guid)?,
            Some(Target::Fixture(id)) if names_gameobject => ensure!(
                gameobject(id),
                "request names an unknown gameobject fixture"
            ),
            // A mail request naming something else is the Refusal for a missing mailbox.
            Some(Target::Character) if matches!(self, Self::GetMailList { .. }) => (),
            _ if names_gameobject => {
                anyhow::bail!("this request must target a gameobject fixture")
            }
            Some(Target::Fixture(id)) => ensure!(
                !gameobject(id),
                "this request cannot target a gameobject fixture"
            ),
            _ => (),
        }
        Ok(())
    }
}

fn handle(fixtures: &BTreeMap<String, u64>, name: &str) -> Result<u64> {
    fixtures
        .get(name)
        .copied()
        .with_context(|| format!("no earlier reply named the {name}"))
}

/// `SMSG_NAME_QUERY_RESPONSE`, the reply to the silence barrier.
pub const SILENCE_BARRIER_REPLY: u16 = 0x0051;

impl ClientPacket {
    /// The barrier that follows a silent request: a name query for the acting Character.
    pub fn silence_barrier(character_guid: u64) -> (u32, Vec<u8>) {
        (0x0050, character_guid.to_le_bytes().to_vec())
    }

    /// The requests that may take a silent checkpoint. The Reference Server must finish them
    /// before it reads the barrier, or the barrier reply could overtake an answer to them.
    ///
    /// vmangos d9173eca3 queues the barrier, `CMSG_NAME_QUERY`, as `PACKET_PROCESS_MAP`
    /// (`Opcodes.cpp:161`) and drains each queue in arrival order (`WorldSession.cpp:331,
    /// 548-552`, `LockedQueue.h:82-95`).
    ///
    /// - An `unhandled` request is discarded before it reaches a queue.
    /// - `CMSG_GOSSIP_HELLO` and `CMSG_GOSSIP_SELECT_OPTION` are `PACKET_PROCESS_MAP` too
    ///   (`Opcodes.cpp:464-465`).
    /// - Questgiver status is map-queued (Opcodes.cpp:471). A missing spawn returns
    ///   immediately without a reply in HandleQuestgiverStatusQueryOpcode.
    /// - `CMSG_STANDSTATECHANGE` is `PACKET_PROCESS_MAP` (`Opcodes.cpp:338`), and a refused state
    ///   returns before it touches the Character.
    /// - `CMSG_BUG` is `STATUS_NEVER` and `PACKET_PROCESS_MAP` (`Opcodes.cpp:543`): the session
    ///   drops it unhandled.
    /// - `CMSG_PET_SET_ACTION` (`Opcodes.cpp:455`) and `CMSG_UNLEARN_SKILL` (`Opcodes.cpp:605`)
    ///   are `PACKET_PROCESS_MAP`. A pet bar change never answers; a refused unlearn only reports
    ///   to Game Masters. An accepted unlearn changes fields, so it takes assertions instead.
    /// - `CMSG_PET_RENAME` (`Opcodes.cpp:458`) is map-queued, and its refusal of a pet already
    ///   renamed returns before it writes anything.
    ///
    /// `CMSG_NPC_TEXT_QUERY` is not here: it is `PACKET_PROCESS_DB_QUERY` (`Opcodes.cpp:468`),
    /// another queue, so the barrier reply proves nothing about it. The queue alone is not enough:
    /// `CMSG_GAMEOBJ_USE` is map-queued too, but vmangos sends its object changes at the end of the
    /// map tick, after the barrier reply, so a request belongs here only if its refused path sends
    /// nothing later.
    fn may_be_silent(&self) -> bool {
        matches!(
            self,
            Self::Unhandled { .. }
                | Self::QuestgiverStatus {
                    target: Target::Spawn { .. }
                }
                | Self::Bug { .. }
                | Self::GossipHello { .. }
                | Self::GossipSelectOption { .. }
                | Self::StandStateChange { .. }
                | Self::PetSetAction { .. }
                | Self::PetRename { .. }
                | Self::UnlearnSkill { .. }
        )
    }

    /// These requests answer with different packets, or with none, so no one reply stands for
    /// success. The checkpoint's exact reply list and its broadcasts are the assertion.
    fn replies_vary(&self) -> bool {
        matches!(
            self,
            Self::AddFriend { .. }
                | Self::AddIgnore { .. }
                | Self::MessageChat { .. }
                | Self::ChannelList { .. }
                | Self::Emote { .. }
                | Self::TextEmote { .. }
                | Self::Inspect { .. }
                | Self::DuelAccepted
                | Self::DuelCancelled
                | Self::ChatIgnored { .. }
                | Self::InitiateTrade { .. }
                | Self::BeginTrade
                | Self::BusyTrade
                | Self::AcceptTrade
                | Self::UnacceptTrade
                | Self::CancelTrade
                | Self::SetTradeItem { .. }
                | Self::ClearTradeItem { .. }
                | Self::SetTradeGold { .. }
                | Self::GetMailList { .. }
                | Self::MailMarkAsRead { .. }
                | Self::GroupRaidConvert
                | Self::GroupChangeSubGroup { .. }
                | Self::GroupSwapSubGroup { .. }
                | Self::GroupAssistantLeader { .. }
                | Self::RaidTargetUpdate { .. }
                | Self::RaidReadyCheck { .. }
                | Self::MeetingStoneJoin { .. }
                | Self::MeetingStoneLeave
                | Self::MeetingStoneInfo
                | Self::InspectHonorStats { .. }
                | Self::BattlemasterHello { .. }
                | Self::BattlemasterJoin { .. }
                | Self::BattlefieldStatus
                | Self::LeaveBattlefield { .. }
                | Self::PvpLogData
                | Self::BattlegroundPlayerPositions
                | Self::WorldportAck
        )
    }

    /// Request strings are short single-line text without NUL, so every body stays small.
    fn validate_text(&self) -> Result<()> {
        let text = |value: &str| -> Result<()> {
            ensure!(
                !value.is_empty() && value.len() <= 64 && !value.contains(['\0', '\n']),
                "request text needs 1 through 64 bytes on one line"
            );
            Ok(())
        };
        match self {
            Self::Who { name } | Self::AddFriend { name } | Self::AddIgnore { name } => text(name)?,
            Self::MessageChat {
                chat_type,
                to,
                message,
                ..
            } => {
                // SAY, YELL, WHISPER, EMOTE and CHANNEL.
                ensure!(
                    matches!(chat_type, 0 | 5 | 6 | 8 | 14),
                    "unsupported chat type"
                );
                ensure!(
                    to.is_some() == matches!(chat_type, 6 | 14),
                    "only a whisper or channel line names a recipient"
                );
                if let Some(to) = to {
                    text(to)?;
                }
                text(message)?;
                ensure!(
                    !message.starts_with(['.', '!']),
                    "chat text cannot be a server command"
                );
            }
            Self::JoinChannel { channel, password } => {
                text(channel)?;
                if !password.is_empty() {
                    text(password)?;
                }
            }
            Self::LeaveChannel { channel }
            | Self::ChannelList { channel }
            | Self::ChannelOwner { channel }
            | Self::ChannelAnnouncements { channel } => text(channel)?,
            Self::ChannelPassword { channel, password } => {
                text(channel)?;
                text(password)?;
            }
            Self::ChannelSetOwner { channel, name }
            | Self::ChannelInvite { channel, name }
            | Self::ChannelKick { channel, name } => {
                text(channel)?;
                text(name)?;
            }
            Self::TeleportToUnit { name }
            | Self::GroupInvite { name }
            | Self::GroupUninvite { name }
            | Self::GuildInvite { name }
            | Self::GuildPromote { name }
            | Self::GuildDemote { name }
            | Self::GuildRemove { name }
            | Self::GuildLeader { name }
            | Self::GuildRank { name, .. }
            | Self::GuildAddRank { name }
            | Self::PetitionBuy { name, .. }
            | Self::PetitionRename { name }
            | Self::PetRename { name }
            | Self::CharCreate { name, .. }
            | Self::CharRename { name, .. } => text(name)?,
            // Account data is a client settings file: several lines, and empty clears it.
            Self::UpdateAccountData { text: value, .. } => ensure!(
                value.len() <= 4096 && !value.contains('\0'),
                "account data needs at most 4096 bytes and no NUL"
            ),
            Self::GuildMotd { text: value }
            | Self::GuildInfoText { text: value }
            | Self::GmTicketCreate { text: value, .. }
            | Self::GmTicketUpdateText { text: value, .. } => text(value)?,
            Self::AuctionListItems { name, .. } | Self::GroupChangeSubGroup { name, .. } => {
                text(name)?
            }
            Self::GroupSwapSubGroup { name, other } => {
                text(name)?;
                text(other)?;
            }
            Self::SendMail {
                receiver,
                subject,
                body,
                ..
            } => {
                text(receiver)?;
                text(subject)?;
                if !body.is_empty() {
                    text(body)?;
                }
            }
            Self::Bug {
                content, category, ..
            } => {
                text(content)?;
                text(category)?;
            }
            Self::GuildSetPublicNote { name, note } | Self::GuildSetOfficerNote { name, note } => {
                text(name)?;
                text(note)?;
            }
            _ => (),
        }
        Ok(())
    }

    /// Whether the request is built from the Character's pet bar.
    fn needs_pet(&self) -> bool {
        matches!(
            self,
            Self::UnstablePet { .. }
                | Self::PetAction { .. }
                | Self::PetSetAction { .. }
                | Self::PetAbandon
                | Self::PetRename { .. }
                | Self::PetNameQuery
        ) || matches!(self.target(), Some(Target::Pet))
    }

    fn validate_pet(&self) -> Result<()> {
        if let Self::PetSetAction { buttons } = self {
            ensure!(
                (1..=2).contains(&buttons.len()),
                "a pet bar request changes one or two buttons"
            );
        }
        Ok(())
    }

    fn validate_unhandled(&self) -> Result<()> {
        if let Self::Unhandled { name, body } = self {
            ensure!(
                crate::unhandled_requests::opcode(name).is_some(),
                "unhandled request names no build-5875 request the Reference Server discards"
            );
            ensure!(body.len() <= 64, "unhandled request body exceeds 64 bytes");
        }
        Ok(())
    }

    fn validate_items(&self, fixtures: &[FixtureVerb]) -> Result<()> {
        let item = match self {
            Self::SellItem { item, .. } | Self::AuctionSellItem { item, .. } => Some(item),
            Self::UseItem { item_target, .. } => item_target.as_ref(),
            Self::CastSpell {
                target,
                item_target,
                ..
            } => {
                ensure!(
                    target.is_none() || item_target.is_none(),
                    "choose one spell target"
                );
                item_target.as_ref()
            }
            _ => None,
        };
        if let Some(item) = item {
            ensure!(
                fixtures
                    .iter()
                    .any(|fixture| matches!(fixture, FixtureVerb::Item { id, .. } if id == item)),
                "request names an unknown item fixture"
            );
        }
        Ok(())
    }

    fn reply_opcode(&self) -> Option<u16> {
        match self {
            Self::AttackSwing { .. } => Some(0x0143),
            Self::AttackStop => Some(0x0144),
            Self::Ping { .. } => Some(0x01dd),
            Self::NameQuery { .. } => Some(0x0051),
            Self::Who { .. } => Some(0x0063),
            Self::FriendList => Some(0x0067),
            Self::DelFriend { .. } | Self::DelIgnore { .. } => Some(0x0068),
            Self::JoinChannel { .. }
            | Self::LeaveChannel { .. }
            | Self::ChannelPassword { .. }
            | Self::ChannelSetOwner { .. }
            | Self::ChannelOwner { .. }
            | Self::ChannelInvite { .. }
            | Self::ChannelKick { .. }
            | Self::ChannelAnnouncements { .. } => Some(0x0099),
            Self::AddFriend { .. }
            | Self::AddIgnore { .. }
            | Self::MessageChat { .. }
            | Self::ChannelList { .. }
            | Self::Emote { .. }
            | Self::TextEmote { .. }
            | Self::Inspect { .. }
            | Self::DuelAccepted
            | Self::DuelCancelled
            | Self::ChatIgnored { .. } => None,
            Self::SendMail { .. }
            | Self::MailDelete { .. }
            | Self::MailReturnToSender { .. }
            | Self::MailTakeMoney { .. }
            | Self::MailTakeItem { .. }
            | Self::MailCreateTextItem { .. } => Some(0x0239),
            Self::QueryNextMailTime => Some(0x0284),
            Self::ItemTextQuery => Some(0x0244),
            Self::AuctionHello { .. } => Some(0x0255),
            Self::AuctionSellItem { .. }
            | Self::AuctionRemoveItem { .. }
            | Self::AuctionPlaceBid { .. } => Some(0x025b),
            Self::AuctionListItems { .. } => Some(0x025c),
            Self::AuctionListOwnerItems { .. } => Some(0x025d),
            Self::AuctionListBidderItems { .. } => Some(0x0265),
            Self::RequestRaidInfo => Some(0x02cc),
            Self::GmTicketCreate { .. } => Some(0x0206),
            Self::GmTicketUpdateText { .. } => Some(0x0208),
            Self::GmTicketGetTicket => Some(0x0212),
            Self::GmTicketDeleteTicket => Some(0x0218),
            Self::GmTicketSystemStatus => Some(0x021b),
            // Their answers differ or go only to other Characters; the vmangos Refusals are mute.
            Self::InitiateTrade { .. }
            | Self::BeginTrade
            | Self::BusyTrade
            | Self::AcceptTrade
            | Self::UnacceptTrade
            | Self::CancelTrade
            | Self::SetTradeItem { .. }
            | Self::ClearTradeItem { .. }
            | Self::SetTradeGold { .. }
            | Self::GetMailList { .. }
            | Self::MailMarkAsRead { .. }
            | Self::GroupRaidConvert
            | Self::GroupChangeSubGroup { .. }
            | Self::GroupSwapSubGroup { .. }
            | Self::GroupAssistantLeader { .. }
            | Self::RaidTargetUpdate { .. }
            | Self::RaidReadyCheck { .. }
            | Self::MeetingStoneJoin { .. }
            | Self::MeetingStoneLeave
            | Self::MeetingStoneInfo
            | Self::Bug { .. } => None,
            Self::PageTextQuery { .. } => Some(0x005b),
            Self::ItemQuery { .. } => Some(0x0058),
            Self::CreatureQuery { .. } => Some(0x0061),
            Self::GameobjectQuery { .. } => Some(0x005f),
            Self::QueryTime => Some(0x01cf),
            // vmangos answers nothing for an unknown item name, and the item requests answer
            // with their effects or an inventory failure.
            Self::ItemNameQuery { .. }
            | Self::UseItem { .. }
            | Self::ReadItem { .. }
            | Self::AutoequipItem { .. }
            | Self::SwapItem { .. }
            | Self::SwapInvItem { .. }
            | Self::SplitItem { .. }
            | Self::DestroyItem { .. }
            | Self::SetAmmo { .. }
            | Self::SetActionButton { .. }
            | Self::StandStateChange { .. }
            | Self::SetSheathed { .. }
            | Self::ToggleHelm
            | Self::ToggleCloak => None,
            Self::GameobjUse { .. } | Self::NextCinematicCamera | Self::CompleteCinematic => None,
            // Success and Refusal answers differ, or the request has no single reply.
            Self::TogglePvp
            | Self::InspectHonorStats { .. }
            | Self::BattlemasterHello { .. }
            | Self::BattlemasterJoin { .. }
            | Self::BattlefieldStatus
            | Self::LeaveBattlefield { .. }
            | Self::PvpLogData
            | Self::BattlegroundPlayerPositions
            | Self::WorldportAck => None,
            Self::BattlefieldPort { .. } => Some(0x02d4),
            Self::PlayedTime => Some(0x01cd),
            Self::RequestAccountData { .. } => Some(0x020c),
            Self::LogoutRequest => Some(0x004c),
            Self::LogoutCancel => Some(0x004f),
            Self::CharEnum => Some(0x003b),
            Self::CharCreate { .. } => Some(0x003a),
            Self::CharDelete { .. } => Some(0x003c),
            Self::CharRename { .. } => Some(0x02c8),
            Self::SummonResponse { .. } => Some(0x00c7),
            Self::SetSelection { .. }
            | Self::UseSummoningPortal
            | Self::FarSight { .. }
            | Self::AreaTrigger { .. }
            | Self::ZoneUpdate { .. }
            | Self::SetFactionAtWar { .. }
            | Self::SetFactionInactive { .. }
            | Self::SetWatchedFaction { .. }
            | Self::UpdateAccountData { .. }
            | Self::TutorialFlag { .. }
            | Self::TutorialReset
            | Self::SetActionBarToggles { .. }
            | Self::BinderActivate { .. }
            | Self::LearnTalent { .. }
            | Self::TalentWipeConfirm { .. } => None,
            Self::LootMoney => Some(0x0165),
            Self::ForceRunSpeedChangeAck { .. }
            | Self::MountSpecialAnim
            | Self::MoveNotActiveMover { .. }
            | Self::ResetInstances
            | Self::SetActiveMover { .. }
            | Self::MoveHeartbeat { .. }
            | Self::MoveFallLand { .. }
            | Self::RepopRequest
            | Self::ReclaimCorpse { .. }
            | Self::QuestPushResult { .. } => None,
            Self::CorpseQuery => Some(0x0216),
            Self::PushQuestToParty { .. } => Some(0x0276),
            Self::ActivateTaxiExpress { .. } => Some(0x01ae),
            Self::LootRelease { .. } => Some(0x0161),
            Self::Loot { .. }
            | Self::AutostoreLootItem { .. }
            | Self::LootRoll { .. }
            | Self::LootMasterGive { .. } => None,
            Self::Unhandled { .. } => None,
            // The command Refusal is a system chat message.
            Self::TeleportToUnit { .. } => Some(0x0096),
            Self::TaxiNodeStatusQuery { .. } => Some(0x01ab),
            Self::TaxiQueryAvailableNodes { .. } => Some(0x01a9),
            Self::ActivateTaxi { .. } => Some(0x01ae),
            Self::QuestgiverStatus { .. } => Some(0x0183),
            Self::QuestgiverAccept { .. } => Some(0x017e),
            Self::QuestQuery { .. } => Some(0x005d),
            Self::ListInventory { .. }
            | Self::BuyItem { .. }
            | Self::BuyItemInSlot { .. }
            | Self::SellItem { .. }
            | Self::BuybackItem { .. }
            | Self::TrainerList { .. }
            | Self::TrainerBuySpell { .. }
            | Self::QuestgiverComplete { .. }
            | Self::QuestgiverRequestReward { .. }
            | Self::QuestgiverChooseReward { .. }
            | Self::CastSpell { .. }
            | Self::CancelCast { .. }
            | Self::GossipHello { .. }
            | Self::GossipSelectOption { .. }
            | Self::QuestgiverHello { .. }
            | Self::QuestgiverQuery { .. } => None,
            Self::BankerActivate { .. } => Some(0x01b8),
            Self::NpcTextQuery { .. } => Some(0x0180),
            Self::BuyBankSlot { .. } | Self::QuestLogSwap { .. } | Self::QuestLogRemove { .. } => {
                None
            }
            Self::GroupInvite { .. } | Self::GroupDisband => Some(0x007f),
            Self::GroupAccept => Some(0x007d),
            Self::GroupSetLeader { .. } => Some(0x0079),
            Self::LootMethod { .. } => Some(0x007d),
            Self::RequestPartyMemberStats { .. } => Some(0x02f2),
            Self::RandomRoll { .. } => Some(0x01fb),
            Self::GuildAccept => Some(0x0092),
            Self::GuildRoster => Some(0x008a),
            Self::TabardVendorActivate { .. } => Some(0x01f2),
            Self::SaveGuildEmblem { .. } => Some(0x01f1),
            Self::PetitionShowList { .. } => Some(0x01bc),
            Self::PetitionShowSignatures => Some(0x01bf),
            Self::PetitionQuery => Some(0x01c7),
            Self::TurnInPetition => Some(0x01c5),
            // Their success and Refusal answers differ, or only other Characters hear them.
            Self::GroupDecline
            | Self::GroupUninvite { .. }
            | Self::GroupUninviteGuid { .. }
            | Self::MinimapPing { .. }
            | Self::GuildQuery
            | Self::GuildInvite { .. }
            | Self::GuildDecline
            | Self::GuildInfo
            | Self::GuildPromote { .. }
            | Self::GuildDemote { .. }
            | Self::GuildLeave
            | Self::GuildRemove { .. }
            | Self::GuildDisband
            | Self::GuildLeader { .. }
            | Self::GuildMotd { .. }
            | Self::GuildInfoText { .. }
            | Self::GuildRank { .. }
            | Self::GuildAddRank { .. }
            | Self::GuildDelRank
            | Self::GuildSetPublicNote { .. }
            | Self::GuildSetOfficerNote { .. }
            | Self::PetitionBuy { .. }
            | Self::PetitionSign
            | Self::PetitionDecline
            | Self::OfferPetition { .. }
            | Self::PetitionRename { .. } => None,
            Self::ListStabledPets { .. } => Some(0x026f),
            Self::StablePet { .. } | Self::UnstablePet { .. } | Self::BuyStableSlot { .. } => {
                Some(0x0273)
            }
            Self::PetNameQuery => Some(0x0053),
            Self::RequestPetInfo => Some(0x0179),
            Self::PetAction { .. }
            | Self::PetSetAction { .. }
            | Self::PetAbandon
            | Self::PetRename { .. }
            | Self::UnlearnSkill { .. } => None,
        }
    }

    /// The sender of these hears nothing on success, so another Character must assert it.
    fn answers_only_others(&self) -> bool {
        matches!(
            self,
            Self::GroupDecline
                | Self::QuestPushResult { .. }
                | Self::MinimapPing { .. }
                | Self::GuildInvite { .. }
                | Self::GuildDecline
                | Self::PetitionDecline
                | Self::OfferPetition { .. }
        )
    }
    fn target(&self) -> Option<&Target> {
        match self {
            Self::AttackStop
            | Self::Ping { .. }
            | Self::Unhandled { .. }
            | Self::TeleportToUnit { .. }
            | Self::QuestQuery { .. }
            | Self::QuestLogSwap { .. }
            | Self::QuestLogRemove { .. }
            | Self::LootMoney
            | Self::AutostoreLootItem { .. }
            | Self::LootRoll { .. }
            | Self::CancelCast { .. }
            | Self::Who { .. }
            | Self::FriendList
            | Self::AddFriend { .. }
            | Self::AddIgnore { .. }
            | Self::MessageChat { .. }
            | Self::JoinChannel { .. }
            | Self::LeaveChannel { .. }
            | Self::ChannelList { .. }
            | Self::ChannelPassword { .. }
            | Self::ChannelSetOwner { .. }
            | Self::ChannelOwner { .. }
            | Self::ChannelInvite { .. }
            | Self::ChannelKick { .. }
            | Self::ChannelAnnouncements { .. }
            | Self::Emote { .. }
            | Self::DuelAccepted
            | Self::DuelCancelled
            | Self::GroupInvite { .. }
            | Self::GroupAccept
            | Self::GroupDecline
            | Self::GroupUninvite { .. }
            | Self::GroupDisband
            | Self::MinimapPing { .. }
            | Self::RandomRoll { .. }
            | Self::GuildQuery
            | Self::GuildInvite { .. }
            | Self::GuildAccept
            | Self::GuildDecline
            | Self::GuildInfo
            | Self::GuildRoster
            | Self::GuildPromote { .. }
            | Self::GuildDemote { .. }
            | Self::GuildLeave
            | Self::GuildRemove { .. }
            | Self::GuildDisband
            | Self::GuildLeader { .. }
            | Self::GuildMotd { .. }
            | Self::GuildInfoText { .. }
            | Self::GuildRank { .. }
            | Self::GuildAddRank { .. }
            | Self::GuildDelRank
            | Self::GuildSetPublicNote { .. }
            | Self::GuildSetOfficerNote { .. }
            | Self::PetitionShowSignatures
            | Self::PetitionQuery
            | Self::PetitionSign
            | Self::PetitionDecline
            | Self::TurnInPetition
            | Self::PetitionRename { .. }
            | Self::UseItem { .. }
            | Self::ReadItem { .. }
            | Self::AutoequipItem { .. }
            | Self::SwapItem { .. }
            | Self::SwapInvItem { .. }
            | Self::SplitItem { .. }
            | Self::DestroyItem { .. }
            | Self::SetAmmo { .. }
            | Self::SetActionButton { .. }
            | Self::StandStateChange { .. }
            | Self::SetSheathed { .. }
            | Self::ToggleHelm
            | Self::ToggleCloak
            | Self::NextCinematicCamera
            | Self::CompleteCinematic
            | Self::PageTextQuery { .. }
            | Self::ItemQuery { .. }
            | Self::ItemNameQuery { .. }
            | Self::CreatureQuery { .. }
            | Self::GameobjectQuery { .. }
            | Self::QueryTime
            | Self::TogglePvp
            | Self::BattlefieldStatus
            | Self::BattlefieldPort { .. }
            | Self::LeaveBattlefield { .. }
            | Self::PvpLogData
            | Self::BattlegroundPlayerPositions
            | Self::WorldportAck
            | Self::PlayedTime
            | Self::UseSummoningPortal
            | Self::FarSight { .. }
            | Self::AreaTrigger { .. }
            | Self::ZoneUpdate { .. }
            | Self::SetFactionAtWar { .. }
            | Self::SetFactionInactive { .. }
            | Self::SetWatchedFaction { .. }
            | Self::UpdateAccountData { .. }
            | Self::RequestAccountData { .. }
            | Self::TutorialFlag { .. }
            | Self::TutorialReset
            | Self::SetActionBarToggles { .. }
            | Self::LogoutRequest
            | Self::LogoutCancel
            | Self::CharEnum
            | Self::CharCreate { .. }
            | Self::LearnTalent { .. }
            | Self::ForceRunSpeedChangeAck { .. }
            | Self::MountSpecialAnim
            | Self::ResetInstances
            | Self::MoveHeartbeat { .. }
            | Self::MoveFallLand { .. }
            | Self::RepopRequest
            | Self::CorpseQuery
            | Self::PushQuestToParty { .. }
            | Self::BeginTrade
            | Self::BusyTrade
            | Self::AcceptTrade
            | Self::UnacceptTrade
            | Self::CancelTrade
            | Self::SetTradeItem { .. }
            | Self::ClearTradeItem { .. }
            | Self::SetTradeGold { .. }
            | Self::QueryNextMailTime
            | Self::ItemTextQuery
            | Self::GroupRaidConvert
            | Self::GroupChangeSubGroup { .. }
            | Self::GroupSwapSubGroup { .. }
            | Self::RaidReadyCheck { .. }
            | Self::RequestRaidInfo
            | Self::MeetingStoneLeave
            | Self::MeetingStoneInfo
            | Self::GmTicketCreate { .. }
            | Self::GmTicketUpdateText { .. }
            | Self::GmTicketGetTicket
            | Self::GmTicketDeleteTicket
            | Self::GmTicketSystemStatus
            | Self::Bug { .. }
            | Self::PetSetAction { .. }
            | Self::PetAbandon
            | Self::PetRename { .. }
            | Self::PetNameQuery
            | Self::RequestPetInfo
            | Self::UnlearnSkill { .. } => None,
            Self::CastSpell { target, .. }
            | Self::PetAction { target, .. }
            | Self::TextEmote { target, .. }
            | Self::LootMethod { target, .. }
            | Self::RaidTargetUpdate { target, .. } => target.as_ref(),
            Self::AttackSwing { target }
            | Self::NameQuery { target }
            | Self::DelFriend { target }
            | Self::DelIgnore { target }
            | Self::Inspect { target }
            | Self::ChatIgnored { target }
            | Self::CharDelete { target }
            | Self::CharRename { target, .. }
            | Self::BinderActivate { target }
            | Self::TalentWipeConfirm { target }
            | Self::GameobjUse { target }
            | Self::Loot { target }
            | Self::LootRelease { target }
            | Self::LootMasterGive { target, .. }
            | Self::TaxiNodeStatusQuery { target }
            | Self::TaxiQueryAvailableNodes { target }
            | Self::QuestgiverStatus { target }
            | Self::QuestgiverHello { target }
            | Self::QuestgiverQuery { target, .. }
            | Self::ListInventory { target }
            | Self::BuyItem { target, .. }
            | Self::BuyItemInSlot { target, .. }
            | Self::SellItem { target, .. }
            | Self::BuybackItem { target, .. }
            | Self::TrainerList { target }
            | Self::TrainerBuySpell { target, .. }
            | Self::QuestgiverComplete { target, .. }
            | Self::QuestgiverRequestReward { target, .. }
            | Self::QuestgiverAccept { target, .. }
            | Self::QuestgiverChooseReward { target, .. }
            | Self::BankerActivate { target }
            | Self::BuyBankSlot { target }
            | Self::GossipHello { target }
            | Self::GossipSelectOption { target, .. }
            | Self::NpcTextQuery { target, .. }
            | Self::ListStabledPets { target }
            | Self::StablePet { target }
            | Self::UnstablePet { target }
            | Self::BuyStableSlot { target }
            | Self::ActivateTaxi { target, .. }
            | Self::ActivateTaxiExpress { target, .. }
            | Self::ReclaimCorpse { target }
            | Self::QuestPushResult { target, .. }
            | Self::SetSelection { target }
            | Self::SummonResponse { target }
            | Self::GroupUninviteGuid { target }
            | Self::GroupSetLeader { target }
            | Self::RequestPartyMemberStats { target }
            | Self::TabardVendorActivate { target }
            | Self::SaveGuildEmblem { target, .. }
            | Self::PetitionShowList { target }
            | Self::PetitionBuy { target, .. }
            | Self::OfferPetition { target }
            | Self::MoveNotActiveMover { target, .. }
            | Self::SetActiveMover { target }
            | Self::InitiateTrade { target }
            | Self::SendMail { target, .. }
            | Self::GetMailList { target }
            | Self::MailMarkAsRead { target, .. }
            | Self::MailDelete { target, .. }
            | Self::MailReturnToSender { target, .. }
            | Self::MailTakeMoney { target, .. }
            | Self::MailTakeItem { target, .. }
            | Self::MailCreateTextItem { target, .. }
            | Self::AuctionHello { target }
            | Self::AuctionSellItem { target, .. }
            | Self::AuctionRemoveItem { target }
            | Self::AuctionListItems { target, .. }
            | Self::AuctionListOwnerItems { target }
            | Self::AuctionPlaceBid { target, .. }
            | Self::AuctionListBidderItems { target }
            | Self::GroupAssistantLeader { target, .. }
            | Self::MeetingStoneJoin { target }
            | Self::InspectHonorStats { target }
            | Self::BattlemasterHello { target }
            | Self::BattlemasterJoin { target, .. } => Some(target),
        }
    }

    /// Writes what only the run knows into an encoded body: a movement packet's client time and,
    /// for a speed acknowledgement, the pending change's counter and speed.
    pub fn finish(&self, body: &mut [u8], now_ms: u32, pending: Option<(u32, f32)>) -> Result<()> {
        let time_at = match self {
            Self::MoveHeartbeat { .. } | Self::MoveFallLand { .. } => 4,
            Self::MoveNotActiveMover { .. } => 12,
            Self::ForceRunSpeedChangeAck { .. } => {
                let (counter, speed) =
                    pending.context("no run speed change is waiting for an acknowledgement")?;
                let end = body.len();
                body[8..12].copy_from_slice(&counter.to_le_bytes());
                body[end - 4..].copy_from_slice(&speed.to_le_bytes());
                16
            }
            _ => return Ok(()),
        };
        body[time_at..time_at + 4].copy_from_slice(&now_ms.to_le_bytes());
        Ok(())
    }

    /// Requests whose success may leave the sender with no packet at all.
    fn may_go_unanswered(&self) -> bool {
        matches!(
            self,
            Self::AreaTrigger { .. }
                | Self::ForceRunSpeedChangeAck { .. }
                | Self::MountSpecialAnim
                | Self::MoveNotActiveMover { .. }
                | Self::MoveHeartbeat { .. }
                | Self::MoveFallLand { .. }
                | Self::RepopRequest
                | Self::ReclaimCorpse { .. }
                | Self::QuestLogSwap { .. }
                | Self::QuestLogRemove { .. }
                | Self::QuestgiverQuery { .. }
                | Self::QuestgiverRequestReward { .. }
                | Self::QuestgiverChooseReward { .. }
                | Self::ReadItem { .. }
                | Self::ResetInstances
                | Self::SetActionButton { .. }
                | Self::SetActiveMover { .. }
                | Self::ItemNameQuery { .. }
        )
    }

    fn validate_movement(&self) -> Result<()> {
        if let Self::ForceRunSpeedChangeAck { movement }
        | Self::MoveNotActiveMover { movement, .. }
        | Self::MoveHeartbeat { movement }
        | Self::MoveFallLand { movement } = self
        {
            ensure!(movement.is_finite(), "movement values must be finite");
        }
        Ok(())
    }

    pub fn encode(
        &self,
        character_guid: u64,
        fixtures: &BTreeMap<String, u64>,
    ) -> Result<(u32, Vec<u8>)> {
        self.encode_with(character_guid, fixtures, &BTreeMap::new())
    }

    pub fn encode_with(
        &self,
        character_guid: u64,
        fixtures: &BTreeMap<String, u64>,
        characters: &BTreeMap<String, u64>,
    ) -> Result<(u32, Vec<u8>)> {
        let pet = || {
            fixtures
                .get(PET_GUID)
                .copied()
                .context("the Character has received no pet bar")
        };
        let pet_number = || -> Result<u32> {
            let number = fixtures.get(PET_NUMBER).context("unbound pet number")?;
            Ok(u32::try_from(*number)?)
        };
        let guid = match self.target() {
            None => 0,
            Some(Target::Pet) => pet()?,
            Some(Target::Spawn {
                entry,
                guid,
                gameobject,
            }) => {
                self.validate_spawn(*entry, *guid)?;
                let high = if *gameobject { 0xf110_u64 } else { 0xf130_u64 };
                (high << 48) | (u64::from(*entry) << 24) | u64::from(*guid)
            }
            Some(Target::Character) => character_guid,
            Some(Target::NamedCharacter(id)) => {
                *characters.get(id).context("unbound Character target")?
            }
            Some(Target::Fixture(id)) => *fixtures.get(id).context("unbound creature fixture")?,
        };
        if self.target().is_some() {
            ensure!(guid != 0, "target GUID must be nonzero");
        }
        let append_spell_target = |body: &mut Vec<u8>, item: Option<&str>| -> Result<()> {
            let (mask, target_guid) = match item {
                Some(id) => {
                    ensure!(guid == 0, "choose one spell target");
                    let item_guid = handle(fixtures, id).context("unbound item target")?;
                    ensure!(item_guid >> 48 == 0x4000, "target must be an item GUID");
                    (0x10u16, item_guid)
                }
                None if guid != 0 => (2, guid),
                None => (0, 0),
            };
            body.extend(mask.to_le_bytes());
            if mask != 0 {
                let bytes = target_guid.to_le_bytes();
                body.push(bytes.iter().enumerate().fold(0u8, |mask, (index, byte)| {
                    mask | (u8::from(*byte != 0) << index)
                }));
                body.extend(bytes.into_iter().filter(|byte| *byte != 0));
            }
            Ok(())
        };
        let mail = |opcode: u32, mail_id: &Option<u32>| -> Result<(u32, Vec<u8>)> {
            let id = match mail_id {
                Some(id) => *id,
                None => u32::try_from(handle(fixtures, MAIL_ID_HANDLE)?)?,
            };
            let mut body = guid.to_le_bytes().to_vec();
            body.extend(id.to_le_bytes());
            Ok((opcode, body))
        };
        let auction = |opcode: u32| -> Result<(u32, Vec<u8>)> {
            let id = u32::try_from(handle(fixtures, AUCTION_ID_HANDLE)?)?;
            let mut body = guid.to_le_bytes().to_vec();
            body.extend(id.to_le_bytes());
            Ok((opcode, body))
        };
        Ok(match self {
            Self::InitiateTrade { .. } => (0x0116, guid.to_le_bytes().to_vec()),
            Self::BeginTrade => (0x0117, vec![]),
            Self::BusyTrade => (0x0118, vec![]),
            // The client sends 1 once the trade window has opened.
            Self::AcceptTrade => (0x011a, 1u32.to_le_bytes().to_vec()),
            Self::UnacceptTrade => (0x011b, vec![]),
            Self::CancelTrade => (0x011c, vec![]),
            Self::SetTradeItem {
                trade_slot,
                bag,
                slot,
            } => (0x011d, vec![*trade_slot, *bag, *slot]),
            Self::ClearTradeItem { trade_slot } => (0x011e, vec![*trade_slot]),
            Self::SetTradeGold { copper } => (0x011f, copper.to_le_bytes().to_vec()),
            Self::SendMail {
                receiver,
                subject,
                body: text,
                money,
                ..
            } => {
                // Stationery 41, no package, no attachment, no cash on delivery, then the nine
                // bytes the 1.12 client appends.
                let mut body = guid.to_le_bytes().to_vec();
                body.extend(cstrings(&[receiver, subject, text]));
                body.extend(41u32.to_le_bytes());
                body.extend([0; 4]);
                body.extend([0; 8]);
                body.extend(money.to_le_bytes());
                body.extend([0; 4]);
                body.extend([0; 9]);
                (0x0238, body)
            }
            Self::GetMailList { .. } => (0x023a, guid.to_le_bytes().to_vec()),
            Self::MailTakeMoney { mail_id, .. } => mail(0x0245, mail_id)?,
            Self::MailTakeItem { mail_id, .. } => mail(0x0246, mail_id)?,
            Self::MailMarkAsRead { mail_id, .. } => mail(0x0247, mail_id)?,
            Self::MailReturnToSender { mail_id, .. } => mail(0x0248, mail_id)?,
            Self::MailDelete { mail_id, .. } => mail(0x0249, mail_id)?,
            Self::MailCreateTextItem { mail_id, .. } => {
                let (opcode, mut body) = mail(0x024a, mail_id)?;
                body.extend([0; 4]);
                (opcode, body)
            }
            Self::QueryNextMailTime => (0x0284, vec![]),
            Self::ItemTextQuery => {
                let text = u32::try_from(handle(fixtures, MAIL_TEXT_HANDLE)?)?;
                let id = u32::try_from(handle(fixtures, MAIL_ID_HANDLE)?)?;
                let mut body = text.to_le_bytes().to_vec();
                body.extend(id.to_le_bytes());
                body.extend([0; 4]);
                (0x0243, body)
            }
            Self::AuctionHello { .. } => (0x0255, guid.to_le_bytes().to_vec()),
            Self::AuctionSellItem {
                item,
                bid,
                buyout,
                minutes,
                ..
            } => {
                let item = *fixtures.get(item).context("unbound item fixture")?;
                let mut body = guid.to_le_bytes().to_vec();
                body.extend(item.to_le_bytes());
                for value in [bid, buyout, minutes] {
                    body.extend(value.to_le_bytes());
                }
                (0x0256, body)
            }
            Self::AuctionRemoveItem { .. } => auction(0x0257)?,
            Self::AuctionListItems { name, .. } => {
                // From the first row, no level range, any slot, class, subclass or quality.
                let mut body = guid.to_le_bytes().to_vec();
                body.extend([0; 4]);
                body.extend(cstrings(&[name]));
                body.extend([0; 2]);
                body.extend([0xff; 16]);
                body.push(0);
                (0x0258, body)
            }
            Self::AuctionListOwnerItems { .. } => {
                let mut body = guid.to_le_bytes().to_vec();
                body.extend([0; 4]);
                (0x0259, body)
            }
            Self::AuctionPlaceBid { price, .. } => {
                let (opcode, mut body) = auction(0x025a)?;
                body.extend(price.to_le_bytes());
                (opcode, body)
            }
            Self::AuctionListBidderItems { .. } => {
                // From the first row, with no outbid auction to refresh.
                let mut body = guid.to_le_bytes().to_vec();
                body.extend([0; 8]);
                (0x0264, body)
            }
            Self::GroupRaidConvert => (0x028e, vec![]),
            Self::GroupChangeSubGroup { name, subgroup } => {
                let mut body = cstrings(&[name]);
                body.push(*subgroup);
                (0x027e, body)
            }
            Self::GroupSwapSubGroup { name, other } => (0x0280, cstrings(&[name, other])),
            Self::GroupAssistantLeader { assistant, .. } => {
                let mut body = guid.to_le_bytes().to_vec();
                body.push(u8::from(*assistant));
                (0x028f, body)
            }
            Self::RaidTargetUpdate { icon, target } => {
                let mut body = vec![*icon];
                if target.is_some() {
                    body.extend(guid.to_le_bytes());
                }
                (0x0321, body)
            }
            Self::RaidReadyCheck { state } => (0x0322, state.iter().copied().collect()),
            Self::RequestRaidInfo => (0x02cd, vec![]),
            Self::MeetingStoneJoin { .. } => (0x0292, guid.to_le_bytes().to_vec()),
            Self::MeetingStoneLeave => (0x0293, vec![]),
            Self::MeetingStoneInfo => (0x0296, vec![]),
            Self::GmTicketCreate {
                category,
                map,
                x,
                y,
                z,
                text,
            } => {
                let mut body = vec![*category];
                body.extend(map.to_le_bytes());
                for value in [x, y, z] {
                    body.extend(value.to_le_bytes());
                }
                // The second string is reserved and empty.
                body.extend(cstrings(&[text, ""]));
                (0x0205, body)
            }
            Self::GmTicketUpdateText { category, text } => {
                let mut body = vec![*category];
                body.extend(cstrings(&[text]));
                (0x0207, body)
            }
            Self::GmTicketGetTicket => (0x0211, vec![]),
            Self::GmTicketDeleteTicket => (0x0217, vec![]),
            Self::GmTicketSystemStatus => (0x021a, vec![]),
            Self::Bug {
                suggestion,
                content,
                category,
            } => {
                let mut body = suggestion.to_le_bytes().to_vec();
                for value in [content, category] {
                    body.extend(u32::try_from(value.len() + 1)?.to_le_bytes());
                    body.extend(cstrings(&[value]));
                }
                (0x01ca, body)
            }
            Self::GroupInvite { name } => (0x006e, cstrings(&[name])),
            Self::GroupAccept => (0x0072, vec![]),
            Self::GroupDecline => (0x0073, vec![]),
            Self::GroupUninvite { name } => (0x0075, cstrings(&[name])),
            Self::GroupUninviteGuid { .. } => (0x0076, guid.to_le_bytes().to_vec()),
            Self::GroupSetLeader { .. } => (0x0078, guid.to_le_bytes().to_vec()),
            Self::LootMethod {
                method, threshold, ..
            } => {
                let mut body = method.to_le_bytes().to_vec();
                body.extend(guid.to_le_bytes());
                body.extend(threshold.to_le_bytes());
                (0x007a, body)
            }
            Self::GroupDisband => (0x007b, vec![]),
            Self::RequestPartyMemberStats { .. } => (0x027f, guid.to_le_bytes().to_vec()),
            Self::MinimapPing { x, y } => {
                let mut body = x.to_le_bytes().to_vec();
                body.extend(y.to_le_bytes());
                (0x01d5, body)
            }
            Self::RandomRoll { minimum, maximum } => {
                let mut body = minimum.to_le_bytes().to_vec();
                body.extend(maximum.to_le_bytes());
                (0x01fb, body)
            }
            Self::GuildQuery => {
                let id = u32::try_from(handle(fixtures, GUILD_ID_HANDLE)?)?;
                (0x0054, id.to_le_bytes().to_vec())
            }
            Self::GuildInvite { name } => (0x0082, cstrings(&[name])),
            Self::GuildAccept => (0x0084, vec![]),
            Self::GuildDecline => (0x0085, vec![]),
            Self::GuildInfo => (0x0087, vec![]),
            Self::GuildRoster => (0x0089, vec![]),
            Self::GuildPromote { name } => (0x008b, cstrings(&[name])),
            Self::GuildDemote { name } => (0x008c, cstrings(&[name])),
            Self::GuildLeave => (0x008d, vec![]),
            Self::GuildRemove { name } => (0x008e, cstrings(&[name])),
            Self::GuildDisband => (0x008f, vec![]),
            Self::GuildLeader { name } => (0x0090, cstrings(&[name])),
            Self::GuildMotd { text } => (0x0091, cstrings(&[text])),
            Self::GuildInfoText { text } => (0x02fc, cstrings(&[text])),
            Self::GuildRank { rank, rights, name } => {
                let mut body = rank.to_le_bytes().to_vec();
                body.extend(rights.to_le_bytes());
                body.extend(cstrings(&[name]));
                (0x0231, body)
            }
            Self::GuildAddRank { name } => (0x0232, cstrings(&[name])),
            Self::GuildDelRank => (0x0233, vec![]),
            Self::GuildSetPublicNote { name, note } => (0x0234, cstrings(&[name, note])),
            Self::GuildSetOfficerNote { name, note } => (0x0235, cstrings(&[name, note])),
            Self::TabardVendorActivate { .. } => (0x01f2, guid.to_le_bytes().to_vec()),
            Self::SaveGuildEmblem {
                style,
                color,
                border_style,
                border_color,
                background_color,
                ..
            } => {
                let mut body = guid.to_le_bytes().to_vec();
                for value in [style, color, border_style, border_color, background_color] {
                    body.extend(value.to_le_bytes());
                }
                (0x01f1, body)
            }
            Self::PetitionShowList { .. } => (0x01bb, guid.to_le_bytes().to_vec()),
            Self::PetitionBuy { name, .. } => {
                // The NPC GUID, a u32 and a u64 the server skips, the name, then ten u32, a
                // u16, a u8, the charter index and a last u32.
                let mut body = guid.to_le_bytes().to_vec();
                body.extend([0; 12]);
                body.extend(cstrings(&[name]));
                body.extend([0; 43]);
                body.extend(1u32.to_le_bytes());
                body.extend([0; 4]);
                (0x01bd, body)
            }
            Self::PetitionShowSignatures => (
                0x01be,
                handle(fixtures, CHARTER_HANDLE)?.to_le_bytes().to_vec(),
            ),
            Self::PetitionQuery => {
                let id = u32::try_from(handle(fixtures, PETITION_ID_HANDLE)?)?;
                let mut body = id.to_le_bytes().to_vec();
                body.extend(handle(fixtures, CHARTER_HANDLE)?.to_le_bytes());
                (0x01c6, body)
            }
            Self::PetitionSign => {
                let mut body = handle(fixtures, CHARTER_HANDLE)?.to_le_bytes().to_vec();
                body.push(0);
                (0x01c0, body)
            }
            Self::PetitionDecline => (
                0x01c2,
                handle(fixtures, CHARTER_HANDLE)?.to_le_bytes().to_vec(),
            ),
            Self::OfferPetition { .. } => {
                let mut body = handle(fixtures, CHARTER_HANDLE)?.to_le_bytes().to_vec();
                body.extend(guid.to_le_bytes());
                (0x01c3, body)
            }
            Self::TurnInPetition => (
                0x01c4,
                handle(fixtures, CHARTER_HANDLE)?.to_le_bytes().to_vec(),
            ),
            Self::PetitionRename { name } => {
                let mut body = handle(fixtures, CHARTER_HANDLE)?.to_le_bytes().to_vec();
                body.extend(cstrings(&[name]));
                (0x02c1, body)
            }
            Self::UseItem {
                bag,
                slot,
                spell_slot,
                item_target,
            } => {
                let mut body = vec![*bag, *slot, *spell_slot];
                append_spell_target(&mut body, item_target.as_deref())?;
                (0x00ab, body)
            }
            Self::ReadItem { bag, slot } => (0x00ad, vec![*bag, *slot]),
            Self::AutoequipItem { bag, slot } => (0x010a, vec![*bag, *slot]),
            Self::SwapItem {
                destination_bag,
                destination_slot,
                source_bag,
                source_slot,
            } => (
                0x010c,
                vec![
                    *destination_bag,
                    *destination_slot,
                    *source_bag,
                    *source_slot,
                ],
            ),
            Self::SwapInvItem {
                source_slot,
                destination_slot,
            } => (0x010d, vec![*source_slot, *destination_slot]),
            Self::SplitItem {
                source_bag,
                source_slot,
                destination_bag,
                destination_slot,
                count,
            } => (
                0x010e,
                vec![
                    *source_bag,
                    *source_slot,
                    *destination_bag,
                    *destination_slot,
                    *count,
                ],
            ),
            Self::DestroyItem { bag, slot, count } => (0x0111, vec![*bag, *slot, *count, 0, 0, 0]),
            Self::SetAmmo { entry } => (0x0268, entry.to_le_bytes().to_vec()),
            Self::SetActionButton { button, packed } => {
                let mut body = vec![*button];
                body.extend(packed.to_le_bytes());
                (0x0128, body)
            }
            Self::SetSheathed { state } => (0x01e0, state.to_le_bytes().to_vec()),
            Self::StandStateChange { state } => (0x0101, state.to_le_bytes().to_vec()),
            Self::ToggleHelm => (0x02b9, vec![]),
            Self::ToggleCloak => (0x02ba, vec![]),
            Self::PageTextQuery { page } => (0x005a, page.to_le_bytes().to_vec()),
            // The queries name no object: the GUID is zero.
            Self::ItemQuery { entry } => (0x0056, query_body(*entry)),
            Self::GameobjectQuery { entry } => (0x005e, query_body(*entry)),
            Self::CreatureQuery { entry } => (0x0060, query_body(*entry)),
            Self::ItemNameQuery { entry } => (0x02c4, query_body(*entry)),
            Self::QueryTime => (0x01ce, vec![]),
            Self::ForceRunSpeedChangeAck { movement } => {
                // `finish` writes the counter and speed.
                let mut body = character_guid.to_le_bytes().to_vec();
                body.extend(0u32.to_le_bytes());
                movement.encode(&mut body);
                body.extend(0f32.to_le_bytes());
                (0x00e3, body)
            }
            Self::MountSpecialAnim => (0x0171, vec![]),
            Self::MoveNotActiveMover { movement, .. } => {
                let mut body = guid.to_le_bytes().to_vec();
                movement.encode(&mut body);
                (0x02d1, body)
            }
            Self::ResetInstances => (0x031d, vec![]),
            Self::SetActiveMover { .. } => (0x026a, guid.to_le_bytes().to_vec()),
            Self::MoveHeartbeat { movement } => {
                let mut body = Vec::new();
                movement.encode(&mut body);
                (0x00ee, body)
            }
            Self::MoveFallLand { movement } => {
                let mut body = Vec::new();
                movement.encode(&mut body);
                (0x00c9, body)
            }
            Self::RepopRequest => (0x015a, vec![]),
            Self::CorpseQuery => (0x0216, vec![]),
            Self::ReclaimCorpse { .. } => (0x01d2, guid.to_le_bytes().to_vec()),
            Self::PushQuestToParty { entry } => (0x019d, entry.to_le_bytes().to_vec()),
            Self::QuestPushResult { message, .. } => {
                let mut body = guid.to_le_bytes().to_vec();
                body.push(*message);
                (0x0276, body)
            }
            Self::ActivateTaxiExpress {
                total_cost, nodes, ..
            } => {
                let mut body = guid.to_le_bytes().to_vec();
                body.extend(total_cost.to_le_bytes());
                body.extend(u32::try_from(nodes.len())?.to_le_bytes());
                for node in nodes {
                    body.extend(node.to_le_bytes());
                }
                (0x0312, body)
            }
            Self::AttackSwing { .. } => (0x0141, guid.to_le_bytes().to_vec()),
            Self::AttackStop => (0x0142, vec![]),
            Self::Ping {
                sequence,
                latency_ms,
            } => {
                let mut body = sequence.to_le_bytes().to_vec();
                body.extend(latency_ms.to_le_bytes());
                (0x01dc, body)
            }
            Self::NameQuery { .. } => (0x0050, guid.to_le_bytes().to_vec()),
            Self::Who { name } => {
                // Any level, race and class, with no guild, zone or search-string filter.
                let mut body = [0u32, 100].map(u32::to_le_bytes).concat();
                body.extend(cstrings(&[name, ""]));
                body.extend([u32::MAX, u32::MAX, 0, 0].map(u32::to_le_bytes).concat());
                (0x0062, body)
            }
            Self::FriendList => (0x0066, vec![]),
            Self::AddFriend { name } => (0x0069, cstrings(&[name])),
            Self::DelFriend { .. } => (0x006a, guid.to_le_bytes().to_vec()),
            Self::AddIgnore { name } => (0x006c, cstrings(&[name])),
            Self::DelIgnore { .. } => (0x006d, guid.to_le_bytes().to_vec()),
            Self::MessageChat {
                chat_type,
                language,
                to,
                message,
            } => {
                let mut body = [*chat_type, *language].map(u32::to_le_bytes).concat();
                if let Some(to) = to {
                    body.extend(cstrings(&[to]));
                }
                body.extend(cstrings(&[message]));
                (0x0095, body)
            }
            Self::JoinChannel { channel, password } => (0x0097, cstrings(&[channel, password])),
            Self::LeaveChannel { channel } => (0x0098, cstrings(&[channel])),
            Self::ChannelList { channel } => (0x009a, cstrings(&[channel])),
            Self::ChannelPassword { channel, password } => (0x009c, cstrings(&[channel, password])),
            Self::ChannelSetOwner { channel, name } => (0x009d, cstrings(&[channel, name])),
            Self::ChannelOwner { channel } => (0x009e, cstrings(&[channel])),
            Self::ChannelInvite { channel, name } => (0x00a3, cstrings(&[channel, name])),
            Self::ChannelKick { channel, name } => (0x00a4, cstrings(&[channel, name])),
            Self::ChannelAnnouncements { channel } => (0x00a7, cstrings(&[channel])),
            Self::Emote { emote } => (0x0102, emote.to_le_bytes().to_vec()),
            Self::TextEmote {
                text_emote,
                emote_num,
                ..
            } => {
                let mut body = [*text_emote, *emote_num].map(u32::to_le_bytes).concat();
                body.extend(guid.to_le_bytes());
                (0x0104, body)
            }
            Self::Inspect { .. } => (0x0114, guid.to_le_bytes().to_vec()),
            Self::DuelAccepted | Self::DuelCancelled => {
                let flag = fixtures
                    .get(DUEL_FLAG)
                    .context("no duel challenge was received")?;
                let opcode = if matches!(self, Self::DuelAccepted) {
                    0x016c
                } else {
                    0x016d
                };
                (opcode, flag.to_le_bytes().to_vec())
            }
            Self::ChatIgnored { .. } => (0x0225, guid.to_le_bytes().to_vec()),
            Self::TogglePvp => (0x0253, vec![]),
            Self::InspectHonorStats { .. } => (0x02d6, guid.to_le_bytes().to_vec()),
            Self::BattlemasterHello { .. } => (0x02d7, guid.to_le_bytes().to_vec()),
            Self::BattlemasterJoin { map_id, .. } => {
                let mut body = guid.to_le_bytes().to_vec();
                body.extend(map_id.to_le_bytes());
                body.extend(0u32.to_le_bytes());
                body.push(0);
                (0x02ee, body)
            }
            Self::BattlefieldStatus => (0x02d3, vec![]),
            Self::BattlefieldPort { map_id, accept } => {
                let mut body = map_id.to_le_bytes().to_vec();
                body.push(u8::from(*accept));
                (0x02d5, body)
            }
            Self::LeaveBattlefield { map_id } => (0x02e1, map_id.to_le_bytes().to_vec()),
            Self::PvpLogData => (0x02e0, vec![]),
            Self::BattlegroundPlayerPositions => (0x02e9, vec![]),
            Self::WorldportAck => (0x00dc, vec![]),
            Self::PlayedTime => (0x01cc, vec![]),
            Self::SetSelection { .. } => (0x013d, guid.to_le_bytes().to_vec()),
            Self::UseSummoningPortal => {
                let portal = handle(fixtures, "summoning_portal")?;
                (0x00b1, portal.to_le_bytes().to_vec())
            }
            Self::FarSight { enabled } => (0x027a, vec![u8::from(*enabled)]),
            Self::SummonResponse { .. } => (0x02ac, guid.to_le_bytes().to_vec()),
            Self::AreaTrigger { trigger_id } => (0x00b4, trigger_id.to_le_bytes().to_vec()),
            Self::ZoneUpdate { zone_id } => (0x01f4, zone_id.to_le_bytes().to_vec()),
            Self::SetFactionAtWar {
                rep_list_id,
                at_war,
            } => {
                let mut body = rep_list_id.to_le_bytes().to_vec();
                body.push(u8::from(*at_war));
                (0x0125, body)
            }
            Self::SetFactionInactive {
                rep_list_id,
                inactive,
            } => {
                let mut body = rep_list_id.to_le_bytes().to_vec();
                body.push(u8::from(*inactive));
                (0x0317, body)
            }
            Self::SetWatchedFaction { rep_list_id } => (0x0318, rep_list_id.to_le_bytes().to_vec()),
            Self::UpdateAccountData { data_type, text } => {
                let mut body = data_type.to_le_bytes().to_vec();
                body.extend(u32::try_from(text.len())?.to_le_bytes());
                let mut encoder =
                    flate2::write::ZlibEncoder::new(body, flate2::Compression::default());
                std::io::Write::write_all(&mut encoder, text.as_bytes())?;
                (0x020b, encoder.finish()?)
            }
            Self::RequestAccountData { data_type } => (0x020a, data_type.to_le_bytes().to_vec()),
            Self::TutorialFlag { flag } => (0x00fe, flag.to_le_bytes().to_vec()),
            Self::TutorialReset => (0x0100, vec![]),
            Self::SetActionBarToggles { bars } => (0x02bf, vec![*bars]),
            Self::LogoutRequest => (0x004b, vec![]),
            Self::LogoutCancel => (0x004e, vec![]),
            Self::CharEnum => (0x0037, vec![]),
            Self::CharCreate { name, race, class } => {
                let mut body = name.as_bytes().to_vec();
                // Null terminator, race, class, male, default appearance and outfit.
                body.extend([0, *race, *class, 0, 0, 0, 0, 0, 0, 0]);
                (0x0036, body)
            }
            Self::CharDelete { .. } => (0x0038, guid.to_le_bytes().to_vec()),
            Self::CharRename { name, .. } => {
                let mut body = guid.to_le_bytes().to_vec();
                body.extend(name.as_bytes());
                body.push(0);
                (0x02c7, body)
            }
            Self::BinderActivate { .. } => (0x01b5, guid.to_le_bytes().to_vec()),
            Self::LearnTalent { talent_id, rank } => {
                let mut body = talent_id.to_le_bytes().to_vec();
                body.extend(rank.to_le_bytes());
                (0x0251, body)
            }
            Self::TalentWipeConfirm { .. } => (0x02aa, guid.to_le_bytes().to_vec()),
            Self::GameobjUse { .. } => (0x00b1, guid.to_le_bytes().to_vec()),
            Self::NextCinematicCamera => (0x00fb, vec![]),
            Self::CompleteCinematic => (0x00fc, vec![]),
            Self::Loot { .. } => (0x015d, guid.to_le_bytes().to_vec()),
            Self::LootMoney => (0x015e, vec![]),
            Self::AutostoreLootItem { slot } => (0x0108, vec![*slot]),
            Self::LootRelease { .. } => (0x015f, guid.to_le_bytes().to_vec()),
            Self::LootRoll { vote } => {
                let mut body = handle(fixtures, ROLL_GUID)?.to_le_bytes().to_vec();
                body.extend(u32::try_from(handle(fixtures, ROLL_SLOT)?)?.to_le_bytes());
                body.push(*vote);
                (0x02a0, body)
            }
            Self::LootMasterGive { slot, player, .. } => {
                let player = match player {
                    Target::Character => character_guid,
                    Target::NamedCharacter(id) => {
                        *characters.get(id).context("unbound Character target")?
                    }
                    Target::Fixture(_) | Target::Pet | Target::Spawn { .. } => {
                        anyhow::bail!("master loot goes to a Character")
                    }
                };
                let mut body = guid.to_le_bytes().to_vec();
                body.push(*slot);
                body.extend(player.to_le_bytes());
                (0x02a3, body)
            }
            Self::Unhandled { name, body } => (
                u32::from(
                    crate::unhandled_requests::opcode(name).context("unknown unhandled request")?,
                ),
                body.clone(),
            ),
            Self::TeleportToUnit { name } => (0x0009, [name.as_bytes(), &[0]].concat()),
            Self::TaxiNodeStatusQuery { .. } => (0x01aa, guid.to_le_bytes().to_vec()),
            Self::TaxiQueryAvailableNodes { .. } => (0x01ac, guid.to_le_bytes().to_vec()),
            Self::QuestgiverStatus { .. } => (0x0182, guid.to_le_bytes().to_vec()),
            Self::QuestgiverHello { .. } => (0x0184, guid.to_le_bytes().to_vec()),
            Self::QuestgiverQuery { entry, .. } => {
                let mut body = guid.to_le_bytes().to_vec();
                body.extend(entry.to_le_bytes());
                (0x0186, body)
            }
            Self::QuestgiverComplete { entry, .. }
            | Self::QuestgiverAccept { entry, .. }
            | Self::QuestgiverRequestReward { entry, .. }
            | Self::QuestgiverChooseReward { entry, .. } => {
                let mut body = guid.to_le_bytes().to_vec();
                body.extend(entry.to_le_bytes());
                let opcode = match self {
                    Self::QuestgiverComplete { .. } => 0x018a,
                    Self::QuestgiverAccept { .. } => 0x0189,
                    Self::QuestgiverRequestReward { .. } => 0x018c,
                    Self::QuestgiverChooseReward { choice, .. } => {
                        body.extend(choice.to_le_bytes());
                        0x018e
                    }
                    _ => unreachable!(),
                };
                (opcode, body)
            }
            Self::CastSpell {
                spell_id,
                item_target,
                ..
            } => {
                let mut body = spell_id.to_le_bytes().to_vec();
                append_spell_target(&mut body, item_target.as_deref())?;
                (0x012e, body)
            }
            Self::CancelCast { spell_id } => (0x012f, spell_id.to_le_bytes().to_vec()),
            Self::QuestQuery { entry } => (0x005c, entry.to_le_bytes().to_vec()),
            Self::QuestLogSwap { first, second } => (0x0193, vec![*first, *second]),
            Self::QuestLogRemove { slot } => (0x0194, vec![*slot]),
            Self::ListInventory { .. } => (0x019e, guid.to_le_bytes().to_vec()),
            Self::BuyItem { entry, count, .. } => {
                let mut body = guid.to_le_bytes().to_vec();
                body.extend(entry.to_le_bytes());
                body.extend([*count, 0]);
                (0x01a2, body)
            }
            Self::BuyItemInSlot {
                entry, slot, count, ..
            } => {
                let mut body = guid.to_le_bytes().to_vec();
                body.extend(entry.to_le_bytes());
                body.extend(character_guid.to_le_bytes());
                body.extend([*slot, *count]);
                (0x01a3, body)
            }
            Self::SellItem { item, count, .. } => {
                let mut body = guid.to_le_bytes().to_vec();
                let item_guid = fixtures.get(item).context("unbound item fixture")?;
                ensure!(*item_guid != 0, "item GUID must be nonzero");
                body.extend(item_guid.to_le_bytes());
                body.push(*count);
                (0x01a0, body)
            }
            Self::BuybackItem { slot, .. } => {
                let mut body = guid.to_le_bytes().to_vec();
                body.extend(slot.to_le_bytes());
                (0x0290, body)
            }
            Self::TrainerList { .. } => (0x01b0, guid.to_le_bytes().to_vec()),
            Self::TrainerBuySpell { spell_id, .. } => {
                let mut body = guid.to_le_bytes().to_vec();
                body.extend(spell_id.to_le_bytes());
                (0x01b2, body)
            }
            Self::BankerActivate { .. } => (0x01b7, guid.to_le_bytes().to_vec()),
            Self::GossipHello { .. } => (0x017b, guid.to_le_bytes().to_vec()),
            Self::GossipSelectOption { index, .. } => {
                let mut body = guid.to_le_bytes().to_vec();
                body.extend(index.to_le_bytes());
                (0x017c, body)
            }
            Self::NpcTextQuery { text_id, .. } => {
                let mut body = text_id.to_le_bytes().to_vec();
                body.extend(guid.to_le_bytes());
                (0x017f, body)
            }
            Self::BuyBankSlot { .. } => (0x01b9, guid.to_le_bytes().to_vec()),
            Self::ListStabledPets { .. } => (0x026f, guid.to_le_bytes().to_vec()),
            Self::StablePet { .. } => (0x0270, guid.to_le_bytes().to_vec()),
            Self::UnstablePet { .. } => {
                let mut body = guid.to_le_bytes().to_vec();
                body.extend(pet_number()?.to_le_bytes());
                (0x0271, body)
            }
            Self::BuyStableSlot { .. } => (0x0272, guid.to_le_bytes().to_vec()),
            Self::PetSetAction { buttons } => {
                let mut body = pet()?.to_le_bytes().to_vec();
                for button in buttons {
                    body.extend(button.position.to_le_bytes());
                    body.extend(button.data.to_le_bytes());
                }
                (0x0174, body)
            }
            Self::PetAction { data, .. } => {
                let mut body = pet()?.to_le_bytes().to_vec();
                body.extend(data.to_le_bytes());
                body.extend(guid.to_le_bytes());
                (0x0175, body)
            }
            Self::PetAbandon => (0x0176, pet()?.to_le_bytes().to_vec()),
            Self::PetRename { name } => {
                let mut body = pet()?.to_le_bytes().to_vec();
                body.extend(name.as_bytes());
                body.push(0);
                (0x0177, body)
            }
            Self::PetNameQuery => {
                let mut body = pet_number()?.to_le_bytes().to_vec();
                body.extend(pet()?.to_le_bytes());
                (0x0052, body)
            }
            Self::RequestPetInfo => (0x0279, vec![]),
            Self::UnlearnSkill { skill } => (0x0202, skill.to_le_bytes().to_vec()),
            Self::ActivateTaxi {
                source,
                destination,
                ..
            } => {
                let mut body = guid.to_le_bytes().to_vec();
                body.extend(source.to_le_bytes());
                body.extend(destination.to_le_bytes());
                (0x01ad, body)
            }
        })
    }
}

/// An entry followed by an eight-byte object GUID of zero.
fn query_body(entry: u32) -> Vec<u8> {
    let mut body = entry.to_le_bytes().to_vec();
    body.extend(0u64.to_le_bytes());
    body
}

impl Observation {
    /// The pet or charm a pet bar names; an empty bar, which removes the bar, names none.
    pub fn pet_bar(&self) -> Option<u64> {
        match (self.packet.opcode, self.packet.fields.get("guid")) {
            (0x0179, Some(crate::decode::Field::Guid(guid))) if *guid != 0 => Some(*guid),
            _ => None,
        }
    }

    /// Opening packets retain decoded fields where supported; unsupported bodies never reach disk.
    pub fn opening(opcode: u16, body: &[u8]) -> Self {
        Self {
            character: None,
            received_after_ms: None,
            checkpoint: "opening".into(),
            stream: Stream::Opening,
            packet: decode(opcode, body).unwrap_or(Packet {
                opcode,
                fields: Default::default(),
            }),
        }
    }

    /// Retains every opcode and discards undeclared bodies.
    pub fn from_frame(step: &Step, opcode: u16, body: &[u8]) -> Self {
        Self::from_frame_with_rules(step, opcode, body, &[])
    }

    /// Decodes unexpected packets only when a rule filters their subject.
    pub fn from_frame_with_rules(
        step: &Step,
        opcode: u16,
        body: &[u8],
        unexpected_rules: &[crate::compare::UnexpectedPacketRule],
    ) -> Self {
        Self::from_frame_for_rules(step, None, opcode, body, unexpected_rules)
    }

    pub fn from_frame_for(step: &Step, character: Option<&str>, opcode: u16, body: &[u8]) -> Self {
        Self::from_frame_for_rules(step, character, opcode, body, &[])
    }

    pub fn from_frame_for_rules(
        step: &Step,
        character: Option<&str>,
        opcode: u16,
        body: &[u8],
        unexpected_rules: &[crate::compare::UnexpectedPacketRule],
    ) -> Self {
        let wire_opcode = opcode;
        let opcode = if opcode == 0x01f6 { 0x00a9 } else { opcode };
        let stream = character
            .and_then(|id| step.checkpoint.for_character(id))
            .map_or_else(
                || step.checkpoint.stream(&step.id, opcode),
                |capture| capture.stream(&step.id, opcode),
            );
        let stream = if stream == Stream::Unexpected
            && character == step.character.as_deref()
            && matches!(
                step.action.as_ref(),
                Some(SessionAction::Connect | SessionAction::Reconnect)
            ) {
            Stream::Opening
        } else {
            stream
        };
        let decode_unexpected = stream == Stream::Unexpected
            && unexpected_rules.iter().any(|rule| {
                rule.checkpoint == step.id
                    && rule.opcode == opcode
                    && rule.subject_guid_high.is_some()
                    && rule
                        .character
                        .as_deref()
                        .map_or(true, |id| Some(id) == character)
            });
        let (stream, packet) = if stream == Stream::Unexpected && !decode_unexpected {
            // An undeclared object update keeps its body so that the comparison can leave out the
            // moving transports in it. One that does not decode stays an undecoded packet.
            let fields = if opcode == 0x00a9 {
                decode(wire_opcode, body)
                    .map(|packet| packet.fields)
                    .unwrap_or_default()
            } else {
                Default::default()
            };
            (stream, Packet { opcode, fields })
        } else if stream == Stream::Opening {
            (
                stream,
                decode(wire_opcode, body).unwrap_or(Packet {
                    opcode,
                    fields: Default::default(),
                }),
            )
        } else {
            let decoded = if stream == Stream::Unexpected {
                crate::decode::decode_unexpected(wire_opcode, body)
            } else {
                decode(wire_opcode, body)
            };
            match decoded {
                Ok(packet) => (stream, packet),
                Err(_) => (
                    Stream::Malformed,
                    Packet {
                        opcode,
                        fields: Default::default(),
                    },
                ),
            }
        };
        Self {
            character: character.map(str::to_owned),
            received_after_ms: None,
            checkpoint: step.id.clone(),
            stream,
            packet,
        }
    }
}

impl Checkpoint {
    pub(crate) fn stream(&self, id: &str, opcode: u16) -> Stream {
        if self.replies.contains(&opcode) {
            Stream::Reply(id.into())
        } else if let Some(broadcast) = self.broadcasts.iter().find(|b| b.opcode == opcode) {
            Stream::Broadcast(broadcast.stream.clone())
        } else {
            Stream::Unexpected
        }
    }

    pub fn for_character(&self, id: &str) -> Option<&CharacterCheckpoint> {
        self.characters
            .iter()
            .find(|capture| capture.character == id)
    }
}

impl CharacterCheckpoint {
    pub(crate) fn stream(&self, id: &str, opcode: u16) -> Stream {
        if self.replies.contains(&opcode) {
            Stream::Reply(id.into())
        } else if let Some(b) = self.broadcasts.iter().find(|b| b.opcode == opcode) {
            Stream::Broadcast(b.stream.clone())
        } else {
            Stream::Unexpected
        }
    }
}
