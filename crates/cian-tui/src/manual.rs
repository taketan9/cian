//! マニュアル（?）の章と行を作る。

use crate::*;

/// キーの列の幅（表示桁）である。2つのキー一覧の説明の列を揃えるため、同じ値を使う。
/// 最長のキーに合わせると、利用者が `init.lua` でキーを変えるたびに列の位置が動く。
pub(super) const MANUAL_KEY_COLS: usize = 19;

/// キーの列に書いた操作の場面と物の名前の、日本語である。キーの名前だけの列は、どちらの言語でも同じに書く。
const KEY_LABELS_JA: &[(&str, &str)] = &[
    ("  Enter on a zip", "  zip で Enter"),
    ("  ☁ column", "  ☁ の列"),
    ("  i on a binary", "  バイナリで i"),
    ("  edit in viewer", "  ビューアで編集"),
    ("  : in viewer", "  ビューアで :"),
    ("      the bytes", "      バイト"),
    ("  = in a split", "  分割中の ="),
    ("  ? in viewer", "  ビューアで ?"),
    ("  right-click / S-Enter", "  右クリック / S-Enter"),
    ("  outline", "  見出し"),
    ("  folding", "  折りたたみ"),
    ("  V then I / A", "  V の後に I / A"),
    ("  normal mode", "  ノーマルモード"),
    ("  in viewer", "  ビューアの中"),
    ("  from a grep hit", "  grep の結果から"),
    ("  patterns", "  パターン"),
    ("  p in results", "  検索結果で p"),
    ("  r in results", "  検索結果で r"),
    ("right-click", "右クリック"),
    ("  host key", "  ホスト鍵"),
    ("drag a border", "境界をドラッグ"),
    ("double-click", "ダブルクリック"),
    (FILER_DRAG_KEY, "ファイルをドロップ"),
    ("drag an entry", "項目をドラッグ"),
    ("click a tab", "タブをクリック"),
    ("  editing a member", "  zip の中を編集"),
    ("  keys, spelled as words", "  キーと同じコマンド"),
    ("  the viewer's verbs", "  ビューアのコマンド"),
    ("the : line", ": の入力欄"),
    ("wheel / Shift+PgUp / Shift+↑", "ホイール / Shift+PgUp / Shift+↑"),
    ("drag", "ドラッグ"),
    ("in one: $ then A", "$ の後に A"),
    ("V then I  A", "V の後に I  A"),
    ("in notepad style", "notepad のキー操作"),
    ("Enter (in a listing)", "一覧で Enter"),
    ("F3 (in a listing)", "一覧で F3"),
    ("a long line", "長い行"),
];

/// キーの列に書く文を返す。
pub(super) fn key_label(keys: &'static str, lang: Lang) -> &'static str {
    match KEY_LABELS_JA.iter().find(|(en, _)| *en == keys) {
        Some((_, ja)) if lang == Lang::Ja => ja,
        _ => keys,
    }
}

/// キー一覧の1行を作る。キーの後に、`MANUAL_KEY_COLS + 3` 桁の位置から説明を置く。
/// 列より長いキーは1行を使い、説明を次の行に置く。同じ行に続けると、説明の列がずれるためである。
pub(super) fn manual_row(keys: &str, desc: &str, out: &mut Vec<String>) {
    if util::width(keys) > MANUAL_KEY_COLS {
        out.push(format!("  {}", keys));
        out.push(format!("  {} {}", " ".repeat(MANUAL_KEY_COLS), desc));
    } else {
        out.push(format!("  {} {}", pad_to(keys, MANUAL_KEY_COLS), desc));
    }
}

/// マニュアルの1行である。初めから割り当てたキー、変更できる場合の操作、英語と日本語の説明を持つ。
pub(super) struct ManualEntry {
    keys: &'static str,
    action: Option<Action>,
    en: &'static str,
    ja: &'static str,
}

impl ManualEntry {
    pub(super) fn desc(&self, lang: Lang) -> &'static str {
        match lang {
            Lang::En => self.en,
            Lang::Ja => self.ja,
        }
    }
}

#[cfg(windows)]
pub(super) const FILER_REVEAL_EN: &str = "show the file in Explorer (:showinfinder is the same)";

#[cfg(not(windows))]
pub(super) const FILER_REVEAL_EN: &str = "show the file in Finder (:showinfinder is the same)";

#[cfg(windows)]
pub(super) const FILER_REVEAL_JA: &str = "エクスプローラーで表示（:showinfinder も同じ）";

#[cfg(not(windows))]
pub(super) const FILER_REVEAL_JA: &str = "Finder で表示（:showinfinder も同じ）";

#[cfg(windows)]
pub(super) const FILER_MENU_EN: &str = "Copy file(s). paste into Explorer  (Shift+P)";

#[cfg(not(windows))]
pub(super) const FILER_MENU_EN: &str = "Copy file(s). paste into Finder  (Shift+P)";

#[cfg(windows)]
pub(super) const FILER_MENU_JA: &str = "ファイルをコピー。エクスプローラーに貼り付け  (Shift+P)";

#[cfg(not(windows))]
pub(super) const FILER_MENU_JA: &str = "ファイルをコピー。Finder に貼り付け  (Shift+P)";

/// 使用中の OS のファイル管理ソフトの名前を、キー一覧に使う。
/// Windows はエクスプローラー、macOS は Finder である。
#[cfg(windows)]
pub(super) const FILER_DRAG_KEY: &str = "drag in from Explorer";

#[cfg(not(windows))]
pub(super) const FILER_DRAG_KEY: &str = "drag in from Finder";

#[cfg(windows)]
pub(super) const FILER_DRAG_EN: &str = "drop files on the window: they MOVE into this pane (asks first)";

#[cfg(not(windows))]
pub(super) const FILER_DRAG_EN: &str = "drop files on the window: they MOVE into this pane (asks first)";

#[cfg(windows)]
pub(super) const FILER_DRAG_JA: &str = "エクスプローラー等からドロップ：このペインへ移動（先に確認）";

#[cfg(not(windows))]
pub(super) const FILER_DRAG_JA: &str = "Finder 等からドロップ：このペインへ移動（先に確認）";

#[cfg(windows)]
pub(super) const FILER_CLIP_EN: &str = "put the selection on the clipboard for Explorer to paste";

#[cfg(not(windows))]
pub(super) const FILER_CLIP_EN: &str = "put the selection on the clipboard for Finder to paste";

#[cfg(windows)]
pub(super) const FILER_CLIP_JA: &str = "選択をクリップボードへ（エクスプローラーで貼り付け）";

#[cfg(not(windows))]
pub(super) const FILER_CLIP_JA: &str = "選択をクリップボードへ（Finder で貼り付け）";

pub(super) const fn entry(
    keys: &'static str,
    action: Option<Action>,
    en: &'static str,
    ja: &'static str,
) -> ManualEntry {
    ManualEntry { keys, action, en, ja }
}

/// マニュアルの章の見出し（英語と日本語）と項目である。
type ManualSection = ((&'static str, &'static str), Vec<ManualEntry>);

