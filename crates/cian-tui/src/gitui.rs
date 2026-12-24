//! git と svn の操作を画面から行う。ペインごとの状態の取得とキャッシュ・ステージ・変更の取り消し・履歴を扱う。
//! コマンドの実行は `cian_core::git` と `cian_core::svn` が行う。
use super::*;

impl App {
    /// ペインのフォルダが変わった場合だけ、git か svn の状態と空き容量を取り直す。
    /// 描画のたびに呼ばれるため、同じフォルダを見ている間はコマンドを実行しない。
    pub(crate) fn ensure_git(&mut self) {
        for (idx, tabs) in [&self.left, &self.right].into_iter().enumerate() {
            let cwd = tabs.active_ref().cwd.clone();
            let stale = self.git[idx].as_ref().map(|g| g.cwd != cwd).unwrap_or(true);
            if stale {
                // git を先に調べ、git でなければ svn を調べる。
                let (kind, status) = if let Some(s) = cian_core::git::status(&cwd) {
                    (Some(Vcs::Git), Some(s))
                } else if let Some(s) = cian_core::svn::status(&cwd) {
                    (Some(Vcs::Svn), Some(s))
                } else {
                    (None, None)
                };
                self.git[idx] = Some(GitState { cwd: cwd.clone(), kind, status });
            }
            // 空き容量も、フォルダが変わった場合だけ取り直す。
            let disk_stale = self.disk[idx].as_ref().map(|(d, _)| *d != cwd).unwrap_or(true);
            if disk_stale {
                self.disk[idx] = Some((cwd.clone(), cian_core::disk::usage(&cwd)));
            }
        }
    }

    /// ファイルのペインの空き容量のキャッシュを返す。取得できなかった場合は `None` を返す。
    pub(crate) fn disk_for(&self, pane: FocusedPane) -> Option<cian_core::disk::Usage> {
        let idx = match pane {
            FocusedPane::Left => 0,
            FocusedPane::Right => 1,
            FocusedPane::Shell => return None,
        };
        self.disk[idx].as_ref().and_then(|(_, u)| *u)
    }

    /// アクティブなペインのフォルダが git と svn のどちらの管理下かを返す。どちらでもなければ `None` を返す。
    pub(crate) fn vcs_kind(&self) -> Option<Vcs> {
        let idx = match self.focused {
            FocusedPane::Left => 0,
            FocusedPane::Right => 1,
            FocusedPane::Shell => return None,
        };
        self.git[idx].as_ref().and_then(|g| g.kind)
    }

    /// アクティブなペインのフォルダと、git か svn かの種類を返す。
    /// 操作の直後はキャッシュが空のため、直接コマンドで調べる。
    pub(crate) fn vcs_dir(&self) -> Option<(PathBuf, Vcs)> {
        if !matches!(self.focused, FocusedPane::Left | FocusedPane::Right) {
            return None;
        }
        let cwd = self.active_pane()?.cwd.clone();
        if let Some(kind) = self.vcs_kind() {
            return Some((cwd, kind));
        }
        if cian_core::git::status(&cwd).is_some() {
            Some((cwd, Vcs::Git))
        } else if cian_core::svn::is_working_copy(&cwd) {
            Some((cwd, Vcs::Svn))
        } else {
            None
        }
    }

    /// git の状態のキャッシュを消し、次の描画で取り直させる。作業ツリーが変わる操作の後に呼ぶ。
    pub(crate) fn invalidate_git(&mut self) {
        self.git = [None, None];
        // コピー・移動・削除・展開では空き容量も変わるため、空き容量のキャッシュも消す。
        self.disk = [None, None];
    }

    /// git の操作の対象を返す。マークしたファイル、無ければカーソルの項目を返す（`..` は含めない）。
    pub(crate) fn git_targets(&self) -> Vec<PathBuf> {
        self.target_paths()
    }

