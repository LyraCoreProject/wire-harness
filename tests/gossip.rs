use std::collections::BTreeMap;

use wire_client::catalogue;
use wire_client::compare::{compare, DifferenceClass};
use wire_client::decode::{decode, Field};
use wire_client::scenario::{ClientPacket, Scenario, Stream, Target};
use wire_client::trace::{GoldenTrace, RecordedField, RecordedPacket, Sha256Digest, Trace};

const MENU: &str = include_str!("../scenarios/gossip_menu.toml");

fn packet<'a>(trace: &'a mut Trace, step: &str, opcode: u16) -> &'a mut RecordedPacket {
    trace
        .packets
        .iter_mut()
        .find(|packet| packet.checkpoint == step && packet.opcode == opcode)
        .unwrap()
}

/// The GUID of the creature of `entry` whose opening CREATE stands at `x`.
fn created_guid(trace: &Trace, entry: u64, x: f64) -> u64 {
    trace
        .packets
        .iter()
        .filter(|packet| packet.checkpoint == "opening" && packet.opcode == 0x00a9)
        .filter_map(|packet| match packet.fields.get("objects") {
            Some(RecordedField::List(objects)) => Some(objects),
            _ => None,
        })
        .flatten()
        .find_map(|object| {
            let RecordedField::Object(object) = object else {
                return None;
            };
            let RecordedField::Object(values) = object.get("values")? else {
                return None;
            };
            let RecordedField::Object(movement) = object.get("movement")? else {
                return None;
            };
            let RecordedField::Object(position) = movement.get("position")? else {
                return None;
            };
            match (values.get("field_3"), position.get("x"), object.get("guid")) {
                (
                    Some(RecordedField::Unsigned(found)),
                    Some(RecordedField::Float(at)),
                    Some(RecordedField::Guid(guid)),
                ) if *found == entry && (at - x).abs() < 0.1 => Some(*guid),
                _ => None,
            }
        })
        .unwrap()
}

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

#[test]
fn a_gossip_refusal_may_take_a_silent_checkpoint() {
    let scenario = Scenario::parse(MENU).unwrap();
    for step in ["not_offered", "level_gated_option", "out_of_range"] {
        let step = scenario.steps.iter().find(|item| item.id == step).unwrap();
        assert!(step.checkpoint.silent);
    }
}

#[test]
fn a_gossip_refusal_without_the_barrier_is_refused() {
    let silent = "window_ms = 1000\nsilent = true\nreplies = [81]";
    assert!(MENU.contains(silent));
    let empty = MENU.replace(silent, "window_ms = 1000\nreplies = []");
    assert!(Scenario::parse(&empty).is_err());
}

#[test]
fn an_npc_text_query_cannot_be_silent() {
    // vmangos answers it on the database queue, which the barrier does not order.
    let query = r#"send = { opcode = "CMSG_NPC_TEXT_QUERY", target = { fixture = "guide" }, text_id = 7792 }
[steps.checkpoint]
window_ms = 500
replies = [384]
expect = [
  { opcode = 384, path = ["text_id"], value = { type = "unsigned", value = 7792 }, count = 1 },
]
"#;
    assert!(MENU.contains(query));
    let silent = MENU.replace(
        query,
        r#"send = { opcode = "CMSG_NPC_TEXT_QUERY", target = { fixture = "guide" }, text_id = 7792 }
[steps.checkpoint]
window_ms = 500
silent = true
replies = [81]
"#,
    );
    assert!(Scenario::parse(&silent).is_err());
}

