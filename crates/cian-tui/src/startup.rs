//! 起動の準備（設定の読み込み・端末の確認・最初の画面）と、版と使い方の文言を作る。

use crate::*;

/// 画像を描く方式を選ぶ。`auto` は端末の答えに従い、方式の名前は端末の答えより優先し、`blocks` は `None` を返す。
/// 端末が描けない方式を答える場合があるため、名前で指定できる。`None` の場合は半分の高さの文字で描く。
pub(crate) fn image_picker(how: &str) -> Option<ratatui_image::picker::Picker> {
    use ratatui_image::picker::{Picker, ProtocolType as P};
    use std::io::IsTerminal;
    if how == "blocks" {
        return None;
    }
    // 下の問い合わせは端末の答えを待つ。入出力が端末でない場合、OS によっては待ちが終わらず、起動が止まる。
    // 端末でなければ問い合わせずに `None` を返す。出力先がパイプの場合は、半分の高さの文字でしか描けないためである。
    if !std::io::stdout().is_terminal() || !std::io::stdin().is_terminal() {
        return None;
    }
    let named = match how {
        "iterm2" => Some(P::Iterm2),
        "kitty" => Some(P::Kitty),
        "sixel" => Some(P::Sixel),
        _ => None,
    };
    // 方式を名前で指定した場合も問い合わせる。画像の大きさをセルの数に直すのに、文字の大きさが要るためである。
    let mut picker = Picker::from_query_stdio().ok()?;
    match named {
        Some(p) => picker.set_protocol_type(p),
        // 端末の答えが Halfblocks の場合は、画像を描けない端末とみなす。cian のセルの描画の方がキャッシュを持つ。
        None if picker.protocol_type() == P::Halfblocks => return None,
        None => {}
    }
    Some(picker)
}

/// `cian --version` に出す版の行を作る。実行中のビルドを見分けられるよう、コミットの SHA を入れる。
/// SHA が無いと、PATH に残った古い exe と、機能が無い不具合とを区別できない。
pub fn version_text() -> String {
    format!("cian {} ({})", env!("CARGO_PKG_VERSION"), env!("CIAN_COMMIT"))
}

/// `cian -h` に出す、1画面に収まる使い方を作る。
pub fn usage_text() -> String {
    // 設定ファイルの場所は、実際に解決したパスで表示する。
    // `~/.config/...` と書くと、Windows の利用者はパスをそのまま貼り付けて開けない。
    let cfg = cian_lua::config_path()
        .map(|p| p.display().to_string())
        .unwrap_or_else(|| "(could not resolve a home directory)".into());
    let shortcuts = ShortcutStore::default_path().display().to_string();

    [
        "cian — a two-pane terminal file manager".to_string(),
        String::new(),
        "USAGE:".to_string(),
        "    cian [LEFT_PATH] [RIGHT_PATH]".to_string(),
        "    cian --macro <FILE.lua>        run a macro file once at startup".to_string(),
        "    cian <FILE.lua>                same (a *.lua argument is a macro)".to_string(),
        "    cian --macro-name <NAME>       run a named macro from your config".to_string(),
        String::new(),
        "ARGS:".to_string(),
        "    LEFT_PATH     directory for the left pane  (default: current dir)".to_string(),
        "    RIGHT_PATH    directory for the right pane (default: current dir)".to_string(),
        String::new(),
        "OPTIONS:".to_string(),
        "    -h, --help    show this help".to_string(),
        "    -V, --version show the version and commit".to_string(),
        "    -man, --man   show the full key manual (also ? or Ctrl+. in-app)".to_string(),
        "    -m, --macro <FILE.lua>   build a macro's layout at startup".to_string(),
        "    --macro-name <NAME>      build a named macro from macro.lua / macro/".to_string(),
        String::new(),
        "CONFIG:".to_string(),
        format!("    {}", cfg),
        format!("    {}", shortcuts),
        "    (override the config directory with $CIAN_CONFIG_DIR)".to_string(),
        "    a fully-commented starter init.lua is in examples/init.lua".to_string(),
        String::new(),
        "ENVIRONMENT:".to_string(),
        "    CIAN_LOG      append diagnostics to this file (debugging)".to_string(),
    ]
    .join("\n")
}

