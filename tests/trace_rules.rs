use std::collections::BTreeMap;

use wire_client::compare::{
    compare, compare_observations, DeliberateDeviation, DeviationKind, DifferenceClass,
};
use wire_client::decode::{decode, Field, Packet};
use wire_client::scenario::{Observation, Scenario, Stream};
use wire_client::trace::{GoldenTrace, Header, Provenance, RecordedField, Sha256Digest, Trace};

fn scenario(replies: &[u16], rules: &str) -> String {
    let base = include_str!("../scenarios/connection_identity.toml")
        .split("[[steps]]")
        .next()
        .unwrap();
    format!("{base}\n{rules}\n[[steps]]\nid = 'query'\nsend = {{ opcode = 'CMSG_PING', sequence = 7, latency_ms = 0 }}\ncheckpoint = {{ window_ms = 250, replies = {replies:?}, broadcasts = [{{opcode = 463, stream = 'clock'}}, {{opcode = 507, stream = 'rolls'}}] }}\n")
}

fn header(scenario: &str, now: u64) -> Header {
    Header::golden(
        scenario,
        Provenance {
            server: "vmangos".into(),
            binary_release: "test-release".into(),
            binary_sha256: Sha256Digest::of(b"test binary"),
            source_commit: "a".repeat(40),
            database_commit: "b".repeat(40),
        },
        now,
    )
    .unwrap()
}

#[test]
fn schema_four_trace_accepts_one_named_character_for_reconnect() {
    let mut header = header(include_str!("../scenarios/connection_identity.toml"), 1000);
    header.schema_version = 4;
    header.characters.insert("actor".into(), 42);
    assert!(Trace::record(header, &[]).is_ok());
}

fn packet(opcode: u16, value: Field) -> Observation {
    let stream = match opcode {
        463 => Stream::Broadcast("clock".into()),
        507 => Stream::Broadcast("rolls".into()),
        _ => Stream::Reply("query".into()),
    };
    Observation {
        character: None,
        received_after_ms: None,
        checkpoint: "query".into(),
        stream,
        packet: Packet {
            opcode,
            fields: BTreeMap::from([("value".into(), value)]),
        },
    }
}

fn observations(fields: &[Field]) -> Vec<Observation> {
    fields.iter().map(|f| packet(477, f.clone())).collect()
}

fn golden(scenario: &str, observed: &[Observation], now: u64) -> GoldenTrace {
    GoldenTrace::new(
        scenario,
        Trace::record(header(scenario, now), observed).unwrap(),
    )
    .unwrap()
}

fn matches(expected: &[Field], actual: &[Field], rules: &str) -> bool {
    let text = scenario(&vec![477; expected.len()], rules);
    compare_observations(
        &golden(&text, &observations(expected), 1000),
        &observations(actual),
        1000,
        &[],
    )
    .unwrap()
    .is_match()
}

#[test]
fn recorder_hashes_nested_text_and_preserves_numbers() {
    let value = Field::Object(BTreeMap::from([
        ("name".into(), Field::Text("Alice".into())),
        (
            "nested".into(),
            Field::List(vec![
                Field::Text("private chat".into()),
                Field::Text(String::new()),
                Field::Float(12.5),
                Field::Guid(7),
            ]),
        ),
    ]));
    let golden = golden(&scenario(&[477], ""), &[packet(477, value)], 1000);
    let json = serde_json::to_string(golden.trace()).unwrap();
    assert!(!json.contains("Alice") && !json.contains("private chat"));
    assert!(json.contains("3bc51062973c458d5a6f2d8d64a023246354ad7e064b1e4e009ec8a0699a3043"));
    assert!(json.contains("e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"));
    assert_eq!(Trace::parse(json.as_bytes()).unwrap(), *golden.trace());
    let RecordedField::Object(fields) = &golden.trace().packets[0].fields["value"] else {
        panic!()
    };
    let RecordedField::List(values) = &fields["nested"] else {
        panic!()
    };
    assert_eq!(
        values[2..],
        [RecordedField::Float(12.5), RecordedField::Guid(7)]
    );
}

#[test]
fn trace_rejects_plaintext_invalid_digests_unknown_fields_and_unpinned_provenance() {
    let golden = golden(
        &scenario(&[477], ""),
        &[packet(477, Field::Text("abc".into()))],
        1000,
    );
    let json = serde_json::to_string(golden.trace()).unwrap();
    for invalid in [
        json.replace("text_sha256", "text"),
        json.replace(&String::from(Sha256Digest::of(b"abc")), "abc"),
        json.replace("\"schema_version\":3", "\"schema_version\":99"),
        json.replace(&"a".repeat(40), "latest"),
        json.replacen("{", "{\"plaintext\":\"secret\",", 1),
    ] {
        assert!(Trace::parse(invalid.as_bytes()).is_err());
    }
    let mut invalid = golden.trace().clone();
    invalid.packets[0]
        .fields
        .insert("value".into(), RecordedField::Float(f64::NAN));
    assert!(invalid.validate().is_err());
}

