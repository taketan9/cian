//! ファイルの一覧のペインを描く（タブ・見出し・行・アイコン・スクロールバー）。

use super::*;

/// 履歴の矢印が見出しの先頭で使う桁数である。
const NAV_W: u16 = 4;

/// タブの見出しを作る。リモート・書庫・検索の一覧は、場所の種類が分かる印を付ける。
fn tab_label(i: usize, tab: &Pane, is_active: bool) -> String {
    if let Some((host, path)) = tab.remote_view() {
        return format!(" {} ⇅ {}:{} ", i + 1, host, path);
    }
    if let Some((arc, sub)) = tab.archive_view() {
        let name = arc.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        return format!(" {} ⊞ {}/{} ", i + 1, name, sub);
    }
    // 検索の一覧は、Esc で元のディレクトリへ戻れることも見出しに書く。
    if let Some(lbl) = tab.flat_label() {
        return format!(" {} ⌥ {}  ⏎Esc/⇦ ", i + 1, lbl);
    }
    let main = if is_active {
        tab.cwd.display().to_string()
    } else {
        tab.cwd
            .file_name()
            .and_then(|s| s.to_str())
            .map(|s| s.to_string())
            .unwrap_or_else(|| tab.cwd.display().to_string())
    };
    format!(" {} {} ", i + 1, main)
}

/// 見出しの幅は文字数ではなく表示の桁で測る。日本語は1字が2桁のためである。
fn label_width(s: &str) -> u16 {
    width(s) as u16
}

/// 表示中のタブから外側へ、幅に収まるタブを選ぶ。選んだタブの番号と、左右に隠れた数を返す。
fn visible_tabs(tabs: &PaneTabs, active: usize, used: u16, max_width: u16) -> (Vec<usize>, usize, usize) {
    let total = tabs.tabs.len();
    let mut shown: Vec<usize> = vec![active];
    let mut used = used;
    let sep_w: u16 = 1;
    let reserve: u16 = 5; // " +N " の分
    let (mut left, mut right) = (active, active);
    loop {
        let try_right = right + 1 < total;
        let try_left = left > 0;
        if !try_right && !try_left { break; }
        // 右を先に広げる。タブを開いた順に並べるためである。
        if try_right {
            let i = right + 1;
            let w = label_width(&tab_label(i, &tabs.tabs[i], false)) + sep_w;
            let need_reserve = if i + 1 < total || left > 0 { reserve } else { 0 };
            if used + w + need_reserve <= max_width {
                shown.push(i);
                used += w;
                right = i;
                continue;
            }
        }
        if try_left {
            let i = left - 1;
            let w = label_width(&tab_label(i, &tabs.tabs[i], false)) + sep_w;
            let need_reserve = if i > 0 || right + 1 < total { reserve } else { 0 };
            if used + w + need_reserve <= max_width {
                shown.insert(0, i);
                used += w;
                left = i;
                continue;
            }
        }
        break;
    }
    (shown, left, total.saturating_sub(right + 1))
}

/// 履歴の戻ると進むの矢印を作る。戻る先がある矢印だけを明るく描く。
fn nav_arrows<'a>(tabs: &PaneTabs, spans: &mut Vec<Span<'a>>) {
    let active = &tabs.tabs[tabs.active.min(tabs.tabs.len().saturating_sub(1))];
    let lit = accent_on_popup();
    let out = Style::default().fg(theme().dim);
    spans.push(Span::styled(
        "◀",
        if active.history.is_empty() { out } else { lit },
    ));
    spans.push(Span::raw(" "));
    spans.push(Span::styled(
        "▶",
        if active.forward.is_empty() { out } else { lit },
    ));
    spans.push(Span::raw(" "));
}

/// タブの見出しの文字の色を決める。表示中のタブは、フォーカスの有無で背景を変える。
fn tab_style(is_active: bool, focused: bool, focus_bg: Color) -> Style {
    if !is_active {
        return Style::default().fg(dim_text(surface())).add_modifier(Modifier::BOLD);
    }
    if focused {
        Style::default().fg(readable_on(focus_bg)).bg(focus_bg).add_modifier(Modifier::BOLD)
    } else {
        Style::default().fg(readable_on(theme().border)).bg(theme().border).add_modifier(Modifier::BOLD)
    }
}

