//! 書庫の展開・隠しファイル・属性・ハッシュ・ミラーを扱う。

use super::*;

impl App {
    /// Pull members out of the open archive into the opposite pane.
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

    /// `:unzip` / `:extract` (and the right-click menu): extract the archive
    /// under the cursor into a fresh sub-folder of the active pane, named after
    /// the archive. Works for zip and tar/tar.gz.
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

    /// Extract `members` (empty = all) of `archive` into `dest`, asking for a
    /// password first when the zip is encrypted.
    pub(crate) fn start_extract(&mut self, archive: PathBuf, members: Vec<String>, dest: PathBuf) {
        self.start_extract_stripped(archive, members, dest, String::new());
    }

    /// Like [`Self::start_extract`], with a member-path prefix stripped on
    /// write — the copy-out path for browsing inside an archive, where "copy
    /// c/ to the other pane" must not rebuild the archive's whole tree.
    pub(crate) fn start_extract_stripped(
        &mut self,
        archive: PathBuf,
        members: Vec<String>,
        dest: PathBuf,
        strip: String,
    ) {
        if cian_core::archive::zip_needs_password(&archive) {
            self.open_popup(text_input(
                "encrypted zip",
                "password:",
                String::new(),
                InputKind::ExtractPassword { archive, members, dest, strip },
            ));
        } else {
            self.run_extract(archive, members, dest, None, strip);
        }
    }

    /// Kick off the extraction on a worker (after any password was collected).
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

