//! 設定の場所・状態・版などの報告を表示する。

use super::*;

impl App {
    /// `:where` で、cian が読み書きする設定ファイルの場所を表示する。直した設定が適用されない原因を調べるためである。
    /// 実行ファイルの隣に設定のコピーがある場合、`~/.config/cian` より優先される。
    pub(crate) fn show_config_paths(&mut self) {
        let lines = self.config_report_lines();
        self.open_popup(Popup::Notice { lines });
    }

    /// 設定ファイルの場所・記録の出力先・関係する環境変数を、表示する行にして返す。
    /// `:where` と `:log` の両方が使う。
    pub(crate) fn config_report_lines(&self) -> Vec<String> {
        let mut lines: Vec<String> = Vec::new();
        // 値の列をそろえるため、見出しの幅を決める。
        let head = |en, ja| pad_to(tr(self.lang, en, ja), 16);
        let portable = cian_lua::is_portable();
        lines.push(trf!(
            self.lang,
            "portable mode: {}",
            "ポータブルモード: {}",
            if portable {
                tr(self.lang, "yes. files next to the .exe win over ~/.config/cian", "はい（実行ファイルの隣の設定を、~/.config/cian より優先します）")
            } else {
                tr(self.lang, "no", "いいえ")
            }
        ));
        lines.push(String::new());
        // 設定ファイルごとに、読み込むパスと状態を並べる。
        for name in cian_lua::CONFIG_FILES {
            let p = cian_lua::config_read_path(name);
            let (path_str, status) = match &p {
                Some(p) if p.exists() => {
                    // shortcuts.lua は、読めるかまで確かめる。手で書き間違えた場合、ほかの画面には理由が出ないためである。
                    let st = if name == "shortcuts.lua" {
                        match cian_lua::shortcuts::load(p) {
                            Ok(n) => trf!(self.lang, "loaded, entries: {}", "読み込みました（{} 件）", n.len()),
                            Err(e) => trf!(self.lang, "PARSE ERROR: {}", "読み込めません: {}", e),
                        }
                    } else {
                        tr(self.lang, "present", "あり").into()
                    };
                    (p.display().to_string(), st)
                }
                Some(p) => (p.display().to_string(), tr(self.lang, "not present", "なし").into()),
                None => (tr(self.lang, "(unresolved)", "（場所が決まりません）").into(), String::new()),
            };
            lines.push(format!("{} {}", pad_to(&format!("{}:", name), 14), path_str));
            if !status.is_empty() {
                lines.push(format!("               → {}", status));
            }
        }
        lines.push(String::new());
        // 診断の記録の実際の出力先を表示する。`CIAN_LOG` で指定した場所と違う場合があるためである。
        // 指定した場所に書けない場合、記録は一時フォルダに出力される。
        match cian_core::log::destination() {
            Some(p) => {
                let asked = std::env::var("CIAN_LOG").unwrap_or_default();
                lines.push(format!("{} {}", head("log:", "ログ:"), p.display()));
                if !asked.is_empty() && std::path::Path::new(&asked) != p.as_path() {
                    lines.push(trf!(self.lang, "               → asked for {asked}, which could not be written", "               → 指定した {asked} には書き込めません"));
                }
            }
            None => lines.push(format!(
                "{} {}",
                head("log:", "ログ:"),
                tr(self.lang, "off (`:log on` starts one, CIAN_LOG=<file> from startup)", "オフ（`:log on` で開始、起動時からは CIAN_LOG=<ファイル>）")
            )),
        }
        lines.push(String::new());
        lines.push(format!(
            "{} {}",
            head("exe dir:", "実行ファイル:"),
            cian_lua::exe_dir().map(|p| p.display().to_string()).unwrap_or_else(|| "?".into())
        ));
        lines.push(format!(
            "{} {}",
            head("user config dir:", "利用者の設定:"),
            cian_lua::user_config_dir().map(|p| p.display().to_string()).unwrap_or_else(|| "?".into())
        ));
        // Git Bash や MSYS が HOME を設定していると、`~/.config` の場所が変わるため、両方の値を表示する。
        let home = std::env::var("HOME").unwrap_or_default();
        let up = std::env::var("USERPROFILE").unwrap_or_default();
        if !home.is_empty() {
            lines.push(format!("HOME=           {}", home));
        }
        if !up.is_empty() {
            lines.push(format!("USERPROFILE=    {}", up));
        }
        if !home.is_empty() && !up.is_empty() && home != up {
            lines.push(tr(self.lang, "note: HOME differs from USERPROFILE. cian uses HOME for ~/.config/cian", "注意: HOME と USERPROFILE が違います。cian は ~/.config/cian の場所に HOME を使います").into());
        }
        lines
    }

