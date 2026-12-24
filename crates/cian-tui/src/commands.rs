//! `:` の入力欄を扱う。`run_command` がコマンドを振り分ける。
//! cd・mkdir・touch・ls・zip など、組み込みのコマンドの処理も `commands.rs` に置く。
use super::*;

impl App {
    /// `:` の入力欄を開く。シェルで打つ `:` は端末に渡るため、シェルからは Ctrl+Enter か
    /// メニューの「コマンド入力」で開く。
    pub(crate) fn enter_command_mode(&mut self) {
        self.command_buffer.clear();
        self.command_cursor = 0;
        self.command_hist_at = None;
        self.mode = Mode::Command;
    }

    /// `:mask *.log` の処理で、一覧に絞り込みをかける。ディレクトリを移っても絞り込みは続く。
    pub(crate) fn cmd_mask(&mut self, rest: &str) {
        let Some(pane) = self.active_pane_mut() else { return };
        let was = pane.mask.clone();
        if rest.trim().is_empty() {
            pane.set_mask("");
            self.message = Some(if was.is_empty() {
                tr(self.lang, "usage: :mask *.log   (no mask is set)", "使い方: :mask *.log   （マスクは設定していません）").into()
            } else if self.lang == crate::theme::Lang::Ja {
                format!("マスクを外しました（{was}）")
            } else {
                format!("mask off (was {was})")
            });
            return;
        }
        // 読めないパターンは断り、理由を表示する。
        let spec = rest.trim().to_string();
        if cian_core::mask_matcher(&spec).is_none() {
            // 0件の一覧にすると、空のディレクトリと見分けがつかないためである。
            self.message = Some(format!(
                "{}: {spec}",
                tr(self.lang, "a mask cian cannot read", "読めないマスクです")
            ));
            return;
        }
        pane.set_mask(spec.clone());
        let n = pane.entries.iter().filter(|e| !e.is_parent).count();
        self.message = Some(if self.lang == crate::theme::Lang::Ja {
            format!("マスク {spec}。{n} 件")
        } else {
            format!("mask {spec}. {n} shown")
        });
    }

    /// `:` の入力欄に `text` を入れ、カーソルを末尾に置く。入力欄に文字を入れる処理は `set_command_line` に通す。
    /// カーソルを動かさずに入れると、次に打つ字が先頭に入るためである。
    pub(crate) fn set_command_line(&mut self, text: impl Into<String>) {
        self.command_buffer = text.into();
        self.command_cursor = self.command_buffer.chars().count();
    }

    /// `:` の入力欄の ↑ と ↓ で、実行済みの行を新しい順にたどる。
    /// 入力中の行は `command_draft` に残し、下へ戻ると元の行が出る。
    pub(crate) fn walk_command_history(&mut self, step: i32) {
        if self.command_history.is_empty() {
            return;
        }
        let n = self.command_history.len();
        let at = match (self.command_hist_at, step) {
            // 最初にさかのぼるときに、入力中の行を控える。
            (None, -1) => {
                self.command_draft = self.command_buffer.clone();
                Some(n - 1)
            }
            (None, _) => None,
            (Some(0), -1) => Some(0),
            (Some(i), -1) => Some(i - 1),
            (Some(i), _) if i + 1 < n => Some(i + 1),
            // いちばん新しい行より先へ進むと、入力中の行に戻る。
            (Some(_), _) => None,
        };
        self.command_hist_at = at;
        self.command_buffer = match at {
            Some(i) => self.command_history[i].clone(),
            None => std::mem::take(&mut self.command_draft),
        };
        self.command_cursor = self.command_buffer.chars().count();
    }

    /// `:` の入力欄の Tab で、コマンド名か入力中のパスを補完する。
    /// すべての候補に共通する部分だけを入れ、候補が2つ以上残る場合は一覧を表示する。1つを勝手に選ぶことはない。
    pub(crate) fn complete_command(&mut self) {
        let head: String = self.command_buffer.chars().take(self.command_cursor).collect();
        let tail: String = self.command_buffer.chars().skip(self.command_cursor).collect();
        // カーソルの直前の語を対象にする。直前の空白から後ろが語である。
        let cut = head.rfind(' ').map(|i| i + 1).unwrap_or(0);
        let (before, word) = head.split_at(cut);
        let verb_position = before.trim().is_empty();

        let mut hits: Vec<String> = if verb_position {
            crate::palette::command_list()
                .iter()
                .map(|(v, _, _)| (*v).to_string())
                .filter(|v| v.starts_with(word))
                .collect()
        } else {
            match self.cwd() {
                Some(cwd) => cian_core::ops::path_completions(&cwd, word),
                None => Vec::new(),
            }
        };
        hits.sort();
        hits.dedup();
        if hits.is_empty() {
            return;
        }
        // すべての候補に共通する先頭の部分を求める。
        let common = hits.iter().skip(1).fold(hits[0].clone(), |acc, h| {
            let n = acc
                .chars()
                .zip(h.chars())
                .take_while(|(a, b)| a == b)
                .count();
            acc.chars().take(n).collect()
        });
        if common.chars().count() > word.chars().count() {
            self.command_buffer = format!("{before}{common}{tail}");
            self.command_cursor = before.chars().count() + common.chars().count();
        }
        if hits.len() > 1 {
            // 候補はダイアログではなく1行で示す。ダイアログを開くと、入力中の行から操作が移るためである。
            let mut shown: Vec<String> = hits.iter().take(8).cloned().collect();
            if hits.len() > shown.len() {
                shown.push(format!("… +{}", hits.len() - shown.len()));
            }
            self.message = Some(shown.join("  "));
        }
    }


