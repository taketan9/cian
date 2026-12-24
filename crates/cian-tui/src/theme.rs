//! 配色・枠線の種類・画面の言語（`tr`）と、キーに割り当てられる操作 `Action` を持つ。
//! init.lua の設定から値を決め、起動時にプロセス全体の変数へ入れる。

use std::sync::{OnceLock, RwLock};

use ratatui::style::Color;
use ratatui::widgets::BorderType;

/// 描画に使う配色である。初期値は組み込みの暗い配色とし、init.lua の `cian.set_theme{...}` が項目ごとに上書きする。
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct ResolvedTheme {
    pub(crate) accent: Color,
    pub(crate) status_bg: Color,
    pub(crate) selected_bg: Color,
    pub(crate) visual_bg: Color,
    pub(crate) mark_fg: Color,
    /// ペインとシェルの背景色である。`None` の場合は、端末の背景をそのまま見せる。
    /// 明るい配色は背景を塗る。塗らないと、暗い端末で文字が読めなくなるためである。
    pub(crate) base_bg: Option<Color>,
    /// 補足の文字と枠線に使う、控えめな灰色である。
    pub(crate) dim: Color,
    pub(crate) border: Color,
    /// メニューとダイアログの背景色である。
    pub(crate) popup_bg: Color,
    /// ファイルの種類ごとの色である。
    pub(crate) file: FilePalette,
}

/// ファイルの種類ごとの8色と、控えめな色・普通の色の2色である。配色を変えるときに、まとめて入れ替える。
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct FilePalette {
    pub(crate) directory: Color,
    pub(crate) code: Color,
    pub(crate) config: Color,
    pub(crate) document: Color,
    pub(crate) image: Color,
    pub(crate) media: Color,
    pub(crate) archive: Color,
    pub(crate) executable: Color,
    pub(crate) muted: Color,
    pub(crate) plain: Color,
}

impl Default for ResolvedTheme {
    fn default() -> Self {
        Self::DARK
    }
}

/// `0xRRGGBB` を ratatui の色に変換する。配色の全体を定数にできるように `const` とする。
const fn rgb(v: u32) -> Color {
    Color::Rgb((v >> 16) as u8, (v >> 8) as u8, v as u8)
}

// 色の値は `cian_core::theme` に置き、ウィンドウ版と共用する。両方に持つと片方だけ直って色が食い違う。
// 端末版には、色の値を ratatui の色に変換する処理だけを置く。
use cian_core::theme::Spec;

/// [`Spec`] から描画に使う配色を作る。組み込みの配色を定数にできるように `const` とする。
const fn from_spec(s: Spec) -> ResolvedTheme {
    ResolvedTheme {
        accent: rgb(s.accent),
        status_bg: rgb(s.status),
        selected_bg: rgb(s.sel),
        visual_bg: rgb(s.visual),
        mark_fg: rgb(s.mark),
        base_bg: Some(rgb(s.bg)),
        dim: rgb(s.dim),
        border: rgb(s.border),
        popup_bg: rgb(s.popup),
        file: FilePalette {
            directory: rgb(s.blue),
            code: rgb(s.yellow),
            config: rgb(s.cyan),
            document: rgb(s.doc),
            image: rgb(s.magenta),
            media: rgb(s.cyan),
            archive: rgb(s.red),
            executable: rgb(s.green),
            muted: rgb(s.dim),
            plain: rgb(s.fg),
        },
    }
}

impl ResolvedTheme {
    /// 組み込みの既定の配色である。`base_bg` を `None` にして、端末の背景をそのまま見せる。
    pub(crate) const DARK: ResolvedTheme = ResolvedTheme {
        accent: Color::Cyan, // cian の水色とし、画面全体の強調に使う。
        status_bg: rgb(0x282837),
        selected_bg: rgb(0x3c3c5a),
        visual_bg: rgb(0x503c1e),
        mark_fg: Color::Yellow,
        base_bg: None,
        dim: rgb(0x82829b),
        border: Color::DarkGray,
        popup_bg: rgb(0x181822),
        file: FilePalette {
            directory: rgb(0x60a5fa),
            code: rgb(0xfacc15),
            config: rgb(0x94bed2),
            document: rgb(0xe2e2ec),
            image: rgb(0xd882dc),
            media: rgb(0x78c8be),
            archive: rgb(0xf08278),
            executable: rgb(0x7ed982),
            muted: rgb(0x808094),
            plain: rgb(0xcdcdda),
        },
    };

