use std::collections::HashSet;
use std::fs;
use std::path::PathBuf;
use std::time::SystemTime;

use anyhow::{Context, Result};

pub mod aiprompt;
pub mod archive;
pub mod attrs;
pub mod auth;
pub mod chatlog;
pub mod clip;
pub mod cloud;
pub mod count;
pub mod dedup;
pub mod diff;
pub mod disk;
pub mod dirdiff;
pub mod du;
pub mod editor;
pub mod fileclip;
pub mod fuzzy;
/// ACL がアクセスを拒否するファイルを、管理者のバックアップ特権で読み書きする。管理者権限でやり直す処理は [`elevate`] にある。
pub mod backup;
pub mod elevate;
pub mod git;
pub mod proc;
pub mod grepedit;
pub mod highlight;
pub mod image;
pub mod inspect;
pub mod log;
pub mod markdown;
pub mod mermaid;
pub mod office;
pub mod ops;
pub mod os;
pub mod outline;
pub mod progress;
pub mod query;
pub mod rename;
pub mod search;
pub mod sharepoint;
pub mod shellwhere;
pub mod stamp;
pub mod substitute;
pub mod test_trash;
pub mod textops;
pub mod svn;
pub mod theme;
pub mod viewer;

#[derive(Debug, Clone)]
pub struct Entry {
    pub name: String,
    /// `name` を小文字にした値である。並べ替えと絞り込みの比較のたびに変換しないよう、読み込み時に1回だけ作る。
    pub name_lower: String,
    pub path: PathBuf,
    pub is_dir: bool,
    /// 大きさ（バイト）である。ディレクトリでは意味を持たず `0` を返す。
    pub len: u64,
    /// 最終更新日時である。ファイルシステムが返さない場合は None である。
    pub modified: Option<SystemTime>,
    /// クラウドのプレースホルダー（一覧に出るがダウンロードしていないファイル。[`crate::cloud`] を参照）である。
    /// 読むとダウンロードが始まるため、多くのファイルを一括で読む処理は飛ばし、ペインは印を付けて表示する。
    pub cloud: bool,
    /// 親のディレクトリへ移る `..` の行の場合に true である。
    /// `..` は移動にだけ使い、マーク・コピー・移動・名前の変更・削除の対象にしない。
    pub is_parent: bool,
}

impl Entry {
    /// `parent` を指す `..` の行を作る。
    fn parent_row(parent: PathBuf) -> Self {
        Self {
            name: "..".to_string(),
            name_lower: "..".to_string(),
            path: parent,
            is_dir: true,
            len: 0,
            modified: None,
            cloud: false,
            is_parent: true,
        }
    }

    /// 平坦表示（展開した階層か検索の結果）の [`Entry`] を作る。名前は起点からの相対パス `rel` で、`\` は `/` で表示する。
    /// 別のフォルダーのファイルを見分けるためである。`stat` に失敗しても項目は外さず、大きさと日時を不明にする。
    pub fn flat(rel: &std::path::Path, path: PathBuf, is_dir: bool) -> Self {
        let name = rel.display().to_string().replace('\\', "/");
        let name_lower = name.to_lowercase();
        let meta = fs::symlink_metadata(&path).ok();
        let len = meta.as_ref().map(|m| m.len()).unwrap_or(0);
        let modified = meta.as_ref().and_then(|m| m.modified().ok());
        let cloud = meta.as_ref().map(cloud::is_placeholder).unwrap_or(false);
        Self { name, name_lower, path, is_dir, len, modified, cloud, is_parent: false }
    }

    /// リモート（SFTP）の一覧の [`Entry`] を、サーバーが返した値から作る（ローカルの `stat` はしない）。
    /// `path` はリモートの絶対パスの文字列で、`is_up` は `..` の行を表す。
    pub fn remote(name: impl Into<String>, remote_path: impl Into<String>, is_dir: bool, size: u64, is_up: bool) -> Self {
        let name = name.into();
        Self {
            name_lower: name.to_lowercase(),
            name,
            path: PathBuf::from(remote_path.into()),
            is_dir,
            len: size,
            modified: None,
            cloud: false,
            is_parent: is_up,
        }
    }
}

/// `DirEntry` から [`Entry`] を作る。Windows の `metadata()` は列挙の結果を使うため、追加の読み込みは無い。
#[cfg(windows)]
fn entry_from_de(de: fs::DirEntry) -> Option<Entry> {
    let name = de.file_name().into_string().ok()?;
    let is_dir = de.file_type().ok()?.is_dir();
    let meta = de.metadata().ok();
    let len = meta.as_ref().map(|m| m.len()).unwrap_or(0);
    let modified = meta.as_ref().and_then(|m| m.modified().ok());
    let cloud = meta.as_ref().map(cloud::is_placeholder).unwrap_or(false);
    let name_lower = name.to_lowercase();
    Some(Entry { name, name_lower, path: de.path(), is_dir, len, modified, cloud, is_parent: false })
}

/// 1件の `(name, path, is_dir)` を `stat` して [`Entry`] を作る。リンクを辿らないよう `symlink_metadata` を使う。
/// `stat` に失敗した場合（壊れたリンクなど）も、大きさと日時を不明にして一覧に出す。
#[cfg(not(windows))]
fn mk_entry((name, path, is_dir): (String, PathBuf, bool)) -> Entry {
    let meta = fs::symlink_metadata(&path).ok();
    let len = meta.as_ref().map(|m| m.len()).unwrap_or(0);
    let modified = meta.as_ref().and_then(|m| m.modified().ok());
    let cloud = meta.as_ref().map(cloud::is_placeholder).unwrap_or(false);
    let name_lower = name.to_lowercase();
    Entry { name, name_lower, path, is_dir, len, modified, cloud, is_parent: false }
}

/// 全項目を `stat` して [`Entry`] を作る。`stat` は待ち時間が長いため、複数のスレッドで同時に呼ぶ。
/// 小さなディレクトリではスレッドを使わない。
#[cfg(not(windows))]
fn stat_entries(raws: Vec<(String, PathBuf, bool)>) -> Vec<Entry> {
    let n = raws.len();
    let threads = std::thread::available_parallelism().map(|p| p.get()).unwrap_or(1).min(8);
    if n < 256 || threads <= 1 {
        return raws.into_iter().map(mk_entry).collect();
    }
    // 連続した区切りで分け、結果をつなぐと readdir の順に戻るようにする。並べ替えの基準の値が同じ項目が、読むたびに入れ替わらないためである。
    let chunk = n.div_ceil(threads);
    let mut buckets: Vec<Vec<(String, PathBuf, bool)>> = (0..threads).map(|_| Vec::new()).collect();
    for (i, r) in raws.into_iter().enumerate() {
        buckets[i / chunk].push(r);
    }
    let mut out: Vec<Entry> = Vec::with_capacity(n);
    std::thread::scope(|s| {
        let handles: Vec<_> = buckets
            .into_iter()
            .map(|b| s.spawn(move || b.into_iter().map(mk_entry).collect::<Vec<Entry>>()))
            .collect();
        for h in handles {
            if let Ok(part) = h.join() {
                out.extend(part);
            }
        }
    });
    out
}

/// バイト数を、小数点以下1桁までの短い表示に変換する。
pub fn human_size(bytes: u64) -> String {
    const UNITS: [&str; 7] = ["B", "K", "M", "G", "T", "P", "E"];
    if bytes < 1024 {
        return format!("{}{}", bytes, UNITS[0]);
    }
    let mut v = bytes as f64;
    let mut unit = 0;
    while v >= 1024.0 && unit < UNITS.len() - 1 {
        v /= 1024.0;
        unit += 1;
    }
    if v < 10.0 {
        format!("{:.1}{}", v, UNITS[unit])
    } else {
        format!("{:.0}{}", v, UNITS[unit])
    }
}

/// 現在の日時を `YYYYMMDD_HHMMSS` で返す。記録ファイルの名前に使う。
pub fn timestamp_compact() -> String {
    chrono::Local::now().format("%Y%m%d_%H%M%S").to_string()
}

/// 日時を利用者の地域の時刻で `YYYY-MM-DD HH:MM` に整形する。夏時間と OS ごとの差は chrono の `Local` に任せる。
pub fn format_time(t: SystemTime) -> String {
    let dt: chrono::DateTime<chrono::Local> = t.into();
    dt.format("%Y-%m-%d %H:%M").to_string()
}

