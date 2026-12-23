//! 書庫の中を一覧し、取り出し、書き換える。ペインで、書庫をディレクトリと同じ操作で開けるようにするためである。
//! 扱う形式は zip と tar（tar.gz）だけで、[`kind`] が開ける形式を決める。

use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;

use anyhow::{Context, Result};

use crate::ops::OpReport;
use crate::progress::{Ctl, Progress};

/// 書庫の1つのメンバーを表す。
#[derive(Debug, Clone)]
pub struct Member {
    /// 書庫の中のパスである。
    pub name: String,
    pub is_dir: bool,
    /// 取り出した後の大きさである。
    pub size: u64,
    pub compressed: u64,
}

/// cian が中を見られる書庫の形式を表す。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Zip,
    Tar,
    TarGz,
}

/// 名前で形式を分ける。`Path::extension` は末尾の `.gz` しか見ないため、`.tar.gz` と `.tgz` はファイル名の全体で判定する。
pub fn kind(path: &Path) -> Option<Kind> {
    let name = path.file_name()?.to_str()?.to_lowercase();
    if name.ends_with(".tar.gz") || name.ends_with(".tgz") {
        return Some(Kind::TarGz);
    }
    if name.ends_with(".tar") {
        return Some(Kind::Tar);
    }
    match path.extension().and_then(|e| e.to_str()).map(|e| e.to_lowercase()).as_deref() {
        Some("zip") | Some("jar") | Some("xpi") | Some("whl") | Some("epub") => Some(Kind::Zip),
        _ => None,
    }
}

/// 一覧のアイコンと色が書庫として扱う拡張子である。開けない形式を並べると、利用者が開けると誤解する。
/// `.tar.gz` は [`is_archive`] が名前で判定する。ウィンドウ版の `ARCHIVE_EXTS` と違う場合は、試験が失敗する。
pub const ICON_EXTS: &[&str] = &["zip", "jar", "xpi", "whl", "epub", "tar", "tgz"];

/// cian が中を見られるファイルかを、拡張子で判定する。キーの動作を、ファイルを開く前に決めるためである。
/// 判定を誤っても、ビューアで開くだけで済む。
pub fn is_archive(path: &Path) -> bool {
    kind(path).is_some()
}

/// `path` が、暗号化したメンバーを1つ以上持つ zip かを返す。呼び出し側が、取り出す前にパスワードを訊くためである。
/// tar には暗号化の仕組みが無い。
pub fn zip_needs_password(path: &Path) -> bool {
    if kind(path) != Some(Kind::Zip) {
        return false;
    }
    let Ok(f) = fs::File::open(path) else { return false };
    let Ok(mut zip) = zip::ZipArchive::new(f) else { return false };
    (0..zip.len()).any(|i| zip.by_index_raw(i).map(|e| e.encrypted() && !e.is_dir()).unwrap_or(false))
}

/// tar を読む Reader を返す。`gz` の場合は gzip を展開しながら読む。
fn tar_reader(path: &Path, gz: bool) -> Result<Box<dyn Read>> {
    let f = fs::File::open(path).with_context(|| format!("open {}", path.display()))?;
    Ok(if gz {
        Box::new(flate2::read::GzDecoder::new(f))
    } else {
        Box::new(f)
    })
}

/// 書庫の中身を一覧にする。
pub fn list(path: &Path) -> Result<Vec<Member>> {
    match kind(path) {
        Some(Kind::Tar) => list_tar(tar_reader(path, false)?),
        Some(Kind::TarGz) => list_tar(tar_reader(path, true)?),
        // zip と、分からない形式は zip として試す。
        _ => list_zip(path),
    }
}

fn list_zip(path: &Path) -> Result<Vec<Member>> {
    let f = fs::File::open(path).with_context(|| format!("open {}", path.display()))?;
    // 一覧はメンバーごとにローカルヘッダーを読み、1つにつき seek と read の2回のシステムコールを使う。
    // メモリに置ける大きさの zip は1回で読んでメモリから一覧にし、大きい zip はディスクから読む。
    const IN_MEMORY: u64 = 64 << 20;
    if f.metadata().map(|m| m.len() <= IN_MEMORY).unwrap_or(false) {
        let mut bytes = Vec::new();
        std::io::Read::read_to_end(&mut &f, &mut bytes).with_context(|| format!("read {}", path.display()))?;
        return list_zip_from(path, std::io::Cursor::new(bytes));
    }
    list_zip_from(path, f)
}

fn list_zip_from<R: std::io::Read + std::io::Seek>(path: &Path, f: R) -> Result<Vec<Member>> {
    let mut zip = zip::ZipArchive::new(f)
        .with_context(|| format!("not a readable zip: {}", path.display()))?;
    let mut out = Vec::with_capacity(zip.len());
    for i in 0..zip.len() {
        // `by_index_raw` は復号せずにメタデータを読む。名前と大きさは中央ディレクトリにあるため、パスワード付きの zip も一覧にできる。
        let e = zip.by_index_raw(i).with_context(|| format!("entry {} of {}", i, path.display()))?;
        out.push(Member {
            name: member_name(e.name(), e.name_raw()),
            is_dir: e.is_dir(),
            size: e.size(),
            compressed: e.compressed_size(),
        });
    }
    // 書庫のメンバーは書かれた順に並ぶ。一覧は、利用者が予想できる名前の順に並べる。
    out.sort_by_cached_key(|m| m.name.to_lowercase()); // 比較ごとではなく、メンバーごとに1回だけ小文字にする
    Ok(out)
}

fn list_tar(reader: Box<dyn Read>) -> Result<Vec<Member>> {
    let mut ar = tar::Archive::new(reader);
    let mut out = Vec::new();
    for entry in ar.entries().context("read tar")? {
        let entry = entry.context("tar entry")?;
        let header = entry.header();
        let is_dir = header.entry_type().is_dir();
        let size = header.size().unwrap_or(0);
        let name = entry.path().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
        if name.is_empty() {
            continue;
        }
        // tar にはメンバーごとの圧縮後の大きさが無いため、格納した大きさを表示する。
        out.push(Member { name, is_dir, size, compressed: size });
    }
    out.sort_by_cached_key(|m| m.name.to_lowercase()); // 比較ごとではなく、メンバーごとに1回だけ小文字にする
    Ok(out)
}

/// メンバーの名前を `dest` の下のパスに変える。取り出し先の外へ出る名前は `None` を返して断る。
/// zip は `../../etc/passwd` や絶対パスを、メンバーの名前に持てるためである。
fn safe_join(dest: &Path, name: &str) -> Option<PathBuf> {
    let mut out = dest.to_path_buf();
    for part in name.split(['/', '\\']) {
        match part {
            "" | "." => continue,
            ".." => return None,
            p => {
                // Windows のドライブ文字や先頭の `/` があると、連結したパスが絶対パスになり、`dest` が失われる。
                if p.contains(':') {
                    return None;
                }
                out.push(p);
            }
        }
    }
    if out.starts_with(dest) {
        Some(out)
    } else {
        None
    }
}

/// `members`（空ならすべて）を `dest` に取り出す。`password` は暗号化した zip のメンバーに使い、tar では使わない。
/// `strip` は書く前に削るメンバーのパスの先頭で、`strip = "a/b/"` なら `a/b/c.txt` を `dest/c.txt` に書く。
pub fn extract(
    archive: &Path,
    members: &[String],
    dest: &Path,
    password: Option<&str>,
    strip: &str,
    ctl: &mut Ctl,
) -> OpReport {
    match kind(archive) {
        Some(Kind::Tar) => extract_tar(archive, false, members, dest, strip, ctl),
        Some(Kind::TarGz) => extract_tar(archive, true, members, dest, strip, ctl),
        _ => extract_zip(archive, members, dest, password, strip, ctl),
    }
}

/// シンボリックリンクを作る。OS ごとの違いは `link_to` だけにある。
/// Windows の `symlink_file` は開発者モードか管理者でないと失敗するため、失敗を文字にして返し、呼ぶ側が報告に載せる。
fn link_to(to: &Path, at: &Path) -> Result<(), String> {
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(to, at).map_err(|e| e.to_string())
    }
    #[cfg(windows)]
    {
        std::os::windows::fs::symlink_file(to, at).map_err(|e| e.to_string())
    }
}

