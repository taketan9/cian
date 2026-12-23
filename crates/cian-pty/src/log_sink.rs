//! シェルのセッションの出力から制御シーケンスを除き、読める文字だけをログファイルに書く。
//! 制御シーケンスは2回の読み取りにまたがることがあるため、どこまで読んだかを、次の呼び出しまで保持する。

use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};

/// フィルタが制御シーケンスのどこを読んでいるかを表す。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum State {
    /// 普通の文字を読んでいる。
    #[default]
    Text,
    /// ESC を読んだ直後である。次のバイトでシーケンスの種類が決まる。
    Escape,
    /// CSI シーケンス `ESC [ …` の中にいる。`0x40..=0x7e` のバイトで終わる。
    Csi,
    /// OSC 文字列 `ESC ] …`（ウィンドウのタイトルなど）の中にいる。BEL か ST で終わる。
    Osc,
    /// OSC の中で ESC を読んだ直後である。次が `\` なら OSC が終わる。
    OscEsc,
}

/// 制御シーケンスを除くフィルタである。渡したバイトのうち、読める文字だけをコールバックへ渡す。
#[derive(Debug, Default)]
pub(crate) struct Scrub {
    state: State,
}

impl Scrub {
    /// `chunk` を読み、読める文字のバイトを1つずつ `out` へ渡す。
    pub(crate) fn feed(&mut self, bytes: &[u8], mut out: impl FnMut(u8)) {
        for &b in bytes {
            match self.state {
                State::Text => match b {
                    0x1b => self.state = State::Escape,
                    b'\n' => out(b'\n'),
                    b'\t' => out(b'\t'),
                    // CR を除いて CRLF を LF にする。BEL やバックスペースなどの
                    // 制御文字も、ログでは読めない文字になるため除く。
                    b'\r' => {}
                    0x00..=0x1f => {}
                    other => out(other),
                },
                State::Escape => match b {
                    b'[' => self.state = State::Csi,
                    b']' => self.state = State::Osc,
                    // 文字集合の選択などの2バイトのシーケンスは、ESC の次の1バイトで終わる。
                    _ => self.state = State::Text,
                },
                State::Csi => {
                    // 終端のバイト（0x40..=0x7e）が来るまで、引数などのバイトを除き続ける。
                    if (0x40..=0x7e).contains(&b) {
                        self.state = State::Text;
                    }
                }
                State::Osc => match b {
                    0x07 => self.state = State::Text,   // BEL terminates
                    0x1b => self.state = State::OscEsc, // maybe ESC \ (ST)
                    _ => {}
                },
                State::OscEsc => {
                    // `ESC \` なら OSC を終える。ほかのバイトなら、OSC の続きとして読み続ける。
                    self.state = if b == b'\\' { State::Text } else { State::Osc };
                }
            }
        }
    }
}

/// 開いたログファイルを表す。受け取ったバイトから制御シーケンスを除いて書く。
pub struct LogSink {
    path: PathBuf,
    out: BufWriter<File>,
    scrub: Scrub,
}

impl LogSink {
    /// `path` にログファイルを作る。既にあれば中身を空にする。
    pub fn create(path: &Path) -> Result<Self> {
        let file = File::create(path).with_context(|| format!("open log {}", path.display()))?;
        Ok(Self { path: path.to_path_buf(), out: BufWriter::new(file), scrub: Scrub::default() })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// PTY の出力 `chunk` を受け取り、読める文字をログファイルの末尾に書く。
    pub fn write_bytes(&mut self, bytes: &[u8]) {
        let out = &mut self.out;
        self.scrub.feed(bytes, |b| {
            let _ = out.write_all(&[b]);
        });
        // 受け取るたびにフラッシュする。cian が異常終了しても、それまでのログを残すためである。
        let _ = self.out.flush();
    }

}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;

    fn scrub(input: &[u8]) -> String {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("s.log");
        {
            let mut s = LogSink::create(&path).unwrap();
            s.write_bytes(input);
        }
        let mut out = String::new();
        File::open(&path).unwrap().read_to_string(&mut out).unwrap();
        out
    }

    #[test]
    fn plain_text_passes_through() {
        assert_eq!(scrub(b"hello world\n"), "hello world\n");
    }

    #[test]
    fn csi_color_sequences_are_stripped() {
        // 単語 red の前後に色を変える `ESC[31m` と `ESC[0m` がある。
        assert_eq!(scrub(b"\x1b[31mred\x1b[0m done\n"), "red done\n");
    }

    #[test]
    fn an_osc_title_is_stripped() {
        // ウィンドウのタイトルを設定する `ESC]0;user@host: ~ BEL` の後に、文字が続く。
        assert_eq!(scrub(b"\x1b]0;user@host: ~\x07$ ls\n"), "$ ls\n");
        // OSC が BEL ではなく ST（ESC \）で終わる場合も除く。
        assert_eq!(scrub(b"\x1b]0;title\x1b\\next\n"), "next\n");
    }

    #[test]
    fn cr_is_dropped_so_crlf_becomes_lf() {
        assert_eq!(scrub(b"line one\r\nline two\r\n"), "line one\nline two\n");
    }

    #[test]
    fn a_sequence_split_across_two_writes_is_still_stripped() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("s.log");
        {
            let mut s = LogSink::create(&path).unwrap();
            s.write_bytes(b"a\x1b[3"); // CSI が始まり、終わっていない
            s.write_bytes(b"1mb\n"); // CSI が終わり、文字が続く
        }
        let mut out = String::new();
        File::open(&path).unwrap().read_to_string(&mut out).unwrap();
        assert_eq!(out, "ab\n");
    }

    #[test]
    fn tabs_survive_but_other_controls_do_not() {
        assert_eq!(scrub(b"a\tb\x07c\x08\n"), "a\tbc\n");
    }
}
