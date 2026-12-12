use std::collections::BTreeMap;

use anyhow::{bail, ensure, Context, Result};

#[derive(Clone, Debug, PartialEq)]
pub enum Field {
    Unsigned(u64),
    Signed(i64),
    Float(f64),
    Guid(u64),
    TimeMs(u64),
    WallClockMs(u64),
    Text(String),
    List(Vec<Field>),
    Object(BTreeMap<String, Field>),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Packet {
    pub opcode: u16,
    pub fields: BTreeMap<String, Field>,
}

struct Body<'a>(&'a [u8]);

impl Body<'_> {
    fn bytes<const N: usize>(&mut self) -> Result<[u8; N]> {
        let value = self
            .0
            .get(..N)
            .context("truncated packet field")?
            .try_into()?;
        self.0 = &self.0[N..];
        Ok(value)
    }

    fn u32(&mut self) -> Result<u32> {
        Ok(u32::from_le_bytes(self.bytes()?))
    }

    fn u8(&mut self) -> Result<u8> {
        Ok(self.bytes::<1>()?[0])
    }

    fn uint8(&mut self) -> Result<Field> {
        Ok(Field::Unsigned(self.u8()?.into()))
    }

    fn uint16(&mut self) -> Result<Field> {
        Ok(Field::Unsigned(u16::from_le_bytes(self.bytes()?).into()))
    }

    fn uint32(&mut self) -> Result<Field> {
        Ok(Field::Unsigned(self.u32()?.into()))
    }

    fn guid(&mut self) -> Result<Field> {
        Ok(Field::Guid(u64::from_le_bytes(self.bytes()?)))
    }

    fn string(&mut self) -> Result<Field> {
        Ok(Field::Text(self.text()?))
    }

    /// An aura slot mask of `width` bits, then one spell id for each set bit.
    fn auras(&mut self, width: u32) -> Result<Field> {
        let mask = if width == 16 {
            u32::from(u16::from_le_bytes(self.bytes()?))
        } else {
            self.u32()?
        };
        let mut fields = BTreeMap::new();
        for slot in 0..width {
            if mask & (1 << slot) != 0 {
                fields.insert(format!("slot_{slot}"), self.uint16()?);
            }
        }
        Ok(Field::Object(fields))
    }

    fn records(&mut self, count: u32, names: &[&str]) -> Result<Field> {
        ensure!(
            count <= 256 && count as usize <= self.0.len() / (names.len() * 4),
            "invalid record count"
        );
        Ok(Field::List(
            (0..count)
                .map(|_| {
                    let mut fields = BTreeMap::new();
                    for name in names {
                        fields.insert((*name).into(), Field::Unsigned(self.u32()?.into()));
                    }
                    Ok(Field::Object(fields))
                })
                .collect::<Result<_>>()?,
        ))
    }

    fn packed_guid(&mut self) -> Result<Field> {
        let mask = self.u8()?;
        let mut value = 0;
        for i in 0..8 {
            if mask & (1 << i) != 0 {
                value |= u64::from(self.u8()?) << (i * 8);
            }
        }
        Ok(Field::Guid(value))
    }

    fn vector(&mut self) -> Result<Field> {
        Ok(Field::Object(BTreeMap::from([
            ("x".into(), self.float()?),
            ("y".into(), self.float()?),
            ("z".into(), self.float()?),
        ])))
    }

    fn vectors(&mut self) -> Result<Field> {
        let count = self.u32()?;
        ensure!(
            count <= 4096 && count as usize <= self.0.len() / 12,
            "invalid spline point count"
        );
        Ok(Field::List(
            (0..count).map(|_| self.vector()).collect::<Result<_>>()?,
        ))
    }

    fn values(&mut self) -> Result<Field> {
        let count = self.u8()?;
        let masks: Vec<_> = (0..count).map(|_| self.u32()).collect::<Result<_>>()?;
        let mut values = BTreeMap::new();
        for (block, mask) in masks.into_iter().enumerate() {
            for bit in 0..32 {
                if mask & (1 << bit) != 0 {
                    values.insert(
                        format!("field_{}", block * 32 + bit),
                        Field::Unsigned(self.u32()?.into()),
                    );
                }
            }
        }
        Ok(Field::Object(values))
    }

    fn movement_info(&mut self) -> Result<(u32, BTreeMap<String, Field>)> {
        let mut fields = BTreeMap::new();
        let movement = self.u32()?;
        fields.insert("flags".into(), Field::Unsigned(movement.into()));
        fields.insert("timestamp".into(), Field::Unsigned(self.u32()?.into()));
        fields.insert("position".into(), self.vector()?);
        fields.insert("orientation".into(), self.float()?);
        if movement & 0x0200_0000 != 0 {
            fields.insert(
                "transport_guid".into(),
                Field::Guid(u64::from_le_bytes(self.bytes()?)),
            );
            fields.insert("transport_position".into(), self.vector()?);
            fields.insert("transport_orientation".into(), self.float()?);
        }
        if movement & 0x0020_0000 != 0 {
            fields.insert("pitch".into(), self.float()?);
        }
        fields.insert("fall_time".into(), Field::TimeMs(self.u32()?.into()));
        if movement & 0x2000 != 0 {
            for name in ["jump_velocity", "jump_sin", "jump_cos", "jump_speed"] {
                fields.insert(name.into(), self.float()?);
            }
        }
        if movement & 0x0400_0000 != 0 {
            fields.insert("spline_elevation".into(), self.float()?);
        }
        Ok((movement, fields))
    }

    fn targets(&mut self) -> Result<Field> {
        let flags = u16::from_le_bytes(self.bytes()?);
        let mut fields = BTreeMap::from([("flags".into(), Field::Unsigned(flags.into()))]);
        for (bits, name) in [(0x0002, "unit"), (0x0880, "object"), (0x1010, "item")] {
            if flags & bits != 0 {
                fields.insert(name.into(), self.packed_guid()?);
            }
        }
        for (bits, name) in [(0x20, "source"), (0x40, "destination")] {
            if flags & bits != 0 {
                fields.insert(name.into(), self.vector()?);
            }
        }
        if flags & 0x2000 != 0 {
            fields.insert("text".into(), Field::Text(self.text()?));
        }
        if flags & 0x8200 != 0 {
            fields.insert("corpse".into(), self.packed_guid()?);
        }
        Ok(Field::Object(fields))
    }

    fn movement(&mut self) -> Result<Field> {
        let flags = self.u8()?;
        let mut fields = BTreeMap::from([("update_flags".into(), Field::Unsigned(flags.into()))]);
        if flags & 0x20 != 0 {
            let (movement, info) = self.movement_info()?;
            fields.extend(info);
            for name in [
                "walk_speed",
                "run_speed",
                "back_speed",
                "swim_speed",
                "swim_back_speed",
                "turn_rate",
            ] {
                fields.insert(name.into(), self.float()?);
            }
            if movement & 0x0040_0000 != 0 {
                let spline = self.u32()?;
                fields.insert("spline_flags".into(), Field::Unsigned(spline.into()));
                if spline & 0x0004_0000 != 0 {
                    fields.insert("facing_angle".into(), self.float()?);
                } else if spline & 0x0002_0000 != 0 {
                    fields.insert(
                        "facing_target".into(),
                        Field::Guid(u64::from_le_bytes(self.bytes()?)),
                    );
                } else if spline & 0x0001_0000 != 0 {
                    fields.insert("facing_point".into(), self.vector()?);
                }
                fields.insert("elapsed".into(), Field::TimeMs(self.u32()?.into()));
                fields.insert("duration".into(), Field::TimeMs(self.u32()?.into()));
                fields.insert("spline_id".into(), Field::Unsigned(self.u32()?.into()));
                fields.insert("points".into(), self.vectors()?);
                fields.insert("destination".into(), self.vector()?);
            }
        } else if flags & 0x40 != 0 {
            fields.insert("position".into(), self.vector()?);
            fields.insert("orientation".into(), self.float()?);
        }
        for (mask, name) in [(0x08, "high_guid"), (0x10, "all")] {
            if flags & mask != 0 {
                fields.insert(name.into(), Field::Unsigned(self.u32()?.into()));
            }
        }
        if flags & 0x04 != 0 {
            fields.insert("target".into(), self.packed_guid()?);
        }
        if flags & 0x02 != 0 {
            fields.insert("transport_time".into(), Field::Unsigned(self.u32()?.into()));
        }
        Ok(Field::Object(fields))
    }

    fn counted_text(&mut self) -> Result<Field> {
        let size = self.u32()? as usize;
        let before = self.0.len();
        let text = self.text()?;
        ensure!(
            before - self.0.len() == size,
            "chat text length differs from its prefix"
        );
        Ok(Field::Text(text))
    }

    fn text(&mut self) -> Result<String> {
        let end = self
            .0
            .iter()
            .position(|&byte| byte == 0)
            .context("unterminated text field")?;
        let value = std::str::from_utf8(&self.0[..end])
            .context("non-UTF-8 text field")?
            .to_owned();
        self.0 = &self.0[end + 1..];
        Ok(value)
    }

    fn i32(&mut self) -> Result<Field> {
        Ok(Field::Signed(i32::from_le_bytes(self.bytes()?).into()))
    }

    fn unsigned_fields(
        &mut self,
        fields: &mut BTreeMap<String, Field>,
        names: &[&str],
    ) -> Result<()> {
        for name in names {
            fields.insert((*name).into(), Field::Unsigned(self.u32()?.into()));
        }
        Ok(())
    }

    /// The head of an item, creature or game object query response. The high bit marks an entry
    /// the server does not know, and nothing follows it.
    fn query_entry(&mut self, fields: &mut BTreeMap<String, Field>) -> Result<bool> {
        let entry = self.u32()?;
        fields.insert(
            "entry".into(),
            Field::Unsigned((entry & 0x7fff_ffff).into()),
        );
        let missing = entry & 0x8000_0000 != 0;
        fields.insert("missing".into(), Field::Unsigned(missing.into()));
        Ok(!missing)
    }

    /// The name and the three alternative names of a query response.
    fn names(&mut self, fields: &mut BTreeMap<String, Field>) -> Result<()> {
        for name in ["name", "name2", "name3", "name4"] {
            fields.insert(name.into(), Field::Text(self.text()?));
        }
        Ok(())
    }

    fn item_template(&mut self, fields: &mut BTreeMap<String, Field>) -> Result<()> {
        self.unsigned_fields(fields, &["class", "subclass"])?;
        self.names(fields)?;
        self.unsigned_fields(
            fields,
            &[
                "display",
                "quality",
                "flags",
                "buy_price",
                "sell_price",
                "inventory_type",
                "allowable_class",
                "allowable_race",
                "item_level",
                "required_level",
                "required_skill",
                "required_skill_rank",
                "required_spell",
                "required_honor_rank",
                "required_city_rank",
                "required_reputation_faction",
                "required_reputation_rank",
                "max_count",
                "stackable",
                "container_slots",
            ],
        )?;
        let mut stats = Vec::new();
        for _ in 0..10 {
            stats.push(Field::Object(BTreeMap::from([
                ("type".into(), Field::Unsigned(self.u32()?.into())),
                ("value".into(), self.i32()?),
            ])));
        }
        fields.insert("stats".into(), Field::List(stats));
        let mut damage = Vec::new();
        for _ in 0..5 {
            damage.push(Field::Object(BTreeMap::from([
                ("minimum".into(), self.float()?),
                ("maximum".into(), self.float()?),
                ("school".into(), Field::Unsigned(self.u32()?.into())),
            ])));
        }
        fields.insert("damage".into(), Field::List(damage));
        self.unsigned_fields(
            fields,
            &[
                "armor",
                "holy_resistance",
                "fire_resistance",
                "nature_resistance",
                "frost_resistance",
                "shadow_resistance",
                "arcane_resistance",
                "delay",
                "ammo_type",
            ],
        )?;
        fields.insert("ranged_range".into(), self.float()?);
        let mut spells = Vec::new();
        for _ in 0..5 {
            let mut spell = BTreeMap::new();
            self.unsigned_fields(&mut spell, &["spell", "trigger"])?;
            for name in ["charges", "cooldown"] {
                spell.insert(name.into(), self.i32()?);
            }
            spell.insert("category".into(), Field::Unsigned(self.u32()?.into()));
            spell.insert("category_cooldown".into(), self.i32()?);
            spells.push(Field::Object(spell));
        }
        fields.insert("spells".into(), Field::List(spells));
        self.unsigned_fields(fields, &["bonding"])?;
        fields.insert("description".into(), Field::Text(self.text()?));
        self.unsigned_fields(
            fields,
            &[
                "page_text",
                "language",
                "page_material",
                "start_quest",
                "lock",
                "material",
                "sheath",
                "random_property",
                "block",
                "item_set",
                "max_durability",
                "area",
                "map",
                "bag_family",
            ],
        )
    }

    fn float(&mut self) -> Result<Field> {
        let value = f32::from_le_bytes(self.bytes()?);
        if !value.is_finite() {
            bail!("non-finite packet field");
        }
        Ok(Field::Float(f64::from(value)))
    }

    /// Where an online friend is, in a friend list row or a friend status.
    fn presence(&mut self, fields: &mut BTreeMap<String, Field>) -> Result<()> {
        for name in ["area", "level", "class"] {
            fields.insert(name.into(), Field::Unsigned(self.u32()?.into()));
        }
        Ok(())
    }
}

