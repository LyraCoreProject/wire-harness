use std::collections::BTreeMap;

use wire_client::decode::{decode, Field};
use wire_client::scenario::{ClientPacket, FixtureVerb, Scenario, Target, ROLL_GUID, ROLL_SLOT};

const SCENARIO: &str = include_str!("../scenarios/corpse_loot.toml");

#[test]
fn loot_requests_name_the_corpse_with_a_full_guid() {
    let corpse = 0xF130000DF1000007u64;
    let fixtures = BTreeMap::from([("corpse".to_owned(), corpse)]);
    let target = || Target::Fixture("corpse".into());
    for (request, expected) in [
        (
            ClientPacket::Loot { target: target() },
            (0x015d, corpse.to_le_bytes().to_vec()),
        ),
        (ClientPacket::LootMoney, (0x015e, vec![])),
        (
            ClientPacket::AutostoreLootItem { slot: 3 },
            (0x0108, vec![3]),
        ),
        (
            ClientPacket::LootRelease { target: target() },
            (0x015f, corpse.to_le_bytes().to_vec()),
        ),
    ] {
        assert_eq!(request.encode(5, &fixtures).unwrap(), expected);
    }
    assert!(ClientPacket::Loot { target: target() }
        .encode(5, &BTreeMap::new())
        .is_err());
}

#[test]
fn loot_window_decodes_money_and_items_and_refusal_decodes_its_reason() {
    let mut body = 9u64.to_le_bytes().to_vec();
    body.push(1);
    body.extend(3u32.to_le_bytes());
    body.push(1);
    body.push(0);
    for word in [5206u32, 1, 6331, 0, 0] {
        body.extend(word.to_le_bytes());
    }
    body.push(0);
    let packet = decode(0x0160, &body).unwrap();
    assert_eq!(packet.fields["guid"], Field::Guid(9));
    assert_eq!(packet.fields["gold"], Field::Unsigned(3));
    let Field::List(items) = &packet.fields["items"] else {
        panic!()
    };
    let Field::Object(item) = &items[0] else {
        panic!()
    };
    assert_eq!(item["entry"], Field::Unsigned(5206));
    assert_eq!(item["display"], Field::Unsigned(6331));
    assert_eq!(item["slot_type"], Field::Unsigned(0));
    for end in 0..body.len() {
        assert!(decode(0x0160, &body[..end]).is_err());
    }
    body.push(0);
    assert!(decode(0x0160, &body).is_err());

    let mut refusal = 9u64.to_le_bytes().to_vec();
    refusal.extend([0, 4]);
    let packet = decode(0x0160, &refusal).unwrap();
    assert_eq!(packet.fields["loot_type"], Field::Unsigned(0));
    assert_eq!(packet.fields["error"], Field::Unsigned(4));
    assert!(!packet.fields.contains_key("gold"));
    refusal.push(0);
    assert!(decode(0x0160, &refusal).is_err());
}

#[test]
fn loot_notices_decode_exact_bodies() {
    let mut release = 9u64.to_le_bytes().to_vec();
    release.push(1);
    let packet = decode(0x0161, &release).unwrap();
    assert_eq!(packet.fields["guid"], Field::Guid(9));
    assert_eq!(packet.fields["result"], Field::Unsigned(1));
    assert!(decode(0x0161, &release[..8]).is_err());
    assert_eq!(
        decode(0x0162, &[2]).unwrap().fields["slot"],
        Field::Unsigned(2)
    );
    assert!(decode(0x0162, &[]).is_err());
    assert!(decode(0x0165, &[]).unwrap().fields.is_empty());
    assert!(decode(0x0165, &[0]).is_err());
}

