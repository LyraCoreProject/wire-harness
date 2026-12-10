use std::collections::BTreeMap;

use wire_client::decode::{decode, Field};
use wire_client::scenario::{ClientPacket, Scenario, Target, DUEL_FLAG};

fn strings(values: &[&str]) -> Vec<u8> {
    values
        .iter()
        .flat_map(|value| value.bytes().chain([0]))
        .collect()
}

fn words(values: &[u32]) -> Vec<u8> {
    values.iter().flat_map(|v| v.to_le_bytes()).collect()
}

#[test]
fn social_requests_have_the_vmangos_layouts() {
    let peer = 0x0000_0000_0000_0102u64;
    let characters = BTreeMap::from([("peer".to_owned(), peer)]);
    let flag = 0xF110_5337_0000_0001u64;
    let fixtures = BTreeMap::from([(DUEL_FLAG.to_owned(), flag)]);
    let target = || Target::NamedCharacter("peer".into());
    let who = [
        words(&[0, 100]),
        strings(&["Bob", ""]),
        words(&[u32::MAX, u32::MAX, 0, 0]),
    ]
    .concat();
    for (request, expected) in [
        (ClientPacket::Who { name: "Bob".into() }, (0x0062, who)),
        (ClientPacket::FriendList, (0x0066, vec![])),
        (
            ClientPacket::AddFriend { name: "Bob".into() },
            (0x0069, strings(&["Bob"])),
        ),
        (
            ClientPacket::DelFriend { target: target() },
            (0x006a, peer.to_le_bytes().to_vec()),
        ),
        (
            ClientPacket::MessageChat {
                chat_type: 0,
                language: 7,
                to: None,
                message: "hi".into(),
            },
            (0x0095, [words(&[0, 7]), strings(&["hi"])].concat()),
        ),
        (
            ClientPacket::MessageChat {
                chat_type: 6,
                language: 7,
                to: Some("bob".into()),
                message: "hi".into(),
            },
            (0x0095, [words(&[6, 7]), strings(&["bob", "hi"])].concat()),
        ),
        (
            ClientPacket::JoinChannel {
                channel: "Trial".into(),
                password: String::new(),
            },
            (0x0097, strings(&["Trial", ""])),
        ),
        (
            ClientPacket::ChannelKick {
                channel: "Trial".into(),
                name: "Bob".into(),
            },
            (0x00a4, strings(&["Trial", "Bob"])),
        ),
        (
            ClientPacket::TextEmote {
                text_emote: 101,
                emote_num: 0,
                target: None,
            },
            (0x0104, [words(&[101, 0]), vec![0; 8]].concat()),
        ),
        (
            ClientPacket::DuelAccepted,
            (0x016c, flag.to_le_bytes().to_vec()),
        ),
        (
            ClientPacket::DuelCancelled,
            (0x016d, flag.to_le_bytes().to_vec()),
        ),
    ] {
        assert_eq!(
            request.encode_with(5, &fixtures, &characters).unwrap(),
            expected
        );
    }
    assert!(ClientPacket::DuelAccepted
        .encode_with(5, &BTreeMap::new(), &characters)
        .is_err());
}

#[test]
fn request_text_stays_short_plain_and_addressed_only_where_it_applies() {
    let scenario = include_str!("../scenarios/chat_messages.toml");
    Scenario::parse(scenario).unwrap();
    for (from, to) in [
        ("hello there", ".gm on"),
        ("hello there", ""),
        ("\"hello there\"", "\"hello there\", to = \"hearer\""),
        ("to = \"hearer\", ", ""),
    ] {
        assert!(
            Scenario::parse(&scenario.replacen(from, to, 1)).is_err(),
            "{from} -> {to}"
        );
    }
    assert!(Scenario::parse(&scenario.replacen("hello there", &"a".repeat(65), 1)).is_err());
}

/// The body decodes whole, and neither a shorter one nor a longer one does.
fn exact(opcode: u16, body: &[u8]) -> BTreeMap<String, Field> {
    for end in 0..body.len() {
        assert!(
            decode(opcode, &body[..end]).is_err(),
            "{opcode:#06x} accepted {end} bytes"
        );
    }
    let mut longer = body.to_vec();
    longer.push(0);
    assert!(
        decode(opcode, &longer).is_err(),
        "{opcode:#06x} accepted a trailing byte"
    );
    decode(opcode, body).unwrap().fields
}

fn guid(value: u64) -> Vec<u8> {
    value.to_le_bytes().to_vec()
}

#[test]
fn social_replies_decode_exactly() {
    let who = [
        words(&[1, 1]),
        strings(&["Bob", ""]),
        words(&[10, 1, 1, 12]),
    ]
    .concat();
    assert_eq!(exact(0x0063, &who)["online"], Field::Unsigned(1));

    let friends = [
        vec![2],
        guid(4),
        vec![0],
        guid(5),
        vec![1],
        words(&[12, 10, 1]),
    ]
    .concat();
    let Field::List(rows) = &exact(0x0067, &friends)["friends"] else {
        panic!()
    };
    assert_eq!(rows.len(), 2);

    let online = [vec![6], guid(5), vec![1], words(&[12, 10, 1])].concat();
    assert_eq!(exact(0x0068, &online)["level"], Field::Unsigned(10));
    let removed = [vec![5], guid(5)].concat();
    assert_eq!(exact(0x0068, &removed)["guid"], Field::Guid(5));

    let ignored = [vec![1], guid(5)].concat();
    assert_eq!(
        exact(0x006b, &ignored)["ignored"],
        Field::List(vec![Field::Guid(5)])
    );

    for (notice, tail) in [
        (0x00u8, guid(4)),
        (0x02, words(&[1, 0])),
        (0x06, vec![]),
        (0x0b, strings(&["Bob"])),
        (0x0c, [guid(4), vec![0, 1]].concat()),
        (0x12, [guid(5), guid(4)].concat()),
    ] {
        let body = [vec![notice], strings(&["Trial"]), tail].concat();
        assert_eq!(
            exact(0x0099, &body)["notice"],
            Field::Unsigned(notice.into())
        );
    }

    let members = [strings(&["Trial"]), vec![1], words(&[1]), guid(4), vec![3]].concat();
    exact(0x009b, &members);

    let emote = [guid(4), words(&[101, 0, 4]), strings(&["Bob"])].concat();
    assert_eq!(exact(0x0105, &emote)["name"], Field::Text("Bob".into()));

    exact(0x0115, &guid(4));
    assert_eq!(
        exact(0x0167, &[guid(9), guid(4)].concat())["flag"],
        Field::Guid(9)
    );
    exact(0x016a, &[1]);
    exact(0x016b, &[vec![0], strings(&["Bob", "Rival"])].concat());
    exact(0x02a9, &strings(&["Bob"]));
    exact(0x02b7, &words(&[3000]));
}

#[test]
fn social_replies_reject_impossible_values() {
    assert!(decode(0x0063, &words(&[51, 51])).is_err());
    assert!(decode(0x0068, &[vec![0x12], guid(5)].concat()).is_err());
    assert!(decode(0x0099, &[vec![0x20], strings(&["Trial"])].concat()).is_err());
    assert!(decode(
        0x009b,
        &[strings(&["Trial"]), vec![1], words(&[u32::MAX])].concat()
    )
    .is_err());
    assert!(decode(0x016a, &[2]).is_err());
}