/// [`format_time`] の結果を記録して再利用する。一覧は描画のたびに同じ日時を整形し、地域の時刻の計算を繰り返すためである。
/// スレッドごとに持つためロックは要らず、件数の上限を置いて大量のファイルを開いても増え続けないようにする。
pub fn format_time_cached(t: SystemTime) -> String {
    use std::cell::RefCell;
    use std::collections::HashMap;
    /// どの画面の一覧にも足りる件数の上限である。
    const CAP: usize = 4096;
    thread_local! {
        static SEEN: RefCell<HashMap<u64, String>> = RefCell::new(HashMap::new());
    }
    let key = match t.duration_since(std::time::UNIX_EPOCH) {
        // 表示は分までのため、分の単位の時刻をキーにして記録する。
        Ok(d) => d.as_secs() / 60,
        Err(_) => return format_time(t),
    };
    SEEN.with(|seen| {
        let mut seen = seen.borrow_mut();
        if let Some(s) = seen.get(&key) {
            return s.clone();
        }
        let s = format_time(t);
        if seen.len() >= CAP {
            seen.clear();
        }
        seen.insert(key, s.clone());
        s
    })
}

/// 一覧を並べる基準を表す。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SortKey {
    Name,
    Size,
    Modified,
    Extension,
}

impl SortKey {
    pub fn label(self) -> &'static str {
        match self {
            SortKey::Name => "name",
            SortKey::Size => "size",
            SortKey::Modified => "date",
            SortKey::Extension => "ext",
        }
    }

    /// 並べ方の選択肢に表示する順である。両方の前端が同じ順で表示するために置く。
    pub const ALL: [SortKey; 4] =
        [SortKey::Name, SortKey::Size, SortKey::Modified, SortKey::Extension];
}

/// ペインの一覧の並べ方を持つ。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Sort {
    pub key: SortKey,
    /// true の場合は、大きい順・新しい順・名前の逆順に並べる。
    pub reverse: bool,
}

impl Default for Sort {
    fn default() -> Self {
        Self { key: SortKey::Name, reverse: false }
    }
}

/// ペインが表示している一覧の種類を表す。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PaneView {
    /// 通常のディレクトリで、`reload` が `cwd` を読む。
    Dir,
    /// 展開した階層（branch）か、`cwd` を起点にした検索の結果である。各行の `name` は起点からの相対パスである。
    /// 行は一度だけ渡され、`reload` は行を残す。文字列はペインのタイトルに出す名前（"branch"・"grep: todo" など）である。
    Flat(String),
    /// SFTP で表示するリモートのホストのディレクトリである。行は端末版が取得し、`reload` は行を残す。
    /// `host` はタイトルに出す名前（`user@host` など）、`path` はリモートの作業ディレクトリである。
    Remote { host: String, path: String },
    /// 書庫の中をフォルダーとして表示する。`archive` は書庫のファイル、`sub` は書庫の中のディレクトリである。
    /// `sub` は最上位では `""`、それ以外は `"a/b/"` のように末尾に `/` を付ける。行は端末版がメンバーの一覧から作る。
    Archive { archive: PathBuf, sub: String },
}

impl PaneView {
    /// ローカルのディレクトリでない一覧の場合に true を返す。
    /// true の場合、`reload` は `cwd` を読まずに行を残し、自動の再読み込みも行わない。
    fn is_synthetic(&self) -> bool {
        !matches!(self, PaneView::Dir)
    }
}

#[derive(Debug, Clone)]
pub struct Pane {
    pub cwd: PathBuf,
    /// 通常のディレクトリか、固定した平坦表示・検索の一覧かを表す。
    pub view: PaneView,
    /// 画面に出す一覧で、[`Pane::all_entries`] を [`Pane::filter`] で絞ったものである。
    /// カーソル・マーク・ファイル操作・描画は `entries` を使うため、絞り込むと画面に出ている項目だけが対象になる。
    pub entries: Vec<Entry>,
    /// `cwd` のすべての項目で、絞り込む前のものである。
    pub all_entries: Vec<Entry>,
    /// 一覧を絞る文字列で、大文字と小文字を区別せずに部分一致で比べる。空の場合はすべて表示する。
    pub filter: String,
    /// 表示のマスク（`*.log`、または検索の書式のパターン）である。
    /// [`Self::filter`] と違い、ディレクトリを移っても残る。マスクは外すまで適用し続けるためである。
    pub mask: String,
    /// 名前がドットで始まる項目を表示するかを持つ。初期設定は true である。
    /// 多くのファイラーは隠すため、固定せずに切り替えられるようにしている。
    pub show_hidden: bool,
    /// 一覧の並べ方を持つ。
    pub sort: Sort,
    pub cursor: usize,
    /// 画面の先頭に出す項目の番号である。
    /// カーソルが画面の外へ出る場合だけ表示を動かす。クリックやジャンプのたびに、一覧の表示位置が大きく動くのを防ぐためである。
    pub scroll: usize,
    /// マークした項目を、完全なパスで持つ（再読み込みの後も残る）。
    pub marks: HashSet<PathBuf>,
    /// ペインで最近開いたパスを、新しい順に重複なしで上限まで持つ。
    pub history: Vec<PathBuf>,
    /// `go_back` で離れた場所を新しい順に持つ。ブラウザーの「進む」にあたる。
    /// 新しい場所へ移ると、「進む」の行き先が無くなるため消す。
    pub forward: Vec<PathBuf>,
    /// 最後に読んだときの `cwd` の更新日時である。cian 以外が加えた変更を検知するために使う。
    stamp: Option<SystemTime>,
}

const HISTORY_CAP: usize = 30;

impl Pane {
    pub fn new(cwd: impl Into<PathBuf>) -> Result<Self> {
        // `Path::canonicalize` ではなく `dunce` でパスを正規化する。
        // Windows で `\\?\C:\...` が付くと、タイトルに表示され、ゴミ箱への移動も失敗するためである。
        let cwd = dunce::canonicalize(cwd.into()).context("invalid initial path")?;
        let mut pane = Self {
            cwd,
            view: PaneView::Dir,
            entries: Vec::new(),
            all_entries: Vec::new(),
            filter: String::new(),
            mask: String::new(),
            show_hidden: true,
            sort: Sort::default(),
            cursor: 0,
            scroll: 0,
            marks: HashSet::new(),
            history: Vec::new(),
            forward: Vec::new(),
            stamp: None,
        };
        pane.reload()?;
        pane.cursor_to_first_real();
        Ok(pane)
    }

    fn push_history(&mut self, path: PathBuf) {
        self.history.retain(|p| p != &path);
        self.history.insert(0, path);
        if self.history.len() > HISTORY_CAP {
            self.history.truncate(HISTORY_CAP);
        }
        // 新しい場所へ移ると「進む」の履歴を消す。ブラウザーが別のリンクを開くと「進む」を消すのと同じである。
        self.forward.clear();
    }

    /// `cwd` を通常のディレクトリとして読み直し、平坦表示などを抜けてマークと絞り込みを消す。
    /// ディレクトリへ移る処理はすべて `reread` を通す。処理ごとに消すと、消し忘れた処理で、前のフォルダーのマークが残るためである。
    fn reread(&mut self) -> Result<()> {
        self.view = PaneView::Dir;
        self.marks.clear();
        self.filter.clear();
        self.reload()
    }

    /// `reread` の後、カーソルを最初の実在の項目に置く。
    /// 上の階層へ移る場合は、抜けてきたフォルダーにカーソルを置くため、`arrive` を使わない。
    fn arrive(&mut self) -> Result<()> {
        self.reread()?;
        self.cursor_to_first_real();
        Ok(())
    }

    /// 前に開いたディレクトリへ戻る（`Alt+←`）。
    /// 離れる場所を「進む」の履歴の先頭に足し、`Alt+→` で戻る前の場所へ移れるようにする。
    pub fn go_back(&mut self) -> Result<bool> {
        let Some(prev) = self.history.first().cloned() else { return Ok(false) };
        if !prev.is_dir() {
            // 戻る先のディレクトリが消えていた場合は、履歴から外して false を返す。
            self.history.remove(0);
            return Ok(false);
        }
        let leaving = self.cwd.clone();
        self.history.remove(0);
        self.forward.insert(0, leaving);
        self.cwd = prev;
        self.arrive()?;
        Ok(true)
    }

