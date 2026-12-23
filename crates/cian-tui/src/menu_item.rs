//! コンテキストメニューの項目と、項目ごとの表示名と説明を持つ。

use crate::*;

/// 右クリックのメニューの1項目である。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum MenuItem {
    Copy,
    Cut,
    /// cian の `:` のコマンド行を開く。シェルでは `:` がシェルへ渡るため、メニューから開けるようにする。
    CommandInput,
    /// クリップボードの文字を、シェルの PTY へ送る。
    Paste,
    /// ファイルのクリップボードの中身を、アクティブなペインに貼り付ける（Ctrl+V）。
    PasteHere,
    CopyToOther,
    MoveToOther,
    CopyToPath,
    Delete,
    Rename,
    /// 選択したファイルを、新しいシェルのタブのエディタで開く。
    EditTab,
    Background,
    /// 画面全体の配色のギャラリーを開く。
    ThemePick,
    /// アクティブなファイルのペインだけに適用する、配色のギャラリーを開く。
    ThemePickPane,
    /// OS の機能でファイルを開く・表示する項目をまとめたメニューである。
    OsMenu,
    /// 選択したファイルを、OS の既定のアプリで開く。
    OpenDefault,
    /// OS の「プログラムから開く」の選択画面を出す。
    OpenWithOs,
    /// 同期している Office の文書の、クラウド側の原本をデスクトップのアプリで開く。
    OfficeOpen,
    /// クラウド側の原本を指す `.url` のショートカットを作る。
    OfficeLink,
    /// 選択したファイルの場所を、OS のファイルマネージャーで表示する。
    RevealInOs,
    /// OS のプロパティ（情報）の画面を開く。
    PropertiesOs,
    HiddenToggle,
    Attributes,
    Hash,
    Compare,
    Ssh,
    /// 選択したファイルを、SFTP でサーバーへ送る。
    ScpUpload,
    /// SFTP でサーバーのファイルを、アクティブなペインに受け取る。
    ScpDownload,
    /// シェルのペインの出力を、記録ファイルに書き始める。
    StartLog,
    /// シェルのペインの出力の記録を止める。
    StopLog,
    /// シェルの出力を読む文字コードを切り替える。
    Encoding,
    /// 画面の言語（英語と日本語）を切り替える。
    Lang,
    /// AI との会話を開く。
    AiChat,
    /// 説明の文から、AI がシェルのコマンドを作る。
    AiShellCmd,
    /// シェルのペインに出たエラーを、AI が説明する。
    AiExplainError,
    /// 開いているファイルの場所をペインに表示し、ファイルにカーソルを合わせる。
    RevealInPane,
    /// 次の3つは、ビューアで選択した範囲を AI に渡す。
    /// 文章の推敲・コマンドの説明・コードの点検である。
    AiWriting,
    AiCommandHelp,
    AiCodeFix,
    /// ステージした差分から、AI が git のコミットメッセージの案を作る。
    AiCommit,
    /// 選択したファイルを記録ファイルとして AI が調べる。エラー・時系列・原因の見込みを示す。
    AiTriageLog,
    /// 中身が同じファイルを探す。AI は使わない。
    FindDupes,
    /// 表示しているファイルを AI が要約する（`:summary`）。
    ViewerSummary,
    /// 各行を最後に変更した人を、左の欄に表示する（`:blame`）。
    ViewerBlame,
    /// 文字コードを指定して読み直す（`:enc`）。
    ViewerEncoding,
    /// ファイルの中の mermaid の図をブラウザで開く（`:mermaid`）。
    ViewerMermaid,
    /// 行を変換する項目のメニューである。各項目は `:` のコマンドと同じ処理を実行する。
    /// notepad のキー操作には `:` のコマンド行が無いため、メニューが無いと行の変換を呼び出せない。
    ViewerLineMenu,
    ViewerSort,
    ViewerRsort,
    ViewerUniq,
    ViewerSubstitute,
    ViewerHan,
    ViewerZen,
    ViewerExpand,
    ViewerUnexpand,
    ViewerReindent,
    ViewerLf,
    ViewerCrlf,
    /// ファイルを外部のエディタで開く（`:edit`）。
    ViewerEdit,
    /// パネルのファイルを保存する（`Ctrl+S`）。notepad のキー操作には `:w` が無いため、メニューにも置く。
    ViewerSave,
    /// エディタのキー操作（vim と notepad）を切り替える。
    /// エディタの中では `T` が vi の移動や文字の入力になるため、メニューから切り替えられるようにする。
    ViewerEditStyle,
    /// 切り替えのメニューを開く（`T` と `:toggle`）。
    /// `T` を知らない利用者も、右クリックから切り替えの一覧を開けるようにするためである。
    TogglesMenu,
    /// 未保存の変更を保存せずに、パネルを閉じる（vim の `:q!`）。
    /// notepad のキー操作にはコマンド行が無く、変更のあるファイルを保存せずに閉じる手段がほかに無い。
    ViewerCloseDiscard,
    /// SFTP で、サーバーのディレクトリをアクティブなペインに開く（`:remote`）。
    RemotePane,
    /// 現在のディレクトリの容量の内訳を表示する（`:du`）。
    DiskUsage,
    /// git の操作（ステージ・取り消し・破棄など）をまとめたメニューである。
    GitMenu,
    /// 選択した項目に `git add` を実行する。
    GitStage,
    /// 選択した項目に `git reset HEAD` を実行する。
    GitUnstage,
    /// 選択した項目に `git checkout --` を実行し、作業ツリーの変更を破棄する。
    GitDiscard,
    /// コミットの履歴を表示する。対象はリポジトリ全体か、選択したファイルである。
    GitHistory,
    /// 選択したファイルの、作業ツリーと HEAD の差分を表示する。
    GitDiff,
    GitCommit,
    /// svn の操作（追加・破棄・更新・コミットなど）をまとめたメニューである。
    SvnMenu,
    /// 選択した項目に `svn add` を実行する。
    SvnAdd,
    /// 選択した項目に `svn revert` を実行し、手元の変更を破棄する。
    SvnRevert,
    /// 選択した項目に `svn resolve --accept working` を実行する。
    SvnResolve,
    /// 選択したファイルの、作業コピーと BASE の差分を表示する。
    SvnDiff,
    /// コミットの履歴を表示する。対象は作業コピー全体か、選択したファイルである。
    SvnLog,
    /// 作業コピーに `svn update` を実行する。
    SvnUpdate,
    /// 選択した項目に `svn commit` を実行する。メッセージは入力欄で受け取る。
    SvnCommit,
    /// 選択した項目を、ファイルとして OS のクリップボードに入れる（`Shift+P`）。
    /// Finder やエクスプローラーに貼り付けられる。
    CopyFileRef,
    /// マークしたファイルの名前を、パターンでまとめて変える（`:renamepattern`）。
    BulkRename,
    /// 名前の一覧をエディタで書き換えて、ファイルの名前を変える（`:renamelist`）。
    EditorRename,
    /// コマンドのスニペットの一覧を開く（`:snip`）。
    Snippets,
    /// マクロ（シェルの配置とファイルの操作）の一覧を開く（`@` と `:macro`）。
    Macros,
    /// ショートカットの一覧を開く（`s` キー）。
    Shortcuts,
    /// 圧縮の項目をまとめたメニューである。
    CompressMenu,
    /// 選択した項目を `.zip` に圧縮する。
    CompressZip,
    /// 選択した項目を、パスワード付きの `.zip` に圧縮する。
    CompressZipEnc,
    /// 選択した項目を `.tar.gz` に圧縮する。
    CompressTarGz,
    /// カーソル位置の書庫を、新しく作るサブフォルダに展開する。
    Extract,
    /// 選択した項目のファイル数とステップ数を数える（`:count`）。
    Count,
    /// AI の項目をまとめたメニューである。
    AiMenu,
    /// ファイルの転送の項目をまとめたメニューである。
    SendMenu,
    /// シェルの分割・タブ・拡大の項目をまとめたメニューである。
    WindowMenu,
    /// 使う頻度の低いファイルの操作をまとめたメニューである。
    /// 反対のペインへのコピーと移動・指定先へのコピー・まとめてのリネームを置く。
    FileMenu,
    /// 書庫の圧縮と展開の項目をまとめたメニューである。
    ArchiveMenu,
    /// ファイルを変えずに調べる項目をまとめたメニューである。属性・チェックサム・比較・計数・重複の検出を置く。
    InspectMenu,
    /// 表示に関する項目をまとめたメニューである。
    ViewMenu,
    /// シェルの記録と文字コードの項目をまとめたメニューである。
    SessionMenu,
    /// 選択した項目のパスの文字を、OS のクリップボードに入れる（`p` キー）。
    CopyPathText,
    /// シェルのタブを左右に分割する（S-F8）。
    ShellSplitLR,
    /// シェルのタブを上下に分割する（S-F9）。
    ShellSplitTB,
    /// シェルの新しいタブを開く（F9）。
    ShellNewTab,
    /// 選択中のシェルのペインを閉じる（S-F10）。
    ShellCloseSplit,
    /// 選択中のシェルのタブを閉じる（F10）。
    ShellCloseTab,
    /// シェルを画面全体に拡大する（F12）。
    ShellZoom,
    /// 選択中のシェルのタブにあるすべてのペインへ、キー入力を同時に送り始める。
    SyncStart,
    /// すべてのペインへキー入力を同時に送るのを止める。
    SyncStop,
    /// 選択中のシェルのペインを、キー入力を同時に送る対象に加えるか外す。
    SyncMember,
    /// 子のメニューから親のメニューへ戻る。
    Back,
    Quit,
    Manual,
}