    /// `:log` で、版・設定の場所・端末の機能をまとめて表示し、送れるようにファイルにも保存する。
    /// `:log on` と `:log <パス>` は診断の記録を始め、`:log off` は止める。cian の再起動は要らない。
    pub(crate) fn cmd_log(&mut self, rest: &str) {
        match rest.trim() {
            "" => self.show_state_report(),
            "off" => {
                self.message = Some(match cian_core::log::stop() {
                    Some(p) => format!("{}: {}", tr(self.lang, "log off", "ログを止めました"), p.display()),
                    None => tr(self.lang, "the log was already off", "ログは既にオフです").into(),
                });
            }
            arg => {
                let asked = (arg != "on").then(|| expand_path(arg));
                match cian_core::log::start(asked.as_deref()) {
                    // 実際の出力先を表示する。指定した場所に書けない場合は一時フォルダに出力し、指定と違うためである。
                    Ok(p) => {
                        self.message =
                            Some(format!("{} → {}", tr(self.lang, "log on", "ログを開始しました"), p.display()))
                    }
                    Err(e) => self.message = Some(format!("{}: {e}", tr(self.lang, "log", "ログ"))),
                }
            }
        }
    }

    /// 不具合の調査に要る情報（版・画像・キーボード・IME・端末・設定）をまとめて表示する。
    /// 端末の画面を撮った画像より扱いやすいファイルにも保存し、保存先か、保存できない理由を表示に加える。
    pub(crate) fn show_state_report(&mut self) {
        let mut lines = vec![crate::version_text()];
        // 端末が答えた画像の方式を表示する。画像が出ない場合に、2つの原因を見分けるためである。
        // 方式が無い場合は半角ブロックで描く。方式があるのに画像が出ない場合は、端末の側で描けていない。
        lines.push(format!(
            "{} {}",
            pad_to(tr(self.lang, "images:", "画像:"), 16),
            match self.gfx_picker.as_ref() {
                Some(p) => format!("{:?}", p.protocol_type()),
                None => tr(self.lang, "half-blocks (no protocol offered)", "半角ブロック（プロトコルなし）")
                    .to_string(),
            }
        ));
        // キーボードの方式と IME の状態は、「ショートカットが動かない」と言われた場合の手がかりである。
        lines.push(format!(
            "{} {}",
            pad_to(tr(self.lang, "keyboard:", "キーボード:"), 16),
            if self.kbd_enhanced { tr(self.lang, "enhanced", "拡張方式") } else { tr(self.lang, "legacy", "従来方式") }
        ));
        lines.push(format!(
            "{} {}",
            pad_to("ime:", 16),
            match (&self.config.ime, self.ime_on) {
                (None, _) => tr(self.lang, "not configured", "未設定").to_string(),
                (Some(_), Some(true)) => tr(self.lang, "configured, typing", "設定あり・入力中").to_string(),
                (Some(_), Some(false)) => tr(self.lang, "configured, off", "設定あり・オフ").to_string(),
                (Some(_), None) => tr(self.lang, "configured, not switched yet", "設定あり・未切替").to_string(),
            }
        ));
        lines.push(format!("{} {}", pad_to("term:", 16), std::env::var("TERM").unwrap_or_else(|_| "?".into())));
        lines.push(String::new());
        lines.extend(self.config_report_lines());

        // 送るためのファイルを、一時フォルダの同じ名前に毎回上書きする。
        // 保存先は2行目に入れる。報告はダイアログより長くなる場合があり、末尾に置くと画面に出ないためである。
        let file = std::env::temp_dir().join("cian-state.txt");
        let saved = match std::fs::write(&file, lines.join("\n") + "\n") {
            Ok(()) => format!("{} {}", tr(self.lang, "saved to", "保存しました:"), file.display()),
            Err(e) => format!("{} {}: {e}", tr(self.lang, "could not save to", "保存できませんでした:"), file.display()),
        };
        lines.insert(1, saved);
        self.open_popup(Popup::Notice { lines });
    }