/// 古い Windows コンソールの案内を出すかを返す。どの OS でも両方の答えを試験できるよう、文言と分けてある。
pub(super) fn wants_terminal_advice(windows: bool, modern: bool) -> bool {
    windows && !modern
}

/// 古い Windows コンソールで起動した場合に、起動時に1回だけ出す案内を返す。
/// 書体と色は端末側が決めるため cian では変えられず、Nerd Font のアイコンが四角になる。
pub(super) fn terminal_advice(lang: Lang) -> Vec<String> {
    [
        tr(lang, "this is the legacy Windows console", "古い Windows コンソールで起動しています"),
        tr(
            lang,
            "cian works, but this console cannot show the file-type icons. start it from Windows Terminal:",
            "cian は動作しますが、ファイルの種類のアイコンは表示できません。Windows Terminal から起動してください:",
        ),
        "",
        "    wt cian-tui",
        "",
        tr(
            lang,
            "WezTerm works too, and cian.exe opens its own window with its own font",
            "WezTerm でも表示できます。cian.exe は、同梱の書体を使うウィンドウで開きます",
        ),
    ]
    .map(str::to_string)
    .to_vec()
}

/// パニックの前に端末を元の状態へ戻すフックを入れる。
/// 戻さないと、エラーの文が見えず、利用者は `reset` を実行するまでシェルを使えない。
pub(super) fn install_panic_hook() {
    let original = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let mut out = io::stdout();
        let _ = execute!(out, PopKeyboardEnhancementFlags);
        let _ = execute!(out, DisableBracketedPaste);
        let _ = execute!(out, DisableMouseCapture);
        let _ = disable_raw_mode();
        let _ = execute!(out, LeaveAlternateScreen);
        cian_core::log::log(&format!("PANIC: {}", info));
        original(info);
    }));
}

/// デスクトップなどのフォルダの実際の場所を返す。ホームの直下、環境変数の OneDrive、ホームの OneDrive の順に探す。
/// Windows では OneDrive の中に移る場合と日本語名の場合があり、`~/Desktop` だけではよく使う項目に出ない。
pub(crate) fn known_dir(home: &Path, english: &str, japanese: &str) -> Option<PathBuf> {
    let mut roots = vec![home.to_path_buf()];
    for var in ["OneDrive", "OneDriveConsumer", "OneDriveCommercial"] {
        if let Some(v) = std::env::var_os(var) {
            roots.push(PathBuf::from(v));
        }
    }
    roots.push(home.join("OneDrive"));
    roots
        .iter()
        .flat_map(|root| [root.join(english), root.join(japanese)])
        .find(|p| p.is_dir())
}

/// パスの指定が無い場合に開くフォルダを返す。設定の `home`、デスクトップ、ホーム、`.` の順に選ぶ。
pub(super) fn default_home(config: &cian_lua::Config) -> PathBuf {
    if let Some(h) = &config.options.home {
        let p = expand_path(h);
        if p.is_dir() {
            return p;
        }
    }
    if let Some(home) = home_dir() {
        if let Some(desktop) = known_dir(&home, "Desktop", "デスクトップ") {
            return desktop;
        }
        if home.is_dir() {
            return home;
        }
    }
    PathBuf::from(".")
}

/// 起動時に1回だけ自動で実行するマクロの指定。コマンドラインの引数で決まる。
/// マクロを指定すると、cian はマクロの配置を組み立てた状態で起動する。
pub enum StartupMacro {
    /// 指定なし。通常どおり起動する。
    None,
    /// `--macro <file>` か `*.lua` の引数。ファイルを読み、最初のマクロを1回だけ実行する。
    File(PathBuf),
    /// `--macro-name <name>`。読み込んだ設定から、名前が一致するマクロを実行する。
    Named(String),
}

