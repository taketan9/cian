use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::Result;
use cian_core::ops::{self, Conflict, DeleteMode, OpReport};
use cian_core::shellwhere::host_from_title;
use cian_core::{Pane, Sort, SortKey};
use cian_lua::Config;
use cian_pty::PtySession;
use crossterm::event::{
    self, DisableBracketedPaste, DisableMouseCapture, EnableBracketedPaste, EnableMouseCapture,
    Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, KeyboardEnhancementFlags, MouseButton,
    MouseEvent, MouseEventKind, PopKeyboardEnhancementFlags, PushKeyboardEnhancementFlags,
};
use crossterm::execute;
use crossterm::terminal::{SetTitle, 
    disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen,
};
use ratatui::backend::{Backend, CrosstermBackend};
use ratatui::layout::{Direction, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::{Frame, Terminal};
use serde::{Deserialize, Serialize};

mod panes;
mod theme;
use theme::*;

mod util;
use cian_lua::glob_match;
use util::{
    back_one_char, centered_rect, fit, hit_rect, order_pos, pad_left, pad_to, truncate, truncate_middle,
    union_rect,
    viewer_charwise, viewer_find, viewer_match_bracket, viewer_paragraph, vlen, width, wrap_str,
};

mod ai;
mod arcview;
mod drop;
mod font;
mod ime;
mod preview;
mod markdown;
mod viewer;
mod vim;
mod ssh;
mod secret_wait;
mod gitui;
mod commands;
mod actions;
mod count;
mod du;
mod palette;
mod toggles;
mod edit;
mod macro_run;
mod session;

/// 別の前端が cian と同じ crossterm を使えるように、再公開する。
/// 2つの版が混ざると、名前が同じでも型の違う `KeyCode` が2つでき、互いに渡せないためである。
pub use crossterm;
/// [`Session::draw`] に渡す `Frame` を ratatui の型と一致させるため、ratatui も再公開する。
pub use ratatui;
mod mouse;
mod menu;
mod keys;
mod render;

mod menu_item;
mod keyinput;
mod textedit;
mod paths;
mod manual;
mod startup;
mod event_loop;

mod app_new;
mod focus;
mod session_log;
mod background;
use menu_item::*;
use keyinput::*;
use textedit::*;
use paths::*;
use manual::*;
use startup::*;
pub use startup::{run, usage_text, version_text, StartupMacro};
pub use manual::manual_text;
pub(crate) use viewer::ViewerOpen;
use event_loop::*;
use render::{draw, icon_for};
// 試験のモジュールだけが使う。
#[cfg(test)]
use render::{key_hints, tint_default_cells};

mod ai_parse;
use ai_parse::{
    clean_ai_command, clean_ai_commit_message, truncate_diff_for_ai, truncate_text_for_ai,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FocusedPane {
    Left,
    Right,
    Shell,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Normal,
    Visual,
    Search,
    Command,
    /// 絞り込み。文字を打つたびに一覧の行が減る。
    Filter,
    Shell,
}

pub struct PaneTabs {
    pub tabs: Vec<Pane>,
    pub active: usize,
}

/// 1つのシェルタブの中で、ペインをどう並べるか。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SplitDir {
    /// 左右に並べる（区切りは縦の線）。
    LeftRight,
    /// 上下に重ねる（区切りは横の線）。
    TopBottom,
}

/// シェルタブの分割のツリーを作るノード1つである。
/// 端末のペイン1つか、子を2つ持つ分割のどちらかで、子は `nodes` の番号で指す。
enum Node {
    /// 動いているペイン。`bg` は、並んだペインを色で見分けるために1つのペインだけを塗る色である。
    Leaf { session: PtySession, bg: Option<Color> },
    /// `ratio` は、分割した範囲のうち `first` に渡す割合（%）である。
    /// 2つの子の境界をドラッグすると変わる。
    Split { dir: SplitDir, first: usize, second: usize, ratio: u16 },
}

/// 1つのシェルタブ。端末のペインを入れ子に分割できる二分のツリーである。
/// ノードは `nodes` に番号で置き、`None` の場所は次の分割で使い回す。
struct ShellTab {
    nodes: Vec<Option<Node>>,
    root: usize,
    /// キー入力を受け取るペインのノード番号。
    active: usize,
    /// 利用者がタブに付けた名前。空の場合は、タブの列に番号を表示する。
    /// 番号だけでは、開くまで何に使っているタブか区別できないためである。
    name: String,
}

/// 画面の下のシェルパネル。タブの集まりで、各タブは1つ以上のペインを持つ。
/// 最初のタブは、パネルに初めて移ったときに起動する。
pub struct ShellPane {
    tabs: Vec<ShellTab>,
    active: usize,
    /// Shift+F12 で切り替える。真の間は、アクティブなペインだけをパネル全体に表示する。
    zoom_pane: bool,
    /// シェルパネルの内側の大きさ。フレームごとに更新する。
    /// 新しいペインは、次の配置の計算までの間、`rows` と `cols` の大きさで起動する。
    rows: u16,
    cols: u16,
    shell_cmd: String,
    error: Option<String>,
    /// 指定と違うシェルが起動した場合の説明。状態行に1回だけ表示して取り出す。
    note: Option<String>,
    /// 別スレッドで起動中のシェル。[`ShellPane::poll_pending`] が毎回の処理で結果を受け取る。
    /// 起動の手順は [`ShellPane::spawn_async`] を参照。
    pending: Vec<PendingSpawn>,
    /// タブが1つも無いときに起動した、最初のシェル。起動を待っていたコマンドの送り先になる。
    first: Option<secret_wait::ShellId>,
    /// 作った直後の分割を `(タブ, 分割のノード)` で示す。
    /// 新しいペインが広がる動きを描くために使い、読んだ側が取り出して空にする。
    just_split: Option<(usize, usize)>,
    /// 次のタブが起動した直後に打ち込むコマンド。新しいタブのエディタでファイルを開くときに使う。
    /// タブの起動は非同期で、端末ができるまでコマンドを送れないためである。
    pending_tab_cmd: Option<String>,
    /// シンクロ入力。真の間は、打ったキーをタブの中のすべてのペインに送る。
    /// ペインが2つ以上ある場合だけ意味を持つ。
    broadcast: bool,
    /// シンクロ入力の送り先を一部のペインに絞る場合の、ノード番号の集まり。空の場合は全部のペインに送る。
    sync_members: std::collections::BTreeSet<usize>,
}

/// サーバーのディレクトリ一覧を別スレッドから受け取る経路。
/// 成功すると `(現在のディレクトリ, 一覧)`、失敗するとエラーの文が届く。
type RemoteLsRx = std::sync::mpsc::Receiver<anyhow::Result<(String, Vec<cian_scp::RemoteEntry>)>>;

/// 別スレッドで起動中のシェル1つと、起動した後に置く場所。
struct PendingSpawn {
    /// 起動したシェルと、指定と違うシェルが起動した場合の説明。
    /// 説明が付く条件は [`cian_pty::PtySession::start`] を参照。
    rx: std::sync::mpsc::Receiver<std::result::Result<(PtySession, Option<String>), String>>,
    kind: PendingKind,
}

/// 起動したシェルを置く場所。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PendingKind {
    /// 最初のタブ。シェルパネルに初めて移ったときに起動する。
    FirstTab,
    /// 追加のタブ（F9）。
    NewTab,
    /// タブ `tab` の分割。`leaf` は分割するペインで、`None` は起動した時点でアクティブなペインを指す。
    /// `ratio` は元のペインに残す割合（%）で、3等分の配置などに使う。
    Split { tab: usize, dir: SplitDir, leaf: Option<usize>, ratio: u16 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PendingOp {
    Copy,
    Move,
}

/// シェルのペインの中でドラッグした選択範囲。文字をコピーするために使う。
/// 行と桁は、端末の表示範囲の左上を起点に数える。
#[derive(Debug, Clone, Copy)]
struct ShellSel {
    tab: usize,
    leaf: usize,
    /// 端末の表示範囲。選択したセルを反転表示する位置を求めるために使う。
    inner: Rect,
    /// 選択の起点と終点。どちらも `(行, 桁)` である。
    anchor: (u16, u16),
    end: (u16, u16),
    /// 最初のドラッグか `Shift+←`・`Shift+→` で真になる。押下しただけでは真にしない。
    /// 偽の間は `Ctrl+C` を中断として送る。コピーに使うと、シェルを止められなくなるためである。
    ready: bool,
}

/// SFTP の転送の向き。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ScpDir {
    /// 手元のファイルをサーバーのディレクトリへ送る。
    Upload,
    /// サーバーのファイルを手元のディレクトリへ受け取る。
    Download,
    /// 転送せず、アクティブなペインにサーバーの一覧を開く。
    BrowsePane,
}

/// サーバー側のパスの入力を待っている転送。
/// パスワードが `Popup` の `Debug` の出力に入らないように、`App` に持つ。
struct ScpPending {
    target: cian_scp::Target,
    label: String,
    /// 送る手元のファイル。アップロードだけで使う。
    /// ダウンロードは `scp_target` とサーバーの一覧の画面を使う。
    locals: Vec<PathBuf>,
}

/// F3 のビューアで開くために、一時ファイルへ受け取っているサーバーのファイル。
struct RemoteView {
    rx: std::sync::mpsc::Receiver<Result<(), String>>,
    temp: PathBuf,
    name: String,
}

/// 比べるために、サーバーから受け取っている2つのファイル。別スレッドが受け取り、待つ間も画面は動く。
/// 届いたら差分を開く。差分を閉じたら `temps` のファイルを消す。
struct RemoteDiff {
    rx: std::sync::mpsc::Receiver<Result<(), String>>,
    left: PathBuf,
    right: PathBuf,
    lname: String,
    rname: String,
    temps: Vec<PathBuf>,
}

/// 別のホストへの移動。各ファイルを送り先へコピーし、元のファイルを消す。
/// 送り元か送り先が手元の場合、`src_target` か `dst_target` は `None` である。パスは絶対パスで持つ。
#[derive(Clone)]
struct RemoteMovePlan {
    files: Vec<String>,
    src_target: Option<cian_scp::Target>,
    dst_target: Option<cian_scp::Target>,
    dst_dir: String,
}

// 接続先は秘密の値を持つため、`Debug` を手で書いて出力から外す。
impl std::fmt::Debug for RemoteMovePlan {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RemoteMovePlan")
            .field("files", &self.files.len())
            .field("src_remote", &self.src_target.is_some())
            .field("dst_remote", &self.dst_target.is_some())
            .field("dst_dir", &self.dst_dir)
            .finish()
    }
}

/// あいまい検索の一覧で選ぶ物の種類。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PaletteKind {
    /// 実行するコマンド。引数が要るコマンドは、コマンド行に名前を入れて引数の入力を待つ。
    Commands,
    /// 移動先のディレクトリ。
    Jump,
    /// アクティブなペインで表示するファイル。ファイル検索と、最近開いたファイルの一覧で使う。
    File,
}

/// あいまい検索の一覧の1行。
#[derive(Debug, Clone)]
struct PaletteItem {
    /// 表示する文字。検索の照合にも使う。
    label: String,
    /// 右側に薄く表示する補足。説明か、省略しないパスを入れる。
    detail: String,
    /// Enter で使う値。`Commands` ではコマンドの名前、`Jump` ではパスである。
    value: String,
    /// `Commands` だけで使う。真の場合、Enter は実行せずにコマンド行へ `:名前 ` を入れる。
    takes_arg: bool,
}