/// タブの並びを組み立てる。表示中のタブはフルパス、ほかのタブはフォルダ名だけを出す。
/// `max_width` に入りきらないタブは `+N` にまとめ、表示中のタブが隠れないようにする。
pub(super) fn tabs_title<'a>(
    tabs: &'a PaneTabs,
    focused: bool,
    focus_bg: Color,
    max_width: u16,
    // 表示したタブごとに、タブの番号・見出しの先頭からの桁・幅を入れる。クリックした位置からタブを求めるためである。
    offsets: &mut Vec<(usize, u16, u16)>,
) -> (Line<'a>, String) {
    // 履歴の矢印の分だけ、タブに使える幅を減らす。
    let max_width = max_width.saturating_sub(NAV_W);
    let active = tabs.active.min(tabs.tabs.len().saturating_sub(1));
    // 長いパスは中央を省く。パスを見分けるのは末尾のためである。
    let active_label = truncate_middle(
        &tab_label(active, &tabs.tabs[active], true),
        max_width.saturating_sub(2) as usize,
    );
    let (shown, hidden_left, hidden_right) =
        visible_tabs(tabs, active, label_width(&active_label), max_width);

    let mut spans: Vec<Span<'a>> = Vec::new();
    // 各タブの画面上の位置を、先頭の空白の次から数える。
    let mut col: u16 = 1;
    spans.push(Span::raw(" "));
    nav_arrows(tabs, &mut spans);
    col += NAV_W;
    if hidden_left > 0 {
        let s = format!("+{} ", hidden_left);
        col += label_width(&s);
        spans.push(Span::styled(s, Style::default().fg(dim_text(surface()))));
    }
    for (pos, &i) in shown.iter().enumerate() {
        let is_active = i == active;
        let label = if is_active {
            active_label.clone()
        } else {
            tab_label(i, &tabs.tabs[i], is_active)
        };
        let w = label_width(&label);
        offsets.push((i, col, w));
        col += w;
        spans.push(Span::styled(label, tab_style(is_active, focused, focus_bg)));
        if pos + 1 < shown.len() {
            spans.push(Span::styled("│", Style::default().fg(theme().dim)));
            col += 1;
        }
    }
    if hidden_right > 0 {
        spans.push(Span::styled(
            format!(" +{}", hidden_right),
            Style::default().fg(dim_text(surface())),
        ));
    }
    spans.push(Span::raw(" "));
    (Line::from(spans), active_label)
}

/// ファイルの名前と拡張子から、Nerd Font のアイコンを選ぶ。
pub(crate) fn icon_for(entry: &cian_core::Entry) -> &'static str {
    // Nerd Font を使わない設定では、文字化けを避けるためアイコンを出さない。フォルダは色で見分けられる。
    if !crate::theme::nerd_fonts() {
        return "";
    }
    // 親へ上がる `..` の行は、フォルダと見分けられるように上向きの矢印にする。
    if entry.is_parent {
        return "\u{f062}"; // arrow-up
    }
    if entry.is_dir {
        return match entry.name.as_str() {
            ".git" => "\u{e702}",
            ".github" => "\u{f408}",
            "node_modules" => "\u{e5fa}",
            "src" => "\u{f121}",
            "tests" | "test" => "\u{f0c3}",
            "docs" | "doc" => "\u{f02d}",
            "target" | "build" | "dist" | "out" => "\u{f1c6}",
            ".vscode" | ".idea" => "\u{e7c5}",
            _ => "\u{f07b}",
        };
    }
    let lower = entry.name.to_lowercase();
    match lower.as_str() {
        "cargo.toml" | "cargo.lock" => return "\u{e7a8}",
        "dockerfile" | ".dockerignore" => return "\u{f308}",
        "makefile" => return "\u{e779}",
        "readme.md" | "readme" => return "\u{f48a}",
        "license" | "license.md" => return "\u{f02d}",
        ".gitignore" | ".gitattributes" | ".gitmodules" => return "\u{f1d3}",
        ".env" | ".env.local" => return "\u{f462}",
        "package.json" | "package-lock.json" | "yarn.lock" => return "\u{e60b}",
        _ => {}
    }
    // 書庫のアイコンは、cian が開ける形式だけに付ける。判定は `cian-core` の `is_archive()` に任せる。
    // 拡張子の一覧を別に持つと、開けない `.7z` に書庫のアイコンが付き、開けると誤解される。
    if cian_core::archive::is_archive(std::path::Path::new(&entry.name)) {
        return "\u{f1c6}";
    }
    let ext = std::path::Path::new(&entry.name)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_lowercase();
    match ext.as_str() {
        "rs" => "\u{e7a8}",
        "py" => "\u{e73c}",
        "js" | "mjs" | "cjs" => "\u{f2ee}",
        "ts" | "tsx" | "jsx" => "\u{e628}",
        "go" => "\u{e627}",
        "c" | "h" => "\u{e61e}",
        "cpp" | "cc" | "cxx" | "hpp" => "\u{e61d}",
        "java" => "\u{e738}",
        "rb" => "\u{e21e}",
        "php" => "\u{e608}",
        "lua" => "\u{e620}",
        "swift" => "\u{e755}",
        "kt" | "kts" => "\u{e634}",
        "md" | "markdown" => "\u{f48a}",
        "json" | "jsonc" => "\u{e60b}",
        "yaml" | "yml" => "\u{f481}",
        "toml" | "ini" | "conf" | "cfg" => "\u{f013}",
        "xml" => "\u{f72d}",
        "html" | "htm" => "\u{f13b}",
        "css" | "scss" | "sass" | "less" => "\u{f13c}",
        "vue" => "\u{fd42}",
        "svelte" => "\u{e697}",
        "sh" | "bash" | "zsh" | "fish" => "\u{f489}",
        "png" | "jpg" | "jpeg" | "gif" | "bmp" | "svg" | "webp" | "ico" | "tif" | "tiff" => "\u{f1c5}",
        "mp3" | "wav" | "flac" | "ogg" | "m4a" | "aac" => "\u{f001}",
        "mp4" | "mov" | "mkv" | "avi" | "webm" | "wmv" => "\u{f03d}",
        "pdf" => "\u{f1c1}",
        "txt" | "log" => "\u{f0f6}",
        "exe" | "dll" | "so" | "dylib" => "\u{f013}",
        _ => "\u{f15c}",
    }
}

