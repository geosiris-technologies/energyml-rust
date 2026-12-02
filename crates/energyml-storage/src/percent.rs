//! Percent-escapes (RFC 3986 section 2.1), undone in **one** place.
//!
//! A name carried by a URI cannot hold every character: a space is written
//! `%20`, an accented letter as the escapes of its UTF-8 bytes (`%C3%A9`). The
//! file lookup of [`ExternalFiles`] and the naming of a
//! URL source in `energyml-build` both have to undo that, and they share this
//! function so that the two cannot come to two answers about the same text.
//!
//! What is deliberately **not** done: a `+` is not read as a space. In the path
//! of a URI it is a plus sign; reading it as a space is the convention of HTML
//! form encoding, and applying it here would be a guess.

/// The text with its percent-escapes undone, the bytes decoded as UTF-8.
///
/// `None` when the text cannot be decoded: an escape that is not two
/// hexadecimal digits (`%2`, `%ZZ`, a lone `%`), or bytes that do not form
/// UTF-8. A caller keeps the text as it was written then, which is the only
/// honest answer: half a name decoded is a name nobody wrote.
///
/// `Some` of an identical text when there was nothing to decode. Never panics,
/// whatever the input.
pub fn decode(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut at = 0usize;
    while at < bytes.len() {
        if bytes[at] == b'%' {
            // `get` rather than an index: a `%` in the last two bytes has no
            // second digit to read, and that is a malformed escape, not a panic.
            let high = bytes.get(at + 1).copied().and_then(hex_digit);
            let low = bytes.get(at + 2).copied().and_then(hex_digit);
            match (high, low) {
                (Some(high), Some(low)) => {
                    out.push((high << 4) | low);
                    at += 3;
                    continue;
                }
                _ => return None,
            }
        }
        out.push(bytes[at]);
        at += 1;
    }
    String::from_utf8(out).ok()
}

/// The value of one hexadecimal digit. Only `0-9`, `a-f` and `A-F`: unlike
/// `u8::from_str_radix`, which reads `+1` as a number, so that `%+1` was
/// once taken for an escape.
fn hex_digit(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escapes_are_undone_as_utf8() {
        assert_eq!(decode("A%20B.h5").as_deref(), Some("A B.h5"));
        assert_eq!(decode("Lut%C3%A9tien.h5").as_deref(), Some("Lutétien.h5"));
        assert_eq!(decode("a%2bb").as_deref(), Some("a+b"));
        assert_eq!(decode("plain.h5").as_deref(), Some("plain.h5"));
        assert_eq!(decode("").as_deref(), Some(""));
        // Break it: read the digits as a single nibble and `%C3%A9` is two letters.
    }

    #[test]
    fn a_plus_stays_a_plus() {
        // In a URI path `+` is a literal plus; reading it as a space would be a guess.
        assert_eq!(decode("Base+and+Top.h5").as_deref(), Some("Base+and+Top.h5"));
        // Break it: map `+` to a space in `decode`.
    }

    #[test]
    fn a_malformed_escape_decodes_to_nothing_and_never_panics() {
        for bad in [
            "A%2.h5", "A%ZZ.h5", "100%", "%", "a%2", "%+1", "%-1", "%%20", "a%2G",
        ] {
            assert_eq!(decode(bad), None, "`{bad}` is not a valid escape sequence");
        }
        // Escapes that are well formed but whose bytes are not UTF-8.
        assert_eq!(decode("%FF%FE"), None);
        // Break it: replace `get` by an index in `decode`, and `100%` panics.
    }
}
