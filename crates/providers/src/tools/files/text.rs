//! Text files as they are found, in whatever encoding, and back again.

use chardetng::{EncodingDetector, Iso2022JpDetection, Utf8Detection};
use encoding_rs::{Encoding, UTF_8, UTF_16BE, UTF_16LE};

/// More control characters than one in this many make it no text.
const MOSTLY_TEXT: usize = 100;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Text {
    /// Without the mark some files start with.
    pub body: String,
    encoding: &'static Encoding,
    has_mark: bool,
    /// Whether the same bytes come out again.
    is_exact: bool,
}

/// UTF-16 without a mark: plain letters leave every other byte empty.
fn looks_like_utf16(bytes: &[u8]) -> Option<&'static Encoding> {
    let sample = &bytes[..bytes.len().min(4_096)];
    let empty = |odd: usize| {
        let half = sample.iter().skip(odd).step_by(2);
        half.filter(|byte| **byte == 0).count()
    };
    let (even, odd, half) = (empty(0), empty(1), sample.len() / 2);
    if !bytes.len().is_multiple_of(2) || half == 0 {
        return None;
    }
    match (even * 10 < half, odd * 10 < half) {
        (true, false) if odd * 3 > half => Some(UTF_16LE),
        (false, true) if even * 3 > half => Some(UTF_16BE),
        _ => None,
    }
}

fn is_text(body: &str) -> bool {
    let odd = body
        .chars()
        .filter(|char| {
            char.is_control() && !matches!(char, '\n' | '\r' | '\t' | '\u{c}' | '\u{1b}')
        })
        .count();
    !body.contains('\0') && odd * MOSTLY_TEXT <= body.len()
}

/// UTF-8 with a few broken places, as logs have it.
fn mostly_utf8(bytes: &[u8]) -> Option<String> {
    let body = String::from_utf8_lossy(bytes);
    let count = |wanted: fn(&char) -> bool| body.chars().filter(wanted).count();
    let broken = count(|char| *char == char::REPLACEMENT_CHARACTER);
    let whole = count(|char| !char.is_ascii()) - broken;
    (whole > broken * 10).then(|| body.into_owned())
}

impl Text {
    pub fn new(body: &str) -> Self {
        Self {
            body: body.to_owned(),
            encoding: UTF_8,
            has_mark: false,
            is_exact: true,
        }
    }

    /// `None` when it is no text.
    pub fn read(bytes: &[u8]) -> Option<Self> {
        let (encoding, mark) = match Encoding::for_bom(bytes) {
            Some((encoding, length)) => (Some(encoding), length),
            None => (looks_like_utf16(bytes), 0),
        };
        let content = &bytes[mark..];
        let encoding = match encoding {
            Some(encoding) => encoding,
            None if std::str::from_utf8(content).is_ok() => UTF_8,
            None if content.contains(&0) => return None,
            None => match mostly_utf8(content) {
                Some(body) => {
                    return is_text(&body).then(|| Self {
                        is_exact: false,
                        ..Self::new(&body)
                    });
                }
                None => guess(content),
            },
        };
        let (body, is_broken) = encoding.decode_without_bom_handling(content);
        let read = Self {
            body: body.into_owned(),
            encoding,
            has_mark: mark > 0,
            is_exact: !is_broken,
        };
        if !is_text(&read.body) {
            return None;
        }
        let is_exact = read.is_exact && read.bytes(&read.body).is_ok_and(|again| again == bytes);
        Some(Self { is_exact, ..read })
    }

    /// `body` the way this file is written. An error says what does not fit.
    pub fn bytes(&self, body: &str) -> Result<Vec<u8>, String> {
        let name = self.encoding.name();
        if !self.is_exact {
            return Err(format!(
                "this file mixes encodings ({name}), so it cannot be changed without damage"
            ));
        }
        let mark: &[u8] = match self.has_mark {
            false => b"",
            true if self.encoding == UTF_16LE => b"\xff\xfe",
            true if self.encoding == UTF_16BE => b"\xfe\xff",
            true => b"\xef\xbb\xbf",
        };
        let content = if self.encoding == UTF_16LE {
            body.encode_utf16().flat_map(u16::to_le_bytes).collect()
        } else if self.encoding == UTF_16BE {
            body.encode_utf16().flat_map(u16::to_be_bytes).collect()
        } else {
            encode(self.encoding, body)?
        };
        Ok([mark, &content].concat())
    }
}