#[derive(Debug, Clone)]
// `Viewer` は、画面に出ている時間が最も長く、参照の回数を増やさないために `Box` に入れない。
// 中の大きい項目は `Box` に入れてあり、残る大きさは小さい項目の合計である。
#[allow(clippy::large_enum_variant)]
enum Popup {
    None,
    ConfirmDelete { targets: Vec<PathBuf> },
    /// 比べるために、サーバーのファイルを受け取ってよいかを確かめる。利用者が頼んでいない転送のためである。
    /// 4MB（`ASK_ABOVE_BYTES`）を超える場合だけ開く。8MB を超えるファイルは開けないため、先に断る。
    ConfirmFetchDiff { name: String, mb: f64 },
    /// ファイル操作の待ち行列（`:queue`）。実行中の操作と、待っている操作を並べる。
    OpQueue { cursor: usize },
    /// ホスト鍵が記録と違うサーバーに接続するかの確認。`browser` は、確認の間だけ閉じた転送先の画面である。
    ConfirmHostKey {
        changed: Box<cian_scp::HostKeyChanged>,
        retry: ssh::HostKeyRetry,
        browser: Option<Box<Popup>>,
    },
    /// UTF-8 の BOM を取り除くファイルの確認（`:nobom`）。
    ConfirmNoBom { targets: Vec<PathBuf> },
    /// 反対のペインで開いている zip へ、ファイルを追加する前の確認。
    ConfirmZipAdd { archive: PathBuf, sub: String, sources: Vec<PathBuf> },
    /// 開いている zip から中身を消す前の確認。
    /// `members` は実際に消す全部の名前、`shown` は利用者が選んだ行である。
    ConfirmZipDelete { archive: PathBuf, members: Vec<String>, shown: Vec<String> },
    /// コピーか移動の確認。`clashes` は `targets` のうち `dest` に既にあるファイルである。
    /// 「飛ばす」と「上書き」の対象を画面に示すため、[`App::confirm_transfer`] を通して作る。
    ConfirmTransfer { op: PendingOp, targets: Vec<PathBuf>, dest: PathBuf, clashes: Vec<PathBuf> },
    /// 差分の画面とフォルダの比較で、反対側へコピー（`<`・`>`）する前の上書きの確認。
    /// `back` は比較の画面で、実行しても取り消しても `back` に戻る。
    ConfirmDiffCopy { src: PathBuf, dst: PathBuf, is_dir: bool, back: Box<Popup> },
    /// ショートカットを消す前の確認。`d` は移動の `j`・`k` に近く、押し間違えやすい。
    /// 確認しないと、利用者が名前を付けたパスが、キーを1回押しただけで失われる。
    ConfirmShortcutDelete { path: Vec<usize>, idx: usize, name: String, back: Box<Popup> },
    /// フォルダの比較で、片側をもう片側に合わせる確認（`]` は左から右、`[` は右から左）。
    /// 無い物と違う物だけをコピーし、消さない。`extra` は送り先だけにある件数、`ops` は（元, 先, 種類）である。
    ConfirmDirSync {
        to_right: bool,
        ops: Vec<(PathBuf, PathBuf, bool)>,
        extra: usize,
        back: Box<Popup>,
    },
    /// サーバーのファイルを消す前の確認（サーバーのペインの `d`）。`path` はサーバーの絶対パスである。
    /// `side` は、消した後に一覧を取り直すペインである。
    ConfirmRemoteDelete { side: FocusedPane, path: String, name: String, is_dir: bool },
    /// 別のホストへの移動（`m`）の確認。各ファイルをコピーしてから、元のファイルを消す。
    /// `from` と `to` は、画面に表示する両端の名前である。
    ConfirmRemoteMove { plan: RemoteMovePlan, from: String, to: String },
    TextInput {
        title: String,
        prompt: String,
        buffer: String,
        kind: InputKind,
        /// カーソルの位置。`buffer` の先頭からの文字数で数える。
        cursor: usize,
        /// 行全体を選んでいるか。`Ctrl+A` で真になる。
        /// 入力欄では全体のコピー・切り取り・打ち替えだけを扱うため、範囲ではなく真偽で持つ。
        select_all: bool,
    },
    Notice { lines: Vec<String> },
    /// `Notice` に収まらない長さの報告。スクロールでき、独自のタイトルを持つ。
    /// ビューアの `?`（キーの一覧）が使う。Esc を押下すると `back` の画面に戻る。
    Report { title: String, lines: Vec<String>, scroll: usize, back: Box<Popup> },
    /// コマンドやディレクトリのあいまい検索の一覧。Enter で実行するか移動する。
    /// `shown` は `query` に合う `items` の番号を合う順に並べ、`cursor` は `shown` の中の位置を指す。
    Palette {
        kind: PaletteKind,
        query: String,
        items: Vec<PaletteItem>,
        shown: Vec<usize>,
        cursor: usize,
        scroll: usize,
    },
    /// ディレクトリの使用量。直下の項目を大きい順に並べ、Enter で中へ進む。
    DiskUsage {
        dir: PathBuf,
        entries: Vec<cian_core::du::DuEntry>,
        total: u64,
        cursor: usize,
        scroll: usize,
    },
    /// キーのマニュアル。端末の高さに収まらないため、先頭からの行数でスクロールの位置を持つ。
    Manual { lines: Vec<String>, scroll: usize },
    /// 右クリックのメニュー。ポインターの近くに表示する。
    ContextMenu { items: Vec<MenuItem>, cursor: usize, at: (u16, u16) },
    /// 右クリックしたペインの背景色を選ぶ一覧。
    ColorPicker { pane: FocusedPane, cursor: usize },
    /// アクティブなペインの並べ替えの順を選ぶ一覧。
    SortPicker { cursor: usize },
    /// `macro.lua` のマクロを選んで実行する一覧。
    /// 描画が `App` を参照せずに済むように、名前をコピーして持つ。
    Macros { cursor: usize, names: Vec<String> },
    /// git のコミットの履歴。リポジトリ全体か、1つのファイルの履歴を表示する。
    /// Enter で、選んだコミットの差分をビューアに開く。
    GitLog {
        title: String,
        dir: PathBuf,
        commits: Vec<cian_core::git::Commit>,
        cursor: usize,
        scroll: usize,
        /// 履歴を取ったバージョン管理の種類。Enter でコミットを表示する方法が変わる。
        vcs: Vcs,
    },
    /// 画像の表示。半角ブロックの字で描くため、24ビット色の端末なら表示できる。
    /// 縮小した結果を大きさごとに保持し、大きさが変わるか復号に失敗したら描画の中で更新する。
    ImageView {
        path: PathBuf,
        title: String,
        /// 最後に描いた大きさで縮小した `(桁数, 行数, 縮小画像)`。
        shown: Option<(u16, u16, cian_core::image::Thumb)>,
        /// 画像を復号できなかった場合の理由。
        error: Option<String>,
    },
    /// アクティブなシェルのペインの出力を、どの文字コードで読むかを選ぶ一覧。
    EncodingPicker { cursor: usize, target: EncTarget },
    /// ファイルの中身。スクロールできる。
    Viewer {
        title: String,
        /// ディスク上のファイル。`Shift+Enter` でペインの一覧に表示するために使う。
        path: PathBuf,
        /// 読んだ時点のファイルの状態。`:w` は今の状態と違えば断り、`:w!` は上書きする。
        /// 断らないと、共有フォルダで他の人が保存した内容が消える。タブごとに戻せるように `Viewer` の中に持つ。
        stamp: Option<cian_core::stamp::Stamp>,
        /// `Popup` は最大の項目に合わせて大きくなるため、最も大きい `view` を `Box` で持つ。
        view: Box<cian_core::viewer::View>,
        /// 画面の一番上に表示する行。
        scroll: usize,
        /// カーソルの行。ファイルの先頭から数える。
        line: usize,
        /// カーソルの桁。行の先頭からの文字数で数える。
        col: usize,
        /// 上下に動くときに保つ桁（vim の goal column）。
        /// `usize::MAX` は行末を表し、`$` の後に入る。
        goal: usize,
        /// 選択の種類。`None` はノーマルモードである。
        visual: Option<ViewVisual>,
        /// 選択の起点 `(行, 桁)`。`visual` が `Some` の間だけ意味を持つ。
        anchor: (usize, usize),
        /// `/` の検索の入力中の文字。入力中でなければ `None` である。
        find_input: Option<String>,
        /// `:s/old/new/` の置換の入力中の文字。
        sub_input: Option<String>,
        /// 矩形への挿入・追加・置き換えの入力。対象の矩形・端の位置・入力中の文字を持つ。
        /// `sub_walk` と同じく、`Popup` を大きくしないために `Box` で持つ。
        block_input: Option<Box<BlockInput>>,
        /// ファイルの見出しと定義の一覧。読み方の分からない種類のファイルでは `None` である。
        /// `Popup` を大きくしないために、1つの `Box` にまとめる。
        shape: Option<Box<Shape>>,
        /// 1件ずつ確かめる置換（`c` の指定）の途中の状態。
        /// 一致の一覧で `Popup` が大きくならないように `Box` で持つ。
        sub_walk: Option<Box<SubWalk>>,
        /// 確定した検索の文字。`n`・`N` の移動と、一致した箇所の強調に使う。
        find_query: Option<String>,
        /// 移動の前に打った数（vim の `42G` の 42）。
        count: Option<usize>,
        /// 2打目を待っている操作のキー（`dd` の1打目の `d`）。
        pending: Option<char>,
        /// HEAD と比べた行ごとの変更の印。鍵は0から数えた行番号である。
        /// git の管理外のファイルと、変更の無いファイルでは空になる。
        git_lines: std::collections::HashMap<usize, cian_core::git::LineChange>,
        /// Markdown のファイルか。真の場合だけ、`p` で整形した表示に切り替えられる。
        markdown: bool,
        /// Markdown を整形して表示しているか。真の間は `view.lines` を整形後の文字に入れ替える。
        /// 入れ替えは描画が行うため、カーソル・選択・検索・マウスが整形後の表示でも動く。
        preview: bool,
        /// 元の行。整形の表示を終えるときと、幅が変わって折り返し直すときに使う。
        source: Vec<String>,
        /// 整形した表示の、1文字ごとの色。`view.lines` と同じ並びで、元の文を表示する間は空である。
        md_styles: Vec<Vec<Style>>,
        /// 整形後の各行が元の何行目かを、`view.lines` と同じ並びで持つ。
        /// 整形すると行数も順も変わるため、見出しの一覧の行番号をカーソルの行に読み替えるときに使う。
        md_map: Vec<usize>,
        /// 最後に折り返した内側の幅。幅が変わり、整形し直しが要るかを描画が判断する。
        md_width: u16,
        /// 整形後の色を計算したときのテーマの番号。`:theme` で変わったら色を計算し直す。
        md_gen: u64,
        /// 整形した後に表示する、元の行の番号。切り替えの前後で同じ位置を表示するために使う。
        /// 行の対応表は整形の後にできるため、行の番号を先に置いておく。
        md_seek: Option<usize>,
        /// 行ごとの git blame。空でなければ左に表示する。`B` で切り替える。
        blame: Vec<cian_core::git::BlameLine>,
        /// 色分けに使う言語。分からない場合は `None` で、元の文を表示する間だけ使う。
        hl_lang: Option<cian_core::highlight::Lang>,
        /// 1文字ごとの色分けの結果。`view.lines` と同じ並びである。
        /// 計算するまでは空で、編集か文字コードの変更で空に戻して計算し直す。
        hl: Vec<Vec<Style>>,
        /// 開いたまま編集して保存できるテキストか。
        /// 16進の表示や Office 文書から取り出した文字では偽になる。
        editable: bool,
        /// 内蔵エディタで編集中か。真の間は、キーを移動ではなく入力に使う。`i` で入り、`Esc` で抜ける。
        editing: bool,
        /// 保存していない編集があるか。
        dirty: bool,
        /// 取り消しの履歴。編集のたびに全部の行を1つずつ保存する。
        /// 1回の挿入を1つと数えるため、段落を打った後の `u` は段落ごと取り消す。
        undo: Vec<ViewerSnap>,
        /// 左に隠れている桁数。長い行を折り返すとレコードの形が崩れるため、横にスクロールする。
        hscroll: usize,
        /// 矩形選択で `$` を使ったか。真の間は、長さの違う各行の行末までを選ぶ。
        /// `A` を使うと、各行の行末に同じ文字を追加できる。
        block_eol: bool,
        /// `R` の上書き入力か。打った文字が右の文字を押し出さず、置き換える。Esc で抜ける。
        replacing: bool,
        /// 開いている置換バー（Ctrl+H か `:replace`）。
        replace: Option<Box<ReplaceBar>>,
        /// `u` で取り消した内容。`Ctrl+R` か `Ctrl+Y` で戻す。
        /// 次の編集で空にする。編集した後の内容には、取り消した内容を重ねられないためである。
        redo: Vec<ViewerSnap>,
    },
    /// 2つのディレクトリを下の階層まで比べ、違いのあるパスを並べた一覧。
    DirCompare {
        left: String,
        right: String,
        left_root: PathBuf,
        right_root: PathBuf,
        entries: Vec<cian_core::dirdiff::Entry>,
        cursor: usize,
        scroll: usize,
        truncated: bool,
    },
    /// 左右のペインのファイルを並べた差分。全部の行と、同じ行を畳んだ結果の両方を持つ。
    /// 畳む切り替えのたびに計算すると、描画が遅くなるためである。
    Diff {
        left: String,
        right: String,
        /// 比べている2つのファイル。文字コードを変えて比べ直すときと、結果を保存するときに使う。
        left_path: PathBuf,
        right_path: PathBuf,
        /// 両方のファイルを読んだ文字コード。
        encoding: cian_core::viewer::TextEncoding,
        result: cian_core::diff::Diff,
        folded: Vec<cian_core::diff::Row>,
        fold: bool,
        scroll: usize,
        /// 確定した検索の文字。含む行を強調し、`n`・`N` で移動する。検索していない間は `None` である。
        find: Option<String>,
        /// `/` の検索の入力中の文字。
        find_input: Option<String>,
    },
    /// 書庫の中身の一覧。一覧から取り出せる。
    Archive {
        path: PathBuf,
        members: Vec<cian_core::archive::Member>,
        cursor: usize,
        scroll: usize,
    },
    /// コピーか移動の送り先を選ぶ一覧。最近の送り先と、パスを入力する行を並べる。
    DestPicker { op: PendingOp, targets: Vec<PathBuf>, cursor: usize },
    /// 下の階層までの検索の結果。見つかった順に増える。
    FindResults { hits: Vec<cian_core::search::Hit>, cursor: usize, scroll: usize },
    /// まとめて置換する前に、変わる行を全部並べた確認の一覧。
    /// `Popup` を大きくしないために `Box` で持つ。
    GrepReplace(Box<ReplacePlan>),
    /// SSH の接続。ホストを選び、次にユーザーを選ぶ。
    SshHosts { cursor: usize, filter: String },
    SshUsers { host: usize, cursor: usize },
    /// SFTP でサーバーの中を見て、受け取るファイルを選ぶ画面。
    /// `cwd` はサーバーのディレクトリ、`marked` は選んだファイルの名前である。
    RemoteBrowser {
        label: String,
        cwd: String,
        entries: Vec<cian_scp::RemoteEntry>,
        cursor: usize,
        scroll: usize,
        marked: std::collections::BTreeSet<String>,
        loading: bool,
        /// 受け取るファイルを選ぶか、送り先のフォルダを選ぶか。
        purpose: BrowsePurpose,
    },
    /// サーバーのファイルの受け取り先を選ぶ一覧。左右のペイン・デスクトップ・入力したパスから選ぶ。
    /// `files` は選んだファイルのサーバーのパスである。
    LocalDest { files: Vec<String>, cursor: usize },
    /// テーマの一覧。カーソルを動かすと見た目がすぐ変わり、Enter で決定し、Esc で元に戻す。
    /// `scope` は、全体と1つのペインのどちらを変えるかを示す。
    ThemePicker { cursor: usize, scope: ThemeScope },
    /// 定型コマンドの一覧。選んだ物を、アクティブなシェルに送る。
    /// 項目は `config.snippets` から取り、`filter` で絞り込む。
    Snippets { cursor: usize, filter: String },
    /// 設定に `confirm = true` がある定型コマンドを送る前の確認。
    ConfirmSnippet { name: String, cmd: String, enter: bool },
    Search { buffer: String },
    History { entries: Vec<PathBuf>, cursor: usize },
    /// ショートカット。`entries` は全体の階層である。
    /// `path` は開いているグループまでの番号の並び、`cursor` は開いているグループの中の位置である。
    Shortcuts { entries: Vec<Shortcut>, cursor: usize, path: Vec<usize> },
    ConfirmQuit,
    ConfirmClose { target: CloseTarget },
    /// `side` のペインに新しいタブを開く前の確認。
    /// タブを閉じるキーと隣り合い、確認しないと押し間違いのたびにタブが増えるためである。
    ConfirmNewTab { side: FocusedPane },
    /// AI が提案したコマンドの確認。自動では実行せず、利用者が確かめた後にシェルの入力行へ入れる。
    /// `description` は依頼の文で、`r` で指示を足して頼み直すときに使う。
    AiShellConfirm { command: String, description: String },
    /// AI との会話。`log` は会話の記録、`pending` は返事を待っているかである。
    /// `sel` はコピーのために選んだ行の範囲 `(起点, 終点)` で、折り返した後の行で数える。
    AiChat {
        input: String,
        log: Vec<ChatMsg>,
        scroll: usize,
        pending: bool,
        sel: Option<(usize, usize)>,
        /// 続けて打った質問を送る相手。
        mode: ChatMode,
        /// 会話の画面の見た目（[`ChatSkin`] を参照）。
        skin: ChatSkin,
    },
    /// AI の会話の履歴の一覧（会話の画面で `Ctrl+R`）。新しい順に並べる。
    /// Enter で開き直し、`d` で消す。
    AiHistory { cursor: usize },
    /// 表示の切り替えのメニュー（`T`）。項目のオンとオフをメニューの中で切り替える。
    Toggles { cursor: usize },
    /// OS が断ったコピーか移動を、別の方法でやり直すかの確認。`why` は OS のエラーの文である。
    /// `conflict` は [`Popup::ConfirmTransfer`] の選択である。引き継がないと「飛ばす」が上書きに変わる。
    ConfirmRetry {
        op: PendingOp,
        targets: Vec<PathBuf>,
        dest: PathBuf,
        conflict: Conflict,
        how: RetryHow,
        why: String,
    },
    /// コミットメッセージの編集。`dir` は対象のリポジトリ、`stat` は変更の要約、`editing` は入力中かを表す。
    /// `drafted` は AI の下書きかを表し、枠のタイトルだけが変わる。
    CommitMessage { buffer: String, stat: String, dir: PathBuf, editing: bool, drafted: bool },
    /// 名前の変更案（古い名前と新しい名前）の一覧。行ごとに選べる。
    /// 承認すると、チェックした項目の名前を変える。
    RenameReview { items: Vec<RenameItem>, cursor: usize, scroll: usize },
    /// 管理中のファイルの変更を破棄する前の確認。コミットしていない作業が失われるためである。
    ConfirmDiscard { targets: Vec<PathBuf>, dir: PathBuf },
    /// 中身が同じファイルの一覧。グループに分け、行ごとに選べる。
    /// 承認すると、チェックしたファイルを通常の削除の確認へ渡す。
    DupeReview { items: Vec<DupeItem>, cursor: usize, scroll: usize },
}