    /// [`Pane::go_back`] で離れた場所へ、もう一度移る（`Alt+→`）。
    pub fn go_forward(&mut self) -> Result<bool> {
        let Some(next) = self.forward.first().cloned() else { return Ok(false) };
        if !next.is_dir() {
            self.forward.remove(0);
            return Ok(false);
        }
        let leaving = self.cwd.clone();
        self.forward.remove(0);
        self.history.insert(0, leaving);
        self.cwd = next;
        self.arrive()?;
        Ok(true)
    }

    /// `cwd` が最後に読んだ後に変わったかを返す。まずディレクトリの更新日時を比べ、変わらない場合は項目の数を比べる。
    /// NTFS やネットワーク共有では、ファイルを足しても更新日時がすぐ変わらないことがあるためである。
    pub fn is_stale(&self) -> bool {
        // 平坦表示・検索・リモートの一覧は、自動の再読み込みの対象にしない。
        // `cwd` を読み直すと、取得済みの行がすべて消えるためである。
        if self.view.is_synthetic() {
            return false;
        }
        let now = fs::metadata(&self.cwd).ok().and_then(|m| m.modified().ok());
        let mtime_changed = match (now, self.stamp) {
            (Some(a), Some(b)) => a != b,
            // どちらの更新日時も取れない場合は、変化なしとする。変化ありとすると再読み込みを繰り返すためである。
            (None, None) => false,
            _ => true,
        };
        if mtime_changed {
            return true;
        }
        const COUNT_CHECK_MAX: usize = 20_000;
        if self.all_entries.len() <= COUNT_CHECK_MAX {
            if let Ok(rd) = fs::read_dir(&self.cwd) {
                // `read_dir` は `.`・`..` を返さず、`all_entries` は絞り込む前の全項目（隠しファイルを含む）を持つ。
                // そのため、ディレクトリが変わらない間は2つの数が一致する。
                let count = rd.filter(|e| e.is_ok()).count();
                if count != self.all_entries.len() {
                    return true;
                }
            }
        }
        false
    }

    pub fn reload(&mut self) -> Result<()> {
        // 平坦表示・検索・リモートの一覧には読み直すディレクトリが無いため、渡された行を並べ直して絞り直す。
        // 取得済みの行にも、`/` の絞り込みと並べ方を適用するためである。
        if self.view.is_synthetic() {
            self.apply_sort();
            self.apply_filter();
            return Ok(());
        }
        self.stamp = fs::metadata(&self.cwd).ok().and_then(|m| m.modified().ok());
        let rd = fs::read_dir(&self.cwd)
            .with_context(|| format!("read_dir failed: {}", self.cwd.display()))?;
        // Windows では `DirEntry::metadata()` が列挙と同時に大きさと更新日時を返すため、順に読む。
        // Unix では項目ごとに `stat` が要り遅いため、大きさと更新日時の取得を複数のスレッドに分ける。
        #[cfg(windows)]
        {
            self.all_entries = rd.filter_map(|r| r.ok()).filter_map(entry_from_de).collect();
        }
        #[cfg(not(windows))]
        {
            let raws: Vec<(String, PathBuf, bool)> = rd
                .filter_map(|res| res.ok())
                .filter_map(|de| {
                    let name = de.file_name().into_string().ok()?;
                    let is_dir = de.file_type().ok()?.is_dir();
                    Some((name, de.path(), is_dir))
                })
                .collect();
            self.all_entries = stat_entries(raws);
        }
        self.apply_sort();
        self.apply_filter();
        // `cwd` に無くなったパスのマークを消す。絞り込みで隠れた項目のマークを消さないよう、絞り込む前の一覧で比べる。
        // マークが無い場合は、比べるための集合を作らない。
        if !self.marks.is_empty() {
            let live: HashSet<&PathBuf> = self.all_entries.iter().map(|e| &e.path).collect();
            self.marks.retain(|p| live.contains(p));
        }
        Ok(())
    }

    /// `all_entries` を `sort` の順に並べる。
    /// 並べ方と向きによらず、ディレクトリを先頭に置く。ファイルの間にあると、移動先のディレクトリを探しにくいためである。
    fn apply_sort(&mut self) {
        let sort = self.sort;
        self.all_entries.sort_by(|a, b| {
            match (a.is_dir, b.is_dir) {
                (true, false) => return std::cmp::Ordering::Less,
                (false, true) => return std::cmp::Ordering::Greater,
                _ => {}
            }
            // 小文字にした名前を比べ、比べるたびに文字列を作らないようにする。
            let by_name = |x: &Entry, y: &Entry| x.name_lower.cmp(&y.name_lower);
            let ord = match sort.key {
                SortKey::Name => by_name(a, b),
                // 値が同じ場合は名前で比べる。ファイルシステムによらず同じ順に並べるためである。
                SortKey::Size => a.len.cmp(&b.len).then_with(|| by_name(a, b)),
                SortKey::Modified => a.modified.cmp(&b.modified).then_with(|| by_name(a, b)),
                SortKey::Extension => {
                    // 小文字にした名前から拡張子を取り出す。
                    fn ext(e: &Entry) -> &str {
                        std::path::Path::new(&e.name_lower)
                            .extension()
                            .and_then(|x| x.to_str())
                            .unwrap_or("")
                    }
                    ext(a).cmp(ext(b)).then_with(|| by_name(a, b))
                }
            };
            if sort.reverse {
                ord.reverse()
            } else {
                ord
            }
        });
    }

    /// 並べ方を変えて並べ直す。絞り込みは変えない。
    pub fn set_sort(&mut self, sort: Sort) {
        self.sort = sort;
        self.apply_sort();
        self.apply_filter();
    }

    /// Rebuild `entries` from `all_entries` according to `filter` and
    /// `show_hidden`.
    fn apply_filter(&mut self) {
        let needle = self.filter.to_lowercase();
        let mask = mask_matcher(&self.mask);
        let show_hidden = self.show_hidden;
        // リモートと書庫の一覧が持つ `..` の行は、先に取り出す。
        // `..` は移動のための行で、隠しファイル・絞り込み・並べ方の対象にすると上の階層へ戻る手段が消えるためである。
        let up = self.all_entries.iter().find(|e| e.is_parent).cloned();
        let groups = crate::query::terms(&needle);
        let mut entries: Vec<Entry> = self
            .all_entries
            .iter()
            .filter(|e| !e.is_parent)
            .filter(|e| show_hidden || !e.name.starts_with('.'))
            .filter(|e| {
                // 絞り込みの語は `query::terms` で解釈する（`仕事 週報` は両方、`仕事 OR 家` はどちらか）。
                // 端末版の `/` とウィンドウ版の絞り込みが、2語以上でも同じ結果になるようにするためである。
                needle.is_empty() || crate::query::hits_lower(&e.name_lower, &groups)
            })
            // マスクは絞り込みと別の条件で、両方を同時に適用する。
            // マスクでディレクトリを隠すと移動の経路が消えるため、ディレクトリは常に残す。
            .filter(|e| mask.as_ref().map_or(true, |m| e.is_dir || m.matches(&e.name)))
            .cloned()
            .collect();
        // ローカルのディレクトリでは、上の階層へ移る `..` の行を先頭に置く（最上位のディレクトリを除く）。
        // 平坦表示・検索・リモートはローカルのディレクトリではないため、`..` の行を置かない。
        if !self.view.is_synthetic() {
            if let Some(parent) = self.cwd.parent().map(|p| p.to_path_buf()) {
                entries.insert(0, Entry::parent_row(parent));
            }
        } else if let Some(up) = up {
            entries.insert(0, up);
        }
        self.entries = entries;
        if self.cursor >= self.entries.len() {
            self.cursor = self.entries.len().saturating_sub(1);
        }
    }

    /// 一覧を絞り込む。空の文字列を渡すと、すべての項目を表示する。
    pub fn set_filter(&mut self, filter: impl Into<String>) {
        self.filter = filter.into();
        self.apply_filter();
    }

    /// 隠しファイルを表示するかを設定する。
    /// 見方の好みのため、絞り込みと違ってディレクトリを移っても設定を残す。
    pub fn set_show_hidden(&mut self, show: bool) {
        if self.show_hidden != show {
            self.show_hidden = show;
            self.apply_filter();
        }
    }

