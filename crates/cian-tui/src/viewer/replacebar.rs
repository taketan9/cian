//! 置換のバーと、新しいファイル・名前を付けて保存・外部のエディタ・Mermaid を扱う。

use super::*;

impl App {
    /// `:r` で、直前の検索で見つけた語の置換を始める。入力欄は `s/<検索した語>/` の形で開く。
    /// 利用者は置換後の語だけを入力する。末尾に `c` を付けると1件ずつ確認する。
    pub(crate) fn start_search_replace(&mut self) {
        if !matches!(self.popup, Popup::Viewer { editable: true, .. }) {
            return;
        }
        let q = if let Popup::Viewer { find_query, .. } = &self.popup {
            find_query.clone().filter(|q| !q.is_empty())
        } else {
            None
        };
        match q {
            Some(q) => {
                // 区切りの文字には、検索した語に無い字を選ぶ。語に `/` があると、置換の式の区切りが壊れるためである。
                let d = ['/', '#', '@', '!', '%', ',']
                    .into_iter()
                    .find(|c| !q.contains(*c))
                    .unwrap_or('/');
                if let Popup::Viewer { sub_input, .. } = &mut self.popup {
                    *sub_input = Some(format!("s{d}{q}{d}"));
                }
                self.message = Some(tr(self.lang,
                    "type the replacement. add c before Enter to confirm each one",
                    "置換後の文字を入力してください。末尾に c を足すと1件ずつ確認します").into());
            }
            None => {
                self.message = Some(tr(self.lang,
                    "search with / first, then :r replaces what it found",
                    "先に / で検索してください。:r で、見つかった語を置換します").into());
            }
        }
    }

    /// Ctrl+H と `:replace` で、置換の欄を開く。2つの入力欄と3つの切り替えを、`:` や `/` と同じ行に出す。
    /// 本文を隠すダイアログにすると、置き換わる場所を見ながら操作できなくなる。
    pub(crate) fn start_replace_bar(&mut self) {
        if !matches!(self.popup, Popup::Viewer { editable: true, .. }) {
            self.message = Some(
                tr(self.lang, "this file cannot be edited", "このファイルは編集できません").into(),
            );
            return;
        }
        // 直前の検索の語を、置換前の欄に入れておく。検索したばかりの語を置き換える場合が多いためである。
        let seed = match &self.popup {
            Popup::Viewer { find_query: Some(q), .. } => q.clone(),
            _ => String::new(),
        };
        if let Popup::Viewer { replace, editing, visual, .. } = &mut self.popup {
            *editing = false;
            *visual = None;
            *replace = Some(Box::new(crate::ReplaceBar { find: seed, ..Default::default() }));
        }
    }

    pub(super) fn replace_bar_key(&mut self, key: KeyEvent) -> Result<()> {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let alt = key.modifiers.contains(KeyModifiers::ALT);
        let shift = key.modifiers.contains(KeyModifiers::SHIFT);
        match key.code {
            KeyCode::Esc => {
                if let Popup::Viewer { replace, .. } = &mut self.popup {
                    *replace = None;
                }
            }
            // Tab と上下の矢印で、2つの入力欄を行き来する。置換の欄が開いている間は、ペインの移動には使わない。
            KeyCode::Tab | KeyCode::BackTab | KeyCode::Down | KeyCode::Up => {
                if let Popup::Viewer { replace: Some(r), .. } = &mut self.popup {
                    r.in_with = !r.in_with;
                }
            }
            // Enter は次の一致を置き換えて止まり、Shift+Enter は全部の一致を置き換える。
            KeyCode::Enter if shift => self.replace_bar_run(true),
            KeyCode::Enter => self.replace_bar_run(false),
            // 切り替えには Ctrl ではなく Alt を使う。文字だけのキーは入力に使い、Ctrl は届かない端末があるためである。
            // Alt+n は、置き換えずに次の一致へ移動する。
            KeyCode::Char(c) if alt => {
                let mut find_only = false;
                if let Popup::Viewer { replace: Some(r), .. } = &mut self.popup {
                    match c.to_ascii_lowercase() {
                        // 1つのキーで、入力した字のまま、ワイルドカード、正規表現の順に切り替える。
                        // 切り替えを2つに分けると、ワイルドカードと正規表現を同時に選べてしまう。
                        'r' => {
                            r.pattern = match r.pattern {
                                Pat::Plain => Pat::Wildcard,
                                Pat::Wildcard => Pat::Regex,
                                Pat::Regex => Pat::Plain,
                            }
                        }
                        'c' => r.case_sensitive = !r.case_sensitive,
                        'w' => r.word = !r.word,
                        'n' => find_only = true,
                        _ => {}
                    }
                }
                if find_only {
                    self.replace_bar_find_next();
                }
            }
            KeyCode::Backspace => {
                if let Popup::Viewer { replace: Some(r), .. } = &mut self.popup {
                    let f = if r.in_with { &mut r.with } else { &mut r.find };
                    f.pop();
                }
            }
            KeyCode::Char(c) if !ctrl => {
                if let Popup::Viewer { replace: Some(r), .. } = &mut self.popup {
                    let f = if r.in_with { &mut r.with } else { &mut r.find };
                    f.push(c);
                }
            }
            _ => {}
        }
        Ok(())
    }