    pub(crate) fn run_command(&mut self) {
        let raw = self.command_buffer.trim().to_string();
        self.command_buffer.clear();
        self.command_cursor = 0;
        self.command_hist_at = None;
        self.mode = Mode::Normal;
        // 履歴には実行の前に記録する。失敗したコマンドも ↑ で呼び戻せるようにするためである。
        // 直前と同じ行は記録せず、件数は200件までにする。
        if !raw.is_empty() && self.command_history.last().map(String::as_str) != Some(raw.as_str()) {
            self.command_history.push(raw.clone());
            if self.command_history.len() > 200 {
                self.command_history.remove(0);
            }
        }
        if raw.is_empty() {
            return;
        }
        // `!cmd` はシェルのコマンドとして、字句に分ける前に切り出す。
        if let Some(rest) = raw.strip_prefix('!') {
            self.run_bang(rest);
            return;
        }
        // 空白で動詞と引数に分ける。パスを取るコマンドは、残りの全体を1つの引数として読む。
        let mut parts = raw.split_whitespace();
        let raw_verb = parts.next().unwrap_or("");
        let args: Vec<&str> = parts.collect();
        let rest = raw[raw_verb.len()..].trim();
        // IME が ON のまま入力した全角の動詞は半角に直す。引数のパスは全角を含みうるため、そのままにする。
        let folded_verb;
        let verb = if raw_verb.is_ascii() {
            raw_verb
        } else {
            folded_verb = crate::util::fold_ime_word(raw_verb);
            folded_verb.as_str()
        };
        // 動詞を種類ごとの関数で、元の一覧の順に照合する。
        let handled = self.run_app_verb(verb, rest)
            || self.run_tool_verb(verb, rest)
            || self.run_file_verb(verb, rest, &args)
            || self.run_viewer_verb(verb, rest, &raw);
        if !handled {
            self.message = Some(if self.lang == Lang::Ja {
                format!("そのコマンドはありません: :{}", verb)
            } else {
                format!("unknown command: :{}", verb)
            })
        }
    }

    /// 終了・表示・入力の補助など、画面全体に関わる動詞を実行する。該当した場合に true を返す。
    fn run_app_verb(&mut self, verb: &str, rest: &str) -> bool {
        match verb {
            "q" | "quit" => self.should_quit = true,
            "shell" => self.focus(FocusedPane::Shell),
            "help" | "man" | "h" => self.open_manual(),
            "paste" => { let _ = self.paste_clip(); }
            "hidden" => self.toggle_hidden(),
            // `/` の絞り込みと違い、マスクはディレクトリを移っても残る。
            "mask" => self.cmd_mask(rest),
            // `:sync` はシェルのシンクロ入力が使うため、同期移動は `:mirror` とする。
            "mirror" => self.toggle_mirror(),
            "rename" | "ren" => self.start_rename(),
            "view" | "classic" | "details" => self.cmd_view(verb, rest),
            "diff" | "compare" => self.open_diff(),
            "copyto" => self.start_dest_picker(PendingOp::Copy),
            "moveto" => self.start_dest_picker(PendingOp::Move),
            "version" | "about" => self.show_version(),
            // 画像を画素で描くか、半ブロックで描くかを切り替える。
            "image" => self.toggle_image_protocol(),
            "grep" => {
                self.start_grep_prompt();
                self.seed_prompt(rest);
            }
            // 名前の無い空のファイルを開く。名前は `:w <name>` で付ける。
            "new" | "scratch" => self.open_scratch_viewer(),
            "markall" | "selectall" => self.mark_all(),
            "office" => self.open_in_office(),
            "officelink" => self.write_office_link(),
            // 画面を描き直す。端末が処理した制御文字が画面に残った場合の戻し方である。
            "redraw" | "refresh!" => {
                self.full_clear = true;
                self.message = Some(tr(self.lang, "redrawn", "画面を描き直しました").into());
            }
            "ime" | "inputmethod" => self.ime_report(rest),
            "key" => self.cmd_key_probe(),
            "find" => {
                self.start_find_prompt();
                self.seed_prompt(rest);
            }
            "menu" => self.open_menu_at_cursor(),
            "limit" | "speed" | "ratelimit" => self.cmd_limit(rest),
            "sync" | "broadcast" => self.cmd_broadcast(),
            _ => return false,
        }
        true
    }

