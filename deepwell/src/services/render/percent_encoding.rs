/*
 * services/render/percent_encoding.rs
 *
 * DEEPWELL - Wikijump API provider and database manager
 * Copyright (C) 2019-2026 Wikijump Team
 *
 * This program is free software: you can redistribute it and/or modify
 * it under the terms of the GNU Affero General Public License as published by
 * the Free Software Foundation, either version 3 of the License, or
 * (at your option) any later version.
 */

pub(super) fn percent_encode_path_segment(segment: &str) -> String {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";

    let mut output = String::with_capacity(segment.len());
    for byte in segment.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                output.push(byte as char);
            }
            _ => {
                output.push('%');
                output.push(HEX[(byte >> 4) as usize] as char);
                output.push(HEX[(byte & 0x0f) as usize] as char);
            }
        }
    }
    output
}

pub(super) fn percent_decode_path_segment(segment: &str) -> Option<String> {
    let bytes = segment.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%' {
            let hi = from_hex(*bytes.get(index + 1)?)?;
            let lo = from_hex(*bytes.get(index + 2)?)?;
            decoded.push((hi << 4) | lo);
            index += 3;
        } else {
            decoded.push(bytes[index]);
            index += 1;
        }
    }
    String::from_utf8(decoded).ok()
}

fn from_hex(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::{percent_decode_path_segment, percent_encode_path_segment};

    #[test]
    fn percent_encodes_path_segments_by_utf8_byte() {
        let cases = [
            ("simple-slug_1.2~x", "simple-slug_1.2~x"),
            ("a/b?c#d e]f", "a%2Fb%3Fc%23d%20e%5Df"),
            ("日本語/頁", "%E6%97%A5%E6%9C%AC%E8%AA%9E%2F%E9%A0%81"),
            ("already%2Fencoded", "already%252Fencoded"),
        ];

        for (input, expected) in cases {
            assert_eq!(
                percent_encode_path_segment(input),
                expected,
                "input: {input}"
            );
        }
    }

    #[test]
    fn encoded_path_segments_contain_only_unreserved_bytes_or_uppercase_escapes() {
        let input = String::from_utf8((0_u8..=127).collect()).expect("ASCII is UTF-8");
        let encoded = percent_encode_path_segment(&input);
        let bytes = encoded.as_bytes();
        let mut cursor = 0;

        while cursor < bytes.len() {
            if bytes[cursor] == b'%' {
                assert!(cursor + 2 < bytes.len());
                assert!(
                    bytes[cursor + 1].is_ascii_digit()
                        || matches!(bytes[cursor + 1], b'A'..=b'F')
                );
                assert!(
                    bytes[cursor + 2].is_ascii_digit()
                        || matches!(bytes[cursor + 2], b'A'..=b'F')
                );
                cursor += 3;
            } else {
                assert!(matches!(
                    bytes[cursor],
                    b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~'
                ));
                cursor += 1;
            }
        }
    }

    #[test]
    fn percent_decode_round_trips_encoded_page_slugs() {
        assert_eq!(
            percent_decode_path_segment("component%3Atheme"),
            Some("component:theme".to_owned()),
        );
        assert_eq!(
            percent_decode_path_segment("component%3atheme"),
            Some("component:theme".to_owned()),
        );
        assert_eq!(percent_decode_path_segment("%"), None);
        assert_eq!(percent_decode_path_segment("%zz"), None);
    }
}
