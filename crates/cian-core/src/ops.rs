//! ファイルのペインが使うファイル操作をまとめる。
//! どの関数も利用者に問い合わせず、成功・失敗・衝突を返し、上書きや飛ばしの判断は UI の層が行う。

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use fs_extra::dir::{self, CopyOptions as DirCopyOptions};
use fs_extra::file::{self, CopyOptions as FileCopyOptions};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Conflict {
    /// 行き先に同じ名前がある場合は、同じ名前の1件だけを飛ばす。
    Skip,
    /// 行き先に同じ名前があっても、問い合わせずに上書きする。
    Overwrite,
}

#[derive(Debug, Default, Clone)]
pub struct OpReport {
    pub ok: usize,
    pub skipped: usize,
    pub errors: Vec<String>,
    /// 結果の行に添える補足である（転送に使った手段など）。
    /// エラーではない情報を、利用者に表示するために使う。
    pub note: Option<String>,
    /// 権限の不足によるエラーが1件以上ある場合に true になる。
    /// Windows では、管理者として再実行する案内を表示するかの判断に使う。
    pub permission_denied: bool,
}

impl OpReport {
    pub fn merge(&mut self, other: OpReport) {
        self.ok += other.ok;
        self.skipped += other.skipped;
        self.errors.extend(other.errors);
        self.permission_denied |= other.permission_denied;
        if other.note.is_some() {
            self.note = other.note;
        }
    }
    pub fn note_error(&mut self, msg: impl Into<String>) {
        self.errors.push(msg.into());
    }
}

/// `src` の更新日時を `dst` に付ける。利用者は、バックアップの整理や新旧の比較に日時を使うためである。
/// 日時を付けられなくても中身のコピーは正しいため、失敗は無視して操作全体は続ける。
pub fn copy_times(src: &Path, dst: &Path) {
    if let Ok(t) = fs::symlink_metadata(src).and_then(|m| m.modified()) {
        set_mtime(dst, t);
    }
}

/// ファイルとディレクトリの両方に、更新日時を付ける。
/// `File::set_modified` は書き込みで開く必要があり、ディレクトリと読み取り専用のファイルに使えないため、`filetime` を使う。
pub fn set_mtime(path: &Path, t: std::time::SystemTime) {
    let _ = filetime::set_file_mtime(path, filetime::FileTime::from_system_time(t));
}

/// `root` の下の全パスと更新日時を、`root` からの相対パスで返す。移動がコピーと削除に切り替わっても日時を戻せるように、転送の前に取る。
/// ディレクトリは中に書き込むと日時が変わるため、ファイルを先に、ディレクトリを深い順に後へ並べる。
pub fn times_of(root: &Path) -> Vec<(PathBuf, std::time::SystemTime)> {
    let mut files = Vec::new();
    let mut dirs = Vec::new();
    if !root.is_dir() {
        if let Ok(t) = fs::metadata(root).and_then(|m| m.modified()) {
            files.push((PathBuf::new(), t));
        }
        return files;
    }
    let mut queue = vec![PathBuf::new()];
    let mut at = 0;
    while at < queue.len() {
        let rel = queue[at].clone();
        at += 1;
        if let Ok(t) = fs::metadata(root.join(&rel)).and_then(|m| m.modified()) {
            dirs.push((rel.clone(), t));
        }
        let Ok(rd) = fs::read_dir(root.join(&rel)) else { continue };
        for e in rd.flatten() {
            let child = rel.join(e.file_name());
            let p = root.join(&child);
            if p.is_dir() && !p.is_symlink() {
                queue.push(child);
            } else if let Ok(t) = fs::symlink_metadata(&p).and_then(|m| m.modified()) {
                files.push((child, t));
            }
        }
    }
    dirs.reverse();
    files.extend(dirs);
    files
}