/// tar の中のシンボリックリンク（`symlink` が false ならハードリンク）を、展開先の `target` に作る。
/// 行き先が展開先の外を指すリンクは作らない。後ろのメンバーがリンクを通って外へ書けるためである。
fn make_link<R: Read>(
    e: &tar::Entry<R>,
    symlink: bool,
    name: &str,
    target: &Path,
    dest: &Path,
    report: &mut OpReport,
) {
    let to = e.link_name().ok().flatten().map(|l| l.to_path_buf());
    let Some(to) = to else {
        report.note_error(format!("{}: リンクの行き先が読めません", name));
        return;
    };
    if to.is_absolute() || to.components().any(|c| c == std::path::Component::ParentDir) {
        report.note_error(format!(
            "{}: 展開しません（リンクの行き先 {} が展開先の外を指しています）",
            name,
            to.display()
        ));
        return;
    }
    if let Some(parent) = target.parent() {
        if let Err(err) = fs::create_dir_all(parent) {
            report.note_error(format!("{}: {}", name, err));
            return;
        }
    }
    // 同じ名前のファイルがあると `symlink` は失敗するため、先に消す。
    // tar は同じパスを2回含む場合があり、後のメンバーを優先するためである。
    let _ = fs::remove_file(target);
    let made = if symlink {
        link_to(&to, target)
    } else {
        // ハードリンクの行き先は、同じ書庫の中で先に展開したファイルである。
        fs::hard_link(dest.join(&to), target).map_err(|e| e.to_string())
    };
    match made {
        Ok(()) => report.ok += 1,
        // Windows では開発者モードか管理者でないと symlink を作れないため、作れなかったことを報告する。
        Err(why) => report.note_error(format!("{}: リンクを作れません（{}）", name, why)),
    }
}

/// tar（`gz` なら展開しながら）を順に読み、指定したメンバーを書き出す。tar は先頭から順にしか読めないため、書庫全体を読む。
fn extract_tar(
    archive: &Path,
    gz: bool,
    members: &[String],
    dest: &Path,
    strip: &str,
    ctl: &mut Ctl,
) -> OpReport {
    let mut report = OpReport::default();
    let wants = |name: &str| members.is_empty() || members.iter().any(|m| m == name);

    // 先に一覧を読み、進捗バーの分母にする件数と大きさを求める。.gz は、展開を2回行うことになる。
    let (files_total, bytes_total) = match tar_reader(archive, gz).and_then(list_tar) {
        Ok(list) => (
            list.iter().filter(|m| !m.is_dir && wants(&m.name)).count(),
            list.iter().filter(|m| !m.is_dir && wants(&m.name)).map(|m| m.size).sum(),
        ),
        Err(e) => {
            report.note_error(format!("{}: {}", archive.display(), e));
            return report;
        }
    };
    let mut p = Progress { files_total, bytes_total, ..Default::default() };

    let reader = match tar_reader(archive, gz) {
        Ok(r) => r,
        Err(e) => {
            report.note_error(format!("{}: {}", archive.display(), e));
            return report;
        }
    };
    let mut ar = tar::Archive::new(reader);
    let entries = match ar.entries() {
        Ok(e) => e,
        Err(e) => {
            report.note_error(format!("{}: {}", archive.display(), e));
            return report;
        }
    };
    for entry in entries {
        if ctl.cancel.load(Ordering::Relaxed) {
            break;
        }
        let mut e = match entry {
            Ok(e) => e,
            Err(err) => {
                report.note_error(format!("tar entry: {}", err));
                continue;
            }
        };
        let name = e.path().map(|pp| pp.to_string_lossy().into_owned()).unwrap_or_default();
        if name.is_empty() || !wants(&name) {
            continue;
        }
        let rel = name.strip_prefix(strip).unwrap_or(&name);
        let Some(target) = safe_join(dest, rel) else {
            report.note_error(format!("{}: refused, escapes the destination", name));
            continue;
        };
        if e.header().entry_type().is_dir() {
            if let Err(err) = fs::create_dir_all(&target) {
                report.note_error(format!("{}: {}", name, err));
            }
            continue;
        }
        // リンクは中身の無いエントリのため、空のファイルではなくリンクとして作る。行き先が展開先の外のリンクは作らない。
        // 後ろのエントリがリンクを通って外へ書けるためである（`File::create` はリンクを辿る）。
        let kind = e.header().entry_type();
        if kind.is_symlink() || kind.is_hard_link() {
            make_link(&e, kind.is_symlink(), &name, &target, dest, &mut report);
            continue;
        }
        p.current = name.clone();
        (ctl.on_progress)(&p);
        match write_member(&mut e, &target, &name, ctl, &mut p, &mut report) {
            Wrote::Done => report.ok += 1,
            Wrote::Failed => {}
            Wrote::Cancelled => return report,
        }
        p.files_done += 1;
    }
    report
}

/// 書庫の1つのメンバーを書き出した結果である。
enum Wrote {
    Done,
    Failed,
    Cancelled,
}

/// 展開で、書庫の1つのメンバーを `target` へ 256KB ずつ書き出し、進捗を送る。
/// 大きなメンバーの途中でも、進捗の表示を更新し、取り消しを受け付けるためである。取り消された場合は書きかけのファイルを消す。
fn write_member(
    e: &mut impl Read,
    target: &Path,
    name: &str,
    ctl: &mut Ctl,
    p: &mut Progress,
    report: &mut OpReport,
) -> Wrote {
    use std::io::Write as _;
    if let Some(parent) = target.parent() {
        if let Err(err) = fs::create_dir_all(parent) {
            report.note_error(format!("{}: {}", name, err));
            return Wrote::Failed;
        }
    }
    let mut out = match fs::File::create(target) {
        Ok(f) => f,
        Err(err) => {
            report.note_error(format!("{}: {}", name, err));
            return Wrote::Failed;
        }
    };
    let mut buf = vec![0u8; 256 * 1024];
    loop {
        if ctl.cancel.load(Ordering::Relaxed) {
            drop(out);
            let _ = fs::remove_file(target);
            return Wrote::Cancelled;
        }
        match e.read(&mut buf) {
            Ok(0) => return Wrote::Done,
            Ok(n) => {
                if let Err(err) = out.write_all(&buf[..n]) {
                    report.note_error(format!("{}: {}", name, err));
                    return Wrote::Failed;
                }
                p.bytes_done += n as u64;
                (ctl.on_progress)(p);
            }
            Err(err) => {
                report.note_error(format!("{}: {}", name, err));
                return Wrote::Failed;
            }
        }
    }
}

fn extract_zip(
    archive: &Path,
    members: &[String],
    dest: &Path,
    password: Option<&str>,
    strip: &str,
    ctl: &mut Ctl,
) -> OpReport {
    let mut report = OpReport::default();
    let f = match fs::File::open(archive) {
        Ok(f) => f,
        Err(e) => {
            report.note_error(format!("{}: {}", archive.display(), e));
            return report;
        }
    };
    let mut zip = match zip::ZipArchive::new(f) {
        Ok(z) => z,
        Err(e) => {
            report.note_error(format!("{}: {}", archive.display(), e));
            return report;
        }
    };

    // メタデータは `by_index_raw` で読み、パスワードなしでも暗号化した zip を絞り込み、大きさを数える。
    let wanted: Vec<usize> = (0..zip.len())
        .filter(|i| {
            members.is_empty()
                || zip.by_index_raw(*i)
                    .map(|e| members.iter().any(|m| *m == member_name(e.name(), e.name_raw())))
                    .unwrap_or(false)
        })
        .collect();
    let mut p = Progress {
        files_total: wanted.len(),
        bytes_total: wanted
            .iter()
            .filter_map(|i| zip.by_index_raw(*i).ok().map(|e| e.size()))
            .sum(),
        ..Default::default()
    };

    for i in wanted {
        if ctl.cancel.load(Ordering::Relaxed) {
            break;
        }
        // パスワードで復号するのは、暗号化したエントリだけである。パスワードが違う場合はメンバーごとのエラーとして報告に載る。
        let encrypted = zip.by_index_raw(i).map(|e| e.encrypted()).unwrap_or(false);
        let opened = if encrypted {
            match password {
                Some(pw) => zip.by_index_decrypt(i, pw.as_bytes()),
                None => {
                    report.note_error(format!("entry {}: encrypted; a password is required", i));
                    continue;
                }
            }
        } else {
            zip.by_index(i)
        };
        let mut e = match opened {
            Ok(e) => e,
            Err(err) => {
                report.note_error(format!("entry {}: {}", i, err));
                continue;
            }
        };
        let name = member_name(e.name(), e.name_raw());
        let rel = name.strip_prefix(strip).unwrap_or(&name);
        let Some(target) = safe_join(dest, rel) else {
            report.note_error(format!("{}: refused, escapes the destination", name));
            continue;
        };
        p.current = name.clone();
        (ctl.on_progress)(&p);

        if e.is_dir() {
            if let Err(err) = fs::create_dir_all(&target) {
                report.note_error(format!("{}: {}", name, err));
            }
            continue;
        }
        match write_member(&mut e, &target, &name, ctl, &mut p, &mut report) {
            Wrote::Done => report.ok += 1,
            Wrote::Failed => {}
            Wrote::Cancelled => return report,
        }
        p.files_done += 1;
    }
    report
}

