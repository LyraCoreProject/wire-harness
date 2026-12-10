use std::collections::BTreeMap;
use wire_client::catalogue;
use wire_client::compare::compare;
use wire_client::decode::{decode, Field};
use wire_client::scenario::{ClientPacket, Target};
use wire_client::trace::RecordedField;

fn unsigned(value: u32) -> Field {
    Field::Unsigned(value.into())
}

fn trainer_list(spells: &[u32]) -> Vec<u8> {
    let mut body = 7u64.to_le_bytes().to_vec();
    body.extend(0u32.to_le_bytes());
    body.extend((spells.len() as u32).to_le_bytes());
    for &spell in spells {
        body.extend(spell.to_le_bytes());
        body.push(1);
        for value in [100u32, 0, 0] {
            body.extend(value.to_le_bytes());
        }
        body.push(6);
        for value in [0u32, 0, 78, 0, 0] {
            body.extend(value.to_le_bytes());
        }
    }
    body.extend(b"hello\0");
    body
}

#[test]
fn trainer_requests_name_the_trainer_and_the_offered_spell() {
    let fixtures = BTreeMap::from([("trainer".to_owned(), 7)]);
    let target = Target::Fixture("trainer".to_owned());
    assert_eq!(
        ClientPacket::TrainerList {
            target: target.clone()
        }
        .encode(1, &fixtures)
        .unwrap(),
        (0x01b0, vec![7, 0, 0, 0, 0, 0, 0, 0])
    );
    assert_eq!(
        ClientPacket::TrainerBuySpell {
            target,
            spell_id: 1423
        }
        .encode(1, &fixtures)
        .unwrap(),
        (0x01b2, vec![7, 0, 0, 0, 0, 0, 0, 0, 143, 5, 0, 0])
    );
}

#[test]
fn trainer_list_keeps_wire_order_beside_offers_keyed_by_spell() {
    let body = trainer_list(&[1423, 1343]);
    let packet = decode(0x01b1, &body).unwrap();
    assert_eq!(
        packet.fields["order"],
        Field::List(vec![unsigned(1423), unsigned(1343)])
    );
    let offer = Field::Object(BTreeMap::from([
        ("state".into(), unsigned(1)),
        ("cost".into(), unsigned(100)),
        ("profession_can_learn".into(), unsigned(0)),
        ("profession_first_rank".into(), unsigned(0)),
        ("level".into(), unsigned(6)),
        ("skill".into(), unsigned(0)),
        ("skill_value".into(), unsigned(0)),
        (
            "required_spells".into(),
            Field::List(vec![unsigned(78), unsigned(0), unsigned(0)]),
        ),
    ]));
    assert_eq!(
        packet.fields["offers"],
        Field::Object(BTreeMap::from([
            ("1343".into(), offer.clone()),
            ("1423".into(), offer),
        ]))
    );
    assert_eq!(packet.fields["greeting"], Field::Text("hello".into()));
    for end in 0..body.len() {
        assert!(decode(0x01b1, &body[..end]).is_err());
    }
    assert!(decode(0x01b1, &trainer_list(&[1423, 1423])).is_err());
}

#[test]
fn trainer_purchase_replies_keep_the_spell_and_failure_reason() {
    let mut body = 7u64.to_le_bytes().to_vec();
    body.extend(1423u32.to_le_bytes());
    let succeeded = decode(0x01b3, &body).unwrap();
    assert_eq!(succeeded.fields["spell"], unsigned(1423));
    assert!(decode(0x01b4, &body).is_err());
    body.extend(2u32.to_le_bytes());
    assert_eq!(decode(0x01b4, &body).unwrap().fields["reason"], unsigned(2));
    assert_eq!(
        decode(0x012b, &772u32.to_le_bytes()).unwrap().fields["spell"],
        unsigned(772)
    );
}

#[test]
fn gossip_message_keeps_the_text_id_of_an_empty_menu() {
    let mut body = 7u64.to_le_bytes().to_vec();
    for value in [1635u32, 0, 0] {
        body.extend(value.to_le_bytes());
    }
    let packet = decode(0x017d, &body).unwrap();
    assert_eq!(packet.fields["text_id"], unsigned(1635));
    assert_eq!(packet.fields["options"], Field::List(Vec::new()));
    assert_eq!(packet.fields["quests"], Field::List(Vec::new()));
}

#[test]
fn a_trainer_reply_that_names_another_creature_differs() {
    for (scenario, step, opcode) in [
        ("trainer_offers", "list", 0x01b1),
        ("trainer_offers", "wrong_class", 0x017d),
        ("trainer_purchases", "buy", 0x01b3),
        ("trainer_purchases", "level_too_low", 0x01b4),
        // The second trainer reply of a step is bound too.
        ("trainer_purchases", "wrong_class_buy", 0x01b4),
    ] {
        let golden = catalogue::get(scenario).unwrap();
        let mut candidate = golden.trace().clone();
        let reply = candidate
            .packets
            .iter_mut()
            .find(|packet| packet.checkpoint == step && packet.opcode == opcode)
            .unwrap();
        reply
            .fields
            .insert("guid".into(), RecordedField::Guid(u64::MAX));
        let comparison = compare(&golden, &candidate, &[]).unwrap();
        assert!(
            comparison.differences.iter().any(|difference| {
                difference.rule == "fixture_guid"
                    && difference.checkpoint == step
                    && difference.opcode == Some(opcode)
            }),
            "{scenario} {step} {opcode}"
        );
    }
}
