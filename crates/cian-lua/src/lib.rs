//! mlua で利用者の設定 `init.lua` を読み、Lua から呼べる `cian` の API を用意する。場所は `CIAN_CONFIG_DIR` で変えられる。
//! 読み込みのエラーは [`Config::errors`] に集め、cian は起動を止めずに既定値を使う。色は文字列のまま前端へ渡す。

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::rc::Rc;

use mlua::{Function, FromLua, Lua, Table, Value};

pub mod count;
pub mod macro_script;
pub mod macros;
pub mod settings_edit;
pub mod settings_keymap;
pub mod settings_list;
pub mod settings_schema;
pub mod settings_snips;
pub mod settings_ssh;
pub mod shortcuts;

/// 利用者が書いたままの色の指定である（`"#rrggbb"`・`"cyan"` などの名前・`"r,g,b"`）。解釈は前端が行う。
pub type ColorSpec = String;

/// 利用者が上書きする色である。`None` は組み込みの既定の色を使うことを表す。
#[derive(Debug, Clone, Default)]
pub struct Theme {
    /// 元にする配色の名前である（例: "solarized-light"）。未設定なら組み込みの暗い配色を使う。
    /// 下の項目ごとの上書きは、配色の上に重ねて適用される。
    pub preset: Option<String>,
    pub accent: Option<ColorSpec>,
    pub status_bg: Option<ColorSpec>,
    pub selected_bg: Option<ColorSpec>,
    pub visual_bg: Option<ColorSpec>,
    pub mark_fg: Option<ColorSpec>,
}

/// 動作の設定である。`None` は組み込みの既定値を使うことを表す。
#[derive(Debug, Clone, Default)]
pub struct Options {
    /// サーバーとの転送の速さの上限である（`"2M"`・`"500k"`・`"1.5MB/s"`）。未設定なら速さを制限しない。
    pub transfer_limit: Option<String>,
    /// SFTP の転送の後にサーバーのファイルを読み直し、チェックサムが違えば警告する。初期設定では無効である。
    /// ファイルをもう一度読むため通信量が増える。通信量より正しさを優先する場合に有効にする。SCP では検証できない。
    pub verify_transfers: Option<bool>,
    /// 組み込みのシェルのパネルで起動するプログラムである（例: "powershell.exe"）。
    pub shell: Option<String>,
    /// 分割・最大化・閉じる動きのアニメーションの時間（ミリ秒）である。`0` ならアニメーションを止める。
    pub animation_ms: Option<u64>,
    /// ウィンドウ版の起動時の表示で、`"classic"` か `"details"` である。端末版は使わない。
    /// 既定は2画面の `"classic"` である。`"details"` は1画面ずつ表示し、エクスプローラーの一覧に近い。
    pub view: Option<String>,
    /// 状態行の上に、使えるキーのヒントを1行で表示するかを持つ。既定は true である。
    pub key_hints: Option<bool>,
    /// 組み込みのエディタの操作体系で、`"vim"` か `"notepad"` である。既定は vim である。
    /// `"notepad"` では矢印でカーソルが動き、Shift と矢印で選択し、文字のキーは文字を入力する。`T` のメニューで切り替えられる。
    pub edit_style: Option<String>,
    /// 枠の角の形で、"rounded" か "plain" である。未設定なら端末ごとの既定を使う。
    pub borders: Option<String>,
    /// 起動時にドットファイルを表示する。既定は true である。
    pub show_hidden: Option<bool>,
    /// Nerd Font の字形（ファイルの種類のアイコン、ブランチやディスクの記号）を使う。既定は false である。
    /// 書体の無い端末では、アイコンの位置に四角（□）が並ぶためである。ウィンドウ版は書体を同梱し、`nerd_fonts` を読まない。
    pub nerd_fonts: Option<bool>,
    /// タブの幅（桁数）で、既定は 4 である。タブ区切りのデータの列が揃わない場合は 8 にする。
    pub tab_width: Option<usize>,
    /// パスを指定せずに起動したときに、両方のペインで開くディレクトリである。
    /// 未設定の場合、端末版はデスクトップ、無ければホームを開く。ウィンドウ版はホームを開く。
    pub home: Option<String>,
    /// キーのマニュアルとヘルプの言語で、"ja"（既定）か "en" である。
    pub lang: Option<String>,
    /// キーのマニュアル（`?`）と右クリックのメニューだけの言語である。未設定なら `lang` に従う。
    pub menu_lang: Option<String>,
    /// ビューアの `E` と `:edit` で使う外部エディタのコマンドである（例: "nvim"・"code -w"）。
    /// 未設定なら $VISUAL・$EDITOR を使い、無ければ PATH の nvim・vim・vi の順に探す。
    pub editor: Option<String>,
    /// コピー・移動・削除・圧縮・転送などの長い作業が終わったら、端末のベルとデスクトップの通知（OSC 9）を出す。
    /// 既定は true である。作業が `notify_min_secs` 秒以上かかった場合だけ通知する。
    pub notify: Option<bool>,
    /// 起動時にカーソルに追従するプレビューを有効にする（シェルのパネルがカーソルのファイルを表示する）。
    /// 端末版の既定は true、ウィンドウ版の既定は false である。`:preview` と `T` のメニューで切り替えられる。
    pub preview: Option<bool>,
    /// クラウドにだけあるファイルを、grep・:count・:dupes・プレビューがダウンロードして読んでよいかを持つ。
    /// 初期設定では無効で、読まずに飛ばす（`cian_core::cloud` を参照）。
    pub read_cloud_files: Option<bool>,
    /// 終わりを通知する作業の、所要時間の下限（秒）である。既定は 5 で、下限より短い作業では通知しない。
    pub notify_min_secs: Option<u64>,
    /// カーソルに追従するプレビューが開かない拡張子である（点を付けず、大文字と小文字を区別しない。例: `{ "vsix", "iso" }`）。
    /// 中身の一覧を作るのに時間のかかる書庫などを、カーソルを置いただけで読み込まないためである。`F3` では開ける。
    pub preview_skip: Vec<String>,
}

/// ホストへログインするユーザーの1人を表す。`password` は、設定に書かれた平文をそのまま持つ。
/// `password_cmd` を使うと、資格情報の保管場所から取り出せる。cian はどちらもログや画面に出さない。
#[derive(Clone)]
pub struct SshUser {
    pub name: String,
    pub password: Option<String>,
    /// 標準出力がパスワードになるシェルのコマンドである（末尾の改行は除く）。
    pub password_cmd: Option<String>,
    /// ログインに使う秘密鍵のパスである（`key = "~/.ssh/id_ed25519"`）。
    /// `~` は `key_path` が展開する。
    pub key: Option<String>,
    /// 秘密鍵のパスフレーズである。設定が無ければ `None` である。
    pub key_pass: Option<String>,
}

impl SshUser {
    pub fn plain(name: impl Into<String>) -> Self {
        Self { name: name.into(), password: None, password_cmd: None, key: None, key_pass: None }
    }

    pub fn has_secret(&self) -> bool {
        self.password.is_some() || self.password_cmd.is_some() || self.key.is_some()
    }

    /// 秘密鍵のパスを、`~` を展開して返す。設定されていなければ `None` を返す。
    pub fn key_path(&self) -> Option<std::path::PathBuf> {
        let raw = self.key.as_deref()?.trim();
        if raw.is_empty() {
            return None;
        }
        Some(match raw.strip_prefix("~/") {
            Some(rest) => match std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")) {
                Some(home) => std::path::PathBuf::from(home).join(rest),
                None => std::path::PathBuf::from(raw),
            },
            None => std::path::PathBuf::from(raw),
        })
    }
}

/// `password_cmd` を待つ時間の上限（秒）である。パスワード管理ツールが指紋の入力を求める時間を見込み、長めにしてある。
pub const PASSWORD_CMD_SECONDS: u64 = 60;

/// `password_cmd` からパスワードを取得できなかった理由である。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PasswordCmdError {
    /// 時間の上限（秒）までに終わらなかった。
    TimedOut(u64),
    /// 0 以外の終了コードで終わった。
    Exit(i32),
    /// 起動できなかったか、結果を受け取れなかった。
    NotRun(String),
}

impl PasswordCmdError {
    /// 画面に出す文を返す。利用者が、`init.lua` のどの設定を直せばよいか分かるように、設定の名前から始める。
    pub fn text(&self, ja: bool) -> String {
        match (self, ja) {
            (Self::TimedOut(secs), true) => format!("password_cmd が {secs} 秒以内に終わりませんでした"),
            (Self::TimedOut(secs), false) => format!("password_cmd did not finish within {secs} seconds"),
            (Self::Exit(code), true) => format!("password_cmd が終了コード {code} で終わりました"),
            (Self::Exit(code), false) => format!("password_cmd exited with code {code}"),
            (Self::NotRun(e), true) => format!("password_cmd を実行できません: {e}"),
            (Self::NotRun(e), false) => format!("password_cmd could not run: {e}"),
        }
    }
}

/// `password_cmd` を実行し、出力したパスワードか、失敗した理由を返す。待つ時間は [`PASSWORD_CMD_SECONDS`] までである。
/// 上限が無いと、応答しないコマンドで接続の処理が終わらないためである。画面を止めないよう、別スレッドで呼び出す。
pub fn run_password_cmd(cmd: &str) -> Result<String, PasswordCmdError> {
    password_within(cmd, PASSWORD_CMD_SECONDS)
}

