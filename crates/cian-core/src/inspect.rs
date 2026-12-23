//! ファイルの情報を調べるコマンド（`df`・`wc`・`file`・`head`・`tail`）の処理をまとめる。
//! `head` と `tail` は、巨大なファイルでもすぐ結果を返せるよう、読む量に上限を置く。

use std::fs;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use anyhow::{Context, Result};

/// パスを含むファイルシステムの空き容量と全体の容量を持つ。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DiskSpace {
    pub total: u64,
    /// いまの利用者が実際に使える容量である。root 用に予約された領域は除く。
    pub available: u64,
}

impl DiskSpace {
    pub fn used(&self) -> u64 {
        self.total.saturating_sub(self.available)
    }

    /// 使用率を `df` と同じ百分率で返す。ほぼ満杯のディスクが 99% と表示されないように切り上げる。
    pub fn percent_used(&self) -> u64 {
        if self.total == 0 {
            return 0;
        }
        (self.used() as u128 * 100).div_ceil(self.total as u128) as u64
    }
}

/// `df` が大きさを表示する単位である。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unit {
    /// `-h` の表示である。大きさに合う単位（K・M・G など）を選ぶ。
    Human,
    /// `-k`, `-m`, `-g`: fixed unit.
    Kib,
    Mib,
    Gib,
    /// Raw bytes.
    Bytes,
}

impl Unit {
    /// `df` に渡されたオプションを読む。オプションが無い場合は `-h` として扱う。
    pub fn parse(flag: &str) -> Option<Self> {
        match flag.trim().trim_start_matches('-') {
            "h" | "" => Some(Unit::Human),
            "k" => Some(Unit::Kib),
            "m" => Some(Unit::Mib),
            "g" => Some(Unit::Gib),
            "b" => Some(Unit::Bytes),
            _ => None,
        }
    }

    pub fn format(self, bytes: u64) -> String {
        match self {
            Unit::Human => crate::human_size(bytes),
            Unit::Kib => format!("{}K", bytes / 1024),
            Unit::Mib => format!("{}M", bytes / (1024 * 1024)),
            Unit::Gib => format!("{}G", bytes / (1024 * 1024 * 1024)),
            Unit::Bytes => bytes.to_string(),
        }
    }
}

/// `path` を含むファイルシステムの容量を返す。
pub fn disk_space(path: &Path) -> Result<DiskSpace> {
    let total = fs4::total_space(path).with_context(|| format!("df {}", path.display()))?;
    let available =
        fs4::available_space(path).with_context(|| format!("df {}", path.display()))?;
    Ok(DiskSpace { total, available })
}

/// `wc` と同じ数え方の、行数・単語数・バイト数を持つ。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Counts {
    pub lines: usize,
    pub words: usize,
    pub bytes: u64,
}

/// ファイルの行数・単語数・バイト数を数える。行数は `wc -l` と同じく改行の数で数える。
/// 末尾に改行の無いファイルは見た目より1行少なくなるが、`wc` と比べるスクリプトと結果を揃えるためである。
pub fn count(path: &Path) -> Result<Counts> {
    let meta = fs::metadata(path).with_context(|| format!("stat {}", path.display()))?;
    if meta.is_dir() {
        anyhow::bail!("{} is a directory", path.display());
    }
    let bytes = meta.len();
    let data = fs::read(path).with_context(|| format!("read {}", path.display()))?;
    let lines = data.iter().filter(|&&b| b == b'\n').count();
    // 単語は空白以外の文字の並びとして、不正なバイトを置き換えた UTF-8 で数える。
    // バイナリのファイルでも、エラーにせずに数を返すためである（単語数に意味は無い）。
    let words = String::from_utf8_lossy(&data).split_whitespace().count();
    Ok(Counts { lines, words, bytes })
}