/// マニュアルの基本の操作の章を返す。
fn manual_general() -> ManualSection {
    use Action::*;
    (
        ("General", "基本"),
        vec![
            entry("q", Some(Quit), "quit (confirms)", "終了（確認あり）"),
            entry(":", Some(Command), "command mode (:q, :shell, :man)", "コマンドモード（:q, :shell, :man）"),
            entry("?, Ctrl+.", None, "show this manual (also right-click)", "このマニュアルを表示（右クリックでも）"),
            entry("Esc", None, "clear marks and filter / leave shell", "マーク・フィルタ解除／シェルを抜ける"),
        ],
    )
}

/// マニュアルの移動とビューアの章を返す。
fn manual_navigation() -> ManualSection {
    use Action::*;
    (
        ("Navigation", "移動"),
        vec![
            entry("j, Down", Some(CursorDown), "cursor down", "カーソルを下へ"),
            entry("k, Up", Some(CursorUp), "cursor up", "カーソルを上へ"),
            entry("Shift+D", Some(PageDown), "move 10 lines down", "10行下へ"),
            entry("Shift+U", Some(PageUp), "move 10 lines up", "10行上へ"),
            entry("gg", None, "jump to top", "先頭へジャンプ"),
            entry("G", Some(CursorBottom), "jump to bottom", "末尾へジャンプ"),
            entry("Enter", Some(EnterDir), "enter folder / read the file / go into an archive (Ctrl+Enter launches it)", "ディレクトリに入る／ファイルを読む／アーカイブの中へ（Ctrl+Enter でアプリ起動）"),
            entry("Backspace", Some(Parent), "up one level", "1階層上へ"),
            // キーの欄と説明は、動作中の OS のファイル管理ソフトの名前で書く。
            // Windows に Finder は無く、名前が違えば操作の指示として読めない。
            entry(FILER_DRAG_KEY, None, FILER_DRAG_EN, FILER_DRAG_JA),
            entry("Shift+P", Some(CopyFileRef), FILER_CLIP_EN, FILER_CLIP_JA),
            entry("Alt+← / Alt+h", None, "back to the previous directory (or click ◀ in the title)", "直前のディレクトリへ戻る（タイトルの ◀ クリックでも）"),
            entry("Alt+→ / Alt+l", None, "forward again (or click ▶)", "進む（▶ クリックでも）"),
            entry("h", None, "this pane's directory history (also :back)", "このペインの移動履歴（:back でも）"),
            entry("F3", None, "look inside: text/hex, an image, or an archive's list", "中身を見る：テキスト/16進・画像・アーカイブの一覧"),
            entry("  Enter on a zip", None, "browse INSIDE the archive; copy out=extract, copy in=add, r/d rename/delete (zip)", "zip で Enter：アーカイブの中へ（中からコピーで展開、中へコピーで追加、r/d でリネーム・削除）"),
            entry(":preview", None, "cursor-follow preview in the shell panel (Shift+J shows the shell)", "カーソルのファイルをシェルパネルにプレビュー（Shift+J でシェルを表示）"),
            entry(":queue", None, "operations queue: b backgrounds the bar, x stops/removes, x again abandons", "操作キュー：b で進捗バーを隠す、x で停止／取り消し（もう一度 x で強制終了）"),
            entry("  ☁ column", None, "cloud-only (not downloaded) files; sweeps skip them. T to include", "☁ 列：未ダウンロードのクラウド上のファイル。一括処理では読みません（T のメニューで変更）"),
            entry(":nobom", None, "strip UTF-8 BOMs from marked files (UTF-16 kept; viewer badges BOMs)", "マークしたファイルから UTF-8 BOM を除去（UTF-16 は変えない。BOM の有無はビューアに表示）"),
            entry("  i on a binary", None, "hex edit: 0-9a-f overwrites bytes, Ctrl+S saves with a .bak", "バイナリで i：16進で編集（0-9a-f で上書き、Ctrl+S で .bak を残して保存）"),
            entry("  edit in viewer", None, "i/a/o/O/I = insert (Ctrl+S save, Esc leave), :edit = external editor", "ビューア内で編集：i/a/o/O/I で挿入（Ctrl+S 保存、Esc 終了）。:edit で外部エディタ"),
            entry("  : in viewer", None, "replace: s/old/new/ (g all, c confirm each, i ignore case)", "ビューアの : で置換 s/old/new/（g 行内すべて、c 1件ずつ確認、i 大小無視）"),
            entry("    :sort :rsort :uniq", None, "sort / reverse-sort / drop duplicate lines (selection or whole file)", "行のソート／逆順／重複削除（選択範囲またはファイル全体）"),
            entry("    :han :zen", None, "full-width ASCII → half, half-width kana → full / and back", "全角英数→半角・半角カナ→全角／その逆"),
            entry("    :expand :unexpand :reindent", None, "leading tabs ↔ spaces, and re-indent to a consistent step", "先頭のTAB⇔空白、インデントを一定幅に整形"),
            entry("    :ws", None, "show trailing spaces, tabs and ideographic spaces", "行末空白・TAB・全角スペースを表示"),
            entry("    :lf :crlf", None, "convert line endings (shown in the title)", "改行コードを変換（タイトルに表示）"),
            entry("    :%!cmd", None, "filter through a command: :%!sort, :.!date for this line, :'<,'>!cmd for the selection", "コマンドの出力で置き換え：全体は :%!sort、この行は :.!date、選択範囲は :'<,'>!cmd"),
            entry("      the bytes", None, "sent in the file's own encoding and read back the same way. a command that fails changes nothing", "ファイルの文字コードのまま渡し、同じ文字コードで読み戻します。コマンドが失敗した場合は何も変えません"),
            entry("  Shift+F8/F9/F10", None, "split left-right / top-bottom / close it. Shift+H,L or a click crosses over", "左右分割 / 上下分割 / 解除。Shift+H,L かクリックでもう片方へ移動"),
            entry("  = in a split", None, "compare the two halves in place. ]c / [c step, both stay editable", "分割中の = で両側を比較。]c / [c で差分を移動。どちらも編集できます"),
            entry("  ? in viewer", None, "the keys this window has, rather than all of cian's", "ビューアで ?：この画面で使えるキーだけを表示"),
            entry("  right-click / S-Enter", None, "the viewer's menu: ask the AI about the selection, copy, reveal, theme", "ビューアのメニュー：選択範囲を AI に相談・コピー・場所を開く・テーマ"),
            entry("  p / P", None, "paste after / before the cursor. whole lines when whole lines were copied", "カーソルの後/前に貼り付け。行単位でコピーしたものは行単位で"),
            entry("  :preview", None, "the rendered Markdown, and back to the source (Ctrl+E where the terminal allows it)", "Markdown の描画表示とソースの切替（端末が Ctrl+E を使わない場合は Ctrl+E でも）"),
            entry("  F2 / Shift+F2", None, "the next / previous open file, or click ◂ ▸ in the title. F3 on marked files opens them all", "次/前の開いているファイル（タイトルの ◂ ▸ クリックでも）。マークして F3 で全部開く"),
            entry("  :r after /", None, "replace what the search found. the prompt arrives with the pattern in it. `r` on its own stamps one character over the cursor, as in vi", "検索した語を置換。検索した語が入力済みの状態で開きます。`r` だけなら vi と同じく1文字を上書き"),
            entry("  :ruler", None, "the column scale, with the cursor's column marked and its line tinted. On by default", "列のルーラー（カーソルの桁を強調、カーソル行に色）。既定でオン"),
            entry("  :ws", None, "the invisible characters. tab, trailing space, ideographic space, line ending. On by default", "見えない文字の表示。TAB・行末の空白・全角空白・改行。既定でオン"),
            entry("  :expand all", None, "convert every tab, not only the indent (destroys TSV separators. hence by name)", "行頭だけでなく行中のタブもすべて空白に変換（TSV の区切りのタブも無くなります）"),
            entry("  outline", None, "]] / [[ next/prev section, click an entry to jump, :outline hides the column", "]] / [[ 次/前の見出し、項目クリックで移動、:outline で列を隠す"),
            entry("  folding", None, "Space or za fold/unfold here, zA all (either way), or click the ▾ in the gutter", "Space か za で折りたたみ切替、zA で全部（開いていれば閉じ、閉じていれば開く）、余白の ▾ クリックでも可"),
            entry("  :w :wq :q :q!", None, "save / save and close / close / close discarding. when Ctrl+S is taken by the terminal", "保存 / 保存して閉じる / 閉じる / 破棄して閉じる。端末が Ctrl+S を使っていて届かない場合に使います"),
            entry("  V then I / A", None, "line selection: put text at the start, or at the end, of every line", "行選択：全行の先頭、または全行の末尾に文字を入れます"),
            entry("  Ctrl+Q / Alt+v / :block", None, "rectangle: d cuts it, I/A insert at the left/right edge, c replaces", "矩形選択：d で切り取り、I/A で左端/右端に挿入、c で置換"),
            entry("  normal mode", None, "x/dd/D delete, gJ join, u undo, v then d cuts the selection (Ctrl+d/u scroll)", "ノーマルモード：x/dd/D 削除、gJ 行の連結、u 取り消し、v で選んで d で切り取り（スクロールは Ctrl+d/u）"),
            entry(":edit", None, "edit the file in your external editor (:edit in the viewer too)", "外部エディタで編集（ビューアの中でも :edit）"),
            entry(":vi / :vim / :nvim", None, "open the file in that editor in a new shell tab", "ファイルを、新規シェルタブの vi / vim / nvim で開く"),
            entry(":renamelist", None, "rename marked (or all) files by editing the list in your editor", "マークしたもの（無ければ全部）の名前の一覧を、エディタで編集してリネーム"),
            entry("  in viewer", None, "hjkl move, / n N search, % { } NG jump, v/V/Ctrl+Q select, y copy", "ビューア内：hjkl 移動、/ n N 検索、% { } NG ジャンプ、v/V/Ctrl+Q 選択、y コピー"),
            entry("  :blame", None, "toggle the git blame gutter (who last changed each line)", "ビューア内：各行の最終変更者（git blame）の表示切替"),
            entry("  from a grep hit", None, "Ctrl+n/N next/prev hit, :enc encoding (reveal is in the menu)", "grep の結果から開いた場合：Ctrl+n/N で次/前の結果、:enc で文字コード（場所を開くはメニュー内）"),
            entry("=", None, "compare left ↔ right: two files (line diff), or two folders (recursive)", "左右を比較：ファイル同士（行差分）／ディレクトリ同士（再帰）"),
            entry("  > / <", None, "in a comparison: copy the entry across to the other side (confirms overwrite)", "比較画面：エントリを反対側へコピー（上書きは確認）"),
            entry("  c / w", None, "in a comparison: copy to clipboard / save side-by-side (.html or .md, else .txt)", "比較画面：クリップボードへ／左右並びで保存（.html か .md、他は .txt）"),
            entry("Bksp", Some(Parent), "parent folder (bind `-` to it in init.lua if you want that too)", "親ディレクトリへ（`-` でも移動する場合は init.lua で割り当て）"),
            entry("Left / Right", None, "focus the left / right pane", "左／右のペインにフォーカス"),
            entry("h", Some(History), "history popup", "履歴ポップアップ"),
            entry("z", None, "go to a typed path (also :cd)", "入力したパスへ移動（:cd でも）"),
            entry("Ctrl+Shift+P, Ctrl+,, C", None, "command palette: fuzzy-find any command", "コマンドパレット：全コマンドをあいまい検索"),
            entry("Z", None, "fuzzy-jump to a recent / bookmarked directory (also :jump)", "最近/ブックマークのディレクトリへあいまいジャンプ（:jump でも）"),
            entry("T", None, "UI toggles menu: dotfiles, input sync, notifications… (also :toggle)", "トグル：隠しファイル/シンクロ入力/通知…（:toggle でも）"),
            entry(":each", None, "run a shell command per marked file. {} = path (:each grep -l foo {})", "マークしたファイルごとにコマンドを実行。{} がパス（:each grep -l foo {}）"),
            entry("F5", None, "refresh now (:refresh)", "今すぐ再読み込み（:refresh）"),
            entry("f", Some(Search), "search in this folder", "このディレクトリ内を検索"),
            entry("Shift+F", None, "find by name, whole tree below here (:find)", "名前で検索（ここ以下のツリー全体）。:find でも"),
            entry("Ctrl+F / Ctrl+G", Some(Action::GrepRecursive), "grep inside files, whole tree below here (:grep too)", "ファイル内を検索（ここ以下のツリー全体）。Ctrl+G はサクラエディタと同じキー。:grep でも"),
            entry("  patterns", None, "bare text = literal; /re/ = regex, /re/i ignores case; grep also reads SJIS", "入力した文字をそのまま検索。/re/ は正規表現（/re/i で大小無視）。grep は SJIS も読みます"),
            entry("  p in results", None, "panelize: load the find/grep matches into the pane to mark & operate on", "検索結果で p：結果をペインに読み込み、マークして一括操作できます"),
            entry("  r in results", None, "replace across every file the grep matched: preview each line, Space unchecks", "grep の結果で r：一致した全ファイルを一括置換（1行ずつ確認、Space で除外）"),
            entry("b", None, "branch view: flatten this subtree into the pane, one row per file (b/Esc to leave)", "ブランチビュー：この配下の全ファイルを、1行に1つずつ1つの一覧に表示（b/Esc で戻る）"),
            entry("n", Some(SearchNext), "next match", "次の一致"),
            entry("N", Some(SearchPrev), "previous match", "前の一致"),
            entry("/", None, "filter list as you type", "入力に応じて一覧を絞り込み"),
            entry("// , Ctrl+P", None, "fuzzy-find a file anywhere below here", "この下のどこかにあるファイルをあいまい検索"),
            entry(",", None, "sort by name / size / date / ext", "ソート：名前／サイズ／日時／拡張子"),
            entry("Shift+S", None, "ssh picker (also :ssh, or right-click)", "SSHピッカー（:ssh・右クリックでも）"),
            entry(":remote", None, "open a server IN this pane (a remote pane; carmine frame). Enter/l navigate, Esc leaves", "サーバをこのペインで開く（リモートペイン。枠はカーマイン色）。Enter/l で移動、Esc で戻る"),
            entry("Enter, Esc", None, "while filtering: keep / clear it", "フィルタ中：適用したまま／解除"),
        ],
    )
}