    // Ethan Schoonover の Solarized の明るい配色と暗い配色である。
    pub(crate) const SOLARIZED_LIGHT: ResolvedTheme = from_spec(cian_core::theme::SOLARIZED_LIGHT);
    /// OS のファイルマネージャーに近い配色である。白に近い背景に、選択の青だけを強く出す。
    pub(crate) const FINDER: ResolvedTheme = from_spec(cian_core::theme::FINDER);
    pub(crate) const SOLARIZED_DARK: ResolvedTheme = from_spec(cian_core::theme::SOLARIZED_DARK);
    pub(crate) const DRACULA: ResolvedTheme = from_spec(cian_core::theme::DRACULA);
    pub(crate) const NORD: ResolvedTheme = from_spec(cian_core::theme::NORD);
    pub(crate) const GRUVBOX_DARK: ResolvedTheme = from_spec(cian_core::theme::GRUVBOX_DARK);
    pub(crate) const GRUVBOX_LIGHT: ResolvedTheme = from_spec(cian_core::theme::GRUVBOX_LIGHT);
    pub(crate) const TOKYO_NIGHT: ResolvedTheme = from_spec(cian_core::theme::TOKYO_NIGHT);
    pub(crate) const CATPPUCCIN_MOCHA: ResolvedTheme = from_spec(cian_core::theme::CATPPUCCIN_MOCHA);
    pub(crate) const CATPPUCCIN_LATTE: ResolvedTheme = from_spec(cian_core::theme::CATPPUCCIN_LATTE);
    pub(crate) const MONOKAI: ResolvedTheme = from_spec(cian_core::theme::MONOKAI);
    pub(crate) const ONE_DARK: ResolvedTheme = from_spec(cian_core::theme::ONE_DARK);
    pub(crate) const GITHUB_LIGHT: ResolvedTheme = from_spec(cian_core::theme::GITHUB_LIGHT);
    /// 有償版の Monokai Pro の配色である。`MONOKAI` より灰色が暖かく、琥珀色を強調に使う。
    pub(crate) const MONOKAI_PRO: ResolvedTheme = from_spec(cian_core::theme::MONOKAI_PRO);
    /// 黒に近い背景に、強調の琥珀色を1色だけ使う配色である。
    pub(crate) const AYU_DARK: ResolvedTheme = from_spec(cian_core::theme::AYU_DARK);
    /// Ayu の明るい配色である。
    pub(crate) const AYU_LIGHT: ResolvedTheme = from_spec(cian_core::theme::AYU_LIGHT);
    /// 構文の色を淡くせず、鮮やかにした明るい配色である。
    pub(crate) const BLULOCO_LIGHT: ResolvedTheme = from_spec(cian_core::theme::BLULOCO_LIGHT);
    /// 黒に近い紫の背景に、桃色・紫・青緑を置く Bearded 系の配色である。系列の代表的な色から近い値を選んである。
    /// 特定の配色に正確に合わせる場合は、`cian.set_theme{...}` で値を指定する。
    pub(crate) const BEARDED: ResolvedTheme = from_spec(cian_core::theme::BEARDED);
}

/// 名前で選べる配色を、ギャラリーに並べる順に持つ。`default` だけは背景を塗らない。
pub(crate) const THEME_NAMES: &[&str] = &[
    "default",
    "solarized-light",
    "solarized-dark",
    "dracula",
    "nord",
    "gruvbox-dark",
    "gruvbox-light",
    "tokyo-night",
    "catppuccin-mocha",
    "catppuccin-latte",
    "monokai",
    "one-dark",
    "github-light",
    "monokai-pro",
    "ayu-dark",
    "ayu-light",
    "bluloco-light",
    "bearded",
];

