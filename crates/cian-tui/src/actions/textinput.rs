//! 入力欄の確定と、ショートカットの削除の確認を扱う。

use super::*;

impl App {
    pub(crate) fn finish_text_input(&mut self) -> Result<()> {
        let popup = std::mem::replace(&mut self.popup, Popup::None);
        let Popup::TextInput { buffer, kind, .. } = popup else { return Ok(()) };
        let name = buffer.trim().to_string();
        // 空の値は、chmod では初期値のまま、コマンドの手直しでは元のコマンドへ戻る意味を持つ。
        // ほかの欄では、空の値を取り消しとして扱う。
        let empty_means_something = matches!(
            kind,
            InputKind::UploadChmod { .. }
                | InputKind::DownloadChmod { .. }
                | InputKind::AiShellRefine { .. }
        );
        if name.is_empty() && !empty_means_something {
            self.message = Some(tr(self.lang, "cancelled (empty name)", "中止しました（名前が空）").into());
            return Ok(());
        }
        let result = match &kind {
            InputKind::Rename { original } => match ops::rename_in_place(original, &name) {
                Ok(p) => {
                    self.record_undo(UndoAction::Rename { from: original.clone(), to: p.clone() });
                    Ok(trf!(self.lang, "renamed: {}", "リネームしました: {}", p.display()))
                }
                Err(e) => Err(e),
            },
            InputKind::NewFile { parent } => match ops::create_file(parent, &name) {
                Ok(p) => {
                    self.record_undo(UndoAction::Created { path: p.clone() });
                    Ok(trf!(self.lang, "created: {}", "作成しました: {}", p.display()))
                }
                Err(e) => Err(e),
            },
            InputKind::NewDir { parent } => match ops::create_dir(parent, &name) {
                Ok(p) => {
                    self.record_undo(UndoAction::Created { path: p.clone() });
                    Ok(trf!(self.lang, "mkdir: {}", "ディレクトリを作成しました: {}", p.display()))
                }
                Err(e) => Err(e),
            },
            _ => return self.finish_other_input(&kind, name),
        };
        if let Some(t) = self.active_file_tabs_mut() { let _ = t.active_mut().reload(); }
        match result {
            Ok(msg) => self.message = Some(msg),
            Err(e) => self.open_popup(Popup::Notice { lines: crate::util::why(&e) }),
        }
        Ok(())
    }

    /// 改名と作成のほかの入力欄の値を、欄の種類ごとの処理へ渡す。
    fn finish_other_input(&mut self, kind: &InputKind, name: String) -> Result<()> {
        match kind {
            InputKind::JumpPath => return self.finish_jump_path(&name),
            InputKind::RemoteMkdir { .. }
            | InputKind::RemoteTouch { .. }
            | InputKind::RemoteRename { .. }
            | InputKind::ManualSshTarget { .. }
            | InputKind::ManualSshPass { .. }
            | InputKind::UploadChmod { .. }
            | InputKind::DownloadChmod { .. }
            | InputKind::LocalDestPath { .. } => self.finish_remote_input(kind, name),
            InputKind::DiffSaveAs { .. } => self.save_diff_as(kind, &name),
            InputKind::CompressName { .. } => self.finish_compress_name(kind, name),
            InputKind::TransferAs { .. } => self.finish_transfer_as(kind, &name),
            InputKind::ShortcutName { .. } | InputKind::ShortcutTarget { .. } => {
                self.finish_shortcut_input(kind, name)
            }
            _ => self.finish_misc_input(kind, name),
        }
        Ok(())
    }