/// マニュアルのマークとファイル操作の章を返す。
fn manual_marks() -> ManualSection {
    use Action::*;
    (
        ("Marks and file operations", "マークとファイル操作"),
        vec![
            entry("Space", Some(MarkDown), "toggle mark, move down", "マーク切替して下へ"),
            entry("Shift+Space", Some(MarkUp), "toggle mark, move up", "マーク切替して上へ"),
            entry("v", Some(Visual), "visual select", "ビジュアル選択"),
            entry("  a", None, "in visual: select all (or gg v G)", "ビジュアル中：全選択（gg v G でも）"),
            entry("  gg / G", None, "in visual: extend to top / bottom", "ビジュアル中：先頭／末尾まで伸ばす"),
            entry("V", Some(InvertMarks), "invert all marks", "全マークを反転"),
            entry("u  Ctrl+Z", None, "undo the last rename / create / copy / move. undone creates and copies go to the trash (also :undo)", "直前のリネーム／作成／コピー／移動を取り消し。作成とコピーの取り消しはゴミ箱へ（:undo でも）"),
            entry("Ctrl+R  Ctrl+Shift+Z", None, "redo what u just undid (Ctrl+Y, :redo)", "u で取り消した操作をやり直し（Ctrl+Y・:redo でも）"),
            entry("c", Some(Copy), "copy to opposite pane", "反対ペインへコピー"),
            entry("m", Some(Move), "move to opposite pane", "反対ペインへ移動"),
            entry("Ctrl+C", None, "copy to the file clipboard (Windows-style)", "ファイルクリップボードへコピー（Windows流）"),
            entry("Ctrl+X", Some(Cut), "cut to the file clipboard", "ファイルクリップボードへ切り取り"),
            entry("Ctrl+V, y", Some(Paste), "paste the file clipboard here", "ファイルクリップボードをここに貼り付け"),
            entry("d", Some(Delete), "delete (to trash)", "削除（ゴミ箱へ）"),
            entry("r", Some(Rename), "rename", "リネーム"),
            entry(":renamepattern", None, "bulk rename by pattern: {name}_{n3}.{ext} or s/re/rep/gi (preview first)", "パターン一括リネーム：{name}_{n3}.{ext} / s/re/rep/gi（先にプレビュー）"),
            entry("a", Some(NewFile), "new file", "新規ファイル"),
            entry("A", Some(NewDir), "new directory", "新規ディレクトリ"),
            entry("o", Some(SyncFromOther), "this pane → other pane's directory", "このペインを反対ペインと同じ場所に"),
            entry("O", Some(SyncToOther), "other pane → this pane's directory", "反対ペインをこのペインと同じ場所に"),
            entry("Ctrl+Enter", Some(OpenOther), "a folder → the opposite pane; a file → your own app", "ディレクトリは反対ペインで開く／ファイルは既定のアプリで開く"),
            entry("p", Some(CopyPath), "copy path text to clipboard", "パス文字列をクリップボードにコピー"),
            entry("Shift+P", Some(CopyFileRef), "copy file(s) to clipboard", "ファイルをクリップボードにコピー"),
            entry("s", Some(Shortcuts), "shortcuts menu", "ショートカットメニュー"),
            entry("@", None, "run a macro (layout builder; also :macro / right-click)", "マクロを実行（レイアウト構築；:macro／右クリックでも）"),
            entry(":count", None, "count files & steps (marked, or the whole tree)", "ファイル・ステップ数を数える（マークしたもの、無ければツリー全体）"),
            entry(":du", None, "disk usage: what's biggest here (Enter into a folder, - up)", "容量分析: 何が大きいか（Enter でディレクトリへ、- で上へ）"),
            entry(":hidden", None, "show / hide dotfiles (also right-click)", "ドットファイルの表示切替（右クリックでも）"),
            entry(":mirror", None, "the other pane makes the same move: into a folder, or up. it says so when there is no such folder on that side", "反対のペインも同じ移動をします（中へ・上へ）。反対側に移動先が無い場合は、移動せずにメッセージを出します"),
            entry(":mask", None, "a standing filter that follows you into the next directory;  :mask *.log  (:mask alone takes it off)", "ディレクトリを移動しても残るフィルタ；  :mask *.log  （:mask だけで解除）"),
            entry(":attr", None, "attributes;  :chmod 644,  :readonly on|off", "属性；  :chmod 644,  :readonly on|off"),
            entry(":hash", None, "checksum;  :hash md5  /  :hash sha256", "チェックサム；  :hash md5  /  :hash sha256"),
            entry(":stage / :unstage", None, "git add / git reset the selection (in a repo)", "選択を git add / git reset（リポジトリ内）"),
            entry(":commit", None, "commit with a message you write. git records it here, svn sends it to the server", "入力したメッセージでコミット。git は手元に記録し、svn はサーバに送ります"),
            entry(":discard", None, "git/svn: throw away worktree changes (git checkout / svn revert)", "作業ツリーの変更を破棄（git checkout / svn revert）"),
            entry(":gitlog / :svnlog", None, "commit log / a file's history. git or svn (also right-click)", "コミットログ／ファイル履歴。git・svn（右クリックでも）"),
            entry(":gitdiff", None, "the selected file's diff vs HEAD/BASE. git or svn", "選択ファイルの HEAD／BASE との差分。git・svn"),
            entry(":update", None, "svn update the working copy. svn only (also right-click SVN ▸)", "svn update で作業コピーを更新。svn のみ（右クリック SVN ▸ でも）"),
            entry(":resolve", None, "svn resolve --accept working. svn only (mark conflicts resolved)", "svn resolve --accept working。svn のみ（競合を解決済みにする）"),
            entry("right-click", None, "upload/download to a configured host (SFTP or SCP)", "設定したホストへアップ／ダウンロード（SFTP/SCP）"),
            entry("  host key", None, "recorded on the first SFTP connection. if it changes later, cian asks first (y accepts, Enter refuses)", "SFTP の初回にホスト鍵を記録。変わった場合は接続前に確認（y 接続、Enter 接続しない）"),
            entry("M / Shift+Enter", Some(Menu), "context menu for the entry (also :menu)", "エントリのコンテキストメニュー（:menu でも）"),
        ],
    )
}