/// ファイルが何かを、`file(1)` のように短い文で返す。
pub fn classify(path: &Path) -> Result<String> {
    let meta =
        fs::symlink_metadata(path).with_context(|| format!("stat {}", path.display()))?;
    if meta.file_type().is_symlink() {
        let target = fs::read_link(path).ok();
        return Ok(match target {
            Some(t) => format!("symbolic link to {}", t.display()),
            None => "symbolic link".to_string(),
        });
    }
    if meta.is_dir() {
        return Ok("directory".to_string());
    }
    if meta.len() == 0 {
        return Ok("empty".to_string());
    }

    // 先頭の 512 バイトを読み、マジックナンバーとテキストかバイナリかを見分ける。
    let mut f = fs::File::open(path).with_context(|| format!("open {}", path.display()))?;
    let mut head = [0u8; 512];
    let n = f.read(&mut head).with_context(|| format!("read {}", path.display()))?;
    let head = &head[..n];

    if let Some(magic) = magic(head) {
        return Ok(magic.to_string());
    }
    if head.contains(&0) {
        return Ok("binary data".to_string());
    }
    // NUL を含まないため、テキストとして扱う。Unix では実行権限も書き添える。
    // 実行できるスクリプトかどうかを、利用者が判断できるようにするためである。
    let ascii = std::str::from_utf8(head).is_ok();
    let kind = if head.starts_with(b"#!") {
        "script text"
    } else if ascii {
        "text"
    } else {
        "text (non-UTF-8)"
    };
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if meta.permissions().mode() & 0o111 != 0 {
            return Ok(format!("{}, executable", kind));
        }
    }
    Ok(kind.to_string())
}

/// よく使う形式を、先頭のバイトで見分ける。
fn magic(head: &[u8]) -> Option<&'static str> {
    let starts = |sig: &[u8]| head.starts_with(sig);
    Some(match head {
        _ if starts(b"\x7fELF") => "ELF executable",
        _ if starts(b"MZ") => "PE/DOS executable",
        _ if starts(b"\x89PNG\r\n\x1a\n") => "PNG image",
        _ if starts(b"\xff\xd8\xff") => "JPEG image",
        _ if starts(b"GIF87a") || starts(b"GIF89a") => "GIF image",
        _ if starts(b"PK\x03\x04") || starts(b"PK\x05\x06") => "zip archive",
        _ if starts(b"%PDF-") => "PDF document",
        _ if starts(b"\x1f\x8b") => "gzip compressed data",
        _ if starts(b"BZh") => "bzip2 compressed data",
        _ if starts(b"\xfd7zXZ\x00") => "xz compressed data",
        _ if starts(b"7z\xbc\xaf\x27\x1c") => "7-zip archive",
        _ if starts(b"Rar!\x1a\x07") => "RAR archive",
        _ if head.len() >= 12 && &head[..4] == b"RIFF" && &head[8..12] == b"WAVE" => "WAV audio",
        _ if head.len() >= 12 && &head[..4] == b"RIFF" && &head[8..12] == b"AVI " => "AVI video",
        _ if head.len() >= 12 && &head[4..8] == b"ftyp" => "MP4/MOV media",
        _ if starts(b"ID3") || starts(b"\xff\xfb") => "MP3 audio",
        _ if starts(b"\xca\xfe\xba\xbe") => "Java class",
        _ => return None,
    })
}

/// ファイルのどちらの端を読むかを表す。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum End {
    Head,
    Tail,
}

/// `head`/`tail` が末尾から読む量の上限である。数 GB のログでもすぐ答え、普段使う行数（`-n`）なら収まる大きさにしている。
const TAIL_WINDOW: u64 = 1024 * 1024;

