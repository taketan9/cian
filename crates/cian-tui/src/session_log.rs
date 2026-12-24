//! シェルの出力を記録ファイルへ書く操作（開始・停止・名前の入力）を行う。

use crate::*;

impl App {
    /// シェルの出力の記録先フォルダを尋ねる。ファイル名は、確定した時刻とペインのホスト名から作る。
    pub(super) fn start_log_prompt(&mut self) {
        if self.shell.active_session().is_none() {
            self.message = Some(tr(self.lang, "no shell here to log", "記録するシェルがここにありません").into());
            return;
        }
        // 入力欄の初期値は、最後にフォーカスのあったファイルペインのフォルダにする。
        let seed = self
            .last_file_pane_cwd()
            .map(|p| p.display().to_string())
            .unwrap_or_default();
        // ファイル名の形を入力の前に見せる。指定したフォルダに何ができるかを利用者が分かるようにするためである。
        let host = self
            .shell
            .active_title()
            .and_then(|t| host_from_title(&t))
            .unwrap_or_else(|| "shell".to_string());
        let prompt = trf!(self.lang, "directory for the log  (file: <time>_{}.log):", "ログを保存するディレクトリ  (ファイル: <日時>_{}.log):", host);
        self.open_popup(text_input(tr(self.lang, "session log: directory", "シェルの記録：保存先"), &prompt, seed, InputKind::LogDir));
    }

    /// `:shellname` で、シェルのタブに用途の名前を付ける。番号だけでは、開かないと中身を見分けられないためである。
    /// 空で確定した場合は番号の表示に戻す。
    pub(super) fn start_shell_name_prompt(&mut self) {
        if self.shell.count() == 0 {
            self.message = Some(tr(self.lang, "no shell here to name", "名前を付けるシェルがありません").into());
            return;
        }
        let at = self.shell.active_tab_index();
        let seed = self.shell.tab_name(at).unwrap_or("").to_string();
        self.open_popup(text_input(
            tr(self.lang, "shell tab name", "シェルタブの名前"),
            tr(self.lang, "what this tab is for  (empty puts the number back):",
               "このタブの用途  (空にすると番号に戻ります):"),
            seed,
            InputKind::ShellName,
        ));
    }

    /// 今のシェルの出力の記録を、フォルダ `dir` で始める。
    /// ファイル名は時刻とホスト名で作る（例: `20260723_140501_myhost.log`）。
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
        // ホスト名はペインの題名（`user@host: cwd`）から取る。シェルが題名を付けていない場合は「shell」にする。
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

    /// どれかのタブに記録中のシェルがあるかを返す。枠の明滅と、記録中に描き直しを続ける判定に使う。
    pub(super) fn any_logging(&self) -> bool {
        self.shell.tabs.iter().any(|t| {
            t.nodes.iter().any(|n| {
                matches!(n, Some(Node::Leaf { session, .. }) if session.is_logging())
            })
        })
    }

    /// ファイル操作の対象にするペインを返す。
    /// シェルにフォーカスがある場合は、最後にフォーカスのあったファイルペインを返す。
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

    /// 最後にフォーカスのあったファイルペインのフォルダを返す。入力欄の初期値に使う。
    pub(super) fn last_file_pane_cwd(&self) -> Option<PathBuf> {
        let tabs = match self.last_file_pane {
            FocusedPane::Right => &self.right,
            _ => &self.left,
        };
        Some(tabs.active_ref().cwd.clone())
    }
}