#[test]
fn rules_cannot_change_without_invalidating_the_golden_scenario_digest() {
    let text = scenario(&[477], "");
    let golden = golden(&text, &[packet(477, Field::TimeMs(1))], 1000);
    let changed = text.replace(
        "time_tolerance_ms = 100",
        "time_tolerance_ms = 9223372036854775807",
    );
    assert!(GoldenTrace::new(&changed, golden.trace().clone()).is_err());
    let changed = text + "\n[[rules.random]]\nname='everything'\nreason='too broad'\nopcode=477\npath=['value']\nrange={type='unsigned',minimum=0,maximum=9223372036854775807}\n";
    assert!(GoldenTrace::new(&changed, golden.trace().clone()).is_err());
}

#[test]
fn guid_bijection_is_consistent_both_ways_and_reset_per_comparison() {
    let expected = [Field::Guid(7), Field::Guid(8), Field::Guid(7)];
    assert!(matches(
        &expected,
        &[Field::Guid(70), Field::Guid(80), Field::Guid(70)],
        ""
    ));
    assert!(!matches(
        &expected,
        &[Field::Guid(70), Field::Guid(80), Field::Guid(90)],
        ""
    ));
    assert!(!matches(
        &expected,
        &[Field::Guid(70), Field::Guid(70), Field::Guid(70)],
        ""
    ));
    assert!(matches(
        &expected,
        &[Field::Guid(90), Field::Guid(80), Field::Guid(90)],
        ""
    ));
    assert!(!matches(&[Field::Guid(0)], &[Field::Guid(1)], ""));
    assert!(!matches(&[Field::Guid(1)], &[Field::Guid(0)], ""));
    assert!(matches(&[Field::Guid(0)], &[Field::Guid(0)], ""));
}

#[test]
fn guid_mapping_spans_checkpoints_and_nested_broadcast_fields() {
    let text = scenario(&[477], "") + "\n[[steps]]\nid='later'\nsend={opcode='CMSG_PING',sequence=7,latency_ms=0}\ncheckpoint={window_ms=250,replies=[477],broadcasts=[{opcode=507,stream='rolls'}]}\n";
    let mut observed = vec![
        packet(477, Field::Guid(1)),
        packet(477, Field::Guid(1)),
        packet(507, Field::List(vec![Field::Guid(1)])),
    ];
    observed[1].checkpoint = "later".into();
    observed[1].stream = Stream::Reply("later".into());
    observed[2].checkpoint = "later".into();
    let expected = golden(&text, &observed, 1000);
    observed[2]
        .packet
        .fields
        .insert("value".into(), Field::List(vec![Field::Guid(2)]));
    let report = compare_observations(&expected, &observed, 1000, &[]).unwrap();
    assert_eq!(report.differences.len(), 1);
    assert_eq!(report.differences[0].rule, "guid_bijection");
}

#[test]
fn elapsed_times_use_the_scenario_tolerance_without_overflow() {
    assert!(matches(&[Field::TimeMs(1000)], &[Field::TimeMs(1100)], ""));
    assert!(matches(&[Field::TimeMs(1100)], &[Field::TimeMs(1000)], ""));
    assert!(!matches(&[Field::TimeMs(1000)], &[Field::TimeMs(1101)], ""));
    assert!(!matches(
        &[Field::TimeMs(0)],
        &[Field::TimeMs(u64::MAX)],
        ""
    ));
    let text = scenario(&[477], "").replace("time_tolerance_ms = 100", "time_tolerance_ms = 0");
    let expected = golden(&text, &[packet(477, Field::TimeMs(1))], 1000);
    assert!(
        !compare_observations(&expected, &[packet(477, Field::TimeMs(2))], 1000, &[])
            .unwrap()
            .is_match()
    );
}

#[test]
fn wall_clocks_check_each_recording_time_across_days_and_at_the_tolerance_boundary() {
    let text = scenario(&[477], "");
    let expected = golden(&text, &[packet(477, Field::WallClockMs(10_000))], 10_500);
    let later = 10_500 + 86_400_000;
    for (clock, equivalent) in [
        (later, true),
        (later - 2000, true),
        (later + 2000, true),
        (later - 2001, false),
        (10_000, false),
        (u64::MAX, false),
    ] {
        assert_eq!(
            compare_observations(
                &expected,
                &[packet(477, Field::WallClockMs(clock))],
                later,
                &[]
            )
            .unwrap()
            .is_match(),
            equivalent
        );
    }
    let stale = golden(&text, &[packet(477, Field::WallClockMs(0))], 10_500);
    assert!(!compare_observations(
        &stale,
        &[packet(477, Field::WallClockMs(later))],
        later,
        &[]
    )
    .unwrap()
    .is_match());
}

#[test]
fn replies_keep_order_while_unrelated_broadcasts_interleave() {
    let text = scenario(&[477, 81], "");
    let observed = vec![
        packet(477, Field::Unsigned(1)),
        packet(463, Field::Unsigned(3)),
        packet(81, Field::Unsigned(2)),
        packet(463, Field::Unsigned(4)),
        packet(507, Field::Unsigned(5)),
    ];
    let expected = golden(&text, &observed, 1000);
    let mut actual = [4, 1, 3, 0, 2].map(|i| observed[i].clone());
    assert!(compare_observations(&expected, &actual, 1000, &[])
        .unwrap()
        .is_match());
    actual.swap(3, 4);
    assert_eq!(
        compare_observations(&expected, &actual, 1000, &[])
            .unwrap()
            .differences[0]
            .rule,
        "extra_packet"
    );
    actual.swap(3, 4);
    actual.swap(1, 2);
    assert!(!compare_observations(&expected, &actual, 1000, &[])
        .unwrap()
        .is_match());
}

