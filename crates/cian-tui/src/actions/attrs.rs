//! 書庫の展開・隠しファイル・属性・ハッシュ・ミラーを扱う。

use super::*;

impl App {
    /// 開いている書庫の項目を、反対のペインに取り出す。
    pub(crate) fn extract_from_archive(&mut self, all: bool) {
        let Popup::Archive { path, members, cursor, .. } = &self.popup else { return };
        let (path, chosen) = (
            path.clone(),
            if all {
                Vec::new()
            } else {
                match members.get(*cursor) {
                    Some(m) => vec![m.name.clone()],
                    None => return,
                }
            },
        );
        let Some(dest) = self.opposite_pane_cwd() else {
            self.message = Some(tr(self.lang, "no destination pane", "宛先のペインがありません").into());
            return;
        };
        self.popup = Popup::None;
        self.remember_dest(&dest);
        self.start_extract(path, chosen, dest);
    }

    /// カーソルの書庫を、アクティブなペインの新しいフォルダに展開する。フォルダの名前は書庫の名前から作る。
    /// `:unzip`・`:extract`・右クリックメニューが使い、zip と tar / tar.gz を扱う。
    pub(crate) fn extract_selected(&mut self) {
        let Some(p) = self.active_pane() else { return };
        let Some(e) = p.selected().filter(|e| !e.is_parent) else {
            self.message = Some(tr(self.lang, "select an archive to extract", "解凍するアーカイブを選択してください").into());
            return;
        };
        if e.is_dir || !cian_core::archive::is_archive(&e.path) {
            self.message = Some(format!("{}: {}", tr(self.lang, "not an archive", "アーカイブではありません"), e.name));
            return;
        }
        let archive = e.path.clone();
        let dest = cian_core::archive::unique_dir(&p.cwd, &cian_core::archive::archive_stem(&e.name));
        self.start_extract(archive, Vec::new(), dest);
    }

    /// `archive` の `members`（空なら全部）を `dest` に展開する。暗号化された zip では、先にパスワードを訊く。
    pub(crate) fn start_extract(&mut self, archive: PathBuf, members: Vec<String>, dest: PathBuf) {
        self.start_extract_stripped(archive, members, dest, String::new());
    }

    /// [`Self::start_extract`] と同じ展開で、書庫の中のパスの先頭 `strip` を取り除いて書く。
    /// 書庫の中のフォルダをコピーするときに、上の階層まで作らないためである。
    pub(crate) fn start_extract_stripped(
        &mut self,
        archive: PathBuf,
        members: Vec<String>,
        dest: PathBuf,
        strip: String,
    ) {
        if cian_core::archive::zip_needs_password(&archive) {
            self.open_popup(text_input(
                tr(self.lang, "encrypted zip", "暗号化された zip"),
                tr(self.lang, "password:", "パスワード:"),
                String::new(),
                InputKind::ExtractPassword { archive, members, dest, strip },
            ));
        } else {
            self.run_extract(archive, members, dest, None, strip);
        }
    }

    /// 展開を別スレッドで始める。パスワードが要る場合は、訊いた後に呼ぶ。
    pub(crate) fn run_extract(
        &mut self,
        archive: PathBuf,
        members: Vec<String>,
        dest: PathBuf,
        password: Option<String>,
        strip: String,
    ) {
        self.start_op("extracting", move |ctl| {
            let _ = std::fs::create_dir_all(&dest);
            cian_core::archive::extract(&archive, &members, &dest, password.as_deref(), &strip, ctl)
        });
    }

    // 隠しファイル・属性・チェックサムの処理である。
    pub(crate) fn toggle_hidden(&mut self) {
        let Some(p) = self.active_pane_mut() else { return };
        let show = !p.show_hidden;
        p.set_show_hidden(show);
        self.message = Some(
            if show {
                tr(self.lang, "showing dotfiles", "隠しファイルを表示します")
            } else {
                tr(self.lang, "hiding dotfiles", "隠しファイルを表示しません")
            }
            .to_string(),
        );
    }

