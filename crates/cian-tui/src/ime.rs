//! cian の状態に合わせて OS の入力方式を切り替える。IME の変換中は、1字のコマンドのキーが cian に届かないためである。
//! コマンドを待つ間は OFF にし、字を入力する間は利用者が最後に使っていた入力方式へ戻す。

use super::*;

impl App {
    /// cian が字の入力を待っているかを返す。入力欄なら true、キーでコマンドを受けるペインやビューアなら false である。
    pub(crate) fn wants_text_input(&self) -> bool {
        match &self.popup {
            Popup::None => {
                matches!(self.mode, Mode::Command | Mode::Filter | Mode::Search)
                    || self.focused == FocusedPane::Shell
            }
            // ビューアは vim の操作のため、読む間のキーはコマンドである。字を受けるのは入力欄と編集中だけである。
            Popup::Viewer { find_input, sub_input, block_input, editing, .. } => {
                find_input.is_some()
                    || sub_input.is_some()
                    || block_input.is_some()
                    || *editing
            }
            Popup::TextInput { .. }
            | Popup::Search { .. }
            | Popup::Palette { .. }
            | Popup::AiChat { .. }
            | Popup::CommitMessage { .. }
            | Popup::Snippets { .. }
            | Popup::GrepReplace(_) => true,
            // 残りは、項目を選ぶ一覧か、1つのキーで答える質問である。
            _ => false,
        }
    }

    /// 入力方式を今の状態に合わせる。状態が変わらなければ何もしないため、イベントループを1周するごとに呼ぶ。
    /// 入力欄を開く場所ごとに呼ぶと、呼び忘れた入力欄で切り替わらない。
    pub(crate) fn sync_ime(&mut self) {
        let Some(cfg) = self.config.ime.clone() else { return };
        self.report_ime_failure();
        let want = self.wants_text_input();
        if self.ime_on == Some(want) {
            return;
        }
        self.ime_on = Some(want);
        queue(if want { Job::EnterText } else { Job::LeaveText }, &cfg);
    }

    /// 入力方式の切り替えの失敗を、1件につき1度だけ状態行に出す。失敗は別スレッドで起き、画面に出ないためである。
    fn report_ime_failure(&mut self) {
        let Ok(mut slot) = last_switch().lock() else { return };
        let Some(log) = slot.as_mut() else { return };
        if log.reported {
            return;
        }
        log.reported = true;
        if let Some(e) = &log.error {
            self.message = Some(format!("ime: {}. {e}", log.cmd));
        }
    }

    /// 終了する際に、利用者が最後に使っていた入力方式へ戻す。
    pub(crate) fn release_ime(&self) {
        let Some(cfg) = &self.config.ime else { return };
        if !cfg.restore || self.ime_on != Some(false) {
            return;
        }
        // 実行中の切り替えの後に戻すため、同じキューに入れる。
        // プロセスが先に終わると戻す処理が実行されないため、最長3秒待つ。
        let (tx, rx) = std::sync::mpsc::channel();
        queue(Job::Restore(tx), cfg);
        let _ = rx.recv_timeout(std::time::Duration::from_secs(3));
    }

    /// IME が ON だと分かるキーが届いた際に、状態行で伝える。`cian.ime` の設定があれば OFF にも切り替える。
    /// 変換の確定では字が続けて届くため、`ime_warned` で1度だけにする。
    pub(crate) fn note_ime_is_on(&mut self) {
        if self.ime_warned {
            return;
        }
        self.ime_warned = true;
        self.message = Some(if let Some(cfg) = self.config.ime.clone() {
            // cian は状態が変わるときだけ切り替えるため、切り替えた後に利用者や OS が IME を ON に戻しても検知できない。
            // 届いたキーで ON だと分かった場合に、もう1度 OFF にする。
            self.ime_on = Some(false);
            queue(Job::LeaveText, &cfg);
            tr(
                self.lang,
                "IME was on. switched off so the keys work again",
                "IME が ON でした。コマンドを受け取れるよう OFF に戻しました",
            )
            .into()
        } else {
            tr(
                self.lang,
                "IME is on. commands need it off. cian can switch it for you: see cian.ime{} (:ime)",
                "IME が ON です。OFF にしてください。cian.ime{} を設定すると自動で切り替わります（:ime）",
            )
            .into()
        });
    }

