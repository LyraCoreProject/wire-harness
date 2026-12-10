use std::collections::BTreeMap;
use wire_client::compare::compare;
use wire_client::decode::{decode, Field};
use wire_client::scenario::{ClientPacket, Scenario, Target};
use wire_client::trace::{RecordedField, RecordedPacket, Trace};

#[test]
fn spell_requests_use_unit_target_mask_and_packed_guid() {
    let request = ClientPacket::CastSpell {
        target: Some(Target::Character),
        spell_id: 5504,
    };
    assert_eq!(
        request.encode(0x010203, &BTreeMap::new()).unwrap(),
        (302, vec![128, 21, 0, 0, 2, 0, 7, 3, 2, 1])
    );
    assert_eq!(
        ClientPacket::CancelCast { spell_id: 5504 }
            .encode(7, &BTreeMap::new())
            .unwrap(),
        (303, vec![128, 21, 0, 0])
    );
}

#[test]
fn spell_fixture_refuses_zero_overflow_and_duplicate_ids() {
    let text = include_str!("../scenarios/cast_and_interrupt.toml");
    assert!(Scenario::parse(text).is_ok());
    for id in [0, 65536] {
        assert!(
            Scenario::parse(&text.replacen("spell_id = 5504", &format!("spell_id = {id}"), 1))
                .is_err()
        );
    }
    let duplicate = text.replace(
        "[[steps]]\nid = \"begin\"",
        "[[fixtures]]\nverb = \"spell\"\nspell_id = 5504\n\n[[steps]]\nid = \"begin\"",
    );
    assert!(Scenario::parse(&duplicate).is_err());
}

#[test]
fn initial_spell_list_checks_spell_slots_and_cooldown_layouts() {
    let body = [0, 1, 0, 128, 21, 0, 0, 0, 0];
    let packet = decode(298, &body).unwrap();
    assert_eq!(
        packet.fields["spells"],
        Field::List(vec![Field::Object(BTreeMap::from([
            ("id".into(), Field::Unsigned(5504)),
            ("slot".into(), Field::Signed(0))
        ]))])
    );
    for end in 0..body.len() {
        assert!(decode(298, &body[..end]).is_err());
    }
}

#[test]
fn spell_failures_keep_result_reason_and_interrupted_caster() {
    let body = [128, 21, 0, 0, 2, 35];
    let packet = decode(304, &body).unwrap();
    assert_eq!(packet.fields["spell"], Field::Unsigned(5504));
    assert_eq!(packet.fields["reason"], Field::Unsigned(35));
    for end in 0..body.len() {
        assert!(decode(304, &body[..end]).is_err());
    }
    let mut body = 7u64.to_le_bytes().to_vec();
    body.extend(5504u32.to_le_bytes());
    assert_eq!(decode(678, &body).unwrap().fields["guid"], Field::Guid(7));
    for end in 0..body.len() {
        assert!(decode(678, &body[..end]).is_err());
    }
}

#[test]
fn self_effect_cast_omits_explicit_unit_target() {
    assert_eq!(
        ClientPacket::CastSpell {
            target: None,
            spell_id: 5504
        }
        .encode(7, &BTreeMap::new())
        .unwrap(),
        (302, vec![128, 21, 0, 0, 0, 0])
    );
}

#[test]
fn create_item_execute_log_checks_effect_and_item_entries() {
    let mut body = vec![1, 7];
    for word in [5504u32, 1, 24, 1, 5350] {
        body.extend(word.to_le_bytes());
    }
    let packet = decode(588, &body).unwrap();
    assert_eq!(packet.fields["caster"], Field::Guid(7));
    assert_eq!(packet.fields["spell"], Field::Unsigned(5504));
    for end in 0..body.len() {
        assert!(decode(588, &body[..end]).is_err());
    }
    body[10] = 2;
    assert!(decode(588, &body).is_err());
}

#[test]
fn interrupted_and_completed_casts_keep_actor_item_and_refusal_fields_strict() {
    use wire_client::trace::RecordedField;
    let golden = wire_client::catalogue::get("cast_and_interrupt").unwrap();
    assert!(wire_client::compare::compare(&golden, golden.trace(), &[])
        .unwrap()
        .is_match());
    for (checkpoint, opcode, field, value) in [
        ("interrupt", 304, "reason", RecordedField::Unsigned(10)),
        ("finish", 358, "count", RecordedField::Unsigned(3)),
        ("bad_target", 304, "reason", RecordedField::Unsigned(35)),
        ("finish", 305, "caster", RecordedField::Guid(999)),
    ] {
        let mut candidate = golden.trace().clone();
        let packet = candidate
            .packets
            .iter_mut()
            .find(|packet| packet.checkpoint == checkpoint && packet.opcode == opcode)
            .unwrap();
        packet.fields.insert(field.into(), value);
        assert!(!wire_client::compare::compare(&golden, &candidate, &[])
            .unwrap()
            .is_match());
    }
}

