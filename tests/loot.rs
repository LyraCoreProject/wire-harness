use std::collections::BTreeMap;

use wire_client::decode::{decode, Field};
use wire_client::scenario::{ClientPacket, FixtureVerb, Scenario, Target};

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
            "entry = 1501\noffset = 8.0",
            "entry = 1501\noffset = 8.0\ntypo = 1",
        ),
    ] {
        assert!(Scenario::parse(&invalid).is_err());
    }
}