/// Group, guild and petition replies. Returns false for any other opcode.
fn party_and_guild(
    opcode: u16,
    body: &mut Body<'_>,
    fields: &mut BTreeMap<String, Field>,
) -> Result<bool> {
    let mut set = |name: &str, value: Field| {
        fields.insert(name.into(), value);
    };
    match opcode {
        0x0055 => {
            set("guild", body.uint32()?);
            set("name", body.string()?);
            set(
                "rank_names",
                Field::List((0..10).map(|_| body.string()).collect::<Result<_>>()?),
            );
            for name in [
                "emblem_style",
                "emblem_color",
                "border_style",
                "border_color",
                "background_color",
            ] {
                set(name, body.i32()?);
            }
        }
        0x006f | 0x0074 | 0x0079 | 0x0086 => set("name", body.string()?),
        0x0077 | 0x007c => (),
        0x007d => {
            set("group_type", body.uint8()?);
            set("own_flags", body.uint8()?);
            let count = body.u32()?;
            ensure!(count <= 40, "invalid group member count");
            let mut members = Vec::new();
            for _ in 0..count {
                members.push(Field::Object(BTreeMap::from([
                    ("name".into(), body.string()?),
                    ("guid".into(), body.guid()?),
                    ("online".into(), body.uint8()?),
                    ("flags".into(), body.uint8()?),
                ])));
            }
            set("member_count", Field::Unsigned(count.into()));
            set("members", Field::List(members));
            set("leader", body.guid()?);
            if count > 0 {
                set("loot_method", body.uint8()?);
                set("looter", body.guid()?);
                set("loot_threshold", body.uint8()?);
                set("dungeon_difficulty", body.uint8()?);
            }
        }
        0x007e | 0x02f2 => member_stats(body, &mut set)?,
        0x007f => {
            set("operation", body.uint32()?);
            set("name", body.string()?);
            set("result", body.uint32()?);
        }
        0x0083 => {
            set("inviter", body.string()?);
            set("guild_name", body.string()?);
        }
        0x0088 => {
            set("name", body.string()?);
            for name in [
                "created_day",
                "created_month",
                "created_year",
                "members",
                "accounts",
            ] {
                set(name, body.uint32()?);
            }
        }
        0x008a => {
            let count = body.u32()?;
            ensure!(count <= 256, "invalid roster member count");
            set("motd", body.string()?);
            set("info", body.string()?);
            let ranks = body.u32()?;
            ensure!(ranks <= 10, "invalid guild rank count");
            set(
                "rank_rights",
                Field::List((0..ranks).map(|_| body.uint32()).collect::<Result<_>>()?),
            );
            let mut members = Vec::new();
            for _ in 0..count {
                let guid = body.guid()?;
                let presence = body.u8()?;
                let mut member = BTreeMap::from([
                    ("guid".into(), guid),
                    ("presence".into(), Field::Unsigned(presence.into())),
                    ("name".into(), body.string()?),
                    ("rank".into(), body.uint32()?),
                    ("level".into(), body.uint8()?),
                    ("class".into(), body.uint8()?),
                    ("zone".into(), body.uint32()?),
                ]);
                if presence == 0 {
                    member.insert("days_offline".into(), body.float()?);
                }
                member.insert("public_note".into(), body.string()?);
                member.insert("officer_note".into(), body.string()?);
                members.push(Field::Object(member));
            }
            set("member_count", Field::Unsigned(count.into()));
            set("members", Field::List(members));
        }
        0x0092 => {
            set("event", body.uint8()?);
            let count = body.u8()?;
            ensure!(count <= 3, "invalid guild event parameter count");
            set(
                "params",
                Field::List((0..count).map(|_| body.string()).collect::<Result<_>>()?),
            );
            if !body.0.is_empty() {
                set("guid", body.guid()?);
            }
        }
        0x0093 => {
            set("command", body.uint32()?);
            set("name", body.string()?);
            set("result", body.uint32()?);
        }
        0x01bc => {
            set("guid", body.guid()?);
            let count = body.u8()?;
            ensure!(count <= 4, "invalid charter offer count");
            let mut offers = Vec::new();
            for _ in 0..count {
                let mut offer = BTreeMap::new();
                for name in ["index", "entry", "display", "cost", "flags"] {
                    offer.insert(name.into(), body.uint32()?);
                }
                offers.push(Field::Object(offer));
            }
            set("offers", Field::List(offers));
        }
        0x01bf => {
            set("item", body.guid()?);
            set("owner", body.guid()?);
            set("petition", body.uint32()?);
            let count = body.u8()?;
            ensure!(count <= 9, "invalid signature count");
            let mut signatures = Vec::new();
            for _ in 0..count {
                signatures.push(Field::Object(BTreeMap::from([
                    ("guid".into(), body.guid()?),
                    ("unknown".into(), body.uint32()?),
                ])));
            }
            set("signature_count", Field::Unsigned(count.into()));
            set("signatures", Field::List(signatures));
        }
        0x01c1 => {
            set("item", body.guid()?);
            set("guid", body.guid()?);
            set("result", body.uint32()?);
        }
        0x01c2 | 0x01f2 => set("guid", body.guid()?),
        0x01c5 | 0x01f1 => set("result", body.uint32()?),
        0x01c7 => {
            set("petition", body.uint32()?);
            set("owner", body.guid()?);
            set("name", body.string()?);
            set("body", body.string()?);
            for name in [
                "flags",
                "min_signatures",
                "max_signatures",
                "deadline",
                "created",
                "guild",
                "classes",
                "races",
            ] {
                set(name, body.uint32()?);
            }
            set(
                "gender",
                Field::Unsigned(u16::from_le_bytes(body.bytes()?).into()),
            );
            for name in ["min_level", "max_level"] {
                set(name, body.uint32()?);
            }
            let count = body.u32()?;
            ensure!(count <= 10, "invalid petition choice count");
            set(
                "choices",
                Field::List((0..count).map(|_| body.string()).collect::<Result<_>>()?),
            );
            set("default_choice", body.uint32()?);
        }
        0x01d5 => {
            set("guid", body.guid()?);
            set("x", body.float()?);
            set("y", body.float()?);
        }
        0x02c1 => {
            set("item", body.guid()?);
            set("name", body.string()?);
        }
        _ => return Ok(false),
    }
    Ok(true)
}

/// Trade, mail and auction house replies. Returns false for any other opcode.
fn trade_mail_and_auction(
    opcode: u16,
    body: &mut Body<'_>,
    fields: &mut BTreeMap<String, Field>,
) -> Result<bool> {
    let mut set = |name: &str, value: Field| {
        fields.insert(name.into(), value);
    };
    match opcode {
        0x0120 => {
            let status = body.u32()?;
            set("status", Field::Unsigned(status.into()));
            match status {
                1 => set("guid", body.guid()?),
                12 => {
                    set("result", body.uint32()?);
                    set("target_result", body.uint8()?);
                    set("limit_category", body.uint32()?);
                }
                22 => set("trade_slot", body.uint8()?),
                _ => (),
            }
        }
        0x0121 => {
            set("trader", body.uint8()?);
            for name in ["slot_count", "enchant_slot_count", "money", "spell"] {
                set(name, body.uint32()?);
            }
            let mut slots = Vec::new();
            for _ in 0..7 {
                let mut slot = BTreeMap::from([("trade_slot".into(), body.uint8()?)]);
                for name in ["entry", "display", "count", "wrapped"] {
                    slot.insert(name.into(), body.uint32()?);
                }
                slot.insert("gift_creator".into(), body.guid()?);
                slot.insert("enchant".into(), body.uint32()?);
                slot.insert("creator".into(), body.guid()?);
                for name in [
                    "charges",
                    "suffix",
                    "random",
                    "lock",
                    "max_durability",
                    "durability",
                ] {
                    slot.insert(name.into(), body.uint32()?);
                }
                slots.push(Field::Object(slot));
            }
            set("slots", Field::List(slots));
        }
        0x0239 => {
            set("mail", body.uint32()?);
            let action = body.u32()?;
            let error = body.u32()?;
            set("action", Field::Unsigned(action.into()));
            set("error", Field::Unsigned(error.into()));
            if error == 1 {
                set("equip_error", body.uint32()?);
            } else if action == 2 {
                set("item", body.uint32()?);
                set("count", body.uint32()?);
            }
        }
        0x023b => {
            let count = body.u8()?;
            let mut mails = Vec::new();
            for _ in 0..count {
                let mut mail = BTreeMap::from([("id".into(), body.uint32()?)]);
                let kind = body.u8()?;
                mail.insert("type".into(), Field::Unsigned(kind.into()));
                match kind {
                    0 => {
                        mail.insert("sender".into(), body.guid()?);
                    }
                    2..=4 => {
                        mail.insert("sender_entry".into(), body.uint32()?);
                    }
                    5 => (),
                    _ => bail!("unknown mail message type {kind}"),
                }
                mail.insert("subject".into(), body.string()?);
                for name in [
                    "text_id",
                    "package",
                    "stationery",
                    "item_entry",
                    "enchant",
                    "random",
                    "suffix",
                ] {
                    mail.insert(name.into(), body.uint32()?);
                }
                mail.insert("item_count".into(), body.uint8()?);
                for name in [
                    "charges",
                    "max_durability",
                    "durability",
                    "money",
                    "cod",
                    "checked",
                ] {
                    mail.insert(name.into(), body.uint32()?);
                }
                mail.insert("days_left".into(), body.float()?);
                mail.insert("template".into(), body.uint32()?);
                mails.push(Field::Object(mail));
            }
            set("mail_count", Field::Unsigned(count.into()));
            set("mails", Field::List(mails));
        }
        0x0244 => {
            set("text_id", body.uint32()?);
            set("text", body.string()?);
        }
        0x0255 => {
            set("guid", body.guid()?);
            set("house", body.uint32()?);
        }
        0x025b => {
            set("auction", body.uint32()?);
            let action = body.u32()?;
            let error = body.u32()?;
            set("action", Field::Unsigned(action.into()));
            set("error", Field::Unsigned(error.into()));
            match error {
                0 if action == 2 => set("outbid", body.uint32()?),
                1 => set("equip_error", body.uint32()?),
                5 => {
                    set("bidder", body.guid()?);
                    set("bid", body.uint32()?);
                    set("outbid", body.uint32()?);
                }
                _ => (),
            }
        }
        0x025c | 0x025d | 0x0265 => {
            let count = body.u32()?;
            ensure!(count <= 50, "invalid auction list count");
            let mut auctions = Vec::new();
            for _ in 0..count {
                let mut auction = BTreeMap::new();
                for name in [
                    "auction", "entry", "enchant", "random", "suffix", "count", "charges",
                ] {
                    auction.insert(name.into(), body.uint32()?);
                }
                auction.insert("owner".into(), body.guid()?);
                for name in ["start_bid", "outbid", "buyout"] {
                    auction.insert(name.into(), body.uint32()?);
                }
                auction.insert("time_left".into(), Field::TimeMs(body.u32()?.into()));
                auction.insert("bidder".into(), body.guid()?);
                auction.insert("bid".into(), body.uint32()?);
                auctions.push(Field::Object(auction));
            }
            set("auction_count", Field::Unsigned(count.into()));
            set("auctions", Field::List(auctions));
            set("total", body.uint32()?);
        }
        0x025e => {
            set("house", body.uint32()?);
            set("auction", body.uint32()?);
            set("bidder", body.guid()?);
            for name in ["bid", "outbid", "entry", "random"] {
                set(name, body.uint32()?);
            }
        }
        0x025f => {
            for name in ["auction", "bid", "outbid"] {
                set(name, body.uint32()?);
            }
            set("bidder", body.guid()?);
            for name in ["entry", "random"] {
                set(name, body.uint32()?);
            }
        }
        0x0284 => set("seconds", body.float()?),
        0x0285 => set("value", body.uint32()?),
        0x028d => {
            for name in ["auction", "entry", "random"] {
                set(name, body.uint32()?);
            }
        }
        _ => return Ok(false),
    }
    Ok(true)
}