    /// 一覧を開く動詞と、AI・git・svn の動詞を実行する。該当した場合に true を返す。
    fn run_tool_verb(&mut self, verb: &str, rest: &str) -> bool {
        match verb {
            "count" | "step" => self.start_count(),
            "du" | "diskusage" => self.start_du_here(),
            "palette" => self.start_command_palette(),
            "jump" => self.start_fuzzy_jump(),
            "toggle" => self.start_toggles(),
            // エディタの操作をメモ帳風と vim 風で切り替える。`:vim` は外部のエディタに使うため、別の名前にする。
            "notepad" | "editstyle" | "vimkey" => self.edit_style_command(verb, rest.trim()),
            "files" | "finder" => self.start_file_finder(),
            "recent" | "oldfiles" => self.start_recent_files(),
            "each" => self.run_each(rest),
            "undo" => self.undo_last(),
            "redo" => self.redo_last(),
            "edit" | "e" => self.edit_selected_file(),
            // 名前の一覧をテキストとして編集して改名する。
            "renamelist" => self.start_editor_rename(),
            "preview" => self.toggle_preview(),
            "queue" => self.start_op_queue(),
            // ペインのディレクトリの履歴である。ウィンドウ版の `:history` と同じ機能に合わせる。
            "back" | "history" => self.start_history(),
            "nobom" | "stripbom" => self.start_nobom(),
            "vi" | "vim" | "nvim" => self.edit_in_new_tab(Some(verb)),
            "macro" => self.start_macros(),
            "ssh" => self.start_ssh(),
            "remote" | "sftp" => self.start_scp(ScpDir::BrowsePane),
            "ai" | "chat" => match rest {
                "" => self.open_ai_chat(),
                "commit" => self.start_ai_commit_message(),
                "error" => self.explain_shell_error(),
                "diff" => self.explain_diff(),
                "log" => self.triage_log(),
                // キーワードでない引数は質問として入力欄へ入れ、送信は利用者に任せる。
                q => {
                    if self.ai_ready_for_chat() {
                        self.new_ai_chat_with(q);
                    }
                }
            },
            "aicmd" => {
                if rest.is_empty() {
                    self.start_ai_shell_prompt();
                } else {
                    self.start_ai_shell_cmd(rest);
                }
            }
            "stage" | "add" | "svnadd" => self.git_stage(),
            "unstage" | "reset" => self.git_unstage(),
            // 取り消せない操作のため、git で別の意味を持つ `:checkout` の名前は使わない。
            "discard" | "revert" | "svnrevert" => self.git_discard_prompt(),
            "gitlog" | "svnlog" => self.start_git_log(),
            "log" => self.cmd_log(rest),
            "sessionlog" => self.start_log_prompt(),
            "shellname" | "tabname" => self.start_shell_name_prompt(),
            "gitdiff" | "gdiff" | "svndiff" => self.git_diff_file(),
            "update" | "svnupdate" => self.svn_update(),
            // `:commit` は git と svn のどちらでも使う。どちらかはディレクトリから決める。
            "commit" | "svncommit" => self.commit_prompt(),
            "resolve" | "svnresolve" => self.svn_resolve(),
            "snip" | "snippet" => self.start_snippets(),
            "aicommit" | "commitmsg" => self.start_ai_commit_message(),
            "renamepattern" => self.cmd_rename_pattern(rest),
            "aierror" | "explain" => self.explain_shell_error(),
            "aidiff" | "explaindiff" => self.explain_diff(),
            "ailog" | "logtriage" | "triage" => self.triage_log(),
            "duplicate" | "dup" | "dedup" => self.start_dupes(),
            "theme" | "colorscheme" | "colourscheme" => {
                if rest.is_empty() {
                    self.start_theme_picker();
                } else {
                    self.set_theme_by_name(rest);
                }
            }
            "reload" | "source" => self.reload_config(),
            // F5 と同じく、両方の一覧を読み直す。
            "refresh" | "rescan" => {
                self.reload_both();
                self.message = Some(tr(self.lang, "refreshed", "更新しました").into());
            }
            "where" | "config" => self.show_config_paths(),
            _ => return false,
        }
        true
    }

    /// マーク・移動・作成・転送・削除・調査・属性・書庫の動詞を実行する。該当した場合に true を返す。
    fn run_file_verb(&mut self, verb: &str, rest: &str, args: &[&str]) -> bool {
        match verb {
            "mark" | "select" => self.cmd_mark(rest, true),
            "unmark" | "deselect" => self.cmd_mark(rest, false),
            "cd" | "goto" => {
                if rest.is_empty() {
                    self.start_jump_path();
                } else {
                    let _ = self.cmd_cd(rest);
                }
            }
            "pwd" => self.cmd_pwd(),
            "mkdir" | "md" => self.cmd_mkdir(args),
            "touch" => self.cmd_touch(args),
            // 引数が無ければ反対のペインへ、あれば指定の場所へ転送する。
            "cp" | "copy" => self.cmd_transfer(PendingOp::Copy, rest),
            "mv" | "move" => self.cmd_transfer(PendingOp::Move, rest),
            // `rm` は名前を取らない。名前を無視してマークしたファイルを削除すると、利用者の意図と違うファイルが失われるためである。
            "rm" | "del" | "delete" if !rest.is_empty() => {
                self.message = Some(
                    tr(
                        self.lang,
                        "rm works on the marks, or the file under the cursor. it takes no name",
                        "rm はマークしたファイルかカーソル位置のファイルを削除します。名前は指定できません",
                    )
                    .into(),
                )
            }
            "rm" | "del" | "delete" => self.start_delete(),
            "ls" | "dir" => self.cmd_ls(args),
            "attr" | "stat" => self.show_attributes(),
            "wc" => self.cmd_wc(),
            "head" => self.cmd_peek(cian_core::inspect::End::Head, args),
            "tail" => self.cmd_peek(cian_core::inspect::End::Tail, args),
            "df" => self.cmd_df(args),
            "chmod" => self.set_attr_command(rest),
            "readonly" => match rest {
                "" => self.toggle_readonly_command(),
                "on" => self.set_readonly_command(true),
                "off" => self.set_readonly_command(false),
                _ => self.message = Some(tr(self.lang, "usage: :readonly [on|off]", "使い方: :readonly [on|off]").into()),
            },
            "hash" | "sha256" | "md5" => self.cmd_hash(verb, rest),
            "zip" => self.cmd_zip(args),
            "tar" => self.cmd_tar(args, false),
            // 拡張子は名前から決めるため、`:targz foo.tgz` で `.tgz` を作る。
            "targz" | "tar.gz" => self.cmd_tar(args, true),
            // 展開は形式を自動で判別する。
            "unzip" | "extract" | "untar" => self.extract_selected(),
            _ => return false,
        }
        true
    }

