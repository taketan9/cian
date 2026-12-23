//! 右クリックと `M` のメニューを、フォーカスのある場所に合わせて組み立て、選ばれた項目を実行する。
//! ファイルのクリップボードの操作（`clip_targets`・`paste_clip`）と `reload_both` も持つ。
use super::*;

impl App {
    /// ビューアで開いているファイルのメニューを開く。ビューアを操作していない場合は何もしない。
    pub(crate) fn open_viewer_menu(&mut self, col: u16, row: u16) {
        if !matches!(self.popup, Popup::Viewer { .. }) {
            return;
        }
        let mut items = Vec::new();
        // AI の項目は1つの見出しにまとめる。3つを並べると、メニューの大半を占めるためである。
        if self.ai.is_some() && self.ai_ready() {
            items.push(MenuItem::AiMenu);
        }
        items.push(MenuItem::Copy);
        // ビューアの操作は1字のキーに割り当てず、メニューと `:` のコマンドから呼ぶ。
        // 1字のキーに割り当てると、vi の `S`・`A`・`B`・`e` などの動作と重なるためである。
        if self.ai.is_some() && self.ai_ready() {
            items.push(MenuItem::ViewerSummary);
        }
        items.push(MenuItem::ViewerSave);
        items.push(MenuItem::ViewerEdit);
        items.push(MenuItem::ViewerEncoding);
        items.push(MenuItem::ViewerBlame);
        items.push(MenuItem::ViewerMermaid);
        // 行の変換の項目を1つの見出しにまとめる。notepad のキー操作には `:` のコマンド行が無く、
        // メニューが唯一の呼び出し方になるためである。
        items.push(MenuItem::ViewerLineMenu);
        // ファイルのあるディレクトリをペインに表示する項目である。
        items.push(MenuItem::RevealInPane);
        items.push(MenuItem::ViewerEditStyle);
        items.push(MenuItem::ThemePick);
        // 未保存の変更を失う項目のため、最後に置く。
        items.push(MenuItem::ViewerCloseDiscard);
        // `open_popup` が、ビューアを閉じずに退避させる。未保存の変更があるファイルを残すためである。
        self.open_popup(Popup::ContextMenu { items, cursor: 0, at: (col, row) });
    }

    /// 別のものが `self.popup` を使う前に、ビューアを `viewer_return` へ退避させる。ビューア以外では何もしない。
    /// `self.popup` は1つしか持てず、退避させずに代入すると、開いているファイルが未保存の変更ごと消える。
    pub(crate) fn stash_viewer(&mut self) {
        if matches!(self.popup, Popup::Viewer { .. }) {
            self.viewer_return = Some(Box::new(std::mem::replace(&mut self.popup, Popup::None)));
        }
    }

    /// `popup` を表示する。`self.popup` へ直接代入すると開いているファイルが消えるため、先にビューアを退避させる。
    /// ビューアで別のファイルを開く場合は使わない。`viewer_return` は1つしか持てず、前のファイルと置き換える。
    pub(crate) fn open_popup(&mut self, popup: Popup) {
        self.stash_viewer();
        self.popup = popup;
    }

    /// 表示中のものを閉じる。ビューアの上に開いていた場合はビューアへ戻り、無ければ何も表示しない。
    /// ダイアログやメニューは、閉じるときに `dismiss_to_viewer` を呼ぶ。呼ばないとビューアが退避したまま戻らない。
    pub(crate) fn dismiss_to_viewer(&mut self) {
        // 比較のために取得した一時ファイルを、比較の画面を閉じるときに削除する。
        // サーバーのファイルの中身を、一時ディレクトリに残さないためである。
        if matches!(self.popup, Popup::Diff { .. }) {
            for at in std::mem::take(&mut self.diff_temps) {
                let _ = std::fs::remove_file(at);
            }
        }
        if !self.restore_viewer() {
            self.popup = Popup::None;
        }
    }

    /// 退避させたビューアを画面に戻す。退避したものが無い場合は何もせず、false を返す。
    pub(crate) fn restore_viewer(&mut self) -> bool {
        match self.viewer_return.take() {
            Some(v) => {
                self.popup = *v;
                true
            }
            None => false,
        }
    }