#[test]
fn an_answer_to_a_refused_gossip_request_differs() {
    let golden = catalogue::get("gossip_menu").unwrap();
    for step in ["not_offered", "level_gated_option", "out_of_range"] {
        let mut candidate = golden.trace().clone();
        let after_barrier = candidate
            .packets
            .iter()
            .position(|packet| packet.checkpoint == step && packet.opcode == 0x0051)
            .unwrap()
            + 1;
        let mut answer = candidate.packets[after_barrier - 1].clone();
        answer.opcode = 0x017d;
        answer.stream = Stream::Unexpected;
        answer.fields.clear();
        candidate.packets.insert(after_barrier, answer);

        let comparison = compare(&golden, &candidate, &[]).unwrap();
        assert!(
            comparison.differences.iter().any(|difference| {
                difference.rule == "unexpected_packet"
                    && difference.checkpoint == step
                    && difference.opcode == Some(0x017d)
            }),
            "{step}"
        );
    }
}

#[test]
fn swapped_option_texts_are_a_rule_difference() {
    let golden = catalogue::get("gossip_menu").unwrap();
    let mut candidate = golden.trace().clone();
    let Some(RecordedField::List(options)) = packet(&mut candidate, "hello", 0x017d)
        .fields
        .get_mut("options")
    else {
        panic!()
    };
    let (first, rest) = options.split_at_mut(1);
    let (RecordedField::Object(first), RecordedField::Object(second)) =
        (&mut first[0], &mut rest[0])
    else {
        panic!()
    };
    std::mem::swap(
        first.get_mut("text").unwrap(),
        second.get_mut("text").unwrap(),
    );

    let comparison = compare(&golden, &candidate, &[]).unwrap();
    assert!(comparison.differences.iter().any(|difference| {
        difference.classification == DifferenceClass::Rule
            && difference.checkpoint == "hello"
            && difference
                .field_path
                .last()
                .is_some_and(|name| name == "text")
    }));
}

#[test]
fn a_reply_from_the_other_creature_of_one_entry_differs() {
    let golden = catalogue::get("gossip_menu").unwrap();
    let nearby = created_guid(golden.trace(), 15303, 16004.0);
    let distant = created_guid(golden.trace(), 15303, 16030.0);
    assert_ne!(nearby, distant);
    let mut candidate = golden.trace().clone();
    let reply = packet(&mut candidate, "in_range", 0x017d);
    assert_eq!(reply.fields["guid"], RecordedField::Guid(nearby));
    reply
        .fields
        .insert("guid".into(), RecordedField::Guid(distant));

    let comparison = compare(&golden, &candidate, &[]).unwrap();
    assert!(comparison.differences.iter().any(|difference| {
        difference.rule == "fixture_guid" && difference.checkpoint == "in_range"
    }));
}

#[test]
fn a_gossip_step_binds_every_reply_that_names_the_creature() {
    // No recorded step holds two such replies, so give the option's answer a menu too.
    let text = include_str!("../scenarios/gossip_conditions.toml")
        .replace("replies = [382, 682]", "replies = [382, 381, 682]");
    let mut trace = catalogue::get("gossip_conditions").unwrap().trace().clone();
    let mut menu = packet(&mut trace, "conditional_option", 0x017d).clone();
    menu.checkpoint = "option_result".into();
    menu.stream = Stream::Reply("option_result".into());
    let at = trace
        .packets
        .iter()
        .position(|packet| packet.checkpoint == "option_result" && packet.opcode == 0x02aa)
        .unwrap();
    menu.received_after_ms = trace.packets[at].received_after_ms;
    trace.packets.insert(at, menu);
    trace.header.scenario_sha256 = Sha256Digest::of(text.as_bytes());
    let golden = GoldenTrace::new(&text, trace).unwrap();

    for opcode in [0x017d, 0x02aa] {
        let mut candidate = golden.trace().clone();
        packet(&mut candidate, "option_result", opcode)
            .fields
            .insert("guid".into(), RecordedField::Guid(u64::MAX));
        let comparison = compare(&golden, &candidate, &[]).unwrap();
        assert!(
            comparison.differences.iter().any(|difference| {
                difference.rule == "fixture_guid"
                    && difference.checkpoint == "option_result"
                    && difference.opcode == Some(opcode)
            }),
            "{opcode}"
        );
    }
}
