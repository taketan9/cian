//! シェルパネルのシェルを動かす。Electron の側で動かすには `node-pty` が必要で、C++ のビルド環境が要るため、エンジンで動かす。
//! `cian-pty` は端末版と同じ `portable-pty` と `vt100` を使う。ウィンドウ版は、入力されたキーを送り、エンジンが返した画面を描く。

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use cian_pty::PtySession;

use crate::wire::Out;

/// 画面の変更を確かめる間隔（ミリ秒）である。変更があったかのフラグだけを調べるため、短い間隔でも負荷は小さい。
const TICK_MS: u64 = 30;

/// `ssh` がパスワードを求めたときに、代わりに入力するパスワードである。`ssh` は、パスワードを引数で受け取れないためである。
struct PendingAuth {
    secret: String,
    until: std::time::Instant,
}

/// 画面がパスワードを求めている場合に、保持しているパスワードを入力する。ログや画面には出さない。
/// 端末で Enter を押下した場合と同じく、末尾には `\n` ではなく CR を送る。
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
    /// 自動で入力するパスワードである。画面を監視するスレッドと共用する。
    auth: Arc<Mutex<Option<PendingAuth>>>,
    /// シェルの番号で、シェルが送る各画面に付ける。表示していないタブのシェルも画面を送るため、番号が無いと、別のタブの画面で上書きされる。
    pub id: u64,
    pub rows: u16,
    pub cols: u16,
    /// シェルを起動したコマンドである。AI が `cmd.exe` と PowerShell のどちらのコマンドを書くかを決めるために持つ。
    pub program: String,
}

impl Shell {
    /// `program` は起動するシェルで、呼び出し側が `cian.set_option("shell", …)` を読んで決め、無い場合は OS の既定を使う。
    /// エンジンで既定のシェルに固定すると、ウィンドウ版では利用者の設定が適用されないためである。
    pub fn start(
        id: u64,
        cwd: &std::path::Path,
        rows: u16,
        cols: u16,
        program: &str,
        out: Out,
    ) -> anyhow::Result<Self> {
        let shell = program.to_string();
        // `start` は、指定のシェルを起動できない場合に、別のシェルを代わりに起動し、理由の文を `note` で返す。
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
                // シェルが自分で終了したか（`exit`・Ctrl+D・異常終了）を、1秒に約4回確かめる。確かめないと、終了したシェルのペインが残るためである。
                ticks += 1;
                // エンジンが自分でシェルを止めた場合は通知しない。止めた後は `is_alive()` も false を返すため、`watch_stop` を読み直して
                // 区別する。通知すると、ウィンドウ版が閉じる要求を2回送るためである。
                if ticks % 8 == 0
                    && !watch.lock().map(|mut s| s.is_alive()).unwrap_or(false)
                    && !watch_stop.load(Ordering::Relaxed)
                {
                    // 終了したシェルの番号を通知し、ウィンドウ版が、番号のペインだけを閉じる。
                    out.event("shellexit", serde_json::json!({ "id": id }));
                    return;
                }
                let dirty = watch.lock().map(|s| s.take_dirty()).unwrap_or(false);
                if !dirty {
                    continue;
                }
                let Ok(mut s) = watch.lock() else { continue };
                // 画面を送る前に、求められているパスワードを入力する。
                send_pending_auth(&mut s, &watch_auth);
                if let Some(mut grid) = render(&s) {
                    grid["id"] = serde_json::json!(id);
                    out.event("shell", grid);
                }
            }
            // `Shell` を破棄して監視を終える場合は、通知しない。ウィンドウ版の要求で閉じたためである。
        });

        Ok(Shell { session, stop, auth, id, rows, cols, program: shell })
    }

    /// ワーカーのスレッドに渡すハンドルを返す。`Shell` 自体はスレッドをまたげないため、書き込みと待機だけができる型を渡す。
    pub fn handle(&self) -> Handle {
        Handle { session: Arc::clone(&self.session) }
    }

    /// 新しい `ssh` を入力する前に呼び、前の接続で使わなかったパスワードを消す。残すと、次のサーバーの入力欄に送られるためである。
    /// シェルが別の接続のパスワードを待っている場合はエラーを返す。続けると、コマンドと次のパスワードが、待っている側に届くためである。
    pub fn begin_ssh(&self) -> anyhow::Result<()> {
        if self.contents().is_some_and(|c| cian_core::auth::looks_like_password_prompt(&c)) {
            anyhow::bail!("接続していません。このシェルはパスワードの入力を待っています。先に入力するか、別のシェルで接続してください");
        }
        if let Ok(mut slot) = self.auth.lock() {
            *slot = None;
        }
        Ok(())
    }

    /// シェルが次にパスワードを求めたときに、自動で入力するパスワードを設定する。`AUTH_WINDOW` を過ぎると、使われなくても消す。
    /// 鍵でログインするとパスワードを求められず、残しておくと、後で別の画面に入力してしまう危険があるためである。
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

    /// 今の画面を返す。シェルパネルを開いた直後など、更新の通知を待たずに表示するために使う。
    pub fn screen(&self) -> Option<serde_json::Value> {
        self.session.lock().ok().and_then(|s| render(&s)).map(|mut g| {
            g["id"] = serde_json::json!(self.id);
            g
        })
    }

    /// シェルが設定したウィンドウのタイトルを返す。リモートにログインしている場合は `user@host` が入ることが多く、接続先の判断に使う。
    pub fn title(&self) -> Option<String> {
        let t = self.session.lock().ok().map(|s| s.window_title())?;
        (!t.trim().is_empty()).then_some(t)
    }

    /// 表示中の画面を、色などを除いた文字列で返す。AI に渡すために使う。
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