    pub(crate) fn show_attributes(&mut self) {
        let paths = self.target_paths();
        if paths.is_empty() {
            self.message = Some(tr(self.lang, "nothing selected", "選択されていません").into());
            return;
        }
        self.open_popup(Popup::Notice { lines: self.attributes_lines(&paths, 40) });
    }

    /// `paths` の属性（権限・大きさ・所有者）の一覧を、`limit` 行まで作る。属性のメニュー・`:attr`・`:ls` が使う。
    pub(crate) fn attributes_lines(&self, paths: &[PathBuf], limit: usize) -> Vec<String> {
        let ja = self.lang == Lang::Ja;
        let mut lines = Vec::new();
        for path in paths.iter().take(limit) {
            let name = path.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
            match cian_core::attrs::read_attrs(path) {
                Ok(a) => {
                    // フォルダはフォルダと表示し、ファイルは大きさを右に寄せて列を揃える。
                    let size = if a.is_dir {
                        format!("{:>10}", tr(self.lang, "<dir>", "<ディレクトリ>"))
                    } else {
                        format!("{:>10}", cian_core::human_size(a.size.unwrap_or(0)))
                    };
                    let owner = a.owner.as_ref().map(|o| trf!(self.lang, "  owner {}", "  所有者 {}", o)).unwrap_or_default();
                    // ファイルの種類も並べて表示し、1つのコマンドで権限と中身の種類が分かるようにする。
                    let kind = if a.is_dir {
                        String::new()
                    } else {
                        cian_core::inspect::classify(path)
                            .map(|d| format!("  {d}"))
                            .unwrap_or_default()
                    };
                    lines.push(format!(
                        "{} {}  {}{}{}",
                        fit(&name, 28),
                        a.describe(),
                        size,
                        owner,
                        kind
                    ));
                }
                Err(e) => lines.push(format!("{} {}", fit(&name, 28), e)),
            }
        }
        if paths.len() > limit {
            lines.push(if ja {
                format!("... 他 {} 件", paths.len() - limit)
            } else {
                format!("... and {} more", paths.len() - limit)
            });
        }
        lines.push(String::new());
        lines.push(tr(self.lang,
            "change with  :chmod 644   or  :readonly on|off",
            "変更:  :chmod 644   または  :readonly on|off").to_string());
        lines
    }

    /// 選んだファイルのチェックサムを別スレッドで計算する。大きなファイルでも画面を止めないためである。
    pub(crate) fn start_hash(&mut self, kind: cian_core::attrs::HashKind) {
        let paths: Vec<PathBuf> = self
            .active_pane()
            .map(|p| p.target_paths())
            .unwrap_or_default()
            .into_iter()
            .collect();
        // 通常のファイルでない項目は除き、残りが無ければ除いた理由を表示する。
        // 「選択されていません」と表示すると、選んだ利用者には原因が分からない。
        let (paths, dropped): (Vec<PathBuf>, Vec<PathBuf>) = paths
            .into_iter()
            .partition(|p| cian_core::attrs::special(p).is_none());
        if paths.is_empty() {
            self.message = Some(match dropped.first() {
                Some(p) => special_reason(
                    self.lang,
                    p,
                    cian_core::attrs::special(p).unwrap_or(cian_core::attrs::Special::Other),
                ),
                None => tr(self.lang, "no files selected", "ファイルが選択されていません").into(),
            });
            return;
        }
        self.start_op("hashing", move |ctl| {
            let mut report = OpReport::default();
            let total = paths.len();
            for (i, path) in paths.iter().enumerate() {
                if ctl.cancel.load(Ordering::Relaxed) {
                    break;
                }
                // 進み具合をバイト数でも通知する。件数だけで数えると、大きな1ファイルの計算中は進捗バーが 0% のままになる。
                let cancel = ctl.cancel;
                let shown = path.display().to_string();
                let on = &mut *ctl.on_progress;
                let mut watch = |done: u64, of: u64| {
                    on(&cian_core::progress::Progress {
                        files_done: i,
                        files_total: total,
                        bytes_done: done,
                        bytes_total: of,
                        current: shown.clone(),
                    });
                };
                match cian_core::attrs::hash_file_watching(path, kind, cancel, &mut watch) {
                    Ok(Some(sum)) => {
                        let name = path
                            .file_name()
                            .map(|s| s.to_string_lossy().into_owned())
                            .unwrap_or_default();
                        // 結果は報告のエラーの欄に載せて渡す。別スレッドから画面へ返す経路が、報告のほかに無いためである。
                        report.note_error(format!("{}  {}  {}", kind.label(), sum, name));
                    }
                    Ok(None) => break,
                    Err(e) => report.note_error(format!("{}: {}", path.display(), e)),
                }
            }
            report
        });
    }