fn password_within(cmd: &str, secs: u64) -> Result<String, PasswordCmdError> {
    match cian_core::proc::output_within(cian_core::proc::shell(cmd), secs) {
        Ok(out) if out.status.success() => {
            Ok(String::from_utf8_lossy(&out.stdout).trim_end_matches(['\r', '\n']).to_string())
        }
        // コマンドが出したエラーの文は表示しない。パスワードそのものを含むことがあるためである。
        Ok(out) => Err(PasswordCmdError::Exit(out.status.code().unwrap_or(-1))),
        Err(e) => Err(match e.downcast_ref::<cian_core::proc::TooSlow>() {
            Some(slow) => PasswordCmdError::TimedOut(slow.0),
            None => PasswordCmdError::NotRun(e.to_string()),
        }),
    }
}

/// パスワードとパスフレーズを、ログの行やパニックのメッセージに出さない。
impl std::fmt::Debug for SshUser {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SshUser")
            .field("name", &self.name)
            .field("password", &self.password.as_ref().map(|_| "<redacted>"))
            .field("password_cmd", &self.password_cmd.as_ref().map(|_| "<redacted>"))
            // 鍵のパスは、サーバが鍵を拒否した原因を調べる際に必要なため表示する。パスフレーズは表示しない。
            .field("key", &self.key)
            .field("key_pass", &self.key_pass.as_ref().map(|_| "<redacted>"))
            .finish()
    }
}

/// SSH の接続先の1つを表す。ホストと、選べるユーザーを持つ。
#[derive(Debug, Clone)]
pub struct SshHost {
    /// 選ぶ画面に表示する名前である。
    pub name: String,
    /// `ssh` に渡すホスト名かアドレスである。
    pub host: String,
    pub users: Vec<SshUser>,
    pub port: Option<u16>,
    /// サーバーについてのメモ（OS・ミドルウェア・版など）である。シェルが接続している間、AI に文脈として渡す。
    pub notes: Option<String>,
}

/// シェルの接続先を AI に伝える文を作る。シェルのタイトルに出たホストが `hosts` にある場合は、ホストのメモを添える。
/// 両前端が同じ文を作るため、`describe_shell` を1つだけ置く。
pub fn describe_shell(hosts: &[SshHost], title: Option<&str>, screen: Option<&str>, local_shell: &str) -> String {
    let known = |h: &str| {
        hosts
            .iter()
            .find(|x| x.host == h || x.name == h)
            .and_then(|x| x.notes.clone())
    };
    cian_core::shellwhere::describe(title, screen, known, cian_core::aiprompt::os_name(), local_shell)
}

/// `cian.snippets{...}` のスニペットの1つを表す。名前を付けたシェルのコマンドで、利用者が選ぶと、アクティブなシェルのペインへ送る。
#[derive(Debug, Clone)]
pub struct Snippet {
    /// 選ぶ画面に表示する名前である。
    pub name: String,
    /// 送るシェルの文字列である。
    pub cmd: String,
    /// 送った後に改行を足してすぐ実行する。既定は `true` である。`enter = false` なら入力だけして利用者が確かめる。
    pub enter: bool,
    /// 送る前に確認する（危険なコマンド用）。既定は `false` である。
    pub confirm: bool,
}

/// `cian.ai{...}` の AI の設定である。設定があれば AI の機能を有効にする。前端は、補助プログラムが動くことを確かめてから AI の機能を表示する。
#[derive(Debug, Clone)]
pub struct AiOptions {
    pub python: String,
    pub endpoint: String,
    pub model: String,
    pub api_version: String,
    pub auth_mode: String,
    pub api_key: String,
    pub api_base_url: String,
}

impl Default for AiOptions {
    fn default() -> Self {
        Self {
            python: "python".into(),
            // 既定の接続先は空にする（`cian_ai::AiConfig` を参照）。社内のゲートウェイのアドレスは、
            // 公開のリポジトリではなく、利用者の init.lua に書くためである。
            endpoint: String::new(),
            model: "gpt-5-mini".into(),
            api_version: "2025-04-01-preview".into(),
            auth_mode: "broker".into(),
            api_key: String::new(),
            api_base_url: String::new(),
        }
    }
}

/// `cian.ime{...}` の設定で、IME を切り替えるコマンドを持つ。IME が有効な間は、キーが cian に届かないためである。
/// cian は、キーをコマンドとして受け取る間は IME を切り、文字を入力する間は元に戻す。切り替えには `macism`・`im-select`・`zenhan` などを使う。
#[derive(Debug, Clone, Default)]
pub struct ImeOptions {
    /// 引数なしで実行すると現在の入力ソースを出力し、名前を渡すと名前の入力ソースに切り替えるプログラムである。
    /// `macism`・`im-select`・cian の `cian-ime` が同じ使い方のため、通常は `helper` だけを設定する。
    pub helper: Option<String>,
    /// 現在の入力ソースを読むコマンドである（ID を出力する）。既定は `helper` である。
    pub query: Option<String>,
    /// 入力ソースを切り替えるコマンドで、`{}` を ID に置き換える。既定は `helper {}` である。
    pub set: Option<String>,
    /// IME を使わない入力ソースの ID である。キーをコマンドとして受け取る間、cian は `off` の ID に切り替える。
    pub off: Option<String>,
    /// cian の終了時に、利用者が最後に使っていた入力ソースに戻す。既定は true である。
    pub restore: bool,
}

impl ImeOptions {
    /// 現在の入力ソースを読むコマンドを返す。
    pub fn query_cmd(&self) -> Option<String> {
        self.query.clone().or_else(|| self.helper.clone())
    }

    /// `id` の入力ソースに切り替えるコマンドを返す。
    pub fn set_cmd(&self, id: &str) -> Option<String> {
        match (&self.set, &self.helper) {
            (Some(t), _) if t.contains("{}") => Some(t.replace("{}", id)),
            (Some(t), _) => Some(format!("{t} {id}")),
            (None, Some(h)) => Some(format!("{h} {id}")),
            (None, None) => None,
        }
    }
}

/// `cian.font{...}` の設定で、書体と文字の大きさを変えるコマンドを持つ。端末の中のプログラムは端末の書体を変えられないためである。
/// cian は、端末の側で用意されたコマンドを実行し、大きさの段階を保存する。`face` はウィンドウ版だけが使う。
#[derive(Debug, Clone, Default)]
pub struct FontOptions {
    /// ウィンドウ版が一覧とシェルを描く書体の名前である。見つからなければ同梱の HackGen Console NF を使う。
    /// 書体が無くても表示は崩れないため、実際に使った書体は `:version` が表示する。
    pub face: Option<String>,
    /// 大きさを絶対値で設定するコマンドで、`{}` を段階に置き換える。前回の大きさを次の起動で復元できるのは `set` だけである。
    pub set: Option<String>,
    /// 端末が相対的な変更しか用意しない場合に、1段階ずつ大きく・小さくするコマンドである。
    pub bigger: Option<String>,
    pub smaller: Option<String>,
    /// 起動時の段階である。`min` と `max` が段階の範囲を決める。
    pub start: i64,
    pub min: i64,
    pub max: i64,
}

/// スクリプトの実行中に、Lua のコールバックが設定を書き込む共有の入れ物である。
#[derive(Default)]
struct Builder {
    theme: Theme,
    options: Options,
    keymaps: Vec<(String, String)>,
    sharepoint: Vec<(String, String)>,
    ext_open: HashMap<String, Function>,
    ssh_hosts: Vec<SshHost>,
    ai: Option<AiOptions>,
    /// `cian.ime{...}` を呼んだ場合の、入力方式の切り替えの設定である。
    ime: Option<ImeOptions>,
    /// `cian.font{...}` を呼んだ場合の、文字の大きさの設定である。
    font: Option<FontOptions>,
    /// AI へのすべてのプロンプトに添える、利用者の環境についての説明である。
    ai_context: Vec<String>,
    /// `cian.snippets{...}` で書いたスニペットである。
    pub snippets: Vec<Snippet>,
    errors: Vec<String>,
}

/// 読み終えた設定である。`ext_open` のコールバックと `cian.spawn` などを使えるように、Lua の実行環境を持ち続ける。
#[derive(Default)]
pub struct Config {
    pub theme: Theme,
    pub options: Options,
    /// 利用者が割り当てた `(キー, 動作の名前)` の組である。動作の名前は前端が確かめ、知らない名前を報告する。
    pub keymaps: Vec<(String, String)>,
    /// 同期した SharePoint と OneDrive のライブラリについて、手元のフォルダとクラウドのアドレスの対応である。
    /// 対応は推測せず、利用者が書いたものを使う（`cian_core::office::SyncMap` を参照）。
    pub sharepoint: Vec<(String, String)>,
    /// `cian.ssh{...}` で書いた SSH の接続先である。
    pub ssh_hosts: Vec<SshHost>,
    /// `cian.ai{...}` で書いた AI の設定である。無ければ `None` である。
    pub ai: Option<AiOptions>,
    /// `cian.ime{...}` で書いた入力方式の切り替えの設定である。無ければ `None` である。
    pub ime: Option<ImeOptions>,
    /// `cian.font{...}` で書いた文字の大きさの設定である。無ければ `None` である。
    pub font: Option<FontOptions>,
    /// `cian.ai_context{...}` で書いた環境の説明である。AI の答えが利用者の環境に合うように、プロンプトの先頭に付ける。
    pub ai_context: Vec<String>,
    /// `cian.snippets{...}` で書いたスニペットである。利用者が `:snip` で選ぶと、アクティブなシェルのペインへ送る。
    pub snippets: Vec<Snippet>,
    /// 読み込み中に起きた、起動を止めない問題である。前端が通知のパネルに表示する。
    pub errors: Vec<String>,
    ext_open: HashMap<String, Function>,
    /// `ext_open` のハンドラを呼べるように、Lua の実行環境を cian の終了まで残す。値を直接は読まない。
    #[allow(dead_code)]
    _lua: Option<Lua>,
}