fn random(range: &str, path: &str) -> String {
    format!("[[rules.random]]\nname='roll_result'\nreason='The server chooses this result at random.'\nopcode=477\npath={path}\nrange={range}")
}

#[test]
fn random_rules_check_type_and_inclusive_ranges_on_both_sides() {
    let rules = random("{type='unsigned',minimum=1,maximum=6}", "['value']");
    for (e, a, equivalent) in [
        (Field::Unsigned(1), Field::Unsigned(6), true),
        (Field::Unsigned(0), Field::Unsigned(6), false),
        (Field::Unsigned(1), Field::Unsigned(7), false),
        (Field::Unsigned(1), Field::Signed(1), false),
        (Field::Guid(1), Field::Guid(6), false),
    ] {
        assert_eq!(matches(&[e], &[a], &rules), equivalent);
    }
    assert!(matches(
        &[Field::Signed(-2)],
        &[Field::Signed(3)],
        &random("{type='signed',minimum=-2,maximum=3}", "['value']")
    ));
    assert!(matches(
        &[Field::Float(0.1)],
        &[Field::Float(0.9)],
        &random("{type='float',minimum=0.0,maximum=1.0}", "['value']")
    ));
}

#[test]
fn random_rules_require_unique_names_reasons_ranges_and_matching_paths() {
    let rule = random("{type='unsigned',minimum=1,maximum=6}", "['value']");
    let text = scenario(&[477], &rule);
    for invalid in [
        text.replace(
            "reason='The server chooses this result at random.'",
            "reason=''",
        ),
        text.clone() + "\n" + &rule,
        text.replace("maximum=6", "maximum=0"),
        text.replace(
            "type='unsigned',minimum=1,maximum=6",
            "type='float',minimum=0.0,maximum=inf",
        ),
    ] {
        assert!(Scenario::parse(&invalid).is_err());
    }
    assert!(!matches(
        &[Field::Unsigned(1)],
        &[Field::Unsigned(1)],
        &rule.replace("['value']", "['typo']")
    ));
    assert!(!matches(
        &[Field::Unsigned(1)],
        &[Field::Unsigned(6)],
        &rule.replace("opcode=477", "opcode=81")
    ));
    let nested = rule.replace("['value']", "['value','0']");
    assert!(matches(
        &[Field::List(vec![Field::Unsigned(1), Field::Unsigned(3)])],
        &[Field::List(vec![Field::Unsigned(6), Field::Unsigned(3)])],
        &nested
    ));
    assert!(!matches(
        &[Field::List(vec![Field::Unsigned(1), Field::Unsigned(3)])],
        &[Field::List(vec![Field::Unsigned(6), Field::Unsigned(4)])],
        &nested
    ));
}

#[test]
fn other_values_digests_types_and_container_shapes_are_exact() {
    for (e, a) in [
        (Field::Unsigned(1), Field::Unsigned(2)),
        (Field::Unsigned(1), Field::Signed(1)),
        (Field::Text("name".into()), Field::Text("other".into())),
        (Field::Float(1.0), Field::Float(1.0001)),
        (Field::List(vec![Field::Unsigned(1)]), Field::List(vec![])),
        (
            Field::Object(BTreeMap::from([("x".into(), Field::Unsigned(1))])),
            Field::Object(BTreeMap::new()),
        ),
    ] {
        assert!(!matches(
            std::slice::from_ref(&e),
            std::slice::from_ref(&a),
            ""
        ));
        assert!(!matches(&[a], &[e], ""));
    }
}

#[test]
fn empty_candidates_and_missing_extra_packets_return_differences() {
    let text = scenario(&[477, 477], "");
    let observed = observations(&[Field::Unsigned(1), Field::Unsigned(2)]);
    let expected = golden(&text, &observed, 1000);
    for actual in [
        vec![],
        observed[..1].to_vec(),
        [observed.clone(), observed[..1].to_vec()].concat(),
    ] {
        let report = compare_observations(&expected, &actual, 1000, &[]).unwrap();
        assert!(report
            .differences
            .iter()
            .any(|d| d.rule == "missing_packet" || d.rule == "extra_packet"));
        assert_eq!(report.differences[0].checkpoint, "query");
    }
    let mut changed = expected.trace().clone();
    changed.header.scenario_sha256 = Sha256Digest::of(b"other revision");
    assert_eq!(
        compare(&expected, &changed, &[]).unwrap().differences[0].rule,
        "scenario_identity"
    );
}