#[test]
fn aura_duration_and_channel_packets_keep_their_slot_spell_and_time() {
    let aura = [3, 64, 119, 27, 0];
    let packet = decode(311, &aura).unwrap();
    assert_eq!(packet.fields["slot"], Field::Unsigned(3));
    assert_eq!(packet.fields["duration"], Field::TimeMs(1_800_000));
    let start = [47, 60, 0, 0, 184, 11, 0, 0];
    let packet = decode(313, &start).unwrap();
    assert_eq!(packet.fields["spell"], Field::Unsigned(15407));
    assert_eq!(packet.fields["duration"], Field::TimeMs(3000));
    let update = [0, 0, 0, 0];
    let packet = decode(314, &update).unwrap();
    assert_eq!(packet.fields["duration"], Field::TimeMs(0));
    for (opcode, body) in [(311, &aura[..]), (313, &start[..]), (314, &update[..])] {
        for end in 0..body.len() {
            assert!(decode(opcode, &body[..end]).is_err());
        }
    }
}

#[test]
fn periodic_damage_log_keeps_both_units_and_the_damage_record() {
    let mut body = vec![1, 9, 1, 7];
    for value in [172_u32, 1, 3, 10, 5, 2, 0] {
        body.extend(value.to_le_bytes());
    }
    let packet = decode(590, &body).unwrap();
    assert_eq!(packet.fields["target"], Field::Guid(9));
    assert_eq!(packet.fields["caster"], Field::Guid(7));
    assert_eq!(packet.fields["spell"], Field::Unsigned(172));
    assert_eq!(packet.fields["damage"], Field::Unsigned(10));
    assert_eq!(packet.fields["school"], Field::Unsigned(5));
    assert_eq!(packet.fields["absorbed"], Field::Unsigned(2));
    assert_eq!(packet.fields["resisted"], Field::Signed(0));
    for end in 0..body.len() {
        assert!(decode(590, &body[..end]).is_err());
    }
    let mut heal = body.clone();
    heal[12] = 8;
    assert!(decode(590, &heal).is_err());
}

#[test]
fn chain_targets_and_run_speed_keep_their_units() {
    let mut body = 7_u64.to_le_bytes().to_vec();
    body.extend(15407_u32.to_le_bytes());
    body.extend(1_u32.to_le_bytes());
    body.extend(9_u64.to_le_bytes());
    let packet = decode(816, &body).unwrap();
    assert_eq!(packet.fields["caster"], Field::Guid(7));
    assert_eq!(packet.fields["targets"], Field::List(vec![Field::Guid(9)]));
    for end in 0..body.len() {
        assert!(decode(816, &body[..end]).is_err());
    }
    for opcode in [766, 767, 768] {
        let speed = decode(opcode, &[1, 9, 0, 0, 128, 64]).unwrap();
        assert_eq!(speed.fields["guid"], Field::Guid(9));
        assert_eq!(speed.fields["speed"], Field::Float(4.0));
    }
}

/// The update objects of one object update packet after the opening.
fn update_objects(packet: &RecordedPacket) -> Option<&[RecordedField]> {
    match packet.fields.get("objects") {
        Some(RecordedField::List(objects))
            if packet.opcode == 169 && packet.checkpoint != "opening" =>
        {
            Some(objects)
        }
        _ => None,
    }
}

#[test]
fn cast_traces_compare_creature_updates_and_not_their_batching() {
    let golden = wire_client::catalogue::get("spell_cast_channel").unwrap();
    let trace = golden.trace();
    let matches = |candidate: &Trace| compare(&golden, candidate, &[]).unwrap().is_match();

    let mut split = trace.clone();
    split.packets = trace
        .packets
        .iter()
        .flat_map(|packet| match update_objects(packet) {
            Some(objects) => objects
                .iter()
                .map(|object| {
                    let mut one = packet.clone();
                    one.fields
                        .insert("objects".into(), RecordedField::List(vec![object.clone()]));
                    one
                })
                .collect::<Vec<_>>(),
            None => vec![packet.clone()],
        })
        .collect();
    let mut joined = trace.clone();
    joined.packets.clear();
    for packet in &trace.packets {
        let last = joined
            .packets
            .last_mut()
            .filter(|last| last.checkpoint == packet.checkpoint && update_objects(last).is_some());
        match (
            last.and_then(|last| last.fields.get_mut("objects")),
            update_objects(packet),
        ) {
            (Some(RecordedField::List(objects)), Some(more)) => objects.extend_from_slice(more),
            _ => joined.packets.push(packet.clone()),
        }
    }
    assert!(split.packets != trace.packets || joined.packets != trace.packets);
    assert!(matches(&split));
    assert!(matches(&joined));

    // The totem's first debuff slot (field_79) is set at the hit and cleared when the channel runs out.
    let mut changed = 0;
    for (index, packet) in trace.packets.iter().enumerate() {
        for (object, update) in update_objects(packet)
            .unwrap_or_default()
            .iter()
            .enumerate()
        {
            let RecordedField::Object(update) = update else {
                continue;
            };
            let Some(RecordedField::Object(values)) = update.get("values") else {
                continue;
            };
            let Some(RecordedField::Unsigned(aura)) = values.get("field_79") else {
                continue;
            };
            let mut candidate = trace.clone();
            let Some(RecordedField::List(objects)) =
                candidate.packets[index].fields.get_mut("objects")
            else {
                unreachable!()
            };
            let RecordedField::Object(update) = &mut objects[object] else {
                unreachable!()
            };
            let Some(RecordedField::Object(values)) = update.get_mut("values") else {
                unreachable!()
            };
            values.insert(
                "field_79".into(),
                RecordedField::Unsigned(u64::from(*aura == 0)),
            );
            assert!(!matches(&candidate));
            changed += 1;
        }
    }
    assert_eq!(changed, 2);
}