    /// マスク（`*.log`・`/\.rs$/` など）を設定する。空の文字列を渡すとマスクを外す。
    pub fn set_mask(&mut self, mask: impl Into<String>) {
        self.mask = mask.into();
        self.apply_filter();
    }

    /// 絞り込みを外す。前のフォルダーの絞り込みが残ると、次のフォルダーのファイルが隠れるためである。
    pub fn clear_filter(&mut self) {
        if !self.filter.is_empty() {
            self.filter.clear();
            self.apply_filter();
        }
    }

    /// 一覧がローカルのディレクトリでない場合（平坦表示・検索・書庫の中・サーバー）に true を返す。
    /// ペインの cwd にパスをつなげる処理（反対のペインに合わせた移動など）が、先に確かめるために公開している。
    pub fn is_synthetic_view(&self) -> bool {
        self.view.is_synthetic()
    }

    /// 平坦表示か検索の一覧を表示している間は true を返す。
    pub fn is_flat(&self) -> bool {
        matches!(self.view, PaneView::Flat(_))
    }

    /// 平坦表示の名前を返す（ペインのタイトルに使う）。平坦表示でない場合は None を返す。
    pub fn flat_label(&self) -> Option<&str> {
        match &self.view {
            PaneView::Flat(l) => Some(l),
            _ => None,
        }
    }

    /// SFTP でリモートのホストを表示している間は true を返す。
    pub fn is_remote(&self) -> bool {
        matches!(self.view, PaneView::Remote { .. })
    }

    /// ディレクトリでない表示（平坦表示・検索・リモート）の間は true を返す。
    /// ディレクトリでない表示では、再読み込みは渡された行を残し、移動は呼び出し側が行う。
    pub fn is_synthetic(&self) -> bool {
        self.view.is_synthetic()
    }

    /// リモートのペインの `(host, path)` を返す。タイトルの表示と、端末版が取得先を決めるために使う。
    pub fn remote_view(&self) -> Option<(&str, &str)> {
        match &self.view {
            PaneView::Remote { host, path } => Some((host, path)),
            _ => None,
        }
    }

    /// 一覧にクラウドのプレースホルダーがあるかを返す。
    /// ☁ の列を、プレースホルダーがある一覧にだけ表示するためである。
    pub fn has_cloud(&self) -> bool {
        self.entries.iter().any(|e| e.cloud)
    }

    /// 書庫の中を表示している間は、書庫のファイルと書庫の中のディレクトリを返す。
    /// 書庫の中のディレクトリは、最上位では `""`、それ以外は末尾に `/` を付ける。
    pub fn archive_view(&self) -> Option<(&std::path::Path, &str)> {
        match &self.view {
            PaneView::Archive { archive, sub } => Some((archive, sub)),
            _ => None,
        }
    }

    /// 書庫の中のディレクトリを、端末版がメンバーの一覧から作った行で表示する。
    /// `cwd` は書庫を置いたローカルのディレクトリのままにし、表示を抜けると書庫のあるディレクトリへ戻る。
    pub fn enter_archive(&mut self, archive: PathBuf, sub: String, entries: Vec<Entry>) {
        self.view = PaneView::Archive { archive, sub };
        self.all_entries = entries;
        self.filter.clear();
        self.marks.clear();
        self.cursor = 0;
        self.apply_sort();
        self.apply_filter();
        self.cursor_to_first_real();
    }

    /// `host` のリモートのディレクトリ `path` を、端末版が SFTP で取得した行で表示する。
    /// 各行の `path` はリモートの絶対パスである。新しいディレクトリのため、マークと絞り込みは消す。
    pub fn enter_remote(
        &mut self,
        host: impl Into<String>,
        path: impl Into<String>,
        entries: Vec<Entry>,
    ) {
        self.view = PaneView::Remote { host: host.into(), path: path.into() };
        self.all_entries = entries;
        self.filter.clear();
        self.marks.clear();
        self.cursor = 0;
        self.apply_sort();
        self.apply_filter();
        self.cursor_to_first_real();
    }

    /// 一覧を平坦な行の集まり（展開した階層か検索の結果）に置き換える。
    /// `cwd` は起動元のままにして [`Pane::leave_flat`] で戻れるようにし、各行の `path` は実在のファイルを指す。
    pub fn enter_flat(&mut self, label: impl Into<String>, entries: Vec<Entry>) {
        self.view = PaneView::Flat(label.into());
        self.all_entries = entries;
        self.filter.clear();
        self.marks.clear();
        self.cursor = 0;
        self.apply_sort();
        self.apply_filter();
    }

    /// ディレクトリでない表示（平坦表示・検索・リモート）を抜け、ローカルの `cwd` を読み直す。
    pub fn leave_flat(&mut self) -> Result<()> {
        if self.view.is_synthetic() {
            self.arrive()?;
        }
        Ok(())
    }

    pub fn move_cursor(&mut self, delta: isize) {
        if self.entries.is_empty() {
            return;
        }
        let len = self.entries.len() as isize;
        let next = (self.cursor as isize + delta).clamp(0, len - 1);
        self.cursor = next as usize;
    }

    pub fn enter_selected(&mut self) -> Result<()> {
        if let Some(e) = self.entries.get(self.cursor).cloned() {
            if e.is_dir {
                let prev = self.cwd.clone();
                self.push_history(prev);
                self.cwd = e.path;
                // 平坦表示や検索の一覧からフォルダーへ入ると、平坦表示を抜けて実在のディレクトリを読む。
                self.arrive()?;
            }
        }
        Ok(())
    }

    pub fn go_parent(&mut self) -> Result<()> {
        let parent_owned = self.cwd.parent().map(|p| p.to_path_buf());
        if let Some(parent) = parent_owned {
            let prev = self.cwd.clone();
            // 上の階層でカーソルを置くために、抜けるフォルダーの名前を記録する。
            let came_from = prev.file_name().map(|n| n.to_string_lossy().into_owned());
            self.push_history(prev);
            self.cwd = parent;
            self.reread()?;
            // 上の階層へ移ったら、抜けてきたフォルダーにカーソルを置く。
            // 一覧の先頭に置くと、元のフォルダーへ戻るために目で探し直す必要があるためである。
            match came_from.and_then(|name| self.entries.iter().position(|e| e.name == name)) {
                Some(i) => self.cursor = i,
                None => self.cursor_to_first_real(),
            }
        }
        Ok(())
    }

    /// 外から指定したディレクトリ（`:cd`・`z`・`o`・`O`・ブックマーク・grep の結果）へ移る。絞り込み・マーク・書庫とサーバーの表示は消す。
    /// 並べ方・隠しファイルの設定・履歴は残す。今いるディレクトリを指定した場合は、読み直すだけで履歴に足さない。
    pub fn go_to(&mut self, path: impl Into<PathBuf>) -> Result<()> {
        let path = dunce::canonicalize(path.into()).context("no such directory")?;
        if path == self.cwd && matches!(self.view, PaneView::Dir) {
            return self.reload();
        }
        let prev = self.cwd.clone();
        self.view = PaneView::Dir;
        self.filter.clear();
        self.marks.clear();
        self.push_history(prev);
        self.cwd = path;
        self.arrive()
    }

    pub fn jump_to(&mut self, path: PathBuf) -> Result<()> {
        let prev = self.cwd.clone();
        self.push_history(prev);
        self.cwd = path;
        self.arrive()?;
        Ok(())
    }

    /// カーソルを `..` の行を飛ばした最初の項目に置く。開いた直後に「上の階層」を指さないためである。
    fn cursor_to_first_real(&mut self) {
        self.cursor = self.entries.iter().position(|e| !e.is_parent).unwrap_or(0);
    }

    pub fn selected(&self) -> Option<&Entry> {
        self.entries.get(self.cursor)
    }

    pub fn toggle_mark_at(&mut self, idx: usize) {
        if let Some(e) = self.entries.get(idx) {
            if e.is_parent {
                return; // `..` は移動のための行で、選択の対象にしない
            }
            let p = e.path.clone();
            if !self.marks.remove(&p) {
                self.marks.insert(p);
            }
        }
    }

    pub fn set_mark_at(&mut self, idx: usize) {
        if let Some(e) = self.entries.get(idx) {
            if e.is_parent {
                return;
            }
            self.marks.insert(e.path.clone());
        }
    }