/// tar を書き換える（メンバーの削除・名前の変更・ファイルの追加）。[`zip_modify`] と同じ操作と同じ形の結果を返す。
/// tar は直接は編集できないため、新しい tar に書き直し、完成してから元と入れ替える。途中で失敗しても、元の書庫が残る。
pub fn tar_modify(
    archive: &Path,
    drop_members: &[String],
    rename_members: &[(String, String)],
    add_sources: &[PathBuf],
    add_prefix: &str,
    ctl: &mut Ctl,
) -> OpReport {
    let mut report = OpReport::default();
    let gz = matches!(kind(archive), Some(Kind::TarGz));

    let (jobs, _) = gather_sources(add_sources, add_prefix, &mut report);

    let renamed: std::collections::HashMap<&str, &str> =
        rename_members.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect();
    let dropped: std::collections::HashSet<&str> =
        drop_members.iter().map(String::as_str).collect();

    // 一時ファイルを書庫の隣に置く。最後の名前の変更がファイルシステムをまたぐと、失敗するためである。
    let tmp = archive.with_extension(format!(
        "{}.cian-new",
        archive.extension().and_then(|e| e.to_str()).unwrap_or("tar")
    ));

    let outcome = (|| -> Result<()> {
        let out = fs::File::create(&tmp)
            .with_context(|| format!("write {}", tmp.display()))?;
        let mut builder: Box<dyn TarSink> = if gz {
            Box::new(tar::Builder::new(flate2::write::GzEncoder::new(
                out,
                flate2::Compression::default(),
            )))
        } else {
            Box::new(tar::Builder::new(out))
        };

        let reader = tar_reader(archive, gz)?;
        let mut ar = tar::Archive::new(reader);
        for entry in ar.entries().context("read tar")? {
            if ctl.cancel.load(std::sync::atomic::Ordering::Relaxed) {
                anyhow::bail!("cancelled");
            }
            let mut entry = entry.context("read tar entry")?;
            let name = entry.path().context("tar entry name")?.to_string_lossy().into_owned();
            if dropped.contains(name.as_str()) {
                continue;
            }
            // 元のヘッダーを使い、モードと更新日時を書き直しの後も保つ。
            let mut header = entry.header().clone();
            let to = renamed.get(name.as_str()).copied().unwrap_or(name.as_str());
            let mut body = Vec::new();
            entry.read_to_end(&mut body).context("read tar entry body")?;
            header.set_size(body.len() as u64);
            header.set_cksum();
            builder.append_named(&header, to, &body)?;
            report.ok += 1;
        }

        for (from, name) in &jobs {
            if ctl.cancel.load(std::sync::atomic::Ordering::Relaxed) {
                anyhow::bail!("cancelled");
            }
            let body = fs::read(from).with_context(|| format!("read {}", from.display()))?;
            let mut header = tar::Header::new_gnu();
            header.set_size(body.len() as u64);
            header.set_mode(0o644);
            header.set_cksum();
            builder.append_named(&header, name, &body)?;
            report.ok += 1;
        }
        builder.finish()
    })();

    if let Err(e) = outcome {
        let _ = fs::remove_file(&tmp);
        report.ok = 0;
        report.note_error(format!("{e:#}"));
        return report;
    }
    if let Err(e) = fs::rename(&tmp, archive) {
        let _ = fs::remove_file(&tmp);
        report.ok = 0;
        report.note_error(format!("replace {}: {e}", archive.display()));
    }
    report
}

/// `tar_modify` が書き込む先である。gzip と素の tar を、1つのループで扱うためである。
trait TarSink {
    fn append_named(&mut self, header: &tar::Header, name: &str, body: &[u8]) -> Result<()>;
    fn finish(self: Box<Self>) -> Result<()>;
}

impl<W: std::io::Write> TarSink for tar::Builder<W> {
    fn append_named(&mut self, header: &tar::Header, name: &str, body: &[u8]) -> Result<()> {
        let mut h = header.clone();
        h.set_cksum();
        self.append_data(&mut h, name, body).context("write tar entry")
    }
    fn finish(mut self: Box<Self>) -> Result<()> {
        tar::Builder::finish(&mut *self).context("finish tar")?;
        Ok(())
    }
}

/// zip を書き換える（メンバーの削除・名前の変更・ファイルの追加）。隣の一時ファイルに書き、成功した場合だけ元と入れ替える。
pub fn zip_modify(
    archive: &Path,
    drop_members: &[String],
    rename_members: &[(String, String)],
    add_sources: &[PathBuf],
    add_prefix: &str,
    ctl: &mut Ctl,
) -> OpReport {

    let mut report = OpReport::default();
    if zip_needs_password(archive) {
        report.note_error("password-protected zip; modifying is not supported".to_string());
        return report;
    }

    let (jobs, mut p) = gather_sources(add_sources, add_prefix, &mut report);

    let existing: std::collections::HashSet<String> = match list(archive) {
        Ok(m) => m.into_iter().map(|m| m.name).collect(),
        Err(e) => {
            report.note_error(format!("{}: {}", archive.display(), e));
            return report;
        }
    };
    let collides = jobs.iter().any(|(_, name)| existing.contains(name));
    let append_only = drop_members.is_empty() && rename_members.is_empty() && !collides;

    let tmp = archive.with_extension("cian-zip-tmp");
    let fail = |report: &mut OpReport, tmp: &Path, msg: String| {
        report.note_error(msg);
        let _ = fs::remove_file(tmp);
    };

    let mut zip = if append_only {
        // 速い経路では、コピーしてからコピーに追加する。最後の名前の変更まで元は変えないため、取り消しは一時ファイルを消すだけで済む。
        match zip_append_copy(archive, &tmp) {
            Ok(z) => z,
            Err(e) => return { fail(&mut report, &tmp, e); report },
        }
    } else {
        // 一般の経路では、残すメンバーを圧縮されたバイトのまま新しい zip にコピーする。圧縮し直さない。
        match zip_copy_kept(archive, &tmp, drop_members, rename_members, &jobs, ctl, &mut report) {
            Some(z) => z,
            None => return report,
        }
    };

    // ファイルを追加する。追加の処理は、速い経路と一般の経路で共通である。
    let base_opts: zip::write::FileOptions<()> =
        zip::write::FileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    for (path, name) in &jobs {
        if ctl.cancel.load(Ordering::Relaxed) {
            drop(zip);
            let _ = fs::remove_file(&tmp);
            return report;
        }
        p.current = name.clone();
        (ctl.on_progress)(&p);
        // エントリを始める前にファイルを開き、開けなければ書き換え全体を止める。
        // 先にエントリを始めると、読めないファイルのメンバーが0バイトになり、元のメンバーも失われるためである。
        let mut src_f = match fs::File::open(path) {
            Ok(f) => f,
            Err(e) => {
                drop(zip);
                fail(&mut report, &tmp, format!("{}: {}", name, e));
                return report;
            }
        };
        if let Err(e) = zip.start_file(name, base_opts) {
            report.note_error(format!("{}: {}", name, e));
            continue;
        }
        if copy_file_into(&mut src_f, &mut zip, name, ctl, &mut p, &mut report) {
            report.ok += 1;
        }
        p.files_done += 1;
    }
    // 削除と名前の変更も、終えた作業として数える。
    report.ok += drop_members.len() + rename_members.len();

    if let Err(e) = zip.finish() {
        fail(&mut report, &tmp, format!("{}: {}", archive.display(), e));
        return report;
    }
    if let Err(e) = fs::rename(&tmp, archive) {
        fail(&mut report, &tmp, format!("{}: {}", archive.display(), e));
    }
    report
}

