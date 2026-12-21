//! シェルへの送信・スニペット・並べ替え・行き先の選択を扱う。

use super::*;

impl App {
    /// Type an AI-suggested command at the shell prompt WITHOUT running it —
    /// the user reviews it and presses Enter. Focuses the shell.
    pub(crate) fn insert_ai_command_at_prompt(&mut self, cmd: &str) {
        let cwd = self.shell_cwd();
        self.shell.ensure(&cwd);
        self.focus(FocusedPane::Shell);
        match self.shell.active_session_mut() {
            Some(s) => s.write_input(cmd.as_bytes()),
            None => self.pending_shell_input = Some(cmd.to_string()),
        }
        self.message = Some(tr(self.lang, "command at prompt. review and press Enter", "プロンプトに入れました。確認して Enter").into());
    }

    /// Send a command line to the shell panel, starting the shell if needed.
    pub(crate) fn run_in_shell(&mut self, mut cmd: String) {
        // 走らせる改行は `cian_core::shellwhere::ENTER`（CR）である。LF を送ると
        // PowerShell は継続プロンプトで待ち、コマンドが走らない。
        cmd.push_str(std::str::from_utf8(cian_core::shellwhere::ENTER).unwrap_or("\r"));
        let cwd = self.shell_cwd();
        self.shell.ensure(&cwd);
        self.focus(FocusedPane::Shell);
        // **プロンプトを空にしてから書く。** 書き込みはいまの行の後ろに足すので、
        // 打ちかけの字が残っていればその後ろに繋がる。`clear` と打ったまま
        // ssh ピッカーで選ぶと `clearssh user@host` が走った（本物の pty で
        // 再現した）。消すキーはシェルによって違うので `cian-core` が決める。
        // 立ち上がる途中（`None`）は行が空なので、消すものがない。
        let clear = {
            let screen = self
                .shell
                .active_session()
                .and_then(|s| s.parser().lock().ok().map(|p| p.screen().contents()));
            cian_core::shellwhere::line_clear(&self.shell_cmd_name(), screen.as_deref())
        };
        match self.shell.active_session_mut() {
            Some(s) => {
                s.write_input(clear);
                s.write_input(cmd.as_bytes());
            }
            // Still spawning: hand it to `poll_pending`'s follow-up.
            None => self.pending_shell_input = Some(cmd),
        }
    }

    /// `:each <template>` — run a shell command once per marked file (or the
    /// file under the cursor when nothing is marked). `{}` in the template is
    /// replaced by each file's path, double-quoted; with no `{}` the quoted path
    /// is appended. The commands are sent to the active shell in order, so they
    /// run in the user's own environment and are visible as they go.
    pub(crate) fn run_each(&mut self, template: &str) {
        let template = template.trim();
        if template.is_empty() {
            self.message = Some(tr(
                self.lang,
                "usage: :each <command with {} for each file>",
                "使い方: :each <コマンド（{} が各ファイルに展開）>",
            ).into());
            return;
        }
        let paths = self.target_paths();
        if paths.is_empty() {
            self.message = Some(tr(self.lang, "nothing selected", "選択なし").into());
            return;
        }
        let (lines, skipped) = each_lines(template, &paths);
        if lines.is_empty() {
            self.message = Some(tr(
                self.lang,
                "no usable paths. a name holds \" $ ` or a line break, which the shell would read",
                "使えるパスがありません。名前に \" $ ` か改行があり、シェルが解釈してしまいます",
            ).into());
            return;
        }
        let n = lines.len();
        self.run_in_shell(lines.join("\r"));
        self.message = Some(if self.lang == Lang::Ja {
            if skipped > 0 {
                format!("each: {n} 件のコマンドを送信し、{skipped} 件を飛ばしました")
            } else {
                format!("each: {n} 件のコマンドを送信しました")
            }
        } else if skipped > 0 {
            format!("each: sent {n} command(s), skipped {skipped}")
        } else {
            format!("each: sent {n} command(s)")
        });
    }

    /// `:snip` / right-click: open the command-snippet launcher.
    pub(crate) fn start_snippets(&mut self) {
        if self.config.snippets.is_empty() {
            self.message = Some(
                tr(self.lang, "no snippets configured (cian.snippets{…} in init.lua)",
                   "スニペット未設定（init.lua の cian.snippets{…}）").into(),
            );
            return;
        }
        self.open_popup(Popup::Snippets { cursor: 0, filter: String::new() });
    }

