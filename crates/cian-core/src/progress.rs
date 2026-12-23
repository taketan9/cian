//! 時間のかかるファイル操作を、進捗を通知しながら実行し、途中で中止できるようにする。
//! 大きなファイルの途中でも進捗と中止を反映するため、1つのファイルを塊に分けてコピーする。

use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use anyhow::{Context, Result};

use crate::ops::{Conflict, OpReport};

/// コピーに使う塊の大きさである。遅いボリュームでも、中止がすぐ反映される大きさにしている。
const CHUNK: usize = 1024 * 1024;

/// 実行中の操作がどこまで進んだかを持つ。
#[derive(Debug, Clone, Default)]
pub struct Progress {
    pub bytes_done: u64,
    pub bytes_total: u64,
    pub files_done: usize,
    pub files_total: usize,
    /// いま処理しているエントリの名前を、表示のために持つ。
    pub current: String,
}

impl Progress {
    /// 進み具合を 0.0〜1.0 で返す。バイト数の合計が分かる場合はバイト数で測る。
    pub fn fraction(&self) -> f32 {
        if self.bytes_total > 0 {
            (self.bytes_done as f64 / self.bytes_total as f64) as f32
        } else if self.files_total > 0 {
            self.files_done as f32 / self.files_total as f32
        } else {
            0.0
        }
    }
}

/// 操作が進捗を通知し、中止の指示を受けるために使う値をまとめて持つ。
pub struct Ctl<'a> {
    pub cancel: &'a AtomicBool,
    pub on_progress: &'a mut dyn FnMut(&Progress),
}

impl Ctl<'_> {
    fn stopped(&self) -> bool {
        self.cancel.load(Ordering::Relaxed)
    }
}

/// `root` の下の通常のファイルを、`root` からの相対パスと組にして返す。
/// `root` がファイルの場合は、相対パスが空のエントリを1つ返す。
fn walk(root: &Path) -> Vec<(PathBuf, PathBuf)> {
    if !root.is_dir() {
        return vec![(root.to_path_buf(), PathBuf::new())];
    }
    let mut out = Vec::new();
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(rd) = fs::read_dir(&dir) else { continue };
        for e in rd.flatten() {
            let p = e.path();
            // シンボリックリンクの先のディレクトリには降りない。
            // リンクが輪になっている場合に、走査が終わらなくなるためである。
            if p.is_dir() && !p.is_symlink() {
                stack.push(p);
            } else {
                let rel = p.strip_prefix(root).unwrap_or(&p).to_path_buf();
                out.push((p, rel));
            }
        }
    }
    out
}

/// `paths` の合計の大きさを、進捗バーの分母のために返す。
pub fn total_size(paths: &[PathBuf]) -> u64 {
    paths
        .iter()
        .flat_map(|p| walk(p))
        .filter_map(|(abs, _)| fs::metadata(abs).ok())
        .map(|m| m.len())
        .sum()
}

/// 1つのファイルを塊に分けてコピーし、途中で中止した場合は `false` を返す。
/// 中止した場合は書きかけのコピー先を削除する。途中までのファイルを、利用者が完全なコピーと取り違えないためである。
fn copy_file(src: &Path, dst: &Path, ctl: &mut Ctl, p: &mut Progress) -> Result<bool> {
    if let Some(parent) = dst.parent() {
        fs::create_dir_all(parent)
            .with_context(|| format!("create {}", parent.display()))?;
    }
    let mut r = fs::File::open(src).with_context(|| format!("open {}", src.display()))?;
    let mut w = fs::File::create(dst).with_context(|| format!("create {}", dst.display()))?;
    let mut buf = vec![0u8; CHUNK];
    loop {
        if ctl.stopped() {
            drop(w);
            let _ = fs::remove_file(dst);
            return Ok(false);
        }
        let n = r.read(&mut buf).with_context(|| format!("read {}", src.display()))?;
        if n == 0 {
            break;
        }
        w.write_all(&buf[..n]).with_context(|| format!("write {}", dst.display()))?;
        p.bytes_done += n as u64;
        (ctl.on_progress)(p);
    }
    // 権限の複製は失敗しても無視する。中身のコピーが成功していれば、コピー全体を失敗にしないためである。
    if let Ok(meta) = fs::metadata(src) {
        let _ = fs::set_permissions(dst, meta.permissions());
    }
    // コピー元の日時をコピー先に移す。コピーした時刻ではなく、中身を更新した日時を残すためである。
    crate::ops::copy_times(src, dst);
    Ok(true)
}