/// 転送速度の上限（バイト毎秒）を、単位を付けた文字列（`2.0M/s` など）にする。
pub(crate) fn rate_text(bps: u64) -> String {
    match bps {
        b if b >= 1_000_000_000 => format!("{:.1}G/s", b as f64 / 1e9),
        b if b >= 1_000_000 => format!("{:.1}M/s", b as f64 / 1e6),
        b if b >= 1_000 => format!("{:.0}k/s", b as f64 / 1e3),
        b => format!("{b}B/s"),
    }
}

/// 起動の引数で指定したマクロ（`--macro`・`--macro-name`・`*.lua`）を、シェルが起動したら組み立てるよう予約する。
fn queue_startup_macro(app: &mut App, startup: StartupMacro) {
    match startup {
        StartupMacro::None => {}
        StartupMacro::Named(name) => {
            if !app.start_macro_by_name(&name) {
                app.message = Some(if app.lang == Lang::Ja {
                    format!("{:?} というマクロはありません。macro.lua と macro/ を確認してください", name)
                } else {
                    format!("no macro named {:?} (check macro.lua / macro/)", name)
                });
            }
        }
        StartupMacro::File(path) => match cian_lua::macros::load(&path) {
            Ok(ms) if !ms.is_empty() => app.begin_macro(&ms[0]),
            Ok(_) => {
                app.message = Some(if app.lang == Lang::Ja {
                    format!("{}: ファイルにマクロがありません", path.display())
                } else {
                    format!("{}: no macro found in file", path.display())
                })
            }
            Err(e) => app.message = Some(trf!(app.lang, "macro {}: {}", "マクロ {}: {}", path.display(), e)),
        },
    }
}

/// 設定・テーマ・前回の状態・起動時のマクロを読み、アプリの状態を作る。
/// 端末の画面を切り替える前に済ませる処理だけを置く。切り替えは `run` が行う。
pub(super) fn prepare_app(
    left: Option<PathBuf>,
    right: Option<PathBuf>,
    startup: StartupMacro,
) -> Result<App> {
    // 利用者の設定を読む。読み込みは失敗を返さず、問題は後でまとめて表示する。
    let config = cian_lua::load();
    let lang = Lang::from_opt(config.options.lang.as_deref());

    // パスの指定が無い場合だけ、前回の終了時のフォルダを開く。指定したパスは前回のフォルダより優先する。
    let session = if left.is_none() && right.is_none() {
        session::restore()
    } else {
        None
    };
    let fallback = default_home(&config);
    let left = left
        .or_else(|| session.as_ref().and_then(|s| s.left_dir()))
        .unwrap_or_else(|| fallback.clone());
    let right = right
        .or_else(|| session.as_ref().and_then(|s| s.right_dir()))
        .unwrap_or(fallback);

    // タブの幅を設定する。幅を測る処理より前に行う。
    if let Some(w) = config.options.tab_width {
        cian_core::viewer::set_tab_width(w);
    }
    // 配色を決めて設定する。最初の描画より前に行う。
    let theme_errors = theme::install(
        &config.theme,
        config.options.borders.as_deref(),
 // `nerd_fonts` の既定は false である。Nerd Font が無い端末で有効にすると、アイコンの桁に四角が並ぶ。
 // ウィンドウ版は書体を同梱しているため、`nerd_fonts` を読まない。
        config.options.nerd_fonts.unwrap_or(false),
        lang,
    );
    // 前回 `:theme` で選んだ配色は、再起動の後も使えるよう `init.lua` より優先する。
    // 名前が不明な場合は無視し、`init.lua` の配色を使う。
    if let Some(name) = load_saved_theme() {
        if let Some(t) = theme_preset(&name) {
            set_theme(t);
        }
    }

    // 起動を止めない設定の問題を集め、起動時の1つの通知にまとめる。
    let mut startup_errors = config.errors.clone();
    startup_errors.extend(theme_errors);
    for (c, name) in &config.keymaps {
        if action_from_name(name).is_none() {
            startup_errors.push(trf!(lang, "keymap: unknown action {:?} (key '{}')", "keymap: {:?} という操作はありません（キー '{}'）", name, c));
        }
    }

    if wants_terminal_advice(cfg!(windows), theme::modern_terminal()) {
        startup_errors.extend(terminal_advice(lang));
    }

    let mut app = App::new(left, right, config)?;
    // クラウド上のファイルを読んでよいかを設定する。フォルダを調べる処理が始まる前に行う。
    cian_core::cloud::set_include(app.config.options.read_cloud_files.unwrap_or(false));
    // 保存した AI の会話を読み込む。再起動の後も、会話の画面の `Ctrl+R` で前の会話を開ける。
    app.ai_history = ai::restore_ai_history();
    // AI が使えるかを別スレッドで調べる。調べておかないと、最初の右クリックが python の起動を待って止まる。
    app.spawn_ai_probe();
    // 前に選んだ文字の大きさに戻す。
    app.apply_saved_font();
    // 前回の終了時に右のペインを操作していた場合は、右のペインを選ぶ。
    if session.as_ref().map(|s| s.focused_right()).unwrap_or(false) {
        app.focus(FocusedPane::Right);
    }
    if !startup_errors.is_empty() {
        let mut lines = vec![tr(lang, "config loaded with issues:", "設定を読み込みました。次の問題があります:").to_string(), String::new()];
        let total = startup_errors.len();
        lines.extend(startup_errors.into_iter().take(10));
        if total > 10 {
            lines.push(theme::tr_count(lang, total - 10));
        }
        app.popup = Popup::Notice { lines };
    }

    queue_startup_macro(&mut app, startup);

    Ok(app)
}