    /// ビューアを操作する動詞と、ウィンドウ版と名前をそろえた動詞を実行する。該当した場合に true を返す。
    fn run_viewer_verb(&mut self, verb: &str, rest: &str, raw: &str) -> bool {
        // `:s` は置換の入力欄、`:g` は一致した行を消し、`:v` は一致した行だけを残す。
        match verb {
            "s" if matches!(self.popup, Popup::Viewer { .. }) => self.start_replace_bar(),
            "g" if matches!(self.popup, Popup::Viewer { .. }) => self.viewer_line_filter(rest, false),
            "v" if matches!(self.popup, Popup::Viewer { .. }) => self.viewer_line_filter(rest, true),
            v if crate::viewer::viewer_answers(v)
                || v.starts_with("s/")
                || v.starts_with("g/")
                || v.starts_with("v/") =>
            {
                // ビューアが開いていなければ、先に開くよう伝える。
                if matches!(self.popup, Popup::Viewer { .. }) {
                    self.run_substitute(raw);
                } else {
                    self.message = Some(
                        tr(
                            self.lang,
                            "that one works on an open file. Enter or F3 first",
                            "これは開いているファイルに適用されます。先に Enter か F3 で開いてください",
                        )
                        .into(),
                    );
                }
            }
            "branch" => self.toggle_branch_view(),
            "bookmark" => self.start_shortcuts(),
            "visual" => self.visual_start(),
            "zoom" => self.toggle_zoom(),
            "forward" => self.pane_go_forward(),
            "local" => self.leave_remote_pane(),
            "tab" => self.ask_new_tab(),
            "tabclose" => {
                if let Some(t) = self.active_file_tabs_mut() {
                    t.close_active();
                }
            }
            "revealos" | "showinfinder" => self.reveal_in_os(),
            "diffedit" => self.open_diff(),
            "lsar" => self.look_inside(),
            "filelog" => self.start_git_log(),
            // 端末版に設定画面は無いため、init.lua を直す手段を伝える。
            "settings" | "prefs" => {
                self.message = Some(
                    tr(
                        self.lang,
                        "no settings screen in a terminal. edit init.lua (`:log` says where it is)",
                        "端末版に設定画面はありません。init.lua を直接編集してください（場所は `:log` で表示します）",
                    )
                    .into(),
                )
            }
            _other => return false,
        }
        true
    }

    /// 入力欄に、コマンドの引数を最初から入れておく。
    fn seed_prompt(&mut self, rest: &str) {
        if !rest.is_empty() {
            if let Popup::TextInput { buffer, cursor, .. } = &mut self.popup {
                *buffer = rest.to_string();
                *cursor = buffer.chars().count();
            }
        }
    }

    /// `:view` でカーソル位置のファイルを開く。表示モードの切り替えはウィンドウ版にしか無いことを伝える。
    fn cmd_view(&mut self, verb: &str, rest: &str) {
        match (verb, rest) {
            ("view", "") => self.look_inside(),
            _ => {
                self.message = Some(
                    tr(
                        self.lang,
                        "the two looks are the window's. a terminal has one, and :view opens the file under the cursor",
                        "表示モードの切替はウィンドウ版だけの機能です。端末版の :view はカーソル位置のファイルを開きます",
                    )
                    .into(),
                )
            }
        }
    }

    /// 端末から届いたキーをそのまま表示するかを切り替える。
    fn cmd_key_probe(&mut self) {
        self.key_probe = !self.key_probe;
        let mode = if self.kbd_enhanced { tr(self.lang, "enhanced", "拡張方式") } else { tr(self.lang, "legacy", "従来方式") };
        self.message = Some(if self.key_probe {
            trf!(
                self.lang,
                "showing every key as cian receives it. :key again to stop [keyboard: {mode}]",
                "受け取ったキーをそのまま表示します。もう一度 :key で止まります [キーボード: {mode}]"
            )
        } else {
            tr(self.lang, "key report off", "キーの表示を止めました").to_string()
        });
    }

    /// `:limit 2M` でサーバーとの転送速度の上限を設定し、`off` で外し、引数が無ければ今の上限を表示する。
    fn cmd_limit(&mut self, rest: &str) {
        match rest {
            "" => {
                let ja = self.lang == Lang::Ja;
                self.message = Some(match (self.transfer_limit, ja) {
                    (Some(b), true) => {
                        format!("転送速度の上限: {}。:limit off で解除", rate_text(b))
                    }
                    (Some(b), false) => {
                        format!("transfer limit: {}. :limit off to remove", rate_text(b))
                    }
                    (None, true) => "転送速度の上限なし。:limit 2M で設定".to_string(),
                    (None, false) => "no transfer limit. :limit 2M to set one".to_string(),
                });
            }
            arg => match parse_rate(arg) {
                Some(b) => {
                    self.transfer_limit = Some(b);
                    self.message = Some(if self.lang == Lang::Ja {
                        format!("転送速度の上限: {}", rate_text(b))
                    } else {
                        format!("transfer limit: {}", rate_text(b))
                    });
                }
                // 読めない値は `off` と区別する。打ち間違いで上限が外れないようにするためである。
                None if matches!(arg.trim().to_lowercase().as_str(), "off" | "none" | "0") => {
                    self.transfer_limit = None;
                    self.message = Some(
                        tr(self.lang, "transfer limit removed", "転送速度の上限を解除").into(),
                    );
                }
                None => {
                    self.message = Some(if self.lang == Lang::Ja {
                        format!("{arg} は読めません。:limit 2M | 500k | off の形で指定してください")
                    } else {
                        format!("{arg}? use :limit 2M | 500k | off")
                    })
                }
            },
        }
    }