/// `root` の下のディレクトリを、`root` からの相対パスで深い順に返す。中のファイルを書くと親の日時が変わるためである。
/// `root` がファイルの場合は空を返す。
fn dirs_deepest_first(root: &Path) -> Vec<PathBuf> {
    if !root.is_dir() {
        return Vec::new();
    }
    let mut out = vec![PathBuf::new()];
    let mut at = 0;
    while at < out.len() {
        let rel = out[at].clone();
        at += 1;
        let Ok(rd) = fs::read_dir(root.join(&rel)) else { continue };
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() && !p.is_symlink() {
                out.push(rel.join(e.file_name()));
            }
        }
    }
    out.reverse();
    out
}

/// `srcs` を `dest_dir` へコピーし、進捗を通知して中止の指示に従う。
pub fn copy_many(
    srcs: &[PathBuf],
    dest_dir: &Path,
    on_conflict: Conflict,
    ctl: &mut Ctl,
) -> OpReport {
    let mut report = OpReport::default();
    let mut p = Progress {
        bytes_total: total_size(srcs),
        files_total: srcs.iter().flat_map(|s| walk(s)).count(),
        ..Default::default()
    };
    for src in srcs {
        if ctl.stopped() {
            break;
        }
        let Some(name) = src.file_name() else {
            report.note_error(format!("{}: has no name", src.display()));
            continue;
        };
        if let Some(why) = crate::ops::cannot_place(src, dest_dir) {
            report.note_error(why);
            continue;
        }
        let root = dest_dir.join(name);
        if root.exists() && on_conflict == Conflict::Skip {
            report.skipped += 1;
            continue;
        }
        let mut failed = false;
        // 読めないフォルダは、何も無いフォルダではなく失敗として記録する。
        // 読み飛ばして成功と報告すると、移動がコピーしていないコピー元まで削除するためである。
        for rel in dirs_deepest_first(src) {
            if fs::read_dir(src.join(&rel)).is_err() {
                report.note_error(format!("{}: cannot be read", src.join(&rel).display()));
                failed = true;
            }
        }
        for (abs, rel) in walk(src) {
            if ctl.stopped() {
                break;
            }
            let dst = if rel.as_os_str().is_empty() { root.clone() } else { root.join(&rel) };
            p.current = abs.display().to_string();
            (ctl.on_progress)(&p);
            match copy_file(&abs, &dst, ctl, &mut p) {
                Ok(true) => p.files_done += 1,
                // 中止された場合は、失敗を記録せずに止める。
                Ok(false) => break,
                Err(e) => {
                    if crate::elevate::is_permission_denied(&e) {
                        report.permission_denied = true;
                    }
                    report.note_error(format!("{}: {}", abs.display(), e));
                    failed = true;
                }
            }
        }
        // ディレクトリの日時は、`root` の下に何も書かなくなってから、深い順に移す。
        // 中のファイルを書くたびに、ディレクトリの日時が変わるためである。
        if !failed && !ctl.stopped() {
            for rel in dirs_deepest_first(src) {
                // 空のフォルダもコピー先に作成する。中にファイルが無いため、ファイルのコピーでは作成されない。
                let _ = fs::create_dir_all(root.join(&rel));
                crate::ops::copy_times(&src.join(&rel), &root.join(&rel));
            }
            report.ok += 1;
        }
    }
    report
}

