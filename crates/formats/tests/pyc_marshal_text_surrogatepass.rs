use craft_anything_formats::{FormatError, pyc};

#[test]
fn marshal_text_preserves_surrogatepass_and_rejects_invalid_utf8() {
    // TYPE_UNICODE, len 3, WTF-8 for U+D800.
    let surrogate = [b'u', 3, 0, 0, 0, 0xED, 0xA0, 0x80];
    match &pyc::read_value(&surrogate, None).unwrap().value {
        pyc::Value::Str(s) => assert_eq!(s, "\\ud800"),
        other => panic!("unexpected {other:?}"),
    }
    // A valid surrogate pair stays two escapes rather than becoming replacement characters.
    let pair = [b'u', 6, 0, 0, 0, 0xED, 0xA0, 0x80, 0xED, 0xB0, 0x80];
    match &pyc::read_value(&pair, None).unwrap().value {
        pyc::Value::Str(s) => assert_eq!(s, "\\ud800\\udc00"),
        other => panic!("unexpected {other:?}"),
    }
    // Truly invalid UTF-8 is an error, not silently replaced.
    let invalid = [b'u', 2, 0, 0, 0, 0xC3, 0x28];
    assert!(matches!(pyc::read_value(&invalid, None), Err(FormatError::Malformed(_))));
}