/// Raid, meeting stone and GM ticket replies. Returns false for any other opcode.
fn raid_stone_and_ticket(
    opcode: u16,
    body: &mut Body<'_>,
    fields: &mut BTreeMap<String, Field>,
) -> Result<bool> {
    let mut set = |name: &str, value: Field| {
        fields.insert(name.into(), value);
    };
    match opcode {
        0x0206 | 0x0208 | 0x0218 | 0x021b => set("result", body.uint32()?),
        0x0212 => {
            let status = body.u32()?;
            set("status", Field::Unsigned(status.into()));
            if status == 6 {
                set("text", body.string()?);
                set("category", body.uint8()?);
                for name in ["age_days", "oldest_age_days", "change_age_days"] {
                    set(name, body.float()?);
                }
                set("escalation", body.uint8()?);
                set("opened", body.uint8()?);
            }
        }
        0x0295 => {
            set("area", body.uint32()?);
            set("status", body.uint8()?);
        }
        0x0297 | 0x0298 => (),
        0x0299 => set("guid", body.guid()?),
        0x02bb => set("reason", body.uint8()?),
        0x02cc => {
            let count = body.u32()?;
            ensure!(count <= 64, "invalid raid instance count");
            let mut instances = Vec::new();
            for _ in 0..count {
                let mut instance = BTreeMap::new();
                for name in ["map", "reset", "instance"] {
                    instance.insert(name.into(), body.uint32()?);
                }
                instances.push(Field::Object(instance));
            }
            set("instance_count", Field::Unsigned(count.into()));
            set("instances", Field::List(instances));
        }
        // Mode 0 is one changed icon, mode 1 every marked icon.
        0x0321 => {
            let mode = body.u8()?;
            ensure!(mode <= 1, "unknown raid target update mode");
            set("mode", Field::Unsigned(mode.into()));
            let mut targets = Vec::new();
            while !body.0.is_empty() {
                targets.push(Field::Object(BTreeMap::from([
                    ("icon".into(), body.uint8()?),
                    ("guid".into(), body.guid()?),
                ])));
            }
            set("targets", Field::List(targets));
        }
        // A request to the group is empty; an answer to the leader names who answered.
        0x0322 => {
            if !body.0.is_empty() {
                set("guid", body.guid()?);
                set("state", body.uint8()?);
            }
        }
        _ => return Ok(false),
    }
    Ok(true)
}

/// `SMSG_PARTY_MEMBER_STATS`: a mask, then one field for each set bit in bit order.
fn member_stats(body: &mut Body<'_>, set: &mut impl FnMut(&str, Field)) -> Result<()> {
    set("guid", body.packed_guid()?);
    let mask = body.u32()?;
    ensure!(mask < 1 << 21, "unknown member stats flag");
    set("mask", Field::Unsigned(mask.into()));
    let has = |bit: u32| mask & (1 << bit) != 0;
    if has(0) {
        set("status", body.uint8()?);
    }
    for (bit, name) in [(1, "health"), (2, "max_health")] {
        if has(bit) {
            set(name, body.uint16()?);
        }
    }
    if has(3) {
        set("power_type", body.uint8()?);
    }
    for (bit, name) in [(4, "power"), (5, "max_power"), (6, "level"), (7, "zone")] {
        if has(bit) {
            set(name, body.uint16()?);
        }
    }
    if has(8) {
        for name in ["x", "y"] {
            set(
                name,
                Field::Signed(i16::from_le_bytes(body.bytes()?).into()),
            );
        }
    }
    if has(9) {
        set("auras", body.auras(32)?);
    }
    if has(10) {
        set("negative_auras", body.auras(16)?);
    }
    if has(11) {
        set("pet_guid", body.guid()?);
    }
    if has(12) {
        set("pet_name", body.string()?);
    }
    for (bit, name) in [
        (13, "pet_model"),
        (14, "pet_health"),
        (15, "pet_max_health"),
    ] {
        if has(bit) {
            set(name, body.uint16()?);
        }
    }
    if has(16) {
        set("pet_power_type", body.uint8()?);
    }
    for (bit, name) in [(17, "pet_power"), (18, "pet_max_power")] {
        if has(bit) {
            set(name, body.uint16()?);
        }
    }
    if has(19) {
        set("pet_auras", body.auras(32)?);
    }
    if has(20) {
        set("pet_negative_auras", body.auras(16)?);
    }
    Ok(())
}

/// Decodes an undeclared packet that an Equivalence Rule limits by subject, so only its subject
/// matters. A spell execute log whose effects are well formed up to an effect kind this decoder
/// does not know still names its caster and spell. Any other spell log that fails to decode stays
/// malformed, and a declared one always needs `decode`.
pub fn decode_unexpected(opcode: u16, body: &[u8]) -> Result<Packet> {
    let error = match decode(opcode, body) {
        Ok(packet) => return Ok(packet),
        Err(error) => error,
    };
    if opcode != 0x024c {
        return Err(error);
    }
    let unknown_effect = |body: &[u8]| -> Result<Option<Packet>> {
        let mut body = Body(body);
        let mut fields = BTreeMap::new();
        fields.insert("caster".into(), body.packed_guid()?);
        fields.insert("spell".into(), Field::Unsigned(body.u32()?.into()));
        let count = body.u32()?;
        ensure!(count <= 3, "too many spell execute effects");
        for _ in 0..count {
            if body.u32()? != 24 {
                return Ok(Some(Packet { opcode, fields }));
            }
            let count = body.u32()?;
            body.records(count, &["entry"])?;
        }
        Ok(None)
    };
    match unknown_effect(body) {
        Ok(Some(packet)) => Ok(packet),
        _ => Err(error),
    }
}