    pub(crate) fn open_context_menu(&mut self, col: u16, row: u16) {
        // AI を使えるかを先に確かめる。使えない場合は AI の項目を出さない。結果は保存して使い回す。
        let ai = self.ai.is_some() && self.ai_ready();
        let mut items = Vec::new();
        // AI・スニペット・マクロを、どちらのメニューでも先頭に置く。使える中身がある場合だけ出す。
        if ai {
            items.push(MenuItem::AiMenu);
        }
        if !self.config.snippets.is_empty() {
            items.push(MenuItem::Snippets);
        }
        if !self.macros.is_empty() {
            items.push(MenuItem::Macros);
        }
        let has_hosts = !self.config.ssh_hosts.is_empty();
        // どちらのメニューも、先頭の項目・ペインごとの操作・ペインごとのグループ・共通の項目の順に並べる。
        // 順序をそろえて、同じ項目が同じ位置に出るようにする。
        if self.focused == FocusedPane::Shell {
            // シェルでは `:` がシェルへ渡るため、コマンド行を開く項目を置く。
            items.push(MenuItem::CommandInput);
            // シェルのペインの操作は、文字を PTY へ送る貼り付けだけである。
            items.push(MenuItem::Paste);
            // シェルだけにあるグループである。
            items.push(MenuItem::SessionMenu); // 記録と文字コード
            items.push(MenuItem::WindowMenu);
            // キー入力を同時に送る項目は、ペインが2つ以上ある場合だけ置く。
            if self.shell.active_pane_count() > 1 {
                if self.shell.is_broadcasting() {
                    items.push(MenuItem::SyncStop);
                    // 入力を送る対象のペインを増減する項目である。
                    items.push(MenuItem::SyncMember);
                } else {
                    items.push(MenuItem::SyncStart);
                }
            }
        } else {
            // ショートカットは場所を選んで移る項目のため、接続や転送ではなく先頭のまとまりに置く。
            items.push(MenuItem::Shortcuts);
            // よく使うファイルの操作は直接置き、残りはグループにまとめる。
            items.push(MenuItem::Copy);
            items.push(MenuItem::CopyPathText); // 「コピー」のすぐ下に置く。
            // ファイルを Finder やエクスプローラーへ渡す項目である。
            // 端末のプログラムは OS のドラッグの起点になれないため、クリップボードで渡す。
            items.push(MenuItem::CopyFileRef);
            items.push(MenuItem::Cut);
            items.push(MenuItem::PasteHere); // ファイルのクリップボードの貼り付け（Ctrl+V）
            items.push(MenuItem::Rename);
            items.push(MenuItem::Delete);
            items.push(MenuItem::EditTab); // 新しいシェルのタブのエディタで開く。
            items.push(MenuItem::FileMenu); // 反対のペインや指定先へのコピーと移動・まとめてのリネーム
            // 書庫のグループは、圧縮する対象があるか、カーソルが書庫にある場合だけ置く。
            let has_targets = self.active_pane().map(|p| !p.target_paths().is_empty()).unwrap_or(false);
            let on_archive = self
                .active_pane()
                .and_then(|p| p.selected())
                .map(|e| !e.is_dir && cian_core::archive::is_archive(&e.path))
                .unwrap_or(false);
            if has_targets || on_archive {
                items.push(MenuItem::ArchiveMenu);
            }
            items.push(MenuItem::InspectMenu); // 属性・チェックサム・比較・計数・重複の検出
            match self.vcs_kind() {
                Some(Vcs::Git) => items.push(MenuItem::GitMenu),
                Some(Vcs::Svn) => items.push(MenuItem::SvnMenu),
                None => {}
            }
        }
        // 共通の項目のうち、接続と転送である。
        items.push(MenuItem::Ssh);
        items.push(MenuItem::RemotePane); // サーバーをアクティブなペインで開く（`:sftp`）。
        if has_hosts {
            items.push(MenuItem::SendMenu); // 転送のグループ
        }
        // 共通の項目のうち、見た目である。
        items.push(MenuItem::Background);
        items.push(MenuItem::ThemePick);
        items.push(MenuItem::Lang);
        if self.focused != FocusedPane::Shell {
            items.push(MenuItem::ViewMenu); // 隠しファイルの表示とペインの配色
            // OS の機能のグループは、終了と説明書のすぐ上に置く。
            items.push(MenuItem::OsMenu); // 既定のアプリで開く・アプリを選ぶ・場所を表示する・プロパティ
        }
        // 終了と説明書を、どのメニューでも最後に置く。シェルでは `q` がシェルへ渡るため、
        // マウスだけで終了できるようにする。
        items.push(MenuItem::Quit);
        items.push(MenuItem::Manual);
        self.menu_stack.clear();
        // 一覧の横に開いたパネルを上書きしないように、`open_popup` で退避させてから開く。
        self.open_popup(Popup::ContextMenu { items, cursor: 0, at: (col, row) });
    }