    pub(crate) fn set_attr_command(&mut self, arg: &str) {
        let paths = self.target_paths();
        if paths.is_empty() {
            self.message = Some(tr(self.lang, "nothing selected", "選択されていません").into());
            return;
        }
        // 全部の項目に適用し、成功と失敗の両方を表示する。
        // 途中で止めて失敗だけを表示すると、変更済みのファイルがあることが利用者に伝わらない。
        let (ok, err) = self.apply_to_each(&paths, |p| cian_core::attrs::set_mode(p, arg));
        self.reload_both();
        self.message = Some(self.each_report(&format!("chmod {arg}"), ok, paths.len(), err));
    }

    /// 全部のパスに `f` を実行し、成功の数と最初のエラーを返す。
    /// 途中で止めると、変更した項目としていない項目が混ざったまま残る。
    pub(crate) fn apply_to_each<F>(&self, paths: &[PathBuf], mut f: F) -> (usize, Option<String>)
    where
        F: FnMut(&PathBuf) -> anyhow::Result<()>,
    {
        let mut ok = 0;
        let mut err = None;
        for path in paths {
            match f(path) {
                Ok(()) => ok += 1,
                Err(e) => {
                    if err.is_none() {
                        err = Some(format!("{}: {}", path.display(), e));
                    }
                }
            }
        }
        (ok, err)
    }

    /// 複数のファイルへの操作の結果を1行にまとめる。成功の数、失敗の数、最初の失敗の理由を書く。
    pub(crate) fn each_report(&self, what: &str, ok: usize, total: usize, err: Option<String>) -> String {
        let failed = total.saturating_sub(ok);
        let ja = self.lang == crate::theme::Lang::Ja;
        match (failed, err) {
            (0, _) => {
                if ja {
                    format!("{what}: {ok} 件")
                } else {
                    format!("{what} on {ok} item(s)")
                }
            }
            (n, Some(e)) if ok == 0 => {
                if ja {
                    format!("{what}: {n} 件すべて失敗しました: {e}")
                } else {
                    format!("{what}: all {n} failed: {e}")
                }
            }
            (n, Some(e)) => {
                if ja {
                    format!("{what}: {ok} 件成功、{n} 件失敗: {e}")
                } else {
                    format!("{what} on {ok} item(s). {n} failed: {e}")
                }
            }
            (n, None) => {
                if ja {
                    format!("{what}: {ok} 件成功、{n} 件失敗")
                } else {
                    format!("{what} on {ok} item(s). {n} failed")
                }
            }
        }
    }

    /// `:mirror` がオンの場合に、アクティブなペインの場所を返す。サーバー・書庫・検索の一覧の表示中は `None` を返す。
    pub(crate) fn mirror_anchor(&mut self) -> Option<PathBuf> {
        if !self.mirror {
            return None;
        }
        let pane = self.active_pane()?;
        (!pane.is_synthetic_view()).then(|| pane.cwd.clone())
    }