#[test]
fn corpse_fixtures_need_unique_ids_and_bounded_offsets_and_bind_loot_targets() {
    let scenario = Scenario::parse(SCENARIO).unwrap();
    for fixture in [
        FixtureVerb::CreatureCorpse {
            id: "corpse".into(),
            entry: 3569,
            offset: 2.0,
        },
        FixtureVerb::CreatureCorpse {
            id: "other".into(),
            entry: 0,
            offset: 2.0,
        },
        FixtureVerb::CreatureCorpse {
            id: "other".into(),
            entry: 3569,
            offset: 100.5,
        },
        FixtureVerb::CreatureCorpse {
            id: "other".into(),
            entry: 3569,
            offset: f32::NAN,
        },
        FixtureVerb::CreatureCorpse {
            id: "Other".into(),
            entry: 3569,
            offset: 2.0,
        },
    ] {
        let mut invalid = scenario.clone();
        invalid.fixtures.push(fixture);
        assert!(invalid.validate().is_err());
    }
    for invalid in [
        SCENARIO.replace("fixture = \"distant\"", "fixture = \"absent\""),
        SCENARIO.replace("slot = 0 }", "slot = 256 }"),
        SCENARIO.replace("replies = [357]", "replies = []"),
        SCENARIO.replace("replies = [353]", "replies = []"),
        SCENARIO.replace(
            "entry = 1501\noffset = 6.0",
            "entry = 1501\noffset = 6.0\ntypo = 1",
        ),
    ] {
        assert!(Scenario::parse(&invalid).is_err());
    }
}

#[test]
fn credited_money_must_name_another_random_rule() {
    let linked = "same_as = \"corpse_money_roll\"";
    assert!(SCENARIO.contains(linked));
    for invalid in [
        SCENARIO.replace(linked, "same_as = \"absent\""),
        SCENARIO.replace(linked, "same_as = \"looted_money_balance\""),
    ] {
        assert!(Scenario::parse(&invalid).is_err());
    }
}

#[test]
fn credited_money_must_equal_the_loot_window_gold() {
    use wire_client::trace::RecordedField;
    fn coinage(fields: &mut BTreeMap<String, RecordedField>) -> Option<&mut RecordedField> {
        let RecordedField::List(objects) = fields.get_mut("objects")? else {
            return None;
        };
        let RecordedField::Object(object) = objects.first_mut()? else {
            return None;
        };
        let RecordedField::Object(values) = object.get_mut("values")? else {
            return None;
        };
        values.get_mut("field_1176")
    }
    let golden = wire_client::catalogue::get("corpse_loot").unwrap();
    assert!(wire_client::compare::compare(&golden, golden.trace(), &[])
        .unwrap()
        .is_match());
    let gold = golden
        .trace()
        .packets
        .iter()
        .find_map(|packet| match (packet.opcode, packet.fields.get("gold")) {
            (352, Some(RecordedField::Unsigned(gold))) => Some(*gold),
            _ => None,
        })
        .unwrap();
    let mut candidate = golden.trace().clone();
    let credited = candidate
        .packets
        .iter_mut()
        .filter(|packet| packet.checkpoint == "take_money" && packet.opcode == 169)
        .find_map(|packet| coinage(&mut packet.fields))
        .unwrap();
    assert_eq!(*credited, RecordedField::Unsigned(gold));
    // Another value inside the 1 through 4 copper range still differs from the shown gold.
    *credited = RecordedField::Unsigned(if gold == 2 { 3 } else { 2 });
    let comparison = wire_client::compare::compare(&golden, &candidate, &[]).unwrap();
    assert!(!comparison.is_match());
    assert!(comparison
        .differences
        .iter()
        .any(|difference| difference.rule == "looted_money_balance"));
}

#[test]
fn loot_and_autostore_requests_need_checkpoint_assertions() {
    let without_expect = |step: &str| {
        let start = SCENARIO.find(&format!("id = \"{step}\"")).unwrap();
        let expect = start + SCENARIO[start..].find("expect = [").unwrap();
        let end = expect + SCENARIO[expect..].find("\n]\n").unwrap() + 3;
        format!("{}{}", &SCENARIO[..expect], &SCENARIO[end..])
    };
    for step in ["open", "take_item"] {
        let invalid = without_expect(step);
        assert!(invalid.len() < SCENARIO.len());
        assert!(Scenario::parse(&invalid).is_err());
    }
}

