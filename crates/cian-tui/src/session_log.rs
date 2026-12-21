//! シェルの出力を記録ファイルへ書く操作（開始・停止・名前の入力）を行う。

use crate::*;

impl App {
    /// Ask where to write this shell pane's session log. The file name is
    /// generated on submit from the time and the pane's host.
    pub(super) fn start_log_prompt(&mut self) {
        if self.shell.active_session().is_none() {
            self.message = Some(tr(self.lang, "no shell here to log", "記録するシェルがここにありません").into());
            return;
        }
        // Seed with a sensible directory: the focused file pane's, else home.
        let seed = self
            .last_file_pane_cwd()
            .map(|p| p.display().to_string())
            .unwrap_or_default();
        // Preview the generated file name so it is clear what lands in the dir.
        let host = self
            .shell
            .active_title()
            .and_then(|t| host_from_title(&t))
            .unwrap_or_else(|| "shell".to_string());
        let prompt = format!("directory for the log  (file: <time>_{}.log):", host);
        self.open_popup(text_input("session log — folder", &prompt, seed, InputKind::LogDir));
    }

    /// `:shellname` — say what this shell tab is for.
    ///
    /// A strip reading `shell 1 | shell 2 | shell 3` is a strip you have to
    /// open every tab to read, and the reason there is a second tab is always
    /// that the first is busy with something in particular. Empty puts the
    /// number back.
    pub(super) fn start_shell_name_prompt(&mut self) {
        if self.shell.count() == 0 {
            self.message = Some(tr(self.lang, "no shell here to name", "名前を付けるシェルがありません").into());
            return;
        }
        let at = self.shell.active_tab_index();
        let seed = self.shell.tab_name(at).unwrap_or("").to_string();
        self.open_popup(text_input(
            "shell tab name",
            tr(self.lang, "what this tab is for  (empty puts the number back):",
               "このタブの用途  (空にすると番号に戻ります):"),
            seed,
            InputKind::ShellName,
        ));
    }

    /// Start logging the active shell pane into `dir`, building the file name
    /// from the timestamp and the pane's host (e.g. `20260723_140501_myhost.log`).
    pub(super) fn start_session_log(&mut self, dir: &str) {
        let dir = expand_path(dir.trim());
        if !dir.is_dir() {
            self.message = Some(if self.lang == Lang::Ja {
                format!("ディレクトリではありません: {}", dir.display())
            } else {
                format!("not a directory: {}", dir.display())
            });
            return;
        }
        // Host from the pane's title (`user@host: cwd`), sanitized; a plain
        // "shell" when the shell set no title.
        let host = self
            .shell
            .active_title()
            .and_then(|t| host_from_title(&t))
            .unwrap_or_else(|| "shell".to_string());
        let name = format!("{}_{}.log", cian_core::timestamp_compact(), host);
        let path = dir.join(&name);
        match self.shell.active_session() {
            Some(s) => match s.start_log(&path) {
                Ok(()) => {
                    self.message = Some(if self.lang == Lang::Ja {
                        format!("● {} に記録しています", path.display())
                    } else {
                        format!("● logging to {}", path.display())
                    })
                }
                Err(e) => {
                    self.message = Some(if self.lang == Lang::Ja {
                        format!("記録を開始できません: {}", e)
                    } else {
                        format!("log failed: {}", e)
                    })
                }
            },
            None => self.message = Some(tr(self.lang, "no shell here to log", "記録するシェルがここにありません").into()),
        }
    }

    pub(super) fn stop_session_log(&mut self) {
        match self.shell.active_session() {
            Some(s) if s.is_logging() => {
                let where_ = s.log_path().map(|p| p.display().to_string()).unwrap_or_default();
                s.stop_log();
                self.message = Some(if self.lang == Lang::Ja {
                    format!("記録を保存しました: {}", where_)
                } else {
                    format!("log saved: {}", where_)
                });
            }
            _ => self.message = Some(tr(self.lang, "this pane is not logging", "このペインは記録していません").into()),
        }
    }

    /// Any shell pane currently recording, across all tabs? Drives the pulsing
    /// border and the keep-repainting-while-logging tick.
    pub(super) fn any_logging(&self) -> bool {
        self.shell.tabs.iter().any(|t| {
            t.nodes.iter().any(|n| {
                matches!(n, Some(Node::Leaf { session, .. }) if session.is_logging())
            })
        })
    }

    /// The file pane a file-oriented action should use: the focused one, or —
    /// when the shell has focus — the last file pane that did.
    pub(super) fn effective_file_pane(&self) -> &Pane {
        let tabs = match self.focused {
            FocusedPane::Left => &self.left,
            FocusedPane::Right => &self.right,
            FocusedPane::Shell => match self.last_file_pane {
                FocusedPane::Right => &self.right,
                _ => &self.left,
            },
        };
        tabs.active_ref()
    }

    /// The last-focused file pane's directory, for seeding prompts.
    pub(super) fn last_file_pane_cwd(&self) -> Option<PathBuf> {
        let tabs = match self.last_file_pane {
            FocusedPane::Right => &self.right,
            _ => &self.left,
        };
        Some(tabs.active_ref().cwd.clone())
    }
}
