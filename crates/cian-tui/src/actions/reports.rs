//! 設定の場所・状態・版などの報告を表示する。

use super::*;

impl App {
    /// `:where` — show exactly which config files cian is reading and writing.
    /// The one question this answers: when an edit "isn't reflected", which
    /// `shortcuts.lua` (or init.lua …) is cian actually using? A portable copy
    /// next to the executable silently wins over `~/.config/cian`.
    pub(crate) fn show_config_paths(&mut self) {
        let lines = self.config_report_lines();
        self.open_popup(Popup::Notice { lines });
    }

    /// Which config files cian resolves, where the log is going, and the
    /// environment that decides both. Split out of `show_config_paths` so
    /// `:log` can put it under the version block without a second copy.
    pub(crate) fn config_report_lines(&self) -> Vec<String> {
        let mut lines: Vec<String> = Vec::new();
        let portable = cian_lua::is_portable();
        lines.push(format!(
            "portable mode: {}",
            if portable { "YES — files next to the .exe win over ~/.config/cian" } else { "no" }
        ));
        lines.push(String::new());
        // Each config file: the path cian resolves for reading, and its status.
        for name in cian_lua::CONFIG_FILES {
            let p = cian_lua::config_read_path(name);
            let (path_str, status) = match &p {
                Some(p) if p.exists() => {
                    // For shortcuts.lua, check it actually parses — a bad
                    // hand-edit is otherwise ignored in silence.
                    let st = if name == "shortcuts.lua" {
                        match cian_lua::shortcuts::load(p) {
                            Ok(n) => format!("loaded, {} entr{}", n.len(), if n.len() == 1 { "y" } else { "ies" }),
                            Err(e) => format!("PARSE ERROR: {}", e),
                        }
                    } else {
                        "present".into()
                    };
                    (p.display().to_string(), st)
                }
                Some(p) => (p.display().to_string(), "not present".into()),
                None => ("(unresolved)".into(), String::new()),
            };
            lines.push(format!("{} {}", pad_to(&format!("{}:", name), 14), path_str));
            if !status.is_empty() {
                lines.push(format!("               → {}", status));
            }
        }
        lines.push(String::new());
        // Where diagnostics are going, and whether they are going anywhere.
        //
        // Asked here because this is the command someone runs when nothing is
        // where they expected it, and because the answer may not be the path
        // they asked for: a `CIAN_LOG` that cannot be written to falls back to
        // the temp directory rather than to silence. An evening was lost to a
        // log that was being written to a Desktop folder which, on a machine
        // whose Desktop is OneDrive's, does not exist.
        match cian_core::log::destination() {
            Some(p) => {
                let asked = std::env::var("CIAN_LOG").unwrap_or_default();
                lines.push(format!("log:             {}", p.display()));
                if !asked.is_empty() && std::path::Path::new(&asked) != p.as_path() {
                    lines.push(format!("               → asked for {asked}, which could not be written"));
                }
            }
            None => lines.push("log:             off (`:log on` starts one, CIAN_LOG=<file> from startup)".into()),
        }
        lines.push(String::new());
        lines.push(format!(
            "exe dir:         {}",
            cian_lua::exe_dir().map(|p| p.display().to_string()).unwrap_or_else(|| "?".into())
        ));
        lines.push(format!(
            "user config dir: {}",
            cian_lua::user_config_dir().map(|p| p.display().to_string()).unwrap_or_else(|| "?".into())
        ));
        // The home confusion: a stray HOME (Git Bash/MSYS) redirects ~/.config.
        let home = std::env::var("HOME").unwrap_or_default();
        let up = std::env::var("USERPROFILE").unwrap_or_default();
        if !home.is_empty() {
            lines.push(format!("HOME=           {}", home));
        }
        if !up.is_empty() {
            lines.push(format!("USERPROFILE=    {}", up));
        }
        if !home.is_empty() && !up.is_empty() && home != up {
            lines.push("note: HOME differs from USERPROFILE — cian uses HOME for ~/.config/cian.".into());
        }
        lines
    }

    /// `:log` — the one thing to type when something is wrong.
    ///
    /// **「ログをとってくれ」that is the sentence**, so this is the verb
 /// (his call). It used to take seven: `:where` `:version`
    /// `:key` `:ime` `:image` `:legacy` `:enhanced`, each answering a third of
    /// the question, and knowing which one to type was the hard part. They
    /// still work — a hand that knows `:where` should not be told it is wrong
    /// — but this is the one in the palette and the manual.
    ///
    ///   `:log`          what this build is, where it reads from, what the
    ///                   terminal can do — and a copy on disk to send
    ///   `:log on`       start writing diagnostics (no restart)
    ///   `:log <path>`   the same, somewhere you choose
    ///   `:log off`      stop
    pub(crate) fn cmd_log(&mut self, rest: &str) {
        match rest.trim() {
            "" => self.show_state_report(),
            "off" => {
                self.message = Some(match cian_core::log::stop() {
                    Some(p) => format!("{} — {}", tr(self.lang, "log off", "ログを止めました"), p.display()),
                    None => tr(self.lang, "the log was already off", "ログはもともとオフです").into(),
                });
            }
            arg => {
                let asked = (arg != "on").then(|| expand_path(arg));
                match cian_core::log::start(asked.as_deref()) {
                    // Where it *went*, which is not always where it was asked
                    // for: a path that cannot be written to falls back to the
                    // temp directory rather than to silence.
                    Ok(p) => {
                        self.message =
                            Some(format!("{} → {}", tr(self.lang, "log on", "ログを開始しました"), p.display()))
                    }
                    Err(e) => self.message = Some(format!("{}: {e}", tr(self.lang, "log", "ログ"))),
                }
            }
        }
    }

