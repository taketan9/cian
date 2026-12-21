//! どのペインを操作しているかを決め、ペインの参照・フォーカスの移動・OS で開く操作を行う。

use crate::*;

impl App {
    pub(super) fn shell_cwd(&self) -> PathBuf {
        let tabs = match self.last_file_pane {
            FocusedPane::Right => &self.right,
            _ => &self.left,
        };
        tabs.active_ref().cwd.clone()
    }

    pub(super) fn active_file_tabs(&self) -> Option<&PaneTabs> {
        match self.focused {
            FocusedPane::Left => Some(&self.left),
            FocusedPane::Right => Some(&self.right),
            FocusedPane::Shell => None,
        }
    }

    pub(super) fn active_file_tabs_mut(&mut self) -> Option<&mut PaneTabs> {
        match self.focused {
            FocusedPane::Left => Some(&mut self.left),
            FocusedPane::Right => Some(&mut self.right),
            FocusedPane::Shell => None,
        }
    }

    pub(super) fn active_pane(&self) -> Option<&Pane> { self.active_file_tabs().map(|t| t.active_ref()) }

    /// Is the active pane looking inside an archive? Six places ask, and the
    /// answer decides whether a file operation goes to disk or to the zip.
    pub(crate) fn in_archive(&self) -> bool {
        self.active_pane().map(|p| p.archive_view().is_some()).unwrap_or(false)
    }

    /// Where the active pane is, if there is one.
    pub(crate) fn cwd(&self) -> Option<PathBuf> {
        self.active_pane().map(|p| p.cwd.clone())
    }

    /// What an operation acts on: the marked entries, or the one under the
    /// cursor when nothing is marked. Never `..`.
    ///
    /// Seven callers asked the pane for this, all spelling it the same way.
    pub(crate) fn target_paths(&self) -> Vec<PathBuf> {
        self.active_pane().map(|p| p.target_paths()).unwrap_or_default()
    }

    pub(super) fn active_pane_mut(&mut self) -> Option<&mut Pane> {
        self.active_file_tabs_mut().map(|t| t.active_mut())
    }

    pub(super) fn opposite_pane_cwd(&self) -> Option<PathBuf> {
        self.opposite_pane_ref().map(|p| p.cwd.clone())
    }

    /// The pane opposite the focused one (None when the shell has focus).
    pub(super) fn opposite_pane_ref(&self) -> Option<&Pane> {
        let other = match self.focused {
            FocusedPane::Left => &self.right,
            FocusedPane::Right => &self.left,
            FocusedPane::Shell => return None,
        };
        Some(other.active_ref())
    }

    pub(super) fn focus(&mut self, target: FocusedPane) {
        if matches!(self.focused, FocusedPane::Left | FocusedPane::Right) {
            self.last_file_pane = self.focused;
        }
        if target == FocusedPane::Shell {
            // Lazily start a shell in the directory we're coming from.
            let cwd = self
                .active_pane()
                .map(|p| p.cwd.clone())
                .unwrap_or_else(|| self.left.active_ref().cwd.clone());
            self.shell.ensure(&cwd);
        }
        self.focused = target;
        self.mode = match target {
            FocusedPane::Shell => Mode::Shell,
            _ => Mode::Normal,
        };
        self.visual_anchor = None;
    }

    /// Is there a shell panel on screen at all?
    ///
    /// Always, now. The question survives because the single-pane views —
    /// details and the icon grid — were the filer and nothing else, and had no
    /// shell panel under them. Those were the windowed build's, and it is gone.
    /// The callers still have to ask, because the answer is the one thing that
    /// tells `focus_direction` whether Ctrl+j leads anywhere.
    pub(crate) fn has_shell_panel(&self) -> bool {
        true
    }