    /// 置換の欄の内容から置換の式を作る。式にできない場合は、理由を表示して None を返す。
    pub(super) fn replace_bar_sub(&mut self) -> Option<cian_core::substitute::Substitution> {
        let Popup::Viewer { replace: Some(r), .. } = &self.popup else { return None };
        match cian_core::substitute::from_fields(
            &r.find,
            &r.with,
            r.pattern,
            r.case_sensitive,
            r.word,
        ) {
            Ok(s) => Some(s),
            Err(e) => {
                self.message = Some(e);
                None
            }
        }
    }

    /// 一致が無いことを表示する。正規表現の `*` が原因と考えられる場合は、書き方の候補も添える。
    /// `crm*ne` で `crmaine` を探した利用者が、置換の故障と受け取るのを防ぐためである。
    pub(super) fn say_no_matches(&mut self) {
        let hint = match &self.popup {
            Popup::Viewer { replace: Some(r), .. } if r.pattern == Pat::Regex => {
                cian_core::substitute::star_hint(&r.find)
            }
            _ => None,
        };
        self.message = Some(match hint {
            Some(fixed) if self.lang == Lang::Ja => format!(
                "該当なし。正規表現の * は「直前の文字の繰り返し」です。任意の文字列なら {fixed}"
            ),
            Some(fixed) => format!(
                "no matches. in a regex `*` repeats the character before it; for any text, {fixed}"
            ),
            None => tr(self.lang, "no matches", "該当なし").into(),
        });
    }

    /// Alt+n で、置き換えずに次の一致へ移動する。
    pub(super) fn replace_bar_find_next(&mut self) {
        let Some(sub) = self.replace_bar_sub() else { return };
        let Popup::Viewer { view, line, col, .. } = &self.popup else { return };
        let hits = cian_core::substitute::find(&sub, &view.lines, None);
        let (l, c) = (*line, *col);
        let next = hits
            .iter()
            .find(|h| h.line > l || (h.line == l && h.start > c))
            .or_else(|| hits.first())
            .cloned();
        match next {
            Some(h) => {
                if let Popup::Viewer { line, col, goal, .. } = &mut self.popup {
                    *line = h.line;
                    *col = h.start;
                    *goal = h.start;
                }
                self.scroll_viewer_to_cursor();
            }
            None => self.say_no_matches(),
        }
    }