    /// リモートの作成・改名、SSH の接続先、転送の権限と保存先の入力を処理する。
    fn finish_remote_input(&mut self, kind: &InputKind, name: String) {
        let remote_cwd = |app: &mut App, side| app.side_pane(side).remote_view().map(|(_, p)| p.to_string());
        match kind {
            InputKind::RemoteMkdir { side } => {
                if let Some(cwd) = remote_cwd(self, *side) {
                    self.remote_mut_spawn(*side, crate::ssh::RemoteMut::Mkdir(crate::ssh::join_remote(&cwd, &name)));
                }
            }
            InputKind::RemoteTouch { side } => {
                if let Some(cwd) = remote_cwd(self, *side) {
                    self.remote_mut_spawn(*side, crate::ssh::RemoteMut::Touch(crate::ssh::join_remote(&cwd, &name)));
                }
            }
            InputKind::RemoteRename { side, from } => {
                if let Some(cwd) = remote_cwd(self, *side) {
                    self.remote_mut_spawn(
                        *side,
                        crate::ssh::RemoteMut::Rename { from: from.clone(), to: crate::ssh::join_remote(&cwd, &name) },
                    );
                }
            }
            InputKind::LocalDestPath { files } => {
                if name.trim().is_empty() {
                    self.message = Some(tr(self.lang, "download cancelled", "ダウンロードを中止しました").into());
                    return;
                }
                self.prompt_download_chmod(files.clone(), expand_path(&name));
            }
            InputKind::ManualSshTarget { for_scp } => self.finish_manual_ssh_target(*for_scp, &name),
            InputKind::ManualSshPass { user, host, port, for_scp } => {
                self.manual_ssh_finish(user.clone(), host.clone(), *port, name.clone(), *for_scp);
            }
            InputKind::UploadChmod { remote, idx } => {
                let (mode, err) = parse_chmod(&name, self.lang);
                if let Some(e) = err {
                    // 読めない値は、アップロード全体を止めずに同じファイルについて訊き直す。
                    self.message = Some(e);
                    self.prompt_upload_chmod(remote.clone(), *idx);
                    return;
                }
                self.scp_upload_modes.push(mode);
                self.prompt_upload_chmod(remote.clone(), *idx + 1);
            }
            InputKind::DownloadChmod { files, dir } => {
                let (mode, err) = parse_chmod(&name, self.lang);
                if let Some(e) = err {
                    self.message = Some(e);
                    return;
                }
                self.start_remote_download(files.clone(), dir.clone(), mode);
            }
            _ => {}
        }
    }

    /// `user@host[:port]` を読み、パスワードの入力へ進む。ユーザーを省いた場合は root とする。
    fn finish_manual_ssh_target(&mut self, for_scp: bool, name: &str) {
        let raw = name.trim();
        if raw.is_empty() {
            self.message = Some(tr(self.lang, "cancelled", "中止しました").into());
            self.scp_dir = None;
            return;
        }
        let (user, rest) = match raw.split_once('@') {
            Some((u, r)) => (u.trim().to_string(), r.trim()),
            None => ("root".to_string(), raw),
        };
        let (host, port) = match rest.rsplit_once(':') {
            Some((h, p)) => match p.trim().parse::<u16>() {
                Ok(n) => (h.trim().to_string(), n),
                Err(_) => (rest.to_string(), 22),
            },
            None => (rest.to_string(), 22),
        };
        if host.is_empty() {
            self.message = Some(tr(self.lang, "need a host (user@host)", "ホストが必要です（user@host）").into());
            self.scp_dir = None;
            return;
        }
        self.manual_ssh_password(user, host, port, for_scp);
    }

    /// 比較の結果を、名前の拡張子に合わせて HTML・Markdown・テキストのどれかで保存する。
    fn save_diff_as(&mut self, kind: &InputKind, name: &str) {
        let InputKind::DiffSaveAs { text, html, md } = kind else { return };
        let Some(dir) = self.cwd() else { return };
        let path = dir.join(name);
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .map(|e| e.to_ascii_lowercase())
            .unwrap_or_default();
        let body = match ext.as_str() {
            "html" | "htm" => html,
            "md" | "markdown" => md,
            _ => text,
        };
        match std::fs::write(&path, body) {
            Ok(()) => {
                self.message = Some(if self.lang == crate::theme::Lang::Ja {
                    format!("比較結果を保存しました → {}", path.display())
                } else {
                    format!("saved comparison → {}", path.display())
                });
                self.reload_active();
            }
            Err(e) => {
                self.message = Some(if self.lang == Lang::Ja {
                    format!("保存できません: {}", e)
                } else {
                    format!("save failed: {}", e)
                })
            }
        }
    }

    /// 圧縮の名前に拡張子を補い、zip・tar.gz の作成か、暗号化の zip のパスワードの入力へ進む。
    fn finish_compress_name(&mut self, kind: &InputKind, name: String) {
        let InputKind::CompressName { kind, sources } = kind else { return };
        if name.is_empty() {
            self.message = Some(tr(self.lang, "compress cancelled", "圧縮を中止しました").into());
            return;
        }
        let Some(cwd) = self.cwd() else { return };
        let ext = match kind {
            CompressKind::Zip | CompressKind::ZipEnc => ".zip",
            CompressKind::TarGz => ".tar.gz",
        };
        let mut fname = name;
        let low = fname.to_lowercase();
        let has_ext = match kind {
            CompressKind::TarGz => low.ends_with(".tar.gz") || low.ends_with(".tgz"),
            _ => low.ends_with(".zip"),
        };
        if !has_ext {
            fname.push_str(ext);
        }
        let dest = cwd.join(&fname);
        if dest.exists() {
            self.message = Some(if self.lang == crate::theme::Lang::Ja {
                format!("既に存在します: {}", fname)
            } else {
                format!("already exists: {}", fname)
            });
            return;
        }
        match kind {
            CompressKind::Zip => self.start_zip(dest, sources.clone(), None),
            CompressKind::TarGz => self.start_tar(dest, sources.clone(), true),
            // 暗号化の zip は、パスワードの入力欄が作成を始める。
            CompressKind::ZipEnc => {
                self.open_popup(text_input(
                    tr(self.lang, "zip password", "zip のパスワード"),
                    tr(self.lang, "password (AES-256; open with 7-Zip, not Explorer):", "パスワード（AES-256。エクスプローラーでは開けないため、7-Zip で開きます）:"),
                    String::new(),
                    InputKind::ZipPassword { dest, sources: sources.clone() },
                ));
            }
        }
    }