#[test]
fn candidate_provenance_is_distinct_and_never_accepted_as_golden() {
    let text = scenario(&[477], "");
    let observed = observations(&[Field::Unsigned(7)]);
    let expected = golden(&text, &observed, 1000);
    let candidate = Trace::record(
        Header::candidate(&text, "lyracore".into(), 2000).unwrap(),
        &observed,
    )
    .unwrap();
    let json = serde_json::to_string(&candidate).unwrap();
    assert!(json.contains("candidate") && !json.contains("vmangos"));
    assert!(
        compare(&expected, &Trace::parse(json.as_bytes()).unwrap(), &[])
            .unwrap()
            .is_match()
    );
    assert!(GoldenTrace::new(&text, candidate).is_err());
}

#[test]
fn unexpected_packets_count_even_when_both_traces_contain_them_unless_scenario_excuses_them() {
    let rule = "[[rules.unexpected_packets]]\nname='ambient_update'\nreason='Object updates are outside this query.'\ncheckpoint='query'\nopcode=169";
    for (rules, count) in [("", 2), (rule, 0)] {
        let text = scenario(&[477], rules);
        let mut observed = observations(&[Field::Unsigned(7)]);
        observed.push(Observation {
            character: None,
            received_after_ms: None,
            checkpoint: "query".into(),
            stream: Stream::Unexpected,
            packet: Packet {
                opcode: 169,
                fields: BTreeMap::new(),
            },
        });
        let expected = golden(&text, &observed, 1000);
        let report = compare_observations(&expected, &observed, 1000, &[]).unwrap();
        assert_eq!(report.differences.len(), count);
        assert!(report
            .differences
            .iter()
            .all(|d| d.rule == "unexpected_packet"));
        let report = compare_observations(&expected, &observed[..1], 1000, &[]).unwrap();
        assert_eq!(report.is_match(), count == 0);
    }
}

#[test]
fn creature_movement_rule_keeps_character_and_malformed_moves_as_differences() {
    let rules = "[[rules.unexpected_packets]]\nname='creature_move'\nreason='Ambient creature movement.'\ncheckpoint='query'\nopcode=221\nsubject_guid_high=61744";
    let text = scenario(&[477], rules);
    let parsed = Scenario::parse(&text).unwrap();
    let mut body = vec![0xc1, 9, 0x30, 0xf1];
    body.extend([0; 12]);
    body.extend(0u32.to_le_bytes());
    body.push(1);
    let decoded = Observation::from_frame_with_rules(
        &parsed.steps[0],
        221,
        &body,
        &parsed.rules.unexpected_packets,
    );
    assert_eq!(
        decoded.packet.fields["guid"],
        Field::Guid(0xf130_0000_0000_0009)
    );
    let malformed = Observation::from_frame_with_rules(
        &parsed.steps[0],
        221,
        &body[..2],
        &parsed.rules.unexpected_packets,
    );
    assert_eq!(malformed.stream, Stream::Malformed);
    let mut character_body = vec![1, 3];
    character_body.extend(&body[4..]);
    let character = Observation::from_frame_with_rules(
        &parsed.steps[0],
        221,
        &character_body,
        &parsed.rules.unexpected_packets,
    );
    assert_eq!(character.packet.fields["guid"], Field::Guid(3));
    let expected_observations = observations(&[Field::Unsigned(7)]);
    let expected = golden(&text, &expected_observations, 1000);
    let mut actual = expected_observations.clone();
    actual.push(decoded);
    assert!(compare_observations(&expected, &actual, 1000, &[])
        .unwrap()
        .is_match());
    actual.push(character);
    let report = compare_observations(&expected, &actual, 1000, &[]).unwrap();
    assert!(!report.is_match());
    assert!(report
        .differences
        .iter()
        .any(|d| d.rule == "unexpected_packet"));
    actual.pop();
    actual.push(malformed);
    let report = compare_observations(&expected, &actual, 1000, &[]).unwrap();
    assert!(!report.is_match());
    assert!(report.differences.iter().any(|d| d.rule == "packet_decode"));
}