/// サーバーの一覧を開いた目的。ファイルを受け取るか、手元のファイルを送る先のフォルダを選ぶかである。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum BrowsePurpose {
    Download,
    Upload,
}

/// [`Popup::ThemePicker`] が変える対象。アプリ全体か、1つのファイルペインである。
/// どちらも、取り消したときに戻す値を持つ。
#[derive(Clone, Debug)]
pub(crate) enum ThemeScope {
    /// アプリ全体のテーマ。`revert` は開いたときの配色である。
    App { revert: ResolvedTheme },
    /// 1つのファイルペインのテーマ。`side` は 0 が左、1 が右である。
    /// `revert` は元のテーマの名前で、`None` はアプリ全体に合わせていたことを表す。
    Pane { side: usize, revert: Option<String> },
}

/// 重複したファイルの1つ。`group` は0から数えたグループの番号で、同じ番号は中身が一致する。
/// `keeper` は残す1つの印である。初めにチェックを外し、承認しても1つは残るようにする。
#[derive(Debug, Clone)]
struct DupeItem {
    path: PathBuf,
    group: usize,
    keeper: bool,
    selected: bool,
}

/// 名前の変更案の1つ。`path` の名前を `old` から `new` に変える。
/// `new` は同じディレクトリの中のファイル名である。
#[derive(Debug, Clone)]
struct RenameItem {
    path: PathBuf,
    old: String,
    new: String,
    selected: bool,
}

/// 確認の一覧（重複と名前の変更）に共通する操作。どちらの行もチェック欄とパスを持つ。
/// キーとマウスの処理を共用するために定める。
trait Checkable {
    fn checked(&mut self) -> &mut bool;
    fn is_checked(&self) -> bool;
    /// 行が指すパス。
    fn path(&self) -> &std::path::Path;
}

macro_rules! checkable {
    ($($t:ty),+) => {$(impl Checkable for $t {
        fn checked(&mut self) -> &mut bool { &mut self.selected }
        fn is_checked(&self) -> bool { self.selected }
        fn path(&self) -> &std::path::Path { &self.path }
    })+};
}
checkable!(DupeItem, RenameItem);

/// 確認の一覧でチェックしたパスを返す。
fn checked_paths<T: Checkable>(items: &[T]) -> Vec<PathBuf> {
    items.iter().filter(|it| it.is_checked()).map(|it| it.path().to_path_buf()).collect()
}

/// 確認の一覧に共通するキーの処理。1行の移動、両端への移動、1行と全部の行のチェックを扱う。
/// 承認のキーは一覧ごとに違うため、呼ぶ側が扱う。
pub(crate) fn review_list_key<T: Checkable>(items: &mut [T], cursor: &mut usize, code: KeyCode) {
    let n = items.len();
    match code {
        KeyCode::Char('j') | KeyCode::Down => {
            if n > 0 { *cursor = (*cursor + 1).min(n - 1); }
        }
        KeyCode::Char('k') | KeyCode::Up => *cursor = cursor.saturating_sub(1),
        KeyCode::Char('g') | KeyCode::Home => *cursor = 0,
        KeyCode::Char('G') | KeyCode::End => *cursor = n.saturating_sub(1),
        // Space はカーソルの行を切り替える。`a` は全部の行をチェックし、全部チェック済みなら外す。
        KeyCode::Char(' ') => {
            if let Some(it) = items.get_mut(*cursor) {
                let on = it.checked();
                *on = !*on;
            }
        }
        KeyCode::Char('a') => {
            let all_on = items.iter_mut().all(|it| *it.checked());
            for it in items.iter_mut() { *it.checked() = !all_on; }
        }
        _ => {}
    }
}

/// 確認の一覧に共通するマウスの処理。
/// 行をクリックするとカーソルが移ってチェックが切り替わり、ホイールで上下に動く。
pub(crate) fn review_list_mouse<T: Checkable>(
    items: &mut [T],
    cursor: &mut usize,
    scroll: &mut usize,
    body: Rect,
    ev: MouseEvent,
) {
    let n = items.len();
    match ev.kind {
        MouseEventKind::Down(MouseButton::Left) => {
            if ev.row < body.y || ev.row >= body.y + body.height { return; }
            let idx = *scroll + (ev.row - body.y) as usize;
            if idx < n {
                *cursor = idx;
                let on = items[idx].checked();
                *on = !*on;
            }
        }
        MouseEventKind::ScrollDown => *scroll = (*scroll + 1).min(n.saturating_sub(1)),
        MouseEventKind::ScrollUp => *scroll = scroll.saturating_sub(1),
        _ => {}
    }
}

/// 選んだ文字コードを適用する対象。
#[derive(Debug, Clone)]
enum EncTarget {
    /// アクティブなシェルのペインの出力。
    Shell,
    /// 退避した F3 のビューア。文字コードを決めた後に読み直して戻す。
    Viewer(Box<Popup>),
    /// 退避したファイルの差分。選んだ文字コードで比べ直す。
    Diff(Box<Popup>),
}

/// 置換バー。検索と置換の2つの欄と、3つの切り替えを、`:` や `/` と同じ行に表示する。
/// ダイアログにすると、置き換える箇所が隠れて結果を確かめられないためである。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct ReplaceBar {
    pub(crate) find: String,
    pub(crate) with: String,
    /// 入力中の欄。偽は検索、真は置換である。
    pub(crate) in_with: bool,
    /// 検索の欄の読み方。打ったままの文字・ワイルドカード・正規表現の3つから選ぶ。
    pub(crate) pattern: cian_core::substitute::Pattern,
    /// 大文字と小文字を区別するか。初期設定では、他の検索と同じく区別しない。
    pub(crate) case_sensitive: bool,
    /// 単語全体が一致した場合だけを対象にするか。
    pub(crate) word: bool,
}

/// 矩形の編集で打つ文字の入力。入力欄を開くと選択を消すため、キーを押下した時点の矩形を持つ。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct BlockInput {
    pub(crate) block: cian_core::textops::Block,
    pub(crate) kind: BlockEdit,
    pub(crate) text: String,
}

/// 打った文字を矩形のどこに入れるか。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum BlockEdit {
    /// `I`：各行の、矩形の左端に入れる。
    Insert,
    /// `A`：各行の、矩形の右端に入れる。
    Append,
    /// `c`：矩形の中を置き換える。
    Replace,
    /// 行選択の `I`：各行の先頭に入れる。
    LineStart,
    /// 行選択の `A`：長さの違う各行の、行末に入れる。
    LineEnd,
}

/// 行単位の変換（`:sort`・`:han`・`:reindent` など）。行を受け取って行を返す。
/// 型をそろえ、選択範囲にもファイル全体にも同じ呼び出しで使えるようにする。
pub(crate) type LineTransform = Box<dyn Fn(&[String]) -> Vec<String>>;

/// `:s/old/new/c` の途中の状態。残りの一致と、答えた件数を持つ。
/// 一致は順に確かめる。置き換えると同じ行の後ろの一致がずれるため、位置を進めるたびに直す。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SubWalk {
    pub(crate) hits: Vec<cian_core::substitute::Hit>,
    pub(crate) idx: usize,
    pub(crate) replaced: usize,
    pub(crate) skipped: usize,
}

/// 内蔵エディタの取り消し1回分。編集の前の全部の行とカーソルを持つ。
/// 編集できるのは設定やメモの大きさのファイルに限るため、差分ではなく全体を保存する。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ViewerSnap {
    pub(crate) lines: Vec<String>,
    pub(crate) line: usize,
    pub(crate) col: usize,
    /// 16進の編集で戻すバイト列。テキストの編集では `None` で、`lines` を戻す。
    pub(crate) bytes: Option<Vec<u8>>,
}

/// 内蔵エディタのキー操作の方式。バッファ・取り消し・選択・検索・保存は2つの方式で共用する。
/// 違いは、ノーマルモードがあるかどうかだけである。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum EditStyle {
    /// vi と同じくモードを持つ。`i` を押下するまでは文字を入力しない。初期設定の方式である。
    Vim,
    /// メモ帳と同じく、いつでも文字を入力する。矢印で移動し、Shift と矢印で選択する。
    /// モードが無いため、`:` もコマンド行を開かずに文字として入る。
    Notepad,
}

impl EditStyle {
    fn from_name(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "vim" | "vi" => Some(Self::Vim),
            "notepad" | "plain" | "normal" => Some(Self::Notepad),
            _ => None,
        }
    }
}

/// F3 のビューアの選択の種類。vim の3種類と同じである。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ViewVisual {
    /// `v`：文字単位。起点からカーソルまでを選ぶ。
    Char,
    /// `V`：行単位。起点からカーソルまでの行を選ぶ。
    Line,
    /// `Ctrl-v`：矩形。起点とカーソルを角とする範囲を選ぶ。
    Block,
}

/// ポップアップの中のクリックできる範囲。`draw_popup` が登録し、マウスの処理が読む。
/// 配置を知る描画の側が記録するため、マウスの側で配置を計算し直さずに済む。
#[derive(Debug, Clone, Copy)]
struct PopupZone {
    rect: Rect,
    kind: ZoneKind,
}

/// [`PopupZone`] をクリックしたときの動作。代わりになるキーで表し、既存のキーの処理に渡す。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ZoneKind {
    /// 番号の行にカーソルを移し、Enter と同じく決定する。
    SelectRow(usize),
    /// 文字のキーの代わり（確認のダイアログの y・n・a・r のボタン）。
    Char(char),
    /// Enter と Esc の代わり（ダイアログの決定と取り消し）。
    Enter,
    Esc,
}

