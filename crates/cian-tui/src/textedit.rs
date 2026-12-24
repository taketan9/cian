//! 入力欄の文字列を、文字の位置で編集する。

use crate::*;

/// 入力ダイアログを作る。既存の名前やパスをすぐ書き足せるように、カーソルは初期値の末尾に置く。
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

/// `char_idx` 番目の文字のバイト位置を返す。末尾を超える場合は文字列の長さを返す。
/// 日本語を途中で切らないように、カーソルは文字数で数え、`String` の編集だけをバイトで行う。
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

/// カーソルの直前の1文字を削除する（Backspace）。
pub(super) fn backspace_at(buffer: &mut String, cursor: &mut usize) {
    if *cursor == 0 {
        return;
    }
    let start = char_byte(buffer, *cursor - 1);
    let end = char_byte(buffer, *cursor);
    buffer.replace_range(start..end, "");
    *cursor -= 1;
}

/// カーソルの位置の1文字を削除する（Delete）。
pub(super) fn delete_at(buffer: &mut String, cursor: &mut usize) {
    let n = buffer.chars().count();
    if *cursor >= n {
        return;
    }
    let start = char_byte(buffer, *cursor);
    let end = char_byte(buffer, *cursor + 1);
    buffer.replace_range(start..end, "");
}

/// chmod の入力欄を読む。空欄は変更なしの `(None, None)`、8進数の権限は `(Some(mode), None)` を返す。
/// 読めない値は `(None, Some(error))` を返す。
pub(super) fn parse_chmod(s: &str, lang: Lang) -> (Option<u32>, Option<String>) {
    let t = s.trim();
    if t.is_empty() {
        return (None, None);
    }
    match u32::from_str_radix(t, 8) {
        Ok(m) if m <= 0o7777 => (Some(m), None),
        _ => (None, Some(trf!(lang, "invalid chmod {:?}. use an octal mode like 777", "権限の値ではありません: {:?}。777 のような8進数で入力してください", t))),
    }
}
