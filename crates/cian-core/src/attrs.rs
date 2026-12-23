//! ファイルの属性とチェックサムを扱う。チェックサムは少しずつ読んで計算し、途中で取り消せる。
//! チェックサムを取るファイルは大きい場合が多く、計算に時間がかかるためである。

use std::fs;
use std::io::Read;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

use anyhow::{Context, Result};

/// 計算するダイジェストの種類を表す。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HashKind {
    Md5,
    Sha256,
}

impl HashKind {
    pub fn label(self) -> &'static str {
        match self {
            HashKind::Md5 => "MD5",
            HashKind::Sha256 => "SHA-256",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_lowercase().replace('-', "").as_str() {
            "md5" => Some(HashKind::Md5),
            "sha256" | "sha2" | "" => Some(HashKind::Sha256),
            _ => None,
        }
    }
}

/// バイトを届いた順に渡し、最後に `finish` で16進の文字列を得るダイジェストである。
/// SFTP で読み直したリモートの中身のように、手元のファイルではないデータのハッシュも計算するためである。
pub struct Hasher {
    kind: HashKind,
    md5: md5::Md5,
    sha: sha2::Sha256,
}

impl Hasher {
    pub fn new(kind: HashKind) -> Self {
        use md5::Digest as _;
        Self { kind, md5: md5::Md5::new(), sha: sha2::Sha256::new() }
    }

    pub fn update(&mut self, bytes: &[u8]) {
        use md5::Digest as _;
        match self.kind {
            HashKind::Md5 => self.md5.update(bytes),
            HashKind::Sha256 => self.sha.update(bytes),
        }
    }

    pub fn finish(self) -> String {
        use md5::Digest as _;
        // `{:x}` を使わずに1バイトずつ書く。RustCrypto 0.11 のダイジェストは `LowerHex` を実装しないためである。
        let hex = |bytes: &[u8]| -> String {
            let mut out = String::with_capacity(bytes.len() * 2);
            for b in bytes {
                use std::fmt::Write as _;
                let _ = write!(out, "{b:02x}");
            }
            out
        };
        match self.kind {
            HashKind::Md5 => hex(&self.md5.finalize()),
            HashKind::Sha256 => hex(&self.sha.finalize()),
        }
    }
}

/// cian が最後まで読めないパスの種類を表す。名前付きパイプや `/dev/zero` を「ありません」と表示しないためである。
/// 名前の入力の誤りと、読み終わらないファイルとでは、利用者の対処が違う。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Special {
    /// パスに何も無い。
    Missing,
    /// ディレクトリである。存在するが、読むファイルではない。
    Directory,
    /// 名前付きパイプである。読むと、ほかのプログラムが書き込むまで待ち続ける。
    Fifo,
    /// デバイスである。`/dev/zero` はデータが尽きず、読み終わらない。
    Device,
    /// A socket.
    Socket,
    /// 上のどれにも当たらない、普通のファイルではないものである。
    Other,
}

/// パスが最後まで読める普通のファイルなら `None` を返す。シンボリックリンクは辿る。
/// `/dev/zero` へのリンクを普通のファイルとして読むと、メモリを際限なく使うためである。
pub fn special(path: &Path) -> Option<Special> {
    let md = match fs::metadata(path) {
        Ok(md) => md,
        Err(_) => return Some(Special::Missing),
    };
    if md.is_file() {
        return None;
    }
    if md.is_dir() {
        return Some(Special::Directory);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::FileTypeExt;
        let t = md.file_type();
        if t.is_fifo() {
            return Some(Special::Fifo);
        }
        if t.is_char_device() || t.is_block_device() {
            return Some(Special::Device);
        }
        if t.is_socket() {
            return Some(Special::Socket);
        }
    }
    Some(Special::Other)
}

/// ファイルを塊ごとに読んでハッシュを計算する。取り消された場合は `Ok(None)` を返す。
/// 普通のファイル以外は断る。名前付きパイプや `/dev/zero` を読むと、エンジンの要求の処理が止まり、ウィンドウ全体が待つためである。
pub fn hash_file(path: &Path, kind: HashKind, cancel: &AtomicBool) -> Result<Option<String>> {
    hash_file_watching(path, kind, cancel, &mut |_, _| {})
}

