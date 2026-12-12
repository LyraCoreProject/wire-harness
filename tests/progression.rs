use wire_client::decode::{decode, Field};

#[test]
fn level_up_keeps_all_power_and_stat_gains() {
    let body: Vec<_> = (1u32..=12).flat_map(u32::to_le_bytes).collect();
    let packet = decode(0x01d4, &body).unwrap();
    let names = [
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
    ];
    assert_eq!(packet.fields.len(), names.len());
    for (name, value) in names.into_iter().zip(1u64..) {
        assert_eq!(packet.fields[name], Field::Unsigned(value));
    }
    for end in 0..body.len() {
        assert!(decode(0x01d4, &body[..end]).is_err());
    }
    let mut extended = body;
    extended.push(0);
    assert!(decode(0x01d4, &extended).is_err());
}

#[test]
fn kill_logs_distinguish_caster_victim_and_spell() {
    let killer = 0x1234_5678_9abc_def0u64;
    let victim = 0xf130_0000_0012_3456u64;
    let mut kill = killer.to_le_bytes().to_vec();
    kill.extend(victim.to_le_bytes());
    let mut instant = victim.to_le_bytes().to_vec();
    instant.extend(18761u32.to_le_bytes());
    for (opcode, mut body, key, expected) in [
        (0x01f5, kill, "killer", Field::Guid(killer)),
        (0x032f, instant, "spell", Field::Unsigned(18761)),
    ] {
        let packet = decode(opcode, &body).unwrap();
        assert_eq!(packet.fields["victim"], Field::Guid(victim));
        assert_eq!(packet.fields[key], expected);
        for end in 0..body.len() {
            assert!(decode(opcode, &body[..end]).is_err());
        }
        body.push(0);
        assert!(decode(opcode, &body).is_err());
    }
}

#[test]
fn solo_kill_credits_the_killer_for_the_logged_victim() {
    use wire_client::trace::RecordedField::{Guid, List, Object, Unsigned};

    let golden = wire_client::catalogue::get("kill_bogling").unwrap();
    let trace = golden.trace();
    let player = Guid(trace.header.character_guid);
    let packets = &trace.packets;
    let log = |opcode| {
        &packets
            .iter()
            .find(|p| p.checkpoint == "solo_kill" && p.opcode == opcode)
            .unwrap()
            .fields
    };
    assert_eq!(log(501)["killer"], player);
    assert_eq!(log(501)["victim"], log(815)["victim"]);
    assert_eq!(log(464)["guid"], log(501)["victim"]);
    assert_eq!(log(464)["xp"], Unsigned(70));

    // The corpse and the Character can share an update or arrive separately.
    let mut gains = Vec::new();
    for packet in packets.iter().filter(|p| p.checkpoint == "solo_kill") {
        let Some(List(objects)) = packet.fields.get("objects") else {
            continue;
        };
        for object in objects {
            let Object(fields) = object else {
                panic!("invalid update object");
            };
            if fields["guid"] == player {
                let Object(values) = &fields["values"] else {
                    panic!("missing Character values");
                };
                gains.extend(values.get("field_716"));
            }
        }
    }
    assert_eq!(gains, [&Unsigned(70)]);
}