    /// `:ime` を実行する。`on` と `off` はすぐに切り替え、引数が無ければ設定と最後の切り替えの結果を一覧で出す。
    pub(crate) fn ime_report(&mut self, arg: &str) {
        let Some(cfg) = self.config.ime.clone() else {
            self.open_popup(Popup::Notice { lines: not_configured(self.lang) });
            return;
        };
        // `:ime on` と `:ime off` は、すぐに切り替える。設定した補助コマンドが動くかを試すためである。
        match arg.trim() {
            "off" => {
                self.ime_on = Some(false);
                queue(Job::LeaveText, &cfg);
                self.message = Some(tr(self.lang, "ime: off", "ime: オフ").into());
                return;
            }
            "on" => {
                self.ime_on = Some(true);
                queue(Job::EnterText, &cfg);
                self.message = Some(
                    tr(
                        self.lang,
                        "ime: back to what you were typing with",
                        "ime: 直前の入力ソースに戻しました",
                    )
                    .into(),
                );
                return;
            }
            _ => {}
        }
        let state = match self.ime_on {
            Some(true) => tr(self.lang, "typing (your own input source)", "入力中（記憶した入力ソース）"),
            Some(false) => tr(self.lang, "driving cian (off)", "操作中（オフ）"),
            None => tr(self.lang, "not set yet", "まだ切り替えていません"),
        };
        let remembered = remembered_source().unwrap_or_else(|| {
            tr(self.lang, "(nothing yet. text opens off)", "（まだ記録がありません。入力のときもオフのままです）").into()
        });
        let last = match last_switch()
            .lock()
            .ok()
            .and_then(|s| s.as_ref().map(|l| (l.cmd.clone(), l.error.clone())))
        {
            Some((cmd, None)) => format!("{cmd}  ✔"),
            Some((cmd, Some(e))) => format!("{cmd}  ⚠ {e}"),
            None => tr(self.lang, "(none run yet)", "（まだ実行されていません）").to_string(),
        };
        let dash = "—".to_string();
        let lines = vec![
            tr(self.lang, "input method switching", "日本語入力の自動切替").to_string(),
            String::new(),
            format!("{:<10}: {}", "state", state),
            format!("{:<10}: {}", "remembered", remembered),
            String::new(),
            format!("{:<10}: {}", "query", cfg.query_cmd().unwrap_or_else(|| dash.clone())),
            format!("{:<10}: {}", "set", cfg.set_cmd("<id>").unwrap_or_else(|| dash.clone())),
            format!("{:<10}: {}", "off", cfg.off.clone().unwrap_or(dash)),
            format!("{:<10}: {}", "restore", cfg.restore),
            format!("{:<10}: {}", "last", last),
            String::new(),
            tr(
                self.lang,
                "Commands are always off. Typing gets back whatever you last",
                "コマンドの操作中は常にオフにします。入力するときは、直前に使って",
            )
            .to_string(),
            tr(
                self.lang,
                "typed with. cian reads it each time it takes the keyboard back",
                "いた入力ソースに戻します（オフにする前に毎回読み取ります）",
            )
            .to_string(),
            tr(
                self.lang,
                ":ime on / :ime off switch now, to check the helper works",
                ":ime on / :ime off でその場で切り替えて動作確認できます",
            )
            .to_string(),
        ];
        self.open_popup(Popup::Notice { lines });
    }
}