/// マニュアルのペインとタブの章を返す。
fn manual_panes() -> ManualSection {
    (
        ("Panes and tabs", "ペインとタブ"),
        vec![
            entry("Shift+H/J/K/L", None, "move focus between panes", "ペイン間でフォーカス移動"),
            entry("Ctrl+Shift+←→↑↓", None, "resize panes (border follows the arrow)", "ペインのリサイズ（境界が矢印方向へ）"),
            entry("drag a border", None, "resize any split (mouse)", "境界をドラッグで分割をリサイズ（マウス）"),
            entry("double-click", None, "enter a folder, or open a file (OS default)", "ディレクトリに入る／ファイルを開く（OS標準）"),
            entry("drag an entry", None, "to the other pane: copy (Shift: move)", "反対ペインへ：コピー（Shift で移動）"),
            entry("  ", None, "onto the shell: type its path there", "シェルへ：パスをそこに入力"),
            entry(":copyto", None, "copy to a recent or typed directory", "最近使った／入力したディレクトリへコピー"),
            entry(":moveto", None, "move there instead", "最近使った／入力したディレクトリへ移動"),
            entry("right-click", None, "context menu (copy/cut/paste, color)", "コンテキストメニュー（コピー/カット/貼り付け、色）"),
            entry("Ctrl+H/J/K/L", None, "same (needs kitty keyboard support)", "同上（kitty キーボードプロトコル対応の端末が必要）"),
            entry("t, F9", None, "new tab", "新規タブ"),
            entry("w", None, "close tab", "タブを閉じる"),
            entry("F1 / F2", None, "previous / next tab", "前／次のタブ"),
            entry("Tab", None, "cross to the other pane. a listing or a file, whichever is there", "反対のペインへ（一覧でも、開いているファイルでも）"),
            entry("Shift+Tab", None, "the next tab of whatever has the focus (F1 / F2 step either way)", "フォーカス中のパネルの次のタブへ（F1 / F2 は前後）"),
            entry("click a tab", None, "switch to it (mouse)", "クリックで切替（マウス）"),
            entry("F10", None, "close tab (confirms)", "タブを閉じる（確認あり）"),
        ],
    )
}