    pub fn is_marked(&self, idx: usize) -> bool {
        self.entries
            .get(idx)
            .map(|e| self.marks.contains(&e.path))
            .unwrap_or(false)
    }

    pub fn clear_marks(&mut self) {
        self.marks.clear();
    }

    pub fn mark_count(&self) -> usize {
        self.marks.len()
    }

    /// マークした項目のパスを返し、マークが無い場合はカーソルの項目のパスを返す。
    /// カーソルが `..` にある場合は空を返す。親のディレクトリを、削除やコピーの対象にしないためである。
    pub fn target_paths(&self) -> Vec<PathBuf> {
        if !self.marks.is_empty() {
            let mut v: Vec<PathBuf> = self.marks.iter().cloned().collect();
            v.sort();
            v
        } else if let Some(e) = self.selected().filter(|e| !e.is_parent) {
            vec![e.path.clone()]
        } else {
            Vec::new()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// マスク（`*.log`）は次のディレクトリへ移っても残り、`/` の絞り込みは消える。
    #[test]
    fn a_mask_survives_a_directory_change_and_a_filter_does_not() {
        let d = tempfile::tempdir().unwrap();
        let root = std::fs::canonicalize(d.path()).unwrap();
        for name in ["app.log", "app.trc", "notes.md"] {
            std::fs::write(root.join(name), "x").unwrap();
        }
        std::fs::create_dir(root.join("sub")).unwrap();
        for name in ["deep.log", "deep.md"] {
            std::fs::write(root.join("sub").join(name), "x").unwrap();
        }
        let mut pane = Pane::new(root.clone()).unwrap();
        let names = |p: &Pane| -> Vec<String> {
            p.entries.iter().filter(|e| !e.is_parent).map(|e| e.name.clone()).collect()
        };

        pane.set_mask("*.log");
        assert_eq!(names(&pane), vec!["sub", "app.log"], "the mask, and the way through");

        // 次のディレクトリへ移ってもマスクは残る。`go_to` が `/` の絞り込みを消すのと逆である。
        pane.go_to(root.join("sub")).unwrap();
        assert_eq!(names(&pane), vec!["deep.log"], "still masked one level down");

        // 空白で区切った複数のマスクは、どれかに一致すればよい。すべてに一致する条件にすると、違う拡張子を並べたときに何も残らないためである。
        pane.go_to(root.clone()).unwrap();
        pane.set_mask("*.log *.trc");
        assert_eq!(names(&pane), vec!["sub", "app.log", "app.trc"]);

        // 絞り込みはマスクの中をさらに絞る。2つの条件を同時に適用する。
        pane.set_filter("trc");
        assert_eq!(names(&pane), vec!["app.trc"]);
        pane.clear_filter();

        // `/…/` は他の入力欄と同じ正規表現として扱う。
        pane.set_mask("/^app\\./");
        assert_eq!(names(&pane), vec!["sub", "app.log", "app.trc"]);

        pane.set_mask("");
        assert_eq!(names(&pane), vec!["sub", "app.log", "app.trc", "notes.md"], "off again");
    }


    /// `names` の普通のファイルを置いた一時ディレクトリと、一時ディレクトリを開いたペインを返す。
    fn pane_with(names: &[&str]) -> (tempfile::TempDir, Pane) {
        let dir = tempfile::tempdir().unwrap();
        for n in names {
            fs::write(dir.path().join(n), b"").unwrap();
        }
        let pane = Pane::new(dir.path()).unwrap();
        (dir, pane)
    }

    /// ペインのパスは、Windows のシェルが扱える形（`\\?\` の付かない形）に保つ。
    /// `\\?\` が付くとタイトルに表示され、ゴミ箱への移動も失敗する。`\\?\` を確かめる部分は、Windows でだけ実行する。
    #[test]
    fn pane_paths_avoid_the_extended_length_prefix() {
        let (_d, pane) = pane_with(&["a.txt"]);
        assert!(pane.cwd.is_absolute(), "cwd should still be absolute");
        assert!(!pane.entries.is_empty());

        #[cfg(windows)]
        {
            assert!(
                !pane.cwd.to_string_lossy().starts_with(r"\\?\"),
                "extended-length prefix leaked into cwd: {:?}",
                pane.cwd
            );
            for e in &pane.entries {
                assert!(
                    !e.path.to_string_lossy().starts_with(r"\\?\"),
                    "extended-length prefix leaked into an entry: {:?}",
                    e.path
                );
            }
        }
    }

    #[test]
    fn sorting_by_size_orders_files_and_keeps_directories_first() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir(dir.path().join("zzz_folder")).unwrap();
        fs::write(dir.path().join("big.bin"), vec![0u8; 3000]).unwrap();
        fs::write(dir.path().join("mid.bin"), vec![0u8; 200]).unwrap();
        fs::write(dir.path().join("small.bin"), b"x").unwrap();
        let mut pane = Pane::new(dir.path()).unwrap();

        pane.set_sort(Sort { key: SortKey::Size, reverse: false });
        assert_eq!(
            names(&pane),
            vec!["zzz_folder", "small.bin", "mid.bin", "big.bin"],
            "directories stay on top even when sorting by size"
        );

        pane.set_sort(Sort { key: SortKey::Size, reverse: true });
        assert_eq!(names(&pane), vec!["zzz_folder", "big.bin", "mid.bin", "small.bin"]);
    }

    #[test]
    fn sorting_by_extension_then_name() {
        let (_d, mut pane) = pane_with(&["b.rs", "a.rs", "c.md"]);
        pane.set_sort(Sort { key: SortKey::Extension, reverse: false });
        // .md が .rs より先で、.rs の中では名前の順に並ぶ。
        assert_eq!(names(&pane), vec!["c.md", "a.rs", "b.rs"]);
    }

    #[test]
    fn sorting_survives_reload_and_composes_with_the_filter() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("big.log"), vec![0u8; 3000]).unwrap();
        fs::write(dir.path().join("small.log"), b"x").unwrap();
        fs::write(dir.path().join("other.txt"), vec![0u8; 900]).unwrap();
        let mut pane = Pane::new(dir.path()).unwrap();

        pane.set_sort(Sort { key: SortKey::Size, reverse: true });
        pane.set_filter("log");
        assert_eq!(names(&pane), vec!["big.log", "small.log"], "sort applies within the filter");

        pane.reload().unwrap();
        assert_eq!(pane.sort.key, SortKey::Size, "reload must not reset the order");
        assert_eq!(names(&pane), vec!["big.log", "small.log"]);
    }

    #[test]
    fn default_order_is_name_ascending_with_directories_first() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir(dir.path().join("zdir")).unwrap();
        fs::write(dir.path().join("a.txt"), b"").unwrap();
        let pane = Pane::new(dir.path()).unwrap();
        assert_eq!(pane.sort, Sort::default());
        assert_eq!(names(&pane), vec!["zdir", "a.txt"]);
    }

    /// cian 以外のプログラムが作ったファイルも、ペインが変化を検知して一覧に出す。
    #[test]
    fn a_pane_notices_its_directory_changing_underneath_it() {
        let (dir, mut pane) = pane_with(&["a.txt"]);
        assert!(!pane.is_stale(), "nothing has happened yet");

        // ファイルシステムによっては更新日時の精度が粗く、すぐに書くと同じ日時になるため、少し待つ。
        std::thread::sleep(std::time::Duration::from_millis(20));
        fs::write(dir.path().join("appeared.txt"), b"x").unwrap();
        assert!(pane.is_stale(), "a new entry should show as stale");

        pane.reload().unwrap();
        assert!(!pane.is_stale(), "reloading clears it");
        assert!(names(&pane).contains(&"appeared.txt".to_string()));

        std::thread::sleep(std::time::Duration::from_millis(20));
        fs::remove_file(dir.path().join("appeared.txt")).unwrap();
        assert!(pane.is_stale(), "a removed entry counts too");
        pane.reload().unwrap();
        assert!(!names(&pane).contains(&"appeared.txt".to_string()));
    }

