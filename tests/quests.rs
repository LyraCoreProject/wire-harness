use std::collections::BTreeMap;

use wire_client::decode::{decode, Field};
use wire_client::scenario::{ClientPacket, Target};

#[test]
fn quest_queries_encode_the_giver_and_entry() {
    let fixtures = BTreeMap::from([("giver".into(), 9)]);
    let request = ClientPacket::QuestgiverQuery {
        target: Target::Fixture("giver".into()),
        entry: 433,
    };
    assert_eq!(
        request.encode(7, &fixtures).unwrap(),
        (0x0186, vec![9, 0, 0, 0, 0, 0, 0, 0, 177, 1, 0, 0])
    );
    assert!(request.encode(7, &BTreeMap::new()).is_err());
    assert_eq!(
        ClientPacket::QuestQuery { entry: 433 }
            .encode(7, &fixtures)
            .unwrap(),
        (0x005c, vec![177, 1, 0, 0])
    );
}

#[test]
fn quest_details_decode_rewards_and_require_complete_bodies() {
    let mut body = 9u64.to_le_bytes().to_vec();
    body.extend(433u32.to_le_bytes());
    body.extend(b"Title\0Details\0Objectives\0");
    for word in [1u32, 1, 100, 2, 300, 0, 5, 0, 1, 6, 7] {
        body.extend(word.to_le_bytes());
    }
    let decoded = decode(0x0188, &body).unwrap();
    assert_eq!(decoded.fields["guid"], Field::Guid(9));
    assert_eq!(decoded.fields["entry"], Field::Unsigned(433));
    assert_eq!(decoded.fields["title"], Field::Text("Title".into()));
    assert_eq!(
        decoded.fields["choices"],
        Field::List(vec![Field::Object(BTreeMap::from([
            ("entry".into(), Field::Unsigned(100)),
            ("count".into(), Field::Unsigned(2)),
            ("display".into(), Field::Unsigned(300)),
        ]))])
    );
    for end in 0..body.len() {
        assert!(decode(0x0188, &body[..end]).is_err());
    }
    body.push(0);
    assert!(decode(0x0188, &body).is_err());
}

#[test]
fn quest_credit_decodes_the_target_progress_and_full_guid() {
    let mut body = Vec::new();
    for word in [4921u32, 10668, 1, 3] {
        body.extend(word.to_le_bytes());
    }
    let guid = 0xf130_0029_ac00_0001u64;
    body.extend(guid.to_le_bytes());
    let decoded = decode(0x0199, &body).unwrap();
    assert_eq!(decoded.fields["entry"], Field::Unsigned(4921));
    assert_eq!(decoded.fields["target"], Field::Unsigned(10668));
    assert_eq!(decoded.fields["count"], Field::Unsigned(1));
    assert_eq!(decoded.fields["required"], Field::Unsigned(3));
    assert_eq!(decoded.fields["guid"], Field::Guid(guid));
    for end in 0..body.len() {
        assert!(decode(0x0199, &body[..end]).is_err());
    }
    body.push(0);
    assert!(decode(0x0199, &body).is_err());
}

#[test]
fn quest_status_and_gossip_close_have_fixed_layouts() {
    let body = [9, 0, 0, 0, 0, 0, 0, 0, 5, 0, 0, 0];
    let decoded = decode(0x0183, &body).unwrap();
    assert_eq!(decoded.fields["guid"], Field::Guid(9));
    assert_eq!(decoded.fields["status"], Field::Unsigned(5));
    assert!(decode(0x0183, &body[..11]).is_err());
    assert!(decode(0x017e, &[]).is_ok());
    assert!(decode(0x017e, &[0]).is_err());
}

#[test]
fn quest_replies_name_the_giver_seen_during_opening() {
    let golden = wire_client::catalogue::get("quest_offers").unwrap();
    let mut candidate = golden.trace().clone();
    for packet in candidate
        .packets
        .iter_mut()
        .filter(|packet| packet.checkpoint != "opening" && matches!(packet.opcode, 387 | 392))
    {
        packet.fields.insert(
            "guid".into(),
            wire_client::trace::RecordedField::Guid(0xf130_0000_0000_0001),
        );
    }
    let result = wire_client::compare::compare(&golden, &candidate, &[]).unwrap();
    assert!(result
        .differences
        .iter()
        .any(|difference| difference.rule == "fixture_guid"));
}

#[test]
fn spawn_status_preserves_both_guid_parts_and_rejects_other_requests() {
    let fixtures = BTreeMap::new();
    for (gameobject, high) in [(false, 0xf130u64), (true, 0xf110u64)] {
        let target = Target::Spawn {
            entry: 0x123456,
            guid: 0xabcdef,
            gameobject,
        };
        let query = ClientPacket::QuestgiverStatus {
            target: target.clone(),
        };
        let expected = (high << 48) | 0x123456abcdef;
        assert_eq!(
            query.encode(1, &fixtures).unwrap(),
            (0x0182, expected.to_le_bytes().to_vec())
        );
        assert!(ClientPacket::QuestgiverQuery { target, entry: 1 }
            .encode(1, &fixtures)
            .is_err());
    }
    for (entry, guid) in [(0, 1), (1, 0), (1 << 24, 1), (1, 1 << 24)] {
        let target = Target::Spawn {
            entry,
            guid,
            gameobject: false,
        };
        assert!(ClientPacket::QuestgiverStatus { target }
            .encode(1, &fixtures)
            .is_err());
    }
}

#[test]
fn quest_failed_and_complete_require_exactly_one_entry() {
    let body = [0xc4, 0x01, 0, 0, 0];
    for opcode in [0x0196, 0x0198] {
        let decoded = decode(opcode, &body[..4]).unwrap();
        assert_eq!(decoded.fields["entry"], Field::Unsigned(452));
        for end in 0..4 {
            assert!(decode(opcode, &body[..end]).is_err());
        }
        assert!(decode(opcode, &body).is_err());
    }
}