/// `zip_modify` の速い経路で、元の zip を `tmp` にコピーし、コピーの末尾へ追加できる形で開く。
fn zip_append_copy(archive: &Path, tmp: &Path) -> Result<zip::ZipWriter<fs::File>, String> {
    fs::copy(archive, tmp).map_err(|e| format!("{}: {}", archive.display(), e))?;
    let f = fs::OpenOptions::new().read(true).write(true).open(tmp).map_err(|e| e.to_string())?;
    zip::ZipWriter::new_append(f).map_err(|e| e.to_string())
}

/// `zip_modify` の一般の経路で、残すメンバーを圧縮し直さずに新しい zip（`tmp`）へ書き込む。
/// 消すメンバーと、追加で置き換えるメンバーは飛ばし、名前を変えるメンバーは新しい名前で書く。失敗か取り消しの場合は `tmp` を消して None を返す。
fn zip_copy_kept(
    archive: &Path,
    tmp: &Path,
    drop_members: &[String],
    rename_members: &[(String, String)],
    jobs: &[(PathBuf, String)],
    ctl: &mut Ctl,
    report: &mut OpReport,
) -> Option<zip::ZipWriter<fs::File>> {
    let fail = |report: &mut OpReport, tmp: &Path, msg: String| {
        report.note_error(msg);
        let _ = fs::remove_file(tmp);
    };
    let src_f = match fs::File::open(archive) {
        Ok(f) => f,
        Err(e) => {
            report.note_error(format!("{}: {}", archive.display(), e));
            return None;
        }
    };
    let mut src = match zip::ZipArchive::new(src_f) {
        Ok(z) => z,
        Err(e) => {
            report.note_error(format!("{}: {}", archive.display(), e));
            return None;
        }
    };
    let out = match fs::File::create(tmp) {
        Ok(f) => f,
        Err(e) => {
            report.note_error(e.to_string());
            return None;
        }
    };
    let mut zip = zip::ZipWriter::new(out);
    let dropped: std::collections::HashSet<&str> =
        drop_members.iter().map(|s| s.as_str()).collect();
    let added: std::collections::HashSet<&str> =
        jobs.iter().map(|(_, n)| n.as_str()).collect();
    for i in 0..src.len() {
        if ctl.cancel.load(Ordering::Relaxed) {
            drop(zip);
            let _ = fs::remove_file(tmp);
            return None;
        }
        let entry = match src.by_index_raw(i) {
            Ok(e) => e,
            Err(e) => {
                report.note_error(format!("entry {}: {}", i, e));
                continue;
            }
        };
        let name = member_name(entry.name(), entry.name_raw());
        // 削除するメンバーか、同じ名前の追加で置き換えるメンバーはコピーしない。
        if dropped.contains(name.as_str()) || added.contains(name.as_str()) {
            continue;
        }
        let renamed = rename_members.iter().find(|(from, _)| *from == name);
        let res = match renamed {
            Some((_, to)) => zip.raw_copy_file_rename(entry, to.as_str()),
            None => zip.raw_copy_file(entry),
        };
        if let Err(e) = res {
            fail(report, tmp, format!("{}: {}", name, e));
            return None;
        }
    }
    Some(zip)
}

/// 書庫に入れる元のファイルとフォルダを、`prefix` を頭に付けたメンバーの一覧にし、進捗の合計を数える。
/// ファイルを作る前に集めるのは、進捗に合計を表示し、追加するファイルが無い場合を先に見つけるためである。
fn gather_sources(sources: &[PathBuf], prefix: &str, report: &mut OpReport) -> (Vec<(PathBuf, String)>, Progress) {
    let mut jobs: Vec<(PathBuf, String)> = Vec::new();
    for src in sources {
        let base = match src.file_name().and_then(|n| n.to_str()) {
            Some(n) => format!("{prefix}{n}"),
            None => {
                report.note_error(format!("{}: unusable name", src.display()));
                continue;
            }
        };
        if src.is_dir() {
            collect_tree(src, &base, &mut jobs, report);
        } else {
            jobs.push((src.clone(), base));
        }
    }
    let p = Progress {
        files_total: jobs.len(),
        bytes_total: jobs.iter().filter_map(|(pth, _)| fs::metadata(pth).ok().map(|m| m.len())).sum(),
        ..Default::default()
    };
    (jobs, p)
}

/// 書庫を作る際に、元のファイル `src` を書庫の中のメンバー `out` へ 256KB ずつ書き込み、進捗を送る。
/// 読み書きに失敗した場合は `report` に名前と理由を書き、false を返す。
fn copy_file_into(
    src: &mut impl Read,
    out: &mut impl std::io::Write,
    name: &str,
    ctl: &mut Ctl,
    p: &mut Progress,
    report: &mut OpReport,
) -> bool {
    let mut buf = vec![0u8; 256 * 1024];
    loop {
        match src.read(&mut buf) {
            Ok(0) => return true,
            Ok(n) => {
                if let Err(e) = out.write_all(&buf[..n]) {
                    report.note_error(format!("{}: {}", name, e));
                    return false;
                }
                p.bytes_done += n as u64;
                (ctl.on_progress)(p);
            }
            Err(e) => {
                report.note_error(format!("{}: {}", name, e));
                return false;
            }
        }
    }
}

/// `sources` から `dest` に zip を作る。`password` があれば AES-256 で暗号化する。ディレクトリは元の名前の下にツリーを保って入れる。
/// Windows のエクスプローラーは AES の zip を開けない（7-Zip などは開ける）。呼び出し側が事前に利用者に伝える。
pub fn create_zip(
    sources: &[PathBuf],
    dest: &Path,
    password: Option<&str>,
    ctl: &mut Ctl,
) -> OpReport {

    let mut report = OpReport::default();
    let f = match fs::File::create(dest) {
        Ok(f) => f,
        Err(e) => {
            report.note_error(format!("{}: {}", dest.display(), e));
            return report;
        }
    };
    let mut zip = zip::ZipWriter::new(f);

    let (jobs, mut p) = gather_sources(sources, "", &mut report);

    let base_opts: zip::write::FileOptions<()> =
        zip::write::FileOptions::default().compression_method(zip::CompressionMethod::Deflated);

    for (path, name) in jobs {
        if ctl.cancel.load(Ordering::Relaxed) {
            drop(zip);
            let _ = fs::remove_file(dest);
            return report;
        }
        p.current = name.clone();
        (ctl.on_progress)(&p);

        // `FileOptions` は Copy のため、`base_opts` を毎回使い回す。
        let opts = match password {
            Some(pw) => base_opts.with_aes_encryption(zip::AesMode::Aes256, pw),
            None => base_opts,
        };
        if let Err(e) = zip.start_file(&name, opts) {
            report.note_error(format!("{}: {}", name, e));
            continue;
        }
        let mut src_f = match fs::File::open(&path) {
            Ok(f) => f,
            Err(e) => {
                report.note_error(format!("{}: {}", name, e));
                continue;
            }
        };
        if copy_file_into(&mut src_f, &mut zip, &name, ctl, &mut p, &mut report) {
            report.ok += 1;
        }
        p.files_done += 1;
    }

    if let Err(e) = zip.finish() {
        report.note_error(format!("{}: {}", dest.display(), e));
    }
    report
}