#[test]
fn spell_execute_log_with_an_unknown_effect_keeps_its_caster_for_a_subject_rule() {
    let rules = "[[rules.unexpected_packets]]\nname='ambient_spell_log'\nreason='Creatures log their own spells.'\ncheckpoint='query'\nopcode=588\nsubject_guid_high=61744";
    let text = scenario(&[477], rules);
    let parsed = Scenario::parse(&text).unwrap();
    // A creature's spell with effect kind 2, which the decoder does not know.
    let mut body = vec![0xc1, 9, 0x30, 0xf1];
    for word in [133u32, 1, 2] {
        body.extend(word.to_le_bytes());
    }
    body.extend([1, 3]);
    body.extend(40u32.to_le_bytes());
    assert!(decode(588, &body).is_err());
    let observe = |body: &[u8]| {
        Observation::from_frame_with_rules(
            &parsed.steps[0],
            588,
            body,
            &parsed.rules.unexpected_packets,
        )
    };
    let creature = observe(body.as_slice());
    assert_eq!(creature.stream, Stream::Unexpected);
    assert_eq!(
        creature.packet.fields["caster"],
        Field::Guid(0xf130_0000_0000_0009)
    );
    assert_eq!(creature.packet.fields["spell"], Field::Unsigned(133));
    let mut character_body = vec![1, 3];
    character_body.extend(&body[4..]);
    let character = observe(character_body.as_slice());
    assert_eq!(character.packet.fields["caster"], Field::Guid(3));
    // Only an unknown effect kind is let through: a truncated or garbled log stays malformed.
    assert_eq!(observe(&body[..6]).stream, Stream::Malformed);
    let mut too_many = body.clone();
    too_many[8] = 4;
    assert_eq!(observe(too_many.as_slice()).stream, Stream::Malformed);
    let mut truncated_item = body[..12].to_vec();
    truncated_item.extend(24u32.to_le_bytes());
    truncated_item.extend(1u32.to_le_bytes());
    assert_eq!(observe(truncated_item.as_slice()).stream, Stream::Malformed);
    let mut unknown_after_item = body[..8].to_vec();
    for word in [2u32, 24, 1, 5350, 2] {
        unknown_after_item.extend(word.to_le_bytes());
    }
    assert_eq!(
        observe(unknown_after_item.as_slice()).packet.fields["caster"],
        Field::Guid(0xf130_0000_0000_0009)
    );
    let expected_observations = observations(&[Field::Unsigned(7)]);
    let expected = golden(&text, &expected_observations, 1000);
    let mut actual = expected_observations.clone();
    actual.push(creature);
    assert!(compare_observations(&expected, &actual, 1000, &[])
        .unwrap()
        .is_match());
    actual.push(character);
    let report = compare_observations(&expected, &actual, 1000, &[]).unwrap();
    assert!(report
        .differences
        .iter()
        .any(|d| d.rule == "unexpected_packet"));
}

#[test]
fn deliberate_deviations_are_named_counted_and_scoped_to_actual_differences() {
    let text = scenario(&[477], "");
    let expected = golden(&text, &observations(&[Field::Unsigned(7)]), 1000);
    let deviation = DeliberateDeviation {
        name: "different_sequence".into(),
        reason: "This fixture deliberately returns eight.".into(),
        source: "test specification".into(),
        difference: DeviationKind::FieldValue {
            checkpoint: "query".into(),
            opcode: 477,
            path: vec!["value".into()],
            expected: RecordedField::Unsigned(7),
            actual: RecordedField::Unsigned(8),
        },
    };
    let report = compare_observations(
        &expected,
        &observations(&[Field::Unsigned(8)]),
        1000,
        std::slice::from_ref(&deviation),
    )
    .unwrap();
    assert!(!report.is_match());
    assert_eq!(report.differences.len(), 1);
    assert_eq!(report.deviation_count(), 1);
    assert_eq!(
        report.differences[0].deviations[0].name,
        "different_sequence"
    );
    for value in [7, 9] {
        let report = compare_observations(
            &expected,
            &observations(&[Field::Unsigned(value)]),
            1000,
            std::slice::from_ref(&deviation),
        )
        .unwrap();
        assert_eq!(report.deviation_count(), 0);
        assert!(report
            .differences
            .iter()
            .any(|d| d.rule == "unused_deviation" && d.reason.contains("different_sequence")));
    }
}

#[test]
fn unexpected_packet_deviations_report_every_occurrence() {
    let text = scenario(&[477], "");
    let observed = observations(&[Field::Unsigned(7)]);
    let expected = golden(&text, &observed, 1000);
    let mut actual = observed;
    for _ in 0..2 {
        actual.push(Observation {
            character: None,
            received_after_ms: None,
            checkpoint: "query".into(),
            stream: Stream::Unexpected,
            packet: Packet {
                opcode: 169,
                fields: BTreeMap::new(),
            },
        });
    }
    let deviation = DeliberateDeviation {
        name: "extra_update".into(),
        reason: "Candidate sends an extra update.".into(),
        source: "test specification".into(),
        difference: DeviationKind::UnexpectedPacket {
            checkpoint: "query".into(),
            opcode: 169,
        },
    };
    let report = compare_observations(&expected, &actual, 1000, &[deviation]).unwrap();
    assert_eq!(report.differences.len(), 2);
    assert_eq!(report.deviation_count(), 2);
    assert!(!report.is_match());
}