    /// 選択した項目を追加する。git では `git add`、svn では `svn add` を実行する。
    pub(crate) fn git_stage(&mut self) {
        let Some((dir, kind)) = self.vcs_dir() else {
            self.message = Some(tr(self.lang, "not a version-controlled directory", "バージョン管理下のディレクトリではありません").into());
            return;
        };
        let paths = self.git_targets();
        if paths.is_empty() {
            self.message = Some(tr(self.lang, "nothing selected", "選択されていません").into());
            return;
        }
        let (res, verb) = match kind {
            Vcs::Git => (cian_core::git::stage(&dir, &paths), "git add"),
            Vcs::Svn => (cian_core::svn::add(&dir, &paths), "svn add"),
        };
        match res {
            Ok(()) => {
                self.message = Some(if self.lang == Lang::Ja {
                    format!("● {} 件を追加しました", paths.len())
                } else {
                    format!("● added {} path(s)", paths.len())
                });
                self.invalidate_git();
                self.reload_active();
            }
            Err(e) => self.message = Some(format!("{}: {}", verb, e)),
        }
    }

    /// 選択した項目のステージを `git reset HEAD` で取り消す。svn にはステージが無いため、git だけで使える。
    pub(crate) fn git_unstage(&mut self) {
        let Some((dir, kind)) = self.vcs_dir() else {
            self.message = Some(tr(self.lang, "not a version-controlled directory", "バージョン管理下のディレクトリではありません").into());
            return;
        };
        if kind != Vcs::Git {
            self.message = Some(tr(self.lang, "svn has no staging area to unstage", "svn にはステージング領域がありません").into());
            return;
        }
        let paths = self.git_targets();
        if paths.is_empty() {
            self.message = Some(tr(self.lang, "nothing selected", "選択されていません").into());
            return;
        }
        match cian_core::git::unstage(&dir, &paths) {
            Ok(()) => {
                self.message = Some(if self.lang == Lang::Ja {
                    format!("{} 件を取り消しました", paths.len())
                } else {
                    format!("unstaged {} path(s)", paths.len())
                });
                self.invalidate_git();
                self.reload_active();
            }
            Err(e) => self.message = Some(if self.lang == Lang::Ja {
                format!("git reset に失敗しました: {}", e)
            } else {
                format!("git reset: {}", e)
            }),
        }
    }

    /// 選択した項目の変更を取り消すかを確認するダイアログを開く。
    pub(crate) fn git_discard_prompt(&mut self) {
        let Some((dir, _kind)) = self.vcs_dir() else {
            self.message = Some(tr(self.lang, "not a version-controlled directory", "バージョン管理下のディレクトリではありません").into());
            return;
        };
        let paths = self.git_targets();
        if paths.is_empty() {
            self.message = Some(tr(self.lang, "nothing selected", "選択されていません").into());
            return;
        }
        self.open_popup(Popup::ConfirmDiscard { targets: paths, dir });
    }

    /// 確認の後に、選択した項目の変更を取り消す。git では `git checkout --`、svn では `svn revert` を実行する。
    pub(crate) fn git_discard(&mut self) {
        let popup = std::mem::replace(&mut self.popup, Popup::None);
        let Popup::ConfirmDiscard { targets, dir } = popup else { return };
        let kind = self.vcs_kind().unwrap_or(Vcs::Git);
        let (res, verb) = match kind {
            Vcs::Git => (cian_core::git::discard(&dir, &targets), "git checkout"),
            Vcs::Svn => (cian_core::svn::revert(&dir, &targets), "svn revert"),
        };
        match res {
            Ok(()) => {
                self.message = Some(if self.lang == crate::theme::Lang::Ja {
            format!("{} 件の変更を取り消しました", targets.len())
        } else {
            format!("reverted changes to {} path(s)", targets.len())
        });
                self.invalidate_git();
                self.reload_active();
            }
            Err(e) => self.message = Some(format!("{}: {}", verb, e)),
        }
    }

    /// git のコミットのメッセージを入力する画面を開く。空の状態で始まり、Esc で編集を終え、Enter でコミットする。
    /// `:aicommit` と違い AI の下書きを使わないため、AI の接続先に届かない環境でもコミットできる。
    pub(crate) fn start_commit(&mut self) {
        let Some(dir) = self.cwd() else { return };
        let Some(diff) = cian_core::git::staged_diff(&dir) else {
            self.message = Some(tr(self.lang, "not a git repository", "git リポジトリではありません").into());
            return;
        };
        if diff.trim().is_empty() {
            self.message = Some(tr(self.lang, "nothing staged. `git add` first (or stage from the pane)", "ステージされていません。先に `git add`（ペインからでも可）").into());
            return;
        }
        let stat = cian_core::git::staged_stat(&dir).unwrap_or_default();
        self.open_popup(Popup::CommitMessage {
            buffer: String::new(),
            stat,
            dir,
            editing: true,
            drafted: false,
        });
    }