impl Config {
    /// 小文字の拡張子 `ext` に、利用者のハンドラがあるかを返す。
    pub fn has_ext_open(&self, ext: &str) -> bool {
        self.ext_open.contains_key(&ext.to_lowercase())
    }

    /// `ext` の利用者のハンドラに、ファイルのパスを文字列で渡して呼ぶ。ハンドラが無ければ `None` を返す。
    pub fn run_ext_open(&self, ext: &str, path: &Path) -> Option<Result<(), String>> {
        let f = self.ext_open.get(&ext.to_lowercase())?;
        let arg = path.to_string_lossy().into_owned();
        Some(f.call::<()>(arg).map_err(|e| e.to_string()))
    }
}

/// ファイル名が `*` と `?` のパターンに合うかを、大文字と小文字を区別せずに調べる。
/// マクロの `*.log` を `app.LOG` にも当て、`:mark` で大文字と小文字を打ち分けずに済むようにするためである。
pub fn glob_match(pat: &str, name: &str) -> bool {
    let (p, n): (Vec<char>, Vec<char>) =
        (pat.to_lowercase().chars().collect(), name.to_lowercase().chars().collect());
    // 文字が合わない場合は直前の `*` まで戻り、`*` に当てる文字を1つ増やして照合し直す。
    let (mut pi, mut ni, mut star, mut mark) = (0usize, 0usize, None, 0usize);
    while ni < n.len() {
        if pi < p.len() && (p[pi] == '?' || p[pi] == n[ni]) {
            pi += 1;
            ni += 1;
        } else if pi < p.len() && p[pi] == '*' {
            star = Some(pi);
            mark = ni;
            pi += 1;
        } else if let Some(sp) = star {
            pi = sp + 1;
            mark += 1;
            ni = mark;
        } else {
            return false;
        }
    }
    while pi < p.len() && p[pi] == '*' {
        pi += 1;
    }
    pi == p.len()
}

/// 利用者のホームディレクトリを返す。Windows では `USERPROFILE`、ほかの OS では `HOME` を使う。
pub fn home_dir() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
}

/// ディレクトリが cian の設定ディレクトリであることを示すファイルである。
/// 実行ファイルの隣にどれかがあれば、実行ファイルのディレクトリをポータブルの設定として扱う。
const CONFIG_MARKERS: [&str; 3] = ["init.lua", "shortcuts.lua", "macro.lua"];

/// 実行中の実行ファイルがあるディレクトリを、シンボリックリンクをたどって返す。
pub fn exe_dir() -> Option<PathBuf> {
    std::env::current_exe().ok()?.parent().map(|p| p.to_path_buf())
}

/// 利用者の設定ディレクトリを返す。`$CIAN_CONFIG_DIR` があればそれを、無ければ `~/.config/cian` を返す。
pub fn user_config_dir() -> Option<PathBuf> {
    if let Ok(dir) = std::env::var("CIAN_CONFIG_DIR") {
        if !dir.is_empty() {
            return Some(PathBuf::from(dir));
        }
    }
    Some(home_dir()?.join(".config").join("cian"))
}

/// 実行ファイルのディレクトリに cian の設定ファイルがあれば true を返す。つまり、設定ごと持ち運ぶポータブルの使い方である。
pub fn is_portable() -> bool {
    exe_dir()
        .map(|d| CONFIG_MARKERS.iter().any(|m| d.join(m).exists()))
        .unwrap_or(false)
}

/// SFTP と SCP の接続先のホスト鍵を記録するファイルである。利用者は編集しない。
const HOST_KEYS_FILE: &str = "known_hosts";

/// cian が設定を読むファイルの一覧を、表示する順に並べる。両前端の `:log` が、同じ一覧で読み込み元を表示するため、1か所に置く。
pub const CONFIG_FILES: [&str; 8] = [
    "init.lua",
    "ssh.lua",
    "keymap.lua",
    "shortcuts.lua",
    "macro.lua",
    "count.lua",
    "state.toml",
    HOST_KEYS_FILE,
];

/// 設定ファイル `name` を読む場所を返す。実行ファイルの隣にコピーがあれば隣を、無ければ利用者の設定ディレクトリを返す。
pub fn config_read_path(name: &str) -> Option<PathBuf> {
    read_path_in(exe_dir().as_deref(), user_config_dir().as_deref(), name)
}

/// 設定ファイル `name` を書く場所を返す。実行ファイルの隣にコピーがあるか、隣がポータブルの設定なら隣を返す。
/// ポータブルで作ったブックマークやマクロを、実行ファイルと一緒に持ち運べるようにするためである。
pub fn config_write_path(name: &str) -> Option<PathBuf> {
    write_path_in(exe_dir().as_deref(), user_config_dir().as_deref(), name)
}

/// SFTP と SCP のホスト鍵を記録するファイルの場所を、使う順に返す。初めの場所は、ほかの設定と同じ決め方である。
/// 実行ファイルの隣に書けない共用のマシンでも記録できるように、利用者の設定ディレクトリを後に置く。
pub fn host_key_files() -> Vec<PathBuf> {
    let mut at: Vec<PathBuf> = config_write_path(HOST_KEYS_FILE).into_iter().collect();
    at.extend(user_config_dir().map(|d| d.join(HOST_KEYS_FILE)));
    at.dedup();
    at
}

/// 読む場所を決める処理である。実際のディレクトリで試験できるように、実行ファイルの場所を探す処理から分けてある。
fn read_path_in(exe_dir: Option<&Path>, user_dir: Option<&Path>, name: &str) -> Option<PathBuf> {
    if let Some(dir) = exe_dir {
        let p = dir.join(name);
        if p.exists() {
            return Some(p);
        }
    }
    user_dir.map(|d| d.join(name))
}

/// 書く場所を決める処理である（[`read_path_in`] と同じく分けてある）。
fn write_path_in(exe_dir: Option<&Path>, user_dir: Option<&Path>, name: &str) -> Option<PathBuf> {
    if let Some(dir) = exe_dir {
        let here = dir.join(name);
        if here.exists() || CONFIG_MARKERS.iter().any(|m| dir.join(m).exists()) {
            return Some(here);
        }
    }
    user_dir.map(|d| d.join(name))
}

/// `init.lua` の場所を返す。実行ファイルの隣にあれば隣を、無ければ `$CIAN_CONFIG_DIR` か `~/.config/cian` を返す。
pub fn config_path() -> Option<PathBuf> {
    config_read_path("init.lua")
}

/// Lua の「invalid escape sequence」のエラーに、助言を添える。
/// Windows のパスを引用符の中に貼ると、`\W` などがエスケープと読まれ、設定全体が読めなくなるためである。
fn escape_hint(err: &str) -> Vec<String> {
    if !err.contains("invalid escape sequence") {
        return Vec::new();
    }
    vec![
        "  hint: a backslash starts an escape sequence in Lua, so a Windows".into(),
        "  path cannot be pasted into \"...\" as-is. Use [[...]] instead:".into(),
        "    cian.set_option(\"shell\", [[C:\\path\\to\\shell.exe]])".into(),
    ]
}

/// 設定を読む。パニックもエラーも返さず、問題は [`Config::errors`] に記録して既定値を使う。
pub fn load() -> Config {
    match config_path() {
        // init.lua が無く、分割したファイル（keymap.lua など）だけがある場合も読み込む。
        // `load_from` は init.lua が無くてもエラーにしないため、init.lua のパスをそのまま渡す。
        Some(p) if p.exists() || split_config_exists(&p) => {
            let mut c = load_from(&p);
            // 設定にパスワードがある場合だけ警告する。パスワードは ssh.lua にもあり得るため、両方を確かめる。
            if c.ssh_hosts.iter().any(|h| h.users.iter().any(|u| u.password.is_some())) {
                let dir = p.parent();
                // パスワードを書けるファイル（init.lua と ssh.lua）だけを確かめる。
                for name in ["init.lua", "ssh.lua"] {
                    if let Some(f) = dir.map(|d| d.join(name)).filter(|f| f.exists()) {
                        c.errors.extend(permission_warning(&f));
                    }
                }
            }
            c
        }
        _ => Config::default(),
    }
}

