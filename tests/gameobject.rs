use std::collections::BTreeMap;

use wire_client::scenario::{ClientPacket, FixtureVerb, Scenario, Target};

const SCENARIO: &str = include_str!("../scenarios/gameobject_interaction.toml");

#[test]
fn gameobject_use_names_the_gameobject_with_a_full_guid() {
    let gate = 0xF110_02AD_FB01_2345u64;
    let fixtures = BTreeMap::from([("gate".to_owned(), gate)]);
    let request = ClientPacket::GameobjUse {
        target: Target::Fixture("gate".into()),
    };
    assert_eq!(
        request.encode(5, &fixtures).unwrap(),
        (0x00b1, gate.to_le_bytes().to_vec())
    );
    assert!(request.encode(5, &BTreeMap::new()).is_err());
}

#[test]
fn gameobject_fixtures_need_unique_ids_and_entries_and_bounded_offsets() {
    let scenario = Scenario::parse(SCENARIO).unwrap();
    let gameobject = |id: &str, entry, offset| FixtureVerb::Gameobject {
        id: id.into(),
        entry,
        offset,
    };
    for fixture in [
        gameobject("gate", 175613, 2.0),
        gameobject("other", 175611, 2.0),
        gameobject("other", 0, 2.0),
        gameobject("other", 175613, 100.5),
        gameobject("other", 175613, f32::NAN),
        gameobject("Other", 175613, 2.0),
    ] {
        let mut invalid = scenario.clone();
        invalid.fixtures.push(fixture);
        assert!(invalid.validate().is_err());
    }
    let mut valid = scenario;
    valid.fixtures.push(gameobject("other", 175613, -100.0));
    assert!(valid.validate().is_ok());
}

#[test]
fn only_a_gameobject_use_targets_a_gameobject_fixture() {
    for invalid in [
        SCENARIO.replace("fixture = \"far_gate\"", "fixture = \"absent\""),
        SCENARIO.replacen(
            "target = { fixture = \"gate\" }",
            "target = \"character\"",
            1,
        ),
        SCENARIO.replace("offset = 2.0", "offset = 2.0\ntypo = 1"),
    ] {
        assert!(Scenario::parse(&invalid).is_err());
    }
    let mut swing = Scenario::parse(SCENARIO).unwrap();
    swing.steps[0].checkpoint.replies = vec![0x0143];
    for (target, valid) in [("far_gate", false), ("rat", true)] {
        swing.steps[0].send = Some(ClientPacket::AttackSwing {
            target: Target::Fixture(target.into()),
        });
        let mut scenario = swing.clone();
        scenario.fixtures.push(FixtureVerb::Creature {
            id: "rat".into(),
            entry: 4075,
            offset: 3.0,
        });
        assert_eq!(scenario.validate().is_ok(), valid);
    }
    let creature = SCENARIO.replace(
        "verb = \"gameobject\"\nid = \"far_gate\"",
        "verb = \"creature\"\nid = \"far_gate\"",
    );
    assert_ne!(creature, SCENARIO);
    assert!(Scenario::parse(&creature).is_err());
}

#[test]
fn a_refused_use_declares_nothing_and_a_successful_use_asserts_its_update() {
    assert!(Scenario::parse(SCENARIO).is_ok());
    let open = SCENARIO.find("id = \"open\"").unwrap();
    let expect = open + SCENARIO[open..].find("expect = [").unwrap();
    let end = expect + SCENARIO[expect..].find("\n]\n").unwrap() + 3;
    let without_expect = format!("{}{}", &SCENARIO[..expect], &SCENARIO[end..]);
    assert!(without_expect.len() < SCENARIO.len());
    assert!(Scenario::parse(&without_expect).is_err());
    let too_far = SCENARIO.find("id = \"too_far\"").unwrap();
    let window = too_far + SCENARIO[too_far..].find("window_ms = 1000\n").unwrap() + 17;
    for declared in [
        "replies = [169]\n",
        "broadcasts = [{ opcode = 169, stream = \"values\" }]\n",
    ] {
        let invalid = format!("{}{declared}{}", &SCENARIO[..window], &SCENARIO[window..]);
        assert!(Scenario::parse(&invalid).is_err());
    }
}

#[test]
fn an_update_of_the_far_gate_instead_of_the_used_gate_is_a_difference() {
    use wire_client::trace::RecordedField;
    let golden = wire_client::catalogue::get("gameobject_interaction").unwrap();
    assert!(wire_client::compare::compare(&golden, golden.trace(), &[])
        .unwrap()
        .is_match());
    let created = |entry: u64| {
        golden
            .trace()
            .packets
            .iter()
            .filter(|packet| packet.checkpoint == "opening" && packet.opcode == 169)
            .filter_map(|packet| match packet.fields.get("objects") {
                Some(RecordedField::List(objects)) => Some(objects),
                _ => None,
            })
            .flatten()
            .find_map(|object| match object {
                RecordedField::Object(object) => match (object.get("guid"), object.get("values")) {
                    (Some(RecordedField::Guid(guid)), Some(RecordedField::Object(values)))
                        if values.get("field_3") == Some(&RecordedField::Unsigned(entry)) =>
                    {
                        Some(*guid)
                    }
                    _ => None,
                },
                _ => None,
            })
            .unwrap()
    };
    let (gate, far_gate) = (created(175611), created(175612));
    let mut candidate = golden.trace().clone();
    let updated = candidate
        .packets
        .iter_mut()
        .filter(|packet| packet.checkpoint == "open" && packet.opcode == 169)
        .find_map(|packet| match packet.fields.get_mut("objects") {
            Some(RecordedField::List(objects)) => match objects.first_mut() {
                Some(RecordedField::Object(object)) => object.get_mut("guid"),
                _ => None,
            },
            _ => None,
        })
        .unwrap();
    assert_eq!(*updated, RecordedField::Guid(gate));
    *updated = RecordedField::Guid(far_gate);
    let comparison = wire_client::compare::compare(&golden, &candidate, &[]).unwrap();
    assert!(comparison
        .differences
        .iter()
        .any(|difference| difference.rule == "fixture_guid" && difference.checkpoint == "open"));
}