/// [`hash_file`] と同じ計算をし、`watch` に（読んだバイト数、ファイルのバイト数）を渡して進み具合を伝える。
/// ファイルが1つの場合、件数の進捗バーは「0 / 1」のまま動かず、止まったように見えるためである。
pub fn hash_file_watching(
    path: &Path,
    kind: HashKind,
    cancel: &AtomicBool,
    watch: &mut dyn FnMut(u64, u64),
) -> Result<Option<String>> {
    if let Some(what) = special(path) {
        anyhow::bail!("通常ファイルではありません（{what:?}）: {}", path.display());
    }
    let mut f = fs::File::open(path).with_context(|| format!("open {}", path.display()))?;
    // ファイルの大きさは進捗バーを描くためだけに使う。読む間にファイルが大きくなっても、エラーにしない。
    // 完了として報告するのは、実際にハッシュを計算したバイト数である。
    let total = f.metadata().map(|md| md.len()).unwrap_or(0);
    let mut buf = vec![0u8; 1024 * 1024];
    let mut hasher = Hasher::new(kind);
    let mut read = 0u64;
    watch(0, total);
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Ok(None);
        }
        let n = f.read(&mut buf).with_context(|| format!("read {}", path.display()))?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
        read += n as u64;
        watch(read, total.max(read));
    }
    Ok(Some(hasher.finish()))
}

/// ファイルの権限を、OS が使う形で持つ。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Attrs {
    /// Unix のファイルシステムの場合の、モードのビットである。
    pub mode: Option<u32>,
    /// ファイルが読み取り専用かを持つ。どの OS でも意味がある。
    pub readonly: bool,
    /// 所有者である。名前が分かる場合は名前を持つ。
    pub owner: Option<String>,
    /// 大きさ（バイト）である。ディレクトリでは `None` である。ディレクトリのバイト数は、配下のファイルの合計ではないためである。
    pub size: Option<u64>,
    /// ディレクトリなら true である。呼び出し側は大きさの代わりにフォルダと表示する。
    pub is_dir: bool,
}

impl Attrs {
    /// モードを `rwxr-xr-x` の形で返す。モードのビットが無い場合は、読み取り専用かどうかを返す。
    pub fn describe(&self) -> String {
        match self.mode {
            Some(m) => {
                let bit = |i: u32, c: char| if m & (1 << i) != 0 { c } else { '-' };
                format!(
                    "{}{}{}{}{}{}{}{}{}  ({:04o})",
                    bit(8, 'r'), bit(7, 'w'), bit(6, 'x'),
                    bit(5, 'r'), bit(4, 'w'), bit(3, 'x'),
                    bit(2, 'r'), bit(1, 'w'), bit(0, 'x'),
                    m & 0o7777
                )
            }
            None => {
                if self.readonly {
                    "read-only".to_string()
                } else {
                    "read/write".to_string()
                }
            }
        }
    }
}

pub fn read_attrs(path: &Path) -> Result<Attrs> {
    let meta = fs::metadata(path).with_context(|| format!("stat {}", path.display()))?;
    let readonly = meta.permissions().readonly();
    let is_dir = meta.is_dir();
    // ディレクトリのバイト数は省き、呼び出し側がフォルダと表示する。配下のファイルの合計ではないためである。
    let size = if is_dir { None } else { Some(meta.len()) };

    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        use std::os::unix::fs::PermissionsExt;
        let mode = meta.permissions().mode();
        // uid を名前に変えるには passwd のデータベースが要る。名前を推測せず、番号を表示する。
        let owner = Some(meta.uid().to_string());
        Ok(Attrs { mode: Some(mode), readonly, owner, size, is_dir })
    }
    #[cfg(not(unix))]
    {
        Ok(Attrs { mode: None, readonly, owner: None, size, is_dir })
    }
}