    /// `:commit` の処理。フォルダが git か svn かを調べ、種類に合う入力の画面を開く。
    /// svn のコミットはすぐサーバーに届いて取り消せないため、送り先の違いは入力の画面に書く。
    pub(crate) fn commit_prompt(&mut self) {
        match self.vcs_dir() {
            Some((_, Vcs::Svn)) => self.svn_commit_prompt(),
            Some((_, Vcs::Git)) => self.start_commit(),
            None => {
                self.message = Some(
                    tr(
                        self.lang,
                        "not a version-controlled directory",
                        "バージョン管理下のディレクトリではありません",
                    )
                    .into(),
                )
            }
        }
    }

    /// 選択した項目の競合を `svn resolve --accept working` で解決済みにする。svn だけで使える。
    pub(crate) fn svn_resolve(&mut self) {
        let Some((dir, kind)) = self.vcs_dir() else {
            self.message = Some(tr(self.lang, "not a version-controlled directory", "バージョン管理下のディレクトリではありません").into());
            return;
        };
        if kind != Vcs::Svn {
            self.message = Some(tr(self.lang, "resolve is svn-only", "resolve は svn 専用です").into());
            return;
        }
        let paths = self.git_targets();
        if paths.is_empty() {
            self.message = Some(tr(self.lang, "nothing selected", "選択されていません").into());
            return;
        }
        match cian_core::svn::resolve(&dir, &paths) {
            Ok(()) => {
                self.message = Some(if self.lang == crate::theme::Lang::Ja {
            format!("{} 件を解決しました", paths.len())
        } else {
            format!("resolved {} path(s)", paths.len())
        });
                self.invalidate_git();
                self.reload_active();
            }
            Err(e) => self.message = Some(if self.lang == Lang::Ja {
                format!("svn resolve に失敗しました: {}", e)
            } else {
                format!("svn resolve: {}", e)
            }),
        }
    }

    /// 作業コピーを `svn update` で更新する。svn だけで使え、サーバーと通信する。
    pub(crate) fn svn_update(&mut self) {
        let Some((dir, kind)) = self.vcs_dir() else {
            self.message = Some(tr(self.lang, "not a version-controlled directory", "バージョン管理下のディレクトリではありません").into());
            return;
        };
        if kind != Vcs::Svn {
            // git に `:update` は無い。同じ操作の `git pull` は merge を伴い、cian は merge を扱わないためである。
            // 「svn 専用です」とだけ表示すると、git で使えない理由が利用者に伝わらない。
            self.message = Some(
                tr(
                    self.lang,
                    "update is svn's. the git version is a pull, which merges, and that stays in your own git",
                    "update は svn 専用です。git で同じ操作をする pull は、merge を伴うため cian では使えません",
                )
                .into(),
            );
            return;
        }
        match cian_core::svn::update(&dir) {
            Ok(()) => {
                self.message = Some(tr(self.lang, "● svn update complete", "● svn update が完了しました").into());
                self.invalidate_git();
                self.reload_active();
            }
            Err(e) => self.message = Some(if self.lang == Lang::Ja {
                format!("svn update に失敗しました: {}", e)
            } else {
                format!("svn update: {}", e)
            }),
        }
    }