    /// 反対のペインに同じ移動をさせる。同じ場所ではなく、同じ名前のフォルダへ入るか、同じ段だけ上がる。
    /// `:cd /var/log` のように離れた場所へ移った場合は、反対のペインを動かさずに通知する。
    pub(crate) fn mirror_follow(&mut self, was: Option<PathBuf>) {
        let Some(was) = was else { return };
        let Some(now) = self.active_pane().map(|p| p.cwd.clone()) else { return };
        if now == was {
            return;
        }
        let other = match self.focused {
            FocusedPane::Left => FocusedPane::Right,
            FocusedPane::Right => FocusedPane::Left,
            FocusedPane::Shell => return,
        };
        // 反対のペインがサーバー・書庫・検索の一覧の場合は、基準になる手元のディレクトリが無く、移動先を作れない。
        if self.side_pane(other).is_synthetic_view() {
            self.message = Some(
                tr(
                    self.lang,
                    "mirror: the other pane is not showing an ordinary folder",
                    "ミラー: 反対のペインが通常のフォルダの表示ではないため、追随できません",
                )
                .into(),
            );
            return;
        }
        let here = self.side_pane(other).cwd.clone();
        match cian_core::ops::mirror_step(&was, &now, &here) {
            cian_core::ops::MirrorStep::Go(target) => {
                if self.side_pane_mut(other).jump_to(target).is_err() {
                    self.message = Some(
                        tr(self.lang, "mirror: could not follow", "ミラー: 追随できませんでした").into(),
                    );
                }
            }
            // 移動先が無い場合は通知する。通知しないと、ミラーが故障したように見える。
            cian_core::ops::MirrorStep::Missing(target) => {
                self.message = Some(if self.lang == crate::theme::Lang::Ja {
                    format!("ミラー: 反対のペインに移動先がありません: {}", target.display())
                } else {
                    format!("mirror: no {}", target.display())
                });
            }
            cian_core::ops::MirrorStep::NotAStep => {
                self.message = Some(
                    tr(
                        self.lang,
                        "mirror: that was a jump, not a step. the other pane stayed",
                        "ミラー: 離れた場所への移動のため、反対のペインは動かしていません",
                    )
                    .into(),
                );
            }
        }
    }

    /// `:mirror`：反対のペインの追随を切り替える。
    pub(crate) fn toggle_mirror(&mut self) {
        self.mirror = !self.mirror;
        self.message = Some(if self.mirror {
            tr(self.lang, "mirror on. the other pane makes the same move", "ミラー オン。反対のペインが同じ動きをします").into()
        } else {
            tr(self.lang, "mirror off", "ミラー オフ").into()
        });
    }

    /// 引数の無い `:readonly`：読み取り専用を切り替える。
    /// 最初の項目の状態を反転し、選んだ全部の項目を同じ状態に揃える。状態を指定する場合は `on` / `off` を付ける。
    pub(crate) fn toggle_readonly_command(&mut self) {
        let paths = self.target_paths();
        let Some(first) = paths.first() else {
            self.message = Some(tr(self.lang, "nothing selected", "選択されていません").into());
            return;
        };
        let now = match cian_core::attrs::read_attrs(first) {
            Ok(a) => a.readonly,
            Err(e) => {
                self.message = Some(format!("{e}"));
                return;
            }
        };
        self.set_readonly_command(!now);
    }

    pub(crate) fn set_readonly_command(&mut self, on: bool) {
        let paths = self.target_paths();
        if paths.is_empty() {
            self.message = Some(tr(self.lang, "nothing selected", "選択されていません").into());
            return;
        }
        // 失敗した件数と理由も表示する。成功の件数だけでは、1件も変更できなかったことが伝わらない。
        let (ok, err) = self.apply_to_each(&paths, |p| cian_core::attrs::set_readonly(p, on));
        self.reload_both();
        let what = if self.lang == crate::theme::Lang::Ja {
            format!("読み取り専用を{}", if on { "設定" } else { "解除" })
        } else {
            format!("read-only {}", if on { "set" } else { "cleared" })
        };
        self.message = Some(self.each_report(&what, ok, paths.len(), err));
    }
}