    /// グループの項目を選んだときに開く、子のメニューの項目を返す。フォーカスのある場所によって中身が変わる。
    /// グループでない項目には None を返す。
    pub(crate) fn submenu_children(&self, item: MenuItem) -> Option<Vec<MenuItem>> {
        match item {
            MenuItem::ViewerLineMenu => Some(vec![
                MenuItem::ViewerSort,
                MenuItem::ViewerRsort,
                MenuItem::ViewerUniq,
                MenuItem::ViewerSubstitute,
                MenuItem::ViewerHan,
                MenuItem::ViewerZen,
                MenuItem::ViewerExpand,
                MenuItem::ViewerUnexpand,
                MenuItem::ViewerReindent,
                MenuItem::ViewerLf,
                MenuItem::ViewerCrlf,
                MenuItem::Back,
            ]),
            MenuItem::SendMenu => {
                Some(vec![MenuItem::ScpUpload, MenuItem::ScpDownload, MenuItem::Back])
            }
            MenuItem::GitMenu => Some(vec![
                MenuItem::GitStage,
                MenuItem::GitUnstage,
                MenuItem::GitDiscard,
                MenuItem::GitDiff,
                MenuItem::GitHistory,
                MenuItem::GitCommit,
                MenuItem::Back,
            ]),
            MenuItem::SvnMenu => Some(vec![
                MenuItem::SvnAdd,
                MenuItem::SvnRevert,
                MenuItem::SvnResolve,
                MenuItem::SvnDiff,
                MenuItem::SvnLog,
                MenuItem::SvnUpdate,
                MenuItem::SvnCommit,
                MenuItem::Back,
            ]),
            MenuItem::CompressMenu => Some(vec![
                MenuItem::CompressZip,
                MenuItem::CompressZipEnc,
                MenuItem::CompressTarGz,
                MenuItem::Back,
            ]),
            MenuItem::FileMenu => Some(vec![
                MenuItem::CopyToOther,
                MenuItem::MoveToOther,
                MenuItem::CopyToPath,
                MenuItem::BulkRename,
                MenuItem::EditorRename,
                MenuItem::Back,
            ]),
            MenuItem::InspectMenu => Some(vec![
                MenuItem::Attributes,
                MenuItem::Hash,
                MenuItem::Compare,
                MenuItem::Count,
                MenuItem::DiskUsage,
                MenuItem::FindDupes,
                MenuItem::Back,
            ]),
            MenuItem::ViewMenu => {
                Some(vec![
                    MenuItem::HiddenToggle,
                    MenuItem::ThemePickPane,
                    MenuItem::TogglesMenu,
                    MenuItem::Back,
                ])
            }
            _ => self.context_submenu(item),
        }
    }