    /// コミットのメッセージを入力する欄を開く。確定すると `svn commit` を実行する。svn だけで使える。
    pub(crate) fn svn_commit_prompt(&mut self) {
        let Some((_dir, kind)) = self.vcs_dir() else {
            self.message = Some(tr(self.lang, "not a version-controlled directory", "バージョン管理下のディレクトリではありません").into());
            return;
        };
        if kind != Vcs::Svn {
            self.message = Some(tr(self.lang, "commit is svn-only here", "ここでのコミットは svn 専用です").into());
            return;
        }
        let paths = self.git_targets();
        if paths.is_empty() {
            self.message = Some(tr(self.lang, "nothing selected to commit", "コミットする対象が選択されていません").into());
            return;
        }
        // 入力の欄に送り先を書く。`:commit` は git と svn で同じ名前のため、書かないと利用者がサーバーへの送信に気づかずに確定する。
        self.open_popup(text_input(
            tr(self.lang, "svn commit", "svn のコミット"),
            if self.lang == crate::theme::Lang::Ja {
                "メッセージ（コミットするとサーバに届きます）:"
            } else {
                "message (committing sends it to the server):"
            },
            String::new(),
            InputKind::SvnCommit { paths },
        ));
    }

    /// 指定したパスを `svn commit -m <message>` でコミットする。入力の欄を確定したときに呼ばれる。
    pub(crate) fn svn_commit(&mut self, paths: &[PathBuf], message: &str) {
        let Some((dir, _kind)) = self.vcs_dir() else { return };
        if paths.is_empty() {
            self.message = Some(tr(self.lang, "nothing selected to commit", "コミットする対象が選択されていません").into());
            return;
        }
        match cian_core::svn::commit(&dir, paths, message) {
            Ok(()) => {
                self.message = Some(if self.lang == Lang::Ja {
                    format!("● {} 件をコミットしました", paths.len())
                } else {
                    format!("● committed {} path(s)", paths.len())
                });
                self.invalidate_git();
                self.reload_active();
            }
            Err(e) => self.message = Some(if self.lang == Lang::Ja {
                format!("svn commit に失敗しました: {}", e)
            } else {
                format!("svn commit: {}", e)
            }),
        }
    }

    /// ファイルのペインの git か svn の状態を返す。管理下でなければ `None` を返す。
    pub(crate) fn git_for(&self, pane: FocusedPane) -> Option<&cian_core::git::RepoStatus> {
        let idx = match pane {
            FocusedPane::Left => 0,
            FocusedPane::Right => 1,
            FocusedPane::Shell => return None,
        };
        self.git[idx].as_ref().and_then(|g| g.status.as_ref())
    }

    /// 描画の間だけ、ペインの状態を `app` から取り出す。変更の多いフォルダでは、複製すると描画が遅くなる。
    /// 描画の後に [`App::put_git`] で戻す。戻さないと、読み直すまでリポジトリの外のように表示される。
    pub(crate) fn take_git(&mut self, pane: FocusedPane) -> Option<cian_core::git::RepoStatus> {
        let idx = match pane {
            FocusedPane::Left => 0,
            FocusedPane::Right => 1,
            FocusedPane::Shell => return None,
        };
        self.git[idx].as_mut().and_then(|g| g.status.take())
    }

    /// [`App::take_git`] で取り出した状態を戻す。
    pub(crate) fn put_git(&mut self, pane: FocusedPane, status: Option<cian_core::git::RepoStatus>) {
        let Some(status) = status else { return };
        let idx = match pane {
            FocusedPane::Left => 0,
            FocusedPane::Right => 1,
            FocusedPane::Shell => return,
        };
        if let Some(g) = self.git[idx].as_mut() {
            g.status = Some(status);
        }
    }

    /// 参照専用の `text` をビューアに表示する。差分とコミットの表示に使い、元のファイルが無いため編集できない。
    pub(crate) fn open_text_viewer(&mut self, title: &str, text: String) {
        let total = text.len() as u64;
        let view = cian_core::viewer::View::from_text(text, total, false);
        // git が持つ内容の表示であり、保存で上書きするファイルが無いため、path と stamp は空のままにする。
        self.popup = ViewerOpen::new(title.to_string(), view).into_popup();
        self.sync_edit_style();
    }