/// 一覧の色分けに使う、ファイルの大まかな種類である。
/// 拡張子ごとに色を変えると見分けにくくなるため、コード・書庫・画像などの単位でまとめる。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FileKind {
    Directory,
    Code,
    Config,
    Document,
    Image,
    Media,
    Archive,
    Executable,
    /// ドットファイルなど、探す対象になることの少ないものである。
    Muted,
    Plain,
}

impl FileKind {
    pub(super) fn color(self) -> Color {
        // 色は配色から取る。固定の色にすると、明るい配色に切り替えたときに読めなくなるためである。
        let p = theme().file;
        match self {
            FileKind::Directory => p.directory,
            FileKind::Code => p.code,
            FileKind::Config => p.config,
            FileKind::Document => p.document,
            FileKind::Image => p.image,
            FileKind::Media => p.media,
            FileKind::Archive => p.archive,
            FileKind::Executable => p.executable,
            FileKind::Muted => p.muted,
            FileKind::Plain => p.plain,
        }
    }

    pub(super) fn bold(self) -> bool {
        matches!(self, FileKind::Directory | FileKind::Executable)
    }
}

/// 色分けのための種類を決める。[`icon_for`] と同じ分け方にして、アイコンと色をそろえる。
pub(crate) fn kind_for(entry: &cian_core::Entry) -> FileKind {
    if entry.is_dir {
        return FileKind::Directory;
    }
    // ドットファイルは探す対象になることが少ないため、目立たない色にする。
    if entry.name.starts_with('.') {
        return FileKind::Muted;
    }
    // 書庫の判定は `icon_for` と同じ関数を使い、アイコンと色をそろえる。
    if cian_core::archive::is_archive(std::path::Path::new(&entry.name)) {
        return FileKind::Archive;
    }
    let ext = std::path::Path::new(&entry.name)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_lowercase();
    match ext.as_str() {
        "rs" | "py" | "js" | "mjs" | "cjs" | "ts" | "tsx" | "jsx" | "go" | "c" | "h" | "cpp"
        | "cc" | "cxx" | "hpp" | "java" | "rb" | "php" | "lua" | "swift" | "kt" | "kts"
        | "vue" | "svelte" | "html" | "htm" | "css" | "scss" | "sass" | "less" => FileKind::Code,
        "toml" | "ini" | "conf" | "cfg" | "yaml" | "yml" | "json" | "jsonc" | "xml" | "env" => {
            FileKind::Config
        }
        "md" | "markdown" | "txt" | "log" | "pdf" | "doc" | "docx" | "xls" | "xlsx" | "ppt"
        | "pptx" | "rtf" | "csv" | "tsv" => FileKind::Document,
        "png" | "jpg" | "jpeg" | "gif" | "bmp" | "svg" | "webp" | "ico" | "tif" | "tiff" => {
            FileKind::Image
        }
        "mp3" | "wav" | "flac" | "ogg" | "m4a" | "aac" | "mp4" | "mov" | "mkv" | "avi" | "webm"
        | "wmv" => FileKind::Media,
        "exe" | "msi" | "bat" | "cmd" | "ps1" | "sh" | "bash" | "zsh" | "fish" | "app"
        | "dll" | "so" | "dylib" => FileKind::Executable,
        _ => FileKind::Plain,
    }
}

