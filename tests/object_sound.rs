use wire_client::decode::{decode, Field};

#[test]
fn object_sound_requires_id_and_full_source_guid() {
    let mut body = 478u32.to_le_bytes().to_vec();
    let source = 0xf130000e6d000001u64;
    body.extend(source.to_le_bytes());
    let packet = decode(632, &body).unwrap();
    assert_eq!(packet.fields["sound"], Field::Unsigned(478));
    assert_eq!(packet.fields["source"], Field::Guid(source));
    for end in 0..body.len() {
        assert!(decode(632, &body[..end]).is_err());
    }
    body.push(0);
    assert!(decode(632, &body).is_err());
}

#[test]
fn custom_animation_requires_full_guid_then_animation_id() {
    let guid = 0xf11002b835000058u64;
    let mut body = guid.to_le_bytes().to_vec();
    body.extend(1u32.to_le_bytes());
    let packet = decode(179, &body).unwrap();
    assert_eq!(packet.fields["guid"], Field::Guid(guid));
    assert_eq!(packet.fields["animation"], Field::Unsigned(1));
    for end in 0..body.len() {
        assert!(decode(179, &body[..end]).is_err());
    }
    body.push(0);
    assert!(decode(179, &body).is_err());
}