/// マニュアルの `:` のコマンドの章を返す。
fn manual_commands() -> ManualSection {
    (
        ("Commands (type : then the name, Linux-style)", "コマンド（: に続けて名前を入力。Linux風）"),
        vec![
            entry(":mkdir", None, "make a directory;  :mkdir -p a/b/c", "ディレクトリ作成；  :mkdir -p a/b/c"),
            entry(":touch", None, "no name: stamp the selection with now (directories too). a name: make that file", "名前なし: 選択の日時を現在にする（ディレクトリも）。名前あり: そのファイルを作成"),
            entry(":cp / :mv", None, "no arg → other pane;  or  :mv <dest>", "引数なし→反対ペイン；  または  :mv <宛先>"),
            entry(":rm", None, "delete the selection (to trash)", "選択物を削除（ゴミ箱へ）"),
            entry(":cd", None, ":cd <path>  /  :cd ..  /  :cd -  /  :cd ~", ":cd <パス>  /  :cd ..  /  :cd -  /  :cd ~"),
            entry(":pwd", None, "show the directory, copy it to the clipboard", "ディレクトリを表示しクリップボードにコピー"),
            entry(":ls", None, "refresh;  :ls -a  toggles dotfiles", "再読み込み；  :ls -a でドットファイル切替"),
            entry(":stat", None, "attributes (same as :attr)", "属性（:attr と同じ）"),
            entry(":wc", None, "line / word / byte counts", "行／単語／バイト数"),
            entry(":head / :tail", None, "first / last lines;  :tail -n 40", "先頭／末尾の行；  :tail -n 40"),
            entry(":df", None, "free disk space;  :df -h -k -m -g", "ディスク空き容量；  :df -h -k -m -g"),
            entry(":theme", None, "theme gallery;  :theme dracula  sets one directly", "テーマ一覧；  :theme dracula で直接指定"),
            entry(":reload", None, "re-read init.lua (borders need a restart)", "init.luaを再読込（枠線は再起動が必要）"),
            entry(":redraw", None, "repaint the screen from nothing, after a stray control character scrambles it", "画面を一から描き直す（制御文字で表示が乱れたとき）"),
            entry("  editing a member", None, "F3 inside a zip, edit, then save with Ctrl+S or :w, and it goes back into the zip", "zip 内で F3 → 編集 → Ctrl+S か :w で zip に書き戻す"),
            entry(":office", None, "open a synced Office file's cloud copy in the desktop app (also right-click ▸ OS)", "同期された Office 文書のクラウド側をアプリで開く（右クリック ▸ OS からも）"),
            entry(":officelink", None, "write a .url shortcut to the cloud copy, beside the document. the thing to paste into a mail", "クラウド側への .url ショートカットを、文書と同じ場所に作成（メールに貼り付ける場合に使います）"),
            entry("Ctrl+A, :markall", None, "mark everything here. in the viewer, select the whole file", "一覧のすべてをマーク。ビューアではファイル全体を選択"),
            entry(":key", None, "report every keystroke as cian receives it, and which keyboard mode is in use", "受け取ったキーをそのまま表示（キーボードのモードも表示）"),
            entry("  set_keymap", None, "init.lua: cian.set_keymap(\"alt+g\", \"grep_recursive\"). modifiers allowed", "init.lua: cian.set_keymap(\"alt+g\", \"grep_recursive\")。修飾キーも指定できます"),
            entry("  CIAN_LEGACY_KEYS=1", None, "start without the enhanced-keyboard request. try it if every Ctrl shortcut is dead", "拡張キーボードを要求せずに起動。Ctrl を使うキーがどれも動作しない場合に試します"),
            entry(":log", None, "what this build is, where it reads from, what the terminal can do. and a copy on disk to send", "この版・設定ファイルの場所・端末の機能を表示（人に送れるように、ファイルにも保存します）"),
            entry("  :log on / off", None, "start or stop writing diagnostics, without restarting (:log <path> to choose)", "診断ログの開始／停止（再起動不要。:log <パス> で場所を指定）"),
            entry("  keys, spelled as words", None, ":branch (b)  :bookmark (s)  :visual (v)  :zoom (F12)  :forward (Alt+→)  :local (Esc, from a server)  :tab / :tabclose", "キーと同じ操作をコマンドでも: :branch (b)  :bookmark (s)  :visual (v)  :zoom (F12)  :forward (Alt+→)  :local (サーバから戻る Esc)  :tab / :tabclose"),
            entry("  :revealos", None, FILER_REVEAL_EN, FILER_REVEAL_JA),
            entry("  :diffedit / :lsar / :filelog", None, "compare the two panes, list an archive, this file's history. the same as `=`, Enter on an archive, and :gitlog", "左右を比較／アーカイブの中身／このファイルの履歴。`=`・アーカイブで Enter・:gitlog と同じ"),
            entry("  :settings", None, "the window build's settings screen. in a terminal, edit init.lua (`:log` says where)", "ウィンドウ版の設定画面。端末版では init.lua を編集します（場所は `:log`）"),
            entry("  the viewer's verbs", None, "`:sort` `:blame` `:ws` … also work from the listing's `:` while a file is open", "`:sort` `:blame` `:ws` などは、ファイルを開いている間は一覧の `:` からも入力できます"),
            entry("the : line", None, "← → Home End move the caret, ↑ ↓ walk what you have run, Tab finishes a verb or a path", "← → Home End でカーソル移動、↑ ↓ で入力の履歴、Tab でコマンド名やパスを補完"),
            entry(":mark", None, "mark by wildcard;  :mark *.rs   :unmark *", "ワイルドカードでマーク；  :mark *.rs   :unmark *"),
            entry(":ai", None, "AI: ask. needs cian.ai in init.lua, and nothing leaves the machine until you send it", "AI: 質問する。init.lua に cian.ai の設定が必要です。送信するまで、内容はこのパソコンの外に出ません"),
            entry("  :ai commit / error / diff / log", None, "the staged diff, the shell's last error, the diff on screen, the selected log", "ステージ済みの差分／直前のシェルのエラー／表示中の差分／選択中のログ"),
            entry(":aicmd", None, "AI: shell command from a description. it drafts, you run it", "AI: 説明からシェルコマンドを下書き。実行はしません"),
            entry(":zip", None, "bundle selection;  :zip -e  for a password", "選択物をまとめる；  :zip -e でパスワード付き"),
            entry(":tar / :targz", None, "make a .tar / .tar.gz (also right-click ▸ Compress)", ".tar / .tar.gz を作成（右クリック▸圧縮でも）"),
            entry(":unzip", None, "extract the archive here (also right-click ▸ Extract)", "アーカイブをここに解凍（右クリック▸解凍でも）"),
            entry(":!cmd", None, "run in shell;  % = selection, %f file, %d dir", "シェルで実行；  % 選択、%f ファイル、%d ディレクトリ"),
        ],
    )
}

