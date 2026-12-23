//! 疑似端末（PTY）で、シェルのセッションを1つ動かす。読み取りのスレッドが出力を [`vt100::Parser`] へ渡す。
//! 前端は解釈器をロックして画面を描き、出力が届いたかを `take_dirty` で確かめてから描き直す。

use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

use anyhow::Result;
use portable_pty::{native_pty_system, Child, CommandBuilder, MasterPty, PtySize};
use vt100::Parser;

/// シェルが設定したウィンドウのタイトルを持つ。タブの名前に使う。
/// 書くのは読み取りのスレッドで、読むのは前端のスレッドのため、両方から使える形で持つ。
#[derive(Clone, Default)]
pub struct TitleSink(Arc<Mutex<String>>);

impl vt100::Callbacks for TitleSink {
    fn set_window_title(&mut self, _: &mut vt100::Screen, title: &[u8]) {
        if let Ok(mut t) = self.0.lock() {
            *t = String::from_utf8_lossy(title).into_owned();
        }
    }
}

/// cian のコールバックを付けた解釈器の型である。
pub type ShellParser = Parser<TitleSink>;

mod log_sink;
use log_sink::LogSink;

/// パネルの表示範囲を過ぎた出力を、遡って読めるように残す行数である。vt100 が色を含めて保持する。
const SCROLLBACK: usize = 10_000;


/// セッションの出力のログである。読み取りのスレッドと共有し、ログを取っていなければ `None` を持つ。
type LogSlot = Arc<Mutex<Option<LogSink>>>;

pub use cian_core::viewer::TextEncoding;

/// 読み取りのスレッドが、PTY の出力を UTF-8 に直すときの文字コードである。
/// メニューから実行中に切り替えられるように共有する。
type EncSlot = Arc<Mutex<TextEncoding>>;

/// 利用者の既定のシェルを返す。Windows では `cmd.exe` ではなく Windows PowerShell を返す。
/// `cian.set_option("shell", …)` があればそちらを使い、起動できなければ `fallback_shells()` を順に試す。
pub fn default_shell() -> String {
    if cfg!(windows) {
        // 絶対パスを優先する。管理された PC では、PATH に PowerShell が無い場合があるためである。
        if let Ok(root) = std::env::var("SystemRoot") {
            let full = format!("{root}\\System32\\WindowsPowerShell\\v1.0\\powershell.exe");
            if std::path::Path::new(&full).exists() {
                return full;
            }
        }
        "powershell.exe".to_string()
    } else {
        std::env::var("SHELL").unwrap_or_else(|_| "/bin/sh".to_string())
    }
}

/// 設定のシェルを、プログラムと引数に分ける。二重引用符で囲んだ部分は1つの引数にする。
/// 分けずに渡すと、`powershell.exe -NoLogo` という名前のファイルを探して起動に失敗するためである。
pub fn split_command(spec: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut current = String::new();
    let mut quoted = false;
    let mut any = false;
    for c in spec.chars() {
        match c {
            '"' => {
                quoted = !quoted;
                any = true;
            }
            c if c.is_whitespace() && !quoted => {
                if any {
                    out.push(std::mem::take(&mut current));
                    any = false;
                }
            }
            c => {
                current.push(c);
                any = true;
            }
        }
    }
    if any {
        out.push(current);
    }
    out
}

/// 設定のシェルを起動できなかった場合に、順に試すシェルの一覧を返す。
/// シェルのパネルを空のままにせず、どのシェルを起動したかを通知するためである。
pub fn fallback_shells() -> Vec<String> {
    if cfg!(windows) {
        // PATH の PowerShell、絶対パスの PowerShell、cmd.exe の順に試す。
        // PATH に PowerShell が無い PC でも、絶対パスなら起動できる場合があるためである。
        let mut out = vec!["powershell.exe".to_string()];
        if let Ok(root) = std::env::var("SystemRoot") {
            out.push(format!("{root}\\System32\\WindowsPowerShell\\v1.0\\powershell.exe"));
        }
        if let Ok(comspec) = std::env::var("COMSPEC") {
            out.push(comspec);
        }
        out.push("cmd.exe".to_string());
        out
    } else {
        vec!["/bin/sh".to_string()]
    }
}

