//! あいまい検索の選択画面を持つ。コマンドの一覧（`C` と `:palette`）と、移動先の一覧（`Z` と `:jump`）である。
//! ファイルの検索（`:files`）と最近のファイルも同じ画面を使い、並べ替えは [`cian_core::fuzzy`] で行う。

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use super::*;

/// 検索のスレッドが一度に渡すパスの件数である。小さいほど、最初の結果が画面に出るまでが短い。
/// 小さすぎると、速いディスクで受け渡しの回数が増えて遅くなる。
const FILE_SCAN_BATCH: usize = 512;

/// 検索を打ち切る件数である。1字入力するたびに全部の行を並べ替えるため、件数が増えるほど入力が遅くなる。
const FILE_SCAN_CAP: usize = 50_000;

/// ファイルの検索の状態である。選択画面を開いたまま、別スレッドがディレクトリをたどる。
pub(crate) struct FileScan {
    rx: std::sync::mpsc::Receiver<FileBatch>,
    /// 選択画面を閉じたときに true にして、検索を止める。止めないと、ネットワークのドライブを最後まで読み続ける。
    cancel: Arc<AtomicBool>,
    root: PathBuf,
    /// 選択画面に出したパスである。最近のファイルは検索より先に出すため、同じ行を重ねて出さないようにする。
    seen: HashSet<PathBuf>,
}

enum FileBatch {
    More(Vec<PathBuf>),
    Done { capped: bool, count: usize },
}

/// コマンドの一覧に出す `(名前, 説明, 引数を取るか)` の表である。
/// 別名は載せない。行が増えて、一覧から探しにくくなるためである。
#[rustfmt::skip]
pub(crate) fn command_list() -> &'static [(&'static str, (&'static str, &'static str), bool)] {
    &[
        ("ai",         ("AI: ask. `:ai commit / error / diff / log` sends what is on screen", "AI: 質問する。`:ai commit / error / diff / log` で画面の内容を渡します"), true),
        ("aicmd",      ("AI: shell command from a description", "AI: 説明からコマンド"), true),
        ("commit",     ("commit. git records it here, svn sends it to the server", "コミット。git は手元に記録し、svn はサーバに送ります"), false),
        ("du",         ("disk usage: what's biggest here", "容量分析"), false),
        ("preview",    ("cursor preview in the shell panel", "カーソル追従プレビュー"), false),
        ("queue",      ("operation queue: running + waiting", "操作キュー（実行中と待機）"), false),
        ("nobom",      ("strip UTF-8 BOMs from the selection", "選択から UTF-8 BOM を除去"), false),
        ("count",      ("count files, lines and steps", "ファイル/行/ステップ数"), false),
        ("diff",       ("compare the two panes", "左右を比較"), false),
        ("duplicate", ("find duplicate files", "重複ファイル検出"), false),
        ("renamepattern",("bulk rename by a pattern", "パターン一括リネーム"), false),
        ("each",       ("run a command per marked file ({} = path)", "マーク各ファイルにコマンド実行（{} = パス）"), true),
        ("sftp",       ("open a server in this pane (remote pane)", "サーバをペインで開く"), false),
        ("ssh",        ("ssh connect picker", "SSH 接続ピッカー"), false),
        ("zip",        ("zip the selection (-e for a password)", "選択を zip（-e で暗号化）"), false),
        ("tar",        ("tar the selection", "選択を tar"), false),
        ("targz",      ("tar.gz the selection", "選択を tar.gz"), false),
        ("unzip",      ("extract the archive here", "アーカイブをここに展開"), false),
        ("hash",       ("checksum the selection (md5 / sha256)", "チェックサム"), true),
        ("attr",       ("permissions & owner", "権限・所有者"), false),
        ("chmod",      ("change the mode (octal)", "モード変更（8進）"), true),
        ("hidden",     ("show / hide dotfiles", "隠しファイル表示切替"), false),
        ("mask",       ("a standing filter that follows you: :mask *.log", "ディレクトリを移動しても残るフィルタ: :mask *.log"), true),
        ("mirror",     ("the other pane makes the same move", "反対のペインも同じように移動"), false),
        ("theme",      ("theme gallery / set a theme", "テーマ選択"), true),
        ("sync",       ("synchronize input across shell panes", "シェルのシンクロ入力"), false),
        ("snip",       ("snippet launcher", "スニペット"), false),
        ("macro",     ("run a macro", "マクロ実行"), false),
        ("stage",      ("stage the selection (git or svn)", "選択をステージ（git・svn）"), false),
        ("unstage",    ("unstage the selection (git or svn)", "選択をアンステージ（git・svn）"), false),
        ("discard",    ("discard worktree changes", "変更を破棄"), false),
        ("gitlog",     ("commit log (git / svn)", "コミットログ（git / svn）"), false),
        ("gitdiff",    ("working-tree diff vs HEAD", "作業ツリーの差分"), false),
        ("update",     ("svn update the working copy (svn only)", "svn update で作業コピーを更新（svn のみ）"), false),
        ("back",       ("this pane's directory history", "このペインの移動履歴"), false),
        ("jump",       ("fuzzy-jump to a recent directory", "最近のディレクトリへ移動"), false),
        ("files",      ("live fuzzy file finder (this tree)", "ファイル検索（このツリー、入力のたびに絞り込み）"), false),
        ("recent",     ("recently-opened files", "最近開いたファイル"), false),
        ("toggle",    ("UI toggles menu (T)", "トグル（T）"), false),
        ("cd",         ("go to a typed path", "パス入力で移動"), true),
        ("edit",       ("open in the external editor", "外部エディタで開く"), false),
        ("reload",     ("reload init.lua", "init.lua を再読込"), false),
        ("menu",       ("the right-click menu", "右クリックメニュー"), false),
        ("log",        ("what this build is, where it reads from, what the terminal can do", "この版・設定の場所・端末の機能（診断）"), true),
    ]
}

