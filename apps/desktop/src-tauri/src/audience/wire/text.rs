//! Preserve the exact text used by the UI and FAQ matcher. Never interpret
//! entities, emote names, image URLs or other HTML as viewer-supplied words.

const MAX_SOURCE_BYTES: usize = 16 * 1024;
const MAX_TEXT_BYTES: usize = 2048;

pub(super) fn control(c: char) -> bool {
    // Includes bidi overrides, zero-width separators and the U+2063 wrappers
    // OneComme uses for its [Deleted] tombstone.
    c.is_control()
        || matches!(c, '\u{ad}' | '\u{61c}' | '\u{180e}' | '\u{200b}'..='\u{200f}'
            | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}'
            | '\u{fff9}'..='\u{fffb}' | '\u{e0000}'..='\u{e007f}')
}

pub(super) fn plain(source: &str) -> Option<String> {
    if source.len() > MAX_SOURCE_BYTES || source.chars().any(control) {
        return None;
    }
    let mut rest = source;
    let mut text = String::new();
    let mut has_text = false;
    while let Some((before, after)) = rest.split_once('<') {
        text.push_str(before);
        has_text |= !before.trim().is_empty();
        if matches!(after.bytes().next(), None | Some(b' ' | b'=' | b'0'..=b'9')) {
            // Literal comparisons and hearts such as "<3".
            text.push('<');
            has_text = true;
            rest = after;
        } else {
            rest = after_emote(after)?;
            text.push_str("[emote]");
        }
    }
    if !has_text && rest.trim().is_empty() {
        return None;
    }
    text.push_str(rest);
    (text.len() <= MAX_TEXT_BYTES).then_some(text)
}

// Accept only an image with complete quoted attributes. Dropping unknown
// markup or replacing it with an alt value could manufacture an FAQ match.
fn after_emote(tag: &str) -> Option<&str> {
    let (tag, rest) = tag.strip_prefix("img ")?.split_once('>')?;
    let mut attrs = tag.strip_suffix('/').unwrap_or(tag).trim_matches(' ');
    if attrs.is_empty() || attrs.contains('<') {
        return None;
    }
    while !attrs.is_empty() {
        let (name, value) = attrs.split_once('=')?;
        if name.is_empty() || !name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') {
            return None;
        }
        let quote = value.chars().next()?;
        if !matches!(quote, '"' | '\'') {
            return None;
        }
        let (_, tail) = value[1..].split_once(quote)?;
        if !tail.is_empty() && !tail.starts_with(' ') {
            return None;
        }
        attrs = tail.trim_start_matches(' ');
    }
    Some(rest)
}