    /// 開いた場所によって中身が変わるメニューの子を返す。AI・シェル・書庫・OS・記録のメニューである。
    fn context_submenu(&self, item: MenuItem) -> Option<Vec<MenuItem>> {
        match item {
            MenuItem::AiMenu => {
                // 会話に加えて、メニューを開いた場所に合う AI の項目を並べる。
                let mut v = vec![MenuItem::AiChat];
                if self.viewer_return.is_some() {
                    // ファイルを読んでいる場合は、ディレクトリではなく本文について訊く項目を並べる。
                    v.push(MenuItem::AiWriting);
                    v.push(MenuItem::AiCommandHelp);
                    v.push(MenuItem::AiCodeFix);
                    v.push(MenuItem::Back);
                    return Some(v);
                }
                if self.focused == FocusedPane::Shell {
                    v.push(MenuItem::AiShellCmd);
                    v.push(MenuItem::AiExplainError);
                } else {
                    v.push(MenuItem::AiTriageLog);
                    v.push(MenuItem::AiCommit);
                }
                v.push(MenuItem::Back);
                Some(v)
            }
            MenuItem::WindowMenu => {
                let mut v = vec![
                    MenuItem::ShellSplitLR,
                    MenuItem::ShellSplitTB,
                    MenuItem::ShellNewTab,
                ];
                // タブが分割されていれば分割を、されていなければタブを閉じる項目を置く。
                if self.shell.active_pane_count() > 1 {
                    v.push(MenuItem::ShellCloseSplit);
                } else {
                    v.push(MenuItem::ShellCloseTab);
                }
                v.push(MenuItem::ShellZoom);
                v.push(MenuItem::Back);
                Some(v)
            }
            MenuItem::ArchiveMenu => {
                let mut v = vec![MenuItem::CompressMenu];
                // 「ここに展開」は、カーソルが書庫の上にある場合だけ置く。
                let on_archive = self
                    .active_pane()
                    .and_then(|p| p.selected())
                    .map(|e| !e.is_dir && cian_core::archive::is_archive(&e.path))
                    .unwrap_or(false);
                if on_archive {
                    v.push(MenuItem::Extract);
                }
                v.push(MenuItem::Back);
                Some(v)
            }
            // OS の機能でファイルを開く・表示する項目である。
            MenuItem::OsMenu => {
                let mut v = vec![MenuItem::OpenDefault, MenuItem::OpenWithOs];
                // Office の2項目は、SharePoint の設定があり、Office の文書の上にある場合だけ置く。
                if !self.config.sharepoint.is_empty() && self.office_target_ok() {
                    v.push(MenuItem::OfficeOpen);
                    v.push(MenuItem::OfficeLink);
                }
                v.push(MenuItem::RevealInOs);
                v.push(MenuItem::PropertiesOs);
                v.push(MenuItem::Back);
                Some(v)
            }
            MenuItem::SessionMenu => {
                let mut v = Vec::new();
                if self.shell.active_session().map(|s| s.is_logging()).unwrap_or(false) {
                    v.push(MenuItem::StopLog);
                } else {
                    v.push(MenuItem::StartLog);
                }
                v.push(MenuItem::Encoding);
                v.push(MenuItem::Back);
                Some(v)
            }
            _ => None,
        }
    }

    /// 子のメニューを開く。「戻る」と Esc で戻れるように、現在のメニューを `menu_stack` に積む。
    pub(crate) fn open_submenu(&mut self, items: Vec<MenuItem>) {
        let at = match &self.popup {
            Popup::ContextMenu { at, .. } => *at,
            _ => (0, 0),
        };
        let parent = std::mem::replace(&mut self.popup, Popup::None);
        if matches!(parent, Popup::ContextMenu { .. }) {
            self.menu_stack.push(parent);
        }
        self.open_popup(Popup::ContextMenu { items, cursor: 0, at });
    }

    /// 親のメニューへ1段戻る。最上位のメニューの場合は閉じる。
    pub(crate) fn menu_back(&mut self) {
        match self.menu_stack.pop() {
            Some(parent) => self.popup = parent,
            // 最上位のメニューを閉じると、ビューアの上で開いていた場合はビューアへ戻る。
            None => self.dismiss_to_viewer(),
        }
    }

    /// ペインの対象の項目を、ファイルのクリップボードに入れる。
    pub(crate) fn clip_targets(&mut self, op: ClipOp) {
        let paths = self.target_paths();
        if paths.is_empty() {
            self.message = Some(tr(self.lang, "nothing selected", "選択されていません").into());
            return;
        }
        let verb = match op {
            ClipOp::Copy => "copied",
            ClipOp::Cut => "cut",
        };
        self.message = Some(format!("{} {} item(s)", verb, paths.len()));
        self.file_clip = Some(FileClipboard { paths, op });
    }