    /// Everything someone would have to ask for one question at a time.
    ///
    /// Written to a file as well as shown, because the reason to look at this
    /// is that somebody asked what build you are on — and a screenshot of a
    /// terminal is a worse answer than a file. The last line says where it
    /// went, or why it could not be written.
    pub(crate) fn show_state_report(&mut self) {
        let mut lines = vec![crate::version_text()];
        // What the terminal said it can do. "Images do not show" has two very
        // different causes: no protocol offered (half-blocks, which should
        // still appear), and a protocol offered that then draws nothing.
        lines.push(format!(
            "{} {}",
            pad_to("images:", 16),
            match self.gfx_picker.as_ref() {
                Some(p) => format!("{:?}", p.protocol_type()),
                None => tr(self.lang, "half-blocks (no protocol offered)", "半角ブロック（プロトコルなし）")
                    .to_string(),
            }
        ));
        // The two that answer "that shortcut does nothing on my machine".
        lines.push(format!(
            "{} {}",
            pad_to("keyboard:", 16),
            if self.kbd_enhanced { "enhanced" } else { "legacy" }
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

        // The copy to send. One fixed name: a second `:log` overwrites it,
        // which is what someone taking two readings of the same fault wants.
        //
        // **The line goes second, not last.** In a real terminal this report
        // is taller than the popup — the config paths alone are eight lines
        // of absolute path — so the end of it is cut off. The path to the
        // file you were told to send is the one line that must not be.
        let file = std::env::temp_dir().join("cian-state.txt");
        let saved = match std::fs::write(&file, lines.join("\n") + "\n") {
            Ok(()) => format!("{} {}", tr(self.lang, "saved to", "保存しました:"), file.display()),
            Err(e) => format!("{} {}: {e}", tr(self.lang, "could not save to", "保存できませんでした:"), file.display()),
        };
        lines.insert(1, saved);
        self.open_popup(Popup::Notice { lines });
    }

    // ------- Shortcuts -------
    pub(crate) fn start_shortcuts(&mut self) {
        self.open_popup(Popup::Shortcuts {
            entries: self.shortcuts.entries.clone(),
            cursor: 0,
            path: Vec::new(),
        });
    }

    /// Re-open the shortcuts popup at `path`/`cursor` from the saved store (used
    /// after an add/edit/delete so the view reflects the change).
    /// Write the bookmarks out and put the list back on screen — or say why
    /// it could not be written.
    ///
    /// One function because there were three copies of this and only one of
    /// them reported a failure: adding a bookmark said "save failed", while
    /// deleting one and making a group silently did not persist. A bookmark
    /// is something the user made, not a preference — losing one quietly is
    /// worse than an interruption.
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
                        tr(self.lang, "the bookmarks could not be saved:", "ブックマークを保存できませんでした:")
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

    /// `:image` — draw pictures with the terminal's own protocol, or with
    /// half-blocks.
    ///
    /// A terminal can advertise a protocol and then show nothing: the escape
    /// sequences go out through the same pipe as the rest of the drawing, and
    /// whatever swallowed them is invisible from in here. Rather than leave
    /// someone with no pictures at all, this turns the offer down. Remembered
    /// between sessions, since a terminal that did it once will do it again.
    pub(crate) fn toggle_image_protocol(&mut self) {
        // auto → iterm2 → kitty → sixel → half-blocks → auto. A terminal can
        // be wrong about itself: iTerm2 answering the kitty query and then
        // drawing nothing is what this is for, and its own protocol is one
        // step away rather than a config file away.
        let next = match state_get("images").as_deref() {
            None | Some("auto") => "iterm2",
            Some("iterm2") => "kitty",
            Some("kitty") => "sixel",
            Some("sixel") => "blocks",
            _ => "auto",
        };
        let _ = state_set("images", next); // 画面の形は次の行で言う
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

    /// `:version` — which build is running.
    ///
    /// Unanswerable from inside a session until it existed, and a cian left
    /// open across a rebuild looks exactly like a fix that did not work.
    pub(crate) fn show_version(&mut self) {
        // What the terminal said it can do, because "images do not show" has
        // two very different causes — a terminal that offered no picture
        // protocol (half-blocks, and they should still appear) and one that
        // offered a protocol that then draws nothing.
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