fn guess(content: &[u8]) -> &'static Encoding {
    let mut detector = EncodingDetector::new(Iso2022JpDetection::Deny);
    detector.feed(content, true);
    detector.guess(None, Utf8Detection::Deny)
}

fn encode(encoding: &'static Encoding, body: &str) -> Result<Vec<u8>, String> {
    let (bytes, _, is_lossy) = encoding.encode(body);
    if !is_lossy {
        return Ok(bytes.into_owned());
    }
    let mut buffer = [0; 4];
    let stranger = body
        .chars()
        .find(|char| encoding.encode(char.encode_utf8(&mut buffer)).2);
    Err(format!(
        "this file is written in {}, which has no \"{}\". Use other characters, or write a new file",
        encoding.name(),
        stranger.unwrap_or_default()
    ))
}

#[cfg(test)]
mod tests {
    use encoding_rs::{BIG5, GBK, SHIFT_JIS, WINDOWS_1252};

    use super::*;

    const CHINESE: &str = "會議紀錄\r\n今天討論了三件事，下週再確認一次。\r\n";

    fn utf16(body: &str) -> Vec<u8> {
        body.encode_utf16().flat_map(u16::to_le_bytes).collect()
    }

    #[test]
    fn reads_what_windows_programs_write_and_gives_the_same_bytes_back() {
        let marked = |mark: &[u8], rest: &[u8]| [mark, rest].concat();
        let old = |encoding: &'static Encoding, body: &str| encoding.encode(body).0.into_owned();
        for (bytes, body) in [
            (CHINESE.as_bytes().to_vec(), CHINESE),
            (marked(b"\xef\xbb\xbf", CHINESE.as_bytes()), CHINESE),
            (marked(b"\xff\xfe", &utf16(CHINESE)), CHINESE),
            (
                utf16("[Settings]\r\nname=1\r\n"),
                "[Settings]\r\nname=1\r\n",
            ),
            (old(BIG5, CHINESE), CHINESE),
            (
                old(WINDOWS_1252, "Un café très chaud"),
                "Un café très chaud",
            ),
            (
                old(GBK, "这是一个简体中文的文件，内容很短。"),
                "这是一个简体中文的文件，内容很短。",
            ),
            (
                old(SHIFT_JIS, "これは日本語のファイルです。"),
                "これは日本語のファイルです。",
            ),
            (Vec::new(), ""),
        ] {
            let text = Text::read(&bytes).expect(body);
            assert_eq!(text.body, body);
            assert_eq!(text.bytes(&text.body).as_ref(), Ok(&bytes), "{body}");
        }
    }

    #[test]
    fn what_does_not_fit_the_encoding_is_named() {
        let text = Text::read(&BIG5.encode(CHINESE).0).unwrap();
        let problem = text.bytes("好😀").unwrap_err();
        assert!(
            problem.contains("Big5") && problem.contains('😀'),
            "{problem}"
        );
    }

    #[test]
    fn a_broken_log_is_read_but_never_written() {
        let broken = [CHINESE.as_bytes(), b"\xff", CHINESE.as_bytes()].concat();
        let text = Text::read(&broken).unwrap();
        assert!(text.body.starts_with("會議紀錄"));
        assert!(text.bytes("x").is_err());
    }

    #[test]
    fn programs_and_pictures_are_no_text() {
        for bytes in [
            &b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR"[..],
            b"MZ\x90\0\x03\0\0\0\x04\0\0\0\xff\xff\0\0",
            b"\x01\x02\x03\x04\x05\x06\x07",
        ] {
            assert_eq!(Text::read(bytes), None);
        }
    }
}