/// `sources` から `dest` に tar を作る。`gz` なら gzip で圧縮する（`.tar.gz`）。
/// ディレクトリは [`create_zip`] と同じく元の名前の下に入れる。取り消した場合は書きかけのファイルを削除する。
pub fn create_tar(sources: &[PathBuf], dest: &Path, gz: bool, ctl: &mut Ctl) -> OpReport {
    use std::io::{BufWriter, Write};

    let mut report = OpReport::default();

    let (jobs, mut p) = gather_sources(sources, "", &mut report);

    let f = match fs::File::create(dest) {
        Ok(f) => f,
        Err(e) => {
            report.note_error(format!("{}: {}", dest.display(), e));
            return report;
        }
    };

    // 書き込み先を型引数にし、gzip と素の tar でメンバーのループを共用する。各経路は、終わりの処理を自分の書き込み先で行う。
    fn write_members<W: Write>(
        w: W,
        jobs: &[(PathBuf, String)],
        ctl: &mut Ctl<'_>,
        report: &mut OpReport,
        p: &mut Progress,
    ) -> std::io::Result<W> {
        let mut b = tar::Builder::new(w);
        for (path, name) in jobs {
            if ctl.cancel.load(Ordering::Relaxed) {
                break;
            }
            p.current = name.clone();
            (ctl.on_progress)(p);
            match b.append_path_with_name(path, name) {
                Ok(()) => {
                    report.ok += 1;
                    p.files_done += 1;
                    p.bytes_done += fs::metadata(path).map(|m| m.len()).unwrap_or(0);
                    (ctl.on_progress)(p);
                }
                Err(e) => report.note_error(format!("{}: {}", name, e)),
            }
        }
        b.into_inner()
    }

    let result = if gz {
        let enc = flate2::write::GzEncoder::new(f, flate2::Compression::default());
        write_members(enc, &jobs, ctl, &mut report, &mut p).and_then(|enc| enc.finish().map(|_| ()))
    } else {
        let bw = BufWriter::new(f);
        write_members(bw, &jobs, ctl, &mut report, &mut p).and_then(|mut bw| bw.flush())
    };
    if let Err(e) = result {
        report.note_error(format!("{}: {}", dest.display(), e));
    }
    if ctl.cancel.load(Ordering::Relaxed) {
        let _ = fs::remove_file(dest);
    }
    report
}

/// `dir` の下のすべてのファイルを `jobs` に足す。メンバーの名前は `prefix` からの相対パスにし、zip の中にツリーを保つ。
fn collect_tree(dir: &Path, prefix: &str, jobs: &mut Vec<(PathBuf, String)>, report: &mut OpReport) {
    let rd = match fs::read_dir(dir) {
        Ok(rd) => rd,
        Err(e) => {
            report.note_error(format!("{}: {}", dir.display(), e));
            return;
        }
    };
    for e in rd.flatten() {
        let path = e.path();
        let name = e.file_name().to_string_lossy().into_owned();
        // 区切りは `/` にする。zip の形式が `/` を求め、Windows の `\` は名前の一部として格納されるためである。
        let member = format!("{}/{}", prefix, name);
        if path.is_dir() {
            collect_tree(&path, &member, jobs, report);
        } else {
            jobs.push((path, member));
        }
    }
}

// ---- 書庫をディレクトリとして読む ----
// 両方の前端が同じ一覧を表示するよう、メンバーの名前の計算を cian-core に置く。

/// `members` のディレクトリ `sub`（`""` は最上位）の行を返す。`..` の行、直下のディレクトリ、直下のファイルの順である。
/// 直下のディレクトリには、深いメンバーから分かるディレクトリも含める。
pub fn archive_rows(archive: &Path, members: &[Member], sub: &str) -> Vec<crate::Entry> {
    let mut dirs: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
    let mut files: Vec<(String, u64)> = Vec::new();
    for m in members {
        let name = m.name.trim_end_matches('/');
        let Some(rest) = name.strip_prefix(sub) else { continue };
        if rest.is_empty() {
            continue; // `sub` 自身のディレクトリのエントリ
        }
        match rest.split_once('/') {
            // 2階層以上深いメンバーは、最初の区切りまでをディレクトリとして表示する。
            Some((head, _)) => {
                dirs.insert(head.to_string());
            }
            None => {
                if m.is_dir {
                    dirs.insert(rest.to_string());
                } else {
                    files.push((rest.to_string(), m.size));
                }
            }
        }
    }
    files.sort();
    // `..` の行のパスには、書庫のパスを入れておく。`..` での移動は前端の処理が行い、パスは使わない。
    let up = crate::Entry::remote("..", archive.display().to_string(), true, 0, true);
    let mut out = vec![up];
    for d in dirs {
        let p = format!("{}/{}{}", archive.display(), sub, d);
        out.push(crate::Entry::remote(d, p, true, 0, false));
    }
    for (f, size) in files {
        let p = format!("{}/{}{}", archive.display(), sub, f);
        out.push(crate::Entry::remote(f, p, false, size, false));
    }
    out
}

/// `prefix` の下のメンバー（ディレクトリの行が表すエントリ）を返す。`prefix` がファイルを直接指す場合は、指されたファイルも含める。
pub fn members_under<'a>(members: &'a [Member], prefix: &str) -> Vec<&'a Member> {
    members
        .iter()
        .filter(|m| {
            let name = m.name.trim_end_matches('/');
            name == prefix.trim_end_matches('/') || name.starts_with(&format!("{}/", prefix.trim_end_matches('/')))
        })
        .collect()
}


/// 書庫の拡張子を除いた名前を返す（`proj.tar.gz` → `proj`）。
/// `.tar.gz`・`.tar.bz2`・`.tar.xz`・`.tgz` のように2つ続く拡張子も除く。
pub fn archive_stem(name: &str) -> String {
    let low = name.to_lowercase();
    for suf in [".tar.gz", ".tar.bz2", ".tar.xz", ".tgz"] {
        if low.ends_with(suf) {
            return name[..name.len() - suf.len()].to_string();
        }
    }
    match name.rfind('.') {
        Some(i) if i > 0 => name[..i].to_string(),
        _ => name.to_string(),
    }
}

/// `parent` の下に `stem` という名前のディレクトリのパスを返す。既にあれば `-1`・`-2`… を付ける。
/// 両方の前端が `unique_dir` で取り出し先を決め、既にあるフォルダに混ぜない。
pub fn unique_dir(parent: &Path, stem: &str) -> PathBuf {
    let base = parent.join(stem);
    if !base.exists() {
        return base;
    }
    for n in 1.. {
        let cand = parent.join(format!("{stem}-{n}"));
        if !cand.exists() {
            return cand;
        }
    }
    base
}


/// メンバーの名前を、人が読める形で返す。日本語の Windows のエクスプローラーは CP932 で名前を書き、UTF-8 であることを示すビットを付けないためである。
/// 正しい UTF-8 はそのまま使い、次に CP932 で読めれば CP932 を、どちらでもなければ zip クレートの読みを使う。
fn member_name(read: &str, raw: &[u8]) -> String {
    if let Ok(s) = std::str::from_utf8(raw) {
        return s.to_string();
    }
    let (s, _, bad) = encoding_rs::SHIFT_JIS.decode(raw);
    if bad { read.to_string() } else { s.into_owned() }
}

#[cfg(test)]
mod tests {
    /// 書庫の見た目が、開ける形式とちょうど一致することを確かめる。書庫の見た目のファイルを `Enter` で開けないと、利用者が故障と受け取るためである。
    /// `ICON_EXTS`・ウィンドウ版の `ARCHIVE_EXTS`・[`kind`] の3つを比べる。ウィンドウ版の一覧はソースの文字を読む。
    #[test]
    fn the_archive_look_matches_what_can_be_opened() {
        // ① `ICON_EXTS` のどれも、本当に開ける。
        for ext in ICON_EXTS {
            let name = format!("sample.{ext}");
            assert!(
                is_archive(std::path::Path::new(&name)),
                "ICON_EXTS の {ext} を kind() が開けません"
            );
        }
        // ② 開けない形式は、`ICON_EXTS` に1つも入っていない。
        for ext in ["7z", "rar", "bz2", "xz", "zst", "gz", "lzh", "cab"] {
            assert!(
                !ICON_EXTS.contains(&ext),
                "開けない {ext} が ICON_EXTS に入っています"
            );
            let name = format!("sample.{ext}");
            assert!(
                !is_archive(std::path::Path::new(&name)),
                "{ext} を kind() が開けると答えています"
            );
        }
        // ③ `.tar.gz` は名前の全体で判定する（最後の拡張子は `gz` である）。
        assert!(is_archive(std::path::Path::new("sample.tar.gz")));

        // ④ ウィンドウ版の一覧が同じであること。
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../gui/renderer/look.js");
        // ファイルが無い場合は失敗させる。飛ばすと、ファイルを移したときに比べる相手を失ったまま通るためである。
        let src = std::fs::read_to_string(&path)
            .unwrap_or_else(|e| panic!("{} が読めない: {e}", path.display()));
        let head = "const ARCHIVE_EXTS = [";
        let at = src.find(head).expect("gui/renderer/look.js に ARCHIVE_EXTS が無い");
        let rest = &src[at + head.len()..];
        let end = rest.find(']').expect("閉じ括弧が無い");
        let mut theirs: Vec<String> = rest[..end]
            .split(',')
            .map(|x| x.trim().trim_matches('\'').trim_matches('"').to_string())
            .filter(|x| !x.is_empty())
            .collect();
        theirs.sort();
        let mut ours: Vec<String> = ICON_EXTS.iter().map(|x| x.to_string()).collect();
        ours.sort();
        assert_eq!(
            ours, theirs,
            "ウィンドウ版の ARCHIVE_EXTS が cian-core の ICON_EXTS と違います"
        );
    }