/// `srcs` を `dest_dir` へ移動する。まず、同じボリュームの中ならすぐ終わる、名前の変更を試す。
/// 名前の変更が失敗した場合（多くは別のファイルシステム）は、コピーしてからコピー元を削除する。
pub fn move_many(
    srcs: &[PathBuf],
    dest_dir: &Path,
    on_conflict: Conflict,
    ctl: &mut Ctl,
) -> OpReport {
    let mut report = OpReport::default();
    let mut slow = Vec::new();
    for src in srcs {
        if ctl.stopped() {
            break;
        }
        let Some(name) = src.file_name() else { continue };
        if let Some(why) = crate::ops::cannot_place(src, dest_dir) {
            report.note_error(why);
            continue;
        }
        let target = dest_dir.join(name);
        if target.exists() {
            if on_conflict == Conflict::Skip {
                report.skipped += 1;
                continue;
            }
            // フォルダをフォルダの上に移動する場合は、コピーと同じく中身を統合する。
            // 移動先を先に削除すると、移動先にだけあったファイルが失われるためである。
            if target.is_dir() && src.is_dir() {
                slow.push(src.clone());
                continue;
            }
            let _ = if target.is_dir() {
                fs::remove_dir_all(&target)
            } else {
                fs::remove_file(&target)
            };
        }
        match fs::rename(src, &target) {
            Ok(()) => report.ok += 1,
            Err(_) => slow.push(src.clone()),
        }
    }
    if slow.is_empty() {
        return report;
    }
    // 別のボリュームへ移す分は、進捗を通知しながらコピーし、コピーできたものだけコピー元を削除する。
    let copied = copy_many(&slow, dest_dir, Conflict::Overwrite, ctl);
    let had_errors = !copied.errors.is_empty();
    report.merge(copied);
    if !ctl.stopped() && !had_errors {
        for src in &slow {
            let r = if src.is_dir() { fs::remove_dir_all(src) } else { fs::remove_file(src) };
            if let Err(e) = r {
                report.note_error(format!("{}: copied but not removed: {}", src.display(), e));
            }
        }
    }
    report
}