pub(super) fn shell_tabs_title<'a>(
    tabs: &'a ShellPane,
    focused: bool,
    offsets: &mut Vec<(usize, u16, u16)>,
) -> Line<'a> {
    let mut spans: Vec<Span<'a>> = Vec::new();
    let mut col: u16 = 1; // 先頭の空白の分である
    spans.push(Span::raw(" "));
    for i in 0..tabs.count().max(1) {
        // 名前を付けたタブは名前を出す。番号だけでは、開くまで中身が分からないためである。
        let label = match tabs.tab_name(i) {
            Some(n) if !n.is_empty() => format!(" {n} "),
            _ => format!(" shell {} ", i + 1),
        };
        let style = if i == tabs.active {
            if focused {
                Style::default().fg(readable_on(theme().accent)).bg(theme().accent).add_modifier(Modifier::BOLD)
            } else {
                Style::default()
                    .fg(readable_on(theme().selected_bg))
                    .bg(theme().selected_bg)
            }
        } else {
            // 文字色は背景の色との差から決める。`Color::Gray` は端末の配色によっては背景と同じ色になり、タブの名前が見えなくなる。
            Style::default().fg(muted_on(surface()))
        };
        // 幅は字数ではなく桁で測る。`offsets` がクリックの範囲になるためである。
        // 字数で測ると日本語の名前で範囲が短くなり、タブの右半分のクリックで隣のタブが開く。
        let w = width(&label) as u16;
        offsets.push((i, col, w));
        col += w;
        spans.push(Span::styled(label, style));
        if i + 1 < tabs.count() {
            spans.push(Span::styled("│", Style::default().fg(theme().border)));
            col += 1;
        }
    }
    spans.push(Span::raw(" "));
    Line::from(spans)
}

/// ペインの枠の色を決める。操作の直後は光らせ、リモートのペインは常に赤い枠にする。
fn pane_border_style(th: &ResolvedTheme, focused: bool, focus_bg: Color, flash: f32, remote: bool) -> Style {
    let mut border_style = if focused {
        Style::default().fg(focus_bg).add_modifier(Modifier::BOLD)
    } else {
        Style::default().fg(th.border)
    };
    if flash > 0.0 {
        border_style = Style::default().fg(fade(th.accent, flash)).add_modifier(Modifier::BOLD);
    }
    if remote {
        border_style = Style::default().fg(CRMAINE).add_modifier(Modifier::BOLD);
    }
    border_style
}

/// ファイルの一覧の列の幅である。狭いペインでは日時とサイズの列から順に省く。
struct PaneCols {
    git_w: u16,
    cloud_w: u16,
    show_size: bool,
    show_time: bool,
    name_w: usize,
}

impl PaneCols {
    fn of(area: Rect, git: bool, cloud: bool) -> Self {
        let inner_w = area.width.saturating_sub(2);
        let show_time = inner_w >= 52;
        let show_size = inner_w >= 34;
        // git の印の列と ☁ の列は、必要なペインにだけ置く。
        let git_w: u16 = if git { 2 } else { 0 };
        let cloud_w: u16 = if cloud { 2 } else { 0 };
        let meta_w = if show_time { SIZE_COL_W + TIME_COL_W + 2 } else if show_size { SIZE_COL_W + 1 } else { 0 };
        // マークの2桁・アイコン・空白2桁を引いた残りが名前の幅である。
        let name_w = inner_w.saturating_sub(meta_w + 5 + git_w + cloud_w) as usize;
        PaneCols { git_w, cloud_w, show_size, show_time, name_w }
    }
}

/// 一覧の行を塗るときに、行ごとに変わらない値をまとめる。
struct RowPaint<'a> {
    th: &'a ResolvedTheme,
    page_bg: Color,
    sel_bg: Color,
    selected_style: Style,
    mark_style: Style,
    cols: &'a PaneCols,
    git: Option<&'a cian_core::git::RepoStatus>,
}