/// 疑似端末の中で動いているシェルを表す。
pub struct PtySession {
    parser: Arc<Mutex<ShellParser>>,
    dirty: Arc<AtomicBool>,
    writer: Box<dyn Write + Send>,
    master: Box<dyn MasterPty + Send>,
    child: Box<dyn Child + Send + Sync>,
    rows: u16,
    cols: u16,
    /// シェルを起動した時刻である。シェルが何も表示しない間、起動からの経過時間をパネルに表示するために使う。
    started: std::time::Instant,
    /// シェルの終了を、既にログに書いたかを表す。
    reported_exit: bool,
    /// セッションのログである。読み取りのスレッドと共有する。
    log: LogSlot,
    title: TitleSink,
    /// 入力の文字コードである。読み取りのスレッドと共有する。
    encoding: EncSlot,
    // 読み取りのスレッドをセッションに持たせる。スレッドは、シェルが終わるか
    // セッションを破棄して PTY が閉じたときに EOF を読んで終わる。
    _reader: JoinHandle<()>,
}

/// シェルを起動するコマンド（作業フォルダ・端末の種類・文字コードの環境変数つき）を作り、プログラムの名前と一緒に返す。
fn shell_command(cwd: &Path, shell: &str) -> Result<(CommandBuilder, String)> {
    // 設定のシェルは、そのまま渡さずにプログラムと引数に分ける（[`split_command`]）。
    let argv = split_command(shell);
    let (program, args) = argv
        .split_first()
        .ok_or_else(|| anyhow::anyhow!("シェルが設定されていません"))?;
    let mut cmd = CommandBuilder::new(program);
    for arg in args {
        cmd.arg(arg);
    }
    cmd.cwd(cwd);
    // 端末の種類を xterm-256color と伝える。プログラムが、色とカーソルの制御文字を出すようにするためである。
    cmd.env("TERM", "xterm-256color");
    // プロセスに文字コードの環境変数が無い場合は、UTF-8 を渡す。Finder から起動したウィンドウ版には無く、zsh が日本語の入力を表示できないためである。
    // Windows では渡さない。コンソールはコードページで動き、LANG と LC_CTYPE を読まないためである。
    #[cfg(not(windows))]
    if std::env::var_os("LC_ALL").is_none() && std::env::var_os("LANG").is_none() {
        cmd.env("LANG", "en_US.UTF-8");
        cmd.env("LC_CTYPE", "en_US.UTF-8");
    }
    Ok((cmd, program.to_string()))
}

/// シェルの出力を読み続け、選んだ文字コードから UTF-8 に直して、記録ファイルと画面の解釈器へ渡す。
/// シェルが出力を閉じるか、読み取りに失敗するまで返らない。別のスレッドで呼ぶ。
fn read_loop(
    reader: &mut Box<dyn Read + Send>,
    reader_parser: &Arc<Mutex<ShellParser>>,
    reader_dirty: &AtomicBool,
    reader_log: &LogSlot,
    reader_enc: &EncSlot,
) {
    let mut buf = [0u8; 8192];
    // シェルから出力が届いたかを記録ファイルに書く。パネルが空の場合に、シェルが起動していないのか、出力が無いのか、出力を表示できないのかを調べるためである。
    let mut heard = false;
    let started = std::time::Instant::now();
    let mut last_told = started;
    loop {
        match reader.read(&mut buf) {
            Ok(0) => {
                cian_core::log::log(&format!(
                    "pty reader: end of output after {:?}{}",
                    started.elapsed(),
                    if heard { "" } else { ", having heard nothing at all" },
                ));
                break; // EOF はシェルが PTY を閉じたことを表す
            }
            Ok(n) => {
                // 届いた出力は、1秒に1行まで記録ファイルに書く。不具合を調べる際は、いつ何を出力したかが分かれば足り、全文は要らないためである。
                let now = std::time::Instant::now();
                let due = !heard
                    || now.duration_since(last_told) >= std::time::Duration::from_secs(1);
                if due && cian_core::log::enabled() {
                    last_told = now;
                    let taste: String = String::from_utf8_lossy(&buf[..n.min(48)])
                        .chars()
                        .map(|c| if c.is_control() { '.' } else { c })
                        .collect();
                    cian_core::log::log(&format!(
                        "pty reader: {n} bytes at {:?}: {taste}",
                        started.elapsed(),
                    ));
                }
                heard = true;
                // 選んだ文字コードが UTF-8 でない場合は、UTF-8 に直してから渡す。1文字のバイトが2回の読み取りに分かれた場合は、分かれた1文字だけが文字化けする。
                let enc = reader_enc.lock().map(|e| *e).unwrap_or(TextEncoding::Utf8);
                let owned;
                let bytes: &[u8] = if enc == TextEncoding::Utf8 {
                    &buf[..n]
                } else {
                    owned = enc.decode(&buf[..n]).into_bytes();
                    &owned
                };
                // 解釈器が失敗しても出力が残るよう、解釈器より先にセッションのログへ書く。
                if let Ok(mut slot) = reader_log.lock() {
                    if let Some(sink) = slot.as_mut() {
                        sink.write_bytes(bytes);
                    }
                }
                match reader_parser.lock() {
                    Ok(mut p) => p.process(bytes),
                    // ほかのスレッドのパニックで解釈器のロックを使えない場合は、画面を更新できない。理由をログに書いて、読み取りを終える。
                    Err(_) => {
                        cian_core::log::log(
                            "pty reader: parser mutex poisoned; pane output stops here",
                        );
                        break;
                    }
                }
                reader_dirty.store(true, Ordering::Relaxed);
            }
            Err(e) => {
                if cian_core::log::enabled() {
                    cian_core::log::log(&format!("pty reader: read error: {}", e));
                }
                break;
            }
        }
    }
    // シェルが終わったことを前端が画面に反映できるよう、最後に描き直しを求める。
    reader_dirty.store(true, Ordering::Relaxed);
}

