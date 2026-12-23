//! ビューアに表示するファイルを読む。先頭の一定量だけを読み、バイナリは16進で表示する。
//! 読んだバイト列を保持し、利用者が選んだ別の文字コードで読み直せるようにする。

use std::fs;
use std::io::Read;
use std::path::Path;

use anyhow::{Context, Result};

/// 表示のために読む量を表す。普通のファイルなら全体を表示でき、巨大なファイルでもすぐ開ける量にしている。
pub const VIEW_LIMIT: u64 = 4 * 1024 * 1024;

/// タブの幅を、プロセス全体で1つの設定として持つ。描画・クリック位置・矩形選択・`:expand` の
/// 初期値が同じタブ位置を使うためである。
static TAB_WIDTH: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(4);

pub fn tab_width() -> usize {
    TAB_WIDTH.load(std::sync::atomic::Ordering::Relaxed).max(1)
}

/// 起動時と設定の再読み込みの際に、`cian.set_option("tab_width", n)` の値を設定する。
pub fn set_tab_width(n: usize) {
    TAB_WIDTH.store(n.clamp(1, 16), std::sync::atomic::Ordering::Relaxed);
}

/// テキストかバイナリかを判定するため、先頭から調べるバイト数を表す。
const SNIFF: usize = 8000;

/// ファイルの改行コードを表す。読んだ時に判定し、保存の時に同じ改行コードで書き戻す。
/// `str::lines()` は改行コードの違いを消すため、保持しないと CRLF のファイルを LF で保存してしまう。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Eol {
    Lf,
    Crlf,
    /// 古い Mac が使っていた CR を表す。
    Cr,
}

impl Eol {
    pub fn as_str(self) -> &'static str {
        match self {
            Eol::Lf => "\n",
            Eol::Crlf => "\r\n",
            Eol::Cr => "\r",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Eol::Lf => "LF",
            Eol::Crlf => "CRLF",
            Eol::Cr => "CR",
        }
    }

    /// `text` で最も多い改行コードを返す。同数と空のファイルは、どの OS でも扱える LF とみなす。
    pub fn detect(text: &str) -> Eol {
        let crlf = text.matches("\r\n").count();
        let lf = text.matches('\n').count() - crlf;
        let cr = text.matches('\r').count() - crlf;
        if crlf > lf && crlf >= cr {
            Eol::Crlf
        } else if cr > lf && cr > crlf {
            Eol::Cr
        } else {
            Eol::Lf
        }
    }
}

/// ビューアが何を表示しているかを表す。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ViewKind {
    Text,
    /// テキストでないため、16進ダンプで表示する。
    Binary,
}

/// ビューアが読める文字コードを表す。日本語の Windows でよく使う文字コードだけを扱う。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TextEncoding {
    Utf8,
    ShiftJis,
    Utf16Le,
    Utf16Be,
}

impl TextEncoding {
    /// 選択の一覧に並べる順の、すべての文字コードを持つ。
    pub const ALL: [TextEncoding; 4] = [
        TextEncoding::Utf8,
        TextEncoding::ShiftJis,
        TextEncoding::Utf16Le,
        TextEncoding::Utf16Be,
    ];

