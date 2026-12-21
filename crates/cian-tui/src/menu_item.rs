//! コンテキストメニューの項目と、項目ごとの表示名と説明を持つ。

use crate::*;

/// An entry in the right-click menu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum MenuItem {
    Copy,
    Cut,
    /// Enter cian's `:` command line (shell menu — the shell can't type `:`).
    CommandInput,
    /// Shell paste (send the clipboard to the PTY).
    Paste,
    /// File-clipboard paste into the focused pane (Ctrl+V).
    PasteHere,
    CopyToOther,
    MoveToOther,
    CopyToPath,
    Delete,
    Rename,
    /// Open the selection in the editor in a new shell tab.
    EditTab,
    Background,
    /// Open the theme gallery (#8) for the whole app.
    ThemePick,
    /// Open the theme gallery for just the active file pane (#8).
    ThemePickPane,
    /// OS-native actions group (#9).
    OsMenu,
    /// Open the selection with its default app (the OS "Open" verb).
    OpenDefault,
    /// Show the OS "Open with…" application picker.
    OpenWithOs,
    /// Hand the cloud copy of a synced Office document to the desktop app.
    OfficeOpen,
    /// Write a `.url` shortcut pointing at the cloud copy.
    OfficeLink,
    /// Reveal the selection in the OS file manager.
    RevealInOs,
    /// Open the OS properties / Get-Info panel.
    PropertiesOs,
    HiddenToggle,
    Attributes,
    Hash,
    Compare,
    Ssh,
    /// Send the selected file(s) to a server over SFTP.
    ScpUpload,
    /// Fetch a file from a server over SFTP into this pane.
    ScpDownload,
    /// Begin recording this shell pane's output to a log file.
    StartLog,
    /// Stop the recording running on this shell pane.
    StopLog,
    /// Cycle the encoding the shell output is decoded with.
    Encoding,
    /// Toggle the interface language (English ↔ Japanese).
    Lang,
    /// Open the AI chat.
    AiChat,
    /// Generate a shell command from a description (shell pane).
    AiShellCmd,
    /// Explain the error shown in the shell pane.
    AiExplainError,
    /// Over the viewer's selection: tidy the prose, explain the command, or
    /// review the code. The three things a file open in front of you is
    /// usually wanted for.
    /// Jump the pane to this file's folder, cursor on it.
    RevealInPane,
    AiWriting,
    AiCommandHelp,
    AiCodeFix,
    /// Draft a git commit message from the staged diff.
    AiCommit,
    /// Triage the selected file as a log (errors, timeline, likely cause).
    AiTriageLog,
    /// Find duplicate files by content (not AI).
    FindDupes,
    /// Summarise the file being read (`:summary`).
    ViewerSummary,
    /// Blame gutter — who last changed each line (`:blame`).
    ViewerBlame,
    /// Force a text encoding (`:enc`).
    ViewerEncoding,
    /// Open the file's mermaid diagrams in a browser (`:mermaid`).
    ViewerMermaid,
    /// The line-transform family, which had a `:` command each and no other
    /// way in. **In notepad style there is no command line**, so `:sort`
    /// existed for a vim hand and did not exist at all for the other — and the
    /// grammar that could reach them is the default, which is why nobody
    /// noticed.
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
    /// Open the file in the external editor (`:edit`).
    ViewerEdit,
    /// Write the panel's file. `Ctrl+S` everywhere, and here too — notepad
    /// style has no `:w` to fall back on.
    ViewerSave,
    /// Flip the editor between vim keys and notepad keys.
    ///
    /// Also on `T` in the listings — but `T` is a vi motion once the panel
    /// has the keyboard, and a character once notepad style does, so from
    /// inside the editor this menu is how it is reached.
    ViewerEditStyle,
    /// Open the toggles menu (`T` / `:toggle`).
    ///
    /// The switches live behind a single letter that is easy to have never
    /// found. Right-click is where people look for "what can this do", so the
    /// menu carries a way in rather than leaving `T` as the only one.
    TogglesMenu,
    /// Close the panel, throwing away unsaved edits. `:q!` in vim style; in
    /// notepad style there is no command line, so this is the only way past
    /// the refusal that guards a dirty file.
    ViewerCloseDiscard,
    /// Open a server in this pane over SFTP (`:remote` / remote pane).
    RemotePane,
    /// Disk-usage breakdown of the current folder (`:du`).
    DiskUsage,
    /// A submenu grouping the git actions (stage / unstage / discard).
    GitMenu,
    /// `git add` the selection.
    GitStage,
    /// `git reset HEAD` the selection.
    GitUnstage,
    /// `git checkout --` the selection (discard worktree changes).
    GitDiscard,
    /// The commit log (repo, or the selected file's history).
    GitHistory,
    /// The selected file's working-tree diff vs HEAD.
    GitDiff,
    GitCommit,
    /// A submenu grouping the svn actions (add / revert / update / commit …).
    SvnMenu,
    /// `svn add` the selection.
    SvnAdd,
    /// `svn revert` the selection (discard local changes).
    SvnRevert,
    /// `svn resolve --accept working` the selection.
    SvnResolve,
    /// The selected file's working-copy diff vs BASE.
    SvnDiff,
    /// The commit log (working copy, or the selected file's history).
    SvnLog,
    /// `svn update` the working copy.
    SvnUpdate,
    /// `svn commit` the selection (prompts for a message).
    SvnCommit,
    /// Put the selection on the system clipboard as real file references, so
    /// Finder / Explorer can paste them (`Shift+P`).
    CopyFileRef,
    /// Pattern-based bulk rename of the marked files (`:renamepattern`).
    BulkRename,
    /// Rename by editing a list of names in the editor (`:renamelist`).
    EditorRename,
    /// Open the command-snippet launcher (`:snip`).
    Snippets,
    /// Open the layout-macro launcher (`@` / `:macro`).
    Macros,
    /// Open the shortcuts / bookmarks menu (the `s` key).
    Shortcuts,
    /// A submenu grouping the compress-to-archive actions.
    CompressMenu,
    /// Compress the selection to a `.zip`.
    CompressZip,
    /// Compress the selection to a password-protected `.zip`.
    CompressZipEnc,
    /// Compress the selection to a `.tar.gz`.
    CompressTarGz,
    /// Extract the archive under the cursor into a fresh sub-folder.
    Extract,
    /// Count files/steps under the selection (`:count`).
    Count,
    /// A submenu grouping the AI actions.
    AiMenu,
    /// A submenu grouping the file-transfer actions.
    SendMenu,
    /// A submenu grouping the shell window actions (splits, tabs, zoom).
    WindowMenu,
    /// A submenu grouping the less-common file actions (copy/move to other
    /// pane, copy to a path, bulk rename).
    FileMenu,
    /// A submenu grouping archive actions (compress ▸, extract here).
    ArchiveMenu,
    /// A submenu grouping the read-only "inspect" actions (attributes, hash,
    /// compare, count, find duplicates).
    InspectMenu,
    /// A submenu grouping view/misc actions (show hidden, language, copy path).
    ViewMenu,
    /// A submenu grouping the shell session actions (logging, encoding).
    SessionMenu,
    /// Copy the selection's path text to the system clipboard (the `p` key).
    CopyPathText,
    /// Split the active shell tab left/right (S-F8).
    ShellSplitLR,
    /// Split the active shell tab top/bottom (S-F9).
    ShellSplitTB,
    /// Open a new shell tab (F9).
    ShellNewTab,
    /// Close the active shell split pane (S-F10).
    ShellCloseSplit,
    /// Close the active shell tab (F10).
    ShellCloseTab,
    /// Zoom the shell surface (F12).
    ShellZoom,
    /// Start broadcasting input to every pane in the active shell tab.
    SyncStart,
    /// Stop broadcasting input.
    SyncStop,
    /// Add/remove the focused pane from the sync group (subset of panes).
    SyncMember,
    /// Goes back up from a submenu to its parent.
    Back,
    Quit,
    Manual,
}

impl MenuItem {
    /// Group items open a submenu instead of acting; this is their marker.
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
            // File clipboard paste (Ctrl+V); the shell's Paste is a different
            // action (send to the PTY) and keeps its own :paste hint below.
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
            // Labelled with the language it switches *to*, so the action is
            // clear whichever language the menu is currently in.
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
            MenuItem::ViewerUniq => tr(lang, "Drop duplicate lines  (:uniq)", "重複行を落とす  (:uniq)"),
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
            // The two AI backends read as one family, named for the model behind
            // "simple" is the local model configured in cian.ai
            // is the bridge to the VS Code server.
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
            // 貼り付け先は、この OS のファイル管理ソフトの名前で言う。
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