impl PtySession {
    /// `shell` を PTY で起動する。起動できなければ、`fallback_shells()` を順に試す。
    /// 設定のシェルと違うシェルを起動した場合は、呼び出し側が表示する通知も返す。
    pub fn start(
        cwd: &Path,
        shell: &str,
        rows: u16,
        cols: u16,
    ) -> Result<(Self, Option<String>)> {
        let first = match Self::new(cwd, shell, rows, cols) {
            Ok(s) => return Ok((s, None)),
            Err(e) => e,
        };
        let asked = split_command(shell).first().cloned().unwrap_or_default();
        for candidate in fallback_shells() {
            if candidate == shell || candidate == asked {
                continue;
            }
            if let Ok(s) = Self::new(cwd, &candidate, rows, cols) {
                return Ok((
                    s,
                    Some(format!("{shell} を起動できないため、{candidate} を使います（{first}）")),
                ));
            }
        }
        Err(first)
    }

    /// `rows`×`cols` の新しい PTY で、`cwd` を作業ディレクトリにして `shell` を起動する。
    pub fn new(cwd: &Path, shell: &str, rows: u16, cols: u16) -> Result<Self> {
        let rows = rows.max(1);
        let cols = cols.max(1);

        let pty_system = native_pty_system();
        let pair = pty_system.openpty(PtySize {
            rows,
            cols,
            pixel_width: 0,
            pixel_height: 0,
        })?;

        let (cmd, program) = shell_command(cwd, shell)?;

        let child = pair.slave.spawn_command(cmd)?;
        cian_core::log::log(&format!(
            "pty: {program:?} started in a {cols}x{rows} pty at {}",
            cwd.display(),
        ));
        // スレーブの側を閉じる。シェルが終わったときに、マスターの側が EOF を読めるようにするためである。
        drop(pair.slave);

        let mut reader = pair.master.try_clone_reader()?;
        let writer = pair.master.take_writer()?;

        let title = TitleSink::default();
        let parser = Arc::new(Mutex::new(ShellParser::new_with_callbacks(
            rows,
            cols,
            SCROLLBACK,
            title.clone(),
        )));
        let dirty = Arc::new(AtomicBool::new(true));

        let log: LogSlot = Arc::new(Mutex::new(None));
        let encoding: EncSlot = Arc::new(Mutex::new(TextEncoding::Utf8));
        let reader_parser = Arc::clone(&parser);
        let reader_dirty = Arc::clone(&dirty);
        let reader_log = Arc::clone(&log);
        let reader_enc = Arc::clone(&encoding);
        let reader = std::thread::spawn(move || {
            read_loop(&mut reader, &reader_parser, &reader_dirty, &reader_log, &reader_enc)
        });

        Ok(Self {
            parser,
            dirty,
            writer,
            master: pair.master,
            child,
            rows,
            cols,
            started: std::time::Instant::now(),
            reported_exit: false,
            log,
            title,
            encoding,
            _reader: reader,
        })
    }

    /// シェルの出力を UTF-8 に直すときの、現在の文字コードを返す。
    pub fn encoding(&self) -> TextEncoding {
        self.encoding.lock().map(|e| *e).unwrap_or(TextEncoding::Utf8)
    }

    /// シェルの出力を UTF-8 に直すときの文字コードを設定する。次の出力から使う。
    /// 既に描いた文字は変わらない。
    pub fn set_encoding(&self, enc: TextEncoding) {
        if let Ok(mut e) = self.encoding.lock() {
            *e = enc;
        }
        self.dirty.store(true, Ordering::Relaxed);
    }