/// パスワードを平文で持つ設定ファイルが、ほかの利用者にも読める場合に警告する。
#[cfg(unix)]
fn permission_warning(path: &Path) -> Vec<String> {
    use std::os::unix::fs::PermissionsExt;
    let Ok(meta) = std::fs::metadata(path) else { return Vec::new() };
    let mode = meta.permissions().mode() & 0o077;
    if mode == 0 {
        return Vec::new();
    }
    let name = path.file_name().and_then(|s| s.to_str()).unwrap_or("the config");
    vec![
        format!("{} holds SSH passwords but is readable by others (mode {:o}).", name, meta.permissions().mode() & 0o777),
        format!("  fix: chmod 600 {}", path.display()),
    ]
}

#[cfg(not(unix))]
fn permission_warning(_path: &Path) -> Vec<String> {
    // Windows では確かめない。権限を ACL で管理しており、専用の API を使わないと正しく判定できないためである。
    Vec::new()
}

/// `init.lua` の隣に置ける、分割した設定ファイルである。
/// `init.lua` と同じ `cian.*` の API を使い、書いた内容は `init.lua` の設定に加わる。
pub const SPLIT_CONFIG_FILES: [&str; 2] = ["ssh.lua", "keymap.lua"];

/// `init.lua`（無くてもよい）の隣に `ssh.lua` か `keymap.lua` があるかを返す。
fn split_config_exists(init: &Path) -> bool {
    init.parent().is_some_and(|dir| SPLIT_CONFIG_FILES.iter().any(|n| dir.join(n).exists()))
}

fn load_from(path: &Path) -> Config {
    let lua = Lua::new();
    let builder = Rc::new(RefCell::new(Builder::default()));

    if let Err(e) = install_api(&lua, &builder) {
        return Config {
            errors: vec![format!("failed to set up Lua API: {}", e)],
            ..Config::default()
        };
    }

    let mut errors = Vec::new();
    // init.lua を先に、次に同じディレクトリの分割したファイルを、1つの Lua の実行環境で読む。
    // どのファイルの cian.* の呼び出しも、1つの設定に加えるためである。
    let mut files = Vec::new();
    if path.exists() {
        files.push(path.to_path_buf());
    }
    if let Some(dir) = path.parent() {
        files.extend(SPLIT_CONFIG_FILES.iter().map(|n| dir.join(n)).filter(|p| p.exists()));
    }
    for f in &files {
        let name = f.file_name().and_then(|s| s.to_str()).unwrap_or("config.lua").to_string();
        let src = match std::fs::read_to_string(f) {
            Ok(s) => s,
            Err(e) => {
                // init.lua が無いことは呼び出し側が扱う。分割したファイルは、あることを確かめてあるため、
                // 読めない場合はエラーとして報告する。
                errors.push(format!("cannot read {}: {}", f.display(), e));
                continue;
            }
        };
        if let Err(e) = lua.load(&src).set_name(&name).exec() {
            errors.push(format!("{}: {}", name, e));
            errors.extend(escape_hint(&e.to_string()));
        }
    }

    // 集めた設定をコピーして取り出す。`lua` は返す Config に移すため、Lua のハンドルは有効なままである。
    #[allow(clippy::type_complexity)]
    let (theme, options, keymaps, sharepoint, ext_open, ssh_hosts, ai, ime, font, ai_context, snippets, builder_errors) = {
        let b = builder.borrow();
        (
            b.theme.clone(),
            b.options.clone(),
            b.keymaps.clone(),
            b.sharepoint.clone(),
            b.ext_open.clone(),
            b.ssh_hosts.clone(),
            b.ai.clone(),
            b.ime.clone(),
            b.font.clone(),
            b.ai_context.clone(),
            b.snippets.clone(),
            b.errors.clone(),
        )
    };
    errors.extend(builder_errors);

    Config {
        theme,
        options,
        keymaps,
        sharepoint,
        ext_open,
        ssh_hosts,
        ai,
        ime,
        font,
        ai_context,
        snippets,
        errors,
        _lua: Some(lua),
    }
}

/// `users` の一覧を読む。各項目は名前の文字列か、資格情報を持つ表（`{ name = "deploy", password = "..." }`）である。
/// 2つの形を混ぜられるため、ホストのログインを1つずつ鍵の認証へ移せる。
fn parse_users(t: Option<Table>) -> mlua::Result<Vec<SshUser>> {
    let Some(t) = t else { return Ok(Vec::new()) };
    let mut out = Vec::new();
    for v in t.sequence_values::<Value>() {
        match v? {
            Value::String(s) => out.push(SshUser::plain(s.to_str()?.to_owned())),
            Value::Table(u) => {
                let Some(name) = u.get::<Option<String>>("name")? else { continue };
                out.push(SshUser {
                    name,
                    password: u.get::<Option<String>>("password")?,
                    password_cmd: u.get::<Option<String>>("password_cmd")?,
                    key: u.get::<Option<String>>("key")?,
                    key_pass: u.get::<Option<String>>("key_pass")?,
                });
            }
            _ => {}
        }
    }
    Ok(out)
}

fn install_api(lua: &Lua, builder: &Rc<RefCell<Builder>>) -> mlua::Result<()> {
    let cian = lua.create_table()?;
    api_set_theme(lua, &cian, builder)?;
    api_set_keymap(lua, &cian, builder)?;
    api_sharepoint(lua, &cian, builder)?;
    api_set_option(lua, &cian, builder)?;
    api_ssh(lua, &cian, builder)?;
    api_ai(lua, &cian, builder)?;
    api_ime(lua, &cian, builder)?;
    api_font(lua, &cian, builder)?;
    api_ai_context(lua, &cian, builder)?;
    api_snippets(lua, &cian, builder)?;
    api_on_open(lua, &cian, builder)?;
    api_spawn(lua, &cian)?;
    api_open(lua, &cian)?;
    lua.globals().set("cian", cian)?;
    Ok(())
}

/// `cian.set_theme "名前"` で配色を選ぶ。
/// 表（`{ preset =, accent =, … }`）を渡すと、色を1つずつ上書きする。
fn api_set_theme(lua: &Lua, cian: &mlua::Table, builder: &Rc<RefCell<Builder>>) -> mlua::Result<()> {
    let b = builder.clone();
    cian.set(
        "set_theme",
        lua.create_function(move |_, v: mlua::Value| {
            let mut bm = b.borrow_mut();
            // 文字列は配色の名前の指定である。
            let t = match v {
                mlua::Value::String(s) => {
                    bm.theme.preset = Some(s.to_str()?.to_string());
                    return Ok(());
                }
                mlua::Value::Table(t) => t,
                other => {
                    return Err(mlua::Error::runtime(format!(
                        "set_theme expects a table or a preset name, got {}",
                        other.type_name()
                    )))
                }
            };
            if let Some(v) = t.get::<Option<String>>("preset")? {
                bm.theme.preset = Some(v);
            }
            if let Some(v) = t.get::<Option<String>>("accent")? {
                bm.theme.accent = Some(v);
            }
            if let Some(v) = t.get::<Option<String>>("status_bg")? {
                bm.theme.status_bg = Some(v);
            }
            if let Some(v) = t.get::<Option<String>>("selected_bg")? {
                bm.theme.selected_bg = Some(v);
            }
            if let Some(v) = t.get::<Option<String>>("visual_bg")? {
                bm.theme.visual_bg = Some(v);
            }
            if let Some(v) = t.get::<Option<String>>("mark_fg")? {
                bm.theme.mark_fg = Some(v);
            }
            Ok(())
        })?,
    )?;
    Ok(())
}

/// cian.set_keymap("x", "delete")
fn api_set_keymap(lua: &Lua, cian: &mlua::Table, builder: &Rc<RefCell<Builder>>) -> mlua::Result<()> {
    let b = builder.clone();
    cian.set(
        "set_keymap",
        lua.create_function(move |_, (key, action): (String, String)| {
            let mut bm = b.borrow_mut();
            // キーは1文字か、修飾キーを前に付けた形（"alt+g"）で受ける。cian-lua は書き間違いだけを検査し、キーへの変換は cian-tui が行う。
            let spec = key.trim().to_string();
            let last = spec.rsplit('+').next().unwrap_or("");
            if last.chars().count() == 1 && !spec.ends_with('+') {
                bm.keymaps.push((spec, action));
            } else {
                bm.errors.push(format!(
                    "set_keymap: expected a key like \"x\" or \"alt+g\", got {:?}",
                    key
                ));
            }
            Ok(())
        })?,
    )?;
    Ok(())
}

/// cian.sharepoint { { path = "/path", url = "https://…" }, … }
fn api_sharepoint(lua: &Lua, cian: &mlua::Table, builder: &Rc<RefCell<Builder>>) -> mlua::Result<()> {
    let b = builder.clone();
    cian.set(
        "sharepoint",
        lua.create_function(move |_, list: Table| {
            let mut bm = b.borrow_mut();
            for pair in list.sequence_values::<Table>() {
                let Ok(t) = pair else {
                    bm.errors.push("sharepoint: each entry must be a table".into());
                    continue;
                };
                // 予約語を文字列の鍵で書いた `["local"] = …` も受け付ける。`local = …` は Lua の構文エラーになる。
                let local: Option<String> =
                    t.get("path").ok().or_else(|| t.get("local").ok());
                let url: Option<String> = t.get("url").ok();
                match (local, url) {
                    (Some(l), Some(u)) if !l.is_empty() && !u.is_empty() => {
                        bm.sharepoint.push((l, u))
                    }
                    _ => bm.errors.push(
                        "sharepoint: each entry needs path = \"…\" and url = \"…\"".into(),
                    ),
                }
            }
            Ok(())
        })?,
    )?;
    Ok(())
}

