//! シェルをウィンドウではなくエンジンで動かす。`node-pty` は C++ のビルド環境と Electron 向けの再ビルドが要るためである。
//! `cian-pty` は端末版と同じ `portable-pty` と `vt100` を使う。ウィンドウ版はキーを送って升目を描き、エスケープの列を解釈しない。

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use cian_pty::PtySession;

use crate::wire::Out;

/// 画面の変更を確かめる間隔（ミリ秒）である。シェルは頼まれずに変わるため定期的に確かめるが、確かめるのは変更のフラグだけである。
const TICK_MS: u64 = 30;

/// パスワードのプロンプトを待つ、預かったパスワードである。`ssh` は引数ではなく端末からパスワードを読むためである（`cian_core::auth`）。
struct PendingAuth {
    secret: String,
    until: std::time::Instant,
}

/// 画面がパスワードを求めている場合に、預かったパスワードを入力する。記録・表示・メッセージには出さない。
/// `getpass` は CR で終わる行を読むため、`\n` ではなく CR で送る。
fn send_pending_auth(session: &mut PtySession, slot: &Arc<Mutex<Option<PendingAuth>>>) {
    let Ok(mut held) = slot.lock() else { return };
    let Some(pending) = held.as_ref() else { return };
    if std::time::Instant::now() > pending.until {
        *held = None;
        return;
    }
    let asking = match session.parser().lock() {
        Ok(p) => cian_core::auth::looks_like_password_prompt(&p.screen().contents()),
        Err(_) => false,
    };
    if !asking {
        return;
    }
    let Some(pending) = held.take() else { return };
    let mut bytes = pending.secret.into_bytes();
    bytes.push(b'\r');
    session.write_input(&bytes);
}

pub struct Shell {
    session: Arc<Mutex<PtySession>>,
    stop: Arc<AtomicBool>,
    /// プロンプトを見る監視のスレッドと共用する。
    auth: Arc<Mutex<Option<PendingAuth>>>,
    /// シェルの番号で、シェルが送る各画面に付ける。隠れたタブも動き続け、番号が無いと別のタブの画面で上書きされるためである。
    pub id: u64,
    pub rows: u16,
    pub cols: u16,
    /// パネルを起動したコマンド行である。AI が `cmd.exe` と PowerShell のどちらのコマンドを書くかを決めるために持つ。
    pub program: String,
}

impl Shell {
    /// `program` は起動するシェルで、呼び出し側が `cian.set_option("shell", …)` を読んで決め、無い場合は OS の既定を使う。
    /// エンジンで既定のシェルに固定すると、設定がウィンドウ版で通知せずに無視されるためである。
    pub fn start(
        id: u64,
        cwd: &std::path::Path,
        rows: u16,
        cols: u16,
        program: &str,
        out: Out,
    ) -> anyhow::Result<Self> {
        let shell = program.to_string();
        // `new` ではなく `start` を使う。指定のシェルが起動できない場合に、動くシェルで代わりに起動し、理由を表示するためである。
        let (session, note) = PtySession::start(cwd, &shell, rows, cols)?;
        if let Some(note) = note {
            out.event("shellnote", serde_json::json!({ "note": note }));
        }
        let session = Arc::new(Mutex::new(session));
        let stop = Arc::new(AtomicBool::new(false));

        let auth: Arc<Mutex<Option<PendingAuth>>> = Arc::new(Mutex::new(None));
        let watch = Arc::clone(&session);
        let watch_stop = Arc::clone(&stop);
        let watch_auth = Arc::clone(&auth);
        std::thread::spawn(move || {
            let mut ticks: u32 = 0;
            while !watch_stop.load(Ordering::Relaxed) {
                std::thread::sleep(std::time::Duration::from_millis(TICK_MS));
                // シェルが自分で終了したか（`exit`・Ctrl+D・異常終了）を、1秒に約4回確かめる。確かめないと、終了したシェルの画面が残るためである。
                ticks += 1;
                // `watch_stop` をもう一度読む。`Drop for Shell` はフラグを立ててシェルを止めるため、次の周期で `is_alive()` が偽を返す。
                // フラグを読み直さないと、エンジンが外したペインの終了を通知し、ウィンドウ版が閉じる要求を二度送るためである。
                if ticks % 8 == 0
                    && !watch.lock().map(|mut s| s.is_alive()).unwrap_or(false)
                    && !watch_stop.load(Ordering::Relaxed)
                {
                    // 終わったのはシェルで、パネルではない。Shift+F10 と同じ `shellexit` で通知し、ウィンドウ版がペインを1つだけ閉じる。
                    out.event("shellexit", serde_json::json!({ "id": id }));
                    return;
                }
                let dirty = watch.lock().map(|s| s.take_dirty()).unwrap_or(false);
                if !dirty {
                    continue;
                }
                let Ok(mut s) = watch.lock() else { continue };
                // 画面を送る前に、パスワードを入力する。パスワードのプロンプトが、答えのないまま表示されないためである。
                send_pending_auth(&mut s, &watch_auth);
                if let Some(mut grid) = render(&s) {
                    grid["id"] = serde_json::json!(id);
                    out.event("shell", grid);
                }
            }
            // `Shell` が破棄されて止まった場合は通知しない。止めたのはウィンドウ版の要求を受けたエンジン自身であり、伝える相手がいないためである。
        });

        Ok(Shell { session, stop, auth, id, rows, cols, program: shell })
    }