    /// ファイルのクリップボードの中身を、アクティブなペインのディレクトリに貼り付ける。
    pub(crate) fn paste_clip(&mut self) -> Result<()> {
        // cian の中でコピーした項目があれば優先し、無ければ OS のクリップボードを使う。
        // エクスプローラーや Finder でコピーしたファイルも貼り付けられるようにするためである。
        let dest = match self.focused {
            FocusedPane::Shell => self.shell_cwd(),
            _ => match self.active_pane() {
                Some(p) => p.cwd.clone(),
                None => return Ok(()),
            },
        };
        let (paths, op, from_os) =
            match clip::plan(self.file_clip.as_ref(), os_clipboard_files, &dest) {
                clip::Paste::Empty => {
                    self.message = Some(tr(self.lang, "clipboard has no files", "クリップボードにファイルがありません").into());
                    return Ok(());
                }
                clip::Paste::AlreadyHere => {
                    self.message = Some(tr(self.lang, "already in this directory", "既にこのディレクトリです").into());
                    return Ok(());
                }
                clip::Paste::Go { paths, op, from_os } => (paths, op, from_os),
            };
        let report = match op {
            ClipOp::Copy => ops::copy_many(&paths, &dest, Conflict::Skip),
            ClipOp::Cut => ops::move_many(&paths, &dest, Conflict::Skip),
        };
        if !clip::survives(op) {
            self.file_clip = None;
        }
        self.reload_both();
        self.flash(self.focused);
        if from_os && report.errors.is_empty() {
            // OS のクリップボードから貼り付けたことを伝える。cian の中の項目と区別するためである。
            self.message =
                Some(if self.lang == Lang::Ja {
                    format!("クリップボードから {} 件を貼り付けました", report.ok)
                } else {
                    format!("pasted {} item(s) from the system clipboard", report.ok)
                });
            return Ok(());
        }
        self.show_op_report(&report);
        Ok(())
    }

    /// 両方のペインを読み直す。貼り付けでは、移動元のペインの中身も変わる場合があるためである。
    pub(crate) fn reload_both(&mut self) {
        let _ = self.left.active_mut().reload();
        let _ = self.right.active_mut().reload();
        // ファイルの操作で作業ツリーが変わるため、git の状態も取り直す。
        self.invalidate_git();
    }

    pub(crate) fn run_menu_item(&mut self, item: MenuItem) -> Result<()> {
        // グループの項目は子のメニューを開き、「戻る」は親へ戻る。どちらもメニューを閉じない。
        if let Some(children) = self.submenu_children(item) {
            self.open_submenu(children);
            return Ok(());
        }
        if item == MenuItem::Back {
            self.menu_back();
            return Ok(());
        }
        // 処理を実行する項目は、重なったメニューをすべて閉じてから実行する。
        self.menu_stack.clear();
        self.popup = Popup::None;
        if self.shell_menu_item(item) || self.viewer_menu_item(item) || self.setting_menu_item(item) {
            return Ok(());
        }
        self.file_menu_item(item)
    }

    /// シェルの分割・タブ・シンクロ入力・記録・文字コードの項目を実行する。実行した場合に true を返す。
    fn shell_menu_item(&mut self, item: MenuItem) -> bool {
        match item {
            MenuItem::ShellSplitLR => {
                let cwd = self.shell_cwd();
                self.shell.split_active(&cwd, SplitDir::LeftRight);
                self.focus(FocusedPane::Shell);
            }
            MenuItem::ShellSplitTB => {
                let cwd = self.shell_cwd();
                self.shell.split_active(&cwd, SplitDir::TopBottom);
                self.focus(FocusedPane::Shell);
            }
            MenuItem::ShellNewTab => {
                let cwd = self.shell_cwd();
                self.shell.new_tab(&cwd);
                self.focus(FocusedPane::Shell);
            }
            MenuItem::ShellCloseSplit => {
                self.open_popup(Popup::ConfirmClose { target: CloseTarget::ShellPane });
            }
            MenuItem::ShellCloseTab => {
                if self.shell.close_active() {
                    self.focus(self.last_file_pane);
                }
            }
            MenuItem::ShellZoom => {
                self.focus(FocusedPane::Shell);
                // シェルで全画面のアプリが動いている間は拡大しない。
                if !self.shell.active_modes().0 {
                    self.toggle_zoom();
                }
            }
            MenuItem::SyncStart | MenuItem::SyncStop => {
                self.focus(FocusedPane::Shell);
                let on = self.shell.set_broadcast(matches!(item, MenuItem::SyncStart));
                self.message = Some(if on {
                    tr(self.lang, "⇄ synchronize ON. input goes to every pane", "⇄ シンクロ入力 ON。全ペインに入力されます").into()
                } else {
                    tr(self.lang, "synchronize off", "シンクロ入力 OFF").into()
                });
            }
            MenuItem::SyncMember => {
                self.focus(FocusedPane::Shell);
                let n = self.shell.toggle_sync_member();
                let total = self.shell.active_pane_count();
                self.message = Some(if n == 0 {
                    tr(self.lang, "⇄ sync group cleared. every pane again", "⇄ シンクロ入力のグループを解除しました。対象は全ペインです").into()
                } else {
                    format!("⇄ sync group: {n}/{total}")
                });
            }
            MenuItem::StartLog => self.start_log_prompt(),
            MenuItem::StopLog => self.stop_session_log(),
            MenuItem::Encoding => match self.shell.active_session() {
                Some(s) => {
                    let cur = cian_core::viewer::TextEncoding::ALL
                        .iter()
                        .position(|e| *e == s.encoding())
                        .unwrap_or(0);
                    self.popup =
                        Popup::EncodingPicker { cursor: cur, target: EncTarget::Shell };
                }
                None => self.message = Some(tr(self.lang, "no shell here", "ここにシェルがありません").into()),
            },
            _ => return false,
        }
        true
    }