    /// 端末のタブの全ペインへ同じ入力を送るかを切り替える。
    fn cmd_broadcast(&mut self) {
        self.focus(FocusedPane::Shell);
        let on = self.shell.toggle_broadcast();
        self.message = Some(match (on, self.lang == Lang::Ja) {
            (true, true) => {
                "⇄ シンクロ入力 ON。このタブの全ペインに入力が届きます".to_string()
            }
            (true, false) => {
                "⇄ synchronize ON. input goes to all panes in this tab".to_string()
            }
            (false, true) => "シンクロ入力 OFF".to_string(),
            (false, false) => "synchronize off".to_string(),
        });
    }

    /// 決まりに従って一括で改名する。引数が無ければ入力欄を開き、あれば確認の一覧を作る。
    fn cmd_rename_pattern(&mut self, rest: &str) {
        if rest.is_empty() {
            self.start_bulk_rename();
        } else {
            let targets = self.target_paths();
            if targets.is_empty() {
                self.message = Some(tr(self.lang, "nothing selected to rename", "リネーム対象がありません").into());
            } else {
                self.build_bulk_rename(&targets, rest);
            }
        }
    }

    /// `:hash md5` と `:md5` のどちらでも、選んだファイルのハッシュを求める。
    fn cmd_hash(&mut self, verb: &str, rest: &str) {
        let spec = if verb == "hash" { rest } else { verb };
        match cian_core::attrs::HashKind::parse(spec) {
            Some(k) => self.start_hash(k),
            None => {
                self.message = Some(if self.lang == Lang::Ja {
                    format!("{} は扱えません。md5 か sha256 を指定してください", spec)
                } else {
                    format!("unknown hash: {} (md5 or sha256)", spec)
                })
            }
        }
    }

    /// `pwd` の処理で、アクティブなペインのディレクトリを表示し、別の場所に貼れるようにクリップボードへ入れる。
    pub(crate) fn cmd_pwd(&mut self) {
        let Some(p) = self.active_pane() else {
            self.message = Some(tr(self.lang, "no active pane", "アクティブなペインがありません").into());
            return;
        };
        let path = p.cwd.display().to_string();
        if let Some(cb) = self.clipboard.as_mut() {
            let _ = cb.set_text(path.clone());
        }
        self.message = Some(trf!(self.lang, "{}  (copied)", "{}  （コピーしました）", path));
    }

    /// `:mark <glob>` と `:unmark <glob>` の処理で、名前が一致する項目にマークを付けるか外す。
    /// `*` と `?` を使え、大文字と小文字は区別しない。パターンが無い場合は、すべての項目が対象になる。
    pub(crate) fn cmd_mark(&mut self, pattern: &str, mark: bool) {
        let pat = pattern.trim();
        let Some(p) = self.active_pane_mut() else { return };
        let mut n = 0usize;
        for i in 0..p.entries.len() {
            if pat.is_empty() || glob_match(pat, &p.entries[i].name) {
                let was = p.is_marked(i);
                if mark && !was {
                    p.set_mark_at(i);
                    n += 1;
                } else if !mark && was {
                    p.toggle_mark_at(i);
                    n += 1;
                }
            }
        }
        self.message = Some(if mark {
            trf!(self.lang, "marked: {}", "{} 件をマークしました", n)
        } else {
            trf!(self.lang, "unmarked: {}", "{} 件のマークを外しました", n)
        });
    }

    /// `cd <path>` の処理で、入力欄のダイアログを出さずにディレクトリへ移る。
    pub(crate) fn cmd_cd(&mut self, arg: &str) -> Result<()> {
        // シェルと同じ `cd -`・`cd ..`・`cd ~` を受け付け、ほかはパスとして扱う。
        let target = match arg {
            "-" => self.active_pane().and_then(|p| p.history.get(1).cloned()),
            _ => Some(expand_path(arg)),
        };
        let Some(target) = target else {
            self.message = Some(tr(self.lang, "no previous directory", "直前のディレクトリがありません").into());
            return Ok(());
        };
        if !target.is_dir() {
            self.message = Some(if self.lang == crate::theme::Lang::Ja {
            format!("ディレクトリではありません: {}", target.display())
        } else {
            format!("not a directory: {}", target.display())
        });
            return Ok(());
        }
        if let Some(p) = self.active_pane_mut() {
            p.jump_to(target.clone())?;
        }
        self.message = Some(format!("→ {}", target.display()));
        Ok(())
    }

