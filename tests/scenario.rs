use std::cell::Cell;
use std::collections::VecDeque;
use std::time::Duration;

use anyhow::{bail, Result};
use wire_client::compare::check_observations;
use wire_client::runner::{run_on, Transport};
use wire_client::scenario::{Scenario, Stream};

const SCENARIO: &str = include_str!("../scenarios/connection_identity.toml");

struct Connection {
    replies: VecDeque<Option<(u16, Vec<u8>)>>,
    sent: Vec<(u32, Vec<u8>)>,
    fail: bool,
    opening: Vec<wire_client::scenario::Observation>,
}

impl Transport for Connection {
    fn take_opening(&mut self) -> Vec<wire_client::scenario::Observation> {
        std::mem::take(&mut self.opening)
    }
    fn character_guid(&self) -> u64 {
        7
    }
    fn send(&mut self, opcode: u32, body: &[u8]) -> Result<()> {
        self.sent.push((opcode, body.to_vec()));
        Ok(())
    }
    fn receive(&mut self, _: Duration) -> Result<Option<(u16, Vec<u8>)>> {
        if self.fail {
            bail!("connection closed")
        }
        Ok(self.replies.pop_front().flatten())
    }
}

fn connection() -> Connection {
    Connection {
        sent: vec![],
        fail: false,
        opening: vec![],
        replies: [
            None,
            Some((0x01dd, vec![7, 0, 0, 0])),
            None,
            Some((
                0x0051,
                vec![
                    7, 0, 0, 0, 0, 0, 0, 0, b'A', 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0,
                ],
            )),
            None,
        ]
        .into(),
    }
}

#[test]
fn typed_requests_and_checkpoints_play_through_the_transport_seam() {
    let scenario = Scenario::parse(SCENARIO).unwrap();
    let mut connection = connection();
    let observed = run_on(&scenario, &mut connection).unwrap();
    assert_eq!(
        connection.sent,
        [
            (0x01dc, vec![7, 0, 0, 0, 0, 0, 0, 0]),
            (0x0050, vec![7, 0, 0, 0, 0, 0, 0, 0])
        ]
    );
    assert_eq!(observed.len(), 2);
    assert_eq!(observed[0].stream, Stream::Reply("ping".into()));
}

#[test]
fn missing_and_duplicate_replies_are_reported_after_the_run() {
    let scenario = Scenario::parse(SCENARIO).unwrap();
    let mut absent = connection();
    absent.replies.clear();
    let observed = run_on(&scenario, &mut absent).unwrap();
    assert_eq!(
        check_observations(&scenario, &observed)
            .unwrap()
            .differences
            .len(),
        2
    );
    let mut duplicate = connection();
    duplicate
        .replies
        .insert(1, Some((0x01dd, vec![7, 0, 0, 0])));
    let observed = run_on(&scenario, &mut duplicate).unwrap();
    assert_eq!(
        check_observations(&scenario, &observed)
            .unwrap()
            .differences[0]
            .rule,
        "checkpoint_replies"
    );
}

#[test]
fn transport_failure_cannot_be_reported_as_a_quiet_checkpoint() {
    let mut connection = connection();
    connection.fail = true;
    let error = run_on(&Scenario::parse(SCENARIO).unwrap(), &mut connection).unwrap_err();
    assert_eq!(error.to_string(), "connection closed");
}

const SILENT: &str = include_str!("../scenarios/legacy_macro_request.toml");

fn name_reply() -> Option<(u16, Vec<u8>)> {
    Some((
        0x0051,
        vec![
            7, 0, 0, 0, 0, 0, 0, 0, b'A', 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0,
        ],
    ))
}

fn silent_rules(observed: &[wire_client::scenario::Observation]) -> Vec<String> {
    check_observations(&Scenario::parse(SILENT).unwrap(), observed)
        .unwrap()
        .differences
        .into_iter()
        .map(|difference| difference.rule)
        .collect()
}

#[test]
fn silent_checkpoint_sends_the_request_then_the_name_query_barrier() {
    let scenario = Scenario::parse(SILENT).unwrap();
    let mut connection = connection();
    connection.replies = [None, name_reply(), None].into();
    let observed = run_on(&scenario, &mut connection).unwrap();
    assert_eq!(
        connection.sent,
        [(0x01e3, vec![]), (0x0050, vec![7, 0, 0, 0, 0, 0, 0, 0])]
    );
    assert_eq!(observed[0].stream, Stream::Reply("macro".into()));
    assert!(silent_rules(&observed).is_empty());
}