/// `cian.set_option` の値 `val` を型 T として読み、読めた場合は `set` で設定に入れる。
/// 読めない場合は「set_option: `name` expects `want`」を設定の失敗として記録する。
fn opt<T: FromLua>(lua: &Lua, val: Value, bm: &mut Builder, name: &str, want: &str, set: impl FnOnce(&mut Options, T)) {
    match T::from_lua(val, lua) {
        Ok(v) => set(&mut bm.options, v),
        Err(_) => bm.errors.push(format!("set_option: {name} expects {want}")),
    }
}

/// `cian.set_option("preview_skip", …)` の値（拡張子1つか、拡張子の一覧）を、プレビューしない拡張子に足す。
fn opt_preview_skip(val: &Value, bm: &mut Builder) {
    match &val {
        Value::String(one) => match one.to_str() {
            Ok(v) => bm.options.preview_skip.push(v.trim().to_string()),
            Err(_) => bm
                .errors
                .push("set_option: preview_skip expects text".into()),
        },
        Value::Table(t) => {
            for item in t.clone().sequence_values::<String>() {
                match item {
                    Ok(v) => bm.options.preview_skip.push(v.trim().to_string()),
                    Err(_) => bm.errors.push(
                        "set_option: preview_skip expects a list of extensions"
                            .into(),
                    ),
                }
            }
        }
        _ => bm.errors.push(
            "set_option: preview_skip expects an extension or a list of them"
                .into(),
        ),
    }
}

fn api_set_option(lua: &Lua, cian: &mlua::Table, builder: &Rc<RefCell<Builder>>) -> mlua::Result<()> {
    let b = builder.clone();
    cian.set(
        "set_option",
        lua.create_function(move |lua, (name, val): (String, Value)| {
            let mut bm = b.borrow_mut();
            match name.as_str() {
                "verify_transfers" => opt::<bool>(lua, val, &mut bm, "verify_transfers", "a boolean", |o, v| o.verify_transfers = Some(v)),
                // `mask` は削除した設定である。古い設定ファイルに書き換え方を伝えるため、「不明な設定」とせずに名前を挙げたメッセージを出す。
                "mask" => bm.errors.push(
                    "set_option: `mask` was removed — it never filtered anything. \
                     Press `/` in the app to narrow the listing instead."
                        .into(),
                ),
                "shell" => opt::<String>(lua, val, &mut bm, "shell", "a string", |o, v| o.shell = Some(v)),
                "borders" => opt::<String>(lua, val, &mut bm, "borders", "\"rounded\" or \"plain\"", |o, v| o.borders = Some(v)),
                "show_hidden" => opt::<bool>(lua, val, &mut bm, "show_hidden", "a boolean", |o, v| o.show_hidden = Some(v)),
                "tab_width" => opt::<usize>(lua, val, &mut bm, "tab_width", "a number", |o, v| o.tab_width = Some(v)),
                "nerd_fonts" => opt::<bool>(lua, val, &mut bm, "nerd_fonts", "a boolean", |o, v| o.nerd_fonts = Some(v)),
                "home" => opt::<String>(lua, val, &mut bm, "home", "a directory path", |o, v| o.home = Some(v)),
                "editor" => opt::<String>(lua, val, &mut bm, "editor", "a command string", |o, v| o.editor = Some(v)),
                "key_hints" => opt::<bool>(lua, val, &mut bm, "key_hints", "a boolean", |o, v| o.key_hints = Some(v)),
                // `edit_style` は内蔵エディタの操作体系である。外部エディタのコマンド（`editor`）とは別の設定である。
                "edit_style" => match String::from_lua(val, lua) {
                    Ok(v) if matches!(v.as_str(), "vim" | "notepad") => {
                        bm.options.edit_style = Some(v)
                    }
                    Ok(v) => bm.errors.push(format!(
                        "set_option: edit_style expects \"vim\" or \"notepad\" (got {v:?})"
                    )),
                    Err(_) => bm
                        .errors
                        .push("set_option: edit_style expects a string".into()),
                },
                "view" => match String::from_lua(val, lua) {
                    Ok(v) if matches!(v.as_str(), "classic" | "details" | "icons") => {
                        bm.options.view = Some(v)
                    }
                    Ok(v) => bm.errors.push(format!(
                        "set_option: view expects \"classic\", \"details\" or \"icons\" (got {v:?})"
                    )),
                    Err(_) => bm
                        .errors
                        .push("set_option: view expects a string".into()),
                },
                "animation_ms" => opt::<u64>(lua, val, &mut bm, "animation_ms", "a number", |o, v| o.animation_ms = Some(v)),
                "preview" => opt::<bool>(lua, val, &mut bm, "preview", "a boolean", |o, v| o.preview = Some(v)),
                "preview_skip" => opt_preview_skip(&val, &mut bm),
                "read_cloud_files" => opt::<bool>(lua, val, &mut bm, "read_cloud_files", "a boolean", |o, v| o.read_cloud_files = Some(v)),
                "notify" => opt::<bool>(lua, val, &mut bm, "notify", "a boolean", |o, v| o.notify = Some(v)),
                "notify_min_secs" => opt::<u64>(lua, val, &mut bm, "notify_min_secs", "a number", |o, v| o.notify_min_secs = Some(v)),
                // 転送の速度の上限を "2M" "500k" "1.5MB/s" の形で受ける。読めない値は無視せず、cian が失敗として報告する。
                "transfer_limit" | "speed_limit" => opt::<String>(lua, val, &mut bm, "transfer_limit", "a string like \"2M\"", |o, v| o.transfer_limit = Some(v)),
                "lang" => match String::from_lua(val, lua) {
                    Ok(v) if v == "ja" || v == "en" => bm.options.lang = Some(v),
                    Ok(_) => bm
                        .errors
                        .push("set_option: lang expects \"ja\" or \"en\"".into()),
                    Err(_) => {
                        bm.errors.push("set_option: lang expects \"ja\" or \"en\"".into())
                    }
                },
                "menu_lang" => match String::from_lua(val, lua) {
                    Ok(v) if v == "ja" || v == "en" => bm.options.menu_lang = Some(v),
                    Ok(_) => bm
                        .errors
                        .push("set_option: menu_lang expects \"ja\" or \"en\"".into()),
                    Err(_) => {
                        bm.errors.push("set_option: menu_lang expects \"ja\" or \"en\"".into())
                    }
                },
                other => bm
                    .errors
                    .push(format!("set_option: unknown option {:?}", other)),
            }
            Ok(())
        })?,
    )?;
    Ok(())
}

/// cian.ssh { users = {...}, hosts = { { name=, host=, users= }, ... } }
fn api_ssh(lua: &Lua, cian: &mlua::Table, builder: &Rc<RefCell<Builder>>) -> mlua::Result<()> {
    let b = builder.clone();
    cian.set(
        "ssh",
        lua.create_function(move |_, t: Table| {
            let mut bm = b.borrow_mut();
            // 全ホストの既定のユーザーである。ホストごとに上書きできる。
            let default_users = parse_users(t.get::<Option<Table>>("users")?)?;
            let hosts: Vec<Table> = match t.get::<Option<Vec<Table>>>("hosts")? {
                Some(v) => v,
                None => {
                    bm.errors.push("cian.ssh: expected a `hosts` list".into());
                    return Ok(());
                }
            };
            for h in hosts {
                let host: String = match h.get::<Option<String>>("host")? {
                    Some(v) => v,
                    None => {
                        bm.errors.push("cian.ssh: a host entry is missing `host`".into());
                        continue;
                    }
                };
                // `name` は選ぶ画面に表示する名前である。無ければアドレスを使う。
                let name = h.get::<Option<String>>("name")?.unwrap_or_else(|| host.clone());
                let users = match h.get::<Option<Table>>("users")? {
                    Some(t) => parse_users(Some(t))?,
                    None => default_users.clone(),
                };
                if users.is_empty() {
                    bm.errors.push(format!(
                        "cian.ssh: host {:?} has no users (set `users` here or at the top level)",
                        name
                    ));
                    continue;
                }
                let port = h.get::<Option<u16>>("port")?;
                let notes = h.get::<Option<String>>("notes")?.filter(|s| !s.trim().is_empty());
                bm.ssh_hosts.push(SshHost { name, host, users, port, notes });
            }
            Ok(())
        })?,
    )?;
    Ok(())
}