/// [`times_of`] が取った日時を、行き先の `root` の下に付け直す。
pub fn apply_times(dst_root: &Path, times: &[(PathBuf, std::time::SystemTime)]) {
    for (rel, t) in times {
        let p = if rel.as_os_str().is_empty() { dst_root.to_path_buf() } else { dst_root.join(rel) };
        set_mtime(&p, *t);
    }
}

/// 2つのパスがディスク上で同じファイルかを、文字列ではなくファイルシステムに問い合わせて返す。
/// リンク・大文字小文字を区別しないボリューム・途中の `.` で、同じファイルの書き方が複数あるためである。
fn same_file(a: &Path, b: &Path) -> bool {
    match (a.canonicalize(), b.canonicalize()) {
        (Ok(a), Ok(b)) => a == b,
        // まだ存在しない行き先は、元のファイルと同じではない。
        _ => false,
    }
}

/// `src` を `dest_dir` に置けない場合に、理由を返す（既に同じ場所にある・フォルダを自分の中に入れる）。
/// 置けないまま続けると、コピーではファイルの中身が空になり、移動では元のファイルが消える。
pub fn cannot_place(src: &Path, dest_dir: &Path) -> Option<String> {
    if same_file(src, &dest_for(src, dest_dir)) {
        return Some(format!("{} は同じ場所です。自分自身にはコピーできません", src.display()));
    }
    let inside = |a: &Path, b: &Path| a.starts_with(b);
    let (d, s) = (dest_dir.canonicalize().ok(), src.canonicalize().ok());
    if src.is_dir()
        && (inside(dest_dir, src) || matches!((&d, &s), (Some(d), Some(s)) if inside(d, s)))
    {
        return Some(format!("{} を自分自身の中へは入れられません", src.display()));
    }
    None
}

fn dest_for(src: &Path, dest_dir: &Path) -> PathBuf {
    let name = src
        .file_name()
        .map(|s| s.to_os_string())
        .unwrap_or_default();
    dest_dir.join(name)
}

/// 1件を名前を保って `dest_dir` へコピーする。
/// `false` は、行き先に既にあり、衝突の決まりにより残したことを表す。
pub fn copy_one(src: &Path, dest_dir: &Path, on_conflict: Conflict) -> Result<bool> {
    transfer_one(src, dest_dir, on_conflict, false)
}

/// `srcs` を `dest_dir` へコピーした場合に新しく生まれる行き先を返す。既にある行き先は除く。コピーの取り消しで、前からあったファイルを削除しないためである。
/// コピーの後では全部が存在して区別できないため、作業の前に求める。
pub fn copy_creates(srcs: &[PathBuf], dest_dir: &Path) -> Vec<PathBuf> {
    srcs.iter()
        .filter(|src| src.file_name().is_some())
        .map(|src| dest_for(src, dest_dir))
        .filter(|root| !root.exists())
        .collect()
}

/// `srcs` のうち、行き先に同じ名前が既にあるものを返す。
/// 確認のダイアログで「重複を飛ばす」か「上書き」かを決める前に、衝突の件数を見せるために使う。
pub fn clashes(srcs: &[PathBuf], dest_dir: &Path) -> Vec<PathBuf> {
    srcs.iter()
        .filter(|src| src.file_name().is_some())
        .filter(|src| dest_for(src, dest_dir).exists())
        .cloned()
        .collect()
}

/// `copy_one` と同じだが、元のファイルを残さない。
pub fn move_one(src: &Path, dest_dir: &Path, on_conflict: Conflict) -> Result<bool> {
    transfer_one(src, dest_dir, on_conflict, true)
}