    // ------- Hidden files, attributes, checksums -------
    pub(crate) fn toggle_hidden(&mut self) {
        let Some(p) = self.active_pane_mut() else { return };
        let show = !p.show_hidden;
        p.set_show_hidden(show);
        self.message = Some(
            tr(
                self.lang,
                if show { "showing dotfiles" } else { "hiding dotfiles" },
                if show { "隠しファイルを表示します" } else { "隠しファイルを表示しません" },
            )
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

    /// Build the Attributes listing (permissions, size, owner) for `paths`,
    /// capped at `limit` rows. Shared by the Attributes menu/`:attr` and `:ls`.
    pub(crate) fn attributes_lines(&self, paths: &[PathBuf], limit: usize) -> Vec<String> {
        let ja = self.lang == Lang::Ja;
        let mut lines = Vec::new();
        for path in paths.iter().take(limit) {
            let name = path.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
            match cian_core::attrs::read_attrs(path) {
                Ok(a) => {
                    // A folder is labelled as such; a file shows its byte size,
                    // right-aligned so the sizes form a readable column.
                    let size = if a.is_dir {
                        format!("{:>10}", tr(self.lang, "<dir>", "<ディレクトリ>"))
                    } else {
                        format!("{:>10}", cian_core::human_size(a.size.unwrap_or(0)))
                    };
                    let owner = a.owner.as_ref().map(|o| format!("  owner {}", o)).unwrap_or_default();
                    // What the thing *is*, next to what may be done to it.
                    // `:file` used to answer this on its own, one letter away
                    // from `:files` and doing something else entirely; folded
                    // in here, one command answers "tell me about this".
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

    /// Checksum the selection on a worker thread — the files worth hashing are
    /// the big ones, which is exactly when doing it inline would freeze.
    pub(crate) fn start_hash(&mut self, kind: cian_core::attrs::HashKind) {
        let paths: Vec<PathBuf> = self
            .active_pane()
            .map(|p| p.target_paths())
            .unwrap_or_default()
            .into_iter()
            .collect();
        // **選んだものが通常ファイルでないなら、そう言う。** 通知なしに
        // 落として「ファイルが選択されていません」と言うと、選んだ
        // 利用者には何が起きたのかが分からない。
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
                // **バイトでも言う。** 大きな1ファイルのチェックサムは、
                // ファイルの数では1件のまま終わりまで動かない。進捗バーは
                // バイトから割合を出すので（`render.rs`）、0% のまま数十秒
                // 止まって見えていた。SFTP の転送と同じ形である。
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
                        // Carried on the report so the result survives to be
                        // shown; there is no other channel back.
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
        // Every path is attempted, and both halves are reported. It used to
        // stop at the first failure and say only "chmod failed" — discarding
        // the count of what it had already changed, so a partial application
        // read as "nothing happened" and the files it *had* touched went
        // unmentioned.
        let (ok, err) = self.apply_to_each(&paths, |p| cian_core::attrs::set_mode(p, arg));
        self.reload_both();
        self.message = Some(self.each_report(&format!("chmod {arg}"), ok, paths.len(), err));
    }

    /// Run `f` over every path, counting what worked and keeping the first
    /// complaint. Nothing stops early: a sweep that gives up halfway leaves the
    /// selection in two states and tells you about neither.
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

    /// What a sweep over several files did, in one line: how many took, how
    /// many did not, and why the first one did not.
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
                    format!("{what}: {n} 件すべて失敗 — {e}")
                } else {
                    format!("{what}: all {n} failed — {e}")
                }
            }
            (n, Some(e)) => {
                if ja {
                    format!("{what}: {ok} 件成功、{n} 件失敗 — {e}")
                } else {
                    format!("{what} on {ok} item(s) — {n} failed: {e}")
                }
            }
            (n, None) => {
                if ja {
                    format!("{what}: {ok} 件成功、{n} 件失敗")
                } else {
                    format!("{what} on {ok} item(s) — {n} failed")
                }
            }
        }
    }

    /// Where the active pane is standing, when `:mirror` is on and the
    /// question makes sense (a local directory, not a server or an archive).
    pub(crate) fn mirror_anchor(&mut self) -> Option<PathBuf> {
        if !self.mirror {
            return None;
        }
        let pane = self.active_pane()?;
        (!pane.is_synthetic_view()).then(|| pane.cwd.clone())
    }

    /// Make the other pane take the same step this one just took.
    ///
    /// **The same *step*, not the same place.** Into `2026/` on one side takes
    /// the other into its own `2026/`; up one takes both up one. A jump that
    /// is not a step from where the pane was — `:cd /var/log` — has no "same
    /// move" to make, and says so rather than dragging the other side to an
    /// unrelated place.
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
        // A server or an archive on the other side is not a local directory,
        // so there is nothing to join a path onto.
        if self.side_pane(other).is_synthetic_view() {
            self.message = Some(
                tr(
                    self.lang,
                    "mirror: the other pane is not on this disk",
                    "ミラー: 反対のペインはこのディスクではありません",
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
 // **Said, not skipped** (his call). A mirror that
            // quietly stops following looks exactly like one that broke.
            cian_core::ops::MirrorStep::Missing(target) => {
                self.message = Some(if self.lang == crate::theme::Lang::Ja {
                    format!("ミラー: ありません {}", target.display())
                } else {
                    format!("mirror: no {}", target.display())
                });
            }
            cian_core::ops::MirrorStep::NotAStep => {
                self.message = Some(
                    tr(
                        self.lang,
                        "mirror: that was a jump, not a step. the other pane stayed",
                        "ミラー: これは同じ動きにできない移動です。反対のペインはそのままです",
                    )
                    .into(),
                );
            }
        }
    }

    /// `:mirror` — turn the other pane's following on or off.
    pub(crate) fn toggle_mirror(&mut self) {
        self.mirror = !self.mirror;
        self.message = Some(if self.mirror {
            tr(self.lang, "mirror on. the other pane makes the same move", "ミラー オン。反対のペインが同じ動きをします").into()
        } else {
            tr(self.lang, "mirror off", "ミラー オフ").into()
        });
    }

    /// `:readonly` with no argument, the way `:hidden` takes none.
    ///
    /// **What it flips is the first target's state**, applied to everything
    /// selected: a mixed selection ends up uniform, which is the only answer
    /// that leaves the screen agreeing with itself. `:readonly on` / `off`
    /// are still there for when the answer has to be certain.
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
        // It threw every error away and always reported success — so a run
        // where nothing at all could be changed said "on 0 item(s)", which is
        // true and reads as though it worked.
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