#[test]
fn silent_checkpoint_fails_on_any_packet_or_a_missing_barrier() {
    let scenario = Scenario::parse(SILENT).unwrap();
    for (replies, rule) in [
        (
            vec![None, Some((0x00dd, vec![])), name_reply()],
            "unexpected_packet",
        ),
        (
            vec![None, name_reply(), Some((0x00dd, vec![]))],
            "unexpected_packet",
        ),
        (vec![None, None], "checkpoint_replies"),
    ] {
        let mut connection = connection();
        connection.replies = replies.into();
        let observed = run_on(&scenario, &mut connection).unwrap();
        assert!(silent_rules(&observed).iter().any(|found| found == rule));
    }
}

#[test]
fn silent_checkpoints_and_unhandled_requests_refuse_nonsense() {
    let request = "send = { opcode = \"unhandled\", name = \"CMSG_PLAYER_MACRO_OBSOLETE\" }";
    let checkpoint = "checkpoint = { window_ms = 1000, silent = true, replies = [81] }";
    for invalid in [
        SILENT.replace("CMSG_PLAYER_MACRO_OBSOLETE", "CMSG_NAME_QUERY"),
        SILENT.replace("CMSG_PLAYER_MACRO_OBSOLETE", "CMSG_PING"),
        SILENT.replace(
            "CMSG_PLAYER_MACRO_OBSOLETE\" }",
            &format!("CMSG_PLAYER_MACRO_OBSOLETE\", body = {:?} }}", [0u8; 65]),
        ),
        SILENT.replace("CMSG_PLAYER_MACRO_OBSOLETE\" }", "CMSG_PLAYER_MACRO_OBSOLETE\", body = [256] }"),
        SILENT.replace("silent = true, ", ""),
        SILENT.replace("silent = true", "silent = false"),
        SILENT.replace("replies = [81]", "replies = []"),
        SILENT.replace("replies = [81]", "replies = [81, 81]"),
        SILENT.replace(
            "replies = [81]",
            "replies = [81], expect = [{ opcode = 81, path = [\"race\"], value = { type = \"unsigned\", value = 1 }, count = 1 }]",
        ),
        SILENT.replace("replies = [81]", "replies = [81], broadcasts = [{ opcode = 169, stream = \"values\" }]"),
        SILENT.replace(request, "send = { opcode = \"CMSG_NAME_QUERY\", target = \"character\" }"),
        format!("{SILENT}\n[[rules.unexpected_packets]]\nname = \"ambient\"\nreason = \"none\"\ncheckpoint = \"macro\"\nopcode = 221\n"),
        SCENARIO.replace("checkpoint = { window_ms = 250, replies = [81] }", checkpoint),
    ] {
        assert!(Scenario::parse(&invalid).is_err(), "{invalid}");
    }
    let body = SILENT.replace(
        "CMSG_PLAYER_MACRO_OBSOLETE\" }",
        &format!("CMSG_PLAYER_MACRO_OBSOLETE\", body = {:?} }}", [1u8; 64]),
    );
    let scenario = Scenario::parse(&body).unwrap();
    assert_eq!(
        scenario.steps[0]
            .send
            .as_ref()
            .unwrap()
            .encode(7, &Default::default())
            .unwrap(),
        (0x01e3, vec![1; 64])
    );
}

#[test]
fn teleport_to_unit_sends_the_name_and_awaits_the_command_refusal() {
    let scenario = include_str!("../scenarios/world_controls.toml");
    let parsed = Scenario::parse(scenario).unwrap();
    assert_eq!(
        parsed.steps[0]
            .send
            .as_ref()
            .unwrap()
            .encode(7, &Default::default())
            .unwrap(),
        (0x0009, b"Conformant\0".to_vec())
    );
    for invalid in [
        scenario.replacen("replies = [150]", "replies = [81]", 1),
        scenario.replacen("replies = [150]", "silent = true, replies = [81]", 1),
    ] {
        assert!(Scenario::parse(&invalid).is_err(), "{invalid}");
    }
}

#[test]
fn broadcast_capture_does_not_change_reply_order() {
    let scenario = SCENARIO.replacen(
        "replies = [477]",
        "replies = [477], broadcasts = [{ opcode = 463, stream = 'clock' }]",
        1,
    );
    let mut connection = connection();
    connection
        .replies
        .insert(1, Some((0x01cf, vec![2, 0, 0, 0])));
    let observed = run_on(&Scenario::parse(&scenario).unwrap(), &mut connection).unwrap();
    assert_eq!(observed[0].stream, Stream::Broadcast("clock".into()));
    assert_eq!(observed[1].stream, Stream::Reply("ping".into()));
}