/// `copy_one` と `move_one` の共通の処理である。違いは `moving` で選ぶ呼び出しと、失敗の文の動詞だけである。
fn transfer_one(
    src: &Path,
    dest_dir: &Path,
    on_conflict: Conflict,
    moving: bool,
) -> Result<bool> {
    let target = dest_for(src, dest_dir);

    // 行き先が元と同じ場所の場合と、フォルダを自分の中に入れる場合は断る。
    // 同じファイルへのコピーは行き先を書き込みで開いた時点で中身が空になり、自分の中へのコピーは終わらないためである。
    if same_file(src, &target) {
        anyhow::bail!("{} は同じ場所です。自分自身にはコピーできません", src.display());
    }
    if src.is_dir() && dest_dir.starts_with(src) {
        anyhow::bail!("{} を自分自身の中へは入れられません", src.display());
    }

    if target.exists() && on_conflict == Conflict::Skip {
        return Ok(false);
    }
    // 更新日時は作業の前に読む。
    // 移動がコピーと削除に切り替わった場合、作業の後では元が消えて読めないためである。
    let times = times_of(src);
    let verb = if moving { "move" } else { "copy" };
    if src.is_dir() {
        let mut opts = DirCopyOptions::new();
        opts.overwrite = on_conflict == Conflict::Overwrite;
        opts.copy_inside = false;
        let done = if moving {
            dir::move_dir(src, dest_dir, &opts)
        } else {
            dir::copy(src, dest_dir, &opts)
        };
        done.with_context(|| {
            format!("{verb} dir {} -> {}", src.display(), dest_dir.display())
        })?;
    } else {
        let mut opts = FileCopyOptions::new();
        opts.overwrite = on_conflict == Conflict::Overwrite;
        let done = if moving {
            file::move_file(src, &target, &opts)
        } else {
            file::copy(src, &target, &opts)
        };
        done.with_context(|| {
            format!("{verb} file {} -> {}", src.display(), target.display())
        })?;
    }
    apply_times(&target, &times);
    Ok(true)
}

/// 削除が対象をどう片付けるかを表す。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeleteMode {
    /// OS のゴミ箱（Finder のゴミ箱・Windows の Recycle Bin）へ移し、誤って削除した場合に戻せるようにする。
    /// `d` は1回のキー操作で削除できるため、初期設定はゴミ箱である。
    Trash,
    /// すぐに削除する。元に戻せない。
    Permanent,
}

pub fn delete_one(src: &Path, mode: DeleteMode) -> Result<()> {
    match mode {
        DeleteMode::Trash => trash::delete(src)
            .with_context(|| format!("move to trash: {}", src.display()))?,
        DeleteMode::Permanent => {
            if src.is_dir() {
                fs::remove_dir_all(src).with_context(|| format!("rm -r {}", src.display()))?;
            } else {
                fs::remove_file(src).with_context(|| format!("rm {}", src.display()))?;
            }
        }
    }
    Ok(())
}

pub fn rename_in_place(src: &Path, new_name: &str) -> Result<PathBuf> {
    let parent = src
        .parent()
        .with_context(|| format!("no parent for {}", src.display()))?;
    let dest = parent.join(new_name);
    // 行き先の名前が既にあれば断る。ただし、大文字小文字だけが違う同じファイルは通す。
    // `fs::rename` は問い合わせずに上書きし、別のファイルを元に戻せない形で消すためである。
    if dest.symlink_metadata().is_ok() && !same_file(src, &dest) {
        anyhow::bail!("{} は既にあります", dest.display());
    }
    fs::rename(src, &dest)
        .with_context(|| format!("rename {} -> {}", src.display(), dest.display()))?;
    Ok(dest)
}

/// 一括リネームが断る理由である。cian-core は理由の種類だけを返し、利用者に表示する文は前端が作る。
/// cian-core が日本語の文を作ると、英語の画面にも日本語で表示されるためである。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refused {
    /// 新しい名前のファイルが既にあり、一括リネームの対象にも入っていない。続けると、既にあるファイルが消える。
    Exists(String),
    /// 2つのファイルに、同じ新しい名前が指定されている。続けると、後の1件が前の1件を消す。
    Duplicate(String),
    /// OS が名前の変更に失敗した。権限の不足や、ファイルシステムで使えない名前などである。
    Failed { name: String, why: String },
}