    /// 置換を実行する。`all` が true の場合は全部を、false の場合は次の1件を置き換える。
    pub(super) fn replace_bar_run(&mut self, all: bool) {
        let Some(sub) = self.replace_bar_sub() else { return };
        let Popup::Viewer { view, line, col, .. } = &self.popup else { return };
        let hits = cian_core::substitute::find(&sub, &view.lines, None);
        if hits.is_empty() {
            self.say_no_matches();
            return;
        }
        if all {
            let n = hits.len();
            self.apply_substitution(&hits);
            self.message = Some(if self.lang == Lang::Ja {
                format!("{n} 件置換しました")
            } else {
                format!("replaced {n} occurrence(s)")
            });
            return;
        }
        // 1件ずつの場合は、カーソルから後ろの最初の一致を置き換える。
        // カーソルを置換した文字の後ろに置き、次の Enter がファイルの先頭に戻らず続きへ進むようにする。
        let (l, c) = (*line, *col);
        let hit = hits
            .iter()
            .find(|h| h.line > l || (h.line == l && h.start >= c))
            .or_else(|| hits.first())
            .cloned();
        let Some(hit) = hit else { return };
        let to_len = hit.to.chars().count();
        let (hl, hs) = (hit.line, hit.start);
        self.apply_substitution(std::slice::from_ref(&hit));
        if let Popup::Viewer { line, col, goal, .. } = &mut self.popup {
            *line = hl;
            *col = hs + to_len;
            *goal = *col;
        }
        self.scroll_viewer_to_cursor();
        let left = hits.len() - 1;
        self.message = Some(if self.lang == Lang::Ja {
            format!("1 件置換（残り {left} 件、Enter で次へ）")
        } else {
            format!("replaced one. {left} left, Enter for the next")
        });
    }

    /// `:new` で、名前の無い空のファイルを、見ていたペインの中に開く。`:w <名前>` で名前を付けて保存する。
    pub(crate) fn open_scratch_viewer(&mut self) {
        let mut view = cian_core::viewer::View::from_text(String::new(), 0, false);
        // 新規のファイルは、改行で終わる形にする。末尾の改行を元のまま保つ決まりは、既にあるファイルだけに使う。
        // 設定しないと、cian で作ったファイルだけ最後の行に改行が付かない。
        view.trailing_eol = true;
        // 空の行を1つ入れる。行が1つも無いと、カーソルを置く場所が無いためである。
        if view.lines.is_empty() {
            view.lines.push(String::new());
        }
        let mut open = ViewerOpen::new(tr(self.lang, "untitled", "無題").to_string(), view);
        // path と stamp は空のままにする。`:w` が保存先の名前を尋ね、知らない場所へ書かないためである。
        open.source = Vec::new();
        open.editable = true;
        self.popup = open.into_popup();
        self.sync_edit_style();
        self.full_clear = true;
        self.message = Some(
            // メモ帳の方式では、開いた時点で文字を入力できる。`i` を案内すると誤った説明になるため、文を分ける。
            if self.notepad_keys() {
                tr(
                    self.lang,
                    "empty file. type away, Ctrl+S to save it somewhere",
                    "空のファイル。そのまま入力、Ctrl+S で保存",
                )
            } else {
                tr(
                    self.lang,
                    "empty file. i to type, :w <name> to save it somewhere",
                    "空のファイル。i で入力、:w <名前> で保存",
                )
            }
            .into(),
        );
        // 一覧から開いたファイルと同じように、フォーカスのあったペインの中に開く。
        if self.focused != FocusedPane::Shell {
            self.viewer_dock = Some(self.focused);
        }
    }