/// プロセス全体で使っている配色である。`:theme` で動作中に入れ替えるため、`RwLock` で持つ。
/// 描画の関数は引数で受け取らず、[`theme`] でコピーを読む。
static THEME: RwLock<ResolvedTheme> = RwLock::new(ResolvedTheme::DARK);

pub(crate) fn theme() -> ResolvedTheme {
    *THEME.read().unwrap_or_else(|e| e.into_inner())
}

/// 使っている配色を入れ替える。`:theme`・ギャラリーの試し表示・`:reload` から呼ぶ。
pub(crate) fn set_theme(t: ResolvedTheme) {
    let mut w = THEME.write().unwrap_or_else(|e| e.into_inner());
    if *w != t {
        THEME_GEN.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    }
    *w = t;
}

/// 配色が変わるたびに増える番号である。Markdown のプレビューと構文の色付けが、保存した色を作り直す合図に使う。
/// 番号が無いと、暗い配色へ変えた後も黒い文字が残り、暗い背景で読めなくなる。
static THEME_GEN: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

pub(crate) fn theme_generation() -> u64 {
    THEME_GEN.load(std::sync::atomic::Ordering::Relaxed)
}

/// 配色の明暗に合う背景色を返す。配色が `base_bg` を持つ場合は `base_bg`、無い場合は暗い `popup_bg` とする。
/// 明るい配色に合わせる画面（右クリックのメニューやビューア）が、文字色の `readable_on` と組にして使う。
pub(crate) fn surface() -> Color {
    let t = theme();
    t.base_bg.unwrap_or(t.popup_bg)
}

/// 枠線の角の形である。起動時に1回だけ、[`resolve_border_type`] で決める。
static BORDERS: OnceLock<BorderType> = OnceLock::new();

pub(crate) fn border_type() -> BorderType {
    *BORDERS.get_or_init(|| resolve_border_type(None))
}

/// Nerd Font の記号（ファイルのアイコンなど）を使うかである。`cian.set_option("nerd_fonts", …)` で決める。
/// 初期値は使わない。Nerd Font が入っていない端末では、記号が四角などに化けるためである。
static NERD: OnceLock<bool> = OnceLock::new();

pub(crate) fn nerd_fonts() -> bool {
    *NERD.get_or_init(|| false)
}

/// 枠線の角を丸にするか四角にするかを決める。`borders` の設定があれば従い、古い Windows コンソールは四角にする。
/// 丸い角の字は多くのコンソール用フォントに無く、別のフォントで描かれて角だけがずれるためである。
pub(crate) fn resolve_border_type(configured: Option<&str>) -> BorderType {
    match configured.map(|s| s.trim().to_lowercase()).as_deref() {
        Some("plain") | Some("square") => return BorderType::Plain,
        Some("rounded") => return BorderType::Rounded,
        _ => {}
    }
    if cfg!(windows) && !modern_terminal() {
        BorderType::Plain
    } else {
        BorderType::Rounded
    }
}

/// 端末が、丸い角などの字を正しく描けるかを返す。
/// 端末の名前を示す環境変数があるか、古いコンソール以外が描いている場合に true とする。
pub(crate) fn modern_terminal() -> bool {
    std::env::var_os("WT_SESSION").is_some()
        || std::env::var_os("WEZTERM_PANE").is_some()
        || std::env::var_os("TERM_PROGRAM").is_some()
        || drawn_by_something_else()
}

/// ウィンドウのクラス名が、古い Windows コンソールのものかを返す。ほかの名前なら別のプログラムが描いている。
/// クラス名を引数で受け取り、判定の規則を Windows 以外の試験でも確かめられるようにしてある。
#[cfg_attr(all(not(windows), not(test)), expect(dead_code, reason = "規則は Windows のものだが、試験は全環境で走る"))]
pub(crate) fn host_is_legacy(class: &str) -> bool {
    class == "ConsoleWindowClass"
}