/// ファイルの先頭か末尾の `n` 行を返す。`tail` はファイルの末尾近くへ移動して読むため、巨大なログでも速い。
/// 末尾の `n` 行が読む範囲に収まらない場合は、収まった分だけを返す。
pub fn peek(path: &Path, end: End, n: usize) -> Result<Vec<String>> {
    // 通常のファイル以外は読まずに断る。名前付きパイプでは、`File::open` が書く側を待って返らないためである。
    // 呼び出し側が確かめ忘れた場合に備え、`hash_file` と同じく `peek` でも確かめる。
    if let Some(what) = crate::attrs::special(path) {
        anyhow::bail!("通常ファイルではありません（{what:?}）: {}", path.display());
    }
    let meta = fs::metadata(path).with_context(|| format!("stat {}", path.display()))?;
    if meta.is_dir() {
        anyhow::bail!("{} is a directory", path.display());
    }
    match end {
        End::Head => {
            let mut f = fs::File::open(path).with_context(|| format!("open {}", path.display()))?;
            // 先頭の n 行には、上限までの1回の読み込みで足りる。
            let mut buf = vec![0u8; TAIL_WINDOW as usize];
            let read = f.read(&mut buf).with_context(|| format!("read {}", path.display()))?;
            let text = String::from_utf8_lossy(&buf[..read]);
            Ok(text.lines().take(n).map(|l| l.to_string()).collect())
        }
        End::Tail => {
            let len = meta.len();
            let from = len.saturating_sub(TAIL_WINDOW);
            let mut f = fs::File::open(path).with_context(|| format!("open {}", path.display()))?;
            f.seek(SeekFrom::Start(from)).with_context(|| format!("seek {}", path.display()))?;
            let mut buf = Vec::new();
            f.read_to_end(&mut buf).with_context(|| format!("read {}", path.display()))?;
            let text = String::from_utf8_lossy(&buf);
            let mut lines: Vec<&str> = text.lines().collect();
            // 読む範囲がファイルの途中から始まった場合は、最初の行が行の途中から始まるため削除する。
            if from > 0 && lines.len() > 1 {
                lines.remove(0);
            }
            let start = lines.len().saturating_sub(n);
            Ok(lines[start..].iter().map(|l| l.to_string()).collect())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn disk_space_reports_a_plausible_total() {
        let d = tempfile::tempdir().unwrap();
        let s = disk_space(d.path()).unwrap();
        assert!(s.total > 0);
        assert!(s.available <= s.total);
        assert!(s.percent_used() <= 100);
    }

    #[test]
    fn units_parse_and_format() {
        assert_eq!(Unit::parse("-h"), Some(Unit::Human));
        assert_eq!(Unit::parse("-m"), Some(Unit::Mib));
        assert_eq!(Unit::parse("g"), Some(Unit::Gib));
        assert_eq!(Unit::parse(""), Some(Unit::Human));
        assert_eq!(Unit::parse("-x"), None);
        assert_eq!(Unit::Mib.format(3 * 1024 * 1024), "3M");
        assert_eq!(Unit::Kib.format(2048), "2K");
        assert_eq!(Unit::Bytes.format(500), "500");
    }

    /// 満杯に近いディスクの使用率が、切り捨てで少なく表示されないことを確かめる。
    #[test]
    fn percent_used_rounds_up() {
        let s = DiskSpace { total: 1000, available: 1 };
        assert_eq!(s.used(), 999);
        assert_eq!(s.percent_used(), 100);
        let s = DiskSpace { total: 1000, available: 995 };
        assert_eq!(s.percent_used(), 1, "5/1000 rounds up to 1, not down to 0");
    }

    #[test]
    fn wc_matches_the_coreutil_convention() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("a.txt");
        // 改行が4つあるため、wc -l と同じく 4 になることを確かめる。
        fs::write(&f, "one two\nthree\n\nfour and five\n").unwrap();
        let c = count(&f).unwrap();
        assert_eq!(c.lines, 4);
        assert_eq!(c.words, 6);
        assert_eq!(c.bytes, "one two\nthree\n\nfour and five\n".len() as u64);
    }

    #[test]
    fn wc_on_a_file_without_a_final_newline() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("a.txt");
        fs::write(&f, "no newline here").unwrap();
        let c = count(&f).unwrap();
        assert_eq!(c.lines, 0, "wc -l counts newlines, and there are none");
        assert_eq!(c.words, 3);
    }

    #[test]
    fn classify_names_common_things() {
        let d = tempfile::tempdir().unwrap();
        let dir = d.path().join("sub");
        fs::create_dir(&dir).unwrap();
        assert_eq!(classify(&dir).unwrap(), "directory");

        let empty = d.path().join("empty");
        fs::write(&empty, b"").unwrap();
        assert_eq!(classify(&empty).unwrap(), "empty");

        let png = d.path().join("x.png");
        fs::write(&png, b"\x89PNG\r\n\x1a\nrest of the file").unwrap();
        assert_eq!(classify(&png).unwrap(), "PNG image");

        let zip = d.path().join("x.zip");
        fs::write(&zip, b"PK\x03\x04and more").unwrap();
        assert_eq!(classify(&zip).unwrap(), "zip archive");

        let txt = d.path().join("x.txt");
        fs::write(&txt, b"just some words\n").unwrap();
        assert_eq!(classify(&txt).unwrap(), "text");

        let sh = d.path().join("run");
        fs::write(&sh, b"#!/bin/sh\necho hi\n").unwrap();
        assert!(classify(&sh).unwrap().starts_with("script text"));

        let bin = d.path().join("x.bin");
        fs::write(&bin, b"text\x00\x01\x02more").unwrap();
        assert_eq!(classify(&bin).unwrap(), "binary data");
    }

    #[cfg(unix)]
    #[test]
    fn classify_notes_the_executable_bit() {
        use std::os::unix::fs::PermissionsExt;
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("prog");
        fs::write(&f, b"plain text content\n").unwrap();
        fs::set_permissions(&f, fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(classify(&f).unwrap(), "text, executable");
    }

    #[test]
    fn head_and_tail_take_the_right_ends() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("a.txt");
        let text: String = (1..=100).map(|i| format!("line {}\n", i)).collect();
        fs::write(&f, &text).unwrap();

        let h = peek(&f, End::Head, 3).unwrap();
        assert_eq!(h, vec!["line 1", "line 2", "line 3"]);

        let t = peek(&f, End::Tail, 3).unwrap();
        assert_eq!(t, vec!["line 98", "line 99", "line 100"]);
    }

    #[test]
    fn asking_for_more_lines_than_exist_returns_them_all() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("a.txt");
        fs::write(&f, "only\ntwo\n").unwrap();
        assert_eq!(peek(&f, End::Head, 10).unwrap(), vec!["only", "two"]);
        assert_eq!(peek(&f, End::Tail, 10).unwrap(), vec!["only", "two"]);
    }

    /// 読む範囲より大きなファイルの末尾でも、行の切れ端ではなく本当の最後の行を返すことを確かめる。
    #[test]
    fn tail_of_a_large_file_reads_only_the_end() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("big.log");
        let line = "x".repeat(200);
        let mut text = String::new();
        let mut i = 0;
        while (text.len() as u64) < TAIL_WINDOW + 4096 {
            text.push_str(&format!("{} {}\n", i, line));
            i += 1;
        }
        fs::write(&f, &text).unwrap();
        let last = format!("{} {}", i - 1, line);
        let t = peek(&f, End::Tail, 2).unwrap();
        assert_eq!(t.len(), 2);
        assert_eq!(t[1], last, "the actual final line");
        // 先頭に行の切れ端が混ざらないことを確かめる。
        assert!(t[0].contains(&line), "a whole line, not a fragment");
    }
}

#[cfg(test)]
mod peek_refuses {
    use super::*;

    /// 名前付きパイプの `head` が、`File::open` で待ち続けずに断ることを確かめる。
    /// 判定が無くなった場合、試験は失敗せず、終わらなくなる。
    #[test]
    fn peeking_refuses_what_never_opens() {
        if cfg!(windows) {
            return; // Windows には名前付きパイプのファイルも `/dev/zero` も無い
        }
        assert!(peek(Path::new("/dev/zero"), End::Head, 5).is_err());

        let dir = std::env::temp_dir().join(format!("cian-peek-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let fifo = dir.join("pipe");
        let made = std::process::Command::new("mkfifo").arg(&fifo).status();
        assert!(made.is_ok_and(|s| s.success()), "mkfifo で名前付きパイプを作れない");
        for end in [End::Head, End::Tail] {
            let e = peek(&fifo, end, 5).unwrap_err().to_string();
            assert!(e.contains("Fifo"), "it says what it is: {e}");
        }
        fs::remove_dir_all(&dir).ok();
    }
}
