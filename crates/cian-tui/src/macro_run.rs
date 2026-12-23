//! 配置マクロを実行する。シェルのペインの分割・色・ログ・コマンドを、主ループの1回ごとに1つずつ進める。
//! 分割は別スレッドでシェルを起動するため、一度に組み立てると、まだ無いペインを操作してしまう。

use std::collections::VecDeque;
use std::time::{Duration, Instant};

use cian_lua::macros::{Macro, PaneStep, Split, Step};

use crate::{tr, App, FocusedPane, Popup, SplitDir};

/// 1回の待ちの上限（秒）。`wait = 100000` のような書き間違いで、マクロが終わらなくなるのを防ぐ。
const MAX_WAIT_SECS: f64 = 600.0;

/// 組み立ての途中のマクロの状態。
pub(crate) struct MacroRun {
    /// 完了のメッセージに出すマクロの名前。
    name: String,
    /// まだ始めていないペイン。最初の1つは今のペインに適用し、2つ目以降は分割して作る。
    queue: VecDeque<PaneStep>,
    /// シェルの起動が済み、色・ログ・手順をまだ適用していないペイン。
    apply: Option<PaneStep>,
    /// 最初のペインを始める前なら true。最初のペインは今のシェルのペインを使うため、分割しない。
    first: bool,
    /// 今のペインの残りの手順（送信・待ち・文字の出現の待ち）。
    steps: VecDeque<Step>,
    /// 時間を決めた `wait` が終わる時刻。待っていない場合は `None` である。
    wait_until: Option<Instant>,
    /// `expect` で待っている文字（小文字）と期限。期限を過ぎたら待つのをやめ、次の手順へ進む。
    expect: Option<(String, Instant)>,
    /// 配置が完成した後に、全部のペインへの同時入力を有効にするか。
    sync: bool,
    /// 作ったペインの番号。`panes` の順に並べ、`from = N` で N 番目のペインを分割するために使う。
    leaf_ids: Vec<usize>,
}

/// `macro.lua` と `macro/*.lua` のマクロを、exe の隣の設定を優先して読む。
/// ウィンドウ版と読む範囲を揃えるため、共通の `cian_lua::macros::load_all` を使う。
pub(crate) fn load_macros() -> (Vec<Macro>, Option<String>) {
    cian_lua::macros::load_all()
}

impl App {
    /// マクロの一覧を開く。マクロが無い場合は、読み込みのエラーか定義の方法を表示する。
    pub(crate) fn start_macros(&mut self) {
        if self.macros.is_empty() {
            self.message = Some(match &self.macro_error {
                Some(e) => e.clone(),
                None => tr(
                    self.lang,
                    "no macros. define them in macro.lua",
                    "マクロがありません。macro.lua で定義してください",
                )
                .to_string(),
            });
            return;
        }
        self.open_popup(Popup::Macros { cursor: 0, names: self.macro_names() });
    }

    /// 読み込んだマクロの `idx` 番目を始める。続きは [`App::tick_macro`] が進める。
    pub(crate) fn run_macro(&mut self, idx: usize) {
        let Some(m) = self.macros.get(idx).cloned() else { return };
        self.popup = Popup::None;
        self.begin_macro(&m);
    }

    /// 名前が `name` のマクロを始める。無ければ false を返す。起動の引数 `--macro-name` が使う。
    pub(crate) fn start_macro_by_name(&mut self, name: &str) -> bool {
        let Some(m) = self.macros.iter().find(|m| m.name == name).cloned() else {
            return false;
        };
        self.begin_macro(&m);
        true
    }

    /// マクロ `m` の組み立てを始め、組み立て先のシェルを選ぶ。
    pub(crate) fn begin_macro(&mut self, m: &Macro) {
        // スクリプトマクロは配置ではなくファイルの操作を行うため、すぐに最後まで実行し、一覧を読み直す。
        if m.is_script() {
            self.run_script_macro(m);
            return;
        }
        self.macro_run = Some(MacroRun {
            name: m.name.clone(),
            queue: m.panes.iter().cloned().collect(),
            apply: None,
            first: true,
            steps: VecDeque::new(),
            wait_until: None,
            expect: None,
            sync: m.sync,
            leaf_ids: Vec::new(),
        });
        self.focus(FocusedPane::Shell);
        // `zoom` の指定があれば、分割したペインがウィンドウ全体を使えるようシェルのパネルを最大化する。
        if m.zoom && !self.zoomed {
            self.toggle_zoom();
        }
        self.message = Some(tr(self.lang, "running macro: ", "マクロ実行中: ").to_string() + &m.name);
    }