    pub(super) fn focus_direction(&mut self, dir: char) {
        let next = match (self.focused, dir) {
            (FocusedPane::Left, 'l') => FocusedPane::Right,
            (FocusedPane::Right, 'h') => FocusedPane::Left,
            (FocusedPane::Left | FocusedPane::Right, 'j') => FocusedPane::Shell,
            // From shell: H and K both go left, L goes right.
            (FocusedPane::Shell, 'h') | (FocusedPane::Shell, 'k') => FocusedPane::Left,
            (FocusedPane::Shell, 'l') => FocusedPane::Right,
            _ => self.focused,
        };
        if next == FocusedPane::Shell && !self.has_shell_panel() {
            return;
        }
        if next != self.focused {
            self.focus(next);
        }
    }

    pub(super) fn reload_active(&mut self) {
        if let Some(p) = self.active_pane_mut() {
            let _ = p.reload();
        }
    }

    pub(super) fn open_in_other_pane(&mut self, new_tab: bool) -> Result<()> {
        // A directory opens the other pane on it; anything else (a file, or an
        // empty pane) opens the other pane on *this* directory, so the two
        // panes line up on the same folder.
        let target = match self.active_pane() {
            Some(p) => match p.selected() {
                Some(e) if e.is_dir => e.path.clone(),
                _ => p.cwd.clone(),
            },
            None => return Ok(()),
        };
        let other = match self.focused {
            FocusedPane::Left => &mut self.right,
            FocusedPane::Right => &mut self.left,
            FocusedPane::Shell => return Ok(()),
        };
        if new_tab {
            let pane = Pane::new(target.clone())?;
            other.tabs.push(pane);
            other.active = other.tabs.len() - 1;
        } else {
            other.active_mut().jump_to(target.clone())?;
        }
        // focus stays on the active pane
        self.message = Some(if self.lang == Lang::Ja {
            format!(
                "{}: 反対のペイン → {}",
                if new_tab { "新しいタブ" } else { "開きました" },
                target.display()
            )
        } else {
            format!(
                "{} other pane → {}",
                if new_tab { "new tab in" } else { "opened in" },
                target.display()
            )
        });
        Ok(())
    }

    /// `o` — make the ACTIVE pane show the same directory as the other pane
    /// (pull). E.g. on the right pane, the right pane jumps to the left's cwd.
    pub(super) fn sync_active_from_other(&mut self) -> Result<()> {
        let other_cwd = match self.focused {
            FocusedPane::Left => self.right.active_ref().cwd.clone(),
            FocusedPane::Right => self.left.active_ref().cwd.clone(),
            FocusedPane::Shell => return Ok(()),
        };
        if let Some(p) = self.active_pane_mut() {
            if p.cwd == other_cwd {
                self.message = Some(tr(self.lang, "panes already in the same directory", "両ペインは既に同じディレクトリです").into());
                return Ok(());
            }
            p.jump_to(other_cwd.clone())?;
        }
        self.message = Some(if self.lang == Lang::Ja {
            format!("このペイン → {}", other_cwd.display())
        } else {
            format!("this pane → {}", other_cwd.display())
        });
        Ok(())
    }

    /// `O` — make the OTHER pane show the same directory as the active pane
    /// (push). E.g. on the right pane, the left pane jumps to the right's cwd.
    pub(super) fn sync_other_from_active(&mut self) -> Result<()> {
        let cwd = match self.active_pane() {
            Some(p) => p.cwd.clone(),
            None => return Ok(()),
        };
        let other = match self.focused {
            FocusedPane::Left => &mut self.right,
            FocusedPane::Right => &mut self.left,
            FocusedPane::Shell => return Ok(()),
        };
        if other.active_ref().cwd == cwd {
            self.message = Some(tr(self.lang, "panes already in the same directory", "両ペインは既に同じディレクトリです").into());
            return Ok(());
        }
        other.active_mut().jump_to(cwd.clone())?;
        // Focus stays on the active pane.
        self.message = Some(if self.lang == Lang::Ja {
            format!("反対のペイン → {}", cwd.display())
        } else {
            format!("other pane → {}", cwd.display())
        });
        Ok(())
    }

