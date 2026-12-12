use std::collections::BTreeMap;
use wire_client::decode::{decode, Field};
use wire_client::scenario::{ClientPacket, Target};

#[test]
fn far_sight_selects_body_or_remote_view_with_one_byte() {
    for enabled in [false, true] {
        let packet = ClientPacket::FarSight { enabled };
        assert_eq!(
            packet.encode(1, &BTreeMap::new()).unwrap(),
            (0x027a, vec![u8::from(enabled)])
        );
    }
}

#[test]
fn a_summon_response_returns_only_the_inviting_players_guid() {
    let guid = 0x123456789abcdef0u64;
    let mut body = guid.to_le_bytes().to_vec();
    body.extend(12u32.to_le_bytes());
    body.extend(120_000u32.to_le_bytes());
    let invite = decode(0x02ab, &body).unwrap();
    assert_eq!(invite.fields["summoner"], Field::Guid(guid));
    assert_eq!(invite.fields["zone"], Field::Unsigned(12));
    assert_eq!(invite.fields["delay"], Field::TimeMs(120_000));
    assert!(decode(0x02ab, &body[..15]).is_err());
    body.push(1);
    assert!(decode(0x02ab, &body).is_err());

    let packet = ClientPacket::SummonResponse {
        target: Target::NamedCharacter("caster".into()),
    };
    let players = BTreeMap::from([("caster".into(), guid)]);
    assert_eq!(
        packet.encode_with(1, &BTreeMap::new(), &players).unwrap(),
        (0x02ac, guid.to_le_bytes().to_vec())
    );
}

#[test]
fn ritual_selects_the_player_and_helpers_use_the_created_portal() {
    let subject = 42u64;
    let portal = (0xf110u64 << 48) | (36727 << 24) | 123;
    let select = ClientPacket::SetSelection {
        target: Target::NamedCharacter("subject".into()),
    };
    let players = BTreeMap::from([("subject".into(), subject)]);
    assert_eq!(
        select.encode_with(1, &BTreeMap::new(), &players).unwrap(),
        (0x013d, subject.to_le_bytes().to_vec())
    );
    let join = ClientPacket::UseSummoningPortal;
    assert!(join.encode(2, &BTreeMap::new()).is_err());
    let handles = BTreeMap::from([("summoning_portal".into(), portal)]);
    assert_eq!(
        join.encode(2, &handles).unwrap(),
        (0x00b1, portal.to_le_bytes().to_vec())
    );
}

#[test]
fn ritual_execute_log_names_the_summoning_portal() {
    let mut body = vec![1, 7];
    for word in [698_u32, 1, 50, 1] {
        body.extend(word.to_le_bytes());
    }
    let target = (0xf110_u64 << 48) | (36727 << 24) | 9;
    body.extend(target.to_le_bytes());
    let packet = decode(588, &body).unwrap();
    assert_eq!(
        packet.fields["effects"],
        Field::List(vec![Field::Object(BTreeMap::from([
            ("kind".into(), Field::Unsigned(50)),
            ("targets".into(), Field::List(vec![Field::Guid(target)])),
        ]))])
    );
    for end in 0..body.len() {
        assert!(decode(588, &body[..end]).is_err());
    }
}

#[test]
fn transfer_aborted_has_exactly_one_reason_byte() {
    for reason in [1, 2, 3, 5] {
        let packet = decode(0x0040, &[reason]).unwrap();
        assert_eq!(packet.fields["reason"], Field::Unsigned(reason.into()));
    }
    assert!(decode(0x0040, &[]).is_err());
    assert!(decode(0x0040, &[1, 0]).is_err());
}

#[test]
fn full_instance_requires_the_refusal_and_return_map_for_the_late_player() {
    use wire_client::compare::compare;
    use wire_client::trace::RecordedField;

    let golden = wire_client::catalogue::get("failed_transfer").unwrap();
    assert!(compare(&golden, golden.trace(), &[]).unwrap().is_match());
    for (opcode, key, wrong) in [(64, "reason", 2), (63, "map", 429), (62, "map", 429)] {
        let mut candidate = golden.trace().clone();
        let packet = candidate
            .packets
            .iter_mut()
            .find(|p| p.checkpoint == "full" && p.opcode == opcode)
            .unwrap();
        assert_eq!(packet.character.as_deref(), Some("late"));
        assert_eq!(packet.fields[key], RecordedField::Unsigned(1));
        packet
            .fields
            .insert(key.into(), RecordedField::Unsigned(wrong));
        assert!(!compare(&golden, &candidate, &[]).unwrap().is_match());
    }
}