#[test]
fn trace_writer_never_overwrites() {
    let dir = std::path::PathBuf::from(std::env::var_os("HOME").unwrap())
        .join(".cache/lyracore-scratch/conformance/harness/trace-tests")
        .join(format!(
            "{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("trace.json");
    let expected = golden(
        &scenario(&[477], ""),
        &observations(&[Field::Text("private".into())]),
        1000,
    );
    expected.trace().write_new(&path).unwrap();
    assert!(expected.trace().write_new(&path).is_err());
    assert_eq!(
        Trace::parse(&std::fs::read(&path).unwrap()).unwrap(),
        *expected.trace()
    );
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn opening_is_scrubbed_but_does_not_compare_or_establish_guid_mappings() {
    let text = scenario(&[477], "");
    let mut opening = packet(81, Field::Text("Private name".into()));
    opening.checkpoint = "opening".into();
    opening.stream = Stream::Opening;
    opening.packet.fields.insert("guid".into(), Field::Guid(7));
    let expected = golden(&text, &[opening, packet(477, Field::Guid(7))], 1000);
    assert!(!serde_json::to_string(expected.trace())
        .unwrap()
        .contains("Private name"));
    let actual = vec![
        Observation::opening(0xffff, b"secret"),
        packet(477, Field::Guid(90)),
    ];
    assert!(compare_observations(&expected, &actual, 1000, &[])
        .unwrap()
        .is_match());
    assert!(compare_observations(&expected, &[], 1000, &[])
        .unwrap()
        .differences
        .iter()
        .any(|d| d.rule == "missing_packet"));
}

#[test]
fn an_opening_label_cannot_hide_packets_after_a_step() {
    let text = scenario(&[477], "");
    assert!(Trace::record(
        header(&text, 1000),
        &[
            packet(477, Field::Unsigned(7)),
            Observation::opening(0xffff, b"secret")
        ]
    )
    .is_err());
    let mut opening = Observation::opening(0xffff, b"");
    opening.checkpoint = "query".into();
    assert!(Trace::record(header(&text, 1000), &[opening]).is_err());
}

fn long_stream() -> (GoldenTrace, Vec<Observation>) {
    let text = scenario(&vec![477; 120], "");
    let packets = observations(&(0..120).map(Field::Unsigned).collect::<Vec<_>>());
    (golden(&text, &packets, 1000), packets)
}

#[test]
fn one_missing_packet_in_a_long_stream_is_one_difference() {
    let (expected, mut actual) = long_stream();
    actual.remove(37);
    let report = compare_observations(&expected, &actual, 1000, &[]).unwrap();
    assert_eq!(report.differences.len(), 1);
    assert_eq!(report.differences[0].rule, "missing_packet");
    assert_eq!(report.differences[0].packet_index, Some(37));
}

#[test]
fn one_extra_packet_in_a_long_stream_is_one_difference() {
    let (expected, mut actual) = long_stream();
    actual.insert(37, packet(477, Field::Unsigned(500)));
    let report = compare_observations(&expected, &actual, 1000, &[]).unwrap();
    assert_eq!(report.differences.len(), 1);
    assert_eq!(report.differences[0].rule, "extra_packet");
    assert_eq!(report.differences[0].packet_index, Some(37));
}

#[test]
fn a_changed_field_after_a_missing_packet_compares_at_its_reference_index() {
    let (expected, mut actual) = long_stream();
    actual.remove(37);
    actual[79]
        .packet
        .fields
        .insert("value".into(), Field::Unsigned(500));
    let report = compare_observations(&expected, &actual, 1000, &[]).unwrap();
    assert_eq!(report.differences.len(), 2);
    let changed = &report.differences[1];
    assert_eq!(changed.rule, "exact_field");
    assert_eq!(changed.packet_index, Some(80));
    assert_eq!(changed.expected, Some(RecordedField::Unsigned(80)));
    assert_eq!(changed.actual, Some(RecordedField::Unsigned(500)));
    let again = compare_observations(&expected, &actual, 1000, &[]).unwrap();
    assert_eq!(
        serde_json::to_string(&report).unwrap(),
        serde_json::to_string(&again).unwrap()
    );
}

#[test]
fn a_missing_list_item_does_not_shift_later_field_comparisons() {
    let text = scenario(&[477], "");
    let items: Vec<_> = (0..80).map(Field::Unsigned).collect();
    let expected = golden(&text, &[packet(477, Field::List(items.clone()))], 1000);
    let mut actual = items;
    actual.remove(20);
    let report =
        compare_observations(&expected, &[packet(477, Field::List(actual))], 1000, &[]).unwrap();
    assert_eq!(report.differences.len(), 1);
    assert_eq!(report.differences[0].field_path, ["value", "20"]);
}

#[test]
fn alignment_uses_subject_guids_mapped_by_an_earlier_reply() {
    let text = scenario(&[477], "");
    let make = |offset: u64| {
        let mut packets = vec![packet(
            477,
            Field::List((1..=40).map(|i| Field::Guid(offset + i)).collect()),
        )];
        for i in 1..=40 {
            let mut observed = packet(507, Field::Unsigned(i));
            observed
                .packet
                .fields
                .insert("guid".into(), Field::Guid(offset + i));
            packets.push(observed);
        }
        packets
    };
    let expected = golden(&text, &make(0), 1000);
    let mut actual = make(100);
    actual.remove(8);
    actual[29]
        .packet
        .fields
        .insert("value".into(), Field::Unsigned(500));
    let report = compare_observations(&expected, &actual, 1000, &[]).unwrap();
    assert_eq!(report.differences.len(), 2);
    assert_eq!(report.differences[0].rule, "missing_packet");
    assert_eq!(report.differences[0].packet_index, Some(7));
    assert_eq!(
        report.differences[1].expected,
        Some(RecordedField::Unsigned(30))
    );
    assert_eq!(
        report.differences[1].actual,
        Some(RecordedField::Unsigned(500))
    );
}

#[test]
fn data_field_exceptions_preserve_presence_shape_and_typed_identity_fields() {
    let rule = "[[rules.data_fields]]\nname='catalogue'\nreason='The catalogue depends on world data.'\nopcode=477\npath=['value']";
    assert!(matches(&[Field::Unsigned(1)], &[Field::Unsigned(2)], rule));
    assert!(!matches(&[Field::Unsigned(1)], &[Field::Signed(1)], rule));
    for value in [Field::Guid(1), Field::TimeMs(1), Field::WallClockMs(1000)] {
        assert!(!matches(
            std::slice::from_ref(&value),
            std::slice::from_ref(&value),
            rule
        ));
    }
    let text = scenario(&[477], rule);
    let expected = golden(&text, &[packet(477, Field::Unsigned(1))], 1000);
    let mut actual = packet(477, Field::Unsigned(2));
    actual.packet.fields.clear();
    let report = compare_observations(&expected, &[actual], 1000, &[]).unwrap();
    assert!(report
        .differences
        .iter()
        .any(|difference| difference.rule == "field_shape"));
    for invalid in [
        rule.replace("['value']", "[]"),
        rule.replace("The catalogue depends on world data.", ""),
        format!("{rule}\n{rule}"),
    ] {
        assert!(Scenario::parse(&scenario(&[477], &invalid)).is_err());
    }
}

#[test]
fn data_differences_are_tagged_and_keep_the_rule_signature_and_scrubbed_values() {
    let rule = "[[rules.data_fields]]\nname='catalogue'\nreason='The catalogue depends on world data.'\nopcode=477\npath=['value']";
    let text = scenario(&[477], rule);
    let expected = golden(&text, &[packet(477, Field::Unsigned(1))], 1000);
    let report =
        compare_observations(&expected, &[packet(477, Field::Unsigned(2))], 1000, &[]).unwrap();
    assert!(report.is_match());
    assert_eq!(report.rule_difference_count(), 0);
    assert_eq!(report.data_difference_count(), 1);
    assert_eq!(
        serde_json::to_value(&report).unwrap()["differences"][0],
        serde_json::json!({
            "classification": "data",
            "checkpoint": "query",
            "stream": {"kind":"reply", "id":"query"},
            "packet_index": 0,
            "opcode": 477,
            "field_path": ["value"],
            "rule": "catalogue",
            "reason": "The catalogue depends on world data.",
            "expected": {"type":"unsigned", "value":1},
            "actual": {"type":"unsigned", "value":2},
            "deviations": []
        })
    );
    assert!(compare(&expected, expected.trace(), &[])
        .unwrap()
        .differences
        .is_empty());
    let malformed =
        compare_observations(&expected, &[packet(477, Field::Signed(2))], 1000, &[]).unwrap();
    assert!(!malformed.is_match());
    assert_eq!(
        malformed.differences[0].classification,
        DifferenceClass::Rule
    );
}

#[test]
fn catalogue_containers_report_one_data_difference_and_keep_shape_errors_as_rules() {
    let text = scenario(&[477], "[[rules.data_fields]]\nname='catalogue'\nreason='The catalogue depends on world data.'\nopcode=477\npath=['value']");
    let item = |value| Field::Object(BTreeMap::from([("id".into(), value)]));
    let expected = golden(
        &text,
        &[packet(477, Field::List(vec![item(Field::Unsigned(1))]))],
        1000,
    );
    for value in [
        Field::List(vec![]),
        Field::List(vec![item(Field::Unsigned(2)), item(Field::Unsigned(3))]),
    ] {
        let report = compare_observations(&expected, &[packet(477, value)], 1000, &[]).unwrap();
        assert!(report.is_match());
        assert_eq!(report.data_difference_count(), 1);
        assert_eq!(report.differences[0].field_path, ["value"]);
    }
    for value in [
        item(Field::Guid(1)),
        item(Field::TimeMs(1)),
        item(Field::WallClockMs(1)),
        item(Field::Signed(1)),
        Field::Object(BTreeMap::new()),
    ] {
        let report = compare_observations(
            &expected,
            &[packet(477, Field::List(vec![value]))],
            1000,
            &[],
        )
        .unwrap();
        assert!(!report.is_match());
        assert_eq!(report.rule_difference_count(), 1);
        assert_eq!(report.data_difference_count(), 0);
    }
}

#[test]
fn deliberate_deviations_do_not_annotate_data_records() {
    let text = scenario(&[477], "[[rules.data_fields]]\nname='catalogue'\nreason='The catalogue depends on world data.'\nopcode=477\npath=['value']");
    let expected = golden(&text, &[packet(477, Field::Unsigned(1))], 1000);
    let deviation = DeliberateDeviation {
        name: "different_catalogue".into(),
        reason: "Another catalogue.".into(),
        source: "test".into(),
        difference: DeviationKind::FieldValue {
            checkpoint: "query".into(),
            opcode: 477,
            path: vec!["value".into()],
            expected: RecordedField::Unsigned(1),
            actual: RecordedField::Unsigned(2),
        },
    };
    let report = compare_observations(
        &expected,
        &[packet(477, Field::Unsigned(2))],
        1000,
        &[deviation],
    )
    .unwrap();
    assert_eq!(report.data_difference_count(), 1);
    assert_eq!(report.rule_difference_count(), 1);
    assert_eq!(report.deviation_count(), 0);
    assert!(report.differences[0].deviations.is_empty());
    assert_eq!(report.differences[1].rule, "unused_deviation");
}

#[test]
fn trace_json_preserves_float_precision() {
    let values = vec![
        Field::Float(f64::from(-10629.065_f32)),
        Field::Float(f64::from(37.954_334_f32)),
        Field::Float(1.2345678901234567),
        Field::Float(51.248178375505404),
        Field::Float(f64::MIN_POSITIVE),
        Field::Float(f64::MAX),
    ];
    let expected = golden(
        &scenario(&[477], ""),
        &[packet(477, Field::List(values))],
        1000,
    );
    let parsed = Trace::parse(&serde_json::to_vec(expected.trace()).unwrap()).unwrap();
    assert_eq!(&parsed, expected.trace());
    assert!(compare(&expected, &parsed, &[]).unwrap().is_match());
}

#[test]
fn swapped_unmapped_subjects_establish_pairs_in_stream_order() {
    let text = scenario(&[477], "");
    let make = |subjects: [u64; 2]| {
        let mut observed = vec![packet(477, Field::Unsigned(7))];
        observed.extend(subjects.map(|guid| {
            let mut observed = packet(507, Field::Unsigned(1));
            observed
                .packet
                .fields
                .insert("guid".into(), Field::Guid(guid));
            observed
        }));
        observed
    };
    let expected = golden(&text, &make([10, 20]), 1000);
    assert!(
        compare_observations(&expected, &make([200, 100]), 1000, &[])
            .unwrap()
            .is_match()
    );
    let mut reference = make([10, 20]);
    reference.push(reference[1].clone());
    let expected = golden(&text, &reference, 1000);
    let mut actual = make([200, 100]);
    actual.push(actual[2].clone());
    let report = compare_observations(&expected, &actual, 1000, &[]).unwrap();
    assert_eq!(report.differences.len(), 1);
    assert_eq!(report.differences[0].rule, "guid_bijection");
}

#[test]
fn field_tolerances_keep_bounds_types_and_other_packet_indices_strict() {
    let rules = "[[rules.tolerances]]\nname = 'resumed_duration'\nreason = 'Reconnect samples at a later map tick.'\nopcode = 477\npath = ['value']\npacket_index = 1\ntolerance = 250.0\n";
    let expected = [Field::TimeMs(1000), Field::TimeMs(500)];
    assert!(matches(
        &expected,
        &[Field::TimeMs(1000), Field::TimeMs(750)],
        rules
    ));
    assert!(!matches(
        &expected,
        &[Field::TimeMs(1000), Field::TimeMs(751)],
        rules
    ));
    assert!(!matches(
        &expected,
        &[Field::TimeMs(1250), Field::TimeMs(500)],
        rules
    ));
    assert!(!matches(
        &expected,
        &[Field::TimeMs(1000), Field::Unsigned(500)],
        rules
    ));
}

#[test]
fn named_rules_cannot_shadow_builtin_strictness_rules() {
    for name in ["time_tolerance_ms", "stream_interleaving"] {
        let rules = format!("[[rules.identities]]\nname = '{name}'\nreason = 'Allocated id.'\nopcode = 477\npath = ['value']\n");
        assert!(Scenario::parse(&scenario(&[477], &rules)).is_err());
    }
}

#[test]
fn guid_mapping_preserves_type_bits_when_the_counter_changes() {
    let creature = Field::Guid(0xf130_0001_0000_0001);
    assert!(matches(
        std::slice::from_ref(&creature),
        &[Field::Guid(0xf130_0001_0000_0002)],
        ""
    ));
    for guid in [2, u64::MAX] {
        assert!(!matches(
            std::slice::from_ref(&creature),
            &[Field::Guid(guid)],
            ""
        ));
    }
}

#[test]
fn field_timing_override_keeps_a_matching_default_rule_valid() {
    let rules = "[[rules.packet_timing]]\nname = 'default_delivery'\nreason = 'Default bound.'\nopcode = 477\ntolerance_ms = 10\n[[rules.packet_timing]]\nname = 'field_delivery'\nreason = 'This field permits a later delivery.'\nopcode = 477\npath = ['value']\ntolerance_ms = 400\n";
    let text = scenario(&[477], rules);
    let mut observed = vec![packet(477, Field::Unsigned(7))];
    observed[0].received_after_ms = Some(100);
    let reference = golden(&text, &observed, 1000);
    observed[0].received_after_ms = Some(500);
    assert!(compare_observations(&reference, &observed, 1000, &[])
        .unwrap()
        .is_match());
    observed[0].received_after_ms = Some(501);
    assert!(!compare_observations(&reference, &observed, 1000, &[])
        .unwrap()
        .is_match());
    let typo = text.replace("path = ['value']", "path = ['missing']");
    observed[0].received_after_ms = Some(100);
    let reference = golden(&typo, &observed, 1000);
    assert!(compare_observations(&reference, &observed, 1000, &[])
        .unwrap()
        .differences
        .iter()
        .any(|difference| difference.rule == "field_delivery"));
}