#[test]
fn invalid_scenarios_fail_before_fixture_setup() {
    for invalid in [
        SCENARIO.replace("schema_version = 3", "schema_version = 99"),
        SCENARIO.replace("level = 1", "level = 61"),
        SCENARIO.replace("id = \"name\"", "id = \"ping\""),
        SCENARIO.replace("window_ms = 250", "window_ms = 0"),
        SCENARIO.replace("sequence = 7", "sequence = 7, typo = 1"),
        SCENARIO.replace("x = -8949.95", "x = nan"),
        SCENARIO.replace("replies = [477]", "replies = [81]"),
    ] {
        assert!(Scenario::parse(&invalid).is_err());
    }
}

#[test]
fn bank_purchase_encodes_the_banker_and_requires_a_values_update() {
    let text = include_str!("../scenarios/bank_slot_purchase.toml");
    let scenario = Scenario::parse(text).unwrap();
    let fixtures = std::collections::BTreeMap::from([("banker".to_owned(), 17)]);
    assert_eq!(
        scenario.steps[0]
            .send
            .as_ref()
            .unwrap()
            .encode(7, &fixtures)
            .unwrap(),
        (0x01b7, 17u64.to_le_bytes().to_vec())
    );
    assert_eq!(
        scenario.steps[1]
            .send
            .as_ref()
            .unwrap()
            .encode(7, &fixtures)
            .unwrap(),
        (0x01b9, 17u64.to_le_bytes().to_vec())
    );
    assert!(Scenario::parse(&text.replace(
        "broadcasts = [{ opcode = 169, stream = \"values\" }]",
        "broadcasts = []"
    ))
    .is_err());
    assert!(Scenario::parse(&text.replacen("replies = [440]", "replies = []", 1)).is_err());
    assert_eq!(
        wire_client::decode::decode(0x01b8, &17u64.to_le_bytes())
            .unwrap()
            .fields["guid"],
        wire_client::decode::Field::Guid(17)
    );
    assert_eq!(
        wire_client::decode::decode(0x01ba, &1u32.to_le_bytes())
            .unwrap()
            .fields["result"],
        wire_client::decode::Field::Unsigned(1)
    );
}

#[test]
fn values_only_timing_requires_an_object_values_field_path() {
    let scenario = Scenario::parse(include_str!("../scenarios/taxi_single_hop.toml")).unwrap();
    for (opcode, path) in [
        (756, vec!["objects", "0", "values", "field_190"]),
        (169, vec![]),
        (169, vec!["objects", "first", "values", "field_190"]),
        (169, vec!["objects", "0", "kind"]),
    ] {
        let mut invalid = scenario.clone();
        let rule = invalid
            .rules
            .packet_timing
            .iter_mut()
            .find(|rule| rule.values_only)
            .unwrap();
        rule.opcode = opcode;
        rule.path = path.into_iter().map(str::to_owned).collect();
        assert!(invalid.validate().is_err());
    }
}

#[test]
fn every_undeclared_opcode_is_reported_without_retaining_its_body() {
    let scenario = Scenario::parse(SCENARIO).unwrap();
    let mut connection = connection();
    for opcode in [0xffff, 0x01cf, 0xffff] {
        connection
            .replies
            .insert(1, Some((opcode, b"private packet text".to_vec())));
    }
    let observed = run_on(&scenario, &mut connection).unwrap();
    assert_eq!(observed.len(), 5);
    assert!(observed[..3]
        .iter()
        .all(|o| o.stream == Stream::Unexpected && o.packet.fields.is_empty()));
    let report = check_observations(&scenario, &observed).unwrap();
    assert_eq!(report.differences.len(), 3);
    assert!(report
        .differences
        .iter()
        .all(|d| d.rule == "unexpected_packet"));
    assert!(!serde_json::to_string(&report)
        .unwrap()
        .contains("private packet text"));
}

#[test]
fn malformed_declared_replies_are_differences_without_stopping_later_checkpoints() {
    let scenario = Scenario::parse(SCENARIO).unwrap();
    let mut connection = connection();
    connection.replies[1] = Some((0x01dd, vec![1]));
    let observed = run_on(&scenario, &mut connection).unwrap();
    assert_eq!(observed.len(), 2);
    assert_eq!(
        check_observations(&scenario, &observed)
            .unwrap()
            .differences[0]
            .rule,
        "packet_decode"
    );
}