/// マクロを実行するワーカーが、シェルへの入力と、表示を待つために使うハンドルである。
pub struct Handle {
    session: Arc<Mutex<PtySession>>,
}

impl Handle {
    pub fn write(&self, bytes: &[u8]) {
        if let Ok(mut s) = self.session.lock() {
            s.write_input(bytes);
        }
    }

    /// `text` が画面に出るか、`secs` 秒が経つまで待つ。大文字と小文字は区別しない。マクロが、プロンプトの表示を待ってから入力するために使う。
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

/// 画面を、色などの同じ文字をまとめた形で返す。1文字ずつ送ると、データの量が多くなるためである。
fn render(session: &PtySession) -> Option<serde_json::Value> {
    let parser = session.parser().lock().ok()?;
    let screen = parser.screen();
    let (rows, cols) = screen.size();
    let mut lines = Vec::with_capacity(rows as usize);

    // 各行が次の行へ折り返しているかも、ウィンドウ版へ渡す。
    // 渡さないと、折り返した長い1行をコピーしたときに、折り返しの位置に改行が入るためである。
    let mut wrapped = Vec::with_capacity(rows as usize);

    for row in 0..rows {
        wrapped.push(screen.row_wrapped(row));
        let mut runs: Vec<serde_json::Value> = Vec::new();
        let mut text = String::new();
        let mut style: Option<Style> = None;
        for col in 0..cols {
            let Some(cell) = screen.cell(row, col) else { continue };
            // 全角の文字は2桁を使い、1桁目に文字が入っている。2桁目は飛ばす。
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

/// 文字の見た目（色と強調）である。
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

/// vt100 の色を、CSS で使える値にする。基本の16色は名前のまま渡し、実際の色はウィンドウ版の配色で決める。
/// 256色とフルカラーは、プログラムが指定した色をそのまま渡す。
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

/// xterm の256色の番号から、RGB の値を計算する。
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

/// タブの中のシェルの配置を表す。分割したペインをさらに分割できるように、階層にする。
pub enum Node {
    Leaf(u64),
    Split {
        down: bool,
        /// 左か上の側が占める割合で、0.05 から 0.95 の間である。
        ratio: f32,
        a: Box<Node>,
        b: Box<Node>,
    },
}

impl Node {
    /// ペイン `id` を2つに分割し、新しいペイン `fresh` を置く。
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

    /// ペイン `id` を取り除き、隣のペインを空いた場所まで広げる。ペインが1つだけの場合は false を返し、呼び出し側がタブを閉じる。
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

    /// ペイン `id` の仕切りを、指定の向きに少し動かす。向きの合う仕切りのうち、ペインに最も近いものを動かす。
    pub fn resize(&mut self, id: u64, wider: bool, down_axis: bool) -> bool {
        let Node::Split { down, ratio, a, b } = self else { return false };
        // 内側の分割から試す。ペインに接している仕切りは、最も内側の分割のものだからである。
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
        // 左か上のペインを広げる場合は割合を増やし、右か下のペインを広げる場合は割合を減らす。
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

    /// 各仕切りの位置を、`places` と同じ割合の `(a_leaf, down, x, y, w, h)` で返す。`a_leaf` は仕切りの左か上のペインである。
    /// ウィンドウ版が、ドラッグで動かせる仕切りを表示するために使う。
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

    /// ペイン `id` が属する分割の仕切りを、指定の位置へ動かす。仕切りのドラッグで使う。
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
/// 指定のペインを持つタブが無い場合は `None` を返す。フォーカスのタブを代わりに返すと、無関係のタブを閉じてしまうためである。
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
        // どのタブにも無いペインの番号に対して、フォーカスのタブを返さないことを確かめる。
        let tabs = vec![vec![1], vec![2, 3, 4]];
        assert_eq!(tab_for_close(&tabs, Some(99), 1), None);
        assert_eq!(tab_for_close(&tabs, Some(99), 0), None);
    }

    #[test]
    fn an_unnamed_close_means_the_focused_tab() {
        let tabs = vec![vec![1], vec![2, 3]];
        assert_eq!(tab_for_close(&tabs, None, 1), Some(1));
        // フォーカスの番号のタブが無い場合は `None` を返す。
        assert_eq!(tab_for_close(&tabs, None, 7), None);
        assert_eq!(tab_for_close(&[], None, 0), None);
    }
}

#[cfg(test)]
mod password_tests {
    use super::*;
    use std::time::{Duration, Instant};

    fn fake_shell(dir: &std::path::Path, script: &str) -> Shell {
        let path = dir.join("fake.sh");
        std::fs::write(&path, script).unwrap();
        Shell::start(1, dir, 24, 80, &format!("/bin/sh {}", path.display()), Out::piped().0).unwrap()
    }

    fn shows(sh: &Shell, text: &str) -> bool {
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(20) {
            if sh.contents().is_some_and(|c| c.contains(text)) {
                return true;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        false
    }

    /// 前の接続で使わなかったパスワードを、同じシェルの次の接続に送らないことを確かめる。
    #[test]
    fn the_next_connection_never_gets_the_last_ones_password() {
        if cfg!(windows) {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let sh = fake_shell(dir.path(), "echo ready; read line; printf 'password: '; read got; echo \"got=$got\"; sleep 30\n");
        assert!(shows(&sh, "ready"));
        sh.arm_auth("hunter2".into());
        sh.begin_ssh().unwrap();
        sh.write(b"ssh b\r");
        assert!(shows(&sh, "password:"));
        std::thread::sleep(Duration::from_millis(500));
        assert!(!sh.contents().unwrap().contains("got="), "前の接続のパスワードを送っている");
    }

    /// 別の接続のパスワードを待っているシェルでは、接続を始めないことを確かめる。
    #[test]
    fn a_waiting_password_prompt_refuses_a_new_connection() {
        if cfg!(windows) {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let sh = fake_shell(dir.path(), "printf 'password: '; read got; sleep 30\n");
        assert!(shows(&sh, "password:"));
        assert!(sh.begin_ssh().unwrap_err().to_string().contains("パスワードの入力を待っています"));
    }
}