    /// スクリプトマクロの `run` を、ペインのフォルダ・マーク・カーソルの情報を渡して最後まで実行する。
    /// ファイルを変えた場合は一覧を読み直し、マクロのメッセージかエラーを表示する。
    pub(crate) fn run_script_macro(&mut self, m: &Macro) {
        let Some(src) = m.script.clone() else { return };
        let (Some(dir), Some(other)) =
            (self.cwd(), self.opposite_pane_cwd())
        else {
            self.message = Some(
                tr(self.lang, "no active pane for the macro", "マクロ対象のペインがありません").into(),
            );
            return;
        };
        let (marked, cursor) = match self.active_pane() {
            Some(p) => (
                p.target_paths(),
                p.selected().filter(|e| !e.is_parent).map(|e| e.path.clone()),
            ),
            None => (Vec::new(), None),
        };
        let ctx = cian_lua::macro_script::Ctx { dir, other, marked, cursor };
        let outcome = cian_lua::macro_script::run(&src, &m.name, ctx);

        if outcome.touched {
            self.reload_both();
            self.invalidate_git();
        }
        self.popup = Popup::None;
        if let Some(err) = outcome.error {
            let mut lines = vec![format!("{}: {}", m.name, err)];
            if !outcome.messages.is_empty() {
                lines.push(String::new());
                lines.extend(outcome.messages);
            }
            self.open_popup(Popup::Notice { lines });
        } else if outcome.messages.len() > 1 {
            self.open_popup(Popup::Notice { lines: outcome.messages });
        } else if let Some(one) = outcome.messages.into_iter().next() {
            self.message = Some(one);
        } else {
            self.message =
                Some(tr(self.lang, "macro done: ", "マクロ完了: ").to_string() + &m.name);
        }
    }

    /// 実行中のマクロを1段進める。主ループが毎回呼び、描き直しが要る場合に true を返す。
    /// 1回に1つの手順だけを進めるため、`wait` と `expect` の待ちの間も画面は止まらない。
    pub(crate) fn tick_macro(&mut self) -> bool {
        if self.macro_run.is_none() {
            return false;
        }
        // シェルの起動中は待つ。前の分割で作るペインがまだ無く、適用も分割もできないためである。
        if self.shell.busy() {
            return false;
        }
        let cwd = self.shell_cwd();
        self.shell.ensure(&cwd);
        if self.shell.active_session().is_none() {
            return true; // 最初のシェルが起動中のため、次の回に続ける
        }

        // `self` のほかのメソッドを呼べるよう、実行中の状態を一時的に取り出す。
        let mut run = self.macro_run.take().unwrap();

        // 1. 起動が済んだペインに色とログを設定し、手順を読み込む。
        if let Some(step) = run.apply.take() {
            self.apply_pane(&step, &mut run);
        }

        // 2. 時間を決めた待ちの途中なら、時刻まで進めない。
        if let Some(t) = run.wait_until {
            if Instant::now() < t {
                self.macro_run = Some(run);
                return true;
            }
            run.wait_until = None;
        }

        // 3. 指定した文字が画面に出るのを待つ。
        if let Some((needle, deadline)) = run.expect.clone() {
            if self.shell_screen_has(&needle) {
                run.expect = None;
            } else if Instant::now() >= deadline {
                run.expect = None;
                self.message = Some(if self.lang == crate::theme::Lang::Ja {
                    format!("マクロ: 「{needle}」を待ちましたが現れませんでした")
                } else {
                    format!("macro: gave up waiting for “{needle}”")
                });
            } else {
                self.macro_run = Some(run);
                return true;
            }
        }

        // 4. 今のペインの次の手順を実行する。
        if let Some(step) = run.steps.pop_front() {
            if cian_core::log::enabled() {
                cian_core::log::log(&format!("macro: step {:?}", step));
            }
            match step {
                Step::Send(line) => self.type_line_in_active(&line),
                Step::Wait(secs) => {
                    run.wait_until = Some(Instant::now() + secs_to_dur(secs));
                }
                Step::Expect { text, timeout } => {
                    run.expect = Some((text.to_lowercase(), Instant::now() + secs_to_dur(timeout)));
                }
            }
            self.macro_run = Some(run);
            return true;
        }

        // 5. 今のペインの手順が終わったら、次のペインを始める。残りが無ければ完了する。
        match run.queue.pop_front() {
            Some(next) => {
                let first = run.first;
                run.first = false;
                if !first {
                    self.macro_split_for(&cwd, &run, &next);
                }
                run.apply = Some(next);
                self.macro_run = Some(run);
            }
            None => {
                // 配置が完成した。`sync` の指定があれば、同じ入力がシェルの全部のペインに届くようにする。
                if run.sync {
                    self.shell.set_broadcast(true);
                }
                self.message =
                    Some(tr(self.lang, "macro done: ", "マクロ完了: ").to_string() + &run.name);
                // `run` を戻さないため、マクロは終了する。
            }
        }
        true
    }