impl std::fmt::Display for Refused {
    /// 理由を英語の文で書く。日本語で表示する前端は、[`Refused`] の種類から文を作る。
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Refused::Exists(name) => write!(f, "{name} already exists"),
            Refused::Duplicate(name) => write!(f, "two names go to {name}"),
            Refused::Failed { name, why } => write!(f, "{name}: {why}"),
        }
    }
}

/// 一括リネームを行う。全件を一時的な名前に変えてから、新しい名前に変える。`a` と `b` の名前を入れ替える指定も、処理できるようにするためである。
/// 新しい名前が、対象ではない既存のファイルか、ほかの1件と重なる場合は、始める前に断る。
pub fn rename_batch(dir: &Path, pairs: &[(String, String)]) -> Result<usize, Refused> {
    use std::collections::HashSet;
    let moving_away: HashSet<&str> = pairs.iter().map(|(from, _)| from.as_str()).collect();
    let mut seen: HashSet<&str> = HashSet::new();
    for (_, to) in pairs {
        if !seen.insert(to.as_str()) {
            return Err(Refused::Duplicate(to.clone()));
        }
        if dir.join(to).symlink_metadata().is_ok() && !moving_away.contains(to.as_str()) {
            return Err(Refused::Exists(to.clone()));
        }
    }
    let mut staged: Vec<(PathBuf, PathBuf)> = Vec::new();
    for (n, (from, _)) in pairs.iter().enumerate() {
        let tmp = dir.join(format!(".cian-rename-{}-{}", std::process::id(), n));
        if let Err(e) = fs::rename(dir.join(from), &tmp) {
            for (orig, t) in &staged {
                let _ = fs::rename(t, orig);
            }
            return Err(Refused::Failed { name: from.clone(), why: e.to_string() });
        }
        staged.push((dir.join(from), tmp));
    }
    let mut done = 0usize;
    for ((orig, tmp), (_, to)) in staged.iter().zip(pairs) {
        if let Err(e) = fs::rename(tmp, dir.join(to)) {
            // 新しい名前に変えられなかった1件を、元の名前に戻す。後に続く項目は、一時的な名前のまま残る。
            let _ = fs::rename(tmp, orig);
            return Err(Refused::Failed { name: to.clone(), why: e.to_string() });
        }
        done += 1;
    }
    Ok(done)
}

/// `path` の先頭の UTF-8 の BOM を、隣の一時ファイルと rename で外す。
/// `Some(true)` は外した、`Some(false)` は無かった、`None` は UTF-16 の BOM のため残したことを表す。
pub fn strip_utf8_bom(path: &Path) -> Result<Option<bool>> {
    let bytes = fs::read(path).with_context(|| format!("read {}", path.display()))?;
    if bytes.starts_with(&[0xFF, 0xFE]) || bytes.starts_with(&[0xFE, 0xFF]) {
        return Ok(None);
    }
    if !bytes.starts_with(&[0xEF, 0xBB, 0xBF]) {
        return Ok(Some(false));
    }
    let tmp = path.with_extension("cian-bom-tmp");
    fs::write(&tmp, &bytes[3..]).with_context(|| format!("write {}", tmp.display()))?;
    fs::rename(&tmp, path).with_context(|| format!("replace {}", path.display()))?;
    Ok(Some(true))
}

pub fn create_file(parent: &Path, name: &str) -> Result<PathBuf> {
    let p = parent.join(name);
    if p.exists() {
        anyhow::bail!("既にあります: {}", p.display());
    }
    fs::File::create(&p).with_context(|| format!("touch {}", p.display()))?;
    Ok(p)
}

pub fn create_dir(parent: &Path, name: &str) -> Result<PathBuf> {
    let p = parent.join(name);
    if p.exists() {
        anyhow::bail!("既にあります: {}", p.display());
    }
    fs::create_dir(&p).with_context(|| format!("mkdir {}", p.display()))?;
    Ok(p)
}