    /// ファイルを足してもディレクトリの更新日時が変わらない場合も、項目の数で変化を検知する。
    /// NTFS とネットワーク共有では更新日時が変わらないことがあり、F5 まで一覧に出なくなるためである。
    #[test]
    fn a_new_entry_is_noticed_even_when_the_directory_mtime_does_not_move() {
        let (dir, mut pane) = pane_with(&["a.txt"]);
        assert!(!pane.is_stale());
        // ペインが読み込んだときに記録した更新日時である。
        let pinned = fs::metadata(dir.path()).unwrap().modified().unwrap();

        std::thread::sleep(std::time::Duration::from_millis(20));
        fs::write(dir.path().join("b.txt"), b"x").unwrap();
        // OS がディレクトリの更新日時を変えない状況を再現する。
        filetime::set_file_mtime(dir.path(), filetime::FileTime::from_system_time(pinned)).unwrap();

        assert!(
            pane.is_stale(),
            "the new entry must be noticed via the count fallback, not just mtime"
        );
        pane.reload().unwrap();
        assert!(names(&pane).contains(&"b.txt".to_string()));
        // 更新日時が同じままでも、項目の数が一致すれば変化なしと判定する。
        filetime::set_file_mtime(dir.path(), filetime::FileTime::from_system_time(pinned)).unwrap();
        assert!(!pane.is_stale(), "no phantom change once the count agrees again");
    }

    #[test]
    fn hidden_entries_can_be_toggled_and_the_choice_outlives_a_reload() {
        let (_d, mut pane) = pane_with(&["a.txt", ".config", ".env"]);
        assert!(pane.show_hidden, "cian has always shown them; that is the default");
        assert_eq!(names(&pane).len(), 3);

        pane.set_show_hidden(false);
        assert_eq!(names(&pane), vec!["a.txt"]);

        // 隠しファイルの表示は見方の好みのため、絞り込みと違って再読み込みの後も残す。
        pane.reload().unwrap();
        assert_eq!(names(&pane), vec!["a.txt"]);

        pane.set_show_hidden(true);
        assert_eq!(names(&pane).len(), 3);
    }

    #[test]
    fn hiding_composes_with_the_filter() {
        let (_d, mut pane) = pane_with(&["notes.txt", ".notes.swp", "other.md"]);
        pane.set_show_hidden(false);
        pane.set_filter("notes");
        assert_eq!(names(&pane), vec!["notes.txt"], "the dotfile stays hidden");
    }

    /// 一覧の名前を、`..` の行を除いて返す。一時ディレクトリには親があり、`..` の行が常に並ぶためである。
    fn names(pane: &Pane) -> Vec<String> {
        pane.entries.iter().filter(|e| !e.is_parent).map(|e| e.name.clone()).collect()
    }

    /// `..` の行を除いた、実在の項目の数を返す。
    fn real_len(pane: &Pane) -> usize {
        pane.entries.iter().filter(|e| !e.is_parent).count()
    }

    #[test]
    fn a_remote_view_holds_fetched_rows_and_leaves_back_to_the_local_dir() {
        let (dir, mut pane) = pane_with(&["local.txt"]);
        // 端末版が SFTP の一覧から作るのと同じ行（リモートのパス）を作る。
        let rows = vec![
            Entry::flat(std::path::Path::new("etc"), "/etc".into(), true),
            Entry::flat(std::path::Path::new("motd"), "/motd".into(), false),
        ];
        pane.enter_remote("root@web1", "/", rows);

        assert!(pane.is_remote());
        assert_eq!(pane.remote_view(), Some(("root@web1", "/")));
        // リモートではローカルの `..` の行を作らず、cwd を元にした自動の再読み込みもしない。
        assert!(pane.entries.iter().all(|e| !e.is_parent), "no local up-row remotely");
        assert!(!pane.is_stale());
        // 再読み込みは取得済みの行を残す（SFTP の呼び出しは端末版が持つため）。
        pane.reload().unwrap();
        assert_eq!(pane.entries.iter().filter(|e| !e.is_parent).count(), 2);

        // 平坦表示を抜けると、元のローカルのディレクトリへ戻る。
        pane.leave_flat().unwrap();
        assert!(!pane.is_remote());
        assert!(names(&pane).contains(&"local.txt".to_string()));
        assert!(pane.entries.iter().any(|e| e.is_parent), "the local up-row is back");
        let _ = dir;
    }

    /// リモートの一覧の `..` は、並べ方によらず先頭に置き、隠しファイルを隠す設定でも表示する。
    /// `..` は端末版が渡す行だが、ローカルの `..` と同じに見えないと上の階層へ戻れなくなるためである。
    #[test]
    fn a_remote_up_row_stays_first_under_any_sort_and_with_hidden_files_off() {
        let (_dir, mut pane) = pane_with(&["local.txt"]);
        let rows = vec![
            Entry::remote("-early", "/srv/-early", true, 0, false),
            Entry::remote(".dot", "/srv/.dot", true, 0, false),
            Entry::remote("zed", "/srv/zed", true, 0, false),
            Entry::remote("..", "/", true, 0, true),
            Entry::remote("f.txt", "/srv/f.txt", false, 1, false),
        ];
        pane.enter_remote("root@web1", "/srv", rows);
        assert!(pane.entries[0].is_parent, "`..` leads on a name sort");
        assert!(!pane.selected().unwrap().is_parent, "the cursor starts past it");

        pane.set_sort(Sort { key: SortKey::Name, reverse: true });
        assert!(pane.entries[0].is_parent, "and in reverse");
        pane.set_sort(Sort { key: SortKey::Modified, reverse: true });
        assert!(pane.entries[0].is_parent, "and newest-first");

        pane.set_show_hidden(false);
        assert!(pane.entries[0].is_parent, "and with dotfiles hidden");
        assert!(!names(&pane).contains(&".dot".to_string()));
        pane.set_filter("zed");
        assert_eq!(names(&pane), vec!["zed"]);
        assert!(pane.entries[0].is_parent, "a filter keeps the way out");
    }

    #[test]
    fn a_flat_view_shows_relative_paths_has_no_up_row_and_survives_reload() {
        let (dir, mut pane) = pane_with(&["a.txt"]);
        let deep = dir.path().join("src/deep");
        fs::create_dir_all(&deep).unwrap();
        fs::write(deep.join("main.rs"), b"x").unwrap();

        let rows = vec![
            Entry::flat(std::path::Path::new("a.txt"), dir.path().join("a.txt"), false),
            Entry::flat(std::path::Path::new("src/deep/main.rs"), deep.join("main.rs"), false),
        ];
        pane.enter_flat("branch", rows);

        assert!(pane.is_flat());
        assert_eq!(pane.flat_label(), Some("branch"));
        // 平坦表示の行の名前は、起点からの相対パスである。
        // ディレクトリの一覧ではないため、`..` の行は無い。
        assert!(pane.entries.iter().all(|e| !e.is_parent), "no up-row in flat view");
        let mut got = names(&pane);
        got.sort();
        assert_eq!(got, vec!["a.txt", "src/deep/main.rs"]);

        // 平坦表示はディレクトリを元にしないため、古くなったと判定しない。
        // 再読み込みは行を残したまま、並べ替えと絞り込みだけをやり直す。
        assert!(!pane.is_stale());
        pane.reload().unwrap();
        assert_eq!(real_len(&pane), 2, "reload must not throw the flat set away");

        // 絞り込みは、平坦表示の行を相対パスで絞る。
        pane.set_filter("deep");
        assert_eq!(names(&pane), vec!["src/deep/main.rs"]);
        pane.clear_filter();

        // 平坦表示を抜けると、元のディレクトリと `..` の行に戻る。
        pane.leave_flat().unwrap();
        assert!(!pane.is_flat());
        let back = names(&pane);
        assert!(back.contains(&"a.txt".to_string()) && back.contains(&"src".to_string()),
            "back to the real cwd listing: {:?}", back);
        assert!(pane.entries.iter().any(|e| e.is_parent), "the up-row is back");
    }

    #[test]
    fn filter_narrows_and_is_case_insensitive() {
        let (_d, mut pane) = pane_with(&["Alpha.rs", "beta.rs", "gamma.txt"]);
        assert_eq!(real_len(&pane), 3);

        pane.set_filter("RS");
        assert_eq!(names(&pane), vec!["Alpha.rs", "beta.rs"]);

        pane.set_filter("alp");
        assert_eq!(names(&pane), vec!["Alpha.rs"]);
    }