    /// `mkdir <name>` と `mkdir -p a/b/c` の処理で、アクティブなペインのディレクトリに作る。
    pub(crate) fn cmd_mkdir(&mut self, args: &[&str]) {
        let parents = args.contains(&"-p");
        let names: Vec<&str> = args.iter().copied().filter(|a| !a.starts_with('-')).collect();
        if names.is_empty() {
            self.message = Some(tr(self.lang, "usage: :mkdir [-p] <name>", "使い方: :mkdir [-p] <名前>").into());
            return;
        }
        let Some(cwd) = self.cwd() else { return };
        let mut made = 0;
        for name in &names {
            match cian_core::ops::make_dir(&cwd, name, parents) {
                Ok(_) => made += 1,
                Err(e) => {
                    self.message = Some(format!("mkdir: {}", e));
                    break;
                }
            }
        }
        if made > 0 {
            self.reload_active();
            if self.message.is_none() {
                self.message = Some(if self.lang == crate::theme::Lang::Ja {
            format!("mkdir: {} を作成しました", made)
        } else {
            format!("mkdir: created {}", made)
        });
            }
        }
    }

    /// `:touch` の処理で、名前があれば空のファイルを作り、無ければ選択した項目の更新日時を今にする。
    /// ディレクトリも対象にするため、日時は `ops::touch_now` で変える。ファイルを開く方法では変えられない。
    pub(crate) fn cmd_touch(&mut self, args: &[&str]) {
        let names: Vec<&str> = args.iter().copied().filter(|a| !a.starts_with('-')).collect();
        if names.is_empty() {
            let paths = self.target_paths();
            if paths.is_empty() {
                self.message = Some(tr(self.lang, "nothing selected", "選択されていません").into());
                return;
            }
            let (ok, err) = self.apply_to_each(&paths, |p| cian_core::ops::touch_now(p));
            self.reload_both();
            let what = tr(self.lang, "timestamp", "日時を更新");
            self.message = Some(self.each_report(what, ok, paths.len(), err));
            return;
        }
        let Some(cwd) = self.cwd() else { return };
        let mut n = 0;
        for name in &names {
            // 元からあるファイルは、取り消しの記録に入れない。入れると、取り消したときに中身ごと消える。
            // リンク先の無いシンボリックリンクも、元からあるものとして扱う。
            let new = std::fs::symlink_metadata(cwd.join(name)).is_err();
            match cian_core::ops::touch(&cwd, name) {
                Ok(path) => {
                    n += 1;
                    if new {
                        self.record_undo(UndoAction::Created { path });
                    }
                }
                Err(e) => {
                    self.message = Some(format!("touch: {}", e));
                    break;
                }
            }
        }
        if n > 0 {
            self.reload_active();
            if self.message.is_none() {
                self.message = Some(trf!(self.lang, "touch: {}", "touch: {} 件", n));
            }
        }
    }

    /// `cp` と `mv` の処理である。引数が無ければ、選択した項目を反対のペインへ送る。
    /// 引数は送り先のディレクトリで、項目が1つなら新しいパスも指定できる。
    pub(crate) fn cmd_transfer(&mut self, op: PendingOp, arg: &str) {
        if arg.is_empty() {
            self.start_transfer(op);
            return;
        }
        let targets = self.target_paths();
        if targets.is_empty() {
            self.message = Some(tr(self.lang, "nothing to operate on", "操作する対象がありません").into());
            return;
        }
        let dest = expand_path(arg);
        if dest.is_dir() {
            self.confirm_transfer(op, targets, dest);
            return;
        }
        // 既存のディレクトリでない場合は、項目が1つで、親ディレクトリがあるときだけ、指定のパスへ送る。
        if targets.len() != 1 {
            self.message = Some(if self.lang == crate::theme::Lang::Ja {
            format!("ディレクトリではありません: {}", dest.display())
        } else {
            format!("not a directory: {}", dest.display())
        });
            return;
        }
        let parent_ok = dest.parent().map(|p| p.as_os_str().is_empty() || p.is_dir()).unwrap_or(false);
        if !parent_ok {
            self.message = Some(if self.lang == crate::theme::Lang::Ja {
            format!("そのようなディレクトリはありません: {}", dest.display())
        } else {
            format!("no such directory: {}", dest.display())
        });
            return;
        }
        let src = &targets[0];
        let res = match op {
            PendingOp::Move => std::fs::rename(src, &dest).map_err(anyhow::Error::from),
            PendingOp::Copy => cian_core::ops::copy_one(src, dest.parent().unwrap_or(&dest), Conflict::Overwrite)
                .and_then(|_| {
                    // `copy_one` は元の名前で置くため、別の名前の指定がある場合は改名する。
                    let landed = dest.parent().unwrap_or(&dest).join(src.file_name().unwrap_or_default());
                    if landed != dest { std::fs::rename(&landed, &dest)?; }
                    Ok(())
                }),
        };
        match res {
            Ok(_) => {
                self.reload_both();
                self.message = Some(format!("{} → {}", if op == PendingOp::Move { "mv" } else { "cp" }, dest.display()));
            }
            Err(e) => self.message = Some(format!("{}: {}", if op == PendingOp::Move { "mv" } else { "cp" }, e)),
        }
    }