    /// ビューアのメニューの項目を実行する。メニューを開く際に退避させたビューアを戻してから実行する。
    fn viewer_menu_item(&mut self, item: MenuItem) -> bool {
        match item {
            MenuItem::RevealInPane => {
                self.restore_viewer();
                self.viewer_reveal_in_pane();
            }
            MenuItem::AiWriting => self.ai_over_viewer(AiOverText::Writing),
            MenuItem::AiCommandHelp => self.ai_over_viewer(AiOverText::Command),
            MenuItem::AiCodeFix => self.ai_over_viewer(AiOverText::Code),
            MenuItem::ViewerSummary => {
                self.restore_viewer();
                self.summarize_viewer();
            }
            MenuItem::ViewerBlame => {
                self.restore_viewer();
                self.toggle_viewer_blame();
            }
            MenuItem::ViewerEncoding => {
                self.restore_viewer();
                self.start_viewer_encoding_pick();
            }
            MenuItem::ViewerMermaid => {
                self.restore_viewer();
                self.open_mermaid_in_browser();
            }
            // 行の変換の項目は、`:` の行に入力する語をそのまま実行する。
            MenuItem::ViewerSort
            | MenuItem::ViewerRsort
            | MenuItem::ViewerUniq
            | MenuItem::ViewerHan
            | MenuItem::ViewerZen
            | MenuItem::ViewerExpand
            | MenuItem::ViewerUnexpand
            | MenuItem::ViewerReindent
            | MenuItem::ViewerLf
            | MenuItem::ViewerCrlf => {
                let cmd = match item {
                    MenuItem::ViewerSort => "sort",
                    MenuItem::ViewerRsort => "rsort",
                    MenuItem::ViewerUniq => "uniq",
                    MenuItem::ViewerHan => "han",
                    MenuItem::ViewerZen => "zen",
                    MenuItem::ViewerExpand => "expand",
                    MenuItem::ViewerUnexpand => "unexpand",
                    MenuItem::ViewerReindent => "reindent",
                    MenuItem::ViewerLf => "lf",
                    _ => "crlf",
                };
                self.restore_viewer();
                self.run_substitute(cmd);
            }
            MenuItem::ViewerSubstitute => {
                self.restore_viewer();
                self.start_replace_bar();
            }
            MenuItem::ViewerEdit => {
                self.restore_viewer();
                self.edit_viewer_file_externally();
            }
            MenuItem::ViewerSave => {
                self.restore_viewer();
                self.save_viewer_file();
            }
            MenuItem::ViewerEditStyle => {
                self.restore_viewer();
                self.flip_edit_style();
            }
            // `close_viewer_file` は `popup` のビューアを閉じるため、退避させたビューアを戻してから閉じる。
            MenuItem::ViewerCloseDiscard => {
                self.restore_viewer();
                self.close_viewer_file();
            }
            // 切り替えの一覧は別のポップアップで開くため、先にビューアを戻さない。一覧を閉じるとビューアへ戻る。
            MenuItem::TogglesMenu => self.start_toggles(),
            _ => return false,
        }
        true
    }

