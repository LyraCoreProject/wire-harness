use std::collections::BTreeMap;
use wire_client::decode::{decode, Field};
use wire_client::scenario::{ClientPacket, Scenario, Target};

#[test]
fn spell_requests_use_unit_target_mask_and_packed_guid() {
    let request = ClientPacket::CastSpell {
        item_target: None,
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
            item_target: None,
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
fn periodic_mana_leech_log_keeps_power_amount_and_gain_multiplier() {
    let mut body = vec![1, 9, 1, 7];
    for value in [5138_u32, 1, 64, 0, 44] {
        body.extend(value.to_le_bytes());
    }
    body.extend(1.0_f32.to_le_bytes());
    let packet = decode(590, &body).unwrap();
    assert_eq!(packet.fields["aura"], Field::Unsigned(64));
    assert_eq!(packet.fields["power_type"], Field::Unsigned(0));
    assert_eq!(packet.fields["amount"], Field::Unsigned(44));
    assert_eq!(packet.fields["multiplier"], Field::Float(1.0));
    for end in 0..body.len() {
        assert!(decode(590, &body[..end]).is_err());
    }
    body[24..].copy_from_slice(&f32::NAN.to_le_bytes());
    assert!(decode(590, &body).is_err());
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

#[test]
fn summon_animation_and_resource_logs_keep_their_full_payloads() {
    let guid = 0xf130_0012_3400_0001_u64;
    assert_eq!(
        decode(532, &guid.to_le_bytes()).unwrap().fields["guid"],
        Field::Guid(guid)
    );
    for opcode in [336, 337] {
        let mut body = vec![1, 9, 1, 7];
        body.extend(3591u32.to_le_bytes());
        if opcode == 337 {
            body.extend(1u32.to_le_bytes());
        }
        body.extend(100u32.to_le_bytes());
        if opcode == 336 {
            body.push(0);
        }
        let packet = decode(opcode, &body).unwrap();
        assert_eq!(packet.fields["target"], Field::Guid(9));
        assert_eq!(packet.fields["amount"], Field::Unsigned(100));
        for end in 0..body.len() {
            assert!(decode(opcode, &body[..end]).is_err());
        }
        body.push(0);
        assert!(decode(opcode, &body).is_err());
    }
    for effect in [10u32, 30, 38, 67, 79, 87, 88, 89, 90, 104] {
        let mut body = vec![1, 7];
        for word in [3591u32, 1, effect, 1] {
            body.extend(word.to_le_bytes());
        }
        body.extend(guid.to_le_bytes());
        if effect == 30 {
            body.extend([0; 8]);
        }
        if effect == 10 || effect == 67 {
            body.extend([0; 5]);
        }
        assert!(decode(588, &body).is_ok());
        for end in 0..body.len() {
            assert!(decode(588, &body[..end]).is_err());
        }
    }
}

#[test]
fn polymorph_execute_log_names_the_dispel_mechanic_target() {
    let mut body = vec![1, 7];
    for word in [118_u32, 1, 108, 1] {
        body.extend(word.to_le_bytes());
    }
    let target = 0xf130_0006_2600_0009_u64;
    body.extend(target.to_le_bytes());
    let packet = decode(588, &body).unwrap();
    assert_eq!(
        packet.fields["effects"],
        Field::List(vec![Field::Object(BTreeMap::from([
            ("kind".into(), Field::Unsigned(108)),
            ("targets".into(), Field::List(vec![Field::Guid(target)])),
        ]))])
    );
    for end in 0..body.len() {
        assert!(decode(588, &body[..end]).is_err());
    }
}

#[test]
fn spell_requests_use_item_target_mask_and_packed_guid() {
    let fixtures = BTreeMap::from([("bracers".to_owned(), 0x4000_0000_0000_0201)]);
    for (request, opcode, prefix) in [
        (
            ClientPacket::CastSpell {
                item_target: Some("bracers".into()),
                target: None,
                spell_id: 7418,
            },
            302,
            vec![250, 28, 0, 0],
        ),
        (
            ClientPacket::UseItem {
                bag: 255,
                slot: 26,
                spell_slot: 0,
                item_target: Some("bracers".into()),
            },
            171,
            vec![255, 26, 0],
        ),
    ] {
        let mut body = prefix;
        body.extend([16, 0, 131, 1, 2, 64]);
        assert_eq!(request.encode(7, &fixtures).unwrap(), (opcode, body));
        assert!(request.encode(7, &BTreeMap::new()).is_err());
    }
}

#[test]
fn enchantment_log_decodes_id_entry_and_participants() {
    let mut body = 7u64.to_le_bytes().to_vec();
    body.extend(9u64.to_le_bytes());
    body.extend(2384u32.to_le_bytes());
    body.extend(41u32.to_le_bytes());
    body.push(0);
    let packet = decode(471, &body).unwrap();
    assert_eq!(packet.fields["caster"], Field::Guid(7));
    assert_eq!(packet.fields["owner"], Field::Guid(9));
    assert_eq!(packet.fields["entry"], Field::Unsigned(2384));
    assert_eq!(packet.fields["enchantment"], Field::Unsigned(41));
    assert_eq!(packet.fields["show_affiliation"], Field::Unsigned(0));
    for end in 0..body.len() {
        assert!(decode(471, &body[..end]).is_err());
    }
    body[24] = 2;
    assert!(decode(471, &body).is_err());
}

#[test]
fn item_enchant_time_update_decodes_item_slot_and_seconds() {
    let guid = 0x4000_0000_0000_0201u64;
    let mut body = guid.to_le_bytes().to_vec();
    body.extend(1u32.to_le_bytes());
    body.extend(1800u32.to_le_bytes());
    body.extend(7u64.to_le_bytes());
    let packet = decode(491, &body).unwrap();
    assert_eq!(packet.fields["item"], Field::Guid(guid));
    assert_eq!(packet.fields["slot"], Field::Unsigned(1));
    assert_eq!(packet.fields["duration_seconds"], Field::Unsigned(1800));
    assert_eq!(packet.fields["owner"], Field::Guid(7));
    for end in 0..body.len() {
        assert!(decode(491, &body[..end]).is_err());
    }
}

#[test]
fn sheath_request_sends_one_little_endian_state_word() {
    let request = ClientPacket::SetSheathed { state: 1 };
    assert_eq!(
        request.encode(7, &BTreeMap::new()).unwrap(),
        (0x01e0, vec![1, 0, 0, 0])
    );
}

#[test]
fn cooldown_event_requires_a_spell_and_an_unpacked_caster_guid() {
    let caster = 0xf130_0000_0100_0007_u64;
    let mut body = 1856_u32.to_le_bytes().to_vec();
    body.extend(caster.to_le_bytes());
    let event = decode(0x0135, &body).unwrap();
    assert_eq!(event.fields["spell"], Field::Unsigned(1856));
    assert_eq!(event.fields["caster"], Field::Guid(caster));
    for end in 0..body.len() {
        assert!(decode(0x0135, &body[..end]).is_err());
    }
    body.push(0);
    assert!(decode(0x0135, &body).is_err());
}