    #[test]
    fn clearing_filter_restores_every_entry() {
        let (_d, mut pane) = pane_with(&["a.txt", "b.txt", "c.md"]);
        pane.set_filter("md");
        assert_eq!(real_len(&pane), 1);
        pane.clear_filter();
        assert_eq!(real_len(&pane), 3);
    }

    #[test]
    fn filter_clamps_cursor_into_range() {
        let (_d, mut pane) = pane_with(&["a.txt", "b.txt", "c.txt"]);
        pane.cursor = 3;
        pane.set_filter("a.txt");
        // 残るのは `..` と一致した1件だけである。
        // カーソルが一覧の末尾より後ろを指したままにならないことを確かめる。
        assert_eq!(real_len(&pane), 1);
        assert_eq!(pane.entries.len(), 2, "`..` plus the match");
        assert!(pane.cursor < pane.entries.len());
    }

    #[test]
    fn no_match_yields_empty_list_and_zero_cursor() {
        let (_d, mut pane) = pane_with(&["a.txt"]);
        pane.set_filter("zzz");
        // 一致が無くても、上の階層へ戻る手段として `..` は残る。
        assert_eq!(real_len(&pane), 0);
        assert_eq!(pane.cursor, 0);
        assert!(pane.selected().map(|e| e.is_parent).unwrap_or(false), "only `..` remains");
        // `..` は操作の対象にならないため、カーソルが `..` にある場合、対象は空になる。
        assert!(pane.target_paths().is_empty());
    }

    /// `o`・`O`・`z`・`:cd`・F5 でディレクトリを移動しても、履歴・マーク・並べ方を消さない。
    /// エンジンの `list` が `Pane` を作り直すと、`h` の履歴が空になるためである。
    #[test]
    fn walking_to_a_directory_keeps_what_belongs_to_the_pane() {
        let (dir, mut pane) = pane_with(&["a.txt", "b.txt"]);
        let below = dir.path().join("sub");
        fs::create_dir(&below).unwrap();
        fs::write(below.join("c.txt"), b"").unwrap();

        pane.sort = Sort { key: SortKey::Size, reverse: true };
        pane.show_hidden = false;
        let from = pane.cwd.clone();

        pane.go_to(&below).unwrap();

        assert_eq!(pane.sort.key, SortKey::Size, "the sort is the pane's, not the directory's");
        assert!(pane.sort.reverse);
        assert!(!pane.show_hidden);
        assert_eq!(pane.history.first(), Some(&from), "where we came from is the history");
        assert!(pane.entries.iter().any(|e| e.name == "c.txt"));
    }

    /// 今いるディレクトリへの移動では、履歴に何も足さない。
    /// 足すと、`h` が今いる場所への移動を候補に出すためである。
    #[test]
    fn going_where_we_already_are_does_not_touch_the_history() {
        let (_d, mut pane) = pane_with(&["a.txt"]);
        let here = pane.cwd.clone();
        pane.go_to(&here).unwrap();
        assert!(pane.history.is_empty(), "no move, no history entry");
        assert!(pane.entries.iter().any(|e| e.name == "a.txt"), "but it did re-read");
    }

    /// reload() は絞り込む前の一覧でマークを整理するため、絞り込み中に隠れた項目のマークも残す。
    #[test]
    fn reload_while_filtered_keeps_marks_on_hidden_entries() {
        let (_d, mut pane) = pane_with(&["keep.txt", "hidden.md"]);
        let hidden = pane
            .all_entries
            .iter()
            .find(|e| e.name == "hidden.md")
            .unwrap()
            .path
            .clone();
        pane.marks.insert(hidden.clone());

        pane.set_filter("keep");
        assert_eq!(names(&pane), vec!["keep.txt"]);

        pane.reload().unwrap();
        assert!(pane.marks.contains(&hidden), "mark on a filtered-out entry was dropped");
    }

    #[test]
    fn filter_survives_reload_but_not_directory_change() {
        let (dir, mut pane) = pane_with(&["a.txt", "b.md"]);
        fs::create_dir(dir.path().join("sub")).unwrap();
        fs::write(dir.path().join("sub").join("inner.txt"), b"").unwrap();

        pane.set_filter("md");
        pane.reload().unwrap();
        assert_eq!(pane.filter, "md", "reload must not drop the filter");

        pane.jump_to(dir.path().join("sub")).unwrap();
        assert_eq!(pane.filter, "", "changing directory must clear the filter");
        assert_eq!(names(&pane), vec!["inner.txt"]);
    }

    #[test]
    fn target_paths_prefers_marks_over_cursor() {
        let (_d, mut pane) = pane_with(&["a.txt", "b.txt"]);
        // 先に `..` の行（0番）から実在の項目へカーソルを移す。
        pane.cursor = 1;
        assert_eq!(pane.target_paths().len(), 1, "falls back to the cursor");
        // set_mark_at は `..` を飛ばすため、1番と2番のマークは2つのファイルに付く。
        pane.set_mark_at(1);
        pane.set_mark_at(2);
        assert_eq!(pane.target_paths().len(), 2);
    }
}

/// cian-core の試験が共用する補助の関数を置く。
#[cfg(test)]
pub(crate) mod testkit {
    /// 試験に要る物（git など）が無い場合に呼ぶ。CI では試験を失敗させる。
    /// CI でも飛ばすと、何も確かめない試験が合格として数えられるためである。
    pub(crate) fn missing(what: &str) {
        assert!(std::env::var_os("CI").is_none(), "{what} を使えないため、試験を実行できない");
        eprintln!("{what} を使えないため、試験を飛ばす");
    }

    /// `dir` を読めない権限にする。権限を無視する root で実行した場合は、元に戻して false を返す。
    #[cfg(unix)]
    pub(crate) fn lock_dir(dir: &std::path::Path) -> bool {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o000)).unwrap();
        let locked = std::fs::read_dir(dir).is_err();
        if !locked {
            unlock_dir(dir);
            missing("読めないフォルダ");
        }
        locked
    }

    /// [`lock_dir`] で変えた権限を戻す。戻さないと、一時ディレクトリを削除できない。
    #[cfg(unix)]
    pub(crate) fn unlock_dir(dir: &std::path::Path) {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
}

#[cfg(test)]
mod format_tests {
    use super::*;
    use std::time::{Duration, UNIX_EPOCH};

    #[test]
    fn human_size_scales_and_stays_short() {
        assert_eq!(human_size(0), "0B");
        assert_eq!(human_size(512), "512B");
        assert_eq!(human_size(1024), "1.0K");
        assert_eq!(human_size(1536), "1.5K");
        assert_eq!(human_size(10 * 1024), "10K");
        assert_eq!(human_size(1024 * 1024), "1.0M");
        assert_eq!(human_size(3 * 1024 * 1024 * 1024), "3.0G");
        // 一覧の大きさの列は固定幅のため、どの大きさでも5文字以内になることを確かめる。
        for n in [0u64, 1, 999, 1023, 1024, u64::MAX] {
            assert!(human_size(n).len() <= 5, "{} -> {}", n, human_size(n));
        }
    }

    /// format_time は時刻を UTC ではなく利用者の地域の時刻で表示する。
    /// UTC の 0時は日本時間の 9時のため、UTC のままだと時と日付がずれる。
    #[test]
    fn format_time_uses_the_local_zone_not_utc() {
        let t = UNIX_EPOCH + Duration::from_secs(1_609_459_200); // UTC の 0時ちょうどを表す値である
        let local = chrono::DateTime::<chrono::Local>::from(t);
        let offset_secs = local.offset().local_minus_utc() as i64;

        let s = format_time(t);
        // OS が返す時差から期待する時刻を計算する。
        // 試験を実行する機械の地域によらず通すためである。
        let expect = chrono::DateTime::<chrono::Utc>::from(t) + chrono::Duration::seconds(offset_secs);
        assert_eq!(s, expect.format("%Y-%m-%d %H:%M").to_string());

        // 時差が +09:00 の地域では、9時と表示されることも確かめる。
        if offset_secs == 9 * 3600 {
            assert_eq!(s, "2021-01-01 09:00", "JST should be UTC+9");
        }
    }