/// Decodes a plaintext body. Unknown opcodes and trailing bytes fail instead of becoming opaque data.
pub fn decode(opcode: u16, body: &[u8]) -> Result<Packet> {
    if opcode == 0x01f6 {
        let declared = body.get(..4).context("truncated compressed size")?;
        let declared = u32::from_le_bytes(declared.try_into()?) as usize;
        ensure!(
            declared <= 8 * 1024 * 1024,
            "compressed update exceeds 8 MiB"
        );
        let mut output = Vec::with_capacity(declared + 1);
        let mut decoder = flate2::Decompress::new(true);
        let status =
            decoder.decompress_vec(&body[4..], &mut output, flate2::FlushDecompress::Finish)?;
        ensure!(
            status == flate2::Status::StreamEnd
                && output.len() == declared
                && decoder.total_in() as usize == body.len() - 4,
            "invalid compressed update"
        );
        return decode(0x00a9, &output);
    }
    let mut body = Body(body);
    let mut fields = BTreeMap::new();
    match opcode {
        0x019f => {
            fields.insert(
                "guid".into(),
                Field::Guid(u64::from_le_bytes(body.bytes()?)),
            );
            let count = body.u8()?;
            fields.insert(
                "items".into(),
                body.records(
                    u32::from(count),
                    &[
                        "slot",
                        "entry",
                        "display",
                        "stock",
                        "price",
                        "durability",
                        "buy_count",
                    ],
                )?,
            );
            if count == 0 {
                fields.insert("reason".into(), Field::Unsigned(body.u8()?.into()));
            }
        }
        0x01a4 => {
            fields.insert(
                "guid".into(),
                Field::Guid(u64::from_le_bytes(body.bytes()?)),
            );
            for name in ["slot", "stock", "count"] {
                fields.insert(name.into(), Field::Unsigned(body.u32()?.into()));
            }
        }
        0x01a5 => {
            fields.insert(
                "guid".into(),
                Field::Guid(u64::from_le_bytes(body.bytes()?)),
            );
            fields.insert("entry".into(), Field::Unsigned(body.u32()?.into()));
            fields.insert("reason".into(), Field::Unsigned(body.u8()?.into()));
        }
        0x01a1 => {
            fields.insert(
                "guid".into(),
                Field::Guid(u64::from_le_bytes(body.bytes()?)),
            );
            fields.insert(
                "item".into(),
                Field::Guid(u64::from_le_bytes(body.bytes()?)),
            );
            fields.insert("reason".into(), Field::Unsigned(body.u8()?.into()));
        }
        0x0160 => {
            fields.insert(
                "guid".into(),
                Field::Guid(u64::from_le_bytes(body.bytes()?)),
            );
            let loot_type = body.u8()?;
            fields.insert("loot_type".into(), Field::Unsigned(loot_type.into()));
            if loot_type == 0 {
                fields.insert("error".into(), Field::Unsigned(body.u8()?.into()));
            } else {
                fields.insert("gold".into(), Field::Unsigned(body.u32()?.into()));
                let count = body.u8()?;
                ensure!(
                    usize::from(count) <= body.0.len() / 22,
                    "invalid loot item count"
                );
                let mut items = Vec::new();
                for _ in 0..count {
                    let mut item = BTreeMap::new();
                    item.insert("slot".into(), Field::Unsigned(body.u8()?.into()));
                    for name in ["entry", "count", "display", "unknown", "random_property"] {
                        item.insert(name.into(), Field::Unsigned(body.u32()?.into()));
                    }
                    item.insert("slot_type".into(), Field::Unsigned(body.u8()?.into()));
                    items.push(Field::Object(item));
                }
                fields.insert("items".into(), Field::List(items));
            }
        }
        0x0161 => {
            fields.insert(
                "guid".into(),
                Field::Guid(u64::from_le_bytes(body.bytes()?)),
            );
            fields.insert("result".into(), Field::Unsigned(body.u8()?.into()));
        }
        0x0162 => {
            fields.insert("slot".into(), Field::Unsigned(body.u8()?.into()));
        }
        // SMSG_LOOT_ROLL_WON, SMSG_LOOT_START_ROLL and SMSG_LOOT_ROLL name a corpse and slot.
        0x029f | 0x02a1 | 0x02a2 => {
            let mut set = |name: &str, value| fields.insert(name.into(), value);
            set("guid", body.guid()?);
            set("slot", body.uint32()?);
            if opcode == 0x02a2 {
                set("roller", body.guid()?);
            }
            for name in ["entry", "suffix", "random_property"] {
                set(name, body.uint32()?);
            }
            if opcode == 0x029f {
                set("winner", body.guid()?);
            }
            if opcode == 0x02a1 {
                set("countdown", body.uint32()?);
            } else {
                // 1 through 100 is a die roll. 0 announces a need vote and 128 a pass or greed.
                let roll = body.u8()?;
                let name = if (1..=100).contains(&roll) {
                    "die_roll"
                } else {
                    "roll_marker"
                };
                set(name, Field::Unsigned(roll.into()));
                set("roll_type", body.uint8()?);
            }
        }
        0x02a4 => {
            let count = body.u8()?;
            ensure!(count <= 40, "invalid master loot candidate count");
            let looters = (0..count).map(|_| body.guid()).collect::<Result<_>>()?;
            fields.insert("looters".into(), Field::List(looters));
        }
        0x0165 => (),
        0x0166 => {
            fields.insert(
                "guid".into(),
                Field::Guid(u64::from_le_bytes(body.bytes()?)),
            );
            for name in ["received", "created", "show"] {
                fields.insert(name.into(), Field::Unsigned(body.u32()?.into()));
            }
            fields.insert("bag".into(), Field::Unsigned(body.u8()?.into()));
            for name in ["slot", "entry", "suffix", "random_property", "count"] {
                fields.insert(name.into(), Field::Unsigned(body.u32()?.into()));
            }
        }
        0x0063 => {
            let listed = body.u32()?;
            ensure!(listed <= 50, "invalid Who list count");
            fields.insert("online".into(), Field::Unsigned(body.u32()?.into()));
            let mut players = Vec::new();
            for _ in 0..listed {
                let mut player = BTreeMap::new();
                for name in ["name", "guild"] {
                    player.insert(name.into(), Field::Text(body.text()?));
                }
                for name in ["level", "class", "race", "zone"] {
                    player.insert(name.into(), Field::Unsigned(body.u32()?.into()));
                }
                players.push(Field::Object(player));
            }
            fields.insert("players".into(), Field::List(players));
        }
        0x0067 => {
            let count = body.u8()?;
            let mut friends = Vec::new();
            for _ in 0..count {
                let mut friend = BTreeMap::from([("guid".to_owned(), body.guid()?)]);
                let status = body.u8()?;
                friend.insert("status".into(), Field::Unsigned(status.into()));
                if status != 0 {
                    body.presence(&mut friend)?;
                }
                friends.push(Field::Object(friend));
            }
            fields.insert("friends".into(), Field::List(friends));
        }
        0x0068 => {
            let result = body.u8()?;
            ensure!(result <= 0x11, "invalid friend result");
            fields.insert("result".into(), Field::Unsigned(result.into()));
            fields.insert("guid".into(), body.guid()?);
            // Only ONLINE and ADDED_ONLINE carry where the friend is.
            if matches!(result, 2 | 6) {
                fields.insert("status".into(), Field::Unsigned(body.u8()?.into()));
                body.presence(&mut fields)?;
            }
        }
        0x006b => {
            let count = body.u8()?;
            let ignored = (0..count)
                .map(|_| body.guid())
                .collect::<Result<Vec<_>>>()?;
            fields.insert("ignored".into(), Field::List(ignored));
        }
        0x0099 => {
            let notice = body.u8()?;
            ensure!(notice <= 0x1f, "invalid channel notice");
            fields.insert("notice".into(), Field::Unsigned(notice.into()));
            fields.insert("channel".into(), Field::Text(body.text()?));
            match notice {
                0x00 | 0x01 | 0x07 | 0x08 | 0x0d..=0x10 | 0x17 | 0x18 => {
                    fields.insert("guid".into(), body.guid()?);
                }
                0x02 => {
                    for name in ["flags", "unused"] {
                        fields.insert(name.into(), Field::Unsigned(body.u32()?.into()));
                    }
                }
                0x09 | 0x0b | 0x16 | 0x1d | 0x1e => {
                    fields.insert("name".into(), Field::Text(body.text()?));
                }
                0x0c => {
                    fields.insert("guid".into(), body.guid()?);
                    for name in ["old_flags", "new_flags"] {
                        fields.insert(name.into(), Field::Unsigned(body.u8()?.into()));
                    }
                }
                0x12 | 0x14 | 0x15 => {
                    fields.insert("guid".into(), body.guid()?);
                    fields.insert("actor".into(), body.guid()?);
                }
                _ => (),
            }
        }
        0x009b => {
            fields.insert("channel".into(), Field::Text(body.text()?));
            fields.insert("flags".into(), Field::Unsigned(body.u8()?.into()));
            let count = body.u32()?;
            ensure!(
                count <= 256 && count as usize <= body.0.len() / 9,
                "invalid channel member count"
            );
            let mut members = Vec::new();
            for _ in 0..count {
                let member = BTreeMap::from([
                    ("guid".to_owned(), body.guid()?),
                    ("flags".to_owned(), Field::Unsigned(body.u8()?.into())),
                ]);
                members.push(Field::Object(member));
            }
            fields.insert("members".into(), Field::List(members));
        }
        0x0105 => {
            fields.insert("guid".into(), body.guid()?);
            for name in ["text_emote", "emote_num"] {
                fields.insert(name.into(), Field::Unsigned(body.u32()?.into()));
            }
            // The target's name; its length counts the NUL.
            fields.insert("name".into(), body.counted_text()?);
        }
        0x0115 => {
            fields.insert("guid".into(), body.guid()?);
        }
        0x0167 => {
            for name in ["flag", "initiator"] {
                fields.insert(name.into(), body.guid()?);
            }
        }
        0x016a => {
            let ended = body.u8()?;
            ensure!(ended <= 1, "invalid duel completion flag");
            fields.insert("ended".into(), Field::Unsigned(ended.into()));
        }
        0x016b => {
            let fled = body.u8()?;
            ensure!(fled <= 1, "invalid duel winner reason");
            fields.insert("fled".into(), Field::Unsigned(fled.into()));
            for name in ["winner", "loser"] {
                fields.insert(name.into(), Field::Text(body.text()?));
            }
        }
        0x02a9 => {
            fields.insert("name".into(), Field::Text(body.text()?));
        }
        0x02b7 => {
            fields.insert("countdown_ms".into(), Field::Unsigned(body.u32()?.into()));
        }
        0x0096 => {
            let kind = body.u8()?;
            fields.insert("kind".into(), Field::Unsigned(kind.into()));
            fields.insert("language".into(), Field::Unsigned(body.u32()?.into()));
            match kind {
                0 | 1 | 5 => {
                    fields.insert(
                        "guid".into(),
                        Field::Guid(u64::from_le_bytes(body.bytes()?)),
                    );
                    fields.insert(
                        "sender".into(),
                        Field::Guid(u64::from_le_bytes(body.bytes()?)),
                    );
                }
                0x0b | 0x0c => {
                    fields.insert(
                        "guid".into(),
                        Field::Guid(u64::from_le_bytes(body.bytes()?)),
                    );
                    fields.insert("name".into(), body.counted_text()?);
                    fields.insert(
                        "target".into(),
                        Field::Guid(u64::from_le_bytes(body.bytes()?)),
                    );
                }
                0x0d | 0x1a => {
                    fields.insert("name".into(), body.counted_text()?);
                    fields.insert(
                        "target".into(),
                        Field::Guid(u64::from_le_bytes(body.bytes()?)),
                    );
                }
                0x0e => {
                    fields.insert("channel".into(), Field::Text(body.text()?));
                    fields.insert("rank".into(), Field::Unsigned(body.u32()?.into()));
                    fields.insert(
                        "guid".into(),
                        Field::Guid(u64::from_le_bytes(body.bytes()?)),
                    );
                }
                _ => {
                    fields.insert(
                        "guid".into(),
                        Field::Guid(u64::from_le_bytes(body.bytes()?)),
                    );
                }
            }
            fields.insert("text".into(), body.counted_text()?);
            fields.insert("tag".into(), Field::Unsigned(body.u8()?.into()));
        }
        0x018d => {
            fields.insert(
                "guid".into(),
                Field::Guid(u64::from_le_bytes(body.bytes()?)),
            );
            fields.insert("entry".into(), Field::Unsigned(body.u32()?.into()));
            fields.insert("title".into(), Field::Text(body.text()?));
            fields.insert("text".into(), Field::Text(body.text()?));
            fields.insert("auto_finish".into(), Field::Unsigned(body.u32()?.into()));
            let emotes = body.u32()?;
            fields.insert("emotes".into(), body.records(emotes, &["delay", "emote"])?);
            let choices = body.u32()?;
            fields.insert(
                "choices".into(),
                body.records(choices, &["entry", "count", "display"])?,
            );
            let rewards = body.u32()?;
            fields.insert(
                "rewards".into(),
                body.records(rewards, &["entry", "count", "display"])?,
            );
            for name in ["money", "flags", "spell"] {
                fields.insert(name.into(), Field::Unsigned(body.u32()?.into()));
            }
        }
        0x018b => {
            fields.insert(
                "guid".into(),
                Field::Guid(u64::from_le_bytes(body.bytes()?)),
            );
            fields.insert("entry".into(), Field::Unsigned(body.u32()?.into()));
            fields.insert("title".into(), Field::Text(body.text()?));
            fields.insert("text".into(), Field::Text(body.text()?));
            for name in ["delay", "emote", "close_on_cancel", "money"] {
                fields.insert(name.into(), Field::Unsigned(body.u32()?.into()));
            }
            let items = body.u32()?;
            fields.insert(
                "items".into(),
                body.records(items, &["entry", "count", "display"])?,
            );
            for name in [
                "completion_1",
                "completion_2",
                "completion_3",
                "completion_4",
            ] {
                fields.insert(name.into(), Field::Unsigned(body.u32()?.into()));
            }
        }
        0x0191 => {
            for name in ["entry", "unknown", "xp", "money"] {
                fields.insert(name.into(), Field::Unsigned(body.u32()?.into()));
            }
            let rewards = body.u32()?;
            fields.insert(
                "rewards".into(),
                body.records(rewards, &["entry", "count"])?,
            );
        }
        0x0124 => {
            let count = body.u32()?;
            ensure!(count <= 256, "too many faction standings");
            let mut standings = Vec::new();
            for _ in 0..count {
                standings.push(Field::Object(BTreeMap::from([
                    ("index".into(), Field::Unsigned(body.u32()?.into())),
                    ("standing".into(), body.i32()?),
                ])));
            }
            fields.insert("standings".into(), Field::List(standings));
        }
        0x032f => {
            fields.insert("victim".into(), body.guid()?);
            fields.insert("spell".into(), body.uint32()?);
        }
        0x01d9 => {
            body.unsigned_fields(&mut fields, &["timer", "remaining", "duration"])?;
            fields.insert("scale".into(), body.i32()?);
            fields.insert("paused".into(), body.uint8()?);
            fields.insert("spell".into(), body.uint32()?);
        }
        0x01db => {
            fields.insert("timer".into(), body.uint32()?);
        }
        0x01d4 => {
            // SMSG_LEVELUP_INFO carries all five power gains, even for non-mana classes.
            for name in [
                "level",
                "health",
                "mana",
                "rage",
                "focus",
                "energy",
                "happiness",
                "strength",
                "agility",
                "stamina",
                "intellect",
                "spirit",
            ] {
                fields.insert(name.into(), body.uint32()?);
            }
        }
        0x01d0 => {
            fields.insert(
                "guid".into(),
                Field::Guid(u64::from_le_bytes(body.bytes()?)),
            );
            fields.insert("xp".into(), Field::Unsigned(body.u32()?.into()));
            let kind = body.u8()?;
            ensure!(kind <= 1, "invalid XP gain kind");
            fields.insert("kind".into(), Field::Unsigned(kind.into()));
            if kind == 0 {
                fields.insert("base_xp".into(), Field::Unsigned(body.u32()?.into()));
                fields.insert("group_bonus".into(), body.float()?);
            }
        }
        0x012a => {
            fields.insert("spec".into(), Field::Unsigned(body.u8()?.into()));
            let count = u16::from_le_bytes(body.bytes()?);
            let mut spells = Vec::new();
            for _ in 0..count {
                spells.push(Field::Object(BTreeMap::from([
                    (
                        "id".into(),
                        Field::Unsigned(u16::from_le_bytes(body.bytes()?).into()),
                    ),
                    (
                        "slot".into(),
                        Field::Signed(i16::from_le_bytes(body.bytes()?).into()),
                    ),
                ])));
            }
            fields.insert("spells".into(), Field::List(spells));
            let count = u16::from_le_bytes(body.bytes()?);
            let mut cooldowns = Vec::new();
            for _ in 0..count {
                let mut cooldown = BTreeMap::new();
                for name in ["spell", "item", "category"] {
                    cooldown.insert(
                        name.into(),
                        Field::Unsigned(u16::from_le_bytes(body.bytes()?).into()),
                    );
                }
                for name in ["recovery", "category_recovery"] {
                    cooldown.insert(name.into(), body.i32()?);
                }
                cooldowns.push(Field::Object(cooldown));
            }
            fields.insert("cooldowns".into(), Field::List(cooldowns));
        }
        0x012b => {
            fields.insert("spell".into(), Field::Unsigned(body.u32()?.into()));
        }
        0x024c => {
            fields.insert("caster".into(), body.packed_guid()?);
            fields.insert("spell".into(), Field::Unsigned(body.u32()?.into()));
            let count = body.u32()?;
            ensure!(count <= 3, "too many spell execute effects");
            let mut effects = Vec::new();
            for _ in 0..count {
                let kind = body.u32()?;
                let count = body.u32()?;
                // Create Item logs item entries; summoning, dismissing and threat log the unit.
                let logged = match kind {
                    // Power Drain logs what it took from the unit.
                    8 => {
                        ensure!(count <= 16, "too many spell execute targets");
                        let drains = (0..count)
                            .map(|_| {
                                Ok(Field::Object(BTreeMap::from([
                                    (
                                        "target".into(),
                                        Field::Guid(u64::from_le_bytes(body.bytes()?)),
                                    ),
                                    ("amount".into(), Field::Unsigned(body.u32()?.into())),
                                    ("power".into(), Field::Unsigned(body.u32()?.into())),
                                    ("multiplier".into(), Field::Unsigned(body.u32()?.into())),
                                ])))
                            })
                            .collect::<Result<_>>()?;
                        ("drains", Field::List(drains))
                    }
                    10 | 30 | 67 => {
                        ensure!(count <= 16, "too many spell execute targets");
                        let targets = (0..count)
                            .map(|_| {
                                let guid = body.guid()?;
                                let amount = body.uint32()?;
                                let detail = if kind == 30 {
                                    ("power", body.uint32()?)
                                } else {
                                    let critical = body.u8()?;
                                    ensure!(critical <= 1, "invalid critical flag");
                                    ("critical", Field::Unsigned(critical.into()))
                                };
                                Ok(Field::Object(BTreeMap::from([
                                    ("guid".into(), guid),
                                    ("amount".into(), amount),
                                    (detail.0.into(), detail.1),
                                ])))
                            })
                            .collect::<Result<_>>()?;
                        ("targets", Field::List(targets))
                    }
                    24 => ("items", body.records(count, &["entry"])?),
                    28 | 38 | 50 | 56 | 63 | 79 | 87..=90 | 102 | 104 | 108 => {
                        ensure!(count <= 16, "too many spell execute targets");
                        let targets = (0..count)
                            .map(|_| Ok(Field::Guid(u64::from_le_bytes(body.bytes()?))))
                            .collect::<Result<_>>()?;
                        ("targets", Field::List(targets))
                    }
                    _ => bail!("unsupported spell execute effect"),
                };
                effects.push(Field::Object(BTreeMap::from([
                    ("kind".into(), Field::Unsigned(kind.into())),
                    (logged.0.into(), logged.1),
                ])));
            }
            fields.insert("effects".into(), Field::List(effects));
        }
        0x0130 => {
            fields.insert("spell".into(), Field::Unsigned(body.u32()?.into()));
            let result = body.u8()?;
            ensure!(result <= 2, "invalid cast result");
            fields.insert("result".into(), Field::Unsigned(result.into()));
            if result == 2 {
                fields.insert("reason".into(), Field::Unsigned(body.u8()?.into()));
                if !body.0.is_empty() {
                    fields.insert("argument_1".into(), Field::Unsigned(body.u32()?.into()));
                }
                if !body.0.is_empty() {
                    fields.insert("argument_2".into(), Field::Unsigned(body.u32()?.into()));
                }
            }
        }
        0x02a6 => {
            fields.insert(
                "guid".into(),
                Field::Guid(u64::from_le_bytes(body.bytes()?)),
            );
            fields.insert("spell".into(), Field::Unsigned(body.u32()?.into()));
        }
        0x02aa => {
            fields.insert(
                "guid".into(),
                Field::Guid(u64::from_le_bytes(body.bytes()?)),
            );
            fields.insert("cost".into(), Field::Unsigned(body.u32()?.into()));
        }
        0x017d => {
            fields.insert(
                "guid".into(),
                Field::Guid(u64::from_le_bytes(body.bytes()?)),
            );
            fields.insert("text_id".into(), Field::Unsigned(body.u32()?.into()));
            let count = body.u32()?;
            ensure!(count <= 32, "invalid gossip option count");
            let mut options = Vec::new();
            for _ in 0..count {
                let mut option = BTreeMap::new();
                option.insert("index".into(), Field::Unsigned(body.u32()?.into()));
                for name in ["icon", "coded"] {
                    option.insert(name.into(), Field::Unsigned(body.u8()?.into()));
                }
                option.insert("text".into(), Field::Text(body.text()?));
                options.push(Field::Object(option));
            }
            fields.insert("options".into(), Field::List(options));
            let count = body.u32()?;
            ensure!(count <= 32, "invalid gossip quest count");
            let mut quests = Vec::new();
            for _ in 0..count {
                let mut quest = BTreeMap::new();
                for name in ["entry", "icon", "level"] {
                    quest.insert(name.into(), Field::Unsigned(body.u32()?.into()));
                }
                quest.insert("title".into(), Field::Text(body.text()?));
                quests.push(Field::Object(quest));
            }
            fields.insert("quests".into(), Field::List(quests));
        }
        0x017e => (),
        0x0180 => {
            fields.insert("text_id".into(), Field::Unsigned(body.u32()?.into()));
            let mut texts = Vec::new();
            for _ in 0..8 {
                let mut text = BTreeMap::new();
                text.insert("probability".into(), body.float()?);
                for name in ["male_text", "female_text"] {
                    text.insert(name.into(), Field::Text(body.text()?));
                }
                text.insert("language".into(), Field::Unsigned(body.u32()?.into()));
                text.insert("emotes".into(), body.records(3, &["delay", "emote"])?);
                texts.push(Field::Object(text));
            }
            fields.insert("texts".into(), Field::List(texts));
        }
        0x0183 => {
            fields.insert(
                "guid".into(),
                Field::Guid(u64::from_le_bytes(body.bytes()?)),
            );
            fields.insert("status".into(), Field::Unsigned(body.u32()?.into()));
        }
        0x0185 => {
            fields.insert(
                "guid".into(),
                Field::Guid(u64::from_le_bytes(body.bytes()?)),
            );
            fields.insert("greeting".into(), Field::Text(body.text()?));
            for name in ["emote_delay", "emote"] {
                fields.insert(name.into(), Field::Unsigned(body.u32()?.into()));
            }
            let count = body.u8()?;
            let mut quests = Vec::new();
            for _ in 0..count {
                let mut quest = BTreeMap::new();
                for name in ["entry", "icon", "level"] {
                    quest.insert(name.into(), Field::Unsigned(body.u32()?.into()));
                }
                quest.insert("title".into(), Field::Text(body.text()?));
                quests.push(Field::Object(quest));
            }
            fields.insert("quests".into(), Field::List(quests));
        }
        0x0188 => {
            fields.insert(
                "guid".into(),
                Field::Guid(u64::from_le_bytes(body.bytes()?)),
            );
            fields.insert("entry".into(), Field::Unsigned(body.u32()?.into()));
            for name in ["title", "details", "objectives"] {
                fields.insert(name.into(), Field::Text(body.text()?));
            }
            fields.insert("auto_finish".into(), Field::Unsigned(body.u32()?.into()));
            for name in ["choices", "rewards"] {
                let count = body.u32()?;
                fields.insert(
                    name.into(),
                    body.records(count, &["entry", "count", "display"])?,
                );
            }
            for name in ["money", "spell"] {
                fields.insert(name.into(), Field::Unsigned(body.u32()?.into()));
            }
            let count = body.u32()?;
            fields.insert("emotes".into(), body.records(count, &["emote", "delay"])?);
        }
        0x0058 => {
            if body.query_entry(&mut fields)? {
                body.item_template(&mut fields)?;
            }
        }
        0x005b => {
            fields.insert("page".into(), Field::Unsigned(body.u32()?.into()));
            fields.insert("text".into(), Field::Text(body.text()?));
            fields.insert("next_page".into(), Field::Unsigned(body.u32()?.into()));
        }
        0x005f => {
            if body.query_entry(&mut fields)? {
                body.unsigned_fields(&mut fields, &["type", "display"])?;
                body.names(&mut fields)?;
                fields.insert("icon".into(), Field::Text(body.text()?));
                fields.insert(
                    "data".into(),
                    Field::List(
                        (0..24)
                            .map(|_| body.u32().map(|v| Field::Unsigned(v.into())))
                            .collect::<Result<_>>()?,
                    ),
                );
            }
        }
        0x0061 => {
            if body.query_entry(&mut fields)? {
                body.names(&mut fields)?;
                fields.insert("subname".into(), Field::Text(body.text()?));
                body.unsigned_fields(
                    &mut fields,
                    &[
                        "type_flags",
                        "type",
                        "family",
                        "rank",
                        "unused",
                        "pet_spell_list",
                        "display",
                    ],
                )?;
                for name in ["civilian", "racial_leader"] {
                    fields.insert(name.into(), Field::Unsigned(body.u8()?.into()));
                }
            }
        }
        0x00ae => {
            for name in ["item", "item_repeat"] {
                fields.insert(name.into(), Field::Guid(u64::from_le_bytes(body.bytes()?)));
            }
        }
        0x00af => {
            fields.insert(
                "item".into(),
                Field::Guid(u64::from_le_bytes(body.bytes()?)),
            );
            fields.insert("reason".into(), Field::Unsigned(body.u8()?.into()));
            fields.insert(
                "item_repeat".into(),
                Field::Guid(u64::from_le_bytes(body.bytes()?)),
            );
        }
        0x00b0 => {
            fields.insert(
                "item".into(),
                Field::Guid(u64::from_le_bytes(body.bytes()?)),
            );
            fields.insert("spell".into(), Field::Unsigned(body.u32()?.into()));
        }
        0x0112 => {
            let reason = body.u8()?;
            fields.insert("reason".into(), Field::Unsigned(reason.into()));
            // 0 is EQUIP_ERR_OK, which carries nothing, and 1 is the level Refusal.
            if reason != 0 {
                if reason == 1 {
                    body.unsigned_fields(&mut fields, &["required_level"])?;
                }
                for name in ["item", "other_item"] {
                    fields.insert(name.into(), Field::Guid(u64::from_le_bytes(body.bytes()?)));
                }
                fields.insert("bag_slot".into(), Field::Unsigned(body.u8()?.into()));
            }
        }
        0x0113 => {
            fields.insert(
                "item".into(),
                Field::Guid(u64::from_le_bytes(body.bytes()?)),
            );
        }
        0x0129 => {
            // 120 buttons, empty ones zero. Keyed by button so one difference stays on it.
            let mut buttons = BTreeMap::new();
            for button in 0..120u8 {
                let packed = body.u32()?;
                if packed != 0 {
                    buttons.insert(
                        format!("button_{button}"),
                        Field::Object(BTreeMap::from([
                            (
                                "action".into(),
                                Field::Unsigned((packed & 0x00ff_ffff).into()),
                            ),
                            ("type".into(), Field::Unsigned((packed >> 24).into())),
                        ])),
                    );
                }
            }
            fields.insert("buttons".into(), Field::Object(buttons));
        }
        0x029d => {
            let state = body.u8()?;
            ensure!(state <= 8, "invalid stand state");
            fields.insert("state".into(), Field::Unsigned(state.into()));
        }
        0x02c5 => {
            fields.insert("entry".into(), Field::Unsigned(body.u32()?.into()));
            fields.insert("name".into(), Field::Text(body.text()?));
        }
        0x005d => {
            for name in [
                "entry",
                "method",
                "level",
                "zone",
                "type",
                "reputation_faction",
                "reputation_value",
                "opposite_faction",
                "opposite_value",
                "next_quest",
                "money",
                "money_max_level",
                "spell",
                "source_item",
                "flags",
            ] {
                fields.insert(name.into(), Field::Unsigned(body.u32()?.into()));
            }
            fields.insert("rewards".into(), body.records(4, &["entry", "count"])?);
            fields.insert("choices".into(), body.records(6, &["entry", "count"])?);
            fields.insert("point_map".into(), Field::Unsigned(body.u32()?.into()));
            fields.insert("point_x".into(), body.float()?);
            fields.insert("point_y".into(), body.float()?);
            fields.insert("point_option".into(), Field::Unsigned(body.u32()?.into()));
            for name in ["title", "objectives", "details", "end"] {
                fields.insert(name.into(), Field::Text(body.text()?));
            }
            fields.insert(
                "requirements".into(),
                body.records(4, &["creature", "creature_count", "item", "item_count"])?,
            );
            fields.insert(
                "objective_text".into(),
                Field::List(
                    (0..4)
                        .map(|_| body.text().map(Field::Text))
                        .collect::<Result<_>>()?,
                ),
            );
        }
        0x02c2 => {
            fields.insert("map".into(), Field::Unsigned(body.u32()?.into()));
            fields.insert("zone".into(), Field::Unsigned(body.u32()?.into()));
            let count = u16::from_le_bytes(body.bytes()?);
            ensure!(
                usize::from(count) <= body.0.len() / 8,
                "invalid world-state count"
            );
            let states = (0..count)
                .map(|_| {
                    Ok(Field::Object(BTreeMap::from([
                        ("id".into(), Field::Unsigned(body.u32()?.into())),
                        ("value".into(), body.i32()?),
                    ])))
                })
                .collect::<Result<Vec<_>>>()?;
            fields.insert("states".into(), Field::List(states));
        }
        0x02c3 => body.unsigned_fields(&mut fields, &["id", "value"])?,
        0x02f4 => {
            fields.insert("weather_type".into(), Field::Unsigned(body.u32()?.into()));
            fields.insert("grade".into(), body.float()?);
            fields.insert("sound".into(), Field::Unsigned(body.u32()?.into()));
            ensure!(
                fields["weather_type"] != Field::Unsigned(0)
                    || (fields["grade"] == Field::Float(0.0)
                        && fields["sound"] == Field::Unsigned(0)),
                "weather type 0 requires grade and sound 0"
            );
            let instant = body.u8()?;
            ensure!(instant <= 1, "invalid weather instant-change flag");
            fields.insert("instant".into(), Field::Unsigned(instant.into()));
        }
        0x02ab => {
            fields.insert("summoner".into(), body.guid()?);
            fields.insert("zone".into(), Field::Unsigned(body.u32()?.into()));
            fields.insert("delay".into(), Field::TimeMs(body.u32()?.into()));
        }
        0x00c7 => {
            fields.insert("guid".into(), body.packed_guid()?);
            fields.insert("counter".into(), Field::Unsigned(body.u32()?.into()));
            fields.extend(body.movement_info()?.1);
        }
        0x00c5 | 0x00b5 | 0x00b7 | 0x00ee => {
            fields.insert("guid".into(), body.packed_guid()?);
            fields.extend(body.movement_info()?.1);
        }
        // Forced root, unroot, water walking and land walking name the mover and a counter.
        0x00de | 0x00df | 0x00e8 | 0x00ea => {
            fields.insert("guid".into(), body.packed_guid()?);
            fields.insert("counter".into(), Field::Unsigned(body.u32()?.into()));
        }
        0x018f => {
            fields.insert("reason".into(), Field::Unsigned(body.u32()?.into()));
        }
        0x0196 | 0x0198 => {
            fields.insert("entry".into(), Field::Unsigned(body.u32()?.into()));
        }
        0x0199 => {
            body.unsigned_fields(&mut fields, &["entry", "target", "count", "required"])?;
            fields.insert("guid".into(), body.guid()?);
        }
        0x019a => {
            for name in ["entry", "count"] {
                fields.insert(name.into(), Field::Unsigned(body.u32()?.into()));
            }
        }
        0x01fc => {
            fields.insert("guid".into(), body.guid()?);
            fields.insert("kind".into(), Field::Unsigned(body.u8()?.into()));
            for name in ["damage", "absorb"] {
                fields.insert(name.into(), Field::Unsigned(body.u32()?.into()));
            }
            fields.insert("resist".into(), body.i32()?);
        }
        0x0216 => {
            let found = body.u8()?;
            ensure!(found <= 1, "invalid corpse query result");
            fields.insert("found".into(), Field::Unsigned(found.into()));
            if found != 0 {
                fields.insert("map".into(), body.i32()?);
                fields.insert("position".into(), body.vector()?);
                fields.insert("corpse_map".into(), Field::Unsigned(body.u32()?.into()));
            }
        }
        0x0269 => {
            fields.insert("delay".into(), Field::Unsigned(body.u32()?.into()));
        }
        0x00b3 => {
            fields.insert("guid".into(), body.guid()?);
            fields.insert("animation".into(), Field::Unsigned(body.u32()?.into()));
        }
        0x0278 => {
            fields.insert("sound".into(), Field::Unsigned(body.u32()?.into()));
            fields.insert("source".into(), body.guid()?);
        }
        0x0276 => {
            fields.insert("guid".into(), body.guid()?);
            fields.insert("message".into(), Field::Unsigned(body.u8()?.into()));
        }
        0x02bd => (),
        0x00cd => {
            fields.insert("guid".into(), body.packed_guid()?);
            fields.extend(body.movement_info()?.1);
            fields.insert("speed".into(), body.float()?);
        }
        0x00e2 | 0x00e6 => {
            fields.insert("guid".into(), body.packed_guid()?);
            fields.insert("counter".into(), Field::Unsigned(body.u32()?.into()));
            fields.insert("speed".into(), body.float()?);
        }
        0x003e => {
            fields.insert("map".into(), Field::Unsigned(body.u32()?.into()));
            for name in ["x", "y", "z", "orientation"] {
                fields.insert(name.into(), body.float()?);
            }
        }
        0x0040 => {
            fields.insert("reason".into(), body.uint8()?);
        }
        0x003f | 0x031e => {
            fields.insert("map".into(), Field::Unsigned(body.u32()?.into()));
        }
        0x032b => {
            fields.insert("has_saves".into(), Field::Unsigned(body.u32()?.into()));
        }
        0x0172 => {
            fields.insert(
                "guid".into(),
                Field::Guid(u64::from_le_bytes(body.bytes()?)),
            );
        }
        0x02b8 => {
            fields.insert("message".into(), body.counted_text()?);
        }
        0x013c => {
            fields.insert(
                "guid".into(),
                Field::Guid(u64::from_le_bytes(body.bytes()?)),
            );
            fields.insert("reaction".into(), Field::Unsigned(body.u32()?.into()));
        }
        0x01f5 => {
            fields.insert("killer".into(), body.guid()?);
            fields.insert("victim".into(), body.guid()?);
        }
        0x0143 => {
            fields.insert(
                "attacker".into(),
                Field::Guid(u64::from_le_bytes(body.bytes()?)),
            );
            fields.insert(
                "victim".into(),
                Field::Guid(u64::from_le_bytes(body.bytes()?)),
            );
        }
        0x0144 => {
            fields.insert("attacker".into(), body.packed_guid()?);
            fields.insert("victim".into(), body.packed_guid()?);
            fields.insert("dead".into(), Field::Unsigned(body.u32()?.into()));
        }
        0x02fe..=0x0301 => {
            fields.insert("guid".into(), body.packed_guid()?);
            fields.insert("speed".into(), body.float()?);
        }
        0x0304 | 0x030d | 0x030e | 0x031a => {
            fields.insert("guid".into(), body.packed_guid()?);
        }
        0x014a => {
            fields.insert("hit_info".into(), Field::Unsigned(body.u32()?.into()));
            fields.insert("attacker".into(), body.packed_guid()?);
            fields.insert("victim".into(), body.packed_guid()?);
            fields.insert("damage".into(), Field::Unsigned(body.u32()?.into()));
            let count = body.u8()?;
            ensure!(count == 1, "white melee needs one damage subrecord");
            fields.insert("school".into(), Field::Unsigned(body.u32()?.into()));
            fields.insert("subdamage_float".into(), body.float()?);
            fields.insert("subdamage".into(), Field::Unsigned(body.u32()?.into()));
            fields.insert("absorbed".into(), Field::Unsigned(body.u32()?.into()));
            fields.insert("resisted".into(), Field::Unsigned(body.u32()?.into()));
            fields.insert("victim_state".into(), Field::Unsigned(body.u32()?.into()));
            fields.insert("unknown".into(), Field::Unsigned(body.u32()?.into()));
            fields.insert("spell".into(), Field::Unsigned(body.u32()?.into()));
            fields.insert("blocked".into(), Field::Unsigned(body.u32()?.into()));
        }
        0x0150 | 0x0151 => {
            fields.insert("target".into(), body.packed_guid()?);
            fields.insert("caster".into(), body.packed_guid()?);
            fields.insert("spell".into(), Field::Unsigned(body.u32()?.into()));
            if opcode == 0x0151 {
                fields.insert("power".into(), Field::Unsigned(body.u32()?.into()));
            }
            fields.insert("amount".into(), Field::Unsigned(body.u32()?.into()));
            if opcode == 0x0150 {
                let critical = body.u8()?;
                ensure!(critical <= 1, "invalid critical flag");
                fields.insert("critical".into(), Field::Unsigned(critical.into()));
            }
        }
        0x014e => (),
        0x0250 => {
            fields.insert("target".into(), body.packed_guid()?);
            fields.insert("caster".into(), body.packed_guid()?);
            fields.insert("spell".into(), Field::Unsigned(body.u32()?.into()));
            fields.insert("damage".into(), Field::Unsigned(body.u32()?.into()));
            fields.insert("school".into(), Field::Unsigned(body.u8()?.into()));
            fields.insert("absorbed".into(), Field::Unsigned(body.u32()?.into()));
            fields.insert("resisted".into(), body.i32()?);
            fields.insert("periodic".into(), Field::Unsigned(body.u8()?.into()));
            fields.insert("unused".into(), Field::Unsigned(body.u8()?.into()));
            fields.insert("blocked".into(), Field::Unsigned(body.u32()?.into()));
            let flags = body.u32()?;
            fields.insert("hit_info".into(), Field::Unsigned(flags.into()));
            let extended = body.u8()?;
            ensure!(extended <= 1, "invalid extended spell damage flag");
            fields.insert("extended".into(), Field::Unsigned(extended.into()));
            if extended == 1 {
                if flags & 1 != 0 {
                    fields.insert("crit_roll".into(), body.float()?);
                    fields.insert("crit_needed".into(), body.float()?);
                }
                if flags & 4 != 0 {
                    fields.insert("hit_roll".into(), body.float()?);
                    fields.insert("hit_needed".into(), body.float()?);
                }
            }
        }
        0x0135 => {
            fields.insert("spell".into(), body.uint32()?);
            fields.insert("caster".into(), body.guid()?);
        }
        0x0137 => {
            fields.insert("slot".into(), Field::Unsigned(body.u8()?.into()));
            fields.insert("duration".into(), Field::TimeMs(body.u32()?.into()));
        }
        0x0139 => {
            fields.insert("spell".into(), Field::Unsigned(body.u32()?.into()));
            fields.insert("duration".into(), Field::TimeMs(body.u32()?.into()));
        }
        0x013a => {
            fields.insert("duration".into(), Field::TimeMs(body.u32()?.into()));
        }
        0x024e => {
            fields.insert("target".into(), body.packed_guid()?);
            fields.insert("caster".into(), body.packed_guid()?);
            fields.insert("spell".into(), Field::Unsigned(body.u32()?.into()));
            ensure!(body.u32()? == 1, "periodic aura log needs one record");
            let aura = body.u32()?;
            fields.insert("aura".into(), Field::Unsigned(aura.into()));
            match aura {
                3 => {
                    for name in ["damage", "school", "absorbed"] {
                        fields.insert(name.into(), Field::Unsigned(body.u32()?.into()));
                    }
                    fields.insert("resisted".into(), body.i32()?);
                }
                64 => {
                    fields.insert("power_type".into(), body.uint32()?);
                    fields.insert("amount".into(), body.uint32()?);
                    fields.insert("multiplier".into(), body.float()?);
                }
                _ => bail!("unsupported periodic aura"),
            }
        }
        0x0330 => {
            fields.insert(
                "caster".into(),
                Field::Guid(u64::from_le_bytes(body.bytes()?)),
            );
            fields.insert("spell".into(), Field::Unsigned(body.u32()?.into()));
            let count = body.u32()?;
            ensure!(
                count as usize <= body.0.len() / 8,
                "invalid chain target count"
            );
            fields.insert(
                "targets".into(),
                Field::List(
                    (0..count)
                        .map(|_| Ok(Field::Guid(u64::from_le_bytes(body.bytes()?))))
                        .collect::<Result<_>>()?,
                ),
            );
        }
        0x016e | 0x016f => {
            fields.insert("result".into(), Field::Unsigned(body.u32()?.into()));
        }
        0x0103 => {
            fields.insert("emote".into(), Field::Unsigned(body.u32()?.into()));
            fields.insert(
                "guid".into(),
                Field::Guid(u64::from_le_bytes(body.bytes()?)),
            );
        }
        0x01d7 => {
            for name in ["caster", "owner"] {
                fields.insert(name.into(), Field::Guid(u64::from_le_bytes(body.bytes()?)));
            }
            for name in ["entry", "enchantment"] {
                fields.insert(name.into(), Field::Unsigned(body.u32()?.into()));
            }
            let affiliation = body.u8()?;
            ensure!(affiliation <= 1, "invalid enchantment log affiliation");
            fields.insert(
                "show_affiliation".into(),
                Field::Unsigned(affiliation.into()),
            );
        }
        0x01eb => {
            fields.insert(
                "item".into(),
                Field::Guid(u64::from_le_bytes(body.bytes()?)),
            );
            fields.insert("slot".into(), Field::Unsigned(body.u32()?.into()));
            fields.insert(
                "duration_seconds".into(),
                Field::Unsigned(body.u32()?.into()),
            );
            fields.insert(
                "owner".into(),
                Field::Guid(u64::from_le_bytes(body.bytes()?)),
            );
        }
        0x0131 | 0x0132 => {
            fields.insert("cast_item".into(), body.packed_guid()?);
            fields.insert("caster".into(), body.packed_guid()?);
            fields.insert("spell".into(), Field::Unsigned(body.u32()?.into()));
            let flags = u16::from_le_bytes(body.bytes()?);
            fields.insert("flags".into(), Field::Unsigned(flags.into()));
            if opcode == 0x0131 {
                fields.insert("duration".into(), Field::TimeMs(body.u32()?.into()));
            } else {
                let hits = body.u8()?;
                fields.insert(
                    "hits".into(),
                    Field::List(
                        (0..hits)
                            .map(|_| Ok(Field::Guid(u64::from_le_bytes(body.bytes()?))))
                            .collect::<Result<_>>()?,
                    ),
                );
                let misses = body.u8()?;
                let mut values = Vec::new();
                for _ in 0..misses {
                    let guid = Field::Guid(u64::from_le_bytes(body.bytes()?));
                    let reason = body.u8()?;
                    let mut miss = BTreeMap::from([
                        ("guid".into(), guid),
                        ("reason".into(), Field::Unsigned(reason.into())),
                    ]);
                    if reason == 11 {
                        miss.insert("reflect".into(), Field::Unsigned(body.u8()?.into()));
                    }
                    values.push(Field::Object(miss));
                }
                fields.insert("misses".into(), Field::List(values));
            }
            fields.insert("targets".into(), body.targets()?);
            if flags & 0x20 != 0 {
                fields.insert("ammo_display".into(), Field::Unsigned(body.u32()?.into()));
                fields.insert("ammo_type".into(), Field::Unsigned(body.u32()?.into()));
            }
        }

        0x01ab => {
            fields.insert(
                "guid".into(),
                Field::Guid(u64::from_le_bytes(body.bytes()?)),
            );
            let known = body.u8()?;
            ensure!(known <= 1, "invalid taxi node status");
            fields.insert("known".into(), Field::Unsigned(known.into()));
        }
        0x01a9 => {
            let show = body.u32()?;
            ensure!(show <= 1, "invalid taxi menu state");
            fields.insert("show".into(), Field::Unsigned(show.into()));
            if show != 0 {
                fields.insert(
                    "guid".into(),
                    Field::Guid(u64::from_le_bytes(body.bytes()?)),
                );
                fields.insert("node".into(), Field::Unsigned(body.u32()?.into()));
                fields.insert(
                    "known_nodes".into(),
                    Field::List(
                        (0..8)
                            .map(|_| body.u32().map(|v| Field::Unsigned(v.into())))
                            .collect::<Result<_>>()?,
                    ),
                );
            }
        }
        0x01ae => {
            fields.insert("result".into(), Field::Unsigned(body.u32()?.into()));
        }
        0x01af => (),
        0x01f8 => {
            fields.insert("area".into(), Field::Unsigned(body.u32()?.into()));
            fields.insert("experience".into(), Field::Unsigned(body.u32()?.into()));
        }
        0x00dd => {
            fields.insert("guid".into(), body.packed_guid()?);
            fields.insert("position".into(), body.vector()?);
            fields.insert("spline_id".into(), Field::Unsigned(body.u32()?.into()));
            let kind = body.u8()?;
            fields.insert("kind".into(), Field::Unsigned(kind.into()));
            match kind {
                0 | 1 => (),
                2 => {
                    fields.insert("facing_point".into(), body.vector()?);
                }
                3 => {
                    fields.insert(
                        "facing_target".into(),
                        Field::Guid(u64::from_le_bytes(body.bytes()?)),
                    );
                }
                4 => {
                    fields.insert("facing_angle".into(), body.float()?);
                }
                _ => bail!("invalid monster move kind"),
            }
            if kind != 1 {
                let flags = body.u32()?;
                fields.insert("flags".into(), Field::Unsigned(flags.into()));
                fields.insert("duration".into(), Field::TimeMs(body.u32()?.into()));
                if flags & 0x200 != 0 {
                    fields.insert("points".into(), body.vectors()?);
                } else {
                    let count = body.u32()?;
                    ensure!((1..=4096).contains(&count), "invalid linear spline count");
                    fields.insert("destination".into(), body.vector()?);
                    fields.insert(
                        "offsets".into(),
                        Field::List(
                            (1..count)
                                .map(|_| body.u32().map(|v| Field::Unsigned(v.into())))
                                .collect::<Result<_>>()?,
                        ),
                    );
                }
            }
        }
        0x00a9 => {
            let count = body.u32()?;
            ensure!(
                count <= 4096 && count as usize <= body.0.len(),
                "invalid object count"
            );
            fields.insert("has_transport".into(), Field::Unsigned(body.u8()?.into()));
            let mut objects = Vec::new();
            for _ in 0..count {
                let kind = body.u8()?;
                let mut object = BTreeMap::from([("kind".into(), Field::Unsigned(kind.into()))]);
                match kind {
                    0..=3 => {
                        object.insert("guid".into(), body.packed_guid()?);
                        if kind >= 2 {
                            object.insert("object_type".into(), Field::Unsigned(body.u8()?.into()));
                        }
                        if kind != 0 {
                            object.insert("movement".into(), body.movement()?);
                        }
                        if kind != 1 {
                            object.insert("values".into(), body.values()?);
                        }
                    }
                    4 | 5 => {
                        let count = body.u32()?;
                        ensure!(
                            count <= 4096 && count as usize <= body.0.len(),
                            "invalid object GUID count"
                        );
                        object.insert(
                            "guids".into(),
                            Field::List(
                                (0..count)
                                    .map(|_| body.packed_guid())
                                    .collect::<Result<_>>()?,
                            ),
                        );
                    }
                    _ => bail!("unknown object update kind"),
                }
                objects.push(Field::Object(object));
            }
            fields.insert("objects".into(), Field::List(objects));
        }
        0x0156 => {
            fields.insert("guid".into(), body.packed_guid()?);
            fields.insert("enabled".into(), Field::Unsigned(body.u8()?.into()));
        }
        0x00aa | 0x0214 | 0x0215 => {
            fields.insert(
                "guid".into(),
                Field::Guid(u64::from_le_bytes(body.bytes()?)),
            );
        }
        0x01b1 => {
            fields.insert(
                "guid".into(),
                Field::Guid(u64::from_le_bytes(body.bytes()?)),
            );
            fields.insert("trainer_type".into(), Field::Unsigned(body.u32()?.into()));
            let count = body.u32()?;
            ensure!(
                count <= 256 && count as usize <= body.0.len() / 38,
                "invalid trainer offer count"
            );
            // Offers are keyed by spell so one offer's difference stays on that offer; "order"
            // keeps the wire order.
            let mut order = Vec::new();
            let mut offers = BTreeMap::new();
            for _ in 0..count {
                let spell = body.u32()?;
                order.push(Field::Unsigned(spell.into()));
                let mut offer =
                    BTreeMap::from([("state".into(), Field::Unsigned(body.u8()?.into()))]);
                for name in ["cost", "profession_can_learn", "profession_first_rank"] {
                    offer.insert(name.into(), Field::Unsigned(body.u32()?.into()));
                }
                offer.insert("level".into(), Field::Unsigned(body.u8()?.into()));
                for name in ["skill", "skill_value"] {
                    offer.insert(name.into(), Field::Unsigned(body.u32()?.into()));
                }
                offer.insert(
                    "required_spells".into(),
                    Field::List(
                        (0..3)
                            .map(|_| body.u32().map(|v| Field::Unsigned(v.into())))
                            .collect::<Result<_>>()?,
                    ),
                );
                ensure!(
                    offers
                        .insert(spell.to_string(), Field::Object(offer))
                        .is_none(),
                    "duplicate trainer offer"
                );
            }
            fields.insert("order".into(), Field::List(order));
            fields.insert("offers".into(), Field::Object(offers));
            fields.insert("greeting".into(), Field::Text(body.text()?));
        }
        0x01b3 | 0x01b4 => {
            fields.insert(
                "guid".into(),
                Field::Guid(u64::from_le_bytes(body.bytes()?)),
            );
            fields.insert("spell".into(), Field::Unsigned(body.u32()?.into()));
            if opcode == 0x01b4 {
                fields.insert("reason".into(), Field::Unsigned(body.u32()?.into()));
            }
        }
        0x01b8 => {
            fields.insert(
                "guid".into(),
                Field::Guid(u64::from_le_bytes(body.bytes()?)),
            );
        }
        0x01ba => {
            fields.insert("result".into(), Field::Unsigned(body.u32()?.into()));
        }

        0x01dd => {
            fields.insert("sequence".into(), Field::Unsigned(body.u32()?.into()));
        }
        // Played time is whole seconds in the world, in total and at the current level.
        0x01cd => {
            for name in ["total", "level"] {
                fields.insert(name.into(), Field::Unsigned(body.u32()?.into()));
            }
        }
        0x004c => {
            fields.insert("reason".into(), Field::Unsigned(body.u32()?.into()));
            fields.insert("instant".into(), Field::Unsigned(body.u8()?.into()));
        }
        0x004d | 0x004f => (),
        0x0266 => {
            for name in ["effect_bit", "operation"] {
                fields.insert(name.into(), Field::Unsigned(body.u8()?.into()));
            }
            fields.insert("value".into(), body.i32()?);
        }
        0x0122 => {
            let count = body.u32()?;
            ensure!(count <= 64, "too many factions");
            let factions = (0..count)
                .map(|_| {
                    Ok(Field::Object(BTreeMap::from([
                        ("flags".into(), Field::Unsigned(body.u8()?.into())),
                        ("standing".into(), body.i32()?),
                    ])))
                })
                .collect::<Result<_>>()?;
            fields.insert("factions".into(), Field::List(factions));
        }
        0x00fa => {
            fields.insert("sequence".into(), Field::Unsigned(body.u32()?.into()));
        }
        0x00fd => {
            let flags = (0..8)
                .map(|_| body.u32().map(|v| Field::Unsigned(v.into())))
                .collect::<Result<_>>()?;
            fields.insert("flags".into(), Field::List(flags));
        }
        // The stored text is compared after decompression: the compressed bytes depend on the
        // server's zlib, not on the Account data.
        0x020c => {
            fields.insert("data_type".into(), Field::Unsigned(body.u32()?.into()));
            let size = body.u32()? as usize;
            ensure!(size <= 0xffff, "account data exceeds 65535 bytes");
            fields.insert("size".into(), Field::Unsigned(size as u64));
            let mut text = Vec::with_capacity(size + 1);
            if size != 0 {
                let mut decoder = flate2::Decompress::new(true);
                let status =
                    decoder.decompress_vec(body.0, &mut text, flate2::FlushDecompress::Finish)?;
                ensure!(
                    status == flate2::Status::StreamEnd
                        && text.len() == size
                        && decoder.total_in() as usize == body.0.len(),
                    "invalid compressed account data"
                );
                body.0 = &[];
            }
            fields.insert("text".into(), Field::Text(String::from_utf8(text)?));
        }
        0x003a | 0x003c => {
            fields.insert("result".into(), Field::Unsigned(body.u8()?.into()));
        }
        // A successful rename also names the Character; a refusal carries only the result.
        0x02c8 => {
            let result = body.u8()?;
            fields.insert("result".into(), Field::Unsigned(result.into()));
            if result == 0 {
                fields.insert(
                    "guid".into(),
                    Field::Guid(u64::from_le_bytes(body.bytes()?)),
                );
                fields.insert("name".into(), Field::Text(body.text()?));
            }
        }
        0x003b => {
            let count = body.u8()?;
            let mut characters = Vec::new();
            for _ in 0..count {
                let mut character = BTreeMap::from([
                    (
                        "guid".into(),
                        Field::Guid(u64::from_le_bytes(body.bytes()?)),
                    ),
                    ("name".into(), Field::Text(body.text()?)),
                ]);
                for name in [
                    "race",
                    "class",
                    "gender",
                    "skin",
                    "face",
                    "hair_style",
                    "hair_color",
                    "facial_hair",
                    "level",
                ] {
                    character.insert(name.into(), Field::Unsigned(body.u8()?.into()));
                }
                for name in ["zone", "map"] {
                    character.insert(name.into(), Field::Unsigned(body.u32()?.into()));
                }
                character.insert("position".into(), body.vector()?);
                for name in ["guild", "flags"] {
                    character.insert(name.into(), Field::Unsigned(body.u32()?.into()));
                }
                character.insert("first_login".into(), Field::Unsigned(body.u8()?.into()));
                for name in ["pet_display", "pet_level", "pet_family"] {
                    character.insert(name.into(), Field::Unsigned(body.u32()?.into()));
                }
                // The 19 equipment slots, then the first bag.
                let equipment = (0..20)
                    .map(|_| {
                        Ok(Field::Object(BTreeMap::from([
                            ("display".into(), Field::Unsigned(body.u32()?.into())),
                            ("inventory_type".into(), Field::Unsigned(body.u8()?.into())),
                        ])))
                    })
                    .collect::<Result<_>>()?;
                character.insert("equipment".into(), Field::List(equipment));
                characters.push(Field::Object(character));
            }
            fields.insert("characters".into(), Field::List(characters));
        }
        0x0155 => {
            fields.insert("position".into(), body.vector()?);
            for name in ["map", "area"] {
                fields.insert(name.into(), Field::Unsigned(body.u32()?.into()));
            }
        }
        0x0158 => {
            fields.insert(
                "guid".into(),
                Field::Guid(u64::from_le_bytes(body.bytes()?)),
            );
            fields.insert("area".into(), Field::Unsigned(body.u32()?.into()));
        }
        0x0203 => {
            fields.insert(
                "spell".into(),
                Field::Unsigned(u16::from_le_bytes(body.bytes()?).into()),
            );
        }
        0x01cf => {
            fields.insert(
                "time".into(),
                Field::WallClockMs(u64::from(body.u32()?) * 1000),
            );
        }
        0x0236 => {
            fields.insert("map".into(), Field::Unsigned(body.u32()?.into()));
            for name in ["x", "y", "z", "orientation"] {
                fields.insert(name.into(), body.float()?);
            }
        }
        0x01fb => {
            for name in ["minimum", "maximum", "result"] {
                fields.insert(name.into(), Field::Unsigned(body.u32()?.into()));
            }
            fields.insert(
                "guid".into(),
                Field::Guid(u64::from_le_bytes(body.bytes()?)),
            );
        }
        // The game time is a packed calendar date, which a rule treats as world data.
        0x0042 => {
            fields.insert("game_time".into(), body.uint32()?);
            fields.insert("speed".into(), body.float()?);
        }
        0x021e => {
            fields.insert("rest_start".into(), body.uint32()?);
        }
        0x01cb => {
            fields.insert("message".into(), body.string()?);
        }
        0x023d => {
            fields.insert("guid".into(), body.guid()?);
            fields.insert("map".into(), body.uint32()?);
            fields.insert("bracket".into(), body.uint8()?);
            let count = body.u32()?;
            ensure!(
                count <= 64 && count as usize <= body.0.len() / 4,
                "invalid battleground list count"
            );
            let instances = (0..count).map(|_| body.uint32()).collect::<Result<_>>()?;
            fields.insert("instances".into(), Field::List(instances));
        }
        0x02d4 => {
            fields.insert("queue_slot".into(), body.uint32()?);
            let map = body.u32()?;
            fields.insert("map".into(), Field::Unsigned(map.into()));
            // An empty slot is the queue slot and map 0 alone.
            if map != 0 {
                fields.insert("bracket".into(), body.uint8()?);
                fields.insert("instance".into(), body.uint32()?);
                let status = body.u32()?;
                fields.insert("status".into(), Field::Unsigned(status.into()));
                fields.insert("time_1".into(), Field::TimeMs(body.u32()?.into()));
                if status == 1 || status == 3 {
                    fields.insert("time_2".into(), Field::TimeMs(body.u32()?.into()));
                }
            }
        }
        0x02d6 => {
            fields.insert("guid".into(), body.guid()?);
            fields.insert("highest_rank".into(), body.uint8()?);
            fields.insert("session_kills".into(), body.uint32()?);
            for name in [
                "yesterday_hk",
                "unknown_1",
                "last_week_hk",
                "unknown_2",
                "this_week_hk",
                "unknown_3",
            ] {
                fields.insert(name.into(), body.uint16()?);
            }
            for name in [
                "lifetime_hk",
                "lifetime_dhk",
                "yesterday_honor",
                "last_week_honor",
                "this_week_honor",
                "last_week_standing",
            ] {
                fields.insert(name.into(), body.uint32()?);
            }
            fields.insert("rank_bar".into(), body.uint8()?);
        }
        0x02e0 => {
            let ended = body.u8()?;
            ensure!(ended <= 1, "invalid battleground ended flag");
            fields.insert("ended".into(), Field::Unsigned(ended.into()));
            if ended == 1 {
                fields.insert("winner".into(), body.uint8()?);
            }
            let count = body.u32()?;
            ensure!(count <= 80, "invalid score count");
            let scores = (0..count)
                .map(|_| {
                    let mut score = BTreeMap::new();
                    score.insert("guid".into(), body.guid()?);
                    for name in [
                        "rank",
                        "killing_blows",
                        "honorable_kills",
                        "deaths",
                        "bonus_honor",
                    ] {
                        score.insert(name.into(), body.uint32()?);
                    }
                    let extra = body.u32()?;
                    ensure!(extra <= 8, "invalid extra score count");
                    let extra = (0..extra).map(|_| body.uint32()).collect::<Result<_>>()?;
                    score.insert("extra".into(), Field::List(extra));
                    Ok(Field::Object(score))
                })
                .collect::<Result<_>>()?;
            fields.insert("scores".into(), Field::List(scores));
        }
        0x02e8 => {
            fields.insert("result".into(), body.uint32()?);
        }
        0x02e9 => {
            let count = body.u32()?;
            ensure!(count <= 80, "invalid position count");
            let mut positions = Vec::new();
            for _ in 0..count {
                positions.push(Field::Object(BTreeMap::from([
                    ("guid".into(), body.guid()?),
                    ("x".into(), body.float()?),
                    ("y".into(), body.float()?),
                ])));
            }
            fields.insert("positions".into(), Field::List(positions));
            let carrier = body.u8()?;
            ensure!(carrier <= 1, "invalid flag carrier count");
            fields.insert("carrier_count".into(), Field::Unsigned(carrier.into()));
            if carrier == 1 {
                fields.insert("carrier_guid".into(), body.guid()?);
                fields.insert("carrier_x".into(), body.float()?);
                fields.insert("carrier_y".into(), body.float()?);
            }
        }
        0x02ec | 0x02ed => {
            fields.insert("guid".into(), body.guid()?);
        }
        0x0051 => {
            fields.insert(
                "guid".into(),
                Field::Guid(u64::from_le_bytes(body.bytes()?)),
            );
            fields.insert("name".into(), Field::Text(body.text()?));
            fields.insert("realm".into(), Field::Text(body.text()?));
            for name in ["race", "gender", "class"] {
                fields.insert(name.into(), Field::Unsigned(body.u32()?.into()));
            }
        }
        0x0053 => {
            fields.insert("pet_number".into(), Field::Unsigned(body.u32()?.into()));
            fields.insert("name".into(), Field::Text(body.text()?));
            fields.insert(
                "name_timestamp".into(),
                Field::WallClockMs(u64::from(body.u32()?) * 1000),
            );
        }
        0x0138 => {
            fields.insert("spell".into(), Field::Unsigned(body.u32()?.into()));
            for name in ["result", "reason"] {
                fields.insert(name.into(), Field::Unsigned(body.u8()?.into()));
            }
        }
        0x0159 => {
            fields.insert("guid".into(), body.packed_guid()?);
            fields.insert("enabled".into(), Field::Unsigned(body.u8()?.into()));
        }
        0x0173 => {
            fields.insert("reason".into(), Field::Unsigned(body.u8()?.into()));
        }
        // vmangos sends no body.
        0x0178 => (),
        // A pet bar, a charm bar, a possess bar, or the empty GUID that removes the bar.
        0x0179 => {
            let guid = u64::from_le_bytes(body.bytes()?);
            fields.insert("guid".into(), Field::Guid(guid));
            if guid != 0 {
                fields.insert("duration".into(), Field::TimeMs(body.u32()?.into()));
                for name in ["react", "command", "unused", "bar_flags"] {
                    fields.insert(name.into(), Field::Unsigned(body.u8()?.into()));
                }
                let mut buttons = Vec::new();
                for _ in 0..10 {
                    buttons.push(Field::Unsigned(body.u32()?.into()));
                }
                fields.insert("buttons".into(), Field::List(buttons));
                let count = body.u8()?;
                let mut spells = Vec::new();
                for _ in 0..count {
                    spells.push(Field::Unsigned(body.u32()?.into()));
                }
                fields.insert("spells".into(), Field::List(spells));
                // vmangos writes a u16 count and a u32 spell id, whatever the client build.
                let count = u16::from_le_bytes(body.bytes()?);
                ensure!(count <= 256, "invalid pet cooldown count");
                let mut cooldowns = Vec::new();
                for _ in 0..count {
                    let spell = Field::Unsigned(body.u32()?.into());
                    let category = Field::Unsigned(u16::from_le_bytes(body.bytes()?).into());
                    cooldowns.push(Field::Object(BTreeMap::from([
                        ("spell".into(), spell),
                        ("category".into(), category),
                        ("cooldown".into(), Field::TimeMs(body.u32()?.into())),
                        (
                            "category_cooldown".into(),
                            Field::TimeMs(body.u32()?.into()),
                        ),
                    ])));
                }
                fields.insert("cooldowns".into(), Field::List(cooldowns));
            }
        }
        0x017a => {
            fields.insert(
                "guid".into(),
                Field::Guid(u64::from_le_bytes(body.bytes()?)),
            );
            for name in ["react", "command", "unused", "bar_flags"] {
                fields.insert(name.into(), Field::Unsigned(body.u8()?.into()));
            }
        }
        0x026f => {
            fields.insert(
                "guid".into(),
                Field::Guid(u64::from_le_bytes(body.bytes()?)),
            );
            let count = body.u8()?;
            fields.insert("slots".into(), Field::Unsigned(body.u8()?.into()));
            let mut pets = Vec::new();
            for _ in 0..count {
                let mut pet = BTreeMap::new();
                for name in ["pet_number", "entry", "level"] {
                    pet.insert(name.into(), Field::Unsigned(body.u32()?.into()));
                }
                pet.insert("name".into(), Field::Text(body.text()?));
                pet.insert("loyalty".into(), Field::Unsigned(body.u32()?.into()));
                pet.insert("slot".into(), Field::Unsigned(body.u8()?.into()));
                pets.push(Field::Object(pet));
            }
            fields.insert("pets".into(), Field::List(pets));
        }
        0x0273 | 0x02c6 => {
            fields.insert("result".into(), Field::Unsigned(body.u8()?.into()));
        }
        _ if party_and_guild(opcode, &mut body, &mut fields)? => (),
        _ if trade_mail_and_auction(opcode, &mut body, &mut fields)? => (),
        _ if raid_stone_and_ticket(opcode, &mut body, &mut fields)? => (),
        _ => bail!("unsupported conformance opcode {opcode:#06x}"),
    }
    if !body.0.is_empty() {
        bail!("trailing bytes in opcode {opcode:#06x}");
    }
    Ok(Packet { opcode, fields })
}