pub fn run(left: Option<PathBuf>, right: Option<PathBuf>, startup: StartupMacro) -> Result<()> {
    let mut app = prepare_app(left, right, startup)?;

    install_panic_hook();
    cian_core::log::log("cian starting");

    // 端末のウィンドウの題名を cian にする。変えないと、cian を起動したプログラムの名前が残る。
    let _ = execute!(io::stdout(), SetTitle("cian"));

    let mut stdout = io::stdout();
    enable_raw_mode()?;
    execute!(stdout, EnterAlternateScreen, EnableMouseCapture, EnableBracketedPaste)?;
    // Ctrl-h・Ctrl-i・Ctrl-m を Backspace・Tab・Enter と区別して送るよう端末に頼む。未対応の端末は無視する。
    // 応答の形式が合わない端末では Ctrl の操作が全部動かなくなる。`CIAN_LEGACY_KEYS=1` で頼まずに起動できる。
    let legacy_keys = std::env::var("CIAN_LEGACY_KEYS").is_ok_and(|v| v != "0" && !v.is_empty());
    let kbd_enhanced = !legacy_keys
        && execute!(
            stdout,
            PushKeyboardEnhancementFlags(KeyboardEnhancementFlags::DISAMBIGUATE_ESCAPE_CODES)
        )
        .is_ok();
    app.kbd_enhanced = kbd_enhanced;

    // 端末が画像を描けるかを調べる。ratatui-image の決まりで、画面の切り替えの後、入力を読む前に行う。
    // 画像を描けない端末では `None` になり、cian のセルの描画を使う。
    app.gfx_picker = image_picker(state_get("images").as_deref().unwrap_or("auto"));

    let backend = CrosstermBackend::new(stdout);
    let mut terminal = Terminal::new(backend)?;

    let result = run_loop(&mut terminal, &mut app);

    // 次の起動で開けるよう、ペインのフォルダを保存する。
    app.save_session();
    // IME の状態を、cian を起動する前に戻す。
    app.release_ime();
    // 後片付けの前に、全部のシェルを終了させる（[`cian_pty::PtySession::kill_now`] を参照）。
    // Windows では端末を閉じる処理が中のプログラムの終了を待つため、応答しないシェルがあると cian が終了しない。
    app.shell.kill_all();

    if kbd_enhanced {
        let _ = execute!(terminal.backend_mut(), PopKeyboardEnhancementFlags);
    }
    let _ = execute!(terminal.backend_mut(), DisableBracketedPaste);
    let _ = execute!(terminal.backend_mut(), DisableMouseCapture);
    disable_raw_mode()?;
    execute!(terminal.backend_mut(), LeaveAlternateScreen)?;
    terminal.show_cursor()?;
    result
}