    /// 時差が 0 の機械でも UTC のままの表示を検知するため、`TZ` を日本時間にした子プロセスで確かめる。
    /// Windows では chrono が `TZ` を読まないため、Unix でだけ試験する。
    #[cfg(unix)]
    #[test]
    fn format_time_follows_the_zone_the_process_runs_in() {
        const CHILD: &str = "CIAN_TEST_JST_CHILD";
        if std::env::var_os(CHILD).is_some() {
            let t = UNIX_EPOCH + Duration::from_secs(1_609_459_200);
            assert_eq!(format_time(t), "2021-01-01 09:00");
            return;
        }
        let out = crate::proc::quiet(std::env::current_exe().unwrap())
            .args(["--exact", "format_tests::format_time_follows_the_zone_the_process_runs_in"])
            .env("TZ", "JST-9")
            .env(CHILD, "1")
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&out.stdout);
        // 試験の名前が変わると、子プロセスは0件で成功するため、1件を実行したことも確かめる。
        assert!(out.status.success() && said.contains("1 passed"), "{said}");
    }

    #[test]
    fn format_time_renders_a_sortable_stamp() {
        // UTC の 0時ちょうどを表す値である。
        let t = UNIX_EPOCH + Duration::from_secs(1_609_459_200);
        let s = format_time(t);
        assert_eq!(s.len(), 16, "fixed width for column alignment: {:?}", s);
        assert!(s.starts_with("202"), "{}", s);
        // 機械の地域によらず、表示の形は YYYY-MM-DD HH:MM である。
        let bytes = s.as_bytes();
        assert_eq!(bytes[4], b'-');
        assert_eq!(bytes[7], b'-');
        assert_eq!(bytes[10], b' ');
        assert_eq!(bytes[13], b':');
    }
}

#[cfg(test)]
mod log_destination_tests {
    /// `:%!cmd` が使う `shell_filter` は、バイト列をコマンドに渡し、出力をバイト列のまま返す。
    /// コマンドが失敗した場合は、呼び出し側が元の内容を残せるように、終了コードと理由を返す。
    #[test]
    fn a_filter_moves_bytes_through_a_shell_and_reports_a_refusal() {
        if cfg!(windows) {
            return; // Windows には `sh` が無いため、実行しない
        }
        let d = tempfile::tempdir().unwrap();
        let sh = vec!["/bin/sh".to_string()];

        let r = crate::proc::shell_filter(&sh, "sort", b"b\na\n", d.path()).unwrap();
        assert_eq!(r.code, 0);
        assert_eq!(String::from_utf8_lossy(&r.out), "a\nb\n");

        // Shift_JIS のバイト列は、変換されずにそのまま通る。`tr` は地域の設定によって Shift_JIS の入力をエラーにするため、`cat` で確かめる。
        let sjis = crate::viewer::TextEncoding::ShiftJis.encode("あいう abc\n");
        let r = crate::proc::shell_filter(&sh, "cat", &sjis, d.path()).unwrap();
        assert_eq!(r.out, sjis, "the same bytes came back");
        assert_eq!(
            crate::viewer::TextEncoding::ShiftJis.decode(&r.out),
            "あいう abc\n",
            "and they still read as the Japanese that went in",
        );

        // 内容を変えるコマンドでは、変えた後の内容が返る。
        let r = crate::proc::shell_filter(&sh, "tr a-z A-Z", b"abc\n", d.path()).unwrap();
        assert_eq!(String::from_utf8_lossy(&r.out), "ABC\n");

        // 失敗したコマンドは、失敗したことと理由を返す。
        // 空の内容を返すと、意図して空にしたファイルと区別できないためである。
        let r = crate::proc::shell_filter(&sh, "echo nope >&2; exit 3", b"keep me\n", d.path())
            .unwrap();
        assert_eq!(r.code, 3);
        assert!(r.err.contains("nope"), "stderr is carried: {:?}", r.err);
    }

    /// ログを実行中に始めて止められることと、実際の書き先を返すことを確かめる。
    /// 書き先はプロセス全体で1つのため、試験を分けると、実行の順で結果が変わる。
    #[test]
    fn the_log_says_where_it_went_and_can_be_turned_on_at_runtime() {
        let started_with = crate::log::destination();
        match &started_with {
            // CIAN_LOG を指定しない場合は、ログを書かない。
            None => assert!(!crate::log::enabled(), "no CIAN_LOG, no log"),
            // CIAN_LOG を指定した場合は、書き先がどこでも1行を書ける。
            Some(p) => {
                crate::log::log("a line from the test suite");
                assert!(p.exists(), "the log exists at {}", p.display());
            }
        }

        // 実行中の cian でも、ログを始められることを確かめる。
        // 終了して CIAN_LOG を設定し直すと、起きている不具合を記録できない場合があるためである。
        let d = tempfile::tempdir().unwrap();
        let asked = d.path().join("runtime.log");
        let got = crate::log::start(Some(&asked)).expect("a writable path is taken");
        assert_eq!(got, asked, "a writable path is used as asked");
        assert!(crate::log::enabled());
        crate::log::log("a line written after :log on");
        let body = std::fs::read_to_string(&asked).unwrap();
        assert!(body.contains("after :log on"), "the line landed: {body:?}");
        assert!(body.contains("--- log started ---"), "and the file says when: {body:?}");

        assert_eq!(crate::log::stop(), Some(asked), "stop says where it had been going");
        assert!(!crate::log::enabled(), "off is off");

        // 指定した場所に書けない場合は、同じ名前で一時ディレクトリに書き、実際の書き先を返す。
        // 普通のファイルの下のパスは、どの OS でも作れない。
        let plain = d.path().join("plain");
        std::fs::write(&plain, "x").unwrap();
        let name = format!("cian-log-fallback-{}.log", std::process::id());
        let got = crate::log::start(Some(&plain.join(&name))).expect("一時ディレクトリに書ける");
        crate::log::log("a line that had to go elsewhere");
        let body = std::fs::read_to_string(&got);
        assert_eq!(crate::log::stop(), Some(got.clone()));
        let _ = std::fs::remove_file(&got);
        assert_eq!(got, std::env::temp_dir().join(&name));
        assert!(body.unwrap().contains("had to go elsewhere"), "一時ディレクトリに書いていない");

        // 残りの試験が起動時と同じ状態で動くように、起動時の設定に戻す。
        if let Some(p) = started_with {
            crate::log::start(Some(&p)).unwrap();
        }
    }
}

/// 利用者が入力したマスク（`*.log` などのグロブ）を、cian の検索と同じ正規表現に変換する。
/// 空白で区切ったマスクはどれかに一致すればよく、`/…/` は正規表現としてそのまま使う。
pub fn mask_matcher(mask: &str) -> Option<crate::search::Matcher> {
    let mask = mask.trim();
    if mask.is_empty() {
        return None;
    }
    // `/…/` は他の入力欄と同じ正規表現のため、そのまま渡す。
    if mask.starts_with('/') {
        return crate::search::Matcher::parse(mask).ok();
    }
    let parts: Vec<String> = mask
        .split_whitespace()
        .map(|p| {
            let mut re = String::from("^");
            for c in p.chars() {
                match c {
                    '*' => re.push_str(".*"),
                    '?' => re.push('.'),
                    c => re.push_str(&regex::escape(&c.to_string())),
                }
            }
            re.push('$');
            re
        })
        .collect();
    crate::search::Matcher::parse(&format!("/{}/i", parts.join("|"))).ok()
}

/// `2M`・`500k`・`off` のように書いた転送の上限を、バイト数に変換する。
/// 両前端が同じ文字列を同じ値に読むように、cian-core に置いている。
pub fn parse_rate(text: &str) -> Option<u64> {
    let t = text.trim().to_lowercase();
    let t = t.strip_suffix("/s").unwrap_or(&t).trim().to_string();
    let t = t.strip_suffix("bps").or_else(|| t.strip_suffix('b')).unwrap_or(&t).trim().to_string();
    if t.is_empty() || t == "off" || t == "none" || t == "0" {
        return None;
    }
    let (num, scale) = match t.chars().last()? {
        'k' => (&t[..t.len() - 1], 1_000f64),
        'm' => (&t[..t.len() - 1], 1_000_000f64),
        'g' => (&t[..t.len() - 1], 1_000_000_000f64),
        _ => (t.as_str(), 1f64),
    };
    let n: f64 = num.trim().parse().ok()?;
    if n <= 0.0 {
        return None;
    }
    Some((n * scale) as u64)
}