/// `mkdir` を行い、`parents` が true なら `mkdir -p` として親も作る。`spec` は `a/b/c` のように区切りを含んでよい。
/// `parents` が false なら最後以外は存在している必要があり、true なら既にあるディレクトリをエラーにしない。
pub fn make_dir(parent: &Path, spec: &str, parents: bool) -> Result<PathBuf> {
    let p = parent.join(spec);
    if parents {
        fs::create_dir_all(&p).with_context(|| format!("mkdir -p {}", p.display()))?;
    } else {
        if p.exists() {
            anyhow::bail!("既にあります: {}（無視するには -p を付けます）", p.display());
        }
        fs::create_dir(&p).with_context(|| format!("mkdir {}", p.display()))?;
    }
    Ok(p)
}

/// `touch` を行う。ファイルが無ければ作り、あれば更新日時を今にする。
pub fn touch(parent: &Path, name: &str) -> Result<PathBuf> {
    let p = parent.join(name);
    let existed = p.exists();
    let f = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&p)
        .with_context(|| format!("touch {}", p.display()))?;
    if existed {
        // 既にあったファイルだけ更新日時を進める。
        // 新しく作ったファイルは、作った時点で今の日時を持つためである。
        f.set_modified(std::time::SystemTime::now())
            .with_context(|| format!("touch {}", p.display()))?;
    }
    Ok(p)
}

/// 一方のペインが `was` から `now` へ移ったとき、もう一方のペインの移り先を同じ動きから求める。
/// 上下の階層への移動ではない場合は `NotAStep` を返す。両前端の動作を同じにするため、cian-core に置く。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MirrorStep {
    /// 移り先がある。もう一方のペインも移る。
    Go(PathBuf),
    /// 上下の階層への移動だが、もう一方のペインの側に移り先が無い。
    Missing(PathBuf),
    /// 上下の階層への移動ではないため、もう一方のペインは移らない。
    NotAStep,
}

pub fn mirror_step(was: &Path, now: &Path, other: &Path) -> MirrorStep {
    let target = if let Ok(down) = now.strip_prefix(was) {
        other.join(down)
    } else if let Ok(up) = was.strip_prefix(now) {
        let mut t = other.to_path_buf();
        for _ in up.components() {
            match t.parent() {
                Some(p) => t = p.to_path_buf(),
                None => break,
            }
        }
        t
    } else {
        return MirrorStep::NotAStep;
    };
    if target.is_dir() {
        MirrorStep::Go(target)
    } else {
        MirrorStep::Missing(target)
    }
}

/// `cwd` から見て `word` を補完できるパスを、入力された書き方のまま返す。ディレクトリには末尾に `/` を付け、次の Tab で中へ進めるようにする。
/// 両前端が同じ補完をするように cian-core に置く（端末版は直接、ウィンドウ版はエンジン経由で呼ぶ）。
pub fn path_completions(cwd: &Path, word: &str) -> Vec<String> {
    let typed = PathBuf::from(word);
    // 探すディレクトリと、最後の要素のうち入力済みの部分を求める。
    let (dir, stem, shown) = if word.ends_with('/') || word.ends_with('\\') {
        (cwd.join(&typed), String::new(), word.to_string())
    } else {
        let parent = typed.parent().map(Path::to_path_buf).unwrap_or_default();
        let stem = typed
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        let shown = match word.rfind(['/', '\\']) {
            Some(i) => word[..=i].to_string(),
            None => String::new(),
        };
        (cwd.join(parent), stem, shown)
    };
    let Ok(rd) = fs::read_dir(&dir) else { return Vec::new() };
    let mut out: Vec<String> = rd
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            if !name.starts_with(&stem) {
                return None;
            }
            let slash = if e.path().is_dir() { "/" } else { "" };
            Some(format!("{shown}{name}{slash}"))
        })
        .collect();
    out.sort();
    out
}