/// ssh が求めるまで保持するパスワード。ssh は標準入力ではなく端末から読むため、端末に書き込む。
/// 入力を求める表示を待って送る。鍵で入るホストは求めないため、送らずに期限が切れる。
struct PendingAuth {
    secret: String,
    /// 保持する期限。鍵での接続・拒否・別の質問（ホスト鍵の確認や MFA）では、期限が来ると消す。
    deadline: Instant,
    /// 送り先になる、`ssh` を入力したシェル。`None` は `ssh` がまだシェルに届いていないことを示し、届くまで送らない。
    /// 選択中のシェルに送ると、利用者が切り替えた別のシェルに、違うサーバーのパスワードが届くためである。
    at: Option<secret_wait::ShellId>,
}

/// パスワードがログやパニックの文に出ないように、`Debug` を手で書く。
impl std::fmt::Debug for PendingAuth {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PendingAuth").field("secret", &"<redacted>").finish()
    }
}

/// パスワードの入力を求める表示を待つ時間。
/// ウィンドウ版も同じ値を使うように、表示を見分ける規則と一緒に cian-core に置く。
use cian_core::auth::AUTH_WINDOW;

/// 同じ行を、この間隔より短く2回クリックした場合にダブルクリックと数える。
const DOUBLE_CLICK: Duration = Duration::from_millis(400);

/// 別スレッドで実行中のファイル操作。進み具合を受け取り、`cancel` で止める。
/// イベントの処理の中で実行すると、大きなファイルのコピーが終わるまで画面が止まるためである。
struct OpJob {
    rx: std::sync::mpsc::Receiver<OpMsg>,
    cancel: Arc<AtomicBool>,
    /// ポップアップに表示する操作の名前。
    label: &'static str,
    latest: cian_core::progress::Progress,
    started: Instant,
    /// 操作が失敗せずに終わった場合に、取り消しの履歴へ積む内容。移動で使う。
    undo: Option<UndoAction>,
    /// 転送したバイト数が最後に増えた時刻。遅いだけか、止まっているかを区別する。
    /// [`OP_STALL_SECS`] 秒増えなければ、止まっているという警告を表示する。
    last_progress: Instant,
    /// 中止を頼んだ時刻。システムコールで止まったスレッドは中止に応じない。
    /// 応じないまま時間が過ぎたら、待たずに切り離す方法を表示する。
    cancel_requested: Option<Instant>,
}

/// 実行中の操作が終わるのを待っているファイル操作。
struct QueuedOp {
    label: &'static str,
    /// 失敗した転送をやり直せるように、2回以上呼べる形で持つ。
    work: Box<dyn FnMut(&mut cian_core::progress::Ctl) -> OpReport + Send>,
    /// 失敗したときに自動でやり直す残りの回数。転送だけに付ける。
    /// 手元の操作は、やり直しても同じ理由で失敗するためである。
    retries: u8,
}

/// 転送したバイト数が増えない場合に、止まっていると表示するまでの秒数。
/// テープ装置や混んだ回線は遅いだけの場合があるため、自動では中止しない。
const OP_STALL_SECS: u64 = 30;
/// 中止に応じないスレッドを切り離す方法を表示するまでの秒数。切り離すと、待ち行列が次へ進む。
const OP_ABANDON_GRACE_SECS: u64 = 5;

/// 元に戻せるファイル操作。`u` の取り消しの履歴に積む。
/// 削除は OS のゴミ箱から戻せるため、含めない。
#[derive(Debug, Clone)]
pub(crate) enum UndoAction {
    /// `to` の名前を `from` に戻す。
    Rename { from: PathBuf, to: PathBuf },
    /// 作ったファイルかディレクトリを消す。
    Created { path: PathBuf },
    /// 各組の `.0`（今の場所）を `.1`（元の場所）へ戻す。
    Moved { pairs: Vec<(PathBuf, PathBuf)> },
    /// `paths`（コピーで新しくできた物）だけをゴミ箱へ送る。[`cian_core::ops::copy_creates`] が求める。
    /// 上書きしたファイルを含めると、取り消しで元からあったファイルまで消える。`srcs` と `dest` は `Ctrl+Y` のやり直しで使う。
    Copied { srcs: Vec<PathBuf>, dest: PathBuf, paths: Vec<PathBuf> },
}

enum OpMsg {
    Tick(cian_core::progress::Progress),
    Done(OpReport),
}

/// 別スレッドで実行中のディレクトリの比較。進み具合を送り、全部を比べ終えた時点で結果を渡す。
struct DiffJob {
    rx: std::sync::mpsc::Receiver<DiffMsg>,
    cancel: Arc<AtomicBool>,
    left_root: PathBuf,
    right_root: PathBuf,
    left: String,
    right: String,
    /// 進捗の表示に使う、最新の進み具合。
    latest: cian_core::progress::Progress,
    label: &'static str,
    started: Instant,
}

enum DiffMsg {
    Tick(cian_core::progress::Progress),
    Done(cian_core::dirdiff::DirDiff),
}

/// 分割したビューアの、左右の比較の結果。
#[derive(Debug, Clone)]
pub(crate) struct ViewerDiff {
    /// 行ごとの印。`mine` は選んでいる側、`theirs` は反対側である。
    pub(crate) mine: Vec<cian_core::diff::Mark>,
    pub(crate) theirs: Vec<cian_core::diff::Mark>,
    /// 比べたときの両方の中身のハッシュ。変わっていれば比べ直す。
    pub(crate) fp: (u64, u64),
}

/// ファイルの構造。見出しの一覧と折りたたみの両方に使う。
#[derive(Debug, Clone)]
pub(crate) struct Shape {
    /// 見出しと定義。ファイルの中の順に並べる。
    pub(crate) items: Vec<cian_core::outline::Item>,
    /// 見出しの一覧を表示するか。見出しがあるファイルでは、初めから表示する。
    pub(crate) shown: bool,
    /// 閉じた折りたたみの先頭の行。`items` の番号ではなく、ファイルの行番号で持つ。
    /// 見出しを読み直しても、同じ行に見出しがあれば折りたたみが残るためである。
    pub(crate) folds: std::collections::BTreeSet<usize>,
    /// 見出しを読んだときの中身の簡単な指紋。毎フレーム読み直さずに、編集があったかを調べる。
    pub(crate) fp: (usize, usize),
}

impl Shape {
    /// `lines` の構造を読む。見出しが無いか、読み方の分からない種類なら `None` を返す。
    /// `prev` があれば、表示の有無と折りたたみを引き継ぐ。
    pub(crate) fn read(
        path: &std::path::Path,
        lines: &[String],
        prev: Option<&Shape>,
    ) -> Option<Box<Shape>> {
        let items = cian_core::outline::outline(path, lines);
        if items.is_empty() {
            return None;
        }
        // 見出しが残っている行の折りたたみだけを引き継ぐ。
        // 見出しの無くなった行で畳むと、隠れた範囲の先頭が画面に出ないためである。
        let folds = prev
            .map(|p| p.folds.iter().copied().filter(|l| items.iter().any(|i| i.line == *l)).collect())
            .unwrap_or_default();
        Some(Box::new(Shape {
            items,
            shown: prev.map(|p| p.shown).unwrap_or(true),
            folds,
            fp: fingerprint(lines),
        }))
    }

    /// `line` 行を先頭とする折りたたみの範囲を返す。下に中身が無ければ `None` を返す。
    pub(crate) fn extent_at(&self, line: usize, total: usize) -> Option<(usize, usize)> {
        let idx = self.items.iter().position(|i| i.line == line)?;
        cian_core::outline::extent(&self.items, idx, total)
    }

    /// 各行が、閉じた折りたたみに隠れているかを返す。
    /// 見出しの行は隠さない。隠すと、全部を閉じたときにファイルの中身が画面から消えるためである。
    pub(crate) fn hidden(&self, total: usize) -> Vec<bool> {
        let mut out = vec![false; total];
        for line in &self.folds {
            if let Some((start, end)) = self.extent_at(*line, total) {
                for h in out.iter_mut().take(end.min(total.saturating_sub(1)) + 1).skip(start + 1) {
                    *h = true;
                }
            }
        }
        out
    }

    /// `line` を隠している一番外側の折りたたみの、見出しの行を返す。
    /// 隠れた行にあるカーソルを、見える行へ戻すために使う。
    pub(crate) fn enclosing_fold(&self, line: usize, total: usize) -> Option<usize> {
        self.folds
            .iter()
            .copied()
            .filter(|f| {
                self.extent_at(*f, total).is_some_and(|(s, e)| line > s && line <= e)
            })
            .min()
    }
}

/// 全部の文字から計算したハッシュ。左右の比較の間だけ使う。
/// [`fingerprint`] は行数とバイト数が同じ編集を見落とし、違う2つを同じと表示するためである。
pub(crate) fn content_key(lines: &[String]) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    lines.hash(&mut h);
    h.finish()
}

/// 行数とバイト数だけで作る、中身の簡単な指紋。ハッシュより速い。
pub(crate) fn fingerprint(lines: &[String]) -> (usize, usize) {
    (lines.len(), lines.iter().map(|l| l.len()).sum())
}

/// 承認を待っている一括の置換。変える行、読めなかったファイル、一覧のカーソルの位置を持つ。
#[derive(Debug, Clone)]
pub(crate) struct ReplacePlan {
    /// 変わる行を1件ずつ、[`cian_core::grepedit::plan`] が見つけた順に並べる。
    /// 順はファイルごとで、ファイルの中は行の順である。
    pub(crate) changes: Vec<cian_core::grepedit::Change>,
    pub(crate) skipped: Vec<cian_core::grepedit::Skipped>,
    pub(crate) cursor: usize,
    pub(crate) scroll: usize,
    /// タイトルに表示する `古い文字 → 新しい文字`。一覧を表示する時点で、入力欄は閉じている。
    pub(crate) what: String,
}

/// 別スレッドで実行中の、下の階層までの検索。
/// 結果は1件ずつ届くため、大きなディレクトリでも検索の途中から選べる。
struct FindJob {
    rx: std::sync::mpsc::Receiver<FindMsg>,
    cancel: Arc<AtomicBool>,
    /// ポップアップのタイトルに使う文字。描画の間は `popup` を可変で借りるため、先に作っておく。
    root_label: String,
    query: String,
    mode: cian_core::search::Mode,
    done: Option<cian_core::search::Outcome>,
    /// 結果を一覧の画面ではなく、アクティブなペインに表示する場合の名前（下の階層をまとめた表示）。
    /// 検索が終わった時点で、集めた結果をペインに並べる。
    to_pane: Option<String>,
}

enum FindMsg {
    Hit(cian_core::search::Hit),
    Done(cian_core::search::Outcome),
}

/// 断られた転送をやり直す方法。先に `Backup` を提案し、失敗した後にだけ `Elevate` を提案する。
/// 管理者で起動した cian なら `Backup` で足り、昇格が要るかは robocopy の結果で分かるためである。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RetryHow {
    /// `robocopy /B` を実行する。管理者のバックアップの権限で読み書きし、アクセス権は変えない。
    Backup,
    /// UAC で昇格した新しいプロセスで実行する。
    Elevate,
}

/// AI の返事の使い方。1つの受け取りの処理を、すべての AI の機能で共用するために持つ。
#[derive(Debug, Clone)]
enum AiPurpose {
    /// 会話の記録に加える。
    Chat,
    /// 確認の後にシェルの入力行へ入れるコマンド。
    /// `description` は依頼の文で、頼み直すときに使う。
    ShellCommand { description: String },
    /// ステージした差分から作るコミットメッセージ。
    /// `dir` と `stat` は、編集の画面から元のリポジトリへコミットするために引き継ぐ。
    CommitMessage { dir: PathBuf, stat: String },
}

/// 返事を待っている AI への依頼。別スレッドが返事かエラーの文を送り、`purpose` が使い方を示す。
struct AiJob {
    rx: std::sync::mpsc::Receiver<Result<String, String>>,
    purpose: AiPurpose,
}

/// 開いているファイルの一部を、AI にどう扱わせるか。
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum AiOverText {
    Writing,
    Command,
    Code,
}

/// 会話の相手。続けて打った質問を、会話を始めたときと同じ相手に送るために持つ。
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
enum ChatMode {
    /// 手元の python で動く `:ai`。相手は1つだけである。
    Ai,
}

impl ChatMode {
    /// `ai_history.json` に書く名前。
    fn stored(self) -> &'static str {
        match self {
            ChatMode::Ai => "Ai",
        }
    }

    /// `ai_history.json` の名前から相手を求める。知らない名前も断らずに `Ai` とする。
    /// 断ると、別の版が書いた会話を読めなくなるためである。
    fn from_stored(_name: &str) -> Self {
        ChatMode::Ai
    }
}

/// 会話の画面の見た目。枠のタイトルと、手元のモデルの色や署名を使うかを持つ。
/// タイトルは開いた操作の名前にするため、送り先の [`ChatMode`] とは分ける。会話と一緒に保存する。
pub(crate) use cian_core::chatlog::Skin as ChatSkin;

/// 端末版で [`ChatSkin`] を作る2つの方法。
/// 型は `cian-core` にあり、端末版だけの作り方を `impl` で足せないため、トレイトにする。
pub(crate) trait ChatSkinExt {
    fn of(mode: ChatMode) -> Self;
    fn simple(title: impl Into<String>) -> Self;
}