    pub(super) fn open_externally(&mut self) {
        let Some(pane) = self.active_pane() else { return };
        let Some(entry) = pane.selected() else { return };
        let path = entry.path.clone();
        // Extension-dispatch execution: if the user registered an `on_open`
        // handler for this extension in init.lua, run it instead of the OS open.
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_lowercase();
        if !ext.is_empty() && self.config.has_ext_open(&ext) {
            match self.config.run_ext_open(&ext, &path) {
                Some(Ok(())) => {
                    self.message = Some(if self.lang == Lang::Ja {
                        format!("lua の設定で開きました: {}", path.display())
                    } else {
                        format!("opened via lua: {}", path.display())
                    });
                    return;
                }
                Some(Err(e)) => {
                    self.message = Some(if self.lang == Lang::Ja {
                        format!("on_open({}) でエラーが起きました: {}", ext, e)
                    } else {
                        format!("on_open({}) error: {}", ext, e)
                    });
                    return;
                }
                None => {}
            }
        }
        match os_open(&path) {
            Ok(()) => self.message = Some(format!("opened: {}", path.display())),
            Err(e) => self.message = Some(if self.lang == Lang::Ja {
                format!("開けません: {}", e)
            } else {
                format!("open failed: {}", e)
            }),
        }
    }

    /// The path under the cursor in the active file pane, if any. Shared by the
    /// OS-native actions below.
    pub(super) fn selected_os_path(&self) -> Option<PathBuf> {
        self.active_pane().and_then(|p| p.selected()).map(|e| e.path.clone())
    }

    /// Reveal the selected file in the OS file manager (#9).
    pub(super) fn reveal_in_os(&mut self) {
        let Some(path) = self.selected_os_path() else {
            self.message = Some(tr(self.lang, "nothing selected", "選択されていません").into());
            return;
        };
        match cian_core::os::reveal(&path) {
            Ok(()) => self.message = Some(format!("revealed: {}", path.display())),
            Err(e) => self.message = Some(if self.lang == Lang::Ja {
                format!("場所を表示できません: {e}")
            } else {
                format!("reveal failed: {e}")
            }),
        }
    }

    /// Show the OS "Open with…" picker for the selected file (#9).
    pub(super) fn open_with_os(&mut self) {
        let Some(path) = self.selected_os_path() else {
            self.message = Some(tr(self.lang, "nothing selected", "選択されていません").into());
            return;
        };
        match cian_core::os::open_with(&path) {
            Ok(()) => {
                self.message = Some(if self.lang == Lang::Ja {
                    format!("アプリを選んで開きます: {}", path.display())
                } else {
                    format!("open with…: {}", path.display())
                })
            }
            Err(e) => self.message = Some(e.to_string()),
        }
    }

    /// Open the OS properties / Get-Info panel for the selected file (#9).
    pub(super) fn properties_os(&mut self) {
        let Some(path) = self.selected_os_path() else {
            self.message = Some(tr(self.lang, "nothing selected", "選択されていません").into());
            return;
        };
        match cian_core::os::properties(&path) {
            Ok(()) => self.message = Some(format!("properties: {}", path.display())),
            Err(e) => self.message = Some(e.to_string()),
        }
    }

    /// Text on the system clipboard, if any.
    /// Put the clipboard wherever cian is currently taking text, as if the
    /// terminal had delivered a paste.
    ///
    /// A terminal turns Ctrl+V into a paste event before cian sees the key, so
    /// the terminal build never needed this. The window build has no such
    /// middleman — and no clipboard code of its own — so Ctrl+V there went to
    /// the shell as a raw ^V and did nothing.
    pub(crate) fn paste_from_clipboard(&mut self) {
        match self.clipboard_text() {
            Some(t) => self.insert_into_active_text(&t),
            None => {
                self.message = Some(
                    tr(self.lang, "clipboard has no text", "クリップボードにテキストがありません")
                        .into(),
                )
            }
        }
    }

    pub(super) fn clipboard_text(&mut self) -> Option<String> {
        self.clipboard.as_mut()?.get_text().ok().filter(|t| !t.is_empty())
    }
}