/// 既にあるパスの更新日時とアクセス日時を、作らず開かずに今にする。
/// [`touch`] はファイルを開いて作ることもあり、ディレクトリを開けないため、`filetime` で日時だけを変える。
pub fn touch_now(path: &Path) -> Result<()> {
    let now = filetime::FileTime::now();
    filetime::set_file_times(path, now, now)
        .with_context(|| format!("touch {}", path.display()))
}

/// 全件に同じ衝突の決まりを当てて、まとめてコピーする。
pub fn copy_many(srcs: &[PathBuf], dest_dir: &Path, on_conflict: Conflict) -> OpReport {
    let mut report = OpReport::default();
    for src in srcs {
        match copy_one(src, dest_dir, on_conflict) {
            Ok(true) => report.ok += 1,
            Ok(false) => report.skipped += 1,
            Err(e) => report.note_error(format!("{}: {}", src.display(), e)),
        }
    }
    report
}

pub fn move_many(srcs: &[PathBuf], dest_dir: &Path, on_conflict: Conflict) -> OpReport {
    let mut report = OpReport::default();
    for src in srcs {
        match move_one(src, dest_dir, on_conflict) {
            Ok(true) => report.ok += 1,
            Ok(false) => report.skipped += 1,
            Err(e) => report.note_error(format!("{}: {}", src.display(), e)),
        }
    }
    report
}

pub fn delete_many(srcs: &[PathBuf], mode: DeleteMode) -> OpReport {
    let mut report = OpReport::default();
    for src in srcs {
        match delete_one(src, mode) {
            Ok(()) => report.ok += 1,
            // `{e:#}` で原因まで表示する。`{e}` では一番外側の説明しか出ず、
            // 権限の不足とゴミ箱が無いボリュームを利用者が区別できないためである。
            Err(e) => report.note_error(format!("{}: {:#}", src.display(), e)),
        }
    }
    report
}

#[cfg(test)]
mod transfer_tests {
    use super::*;

    /// 同じフォルダの中へのコピーは、中身を空にせずに断る。
    /// 2つのペインが同じフォルダを表示していると、`c` を押下するだけで起きる操作である。
    #[test]
    fn a_copy_onto_itself_is_refused_rather_than_emptying_the_file() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("note.txt");
        std::fs::write(&f, b"sample 1").unwrap();

        let err = copy_one(&f, d.path(), Conflict::Overwrite).unwrap_err();
        assert!(err.to_string().contains("自分自身"), "says what is wrong: {err}");
        assert_eq!(std::fs::read(&f).unwrap(), b"sample 1", "and the file is untouched");

        let err = move_one(&f, d.path(), Conflict::Overwrite).unwrap_err();
        assert!(err.to_string().contains("自分自身"), "a move is the same mistake");
        assert!(f.exists(), "still there");
    }

    /// ディレクトリを自分の中へ入れる操作も断る。断らないとコピーが終わらない。
    #[test]
    fn a_directory_is_refused_a_home_inside_itself() {
        let d = tempfile::tempdir().unwrap();
        let inner = d.path().join("outer/inner");
        std::fs::create_dir_all(&inner).unwrap();

        let err = copy_one(&d.path().join("outer"), &inner, Conflict::Overwrite).unwrap_err();
        assert!(err.to_string().contains("自分自身"), "says so: {err}");
    }
}

#[cfg(test)]
mod make_touch_tests {
    use super::*;

    #[test]
    fn mkdir_p_creates_a_chain_and_tolerates_existing() {
        let d = tempfile::tempdir().unwrap();
        let made = make_dir(d.path(), "a/b/c", true).unwrap();
        assert!(made.is_dir());
        assert!(d.path().join("a/b/c").is_dir());
        // -p を付けると、2回実行してもエラーにならない。
        assert!(make_dir(d.path(), "a/b/c", true).is_ok());
    }