/// 古いコンソール以外のプログラムが描いているかを、コンソールのウィンドウのクラス名で判定する。
/// Windows 11 の既定の起動では `WT_SESSION` が空になり、環境変数だけでは古いコンソールと誤判定するためである。
#[cfg(windows)]
fn drawn_by_something_else() -> bool {
    use windows_sys::Win32::System::Console::GetConsoleWindow;
    use windows_sys::Win32::UI::WindowsAndMessaging::GetClassNameW;

    let window = unsafe { GetConsoleWindow() };
    if window.is_null() {
        // コンソールのウィンドウが無い場合は、古いコンソールではない。
        return true;
    }
    let mut buf = [0u16; 128];
    let n = unsafe { GetClassNameW(window, buf.as_mut_ptr(), buf.len() as i32) };
    if n <= 0 {
        return false; // クラス名を読めない場合は、環境変数による判定に任せる。
    }
    !host_is_legacy(&String::from_utf16_lossy(&buf[..n as usize]))
}

/// Windows 以外では、古いコンソールの判定をしない。枠線の形は環境変数だけで決まる。
#[cfg(not(windows))]
fn drawn_by_something_else() -> bool {
    false
}

/// 画面の文言と説明書の言語である。初期値は日本語で、`cian.set_option("lang", "en")` で英語に変わる。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lang {
    Ja,
    En,
}

impl Lang {
    /// `lang` の設定から言語を決める。設定が無い場合は日本語とする。
    /// "ja" と "en" 以外の値は、Lua の設定を読む側が先にエラーにする。
    pub(crate) fn from_opt(opt: Option<&str>) -> Lang {
        match opt {
            Some("en") => Lang::En,
            _ => Lang::Ja,
        }
    }

    /// もう一方の言語を返す。
    pub(crate) fn toggled(self) -> Lang {
        match self {
            Lang::En => Lang::Ja,
            Lang::Ja => Lang::En,
        }
    }
}

/// 画面の固定の文言から、`lang` の言語のほうを返す。画面に出す文言の書き方は、次の決まりに従う。
///
/// * 英語は小文字で始める。`AI returned no command` のように、名前で始まる場合だけ大文字にする。
/// * 日本語は敬体（「〜ます」「〜ません」）で書く。
/// * どちらの言語も、末尾に句点を打たない。2つの文の間には打つ
///   （「未保存の変更があります。Ctrl+S で保存できます」）。末尾の句点は試験が検査する。
/// * 2つの事柄はダッシュでつながず、2文に分ける。起きたことを先に、利用者にできることを後に書く
///   （`unsaved changes. Ctrl+S saves`）。
/// * 制限は「今のところ」「まだ」「一時的に」を付けずに、仕様として書く
///   （`archives are read-only. copy extracts`）。制限を書かないと、利用者が不具合と取り違える。
pub(crate) fn tr(lang: Lang, en: &'static str, ja: &'static str) -> &'static str {
    match lang {
        Lang::En => en,
        Lang::Ja => ja,
    }
}

/// 値を埋め込む文言から、`lang` の言語のほうを作る。書き方の決まりは [`tr`] と同じである。
macro_rules! trf {
    ($lang:expr, $en:literal, $ja:literal $(, $arg:expr)* $(,)?) => {
        match $lang {
            $crate::theme::Lang::En => format!($en $(, $arg)*),
            $crate::theme::Lang::Ja => format!($ja $(, $arg)*),
        }
    };
}
pub(crate) use trf;

/// 進み具合に出す処理の名前（`start_op` の最初の引数）を、画面の言語に直す。
/// 表に無い名前は、ディレクトリのパスなどのため、変えずに返す。
pub(crate) fn tr_op_label(lang: Lang, label: &str) -> String {
    if lang == Lang::En {
        return label.to_string();
    }
    match label {
        "copying" => "コピー中",
        "moving" => "移動中",
        "uploading" => "アップロード中",
        "downloading" => "ダウンロード中",
        "hashing" => "チェックサム計算中",
        "elevating" => "管理者権限で実行中",
        "comparing" => "比較中",
        "comparing folders" => "ディレクトリを比較中",
        "extracting" => "展開中",
        "syncing" => "同期中",
        "deleting" => "削除中",
        "zipping" => "zip を作成中",
        "zip" => "zip を更新中",
        "tarring" => "tar を作成中",
        "tarring gz" => "tar.gz を作成中",
        "backup mode" => "管理者の権限で再試行中",
        other => return other.to_string(),
    }
    .to_string()
}