/// `cian.ai { … }` で AI の接続先を設定する。
/// 項目は endpoint・model・auth_mode・python・api_version・api_key・api_base_url である。
fn api_ai(lua: &Lua, cian: &mlua::Table, builder: &Rc<RefCell<Builder>>) -> mlua::Result<()> {
    let b = builder.clone();
    cian.set(
        "ai",
        lua.create_function(move |_, t: Table| {
            let mut ai = AiOptions::default();
            let get = |k: &str| -> Option<String> { t.get::<Option<String>>(k).ok().flatten() };
            if let Some(v) = get("python") { ai.python = v; }
            if let Some(v) = get("endpoint") { ai.endpoint = v; }
            if let Some(v) = get("model") { ai.model = v; }
            if let Some(v) = get("api_version") { ai.api_version = v; }
            if let Some(v) = get("auth_mode") { ai.auth_mode = v; }
            if let Some(v) = get("api_key") { ai.api_key = v; }
            if let Some(v) = get("api_base_url") { ai.api_base_url = v; }
            b.borrow_mut().ai = Some(ai);
            Ok(())
        })?,
    )?;
    Ok(())
}

/// `cian.ime { off =, on = }` で、cian のモードに合わせて IME を切り替える。IME を切り忘れても、1文字のコマンドを使えるようにするためである。
fn api_ime(lua: &Lua, cian: &mlua::Table, builder: &Rc<RefCell<Builder>>) -> mlua::Result<()> {
    let b = builder.clone();
    cian.set(
        "ime",
        lua.create_function(move |_, t: Option<Table>| {
            let mut c = ImeOptions { restore: true, ..Default::default() };
            if let Some(t) = t {
                let s = |k: &str| -> Option<String> { t.get::<Option<String>>(k).ok().flatten() };
                c.helper = s("helper");
                c.query = s("query");
                c.set = s("set");
                c.off = s("off");
                if let Ok(Some(v)) = t.get::<Option<bool>>("restore") {
                    c.restore = v;
                }
            }
            b.borrow_mut().ime = Some(c);
            Ok(())
        })?,
    )?;
    Ok(())
}

/// cian.font{ face = "…" } / { set = "…{}…" } / { bigger = "…", smaller = "…" }
fn api_font(lua: &Lua, cian: &mlua::Table, builder: &Rc<RefCell<Builder>>) -> mlua::Result<()> {
    let b = builder.clone();
    cian.set(
        "font",
        lua.create_function(move |_, t: Option<Table>| {
            let mut c = FontOptions { start: 13, min: 6, max: 40, ..Default::default() };
            if let Some(t) = t {
                let s = |k: &str| -> Option<String> { t.get::<Option<String>>(k).ok().flatten() };
                c.face = s("face").map(|v| v.trim().to_string()).filter(|v| !v.is_empty());
                c.set = s("set");
                c.bigger = s("bigger");
                c.smaller = s("smaller");
                for (k, slot) in [("start", 0), ("min", 1), ("max", 2)] {
                    if let Ok(Some(v)) = t.get::<Option<i64>>(k) {
                        match slot {
                            0 => c.start = v,
                            1 => c.min = v,
                            _ => c.max = v,
                        }
                    }
                }
            }
            b.borrow_mut().font = Some(c);
            Ok(())
        })?,
    )?;
    Ok(())
}

/// `cian.ai_context("事実")` で、AI に伝える環境の説明（ペインの OS・配置先・社内の決まり）を足す。呼ぶたびに1件ずつ増える。
fn api_ai_context(lua: &Lua, cian: &mlua::Table, builder: &Rc<RefCell<Builder>>) -> mlua::Result<()> {
    let b = builder.clone();
    cian.set(
        "ai_context",
        lua.create_function(move |_, v: Value| {
            let mut bm = b.borrow_mut();
            match v {
                Value::String(s) => {
                    let f = s.to_str()?.trim().to_string();
                    if !f.is_empty() {
                        bm.ai_context.push(f);
                    }
                }
                Value::Table(t) => {
                    for item in t.sequence_values::<String>() {
                        let f = item?.trim().to_string();
                        if !f.is_empty() {
                            bm.ai_context.push(f);
                        }
                    }
                }
                other => {
                    bm.errors.push(format!(
                        "cian.ai_context: expected a string or a list of strings, got {}",
                        other.type_name()
                    ));
                }
            }
            Ok(())
        })?,
    )?;
    Ok(())
}

/// `cian.snippets { { name=, cmd=, enter=, confirm= }, … }` で、`:snip` から送るコマンドを足す。
/// `enter`（初期値 true）は送った直後に実行するか、`confirm`（初期値 false）は送る前に確認するかを決める。
fn api_snippets(lua: &Lua, cian: &mlua::Table, builder: &Rc<RefCell<Builder>>) -> mlua::Result<()> {
    let b = builder.clone();
    cian.set(
        "snippets",
        lua.create_function(move |_, t: Table| {
            let mut bm = b.borrow_mut();
            let entries: Vec<Table> = match t.sequence_values::<Table>().collect::<mlua::Result<_>>() {
                Ok(v) => v,
                Err(e) => {
                    bm.errors.push(format!("cian.snippets: expected a list of tables ({})", e));
                    return Ok(());
                }
            };
            for s in entries {
                let cmd = match s.get::<Option<String>>("cmd")? {
                    Some(c) if !c.is_empty() => c,
                    _ => {
                        bm.errors.push("cian.snippets: an entry is missing `cmd`".into());
                        continue;
                    }
                };
                let name = s.get::<Option<String>>("name")?.unwrap_or_else(|| cmd.clone());
                let enter = s.get::<Option<bool>>("enter")?.unwrap_or(true);
                let confirm = s.get::<Option<bool>>("confirm")?.unwrap_or(false);
                bm.snippets.push(Snippet { name, cmd, enter, confirm });
            }
            Ok(())
        })?,
    )?;
    Ok(())
}

/// `cian.on_open("md", function(path) ... end)` で、拡張子ごとにファイルを開くハンドラを登録する。
fn api_on_open(lua: &Lua, cian: &mlua::Table, builder: &Rc<RefCell<Builder>>) -> mlua::Result<()> {
    let b = builder.clone();
    cian.set(
        "on_open",
        lua.create_function(move |_, (ext, f): (String, Function)| {
            let key = ext.trim_start_matches('.').to_lowercase();
            b.borrow_mut().ext_open.insert(key, f);
            Ok(())
        })?,
    )?;
    Ok(())
}

/// `cian.spawn({ "nvim", path })` で、cian から切り離したプロセスを起動する。
fn api_spawn(lua: &Lua, cian: &mlua::Table) -> mlua::Result<()> {
    cian.set(
        "spawn",
        lua.create_function(|_, args: Vec<String>| {
            if args.is_empty() {
                return Err(mlua::Error::RuntimeError("cian.spawn: empty command".into()));
            }
            cian_core::proc::quiet(&args[0])
                .args(&args[1..])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .map_err(|e| mlua::Error::RuntimeError(format!("cian.spawn: {}", e)))?;
            Ok(())
        })?,
    )?;
    Ok(())
}

/// `cian.open(path)` で、パスか URL を OS の既定のアプリで開く。
fn api_open(lua: &Lua, cian: &mlua::Table) -> mlua::Result<()> {
    cian.set(
        "open",
        lua.create_function(|_, target: String| {
            os_open(&target)
                .map_err(|e| mlua::Error::RuntimeError(format!("cian.open: {}", e)))?;
            Ok(())
        })?,
    )?;
    Ok(())
}

fn os_open(target: &str) -> std::io::Result<()> {
    #[cfg(target_os = "macos")]
    let mut cmd = cian_core::proc::quiet("open");
    #[cfg(target_os = "linux")]
    let mut cmd = cian_core::proc::quiet("xdg-open");
    #[cfg(target_os = "windows")]
    let mut cmd = {
        let mut c = cian_core::proc::quiet("cmd");
        c.arg("/C").arg("start").arg("");
        c
    };
    cmd.arg(target)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    Ok(())
}

// 画面で選んだ状態（配色・エディタの操作体系・文字の大きさ）を、設定の隣の `key = value` のファイルに保存する。
// `init.lua` には書かない。利用者が手で書くファイルを、画面の操作のたびに書き換えないためである。
const STATE_FILE: &str = "state.toml";

/// 前のセッションで `:theme` が保存した配色の名前を返す。起動時に init.lua の上に重ねて適用する。
pub fn load_saved_theme() -> Option<String> {
    state_get("theme")
}

/// 状態ファイルから値を1つ読む。値が少ないため、TOML のライブラリを使わずに `key = value` を読む。
pub fn state_get(key: &str) -> Option<String> {
    let path = config_read_path(STATE_FILE)?;
    let text = std::fs::read_to_string(path).ok()?;
    state_get_in(&text, key)
}

pub fn state_get_in(text: &str, key: &str) -> Option<String> {
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('#') {
            continue;
        }
        let Some(rest) = line.strip_prefix(key) else { continue };
        let Some(val) = rest.trim_start().strip_prefix('=') else { continue };
        let val = val.trim().trim_matches('"').trim();
        if !val.is_empty() {
            return Some(val.to_string());
        }
    }
    None
}