    pub fn label(self) -> &'static str {
        match self {
            TextEncoding::Utf8 => "UTF-8",
            TextEncoding::ShiftJis => "Shift_JIS",
            TextEncoding::Utf16Le => "UTF-16LE",
            TextEncoding::Utf16Be => "UTF-16BE",
        }
    }

    /// 「文字コードの切り替え」のキーのため、順に次の文字コードを返す。
    pub fn next(self) -> Self {
        match self {
            TextEncoding::Utf8 => TextEncoding::ShiftJis,
            TextEncoding::ShiftJis => TextEncoding::Utf16Le,
            TextEncoding::Utf16Le => TextEncoding::Utf16Be,
            TextEncoding::Utf16Be => TextEncoding::Utf8,
        }
    }

    fn engine(self) -> &'static encoding_rs::Encoding {
        match self {
            TextEncoding::Utf8 => encoding_rs::UTF_8,
            TextEncoding::ShiftJis => encoding_rs::SHIFT_JIS,
            TextEncoding::Utf16Le => encoding_rs::UTF_16LE,
            TextEncoding::Utf16Be => encoding_rs::UTF_16BE,
        }
    }

    /// `bytes` を `self` の文字コードで読む。先頭の BOM は除く。読めないバイトは U+FFFD に置き換え、エラーにしない。
    pub fn decode(self, bytes: &[u8]) -> String {
        self.engine().decode(bytes).0.into_owned()
    }

    /// Shift_JIS で表せない文字を、最初に出た順に返す。保存の前に、利用者に確認するためである。
    /// 確認せずに保存すると、encoding_rs が `&#128512;` のような文字参照に置き換えて書く。
    pub fn cannot_hold(self, text: &str) -> Vec<char> {
        let mut out: Vec<char> = Vec::new();
        if self != TextEncoding::ShiftJis || !self.engine().encode(text).2 {
            return out;
        }
        let mut buf = [0u8; 4];
        for c in text.chars() {
            if !out.contains(&c) && self.engine().encode(c.encode_utf8(&mut buf)).2 {
                out.push(c);
            }
        }
        out
    }

    /// 編集したファイルを読んだ時の文字コードで保存するため、`text` を `self` の文字コードに変換する。
    /// encoding_rs は UTF-16 を出力できないため、UTF-16 の2つは自前で変換する。
    pub fn encode(self, text: &str) -> Vec<u8> {
        match self {
            TextEncoding::Utf8 => text.as_bytes().to_vec(),
            TextEncoding::ShiftJis => self.engine().encode(text).0.into_owned(),
            TextEncoding::Utf16Le => text.encode_utf16().flat_map(|u| u.to_le_bytes()).collect(),
            TextEncoding::Utf16Be => text.encode_utf16().flat_map(|u| u.to_be_bytes()).collect(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct View {
    pub kind: ViewKind,
    /// 今の文字コードで読み、行に分けた文字列を持つ。
    pub lines: Vec<String>,
    /// ファイル全体の大きさを持つ。読んだ量より大きい場合がある。
    pub total_bytes: u64,
    /// ファイルが [`VIEW_LIMIT`] より長い場合に true になる。
    pub truncated: bool,
    /// `lines` を読んだ文字コードを持つ。
    pub encoding: TextEncoding,
    /// ファイルが BOM で始まっていたかを持つ。スクリプトでは、先頭の見えない3バイトが原因で実行に失敗するため、画面に印を表示する。
    pub bom: bool,
    /// 読んだ時の改行コードを持ち、保存の時は同じ改行コードで書き戻す。
    pub eol: Eol,
    /// 元のファイルが末尾に改行を持っていたかを持つ。`str::lines()` は末尾の改行を落とすため、
    /// 保存の時に元どおりに書けるよう保持する。変更していない末尾の行が git の差分に出るのを防ぐためである。
    pub trailing_eol: bool,
    /// 読んだ先頭のバイト列を持つ。[`View::redecode`] が別の文字コードで `lines` を作り直すために使う。
    bytes: Vec<u8>,
}

impl View {
    /// 取り出し済みの文字列（[`crate::office`] が読んだ Office や PDF など）からテキストの表示を作る。
    /// 文字列をバイト列として持つため、文字コードの切り替えなどは普通のテキストと同じに動作する。
    pub fn from_text(text: String, total_bytes: u64, truncated: bool) -> View {
        let eol = Eol::detect(&text);
        let trailing_eol = text.ends_with('\n') || text.ends_with('\r');
        let bytes = text.into_bytes();
        let lines = to_lines(&String::from_utf8_lossy(&bytes));
        View { kind: ViewKind::Text, lines, total_bytes, truncated, encoding: TextEncoding::Utf8, bom: false, eol, trailing_eol, bytes }
    }

    /// 保持したバイト列を `enc` で読み直す。16進の表示中でも、文字コードを選んだ場合はテキストの表示に切り替える。
    pub fn redecode(&mut self, enc: TextEncoding) {
        self.encoding = enc;
        self.kind = ViewKind::Text;
        let decoded = enc.decode(&self.bytes);
        self.eol = Eol::detect(&decoded);
        self.trailing_eol = decoded.ends_with('\n') || decoded.ends_with('\r');
        self.lines = to_lines(&decoded);
    }
}

/// 読んだ文字列を行に分ける。タブは空白に展開しない。
/// 保存では分けた行を書き戻すため、展開すると Makefile などのタブが失われる。
fn to_lines(text: &str) -> Vec<String> {
    text.lines().map(str::to_string).collect()
}

/// BOM がある場合、BOM から文字コードを判定する。
fn bom_encoding(bytes: &[u8]) -> Option<TextEncoding> {
    if bytes.starts_with(&[0xEF, 0xBB, 0xBF]) {
        Some(TextEncoding::Utf8)
    } else if bytes.starts_with(&[0xFF, 0xFE]) {
        Some(TextEncoding::Utf16Le)
    } else if bytes.starts_with(&[0xFE, 0xFF]) {
        Some(TextEncoding::Utf16Be)
    } else {
        None
    }
}

/// 表示のために `path` の先頭を読む。
pub fn view_file(path: &Path) -> Result<View> {
    let meta = fs::metadata(path).with_context(|| format!("stat {}", path.display()))?;
    if meta.is_dir() {
        anyhow::bail!("{} is a directory", path.display());
    }
    let total_bytes = meta.len();
    let truncated = total_bytes > VIEW_LIMIT;

    let mut f = fs::File::open(path).with_context(|| format!("open {}", path.display()))?;
    let mut buf = Vec::with_capacity(total_bytes.min(VIEW_LIMIT) as usize);
    f.by_ref()
        .take(VIEW_LIMIT)
        .read_to_end(&mut buf)
        .with_context(|| format!("read {}", path.display()))?;

    // UTF-16 の BOM があればテキストとして読む。UTF-16 は NUL を多く含み、NUL の判定ではバイナリとみなされるためである。
    if let Some(enc) = bom_encoding(&buf) {
        let decoded = enc.decode(&buf);
        let eol = Eol::detect(&decoded);
        let lines = to_lines(&decoded);
        let trailing_eol = decoded.ends_with('\n') || decoded.ends_with('\r');
        return Ok(View { kind: ViewKind::Text, lines, total_bytes, truncated, encoding: enc, bom: true, eol, trailing_eol, bytes: buf });
    }

    // 先頭の数 KB に NUL があればバイナリとみなす。UTF-8 の文章は NUL を含まず、バイナリの多くは先頭の部分に NUL を含むためである。
    let binary = buf[..buf.len().min(SNIFF)].contains(&0);
    if binary {
        let lines = hex_dump(&buf);
        let eol = Eol::Lf; // 16進ダンプでは、改行コードを使わない
        return Ok(View {
            kind: ViewKind::Binary,
            lines,
            total_bytes,
            truncated,
            encoding: TextEncoding::Utf8,
            // 16進の表示の保存ではバイト列をそのまま書き戻すため、`trailing_eol` の値は使わない。
            bom: false, eol, trailing_eol: false, bytes: buf,
        });
    }

    // UTF-8 で読めない場合は Shift_JIS で読み直し、誤りなく読めた場合だけ採用する。
    // 上限で切ったファイルは最後の改行までで判定する。2バイト文字の途中で切れると、Shift_JIS と判定できないためである。
    if truncated {
        if let Some(end) = buf.iter().rposition(|&b| b == b'\n') {
            buf.truncate(end + 1);
        }
    }
    let (utf8, _, utf8_errors) = encoding_rs::UTF_8.decode(&buf);
    let (text, encoding) = if utf8_errors {
        let (sjis, _, sjis_errors) = encoding_rs::SHIFT_JIS.decode(&buf);
        if sjis_errors {
            (utf8.into_owned(), TextEncoding::Utf8)
        } else {
            (sjis.into_owned(), TextEncoding::ShiftJis)
        }
    } else {
        (utf8.into_owned(), TextEncoding::Utf8)
    };
    let eol = Eol::detect(&text);
    let lines = to_lines(&text);
    let trailing_eol = text.ends_with('\n') || text.ends_with('\r');
    Ok(View { kind: ViewKind::Text, lines, total_bytes, truncated, encoding, bom: false, eol, trailing_eol, bytes: buf })
}

impl View {
    /// 表示の元のバイト列（ファイルの先頭の読んだ分）を返す。
    pub fn raw_bytes(&self) -> &[u8] {
        &self.bytes
    }

    /// `idx` の1バイトを上書きし、16進ダンプの該当の1行だけを作り直す。上書きだけのため、位置もファイルの大きさも変わらない。
    pub fn hex_set_byte(&mut self, idx: usize, val: u8) {
        if idx >= self.bytes.len() || self.kind != ViewKind::Binary {
            return;
        }
        self.bytes[idx] = val;
        let line = idx / 16;
        let start = line * 16;
        let chunk = &self.bytes[start..(start + 16).min(self.bytes.len())];
        if line < self.lines.len() {
            self.lines[line] = hex_dump_line(line, chunk);
        }
    }

    /// バッファ全体を置き換えて表示を作り直す。16進の編集を元に戻す時に使う。
    pub fn set_raw_bytes(&mut self, bytes: Vec<u8>) {
        self.bytes = bytes;
        if self.kind == ViewKind::Binary {
            self.lines = hex_dump(&self.bytes);
        }
    }
}

/// 16進ダンプの `offset  hex bytes  |ascii|` の1行（16バイト）を作る。大きいファイルでも速く作れるよう、`format!` を使わずに桁を書き出す。
/// 出力は、試験の `plainly`（`format!` を使う書き方）と一致する。
fn hex_dump_line(index: usize, chunk: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    // 位置 8 桁 ＋ 空白 2 ＋ 16進の欄 49 ＋ 縦棒2本 ＋ ascii
    let mut s = String::with_capacity(8 + 2 + 49 + 2 + chunk.len());

    // `{:08x}` と同じく、位置は 8 桁以上で書く。8 桁に収まらない場合は、桁を増やす。
    let mut digits = [b'0'; 16];
    let mut n = index * 16;
    let mut k = 0;
    while n > 0 {
        digits[k] = HEX[n & 0xf];
        n >>= 4;
        k += 1;
    }
    k = k.max(8);
    for i in (0..k).rev() {
        s.push(digits[i] as char);
    }

    s.push(' ');
    s.push(' ');
    let mut width = 0;
    for (j, b) in chunk.iter().enumerate() {
        if j == 8 {
            s.push(' ');
            width += 1;
        }
        s.push(HEX[(*b >> 4) as usize] as char);
        s.push(HEX[(*b & 0x0f) as usize] as char);
        s.push(' ');
        width += 3;
    }
    // 16バイトに足りない行は、`{:<49}` と同じく空白で 49 桁まで埋める。
    for _ in width..49 {
        s.push(' ');
    }

    s.push('|');
    for b in chunk {
        s.push(if b.is_ascii_graphic() || *b == b' ' { *b as char } else { '.' });
    }
    s.push('|');
    s
}

/// 16バイトずつ、`offset  hex bytes  |ascii|` の形の行にする。
fn hex_dump(bytes: &[u8]) -> Vec<String> {
    bytes.chunks(16).enumerate().map(|(i, chunk)| hex_dump_line(i, chunk)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `format!` で書いた16進の1行を返し、速い `hex_dump_line` と比べる基準にする。
    /// `hex_dump_line` を使わずに書くことで、`hex_dump_line` の誤りを検知できる。
    fn plainly(index: usize, chunk: &[u8]) -> String {
        let mut hex = String::new();
        for (j, b) in chunk.iter().enumerate() {
            if j == 8 {
                hex.push(' ');
            }
            hex.push_str(&format!("{:02x} ", b));
        }
        let ascii: String = chunk
            .iter()
            .map(|b| if b.is_ascii_graphic() || *b == b' ' { *b as char } else { '.' })
            .collect();
        format!("{:08x}  {:<49}|{}|", index * 16, hex, ascii)
    }

    #[test]
    fn the_fast_hex_line_says_exactly_what_the_plain_one_said() {
        // 0x00〜0xFF のバイトを使い、行の長さ（1〜16 バイト）と、
        // 8 桁に収まる位置と収まらない位置の両方を確かめる。
        let mut all: Vec<u8> = (0..=255u8).collect();
        all.extend((0..=255u8).rev());
        for n in [1usize, 2, 7, 8, 9, 15, 16] {
            for start in [0usize, 3, 100, 240] {
                let chunk = &all[start..start + n];
                for index in [0usize, 1, 15, 4095, 65535, 0x0fff_ffff, 0x1000_0000] {
                    assert_eq!(
                        hex_dump_line(index, chunk),
                        plainly(index, chunk),
                        "index={index} n={n} start={start}"
                    );
                }
            }
        }
    }

    /// 保存は行を書き戻すため、タブを展開せずに保持することを確かめる。
    #[test]
    fn text_is_split_into_lines_with_its_tabs_intact() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("a.txt");
        fs::write(&f, "one\n\ttwo\nthree\n").unwrap();
        let v = view_file(&f).unwrap();
        assert_eq!(v.kind, ViewKind::Text);
        assert_eq!(v.lines, vec!["one", "\ttwo", "three"]);
        assert!(!v.truncated);
        assert_eq!(v.encoding, TextEncoding::Utf8);
    }

    /// バイナリのファイルを、文字化けした文字ではなく16進で表示することを確かめる。
    #[test]
    fn binary_becomes_a_hex_dump() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("a.bin");
        fs::write(&f, b"\x7fELF\x02\x01\x01\x00\x00\x00\x00\x00").unwrap();
        let v = view_file(&f).unwrap();
        assert_eq!(v.kind, ViewKind::Binary);
        assert!(v.lines[0].starts_with("00000000  7f 45 4c 46"), "got {:?}", v.lines[0]);
        assert!(v.lines[0].contains("|.ELF"), "ascii column missing: {:?}", v.lines[0]);
    }

    #[test]
    fn a_huge_file_is_read_only_up_to_the_limit() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("big.log");
        let line = "x".repeat(999);
        let mut text = String::new();
        while (text.len() as u64) < VIEW_LIMIT + 4096 {
            text.push_str(&line);
            text.push('\n');
        }
        fs::write(&f, &text).unwrap();

        let v = view_file(&f).unwrap();
        assert!(v.truncated, "should say it stopped early");
        assert!(v.total_bytes > VIEW_LIMIT);
        let read: usize = v.lines.iter().map(|l| l.len() + 1).sum();
        assert!(read as u64 <= VIEW_LIMIT + 1024, "read {} bytes", read);
    }

    #[test]
    fn invalid_utf8_is_shown_rather_than_refused() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("latin.txt");
        // UTF-8 として誤っていても NUL が無ければ、テキストとして読むことを確かめる。
        fs::write(&f, b"caf\xe9 au lait\n").unwrap();
        let v = view_file(&f).unwrap();
        assert_eq!(v.kind, ViewKind::Text);
        assert!(v.lines[0].contains("caf"), "got {:?}", v.lines);
    }

    #[test]
    fn an_empty_file_views_as_nothing_rather_than_failing() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("empty");
        fs::write(&f, b"").unwrap();
        let v = view_file(&f).unwrap();
        assert!(v.lines.is_empty());
        assert_eq!(v.total_bytes, 0);
    }

    #[test]
    fn a_directory_is_refused() {
        let d = tempfile::tempdir().unwrap();
        assert!(view_file(d.path()).is_err());
    }

    /// Shift_JIS のファイルを、文字コードを選ばなくても正しく読めることと、選択で別の文字コードに切り替えられることを確かめる。
    #[test]
    fn shift_jis_auto_decodes_on_open() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("sjis.txt");
        // `日本語` を Shift_JIS で書いたバイト列である。
        let sjis = [0x93, 0xfa, 0x96, 0x7b, 0x8c, 0xea, b'\n'];
        fs::write(&f, sjis).unwrap();
        let mut v = view_file(&f).unwrap();
        assert_eq!(v.kind, ViewKind::Text);
        assert_eq!(v.lines[0], "日本語", "auto-detected as Shift_JIS");
        assert_eq!(v.encoding, TextEncoding::ShiftJis, "so saving writes SJIS back");
        // 文字コードの選択で、同じバイト列を別の文字コードで読み直せることを確かめる。
        v.redecode(TextEncoding::Utf8);
        assert_ne!(v.lines[0], "日本語", "an override still overrides");
    }

    #[test]
    fn encode_round_trips_each_encoding() {
        // ビューアの編集機能が、ファイルの元の文字コードで保存するために使う変換を確かめる。
        let text = "日本語 abc\n";
        for enc in TextEncoding::ALL {
            let bytes = enc.encode(text);
            assert_eq!(enc.decode(&bytes), text, "{:?} round-trips", enc);
        }
        // Shift_JIS と UTF-16 では、UTF-8 とバイト列が変わることを確かめる。
        assert_ne!(TextEncoding::ShiftJis.encode(text), text.as_bytes());
        assert_ne!(TextEncoding::Utf16Le.encode(text), text.as_bytes());
    }

    /// BOM の無い UTF-16LE は NUL を含むため16進で開き、UTF-16 を選ぶとテキストになることを確かめる。
    #[test]
    fn utf16_without_bom_is_hex_until_chosen() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("u16.txt");
        // UTF-16LE の "Hi" を BOM 無しで書く。
        fs::write(&f, [0x48, 0x00, 0x69, 0x00]).unwrap();
        let mut v = view_file(&f).unwrap();
        assert_eq!(v.kind, ViewKind::Binary, "NULs make it look binary");
        v.redecode(TextEncoding::Utf16Le);
        assert_eq!(v.kind, ViewKind::Text);
        assert_eq!(v.lines[0], "Hi");
    }

    /// UTF-16LE の BOM があれば、すぐにテキストとして読むことを確かめる。
    #[test]
    fn a_utf16_bom_is_read_as_text() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("bom.txt");
        fs::write(&f, [0xFF, 0xFE, 0x48, 0x00, 0x69, 0x00]).unwrap();
        let v = view_file(&f).unwrap();
        assert_eq!(v.kind, ViewKind::Text);
        assert_eq!(v.encoding, TextEncoding::Utf16Le);
        assert_eq!(v.lines[0], "Hi");
    }
}

#[cfg(test)]
mod cut_at_the_limit {
    use super::*;

    #[test]
    fn a_large_shift_jis_log_is_still_shift_jis() {
        let d = tempfile::tempdir().unwrap();
        for shift in 0..2usize {
            let p = d.path().join(format!("big{shift}.log"));
            let mut bytes = vec![b'x'; shift];
            let line = encoding_rs::SHIFT_JIS.encode("障害が発生しました\n").0.into_owned();
            while (bytes.len() as u64) <= VIEW_LIMIT + 100 {
                bytes.extend_from_slice(&line);
            }
            std::fs::write(&p, &bytes).unwrap();
            let v = view_file(&p).unwrap();
            assert!(v.truncated);
            assert_eq!(v.encoding, TextEncoding::ShiftJis, "shift {shift}");
            assert!(v.lines[1].contains("障害"), "{:?}", v.lines[1]);
        }
    }
}