    /// The snippets matching `filter` (case-insensitive, over name and command),
    /// paired with their index in `config.snippets`.
    pub(crate) fn snippet_matches(&self, filter: &str) -> Vec<(usize, &cian_lua::Snippet)> {
        let needle = filter.to_lowercase();
        self.config
            .snippets
            .iter()
            .enumerate()
            .filter(|(_, s)| {
                needle.is_empty()
                    || s.name.to_lowercase().contains(&needle)
                    || s.cmd.to_lowercase().contains(&needle)
            })
            .collect()
    }

    /// Send the snippet at `index` to the shell — after a confirm when it is
    /// flagged. Splits from `deliver_snippet` so the confirm path shares it.
    pub(crate) fn send_snippet(&mut self, index: usize) {
        let Some(s) = self.config.snippets.get(index) else { return };
        let (name, cmd, enter, confirm) = (s.name.clone(), s.cmd.clone(), s.enter, s.confirm);
        if confirm {
            self.open_popup(Popup::ConfirmSnippet { name, cmd, enter });
        } else {
            self.deliver_snippet(&cmd, enter);
        }
    }

    /// Actually hand a snippet to the shell: run it (with a newline) when
    /// `enter`, otherwise type it at the prompt for review.
    pub(crate) fn deliver_snippet(&mut self, cmd: &str, enter: bool) {
        if enter {
            self.run_in_shell(cmd.to_string());
            self.message = Some(tr(self.lang, "snippet sent", "スニペットを送信").into());
        } else {
            self.insert_ai_command_at_prompt(cmd);
        }
    }

    /// Deliver a command queued while the shell was still starting.
    pub(crate) fn flush_pending_shell_input(&mut self) {
        let Some(cmd) = self.pending_shell_input.take() else { return };
        match self.shell.active_session_mut() {
            Some(s) => s.write_input(cmd.as_bytes()),
            // Not ready yet — put it back and try again next tick.
            None => self.pending_shell_input = Some(cmd),
        }
    }

    // ------- Sorting -------
    pub(crate) fn start_sort_picker(&mut self) {
        // Open on the pane's current key, so the picker shows where you are.
        let cur = self
            .active_pane()
            .and_then(|p| SortKey::ALL.iter().position(|k| *k == p.sort.key))
            .unwrap_or(0);
        self.open_popup(Popup::SortPicker { cursor: cur });
    }

    /// Apply a sort key. Choosing the key that is already active flips the
    /// direction, which is how column headers behave everywhere else.
    pub(crate) fn apply_sort_key(&mut self, key: SortKey) {
        let Some(p) = self.active_pane_mut() else { return };
        let reverse = if p.sort.key == key { !p.sort.reverse } else { false };
        p.set_sort(Sort { key, reverse });
        let arrow = if reverse { "▼" } else { "▲" };
        let lang = self.lang;
        self.message = Some(format!(
            "{}: {} {}",
            tr(lang, "sort", "並び"),
            crate::render::sort_label(key, lang),
            arrow
        ));
    }

    /// Note a directory as a copy/move destination.
    ///
    /// Most transfers go to the other pane, but the ones that do not tend to
    /// repeat — a build output, a share, a scratch folder — and retyping the
    /// path each time is the tedious part.
    pub(crate) fn remember_dest(&mut self, dest: &Path) {
        self.dest_history.retain(|p| p != dest);
        self.dest_history.insert(0, dest.to_path_buf());
        self.dest_history.truncate(DEST_HISTORY_CAP);
    }

    /// Offer somewhere other than the opposite pane to send the selection.
    pub(crate) fn start_dest_picker(&mut self, op: PendingOp) {
        let targets = self.target_paths();
        if targets.is_empty() {
            self.message = Some(tr(self.lang, "nothing selected", "選択されていません").into());
            return;
        }
        self.open_popup(Popup::DestPicker { op, targets, cursor: 0 });
    }

    /// Rows of the destination picker: the opposite pane first, then history.
    pub(crate) fn dest_choices(&self) -> Vec<(String, PathBuf)> {
        let mut out = Vec::new();
        if let Some(other) = self.opposite_pane_cwd() {
            out.push(("other pane".to_string(), other));
        }
        for p in &self.dest_history {
            if out.iter().any(|(_, q)| q == p) {
                continue;
            }
            out.push(("recent".to_string(), p.clone()));
        }
        out
    }
}