    /// `:w <名前>` で、内容を `name` に保存し、保存したファイルの編集を続ける。
    /// 相対の名前は、開く前に見ていたペインのフォルダを基準にする。
    pub(crate) fn save_viewer_file_as(&mut self, name: &str) {
        // 基準のフォルダは、選択中のペイン、最後に使ったファイルのペインの順に決める。
        // cian を起動した場所は、利用者が見ている場所と違う場合があるため使わない。
        let base = self
            .active_pane()
            .map(|p| p.cwd.clone())
            .or_else(|| self.last_file_pane_cwd())
            .unwrap_or_default();
        let want = crate::expand_path(name);
        let path = if want.is_absolute() { want } else { base.join(want) };
        if path.is_dir() {
            self.message = Some(if self.lang == Lang::Ja {
                format!("{} はディレクトリです", path.display())
            } else {
                format!("{} is a folder", path.display())
            });
            return;
        }
        if let Some(parent) = path.parent() {
            if !parent.exists() {
                self.message = Some(if self.lang == crate::theme::Lang::Ja {
            format!("そのようなディレクトリはありません: {}", parent.display())
        } else {
            format!("no such folder: {}", parent.display())
        });
                return;
            }
        }
        // 先に名前を設定してから、通常の保存の処理を使う。文字コード・改行・BOM を同じ規則で書き込むためである。
        let title = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| name.to_string());
        if let Popup::Viewer { path: p, title: t, editable, .. } = &mut self.popup {
            *p = path.clone();
            *t = title;
            *editable = true;
        } else {
            return;
        }
        self.save_viewer_file();
        // 新しいファイルが一覧に出るように、両方のペインを読み直す。
        self.reload_both();
        self.note_recent_file(&path);
    }

    /// `:enc` で、ファイルを読む文字コードを選ぶ一覧を開く。
    /// 整形した表示の間は `view.lines` が元の文ではないため、元のファイルの表示に戻すように案内する。
    pub(crate) fn start_viewer_encoding_pick(&mut self) {
        if matches!(self.popup, Popup::Viewer { preview: true, .. }) {
            self.message =
                Some(tr(self.lang, ":preview shows the source first", "先に :preview でソース表示に").into());
            return;
        }
        if !matches!(self.popup, Popup::Viewer { .. }) {
            return;
        }
        let cur = if let Popup::Viewer { view, .. } = &self.popup {
            cian_core::viewer::TextEncoding::ALL
                .iter()
                .position(|enc| *enc == view.encoding)
                .unwrap_or(0)
        } else {
            0
        };
        let viewer = std::mem::replace(&mut self.popup, Popup::None);
        self.popup =
            Popup::EncodingPicker { cursor: cur, target: EncTarget::Viewer(Box::new(viewer)) };
    }

    /// `:edit` で、ファイルを `$VISUAL` か `$EDITOR` のエディタに渡す。
    pub(crate) fn edit_viewer_file_externally(&mut self) {
        if !matches!(self.popup, Popup::Viewer { .. }) {
            return;
        }
        self.edit_viewed_file();
        self.popup = Popup::None;
    }

    /// 文書の mermaid の図を HTML に書き出し、既定のブラウザで開く。端末では図を文字でしか表示できないためである。
    /// 手元に `mermaid.min.js` があれば使い、無ければ CDN から読む。手元にあれば、ネットワークが無くても図が出る。
    pub(crate) fn open_mermaid_in_browser(&mut self) {
        let Popup::Viewer { source, .. } = &self.popup else { return };
        let blocks = cian_core::mermaid::extract_blocks(source);
        if blocks.is_empty() {
            self.message = Some(tr(self.lang, "no mermaid blocks here", "mermaid ブロックがありません").into());
            return;
        }
        let dir = std::env::temp_dir().join("cian-mermaid");
        if let Err(e) = std::fs::create_dir_all(&dir) {
            self.message = Some(if self.lang == Lang::Ja {
                format!("作業用のディレクトリを作成できません: {e}")
            } else {
                format!("cannot create temp dir: {e}")
            });
            return;
        }
        // 手元の mermaid.min.js を優先し、HTML と同じフォルダにコピーする。
        let local = cian_lua::config_read_path("mermaid.min.js").filter(|p| p.exists());
        let script = match &local {
            Some(js) => {
                let _ = std::fs::copy(js, dir.join("mermaid.min.js"));
                "<script src=\"mermaid.min.js\"></script>\n<script>mermaid.initialize({startOnLoad:true});</script>"
                    .to_string()
            }
            None => "<script type=\"module\">import mermaid from \"https://cdn.jsdelivr.net/npm/mermaid@11/dist/mermaid.esm.min.mjs\";mermaid.initialize({startOnLoad:true});</script>".to_string(),
        };
        let html = cian_core::mermaid::page(&blocks, &script);
        let page = dir.join("diagram.html");
        if let Err(e) = std::fs::write(&page, html) {
            self.message = Some(if self.lang == Lang::Ja {
                format!("ページを書き出せません: {e}")
            } else {
                format!("cannot write page: {e}")
            });
            return;
        }
        match os_open(&page) {
            Ok(()) => {
                let how = if local.is_some() { tr(self.lang, "offline", "オフライン") } else { tr(self.lang, "via CDN", "CDN 経由") };
                self.message = Some(if self.lang == crate::theme::Lang::Ja {
            format!("mermaid を {} 件ブラウザで開きました（{how}）", blocks.len())
        } else {
            format!("opened {} mermaid block(s) in the browser ({how})", blocks.len())
        });
            }
            Err(e) => self.message = Some(if self.lang == Lang::Ja {
                format!("開けません: {e}")
            } else {
                format!("open failed: {e}")
            }),
        }
    }
}