    /// 名前を付けてコピーか移動をする。
    fn finish_transfer_as(&mut self, kind: &InputKind, name: &str) {
        let InputKind::TransferAs { op, src, dest_dir } = kind else { return };
        let target = dest_dir.join(name);
        let verb = if *op == PendingOp::Move { "mv" } else { "cp" };
        let res = match op {
            PendingOp::Move => std::fs::rename(src, &target).map_err(anyhow::Error::from),
            PendingOp::Copy => cian_core::ops::copy_one(src, dest_dir, Conflict::Overwrite)
                .and_then(|_| {
                    let landed =
                        dest_dir.join(src.file_name().unwrap_or_default());
                    if landed != target {
                        std::fs::rename(&landed, &target)?;
                    }
                    Ok(())
                }),
        };
        match res {
            Ok(_) => {
                self.reload_both();
                self.message = Some(format!("{} → {}", verb, target.display()));
            }
            Err(e) => self.message = Some(format!("{}: {}", verb, e)),
        }
    }

    /// 検索・置換・AI のコマンド・書庫・コミット・一括改名・端末のタブ名などの入力を処理する。
    fn finish_misc_input(&mut self, kind: &InputKind, name: String) {
        match kind {
            InputKind::FindRecursive => self.start_find(&name, cian_core::search::Mode::Name),
            InputKind::GrepRecursive => self.start_find(&name, cian_core::search::Mode::Content),
            InputKind::GrepReplaceWith { paths, pattern } => {
                self.build_grep_replace(paths.clone(), pattern, &name)
            }
            InputKind::AiShellCmd => self.start_ai_shell_cmd(&name),
            InputKind::AiShellRefine { description, rejected } => {
                self.start_ai_shell_refine(description, rejected, &name)
            }
            InputKind::DestPath { op, targets } => {
                let dest = expand_path(&name);
                if !dest.is_dir() {
                    self.message = Some(if self.lang == crate::theme::Lang::Ja {
                        format!("ディレクトリではありません: {}", dest.display())
                    } else {
                        format!("not a directory: {}", dest.display())
                    });
                    return;
                }
                self.popup = crate::transfer_popup(*op, targets.clone(), dest);
            }
            // 空のパスワードは、暗号化をやめる意味である。
            InputKind::ZipPassword { dest, sources } => {
                if name.is_empty() {
                    self.message = Some(tr(self.lang, "zip cancelled", "zip を中止しました").into());
                    return;
                }
                self.start_zip(dest.clone(), sources.clone(), Some(name));
            }
            InputKind::ExtractPassword { archive, members, dest, strip } => {
                if name.is_empty() {
                    self.message = Some(tr(self.lang, "extract cancelled", "展開を中止しました").into());
                    return;
                }
                self.run_extract(archive.clone(), members.clone(), dest.clone(), Some(name), strip.clone());
            }
            InputKind::RenameZipMember { archive, sub, from, is_dir } => {
                self.finish_zip_rename(archive.clone(), sub.clone(), from.clone(), *is_dir, name);
            }
            InputKind::SvnCommit { paths } => {
                if name.is_empty() {
                    self.message = Some(tr(self.lang, "commit cancelled (empty message)", "コミットを中止しました（メッセージが空）").into());
                    return;
                }
                self.svn_commit(&paths.clone(), &name);
            }
            InputKind::BulkRenamePattern { targets } => {
                if name.trim().is_empty() {
                    self.message = Some(tr(self.lang, "rename cancelled", "リネームを中止しました").into());
                    return;
                }
                self.build_bulk_rename(&targets.clone(), &name);
            }
            InputKind::ShellName => self.finish_shell_name(name),
            InputKind::LogDir => self.start_session_log(&name),
            InputKind::Rename { .. } | InputKind::NewFile { .. } | InputKind::NewDir { .. }
            | InputKind::ShortcutName { .. } | InputKind::ShortcutTarget { .. }
            | InputKind::JumpPath | InputKind::TransferAs { .. } | InputKind::DiffSaveAs { .. }
            | InputKind::CompressName { .. } | InputKind::LocalDestPath { .. }
            | InputKind::UploadChmod { .. } | InputKind::DownloadChmod { .. }
            | InputKind::ManualSshTarget { .. } | InputKind::ManualSshPass { .. }
            | InputKind::RemoteMkdir { .. } | InputKind::RemoteTouch { .. }
            | InputKind::RemoteRename { .. } => {}
        }
    }