#[test]
fn group_loot_requests_name_the_corpse_slot_and_player() {
    let corpse = 0xF130000DF1000007u64;
    let fixtures = BTreeMap::from([
        ("corpse".to_owned(), corpse),
        (ROLL_GUID.to_owned(), corpse),
        (ROLL_SLOT.to_owned(), 2),
    ]);
    let characters = BTreeMap::from([("member".to_owned(), 9u64)]);
    let mut roll = corpse.to_le_bytes().to_vec();
    roll.extend(2u32.to_le_bytes());
    roll.push(1);
    assert_eq!(
        ClientPacket::LootRoll { vote: 1 }
            .encode(5, &fixtures)
            .unwrap(),
        (0x02a0, roll)
    );
    assert!(ClientPacket::LootRoll { vote: 1 }
        .encode(5, &BTreeMap::new())
        .is_err());
    let give = ClientPacket::LootMasterGive {
        target: Target::Fixture("corpse".into()),
        slot: 3,
        player: Target::NamedCharacter("member".into()),
    };
    let mut body = corpse.to_le_bytes().to_vec();
    body.push(3);
    body.extend(9u64.to_le_bytes());
    assert_eq!(
        give.encode_with(5, &fixtures, &characters).unwrap(),
        (0x02a3, body)
    );
}

#[test]
fn roll_replies_keep_vote_markers_apart_from_die_rolls() {
    let roll = |number: u8, kind: u8| {
        let mut body = 9u64.to_le_bytes().to_vec();
        body.extend(0u32.to_le_bytes());
        body.extend(5u64.to_le_bytes());
        for word in [5206u32, 0, 0] {
            body.extend(word.to_le_bytes());
        }
        body.extend([number, kind]);
        body
    };
    for (number, name) in [
        (0, "roll_marker"),
        (1, "die_roll"),
        (100, "die_roll"),
        (128, "roll_marker"),
    ] {
        let packet = decode(0x02a2, &roll(number, 1)).unwrap();
        assert_eq!(packet.fields["roller"], Field::Guid(5));
        assert_eq!(packet.fields["entry"], Field::Unsigned(5206));
        assert_eq!(packet.fields[name], Field::Unsigned(number.into()));
    }
    let body = roll(7, 1);
    for end in 0..body.len() {
        assert!(decode(0x02a2, &body[..end]).is_err());
    }

    let mut won = 9u64.to_le_bytes().to_vec();
    for word in [0u32, 5206, 0, 0] {
        won.extend(word.to_le_bytes());
    }
    won.extend(5u64.to_le_bytes());
    won.extend([42, 1]);
    let packet = decode(0x029f, &won).unwrap();
    assert_eq!(packet.fields["winner"], Field::Guid(5));
    assert_eq!(packet.fields["die_roll"], Field::Unsigned(42));

    let mut start = 9u64.to_le_bytes().to_vec();
    for word in [0u32, 5206, 0, 0, 60_000] {
        start.extend(word.to_le_bytes());
    }
    let packet = decode(0x02a1, &start).unwrap();
    assert_eq!(packet.fields["countdown"], Field::Unsigned(60_000));

    let mut candidates = vec![2];
    candidates.extend(5u64.to_le_bytes());
    candidates.extend(6u64.to_le_bytes());
    let packet = decode(0x02a4, &candidates).unwrap();
    assert_eq!(
        packet.fields["looters"],
        Field::List(vec![Field::Guid(5), Field::Guid(6)])
    );
    candidates.push(0);
    assert!(decode(0x02a4, &candidates).is_err());
}

#[test]
fn party_kill_log_identifies_killer_and_victim_with_full_guids() {
    let killer = 0x1234_0000_0000_0001u64;
    let victim = 0xf130_000e_5304_a26bu64;
    let mut body = killer.to_le_bytes().to_vec();
    body.extend(victim.to_le_bytes());
    let packet = decode(501, &body).unwrap();
    assert_eq!(packet.fields["killer"], Field::Guid(killer));
    assert_eq!(packet.fields["victim"], Field::Guid(victim));
    for end in 0..body.len() {
        assert!(decode(501, &body[..end]).is_err());
    }
    body.push(0);
    assert!(decode(501, &body).is_err());
}
