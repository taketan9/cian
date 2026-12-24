//! シェルへの送信・スニペット・並べ替え・行き先の選択を扱う。

use super::*;

impl App {
    /// AI が提案したコマンドを、実行せずにシェルのプロンプトへ入力し、シェルへ移る。
    /// 利用者が内容を確認し、Enter を押下した時点で実行される。
    pub(crate) fn insert_ai_command_at_prompt(&mut self, cmd: &str) {
        let cwd = self.shell_cwd();
        self.shell.ensure(&cwd);
        self.focus(FocusedPane::Shell);
        match self.shell.active_session_mut() {
            Some(s) => s.write_input(cmd.as_bytes()),
            None => self.queue_shell_input(cmd.to_string()),
        }
        self.message = Some(tr(self.lang, "command at prompt. review and press Enter", "プロンプトに入れました。内容を確認して Enter を押下してください").into());
    }

    /// コマンドの行をシェルパネルへ送る。シェルが起動していない場合は、先に起動する。
    pub(crate) fn run_in_shell(&mut self, mut cmd: String) {
        // コマンドを実行する改行は `cian_core::shellwhere::ENTER`（CR）である。LF を送ると
        // PowerShell は継続プロンプトで待ち、コマンドを実行しない。
        cmd.push_str(std::str::from_utf8(cian_core::shellwhere::ENTER).unwrap_or("\r"));
        let cwd = self.shell_cwd();
        self.shell.ensure(&cwd);
        self.focus(FocusedPane::Shell);
        // 送る前にプロンプトを空にする。書き込みは今の行の後ろに付き、残った字とコマンドがつながって実行されるためである。
        // 空にするキーはシェルの種類ごとに `cian-core` が決める。起動の途中（`None`）では行が空のため、何も送らない。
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
            // シェルが起動の途中の場合は保留し、`poll_pending` の後の `flush_pending_shell_input` が送る。
            None => self.queue_shell_input(cmd),
        }
    }

    /// `:each <template>` の処理で、マークしたファイル（無ければカーソルの下）ごとに1回ずつコマンドを実行する。
    /// `{}` を引用符つきのパスに置き換え（無ければ末尾に付け）、結果が見えるようにアクティブなシェルへ順に送る。
    pub(crate) fn run_each(&mut self, template: &str) {
        let template = template.trim();
        if template.is_empty() {
            self.message = Some(tr(
                self.lang,
                "usage: :each <command with {} for each file>",
                "使い方: :each <コマンド（{} は各ファイルのパスに置き換え）>",
            ).into());
            return;
        }
        let paths = self.target_paths();
        if paths.is_empty() {
            self.message = Some(tr(self.lang, "nothing selected", "選択されていません").into());
            return;
        }
        let (lines, skipped) = each_lines(template, &paths);
        if lines.is_empty() {
            self.message = Some(tr(
                self.lang,
                "no usable paths. a name holds \" $ ` or a line break, which the shell would read",
                "使えるパスがありません。名前に \" $ ` か改行があり、シェルが別の意味に解釈します",
            ).into());
            return;
        }
        let n = lines.len();
        self.run_in_shell(lines.join("\r"));
        self.message = Some(if skipped > 0 {
            trf!(
                self.lang,
                "each: sent {n} command(s), skipped {skipped}",
                "each: {n} 件のコマンドを送信し、{skipped} 件を飛ばしました"
            )
        } else {
            trf!(self.lang, "each: sent {n} command(s)", "each: {n} 件のコマンドを送信しました")
        });
    }

    /// `:snip` と右クリックのメニューから、スニペットの一覧を開く。
    pub(crate) fn start_snippets(&mut self) {
        if self.config.snippets.is_empty() {
            self.message = Some(
                tr(self.lang, "no snippets configured (cian.snippets{…} in init.lua)",
                   "スニペットが未設定です（init.lua の cian.snippets{…} に追加）").into(),
            );
            return;
        }
        self.open_popup(Popup::Snippets { cursor: 0, filter: String::new() });
    }

    /// 名前かコマンドに `filter` を含むスニペットを返す（大文字と小文字は区別しない）。
    /// `config.snippets` の中の番号を添える。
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

    /// `index` 番のスニペットをシェルへ送る。`confirm` の指定がある場合は、先に確認のダイアログを開く。
    /// 送信は `deliver_snippet` に分け、確認の後の処理と共用する。
    pub(crate) fn send_snippet(&mut self, index: usize) {
        let Some(s) = self.config.snippets.get(index) else { return };
        let (name, cmd, enter, confirm) = (s.name.clone(), s.cmd.clone(), s.enter, s.confirm);
        if confirm {
            self.open_popup(Popup::ConfirmSnippet { name, cmd, enter });
        } else {
            self.deliver_snippet(&cmd, enter);
        }
    }

    /// スニペットをシェルへ渡す。`enter` の場合は改行を付けて実行する。
    /// それ以外は、利用者が確認できるようにプロンプトへ入力するだけにする。
    pub(crate) fn deliver_snippet(&mut self, cmd: &str, enter: bool) {
        if enter {
            self.run_in_shell(cmd.to_string());
            self.message = Some(tr(self.lang, "snippet sent", "スニペットを送信しました").into());
        } else {
            self.insert_ai_command_at_prompt(cmd);
        }
    }

    /// シェルが起動するまで、送る文字を保留する。
    /// 保留は1件だけで、前の `ssh` を置き換えた場合は、前の接続のパスワードも送らない。
    pub(crate) fn queue_shell_input(&mut self, text: String) {
        self.forget_shell_secrets(None);
        self.pending_shell_input = Some(text);
    }

    /// 保留していた文字を、起動を待っていた最初のシェルに送り、同じシェルをパスワードの送り先に決める。
    /// 選択中のシェルに送ると、起動を待つ間に開いた別のタブ（エディタなど）に入力されるためである。
    pub(crate) fn flush_pending_shell_input(&mut self) {
        if self.shell.is_pending(PendingKind::FirstTab) {
            return;
        }
        let Some(text) = self.pending_shell_input.take() else { return };
        let first = self.shell.first.clone();
        match first.as_ref().and_then(|id| self.shell.session_by_id(id)) {
            Some(s) => {
                s.write_input(text.as_bytes());
                self.bind_shell_secrets(first);
            }
            None => {
                self.forget_shell_secrets(None);
                let why = tr(self.lang, "the shell did not start, so nothing was sent to it", "シェルが起動しなかったため、入力を送っていません");
                self.message = Some(why.into());
            }
        }
    }

    // ------- 並べ替え -------
    pub(crate) fn start_sort_picker(&mut self) {
        // 今の並び順が分かるように、ペインが使っているキーにカーソルを置いて開く。
        let cur = self
            .active_pane()
            .and_then(|p| SortKey::ALL.iter().position(|k| *k == p.sort.key))
            .unwrap_or(0);
        self.open_popup(Popup::SortPicker { cursor: cur });
    }

    /// 並べ替えのキーを適用する。使用中のキーを選び直した場合は、昇順と降順を入れ替える。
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

    /// コピーと移動の先に選んだディレクトリを、履歴の先頭に記録する。
    /// 反対のペイン以外へ送る先は同じ場所が続きやすく、毎回パスを入力する手間を省くためである。
    pub(crate) fn remember_dest(&mut self, dest: &Path) {
        self.dest_history.retain(|p| p != dest);
        self.dest_history.insert(0, dest.to_path_buf());
        self.dest_history.truncate(DEST_HISTORY_CAP);
    }

    /// 選択したファイルを送る先を、反対のペイン以外からも選べる一覧を開く。
    pub(crate) fn start_dest_picker(&mut self, op: PendingOp) {
        let targets = self.target_paths();
        if targets.is_empty() {
            self.message = Some(tr(self.lang, "nothing selected", "選択されていません").into());
            return;
        }
        self.open_popup(Popup::DestPicker { op, targets, cursor: 0 });
    }

    /// 送り先の一覧の行を返す。反対のペインを先頭に置き、履歴を続ける。
    pub(crate) fn dest_choices(&self) -> Vec<(String, PathBuf)> {
        let mut out = Vec::new();
        if let Some(other) = self.opposite_pane_cwd() {
            out.push((tr(self.lang, "other pane", "反対のペイン").to_string(), other));
        }
        for p in &self.dest_history {
            if out.iter().any(|(_, q)| q == p) {
                continue;
            }
            out.push((tr(self.lang, "recent", "最近").to_string(), p.clone()));
        }
        out
    }
}