/// 表示しきれない件数を伝える「... 他 N 件」の行を作る。
pub(crate) fn tr_count(lang: Lang, more: usize) -> String {
    match lang {
        Lang::En => format!("  ... and {} more", more),
        Lang::Ja => format!("  ... 他 {} 件", more),
    }
}

/// キーに割り当てられる、一覧での操作である。`cian.set_keymap` で指定したキーが、いずれかの操作に結び付く。
/// 指定の無いキーは、既定の割り当てのまま動作する。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    CursorDown,
    CursorUp,
    CursorTop,
    CursorBottom,
    PageUp,
    PageDown,
    Parent,
    EnterDir,
    Quit,
    Search,
    SearchNext,
    SearchPrev,
    History,
    Shortcuts,
    Copy,
    Move,
    /// ファイルのクリップボードの中身を貼り付ける（Ctrl+V でも動作する）。
    Paste,
    /// 選択した項目を、切り取りとしてファイルのクリップボードに入れる（Ctrl+X でも動作する）。
    Cut,
    Delete,
    Rename,
    NewFile,
    NewDir,
    OpenOther,
    OpenOtherTab,
    /// アクティブなペインを、反対のペインと同じディレクトリへ移す。
    SyncFromOther,
    /// 反対のペインを、アクティブなペインと同じディレクトリへ移す。
    SyncToOther,
    OpenExternal,
    CopyPath,
    CopyFileRef,
    MarkDown,
    MarkUp,
    InvertMarks,
    /// 一覧ではすべてのファイルをマークし、ビューアでは本文をすべて選択する。
    MarkAll,
    Visual,
    Command,
    Filter,
    FindRecursive,
    GrepRecursive,
    Sort,
    JumpPath,
    View,
    Diff,
    Refresh,
    Menu,
    Ssh,
    NewTab,
    CloseTab,
    Manual,
    /// キーを無効にする。割り当てたキーは、既定の動作も含めて何もしなくなる。
    Nop,
}

/// Lua に書いた操作の名前を [`Action`] に変換する。知らない名前には None を返し、呼び出し元が設定の誤りとして報告する。
pub(crate) fn action_from_name(name: &str) -> Option<Action> {
    Some(match name {
        "cursor_down" => Action::CursorDown,
        "cursor_up" => Action::CursorUp,
        "cursor_top" => Action::CursorTop,
        "cursor_bottom" => Action::CursorBottom,
        "page_up" => Action::PageUp,
        "page_down" => Action::PageDown,
        "parent" => Action::Parent,
        "enter" => Action::EnterDir,
        "quit" => Action::Quit,
        "search" => Action::Search,
        "search_next" => Action::SearchNext,
        "search_prev" => Action::SearchPrev,
        "history" => Action::History,
        "shortcuts" => Action::Shortcuts,
        "copy" => Action::Copy,
        "move" => Action::Move,
        "paste" => Action::Paste,
        "cut" => Action::Cut,
        "delete" => Action::Delete,
        "rename" => Action::Rename,
        "new_file" => Action::NewFile,
        "new_dir" => Action::NewDir,
        "open_other" => Action::OpenOther,
        "open_other_tab" => Action::OpenOtherTab,
        "sync_from_other" => Action::SyncFromOther,
        "sync_to_other" => Action::SyncToOther,
        "open_external" => Action::OpenExternal,
        "copy_path" => Action::CopyPath,
        "copy_file_ref" => Action::CopyFileRef,
        "mark_down" => Action::MarkDown,
        "mark_up" => Action::MarkUp,
        "invert_marks" => Action::InvertMarks,
        "mark_all" | "select_all" => Action::MarkAll,
        "visual" => Action::Visual,
        "command" => Action::Command,
        "filter" => Action::Filter,
        "find_recursive" => Action::FindRecursive,
        "grep_recursive" => Action::GrepRecursive,
        "sort" => Action::Sort,
        "jump_path" => Action::JumpPath,
        "view" => Action::View,
        "diff" => Action::Diff,
        "refresh" => Action::Refresh,
        "menu" => Action::Menu,
        "ssh" => Action::Ssh,
        "new_tab" => Action::NewTab,
        "close_tab" => Action::CloseTab,
        "manual" => Action::Manual,
        "none" | "nop" | "unbind" => Action::Nop,
        _ => return None,
    })
}