impl ChatSkinExt for ChatSkin {
    /// 相手ごとの既定の見た目。操作ごとの名前が無い場合に使う。
    fn of(mode: ChatMode) -> Self {
        ChatSkin { title: mode.title().to_string(), simple: mode == ChatMode::Ai }
    }
    /// 手元のモデルの画面。開いた操作の名前をタイトルにする。
    fn simple(title: impl Into<String>) -> Self {
        ChatSkin { title: title.into(), simple: true }
    }
}

impl ChatMode {
    /// 会話のタイトルに表示する名前。
    fn title(self) -> &'static str {
        match self {
            ChatMode::Ai => "Chat",
        }
    }
    /// 履歴の一覧に表示する短い名前。
    fn badge(self) -> &'static str {
        match self {
            ChatMode::Ai => "simple",
        }
    }
}

/// AI の会話の1件。`ai_history.json` の1行で、エンジンがウィンドウ版に渡す形でもある。
/// 2つの前端が同じファイルを読むため、`cian-core` の定義を使う。
pub(crate) use cian_core::chatlog::Turn as ChatMsg;

/// 縮む動きが終わった後に行う処理。
#[derive(Debug, Clone, Copy)]
enum PendingClose {
    /// シェルのアクティブなペインを取り除く。
    ShellPane,
}

/// コピーと切り取りの対象のファイル。貼り付けの規則が2つの前端で違わないように、`cian-core` に置く。
pub(crate) use cian_core::clip::{self, Clipboard as FileClipboard, Op as ClipOp};

/// ペインの背景色の候補を ratatui の色で返す。名前と色は `cian_core::theme::PANE_BG_PRESETS` が持つ。
/// 両方の前端が同じ表を使う。表を分けると、同じ名前で違う色になるためである。
fn pane_bg_presets() -> Vec<(&'static str, Option<Color>)> {
    cian_core::theme::PANE_BG_PRESETS
        .iter()
        .map(|(name, rgb)| {
            (*name, rgb.map(|c| Color::Rgb((c >> 16) as u8, (c >> 8) as u8, c as u8)))
        })
        .collect()
}

/// マクロの `bg = "…"` を色にする。候補の名前（最初の単語で照合する）か、色の指定を受け付ける。
/// `default` と、読めない指定では `None` を返す。
pub(crate) fn resolve_bg(spec: &str) -> Option<Color> {
    if let Some(c) = cian_core::theme::pane_bg(spec) {
        return Some(Color::Rgb((c >> 16) as u8, (c >> 8) as u8, c as u8));
    }
    // 色を持たない候補の名前（`default`）では `None` を返す。ほかの文字は色の指定として読む。
    if cian_core::theme::PANE_BG_PRESETS
        .iter()
        .any(|(n, _)| n.split_whitespace().next().unwrap_or(n).eq_ignore_ascii_case(spec.trim()))
    {
        return None;
    }
    theme::parse_color(spec)
}

/// 閉じる確認で、承認したときに閉じる物。
#[derive(Debug, Clone, Copy)]
enum CloseTarget {
    /// シェルの、アクティブなペイン。
    ShellPane,
    /// シェルの、選んでいるタブ全体（F10）。分割したペインも全部閉じる。
    /// 確認しないと、キーを1回押しただけで、動いているシェルが全部終了する。
    ShellTab,
    /// ファイルペインの、選んでいるタブ。
    FileTab(FocusedPane),
    /// エディタのパネルで開いている、保存していない編集のあるファイル。
    /// 編集が無い場合は失われる物が無いため、確認せずに閉じる。
    ViewerFile,
}

#[derive(Debug, Clone)]
enum InputKind {
    Rename { original: PathBuf },
    NewFile { parent: PathBuf },
    NewDir { parent: PathBuf },
    /// ショートカットの名前。`path` は入れるグループ、`edit_idx` は既存の名前を変える場合の番号である。
    /// `group` が真の場合は、行き先を持たないフォルダを作る。
    ShortcutName { path: Vec<usize>, edit_idx: Option<usize>, group: bool },
    ShortcutTarget { path: Vec<usize>, edit_idx: Option<usize>, name: String },
    /// 移動先のパス。ファイルのパスなら開く。
    JumpPath,
    /// 現在のディレクトリから下の階層まで探す、ファイルの名前。
    FindRecursive,
    /// 現在のディレクトリより下のファイルの中から探す文字。
    GrepRecursive,
    /// まとめて置換するときの、新しい文字。
    /// `paths` は検索に一致したファイル、`pattern` は検索した文字である。
    GrepReplaceWith { paths: Vec<PathBuf>, pattern: String },
    /// コピーか移動の送り先として入力するディレクトリ。
    DestPath { op: PendingOp, targets: Vec<PathBuf> },
    /// 作成する zip のパスワード。画面では伏せ字にする。
    ZipPassword { dest: PathBuf, sources: Vec<PathBuf> },
    /// 1つのファイルを `dest_dir` へコピーか移動するときの、新しい名前。
    TransferAs { op: PendingOp, src: PathBuf, dest_dir: PathBuf },
    /// シェルの記録を書くディレクトリ。ファイル名は自動で付ける。
    LogDir,
    /// シェルタブの名前。
    ShellName,
    /// AI がシェルのコマンドに直す、普通の文の説明。
    AiShellCmd,
    /// AI のコマンドが合わない場合の、追加の指示。
    /// 初めの依頼（`description`）と前の答え（`rejected`）も送り、前の答えを直させる。
    AiShellRefine { description: String, rejected: String },
    /// 差分の結果を保存するファイルの名前。入力欄が元の画面と入れ替わるため、3つの形式を全部持つ。
    /// 形式は拡張子で選ぶ。`.html`・`.htm`・`.md` 以外はテキストで保存する。
    DiffSaveAs { text: String, html: String, md: String },
    /// `sources` から作る書庫の名前。拡張子が無ければ、`kind` の拡張子を付ける。
    CompressName { kind: CompressKind, sources: Vec<PathBuf> },
    /// 取り出す zip のパスワード。画面では伏せ字にする。
    ExtractPassword { archive: PathBuf, members: Vec<String>, dest: PathBuf, strip: String },
    /// 開いている zip の中の、ファイルかディレクトリの新しい名前。
    RenameZipMember { archive: PathBuf, sub: String, from: String, is_dir: bool },
    /// 指定したパスの `svn commit` のメッセージ。
    SvnCommit { paths: Vec<PathBuf> },
    /// サーバーのファイルを受け取る、手元のディレクトリのパス。
    LocalDestPath { files: Vec<String> },
    /// `remote` へ送る `idx` 番目のファイルの権限（777 などの8進数。空なら変えない）。
    /// ファイルごとに変えられるように1つずつ尋ね、答えを `App::scp_upload_modes` に集める。
    UploadChmod { remote: String, idx: usize },
    /// `dir` に受け取ったファイルの権限。Unix の系統だけで使い、Windows では尋ねない。
    DownloadChmod { files: Vec<String>, dir: PathBuf },
    /// 複数のファイルの名前を変える規則。ひな形か `s/re/rep/flags` で書く。
    BulkRenamePattern { targets: Vec<PathBuf> },
    /// 手で入力する接続の1段目：`user@host[:port]`。
    /// `for_scp` は、シェルの接続ではなく転送のための接続かを表す。
    ManualSshTarget { for_scp: bool },
    /// 手で入力する接続の2段目：パスワード。画面では伏せ字にする。
    ManualSshPass { user: String, host: String, port: u16, for_scp: bool },
    /// `side` のサーバーのペインに作る、ディレクトリの名前（`A`）。
    RemoteMkdir { side: FocusedPane },
    /// `side` のサーバーのペインに作る、空のファイルの名前（`a`）。
    RemoteTouch { side: FocusedPane },
    /// `side` のサーバーのペインにある `from`（サーバーの絶対パス）の新しい名前。
    RemoteRename { side: FocusedPane, from: String },
}

/// 右クリックの「圧縮」のメニューで選ぶ書庫の形式。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CompressKind {
    Zip,
    /// パスワード付きの zip（AES-256）。
    ZipEnc,
    TarGz,
}

impl InputKind {
    /// 秘密の値の欄か。真の場合は伏せ字で表示する。
    fn is_secret(&self) -> bool {
        matches!(self, InputKind::ZipPassword { .. } | InputKind::ExtractPassword { .. } | InputKind::ManualSshPass { .. })
    }

    /// Shift+Enter で確定せずに改行を入れる欄か。
    /// AI への説明の欄だけを真にする。ファイル名の欄に改行が入ると、誤った名前になるためである。
    fn is_multiline(&self) -> bool {
        matches!(
            self,
            InputKind::AiShellCmd | InputKind::AiShellRefine { .. }
        )
    }
}

/// ショートカット。`target` を持つ項目か、`children` を持つグループのどちらかで、両方は持たない。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Shortcut {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub children: Option<Vec<Shortcut>>,
}

impl Shortcut {
    fn leaf(name: String, target: String) -> Self {
        Self { name, target: Some(target), children: None }
    }
    fn group(name: String) -> Self {
        Self { name, target: None, children: Some(Vec::new()) }
    }
    fn is_group(&self) -> bool {
        self.children.is_some()
    }
    fn target_str(&self) -> &str {
        self.target.as_deref().unwrap_or("")
    }

    /// Lua のファイルを読み書きする形から変換する。
    fn from_node(n: &cian_lua::shortcuts::Node) -> Self {
        Self {
            name: n.name.clone(),
            target: n.target.clone(),
            children: n.children.as_ref().map(|ch| ch.iter().map(Shortcut::from_node).collect()),
        }
    }

    fn to_node(&self) -> cian_lua::shortcuts::Node {
        cian_lua::shortcuts::Node {
            name: self.name.clone(),
            target: self.target.clone(),
            children: self.children.as_ref().map(|ch| ch.iter().map(Shortcut::to_node).collect()),
        }
    }
}

/// `path` の番号をたどった先のグループの項目を返す。たどれない場合は空を返す。
fn sc_level<'a>(entries: &'a [Shortcut], path: &[usize]) -> &'a [Shortcut] {
    let mut cur = entries;
    for &i in path {
        match cur.get(i).and_then(|s| s.children.as_deref()) {
            Some(ch) => cur = ch,
            None => return &[],
        }
    }
    cur
}

/// [`sc_level`] の、書き換えられる項目を返す版。
fn sc_level_mut<'a>(entries: &'a mut Vec<Shortcut>, path: &[usize]) -> Option<&'a mut Vec<Shortcut>> {
    let mut cur = entries;
    for &i in path {
        cur = cur.get_mut(i)?.children.as_mut()?;
    }
    Some(cur)
}

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
struct ShortcutsFile {
    #[serde(default)]
    shortcuts: Vec<Shortcut>,
}

pub struct ShortcutStore {
    pub entries: Vec<Shortcut>,
    pub path: PathBuf,
}

/// Lua の設定から [`cian_ai::AiConfig`] を作る。起動時と `:reload` で呼ぶ。
/// エンジンも同じ変換を使うため、変換の中身は cian-ai に置く。
pub(crate) fn ai_config_from(config: &cian_lua::Config) -> Option<cian_ai::AiConfig> {
    cian_ai::AiConfig::from_lua(config)
}

impl ShortcutStore {
    /// ショートカットを保存する Lua のファイル。
    /// 実行ファイルの隣にあれば、読むときも書くときも優先する（[`cian_lua`] を参照）。
    pub fn default_path() -> PathBuf {
        cian_lua::config_write_path("shortcuts.lua")
            .unwrap_or_else(|| PathBuf::from("shortcuts.lua"))
    }

    /// 移行する古い形式の `shortcuts.<ext>`。Lua のファイルと同じ順で探す。
    /// 順を変えると、実行ファイルの隣に置いた古いファイルが読まれない。
    fn legacy_path(ext: &str) -> Option<PathBuf> {
        cian_lua::config_read_path(&format!("shortcuts.{ext}"))
            .filter(|p| p.exists())
    }

    pub fn load_or_default() -> Self {
        // Lua のファイルを優先する。実行ファイルの隣、利用者のディレクトリの順に探す。
        if let Some(lua) = cian_lua::config_read_path("shortcuts.lua").filter(|p| p.exists()) {
            if let Ok(nodes) = cian_lua::shortcuts::load(&lua) {
                return Self { entries: nodes.iter().map(Shortcut::from_node).collect(), path: Self::default_path() };
            }
        }
        // Lua が無ければ古い YAML、次に TOML を読み、Lua のファイルに書く。
        // 変換に誤りがあっても元の内容から戻せるように、古いファイルは消さない。
        let path = Self::default_path();
        for ext in ["yaml", "toml"] {
            let Some(legacy) = Self::legacy_path(ext) else { continue };
            let Ok(text) = std::fs::read_to_string(&legacy) else { continue };
            let parsed = if ext == "yaml" {
                serde_yml::from_str::<ShortcutsFile>(&text).ok()
            } else {
                toml::from_str::<ShortcutsFile>(&text).ok()
            };
            if let Some(file) = parsed {
                let store = Self { entries: file.shortcuts, path };
                let _ = store.save();
                return store;
            }
        }
        Self { entries: Vec::new(), path }
    }

    pub fn save(&self) -> Result<()> {
        if let Some(parent) = self.path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let nodes: Vec<cian_lua::shortcuts::Node> = self.entries.iter().map(Shortcut::to_node).collect();
        std::fs::write(&self.path, cian_lua::shortcuts::to_lua(&nodes))?;
        Ok(())
    }
}