fn not_configured(lang: Lang) -> Vec<String> {
    vec![
        tr(lang, "the input-method switch is not configured", "日本語入力の切替は未設定です").to_string(),
        String::new(),
        tr(
            lang,
            "Add this to init.lua, with a helper that prints the current input",
            "init.lua に次を書いてください。現在の入力ソースを表示し、引数で",
        )
        .to_string(),
        tr(lang, "source and switches to the one it is given:", "切り替えるヘルパーが必要です:")
            .to_string(),
        String::new(),
        "  cian.ime{".to_string(),
        "    helper = \"cian-ime\",".to_string(),
        "    off    = \"com.apple.keylayout.ABC\",".to_string(),
        "  }".to_string(),
        String::new(),
        tr(
            lang,
            "macism, im-select, or cian's own examples/cian-ime.swift",
            "macism / im-select、または同梱の examples/cian-ime.swift",
        )
        .to_string(),
    ]
}

/// 入力方式について、作業スレッドに依頼する処理である。
enum Job {
    /// コマンドを待つ状態に戻る。利用者が使っている入力方式を読んで記録し、OFF に切り替える。
    LeaveText,
    /// 字の入力を始める。記録した入力方式へ戻す。記録が無ければ何もしない。
    EnterText,
    /// 終了する際に、利用者が使っていた入力方式へ戻す。処理が終わると、送信側が破棄されて受信側に伝わる。
    Restore(std::sync::mpsc::Sender<()>),
}

/// 利用者が最後に使っていた入力方式である。コマンドを待つ状態に戻る際に、作業スレッドが書く。
fn remembered() -> &'static std::sync::Mutex<Option<String>> {
    static R: std::sync::OnceLock<std::sync::Mutex<Option<String>>> = std::sync::OnceLock::new();
    R.get_or_init(|| std::sync::Mutex::new(None))
}

pub(crate) fn remembered_source() -> Option<String> {
    remembered().lock().ok().and_then(|r| r.clone())
}

/// 最後に実行した切り替えのコマンドと、失敗した場合の内容である。
/// 記録が無いと、補助コマンドが見つからない場合も画面に何も出ず、IME が ON のままになる理由が分からない。
struct SwitchLog {
    cmd: String,
    error: Option<String>,
    /// 失敗を画面に出したかを表す。同じ失敗を2度出さないためである。
    reported: bool,
}

fn last_switch() -> &'static std::sync::Mutex<Option<SwitchLog>> {
    static L: std::sync::OnceLock<std::sync::Mutex<Option<SwitchLog>>> = std::sync::OnceLock::new();
    L.get_or_init(|| std::sync::Mutex::new(None))
}

/// 切り替えの処理を、1つの作業スレッドで頼まれた順に実行する。
/// 順が入れ替わると、cian が設定した OFF を利用者の入力方式として記録し、以後は IME が戻らなくなる。
fn queue(job: Job, cfg: &cian_lua::ImeOptions) {
    struct Work {
        job: Job,
        cfg: cian_lua::ImeOptions,
    }
    static Q: std::sync::OnceLock<std::sync::mpsc::Sender<Work>> = std::sync::OnceLock::new();
    let tx = Q.get_or_init(|| {
        let (tx, rx) = std::sync::mpsc::channel::<Work>();
        std::thread::spawn(move || {
            for w in rx {
                run(w.job, &w.cfg);
            }
        });
        tx
    });
    let _ = tx.send(Work { job, cfg: cfg.clone() });
}

fn run(job: Job, cfg: &cian_lua::ImeOptions) {
    let Some(off) = cfg.off.clone() else { return };
    match job {
        Job::LeaveText => {
            // OFF にする前に、今の入力方式を読む。利用者が使っていたものを、次の入力で戻すためである。
            if let Some(current) = read_source(cfg) {
                if let Ok(mut r) = remembered().lock() {
                    *r = Some(current);
                }
            }
            switch_to(cfg, &off);
        }
        Job::EnterText => {
            // 記録が無い間は OFF のままにする。利用者が ON にすれば、次に読んだときに記録される。
            if let Some(want) = remembered_source() {
                switch_to(cfg, &want);
            }
        }
        Job::Restore(done) => {
            if let Some(want) = remembered_source() {
                switch_to(cfg, &want);
            }
            drop(done);
        }
    }
}