/// `srcs` を削除し、エントリの間で進捗を通知する。
pub fn delete_many(
    srcs: &[PathBuf],
    mode: crate::ops::DeleteMode,
    ctl: &mut Ctl,
) -> OpReport {
    let mut report = OpReport::default();
    let mut p = Progress { files_total: srcs.len(), ..Default::default() };
    for src in srcs {
        if ctl.stopped() {
            break;
        }
        p.current = src.display().to_string();
        (ctl.on_progress)(&p);
        match crate::ops::delete_one(src, mode) {
            Ok(()) => report.ok += 1,
            Err(e) => report.note_error(format!("{}: {}", src.display(), e)),
        }
        p.files_done += 1;
        (ctl.on_progress)(&p);
    }
    report
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ops::Conflict;

    fn nil(_: &Progress) {}

    fn ctl<'a>(cancel: &'a AtomicBool, f: &'a mut dyn FnMut(&Progress)) -> Ctl<'a> {
        Ctl { cancel, on_progress: f }
    }

    fn mtime(p: &Path) -> std::time::SystemTime {
        fs::metadata(p).unwrap().modified().unwrap()
    }

    /// コピーがコピー元の日時をファイルとディレクトリの両方に移すことを確かめる。
    /// ディレクトリの日時は中に書くたびに変わるため、中身より先に移しても残らない。
    #[test]
    fn a_copy_keeps_the_dates_it_copied() {
        let src = tempfile::tempdir().unwrap();
        let dst = tempfile::tempdir().unwrap();
        fs::create_dir_all(src.path().join("d/deeper")).unwrap();
        fs::write(src.path().join("d/a.txt"), b"a").unwrap();
        fs::write(src.path().join("d/deeper/b.txt"), b"b").unwrap();

        // 日時は過去の別々の値にする。すべてに現在の日時が付く誤りを検知するためである。
        let base = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000_000);
        let want: Vec<(PathBuf, std::time::SystemTime)> = [
            ("d/deeper/b.txt", 30),
            ("d/a.txt", 20),
            ("d/deeper", 10),
            ("d", 0),
        ]
        .iter()
        .map(|(rel, off)| {
            let t = base + std::time::Duration::from_secs(*off);
            crate::ops::set_mtime(&src.path().join(rel), t);
            (PathBuf::from(rel), t)
        })
        .collect();

        let cancel = AtomicBool::new(false);
        let mut n = nil;
        let report = copy_many(
            &[src.path().join("d")],
            dst.path(),
            Conflict::Skip,
            &mut ctl(&cancel, &mut n),
        );
        assert!(report.errors.is_empty(), "{:?}", report.errors);

        for (rel, t) in &want {
            let at = dst.path().join(rel);
            assert_eq!(
                mtime(&at),
                *t,
                "{} came out with the date of the copy, not of the file",
                rel.display()
            );
        }
    }

    /// `:cp` と比較画面のコピーは `copy_many` を通らず `ops::copy_one` を使う。
    /// `ops::copy_one` の経路でも、日時が移ることを確かめる。
    #[test]
    fn the_other_copy_path_keeps_the_dates_too() {
        let src = tempfile::tempdir().unwrap();
        let dst = tempfile::tempdir().unwrap();
        fs::create_dir(src.path().join("d")).unwrap();
        fs::write(src.path().join("d/a.txt"), b"a").unwrap();
        let base = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_100_000_000);
        let (tf, td) = (base, base + std::time::Duration::from_secs(5));
        crate::ops::set_mtime(&src.path().join("d/a.txt"), tf);
        crate::ops::set_mtime(&src.path().join("d"), td);

        crate::ops::copy_one(&src.path().join("d"), dst.path(), Conflict::Skip).unwrap();

        assert_eq!(mtime(&dst.path().join("d/a.txt")), tf, "the file lost its date");
        assert_eq!(mtime(&dst.path().join("d")), td, "the directory lost its date");
    }

    #[test]
    fn copies_a_tree_and_reports_progress_along_the_way() {
        let src = tempfile::tempdir().unwrap();
        let dst = tempfile::tempdir().unwrap();
        fs::create_dir(src.path().join("d")).unwrap();
        fs::write(src.path().join("d/a.bin"), vec![7u8; 300_000]).unwrap();
        fs::write(src.path().join("d/b.bin"), vec![7u8; 200_000]).unwrap();

        let cancel = AtomicBool::new(false);
        let mut seen: Vec<u64> = Vec::new();
        let mut f = |p: &Progress| seen.push(p.bytes_done);
        let report = copy_many(
            &[src.path().join("d")],
            dst.path(),
            Conflict::Skip,
            &mut ctl(&cancel, &mut f),
        );

        assert!(report.errors.is_empty(), "{:?}", report.errors);
        assert_eq!(report.ok, 1);
        assert_eq!(fs::read(dst.path().join("d/a.bin")).unwrap().len(), 300_000);
        assert_eq!(fs::read(dst.path().join("d/b.bin")).unwrap().len(), 200_000);

        // 進捗が途中の値を経て進むことを確かめる。途中の報告が無く、最後に1回だけ報告する誤りを検知するためである。
        assert!(seen.len() > 2, "expected several updates, got {}", seen.len());
        assert!(seen.windows(2).all(|w| w[1] >= w[0]), "progress went backwards");
        assert_eq!(*seen.last().unwrap(), 500_000);
    }

    /// 大きなファイルのコピーの途中で中止が反映され、書きかけのファイルが残らないことを確かめる。
    #[test]
    fn cancelling_stops_partway_and_leaves_no_half_file() {
        let src = tempfile::tempdir().unwrap();
        let dst = tempfile::tempdir().unwrap();
        let big = src.path().join("big.bin");
        fs::write(&big, vec![0u8; CHUNK * 8]).unwrap();

        let cancel = AtomicBool::new(false);
        let mut hits = 0;
        let mut f = |_: &Progress| {
            hits += 1;
            if hits == 2 {
                // 利用者がコピーの途中で Esc を押下した場合と同じ状態を作る。
                cancel.store(true, Ordering::Relaxed);
            }
        };
        let report = copy_many(&[big], dst.path(), Conflict::Skip, &mut ctl(&cancel, &mut f));

        assert!(report.errors.is_empty(), "cancelling is not an error: {:?}", report.errors);
        assert_eq!(report.ok, 0, "an abandoned copy did not succeed");
        assert!(
            !dst.path().join("big.bin").exists(),
            "a partial file must not be left looking complete"
        );
    }

    #[test]
    fn skip_and_overwrite_are_honoured() {
        let src = tempfile::tempdir().unwrap();
        let dst = tempfile::tempdir().unwrap();
        fs::write(src.path().join("f.txt"), b"new").unwrap();
        fs::write(dst.path().join("f.txt"), b"old").unwrap();
        let cancel = AtomicBool::new(false);
        let mut n = nil;

        let r = copy_many(
            &[src.path().join("f.txt")],
            dst.path(),
            Conflict::Skip,
            &mut ctl(&cancel, &mut n),
        );
        assert_eq!(r.skipped, 1);
        assert_eq!(fs::read(dst.path().join("f.txt")).unwrap(), b"old");

        let r = copy_many(
            &[src.path().join("f.txt")],
            dst.path(),
            Conflict::Overwrite,
            &mut ctl(&cancel, &mut n),
        );
        assert_eq!(r.ok, 1);
        assert_eq!(fs::read(dst.path().join("f.txt")).unwrap(), b"new");
    }

    #[test]
    fn moving_within_a_volume_renames_and_removes_the_source() {
        let root = tempfile::tempdir().unwrap();
        let src = root.path().join("from");
        let dst = root.path().join("to");
        fs::create_dir_all(&src).unwrap();
        fs::create_dir_all(&dst).unwrap();
        fs::write(src.join("x.txt"), b"data").unwrap();

        let cancel = AtomicBool::new(false);
        let mut n = nil;
        let r = move_many(&[src.join("x.txt")], &dst, Conflict::Skip, &mut ctl(&cancel, &mut n));

        assert_eq!(r.ok, 1);
        assert!(dst.join("x.txt").exists());
        assert!(!src.join("x.txt").exists(), "the source must be gone");
    }

    #[test]
    fn total_size_counts_a_whole_tree() {
        let d = tempfile::tempdir().unwrap();
        fs::create_dir(d.path().join("sub")).unwrap();
        fs::write(d.path().join("a"), vec![0u8; 10]).unwrap();
        fs::write(d.path().join("sub/b"), vec![0u8; 25]).unwrap();
        assert_eq!(total_size(&[d.path().to_path_buf()]), 35);
    }

    #[test]
    fn fraction_prefers_bytes_and_never_divides_by_zero() {
        let p = Progress { bytes_done: 1, bytes_total: 4, ..Default::default() };
        assert!((p.fraction() - 0.25).abs() < 1e-6);
        // 削除のようにバイト数の合計が無い場合は、エントリの数で進み具合を測る。
        let p = Progress { files_done: 1, files_total: 2, ..Default::default() };
        assert!((p.fraction() - 0.5).abs() < 1e-6);
        assert_eq!(Progress::default().fraction(), 0.0);
    }
}