impl MenuItem {
    /// 選ぶと子のメニューを開く項目かを返す。
    pub(super) fn is_group(self) -> bool {
        matches!(
            self,
            MenuItem::AiMenu
                | MenuItem::SendMenu
                | MenuItem::WindowMenu
                | MenuItem::FileMenu
                | MenuItem::ArchiveMenu
                | MenuItem::InspectMenu
                | MenuItem::ViewMenu
                | MenuItem::SessionMenu
                | MenuItem::GitMenu
                | MenuItem::SvnMenu
                | MenuItem::CompressMenu
                | MenuItem::OsMenu
        )
    }
}

impl MenuItem {
    pub(super) fn label(self, lang: Lang) -> &'static str {
        match self {
            MenuItem::Copy => tr(lang, "Copy  (Ctrl+C)", "コピー  (Ctrl+C)"),
            MenuItem::Cut => tr(lang, "Cut  (Ctrl+X)", "切り取り  (Ctrl+X)"),
            // `PasteHere` はファイルのクリップボードを貼り付ける。
            // `Paste` はシェルの PTY へ文字を送る別の操作のため、`:paste` の案内を付けて区別する。
            MenuItem::PasteHere => tr(lang, "Paste  (Ctrl+V)", "貼り付け  (Ctrl+V)"),
            MenuItem::Paste => tr(lang, "Paste  (:paste)", "貼り付け  (:paste)"),
            MenuItem::CommandInput => tr(lang, "Command  (Ctrl+Enter)", "コマンド入力  (Ctrl+Enter)"),
            MenuItem::CopyToOther => tr(lang, "Copy to other pane  (c)", "反対ペインへコピー  (c)"),
            MenuItem::MoveToOther => tr(lang, "Move to other pane  (m)", "反対ペインへ移動  (m)"),
            MenuItem::CopyToPath => tr(lang, "Copy to  (:copyto)", "指定先へコピー  (:copyto)"),
            MenuItem::Delete => tr(lang, "Delete  (d)", "削除  (d)"),
            MenuItem::Rename => tr(lang, "Rename  (r)", "リネーム  (r)"),
            MenuItem::EditTab => tr(lang, "Edit in new tab  (:vim)", "新規タブで編集  (:vim)"),
            MenuItem::Background => tr(lang, "Background color", "背景色"),
            MenuItem::ThemePick => tr(lang, "Theme (whole app)  (:theme)", "テーマ（全体）  (:theme)"),
            MenuItem::ThemePickPane => tr(lang, "Theme (this pane)", "テーマ（このペイン）"),
            MenuItem::OsMenu => tr(lang, "Open / reveal  ▸", "開く / 場所  ▸"),
            MenuItem::OpenDefault => tr(lang, "Open", "開く"),
            MenuItem::OpenWithOs => tr(lang, "Open with", "プログラムから開く"),
            MenuItem::OfficeOpen => tr(lang, "Open in Office (the cloud copy)  (:office)", "Office で開く（クラウド側）  (:office)"),
            MenuItem::OfficeLink => tr(lang, "Shortcut to the cloud copy  (:officelink)", "クラウド側へのショートカットを作成  (:officelink)"),
            MenuItem::RevealInOs => {
                if cfg!(target_os = "windows") {
                    tr(lang, "Show in Explorer", "エクスプローラーで表示")
                } else if cfg!(target_os = "macos") {
                    tr(lang, "Reveal in Finder", "Finder で表示")
                } else {
                    tr(lang, "Show in file manager", "ファイルマネージャで表示")
                }
            }
            MenuItem::PropertiesOs => {
                if cfg!(target_os = "macos") {
                    tr(lang, "Get Info", "情報を見る")
                } else {
                    tr(lang, "Properties", "プロパティ")
                }
            }
            MenuItem::HiddenToggle => tr(lang, "Show / hide dotfiles  (:hidden)", "ドットファイルの表示切替  (:hidden)"),
            MenuItem::Attributes => tr(lang, "Attributes  (:attr)", "属性  (:attr)"),
            MenuItem::Hash => tr(lang, "Checksum  (:hash)", "チェックサム  (:hash)"),
            MenuItem::Compare => tr(lang, "Compare left ↔ right  (=)", "左右を比較  (=)"),
            MenuItem::CompressMenu => tr(lang, "Compress ▸", "圧縮 ▸"),
            MenuItem::CompressZip => tr(lang, "→ .zip", "→ .zip"),
            MenuItem::CompressZipEnc => tr(lang, "→ .zip  (password)", "→ .zip  (パスワード)"),
            MenuItem::CompressTarGz => tr(lang, "→ .tar.gz", "→ .tar.gz"),
            MenuItem::Extract => tr(lang, "Extract here  (:extract)", "ここに解凍  (:extract)"),
            MenuItem::Count => tr(lang, "Count files & steps  (:count)", "ファイル・ステップ数を数える  (:count)"),
            MenuItem::Ssh => tr(lang, "SSH connect  (:ssh)", "SSH接続  (:ssh)"),
            MenuItem::ScpUpload => tr(lang, "Upload → server", "アップロード → サーバ"),
            MenuItem::ScpDownload => tr(lang, "Download ← server", "ダウンロード ← サーバ"),
            MenuItem::StartLog => tr(lang, "Start session log  (:sessionlog)", "セッションログ開始  (:sessionlog)"),
            MenuItem::StopLog => tr(lang, "Stop session log  ●", "セッションログ停止  ●"),
            MenuItem::Encoding => tr(lang, "Text encoding  (e)", "文字コード  (e)"),
            MenuItem::Quit => tr(lang, "Quit cian  (q)", "cian を終了  (q)"),
            // 切り替えた後の言語で書く。現在の言語が読めない利用者にも、選ぶと何が起きるかを伝えるためである。
            MenuItem::Lang => match lang {
                Lang::En => "日本語に切替",
                Lang::Ja => "Switch to English",
            },
            MenuItem::AiChat => tr(lang, "Chat  (:ai)", "チャット  (:ai)"),
            MenuItem::ViewerSummary => tr(lang, "Summarise this file  (:summary)", "このファイルを要約  (:summary)"),
            MenuItem::ViewerBlame => tr(lang, "Who changed each line  (:blame)", "各行の最終変更者  (:blame)"),
            MenuItem::ViewerEncoding => tr(lang, "Text encoding…  (:enc)", "文字コードを指定…  (:enc)"),
            MenuItem::ViewerMermaid => tr(lang, "Mermaid diagrams in a browser  (:mermaid)", "mermaid 図をブラウザで開く  (:mermaid)"),
            MenuItem::ViewerLineMenu => tr(lang, "Line operations ▸", "行の操作 ▸"),
            MenuItem::ViewerSort => tr(lang, "Sort the lines  (:sort)", "行をソート  (:sort)"),
            MenuItem::ViewerRsort => tr(lang, "Sort in reverse  (:rsort)", "行を逆順ソート  (:rsort)"),
            MenuItem::ViewerUniq => tr(lang, "Drop duplicate lines  (:uniq)", "重複行を削除  (:uniq)"),
            MenuItem::ViewerSubstitute => tr(lang, "Replace…  (:s/old/new/g)", "置換…  (:s/古い/新しい/g)"),
            MenuItem::ViewerHan => tr(lang, "Full-width ASCII → half-width  (:han)", "全角ASCII → 半角  (:han)"),
            MenuItem::ViewerZen => tr(lang, "Half-width kana → full-width  (:zen)", "半角カナ → 全角  (:zen)"),
            MenuItem::ViewerExpand => tr(lang, "Leading tabs → spaces  (:expand)", "行頭のタブ → スペース  (:expand)"),
            MenuItem::ViewerUnexpand => tr(lang, "Leading spaces → tabs  (:unexpand)", "行頭のスペース → タブ  (:unexpand)"),
            MenuItem::ViewerReindent => tr(lang, "Re-indent to a consistent step  (:reindent)", "インデントを揃える  (:reindent)"),
            MenuItem::ViewerLf => tr(lang, "Line endings to LF  (:lf)", "改行を LF にする  (:lf)"),
            MenuItem::ViewerCrlf => tr(lang, "Line endings to CRLF  (:crlf)", "改行を CRLF にする  (:crlf)"),
            MenuItem::ViewerEdit => tr(lang, "Open in my editor  (:edit)", "外部エディタで開く  (:edit)"),
            MenuItem::ViewerSave => tr(lang, "Save  (Ctrl+S)", "保存  (Ctrl+S)"),
            MenuItem::ViewerEditStyle => {
                tr(lang, "Editor keys: notepad / vim", "エディタのキー操作: notepad / vim")
            }
            MenuItem::ViewerCloseDiscard => tr(lang, "Close without saving", "保存せずに閉じる"),
            MenuItem::RemotePane => tr(lang, "Open server in pane  (:sftp)", "サーバをペインで開く  (:sftp)"),
            MenuItem::DiskUsage => tr(lang, "Disk usage  (:du)", "容量分析  (:du)"),
            MenuItem::AiShellCmd => tr(lang, "Command from description  (:aicmd)", "説明からコマンド生成  (:aicmd)"),
            MenuItem::AiExplainError => tr(lang, "Explain the last error  (:explain)", "直近のエラーを説明  (:explain)"),
            MenuItem::RevealInPane => tr(lang, "Show where this file is", "このファイルの場所を開く"),
            MenuItem::AiWriting => tr(lang, "Improve this writing", "この文章を推敲"),
            MenuItem::AiCommandHelp => tr(lang, "Explain / write this command", "コマンドを説明・作成"),
            MenuItem::AiCodeFix => tr(lang, "Review and fix this code", "このコードを点検・修正"),
            MenuItem::AiCommit => tr(lang, "Draft commit message  (:aicommit)", "コミットメッセージ生成  (:aicommit)"),
            MenuItem::AiTriageLog => tr(lang, "Triage this log  (:ailog)", "このログを診断  (:ailog)"),
            MenuItem::FindDupes => tr(lang, "Find duplicate files  (:duplicate)", "重複ファイルを検出  (:duplicate)"),
            MenuItem::GitMenu => tr(lang, "Git ▸", "Git ▸"),
            MenuItem::GitStage => tr(lang, "Stage  (git add)", "ステージ  (git add)"),
            MenuItem::GitUnstage => tr(lang, "Unstage  (git reset)", "アンステージ  (git reset)"),
            MenuItem::GitDiscard => tr(lang, "Discard changes  (git checkout)", "変更を破棄  (git checkout)"),
            MenuItem::GitHistory => tr(lang, "History / log  (git log)", "履歴 / ログ  (git log)"),
            MenuItem::GitDiff => tr(lang, "Diff vs HEAD  (git diff)", "HEADとの差分  (git diff)"),
            MenuItem::GitCommit => tr(lang, "Commit  (:commit)", "コミット  (:commit)"),
            MenuItem::SvnMenu => tr(lang, "SVN ▸", "SVN ▸"),
            MenuItem::SvnAdd => tr(lang, "Add  (svn add)", "追加  (svn add)"),
            MenuItem::SvnRevert => tr(lang, "Revert changes  (svn revert)", "変更を破棄  (svn revert)"),
            MenuItem::SvnResolve => tr(lang, "Resolve conflict  (svn resolve)", "競合を解決  (svn resolve)"),
            MenuItem::SvnDiff => tr(lang, "Diff vs BASE  (svn diff)", "BASEとの差分  (svn diff)"),
            MenuItem::SvnLog => tr(lang, "History / log  (svn log)", "履歴 / ログ  (svn log)"),
            MenuItem::SvnUpdate => tr(lang, "Update  (svn update)", "更新  (svn update)"),
            MenuItem::SvnCommit => tr(lang, "Commit  (svn commit)", "コミット  (svn commit)"),
            MenuItem::BulkRename => tr(lang, "Rename by pattern  (:renamepattern)", "パターンでリネーム  (:renamepattern)"),
            MenuItem::EditorRename => tr(lang, "Rename in editor  (:renamelist)", "エディタでリネーム  (:renamelist)"),
            MenuItem::Snippets => tr(lang, "Snippets  (:snip)", "スニペット  (:snip)"),
            MenuItem::Macros => tr(lang, "Macros  (@)", "マクロ  (@)"),
            MenuItem::Shortcuts => tr(lang, "Shortcuts  (s)", "ショートカット  (s)"),
            // `simple` は、`cian.ai` で設定したモデルを使う AI の項目であることを示す。
            MenuItem::AiMenu => tr(lang, "AI - simple ▸", "AI - simple ▸"),
            MenuItem::SendMenu => tr(lang, "Transfer ▸", "転送 ▸"),
            MenuItem::WindowMenu => tr(lang, "Window ▸", "ウィンドウ ▸"),
            MenuItem::FileMenu => tr(lang, "File ▸", "ファイル操作 ▸"),
            MenuItem::ArchiveMenu => tr(lang, "Archive ▸", "アーカイブ ▸"),
            MenuItem::InspectMenu => tr(lang, "Inspect ▸", "調べる ▸"),
            MenuItem::ViewMenu => tr(lang, "View ▸", "表示 ▸"),
            MenuItem::TogglesMenu => tr(lang, "Switches…  (T)", "トグル…  (T)"),
            MenuItem::SessionMenu => tr(lang, "Session ▸", "セッション ▸"),
            MenuItem::CopyPathText => tr(lang, "Copy path text  (p)", "パスをコピー  (p)"),
            // 貼り付け先は、実行中の OS のファイルマネージャーの名前で書く。
            MenuItem::CopyFileRef => tr(lang, FILER_MENU_EN, FILER_MENU_JA),
            MenuItem::ShellSplitLR => tr(lang, "Split left / right  (S-F8)", "左右に分割  (S-F8)"),
            MenuItem::ShellSplitTB => tr(lang, "Split top / bottom  (S-F9)", "上下に分割  (S-F9)"),
            MenuItem::ShellNewTab => tr(lang, "New tab  (F9)", "新規タブ  (F9)"),
            MenuItem::ShellCloseSplit => tr(lang, "Close split pane  (S-F10)", "分割パネルを閉じる  (S-F10)"),
            MenuItem::ShellCloseTab => tr(lang, "Close tab  (F10)", "タブを閉じる  (F10)"),
            MenuItem::ShellZoom => tr(lang, "Zoom  (F12)", "ズーム  (F12)"),
            MenuItem::SyncStart => tr(lang, "Synchronize input  ⇄", "シンクロ入力を開始  ⇄"),
            MenuItem::SyncStop => tr(lang, "Stop synchronize  ⇄", "シンクロ入力を停止  ⇄"),
            MenuItem::SyncMember => tr(lang, "Toggle this pane in sync group  ⇄", "このペインをシンクロ入力に含める/外す  ⇄"),
            MenuItem::Back => tr(lang, "◂ Back", "◂ 戻る"),
            MenuItem::Manual => tr(lang, "Key manual  (?)", "キー一覧  (?)"),
        }
    }
}