    use super::*;
    use std::io::Write;
    use std::sync::atomic::AtomicBool;

    fn make_zip(dir: &Path) -> PathBuf {
        let path = dir.join("a.zip");
        let f = fs::File::create(&path).unwrap();
        let mut w = zip::ZipWriter::new(f);
        let opts: zip::write::FileOptions<()> = zip::write::FileOptions::default();
        w.add_directory("sub/", opts).unwrap();
        w.start_file("readme.txt", opts).unwrap();
        w.write_all(b"hello from the archive").unwrap();
        w.start_file("sub/inner.txt", opts).unwrap();
        w.write_all(b"nested").unwrap();
        w.finish().unwrap();
        path
    }

    fn ctl<'a>(c: &'a AtomicBool, f: &'a mut dyn FnMut(&Progress)) -> Ctl<'a> {
        Ctl { cancel: c, on_progress: f }
    }

    /// tar の中のリンクを、空のファイルではなくリンクとして取り出すことを、行き先まで読んで確かめる。
    #[cfg(unix)]
    #[test]
    fn a_link_in_a_tar_comes_out_as_a_link() {
        let d = tempfile::tempdir().unwrap();
        let path = d.path().join("l.tar");
        {
            let f = fs::File::create(&path).unwrap();
            let mut b = tar::Builder::new(f);
            let body = b"the real thing";
            let mut h = tar::Header::new_gnu();
            h.set_size(body.len() as u64);
            h.set_mode(0o644);
            h.set_cksum();
            b.append_data(&mut h, "real.txt", &body[..]).unwrap();
            let mut lh = tar::Header::new_gnu();
            lh.set_entry_type(tar::EntryType::Symlink);
            lh.set_size(0);
            lh.set_mode(0o777);
            b.append_link(&mut lh, "link.txt", "real.txt").unwrap();
            // 外を指すリンクは作らない。後ろのエントリが、作ったリンクを通って外へ書けるためである。
            let mut eh = tar::Header::new_gnu();
            eh.set_entry_type(tar::EntryType::Symlink);
            eh.set_size(0);
            eh.set_mode(0o777);
            b.append_link(&mut eh, "escape.txt", "../outside.txt").unwrap();
            b.finish().unwrap();
        }
        let dest = d.path().join("out");
        fs::create_dir_all(&dest).unwrap();
        let cancel = AtomicBool::new(false);
        let mut n = |_: &Progress| {};
        let report = extract(&path, &[], &dest, None, "", &mut ctl(&cancel, &mut n));

        let link = dest.join("link.txt");
        let how = fs::symlink_metadata(&link).expect("link.txt が在る");
        assert!(how.file_type().is_symlink(), "リンクとして展開される（空のファイルではなく）");
        assert_eq!(fs::read_link(&link).unwrap(), Path::new("real.txt"), "行き先が残っている");
        assert_eq!(fs::read_to_string(&link).unwrap(), "the real thing", "辿れる");

        assert!(!dest.join("escape.txt").exists(), "外を指すリンクは作らない");
        assert!(
            report.errors.iter().any(|e| e.contains("escape.txt")),
            "断った理由を言う: {:?}",
            report.errors
        );
    }

    /// `make_zip` と同じ形の tar を `dir/a.tar`（`gz` なら `.tar.gz`）に作る。一覧と取り出しを zip と比べるためである。
    fn make_tar(dir: &Path, gz: bool) -> PathBuf {
        let path = dir.join(if gz { "a.tar.gz" } else { "a.tar" });
        let write_tar = |w: &mut dyn Write| {
            let mut b = tar::Builder::new(w);
            let mut add = |name: &str, body: &[u8]| {
                let mut h = tar::Header::new_gnu();
                h.set_size(body.len() as u64);
                h.set_mode(0o644);
                h.set_cksum();
                b.append_data(&mut h, name, body).unwrap();
            };
            add("readme.txt", b"hello from the archive");
            add("sub/inner.txt", b"nested");
            b.finish().unwrap();
        };
        let f = fs::File::create(&path).unwrap();
        if gz {
            let mut enc = flate2::write::GzEncoder::new(f, flate2::Compression::default());
            write_tar(&mut enc);
            enc.finish().unwrap();
        } else {
            let mut bw = std::io::BufWriter::new(f);
            write_tar(&mut bw);
            bw.flush().unwrap();
        }
        path
    }

    #[test]
    fn recognises_archives_by_extension() {
        assert!(is_archive(Path::new("x.zip")));
        assert!(is_archive(Path::new("X.ZIP")));
        assert!(is_archive(Path::new("lib.jar")));
        assert!(is_archive(Path::new("src.tar")));
        assert!(is_archive(Path::new("src.tar.gz")));
        assert!(is_archive(Path::new("src.TGZ")));
        assert!(!is_archive(Path::new("notes.txt")));
        assert!(!is_archive(Path::new("noext")));
    }

    #[test]
    fn lists_and_extracts_tar_and_tar_gz() {
        for gz in [false, true] {
            let d = tempfile::tempdir().unwrap();
            let t = make_tar(d.path(), gz);
            let members = list(&t).unwrap_or_else(|e| panic!("list (gz={gz}): {e}"));
            let names: Vec<&str> = members.iter().map(|m| m.name.as_str()).collect();
            assert!(names.contains(&"readme.txt"), "gz={gz}: {names:?}");
            assert!(names.contains(&"sub/inner.txt"), "gz={gz}: {names:?}");

            let out = d.path().join("out");
            let cancel = AtomicBool::new(false);
            let mut prog = |_: &Progress| {};
            let mut c = ctl(&cancel, &mut prog);
            let report = extract(&t, &[], &out, None, "", &mut c);
            assert!(report.errors.is_empty(), "gz={gz}: {:?}", report.errors);
            assert_eq!(
                fs::read_to_string(out.join("readme.txt")).unwrap(),
                "hello from the archive"
            );
            assert_eq!(fs::read_to_string(out.join("sub/inner.txt")).unwrap(), "nested");
        }
    }

    #[test]
    fn creates_tar_and_tar_gz_that_round_trip() {
        for gz in [false, true] {
            let d = tempfile::tempdir().unwrap();
            // tar にするディレクトリとして、proj/main.rs と proj/sub/mod.rs を作る。
            let proj = d.path().join("proj");
            fs::create_dir_all(proj.join("sub")).unwrap();
            fs::write(proj.join("main.rs"), b"fn main() {}").unwrap();
            fs::write(proj.join("sub/mod.rs"), b"// mod").unwrap();

            let dest = d.path().join(if gz { "out.tar.gz" } else { "out.tar" });
            let cancel = AtomicBool::new(false);
            let mut prog = |_: &Progress| {};
            let mut c = ctl(&cancel, &mut prog);
            let report = create_tar(std::slice::from_ref(&proj), &dest, gz, &mut c);
            assert!(report.errors.is_empty(), "gz={gz}: {:?}", report.errors);
            assert_eq!(report.ok, 2, "gz={gz}: two files added");

            // 読み戻して取り出す。ツリーは `proj/` の下に保たれる。
            let members = list(&dest).unwrap();
            let names: Vec<&str> = members.iter().map(|m| m.name.as_str()).collect();
            assert!(names.contains(&"proj/main.rs"), "gz={gz}: {names:?}");
            assert!(names.contains(&"proj/sub/mod.rs"), "gz={gz}: {names:?}");

            let out = d.path().join("out");
            let mut c2 = ctl(&cancel, &mut prog);
            extract(&dest, &[], &out, None, "", &mut c2);
            assert_eq!(fs::read_to_string(out.join("proj/main.rs")).unwrap(), "fn main() {}");
        }
    }

    #[test]
    fn lists_members_sorted_with_sizes() {
        let d = tempfile::tempdir().unwrap();
        let z = make_zip(d.path());
        let members = list(&z).unwrap();
        let names: Vec<&str> = members.iter().map(|m| m.name.as_str()).collect();
        assert_eq!(names, vec!["readme.txt", "sub/", "sub/inner.txt"]);
        let readme = &members[0];
        assert_eq!(readme.size, "hello from the archive".len() as u64);
        assert!(members[1].is_dir);
    }

