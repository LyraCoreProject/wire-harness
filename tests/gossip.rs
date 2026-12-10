use std::collections::BTreeMap;

use wire_client::decode::{decode, Field};
use wire_client::scenario::{ClientPacket, Target};

#[test]
fn gossip_requests_follow_the_5875_field_order() {
    let fixtures = BTreeMap::from([("npc".into(), 9)]);
    let npc = || Target::Fixture("npc".into());
    let guid = 9u64.to_le_bytes();
    for (request, opcode, body) in [
        (
            ClientPacket::GossipHello { target: npc() },
            0x017b,
            guid.to_vec(),
        ),
        (
            ClientPacket::GossipSelectOption {
                target: npc(),
                index: 3,
            },
            0x017c,
            [&guid[..], &[3, 0, 0, 0]].concat(),
        ),
        (
            ClientPacket::NpcTextQuery {
                target: npc(),
                text_id: 7792,
            },
            0x017f,
            [&[0x70u8, 0x1e, 0, 0][..], &guid[..]].concat(),
        ),
    ] {
        assert_eq!(request.encode(5, &fixtures).unwrap(), (opcode, body));
        assert!(request.encode(5, &BTreeMap::new()).is_err());
    }
}

#[test]
fn gossip_message_decodes_options_and_quests() {
    let mut body = 9u64.to_le_bytes().to_vec();
    body.extend(7792u32.to_le_bytes());
    body.extend(1u32.to_le_bytes());
    body.extend(0u32.to_le_bytes());
    body.extend([3, 1]);
    body.extend(b"Train\0");
    body.extend(1u32.to_le_bytes());
    for word in [783u32, 2, 4] {
        body.extend(word.to_le_bytes());
    }
    body.extend(b"Threat\0");
    let packet = decode(0x017d, &body).unwrap();
    let Field::List(options) = &packet.fields["options"] else {
        panic!()
    };
    let Field::Object(option) = &options[0] else {
        panic!()
    };
    assert_eq!(option["icon"], Field::Unsigned(3));
    assert_eq!(option["coded"], Field::Unsigned(1));
    assert_eq!(option["text"], Field::Text("Train".into()));
    let Field::List(quests) = &packet.fields["quests"] else {
        panic!()
    };
    let Field::Object(quest) = &quests[0] else {
        panic!()
    };
    assert_eq!(quest["level"], Field::Unsigned(4));
    assert_eq!(quest["title"], Field::Text("Threat".into()));
    for end in 0..body.len() {
        assert!(decode(0x017d, &body[..end]).is_err());
    }
    body.push(0);
    assert!(decode(0x017d, &body).is_err());
}

#[test]
fn npc_text_decodes_eight_slots_with_their_emotes() {
    let mut body = 7792u32.to_le_bytes().to_vec();
    for slot in 0..8u32 {
        body.extend(1f32.to_le_bytes());
        body.extend(b"male\0female\0");
        for word in [7, 10, 1, 20, slot, 30, 0] {
            body.extend(u32::to_le_bytes(word));
        }
    }
    let packet = decode(0x0180, &body).unwrap();
    let Field::List(texts) = &packet.fields["texts"] else {
        panic!()
    };
    assert_eq!(texts.len(), 8);
    let Field::Object(last) = &texts[7] else {
        panic!()
    };
    assert_eq!(last["female_text"], Field::Text("female".into()));
    assert_eq!(last["language"], Field::Unsigned(7));
    let Field::List(emotes) = &last["emotes"] else {
        panic!()
    };
    let Field::Object(second) = &emotes[1] else {
        panic!()
    };
    assert_eq!(second["delay"], Field::Unsigned(20));
    assert_eq!(second["emote"], Field::Unsigned(7));
    for end in 0..body.len() {
        assert!(decode(0x0180, &body[..end]).is_err());
    }
    body.push(0);
    assert!(decode(0x0180, &body).is_err());
}

#[test]
fn talent_wipe_confirm_decodes_the_trainer_and_cost() {
    let mut body = 9u64.to_le_bytes().to_vec();
    body.extend(10_000u32.to_le_bytes());
    let packet = decode(0x02aa, &body).unwrap();
    assert_eq!(packet.fields["guid"], Field::Guid(9));
    assert_eq!(packet.fields["cost"], Field::Unsigned(10_000));
    for end in 0..body.len() {
        assert!(decode(0x02aa, &body[..end]).is_err());
    }
    body.push(0);
    assert!(decode(0x02aa, &body).is_err());
}