    #[test]
    fn plain_mkdir_needs_the_parent_and_refuses_an_existing_dir() {
        let d = tempfile::tempdir().unwrap();
        // 親がまだ無い場合、-p の無い mkdir は失敗する。
        assert!(make_dir(d.path(), "x/y", false).is_err());
        make_dir(d.path(), "x", false).unwrap();
        make_dir(d.path(), "x/y", false).unwrap();
        // 既にあるディレクトリは、-p が無ければ断る。
        assert!(make_dir(d.path(), "x", false).is_err());
    }

    #[test]
    fn touch_creates_then_bumps_the_mtime() {
        let d = tempfile::tempdir().unwrap();
        let p = touch(d.path(), "note.txt").unwrap();
        assert!(p.is_file());
        // もう一度 touch しても中身は残る（追記で開き、何も書かない）。
        fs::write(&p, b"keep me").unwrap();
        let before = fs::metadata(&p).unwrap().modified().unwrap();
        // 更新日時を明らかに古くしてから touch し、日時が進んだことを確かめる。
        // Windows では日時を変えるハンドルが書き込み可能である必要があるため、書き込みで開く。
        let old = before - std::time::Duration::from_secs(120);
        fs::OpenOptions::new().write(true).open(&p).unwrap().set_modified(old).unwrap();
        touch(d.path(), "note.txt").unwrap();
        let after = fs::metadata(&p).unwrap().modified().unwrap();
        assert!(after > old, "mtime moved forward");
        assert_eq!(fs::read(&p).unwrap(), b"keep me", "contents untouched");
    }

    #[test]
    fn copy_creates_names_only_what_is_not_there_yet() {
        let src = tempfile::tempdir().unwrap();
        let dst = tempfile::tempdir().unwrap();
        fs::write(src.path().join("new.txt"), b"a").unwrap();
        fs::write(src.path().join("clash.txt"), b"b").unwrap();
        fs::create_dir(src.path().join("tree")).unwrap();
        // 行き先に既にあるファイルは、コピーの取り消しで削除してはいけない。
        fs::write(dst.path().join("clash.txt"), b"theirs").unwrap();

        let srcs = vec![
            src.path().join("new.txt"),
            src.path().join("clash.txt"),
            src.path().join("tree"),
        ];
        let made = copy_creates(&srcs, dst.path());
        assert_eq!(
            made,
            vec![dst.path().join("new.txt"), dst.path().join("tree")],
            "the pre-existing name is left out, in source order"
        );
    }
}

#[cfg(test)]
mod renaming {
    use super::*;

    #[test]
    fn a_rename_never_replaces_another_file() {
        let d = tempfile::tempdir().unwrap();
        fs::write(d.path().join("a.txt"), "AAA").unwrap();
        fs::write(d.path().join("b.txt"), "BBB").unwrap();
        assert!(rename_in_place(&d.path().join("a.txt"), "b.txt").is_err());
        assert_eq!(fs::read_to_string(d.path().join("b.txt")).unwrap(), "BBB");
        assert_eq!(fs::read_to_string(d.path().join("a.txt")).unwrap(), "AAA");
    }

    /// 改名が権限で失敗した場合は、「既にあります」ではなく権限の理由で断る。Unix でだけ試験する。
    /// Windows ではディレクトリの読み取り専用属性が改名を止めず、権限の失敗を作れないためである。
    #[cfg(unix)]
    #[test]
    fn a_rename_that_fails_for_permission_is_not_reported_as_a_name_clash() {
        use std::os::unix::fs::PermissionsExt;
        let d = tempfile::tempdir().unwrap();
        let ro = d.path().join("readonly");
        fs::create_dir(&ro).unwrap();
        fs::write(ro.join("stay.txt"), "stay").unwrap();
        fs::set_permissions(&ro, fs::Permissions::from_mode(0o500)).unwrap();

        let err = rename_in_place(&ro.join("stay.txt"), "moved.txt").unwrap_err();
        // 変更後の名前のファイルは無いため、「既にあります」と断ると誤りになる。
        assert!(!ro.join("moved.txt").exists(), "変更後の名前のファイルが作られている");
        let said = format!("{err:#}");
        assert!(
            !said.contains("既にあります"),
            "権限の失敗を名前の衝突として報告している: {said}"
        );

        // 権限の失敗だと判定できないと、呼び出し側が管理者権限でのやり直しを案内できない。
        assert!(crate::elevate::is_permission_denied(&err), "権限の失敗と判定できない: {said}");

        // 一時ディレクトリを削除できるように、権限を戻す。
        fs::set_permissions(&ro, fs::Permissions::from_mode(0o700)).unwrap();
    }