    /// `:gitdiff` と右クリックの処理。選択したファイルの、HEAD（svn では BASE）からの変更をビューアに出す。
    pub(crate) fn git_diff_file(&mut self) {
        let Some((dir, kind)) = self.vcs_dir() else {
            self.message = Some(tr(self.lang, "not a version-controlled directory", "バージョン管理下のディレクトリではありません").into());
            return;
        };
        let Some(entry) = self.active_pane().and_then(|p| p.selected()).filter(|e| !e.is_parent) else {
            self.message = Some(tr(self.lang, "select a file to diff", "差分を取るファイルを選んでください").into());
            return;
        };
        let (path, name) = (entry.path.clone(), entry.name.clone());
        let (diff, base) = match kind {
            Vcs::Git => (cian_core::git::file_diff(&dir, &path), "HEAD"),
            Vcs::Svn => (cian_core::svn::file_diff(&dir, &path), "BASE"),
        };
        match diff {
            Some(d) if !d.trim().is_empty() => self.open_text_viewer(&format!("diff {} — {}", base, name), d),
            Some(_) => {
                self.message = Some(if self.lang == Lang::Ja {
                    format!("{}: {} との差分はありません", name, base)
                } else {
                    format!("{}: no changes vs {}", name, base)
                })
            }
            None => self.message = Some(tr(self.lang, "diff failed", "差分の取得に失敗しました").into()),
        }
    }

    /// `@`・`:gitlog`・右クリックの処理。コミットの履歴を開く。
    /// カーソルがファイルにあればファイルの履歴を、フォルダにあれば全体の履歴を出す。
    pub(crate) fn start_git_log(&mut self) {
        let Some((dir, kind)) = self.vcs_dir() else {
            self.message = Some(tr(self.lang, "not a version-controlled directory", "バージョン管理下のディレクトリではありません").into());
            return;
        };
        let file = self
            .active_pane()
            .and_then(|p| p.selected())
            .filter(|e| !e.is_parent && !e.is_dir)
            .map(|e| (e.path.clone(), e.name.clone()));
        let path_arg = file.as_ref().map(|(p, _)| p.as_path());
        let commits = match kind {
            Vcs::Git => cian_core::git::log(&dir, path_arg, 300),
            Vcs::Svn => cian_core::svn::log(&dir, path_arg, 300),
        };
        if commits.is_empty() {
            self.message = Some(tr(self.lang, "no commits", "コミットがありません").into());
            return;
        }
        let vcs_name = match kind {
            Vcs::Git => "git",
            Vcs::Svn => "svn",
        };
        let title = match &file {
            Some((_, name)) => format!("{} log — {}", vcs_name, name),
            None => format!("{} log", vcs_name),
        };
        self.open_popup(Popup::GitLog { title, dir, commits, cursor: 0, scroll: 0, vcs: kind });
    }

    /// コミットの差分をビューアに出す。git では `git show`、svn では `svn diff -c` を使う。
    pub(crate) fn git_show_commit(&mut self, hash: &str, dir: &Path, vcs: Vcs) {
        let diff = match vcs {
            Vcs::Git => cian_core::git::show(dir, hash),
            Vcs::Svn => cian_core::svn::show(dir, hash),
        };
        match diff {
            Some(s) => self.open_text_viewer(&format!("commit {}", hash), s),
            None => self.message = Some(tr(self.lang, "show failed", "表示に失敗しました").into()),
        }
    }

    /// ビューアの `B` の処理。行ごとの変更者の欄（blame）の表示を切り替える。
    pub(crate) fn toggle_viewer_blame(&mut self) {
        let path = if let Popup::Viewer { path, blame, .. } = &self.popup {
            if !blame.is_empty() {
                // すでに表示している場合は消す。
                if let Popup::Viewer { blame, .. } = &mut self.popup {
                    blame.clear();
                }
                self.message = Some(tr(self.lang, "blame off", "blame オフ").into());
                return;
            }
            path.clone()
        } else {
            return;
        };
        let Some(dir) = path.parent() else { return };
        // git を先に調べ、無ければ svn を調べる。
        let blame = cian_core::git::blame(dir, &path)
            .filter(|b| !b.is_empty())
            .or_else(|| cian_core::svn::blame(dir, &path).filter(|b| !b.is_empty()));
        match blame {
            Some(b) => {
                if let Popup::Viewer { blame, .. } = &mut self.popup {
                    *blame = b;
                }
                self.message = Some(tr(self.lang, "blame on", "blame オン").into());
            }
            None => self.message = Some(tr(self.lang, "no blame (untracked or not a repo)", "blame できません（未追跡、またはリポジトリの外）").into()),
        }
    }
}
