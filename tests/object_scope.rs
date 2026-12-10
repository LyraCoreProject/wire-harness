//! `character_scope` with `all_objects`, and the unit target and channel object links, checked on
//! the spell cast Golden Traces.

use std::collections::BTreeMap;

use wire_client::catalogue::{get, ENTRIES};
use wire_client::compare::{compare, Comparison};
use wire_client::scenario::Scenario;
use wire_client::strictness::analyze;
use wire_client::trace::{GoldenTrace, RecordedField, RecordedPacket, Trace};

const SCOPE: &str = "fixture_object_updates";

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

fn guid(object: &BTreeMap<String, RecordedField>) -> u64 {
    match object.get("guid") {
        Some(RecordedField::Guid(guid)) => *guid,
        other => panic!("update object without a GUID: {other:?}"),
    }
}

/// One packet per update field of the chosen objects. A GUID's two words stay together, as one
/// server update sends them.
fn split_fields(packet: &RecordedPacket, chosen: impl Fn(u64) -> bool) -> Vec<RecordedPacket> {
    let Some(objects) = update_objects(packet) else {
        return vec![packet.clone()];
    };
    let one = |object: BTreeMap<String, RecordedField>| {
        let mut packet = packet.clone();
        packet.fields.insert(
            "objects".into(),
            RecordedField::List(vec![RecordedField::Object(object)]),
        );
        packet
    };
    let mut packets = Vec::new();
    for object in objects {
        let RecordedField::Object(object) = object else {
            panic!("update entry is not an object");
        };
        let Some(RecordedField::Object(values)) = object.get("values") else {
            packets.push(one(object.clone()));
            continue;
        };
        if !chosen(guid(object)) {
            packets.push(one(object.clone()));
            continue;
        }
        let mut groups = BTreeMap::<&str, BTreeMap<String, RecordedField>>::new();
        for (name, value) in values {
            let low = match name.as_str() {
                "field_17" => "field_16",
                "field_21" => "field_20",
                name => name,
            };
            groups
                .entry(low)
                .or_default()
                .insert(name.clone(), value.clone());
        }
        for values in groups.into_values() {
            let mut object = object.clone();
            object.insert("values".into(), RecordedField::Object(values));
            packets.push(one(object));
        }
    }
    packets
}

/// Every value of `field_<low>` after the opening, with the object that carries it.
fn links(trace: &Trace, low: u16) -> Vec<(u64, u64)> {
    let name = format!("field_{low}");
    trace
        .packets
        .iter()
        .filter_map(update_objects)
        .flatten()
        .filter_map(|object| {
            let RecordedField::Object(object) = object else {
                return None;
            };
            let RecordedField::Object(values) = object.get("values")? else {
                return None;
            };
            match values.get(&name)? {
                RecordedField::Unsigned(value) => Some((guid(object), *value)),
                _ => None,
            }
        })
        .collect()
}

/// Points every non-zero link in `field_<low>` after the opening at `target`.
fn relink(trace: &Trace, low: u16, target: u64) -> Trace {
    let (low_name, high_name) = (format!("field_{low}"), format!("field_{}", low + 1));
    let mut trace = trace.clone();
    for packet in &mut trace.packets {
        if update_objects(packet).is_none() {
            continue;
        }
        let Some(RecordedField::List(objects)) = packet.fields.get_mut("objects") else {
            continue;
        };
        for object in objects {
            let RecordedField::Object(object) = object else {
                continue;
            };
            let Some(RecordedField::Object(values)) = object.get_mut("values") else {
                continue;
            };
            if matches!(values.get(&low_name), Some(RecordedField::Unsigned(value)) if *value != 0)
            {
                values.insert(
                    low_name.clone(),
                    RecordedField::Unsigned(target & u64::from(u32::MAX)),
                );
                values.insert(high_name.clone(), RecordedField::Unsigned(target >> 32));
            }
        }
    }
    trace
}

fn rules(comparison: &Comparison) -> Vec<&str> {
    comparison
        .differences
        .iter()
        .map(|difference| difference.rule.as_str())
        .collect()
}

#[test]
fn split_and_batched_updates_match_for_the_character_and_the_creature() {
    let golden = get("spell_cast_channel").unwrap();
    let trace = golden.trace();
    let character = trace.header.character_guid;
    let matches = |candidate: &Trace| compare(&golden, candidate, &[]).unwrap().is_match();

    for own in [true, false] {
        let mut split = trace.clone();
        split.packets = trace
            .packets
            .iter()
            .flat_map(|packet| split_fields(packet, |guid| (guid == character) == own))
            .collect();
        assert!(split.packets != trace.packets);
        assert!(matches(&split), "Character objects split: {own}");
    }

    let mut split = trace.clone();
    split.packets = trace
        .packets
        .iter()
        .flat_map(|packet| split_fields(packet, |_| true))
        .collect();
    let mut joined = split.clone();
    joined.packets.clear();
    for packet in &split.packets {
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
    assert!(joined.packets.len() < split.packets.len());
    assert!(matches(&joined));
}

#[test]
fn creature_aura_slot_is_compared() {
    let golden = get("spell_cast_channel").unwrap();
    let trace = golden.trace();
    // The totem's first debuff slot is set at the hit and cleared when the channel runs out.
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
            assert!(!compare(&golden, &candidate, &[]).unwrap().is_match());
            changed += 1;
        }
    }
    assert_eq!(changed, 2);
}