/// マウスでつかめるスクロールバー。描画がフレームごとに位置を記録し、マウスの処理が読む。
/// 記録しないと、バーを表示してもドラッグで動かせない。
#[derive(Debug, Clone, Copy)]
pub(crate) struct ScrollTrack {
    pub(crate) rect: Rect,
    pub(crate) what: ScrollWhat,
    /// バー全体が表す行数（または桁数）。
    pub(crate) total: usize,
    /// 画面に見えている行数。つまみの長さになる。
    pub(crate) shown: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ScrollWhat {
    /// ファイルの一覧のカーソル。
    Pane(FocusedPane),
    /// エディタのパネルの、縦と横。
    ViewerRows,
    ViewerCols,
}

/// ペインのディレクトリのバージョン管理の種類。
/// どちらも同じ [`cian_core::git::RepoStatus`] で状態を返すため、画面の表示は共通である。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Vcs {
    Git,
    Svn,
}

/// ペインごとに保持するバージョン管理の状態と、状態を調べたディレクトリ。
struct GitState {
    cwd: PathBuf,
    /// 状態を調べたバージョン管理の種類。どちらの管理下でもなければ `None` である。
    kind: Option<Vcs>,
    status: Option<cian_core::git::RepoStatus>,
}

#[derive(Debug, Default, Clone, Copy)]
struct LayoutRects {
    left: Rect,
    right: Rect,
    shell: Rect,
}

impl LayoutRects {
    /// 直前のフレームでペインを描いた範囲を返す。
    fn for_pane(&self, pane: FocusedPane) -> Rect {
        match pane {
            FocusedPane::Left => self.left,
            FocusedPane::Right => self.right,
            FocusedPane::Shell => self.shell,
        }
    }
}

/// ドラッグした境界がどの分割を変えるか。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DividerTarget {
    /// ファイルペインとシェルパネルの間の、横の境界。
    Main,
    /// 左右のファイルペインの間の、縦の境界。
    Panes,
    /// シェルパネルの分割の中の境界。
    ShellSplit { tab: usize, node: usize },
}

/// ドラッグして分割の割合を変えられる境界。画面の大きさで位置が変わるため、フレームごとに作り直す。
#[derive(Debug, Clone, Copy)]
struct Divider {
    /// 境界をつかめるセルの範囲。
    zone: Rect,
    /// 分割する全体の範囲。ドラッグした位置を割合に直すために使う。
    parent: Rect,
    /// 境界が動く向き。横か縦である。
    dir: Direction,
    target: DividerTarget,
}

impl Divider {
    /// マウスの位置を、1つ目の子の割合（%）に直す。
    /// どちらの側も消えないように、上下の限度に収める。
    fn ratio_at(&self, col: u16, row: u16) -> u16 {
        let (pos, start, len) = match self.dir {
            Direction::Horizontal => (col, self.parent.x, self.parent.width),
            Direction::Vertical => (row, self.parent.y, self.parent.height),
        };
        if len == 0 {
            return 50;
        }
        let offset = pos.saturating_sub(start).min(len);
        let pct = (offset as u32 * 100 / len as u32) as u16;
        pct.clamp(MIN_SPLIT_PCT, 100 - MIN_SPLIT_PCT)
    }
}

/// 分割した片側の、最小の割合（%）。小さすぎて使えないペインができないようにする。
const MIN_SPLIT_PCT: u16 = 15;

/// ペインの中身とディスクを比べる間隔。
/// 短くすると負荷が増え、長くすると新しいファイルの表示が遅れる。
const WATCH_INTERVAL: Duration = Duration::from_millis(1200);

/// コピーと移動の送り先を保持する件数。
const DEST_HISTORY_CAP: usize = 15;

/// 操作が終わったペインを強調する秒数。
const FLASH_SECS: f32 = 0.45;

/// 画面の動きの既定の長さ（ミリ秒）。動きが見え、速いキー操作を妨げない長さにする。
const DEFAULT_ANIM_MS: u64 = 150;

/// 途中の画面の動き。見た目だけを変え、端末の大きさは動きが終わったときに1回だけ変える。
/// フレームごとに変えると、シェルに SIGWINCH が何度も届き、表示が繰り返し折り返される。
#[derive(Debug, Clone, Copy)]
struct Anim {
    kind: AnimKind,
    start: Instant,
    dur: Duration,
}

#[derive(Debug, Clone, Copy)]
enum AnimKind {
    /// 1つの領域が画面全体に広がる動きか、元に戻る動き。
    Zoom { from: Rect, to: Rect },
    /// シェルの1つのペインがパネル全体に広がる動き（Shift+F12）か、元に戻る動き。
    /// `Zoom` と違い、広がるペインの後ろに分割の表示を残す。
    PaneZoom { from: Rect, to: Rect },
    /// 分割の割合の変化。新しいペインが広がるときと、閉じるペインが縮むときに使う。
    Ratio { target: DividerTarget, from: u16, to: u16 },
}

impl Anim {
    /// 動きの進み具合（0.0 から 1.0）。緩急を付けた後の値を返す。
    fn progress(&self) -> f32 {
        if self.dur.is_zero() {
            return 1.0;
        }
        let t = (self.start.elapsed().as_secs_f32() / self.dur.as_secs_f32()).clamp(0.0, 1.0);
        // 初めを速く、終わりを緩やかにする（3次の式）。短い時間でも遅く見えないようにする。
        1.0 - (1.0 - t).powi(3)
    }

    fn done(&self) -> bool {
        self.start.elapsed() >= self.dur
    }
}

/// 2つの範囲の間を、進み具合 `t` で直線に補間する。
fn lerp_rect(a: Rect, b: Rect, t: f32) -> Rect {
    let f = |x: u16, y: u16| -> u16 {
        (x as f32 + (y as f32 - x as f32) * t).round().max(0.0) as u16
    };
    Rect {
        x: f(a.x, b.x),
        y: f(a.y, b.y),
        width: f(a.width, b.width).max(1),
        height: f(a.height, b.height).max(1),
    }
}

/// 画面が動いている間に、描画の値を上書きする設定。
#[derive(Debug, Default, Clone, Copy)]
struct AnimOverride {
    /// 保存してある割合の代わりに使う割合。
    ratio: Option<(DividerTarget, u16)>,
    /// 端末の大きさを変えない。動きが終わったときに変える。
    freeze_pty: bool,
    /// 1つのペインだけを広げて表示している間も、分割したペインを描く。
    /// 広がる途中のペインの後ろに、元の分割を表示するために使う。
    show_splits: bool,
}

impl AnimOverride {
    /// `target` を描く割合を返す。上書きの値が無ければ、保存してある値を限度に収めて返す。
    fn ratio_for(&self, target: DividerTarget, stored: u16) -> u16 {
        match self.ratio {
            Some((t, r)) if t == target => r,
            _ => stored.clamp(MIN_SPLIT_PCT, 100 - MIN_SPLIT_PCT),
        }
    }
}

/// ペインの間でドラッグしているファイル。
/// OS のドラッグには加われないため、cian の画面の中で受け取るマウスの操作だけで扱う。
#[derive(Debug, Clone)]
struct FileDrag {
    from: FocusedPane,
    paths: Vec<PathBuf>,
    /// ポインターが今ある場所。ドロップ先のペインを強調するために使う。
    over: Option<FocusedPane>,
    /// ポインターが動いたか。動かずに離した場合は、ドラッグではなくクリックとして扱う。
    moved: bool,
    /// ドラッグを始めた項目の番号。ドロップしたときに、始めた位置を調べるために使う。
    anchor: usize,
}