/// `cian.set_keymap` のキーの書き方（`"x"`・`"alt+g"`・`"ctrl+f"`・`"shift+s"`）を、文字と修飾キーに分ける。
/// Shift は大文字に直す。大文字と一緒に Shift を伝えるかどうかが、端末によって異なるためである。
pub(crate) fn parse_key_spec(spec: &str) -> Option<(char, crossterm::event::KeyModifiers)> {
    use crossterm::event::KeyModifiers;
    let spec = spec.trim();
    let mut parts: Vec<&str> = spec.split('+').collect();
    let key = parts.pop()?;
    let mut c = key.chars().next()?;
    if key.chars().count() != 1 {
        return None;
    }
    let mut mods = KeyModifiers::NONE;
    for m in parts {
        match m.trim().to_lowercase().as_str() {
            "ctrl" | "control" | "c" => mods |= KeyModifiers::CONTROL,
            "alt" | "opt" | "option" | "meta" | "m" => mods |= KeyModifiers::ALT,
            "shift" | "s" => c = c.to_ascii_uppercase(),
            _ => return None,
        }
    }
    Some((c, mods))
}

/// 設定に書いた色を読む。`#rrggbb`・`r,g,b`・色の名前の3通りを受け付ける。
pub(crate) fn parse_color(s: &str) -> Option<Color> {
    let s = s.trim();
    if let Some(hex) = s.strip_prefix('#') {
        if hex.len() == 6 {
            let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
            let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
            let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
            return Some(Color::Rgb(r, g, b));
        }
        return None;
    }
    if s.contains(',') {
        let parts: Vec<&str> = s.split(',').map(|x| x.trim()).collect();
        if parts.len() == 3 {
            let r = parts[0].parse::<u8>().ok()?;
            let g = parts[1].parse::<u8>().ok()?;
            let b = parts[2].parse::<u8>().ok()?;
            return Some(Color::Rgb(r, g, b));
        }
        return None;
    }
    match s.to_lowercase().as_str() {
        "black" => Some(Color::Black),
        "red" => Some(Color::Red),
        "green" => Some(Color::Green),
        "yellow" => Some(Color::Yellow),
        "blue" => Some(Color::Blue),
        "magenta" => Some(Color::Magenta),
        "cyan" => Some(Color::Cyan),
        "white" => Some(Color::White),
        "gray" | "grey" => Some(Color::Gray),
        "darkgray" | "darkgrey" => Some(Color::DarkGray),
        "lightred" => Some(Color::LightRed),
        "lightgreen" => Some(Color::LightGreen),
        "lightyellow" => Some(Color::LightYellow),
        "lightblue" => Some(Color::LightBlue),
        "lightmagenta" => Some(Color::LightMagenta),
        "lightcyan" => Some(Color::LightCyan),
        _ => None,
    }
}