    #[test]
    fn extracts_everything_when_no_member_is_named() {
        let d = tempfile::tempdir().unwrap();
        let z = make_zip(d.path());
        let out = tempfile::tempdir().unwrap();
        let cancel = AtomicBool::new(false);
        let mut n = |_: &Progress| {};
        let report = extract(&z, &[], out.path(), None, "", &mut ctl(&cancel, &mut n));

        assert!(report.errors.is_empty(), "{:?}", report.errors);
        assert_eq!(fs::read_to_string(out.path().join("readme.txt")).unwrap(), "hello from the archive");
        assert_eq!(fs::read_to_string(out.path().join("sub/inner.txt")).unwrap(), "nested");
    }

    #[test]
    fn extracts_only_the_named_member() {
        let d = tempfile::tempdir().unwrap();
        let z = make_zip(d.path());
        let out = tempfile::tempdir().unwrap();
        let cancel = AtomicBool::new(false);
        let mut n = |_: &Progress| {};
        extract(&z, &["readme.txt".to_string()], out.path(), None, "", &mut ctl(&cancel, &mut n));

        assert!(out.path().join("readme.txt").exists());
        assert!(!out.path().join("sub/inner.txt").exists(), "only what was asked for");
    }

    /// zip は `../../etc/passwd` を名前に持てる。取り出し先の外に書かないことを確かめる。
    #[test]
    fn member_paths_cannot_escape_the_destination() {
        let dest = Path::new("/tmp/dest");
        assert_eq!(safe_join(dest, "a/b.txt"), Some(PathBuf::from("/tmp/dest/a/b.txt")));
        assert_eq!(safe_join(dest, "./a.txt"), Some(PathBuf::from("/tmp/dest/a.txt")));
        // 上の階層への移動・絶対パス・ドライブ文字はすべて断る。
        assert_eq!(safe_join(dest, "../evil"), None);
        assert_eq!(safe_join(dest, "a/../../evil"), None);
        assert_eq!(safe_join(dest, "C:/Windows/system32/evil"), None);
        // 先頭の `/` は、連結したパスを絶対パスにせずに削る。
        assert_eq!(safe_join(dest, "/etc/passwd"), Some(PathBuf::from("/tmp/dest/etc/passwd")));
    }

    #[test]
    fn a_traversing_member_is_reported_and_the_rest_still_extract() {
        let d = tempfile::tempdir().unwrap();
        let path = d.path().join("evil.zip");
        {
            let f = fs::File::create(&path).unwrap();
            let mut w = zip::ZipWriter::new(f);
            let opts: zip::write::FileOptions<()> = zip::write::FileOptions::default();
            w.start_file("../escaped.txt", opts).unwrap();
            w.write_all(b"nope").unwrap();
            w.start_file("fine.txt", opts).unwrap();
            w.write_all(b"ok").unwrap();
            w.finish().unwrap();
        }
        let out = tempfile::tempdir().unwrap();
        let cancel = AtomicBool::new(false);
        let mut n = |_: &Progress| {};
        let report = extract(&path, &[], out.path(), None, "", &mut ctl(&cancel, &mut n));

        assert_eq!(report.ok, 1, "the safe member still came out");
        assert!(report.errors.iter().any(|e| e.contains("escapes")), "{:?}", report.errors);
        assert!(out.path().join("fine.txt").exists());
        assert!(!out.path().parent().unwrap().join("escaped.txt").exists());
    }

