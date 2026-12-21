//! 入力欄の文字列を、文字の位置で編集する。

use crate::*;

/// Build a text-input popup with the caret at the end of the seeded text —
/// where you want it for editing an existing name or path.
pub(super) fn text_input(
    title: impl Into<String>,
    prompt: impl Into<String>,
    buffer: String,
    kind: InputKind,
) -> Popup {
    let cursor = buffer.chars().count();
    Popup::TextInput {
        title: title.into(),
        prompt: prompt.into(),
        buffer,
        kind,
        cursor,
        select_all: false,
    }
}

/// Byte offset of the `n`-th char, or the string's length past the end. Used to
/// edit a `String` at a caret expressed as a char index (so CJK is handled).
pub(super) fn char_byte(s: &str, char_idx: usize) -> usize {
    s.char_indices().nth(char_idx).map(|(b, _)| b).unwrap_or(s.len())
}

pub(super) fn insert_str_at(buffer: &mut String, cursor: &mut usize, s: &str) {
    let b = char_byte(buffer, *cursor);
    buffer.insert_str(b, s);
    *cursor += s.chars().count();
}

pub(super) fn insert_char_at(buffer: &mut String, cursor: &mut usize, c: char) {
    let b = char_byte(buffer, *cursor);
    buffer.insert(b, c);
    *cursor += 1;
}

/// Delete the char before the caret (Backspace).
pub(super) fn backspace_at(buffer: &mut String, cursor: &mut usize) {
    if *cursor == 0 {
        return;
    }
    let start = char_byte(buffer, *cursor - 1);
    let end = char_byte(buffer, *cursor);
    buffer.replace_range(start..end, "");
    *cursor -= 1;
}

/// Delete the char at the caret (Delete).
pub(super) fn delete_at(buffer: &mut String, cursor: &mut usize) {
    let n = buffer.chars().count();
    if *cursor >= n {
        return;
    }
    let start = char_byte(buffer, *cursor);
    let end = char_byte(buffer, *cursor + 1);
    buffer.replace_range(start..end, "");
}

/// Render a single-line field with a visible caret at `cursor`, masking the
/// text with dots when it is a secret.
/// Parse a chmod field: blank → no change `(None, None)`; a valid octal mode →
/// `(Some(mode), None)`; anything else → `(None, Some(error))`.
pub(super) fn parse_chmod(s: &str) -> (Option<u32>, Option<String>) {
    let t = s.trim();
    if t.is_empty() {
        return (None, None);
    }
    match u32::from_str_radix(t, 8) {
        Ok(m) if m <= 0o7777 => (Some(m), None),
        _ => (None, Some(format!("invalid chmod {:?} — use an octal mode like 777", t))),
    }
}