impl App {
    /// コマンドの一覧を開く（`C` と `:palette`）。
    pub(crate) fn start_command_palette(&mut self) {
        let ja = self.lang == Lang::Ja;
        // `cian.ai{}` の設定が無い場合は、AI のコマンドを一覧に出さない。名前を入力した場合は未設定と表示する。
        // `ai_configured()` はメッセージを出す関数で、一覧を開くだけで状態行が変わるため使わない。
        let has_ai = self.ai.is_some();
        let items: Vec<PaletteItem> = command_list()
            .iter()
            .filter(|(verb, _, _)| has_ai || !verb.starts_with("ai"))
            .map(|(verb, (en, jp), takes_arg)| PaletteItem {
                label: format!(":{}", verb),
                detail: (if ja { *jp } else { *en }).to_string(),
                value: verb.to_string(),
                takes_arg: *takes_arg,
            })
            .collect();
        self.open_palette(PaletteKind::Commands, items);
    }

    /// 移動先の一覧を開く（`Z` と `:jump`）。両方のペインの最近のディレクトリとショートカットを、重複を除いて並べる。
    pub(crate) fn start_fuzzy_jump(&mut self) {
        let mut seen = std::collections::HashSet::new();
        let mut items = Vec::new();
        let push = |items: &mut Vec<PaletteItem>, seen: &mut std::collections::HashSet<String>, p: &std::path::Path, tag: &str| {
            let s = p.display().to_string();
            if !p.is_dir() || !seen.insert(s.clone()) {
                return;
            }
            let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| s.clone());
            items.push(PaletteItem { label: name, detail: format!("{}  {}", tag, s), value: s, takes_arg: false });
        };
        // 両方のペインの最近のディレクトリを、新しい順に加える。
        for tabs in [&self.left, &self.right] {
            let pane = tabs.active_ref();
            push(&mut items, &mut seen, &pane.cwd, "•");
            for p in &pane.history {
                push(&mut items, &mut seen, p, "recent");
            }
        }
        // ショートカットのうち、ディレクトリを指すものを加える。
        for sc in bookmark_dirs(&self.shortcuts.entries) {
            push(&mut items, &mut seen, &sc, "bookmark");
        }
        if items.is_empty() {
            self.message = Some(tr(self.lang, "no recent directories to jump to", "移動できる履歴がありません").into());
            return;
        }
        self.open_palette(PaletteKind::Jump, items);
    }

    /// ビューアで開いたファイルを、最近のファイルの先頭に記録する。
    /// サーバーのファイルの一時的なコピーは除く。後から開き直しても、元のファイルではないためである。
    pub(crate) fn note_recent_file(&mut self, path: &std::path::Path) {
        if path.components().any(|c| c.as_os_str() == "cian-remote") {
            return;
        }
        let p = path.to_path_buf();
        self.recent_files.retain(|x| x != &p);
        self.recent_files.insert(0, p);
        self.recent_files.truncate(50);
    }

    /// `:files` で、アクティブなペインの下の階層にあるファイルを検索する。
    /// 入力が空の間は、最近開いたファイルを先に、検索で見つけたファイルを後に並べる。
    pub(crate) fn start_file_finder(&mut self) {
        let Some(root) = self.cwd() else { return };
        // 最近のファイルはメモリにあるため、検索を待たずに選択画面を開ける。
        let mut seen: HashSet<PathBuf> = HashSet::new();
        let items: Vec<PaletteItem> = self
            .recent_files
            .iter()
            .filter(|p| p.is_file() && seen.insert((*p).clone()))
            .map(|p| file_item(p, &root, "recent"))
            .collect();
        self.open_palette(PaletteKind::File, items);
        self.start_file_scan(root, seen, FILE_SCAN_CAP);
    }

    /// 別スレッドでディレクトリをたどり、見つけたファイルをまとめて送る。`cap` 件で打ち切る。
    /// 描画のスレッドでたどると、深い階層やネットワークのドライブで、選択画面が開くまで操作できなくなる。
    fn start_file_scan(&mut self, root: PathBuf, seen: HashSet<PathBuf>, cap: usize) {
        let (tx, rx) = std::sync::mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let worker_cancel = Arc::clone(&cancel);
        let worker_root = root.clone();
        std::thread::spawn(move || {
            let mut batch: Vec<PathBuf> = Vec::with_capacity(FILE_SCAN_BATCH);
            let mut count = 0usize;
            let complete = gather_files(&worker_root, &mut |p| {
                if worker_cancel.load(Ordering::Relaxed) {
                    return false;
                }
                batch.push(p.to_path_buf());
                count += 1;
                if batch.len() >= FILE_SCAN_BATCH && tx.send(FileBatch::More(std::mem::take(&mut batch))).is_err()
                {
                    // 選択画面が閉じて受け取り手がいないため、検索を止める。
                    return false;
                }
                count < cap
            });
            if !batch.is_empty() {
                let _ = tx.send(FileBatch::More(batch));
            }
            // `gather_files` は、途中で止めた場合に false を返す。
            // 件数の上限で止めた場合だけ利用者に伝え、選択画面を閉じて止めた場合は伝えない。
            let capped = !complete && !worker_cancel.load(Ordering::Relaxed);
            let _ = tx.send(FileBatch::Done { capped, count });
        });
        self.file_scan = Some(FileScan { rx, cancel, root, seen });
    }

    /// 前の描画の後に見つかったファイルを、選択画面に加える。画面が変わる場合に true を返す。
    pub(crate) fn poll_file_scan(&mut self) -> bool {
        // ファイルの選択画面が閉じているか、別の画面に変わっている場合は、検索を止める。
        if !matches!(self.popup, Popup::Palette { kind: PaletteKind::File, .. }) {
            self.stop_file_scan();
            return false;
        }
        let mut added = 0usize;
        let mut finished: Option<(bool, usize)> = None;
        {
            let Some(scan) = &mut self.file_scan else { return false };
            let Popup::Palette { items, .. } = &mut self.popup else { return false };
            loop {
                match scan.rx.try_recv() {
                    Ok(FileBatch::More(paths)) => {
                        for p in paths {
                            if scan.seen.insert(p.clone()) {
                                items.push(file_item(&p, &scan.root, ""));
                                added += 1;
                            }
                        }
                    }
                    Ok(FileBatch::Done { capped, count }) => {
                        finished = Some((capped, count));
                        break;
                    }
                    Err(std::sync::mpsc::TryRecvError::Empty) => break,
                    Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                        finished = Some((false, 0));
                        break;
                    }
                }
            }
        }
        if let Some((capped, count)) = finished {
            self.file_scan = None;
            // 上限で打ち切ったことを伝える。伝えないと、一覧に無いファイルを利用者が「存在しない」と判断する。
            if capped {
                self.message = Some(match self.lang {
                    Lang::En => format!("first {count} files. narrow the folder to see the rest"),
                    Lang::Ja => format!("{count} 件で打ち切りました。ディレクトリを絞ると残りも見られます"),
                });
            } else if matches!(&self.popup, Popup::Palette { items, .. } if items.is_empty()) {
                // ファイルが1つも無い場合は、空の選択画面を残さずに閉じて、理由を表示する。
                self.popup = Popup::None;
                self.message = Some(tr(self.lang, "no files here", "ファイルがありません").into());
            }
        }
        if added > 0 {
            // 入力済みの文字に合わせて、加わった行も含めて並べ直す。
            self.palette_refilter_keeping_cursor();
            return true;
        }
        finished.is_some()
    }

    /// 試験のために、空の選択画面を開く。
    #[cfg(test)]
    pub(crate) fn open_palette_for_test(&mut self) {
        self.open_palette(PaletteKind::File, Vec::new());
    }

    /// 試験のために、小さい上限で検索を始める。上限の数だけファイルを作らずに、打ち切りを確かめられる。
    #[cfg(test)]
    pub(crate) fn start_file_scan_for_test(&mut self, root: PathBuf, cap: usize) {
        self.start_file_scan(root, HashSet::new(), cap);
    }

    /// 検索の状態を消し、検索のスレッドに停止を伝える。
    pub(crate) fn stop_file_scan(&mut self) {
        if let Some(scan) = self.file_scan.take() {
            scan.cancel.store(true, Ordering::Relaxed);
        }
    }

    /// `:recent` で、最近開いたファイルだけを並べる。
    pub(crate) fn start_recent_files(&mut self) {
        let root = self.cwd().unwrap_or_default();
        let items: Vec<PaletteItem> = self
            .recent_files
            .iter()
            .filter(|p| p.is_file())
            .map(|p| file_item(p, &root, "recent"))
            .collect();
        if items.is_empty() {
            self.message = Some(tr(self.lang, "no recent files yet", "最近開いたファイルはありません").into());
            return;
        }
        self.open_palette(PaletteKind::File, items);
    }

    fn open_palette(&mut self, kind: PaletteKind, items: Vec<PaletteItem>) {
        // 置き換える前の選択画面の検索を止める。`:recent` は `:files` と同じ種類の選択画面を使うため、
        // 止めないと、前の検索で見つかったファイルが最近のファイルの一覧に混ざる。
        self.stop_file_scan();
        let shown = (0..items.len()).collect();
        self.open_popup(Popup::Palette { kind, query: String::new(), items, shown, cursor: 0, scroll: 0 });
    }

    /// 選択中の行を保ったまま並べ直す。検索の結果が届くたびに呼ぶ。
    /// `palette_refilter` はカーソルを先頭へ戻すため、結果が届く間は行を選べなくなる。
    pub(crate) fn palette_refilter_keeping_cursor(&mut self) {
        let Popup::Palette { shown, cursor, .. } = &self.popup else { return };
        let on = shown.get(*cursor).copied();
        self.palette_refilter();
        let Popup::Palette { shown, cursor, .. } = &mut self.popup else { return };
        if let Some(at) = on.and_then(|i| shown.iter().position(|&j| j == i)) {
            *cursor = at;
        }
    }

    /// 入力した文字に合わせて行を並べ直し、カーソルを先頭へ戻す。文字を編集するたびに呼ぶ。
    pub(crate) fn palette_refilter(&mut self) {
        if let Popup::Palette { query, items, shown, cursor, scroll, .. } = &mut self.popup {
            let labels = items.iter().map(|it| it.label.as_str());
            *shown = cian_core::fuzzy::rank(query, labels);
            *cursor = 0;
            *scroll = 0;
        }
    }

    /// 選択画面のカーソルを `delta` だけ動かす。先頭と末尾を超えない。
    pub(crate) fn palette_move(&mut self, delta: isize) {
        if let Popup::Palette { shown, cursor, .. } = &mut self.popup {
            if shown.is_empty() {
                return;
            }
            let n = shown.len() as isize;
            *cursor = (*cursor as isize + delta).clamp(0, n - 1) as usize;
        }
    }

    /// 選択中の行を実行する。コマンドは実行するか入力欄に入れ、ディレクトリとファイルはペインで表示する。
    pub(crate) fn palette_accept(&mut self) {
        let (kind, value, takes_arg) = {
            let Popup::Palette { kind, items, shown, cursor, .. } = &self.popup else { return };
            let Some(&idx) = shown.get(*cursor) else { return };
            let it = &items[idx];
            (*kind, it.value.clone(), it.takes_arg)
        };
        self.popup = Popup::None;
        match kind {
            PaletteKind::Jump => {
                if let Some(p) = self.active_pane_mut() {
                    let _ = p.jump_to(PathBuf::from(value));
                }
            }
            PaletteKind::File => {
                // ペインをファイルのあるディレクトリへ移し、ファイルにカーソルを合わせる。
                self.reveal_path_in_pane(&PathBuf::from(value));
            }
            PaletteKind::Commands if takes_arg => {
                // 引数を入力できるように、コマンド行に名前を入れて開く。
                self.set_command_line(format!("{} ", value));
                self.mode = Mode::Command;
            }
            PaletteKind::Commands => {
                self.set_command_line(value);
                self.run_command();
            }
        }
    }
}