#[test]
fn opening_records_every_frame_before_the_first_request() {
    let scenario = Scenario::parse(SCENARIO).unwrap();
    let mut connection = connection();
    connection
        .opening
        .push(wire_client::scenario::Observation::opening(
            0xfffe,
            b"buffered login",
        ));
    connection
        .replies
        .push_front(Some((0xffff, b"private login text".to_vec())));
    connection
        .replies
        .push_front(Some((0x01dd, 99u32.to_le_bytes().to_vec())));
    let observed = run_on(&scenario, &mut connection).unwrap();
    assert_eq!(observed.len(), 5);
    assert!(observed[..3].iter().all(|o| o.stream == Stream::Opening));
    assert_eq!(observed[0].packet.opcode, 0xfffe);
    assert_eq!(observed[2].packet.opcode, 0xffff);
    assert!(observed[2].packet.fields.is_empty());
    assert!(check_observations(&scenario, &observed).unwrap().is_match());
}

#[test]
fn multiple_fixtures_require_unique_bindings_and_valid_arguments() {
    use wire_client::scenario::FixtureVerb;
    let text = include_str!("../scenarios/taxi_single_hop.toml");
    let scenario = Scenario::parse(text).unwrap();
    assert_eq!(scenario.fixtures.len(), 5);
    for fixture in [
        scenario.fixtures[0].clone(),
        FixtureVerb::Money { copper: 1 },
        FixtureVerb::KnownFlightNode { node_id: 2 },
        FixtureVerb::KnownFlightNode { node_id: 0 },
        FixtureVerb::KnownFlightNode { node_id: 257 },
        FixtureVerb::Creature {
            id: "flight_master".into(),
            entry: 352,
            offset: 1.0,
        },
        FixtureVerb::Creature {
            id: "second".into(),
            entry: 0,
            offset: 1.0,
        },
        FixtureVerb::Creature {
            id: "second".into(),
            entry: 352,
            offset: f32::NAN,
        },
    ] {
        let mut invalid = scenario.clone();
        invalid.fixtures.push(fixture);
        assert!(invalid.validate().is_err());
    }
    let mut reversed = scenario.clone();
    reversed.fixtures.swap(0, 1);
    assert!(reversed.validate().is_err());
    assert!(
        Scenario::parse(&text.replace("fixture = \"flight_master\"", "fixture = \"absent\""))
            .is_err()
    );
    let mut multiple_creatures = scenario;
    multiple_creatures.fixtures.push(FixtureVerb::Creature {
        id: "second".into(),
        entry: 352,
        offset: -2.0,
    });
    assert!(multiple_creatures.validate().is_ok());
}

#[test]
fn game_event_fixtures_require_one_valid_event_each() {
    use wire_client::scenario::{EventState, FixtureVerb};
    let scenario = Scenario::parse(include_str!("../scenarios/game_events.toml")).unwrap();
    for event in [0, 10, 65536] {
        let mut invalid = scenario.clone();
        invalid.fixtures.push(FixtureVerb::GameEvent {
            event,
            state: EventState::Stop,
        });
        assert!(invalid.validate().is_err());
    }
}

#[test]
fn landing_acknowledges_only_the_passengers_full_guid_and_counter() {
    let mut scenario = Scenario::parse(SCENARIO).unwrap();
    scenario.steps.truncate(1);
    scenario
        .rules
        .unexpected_packets
        .retain(|rule| rule.checkpoint == "ping");
    scenario.steps[0]
        .checkpoint
        .broadcasts
        .push(wire_client::scenario::Broadcast {
            opcode: 199,
            stream: "landing".into(),
        });
    let mut connection = connection();
    connection.replies.clear();
    connection.replies.push_back(None);
    for guid in [8u8, 7] {
        let mut body = vec![1, guid];
        body.extend(0u32.to_le_bytes());
        body.extend(0u32.to_le_bytes());
        body.extend(1234u32.to_le_bytes());
        body.extend([0; 20]);
        connection.replies.push_back(Some((199, body)));
    }
    connection.replies.push_back(Some((199, vec![1, 7])));
    let observed = run_on(&scenario, &mut connection).unwrap();
    assert_eq!(observed.len(), 3);
    assert_eq!(observed[2].stream, Stream::Malformed);
    assert_eq!(connection.sent.len(), 2);
    let mut acknowledgement = 7u64.to_le_bytes().to_vec();
    acknowledgement.extend([0; 4]);
    acknowledgement.extend(1234u32.to_le_bytes());
    assert_eq!(connection.sent[1], (199, acknowledgement));
    assert!(observed.iter().all(|o| o.received_after_ms.is_some()));
}