    /// ワーカーが持つハンドルを返す。書き込みと待機ができ、スレッドをまたげない `Shell` 自体は渡さない。
    pub fn handle(&self) -> Handle {
        Handle { session: Arc::clone(&self.session) }
    }

    /// 次にパスワードを求められるまで、パスワードを預かる。`AUTH_WINDOW` の間だけ預かり、使われなくても消す。
    /// 鍵で入るホストは求めず、預けたままだと後の画面へパスワードを入力する危険があるためである。
    pub fn arm_auth(&self, secret: String) {
        if let Ok(mut slot) = self.auth.lock() {
            *slot = Some(PendingAuth {
                secret,
                until: std::time::Instant::now() + cian_core::auth::AUTH_WINDOW,
            });
        }
    }

    pub fn write(&self, bytes: &[u8]) {
        if let Ok(mut s) = self.session.lock() {
            s.write_input(bytes);
        }
    }

    pub fn resize(&mut self, rows: u16, cols: u16) {
        self.rows = rows;
        self.cols = cols;
        if let Ok(mut s) = self.session.lock() {
            s.resize(rows, cols);
        }
    }

    pub fn scroll(&self, lines: isize) {
        if let Ok(s) = self.session.lock() {
            s.scroll_back(lines);
        }
    }

    pub fn to_bottom(&self) {
        if let Ok(s) = self.session.lock() {
            s.scroll_to_bottom();
        }
    }

    /// パネルを開いたばかりで描く物が無いウィンドウ版のために、今の画面を返す。
    pub fn screen(&self) -> Option<serde_json::Value> {
        self.session.lock().ok().and_then(|s| render(&s)).map(|mut g| {
            g["id"] = serde_json::json!(self.id);
            g
        })
    }

    /// シェルが設定したウィンドウのタイトルを返す。リモートへのログインでは `user@host` が入り、パネルの接続先が分かる。
    pub fn title(&self) -> Option<String> {
        let t = self.session.lock().ok().map(|s| s.window_title())?;
        (!t.trim().is_empty()).then_some(t)
    }

    /// AI が読むために、表示中の画面を素の文字列で返す。
    pub fn contents(&self) -> Option<String> {
        self.session
            .lock()
            .ok()
            .and_then(|s| s.parser().lock().ok().map(|p| p.screen().contents()))
    }

    pub fn is_logging(&self) -> bool {
        self.session.lock().map(|s| s.is_logging()).unwrap_or(false)
    }

    pub fn log_path(&self) -> Option<std::path::PathBuf> {
        self.session.lock().ok().and_then(|s| s.log_path())
    }

    pub fn start_log(&self, at: &std::path::Path) -> anyhow::Result<()> {
        self.session
            .lock()
            .map_err(|_| anyhow::anyhow!("シェルを操作できません"))?
            .start_log(at)
    }

    pub fn stop_log(&self) {
        if let Ok(s) = self.session.lock() {
            s.stop_log();
        }
    }

    pub fn alive(&self) -> bool {
        self.session.lock().map(|mut s| s.is_alive()).unwrap_or(false)
    }
}

impl Drop for Shell {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Ok(mut s) = self.session.lock() {
            s.kill_now();
        }
    }
}