/// ショートカットの一覧から、ディレクトリを指すものを取り出す。入れ子のグループの中も調べる。
fn bookmark_dirs(entries: &[Shortcut]) -> Vec<PathBuf> {
    let mut out = Vec::new();
    fn walk(list: &[Shortcut], out: &mut Vec<PathBuf>) {
        for s in list {
            if let Some(children) = &s.children {
                walk(children, out);
            } else if let Some(t) = &s.target {
                let expanded = crate::expand_path(t);
                if expanded.is_dir() {
                    out.push(expanded);
                }
            }
        }
    }
    walk(entries, &mut out);
    out
}

/// ファイルの行を作る。`root` からの相対パスを見出しにして、フォルダの名前でも検索できるようにする。
fn file_item(path: &std::path::Path, root: &std::path::Path, tag: &str) -> PaletteItem {
    let rel = path.strip_prefix(root).unwrap_or(path);
    let full = path.display().to_string();
    let detail = if tag.is_empty() { full.clone() } else { format!("{tag}  {full}") };
    PaletteItem { label: rel.display().to_string(), detail, value: full, takes_arg: false }
}

/// `dir` を下の階層までたどり、ファイルごとに `cb` を呼ぶ。`cb` が false を返すと全体を止める。
/// `.git` などのバージョン管理のディレクトリは調べない。
fn gather_files(dir: &std::path::Path, cb: &mut dyn FnMut(&std::path::Path) -> bool) -> bool {
    let Ok(rd) = std::fs::read_dir(dir) else { return true };
    for entry in rd.flatten() {
        let is_dir = entry.file_type().map(|t| t.is_dir()).unwrap_or(false);
        if is_dir {
            if matches!(entry.file_name().to_str(), Some(".git" | ".svn" | ".hg")) {
                continue;
            }
            if !gather_files(&entry.path(), cb) {
                return false;
            }
        } else if !cb(&entry.path()) {
            return false;
        }
    }
    true
}