pub struct App {
    pub left: PaneTabs,
    pub right: PaneTabs,
    pub shell: ShellPane,
    pub focused: FocusedPane,
    pub mode: Mode,
    pub command_buffer: String,
    /// [`Self::command_buffer`] の中のカーソルの位置。文字数で数える。
    /// 日本語は1文字が2桁になるため、桁数で数えると編集の位置がずれる。
    pub command_cursor: usize,
    /// `:mirror`：片方のペインの移動を、反対のペインでも行う。
    /// 同じ移動ができない場合は状態行に表示する。表示しないと、故障と区別できないためである。
    pub mirror: bool,
    /// 実行した `:` の行。新しい物を最後に置き、↑ と ↓ で呼び出す。
    /// 打った内容をディスクに残さないため、cian を閉じると消える。
    pub command_history: Vec<String>,
    /// ↑ でさかのぼった位置。入力途中の行は `command_draft` に残し、↓ で戻れるようにする。
    pub command_hist_at: Option<usize>,
    pub command_draft: String,
    /// [`Mode::Filter`] で入力中の文字。
    pub filter_buffer: String,
    pub message: Option<String>,
    pub last_file_pane: FocusedPane,
    pub should_quit: bool,
    pub visual_anchor: Option<usize>,
    clipboard: Option<arboard::Clipboard>,
    popup: Popup,
    layout_rects: LayoutRects,
    /// 画面の高さのうち、ファイルペインに渡す割合（%）。残りはシェルに渡す。
    /// 境界をドラッグすると変わる。
    main_pct: u16,
    /// ファイルペインの幅のうち、左のペインに渡す割合（%）。
    panes_pct: u16,
    /// 今のフレームでドラッグできる境界。描画のたびに作り直す。
    dividers: Vec<Divider>,
    /// 画面にあるシェルのペインの `(タブ, ノード, 外側の範囲, 端末の範囲)`。
    /// クリックしたペインと、ドラッグしたセルを求めるために使う。
    shell_leaves: Vec<(usize, usize, Rect, Rect)>,
    /// クリックできるタブの名前の範囲。`(ペイン, タブの番号, 位置)` をフレームごとに作り直す。
    tab_rects: Vec<(FocusedPane, usize, Rect)>,
    /// クリックできる列見出し（`Name`・`Size`・`Date`）の範囲。フレームごとに作り直す。
    /// クリックすると列で並べ替え、もう一度クリックすると順を逆にする。
    sort_rects: Vec<(FocusedPane, cian_core::SortKey, Rect)>,
    /// タイトルのパスのうち、クリックできる各階層の範囲。
    /// `usize` は、現在のディレクトリの末尾から取り除く階層の数である。
    crumb_rects: Vec<(FocusedPane, usize, Rect)>,
    /// ペインのタイトルの先頭にある ◀・▶ の範囲。真偽の値は、真が ▶（進む）である。
    nav_rects: Vec<(FocusedPane, bool, Rect)>,
    /// 開いている書庫（zip か tar）の中身の一覧（[`arcview`] を参照）。
    /// 保持しないと、書庫の中を移動するたびに全体を読み直す。
    archive_cache: Option<arcview::ArchiveCache>,
    /// ビューアで行末の空白・全角の空白・タブを表示するか。`:ws` か表示の切り替えで変える。
    /// 読むときの邪魔になるため、初期設定では表示しない。
    show_ws: bool,
    /// 桁の目盛りと、カーソルの行と桁の強調を表示するか。初期設定では表示する。
    /// 固定長のレコードで、桁を目で数えずに済むようにする。
    show_ruler: bool,
    /// カーソルのファイルのプレビュー（`:preview`）。
    /// ファイルペインを選んでいる間、シェルパネルの場所に表示する。
    preview_on: bool,
    /// 読み込んだプレビュー。パスごとに保持する（[`preview::PreviewState`] を参照）。
    preview: Option<preview::PreviewState>,
    /// プレビューの画像を端末に送る状態。
    /// F3 の `img_proto` はポップアップを閉じると消えるため、分けて持つ。
    preview_gfx: Option<(PathBuf, ratatui_image::protocol::StatefulProtocol)>,
    /// 次のフレームの前に、端末の画面を全部消すように頼む。画像の表示を終えるときに真にする。
    /// 端末の画像は ratatui が管理するセルの外に描かれ、消さないと次の画面の上に残るためである。
    full_clear: bool,
    /// 画面を消さずに、次のフレームで全部のセルを描き直すように頼む（[`App::popup_shape`] を参照）。
    /// ポップアップの開閉で使う。[`App::full_clear`] で消すと、画面が一瞬黒くなるためである。
    full_repaint: bool,
    /// 端末が起動時の問い合わせに答えた、画像の表示方式（kitty・iTerm2・sixel）。
    /// `None` の場合は半角ブロックの字で描く。試験は端末に問い合わせないため、いつも `None` である。
    gfx_picker: Option<ratatui_image::picker::Picker>,
    /// 開いている画像と、端末に送る状態。パスが変わったら復号し直す。
    /// 状態の型は `Debug` を持たず比較もできないため、`Popup` の外に持つ。
    img_proto: Option<(PathBuf, ratatui_image::protocol::StatefulProtocol)>,
    /// 端末が画像の方式を答えたのに、描画に失敗したか。
    /// 毎フレーム失敗するため、一度真にしたら戻さず、半角ブロックの字で描く。
    gfx_failed: bool,
    /// 右クリックのメニューの内側の範囲。項目のクリックに使う。
    menu_rect: Rect,
    /// 下の階層のメニューを開いている間、退避しておく親のメニュー。
    /// Esc か ← で、全部を閉じずに1つ上へ戻る。
    menu_stack: Vec<Popup>,
    /// ビューアで開いている他のファイル。表示中の物は `popup` にあり、順番は `viewer_tab_idx` が示す。
    /// `Popup::Viewer` ごと退避するため、カーソル・折りたたみ・保存前の編集がタブごとに残る。
    viewer_tabs: Vec<Popup>,
    viewer_tab_idx: usize,
    /// 分割したビューアの、もう半分。`popup` とは別の `Popup::Viewer` を持つ。
    /// `viewer_split_lr` は並べる向き、`viewer_split_focus` はキーを受け取る側を示す。
    viewer_split: Option<Box<Popup>>,
    viewer_split_lr: bool,
    viewer_split_focus: bool,
    /// メニューや、メニューから開いた画面を表示する間、退避しておくビューア。
    /// 退避しないと、開いているファイルと保存前の編集が失われる。
    viewer_return: Option<Box<Popup>>,
    /// 分割した左右の比較の結果（`=`）。行ごとの印を持つ。
    /// どちらかを編集すると計算し直し、編集中も今の違いを表示する。
    viewer_diff: Option<Box<ViewerDiff>>,
    /// ビューアで最後にコピーした文字。システムのクリップボードとは別に持つ。
    /// SSH の先のようにクリップボードが無い環境でも、貼り付けられるようにする。
    yank: Option<String>,
    /// 書庫から取り出した一時ファイルと、取り出し元の `(書庫, 中の名前)`。
    /// 保存したときに書庫へ書き戻す。記録しないと、編集が一時ファイルだけに残る。
    arc_edits: std::collections::HashMap<PathBuf, (PathBuf, String)>,
    /// `:key`：cian が受け取ったキーを、打つたびに表示するか。
    /// キーの割り当ての誤りか、端末がキーを送っていないかを見分けるために使う。
    key_probe: bool,
    /// 端末が、起動時に頼んだ拡張キーボードの方式を受け付けたか。`:key` が表示する。
    /// 受け付けない端末では、Ctrl の組み合わせが届かない場合があるためである。
    kbd_enhanced: bool,
    /// IME がオンだという案内を、続けて届くキーに対して表示済みか。
    /// IME を通らないキーが届いたら偽に戻す（[`App::note_ime_is_on`] を参照）。
    ime_warned: bool,
    /// メモ帳の方式で、文字を続けて打っている途中か。
    /// 続けて打った文字を1回の取り消しにまとめるために使う（`notepad_editor_key` を参照）。
    notepad_typing: bool,
    /// エディタのキー操作の方式（[`EditStyle`] を参照）。`T` で切り替え、初期値は `init.lua` で決める。
    /// 利用者の好みでありファイルごとの設定ではないため、パネルを閉じても保つ。
    edit_style: EditStyle,
    /// 枠を含めたビューアの範囲。枠の上の行に、タブの矢印がある。
    viewer_frame: Rect,
    /// ビューアの本文の範囲。クリックした行を求めるために使う。
    viewer_rect: Rect,
    /// 見出しの一覧の範囲。クリックした見出しへ移動するために使う。表示しない間は幅が0である。
    outline_rect: Rect,
    /// タイトルにあるビューアの各タブの範囲。クリックで切り替えるため、フレームごとに作り直す。
    viewer_tab_rects: Vec<(Rect, usize)>,
    /// ビューアの ✕ ボタンの範囲。クリックを判定するために使う。
    viewer_close_rect: Rect,
    /// vi のマーク（`ma` で付け、`'a` で戻る）。
    /// 別のファイルの位置へ移動しないように、ファイルごとに分ける。
    vim_marks: std::collections::HashMap<(PathBuf, char), (usize, usize)>,
    /// 離れた場所へ移動（`G`・検索・マーク）する前の位置の履歴。
    /// `vim_jump_at` は、`Ctrl+O` でさかのぼった位置である。
    vim_jumps: Vec<(PathBuf, usize, usize)>,
    vim_jump_at: usize,
    /// `.` で繰り返す、最後の変更のキー。挿入中に打った文字も含めて記録する。
    vim_last_change: Option<Vec<KeyEvent>>,
    /// `m`・`'`・`` ` `` の後の、マークの名前を待っている状態。
    vim_mark_wait: Option<char>,
    /// `.` の繰り返しの途中か。真の間は、繰り返しのキーを新しい変更として記録しない。
    vim_replaying: bool,
    /// cian が端末に最後に頼んだ文字の大きさ（`font.rs` を参照）。
    font_level: i64,
    /// `Enter` でビューアを開いたペイン。画面全体に開いた場合は `None` である。
    /// ファイルを閉じると、ペインは一覧の表示に戻る。
    viewer_dock: Option<FocusedPane>,
    vim_recording: Option<Vec<KeyEvent>>,
    vim_obj: Option<char>,
    vim_wait: Option<char>,
    vim_last_find: Option<(char, char)>,
    /// `r` の後の、置き換える文字を待っている状態。値は回数で、`3rx` なら3文字を置き換える。
    vim_replace: Option<usize>,
    /// カーソルが止まるのを待っている、重いプレビュー。対象のファイルと、頼んだ時刻を持つ。
    preview_wanted: Option<(PathBuf, std::time::Instant)>,
    /// 別スレッドで復号している画像と、対象のファイル。
    /// 復号は時間がかかるため、描画の中で行うと、大きな画像のたびにカーソルが止まる。
    preview_decode: Option<(PathBuf, std::sync::mpsc::Receiver<Option<image::DynamicImage>>)>,
    /// 画面にあるスクロールバー。マウスでつかむために使う。
    scroll_tracks: Vec<ScrollTrack>,
    /// ドラッグ中のスクロールバー。ポインターがバーから外れても、ドラッグを続けるために持つ。
    scroll_drag: Option<ScrollWhat>,
    /// 閉じる物が無い状態で、Esc を続けて押下した回数。決まった回数に達するとパネルを閉じる。
    /// 1回だけの押し間違いでは閉じず、`:q!` を打たなくても抜けられるようにする。
    viewer_escapes: u8,
    /// 続けて押下しているキー。Esc と Backspace の回数を別に数えるために持つ。
    viewer_escape_key: Option<crossterm::event::KeyCode>,
    /// 最後にコピーした文字を、システムのクリップボードに書けたか。
    /// 失敗を記録しないと、`p` がコピーした文字ではなくクリップボードの古い文字を貼り付ける。
    yank_on_clipboard: bool,
    /// 分割したビューアの、両側の範囲。選んでいない側をクリックすると移る。
    viewer_half_rects: [Rect; 2],
    /// ビューアの行番号の幅。クリックした位置を文字の桁に直すために使う。
    viewer_gutter: u16,
    /// 表示中のポップアップの、クリックできる範囲。`draw_popup` がフレームごとに作り直す。
    popup_zones: Vec<PopupZone>,
    /// 権限のエラーで失敗した最後の転送。Windows で昇格してやり直すために持つ。
    /// 値は `(操作, 元のファイル, 送り先のディレクトリ, 既にある物の扱い)` である。
    pending_elevation: Option<(PendingOp, Vec<PathBuf>, PathBuf, Conflict)>,
    /// 広げる前の、シェルのペインの範囲。広げている間は分割の範囲が無く、縮める先を求められないためである。
    pane_zoom_return: Option<Rect>,
    /// 起動した時刻。記録中の枠の明滅の進み具合を求めるために使う。
    started: Instant,
    /// 準備中の SFTP の転送の、手元の側。`(向き, 送るファイル, 受け取り先のディレクトリ)` である。
    /// 接続先を選ぶ間、持ち続ける。
    scp_dir: Option<(ScpDir, Vec<PathBuf>, PathBuf)>,
    /// サーバーのペインの SFTP の接続。0 が左、1 が右である。サーバーの一覧から出ると消す。
    remote_targets: [Option<(cian_scp::Target, String)>; 2],
    /// 待っているサーバーの変更（作成・名前の変更・削除）。
    /// 変更の後に一覧を取り直すペインと、結果の文を受け取る経路を持つ。
    #[allow(clippy::type_complexity)]
    remote_mut: Option<(FocusedPane, std::sync::mpsc::Receiver<Result<String, String>>)>,
    /// 取得中のサーバーの一覧と、一覧を表示するペイン。
    remote_pane_ls: Option<(FocusedPane, String, RemoteLsRx)>,
    /// F3 で表示するために、一時ファイルへ受け取っているサーバーのファイル。
    remote_view: Option<RemoteView>,
    /// 比べるために受け取っている2つのファイル。
    remote_diff: Option<RemoteDiff>,
    /// 大きいファイルを受け取る確認に「はい」と答えたか。`diff_fetch_pending` は、答えを待っている2つのファイルである。
    diff_fetch_agreed: bool,
    diff_fetch_pending: Option<(cian_core::Entry, cian_core::Entry)>,
    /// 差分を閉じたときに消す一時ファイル。`dismiss_to_viewer` が消す。
    diff_temps: Vec<PathBuf>,
    /// 表示の切り替え（`T`）で変えた設定。`None` は init.lua に従い、`Some` は利用者の選択を使う。
    notify_runtime: Option<bool>,
    verify_runtime: Option<bool>,
    /// 起動してからビューアで開いたファイル。新しい順に並べ、`:files` と `:recent` に表示する。
    recent_files: Vec<PathBuf>,
    /// サーバーのペインから開いた一時ファイルと、元の `(接続先, サーバーの絶対パス)`。
    /// 保存したときに、サーバーへ送り返すために使う。
    remote_edits: std::collections::HashMap<PathBuf, (cian_scp::Target, String)>,
    /// 実行中の操作の後に、一覧を取り直すサーバーのペイン。
    /// サーバーの一覧は自動で更新されず、取り直さないと送ったファイルが表示されない。
    remote_refresh: Option<FocusedPane>,
    /// サーバー側のパスを入力中の SFTP の転送。
    scp_pending: Option<ScpPending>,
    /// アップロードの確認で、1つずつ集めたファイルの権限。`scp_pending.locals` と同じ順に並べる。
    scp_upload_modes: Vec<Option<u32>>,
    /// 受け取るファイルを選んでいるサーバーの接続。一覧の取得と転送の両方で使う。
    scp_target: Option<(cian_scp::Target, String)>,
    /// 待っているサーバーの一覧。別スレッドが `(ディレクトリ, 一覧)` かエラーの文を送る。
    remote_ls: Option<(String, RemoteLsRx)>,
    /// ファイルペインを最後に左クリックした時刻と行。ダブルクリックを判定するために使う。
    last_click: Option<(Instant, u16)>,
    /// シェルのペインで選択している文字の範囲。
    /// cian がマウスを受け取る間は端末の選択を使えないため、cian が自分で持つ。
    shell_sel: Option<ShellSel>,
    /// ドラッグ中の境界。
    drag: Option<Divider>,
    /// マウスでつかみ、まだドロップしていないファイル。
    file_drag: Option<FileDrag>,
    /// 最近コピーか移動をした送り先のディレクトリ。新しい順に並べる。
    dest_history: Vec<PathBuf>,
    /// 貼り付けを待っているファイル（[`FileClipboard`] を参照）。
    file_clip: Option<FileClipboard>,
    /// 操作が終わったペインと、強調を始めた時刻。変更がどちらのペインに起きたかを示す。
    flash: Option<(FocusedPane, Instant)>,
    /// 途中の画面の動き。
    anim: Option<Anim>,
    /// 画面の動きが終わったときに行う処理。縮み終わったペインを閉じるときなどに使う。
    anim_then: Option<PendingClose>,
    /// 記録中の枠を最後に明滅させた時刻。`tick_background` が間隔を空けるために使う。
    last_pulse: Instant,
    /// シェルに出力が無いことを、起動から何秒の時点でログに書いたか。同じ秒数を2回書かないために使う。
    blank_said: u64,
    /// 直前のフレームで開いていたポップアップの種類と、スクロールの位置。変わったら画面を全部描き直す。
    /// セルからはみ出した字は差分の描画では消えず、閉じた後もペインに残るためである。
    popup_shape: Option<(std::mem::Discriminant<Popup>, usize)>,
    /// 画面の下にある行の数。変わると上の枠が1行ずれるため、フレームの全部を描き直す。
    /// 描き直さないと、ずれる前の字が残る端末がある。
    bottom_lines: Option<u16>,
    /// 画面の動きの長さ。0 の場合は動かさない。
    anim_dur: Duration,
    /// 広げる前の、選んでいる領域の範囲。縮める先として使う。
    /// 広げている間の `layout_rects` は広げた後の配置を示し、元の範囲を求められないためである。
    zoom_return: Option<Rect>,
    /// 状況に合わせたキーの案内の行を表示するか。
    show_key_hints: bool,
    /// サーバーとの転送の速さの上限（1秒あたりのバイト数）。`None` は制限しない。
    /// `cian.set_option("transfer_limit", "2M")` か `:limit 2M` で決める。
    transfer_limit: Option<u64>,
    /// 使っているテーマの名前。設定で色を変えている場合は "custom" である。
    /// `:theme` の一覧の初めの位置と、状態の表示に使う。
    theme_name: String,
    /// 画面の言語。初期設定では日本語である。
    lang: Lang,
    /// マニュアルと右クリックのメニューの言語。`menu_lang` の設定が無ければ `lang` に従う。
    menu_lang: Lang,
    /// init.lua で `menu_lang` を指定したか。真の場合、画面の言語を切り替えても `menu_lang` は変えない。
    /// 偽の場合は一緒に変える。変えないと、切り替えに使ったメニューだけが元の言語で残る。
    menu_lang_pinned: bool,
    /// 左右のファイルペインの git の状態。
    /// ペインのディレクトリが変わったときと、更新を頼んだときに調べ直す。
    git: [Option<GitState>; 2],
    /// 左右のファイルペインのディスクの空きと全体の容量。`git` と一緒に更新する。
    /// 調べられないディスクは中を `None` にして残し、フレームごとに調べ直さない。
    disk: [Option<(PathBuf, Option<cian_core::disk::Usage>)>; 2],
    /// シェルの準備ができたときに打ち込むコマンド。
    /// シェルは別スレッドで起動するため、接続先を選んだ時点ではまだ無い場合がある。
    pending_shell_input: Option<String>,
    /// 履歴の一覧などから選んだ、ショートカットの行き先。名前を入力する段で使う。
    pending_shortcut_target: Option<String>,
    /// ssh が求めるのを待っているパスワード（[`PendingAuth`] を参照）。
    pending_auth: Option<PendingAuth>,
    /// `password_cmd` の結果を待っている接続。
    secret_waits: Vec<secret_wait::SecretWait>,
    /// 別スレッドで実行中のコピー・移動・削除。
    op_job: Option<OpJob>,
    /// 実行中の操作が終わるのを待っている操作。古い順に並べる。
    op_queue: std::collections::VecDeque<QueuedOp>,
    /// 進み具合のポップアップを隠したか（`b` か Enter）。隠している間は状態行に短く表示する。
    /// 待ち行列が空になると偽に戻す。
    op_bar_hidden: bool,
    /// 別スレッドで実行中の、下の階層までの検索。
    find_job: Option<FindJob>,
    /// 検索の結果の1件を F3 で開いている間、退避しておく結果の一覧。Esc で一覧に戻る。
    find_return: Option<Box<Popup>>,
    /// `cian.ai{...}` の AI の設定。`None` の場合は、AI の機能を全部使えなくする。
    ai: Option<cian_ai::AiConfig>,
    /// AI を使えるか（python・パッケージ・サインインがそろっているか）。起動時に別スレッドで1回調べる。
    /// `None` は調べている途中で、AI のメニューを表示しない。
    ai_ready: Option<bool>,
    /// 途中の AI の確認（[`App::spawn_ai_probe`] を参照）。
    /// python の起動に数秒かかる場合があるため、画面のスレッドでは待たない。
    ai_probe: Option<std::sync::mpsc::Receiver<bool>>,
    /// 起動した時刻。起動中の表示を短い間だけ出すために使う。
    startup_at: Instant,
    /// 別スレッドで実行中の AI への依頼。
    ai_job: Option<AiJob>,
    /// IME の今の状態。初めて合わせるまでは `None` である（`ime.rs` を参照）。
    ime_on: Option<bool>,
    #[allow(clippy::type_complexity)]
    /// AI の会話の履歴。新しい順に並べ、会話の画面の `Ctrl+R` で表示する。
    /// 会話の相手も持ち、開き直した後の質問を同じ相手に送る。`ai_history.json` に保存する。
    ai_history: Vec<ai::StoredChat>,
    /// 会話の本文の範囲・スクロールの位置・折り返した行。フレームごとに作り直す。
    /// マウスでドラッグした範囲を行に直し、コピーするために使う。
    ai_rect: Rect,
    ai_scroll: usize,
    ai_lines: Vec<String>,
    /// 会話に貼り付けた画像（Ctrl+V）の、一時的な PNG のパス。
    /// 次の質問と一緒に送って空にする。新しい会話を始めたときも空にする。
    chat_attachments: Vec<std::path::PathBuf>,
    /// 次の質問と一緒に AI へ送る、今までの会話。送らないと、AI は前の質問を知らずに答える。
    /// 質問を打った時点で入れる。送る時点の画面の記録から取ると、新しい質問が2回送られる。
    chat_prior: Vec<cian_ai::Turn>,
    /// 名前の変更案の一覧の範囲。クリックした行を求めるために使う。
    rename_rect: Rect,
    /// 重複したファイルの一覧の範囲。クリックした行を求めるために使う。
    dupe_rect: Rect,
    /// 実行中の重複の検査。終わった時点で、同じ中身のグループを受け取る。
    dupes_job: Option<std::sync::mpsc::Receiver<Vec<Vec<PathBuf>>>>,
    diff_job: Option<DiffJob>,
    /// ペインの中身とディスクを最後に比べた時刻。
    last_watch: Instant,
    /// ペインごとの背景色。[`Self::bg_slot`] の番号で指す。保存せず、cian を閉じると消える。
    pane_bg: [Option<Color>; 2],
    /// 左右のペインごとのテーマの名前。`None` はアプリ全体のテーマに従う。
    /// 保存せず、cian を閉じると消える。
    pane_theme: [Option<String>; 2],
    last_search_query: Option<String>,
    pub shortcuts: ShortcutStore,
    /// `macro.lua` から読んだ、利用者のマクロ。
    macros: Vec<cian_lua::macros::Macro>,
    /// `macro.lua` を読めなかった理由。マクロの一覧が空の場合に表示する。
    macro_error: Option<String>,
    /// 配置を少しずつ組み立てている途中のマクロ。
    macro_run: Option<macro_run::MacroRun>,
    /// `count.lua` から読んだ、ファイル数とステップ数を数える設定。
    count_opts: cian_core::count::Options,
    /// 実行中の集計。終わった時点で結果を受け取る。
    count_job: Option<std::sync::mpsc::Receiver<cian_core::count::Report>>,
    /// 実行中の使用量の計算。対象のディレクトリと、大きさを調べた項目を受け取る。
    du_job: Option<std::sync::mpsc::Receiver<(PathBuf, Vec<cian_core::du::DuEntry>)>>,
    /// ファイル検索のための階層の読み取り。一覧を開いた後も続ける。
    file_scan: Option<crate::palette::FileScan>,
    /// 編集を頼まれたファイル。メインループが画面を中断して外部のエディタを実行し、終わると戻す。
    /// 手順は [`crate::edit`] を参照。
    pending_edit: Option<edit::PendingEdit>,
    /// 元に戻せる操作。新しい物を最後に置き、`u` で最後の1つを取り消す。
    undo_stack: Vec<UndoAction>,
    /// `Ctrl+Y` か `:redo` でやり直す操作。新しい操作をすると空にする。
    redo_stack: Vec<UndoAction>,
    pending_g: bool,
    /// 真の場合、選んでいる領域だけを画面全体に描く。
    pub zoomed: bool,
    /// 環境変数 CIAN_DEBUG_KEYS がある場合に、シェルで打ったキーを状態行に表示する。
    debug_keys: bool,
    config: Config,
    /// 利用者が `cian.set_keymap` で割り当てた、Ctrl を使わない文字のキー。
    /// 割り当ての無いキーは、内蔵の割り当てで動く。
    keymap: HashMap<(char, KeyModifiers), Action>,
}


