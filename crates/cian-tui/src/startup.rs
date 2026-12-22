//! 起動の準備（設定の読み込み・端末の確認・最初の画面）と、版と使い方の文言を作る。

use crate::*;

/// The picture renderer for `how`: the terminal's answer (`auto`), a named
/// protocol, or none at all (`blocks`).
///
/// A terminal can be wrong about itself — iTerm2 answering the kitty query
/// and then drawing nothing — so naming one is a step away rather than a
/// config file away. `None` means the half-block renderer, which is a worse
/// picture and always a picture.
pub(crate) fn image_picker(how: &str) -> Option<ratatui_image::picker::Picker> {
    use ratatui_image::picker::{Picker, ProtocolType as P};
    use std::io::IsTerminal;
    if how == "blocks" {
        return None;
    }
    // The query below asks the terminal a question and waits for the answer.
    // With no terminal on either end there is nobody to answer it, and the wait
    // is forever — which is exactly what happened: cian's Windows CI job sat on
    // this for six hours, every push, until the runner killed it. macOS and
    // Linux happen to fail the read quickly; Windows does not.
    //
    // Nothing is lost by declining. Half-blocks are what a pipe gets anyway.
    if !std::io::stdout().is_terminal() || !std::io::stdin().is_terminal() {
        return None;
    }
    let named = match how {
        "iterm2" => Some(P::Iterm2),
        "kitty" => Some(P::Kitty),
        "sixel" => Some(P::Sixel),
        _ => None,
    };
    // The query is what knows the font size, which every protocol needs to
    // size a picture in cells — so it runs even when the protocol is named.
    let mut picker = Picker::from_query_stdio().ok()?;
    match named {
        Some(p) => picker.set_protocol_type(p),
        // Half-blocks as the terminal's answer means "no": cian's own cell
        // renderer already does that, with caching.
        None if picker.protocol_type() == P::Halfblocks => return None,
        None => {}
    }
    Some(picker)
}

/// Version line for `cian --version`.
///
/// Includes the commit because "which build am I running?" is otherwise
/// unanswerable, and an old exe left on PATH looks exactly like missing
/// features.
pub fn version_text() -> String {
    format!("cian {} ({})", env!("CARGO_PKG_VERSION"), env!("CIAN_COMMIT"))
}

/// One-screen usage synopsis for `cian -h`.
pub fn usage_text() -> String {
    // Report the paths this build actually resolves rather than the Unix
    // spelling: on Windows `~/.config/...` is not something the user can paste
    // anywhere, and "where does my config go?" is the first thing they need.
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

/// Is the notice below worth showing?
///
/// Split out from the text so both answers can be checked on any platform.
pub(super) fn wants_terminal_advice(windows: bool, modern: bool) -> bool {
    windows && !modern
}

/// Note when the host terminal will not do cian justice.
///
/// cian cannot restyle the console it was launched into — the font and colors
/// belong to the host. Running `cian-tui.exe` straight from Explorer or cmd
/// lands in the legacy console, where Nerd Font icons become boxes. Saying so
/// once at startup beats leaving it looking broken.
pub(super) fn terminal_advice() -> Vec<String> {
    vec![
        "This looks like the legacy Windows console.".to_string(),
        "cian works, but file-type icons need a Nerd Font, which that console".to_string(),
        "cannot use. For the intended look, start it from Windows Terminal:".to_string(),
        String::new(),
        "    wt cian-tui".to_string(),
        String::new(),
        "or from WezTerm — or run cian.exe, which brings its own font and its".to_string(),
        "own window. (This notice only appears in the legacy console.)".to_string(),
    ]
}

/// Restore the terminal before a panic unwinds out of the TUI.
///
/// Without this, a panic leaves the terminal in raw mode inside the alternate
/// screen: the panic message is invisible, the shell prompt is unusable, and
/// the user has to run `reset`. The hook puts the terminal back first, so the
/// backtrace lands on a normal screen (and in `$CIAN_LOG` if enabled).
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

/// Where a well-known folder actually is.
///
/// `~/Desktop` is the whole answer on macOS and on Linux. It is only sometimes
/// the answer on Windows: OneDrive moves the Desktop, Documents and Pictures
/// folders inside itself when "back up your folders" is on — which is what a
/// personal account gets by default — and the Japanese client names them
/// デスクトップ, ドキュメント, ピクチャ. `~/Desktop` then does not exist, cian
/// left the entry out of よく使う項目, and it looked as though it had simply
/// forgotten the desktop.
///
/// Checked in the order they should win: the plain path, then whatever OneDrive
/// says about itself, then the OneDrive folder in the home directory.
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

/// The directory to open when no path was given on the command line: the
/// configured `home`, else the Desktop, else the home directory, else `.`.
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

/// What to run once, automatically, at startup — driven by the command line.
/// This is cian's TeraTerm-`.ttl`-style hook: point it at a macro and cian comes
/// up with that layout already built.
pub enum StartupMacro {
    /// Nothing — the normal interactive start.
    None,
    /// `--macro <file>` (or a `*.lua` argument): load this file and run its
    /// first macro once.
    File(PathBuf),
    /// `--macro-name <name>`: run a macro of this name from the loaded config.
    Named(String),
}

/// The same number written the way it was asked for.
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
            Err(e) => app.message = Some(format!("macro {}: {}", path.display(), e)),
        },
    }
}