    /// `ls` の処理で、一覧の全項目の属性を表示する。`ls -a` は隠しファイルの表示を切り替える。
    pub(crate) fn cmd_ls(&mut self, args: &[&str]) {
        // `-a` が無い場合は、メニューの属性と同じダイアログを、一覧の全項目について `ls -l` のように開く。
        if args.iter().any(|a| a.starts_with('-') && a.contains('a')) {
            self.toggle_hidden();
            return;
        }
        let paths: Vec<PathBuf> = match self.active_pane() {
            Some(p) => p.entries.iter().filter(|e| !e.is_parent).map(|e| e.path.clone()).collect(),
            None => Vec::new(),
        };
        if paths.is_empty() {
            self.message = Some(tr(self.lang, "empty directory", "空のディレクトリです").into());
            return;
        }
        // 件数は属性のダイアログと同じ 40 件までとする。ダイアログは送れないため、残りの件数を最後の行に示す。
        self.open_popup(Popup::Notice { lines: self.attributes_lines(&paths, 40) });
    }
    pub(crate) fn cmd_wc(&mut self) {
        let paths = self.target_paths();
        if paths.is_empty() {
            self.message = Some(tr(self.lang, "nothing selected", "選択されていません").into());
            return;
        }
        let mut lines = vec![[
            pad_left(tr(self.lang, "lines", "行"), 9),
            pad_left(tr(self.lang, "words", "単語"), 9),
            pad_left(tr(self.lang, "bytes", "バイト"), 11),
            format!(" {}", tr(self.lang, "name", "名前")),
        ]
        .join(" "), String::new()];
        let mut tot = cian_core::inspect::Counts::default();
        let mut shown = 0;
        for path in paths.iter().take(30) {
            let name = path.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
            match cian_core::inspect::count(path) {
                Ok(c) => {
                    tot.lines += c.lines;
                    tot.words += c.words;
                    tot.bytes += c.bytes;
                    lines.push(format!("{:>9} {:>9} {:>11}  {}", c.lines, c.words, c.bytes, truncate(&name, 30)));
                    shown += 1;
                }
                Err(e) => lines.push(format!("{:>31}  {}: {}", "", truncate(&name, 20), e)),
            }
        }
        if shown > 1 {
            lines.push(String::new());
            lines.push(trf!(self.lang, "{:>9} {:>9} {:>11}  total", "{:>9} {:>9} {:>11}  合計", tot.lines, tot.words, tot.bytes));
        }
        self.open_popup(Popup::Notice { lines });
    }

    /// `head` と `tail [-n N]` の処理で、選択したファイルの先頭か末尾の N 行を表示する。
    pub(crate) fn cmd_peek(&mut self, end: cian_core::inspect::End, args: &[&str]) {
        let n = parse_dash_n(args).unwrap_or(10);
        let Some(path) = self.active_pane().and_then(|p| p.selected().map(|e| e.path.clone())) else {
            self.message = Some(tr(self.lang, "nothing selected", "選択されていません").into());
            return;
        };
        // 通常のファイル以外は、開く前に断る。名前付きパイプを開くと書く側を待ち続け、
        // `/dev/zero` には終わりが無いためである。
        if let Some(what) = cian_core::attrs::special(&path) {
            self.message = Some(crate::actions::special_reason(self.lang, &path, what));
            return;
        }
        match cian_core::inspect::peek(&path, end, n) {
            Ok(rows) => {
                let which = if end == cian_core::inspect::End::Head { "head" } else { "tail" };
                let name = path.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
                let mut lines = vec![format!("{} -n {}  {}", which, n, name), String::new()];
                lines.extend(rows.into_iter().map(|l| truncate(&l, 200)));
                self.open_popup(Popup::Notice { lines });
            }
            Err(e) => self.message = Some(format!("{}", e)),
        }
    }

    /// `df [-h|-k|-m|-g]` の処理で、アクティブなペインがあるファイルシステムの空き容量を表示する。
    pub(crate) fn cmd_df(&mut self, args: &[&str]) {
        let unit = match args.iter().find(|a| a.starts_with('-')) {
            Some(flag) => match cian_core::inspect::Unit::parse(flag) {
                Some(u) => u,
                None => {
                    self.message = Some(if self.lang == Lang::Ja {
                        format!("df: {} は扱えません。-h -k -m -g のいずれかを指定してください", flag)
                    } else {
                        format!("df: unknown flag {} (try -h -k -m -g)", flag)
                    });
                    return;
                }
            },
            None => cian_core::inspect::Unit::Human,
        };
        let Some(cwd) = self.cwd() else { return };
        match cian_core::inspect::disk_space(&cwd) {
            Ok(s) => {
                let lines = vec![
                    trf!(self.lang, "filesystem holding  {}", "対象のディスク  {}", cwd.display()),
                    String::new(),
                    trf!(self.lang, "total      {}", "全体      {}", unit.format(s.total)),
                    trf!(self.lang, "used       {}   ({}%)", "使用      {}   ({}%)", unit.format(s.used()), s.percent_used()),
                    trf!(self.lang, "available  {}", "空き      {}", unit.format(s.available)),
                ];
                self.open_popup(Popup::Notice { lines });
            }
            Err(e) => self.message = Some(format!("df: {}", e)),
        }
    }