    // ショートカットの一覧を開く処理と、保存する処理を下に並べる。
    pub(crate) fn start_shortcuts(&mut self) {
        self.open_popup(Popup::Shortcuts {
            entries: self.shortcuts.entries.clone(),
            cursor: 0,
            path: Vec::new(),
        });
    }

    /// ショートカットを保存して一覧を開き直す。保存できない場合は、理由をダイアログで表示する。
    /// 追加・編集・削除のどれも、保存には `save_shortcuts` を使う。理由が出ないと、次の起動で変更が消えるためである。
    pub(crate) fn save_shortcuts(&mut self, path: Vec<usize>, cursor: usize, said: &str) {
        match self.shortcuts.save() {
            Ok(()) => {
                if !said.is_empty() {
                    self.message = Some(said.to_string());
                }
                self.reopen_shortcuts(path, cursor);
            }
            Err(e) => {
                self.open_popup(Popup::Notice {
                    lines: vec![
                        tr(self.lang, "the shortcuts could not be saved:", "ショートカットを保存できませんでした:")
                            .to_string(),
                        e.to_string(),
                        String::new(),
                        tr(
                            self.lang,
                            "The change is in this session only. `:where` says which file it would go to",
                            "変更はこのセッション限りです。保存場所は `:where` で確認できます",
                        )
                        .to_string(),
                    ],
                })}
        }
    }

    /// `:image` で、画像を描く方式（端末の方式か半角ブロック）を切り替え、次の起動のために保存する。
    /// 端末が対応を名乗っても画像が出ない場合があり、cian からは検出できないため、利用者が選べるようにする。
    pub(crate) fn toggle_image_protocol(&mut self) {
        // 自動 → iTerm2 → Kitty → Sixel → 半角ブロック → 自動 の順に切り替える。
        // iTerm2 が Kitty 方式の問い合わせに答えても描けない場合は、1回の実行で iTerm2 の方式に変えられる。
        let next = match state_get("images").as_deref() {
            None | Some("auto") => "iterm2",
            Some("iterm2") => "kitty",
            Some("kitty") => "sixel",
            Some("sixel") => "blocks",
            _ => "auto",
        };
        let _ = state_set("images", next); // 選んだ方式は、下の `message` で表示する
        self.gfx_picker = image_picker(next);
        self.gfx_failed = false;
        self.preview_gfx = None;
        self.img_proto = None;
        self.full_clear = true;
        self.message = Some(match self.gfx_picker.as_ref() {
            Some(p) => format!(
                "{} {:?} ({})",
                tr(self.lang, "pictures:", "画像:"),
                p.protocol_type(),
                tr(self.lang, ":image for the next one", ":image で次の方式へ"),
            ),
            None => format!(
                "{} ({})",
                tr(self.lang, "pictures: half-blocks", "画像: 半角ブロック"),
                tr(self.lang, ":image for the next one", ":image で次の方式へ"),
            ),
        });
    }

    /// `:version` で、動いているビルドを表示する。
    /// ビルドし直した後も開いたままの古い cian を、直っていない不具合と取り違えないためである。
    pub(crate) fn show_version(&mut self) {
        // 端末が答えた画像の方式も表示する。方式が無い場合は半角ブロックで描く。
        // 方式があるのに画像が出ない場合は、端末の側で描けていないと分かる。
        let gfx = match self.gfx_picker.as_ref() {
            Some(p) => format!("{:?}", p.protocol_type()),
            None => tr(self.lang, "half-blocks (no protocol offered)", "半角ブロック（プロトコルなし）")
                .to_string(),
        };
        self.open_popup(Popup::Notice {
            lines: vec![
                crate::version_text(),
                format!("{}: {}", tr(self.lang, "images", "画像"), gfx),
            ],
        });
    }
}
