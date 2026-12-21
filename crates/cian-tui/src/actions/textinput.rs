//! 入力欄の確定と、ショートカットの削除の確認を扱う。

use super::*;

impl App {
    pub(crate) fn finish_text_input(&mut self) -> Result<()> {
        let popup = std::mem::replace(&mut self.popup, Popup::None);
        let Popup::TextInput { buffer, kind, .. } = popup else { return Ok(()) };
        let name = buffer.trim().to_string();
        // A blank chmod means "keep the default", so it is valid there. A blank
        // adjustment means "never mind", and it has somewhere to go back to —
        // the command it was raised over, which must not be thrown away just
        // because the prompt over it was dismissed. Every other field still
        // treats empty as a cancel.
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
                    Ok(format!("renamed: {}", p.display()))
                }
                Err(e) => Err(e),
            },
            InputKind::NewFile { parent } => match ops::create_file(parent, &name) {
                Ok(p) => {
                    self.record_undo(UndoAction::Created { path: p.clone() });
                    Ok(format!("created: {}", p.display()))
                }
                Err(e) => Err(e),
            },
            InputKind::NewDir { parent } => match ops::create_dir(parent, &name) {
                Ok(p) => {
                    self.record_undo(UndoAction::Created { path: p.clone() });
                    Ok(format!("mkdir: {}", p.display()))
                }
                Err(e) => Err(e),
            },
            InputKind::RemoteMkdir { side } => {
                let side = *side;
                if let Some(cwd) = self.side_pane(side).remote_view().map(|(_, p)| p.to_string()) {
                    self.remote_mut_spawn(side, crate::ssh::RemoteMut::Mkdir(crate::ssh::join_remote(&cwd, &name)));
                }
                return Ok(());
            }
            InputKind::RemoteTouch { side } => {
                let side = *side;
                if let Some(cwd) = self.side_pane(side).remote_view().map(|(_, p)| p.to_string()) {
                    self.remote_mut_spawn(side, crate::ssh::RemoteMut::Touch(crate::ssh::join_remote(&cwd, &name)));
                }
                return Ok(());
            }
            InputKind::RemoteRename { side, from } => {
                let (side, from) = (*side, from.clone());
                if let Some(cwd) = self.side_pane(side).remote_view().map(|(_, p)| p.to_string()) {
                    self.remote_mut_spawn(
                        side,
                        crate::ssh::RemoteMut::Rename { from, to: crate::ssh::join_remote(&cwd, &name) },
                    );
                }
                return Ok(());
            }
            InputKind::JumpPath => return self.finish_jump_path(&name),
            InputKind::FindRecursive => {
                self.start_find(&name, cian_core::search::Mode::Name);
                return Ok(());
            }
            InputKind::GrepRecursive => {
                self.start_find(&name, cian_core::search::Mode::Content);
                return Ok(());
            }
            InputKind::GrepReplaceWith { paths, pattern } => {
                self.build_grep_replace(paths.clone(), pattern, &name);
                return Ok(());
            }
            InputKind::AiShellCmd => {
                self.start_ai_shell_cmd(&name);
                return Ok(());
            }
            InputKind::AiShellRefine { description, rejected } => {
                self.start_ai_shell_refine(description, rejected, &name);
                return Ok(());
            }
            InputKind::DiffSaveAs { text, html, md } => {
                let dir = self.cwd();
                if let Some(dir) = dir {
                    let path = dir.join(&name);
                    // The extension chooses the rendering: side-by-side HTML or
                    // Markdown, else the plain-text form.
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
                return Ok(());
            }
            InputKind::DestPath { op, targets } => {
                let dest = expand_path(&name);
                if !dest.is_dir() {
                    self.message = Some(if self.lang == crate::theme::Lang::Ja {
            format!("ディレクトリではありません: {}", dest.display())
        } else {
            format!("not a directory: {}", dest.display())
        });
                    return Ok(());
                }
                self.popup = crate::transfer_popup(*op, targets.clone(), dest);
                return Ok(());
            }
            InputKind::ZipPassword { dest, sources } => {
                // An empty password here means "never mind the encryption".
                if name.is_empty() {
                    self.message = Some(tr(self.lang, "zip cancelled", "zip を中止しました").into());
                    return Ok(());
                }
                self.start_zip(dest.clone(), sources.clone(), Some(name));
                return Ok(());
            }
            InputKind::CompressName { kind, sources } => {
                if name.is_empty() {
                    self.message = Some(tr(self.lang, "compress cancelled", "圧縮を中止しました").into());
                    return Ok(());
                }
                let Some(cwd) = self.cwd() else { return Ok(()) };
                let ext = match kind {
                    CompressKind::Zip | CompressKind::ZipEnc => ".zip",
                    CompressKind::TarGz => ".tar.gz",
                };
                let mut fname = name.clone();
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
                    return Ok(());
                }
                match kind {
                    CompressKind::Zip => self.start_zip(dest, sources.clone(), None),
                    CompressKind::TarGz => self.start_tar(dest, sources.clone(), true),
                    // Encrypted: chain to the password prompt, which builds it.
                    CompressKind::ZipEnc => {
                        self.open_popup(text_input(
                            "zip password",
                            "password (AES-256; open with 7-Zip, not Explorer):",
                            String::new(),
                            InputKind::ZipPassword { dest, sources: sources.clone() },
                        ));
                    }
                }
                return Ok(());
            }
            InputKind::ExtractPassword { archive, members, dest, strip } => {
                if name.is_empty() {
                    self.message = Some(tr(self.lang, "extract cancelled", "展開を中止しました").into());
                    return Ok(());
                }
                self.run_extract(archive.clone(), members.clone(), dest.clone(), Some(name), strip.clone());
                return Ok(());
            }
            InputKind::RenameZipMember { archive, sub, from, is_dir } => {
                let (archive, sub, from, is_dir) =
                    (archive.clone(), sub.clone(), from.clone(), *is_dir);
                self.finish_zip_rename(archive, sub, from, is_dir, name);
                return Ok(());
            }
            InputKind::SvnCommit { paths } => {
                if name.is_empty() {
                    self.message = Some(tr(self.lang, "commit cancelled (empty message)", "コミットを中止しました（メッセージが空）").into());
                    return Ok(());
                }
                let paths = paths.clone();
                self.svn_commit(&paths, &name);
                return Ok(());
            }
            InputKind::BulkRenamePattern { targets } => {
                if name.trim().is_empty() {
                    self.message = Some(tr(self.lang, "rename cancelled", "リネームを中止しました").into());
                    return Ok(());
                }
                let targets = targets.clone();
                self.build_bulk_rename(&targets, &name);
                return Ok(());
            }
            InputKind::LocalDestPath { files } => {
                if name.trim().is_empty() {
                    self.message = Some(tr(self.lang, "download cancelled", "ダウンロードを中止しました").into());
                    return Ok(());
                }
                let files = files.clone();
                let dir = expand_path(&name);
                self.prompt_download_chmod(files, dir);
                return Ok(());
            }
            InputKind::ShellName => {
                let name = name.trim().to_string();
                if name.chars().count() > 24 {
                    self.message = Some(tr(self.lang,
                        "a tab label is a short one", "名前は 24 文字までです").into());
                    return Ok(());
                }
                let said = name.clone();
                self.shell.rename_active(name);
                self.message = Some(if said.is_empty() {
                    tr(self.lang, "the tab shows its number again", "番号に戻しました").into()
                } else {
                    said
                });
                return Ok(());
            }
            InputKind::LogDir => {
                self.start_session_log(&name);
                return Ok(());
            }
            InputKind::ManualSshTarget { for_scp } => {
                let for_scp = *for_scp;
                let raw = name.trim();
                if raw.is_empty() {
                    self.message = Some(tr(self.lang, "cancelled", "中止しました").into());
                    self.scp_dir = None;
                    return Ok(());
                }
                // Parse user@host[:port]; a bare host defaults the user to root.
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
                    return Ok(());
                }
                self.manual_ssh_password(user, host, port, for_scp);
                return Ok(());
            }
            InputKind::ManualSshPass { user, host, port, for_scp } => {
                self.manual_ssh_finish(user.clone(), host.clone(), *port, name.clone(), *for_scp);
                return Ok(());
            }
            InputKind::UploadChmod { remote, idx } => {
                let (mode, err) = parse_chmod(&name);
                if let Some(e) = err {
                    // Invalid mode: re-ask this same file rather than dropping the
                    // whole upload (the old behaviour, which silently lost it).
                    self.message = Some(e);
                    self.prompt_upload_chmod(remote.clone(), *idx);
                    return Ok(());
                }
                self.scp_upload_modes.push(mode);
                self.prompt_upload_chmod(remote.clone(), *idx + 1);
                return Ok(());
            }
            InputKind::DownloadChmod { files, dir } => {
                let (files, dir) = (files.clone(), dir.clone());
                let (mode, err) = parse_chmod(&name);
                if let Some(e) = err {
                    self.message = Some(e);
                    return Ok(());
                }
                self.start_remote_download(files, dir, mode);
                return Ok(());
            }
            InputKind::TransferAs { op, src, dest_dir } => {
                let target = dest_dir.join(&name);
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
                return Ok(());
            }
            InputKind::ShortcutName { path, edit_idx, group } => {
                if *group {
                    // A folder needs no target: create/rename it and reopen.
                    let p = path.clone();
                    if let Some(lvl) = sc_level_mut(&mut self.shortcuts.entries, &p) {
                        match edit_idx {
                            Some(i) if *i < lvl.len() => lvl[*i].name = name,
                            _ => lvl.push(Shortcut::group(name)),
                        }
                    }
                    let cursor = edit_idx.unwrap_or(sc_level(&self.shortcuts.entries, &p).len().saturating_sub(1));
                    self.save_shortcuts(p, cursor, "");
                    return Ok(());
                }
                // A leaf chains into the target step. New shortcuts default to a
                // target picked elsewhere (history) or the entry under the cursor.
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
                    "shortcut — target",
                    "URL / path / app   (Ctrl+V paste, Ctrl+A select all):",
                    prev_target,
                    InputKind::ShortcutTarget { path: path.clone(), edit_idx: *edit_idx, name },
                ));
                return Ok(());
            }
            InputKind::ShortcutTarget { path, edit_idx, name: stored_name } => {
                let target = name; // `name` here is actually the trimmed buffer
                if target.is_empty() {
                    self.message = Some(tr(self.lang, "cancelled (empty target)", "中止しました（対象が空）").into());
                    return Ok(());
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
                return Ok(());
            }
        };
        if let Some(t) = self.active_file_tabs_mut() { let _ = t.active_mut().reload(); }
        match result {
            Ok(msg) => self.message = Some(msg),
            Err(e) => self.open_popup(Popup::Notice { lines: crate::util::why(&e) }),
        }
        Ok(())
    }

    /// Remove the bookmark the confirmation was about, and go back to the list.
    ///
    /// The list is restored rather than closed: removing one of several is a
    /// tidying-up job, and being thrown out of the list after each one would
    /// make it four keystrokes per bookmark instead of two.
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
        // `save_shortcuts` reopens the list at the right place; if it did not,
        // fall back to whatever was showing before.
        if matches!(self.popup, Popup::None) {
            self.popup = *back;
        }
    }

    /// Leave the bookmark alone and go back to the list.
    pub(crate) fn cancel_shortcut_delete(&mut self) {
        let Popup::ConfirmShortcutDelete { back, .. } =
            std::mem::replace(&mut self.popup, Popup::None)
        else {
            return;
        };
        self.popup = *back;
    }
}