#[cfg(test)]
mod placing {
    //! 2つのペインが同じフォルダを開いている場合と、フォルダを自分の中へ移す場合を試す。
    //! `c`（コピー）で中身が空にならず、`m`（移動）でファイルが消えないことを確かめる。
    use super::*;
    use crate::ops::Conflict;

    fn run(f: impl FnOnce(&mut Ctl) -> OpReport) -> OpReport {
        let cancel = AtomicBool::new(false);
        let mut nil = |_: &Progress| {};
        let mut c = Ctl { cancel: &cancel, on_progress: &mut nil };
        f(&mut c)
    }

    #[test]
    fn a_file_copied_or_moved_onto_itself_survives() {
        let d = tempfile::tempdir().unwrap();
        let a = d.path().join("a.txt");
        fs::write(&a, b"eight by").unwrap();
        let r = run(|c| copy_many(std::slice::from_ref(&a), d.path(), Conflict::Overwrite, c));
        assert_eq!(r.ok, 0);
        assert_eq!(r.errors.len(), 1);
        assert_eq!(fs::read(&a).unwrap(), b"eight by");
        let r = run(|c| move_many(std::slice::from_ref(&a), d.path(), Conflict::Overwrite, c));
        assert_eq!(r.ok, 0);
        assert!(a.exists(), "a move onto itself must not delete it");
    }

    #[test]
    fn a_folder_is_not_moved_into_itself() {
        let d = tempfile::tempdir().unwrap();
        let src = d.path().join("src");
        fs::create_dir_all(src.join("sub")).unwrap();
        fs::write(src.join("keep.txt"), b"x").unwrap();
        let r = run(|c| move_many(std::slice::from_ref(&src), &src.join("sub"), Conflict::Skip, c));
        assert_eq!(r.ok, 0);
        assert_eq!(fs::read(src.join("keep.txt")).unwrap(), b"x");
    }