    /// マクロの次のペインのために、シェルのペインを分割する。`from = N` を書いた場合は、N 番目のペインを分割する。
    /// 分割するペインは番号で指定する。シェルの起動を待つ間に、選択中のペインが変わる場合があるためである。
    fn macro_split_for(&mut self, cwd: &std::path::Path, run: &MacroRun, next: &PaneStep) {
        let target = next
            .from
            .and_then(|n| run.leaf_ids.get(n.saturating_sub(1)))
            .or_else(|| run.leaf_ids.last())
            .copied();
        let dir = match next.dir {
            Split::Right => SplitDir::LeftRight,
            Split::Down => SplitDir::TopBottom,
        };
        let ratio = next.ratio.unwrap_or(50);
        if cian_core::log::enabled() {
            cian_core::log::log(&format!(
                "macro: split from={:?} target_leaf={:?} dir={:?} ratio={} leaf_ids={:?}",
                next.from, target, dir, ratio, run.leaf_ids
            ));
        }
        match target {
            Some(leaf) => self.shell.split_leaf(cwd, leaf, dir, ratio),
            None => self.shell.split_active(cwd, dir),
        }
    }

    /// 選択中のシェルのペインに色とログを設定し、コマンドと手順を読み込む。後の `from` のためにペインの番号も記録する。
    fn apply_pane(&mut self, step: &PaneStep, run: &mut MacroRun) {
        // ペインの番号を、作った順に記録する。
        if let Some(id) = self.shell.active_leaf_id() {
            run.leaf_ids.push(id);
        }
        if cian_core::log::enabled() {
            cian_core::log::log(&format!(
                "macro: applied pane (leaf {:?}); leaf_ids now {:?}",
                self.shell.active_leaf_id(),
                run.leaf_ids
            ));
        }
        if let Some(spec) = &step.bg {
            if let Some(c) = crate::resolve_bg(spec) {
                self.shell.set_active_pane_bg(Some(c));
            }
        }
        if let Some(dir) = &step.log {
            self.start_session_log(dir);
        }
        run.steps.clear();
        if let Some(cmd) = &step.cmd {
            run.steps.push_back(Step::Send(cmd.clone()));
        }
        run.steps.extend(step.steps.iter().cloned());
    }

    /// 選択中のシェルのペインに、`needle`（小文字）が表示されているかを返す。`expect` の待ちに使う。
    fn shell_screen_has(&self, needle: &str) -> bool {
        self.shell
            .active_session()
            .and_then(|s| s.parser().lock().ok().map(|p| p.screen().contents()))
            .map(|c| c.to_lowercase().contains(needle))
            .unwrap_or(false)
    }

    /// 選択中のシェルのペインに1行を入力し、Enter を送る。Enter は実際のキーと同じ `\r` で送る。
    /// `\n` だけでは、パスワードの入力を受け付けないプログラムがある。
    fn type_line_in_active(&mut self, line: &str) {
        if let Some(s) = self.shell.active_session_mut() {
            let mut bytes = line.as_bytes().to_vec();
            bytes.extend_from_slice(cian_core::shellwhere::ENTER);
            s.write_input(&bytes);
        }
    }

    /// マクロの一覧に出す名前を返す。
    pub(crate) fn macro_names(&self) -> Vec<String> {
        // マクロの種類を記号で示す。§ はファイルの操作、▦ はシェルの配置である。
        // 記号は表示だけに使う。選択は番号で行い、`--macro-name` は記号の無い名前と比べる。
        self.macros
            .iter()
            .map(|m| format!("{} {}", if m.is_script() { "§" } else { "▦" }, m.name))
            .collect()
    }
}

/// 秒数を待ち時間に変える。負の値は 0 にし、上限の `MAX_WAIT_SECS` を超えない値にする。
fn secs_to_dur(secs: f64) -> Duration {
    Duration::from_secs_f64(secs.clamp(0.0, MAX_WAIT_SECS))
}
