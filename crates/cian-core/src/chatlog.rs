//! AI との会話の履歴と、ファイルの形式を持つ。両方の前端が、同じファイル（`ai_history.json`）を読み書きする。
//! パスは呼び出し側が渡す。設定の置き場は `cian-lua` が決め、cian-core は `cian-lua` に依存しないためである。

use std::path::Path;

use serde::{Deserialize, Serialize};

/// 会話の1回の発言を表す。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Turn {
    /// 利用者の発言なら true、モデルの発言なら false である。
    pub user: bool,
    pub text: String,
    /// 画面に見出しだけを表示した発言の、実際に送った中身である。ログの仕分けなどは見出しを表示し、ログ本体を送る。
    /// 続きの質問でモデルに中身を渡すため、両方を持つ。入力した発言のように見出しと中身が同じ場合は `None` である。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sent: Option<String>,
}

impl Turn {
    /// 利用者が入力した発言を作る。表示と送信は同じ文である。
    pub fn you(text: impl Into<String>) -> Self {
        Turn { user: true, text: text.into(), sent: None }
    }

    /// 利用者の操作から作った発言を作る。画面には見出しを表示し、モデルには中身を送る。
    pub fn you_sending(label: impl Into<String>, sent: impl Into<String>) -> Self {
        Turn { user: true, text: label.into(), sent: Some(sent.into()) }
    }

    /// モデルの返答の発言を作る。
    pub fn ai(text: impl Into<String>) -> Self {
        Turn { user: false, text: text.into(), sent: None }
    }

    /// 発言について、モデルへの要求に入れる文を返す。
    pub fn for_model(&self) -> &str {
        self.sent.as_deref().unwrap_or(&self.text)
    }
}

/// チャットのウィンドウの見た目を表す。枠に表示する名前と、手元のモデルが答えたかを持つ。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Skin {
    pub title: String,
    pub simple: bool,
}

/// ファイルに書く1つの会話を表す。`mode` は enum ではなく文字列で持つ。
/// 新しい接続先を持つ版が書いた履歴も、古い版で読めるためである。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Stored {
    pub mode: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub skin: Option<Skin>,
    pub log: Vec<Turn>,
}

/// 会話の1行の名前（最初の質問）を返す。送った中身ではなく、表示した文を使う。
/// ログ本体を名前にすると、履歴の一覧が読めなくなるためである。
pub fn title_of(log: &[Turn]) -> String {
    log.iter()
        .find(|m| m.user)
        .map(|m| m.text.replace('\n', " "))
        .map(|t| {
            if t.chars().count() > 60 {
                format!("{}…", t.chars().take(60).collect::<String>())
            } else {
                t
            }
        })
        .unwrap_or_else(|| "(empty)".to_string())
}

/// 履歴を新しい順に読む。ファイルが無いか読めない場合は、空の一覧を返す。
/// 履歴のファイルが壊れていても、新しい会話を始められるようにするためである。
pub fn load(path: Option<&Path>) -> Vec<Stored> {
    let Some(path) = path.filter(|p| p.exists()) else { return Vec::new() };
    let Ok(text) = std::fs::read_to_string(path) else { return Vec::new() };
    serde_json::from_str::<Vec<Stored>>(&text).unwrap_or_default()
}

/// 履歴をファイルに書く。書けない場合も、エラーを表示せずに続ける。
/// 会話は続けられ、再起動したときに履歴が残らないだけのためである。
pub fn save(path: Option<&Path>, all: &[Stored]) {
    let Some(path) = path else { return };
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if let Ok(json) = serde_json::to_string(all) {
        let _ = std::fs::write(path, json);
    }
}

/// 終わった会話を一覧の先頭に足し、[`KEEP`] 件を超えた古い会話を消す。同じ中身の会話は1つにまとめる。
/// モデルが1度も答えていない会話は記録しない。答えの無い質問が履歴の一覧に並ぶためである。
pub fn remember(all: &mut Vec<Stored>, one: Stored) {
    if !one.log.iter().any(|m| !m.user) {
        return;
    }
    all.retain(|c| c.log != one.log);
    all.insert(0, one);
    all.truncate(KEEP);
}