    #[test]
    fn a_file_that_is_not_a_zip_reports_rather_than_panicking() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("notazip.zip");
        fs::write(&f, b"just text").unwrap();
        assert!(list(&f).is_err());
    }

    #[test]
    fn creates_a_zip_preserving_directory_structure() {
        let d = tempfile::tempdir().unwrap();
        fs::create_dir_all(d.path().join("proj/sub")).unwrap();
        fs::write(d.path().join("proj/top.txt"), b"top").unwrap();
        fs::write(d.path().join("proj/sub/inner.txt"), b"inner").unwrap();
        fs::write(d.path().join("loose.txt"), b"loose").unwrap();

        let out = d.path().join("bundle.zip");
        let cancel = AtomicBool::new(false);
        let mut n = |_: &Progress| {};
        let report = create_zip(
            &[d.path().join("proj"), d.path().join("loose.txt")],
            &out,
            None,
            &mut ctl(&cancel, &mut n),
        );
        assert!(report.errors.is_empty(), "{:?}", report.errors);
        assert_eq!(report.ok, 3);

        let names: Vec<String> = list(&out).unwrap().into_iter().map(|m| m.name).collect();
        assert!(names.contains(&"proj/top.txt".to_string()), "{:?}", names);
        assert!(names.contains(&"proj/sub/inner.txt".to_string()), "{:?}", names);
        assert!(names.contains(&"loose.txt".to_string()), "{:?}", names);
    }

    /// パスワード付きのメンバーが、違うパスワードを断り、正しいパスワードで中身を返すことを確かめる。
    #[test]
    fn a_password_zip_round_trips_only_with_the_password() {
        let d = tempfile::tempdir().unwrap();
        fs::write(d.path().join("secret.txt"), b"classified").unwrap();
        let out = d.path().join("locked.zip");
        let cancel = AtomicBool::new(false);
        let mut n = |_: &Progress| {};
        let report =
            create_zip(&[d.path().join("secret.txt")], &out, Some("hunter2"), &mut ctl(&cancel, &mut n));
        assert_eq!(report.ok, 1, "{:?}", report.errors);

        let f = fs::File::open(&out).unwrap();
        let mut zip = zip::ZipArchive::new(f).unwrap();
        // 違うパスワードは断る。
        assert!(zip.by_name_decrypt("secret.txt", b"wrong").is_err());
        // 正しいパスワードは中身を返す。
        let mut e = zip.by_name_decrypt("secret.txt", b"hunter2").unwrap();
        let mut got = String::new();
        e.read_to_string(&mut got).unwrap();
        assert_eq!(got, "classified");
    }

    #[test]
    fn encrypted_zip_lists_and_extracts_with_the_password() {
        let d = tempfile::tempdir().unwrap();
        fs::write(d.path().join("secret.txt"), b"classified").unwrap();
        let out = d.path().join("locked.zip");
        let cancel = AtomicBool::new(false);
        let mut n = |_: &Progress| {};
        create_zip(&[d.path().join("secret.txt")], &out, Some("hunter2"), &mut ctl(&cancel, &mut n));

        // 一覧はパスワードなしで作れる（F3 が使う）。zip は、パスワードが必要と判定される。
        assert!(zip_needs_password(&out), "flagged encrypted");
        let names: Vec<String> = list(&out).unwrap().into_iter().map(|m| m.name).collect();
        assert_eq!(names, vec!["secret.txt"], "lists despite encryption");

        // パスワードが無いか違う場合は、エラーを報告し、何も書かない。
        let none = d.path().join("none");
        let r = extract(&out, &[], &none, None, "", &mut ctl(&cancel, &mut n));
        assert!(!r.errors.is_empty(), "no password is refused");
        assert!(!none.join("secret.txt").exists());

        let wrong = d.path().join("wrong");
        let r = extract(&out, &[], &wrong, Some("nope"), "", &mut ctl(&cancel, &mut n));
        assert!(!r.errors.is_empty(), "wrong password is refused");

        // 正しいパスワードは平文を取り出す。
        let ok = d.path().join("ok");
        let r = extract(&out, &[], &ok, Some("hunter2"), "", &mut ctl(&cancel, &mut n));
        assert!(r.errors.is_empty(), "{:?}", r.errors);
        assert_eq!(fs::read_to_string(ok.join("secret.txt")).unwrap(), "classified");
    }

    #[test]
    fn cancelling_a_zip_leaves_no_half_file_behind() {
        let d = tempfile::tempdir().unwrap();
        fs::write(d.path().join("a.txt"), b"data").unwrap();
        let out = d.path().join("x.zip");
        let cancel = AtomicBool::new(true);
        let mut n = |_: &Progress| {};
        create_zip(&[d.path().join("a.txt")], &out, None, &mut ctl(&cancel, &mut n));
        assert!(!out.exists(), "a cancelled zip is cleaned up");
    }

    /// `zip_modify` の操作（追加・削除・名前の変更・同じ名前の置き換え）を、順に確かめる。
    /// 取り消した場合に、元の書庫が変わらないことも確かめる。
    #[test]
    fn zip_modify_adds_deletes_renames_and_replaces() {
        let d = tempfile::tempdir().unwrap();
        let z = make_zip(d.path());
        let names = |z: &Path| -> Vec<String> {
            let mut v: Vec<String> =
                list(z).unwrap().into_iter().map(|m| m.name).collect();
            v.sort();
            v
        };

        // ファイルとディレクトリを、書庫の中の `sub/` の下に追加する。
        fs::write(d.path().join("new.txt"), b"fresh").unwrap();
        fs::create_dir(d.path().join("pack")).unwrap();
        fs::write(d.path().join("pack/one.log"), b"1").unwrap();
        let cancel = AtomicBool::new(false);
        let mut n = |_: &Progress| {};
        let r = zip_modify(
            &z,
            &[],
            &[],
            &[d.path().join("new.txt"), d.path().join("pack")],
            "sub/",
            &mut ctl(&cancel, &mut n),
        );
        assert!(r.errors.is_empty(), "{:?}", r.errors);
        assert!(names(&z).contains(&"sub/new.txt".to_string()), "{:?}", names(&z));
        assert!(names(&z).contains(&"sub/pack/one.log".to_string()));

        // メンバーを1つ削除し、別の1つの名前を変える。
        let mut n = |_: &Progress| {};
        let r = zip_modify(
            &z,
            &["sub/inner.txt".to_string()],
            &[("readme.txt".to_string(), "README.txt".to_string())],
            &[],
            "",
            &mut ctl(&cancel, &mut n),
        );
        assert!(r.errors.is_empty(), "{:?}", r.errors);
        let ns = names(&z);
        assert!(!ns.contains(&"sub/inner.txt".to_string()), "deleted: {ns:?}");
        assert!(ns.contains(&"README.txt".to_string()), "renamed: {ns:?}");
        assert!(!ns.contains(&"readme.txt".to_string()));

        // 既にある名前を追加すると、重複させずに置き換える（書き直しの経路を通る）。
        fs::write(d.path().join("README.txt"), b"replaced body").unwrap();
        let mut n = |_: &Progress| {};
        let r = zip_modify(&z, &[], &[], &[d.path().join("README.txt")], "", &mut ctl(&cancel, &mut n));
        assert!(r.errors.is_empty(), "{:?}", r.errors);
        let count = names(&z).iter().filter(|s| s.as_str() == "README.txt").count();
        assert_eq!(count, 1, "replaced, not duplicated");
        let out = tempfile::tempdir().unwrap();
        let mut n = |_: &Progress| {};
        extract(&z, &["README.txt".to_string()], out.path(), None, "", &mut ctl(&cancel, &mut n));
        assert_eq!(fs::read(out.path().join("README.txt")).unwrap(), b"replaced body");

        // 取り消した書き換えは、書庫を元のまま残す。
        let before = fs::read(&z).unwrap();
        let cancelled = AtomicBool::new(true);
        let mut n = |_: &Progress| {};
        let _ = zip_modify(
            &z,
            &["README.txt".to_string()],
            &[],
            &[],
            "",
            &mut ctl(&cancelled, &mut n),
        );
        assert_eq!(fs::read(&z).unwrap(), before, "cancel never half-writes");
        assert!(!z.with_extension("cian-zip-tmp").exists(), "temp cleaned up");
    }

    /// パスワード付きの zip は断ることを確かめる。AES の書庫に平文を足すと、保護されていないメンバーが、保護されているように見えるためである。
    #[test]
    fn zip_modify_refuses_encrypted_archives() {
        let d = tempfile::tempdir().unwrap();
        fs::write(d.path().join("s.txt"), b"x").unwrap();
        let z = d.path().join("locked.zip");
        let cancel = AtomicBool::new(false);
        let mut n = |_: &Progress| {};
        create_zip(&[d.path().join("s.txt")], &z, Some("pw"), &mut ctl(&cancel, &mut n));
        let mut n = |_: &Progress| {};
        let r = zip_modify(&z, &[], &[], &[d.path().join("s.txt")], "", &mut ctl(&cancel, &mut n));
        assert!(!r.errors.is_empty());
        assert!(r.errors[0].contains("password"), "{:?}", r.errors);
    }

    /// tar も zip と同じ4つの操作で書き換えられることを確かめる。
    #[test]
    fn a_tar_can_be_changed_the_way_a_zip_can() {
        for gz in [false, true] {
            let d = tempfile::tempdir().unwrap();
            let src = d.path().join("tree");
            fs::create_dir_all(src.join("sub")).unwrap();
            fs::write(src.join("keep.txt"), b"keep").unwrap();
            fs::write(src.join("drop.txt"), b"drop").unwrap();
            fs::write(src.join("sub/old.txt"), b"old").unwrap();
            let extra = d.path().join("added.txt");
            fs::write(&extra, b"added").unwrap();

            let name = if gz { "bag.tar.gz" } else { "bag.tar" };
            let at = d.path().join(name);
            let stop = AtomicBool::new(false);
            let mut none = |_: &Progress| {};
            let mut ctl = Ctl { cancel: &stop, on_progress: &mut none };
            let made = create_tar(std::slice::from_ref(&src), &at, gz, &mut ctl);
            assert!(made.errors.is_empty(), "{gz}: {:?}", made.errors);

            let mut ctl = Ctl { cancel: &stop, on_progress: &mut none };
            let r = tar_modify(
                &at,
                &["tree/drop.txt".to_string()],
                &[("tree/sub/old.txt".to_string(), "tree/sub/new.txt".to_string())],
                std::slice::from_ref(&extra),
                "tree/",
                &mut ctl,
            );
            assert!(r.errors.is_empty(), "{gz}: {:?}", r.errors);

            let names: Vec<String> = list(&at).unwrap().into_iter().map(|m| m.name).collect();
            assert!(!names.iter().any(|n| n.ends_with("drop.txt")), "{gz}: dropped {names:?}");
            assert!(names.iter().any(|n| n == "tree/sub/new.txt"), "{gz}: renamed {names:?}");
            assert!(!names.iter().any(|n| n == "tree/sub/old.txt"), "{gz}: old name gone {names:?}");
            assert!(names.iter().any(|n| n == "tree/added.txt"), "{gz}: added {names:?}");
            assert!(names.iter().any(|n| n.ends_with("keep.txt")), "{gz}: kept {names:?}");
        }
    }

    /// 書き直しに失敗しても、元の書庫が残ることを確かめる。
    /// 元の書庫を先に消すと、新しい書庫を書く途中で失敗した場合に、中身がすべて失われる。
    #[test]
    fn a_refused_rewrite_leaves_the_original_alone() {
        let d = tempfile::tempdir().unwrap();
        let src = d.path().join("t");
        fs::create_dir(&src).unwrap();
        fs::write(src.join("a.txt"), b"a").unwrap();
        let at = d.path().join("bag.tar");
        let stop = AtomicBool::new(false);
        let mut none = |_: &Progress| {};
        let mut ctl = Ctl { cancel: &stop, on_progress: &mut none };
        create_tar(&[src], &at, false, &mut ctl);
        let before = fs::read(&at).unwrap();

        // 途中で取り消した場合はエラーを返し、書庫は変わらない。
        let stopped = AtomicBool::new(true);
        let mut ctl = Ctl { cancel: &stopped, on_progress: &mut none };
        let r = tar_modify(&at, &["t/a.txt".to_string()], &[], &[], "", &mut ctl);
        assert!(!r.errors.is_empty(), "it said no");
        assert_eq!(fs::read(&at).unwrap(), before, "and changed nothing");
        assert!(
            !d.path().join("bag.tar.cian-new").exists(),
            "and left no half-written file behind"
        );
    }
}

#[cfg(test)]
mod japanese_names {
    #[test]
    fn a_cp932_name_reads_as_japanese() {
        let raw = encoding_rs::SHIFT_JIS.encode("日本語.txt").0.into_owned();
        assert_eq!(super::member_name("ô·û{îΩ.txt", &raw), "日本語.txt");
        assert_eq!(super::member_name("日本語.txt", "日本語.txt".as_bytes()), "日本語.txt");
        assert_eq!(super::member_name("a/b.txt", b"a/b.txt"), "a/b.txt");
    }
}