#[test]
fn transport_clock_must_not_move_backwards_between_packets() {
    struct RewindingConnection {
        inner: Connection,
        now_ms: Cell<u64>,
        received: u8,
    }

    impl Transport for RewindingConnection {
        fn now(&self) -> Duration {
            Duration::from_millis(self.now_ms.get())
        }
        fn character_guid(&self) -> u64 {
            self.inner.character_guid()
        }
        fn send(&mut self, opcode: u32, body: &[u8]) -> Result<()> {
            self.inner.send(opcode, body)
        }
        fn receive(&mut self, timeout: Duration) -> Result<Option<(u16, Vec<u8>)>> {
            let packet = self.inner.receive(timeout)?;
            if packet.is_some() {
                self.received += 1;
                self.now_ms.set(if self.received == 1 { 20 } else { 10 });
            }
            Ok(packet)
        }
    }

    let scenario = Scenario::parse(SCENARIO).unwrap();
    let mut inner = connection();
    inner.replies = [
        None,
        Some((0x01dd, vec![7, 0, 0, 0])),
        Some((0x01dd, vec![7, 0, 0, 0])),
        None,
    ]
    .into();
    let mut connection = RewindingConnection {
        inner,
        now_ms: Cell::new(0),
        received: 0,
    };
    let error = run_on(&scenario, &mut connection).unwrap_err();
    assert_eq!(error.to_string(), "transport clock moved backwards");
}

#[test]
fn quest_fixtures_reject_invalid_entries_states_and_duplicates() {
    let text = include_str!("../scenarios/quest_log.toml");
    assert!(Scenario::parse(text).is_ok());
    assert!(
        Scenario::parse(&text.replace(r#"state = "incomplete""#, r#"state = "complete""#)).is_ok()
    );
    for invalid in [
        text.replace("entry = 7", "entry = 0"),
        text.replace("entry = 15", "entry = 7"),
        text.replace(r#"state = "incomplete""#, r#"state = "rewarded""#),
        text.replace(r#"state = "incomplete""#, r#"state = "unknown""#),
    ] {
        assert!(Scenario::parse(&invalid).is_err());
    }
}

#[test]
fn pet_fixtures_need_one_hunter_and_a_nonzero_entry() {
    let text = include_str!("../scenarios/pet_commands.toml");
    assert!(Scenario::parse(text).is_ok());
    for invalid in [
        text.replace("entry = 299", "entry = 0"),
        text.replace(r#"class = "hunter""#, r#"class = "warrior""#),
        text.replace(
            "entry = 299",
            "entry = 299\n\n[[fixtures]]\nverb = \"pet\"\nentry = 299",
        ),
    ] {
        assert!(Scenario::parse(&invalid).is_err());
    }
}

#[test]
fn quest_log_requests_encode_slots_in_wire_order() {
    use wire_client::scenario::ClientPacket;
    let fixtures = Default::default();
    assert_eq!(
        ClientPacket::QuestLogSwap {
            first: 0,
            second: 19
        }
        .encode(7, &fixtures)
        .unwrap(),
        (0x0193, vec![0, 19])
    );
    assert_eq!(
        ClientPacket::QuestLogRemove { slot: 1 }
            .encode(7, &fixtures)
            .unwrap(),
        (0x0194, vec![1])
    );
}

#[test]
fn a_party_fixture_names_earlier_connected_characters_under_schema_4() {
    let scenario = include_str!("../scenarios/loot_collection.toml");
    assert!(Scenario::parse(scenario).is_ok());
    let party = r#"{ verb = "party", members = ["member"], loot_method = 3, loot_threshold = 1 }"#;
    for invalid in [
        r#"{ verb = "party", members = [] }"#,
        r#"{ verb = "party", members = ["lead"] }"#,
        r#"{ verb = "party", members = ["nobody"] }"#,
        r#"{ verb = "party", members = ["member", "member"] }"#,
        r#"{ verb = "party", members = ["member"], loot_method = 5 }"#,
        r#"{ verb = "party", members = ["member"], loot_threshold = 7 }"#,
    ] {
        assert!(Scenario::parse(&scenario.replace(party, invalid)).is_err());
    }
    assert!(Scenario::parse(&scenario.replace(
        r#"id = "member""#,
        "id = \"member\"\ninitially_connected = false"
    ))
    .is_err());
    let alone = include_str!("../scenarios/corpse_loot.toml").replace(
        "[[steps]]\nid = \"too_far\"",
        "[[fixtures]]\nverb = \"party\"\nmembers = [\"member\"]\n\n[[steps]]\nid = \"too_far\"",
    );
    assert!(Scenario::parse(&alone).is_err());
}