    /// 大文字と小文字だけを変える改名で、一覧に出る名前が変わることを確かめる。
    /// macOS と Windows では、名前が変わらなくても新しい名前で開けるため、一覧の名前を比べる。
    #[test]
    fn only_the_case_can_change() {
        let d = tempfile::tempdir().unwrap();
        fs::write(d.path().join("Report.txt"), "r").unwrap();
        let to = rename_in_place(&d.path().join("Report.txt"), "report.txt").unwrap();
        assert_eq!(fs::read_to_string(to).unwrap(), "r");
        let names: Vec<String> = fs::read_dir(d.path())
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, ["report.txt"]);
    }

    /// 一括リネームで `a↔b` の入れ替えが通ることを確かめる。
    /// 名前だけでは入れ替わったか分からないため、中身まで比べる。
    #[test]
    fn a_batch_can_swap_two_names() {
        let d = tempfile::tempdir().unwrap();
        fs::write(d.path().join("a.txt"), "A の中身").unwrap();
        fs::write(d.path().join("b.txt"), "B の中身").unwrap();
        let pairs = vec![
            ("a.txt".to_string(), "b.txt".to_string()),
            ("b.txt".to_string(), "a.txt".to_string()),
        ];
        assert_eq!(rename_batch(d.path(), &pairs), Ok(2));
        assert_eq!(fs::read_to_string(d.path().join("a.txt")).unwrap(), "B の中身");
        assert_eq!(fs::read_to_string(d.path().join("b.txt")).unwrap(), "A の中身");
        // 一時名が残っていない。
        let left: Vec<String> = fs::read_dir(d.path())
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .filter(|n| n.starts_with(".cian-rename-"))
            .collect();
        assert!(left.is_empty(), "一時名が残っている: {left:?}");
    }

    /// 一括リネームの対象ではないファイルを、上書きしないことを確かめる。
    #[test]
    fn a_batch_refuses_to_clobber_a_bystander() {
        let d = tempfile::tempdir().unwrap();
        fs::write(d.path().join("a.txt"), "A").unwrap();
        fs::write(d.path().join("keep.txt"), "通行人").unwrap();
        let pairs = vec![("a.txt".to_string(), "keep.txt".to_string())];
        assert_eq!(rename_batch(d.path(), &pairs), Err(Refused::Exists("keep.txt".into())));
        assert_eq!(fs::read_to_string(d.path().join("keep.txt")).unwrap(), "通行人");
        assert!(d.path().join("a.txt").exists(), "断った場合、元のファイルは変わらない");
    }

    /// 2つのファイルに同じ新しい名前を指定した場合は、始める前に断ることを確かめる。
    #[test]
    fn a_batch_refuses_two_names_going_to_one() {
        let d = tempfile::tempdir().unwrap();
        fs::write(d.path().join("a.txt"), "A").unwrap();
        fs::write(d.path().join("b.txt"), "B").unwrap();
        let pairs = vec![
            ("a.txt".to_string(), "same.txt".to_string()),
            ("b.txt".to_string(), "same.txt".to_string()),
        ];
        assert_eq!(rename_batch(d.path(), &pairs), Err(Refused::Duplicate("same.txt".into())));
        assert!(d.path().join("a.txt").exists() && d.path().join("b.txt").exists(), "どちらの名前も変わらない");
    }
}