/// `chmod` の形のモードを設定する。8進数だけを受け付ける。
/// `u+x` のような記号の形を推測して解釈すると、利用者の意図と違う権限になる場合があるためである。
pub fn set_mode(path: &Path, spec: &str) -> Result<()> {
    let spec = spec.trim();
    let mode = u32::from_str_radix(spec, 8)
        .with_context(|| format!("not an octal mode: {:?} (try 644 or 755)", spec))?;
    if mode > 0o7777 {
        anyhow::bail!("モードの値が範囲外です: {:o}", mode);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(mode))
            .with_context(|| format!("chmod {} {}", spec, path.display()))?;
        Ok(())
    }
    #[cfg(not(unix))]
    {
        // Windows にはモードのビットが無く、近いのは読み取り専用の設定だけである。
        // 644 を読み取り専用と読み替えると、指定と違う結果になるため、断る。
        let _ = (mode, path);
        anyhow::bail!("Windows にモードビットはありません。代わりに `:readonly on|off` を使ってください")
    }
}

/// 読み取り専用の設定を付けるか外す。cian が動くどの OS でも意味がある属性である。
pub fn set_readonly(path: &Path, readonly: bool) -> Result<()> {
    let meta = fs::metadata(path).with_context(|| format!("stat {}", path.display()))?;
    let mut perms = meta.permissions();
    perms.set_readonly(readonly);
    fs::set_permissions(path, perms)
        .with_context(|| format!("set read-only on {}", path.display()))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hashes_match_known_values() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("x");
        fs::write(&f, b"abc").unwrap();
        let cancel = AtomicBool::new(false);

        assert_eq!(
            hash_file(&f, HashKind::Md5, &cancel).unwrap().unwrap(),
            "900150983cd24fb0d6963f7d28e17f72"
        );
        assert_eq!(
            hash_file(&f, HashKind::Sha256, &cancel).unwrap().unwrap(),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn hashing_says_how_far_through_the_file_it_is() {
        // 進捗バーは読んだバイト数を全体のバイト数で割る。ファイル数だけを報告すると、大きなファイルの間は 0% のままになる。
        // 進捗の計算の誤りを検知できるよう、報告された数そのものを確かめる。
        let dir = std::env::temp_dir().join(format!("cian-watch-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let f = dir.join("big.bin");
        // 塊3つ分より少し大きくし、報告が4回以上になるようにする。
        let size = 1024 * 1024 * 3 + 7;
        fs::write(&f, vec![3u8; size]).unwrap();
        let cancel = AtomicBool::new(false);
        let mut seen: Vec<(u64, u64)> = Vec::new();
        let sum = hash_file_watching(&f, HashKind::Sha256, &cancel, &mut |done, of| {
            seen.push((done, of))
        })
        .unwrap()
        .unwrap();
        assert_eq!(sum, hash_file(&f, HashKind::Sha256, &cancel).unwrap().unwrap());
        assert!(seen.len() > 3, "it speaks more than once: {}", seen.len());
        assert_eq!(seen.first().unwrap().0, 0, "it starts from nothing done");
        assert_eq!(seen.last().unwrap(), &(size as u64, size as u64), "and ends full");
        assert!(
            seen.windows(2).all(|w| w[0].0 <= w[1].0),
            "the count never goes backwards"
        );
        assert!(seen.iter().all(|(done, of)| done <= of), "nor past the end");
        fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn incremental_hasher_matches_hash_file_across_chunk_boundaries() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("data");
        // 読み込みの塊より長い中身を、半端な長さに分けて Hasher に渡しても、ファイル全体のハッシュと同じになることを確かめる。
        // 転送の検証が、リモートから読んだデータのハッシュを計算するときに使う。
        let bytes: Vec<u8> = (0..100_000u32).map(|i| (i % 251) as u8).collect();
        fs::write(&f, &bytes).unwrap();
        let cancel = AtomicBool::new(false);

        for kind in [HashKind::Md5, HashKind::Sha256] {
            let whole = hash_file(&f, kind, &cancel).unwrap().unwrap();
            let mut h = Hasher::new(kind);
            for chunk in bytes.chunks(7777) {
                h.update(chunk);
            }
            assert_eq!(h.finish(), whole, "{:?} streamed != whole-file", kind);
        }
    }

    /// チェックサムを取るファイルは大きいため、最後まで読まずに取り消せることを確かめる。
    #[test]
    fn hashing_can_be_cancelled() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("big");
        fs::write(&f, vec![0u8; 4 * 1024 * 1024]).unwrap();
        let cancel = AtomicBool::new(true);
        assert!(hash_file(&f, HashKind::Sha256, &cancel).unwrap().is_none());
    }

    /// 名前付きパイプと `/dev/zero` を「ありません」と断らないことを確かめる。
    /// 「ありません」と表示すると、利用者は存在するファイルを探しにいくことになる。
    #[test]
    fn what_is_not_an_ordinary_file_says_what_it_is() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("plain");
        fs::write(&f, b"x").unwrap();
        assert_eq!(special(&f), None, "読める");
        assert_eq!(special(d.path()), Some(Special::Directory));
        assert_eq!(special(&d.path().join("nope")), Some(Special::Missing));
        #[cfg(unix)]
        {
            assert_eq!(special(Path::new("/dev/null")), Some(Special::Device));
            let fifo = d.path().join("pipe");
            let made = std::process::Command::new("mkfifo").arg(&fifo).status();
            if made.map(|s| s.success()).unwrap_or(false) {
                assert_eq!(special(&fifo), Some(Special::Fifo));
            }
        }
    }

    /// 読み終わらないものは、読み始める前に断ることを確かめる。
    /// エンジンは要求を1つずつ処理するため、終わらない処理があると、ウィンドウの表示が更新されなくなる。
    #[cfg(unix)]
    #[test]
    fn hashing_refuses_what_never_ends() {
        let d = tempfile::tempdir().unwrap();
        let fifo = d.path().join("pipe");
        let made = std::process::Command::new("mkfifo").arg(&fifo).status();
        if !made.map(|s| s.success()).unwrap_or(false) {
            return; // mkfifo が無い環境では測れない
        }
        let cancel = AtomicBool::new(false);
        // `hash_file` が返ること自体を確かめる。処理が止まる場合は、試験が終わらない。
        assert!(hash_file(&fifo, HashKind::Sha256, &cancel).is_err());
        assert!(hash_file(Path::new("/dev/zero"), HashKind::Sha256, &cancel).is_err());
    }

    #[test]
    fn hash_kind_parses_the_spellings_people_type() {
        assert_eq!(HashKind::parse("md5"), Some(HashKind::Md5));
        assert_eq!(HashKind::parse("MD-5"), Some(HashKind::Md5));
        assert_eq!(HashKind::parse("sha256"), Some(HashKind::Sha256));
        assert_eq!(HashKind::parse("SHA-256"), Some(HashKind::Sha256));
        // 種類を指定しない `:hash` は、既定の SHA-256 を使う。
        assert_eq!(HashKind::parse(""), Some(HashKind::Sha256));
        assert_eq!(HashKind::parse("crc32"), None);
    }

    #[test]
    fn reading_attributes_reports_something_useful_on_every_platform() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("x");
        fs::write(&f, b"hi").unwrap();
        let a = read_attrs(&f).unwrap();
        assert!(!a.readonly);
        let shown = a.describe();
        assert!(!shown.is_empty());
        #[cfg(unix)]
        assert!(shown.contains('r'), "expected an rwx rendering, got {:?}", shown);
    }

    #[test]
    fn read_only_can_be_set_and_cleared() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("x");
        fs::write(&f, b"hi").unwrap();

        set_readonly(&f, true).unwrap();
        assert!(read_attrs(&f).unwrap().readonly);
        set_readonly(&f, false).unwrap();
        assert!(!read_attrs(&f).unwrap().readonly);
    }

    #[cfg(unix)]
    #[test]
    fn a_mode_is_applied_and_a_bad_one_refused() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("x");
        fs::write(&f, b"hi").unwrap();

        set_mode(&f, "600").unwrap();
        assert_eq!(read_attrs(&f).unwrap().mode.unwrap() & 0o777, 0o600);
        assert_eq!(read_attrs(&f).unwrap().describe().split_whitespace().next().unwrap(), "rw-------");

        // `u+x` のような記号の形は、推測せずに断る。
        assert!(set_mode(&f, "u+x").is_err());
        assert!(set_mode(&f, "999").is_err(), "9 is not an octal digit");
        // 失敗の後も、モードは変わっていない。
        assert_eq!(read_attrs(&f).unwrap().mode.unwrap() & 0o777, 0o600);
    }
}