    #[test]
    fn moving_a_folder_over_a_folder_merges_like_a_copy() {
        let d = tempfile::tempdir().unwrap();
        let (from, to) = (d.path().join("from"), d.path().join("to"));
        fs::create_dir_all(from.join("x")).unwrap();
        fs::create_dir_all(to.join("x")).unwrap();
        fs::write(from.join("x/new.txt"), b"n").unwrap();
        fs::write(to.join("x/only_here.txt"), b"o").unwrap();
        let r = run(|c| move_many(&[from.join("x")], &to, Conflict::Overwrite, c));
        assert!(r.errors.is_empty(), "{:?}", r.errors);
        assert!(to.join("x/only_here.txt").exists(), "what only the destination had is kept");
        assert!(to.join("x/new.txt").exists());
        assert!(!from.join("x").exists());
    }
}

#[cfg(test)]
mod whole_trees {
    use super::*;
    use crate::ops::Conflict;

    fn run(f: impl FnOnce(&mut Ctl) -> OpReport) -> OpReport {
        let cancel = AtomicBool::new(false);
        let mut nil = |_: &Progress| {};
        let mut c = Ctl { cancel: &cancel, on_progress: &mut nil };
        f(&mut c)
    }

    #[test]
    fn empty_folders_are_copied() {
        let (s, d) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        fs::create_dir_all(s.path().join("t/empty")).unwrap();
        fs::write(s.path().join("t/a.txt"), b"a").unwrap();
        let r = run(|c| copy_many(&[s.path().join("t")], d.path(), Conflict::Skip, c));
        assert!(r.errors.is_empty());
        assert!(d.path().join("t/empty").is_dir());
    }

    /// 読めないフォルダ `t/secret` と、読めるファイル `t/plain.txt` を持つコピー元を作る。
    /// 読めないフォルダを作れない場合（root で実行した場合）は `None` を返す。
    #[cfg(unix)]
    fn source_with_an_unreadable_folder() -> Option<(tempfile::TempDir, PathBuf)> {
        let s = tempfile::tempdir().unwrap();
        let secret = s.path().join("t/secret");
        fs::create_dir_all(&secret).unwrap();
        fs::write(secret.join("x.txt"), b"x").unwrap();
        fs::write(s.path().join("t/plain.txt"), b"p").unwrap();
        crate::testkit::lock_dir(&secret).then_some((s, secret))
    }

    #[cfg(unix)]
    #[test]
    fn a_copy_reports_a_folder_it_cannot_read() {
        let Some((s, secret)) = source_with_an_unreadable_folder() else { return };
        let d = tempfile::tempdir().unwrap();
        let r = run(|c| copy_many(&[s.path().join("t")], d.path(), Conflict::Skip, c));
        crate::testkit::unlock_dir(&secret);
        assert_eq!(r.ok, 0);
        assert!(r.errors.iter().any(|e| e.contains("cannot be read")), "{:?}", r.errors);
    }

    /// コピーできないフォルダがある場合に、移動がコピー元の削除を始めないことを確かめる。
    /// 移動先に同じ名前のフォルダを置くと、別のボリュームへの移動と同じ、コピーしてから削除する処理になる。
    #[cfg(unix)]
    #[test]
    fn an_unreadable_folder_stops_a_move_from_deleting_it() {
        let Some((s, secret)) = source_with_an_unreadable_folder() else { return };
        let d = tempfile::tempdir().unwrap();
        fs::create_dir(d.path().join("t")).unwrap();
        let r = run(|c| move_many(&[s.path().join("t")], d.path(), Conflict::Overwrite, c));
        crate::testkit::unlock_dir(&secret);
        assert_eq!(r.ok, 0);
        assert!(d.path().join("t/plain.txt").exists(), "コピーしてから削除する処理を通っていない");
        // 削除を始めると、読めないフォルダの削除に失敗し、「copied but not removed」が記録される。
        assert!(!r.errors.is_empty(), "読めないフォルダを報告していない");
        assert!(!r.errors.iter().any(|e| e.contains("not removed")), "{:?}", r.errors);
        assert!(s.path().join("t/plain.txt").exists(), "コピー元が削除されている");
        assert!(secret.join("x.txt").exists(), "コピーしていないファイルが削除されている");
    }
}