/// 値を1つ設定し、ほかの値は残す。書いたパスを返し、書けなければ理由を返す。
/// 設定が次の起動で元に戻った場合に、書き込みの失敗か読み込みの失敗かを見分けるためである。
pub fn state_set(key: &str, value: &str) -> Result<PathBuf, String> {
    let Some(path) = config_write_path(STATE_FILE) else {
        return Err("設定の保存場所が分かりません（環境変数の HOME と USERPROFILE がどちらもありません）".into());
    };
    if let Some(dir) = path.parent() {
        if let Err(e) = std::fs::create_dir_all(dir) {
            return Err(format!("{} を作れません: {e}", dir.display()));
        }
    }
    let old = std::fs::read_to_string(&path).unwrap_or_default();
    let next = state_with(&old, key, value);
    // 値が変わらなければ書かない。ほかのプロセスがファイルを開いている間は書き込みが失敗するため、書く回数を減らす。
    if next == old {
        return Ok(path);
    }
    // 書けなければ、少し待って最大5回やり直す。Windows ではウイルス対策などが一瞬ファイルをメモリにマップし、
    // `os error 1224` が返るためである。最後まで書けなければ、書けなかった理由を返す。
    let mut last = String::new();
    let mut held = false;
    for attempt in 0..5 {
        match std::fs::write(&path, &next) {
            Ok(()) => return Ok(path),
            Err(e) => {
                // 1224 は ERROR_USER_MAPPED_FILE で、cian 以外のプロセスがファイルを開いていることを表す。
                // cian の不具合と誤解されないように、エラーの文に説明を足す。
                held = e.raw_os_error() == Some(1224);
                last = e.to_string();
                std::thread::sleep(std::time::Duration::from_millis(40 * (attempt + 1)));
            }
        }
    }
    let why = if held {
        "（ほかのプログラムがこのファイルを使用中です。多くの場合、ウイルス対策ソフトか同期ソフトが原因です）"
    } else {
        ""
    };
    Err(format!("{} に書けません: {last}{why}", path.display()))
}

/// 状態ファイルの文字列 `text` の `key` を `value` に変えて返す。`key` の行があれば置き換え、無ければ末尾に足す。
pub fn state_with(text: &str, key: &str, value: &str) -> String {
    const HEAD: &str = "# cian runtime state — managed by cian (see :where)";
    let mut out: Vec<String> = Vec::new();
    let mut replaced = false;
    for line in text.lines() {
        let is_key = line
            .trim_start()
            .strip_prefix(key)
            .map(|r| r.trim_start().starts_with('='))
            .unwrap_or(false);
        if is_key {
            if !replaced {
                out.push(format!("{key} = \"{value}\""));
                replaced = true;
            }
            continue;
        }
        out.push(line.to_string());
    }
    if out.first().map(|l| l.trim() != HEAD).unwrap_or(true) {
        out.insert(0, HEAD.to_string());
    }
    if !replaced {
        out.push(format!("{key} = \"{value}\""));
    }
    out.join("\n") + "\n"
}


#[cfg(test)]
mod tests {

    /// 同じ値なら書かない。書けない場所に置いて、変わらない値なら成功し、変わる値なら「書けません」を返すことを確かめる。
    #[test]
    fn the_state_file_is_left_alone_when_nothing_changed() {
        let dir = tempfile::tempdir().unwrap();
        std::env::set_var("CIAN_CONFIG_DIR", dir.path());
        state_set("theme", "sumi").expect("1回目は書ける");
        let at = dir.path().join("state.toml");
        let mut perm = std::fs::metadata(&at).unwrap().permissions();
        perm.set_readonly(true);
        std::fs::set_permissions(&at, perm).unwrap();

        assert!(state_set("theme", "sumi").is_ok(), "同じ値なら書き込まない");
        assert!(state_set("theme", "hakuji").is_err(), "違う値なら書けない理由を返す");

        let mut perm = std::fs::metadata(&at).unwrap().permissions();
        #[allow(clippy::permissions_set_readonly_false)]
        perm.set_readonly(false);
        std::fs::set_permissions(&at, perm).unwrap();
        std::env::remove_var("CIAN_CONFIG_DIR");
    }
    use super::*;