/// 残す会話の件数である。数日前の会話を探すのに足り、人がファイルを開いて読める量にする。
pub const KEEP: usize = 50;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_conversation_with_no_answer_is_not_worth_keeping() {
        let mut all = Vec::new();
        remember(&mut all, Stored { mode: "Ai".into(), skin: None, log: vec![Turn::you("hi")] });
        assert!(all.is_empty(), "a window opened and shut is not a conversation");
    }

    #[test]
    fn the_same_conversation_is_remembered_once() {
        let log = vec![Turn::you("hi"), Turn::ai("hello")];
        let one = || Stored { mode: "Ai".into(), skin: None, log: log.clone() };
        let mut all = Vec::new();
        remember(&mut all, one());
        remember(&mut all, one());
        assert_eq!(all.len(), 1, "archiving it twice is one row");
    }

    #[test]
    fn the_title_is_the_question_that_was_shown_not_the_payload() {
        let log = vec![
            Turn::you_sending("Triage the log: access.log", "ERROR ".repeat(4000)),
            Turn::ai("it is 500s"),
        ];
        assert_eq!(title_of(&log), "Triage the log: access.log");
    }

    /// ファイルに書いて読み戻せることと、`sent` の無い古い履歴も読めることを確かめる。
    /// `sent` は後から足した項目のため、足す前の履歴が開けないと、それまでの会話がすべて失われる。
    #[test]
    fn the_file_round_trips_and_old_entries_still_read() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("ai_history.json");
        std::fs::write(
            &path,
            r#"[{"mode":"Ai","log":[{"user":true,"text":"before sent existed"}]}]"#,
        )
        .unwrap();
        let old = load(Some(&path));
        assert_eq!(old.len(), 1, "an entry from before the field still reads");
        assert_eq!(old[0].log[0].sent, None);

        let mut all = old;
        remember(
            &mut all,
            Stored {
                mode: "Ai".into(),
                skin: Some(Skin { title: "Chat".into(), simple: true }),
                log: vec![Turn::you_sending("summarise a.txt", "the file"), Turn::ai("ok")],
            },
        );
        save(Some(&path), &all);
        let back = load(Some(&path));
        assert_eq!(back.len(), 2);
        assert_eq!(back[0].log[0].sent.as_deref(), Some("the file"), "the payload survived");
        assert_eq!(back[0].skin.as_ref().unwrap().title, "Chat");
    }

    #[test]
    fn a_missing_or_broken_file_is_no_history_rather_than_an_error() {
        let dir = tempfile::tempdir().unwrap();
        assert!(load(Some(&dir.path().join("nope.json"))).is_empty());
        let bad = dir.path().join("bad.json");
        std::fs::write(&bad, "{not json").unwrap();
        assert!(load(Some(&bad)).is_empty());
        assert!(load(None).is_empty());
    }
}

/// チャットに貼り付けた画像のために base64（RFC 4648 の標準の文字）を復号する。空白は読み飛ばし、ほかの誤りは `None` を返す。
/// オフラインの Windows に持ち込むため、依存のクレートを増やさずに書く。正しさは、RFC に載っている値で試験する。
pub fn from_base64(text: &str) -> Option<Vec<u8>> {
    fn six(c: u8) -> Option<u32> {
        Some(match c {
            b'A'..=b'Z' => (c - b'A') as u32,
            b'a'..=b'z' => (c - b'a') as u32 + 26,
            b'0'..=b'9' => (c - b'0') as u32 + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return None,
        })
    }
    let mut out = Vec::with_capacity(text.len() / 4 * 3);
    let mut acc: u32 = 0;
    let mut bits = 0;
    let mut pad = 0;
    for &c in text.as_bytes() {
        if c.is_ascii_whitespace() {
            continue;
        }
        if c == b'=' {
            pad += 1;
            continue;
        }
        // `=`（長さを合わせる文字）はデータの終わりを表す。`=` の後に文字があれば、壊れたデータとして扱う。
        if pad > 0 {
            return None;
        }
        acc = (acc << 6) | six(c)?;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
        }
    }
    // 残りのビットは 0 でなければならない。0 でない場合は、文字の途中で切れたデータである。
    if pad > 2 || acc & ((1 << bits) - 1) != 0 {
        return None;
    }
    Some(out)
}

#[cfg(test)]
mod base64_tests {
    use super::from_base64;

    /// RFC 4648 の10章に載っている試験値を、そのまま使う。
    #[test]
    fn the_published_vectors() {
        for (encoded, plain) in [
            ("", ""),
            ("Zg==", "f"),
            ("Zm8=", "fo"),
            ("Zm9v", "foo"),
            ("Zm9vYg==", "foob"),
            ("Zm9vYmE=", "fooba"),
            ("Zm9vYmFy", "foobar"),
        ] {
            assert_eq!(
                from_base64(encoded).as_deref(),
                Some(plain.as_bytes()),
                "{encoded:?}",
            );
        }
    }

    #[test]
    fn every_byte_survives_the_round_trip() {
        // PNG は文字ではなくバイトのため、0x00〜0xFF のすべての値を試す。
        let all: Vec<u8> = (0..=255u8).collect();
        const A: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut enc = String::new();
        for c in all.chunks(3) {
            let b = [c[0], *c.get(1).unwrap_or(&0), *c.get(2).unwrap_or(&0)];
            let n = u32::from_be_bytes([0, b[0], b[1], b[2]]);
            for i in 0..4 {
                if i <= c.len() {
                    enc.push(A[((n >> (18 - 6 * i)) & 63) as usize] as char);
                } else {
                    enc.push('=');
                }
            }
        }
        assert_eq!(from_base64(&enc).as_deref(), Some(&all[..]));
    }

    #[test]
    fn wrapped_text_still_decodes() {
        assert_eq!(from_base64("Zm9v\n  YmFy\n").as_deref(), Some(&b"foobar"[..]));
    }

    /// 壊れたデータでは、途中まで復号した結果ではなく `None` を返すことを確かめる。
    #[test]
    fn what_is_not_base64_is_nothing_rather_than_a_guess() {
        assert_eq!(from_base64("Zm9v!"), None, "a character outside the alphabet");
        assert_eq!(from_base64("Zm9v=Zm9v"), None, "data after the padding");
        assert_eq!(from_base64("Zh=="), None, "bits left over that are not zero");
    }
}