/// Build the application state: config, theme, session, startup macro.
///
/// Everything done before anyone owns a screen; raw mode and the alternate
/// screen follow it and do not belong in here.
pub(super) fn prepare_app(
    left: Option<PathBuf>,
    right: Option<PathBuf>,
    startup: StartupMacro,
) -> Result<App> {
    // Load user config (never fails; problems are reported below).
    let config = cian_lua::load();

    // With no paths on the command line, pick up where the last session left
    // off; an explicit path always wins over the remembered one.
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

    // How wide a tab reaches, before anything measures one.
    if let Some(w) = config.options.tab_width {
        cian_core::viewer::set_tab_width(w);
    }
    // Resolve and install the color theme before any drawing happens.
    let theme_errors = theme::install(
        &config.theme,
        config.options.borders.as_deref(),
 // **既定は切**。理由は「無い人の方が多いと思うからね」。
        // Nerd Font を持っていない端末で既定を入にすると、アイコンの桁に
        // 豆腐が並ぶ。ウィンドウ版は書体を同梱しているので、この設定を読まない。
        config.options.nerd_fonts.unwrap_or(false),
    );
    // A theme chosen via `:theme` in a previous session overrides init.lua's, so
    // the choice survives a restart. Unknown names are ignored (init.lua wins).
    if let Some(name) = load_saved_theme() {
        if let Some(t) = theme_preset(&name) {
            set_theme(t);
        }
    }

    // Collect all non-fatal config issues for a single startup notice.
    let mut startup_errors = config.errors.clone();
    startup_errors.extend(theme_errors);
    for (c, name) in &config.keymaps {
        if action_from_name(name).is_none() {
            startup_errors.push(format!("keymap: unknown action {:?} (key '{}')", name, c));
        }
    }

    if wants_terminal_advice(cfg!(windows), theme::modern_terminal()) {
        startup_errors.extend(terminal_advice());
    }

    let mut app = App::new(left, right, config)?;
    // Bring back past chat conversations so `Ctrl+R` in the chat spans restarts.
    // Install the cloud-sweep policy before anything can sweep.
    cian_core::cloud::set_include(app.config.options.read_cloud_files.unwrap_or(false));
    app.ai_history = ai::restore_ai_history();
    // Probe AI availability off-thread so the first right-click never blocks on
    // python starting up.
    app.spawn_ai_probe();
    // Put back the font size chosen in an earlier session.
    app.apply_saved_font();
    // Restore which pane had focus, if a session set it.
    if session.as_ref().map(|s| s.focused_right()).unwrap_or(false) {
        app.focus(FocusedPane::Right);
    }
    if !startup_errors.is_empty() {
        let mut lines = vec!["config loaded with issues:".to_string(), String::new()];
        let total = startup_errors.len();
        lines.extend(startup_errors.into_iter().take(10));
        if total > 10 {
            lines.push(format!("... and {} more", total - 10));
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

    // Name the window. Costs nothing and stops a bare `cian.exe` from sitting
    // in a console still labelled with whatever launched it.
    let _ = execute!(io::stdout(), SetTitle("cian"));

    let mut stdout = io::stdout();
    enable_raw_mode()?;
    execute!(stdout, EnterAlternateScreen, EnableMouseCapture, EnableBracketedPaste)?;
    // Ask the terminal to disambiguate Ctrl-h / Ctrl-i / Ctrl-m from Backspace/Tab/Enter.
    // Supported by WezTerm, kitty, foot, etc. Silently ignored elsewhere.
    //
    // A terminal that takes the request but reports the result in a form this
    // build cannot read loses every Ctrl combination while plain keys keep
    // working — the whole shortcut set goes quiet at once, which is not a
    // symptom anyone would connect back to a startup handshake. `CIAN_LEGACY_KEYS=1`
    // skips the request, both as the way to confirm that is what happened and
    // as the way to keep working while it is true.
    let legacy_keys = std::env::var("CIAN_LEGACY_KEYS").is_ok_and(|v| v != "0" && !v.is_empty());
    let kbd_enhanced = !legacy_keys
        && execute!(
            stdout,
            PushKeyboardEnhancementFlags(KeyboardEnhancementFlags::DISAMBIGUATE_ESCAPE_CODES)
        )
        .is_ok();
    app.kbd_enhanced = kbd_enhanced;

    // Ask the terminal whether it can draw real images (kitty / iTerm2 /
    // sixel). Queried here — after the alternate screen, before any events are
    // read — per ratatui-image's contract. Halfblocks (the answer everywhere
    // else) means "no": cian's own cell renderer already does that, with
    // caching, so the picker is only kept when it buys actual pixels.
    app.gfx_picker = image_picker(state_get("images").as_deref().unwrap_or("auto"));

    let backend = CrosstermBackend::new(stdout);
    let mut terminal = Terminal::new(backend)?;

    let result = run_loop(&mut terminal, &mut app);

    // Remember where the panes were for next launch.
    app.save_session();
    // Give the keyboard back the way it was found.
    app.release_ime();
    // And end every shell before anything starts dropping. Closing a
    // pseudo-console on Windows waits for the program inside it, and a wedged
    // shell never leaves — which turns quitting into a hang. See
    // [`cian_pty::PtySession::kill_now`].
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