/// 入力方式を問い合わせるコマンドを実行し、出力の1行目を今の入力方式の ID として返す。
fn read_source(cfg: &cian_lua::ImeOptions) -> Option<String> {
    let cmd = cfg.query_cmd()?;
    match cian_core::proc::shell(&cmd).output() {
        Ok(o) if o.status.success() => {
            note(&cmd, None);
            let id = String::from_utf8_lossy(&o.stdout).lines().next()?.trim().to_string();
            (!id.is_empty()).then_some(id)
        }
        Ok(o) => {
            note(&cmd, Some(failure_text(&o)));
            None
        }
        Err(e) => {
            note(&cmd, Some(e.to_string()));
            None
        }
    }
}

fn switch_to(cfg: &cian_lua::ImeOptions, id: &str) {
    let Some(cmd) = cfg.set_cmd(id) else { return };
    match cian_core::proc::shell(&cmd).output() {
        Ok(o) if o.status.success() => note(&cmd, None),
        Ok(o) => note(&cmd, Some(failure_text(&o))),
        Err(e) => note(&cmd, Some(e.to_string())),
    }
}

fn failure_text(o: &std::process::Output) -> String {
    let said = String::from_utf8_lossy(&o.stderr);
    let said = said.trim();
    if said.is_empty() {
        format!("exit {}", o.status.code().unwrap_or(-1))
    } else {
        said.chars().take(120).collect()
    }
}