    /// `zip [-e] <name>` の処理で、選択した項目を zip にまとめる。
    /// `-e` を付けると、パスワードを尋ねて AES で暗号化する。
    pub(crate) fn cmd_zip(&mut self, args: &[&str]) {
        let encrypt = args.contains(&"-e") || args.contains(&"-p");
        let name = args.iter().copied().find(|a| !a.starts_with('-'));
        let Some(name) = name else {
            self.message = Some(tr(self.lang, "usage: :zip [-e] <name.zip>", "使い方: :zip [-e] <名前.zip>").into());
            return;
        };
        let sources = self.target_paths();
        if sources.is_empty() {
            self.message = Some(tr(self.lang, "nothing selected to zip", "zip にする対象が選択されていません").into());
            return;
        }
        let Some(cwd) = self.cwd() else { return };
        let mut fname = name.to_string();
        if !fname.to_lowercase().ends_with(".zip") {
            fname.push_str(".zip");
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
        if encrypt {
            // 伏せ字の入力欄でパスワードを受け取り、確定した時点で zip を作る。
            self.open_popup(text_input(
                tr(self.lang, "zip password", "zip のパスワード"),
                tr(self.lang, "password (AES-256; open with 7-Zip, not Explorer):", "パスワード（AES-256。エクスプローラーでは開けないため、7-Zip で開きます）:"),
                String::new(),
                InputKind::ZipPassword { dest, sources },
            ));
        } else {
            self.start_zip(dest, sources, None);
        }
    }

    /// 別のスレッドで zip を作り始める。コピーなどと同じく、進み具合の表示と中止ができる。
    pub(crate) fn start_zip(&mut self, dest: PathBuf, sources: Vec<PathBuf>, password: Option<String>) {
        self.start_op("zipping", move |ctl| {
            cian_core::archive::create_zip(&sources, &dest, password.as_deref(), ctl)
        });
    }

    /// `:tar <name>` と `:targz <name>` の処理で、マークした項目（無ければカーソルの下）を tar にまとめる。
    /// 作る場所はアクティブなペインのディレクトリである。
    pub(crate) fn cmd_tar(&mut self, args: &[&str], gz: bool) {
        let Some(name) = args.iter().copied().find(|a| !a.starts_with('-')) else {
            self.message = Some(
                if gz {
                    tr(self.lang, "usage: :targz <name>", "使い方: :targz <名前>")
                } else {
                    tr(self.lang, "usage: :tar <name>", "使い方: :tar <名前>")
                }
                .to_string(),
            );
            return;
        };
        let sources = self.target_paths();
        if sources.is_empty() {
            self.message = Some(tr(self.lang, "nothing selected to archive", "アーカイブにする対象が選択されていません").into());
            return;
        }
        let Some(cwd) = self.cwd() else { return };
        let mut fname = name.to_string();
        let low = fname.to_lowercase();
        if gz {
            if !(low.ends_with(".tar.gz") || low.ends_with(".tgz")) {
                fname.push_str(".tar.gz");
            }
        } else if !low.ends_with(".tar") {
            fname.push_str(".tar");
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
        self.start_tar(dest, sources, gz);
    }

    /// 別のスレッドで tar を作り始める。zip と同じく、進み具合の表示と中止ができる。
    pub(crate) fn start_tar(&mut self, dest: PathBuf, sources: Vec<PathBuf>, gz: bool) {
        let label = if gz { "tarring gz" } else { "tarring" };
        self.start_op(label, move |ctl| cian_core::archive::create_tar(&sources, &dest, gz, ctl));
    }

    /// 右クリックの「圧縮」から、選択した項目をまとめる書庫の名前を尋ねる。
    /// 確定すると [`Self::finish_text_input`] が書庫を作る。
    pub(crate) fn prompt_compress(&mut self, kind: CompressKind) {
        let sources = self.target_paths();
        if sources.is_empty() {
            self.message = Some(tr(self.lang, "nothing selected to compress", "圧縮対象がありません").into());
            return;
        }
        // 初めの名前は、選択が1つなら拡張子を除いた名前、複数ならディレクトリの名前にする。
        let default = sources
            .first()
            .filter(|_| sources.len() == 1)
            .and_then(|p| p.file_stem().and_then(|s| s.to_str()).map(|s| s.to_string()))
            .or_else(|| self.active_pane().and_then(|p| p.cwd.file_name().and_then(|n| n.to_str()).map(|s| s.to_string())))
            .unwrap_or_else(|| "archive".to_string());
        let ext = match kind {
            CompressKind::Zip | CompressKind::ZipEnc => ".zip",
            CompressKind::TarGz => ".tar.gz",
        };
        self.open_popup(text_input(
            tr(self.lang, "compress", "圧縮"),
            trf!(self.lang, "archive name (adds {}):", "アーカイブの名前（{} を付けます）:", ext),
            default,
            InputKind::CompressName { kind, sources },
        ));
    }

    /// `!cmd` の処理で、コマンドをシェルパネルで実行する。
    /// `%` は選択したパス、`%f` は今のファイル、`%d` はディレクトリに置き換える。
    pub(crate) fn run_bang(&mut self, cmd: &str) {
        let cmd = cmd.trim();
        if cmd.is_empty() {
            self.message = Some(tr(self.lang, "usage: :!<command>   (% = selection, %f = file, %d = dir)", "使い方: :!<コマンド>   (% = 選択, %f = ファイル, %d = ディレクトリ)").into());
            return;
        }
        let pane = self.active_pane();
        let cwd = pane.map(|p| p.cwd.display().to_string()).unwrap_or_default();
        let file = pane
            .and_then(|p| p.selected().map(|e| e.path.display().to_string()))
            .unwrap_or_default();
        let sel: Vec<String> = pane
            .map(|p| p.target_paths())
            .unwrap_or_default()
            .iter()
            .map(|p| shell_quote(&p.display().to_string()))
            .collect();
        let sel = sel.join(" ");

        // 長い記号から置き換える。`%` を先に置き換えると、`%f` と `%d` が崩れるためである。
        let expanded = cmd
            .replace("%f", &shell_quote(&file))
            .replace("%d", &shell_quote(&cwd))
            .replace('%', &sel);
        self.run_in_shell(expanded);
    }
}