    /// git と svn・配色・言語・背景色などの設定の項目を実行する。実行した場合に true を返す。
    fn setting_menu_item(&mut self, item: MenuItem) -> bool {
        match item {
            MenuItem::GitStage => self.git_stage(),
            MenuItem::GitUnstage => self.git_unstage(),
            MenuItem::GitDiscard => self.git_discard_prompt(),
            MenuItem::GitHistory => self.start_git_log(),
            MenuItem::GitDiff => self.git_diff_file(),
            MenuItem::GitCommit => self.start_commit(),
            MenuItem::SvnAdd => self.git_stage(),
            MenuItem::SvnRevert => self.git_discard_prompt(),
            MenuItem::SvnResolve => self.svn_resolve(),
            MenuItem::SvnDiff => self.git_diff_file(),
            MenuItem::SvnLog => self.start_git_log(),
            MenuItem::SvnUpdate => self.svn_update(),
            MenuItem::SvnCommit => self.svn_commit_prompt(),
            MenuItem::ThemePick => self.start_theme_picker(),
            MenuItem::ThemePickPane => {
                let side = matches!(self.focused, FocusedPane::Right) as usize;
                self.start_pane_theme_picker(side);
            }
            MenuItem::Lang => {
                // 画面の言語を切り替える。文言は描くたびに `self.lang` を読むため、次のフレームから切り替わる。
                self.lang = self.lang.toggled();
                // メニューと説明書の言語も合わせる。init.lua で言語を決めてある場合は変えない。
                if !self.menu_lang_pinned {
                    self.menu_lang = self.lang;
                }
                self.message = Some(match self.lang {
                    Lang::En => "language: English".into(),
                    Lang::Ja => "言語: 日本語".into(),
                });
            }
            MenuItem::HiddenToggle => self.toggle_hidden(),
            MenuItem::Background => {
                let pane = self.focused;
                let current = match pane {
                    FocusedPane::Shell => self.shell.active_pane_bg(),
                    _ => Self::bg_slot(pane).and_then(|s| self.pane_bg[s]),
                };
                let cur = current
                    .and_then(|c| pane_bg_presets().iter().position(|(_, p)| *p == Some(c)))
                    .unwrap_or(0);
                self.open_popup(Popup::ColorPicker { pane, cursor: cur });
            }
            _ => return false,
        }
        true
    }

