//! vmangos announces boats and zeppelins to every player on their map on the world's clock, so
//! the comparison leaves their object updates out on both sides.

use std::collections::BTreeMap;
use std::io::Write;

use wire_client::catalogue;
use wire_client::compare::{compare, compare_observations};
use wire_client::decode::{decode, Field, Packet};
use wire_client::scenario::{Observation, Stream};
use wire_client::trace::{GoldenTrace, Header, Provenance, Sha256Digest, Trace};

const TRANSPORT: u64 = 0x1fc0_0000_0000_0007;
const CREATURE: u64 = 0xf130_0000_0000_0009;

fn packed_guid(guid: u64) -> Vec<u8> {
    let mut mask = 0u8;
    let mut bytes = Vec::new();
    for (index, byte) in guid.to_le_bytes().into_iter().enumerate() {
        if byte != 0 {
            mask |= 1u8 << index;
            bytes.push(byte);
        }
    }
    let mut packed = vec![mask];
    packed.extend(bytes);
    packed
}

/// A VALUES block that sets field 0 to 5.
fn values(guid: u64) -> Vec<u8> {
    values_of(guid, 5)
}

fn values_of(guid: u64, value: u32) -> Vec<u8> {
    let mut block = vec![0];
    block.extend(packed_guid(guid));
    block.push(1);
    block.extend(1u32.to_le_bytes());
    block.extend(value.to_le_bytes());
    block
}

fn out_of_range(guids: &[u64]) -> Vec<u8> {
    let mut block = vec![4];
    block.extend(u32::try_from(guids.len()).unwrap().to_le_bytes());
    for guid in guids {
        block.extend(packed_guid(*guid));
    }
    block
}

fn update(blocks: &[Vec<u8>]) -> Vec<u8> {
    flagged_update(blocks, 0)
}

fn flagged_update(blocks: &[Vec<u8>], has_transport: u8) -> Vec<u8> {
    let mut body = u32::try_from(blocks.len()).unwrap().to_le_bytes().to_vec();
    body.push(has_transport);
    for block in blocks {
        body.extend(block);
    }
    body
}

fn compressed(body: &[u8]) -> Vec<u8> {
    let mut encoder = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::default());
    encoder.write_all(body).unwrap();
    let mut frame = u32::try_from(body.len()).unwrap().to_le_bytes().to_vec();
    frame.extend(encoder.finish().unwrap());
    frame
}

/// Records a frame received in `step` the way the runner does, after that step's barrier reply.
fn with_frame(trace: &Trace, step: &str, opcode: u16, body: &[u8]) -> Trace {
    let golden = catalogue::get("gossip_menu").unwrap();
    let scenario_step = golden
        .scenario()
        .steps
        .iter()
        .find(|candidate| candidate.id == step)
        .unwrap();
    let observation = Observation::from_frame(scenario_step, opcode, body);
    assert_eq!(observation.stream, Stream::Unexpected);
    let mut recorded = Trace::record(trace.header.clone(), &[observation]).unwrap();
    let mut candidate = trace.clone();
    let barrier = candidate
        .packets
        .iter()
        .position(|packet| packet.checkpoint == step && packet.opcode == 0x0051)
        .unwrap();
    candidate
        .packets
        .insert(barrier + 1, recorded.packets.remove(0));
    candidate
}

#[test]
fn a_transport_only_update_in_a_silent_checkpoint_is_ignored() {
    let golden = catalogue::get("gossip_menu").unwrap();
    for (opcode, body) in [
        (0x00a9, update(&[values(TRANSPORT)])),
        (0x00a9, update(&[out_of_range(&[TRANSPORT])])),
        (
            0x01f6,
            compressed(&update(&[values(TRANSPORT), out_of_range(&[TRANSPORT])])),
        ),
    ] {
        let candidate = with_frame(golden.trace(), "not_offered", opcode, &body);
        let comparison = compare(&golden, &candidate, &[]).unwrap();
        assert!(comparison.is_match(), "{:?}", comparison.differences);
    }
}

#[test]
fn a_stray_update_in_a_silent_checkpoint_still_differs() {
    let golden = catalogue::get("gossip_menu").unwrap();
    for body in [
        update(&[values(CREATURE)]),
        update(&[values(TRANSPORT), values(CREATURE)]),
        update(&[out_of_range(&[TRANSPORT, CREATURE])]),
    ] {
        let candidate = with_frame(golden.trace(), "not_offered", 0x00a9, &body);
        let comparison = compare(&golden, &candidate, &[]).unwrap();
        assert!(
            comparison.differences.iter().any(|difference| {
                difference.rule == "unexpected_packet"
                    && difference.checkpoint == "not_offered"
                    && difference.opcode == Some(0x00a9)
            }),
            "{:?}",
            comparison.differences
        );
    }
}