/// デスクトップの既定のアプリで開く。エンジンも同じ処理を使うため、中身は `cian-core` に置く。
fn os_open(target: impl AsRef<std::ffi::OsStr>) -> Result<()> {
    cian_core::proc::open_with_desktop(target)?;
    Ok(())
}

/// テーマなどの、実行中に選んだ設定を読み書きする。cian が管理し、設定ファイルの隣に保存する。
/// エンジンも同じファイルを使う。分けると、片方の前端で選んだ見た目がもう片方に反映されない。
pub(crate) use cian_lua::{state_get, state_set};
// 試験だけが使う2つの関数。通常のビルドでは使わず、未使用の警告が出るため、試験の場合だけ読み込む。
#[cfg(test)]
pub(crate) use cian_lua::{state_get_in, state_with};

/// 前に `:theme` で選んだテーマの名前。
/// init.lua の後に適用し、再起動しても選んだテーマが残るようにする。
fn load_saved_theme() -> Option<String> {
    state_get("theme")
}

/// 選んだテーマを保存し、次の起動でも使えるようにする。書けない場合は、状態行に出す文を返す。
/// 何も表示しないと、テーマが戻る原因が書き込みと読み込みのどちらかを区別できない。
pub(crate) fn save_theme_pref(name: &str) -> Option<String> {
    state_set("theme", name).err()
}

// ファイルの場所の表示・アプリでの起動・プロパティの表示は、`cian_core::os` にある。
// 前端ごとに書くと、空白を含むパスの引用符の付け方が食い違い、別のフォルダが開く場合がある。

/// 利用者のホームのディレクトリ。`$HOME` が無ければ（Windows など）`$USERPROFILE` を使う。
fn home_dir() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
}

/// `-n N` の引数を読む。`head` と `tail` が受け付ける `-N` の短い形も読む。
fn parse_dash_n(args: &[&str]) -> Option<usize> {
    let mut it = args.iter().copied();
    while let Some(a) = it.next() {
        if a == "-n" {
            return it.next().and_then(|v| v.parse().ok());
        }
        // `-20` のような短い形である。
        if let Some(num) = a.strip_prefix('-') {
            if let Ok(n) = num.parse::<usize>() {
                return Some(n);
            }
        }
    }
    None
}

/// シェルの選択範囲のセルを反転して表示する。
/// 端末の選択と同じく、起点から終点までを読む順にたどり、間の行は全部の桁を選ぶ。
fn highlight_shell_selection(f: &mut Frame, sel: &ShellSel) {
    let inner = sel.inner;
    if inner.width == 0 || inner.height == 0 {
        return;
    }
    let (a, b) = (sel.anchor, sel.end);
    let (start, end) = if (a.0, a.1) <= (b.0, b.1) { (a, b) } else { (b, a) };
    let buf = f.buffer_mut();
    for gr in start.0..=end.0 {
        let first = if gr == start.0 { start.1 } else { 0 };
        let last = if gr == end.0 { end.1 } else { inner.width.saturating_sub(1) };
        for gc in first..=last {
            let x = inner.x + gc;
            let y = inner.y + gr;
            if let Some(cell) = buf.cell_mut((x, y)) {
                cell.set_style(Style::default().add_modifier(Modifier::REVERSED));
            }
        }
    }
}

/// 画面の `(桁, 行)` を、`inner` の中の `(行, 桁)` に直す。範囲の外は端に収める。
/// マウスの位置から端末のセルを求めるために使う。
fn grid_pos(inner: Rect, col: u16, row: u16) -> (u16, u16) {
    let gr = row.saturating_sub(inner.y).min(inner.height.saturating_sub(1));
    let gc = col.saturating_sub(inner.x).min(inner.width.saturating_sub(1));
    (gr, gc)
}

/// POSIX のシェル向けにパスを引用符で囲む。空白や記号の無いパスは囲まない。
/// 利用者が読んで直すコマンド行（`%f`・`%d`）に入るため、いつも囲む `cian_scp::shell_quote` とは分ける。
fn shell_quote(s: &str) -> String {
    if s.is_empty() {
        return String::new();
    }
    if s.chars().all(|c| c.is_alphanumeric() || "._-/:\\".contains(c)) {
        return s.to_string();
    }
    format!("'{}'", s.replace('\'', "'\\''"))
}

/// コピーか移動の確認を、既にあるファイルの一覧（`clashes`）を調べてから作る。
/// 確認を手で組み立てると、一覧が送り先の実際と合わない場合があるため、作る場所を1つにする。
pub(crate) fn transfer_popup(op: PendingOp, targets: Vec<PathBuf>, dest: PathBuf) -> Popup {
    let clashes = cian_core::ops::clashes(&targets, &dest);
    Popup::ConfirmTransfer { op, targets, dest, clashes }
}

/// OS が断った転送を、やり直すかの確認を作る。
/// 作る場所を1つにし、前の選択とエラーの文が実際と食い違わないようにする。
pub(crate) fn transfer_retry_popup(
    op: PendingOp,
    targets: Vec<PathBuf>,
    dest: PathBuf,
    conflict: Conflict,
    how: RetryHow,
    why: String,
) -> Popup {
    Popup::ConfirmRetry { op, targets, dest, conflict, how, why }
}

/// OS のクリップボードのファイルの読み書き。ファイル自体を渡すため、Finder や Explorer に貼り付けられる。
/// OS ごとに方法が違い、2つの前端が使うため、`cian-core` に置く。
use cian_core::fileclip::{files as os_clipboard_files, put_files as os_clipboard_file_refs};
// 実在するパスだけを残す関数。クリップボードは普通の文字もパスとして返すため、試験で動作を確かめる。
#[cfg(test)]
use cian_core::fileclip::keep_existing;

fn shortcut_icon(target: &str) -> &'static str {
    if !theme::nerd_fonts() {
        return "";
    }
    if target.starts_with("http://")
        || target.starts_with("https://")
        || target.starts_with("file://")
    {
        return "\u{f0ac}"; // 地球
    }
    let lower = target.to_lowercase();
    if lower.ends_with(".app") {
        return "\u{f179}"; // リンゴ
    }
    let path = expand_tilde(Path::new(target));
    if path.is_dir() {
        return "\u{f07b}"; // フォルダ
    }
    if path.exists() {
        let name = path
            .file_name()
            .and_then(|s| s.to_str())
            .map(|s| s.to_string())
            .unwrap_or_default();
        // 拡張子でアイコンを選ぶだけのため、名前のほかは仮の値を入れる。
        let entry = cian_core::Entry {
            name_lower: name.to_lowercase(),
            name,
            path: path.clone(),
            is_dir: false,
            len: 0,
            modified: None,
            cloud: false,
            is_parent: false,
        };
        return icon_for(&entry);
    }
    "\u{f15b}" // 既定のファイル
}

/// 転送の速さの上限（`2M`・`500k`・`1.5MB/s`）を、1秒あたりのバイト数に直す。
/// 回線の速さは10の累乗で表すため、`M` は 1,048,576 ではなく 1,000,000 として数える。
pub(crate) use cian_core::parse_rate;


#[cfg(test)]
mod tests;