    /// ファイルの操作・AI・調べる・書庫などの残りの項目を実行する。
    fn file_menu_item(&mut self, item: MenuItem) -> Result<()> {
        match item {
            MenuItem::OpenDefault => self.open_externally(),
            MenuItem::OpenWithOs => self.open_with_os(),
            MenuItem::OfficeOpen => self.open_in_office(),
            MenuItem::OfficeLink => self.write_office_link(),
            MenuItem::RevealInOs => self.reveal_in_os(),
            MenuItem::PropertiesOs => self.properties_os(),
            MenuItem::CopyPathText => self.copy_paths_to_clipboard(),
            MenuItem::CopyFileRef => self.copy_file_refs_to_clipboard(),
            // ビューアのメニューの「コピー」は選択した文字を、ペインのメニューではファイルをコピーする。
            MenuItem::Copy if self.viewer_return.is_some() => {
                self.restore_viewer();
                self.copy_viewer_selection();
            }
            MenuItem::Copy => self.clip_targets(ClipOp::Copy),
            MenuItem::Cut => self.clip_targets(ClipOp::Cut),
            // シェルの「貼り付け」は、シェルで動いているプログラムへクリップボードの文字を送る。
            MenuItem::Paste if self.focused == FocusedPane::Shell => self.paste_text_to_shell(),
            MenuItem::Paste => return self.paste_clip(),
            MenuItem::PasteHere => return self.paste_clip(),
            MenuItem::CommandInput => self.enter_command_mode(),
            MenuItem::CopyToOther => self.start_transfer(PendingOp::Copy),
            MenuItem::MoveToOther => self.start_transfer(PendingOp::Move),
            MenuItem::CopyToPath => self.start_dest_picker(PendingOp::Copy),
            MenuItem::Rename => self.start_rename(),
            MenuItem::Delete => self.start_delete(),
            MenuItem::Manual => self.open_manual(),
            MenuItem::Ssh => self.start_ssh(),
            MenuItem::ScpUpload => self.start_scp(ScpDir::Upload),
            MenuItem::ScpDownload => self.start_scp(ScpDir::Download),
            MenuItem::AiChat => self.open_ai_chat(),
            MenuItem::AiShellCmd => self.start_ai_shell_prompt(),
            MenuItem::AiExplainError => self.explain_shell_error(),
            MenuItem::AiCommit => self.start_ai_commit_message(),
            MenuItem::AiTriageLog => self.triage_log(),
            MenuItem::RemotePane => self.start_scp(ScpDir::BrowsePane),
            MenuItem::DiskUsage => self.start_du_here(),
            MenuItem::BulkRename => self.start_bulk_rename(),
            MenuItem::EditorRename => self.start_editor_rename(),
            MenuItem::Snippets => self.start_snippets(),
            MenuItem::Macros => self.start_macros(),
            MenuItem::EditTab => self.edit_in_new_tab(None),
            MenuItem::Shortcuts => self.start_shortcuts(),
            MenuItem::Quit => self.start_quit_confirm(),
            MenuItem::Attributes => self.show_attributes(),
            MenuItem::Hash => self.start_hash(cian_core::attrs::HashKind::Sha256),
            MenuItem::Compare => self.open_diff(),
            MenuItem::FindDupes => self.start_dupes(),
            MenuItem::Count => self.start_count(),
            MenuItem::Extract => self.extract_selected(),
            MenuItem::CompressZip => self.prompt_compress(CompressKind::Zip),
            MenuItem::CompressZipEnc => self.prompt_compress(CompressKind::ZipEnc),
            MenuItem::CompressTarGz => self.prompt_compress(CompressKind::TarGz),
            // 下の項目は `run_menu_item` が先に処理する。`_` にしないのは、項目を足したときの書き忘れを
            // コンパイラに検知させるためである。
            MenuItem::Background | MenuItem::ThemePick | MenuItem::ThemePickPane
            | MenuItem::OsMenu | MenuItem::HiddenToggle | MenuItem::StartLog | MenuItem::StopLog
            | MenuItem::Encoding | MenuItem::Lang | MenuItem::RevealInPane | MenuItem::AiWriting
            | MenuItem::AiCommandHelp | MenuItem::AiCodeFix | MenuItem::ViewerSummary
            | MenuItem::ViewerBlame | MenuItem::ViewerEncoding | MenuItem::ViewerMermaid
            | MenuItem::ViewerLineMenu | MenuItem::ViewerSort | MenuItem::ViewerRsort
            | MenuItem::ViewerUniq | MenuItem::ViewerSubstitute | MenuItem::ViewerHan
            | MenuItem::ViewerZen | MenuItem::ViewerExpand | MenuItem::ViewerUnexpand
            | MenuItem::ViewerReindent | MenuItem::ViewerLf | MenuItem::ViewerCrlf
            | MenuItem::ViewerEdit | MenuItem::ViewerSave | MenuItem::ViewerEditStyle
            | MenuItem::TogglesMenu | MenuItem::ViewerCloseDiscard | MenuItem::GitMenu
            | MenuItem::GitStage | MenuItem::GitUnstage | MenuItem::GitDiscard
            | MenuItem::GitHistory | MenuItem::GitDiff | MenuItem::GitCommit | MenuItem::SvnMenu
            | MenuItem::SvnAdd | MenuItem::SvnRevert | MenuItem::SvnResolve | MenuItem::SvnDiff
            | MenuItem::SvnLog | MenuItem::SvnUpdate | MenuItem::SvnCommit
            | MenuItem::CompressMenu | MenuItem::AiMenu | MenuItem::SendMenu
            | MenuItem::WindowMenu | MenuItem::FileMenu | MenuItem::ArchiveMenu
            | MenuItem::InspectMenu | MenuItem::ViewMenu | MenuItem::SessionMenu
            | MenuItem::ShellSplitLR | MenuItem::ShellSplitTB | MenuItem::ShellNewTab
            | MenuItem::ShellCloseSplit | MenuItem::ShellCloseTab | MenuItem::ShellZoom
            | MenuItem::SyncStart | MenuItem::SyncStop | MenuItem::SyncMember | MenuItem::Back => {}
        }
        Ok(())
    }
}