/// `cian.set_theme "<名前>"` で選べる配色を、名前から返す。知らない名前には None を返す。
pub(crate) fn theme_preset(name: &str) -> Option<ResolvedTheme> {
    Some(match name.trim().to_lowercase().replace([' ', '_'], "-").as_str() {
        "default" | "dark" => ResolvedTheme::DARK,
        "solarized-light" | "solarized" => ResolvedTheme::SOLARIZED_LIGHT,
        "solarized-dark" => ResolvedTheme::SOLARIZED_DARK,
        "dracula" => ResolvedTheme::DRACULA,
        "nord" => ResolvedTheme::NORD,
        "gruvbox-dark" | "gruvbox" => ResolvedTheme::GRUVBOX_DARK,
        "gruvbox-light" => ResolvedTheme::GRUVBOX_LIGHT,
        "tokyo-night" | "tokyonight" => ResolvedTheme::TOKYO_NIGHT,
        "catppuccin-mocha" | "catppuccin" | "mocha" => ResolvedTheme::CATPPUCCIN_MOCHA,
        "catppuccin-latte" | "latte" => ResolvedTheme::CATPPUCCIN_LATTE,
        "monokai" => ResolvedTheme::MONOKAI,
        "one-dark" | "onedark" => ResolvedTheme::ONE_DARK,
        "github-light" | "github" => ResolvedTheme::GITHUB_LIGHT,
        "monokai-pro" | "monokaipro" => ResolvedTheme::MONOKAI_PRO,
        "ayu-dark" | "ayu" => ResolvedTheme::AYU_DARK,
        "ayu-light" => ResolvedTheme::AYU_LIGHT,
        "bluloco-light" | "bluloco" => ResolvedTheme::BLULOCO_LIGHT,
        "bearded" | "bearded-theme" => ResolvedTheme::BEARDED,
        "finder" => ResolvedTheme::FINDER,
        _ => return None,
    })
}

/// `t` と同じ値を持つ配色の名前を返す。使っている配色の名前を、選択画面と状態行に出すために使う。
pub(crate) fn theme_name_of(t: &ResolvedTheme) -> Option<&'static str> {
    THEME_NAMES.iter().copied().find(|n| theme_preset(n).as_ref() == Some(t))
}

/// Lua の配色の設定から、描画に使う配色を作る。
/// 読めない色は既定の色のままにし、利用者に見せる誤りの文を2つ目の値で返す。
pub(crate) fn resolve_theme(t: &cian_lua::Theme, lang: Lang) -> (ResolvedTheme, Vec<String>) {
    let mut errors = Vec::new();
    // 名前で選んだ配色があれば土台にし、無ければ既定の暗い配色を土台にする。
    let mut c = match &t.preset {
        Some(name) => theme_preset(name).unwrap_or_else(|| {
            errors.push(trf!(
                lang,
                "theme.preset: unknown preset {:?} (try \"solarized-light\")",
                "theme.preset: {:?} という配色はありません（例: \"solarized-light\"）",
                name
            ));
            ResolvedTheme::default()
        }),
        None => ResolvedTheme::default(),
    };
    let mut apply = |spec: &Option<String>, slot: &mut Color, label: &str| {
        if let Some(s) = spec {
            match parse_color(s) {
                Some(col) => *slot = col,
                None => errors.push(trf!(lang, "theme.{}: invalid color {:?}", "theme.{}: 色を読み取れません: {:?}", label, s)),
            }
        }
    };
    apply(&t.accent, &mut c.accent, "accent");
    apply(&t.status_bg, &mut c.status_bg, "status_bg");
    apply(&t.selected_bg, &mut c.selected_bg, "selected_bg");
    apply(&t.visual_bg, &mut c.visual_bg, "visual_bg");
    apply(&t.mark_fg, &mut c.mark_fg, "mark_fg");
    (c, errors)
}

/// 配色・枠線・Nerd Font の設定を、プロセス全体の変数に入れる。描画を始める前に1回だけ呼ぶ。
/// 動作を止めない設定の誤りを返し、呼び出し元が画面に出す。
pub(crate) fn install(theme: &cian_lua::Theme, borders: Option<&str>, nerd: bool, lang: Lang) -> Vec<String> {
    let (resolved, errs) = resolve_theme(theme, lang);
    set_theme(resolved);
    let _ = BORDERS.set(resolve_border_type(borders));
    let _ = NERD.set(nerd);
    errs
}