    /// セッションの出力から制御シーケンスを除いたログを `path` に書き始める。
    /// 既に取っているログは置き換える。読み取りのスレッドが、次の読み取りから書く。
    pub fn start_log(&self, path: &Path) -> Result<()> {
        let sink = LogSink::create(path)?;
        if let Ok(mut slot) = self.log.lock() {
            *slot = Some(sink);
        }
        Ok(())
    }

    /// ログを止め、ファイルをフラッシュして閉じる。
    pub fn stop_log(&self) {
        if let Ok(mut slot) = self.log.lock() {
            *slot = None;
        }
    }

    pub fn is_logging(&self) -> bool {
        self.log.lock().map(|s| s.is_some()).unwrap_or(false)
    }

    /// ログを書いているファイルのパスを返す。ログを取っていなければ `None` を返す。
    pub fn log_path(&self) -> Option<PathBuf> {
        self.log.lock().ok().and_then(|s| s.as_ref().map(|k| k.path().to_path_buf()))
    }

    /// 表示を `lines` 行だけ遡り（負の値なら戻り）、遡った後の位置を返す。0 は最新の出力である。
    /// 位置は最新の行から数えるため、出力が増えると、表示している行もずれる。
    pub fn scroll_back(&self, lines: isize) -> usize {
        let Ok(mut p) = self.parser.lock() else { return 0 };
        let at = p.screen().scrollback() as isize;
        let to = at.saturating_add(lines).clamp(0, SCROLLBACK as isize) as usize;
        p.screen_mut().set_scrollback(to);
        self.dirty.store(true, Ordering::Relaxed);
        // 残っている行の分までしか遡れないため、実際に遡った位置を vt100 から取得して返す。
        p.screen().scrollback()
    }

    /// 表示を最新の出力に戻す。`write_input` が呼ぶため、キーを押下すると最新の出力に戻る。
    pub fn scroll_to_bottom(&self) {
        if let Ok(mut p) = self.parser.lock() {
            if p.screen().scrollback() != 0 {
                p.screen_mut().set_scrollback(0);
                self.dirty.store(true, Ordering::Relaxed);
            }
        }
    }

    /// 表示が遡っている行数を返す。最新の出力を表示している間は 0 である。
    pub fn scrollback_pos(&self) -> usize {
        self.parser.lock().map(|p| p.screen().scrollback()).unwrap_or(0)
    }

    /// シェルが最後に設定したウィンドウのタイトルを返す。無ければ空の文字列を返す。
    pub fn window_title(&self) -> String {
        self.title.0.lock().map(|t| t.clone()).unwrap_or_default()
    }

    /// 共有の解釈器を返す。前端はロックして `.screen()` で画面を描く。
    pub fn parser(&self) -> &Arc<Mutex<ShellParser>> {
        &self.parser
    }

    /// 前の呼び出しの後に出力が届いたかを返し、記録を「届いていない」に戻す。前端は戻り値で描き直すかを決める。
    pub fn take_dirty(&self) -> bool {
        self.dirty.swap(false, Ordering::Relaxed)
    }

    /// 端末の入力として符号化済みのバイトを、シェルへ送る。
    pub fn write_input(&mut self, bytes: &[u8]) {
        // 入力したら、表示を最新の出力に戻す。vt100 は `cell()` を遡った画面から返し、
        // `cursor_position()` を最新の画面から返す。戻さないと、古い出力の表示の上でカーソルだけが動く。
        self.scroll_to_bottom();
        let _ = self.writer.write_all(bytes);
        let _ = self.writer.flush();
    }

    /// PTY と解釈器の画面の大きさを変える。大きさが同じなら何もしない。
    pub fn resize(&mut self, rows: u16, cols: u16) {
        let rows = rows.max(1);
        let cols = cols.max(1);
        if rows == self.rows && cols == self.cols {
            return;
        }
        self.rows = rows;
        self.cols = cols;
        let _ = self.master.resize(PtySize {
            rows,
            cols,
            pixel_width: 0,
            pixel_height: 0,
        });
        if let Ok(mut p) = self.parser.lock() {
            p.screen_mut().set_size(rows, cols);
        }
        self.dirty.store(true, Ordering::Relaxed);
    }

    /// PTY の現在の大きさ（行, 桁）を返す。
    pub fn size(&self) -> (u16, u16) {
        (self.rows, self.cols)
    }

    /// シェルを待たずに、すぐ終了させる。Windows の疑似コンソールは、閉じるときに中のプログラムの終了を待つ。
    /// 応答しないシェルを待つと cian のウィンドウが閉じなくなるため、先にシェルを終了させる。
    pub fn kill_now(&mut self) {
        let _ = self.child.kill();
    }