/// マクロのワーカーが、持ち主でないシェルへ入力する際に持つハンドルである。
pub struct Handle {
    session: Arc<Mutex<PtySession>>,
}

impl Handle {
    pub fn write(&self, bytes: &[u8]) {
        if let Ok(mut s) = self.session.lock() {
            s.write_input(bytes);
        }
    }

    /// `text` が画面に出るか、`secs` 秒が経つまで待つ。ログインのマクロが、プロンプトを待って入力するためである。大文字と小文字は区別しない。
    pub fn wait_for(&self, text: &str, secs: f64) {
        let want = text.to_lowercase();
        let until = std::time::Instant::now() + std::time::Duration::from_secs_f64(secs);
        while std::time::Instant::now() < until {
            let seen = self
                .session
                .lock()
                .ok()
                .and_then(|s| s.parser().lock().ok().map(|p| p.screen().contents()))
                .map(|c| c.to_lowercase().contains(&want))
                .unwrap_or(false);
            if seen {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
    }
}

/// 画面を、見た目の同じセルの並びとして返す。セルごとに送ると、80桁の物を毎秒30回送る量になるためである。
fn render(session: &PtySession) -> Option<serde_json::Value> {
    let parser = session.parser().lock().ok()?;
    let screen = parser.screen();
    let (rows, cols) = screen.size();
    let mut lines = Vec::with_capacity(rows as usize);

    // 各行が次の行へ折り返しているかの印を、ウィンドウ版へ渡す。`vt100` が行ごとに持つ値を運ぶ。
    // 印が無いと、画面から拾った長い1行が桁で切られ、改行が挿し込まれた形になるためである。
    let mut wrapped = Vec::with_capacity(rows as usize);

    for row in 0..rows {
        wrapped.push(screen.row_wrapped(row));
        let mut runs: Vec<serde_json::Value> = Vec::new();
        let mut text = String::new();
        let mut style: Option<Style> = None;
        for col in 0..cols {
            let Some(cell) = screen.cell(row, col) else { continue };
            // 全角の文字は2桁を占め、文字は1桁目が持つ。2桁目は続きのため描かない。描くと全角の文字が二重に表示されるためである。
            if cell.is_wide_continuation() {
                continue;
            }
            let here = Style::of(cell);
            if style.as_ref() != Some(&here) {
                if let Some(was) = style.take() {
                    runs.push(was.json(&text));
                }
                text.clear();
                style = Some(here);
            }
            let c = cell.contents();
            text.push_str(if c.is_empty() { " " } else { c });
        }
        if let Some(was) = style {
            runs.push(was.json(&text));
        }
        lines.push(serde_json::Value::Array(runs));
    }

    let (cr, cc) = screen.cursor_position();
    Some(serde_json::json!({
        "rows": rows,
        "cols": cols,
        "cursor": { "row": cr, "col": cc },
        "hidden": screen.hide_cursor(),
        "scrollback": screen.scrollback(),
        "wrapped": wrapped,
        "title": session.window_title(),
        "lines": lines,
    }))
}

/// セルの並びの見た目（色と強調）である。
#[derive(PartialEq, Eq)]
struct Style {
    fg: Option<String>,
    bg: Option<String>,
    bold: bool,
    italic: bool,
    underline: bool,
    inverse: bool,
}

impl Style {
    fn of(cell: &vt100::Cell) -> Style {
        Style {
            fg: colour(cell.fgcolor()),
            bg: colour(cell.bgcolor()),
            bold: cell.bold(),
            italic: cell.italic(),
            underline: cell.underline(),
            inverse: cell.inverse(),
        }
    }

    fn json(&self, text: &str) -> serde_json::Value {
        let mut o = serde_json::Map::new();
        o.insert("t".into(), serde_json::Value::String(text.to_string()));
        if let Some(f) = &self.fg {
            o.insert("f".into(), serde_json::Value::String(f.clone()));
        }
        if let Some(b) = &self.bg {
            o.insert("b".into(), serde_json::Value::String(b.clone()));
        }
        for (k, v) in [
            ("bold", self.bold),
            ("it", self.italic),
            ("ul", self.underline),
            ("inv", self.inverse),
        ] {
            if v {
                o.insert(k.into(), serde_json::Value::Bool(true));
            }
        }
        serde_json::Value::Object(o)
    }
}

/// vt100 の色を、CSS で使える値にする。名前のある16色は名前のまま渡し、ウィンドウ版のテーマに選ばせる。
/// プログラムが指定した256色とフルカラーだけを、固定の値にする。
fn colour(c: vt100::Color) -> Option<String> {
    match c {
        vt100::Color::Default => None,
        vt100::Color::Idx(i) if i < 16 => Some(format!("c{i}")),
        vt100::Color::Idx(i) => {
            let (r, g, b) = xterm256(i);
            Some(format!("#{r:02x}{g:02x}{b:02x}"))
        }
        vt100::Color::Rgb(r, g, b) => Some(format!("#{r:02x}{g:02x}{b:02x}")),
    }
}

/// xterm の256色の立方体と灰色の段階を、表ではなく計算で求める。
fn xterm256(i: u8) -> (u8, u8, u8) {
    if i < 232 {
        let i = i - 16;
        let step = |n: u8| if n == 0 { 0 } else { 55 + n * 40 };
        (step(i / 36), step((i / 6) % 6), step(i % 6))
    } else {
        let v = 8 + (i - 232) * 10;
        (v, v, v)
    }
}

/// タブのシェルの配置を、階層で表す。分割は1つのペインを2つにし、分割したペインがさらに分割される場合があるためである。
pub enum Node {
    Leaf(u64),
    Split {
        down: bool,
        /// 前半が占める割合で、0.05 から 0.95 の間である。
        ratio: f32,
        a: Box<Node>,
        b: Box<Node>,
    },
}

impl Node {
    /// ペイン `id` を、`id` と `fresh` を持つ分割に置き換える。
    pub fn split_at(&mut self, id: u64, fresh: u64, down: bool) -> bool {
        match self {
            Node::Leaf(mine) if *mine == id => {
                *self = Node::Split {
                    down,
                    ratio: 0.5,
                    a: Box::new(Node::Leaf(id)),
                    b: Box::new(Node::Leaf(fresh)),
                };
                true
            }
            Node::Leaf(_) => false,
            Node::Split { a, b, .. } => a.split_at(id, fresh, down) || b.split_at(id, fresh, down),
        }
    }

    /// ペイン `id` を取り除き、ペインが属していた分割をたたむ。ペインが1つだけの場合は false を返し、呼び出し側がタブを閉じる。
    pub fn close(&mut self, id: u64) -> bool {
        let replacement = match self {
            Node::Leaf(_) => return false,
            Node::Split { a, b, .. } => match (a.as_ref(), b.as_ref()) {
                (Node::Leaf(x), _) if *x == id => Some(std::mem::replace(b.as_mut(), Node::Leaf(0))),
                (_, Node::Leaf(y)) if *y == id => Some(std::mem::replace(a.as_mut(), Node::Leaf(0))),
                _ => None,
            },
        };
        if let Some(kept) = replacement {
            *self = kept;
            return true;
        }
        match self {
            Node::Split { a, b, .. } => a.close(id) || b.close(id),
            Node::Leaf(_) => false,
        }
    }

    /// `id` が属する分割を、指定の向きに少し動かす。ペインから外へ辿り、向きの合う最も近い分割を動かす。
    pub fn resize(&mut self, id: u64, wider: bool, down_axis: bool) -> bool {
        let Node::Split { down, ratio, a, b } = self else { return false };
        // 内側の分割から試す。画面で見える境界は、最も内側の分割のものだからである。
        if a.resize(id, wider, down_axis) || b.resize(id, wider, down_axis) {
            return true;
        }
        if *down != down_axis {
            return false;
        }
        let mut mine = Vec::new();
        a.leaves(&mut mine);
        let mut theirs = Vec::new();
        b.leaves(&mut theirs);
        let first = if mine.contains(&id) {
            true
        } else if theirs.contains(&id) {
            false
        } else {
            return false;
        };
        // ペインが分割のどちら側にいるかで「広げる」の向きが決まる。右側のペインを広げる場合は、前半の割合を減らす。
        let step = if first == wider { 0.05 } else { -0.05 };
        *ratio = (*ratio + step).clamp(0.1, 0.9);
        true
    }

    pub fn leaves(&self, out: &mut Vec<u64>) {
        match self {
            Node::Leaf(id) => out.push(*id),
            Node::Split { a, b, .. } => {
                a.leaves(out);
                b.leaves(out);
            }
        }
    }

    /// 各仕切りの位置と分割を、`places` と同じ割合の `(a_leaf, down, x, y, w, h)` で返す。`a_leaf` は分割の左か上のペインである。
    /// 分割の階層はエンジンが持つため、エンジンが計算する。ウィンドウ版は枠を置くだけで、分割の仕組みを知らずに済む。
    pub fn dividers(
        &self,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        out: &mut Vec<(u64, bool, f32, f32, f32, f32)>,
    ) {
        let Node::Split { down, ratio, a, b } = self else { return };
        let r = ratio.clamp(0.05, 0.95);
        let mut first = Vec::new();
        a.leaves(&mut first);
        if let Some(id) = first.first() {
            if *down {
                out.push((*id, true, x, y + h * r, w, 0.0));
            } else {
                out.push((*id, false, x + w * r, y, 0.0, h));
            }
        }
        if *down {
            a.dividers(x, y, w, h * r, out);
            b.dividers(x, y + h * r, w, h * (1.0 - r), out);
        } else {
            a.dividers(x, y, w * r, h, out);
            b.dividers(x + w * r, y, w * (1.0 - r), h, out);
        }
    }

    /// `id` を持つ分割を、指定の軸で `ratio` の位置に直接置く。ドラッグは方向ではなく位置を指定するためである。
    pub fn set_ratio(&mut self, id: u64, down_axis: bool, to: f32) -> bool {
        let Node::Split { down, ratio, a, b } = self else { return false };
        if a.set_ratio(id, down_axis, to) || b.set_ratio(id, down_axis, to) {
            return true;
        }
        if *down != down_axis {
            return false;
        }
        let mut mine = Vec::new();
        a.leaves(&mut mine);
        if !mine.contains(&id) {
            return false;
        }
        *ratio = to.clamp(0.1, 0.9);
        true
    }

    pub fn places(&self, x: f32, y: f32, w: f32, h: f32, out: &mut Vec<(u64, f32, f32, f32, f32)>) {
        match self {
            Node::Leaf(id) => out.push((*id, x, y, w, h)),
            Node::Split { down, ratio, a, b } => {
                let r = ratio.clamp(0.05, 0.95);
                if *down {
                    a.places(x, y, w, h * r, out);
                    b.places(x, y + h * r, w, h * (1.0 - r), out);
                } else {
                    a.places(x, y, w * r, h, out);
                    b.places(x + w * r, y, w * (1.0 - r), h, out);
                }
            }
        }
    }
}

/// ペインを閉じる要求が、どのタブに当たるかを返す。`leaves` はタブ順の各タブのペイン、`named` は指定のペイン（Shift+F10 は `None`）である。
/// 指定のペインを持つタブが無い場合は `None` を返す。フォーカスのタブと見なすと、閉じる処理が無関係のタブまで閉じるためである。
pub fn tab_for_close(leaves: &[Vec<u64>], named: Option<u64>, focused: usize) -> Option<usize> {
    match named {
        Some(id) => leaves.iter().position(|ids| ids.contains(&id)),
        None => (focused < leaves.len()).then_some(focused),
    }
}

#[cfg(test)]
mod close_tests {
    use super::*;

    #[test]
    fn a_named_pane_is_closed_in_the_tab_that_owns_it() {
        let tabs = vec![vec![1], vec![2, 3, 4], vec![5]];
        assert_eq!(tab_for_close(&tabs, Some(3), 0), Some(1));
        assert_eq!(tab_for_close(&tabs, Some(5), 0), Some(2));
    }

    #[test]
    fn a_named_pane_nobody_owns_closes_nothing() {
        // 持ち主のいないペインの番号に対して、`Some(focused)` を返さないことを確かめる。
        let tabs = vec![vec![1], vec![2, 3, 4]];
        assert_eq!(tab_for_close(&tabs, Some(99), 1), None);
        assert_eq!(tab_for_close(&tabs, Some(99), 0), None);
    }

    #[test]
    fn an_unnamed_close_means_the_focused_tab() {
        let tabs = vec![vec![1], vec![2, 3]];
        assert_eq!(tab_for_close(&tabs, None, 1), Some(1));
        // 該当するタブが無い場合は `None` を返す。
        assert_eq!(tab_for_close(&tabs, None, 7), None);
        assert_eq!(tab_for_close(&[], None, 0), None);
    }
}