    /// `cian.font{ face = … }` の書体の名前を読み、大きさのコマンドも残ることを確かめる。
    /// 書体はウィンドウ版だけが使うため、ウィンドウ無しで確かめられるのは設定を読む `cian-lua` だけである。
    #[test]
    fn a_typeface_can_be_named_and_the_size_commands_still_work() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("init.lua"),
            "cian.font{ face = \"JetBrainsMono Nerd Font\", set = \"wezterm-size {}\", start = 14 }\n",
        )
        .unwrap();
        let cfg = load_from(&dir.path().join("init.lua"));
        assert!(cfg.errors.is_empty(), "{:?}", cfg.errors);
        let font = cfg.font.expect("cian.font ran");
        assert_eq!(font.face.as_deref(), Some("JetBrainsMono Nerd Font"));
        assert_eq!(font.set.as_deref(), Some("wezterm-size {}"), "the size half is untouched");
        assert_eq!(font.start, 14);
    }

    /// 空白だけの名前は、書体を指定しなかったものとして扱う。
    /// 空の名前をウィンドウ版に渡すと `font-family: ""` が構文エラーになり、同梱の書体まで使われなくなるためである。
    #[test]
    fn a_blank_typeface_is_the_same_as_not_saying_one() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("init.lua"), "cian.font{ face = \"   \" }\n").unwrap();
        let cfg = load_from(&dir.path().join("init.lua"));
        assert_eq!(cfg.font.expect("cian.font ran").face, None);
    }

    /// `password_cmd` の結果と、取得できなかった理由を確かめる。理由が違うと、利用者が直す設定を取り違える。
    #[test]
    fn a_password_command_says_why_it_failed() {
        if cfg!(windows) {
            return;
        }
        assert_eq!(password_within("printf 'from-store\n'", 30).as_deref(), Ok("from-store"));
        let slow = password_within("sleep 20", 1).unwrap_err();
        assert_eq!(slow, PasswordCmdError::TimedOut(1));
        assert!(slow.text(true).contains("1 秒以内") && slow.text(false).contains("within 1 seconds"));
        let failed = password_within("echo hunter2 >&2; exit 3", 30).unwrap_err();
        assert_eq!(failed, PasswordCmdError::Exit(3));
        assert!(!failed.text(true).contains("hunter2"), "コマンドの出力を表示している");
    }

    /// README に書いた `cian.sharepoint` の例が、そのまま動くことを確かめる。
    /// 例に Lua の予約語があると、`init.lua` の全体が構文エラーになり、ほかの設定も読み込まれない。
    #[test]
    fn the_sharepoint_line_in_the_readme_runs() {
        let dir = tempfile::tempdir().unwrap();
        let at = dir.path().join("init.lua");
        let read = |line: &str| {
            std::fs::write(&at, format!("cian.set_option(\"lang\", \"ja\")\n{line}\n")).unwrap();
            let cfg = load_from(&at);
            assert!(cfg.errors.is_empty(), "{line}: {:?}", cfg.errors);
            assert_eq!(cfg.options.lang.as_deref(), Some("ja"), "{line}: ほかの設定が読み込まれていない");
            cfg.sharepoint
        };
        let want = vec![("/lib".to_string(), "/lib".to_string())];
        for (name, text) in [
            ("README.md", include_str!("../../../README.md")),
            ("README.ja.md", include_str!("../../../README.ja.md")),
        ] {
            let from = text.find("cian.sharepoint{").unwrap_or_else(|| panic!("{name} に例が無い"));
            let line = text[from..].split('`').next().unwrap().replace('…', "\"/lib\"");
            assert_eq!(read(&line), want, "{name}: {line}");
        }
        // 予約語を文字列の鍵で書いた設定も、引き続き受け付ける。
        assert_eq!(read(r#"cian.sharepoint{ { ["local"] = "/lib", url = "/lib" } }"#), want);
        // 足りない場合の文には、書ける名前を出す。
        std::fs::write(&at, r#"cian.sharepoint{ { url = "/lib" } }"#).unwrap();
        let errors = load_from(&at).errors;
        assert!(errors[0].contains("path = ") && !errors[0].contains("local"), "{errors:?}");
    }

    #[test]
    fn ssh_and_keymap_can_live_in_their_own_files() {
        let dir = tempfile::tempdir().unwrap();
        // init.lua には表示と AI の設定だけを残す。
        std::fs::write(
            dir.path().join("init.lua"),
            "cian.set_theme \"dracula\"\ncian.ai_context(\"deploy to RHEL 8\")\n",
        )
        .unwrap();
        // SSH のホストは ssh.lua に移す。
        std::fs::write(
            dir.path().join("ssh.lua"),
            "cian.ssh{ users = { \"root\" }, hosts = { { name = \"db\", host = \"10.0.0.9\" } } }\n",
        )
        .unwrap();
        // キー割当は keymap.lua に移す。3つのファイルの内容は、1つの設定にまとまる。
        std::fs::write(
            dir.path().join("keymap.lua"),
            "cian.set_keymap(\"x\", \"delete\")\n",
        )
        .unwrap();

        let cfg = load_from(&dir.path().join("init.lua"));
        assert!(cfg.errors.is_empty(), "{:?}", cfg.errors);
        assert_eq!(cfg.theme.preset.as_deref(), Some("dracula"), "init.lua still applies");
        assert_eq!(cfg.ai_context, vec!["deploy to RHEL 8"]);
        assert_eq!(cfg.ssh_hosts.len(), 1, "ssh.lua contributed a host");
        assert_eq!(cfg.ssh_hosts[0].name, "db");
        assert!(
            cfg.keymaps.iter().any(|(k, a)| k == "x" && a == "delete"),
            "keymap.lua bound x → delete: {:?}",
            cfg.keymaps
        );
    }

    #[test]
    fn ai_context_and_host_notes_parse() {
        let dir = tempfile::tempdir().unwrap();
        let init = dir.path().join("init.lua");
        std::fs::write(
            &init,
            r#"
            cian.ai_context("The file panes browse a RHEL 8 NFS mount.")
            cian.ai_context{ "Prefer POSIX sh.", "Deploy target is Oracle 19c." }
            cian.ssh{
              users = { "root" },
              hosts = {
                { name = "db", host = "10.0.0.9", notes = "RHEL 8, Oracle 19c, nginx 1.24" },
                { name = "web", host = "10.0.0.10" },
              },
            }
            "#,
        )
        .unwrap();
        let cfg = load_from(&init);
        assert!(cfg.errors.is_empty(), "{:?}", cfg.errors);
        assert_eq!(
            cfg.ai_context,
            vec![
                "The file panes browse a RHEL 8 NFS mount.",
                "Prefer POSIX sh.",
                "Deploy target is Oracle 19c.",
            ]
        );
        assert_eq!(cfg.ssh_hosts[0].notes.as_deref(), Some("RHEL 8, Oracle 19c, nginx 1.24"));
        assert_eq!(cfg.ssh_hosts[1].notes, None);
    }

    /// 見本 `src` のコメントになっている設定を有効にした Lua と、設定の件数を返す。
    /// `cian.名前` の直後が `(`・`{`・`"` の行を設定の始まりとし、波括弧が閉じる行までを1件とする。
    fn uncommented(src: &str) -> (String, usize) {
        let (mut out, mut count, mut depth) = (String::new(), 0, 0i32);
        for line in src.lines() {
            let Some(body) = line.strip_prefix("--") else { continue };
            let starts = body.trim_start().strip_prefix("cian.").is_some_and(|rest| {
                rest.trim_start_matches(|c: char| c.is_ascii_alphanumeric() || c == '_')
                    .trim_start()
                    .starts_with(['(', '{', '"'])
            });
            if depth == 0 && !starts {
                continue;
            }
            count += usize::from(depth == 0);
            depth += body.matches('{').count() as i32 - body.matches('}').count() as i32;
            out.push_str(body);
            out.push('\n');
        }
        (out, count)
    }

    /// 利用者がコピーして使う見本を、そのままでも、設定をすべて有効にしても、エラー無しで読めることを確かめる。
    #[test]
    fn shipped_example_init_parses_cleanly() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../examples/init.lua");
        let src = std::fs::read_to_string(&path).expect("examples/init.lua");
        assert_eq!(load_from(&path).errors, Vec::<String>::new());

        let (live, count) = uncommented(&src);
        assert!(count >= 60, "見本の設定を {count} 件しか読み取れていない");
        // スペースキーは割り当てを変更できず、見本の行も「変更不可」と説明しているため除く。
        let live: String =
            live.lines().filter(|l| !l.contains("set_keymap(\" \"")).map(|l| format!("{l}\n")).collect();
        let dir = tempfile::tempdir().unwrap();
        let init = dir.path().join("init.lua");
        std::fs::write(&init, live).unwrap();
        let cfg = load_from(&init);
        assert_eq!(cfg.errors, Vec::<String>::new());
        assert!(cfg.ai.is_some() && !cfg.ssh_hosts.is_empty() && !cfg.snippets.is_empty());
    }

    #[test]
    fn snippets_parse_with_defaults() {
        let dir = tempfile::tempdir().unwrap();
        let init = dir.path().join("init.lua");
        std::fs::write(
            &init,
            r#"
            cian.snippets{
              { name = "sqlplus dev", cmd = "sqlplus u@DEV" },
              { cmd = "tail -f /var/log/app.log", enter = false },
              { name = "danger", cmd = "rm -rf tmp", confirm = true },
              { name = "seq", cmd = [[
cd /x
pwd
ls]] },
              { name = "no cmd" },
            }
            "#,
        )
        .unwrap();
        let cfg = load_from(&init);
        assert_eq!(cfg.snippets.len(), 4, "the entry without cmd is dropped");
        // 複数行の cmd は改行を残し、順に実行される。
        assert_eq!(cfg.snippets[3].cmd, "cd /x\npwd\nls");
        assert_eq!(cfg.snippets[0].name, "sqlplus dev");
        assert!(cfg.snippets[0].enter, "enter defaults to true");
        assert!(!cfg.snippets[0].confirm, "confirm defaults to false");
        // 名前が無ければ、コマンドの文字列を名前にする。
        assert_eq!(cfg.snippets[1].name, "tail -f /var/log/app.log");
        assert!(!cfg.snippets[1].enter, "enter=false honoured");
        assert!(cfg.snippets[2].confirm, "confirm=true honoured");
        assert!(cfg.errors.iter().any(|e| e.contains("missing `cmd`")), "{:?}", cfg.errors);
    }

    #[test]
    fn ai_context_rejects_a_number() {
        let dir = tempfile::tempdir().unwrap();
        let init = dir.path().join("init.lua");
        std::fs::write(&init, "cian.ai_context(42)").unwrap();
        let cfg = load_from(&init);
        assert!(cfg.ai_context.is_empty());
        assert!(cfg.errors.iter().any(|e| e.contains("ai_context")), "{:?}", cfg.errors);
    }

    #[test]
    fn portable_copy_next_to_exe_wins_for_reading() {
        let exe = tempfile::tempdir().unwrap();
        let user = tempfile::tempdir().unwrap();
        // 実行ファイルの隣にまだファイルが無ければ、読む場所は利用者の設定ディレクトリである。
        assert_eq!(
            read_path_in(Some(exe.path()), Some(user.path()), "init.lua"),
            Some(user.path().join("init.lua"))
        );
        // 実行ファイルの隣にコピーを置くと、隣のコピーを読む。
        std::fs::write(exe.path().join("init.lua"), "-- portable").unwrap();
        assert_eq!(
            read_path_in(Some(exe.path()), Some(user.path()), "init.lua"),
            Some(exe.path().join("init.lua"))
        );
    }

    #[test]
    fn writes_go_beside_the_exe_only_in_portable_mode() {
        let exe = tempfile::tempdir().unwrap();
        let user = tempfile::tempdir().unwrap();
        // 隣にポータブルの設定が無ければ、新しいファイルは利用者の設定ディレクトリに書く。
        assert_eq!(
            write_path_in(Some(exe.path()), Some(user.path()), "shortcuts.lua"),
            Some(user.path().join("shortcuts.lua"))
        );
        // 実行ファイルの隣に init.lua があればポータブルの設定のため、
        // 新しく作る shortcuts.lua も実行ファイルの隣に書く。
        std::fs::write(exe.path().join("init.lua"), "-- portable").unwrap();
        assert_eq!(
            write_path_in(Some(exe.path()), Some(user.path()), "shortcuts.lua"),
            Some(exe.path().join("shortcuts.lua"))
        );
    }

    #[test]
    fn an_existing_file_beside_the_exe_is_written_in_place() {
        let exe = tempfile::tempdir().unwrap();
        let user = tempfile::tempdir().unwrap();
        std::fs::write(exe.path().join("shortcuts.lua"), "return {}").unwrap();
        // 隣に init.lua が無くても、隣に既にあるファイルにはそのまま書く。
        assert_eq!(
            write_path_in(Some(exe.path()), Some(user.path()), "shortcuts.lua"),
            Some(exe.path().join("shortcuts.lua"))
        );
    }

    /// Windows のパスを引用符の中に貼った場合のエラーに、書き方の助言を添えることを確かめる。
    #[test]
    fn an_invalid_escape_gets_a_windows_path_hint() {
        let dir = tempfile::tempdir().unwrap();
        let init = dir.path().join("init.lua");
        std::fs::write(&init, r#"cian.set_option("shell", "C:\Windows\cmd.exe")"#).unwrap();
        let joined = load_from(&init).errors.join("\n");
        assert!(joined.contains("[[...]]"), "should show the fix: {}", joined);
        assert!(joined.contains("a backslash starts an escape sequence"), "should name the cause: {joined}");
    }

    #[test]
    fn unrelated_errors_get_no_hint() {
        assert!(escape_hint("attempt to call a nil value").is_empty());
        assert!(escape_hint(r#"set_option: unknown option "nope""#).is_empty());
    }
}

#[cfg(test)]
mod split_config_alone_tests {
    use super::*;

    #[test]
    fn keymap_lua_is_read_without_an_init_lua() {
        // キー割当だけを使う利用者は、keymap.lua だけを書く。init.lua が無くても keymap.lua を読む。
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(
            dir.path().join("keymap.lua"),
            "cian.set_keymap(\"x\", \"delete\")\n",
        )
        .unwrap();
        let cfg = load_from(&dir.path().join("init.lua"));
        assert!(
            cfg.keymaps.iter().any(|(k, a)| k == "x" && a == "delete"),
            "keymap.lua alone bound x → delete: {:?}",
            cfg.keymaps
        );
        assert!(cfg.errors.is_empty(), "a missing init.lua is not an error: {:?}", cfg.errors);
    }
}