    /// シェルを起動してからの経過時間を返す。
    pub fn age(&self) -> std::time::Duration {
        self.started.elapsed()
    }

    /// 画面に何も表示されていないかを返す。シェルが制御シーケンスだけを出して止まっている場合も true になる。
    /// Windows で、OneDrive にあるプロファイルを読み込む場合は、何も表示しない時間が長くなる。
    pub fn screen_is_blank(&self) -> bool {
        match self.parser.lock() {
            Ok(p) => p.screen().contents().trim().is_empty(),
            Err(_) => false,
        }
    }

    /// シェルのプロセスがまだ動いているかを返す。
    pub fn is_alive(&mut self) -> bool {
        match self.child.try_wait() {
            // 実行中である。
            Ok(None) => true,
            // 終了コードを持って終了した。パネルを閉じ、終了コードを1回だけ表示する。
            // 利用者が終了コードを見て、シェルの問題か cian の問題かを見分けられるようにするためである。
            Ok(Some(status)) => {
                if !self.reported_exit {
                    self.reported_exit = true;
                    cian_core::log::log(&format!(
                        "pty: the shell exited after {:?} with {status:?}",
                        self.started.elapsed(),
                    ));
                }
                false
            }
            // 状態を取得できない場合は、動いているものとして扱う。終了として扱うと、
            // パネルが開いた直後に閉じ、シェルが起動しないように見えるためである。
            Err(_) => true,
        }
    }
}

impl Drop for PtySession {
    fn drop(&mut self) {
        // タブを閉じたらシェルを終了させる。読み取りのスレッドは EOF を読んで自分で終わる。
        let _ = self.child.kill();
    }
}




#[cfg(test)]
mod tests {
    use super::*;

    /// 入力したとおりの `cian.set_option("shell", …)` を、プログラムと引数に分ける。
    #[test]
    fn a_shell_with_arguments_is_split_into_program_and_arguments() {
        assert_eq!(split_command("powershell.exe -NoLogo"), ["powershell.exe", "-NoLogo"]);
        assert_eq!(split_command("pwsh"), ["pwsh"]);
        assert_eq!(split_command("  /bin/zsh   -l  "), ["/bin/zsh", "-l"]);
    }

    /// 空白を含む Windows のパスを、二重引用符で書ける。
    #[test]
    fn quotes_group_a_path_with_spaces() {
        assert_eq!(
            split_command("\"C:\\Program Files\\PowerShell\\7\\pwsh.exe\" -NoLogo"),
            ["C:\\Program Files\\PowerShell\\7\\pwsh.exe", "-NoLogo"]
        );
    }

    #[test]
    fn nothing_configured_is_no_arguments_rather_than_one_empty_one() {
        assert!(split_command("").is_empty());
        assert!(split_command("   ").is_empty());
    }

    /// 起動を試すシェルの中に、OS に最初から入っているシェルがあることを確かめる。
    #[test]
    fn the_fallbacks_end_somewhere_that_exists() {
        let last = fallback_shells();
        assert!(!last.is_empty());
        if cfg!(windows) {
            assert!(last.iter().any(|s| s.to_lowercase().contains("cmd.exe")));
            assert!(last.iter().any(|s| s.to_lowercase().contains("powershell")));
        } else {
            assert!(last.iter().any(|s| s == "/bin/sh"));
        }
    }
}

#[cfg(test)]
mod scroll_tests {
    use super::*;

    /// 遡った状態で入力したら、表示が最新の出力に戻る。
    /// 戻らないと、古い出力の表示の上でカーソルだけが動き、シェルが止まったように見えるためである。
    #[test]
    fn writing_returns_the_view_to_the_bottom() {
        let cwd = std::env::temp_dir();
        let Ok((session, _note)) = PtySession::start(&cwd, &default_shell(), 24, 80) else {
            // PTY を使えない環境では、確かめることが無い。
            return;
        };
        let session = std::sync::Arc::new(std::sync::Mutex::new(session));
        // 1画面に収まらない量を出力させ、遡れるようにする。
        {
            let mut s = session.lock().unwrap();
            for _ in 0..80 {
                s.write_input(b"echo cian-scroll-test\n");
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(900));
        {
            let s = session.lock().unwrap();
            s.scroll_back(20);
        }
        let back = session.lock().unwrap().scrollback_pos();
        if back == 0 {
            // シェルの出力が1画面に満たず、遡れなかった。戻ることを確かめられないため終える。
            return;
        }
        session.lock().unwrap().write_input(b"\n");
        assert_eq!(session.lock().unwrap().scrollback_pos(), 0,
                   "a keystroke must return the view to live output");
    }
}
