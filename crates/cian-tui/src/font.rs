//! `Ctrl+-`・`Ctrl++` で、端末の文字の大きさを1段ずつ変える。共通の制御文字は無いため、
//! `init.lua` の `cian.font{ set = … }` に書いた端末用のコマンドを使い、段の値を保存する。

use super::*;

impl App {
    /// 保存した段の値を返す。値が無いか範囲の外にある場合は、設定の `start` を返す。
    pub(crate) fn font_level_start(cfg: &cian_lua::FontOptions) -> i64 {
        crate::state_get("font_level")
            .and_then(|v| v.parse::<i64>().ok())
            .filter(|v| *v >= cfg.min && *v <= cfg.max)
            .unwrap_or(cfg.start)
    }

    /// 保存した文字の大きさを、起動時に1回だけ端末へ設定する。`set` を書いた場合だけ行う。
    /// `bigger`・`smaller` は相対の指定であり、起動時の大きさが分からないと元の段に戻せないためである。
    pub(crate) fn apply_saved_font(&mut self) {
        let Some(cfg) = self.config.font.clone() else { return };
        let level = Self::font_level_start(&cfg);
        self.font_level = level;
        if cfg.set.is_some() && Some(level) != Some(cfg.start) {
            self.run_font_command(&cfg, level, 0);
        }
    }

    /// `Ctrl++`・`Ctrl+-` の処理。`step` は大きくする場合が +1、小さくする場合が -1 である。
    pub(crate) fn font_step(&mut self, step: i64) {
        let Some(cfg) = self.config.font.clone() else {
            self.message = Some(
                tr(
                    self.lang,
                    "font size is the terminal's own. see cian.font{} in init.lua",
                    "フォントサイズは端末側の設定です。init.lua の cian.font{} を参照",
                )
                .into(),
            );
            return;
        };
        let want = (self.font_level + step).clamp(cfg.min, cfg.max);
        if want == self.font_level {
            self.message = Some(if step > 0 {
                tr(self.lang, "already the largest", "これ以上大きくできません").into()
            } else {
                tr(self.lang, "already the smallest", "これ以上小さくできません").into()
            });
            return;
        }
        self.font_level = want;
        let _ = crate::state_set("font_level", &want.to_string());
        self.run_font_command(&cfg, want, step);
    }

    /// 設定にある形（`set`・`bigger`・`smaller`）のコマンドを、画面が止まらないよう別スレッドで実行する。
    fn run_font_command(&mut self, cfg: &cian_lua::FontOptions, level: i64, step: i64) {
        let cmd = match (&cfg.set, step > 0) {
            (Some(t), _) if t.contains("{}") => t.replace("{}", &level.to_string()),
            (Some(t), _) => format!("{t} {level}"),
            (None, true) => match &cfg.bigger {
                Some(c) => c.clone(),
                None => return,
            },
            (None, false) => match &cfg.smaller {
                Some(c) => c.clone(),
                None => return,
            },
        };
        self.message = Some(if self.lang == Lang::Ja {
            format!("フォント {level}")
        } else {
            format!("font {level}")
        });
        std::thread::spawn(move || {
            let out = cian_core::proc::shell(&cmd).output();
            // コマンドの失敗をログに書く。書かないと、文字の大きさが変わらない理由を調べる手段が無い。
            if let Ok(o) = out {
                if !o.status.success() {
                    cian_core::log::log(&format!(
                        "font: {cmd} — {}",
                        String::from_utf8_lossy(&o.stderr).trim()
                    ));
                }
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg() -> cian_lua::FontOptions {
        cian_lua::FontOptions {
            set: Some("echo {}".into()),
            start: 13,
            min: 10,
            max: 16,
            ..Default::default()
        }
    }

    #[test]
    fn stepping_stays_inside_the_range_and_says_so() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().to_path_buf();
        let mut config = cian_lua::Config::default();
        config.font = Some(cfg());
        let mut app = App::new(p.clone(), p, config).unwrap();
        app.font_level = 15;
        app.font_step(1);
        assert_eq!(app.font_level, 16);
        app.font_step(1);
        assert_eq!(app.font_level, 16, "the top is the top");
        assert!(app.message.as_deref().is_some_and(|m| !m.is_empty()), "and it says so");
        for _ in 0..10 {
            app.font_step(-1);
        }
        assert_eq!(app.font_level, 10, "…and the bottom is the bottom");
    }

    /// `cian.font` が未設定でもキーに反応し、設定の場所を案内することを確かめる。
    /// 失敗すると、キーを押しても何も表示されず、設定が要ることが利用者に伝わらない。
    #[test]
    fn unconfigured_says_where_the_setting_is() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().to_path_buf();
        let mut app = App::new(p.clone(), p, cian_lua::Config::default()).unwrap();
        app.font_step(1);
        assert!(
            app.message.as_deref().is_some_and(|m| m.contains("cian.font")),
            "{:?}",
            app.message
        );
    }
}