/// マニュアルのシェルパネルの章を返す。
fn manual_shell() -> ManualSection {
    (
        ("Shell panel (focus: click, Shift+J, or :shell)", "シェルパネル（フォーカス：クリック・Shift+J・:shell）"),
        vec![
            entry("F1-F8", None, "switch to shell tab 1-8", "シェルタブ 1-8 に切替"),
            entry("F9", None, "new shell tab", "新規シェルタブ"),
            entry("F10", None, "close shell tab", "シェルタブを閉じる"),
            entry("Shift+F1/F2", None, "focus previous / next split pane", "前／次の分割ペインにフォーカス"),
            entry("Shift+F8", None, "v-split (panes side by side)", "左右分割（ペインを横に並べる）"),
            entry("Shift+F9", None, "h-split (panes stacked)", "上下分割（ペインを縦に積む）"),
            entry("Shift+F10", None, "close split pane (confirms)", "分割ペインを閉じる（確認あり）"),
            entry("wheel / Shift+PgUp / Shift+↑", None, "scroll back through output that has gone past (Shift+Home / End for the two ends; typing returns to live)", "流れた出力をさかのぼる（Shift+Home / End で両端、入力すると最新へ）"),
            entry("F12", None, "zoom the focused frame (again restores it)", "いま選んでいる枠を広げる（もう一度で戻る）"),
            entry("Shift+F12", None, "zoom active split pane (toggle)", "アクティブな分割ペインをズーム（もう一度で戻る）"),
            entry(":shellname", None, "name this shell tab for what it is doing (empty puts the number back)", "このシェルタブに用途の名前を付ける（空で番号に戻る）"),
            entry(":sync", None, "synchronize: type into all panes at once (also right-click)", "シンクロ入力：全ペインへ一括入力（右クリックでも）"),
            entry("Ctrl+Shift+Enter / :snip", None, "snippet launcher → send a saved command to the shell; works from the shell too (cian.snippets)", "スニペットの一覧から、定型コマンドをシェルへ送信。シェルの中からも開けます（cian.snippets）"),
            entry("drag", None, "select text; it is copied to the clipboard on release", "テキスト選択；離すとクリップボードにコピー"),
            entry("Shift+← / Shift+→", None, "select from the keyboard, wrapping across rows (Ctrl+C copies, Esc clears)", "キーボードで範囲選択（行をまたぐ）。Ctrl+C でコピー、Esc で解除"),
            entry("right-click", None, "menu: paste, log, SFTP, text encoding, color", "メニュー：貼り付け、ログ、SFTP、文字コード、色"),
            entry("Esc", None, "back to files (full-screen apps keep it)", "ファイルに戻る（全画面のアプリの実行中は、Esc をアプリに渡す）"),
        ],
    )
}

/// マニュアルの章と項目を返す。[`Action`] を持つ項目のキーは変更できる。
/// 利用者が `init.lua` で割り当てたキーは、[`manual_lines`] が書き足す。
pub(super) fn manual_sections() -> Vec<ManualSection> {
    vec![
        manual_general(),
        manual_navigation(),
        manual_marks(),
        manual_panes(),
        manual_commands(),
        manual_shell(),
    ]
}