impl RowPaint<'_> {
    /// 一覧の1行を、バッファへ直接書き込む。Widget を作らないのは、1フレームの大半を割り当てが占めるためである。
    fn paint(&self, buf: &mut ratatui::buffer::Buffer, row: Rect, e: &cian_core::Entry, selected_row: bool, marked: bool, in_visual: bool) {
        let (th, cols, y) = (self.th, self.cols, row.y);
        if selected_row {
            buf.set_style(row, self.selected_style);
        } else if in_visual {
            buf.set_style(row, Style::default().bg(th.visual_bg));
        }
        let kind = kind_for(e);
        // 種類の色は、行の背景に合わせて読める濃さに直す。
        let on = if selected_row { self.sel_bg } else { self.page_bg };
        let kind_color = text_tone(kind.color(), on);
        let mut name_style = Style::default().fg(kind_color);
        if kind.bold() {
            name_style = name_style.add_modifier(Modifier::BOLD);
        }
        let icon_style = Style::default().fg(kind_color);
        let end_x = row.right();
        let mut x = row.x;
        if self.git.is_some() {
            let (badge, color) = self.git
                .and_then(|g| g.mark_for(&e.path))
                .map(|m| (m.badge(), git_mark_color(m)))
                .unwrap_or(("", Color::Reset));
            put(buf, x, y, end_x, git_badge_cell(badge), Style::default().fg(color).add_modifier(Modifier::BOLD));
            x = (x + cols.git_w).min(end_x);
        }
        if cols.cloud_w > 0 {
            // ダウンロードしていないファイルに ☁ を付け、ほかは空白で桁を揃える。
            put(buf, x, y, end_x, if e.cloud { cloud_mark() } else { "  " }, Style::default().fg(Color::Rgb(130, 175, 210)));
            x = (x + cols.cloud_w).min(end_x);
        }
        put(buf, x, y, end_x, if marked { "● " } else { "  " }, self.mark_style);
        x = (x + 2).min(end_x);
        put(buf, x, y, end_x, icon_for(e), icon_style);
        x = (x + 3).min(end_x);
        // 名前の列は幅ごと進める。行の背景は塗ってあるため、短い名前の後ろを空白で埋めない。
        let name_end = (x + cols.name_w as u16).min(end_x);
        put(buf, x, y, name_end, truncate_to(&e.name, cols.name_w).as_ref(), name_style);
        x = name_end;
        let meta_style = Style::default().fg(dim_text(on));
        paint_row_meta(buf, e, x, y, end_x, cols, meta_style);
    }
}

impl RowPaint<'_> {
    /// 一覧の `range` の行を、`list_area` の上から順に塗る。
    fn paint_rows(&self, buf: &mut ratatui::buffer::Buffer, list_area: Rect, pane: &Pane, range: std::ops::Range<usize>, visual_range: Option<(usize, usize)>) {
        let start = range.start;
        for (vi, e) in pane.entries[range].iter().enumerate() {
            let y = list_area.y + vi as u16;
            if y >= list_area.bottom() {
                break;
            }
            let i = start + vi;
            let in_visual = visual_range.map(|(a, b)| i >= a && i <= b).unwrap_or(false);
            let row = Rect::new(list_area.x, y, list_area.width, 1);
            self.paint(buf, row, e, i == pane.cursor, pane.is_marked(i), in_visual);
        }
    }
}

/// 一覧の文字の色を決める。フォーカスの無いペインは薄く描く。
fn pane_list_style(focused: bool, bg: Option<Color>) -> Style {
    let mut list_style = if focused {
        Style::default()
    } else {
        Style::default().add_modifier(Modifier::DIM)
    };
    if let Some(c) = bg {
        list_style = list_style.bg(c);
    }
    list_style
}

/// git の印を、2桁に揃えた文字列にする。印は1字か空である。
fn git_badge_cell(badge: &str) -> &'static str {
    match badge {
        "" => "  ",
        "M" => "M ",
        "A" => "A ",
        "D" => "D ",
        "R" => "R ",
        "?" => "? ",
        "!" => "! ",
        _ => "* ",
    }
}