#[test]
fn unit_target_and_channel_object_bind_the_whole_guid() {
    let golden = get("spell_cast_channel").unwrap();
    let trace = golden.trace();
    let character = trace.header.character_guid;
    let (totem, _) = links(trace, 16)[0];
    let (_, channel_low) = links(trace, 20)[0];
    assert_eq!(channel_low, totem & u64::from(u32::MAX));

    for (field, wrong) in [
        (16, totem),
        (16, character + 1),
        (20, character),
        (20, totem + 1),
    ] {
        let comparison = compare(&golden, &relink(trace, field, wrong), &[]).unwrap();
        assert!(
            rules(&comparison).contains(&"guid_bijection"),
            "field_{field} = {wrong:#x}: {comparison:#?}"
        );
    }
}

/// Game objects reuse the target's field number, so the link rule leaves their words exact.
#[test]
fn unit_link_rules_do_not_bind_game_object_words() {
    let entry = ENTRIES
        .iter()
        .find(|entry| entry.id == "spell_cast_channel")
        .unwrap();
    let with_game_object = |word: u64| {
        let mut trace = Trace::parse(entry.trace.as_bytes()).unwrap();
        let values = BTreeMap::from([
            ("field_16".to_owned(), RecordedField::Unsigned(word)),
            ("field_17".to_owned(), RecordedField::Unsigned(0)),
        ]);
        let object = BTreeMap::from([
            (
                "guid".to_owned(),
                RecordedField::Guid(0xf110_0000_0000_0001),
            ),
            ("kind".to_owned(), RecordedField::Unsigned(0)),
            ("values".to_owned(), RecordedField::Object(values)),
        ]);
        let objects = trace
            .packets
            .iter_mut()
            .filter(|packet| packet.checkpoint != "opening")
            .find_map(|packet| match packet.fields.get_mut("objects") {
                Some(RecordedField::List(objects)) => Some(objects),
                _ => None,
            })
            .unwrap();
        objects.push(RecordedField::Object(object));
        trace
    };
    let golden = GoldenTrace::new(entry.scenario, with_game_object(7)).unwrap();
    assert!(compare(&golden, golden.trace(), &[]).unwrap().is_match());
    let comparison = compare(&golden, &with_game_object(8), &[]).unwrap();
    assert_eq!(rules(&comparison), ["exact_field"], "{comparison:#?}");
}

#[test]
fn all_objects_scope_parses_and_validates() {
    let text = ENTRIES
        .iter()
        .find(|entry| entry.id == "spell_cast_channel")
        .unwrap()
        .scenario;
    let all_objects = |text: &str| {
        Scenario::parse(text)
            .unwrap()
            .rules
            .character_scope
            .unwrap()
            .all_objects
    };
    assert!(all_objects(text));
    assert!(!all_objects(&text.replacen("all_objects = true\n", "", 1)));
    for wrong in ["all_object = true", "all_objects = \"yes\""] {
        assert!(Scenario::parse(&text.replacen("all_objects = true", wrong, 1)).is_err());
    }

    // Split updates have no stable packet index to select.
    let tolerance = format!(
        "{text}\n[[rules.tolerances]]\nname = 'totem_health'\nreason = 'Test only.'\n\
         opcode = 169\npath = ['objects', '0', 'values', 'field_22']\ntolerance = 1.0\n"
    );
    assert!(Scenario::parse(&tolerance).is_ok());
    assert!(Scenario::parse(&format!("{tolerance}packet_index = 0\n")).is_err());
}

#[test]
fn strictness_gate_detects_creature_mutations_under_all_objects() {
    for id in ["spell_cast_kinds", "spell_cast_channel"] {
        let report = analyze(&get(id).unwrap()).unwrap();
        assert!(
            report.unexplained_survivors.is_empty(),
            "{id}: {:?}",
            report.unexplained_survivors
        );
        assert!(report.rule_intents[SCOPE].contains("every object is kept"));
        for field in ["field_16", "field_79"] {
            let id_end = format!(".values.{field}/plus_one");
            assert!(
                report
                    .detected_mutations
                    .iter()
                    .any(|mutation| mutation.ends_with(&id_end)),
                "{id}: no detected {field} mutation"
            );
        }
    }
}

#[test]
fn strictness_gate_names_the_scope_for_reordered_updates_of_different_fields() {
    let entry = ENTRIES
        .iter()
        .find(|entry| entry.id == "spell_cast_channel")
        .unwrap();
    let mut trace = Trace::parse(entry.trace.as_bytes()).unwrap();
    trace.packets = trace
        .packets
        .iter()
        .flat_map(|packet| split_fields(packet, |_| true))
        .collect();
    let report = analyze(&GoldenTrace::new(entry.scenario, trace).unwrap()).unwrap();
    assert!(
        report.unexplained_survivors.is_empty(),
        "{:?}",
        report.unexplained_survivors
    );
    assert!(report.excused_mutations[SCOPE]
        .iter()
        .any(|mutation| mutation.ends_with("/swap_neighbour")));
}