fn note(cmd: &str, error: Option<String>) {
    if let Ok(mut slot) = last_switch().lock() {
        *slot = Some(SwitchLog { cmd: cmd.to_string(), error, reported: false });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 入力方式の状態を見る試験を、1つずつ実行するためのロックである。キューと記録はプロセスで1つしかない。
    static SWITCH_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    /// キューと記録を初めの状態に戻す。前の試験が頼んだ処理がロックを放した後も残るため、終わるのを待ってから消す。
    fn clear_state() {
        let (tx, rx) = std::sync::mpsc::channel();
        queue(
            Job::Restore(tx),
            &cian_lua::ImeOptions { off: Some("x".into()), ..Default::default() },
        );
        let _ = rx.recv_timeout(std::time::Duration::from_secs(10));
        *remembered().lock().unwrap_or_else(|e| e.into_inner()) = None;
        *last_switch().lock().unwrap_or_else(|e| e.into_inner()) = None;
    }

    /// 字の入力を待つ状態と、コマンドを待つ状態を見分けることを確かめる。間違えると、コマンドのキーが IME に取られる。
    #[test]
    fn text_and_command_states_are_told_apart() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().to_path_buf();
        let mut app = App::new(p.clone(), p, cian_lua::Config::default()).unwrap();

        assert!(!app.wants_text_input(), "the panes in normal mode are commands");
        app.mode = Mode::Command;
        assert!(app.wants_text_input(), "the `:` line is text");
        app.mode = Mode::Filter;
        assert!(app.wants_text_input(), "so is a filter");
        app.mode = Mode::Normal;
        app.focused = FocusedPane::Shell;
        assert!(app.wants_text_input(), "and so is the shell");
        app.focused = FocusedPane::Left;

        app.popup = Popup::Notice { lines: Vec::new() };
        assert!(!app.wants_text_input(), "a notice is answered with one key");
        app.start_rename();
        assert!(app.wants_text_input(), "a rename is text");
    }

    /// 切り替えが、入力の始めと終わりにだけ起きることを確かめる。キーのたびに起きると、毎回子プロセスが起動する。
    #[test]
    fn the_switch_moves_only_when_the_answer_changes() {
        // 作業スレッドは試験どうしで共有のため、順番を待つ。
        let _g = SWITCH_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        clear_state();
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().to_path_buf();
        let mut config = cian_lua::Config::default();
        // 切り替えるかの判断だけを見るため、補助コマンドは設定しない。
        config.ime = Some(cian_lua::ImeOptions { restore: true, ..Default::default() });
        let mut app = App::new(p.clone(), p, config).unwrap();

        assert_eq!(app.ime_on, None, "nothing decided before the first sync");
        app.sync_ime();
        assert_eq!(app.ime_on, Some(false), "driving cian — input method off");
        app.sync_ime();
        assert_eq!(app.ime_on, Some(false), "still off, and nothing to re-run");

        app.mode = Mode::Command;
        app.sync_ime();
        assert_eq!(app.ime_on, Some(true), "the `:` line takes text");
        app.mode = Mode::Normal;
        app.sync_ime();
        assert_eq!(app.ime_on, Some(false), "and back off on the way out");
    }

    /// 入力方式の代わりにファイルを読み書きする補助コマンドを作る。`macism` や `im-select` と同じ形である。
    #[cfg(unix)]
    fn fake_helper(dir: &std::path::Path, start: &str) -> (std::path::PathBuf, cian_lua::ImeOptions) {
        let state = dir.join("source");
        std::fs::write(&state, start).unwrap();
        let s = state.display().to_string();
        (
            state.clone(),
            cian_lua::ImeOptions {
                query: Some(format!("cat {s}")),
                set: Some(format!("sh -c 'printf %s \"$1\" > {s}' --")),
                off: Some("ABC".into()),
                restore: true,
                ..Default::default()
            },
        )
    }

    /// キューに入れた処理が全部終わるのを待つ。待たずに調べると、切り替わらないことを見る試験が誤って通るためである。
    #[cfg(unix)]
    fn drain(app: &mut App) {
        app.sync_ime();
        let (tx, rx) = std::sync::mpsc::channel();
        queue(
            Job::Restore(tx),
            &cian_lua::ImeOptions { off: Some("x".into()), ..Default::default() },
        );
        let _ = rx.recv_timeout(std::time::Duration::from_secs(10));
    }

    /// 入力方式を合わせ、作業スレッドが処理を終えるのを待ってから、今の値を返す。
    /// ファイルの変化を待つ方法では、同じ値を書く場合に変化が無く、処理の前に調べてしまう。
    #[cfg(unix)]
    fn sync_and_settle(app: &mut App, state: &std::path::Path) -> String {
        app.sync_ime();
        drain(app);
        std::fs::read_to_string(state).unwrap_or_default()
    }

    /// 字の入力を始めると、利用者が最後に使っていた入力方式に戻ることを確かめる。
    /// 入力の途中で利用者が IME を OFF にした場合は、次の入力も OFF で始まる。
    #[cfg(unix)]
    #[test]
    fn typing_gets_back_the_source_the_user_left_it_in() {
        let _g = SWITCH_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        clear_state();
        let dir = tempfile::tempdir().unwrap();
        let (state, ime) = fake_helper(dir.path(), "Japanese");
        let mut config = cian_lua::Config::default();
        config.ime = Some(ime);
        let p = dir.path().to_path_buf();
        let mut app = App::new(p.clone(), p, config).unwrap();

        // 起動した時点の Japanese を記録し、コマンドを待つため OFF にする。
        assert_eq!(sync_and_settle(&mut app, &state), "ABC", "commands are always off");
        assert_eq!(
            remembered_source().as_deref(),
            Some("Japanese"),
            "…and it kept what was there",
        );

        // 字の入力を始めると、利用者の入力方式に戻る。
        app.mode = Mode::Command;
        assert_eq!(sync_and_settle(&mut app, &state), "Japanese", "typing restores it");

        // 入力の途中で、利用者が IME を OFF にする。
        std::fs::write(&state, "ABC").unwrap();
        app.mode = Mode::Normal;
        sync_and_settle(&mut app, &state);
        assert_eq!(remembered_source().as_deref(), Some("ABC"), "cian noticed the choice");

        // 次の入力は Japanese ではなく OFF で始まる。
        app.mode = Mode::Command;
        assert_eq!(
            sync_and_settle(&mut app, &state),
            "ABC",
            "cian does not decide that text means Japanese",
        );

        // 終了する際は、利用者が使っていた入力方式に戻す。
        std::fs::write(&state, "Japanese").unwrap();
        app.mode = Mode::Normal;
        assert_eq!(sync_and_settle(&mut app, &state), "ABC");
        app.release_ime();
        assert_eq!(
            std::fs::read_to_string(&state).unwrap(),
            "Japanese",
            "the keyboard is handed back as it was found",
        );
    }

    /// 記録が無い場合、字の入力が OFF のまま始まることを確かめる。入力方式を読めない補助コマンドでも同じ動作になる。
    #[cfg(unix)]
    #[test]
    fn nothing_remembered_means_text_opens_off() {
        let _g = SWITCH_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        clear_state();
        let dir = tempfile::tempdir().unwrap();
        let state = dir.path().join("source");
        std::fs::write(&state, "ABC").unwrap();
        let s = state.display().to_string();
        let mut config = cian_lua::Config::default();
        config.ime = Some(cian_lua::ImeOptions {
            // 問い合わせのコマンドを設定しないため、cian は設定だけができ、読み取りはできない。
            set: Some(format!("sh -c 'printf %s \"$1\" > {s}' --")),
            off: Some("ABC".into()),
            restore: true,
            ..Default::default()
        });
        let p = dir.path().to_path_buf();
        let mut app = App::new(p.clone(), p, config).unwrap();

        sync_and_settle(&mut app, &state);
        app.mode = Mode::Command;
        assert_eq!(
            sync_and_settle(&mut app, &state),
            "ABC",
            "nothing to restore, so nothing is restored",
        );
        assert!(remembered_source().is_none());
    }

    /// 補助コマンドが失敗した場合に、状態行へ1度だけ出ることを確かめる。出ないと、設定の間違いに利用者が辿り着けない。
    #[cfg(unix)]
    #[test]
    fn a_failed_switch_is_reported_once() {
        let _g = SWITCH_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        clear_state();
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().to_path_buf();
        let mut config = cian_lua::Config::default();
        config.ime = Some(cian_lua::ImeOptions {
            helper: Some("exit 3 #".into()),
            off: Some("ABC".into()),
            restore: false,
            ..Default::default()
        });
        let mut app = App::new(p.clone(), p, config).unwrap();
        app.sync_ime();
        let mut said = None;
        for _ in 0..100 {
            std::thread::sleep(std::time::Duration::from_millis(20));
            app.sync_ime();
            if let Some(m) = app.message.clone() {
                said = Some(m);
                break;
            }
        }
        let said = said.expect("a failed switch is reported");
        assert!(said.contains("ime:") && said.contains("exit 3"), "{said}");
        // 次に状態を合わせても、同じ失敗は出ない。
        app.message = None;
        app.sync_ime();
        assert!(app.message.is_none(), "a failure is said once, not every frame");
    }

    /// `helper` を1つ書くだけで、問い合わせと設定の両方のコマンドになることを確かめる。
    #[test]
    fn one_helper_field_gives_both_commands() {
        let c = cian_lua::ImeOptions { helper: Some("macism".into()), ..Default::default() };
        assert_eq!(c.query_cmd().as_deref(), Some("macism"));
        assert_eq!(c.set_cmd("x.y").as_deref(), Some("macism x.y"));
        // 書式を自分で書いた場合は、`{}` の位置に ID が入る。
        let c =
            cian_lua::ImeOptions { set: Some("switch --to {} --now".into()), ..Default::default() };
        assert_eq!(c.set_cmd("x.y").as_deref(), Some("switch --to x.y --now"));
        // どちらも無ければ、実行するコマンドは無い。
        assert!(cian_lua::ImeOptions::default().set_cmd("x").is_none());
    }
}