#[test]
fn an_undecodable_update_in_a_silent_checkpoint_stays_unexpected() {
    let golden = catalogue::get("gossip_menu").unwrap();
    // Object update kind 9 does not exist.
    let mut body = 1u32.to_le_bytes().to_vec();
    body.extend([0, 9]);
    let candidate = with_frame(golden.trace(), "not_offered", 0x00a9, &body);
    let comparison = compare(&golden, &candidate, &[]).unwrap();
    assert!(
        comparison.differences.iter().any(|difference| {
            difference.rule == "unexpected_packet"
                && difference.checkpoint == "not_offered"
                && difference.opcode == Some(0x00a9)
        }),
        "{:?}",
        comparison.differences
    );
}

/// A ping whose checkpoint declares object updates as a broadcast, with no Character scope.
fn declared_updates() -> String {
    let base = include_str!("../scenarios/connection_identity.toml")
        .split("[[steps]]")
        .next()
        .unwrap();
    format!("{base}\n[[steps]]\nid = 'query'\nsend = {{ opcode = 'CMSG_PING', sequence = 7, latency_ms = 0 }}\ncheckpoint = {{ window_ms = 250, replies = [477], broadcasts = [{{opcode = 169, stream = 'objects'}}] }}\n")
}

fn observed(body: &[u8]) -> Vec<Observation> {
    let reply = Observation {
        character: None,
        received_after_ms: None,
        checkpoint: "query".into(),
        stream: Stream::Reply("query".into()),
        packet: Packet {
            opcode: 477,
            fields: BTreeMap::from([("sequence".into(), Field::Unsigned(7))]),
        },
    };
    let update = Observation {
        character: None,
        received_after_ms: None,
        checkpoint: "query".into(),
        stream: Stream::Broadcast("objects".into()),
        packet: decode(0x00a9, body).unwrap(),
    };
    vec![reply, update]
}

fn golden(body: &[u8]) -> GoldenTrace {
    let scenario = declared_updates();
    let header = Header::golden(
        &scenario,
        Provenance {
            server: "vmangos".into(),
            binary_release: "test-release".into(),
            binary_sha256: Sha256Digest::of(b"test binary"),
            source_commit: "a".repeat(40),
            database_commit: "b".repeat(40),
        },
        1000,
    )
    .unwrap();
    GoldenTrace::new(&scenario, Trace::record(header, &observed(body)).unwrap()).unwrap()
}

fn matches(expected: &[Vec<u8>], actual: &[Vec<u8>]) -> bool {
    matches_bodies(&update(expected), &update(actual))
}

fn matches_bodies(expected: &[u8], actual: &[u8]) -> bool {
    compare_observations(&golden(expected), &observed(actual), 1000, &[])
        .unwrap()
        .is_match()
}

#[test]
fn a_mixed_update_keeps_its_other_blocks() {
    let mixed = [values(TRANSPORT), values(CREATURE)];
    assert!(matches(&mixed, &[values(CREATURE)]));
    assert!(matches(&[values(CREATURE)], &mixed));
    assert!(matches(
        &[out_of_range(&[TRANSPORT, CREATURE])],
        &[out_of_range(&[CREATURE])]
    ));
    assert!(!matches(&mixed, &[values(TRANSPORT)]));
    assert!(!matches(&[values(CREATURE)], &[values(TRANSPORT)]));
    assert!(!matches(
        &[out_of_range(&[TRANSPORT, CREATURE])],
        &[out_of_range(&[TRANSPORT])]
    ));
}

#[test]
fn a_mixed_update_keeps_the_order_and_count_of_its_other_blocks() {
    const OTHER: u64 = 0xf130_0000_0000_000a;
    let mixed = [
        values_of(CREATURE, 5),
        values(TRANSPORT),
        values_of(OTHER, 6),
    ];
    assert!(matches(
        &mixed,
        &[values_of(CREATURE, 5), values_of(OTHER, 6)]
    ));
    assert!(!matches(
        &mixed,
        &[values_of(OTHER, 6), values_of(CREATURE, 5)]
    ));
    assert!(!matches(&mixed, &[values_of(CREATURE, 5)]));
}

#[test]
fn a_packet_that_lost_its_transport_no_longer_flags_one() {
    let mixed = flagged_update(&[values(TRANSPORT), values(CREATURE)], 1);
    let alone = flagged_update(&[values(CREATURE)], 0);
    assert!(matches_bodies(&mixed, &alone));
    assert!(matches_bodies(&alone, &mixed));
    // A packet that never named a transport keeps its own flag.
    let flagged = flagged_update(&[values(CREATURE)], 1);
    assert!(!matches_bodies(&flagged, &alone));
    assert!(!matches_bodies(&alone, &flagged));
}

#[test]
fn a_transport_only_update_in_a_declared_stream_is_dropped_on_both_sides() {
    let golden = golden(&update(&[values(TRANSPORT)]));
    // Only the reply: the candidate received no object update.
    assert!(compare_observations(
        &golden,
        &observed(&update(&[values(CREATURE)]))[..1],
        1000,
        &[]
    )
    .unwrap()
    .is_match());
}
