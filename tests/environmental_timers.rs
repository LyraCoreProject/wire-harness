use wire_client::decode::{decode, Field};

#[test]
fn mirror_timers_keep_signed_scale_and_exact_lengths() {
    let mut start: Vec<_> = [1u32, 59_500, 60_000, u32::MAX]
        .into_iter()
        .flat_map(u32::to_le_bytes)
        .collect();
    start.push(1);
    start.extend(123u32.to_le_bytes());
    let packet = decode(473, &start).unwrap();
    assert_eq!(packet.fields["timer"], Field::Unsigned(1));
    assert_eq!(packet.fields["remaining"], Field::Unsigned(59_500));
    assert_eq!(packet.fields["duration"], Field::Unsigned(60_000));
    assert_eq!(packet.fields["scale"], Field::Signed(-1));
    assert_eq!(packet.fields["paused"], Field::Unsigned(1));
    assert_eq!(packet.fields["spell"], Field::Unsigned(123));
    let stop = 1u32.to_le_bytes().to_vec();
    assert_eq!(
        decode(475, &stop).unwrap().fields["timer"],
        Field::Unsigned(1)
    );
    for (opcode, mut body) in [(473, start), (475, stop)] {
        for end in 0..body.len() {
            assert!(decode(opcode, &body[..end]).is_err());
        }
        body.push(0);
        assert!(decode(opcode, &body).is_err());
    }
}