/// ビューアの説明書の1行（キー・英語・日本語）である。
type Row = (&'static str, &'static str, &'static str);
const VIEWER_MOVE: &[Row] = &[
    ("h j k l", "left, down, up, right", "左・下・上・右"),
    ("w  b", "word forward, word back", "次の語・前の語"),
    ("0  $", "start, end of line", "行頭・行末"),
    ("gg  G", "top, bottom. 48G is line 48", "先頭・末尾。48G で48行目"),
    ("{count}", "before a motion, repeats it: 3j, 5w, 2}", "動作の前に付けて回数指定: 3j 5w 2}"),
    ("Ctrl+D  Ctrl+U", "half a page down, up", "半ページ下・上"),
    ("Ctrl+F  Ctrl+B", "a page down, up", "1ページ下・上"),
    ("{  }", "previous, next blank line", "前後の空行へ"),
    ("%", "the matching bracket", "対応する括弧へ"),
    ("gg  G  5gg", "the top, the bottom, line 5", "先頭・末尾・5行目"),
    ("w b e", "word by word. a word stops at punctuation", "単語単位。記号で区切られます"),
    ("W B E  ge gE", "…and WORD by WORD, which runs to the next space", "…WORD 単位（空白まで一続き）・ge は前の語の末尾へ"),
    ("]]  [[", "next, previous heading or definition", "次・前の見出し／定義"),
    ("zz  zt  zb", "this line to the middle, top, bottom", "この行を中央・上・下へ"),
    ("m a   ' a", "set a mark here, jump back to it (` a for the column)", "ここにマーク／マークへ戻る（` a は桁も）"),
    ("Ctrl+O  Ctrl+I", "back and forward through the places you jumped from", "ジャンプ元を戻る・進む"),
];
const VIEWER_FIND: &[Row] = &[
    ("/", "search. bare text is literal, /re/ is a regex", "検索。入力した文字をそのまま検索。/re/ は正規表現"),
    ("n  N", "next, previous match", "次・前の一致"),
    ("*  #", "search the word under the cursor, forward, back", "カーソル位置の語を前方・後方検索"),
    (":r", "replace what you just searched for", "直前の検索語を置換"),
    (":s/old/new/", "replace. g all on a line, c confirm, i ignore case", "置換。g 行内すべて・c 1件ずつ確認・i 大小無視"),
];
const VIEWER_SELECT: &[Row] = &[
    ("v  V", "select by character, by line", "文字選択・行選択"),
    ("Ctrl+Q  Alt+v", "rectangular selection (:block if neither arrives)", "矩形選択（どちらも届かなければ :block）"),
    ("in one: $ then A", "…to the end of every line, however ragged", "矩形で $ のあと A。長さの違う行でも、各行の末尾に追記"),
    ("Ctrl+A", "select the whole file", "ファイル全体を選択"),
    ("o", "swap which end of the selection moves", "選択範囲の動かす端を入れ替え"),
    ("y", "copy the selection", "選択をコピー"),
    ("p  P", "paste after, at the cursor", "カーソルの後・前に貼り付け"),
];
// ほかのアプリと同じショートカットである。読んでいる間・編集中・選択中のどの状態でも動作する。
const VIEWER_SHORTCUTS: &[Row] = &[
    ("Ctrl+S", "save (:w)", "保存（:w）"),
    ("Ctrl+C  Ctrl+X", "copy, cut. the selection, or this line", "コピー・切り取り。選択範囲、無ければ現在の行"),
    ("Ctrl+V", "paste (p and P place it vi's way)", "貼り付け（p・P は vi と同じ位置に貼り付け）"),
    ("Ctrl+Z", "undo (u, :undo)", "取り消し（u・:undo）"),
    ("Ctrl+Y  Ctrl+R", "redo (:redo)", "やり直し（:redo）"),
    ("Ctrl+A", "select the whole file", "ファイル全体を選択"),
    ("Ctrl+H", "replace (:replace). see Replace", "置換（:replace）。「置換」の章を参照"),
];
const VIEWER_REPLACE: &[Row] = &[
    ("Ctrl+H  :replace", "the replace bar. two fields, on the line below", "置換バーを開く。下部の入力行に、2つの欄が出ます"),
    ("Tab", "move between find and replacement", "置換前 ↔ 置換後"),
    ("Enter", "replace this one and stop on it", "1件だけ置換して、そこで止まる"),
    ("Shift+Enter", "replace all of them", "すべて置換"),
    ("Alt+n", "the next match, without replacing it", "置換せずに次の一致へ"),
    ("Alt+r", "as typed → * ? wildcard → regex, in that order", "入力したまま → ワイルドカード(*?) → 正規表現 の順に切替"),
    ("Alt+c  Alt+w", "match case, whole words", "大小区別・単語単位"),
    (r"\n \t \r", r"in either field. \r is a CR inside a line; :lf converts the file's endings", r"どちらの欄でも使えます。\r は行内の CR。ファイル全体の改行は :lf / :crlf"),
    ("*", "wildcard: any text. In regex it repeats the character before it, so any text there is `.*`", "ワイルドカードでは任意の文字列。正規表現では直前の文字の繰り返しのため、任意の文字列は `.*`"),
    (":s/old/new/gci", "the same thing said vi's way", "同じ置換を vi の書き方で実行"),
];
const VIEWER_GRAMMAR: &[Row] = &[
    ("{op}{motion}", "d c y take any motion: dw d$ d} dfx c2w y%", "d c y の後に移動のキーを続ける：dw d$ d} dfx c2w y%"),
    ("dd  cc  yy", "…or the whole line, doubled", "…2回続けると行単位"),
    ("{op}i{obj}", "inside a word, quotes, brackets: diw ci\" di( di{", "語・引用符・括弧の内側：diw ci\" di( di{"),
    ("{op}a{obj}", "…and the delimiters with it: daw da( da\"", "…区切りの文字も含める：daw da( da\""),
    ("f x  t x", "to the next x, or just before it (F T backwards)", "次の x へ／その手前へ（F T は後方）"),
    (";  ,", "repeat that, forwards and backwards", "直前の f/t を前方・後方に繰り返し"),
];
const VIEWER_EDIT: &[Row] = &[
    ("i a A o O I", "insert: before, after, at the end of the line, on a new one", "挿入：前・後・行末・新しい行"),
    ("s  S  C", "substitute a character, a line, to the end of the line", "1文字・1行・行末までを消して入力"),
    ("r x  R", "stamp one character over this one (3rx three), or overwrite until Esc", "1文字を上書き（3rx で3文字）・R は Esc まで上書き"),
    ("x  dd  D", "delete a character, a line, to end of line", "1文字・1行・行末まで削除"),
    ("gJ  :combine", "join the next line up. gJ without a space, :combine with one", "次の行を連結。gJ は空白なし、:combine は空白あり"),
    (":combine 3  :combine!", "three lines, or without the space", ":combine 3 で3行、:combine! は空白なし"),
    ("d", "cut the selection", "選択を切り取り"),
    (">>  <<", "shift lines by a tab stop (> and < on a selection)", "行をタブ幅ずらす（選択中は > と <）"),
    ("~", "swap the case under the cursor", "カーソル位置の大小を反転"),
    ("jj  ｊｊ  っｊ", "leave insert mode. the last two are what a Japanese IME makes of pressing j twice", "挿入モードを抜ける。後ろ2つは、IME オンで j を2回押したときに出るもの"),
    ("ZZ  ZQ", "save and close / close without saving", "保存して閉じる ／ 保存せずに閉じる"),
    ("u", "undo (Ctrl+Z)", "取り消し（Ctrl+Z）"),
    ("Ctrl+R", "redo (Ctrl+Y, :redo)", "やり直し（Ctrl+Y・:redo）"),
    (".", "do that change again", "直前の変更をもう一度"),
    ("V then I  A", "insert at the start, end of every selected line", "選択全行の先頭・末尾に挿入"),
    (":edit", "open it in your own editor", "外部エディタで開く"),
    (":notepad  :editstyle vim", "swap the whole grammar: notepad keys, or vi's back again (T, or the panel's menu)", "キー操作全体を切替：notepad のキー／vim のキーに戻す（T かパネルのメニューでも）"),
    ("in notepad style", "Shift+arrows select, Alt+Shift a rectangle, Ctrl+arrows by word; no normal mode, so : is a colon and Esc ×3 leaves", "notepad のキー操作：Shift+矢印で選択・Alt+Shift で矩形・Ctrl+矢印で単語。ノーマルモードは無いため、: は文字として入力されます。Esc 3回で閉じる"),
];
const VIEWER_FILES: &[Row] = &[
    ("F2  Shift+F2", "next, previous open file", "次・前の開いているファイル"),
    ("Shift+F8  Shift+F9", "split left-right, top-bottom", "左右・上下に分割"),
    ("Shift+F10", "close the split", "分割を解除"),
    ("Shift+H  Shift+L", "cross to the other half", "もう片方へ移動"),
    ("=", "mark what differs between the halves", "左右の差分に印"),
    ("]c  [c", "step through those differences", "差分を順に移動"),
    (":w  :q  :wq  :q!", "save, close, save and close, close discarding", "保存・閉じる・保存して閉じる・破棄して閉じる"),
    (":w <name>", "save it as that, and go on editing it", "その名前で保存し、以後は保存したファイルを編集"),
    ("Enter (in a listing)", "open a file in this panel", "一覧で Enter：このパネルで開く"),
    ("F3 (in a listing)", "open it in the *other* pane instead", "一覧で F3：反対のペインで開く"),
    ("F12", "this panel fills the window, and back", "このパネルを全画面に／戻す"),
    ("Shift+H  L  J", "focus the left pane, the right, the shell", "左ペイン／右ペイン／シェルへ移動"),
    ("Tab", "cross to the pane beside it, and back", "隣のペインへ移動／戻る"),
    ("Shift+Tab", "the next open file in this panel (F2 / Shift+F2 too)", "このパネルの次のファイルへ（F2 / Shift+F2 でも）"),
    (":new", "a blank file to type into, docked here", "空のファイルをここに開く"),
    ("]c  [c  Tab", "next / previous difference, while comparing", "比較中：次・前の差分へ"),
    ("✕", "the button in the corner closes it too. so does Esc, three in a row", "右上の ✕ でも閉じる。Esc は3回続けて押下すると閉じます"),
];
const VIEWER_VIEW: &[Row] = &[
    ("Space  za  zA", "fold this section, toggle every fold", "このセクションを折りたたむ・全体を切替"),
    (":outline  :ruler", "the shape column, the column scale", "アウトライン列・ルーラー"),
    (":version", "which build this is, and what pictures use", "このビルドと画像の描画方式"),
    (":image", "pictures: the terminal's protocol ↔ half-blocks", "画像: 端末のプロトコル ↔ 半角ブロック"),
    ("a long line", "the view follows the cursor sideways; the bars on the frame say how much is off screen", "長い行は横スクロールで追従。枠のバーが画面外の量を示します"),
    (":ws", "show tabs, trailing spaces, line endings", "タブ・行末空白・改行を表示"),
    (":preview", "rendered Markdown ↔ source", "Markdown 表示 ↔ ソース"),
    (":enc", "force a text encoding", "文字コードを指定"),
    (":blame", "who last changed each line", "各行の最終変更者"),
    (":mermaid", "open the mermaid diagrams in a browser", "mermaid 図をブラウザで開く"),
];
const VIEWER_ASK: &[Row] = &[
    (":summary", "summarise this file", "このファイルを要約"),
    ("Shift+Enter", "the menu: ask, copy, theme (right-click too)", "メニュー：AI に相談・コピー・テーマ（右クリックでも）"),
];
const VIEWER_LINES: &[Row] = &[
    (":sort :rsort :uniq", "order and de-duplicate", "並べ替え・重複除去"),
    (":han  :zen", "full-width ↔ half-width. the selection, or the file", "全角 ↔ 半角（選択範囲、無ければファイル全体）"),
    (":expand  :unexpand", "tabs ↔ spaces", "タブ ↔ 空白"),
    (":lf  :crlf  :nobom", "line ending, byte-order mark", "改行コード・BOM"),
    (":reindent", "one indent ladder for the whole file", "ファイル全体のインデントを揃える"),
    (":g/re/d", "delete every line that matches (:v/re/d keeps them)", "一致した行を削除（:v/re/d は一致した行だけ残す）"),
];
/// ビューアの `?` に出すキー一覧を作る。操作の目的ごとに章を分ける。
/// 全体のマニュアルから「viewer」の語で抜き出すと、語を含まないキーが漏れるため、専用の表を使う。
pub(crate) fn viewer_manual_lines(lang: Lang) -> Vec<String> {
    let sections: &[((&str, &str), &[Row])] = &[
        (("The usual shortcuts", "一般的なショートカット"), VIEWER_SHORTCUTS),
        (("Replace", "置換"), VIEWER_REPLACE),
        (("Move", "移動"), VIEWER_MOVE),
        (("Find and replace", "検索と置換"), VIEWER_FIND),
        (("Select and copy", "選択とコピー"), VIEWER_SELECT),
        (("Operators and objects", "オペレータとテキストオブジェクト"), VIEWER_GRAMMAR),
        (("Edit", "編集"), VIEWER_EDIT),
        (("Whole lines", "行の加工"), VIEWER_LINES),
        (("Files and splits", "ファイルと分割"), VIEWER_FILES),
        (("What is shown", "表示"), VIEWER_VIEW),
        (("Ask", "相談"), VIEWER_ASK),
    ];
    let mut out = vec![match lang {
        Lang::En => "cian: the text editor panel".to_string(),
        Lang::Ja => "cian：テキストエディタパネル".to_string(),
    }];
    for ((en, ja), rows) in sections {
        out.push(String::new());
        out.push(match lang {
            Lang::En => en.to_string(),
            Lang::Ja => ja.to_string(),
        });
        for (keys, e, j) in *rows {
            manual_row(key_label(keys, lang), if lang == Lang::Ja { j } else { e }, &mut out);
        }
    }
    // 最後の2行も `manual_row` で作る。手で空白を入れると、説明の列がほかの行とずれる。
    out.push(String::new());
    manual_row(
        "Esc",
        tr(lang, "drop a selection, a search, a half-typed command", "選択・検索・入力途中のコマンドを取り消す"),
        &mut out,
    );
    manual_row(
        tr(lang, "Ctrl+. or :man", "Ctrl+. または :man"),
        tr(lang, "every key cian has", "cian の全キー"),
        &mut out,
    );
    out
}

pub fn manual_lines(keymap: &HashMap<(char, KeyModifiers), Action>, lang: Lang) -> Vec<String> {
    let header = match lang {
        Lang::En => "cian: key manual",
        Lang::Ja => "cian：キー一覧",
    };
    let mut out = vec![header.to_string()];
    for ((en_title, ja_title), entries) in manual_sections() {
        let title = match lang {
            Lang::En => en_title,
            Lang::Ja => ja_title,
        };
        out.push(String::new());
        out.push(title.to_string());
        for e in entries {
            let mut keys = key_label(e.keys, lang).to_string();
            if let Some(action) = e.action {
                // 利用者が割り当てたキーを書き足す。並びが毎回変わらないように、名前の順に並べる。
                let mut extra: Vec<String> = keymap
                    .iter()
                    .filter(|(_, a)| **a == action)
                    .map(|((c, m), _)| {
                        let mut s = String::new();
                        if m.contains(KeyModifiers::CONTROL) {
                            s.push_str("Ctrl+");
                        }
                        if m.contains(KeyModifiers::ALT) {
                            s.push_str("Alt+");
                        }
                        s.push(*c);
                        s
                    })
                    .collect();
                extra.sort();
                for c in extra {
                    keys.push_str(&format!(", {}", c));
                }
            }
            manual_row(&keys, e.desc(lang), &mut out);
        }
    }
    out
}

/// `cian -man` が出すマニュアルの文を返す。利用者の設定を読み、実際に動作するキーと `lang` の言語で書く。
pub fn manual_text() -> String {
    let config = cian_lua::load();
    let mut keymap: HashMap<(char, KeyModifiers), Action> = HashMap::new();
    for (spec, name) in &config.keymaps {
        if let (Some(k), Some(a)) = (crate::theme::parse_key_spec(spec), action_from_name(name)) {
            keymap.insert(k, a);
        }
    }
    let lang = Lang::from_opt(config.options.lang.as_deref());
    manual_lines(&keymap, lang).join("\n")
}
