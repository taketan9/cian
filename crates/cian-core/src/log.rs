//! 利用者が求めた場合だけ、診断のログをファイルに書く。全画面の TUI は端末に出力すると画面が崩れるためである。
//! `CIAN_LOG=<パス>` で起動するか、実行中に `:log on` で始める。どちらも無い場合、各呼び出しは何もしない。

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

/// ログの書き先を持つ。ログが止まっている場合は `None` である。
/// 最初に参照したときに `$CIAN_LOG` から読み、その後は [`start`] と [`stop`] が書き換える。
fn state() -> &'static Mutex<Option<PathBuf>> {
    static STATE: OnceLock<Mutex<Option<PathBuf>>> = OnceLock::new();
    STATE.get_or_init(|| {
        Mutex::new(
            std::env::var_os("CIAN_LOG")
                .filter(|s| !s.is_empty())
                .map(PathBuf::from)
                .and_then(|p| resolve(&p).ok()),
        )
    })
}

/// `asked` を、追記できるパスに変える。ディレクトリが無い場合は作り、それでも書けない場合は一時ディレクトリに書く。
/// Desktop が OneDrive にある Windows では `%USERPROFILE%\Desktop` が無く、ログがどこにも書かれないためである。
fn resolve(asked: &Path) -> Result<PathBuf, String> {
    if let Some(dir) = asked.parent().filter(|d| !d.as_os_str().is_empty()) {
        let _ = std::fs::create_dir_all(dir);
    }
    if writable(asked) {
        return Ok(asked.to_path_buf());
    }
    // 代わりのファイルに、求められたファイルの名前を付ける。2つのセッションのログが同じファイルに混ざらないためである。
    let name = asked.file_name().unwrap_or_else(|| std::ffi::OsStr::new("cian.log"));
    let fallback = std::env::temp_dir().join(name);
    if writable(&fallback) {
        Ok(fallback)
    } else {
        Err(format!("{} cannot be written to, and neither can {}", asked.display(), fallback.display()))
    }
}

/// パスに1行を追記できるかを返す。ファイルを作って1度だけ確かめる。
fn writable(path: &Path) -> bool {
    std::fs::OpenOptions::new().create(true).append(true).open(path).is_ok()
}

/// `:log on` でパスを指定しなかった場合の書き先を返す。一時ディレクトリに置く。
/// 一時ディレクトリはどの機械にもあり、管理された Windows でも書けて、余計なファイルが利用者の目に触れないためである。
pub fn default_path() -> PathBuf {
    std::env::temp_dir().join("cian.log")
}

/// ログの書き先を返す。前端が利用者に書き先を伝えるために使う。ログが止まっている場合は `None` を返す。
/// 書き先は求めたパスと違う場合がある（[`resolve`] を参照）。
pub fn destination() -> Option<PathBuf> {
    state().lock().ok().and_then(|g| g.clone())
}

/// ログが動いているかを返す。呼び出し側は、止まっている場合に重いメッセージを作らずに済む。
pub fn enabled() -> bool {
    destination().is_some()
}

/// `path`（指定が無ければ [`default_path`]）への書き込みを始め、実際の書き先を返す。
/// 実際の書き先は、求めた場所と違う場合がある。
pub fn start(path: Option<&Path>) -> Result<PathBuf, String> {
    let asked = path.map(Path::to_path_buf).unwrap_or_else(default_path);
    let resolved = resolve(&asked)?;
    // 最初の行を書く前に、ロックを手放す。`log` も同じロックで書き先を調べ、`std::sync::Mutex` は再入できない。
    // ロックを持ったまま書くと、スレッドが自分を待って止まる。
    match state().lock() {
        Ok(mut g) => *g = Some(resolved.clone()),
        Err(_) => return Err("the log is held by a thread that panicked".into()),
    }
    log("--- log started ---");
    Ok(resolved)
}

/// 書き込みを止め、それまでの書き先を返す。止まっていた場合は `None` を返す。
pub fn stop() -> Option<PathBuf> {
    // 終わりの行を先に書く。`log` は、これから取るロックを使うためである（`start` と同じ理由）。
    log("--- log stopped ---");
    state().lock().ok().and_then(|mut g| g.take())
}

/// 時刻つきの1行をログファイルに追記する。パニックせず、失敗しても利用者に伝えない。
/// ログのパスが壊れていても、ファイラーを止めないためである。
pub fn log(msg: &str) {
    let Some(path) = destination() else { return };
    // 書き込みを1本にまとめる。UI のスレッドと PTY を読むスレッドの行が、行の途中で混ざらないためである。
    static LOCK: OnceLock<Mutex<()>> = OnceLock::new();
    let _guard = LOCK.get_or_init(|| Mutex::new(())).lock();

    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| format!("{}.{:03}", d.as_secs(), d.subsec_millis()))
        .unwrap_or_else(|_| "?".to_string());

    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&path) {
        let _ = writeln!(f, "[{}] {}", stamp, msg);
    }
}
