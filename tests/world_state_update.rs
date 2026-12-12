use wire_client::decode::{decode, Field};

#[test]
fn world_state_update_requires_one_id_and_unsigned_value() {
    let body = [13, 9, 0, 0, 255, 255, 255, 255];
    let packet = decode(707, &body).unwrap();
    assert_eq!(packet.fields["id"], Field::Unsigned(2317));
    assert_eq!(packet.fields["value"], Field::Unsigned(u32::MAX.into()));
    for end in 0..body.len() {
        assert!(decode(707, &body[..end]).is_err());
    }
    assert!(decode(707, &[body.as_slice(), &[0]].concat()).is_err());
}