    /// 端末のタブに名前を付ける。空の名前はタブを番号の表示に戻す。名前は24字までである。
    fn finish_shell_name(&mut self, name: String) {
        let name = name.trim().to_string();
        if name.chars().count() > 24 {
            self.message = Some(tr(self.lang,
                "a tab label is a short one", "名前は 24 文字までです").into());
            return;
        }
        let said = name.clone();
        self.shell.rename_active(name);
        self.message = Some(if said.is_empty() {
            tr(self.lang, "the tab shows its number again", "タブの表示を番号に戻しました").into()
        } else {
            said
        });
    }

    /// ショートカットの名前と対象の入力を処理する。グループは名前だけで保存し、項目は対象の入力へ進む。
    fn finish_shortcut_input(&mut self, kind: &InputKind, name: String) {
        match kind {
            InputKind::ShortcutName { path, edit_idx, group: true } => {
                let p = path.clone();
                if let Some(lvl) = sc_level_mut(&mut self.shortcuts.entries, &p) {
                    match edit_idx {
                        Some(i) if *i < lvl.len() => lvl[*i].name = name,
                        _ => lvl.push(Shortcut::group(name)),
                    }
                }
                let cursor = edit_idx.unwrap_or(sc_level(&self.shortcuts.entries, &p).len().saturating_sub(1));
                self.save_shortcuts(p, cursor, "");
            }
            InputKind::ShortcutName { path, edit_idx, .. } => {
                // 新しい項目の対象は、履歴で選んだ場所か、カーソルの下の項目を初期値にする。
                let here = self
                    .pending_shortcut_target
                    .take()
                    .or_else(|| {
                        self.active_pane()
                            .and_then(|p| p.selected().map(|e| e.path.display().to_string()))
                    })
                    .unwrap_or_default();
                let prev_target = edit_idx
                    .and_then(|i| sc_level(&self.shortcuts.entries, path).get(i).map(|s| s.target_str().to_string()))
                    .filter(|t| !t.is_empty())
                    .unwrap_or(here);
                self.open_popup(text_input(
                    tr(self.lang, "shortcut: target", "ショートカット：対象"),
                    tr(self.lang, "URL / path / app   (Ctrl+V paste, Ctrl+A select all):", "URL / パス / アプリ   (Ctrl+V 貼り付け、Ctrl+A 全選択):"),
                    prev_target,
                    InputKind::ShortcutTarget { path: path.clone(), edit_idx: *edit_idx, name },
                ));
            }
            // 入力した値は対象であり、名前は前の欄で入力したものを使う。
            InputKind::ShortcutTarget { path, edit_idx, name: stored_name } => {
                let target = name;
                if target.is_empty() {
                    self.message = Some(tr(self.lang, "cancelled (empty target)", "中止しました（対象が空）").into());
                    return;
                }
                let entry = Shortcut::leaf(stored_name.clone(), target);
                let p = path.clone();
                let cursor = if let Some(lvl) = sc_level_mut(&mut self.shortcuts.entries, &p) {
                    match edit_idx {
                        Some(i) if *i < lvl.len() => {
                            lvl[*i] = entry;
                            *i
                        }
                        _ => {
                            lvl.push(entry);
                            lvl.len() - 1
                        }
                    }
                } else {
                    0
                };
                self.save_shortcuts(p, cursor, tr(self.lang, "shortcut saved", "ショートカットを保存しました"));
            }
            _ => {}
        }
    }

    /// 確認の後に、ショートカットを削除して一覧に戻る。
    /// 一覧を閉じると、続けて削除する利用者が毎回開き直すことになる。
    pub(crate) fn confirm_shortcut_delete(&mut self) {
        let Popup::ConfirmShortcutDelete { path, idx, back, .. } =
            std::mem::replace(&mut self.popup, Popup::None)
        else {
            return;
        };
        if let Some(lvl) = crate::sc_level_mut(&mut self.shortcuts.entries, &path) {
            if idx < lvl.len() {
                lvl.remove(idx);
            }
        }
        self.save_shortcuts(path, idx, "");
        // `save_shortcuts` が一覧を開き直す。開かなかった場合は、確認の前の画面に戻す。
        if matches!(self.popup, Popup::None) {
            self.popup = *back;
        }
    }

    /// ショートカットを削除せずに、一覧に戻る。
    pub(crate) fn cancel_shortcut_delete(&mut self) {
        let Popup::ConfirmShortcutDelete { back, .. } =
            std::mem::replace(&mut self.popup, Popup::None)
        else {
            return;
        };
        self.popup = *back;
    }
}