/// サイズの列を右寄せで、日時の列をサイズの列の右に書く。日時の文字列は `format_time_cached` が使い回す。
fn paint_row_meta(buf: &mut ratatui::buffer::Buffer, e: &cian_core::Entry, mut x: u16, y: u16, end_x: u16, cols: &PaneCols, meta_style: Style) {
    if cols.show_size {
        // フォルダにはサイズが無いため横線を1本出し、`..` の行には何も書かない。
        let s: std::borrow::Cow<str> = if e.is_parent {
            std::borrow::Cow::Borrowed("")
        } else if e.is_dir {
            std::borrow::Cow::Borrowed("—")
        } else {
            std::borrow::Cow::Owned(cian_core::human_size(e.len))
        };
        let w = crate::util::width(&s) as u16;
        let col = SIZE_COL_W;
        let at = x + 1 + col.saturating_sub(w);
        put(buf, at, y, (x + 1 + col).min(end_x), &s, meta_style);
        x = (x + 1 + col).min(end_x);
    }
    if cols.show_time {
        let t: std::borrow::Cow<str> = if e.is_parent {
            std::borrow::Cow::Borrowed("")
        } else {
            e.modified
                .map(|m| std::borrow::Cow::Owned(cian_core::format_time_cached(m)))
                .unwrap_or(std::borrow::Cow::Borrowed("-"))
        };
        put(buf, x + 1, y, end_x, &t, meta_style);
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn draw_file_pane(
    f: &mut Frame,
    area: Rect,
    tabs: &mut PaneTabs,
    tracks: &mut Vec<crate::ScrollTrack>,
    focused: bool,
    visual_anchor: Option<usize>,
    mode: Mode,
    bg: Option<Color>,
    flash: f32,
    pane_id: FocusedPane,
    tab_rects: &mut Vec<(FocusedPane, usize, Rect)>,
    git: Option<&cian_core::git::RepoStatus>,
    lang: Lang,
    sort_rects: &mut Vec<(FocusedPane, cian_core::SortKey, Rect)>,
    crumb_rects: &mut Vec<(FocusedPane, usize, Rect)>,
    nav_rects: &mut Vec<(FocusedPane, bool, Rect)>,
) {
    // 配色を1回だけ読む。`theme()` はロックを取るため、行ごとに呼ぶと遅くなる。
    let th = theme();
    let focus_bg = focus_badge_color(mode);
    let bg = bg.or(th.base_bg);
    let border_style = pane_border_style(&th, focused, focus_bg, flash, tabs.active_ref().is_remote());
    // 表示する範囲を描く前に決めて書き戻す。マウスは `scroll` からクリックした行を求めるためである。
    let list_h = area.height.saturating_sub(3) as usize;
    {
        let p = tabs.active_mut();
        p.scroll = clamp_list_scroll(p.scroll, p.cursor, list_h, p.entries.len());
    }
    let max_title_w = area.width.saturating_sub(2);
    let mut offsets = Vec::new();
    let (title, active_title) = tabs_title(tabs, focused, focus_bg, max_title_w, &mut offsets);
    // 履歴の矢印は、見出しの1桁目と3桁目にある。
    nav_rects.push((pane_id, false, Rect::new(area.x + 2, area.y, 1, 1)));
    nav_rects.push((pane_id, true, Rect::new(area.x + 4, area.y, 1, 1)));
    // 見出しは上の枠線の、角から1桁内側に描く。
    for (i, off, w) in &offsets {
        tab_rects.push((pane_id, *i, Rect::new(area.x + 1 + off, area.y, *w, 1)));
    }
    let mut block = Block::default()
        .borders(Borders::ALL)
        .border_type(border_type())
        .border_style(border_style)
        .title(title);
    if let Some(c) = bg {
        block = block.style(Style::default().bg(c));
    }

    let pane = tabs.active_ref();
    let visual_range = visual_anchor.map(|a| {
        if a <= pane.cursor { (a, pane.cursor) } else { (pane.cursor, a) }
    });
    let cols = PaneCols::of(area, git.is_some(), pane.has_cloud());
    // 画面に見える行だけを描く。数千件のディレクトリでも、1フレームの手間を見える行の数に抑えるためである。
    let start = pane.scroll;
    let end = start.saturating_add(list_h).min(pane.entries.len());
    let list_style = pane_list_style(focused, bg);
    // 枠・列の見出し・一覧を分けて描く。列の見出しは枠の内側の1行目に置く。
    f.render_widget(block, area);
    let inner = area.inner(Margin { vertical: 1, horizontal: 1 });
    if inner.height > 0 {
        let header = Rect::new(inner.x, inner.y, inner.width, 1);
        draw_pane_header(
            f, header, pane, cols.git_w, cols.cloud_w, cols.name_w, cols.show_size, cols.show_time, list_style, pane_id,
            lang, sort_rects,
        );
    }
    let list_area =
        Rect::new(inner.x, inner.y + 1, inner.width, inner.height.saturating_sub(1));
    let page_bg = bg.unwrap_or(th.popup_bg);
    // 選択した行は、配色の `selected_bg` を背景に合わせて読める色に直して塗る。
    let sel_bg = selection_on(page_bg, th.selected_bg);
    let paint = RowPaint {
        th: &th,
        page_bg,
        sel_bg,
        selected_style: Style::default().bg(sel_bg).add_modifier(Modifier::BOLD),
        mark_style: Style::default().fg(th.mark_fg).add_modifier(Modifier::BOLD),
        cols: &cols,
        git,
    };
    let buf = f.buffer_mut();
    // 最後のファイルより下の行も、ペインの背景で塗る。
    buf.set_style(list_area, list_style);
    paint.paint_rows(buf, list_area, pane, start..end, visual_range);

    // スクロールバーは、ペインの右の枠線に重ねて描く。
    draw_list_scrollbar(f, area, pane.entries.len(), pane.cursor, pane.scroll, focused, border_style, pane_id, tracks);

    // 表示中のタブのパスの区切りごとに、クリックで移れる範囲を記録する。
    if let Some((ix, tab_col, _)) =
        offsets.iter().copied().find(|(i, _, _)| *i == tabs.active)
    {
        push_breadcrumb_rects(&active_title, ix, area, tab_col + 1, pane, pane_id, crumb_rects);
    }
}

/// `(x, y)` から字を書き、`end_x` で切る。ASCII だけの字は1字が1桁のため、書記素を調べずに速く書く。
/// 制御文字は空白にして書く。ファイル名の `\t` をそのまま端末に送ると、カーソルが動いて表示が崩れるためである。
pub(super) fn put(buf: &mut ratatui::buffer::Buffer, x: u16, y: u16, end_x: u16, text: &str, style: Style) -> u16 {
    if x >= end_x || text.is_empty() {
        return x;
    }
    if text.is_ascii() {
        let mut x = x;
        for &b in text.as_bytes() {
            if x >= end_x {
                break;
            }
            let c = if (0x20..0x7f).contains(&b) { b as char } else { ' ' };
            let cell = &mut buf[(x, y)];
            cell.set_char(c);
            cell.set_style(style);
            x += 1;
        }
        return x;
    }
    buf.set_stringn(x, y, text, (end_x - x) as usize, style).0
}

/// [`crate::util::truncate`] と同じ結果を返す。切らずに収まる場合は、文字列をコピーしない。
pub(super) fn truncate_to(s: &str, w: usize) -> std::borrow::Cow<'_, str> {
    if crate::util::width(s) <= w {
        std::borrow::Cow::Borrowed(s)
    } else {
        std::borrow::Cow::Owned(crate::util::truncate(s, w))
    }
}

/// `Name`・`Size`・`Date` の見出しの行を描き、並べ替えに使っている列に向きの矢印を付ける。
/// 見出しの範囲を `sort_rects` に入れ、クリックで並べ替えられるようにする。向きの反転は `apply_sort_key` が行う。
#[allow(clippy::too_many_arguments)]
pub(super) fn draw_pane_header(
    f: &mut Frame,
    header: Rect,
    pane: &Pane,
    git_w: u16,
    cloud_w: u16,
    name_w: usize,
    show_size: bool,
    show_time: bool,
    base: Style,
    pane_id: FocusedPane,
    lang: Lang,
    sort_rects: &mut Vec<(FocusedPane, cian_core::SortKey, Rect)>,
) {
    use cian_core::SortKey;
    let style = base.fg(dim_text(surface()));
    let label = |key: SortKey| -> String {
        let name = if key == SortKey::Extension { "" } else { sort_label(key, lang) };
        if pane.sort.key == key {
            format!("{} {}", name, if pane.sort.reverse { "▼" } else { "▲" })
        } else {
            name.to_string()
        }
    };
    // 一覧の行と同じ順で、git の印・マーク・アイコンの桁を空ける。アイコンの桁は Nerd Font を使う場合だけある。
    let prefix = 4 + usize::from(nerd_fonts()) + git_w as usize + cloud_w as usize;
    let name_lbl = label(SortKey::Name);
    let size_lbl = label(SortKey::Size);
    let time_lbl = label(SortKey::Modified);
    let mut text = format!("{}{}", " ".repeat(prefix), pad_to(&name_lbl, name_w));
    if show_size {
        text.push_str(&pad_left(&size_lbl, SIZE_COL_W as usize + 1));
    }
    if show_time {
        text.push_str(&format!(" {}", time_lbl));
    }
    f.render_widget(Paragraph::new(text).style(style), header);

    // クリックの範囲を、字を並べた位置と同じ計算で求める。
    let x = header.x + prefix as u16;
    sort_rects.push((pane_id, SortKey::Name, Rect::new(x, header.y, width(&name_lbl) as u16, 1)));
    if show_size {
        let sx = header.x + (prefix + name_w) as u16;
        sort_rects.push((pane_id, SortKey::Size, Rect::new(sx, header.y, SIZE_COL_W + 1, 1)));
    }
    if show_time {
        let tx = header.x + (prefix + name_w + SIZE_COL_W as usize + 2) as u16;
        sort_rects.push((
            pane_id,
            SortKey::Modified,
            Rect::new(tx, header.y, width(&time_lbl) as u16, 1),
        ));
    }
}

/// 表示中のタブのパスの各段を、クリックの範囲にする。段は末尾から数える。
/// 長いパスは中央を省いて表示され、末尾の側だけが元の字と一致するためである。`…` を含む段は範囲にしない。
pub(super) fn push_breadcrumb_rects(
    label: &str,
    active_ix: usize,
    area: Rect,
    tab_col: u16,
    pane: &Pane,
    pane_id: FocusedPane,
    crumb_rects: &mut Vec<(FocusedPane, usize, Rect)>,
) {
    // パスを辿れるのは、普通のフォルダの一覧だけである。
    if pane.remote_view().is_some() || pane.flat_label().is_some() || pane.archive_view().is_some() {
        return;
    }
    // 先頭のタブ番号はタブのクリックに使うため、番号の後ろからをパスとして読む。
    let prefix = format!(" {} ", active_ix + 1);
    let Some(path_part) = label.strip_prefix(&prefix) else { return };
    let mut col = width(&prefix); // 見出しの先頭からの桁数
    let mut seg_start = col;
    let mut segs: Vec<(usize, usize, bool)> = Vec::new(); // 始まりの桁・終わりの桁・`…` を含まないか
    let mut clean = true; // 今の段に `…` が無ければ true
    for ch in path_part.chars() {
        let w = width(&ch.to_string());
        if ch == '/' || ch == '\\' {
            if col > seg_start {
                segs.push((seg_start, col, clean));
            }
            clean = true;
            seg_start = col + w;
        } else if ch == '…' {
            clean = false;
        }
        col += w;
    }
    if col > seg_start {
        segs.push((seg_start, col, clean));
    }
    // 見出しの末尾の空白は最後の段に含まれるが、クリックの結果は変わらない。
    let n = segs.len();
    for (i, (s, e, clean)) in segs.into_iter().enumerate() {
        if !clean {
            continue;
        }
        // 末尾の段は表示中のフォルダのため 0 とし、親へ1段上がるごとに 1 を足す。
        let strip = n - 1 - i;
        let x = area.x + tab_col + s as u16;
        crumb_rects.push((pane_id, strip, Rect::new(x, area.y, (e - s) as u16, 1)));
    }
}

/// git の状態の印の色を返す。
pub(super) fn git_mark_color(m: cian_core::git::GitMark) -> Color {
    use cian_core::git::GitMark::*;
    match m {
        Staged => Color::Rgb(130, 225, 150),   // green
        Modified => Color::Rgb(240, 210, 120),  // yellow
        Untracked => Color::Rgb(130, 170, 210), // blue-grey
        Conflict => Color::Rgb(255, 130, 135),  // red
        DirDirty => Color::Rgb(180, 165, 110),  // muted yellow
    }
}

/// 左右のペインで列の位置をそろえるため、幅を固定する。
pub(super) const SIZE_COL_W: u16 = 5;

pub(super) const TIME_COL_W: u16 = 16;

/// 一覧の表示を始める行を返す。`cursor` が画面に入るまで、`scroll` を必要な分だけ動かす。
pub(crate) fn clamp_list_scroll(
    scroll: usize,
    cursor: usize,
    list_h: usize,
    total: usize,
) -> usize {
    if list_h == 0 {
        return cursor;
    }
    let max = total.saturating_sub(list_h);
    let mut s = scroll.min(max);
    if cursor < s {
        s = cursor;
    } else if cursor >= s + list_h {
        s = cursor + 1 - list_h;
    }
    s.min(max)
}

#[allow(clippy::too_many_arguments)]
pub(super) fn draw_list_scrollbar(
    f: &mut Frame,
    area: Rect,
    total: usize,
    cursor: usize,
    scroll: usize,
    focused: bool,
    border: Style,
    pane_id: FocusedPane,
    tracks: &mut Vec<crate::ScrollTrack>,
) {
    // 上の枠線と見出しの行があるため、2行下から始める。
    let view_h = area.height.saturating_sub(3);
    if view_h == 0 || total <= view_h as usize {
        return;
    }
    // スクロールバーはペインの枠線に重ねて描くため、幅は1桁である。
    let thick: u16 = 1;
    let track = Rect::new(area.x + area.width.saturating_sub(thick), area.y + 2, thick, view_h);
    tracks.push(crate::ScrollTrack {
        rect: track,
        what: crate::ScrollWhat::Pane(pane_id),
        total,
        shown: view_h as usize,
    });
    // 動く範囲は、全体の行数から画面に入る行数を引いたものである。
    // 全体の行数を渡すと、末尾まで動かしてもバーが下端に届かない。
    let max = total.saturating_sub(view_h as usize);
    let at = clamp_list_scroll(scroll, cursor, view_h as usize, total);
    // 枠線に重ねて描くため、バーの無い部分も枠線と同じ字と色にする。別の色にすると、右の枠線だけ途切れて見える。
    let (thumb_symbol, thumb, track_symbol, track_style) = if focused {
        ("│", border.add_modifier(Modifier::REVERSED), "│", border)
    } else {
        ("│", Style::default().fg(Color::Rgb(120, 120, 145)), "│", border)
    };
    // ratatui のスクロールバーは1桁の幅のため、`thick` の桁数だけ並べて描く。
    for i in 0..thick {
        let mut state = ScrollbarState::new(max).position(at);
        f.render_stateful_widget(
            Scrollbar::new(ScrollbarOrientation::VerticalRight)
                .thumb_symbol(thumb_symbol)
                .thumb_style(thumb)
                .track_symbol(Some(track_symbol))
                .track_style(track_style)
                .begin_symbol(None)
                .end_symbol(None),
            Rect::new(track.x + i, track.y, 1, track.height),
            &mut state,
        );
    }
}
