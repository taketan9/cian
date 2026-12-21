use std::collections::HashMap;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::Result;
use cian_core::ops::{self, Conflict, DeleteMode, OpReport};
use cian_core::{Pane, Sort, SortKey};
use cian_lua::Config;
use cian_pty::PtySession;
use crossterm::event::{
    self, DisableBracketedPaste, DisableMouseCapture, EnableBracketedPaste, EnableMouseCapture,
    Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, KeyboardEnhancementFlags, MouseButton,
    MouseEvent, MouseEventKind, PopKeyboardEnhancementFlags, PushKeyboardEnhancementFlags,
};
use crossterm::execute;
use crossterm::terminal::{SetTitle, 
    disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen,
};
use ratatui::backend::{Backend, CrosstermBackend};
use ratatui::layout::{Direction, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::{Frame, Terminal};
use serde::{Deserialize, Serialize};

mod panes;
mod theme;
use theme::*;

mod util;
use cian_lua::glob_match;
use util::{
    back_one_char, centered_rect, fit, hit_rect, order_pos, pad_left, pad_to, truncate, truncate_middle,
    union_rect,
    viewer_charwise, viewer_find, viewer_match_bracket, viewer_paragraph, vlen, width, wrap_str,
};

mod ai;
mod arcview;
mod drop;
mod font;
mod ime;
mod preview;
mod markdown;
mod viewer;
mod vim;
mod ssh;
mod gitui;
mod commands;
mod actions;
mod count;
mod du;
mod palette;
mod toggles;
mod edit;
mod macro_run;
mod session;

/// Re-exported so a front end speaks the *same* crossterm cian was built
/// against. Two copies of it in one binary would be two unrelated `KeyCode`
/// types that happen to share a name.
pub use crossterm;
/// Likewise: the `Frame` handed to [`Session::draw`] must be ratatui's own.
pub use ratatui;
mod mouse;
mod menu;
mod keys;
mod render;

mod menu_item;
mod keyinput;
mod textedit;
mod paths;
mod manual;
mod startup;
mod event_loop;

mod app_new;
mod focus;
mod session_log;
mod background;
use menu_item::*;
use keyinput::*;
use textedit::*;
use paths::*;
use manual::*;
use startup::*;
pub use startup::{run, usage_text, version_text, StartupMacro};
pub use manual::manual_text;
use event_loop::*;
use render::{draw, icon_for};
// Exercised only by the test module.
#[cfg(test)]
use render::{key_hints, tint_default_cells};

mod ai_parse;
use ai_parse::{
    clean_ai_command, clean_ai_commit_message, truncate_diff_for_ai, truncate_text_for_ai,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FocusedPane {
    Left,
    Right,
    Shell,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Normal,
    Visual,
    Search,
    Command,
    /// Incremental filter: the listing narrows as the user types.
    Filter,
    Shell,
}

pub struct PaneTabs {
    pub tabs: Vec<Pane>,
    pub active: usize,
}

/// How the panes inside one shell tab are arranged.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SplitDir {
    /// Panes side by side (vertical dividers).
    LeftRight,
    /// Panes stacked (horizontal dividers).
    TopBottom,
}

/// A node in a shell tab's split tree: a leaf PTY pane, or a binary split of
/// two child nodes (referenced by slab index).
enum Node {
    /// A live pane. `bg` tints only this pane, so split panes can be told
    /// apart at a glance — the whole point of colouring them.
    Leaf { session: PtySession, bg: Option<Color> },
    /// `ratio` is the percentage of the split's area given to `first`; it is
    /// what dragging the border between the two children adjusts.
    Split { dir: SplitDir, first: usize, second: usize, ratio: u16 },
}

/// One shell tab: a binary tree of PTY panes supporting nested splits. Nodes
/// live in a slab indexed by `usize`; `None` slots are free for reuse.
struct ShellTab {
    nodes: Vec<Option<Node>>,
    root: usize,
    /// Index of the active leaf node.
    active: usize,
    /// What this tab is *for*, when it has been said. Empty means the strip
    /// shows its number.
    ///
    /// Four tabs called `shell 1`..`shell 4` are four tabs you have to open
    /// to tell apart, and the reason for the second one is always that the
    /// first is busy with something in particular. `Aserver` answers that at
    /// a glance; `shell 2` never can.
    name: String,
}

/// The bottom shell panel: a set of tabs, each holding one or more split panes.
///
/// The first tab is spawned lazily on first focus.
pub struct ShellPane {
    tabs: Vec<ShellTab>,
    active: usize,
    /// Toggle (Shift+F12): show only the active split pane, filling the panel.
    zoom_pane: bool,
    /// Inner size of the whole shell panel, refreshed each frame; used as the
    /// initial size for newly-spawned panes before the next layout pass.
    rows: u16,
    cols: u16,
    shell_cmd: String,
    error: Option<String>,
    /// Set when a shell started, but not the one that was asked for. Shown once
    /// on the status line and then taken.
    note: Option<String>,
    /// Spawns currently in flight on background threads; polled each tick by
    /// [`ShellPane::poll_pending`]. See [`ShellPane::spawn_async`].
    pending: Vec<PendingSpawn>,
    /// `(tab, split node)` for a split that was just created, so the UI can
    /// animate the new pane growing in. Consumed by whoever reads it.
    just_split: Option<(usize, usize)>,
    /// A command to type into the next tab the moment it lands (used to open a
    /// file in an editor in a fresh tab; the tab spawn is async, so the command
    /// cannot be sent until the PTY exists).
    pending_tab_cmd: Option<String>,
    /// Synchronize/broadcast input: keystrokes go to every pane in the active
    /// tab at once. Only meaningful with more than one pane.
    broadcast: bool,
    /// When non-empty, sync goes only to these leaf node ids (a subset of the
    /// active tab's panes) instead of every pane. Empty = all panes.
    sync_members: std::collections::BTreeSet<usize>,
}

/// A PTY spawn running on a background thread, plus what to do with the
/// session once it arrives.
/// The result channel for an async remote directory listing: `(cwd, entries)`
/// on success, an error string otherwise.
type RemoteLsRx = std::sync::mpsc::Receiver<Result<(String, Vec<cian_scp::RemoteEntry>), String>>;

struct PendingSpawn {
    /// The session, and a note when it is not the shell that was asked for —
    /// see [`cian_pty::PtySession::start`].
    rx: std::sync::mpsc::Receiver<std::result::Result<(PtySession, Option<String>), String>>,
    kind: PendingKind,
}

/// Where a pending session should be installed once it is ready.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PendingKind {
    /// The lazily-started first tab (see [`ShellPane::ensure`]).
    FirstTab,
    /// An additional tab (F9).
    NewTab,
    /// A split of tab `tab`. `leaf` is the specific leaf node to split (so a
    /// macro's `from = N` targets the intended pane regardless of what is active
    /// when the spawn lands); `None` splits whatever is active at install time.
    /// `ratio` is the percentage the source pane keeps (for even grid thirds).
    Split { tab: usize, dir: SplitDir, leaf: Option<usize>, ratio: u16 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PendingOp {
    Copy,
    Move,
}

/// A drag-selection inside a shell pane, in that pane's grid coordinates
/// (row/col relative to the PTY area), used to copy terminal text.
#[derive(Debug, Clone, Copy)]
struct ShellSel {
    tab: usize,
    leaf: usize,
    /// The PTY area on screen, to map cells for highlighting.
    inner: Rect,
    /// Anchor and moving end, as `(grid_row, grid_col)`.
    anchor: (u16, u16),
    end: (u16, u16),
    /// True once this is a real selection rather than the moment a click
    /// landed. A bare click only focuses, and `Ctrl+C` has to stay the
    /// interrupt there — a shell you cannot stop is worse than one you cannot
    /// copy from. Set by the first drag, and by the first `Shift+←`/`Shift+→`.
    ready: bool,
}

/// Which way an SFTP transfer goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ScpDir {
    /// Local files → remote directory.
    Upload,
    /// A remote file → local directory.
    Download,
    /// Open the server in the active file pane (a persistent remote pane).
    BrowsePane,
}

/// A transfer waiting on the remote path being typed. Held on `App` rather than
/// in the popup so the resolved password never reaches a `Debug`-formatted
/// `Popup`.
struct ScpPending {
    target: cian_scp::Target,
    label: String,
    /// The local files to send (upload only; download uses `scp_target` + the
    /// remote browser instead).
    locals: Vec<PathBuf>,
}

/// A remote file being fetched to a temp path so the F3 viewer can open it.
struct RemoteView {
    rx: std::sync::mpsc::Receiver<Result<(), String>>,
    temp: PathBuf,
    name: String,
}

/// 比べるために落としている最中の2つ。
///
/// 落とすのはワーカーで、待っている間も画面は動く（`RemoteView` と同じ形）。
/// 届いたら差分を開き、**閉じたら `temps` を消す**。
struct RemoteDiff {
    rx: std::sync::mpsc::Receiver<Result<(), String>>,
    left: PathBuf,
    right: PathBuf,
    lname: String,
    rname: String,
    temps: Vec<PathBuf>,
}

/// A queued host-crossing move: copy each source file to the destination, then
/// delete the source. A `None` target means that end is the local machine; the
/// source paths are absolute (local paths or remote absolute paths as strings).
#[derive(Clone)]
struct RemoteMovePlan {
    files: Vec<String>,
    src_target: Option<cian_scp::Target>,
    dst_target: Option<cian_scp::Target>,
    dst_dir: String,
}

// Manual Debug so the connection targets (which hold secrets) are never printed.
impl std::fmt::Debug for RemoteMovePlan {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RemoteMovePlan")
            .field("files", &self.files.len())
            .field("src_remote", &self.src_target.is_some())
            .field("dst_remote", &self.dst_target.is_some())
            .field("dst_dir", &self.dst_dir)
            .finish()
    }
}

/// What a fuzzy picker is choosing between.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PaletteKind {
    /// A command to run (or, if it takes an argument, to prefill in command mode).
    Commands,
    /// A directory to jump to.
    Jump,
    /// A file to reveal in the active pane (live file finder / recent files).
    File,
}

/// One row in the fuzzy picker.
#[derive(Debug, Clone)]
struct PaletteItem {
    /// The text shown and fuzzy-matched against.
    label: String,
    /// A dimmer note on the right (a description, or the full path).
    detail: String,
    /// What to do on Enter: a command verb (Commands) or a path (Jump).
    value: String,
    /// Commands only: the command takes an argument, so Enter prefills command
    /// mode (`:verb `) instead of running it.
    takes_arg: bool,
}

#[derive(Debug, Clone)]
// `Viewer` is far wider than the rest, and deliberately so: it is the one
// variant that is on screen most of the time, and putting it behind a pointer
// would buy a smaller enum with an indirection on the hot path. Everything
// here that *can* be boxed already is — the view itself, the replace bar, the
// block prompt, the substitute walk, the grep plan — and what is left is a
// long tail of small fields rather than one big one. (Windows' clippy is the
// one that notices; the variant is a shade wider there.)
#[allow(clippy::large_enum_variant)]
enum Popup {
    None,
    ConfirmDelete { targets: Vec<PathBuf> },
    /// サーバのファイルを、比べるために落としてよいか。
    ///
    /// **頼まれていない転送だから訊く。** 4MB を超えるものだけ（`ASK_ABOVE_BYTES`）。
    /// 8MB を超えるものは落としても開けないので、ここまで来ずに断っている。
    ConfirmFetchDiff { name: String, mb: f64 },
    /// The operation queue (`:queue`): the running op and everything waiting.
    OpQueue { cursor: usize },
    /// Files about to lose their UTF-8 BOM (`:nobom`).
    ConfirmNoBom { targets: Vec<PathBuf> },
    /// Files about to be added into the zip the opposite pane is browsing.
    ConfirmZipAdd { archive: PathBuf, sub: String, sources: Vec<PathBuf> },
    /// Members about to be deleted from the zip being browsed. `members` is
    /// the expanded list the op works on; `shown` the rows the user picked.
    ConfirmZipDelete { archive: PathBuf, members: Vec<String>, shown: Vec<String> },
    /// A copy or move waiting to be confirmed. `clashes` is the subset of
    /// `targets` that already exists at `dest` — worked out once, when the
    /// popup opens, because the two answers on offer ("skip the duplicates" /
    /// "overwrite") are a choice about exactly those files and were being made
    /// without them on screen. Built only through [`App::confirm_transfer`], so
    /// no caller can open this with a stale or missing count.
    ConfirmTransfer { op: PendingOp, targets: Vec<PathBuf>, dest: PathBuf, clashes: Vec<PathBuf> },
    /// Overwrite confirmation for a copy-across from a comparison view (`<`/`>`
    /// in the file diff or the folder compare). `back` is the comparison popup
    /// to restore whether the copy is confirmed or cancelled.
    ConfirmDiffCopy { src: PathBuf, dst: PathBuf, is_dir: bool, back: Box<Popup> },
    /// Removing a bookmark. It asks first because a bookmark is a thing
    /// somebody made — a path they went to the trouble of naming — and `d` in
    /// the list sits one key away from `j` and `k`.
    ConfirmShortcutDelete { path: Vec<usize>, idx: usize, name: String, back: Box<Popup> },
    /// One-way "make that side match this one" from the folder compare (`]` =
    /// left→right, `[` = right→left). Copies everything the source has that the
    /// destination lacks or differs on; it never deletes, so `extra` counts the
    /// destination-only entries left untouched. `back` restores the comparison
    /// if cancelled. Each op is `(src, dest_dir, is_dir)`.
    ConfirmDirSync {
        to_right: bool,
        ops: Vec<(PathBuf, PathBuf, bool)>,
        extra: usize,
        back: Box<Popup>,
    },
    /// Confirm deleting a remote entry (`d` in the remote pane). `path` is its
    /// absolute remote path; `side` is which remote pane to re-list after.
    ConfirmRemoteDelete { side: FocusedPane, path: String, name: String, is_dir: bool },
    /// Confirm a host-crossing move (`m`): copy each file across, then delete the
    /// source. `from`/`to` label the ends for the prompt.
    ConfirmRemoteMove { plan: RemoteMovePlan, from: String, to: String },
    TextInput {
        title: String,
        prompt: String,
        buffer: String,
        kind: InputKind,
        /// Caret position, as a char index into `buffer`, so the middle of a
        /// name can be edited rather than only its end.
        cursor: usize,
        /// Whether the whole line is selected — what `Ctrl+A` leaves behind.
        ///
        /// A flag rather than an anchor and a range: everything people actually
        /// do to an address bar is to the whole of it. Select all, then type
        /// over it, or copy it, or cut it. A partial selection would need a
        /// second caret drawn, dragged and shift-extended, and none of that is
        /// what the field is for.
        select_all: bool,
    },
    Notice { lines: Vec<String> },
    /// A read-only report too tall for a `Notice`, so it scrolls like the
    /// manual but carries its own title.
    /// `back` is the popup to put back on Esc — the report is raised over
    /// whatever was already open, so Esc drops the user straight back into the
    /// file it explains. The only thing that raises one now is `?` in the
    /// viewer, listing the viewer's own keys (`draw_report` carries the rest
    /// of that history).
    Report { title: String, lines: Vec<String>, scroll: usize, back: Box<Popup> },
    /// A fuzzy picker over commands or directories: type to filter, Enter runs
    /// or jumps. `shown` holds the indices of `items` currently matching `query`,
    /// best first; `cursor` indexes into `shown`.
    Palette {
        kind: PaletteKind,
        query: String,
        items: Vec<PaletteItem>,
        shown: Vec<usize>,
        cursor: usize,
        scroll: usize,
    },
    /// Disk-usage breakdown of a directory: each immediate child with its total
    /// size, biggest first, drill-downable with Enter.
    DiskUsage {
        dir: PathBuf,
        entries: Vec<cian_core::du::DuEntry>,
        total: u64,
        cursor: usize,
        scroll: usize,
    },
    /// The key manual. Unlike `Notice` it is far taller than any terminal, so
    /// it carries a scroll offset (in lines from the top).
    Manual { lines: Vec<String>, scroll: usize },
    /// Right-click menu, anchored near the pointer.
    ContextMenu { items: Vec<MenuItem>, cursor: usize, at: (u16, u16) },
    /// Background-color picker for the pane that was right-clicked.
    ColorPicker { pane: FocusedPane, cursor: usize },
    /// Sort-order picker for the focused pane.
    SortPicker { cursor: usize },
    /// The macro launcher: pick a macro from `macro.lua` to run. Names are held
    /// here so the renderer stays independent of `App`.
    Macros { cursor: usize, names: Vec<String> },
    /// A git commit log (repo-wide or one file's history). Enter shows the
    /// selected commit's diff in the viewer.
    GitLog {
        title: String,
        dir: PathBuf,
        commits: Vec<cian_core::git::Commit>,
        cursor: usize,
        scroll: usize,
        /// Which VCS produced the log — decides how Enter shows a commit.
        vcs: Vcs,
    },
    /// An image shown as half-block cells (works in any 24-bit terminal). The
    /// decoded grid is cached for the size it was last drawn at; a resize or a
    /// decode failure updates it in the render.
    ImageView {
        path: PathBuf,
        title: String,
        /// `(cols, rows, thumbnail)` cached for the last drawn inner size.
        shown: Option<(u16, u16, cian_core::image::Thumb)>,
        /// Why the image could not be decoded, if it could not.
        error: Option<String>,
    },
    /// Choose the encoding the active shell pane's output is decoded with.
    EncodingPicker { cursor: usize, target: EncTarget },
    /// A file's contents, scrollable.
    Viewer {
        title: String,
        /// The file on disk, so `Shift+Enter` can reveal it in the pane.
        path: PathBuf,
        /// What that file looked like when it was read.
        ///
        /// **A save used to write regardless.** It carried the encoding, the
        /// BOM and the line endings faithfully back onto whatever happened to
        /// be there *now* — so on a shared folder two people editing one file
        /// both saved and the second silently erased the first. `:w` refuses
        /// when this no longer matches; `:w!` is the way to mean it anyway.
        ///
        /// Carried in the popup rather than beside it because a viewer tab is
        /// stashed and restored as a whole `Popup`, and a stamp left behind
        /// would belong to the wrong file the moment you switched tabs.
        stamp: Option<cian_core::stamp::Stamp>,
        /// Boxed: `Popup` is one enum and every variant pays for the widest,
        /// so the viewer's biggest single field lives behind a pointer.
        view: Box<cian_core::viewer::View>,
        /// First visible line.
        scroll: usize,
        /// Cursor line (absolute).
        line: usize,
        /// Cursor column, as a char index into that line.
        col: usize,
        /// Remembered column for vertical motion (vim's "goal column");
        /// `usize::MAX` means "end of line" (as after `$`).
        goal: usize,
        /// Active visual selection mode; `None` in normal mode.
        visual: Option<ViewVisual>,
        /// Selection anchor `(line, col)`, meaningful while `visual` is `Some`.
        anchor: (usize, usize),
        /// While typing a `/` search, the text entered so far; `None` otherwise.
        find_input: Option<String>,
        /// While typing a `:s/old/new/` replace, the text entered so far.
        sub_input: Option<String>,
        /// While typing the text for a block insert/append/replace: the
        /// rectangle it will land in, which edge, and the text so far. Boxed
        /// for the same reason as `sub_walk` — every `Popup` pays for the
        /// widest variant.
        block_input: Option<Box<BlockInput>>,
        /// The file's shape — its headings and definitions — or `None` when
        /// nothing knows how to read this kind of file. Boxed and kept as one
        /// field so the whole `Popup` does not widen by a Vec for it.
        shape: Option<Box<Shape>>,
        /// A confirm-each-one replace in progress (the `c` flag). Boxed: the
        /// hit list would otherwise widen every `Popup` in the program.
        sub_walk: Option<Box<SubWalk>>,
        /// The confirmed search pattern, kept for `n`/`N` and match highlight.
        find_query: Option<String>,
        /// A pending numeric count typed before a motion (vim's `42G`).
        count: Option<usize>,
        /// A pending operator key awaiting its second half (`d` of `dd`).
        pending: Option<char>,
        /// Per-line git change status vs HEAD (the change gutter), keyed by
        /// 0-based line index. Empty when not tracked or unchanged.
        git_lines: std::collections::HashMap<usize, cian_core::git::LineChange>,
        /// True for a Markdown file, so `p` can toggle a rendered preview.
        markdown: bool,
        /// Showing the rendered Markdown preview rather than the raw source.
        ///
        /// The preview is a *full* viewer: `view.lines` is swapped for the
        /// rendered plain text (so the cursor, visual selection, `/` search and
        /// mouse all work over the rendered document), and `md_styles` carries
        /// the per-character colour applied underneath. The render owns the
        /// swap: it re-renders when `preview` flips or the width changes.
        preview: bool,
        /// The original source lines, kept so leaving preview can restore them
        /// (and so the preview can be re-wrapped when the width changes).
        source: Vec<String>,
        /// Per-character base style parallel to `view.lines` while previewing;
        /// empty in source mode.
        md_styles: Vec<Vec<Style>>,
        /// Which source line each previewed line came from, parallel to
        /// `view.lines`. A rendered document has neither the same number of
        /// lines as its source nor the same order, so the outline (which reads
        /// the file) and the cursor (which walks the screen) would otherwise
        /// be counting different things — which is exactly what `]]` did.
        md_map: Vec<usize>,
        /// The inner width the preview was last wrapped to, so the render can
        /// tell when a resize means it must re-render.
        md_width: u16,
        /// The theme the preview's colours were computed under. A cache of
        /// styles is a cache of *colours*, and they stop being right the
        /// moment `:theme` changes.
        md_gen: u64,
        /// A source line the view should be showing once the preview has been
        /// built. Toggling between source and preview keeps your place, and
        /// the two are not the same lines — the map that relates them only
        /// exists after the render, so the wish is left here for it.
        md_seek: Option<usize>,
        /// Per-line git blame, shown as a left gutter when non-empty. Toggled
        /// with `B`; empty means off.
        blame: Vec<cian_core::git::BlameLine>,
        /// Syntax-highlight language for this file, if recognised. Drives the
        /// per-character colours in source (non-preview) mode.
        hl_lang: Option<cian_core::highlight::Lang>,
        /// Cached per-character highlight styles, parallel to `view.lines`.
        /// Empty until computed (and cleared on edit / re-decode so it refreshes).
        hl: Vec<Vec<Style>>,
        /// True for a real text file that can be edited and saved in place
        /// (false for a hex dump, an extracted Office document, etc).
        editable: bool,
        /// In the built-in plain-text editor: keys insert/delete instead of
        /// navigating. Toggled with `i`; left with `Esc`.
        editing: bool,
        /// Unsaved edits are present.
        dirty: bool,
        /// Undo stack for the built-in editor: whole-buffer snapshots, one per
        /// normal-mode edit or insert session (vim's coarse units, so `u` after
        /// typing a paragraph removes the paragraph, not one character).
        undo: Vec<ViewerSnap>,
        /// Columns scrolled off to the left. A long line is not a reason to
        /// lose sight of the cursor, and wrapping one would lose the shape of
        /// a record — so the view follows sideways, as it does downwards.
        hscroll: usize,
        /// `$` in a rectangular selection: the block runs to the end of each
        /// line, however ragged they are. `A` then appends to every one of
        /// them, which is the way to put the same text on the end of lines
        /// that are not the same length.
        block_eol: bool,
        /// `R` — typing overwrites what is there instead of pushing it right.
        /// Left with Esc, like insert; it is the same editor in another gear.
        replacing: bool,
        /// The replace bar, while it is open (Ctrl+H, `:replace`).
        replace: Option<Box<ReplaceBar>>,
        /// What `u` took away, waiting to be put back by `Ctrl+R` / `Ctrl+Y`.
        /// Emptied by the next real edit, as vim empties its own: once the
        /// history forks, the branch that was undone is gone.
        redo: Vec<ViewerSnap>,
    },
    /// The recursive comparison of two directories: a list of differing paths.
    DirCompare {
        left: String,
        right: String,
        left_root: PathBuf,
        right_root: PathBuf,
        entries: Vec<cian_core::dirdiff::Entry>,
        cursor: usize,
        scroll: usize,
        truncated: bool,
    },
    /// The left pane's file against the right pane's, side by side.
    ///
    /// Both the full row list and the folded one are kept: folding is a toggle
    /// people flick back and forth, and recomputing it belongs nowhere near
    /// the render path.
    Diff {
        left: String,
        right: String,
        /// The two files on disk, so the encoding can be switched (re-diff) and
        /// the result saved.
        left_path: PathBuf,
        right_path: PathBuf,
        /// The encoding both sides were decoded with.
        encoding: cian_core::viewer::TextEncoding,
        result: cian_core::diff::Diff,
        folded: Vec<cian_core::diff::Row>,
        fold: bool,
        scroll: usize,
        /// A confirmed text search; rows containing it are highlighted and
        /// `n`/`N` step between them. `None` when no search is active.
        find: Option<String>,
        /// While typing a `/` search, the text entered so far.
        find_input: Option<String>,
    },
    /// An archive's members, with extraction from the list.
    Archive {
        path: PathBuf,
        members: Vec<cian_core::archive::Member>,
        cursor: usize,
        scroll: usize,
    },
    /// Where to send a copy or move: recent destinations plus a way to type
    /// somewhere new.
    DestPicker { op: PendingOp, targets: Vec<PathBuf>, cursor: usize },
    /// Results of a recursive search, filling in as they are found.
    FindResults { hits: Vec<cian_core::search::Hit>, cursor: usize, scroll: usize },
    /// Everything a grep-replace would change, before any of it is written.
    /// Boxed because it is only on screen while the user is reading it, and an
    /// unboxed plan would widen every `Popup` in the program.
    GrepReplace(Box<ReplacePlan>),
    /// SSH: pick a host, then a user on it.
    SshHosts { cursor: usize, filter: String },
    SshUsers { host: usize, cursor: usize },
    /// Browse a remote directory over SFTP to choose files to download. `cwd` is
    /// the remote directory; `marked` are file names selected for download.
    RemoteBrowser {
        label: String,
        cwd: String,
        entries: Vec<cian_scp::RemoteEntry>,
        cursor: usize,
        scroll: usize,
        marked: std::collections::BTreeSet<String>,
        loading: bool,
        /// Download (mark files to fetch) or Upload (choose a destination folder).
        purpose: BrowsePurpose,
    },
    /// Pick where a set of remote files download to: the left/right pane, the
    /// Desktop, or a typed path. `files` are the chosen remote file paths.
    LocalDest { files: Vec<String>, cursor: usize },
    /// The theme gallery (#8): each preset previews live as the cursor moves;
    /// Enter keeps it, Esc restores what was active on entry. `scope` says
    /// whether it drives the whole app or just one file pane.
    ThemePicker { cursor: usize, scope: ThemeScope },
    /// The command-snippet launcher: pick one to send to the active shell.
    /// Items come from `config.snippets`, filtered by `filter`.
    Snippets { cursor: usize, filter: String },
    /// Confirm sending a snippet flagged `confirm = true` (a destructive one).
    ConfirmSnippet { name: String, cmd: String, enter: bool },
    Search { buffer: String },
    History { entries: Vec<PathBuf>, cursor: usize },
    /// Bookmarks. `entries` is the whole tree; `path` is the group currently
    /// open (a breadcrumb of indices), and `cursor` indexes within that level.
    Shortcuts { entries: Vec<Shortcut>, cursor: usize, path: Vec<usize> },
    ConfirmQuit,
    ConfirmClose { target: CloseTarget },
    /// About to open another tab in `side`'s pane, and asking first.
    ///
    /// Opening one is a keystroke away from closing one, and a tab that opens
    /// unasked is invisible until there are six of them — which is how it was
    /// reported: "tabs keep piling up and I don't know where they came from".
    ConfirmNewTab { side: FocusedPane },
    /// An AI-generated shell command awaiting review before it goes to the
    /// prompt (never auto-run).
    /// A command the AI proposed, held for review. `description` is what was
    /// asked for, carried so `r` can send it back with more direction instead
    /// of making the user retype the request from the beginning.
    AiShellConfirm { command: String, description: String },
    /// The AI chat: a transcript, an input line, and whether a reply is pending.
    /// `sel` is a selected range of wrapped transcript lines `(anchor, cursor)`,
    /// for copying, mirroring the F3 viewer's line selection.
    AiChat {
        input: String,
        log: Vec<ChatMsg>,
        scroll: usize,
        pending: bool,
        sel: Option<(usize, usize)>,
        /// Which backend a typed follow-up goes to.
        mode: ChatMode,
        /// How the window presents itself — see [`ChatSkin`].
        skin: ChatSkin,
    },
    /// The chat history picker (`Ctrl+R` in the chat): past conversations this
    /// session, newest first. Enter reopens one, `d` forgets it.
    AiHistory { cursor: usize },
    /// The UI-toggles menu (`T`): a list of on/off settings flipped in place.
    Toggles { cursor: usize },
    /// A copy/move failed because the destination needs administrator rights.
    /// Offers to redo it elevated (Windows only).
    /// A copy or move the OS refused, and the offer to try again another way.
    ///
    /// `conflict` is **the answer already given** at [`Popup::ConfirmTransfer`]:
    /// the retry has to mean the same thing the refused transfer meant, or
    /// "skip what is already there" quietly becomes "overwrite it" on the
    /// second attempt. `why` is what the machine said, shown verbatim.
    ///
    /// One question, one Yes. It used to offer two answers on two letters, and
    /// a letter is a key only somebody who already knows about it will press —
    /// which is the opposite of what a dialog raised by a failure is for.
    ConfirmRetry {
        op: PendingOp,
        targets: Vec<PathBuf>,
        dest: PathBuf,
        conflict: Conflict,
        how: RetryHow,
        why: String,
    },
    /// An AI-drafted commit message, shown editable before it is committed.
    /// `dir` is the repo the staged diff came from; `stat` summarises the files;
    /// `editing` toggles between preview and typing into `buffer`.
    /// コミットメッセージの編集。`drafted` は AI が下書きしたものかどうかで、
    /// 枠のタイトルだけが変わる。自分で書いた文に「生成」と出ると、誰が書いたのか
    /// 分からなくなる。
    CommitMessage { buffer: String, stat: String, dir: PathBuf, editing: bool, drafted: bool },
    /// Proposed renames (old → new), each toggleable. Approving renames the
    /// checked files in place.
    RenameReview { items: Vec<RenameItem>, cursor: usize, scroll: usize },
    /// Confirm discarding (reverting) worktree changes to tracked files. This
    /// throws away uncommitted work, so it is gated behind its own dialog.
    ConfirmDiscard { targets: Vec<PathBuf>, dir: PathBuf },
    /// Duplicate files found by content, grouped, each toggleable. Approving
    /// hands the checked copies to the normal delete confirmation.
    DupeReview { items: Vec<DupeItem>, cursor: usize, scroll: usize },
}

/// Why the remote browser is open: to fetch files, or to choose a folder to
/// upload the pending local files into.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum BrowsePurpose {
    Download,
    Upload,
}

/// What a [`Popup::ThemePicker`] drives (#8): the whole application, or one file
/// pane. Each carries what to restore if the gallery is cancelled.
#[derive(Clone, Debug)]
pub(crate) enum ThemeScope {
    /// Whole-app theme; `revert` is the palette that was active on entry.
    App { revert: ResolvedTheme },
    /// One file pane's override; `side` is 0 = left, 1 = right, and `revert` is
    /// the pane's previous override name (`None` = it was following the app).
    Pane { side: usize, revert: Option<String> },
}

/// One file in a duplicate group. `group` is its 0-based group index (files in
/// the same group are byte-identical); `keeper` marks the one row per group left
/// unchecked by default, so approving deletes the redundant copies, not all of
/// them.
#[derive(Debug, Clone)]
struct DupeItem {
    path: PathBuf,
    group: usize,
    keeper: bool,
    selected: bool,
}

/// One proposed rename: `path` (currently named `old`) becomes `new` (a bare
/// filename in the same directory).
#[derive(Debug, Clone)]
struct RenameItem {
    path: PathBuf,
    old: String,
    new: String,
    selected: bool,
}

/// The one thing the four review lists (junk, duplicates, structure, rename)
/// have in common: every row carries a checkbox. Their rows are otherwise
/// unrelated, so the shared key and mouse handling asks for no more than this.
trait Checkable {
    fn checked(&mut self) -> &mut bool;
    fn is_checked(&self) -> bool;
    /// What the row is about. Every review is a review of paths.
    fn path(&self) -> &std::path::Path;
}

macro_rules! checkable {
    ($($t:ty),+) => {$(impl Checkable for $t {
        fn checked(&mut self) -> &mut bool { &mut self.selected }
        fn is_checked(&self) -> bool { self.selected }
        fn path(&self) -> &std::path::Path { &self.path }
    })+};
}
checkable!(DupeItem, RenameItem);

/// The paths a review has checked.
fn checked_paths<T: Checkable>(items: &[T]) -> Vec<PathBuf> {
    items.iter().filter(|it| it.is_checked()).map(|it| it.path().to_path_buf()).collect()
}

/// The keys every review list answers to: move by one, jump to either end,
/// toggle the row under the cursor or all of them at once. Written once for
/// the four lists (junk, duplicates, structure, rename), which differ only in
/// what they hold and in the key that approves it.
pub(crate) fn review_list_key<T: Checkable>(items: &mut [T], cursor: &mut usize, code: KeyCode) {
    let n = items.len();
    match code {
        KeyCode::Char('j') | KeyCode::Down => {
            if n > 0 { *cursor = (*cursor + 1).min(n - 1); }
        }
        KeyCode::Char('k') | KeyCode::Up => *cursor = cursor.saturating_sub(1),
        KeyCode::Char('g') | KeyCode::Home => *cursor = 0,
        KeyCode::Char('G') | KeyCode::End => *cursor = n.saturating_sub(1),
        // Space toggles the row under the cursor; `a` toggles every row, off
        // if they are all on and on otherwise.
        KeyCode::Char(' ') => {
            if let Some(it) = items.get_mut(*cursor) {
                let on = it.checked();
                *on = !*on;
            }
        }
        KeyCode::Char('a') => {
            let all_on = items.iter_mut().all(|it| *it.checked());
            for it in items.iter_mut() { *it.checked() = !all_on; }
        }
        _ => {}
    }
}

/// A click on a review list row moves the cursor there and toggles it; the
/// wheel scrolls. The mouse half of [`review_list_key`], shared by the same
/// four lists.
pub(crate) fn review_list_mouse<T: Checkable>(
    items: &mut [T],
    cursor: &mut usize,
    scroll: &mut usize,
    body: Rect,
    ev: MouseEvent,
) {
    let n = items.len();
    match ev.kind {
        MouseEventKind::Down(MouseButton::Left) => {
            if ev.row < body.y || ev.row >= body.y + body.height { return; }
            let idx = *scroll + (ev.row - body.y) as usize;
            if idx < n {
                *cursor = idx;
                let on = items[idx].checked();
                *on = !*on;
            }
        }
        MouseEventKind::ScrollDown => *scroll = (*scroll + 1).min(n.saturating_sub(1)),
        MouseEventKind::ScrollUp => *scroll = scroll.saturating_sub(1),
        _ => {}
    }
}

/// What the encoding picker applies its choice to.
#[derive(Debug, Clone)]
enum EncTarget {
    /// The active shell pane's live output decoding.
    Shell,
    /// A stashed F3 viewer to re-decode and restore when the pick is made.
    Viewer(Box<Popup>),
    /// A stashed file diff to re-run under the chosen encoding.
    Diff(Box<Popup>),
}

/// The replace bar: two fields and the three switches every editor's replace
/// has, on the line `:` and `/` already use.
///
/// It is a bar rather than a dialog on purpose — a dialog over the file hides
/// the thing being replaced, and what makes replace usable is watching each
/// match land. `:s/old/new/` is still there for the vi hand; this is the same
/// engine with the parts named.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct ReplaceBar {
    pub(crate) find: String,
    pub(crate) with: String,
    /// Which field the typing goes into: false = find, true = replacement.
    pub(crate) in_with: bool,
    /// How the find field is read: as typed, as a shell-style wildcard, or as
    /// a regular expression. Three states rather than a regex switch, because
    /// what a `*` in a search box is nearly always meant to say — "anything,
    /// here" — is neither of the other two.
    pub(crate) pattern: cian_core::substitute::Pattern,
    /// Off means the search is case-insensitive, which is cian's default
    /// everywhere else and what people expect of a fresh dialog.
    pub(crate) case_sensitive: bool,
    /// Whole words only.
    pub(crate) word: bool,
}

/// Typing the text for a rectangular edit. The rectangle is captured when the
/// key is pressed, because the selection is cleared as soon as the prompt
/// opens — leaving it on screen would suggest the cursor still moves it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct BlockInput {
    pub(crate) block: cian_core::textops::Block,
    pub(crate) kind: BlockEdit,
    pub(crate) text: String,
}

/// Which edge of the rectangle the typed text lands on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum BlockEdit {
    /// `I` — at the left edge of every line.
    Insert,
    /// `A` — at the right edge of every line.
    Append,
    /// `c` — replacing what the rectangle covers.
    Replace,
    /// `I` on a line selection — at column zero of every line.
    LineStart,
    /// `A` on a line selection — at each line's own end, wherever that is.
    LineEnd,
}

/// A whole-line transform (`:sort`, `:han`, `:reindent`, …): lines in, lines
/// out, so one call site can run any of them over a selection or a file.
pub(crate) type LineTransform = Box<dyn Fn(&[String]) -> Vec<String>>;

/// A `:s/old/new/c` walk: the replacements still to be offered, and how the
/// answers have gone so far. Hits are visited in order; accepting one shifts
/// the later hits on that same line, which is tracked as it goes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SubWalk {
    pub(crate) hits: Vec<cian_core::substitute::Hit>,
    pub(crate) idx: usize,
    pub(crate) replaced: usize,
    pub(crate) skipped: usize,
}

/// One undo step for the viewer's built-in editor: the buffer and cursor as
/// they were before an edit. Whole-buffer snapshots are deliberate — the
/// files edited here are configs and notes, not gigabyte logs (those aren't
/// `editable`), so simplicity beats a delta encoding.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ViewerSnap {
    pub(crate) lines: Vec<String>,
    pub(crate) line: usize,
    pub(crate) col: usize,
    /// Set for a hex-edit snapshot: the raw bytes to restore (the text editor
    /// restores `lines` instead and leaves this `None`).
    pub(crate) bytes: Option<Vec<u8>>,
}

/// How the built-in editor answers the keyboard.
///
/// One editor, two grammars over it — not two editors. Everything below the
/// keys is shared: the same buffer, undo stack, selection kinds, search,
/// replace, save. What differs is the layer that decides what a keystroke
/// *means*, and it differs in exactly one way that matters: whether there is a
/// normal mode to be in.
///
/// The seven keys every editor has in common — save, copy, cut, paste, undo,
/// redo, select-all — already meant the same thing in every mode before this
/// existed, which is most of why a second grammar is cheap.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum EditStyle {
    /// Modal, as vi is: reading until `i`, and the whole change set behind the
    /// letters. The default, and the one cian was built around.
    Vim,
    /// Always typing, as everything that is not vi is. Arrows move, Shift and
    /// an arrow select, and a letter is a letter — including `:`, which has no
    /// command line to open here because there is no mode for it to be in.
    Notepad,
}

impl EditStyle {
    fn from_name(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "vim" | "vi" => Some(Self::Vim),
            "notepad" | "plain" | "normal" => Some(Self::Notepad),
            _ => None,
        }
    }
}

/// The F3 viewer's visual-selection mode, matching vim's three flavours.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ViewVisual {
    /// `v`: character-wise, from the anchor cell to the cursor cell.
    Char,
    /// `V`: line-wise, whole lines between anchor and cursor.
    Line,
    /// `Ctrl-v`: block-wise, the rectangle of columns between them.
    Block,
}

/// A clickable region of the on-screen popup, registered by `draw_popup` and
/// consumed by the mouse handler. Rather than duplicate every popup's layout in
/// the mouse code, the draw side (which owns the geometry) records what each
/// rect means, and clicks are turned back into the popup's own key actions.
#[derive(Debug, Clone, Copy)]
struct PopupZone {
    rect: Rect,
    kind: ZoneKind,
}

/// What clicking a [`PopupZone`] does, expressed as the keystroke it stands in
/// for so the existing popup key handlers do the actual work.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ZoneKind {
    /// Put the list cursor on this index, then confirm (Enter).
    SelectRow(usize),
    /// Stand in for a character key (a confirm dialog's y/n/a/r button).
    Char(char),
    /// Stand in for Enter / Esc (dialog OK / cancel).
    Enter,
    Esc,
}

/// A password held until ssh asks for it.
///
/// ssh reads the password from its controlling terminal rather than stdin, so
/// it cannot be piped in — but cian *owns* that terminal, so writing to the PTY
/// when the prompt appears works. This is the same approach TeraTerm's `.ttl`
/// macros take (`wait 'password:'` / `sendln`), and expect(1) before them.
///
/// Waiting for the prompt rather than sending blindly is what keeps this from
/// breaking everything else: a host on key auth never prompts, so the secret is
/// simply never sent and the deadline quietly expires.
struct PendingAuth {
    secret: String,
    /// Give up after this; the connection was probably keyed, refused, or is
    /// asking something else entirely (a host-key confirmation, an MFA code).
    deadline: Instant,
}

/// Never let a secret reach a log line or a panic message.
impl std::fmt::Debug for PendingAuth {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PendingAuth").field("secret", &"<redacted>").finish()
    }
}

/// How long to watch for a password prompt before giving up.
///
/// In cian-core, with the prompt rule itself: the window runs `ssh` in its
/// shell too now, and a screen that gets a password out of one build must get
/// one out of the other.
use cian_core::auth::AUTH_WINDOW;

/// Two clicks closer together than this on the same row count as a double-click.
const DOUBLE_CLICK: Duration = Duration::from_millis(400);

/// A file operation running on a worker thread.
///
/// Copies and moves used to run inline: a 700 MB file locked the UI for
/// fourteen seconds with nothing on screen explaining why. The work now runs
/// off the event loop, reports progress back over a channel, and watches a
/// flag it can be told to stop by.
struct OpJob {
    rx: std::sync::mpsc::Receiver<OpMsg>,
    cancel: Arc<AtomicBool>,
    /// What to call it in the popup.
    label: &'static str,
    latest: cian_core::progress::Progress,
    started: Instant,
    /// Pushed onto the undo stack if the op finishes cleanly (set for moves).
    undo: Option<UndoAction>,
    /// When byte progress last moved — the difference between "slow" and
    /// "stuck". A transfer with no new bytes for [`OP_STALL_SECS`] shows a
    /// stall warning; one that is merely slow keeps its progress moving.
    last_progress: Instant,
    /// When the cancel flag was set, so a worker that ignores it (wedged in a
    /// syscall) can be offered the harder exit after a grace period.
    cancel_requested: Option<Instant>,
}

/// A queued file operation, waiting for the running one to finish.
struct QueuedOp {
    label: &'static str,
    /// Callable more than once so a failed transfer can be retried without
    /// rebuilding the closure. Every op closure only borrows its captures.
    work: Box<dyn FnMut(&mut cian_core::progress::Ctl) -> OpReport + Send>,
    /// Automatic re-runs left when the op fails (transfers get these;
    /// local operations fail for reasons a retry never fixes).
    retries: u8,
}

/// No byte progress for this long counts as a stall (shown, never auto-killed:
/// a tape drive or a saturated link is slow on purpose).
const OP_STALL_SECS: u64 = 30;
/// After a cancel that the worker has not honoured for this long, offer to
/// abandon it: orphan the thread and let the queue move on.
const OP_ABANDON_GRACE_SECS: u64 = 5;

/// A reversible file operation, for the `u` undo stack. Deletes are excluded —
/// they go to the OS trash, which has its own restore.
#[derive(Debug, Clone)]
pub(crate) enum UndoAction {
    /// Undo by renaming `to` back to `from`.
    Rename { from: PathBuf, to: PathBuf },
    /// Undo by removing what was just created.
    Created { path: PathBuf },
    /// Undo by moving each `.0` (where it is now) back to `.1` (where it was).
    Moved { pairs: Vec<(PathBuf, PathBuf)> },
    /// Undo by sending these to the trash: what a copy brought into being,
    /// and nothing else.
    ///
    /// A copy went untracked for a long time on the grounds that undoing one
    /// means deleting, and a key that sometimes deletes is not a key anyone
    /// can trust. The grounds hold; what they call for is a list that can
    /// only ever name the copy's own work. [`cian_core::ops::copy_creates`]
    /// builds it out of the destination names that did not exist a moment
    /// earlier, so a copy that landed on an existing name is left off the
    /// stack rather than half-undone — and the removal is to the trash, which
    /// keeps the one deleting step reversible in its turn.
    ///
    /// `srcs` and `dest` are what it was told to do, kept so `Ctrl+Y` can do
    /// it again. Undoing a copy used to be a one-way door — the redo stack
    /// refused it, on the grounds that "nothing here remembers what was
    /// inside". True of [`UndoAction::Created`], whose file is gone with its
    /// contents; not true of a copy, whose sources are still exactly where
    /// they were. Redoing one is simply copying again.
    Copied { srcs: Vec<PathBuf>, dest: PathBuf, paths: Vec<PathBuf> },
}

enum OpMsg {
    Tick(cian_core::progress::Progress),
    Done(OpReport),
}

/// A recursive search running on a worker thread.
///
/// Kept separate from [`OpJob`] because results stream in rather than a single
/// report arriving at the end: a search over a big tree should be usable while
/// it is still going.
/// A directory comparison running on a worker thread. It streams progress and
/// delivers the whole result when the walk finishes.
struct DiffJob {
    rx: std::sync::mpsc::Receiver<DiffMsg>,
    cancel: Arc<AtomicBool>,
    left_root: PathBuf,
    right_root: PathBuf,
    left: String,
    right: String,
    /// Latest progress, for the bar.
    latest: cian_core::progress::Progress,
    label: &'static str,
    started: Instant,
}

enum DiffMsg {
    Tick(cian_core::progress::Progress),
    Done(cian_core::dirdiff::DirDiff),
}

/// A grep-replace waiting for approval: what it would change, what it could
/// not read, and where the cursor is in the list.
/// A live comparison between the two halves of a split viewer.
#[derive(Debug, Clone)]
pub(crate) struct ViewerDiff {
    /// One mark per line of the focused half, and of the other.
    pub(crate) mine: Vec<cian_core::diff::Mark>,
    pub(crate) theirs: Vec<cian_core::diff::Mark>,
    /// What the two buffers hashed to when this was worked out.
    pub(crate) fp: (u64, u64),
}

/// What the viewer knows about a file's structure: the outline column and the
/// folds, which are the same information read two ways.
#[derive(Debug, Clone)]
pub(crate) struct Shape {
    /// The entries, in file order.
    pub(crate) items: Vec<cian_core::outline::Item>,
    /// Whether the outline column is showing. On by default whenever there is
    /// an outline to show: a jump list you have to remember to ask for is a
    /// jump list nobody uses.
    pub(crate) shown: bool,
    /// The lines that head a closed fold. Indices into the buffer, not into
    /// `items`, so a fold survives the outline being recomputed as long as the
    /// heading itself is still there.
    pub(crate) folds: std::collections::BTreeSet<usize>,
    /// A cheap fingerprint of the buffer the outline was read from, so an edit
    /// can be noticed without re-running the patterns every frame.
    pub(crate) fp: (usize, usize),
}

impl Shape {
    /// Read the shape of `lines`, or `None` when this kind of file has no
    /// rules. `shown` and any folds are carried over from `prev`.
    pub(crate) fn read(
        path: &std::path::Path,
        lines: &[String],
        prev: Option<&Shape>,
    ) -> Option<Box<Shape>> {
        let items = cian_core::outline::outline(path, lines);
        if items.is_empty() {
            return None;
        }
        // Folds are kept only where a heading still starts that line: after an
        // edit, a fold anchored to a line that is no longer a heading would
        // hide a region nobody can see the top of.
        let folds = prev
            .map(|p| p.folds.iter().copied().filter(|l| items.iter().any(|i| i.line == *l)).collect())
            .unwrap_or_default();
        Some(Box::new(Shape {
            items,
            shown: prev.map(|p| p.shown).unwrap_or(true),
            folds,
            fp: fingerprint(lines),
        }))
    }

    /// The extent of the fold headed at buffer line `line`, if there is one
    /// with anything under it.
    pub(crate) fn extent_at(&self, line: usize, total: usize) -> Option<(usize, usize)> {
        let idx = self.items.iter().position(|i| i.line == line)?;
        cian_core::outline::extent(&self.items, idx, total)
    }

    /// One flag per line: is it hidden inside a closed fold?
    ///
    /// A fold hides what is under its heading, never the heading itself — so
    /// a closed fold is always visible as the thing you closed, and closing
    /// everything cannot make the file disappear.
    pub(crate) fn hidden(&self, total: usize) -> Vec<bool> {
        let mut out = vec![false; total];
        for line in &self.folds {
            if let Some((start, end)) = self.extent_at(*line, total) {
                for h in out.iter_mut().take(end.min(total.saturating_sub(1)) + 1).skip(start + 1) {
                    *h = true;
                }
            }
        }
        out
    }

    /// The heading of the outermost closed fold covering `line`, for pulling a
    /// cursor back out of a region it can no longer see.
    pub(crate) fn enclosing_fold(&self, line: usize, total: usize) -> Option<usize> {
        self.folds
            .iter()
            .copied()
            .filter(|f| {
                self.extent_at(*f, total).is_some_and(|(s, e)| line > s && line <= e)
            })
            .min()
    }
}

/// A real hash of the buffer, for when "probably unchanged" is not good
/// enough.
///
/// [`fingerprint`] counts lines and bytes, which is fast and blind to any edit
/// that keeps both — `old` → `new` being exactly that. A stale outline costs a
/// wrong heading; a stale comparison says two files agree when they do not, so
/// this one reads the text. Only used while a comparison is running, where the
/// diff itself costs far more than the hash.
pub(crate) fn content_key(lines: &[String]) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    lines.hash(&mut h);
    h.finish()
}

/// Enough of a buffer to notice it changed, without hashing it.
pub(crate) fn fingerprint(lines: &[String]) -> (usize, usize) {
    (lines.len(), lines.iter().map(|l| l.len()).sum())
}

#[derive(Debug, Clone)]
pub(crate) struct ReplacePlan {
    /// One row per changed line, in the order [`cian_core::grepedit::plan`]
    /// found them (grouped by file, then by line).
    pub(crate) changes: Vec<cian_core::grepedit::Change>,
    pub(crate) skipped: Vec<cian_core::grepedit::Skipped>,
    pub(crate) cursor: usize,
    pub(crate) scroll: usize,
    /// `old → new`, for the title — the prompt is gone by the time this shows.
    pub(crate) what: String,
}

struct FindJob {
    rx: std::sync::mpsc::Receiver<FindMsg>,
    cancel: Arc<AtomicBool>,
    /// Pre-rendered for the popup title; the borrow checker objects to
    /// formatting it while `popup` is mutably borrowed for drawing.
    root_label: String,
    query: String,
    mode: cian_core::search::Mode,
    done: Option<cian_core::search::Outcome>,
    /// When set, the results are not a browsable popup but a listing destined
    /// for the active pane — a branch view. The string is the flat-view label;
    /// on completion the accumulated hits are panelized into the pane.
    to_pane: Option<String>,
}

enum FindMsg {
    Hit(cian_core::search::Hit),
    Done(cian_core::search::Outcome),
}

/// How to try a refused transfer again.
///
/// **Backup first, and usually only.** The privileges are already in the token
/// of a cian started as administrator, so this is the answer that fits the
/// case that actually turns up: a share whose ACL does not name you. Elevation
/// is offered only *after* that has been tried and reported back — because the
/// one thing it can fix (cian not running as administrator at all) is exactly
/// what robocopy will have just said out loud.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RetryHow {
    /// `robocopy /B` in this process — the administrator's backup privileges,
    /// changing no permissions.
    Backup,
    /// A new elevated process through UAC.
    Elevate,
}

/// What a finished AI reply should be used for, so one job plumbing serves
/// every AI feature.
#[derive(Debug, Clone)]
enum AiPurpose {
    /// Append to the chat transcript.
    Chat,
    /// A shell command to review and insert at the prompt. `description` rides
    /// along so the review can offer another try without losing the request.
    ShellCommand { description: String },
    /// A git commit message drafted from the staged diff. `dir`/`stat` are
    /// carried through so the editable preview can commit into the right repo.
    CommitMessage { dir: PathBuf, stat: String },
}

/// A pending AI request; the worker sends the assistant's reply (or an error
/// message) back over the channel, tagged with what to do with it.
struct AiJob {
    rx: std::sync::mpsc::Receiver<Result<String, String>>,
    purpose: AiPurpose,
}

/// What the AI is being asked to do with a piece of the open file.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum AiOverText {
    Writing,
    Command,
    Code,
}

/// Which backend a chat talks to, so a typed follow-up goes back to the same
/// place the conversation started (not always the local `:ai` model).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
enum ChatMode {
    /// The local python `:ai` assistant — the only backend there is.
    Ai,
}

impl ChatMode {
    /// The name written into `ai_history.json`.
    fn stored(self) -> &'static str {
        match self {
            ChatMode::Ai => "Ai",
        }
    }

    /// …and back. An unrecognised name — a file written by a build with a
    /// backend this one has not got — reads as the local model rather than
    /// being refused: a conversation you can still read is the whole reason
    /// the backend is stored as a name instead of a number.
    fn from_stored(_name: &str) -> Self {
        ChatMode::Ai
    }
}

/// How a chat window presents itself: the name in its frame, and whether it
/// wears the local model's cyan and signs its answers "AI - simple".
///
/// Deliberately separate from [`ChatMode`], which only says where a typed
/// follow-up goes: every AI-simple action opens the same chat, so the title has
/// to name the action that opened it ("Triage this log", not just "Chat").
///
/// Stored beside the transcript, so a reopened conversation keeps the title it
/// had. In `cian-core` for the same reason [`ChatMsg`] is.
pub(crate) use cian_core::chatlog::Skin as ChatSkin;

/// The two ways this build makes one. A trait rather than an inherent `impl`
/// because the type is `cian-core`'s now — the file's shape belongs to the
/// file, and how a *window title* is chosen belongs to the front end drawing
/// the window.
pub(crate) trait ChatSkinExt {
    fn of(mode: ChatMode) -> Self;
    fn simple(title: impl Into<String>) -> Self;
}

impl ChatSkinExt for ChatSkin {
    /// The default look for a mode, used when nothing more specific applies.
    fn of(mode: ChatMode) -> Self {
        ChatSkin { title: mode.title().to_string(), simple: mode == ChatMode::Ai }
    }
    /// A named AI-simple window: the local model, titled for the action that
    /// opened it.
    fn simple(title: impl Into<String>) -> Self {
        ChatSkin { title: title.into(), simple: true }
    }
}

impl ChatMode {
    /// The name shown in the chat title.
    fn title(self) -> &'static str {
        match self {
            ChatMode::Ai => "Chat",
        }
    }
    /// A short badge for the history list.
    fn badge(self) -> &'static str {
        match self {
            ChatMode::Ai => "simple",
        }
    }
}

/// One line of an AI chat transcript. **Defined in `cian-core`** — it is what
/// `ai_history.json` holds and what the engine hands the window, and one file
/// read by two front ends needs one definition of its rows.
pub(crate) use cian_core::chatlog::Turn as ChatMsg;

/// Work deferred until a shrink transition finishes.
#[derive(Debug, Clone, Copy)]
enum PendingClose {
    /// Remove the shell's active split pane.
    ShellPane,
}

/// The file register lives in `cian-core` — both front ends hold one, and the
/// rules for what a paste does are judgements rather than plumbing.
pub(crate) use cian_core::clip::{self, Clipboard as FileClipboard, Op as ClipOp};

/// Preset pane backgrounds.
///
/// These exist to answer "which pane am I typing into?", so they are pitched
/// to be unmistakable at a glance rather than tasteful — an earlier, subtler
/// set failed at exactly that. Still dark enough to keep normal terminal
/// foreground colors readable on top.
/// Saturated hues spaced around the wheel, pushed as strong as they can go
/// while foreground text stays readable (luminance kept under 90). Blue carries
/// little luminance, so blues can run brightest; greens are held back most.
/// Verified by `the_palette_is_distinct_enough_to_tell_panes_apart`.
/// Per-pane background tints: dark enough for foreground text to stay readable
/// (luminance < 90), and pairwise distinct enough to tell two panes apart at a
/// glance — both enforced by a test. A richer, more saturated spread than the
/// original set, and more of them.
/// The same fourteen, as ratatui colours. The table itself is
/// `cian_core::theme::PANE_BG_PRESETS` — both front ends offer this list, and a
/// window whose "navy" was a different navy would be two programs wearing one
/// name (the same reason the palettes moved).
fn pane_bg_presets() -> Vec<(&'static str, Option<Color>)> {
    cian_core::theme::PANE_BG_PRESETS
        .iter()
        .map(|(name, rgb)| {
            (*name, rgb.map(|c| Color::Rgb((c >> 16) as u8, (c >> 8) as u8, c as u8)))
        })
        .collect()
}

/// Resolve a macro's `bg = "…"`: a preset name (matched on its first word, so
/// `"crmaine"` finds `"crmaine (^_-)"`), else a `#rrggbb` / named / `"r,g,b"`
/// spec. `None` for an unknown spec or the "default" preset.
pub(crate) fn resolve_bg(spec: &str) -> Option<Color> {
    if let Some(c) = cian_core::theme::pane_bg(spec) {
        return Some(Color::Rgb((c >> 16) as u8, (c >> 8) as u8, c as u8));
    }
    // "default" resolves to no colour, and so does an unknown preset name;
    // anything else is a colour spec of its own.
    if cian_core::theme::PANE_BG_PRESETS
        .iter()
        .any(|(n, _)| n.split_whitespace().next().unwrap_or(n).eq_ignore_ascii_case(spec.trim()))
    {
        return None;
    }
    theme::parse_color(spec)
}

/// What a close-confirmation popup will close when accepted.
#[derive(Debug, Clone, Copy)]
enum CloseTarget {
    /// The active split pane in the shell.
    ShellPane,
    /// The whole active shell tab, splits and all.
    ///
    /// Asked about, like the other two. It used to close on the keypress, which
    /// left F10 the one key in cian that could end a running shell with no
    /// question asked — while Shift+F10, which closes one *pane* of that same
    /// tab, stopped to ask. The bigger loss was the quieter one.
    ShellTab,
    /// The active tab of a file pane.
    FileTab(FocusedPane),
    /// The file open in the editor panel, with unsaved edits in it.
    ///
    /// Only ever raised when it is dirty: three Escs on a clean file just
    /// close it, and asking about work that is already on disk would be a
    /// question with one answer.
    ViewerFile,
}

#[derive(Debug, Clone)]
enum InputKind {
    Rename { original: PathBuf },
    NewFile { parent: PathBuf },
    NewDir { parent: PathBuf },
    /// Naming a shortcut. `path` is the group it lives in; `edit_idx` is set
    /// when renaming an existing one; `group` makes it a folder (no target).
    ShortcutName { path: Vec<usize>, edit_idx: Option<usize>, group: bool },
    ShortcutTarget { path: Vec<usize>, edit_idx: Option<usize>, name: String },
    /// A path typed to jump to (or a file to open).
    JumpPath,
    /// A name to search for, recursively from the current directory.
    FindRecursive,
    /// Text to look for inside the files below the current directory.
    GrepRecursive,
    /// The replacement text for a grep-replace. `paths` are the files the grep
    /// matched and `pattern` the needle it matched them with, so the prompt
    /// only has to ask for the half the user has not typed yet.
    GrepReplaceWith { paths: Vec<PathBuf>, pattern: String },
    /// A directory typed as the destination of a pending copy or move.
    DestPath { op: PendingOp, targets: Vec<PathBuf> },
    /// A password for a zip about to be created. Rendered masked.
    ZipPassword { dest: PathBuf, sources: Vec<PathBuf> },
    /// A new name for a single file being copied/moved into `dest_dir`.
    TransferAs { op: PendingOp, src: PathBuf, dest_dir: PathBuf },
    /// A directory to write a session log into; the file name is generated.
    LogDir,
    /// What this shell tab is for.
    ShellName,
    /// A natural-language description to turn into a shell command via AI.
    AiShellCmd,
    /// A second try at that command. The model answered, the answer missed, and
    /// this is the direction to give it: `description` is what was asked for the
    /// first time and `rejected` is what came back, both sent again so the model
    /// is correcting a draft rather than starting over from a fragment.
    AiShellRefine { description: String, rejected: String },
    /// A filename to save the diff/compare result into. All three renderings are
    /// carried here (the source popup is replaced by the prompt); the format is
    /// picked from the extension the user types — `.html`/`.htm`, `.md`, else
    /// the plain-text form.
    DiffSaveAs { text: String, html: String, md: String },
    /// A name for an archive about to be created from `sources`, in the given
    /// format. The extension is appended if missing.
    CompressName { kind: CompressKind, sources: Vec<PathBuf> },
    /// The password for an encrypted zip about to be extracted. Rendered masked.
    ExtractPassword { archive: PathBuf, members: Vec<String>, dest: PathBuf, strip: String },
    /// Renaming a member (or a whole directory) inside the zip being browsed.
    RenameZipMember { archive: PathBuf, sub: String, from: String, is_dir: bool },
    /// The log message for an `svn commit` of the given paths.
    SvnCommit { paths: Vec<PathBuf> },
    /// A typed local directory to download the given remote files into.
    LocalDestPath { files: Vec<String> },
    /// The chmod mode (octal, e.g. 777; blank = keep) for the `idx`-th pending
    /// upload file to `remote`. Files are prompted one at a time so each can get
    /// its own mode; the collected modes live in `App::scp_upload_modes`.
    UploadChmod { remote: String, idx: usize },
    /// The chmod mode for files just downloaded into `dir` (local, Unix only).
    DownloadChmod { files: Vec<String>, dir: PathBuf },
    /// A bulk-rename pattern (template or `s/re/rep/flags`) for these files.
    BulkRenamePattern { targets: Vec<PathBuf> },
    /// Manual connection (#2), step 1: `user@host[:port]` typed by hand.
    /// `for_scp` is true when a transfer is being set up (vs a plain shell login).
    ManualSshTarget { for_scp: bool },
    /// Manual connection, step 2: the password for the typed server. Rendered
    /// masked.
    ManualSshPass { user: String, host: String, port: u16, for_scp: bool },
    /// A name for a new remote directory (`A`) in the remote pane on `side`.
    RemoteMkdir { side: FocusedPane },
    /// A name for a new empty remote file (`a`) in the remote pane on `side`.
    RemoteTouch { side: FocusedPane },
    /// A new name for the remote entry at `from` (its absolute remote path) in
    /// the remote pane on `side`.
    RemoteRename { side: FocusedPane, from: String },
}

/// The archive format chosen from the right-click "Compress" submenu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CompressKind {
    Zip,
    /// A password-protected (AES-256) zip.
    ZipEnc,
    TarGz,
}

impl InputKind {
    /// Whether the field holds a secret and should be shown as dots.
    fn is_secret(&self) -> bool {
        matches!(self, InputKind::ZipPassword { .. } | InputKind::ExtractPassword { .. } | InputKind::ManualSshPass { .. })
    }

    /// Whether Shift+Enter puts a newline in the field instead of submitting it.
    ///
    /// Only where a paragraph is the honest answer. A filename is one line by
    /// nature and a newline in one is a mistake the field should not make
    /// possible; a description of what you want a command to do is not, and
    /// having to say it without a line break made it a wall of text.
    fn is_multiline(&self) -> bool {
        matches!(
            self,
            InputKind::AiShellCmd | InputKind::AiShellRefine { .. }
        )
    }
}

/// A bookmark: either a leaf (`target` set) or a group/folder (`children` set)
/// that drills into more shortcuts. The two are mutually exclusive.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Shortcut {
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub children: Option<Vec<Shortcut>>,
}

impl Shortcut {
    fn leaf(name: String, target: String) -> Self {
        Self { name, target: Some(target), children: None }
    }
    fn group(name: String) -> Self {
        Self { name, target: None, children: Some(Vec::new()) }
    }
    fn is_group(&self) -> bool {
        self.children.is_some()
    }
    fn target_str(&self) -> &str {
        self.target.as_deref().unwrap_or("")
    }

    /// Convert from the UI-agnostic node the Lua store round-trips.
    fn from_node(n: &cian_lua::shortcuts::Node) -> Self {
        Self {
            name: n.name.clone(),
            target: n.target.clone(),
            children: n.children.as_ref().map(|ch| ch.iter().map(Shortcut::from_node).collect()),
        }
    }

    fn to_node(&self) -> cian_lua::shortcuts::Node {
        cian_lua::shortcuts::Node {
            name: self.name.clone(),
            target: self.target.clone(),
            children: self.children.as_ref().map(|ch| ch.iter().map(Shortcut::to_node).collect()),
        }
    }
}

/// The list of shortcuts at `path` (indices to descend through groups). Empty if
/// the path does not resolve.
fn sc_level<'a>(entries: &'a [Shortcut], path: &[usize]) -> &'a [Shortcut] {
    let mut cur = entries;
    for &i in path {
        match cur.get(i).and_then(|s| s.children.as_deref()) {
            Some(ch) => cur = ch,
            None => return &[],
        }
    }
    cur
}

/// Mutable variant of [`sc_level`].
fn sc_level_mut<'a>(entries: &'a mut Vec<Shortcut>, path: &[usize]) -> Option<&'a mut Vec<Shortcut>> {
    let mut cur = entries;
    for &i in path {
        cur = cur.get_mut(i)?.children.as_mut()?;
    }
    Some(cur)
}

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
struct ShortcutsFile {
    #[serde(default)]
    shortcuts: Vec<Shortcut>,
}

pub struct ShortcutStore {
    pub entries: Vec<Shortcut>,
    pub path: PathBuf,
}

/// Build the request-side [`cian_ai::AiConfig`] from the parsed Lua config.
/// The mapping lives in cian-ai now, because the GUI's engine needs the same
/// one — this is the call site, kept for startup and `:reload`.
pub(crate) fn ai_config_from(config: &cian_lua::Config) -> Option<cian_ai::AiConfig> {
    cian_ai::AiConfig::from_lua(config)
}

impl ShortcutStore {
    /// The Lua file bookmarks are stored in now. Portable-aware: a copy next to
    /// the executable wins for both reading and writing (see [`cian_lua`]).
    pub fn default_path() -> PathBuf {
        cian_lua::config_write_path("shortcuts.lua")
            .unwrap_or_else(|| PathBuf::from("shortcuts.lua"))
    }

    /// A legacy `shortcuts.<ext>` to migrate, resolved the same portable-aware
    /// way as the Lua file so a carried-along old file is still found.
    fn legacy_path(ext: &str) -> Option<PathBuf> {
        cian_lua::config_read_path(&format!("shortcuts.{ext}"))
            .filter(|p| p.exists())
    }

    pub fn load_or_default() -> Self {
        // Prefer the Lua file (portable copy first, then the user dir).
        if let Some(lua) = cian_lua::config_read_path("shortcuts.lua").filter(|p| p.exists()) {
            if let Ok(nodes) = cian_lua::shortcuts::load(&lua) {
                return Self { entries: nodes.iter().map(Shortcut::from_node).collect(), path: Self::default_path() };
            }
        }
        // Otherwise migrate a legacy YAML, then a legacy TOML, writing the Lua
        // copy and leaving the old file in place (a harmless safety net).
        let path = Self::default_path();
        for ext in ["yaml", "toml"] {
            let Some(legacy) = Self::legacy_path(ext) else { continue };
            let Ok(text) = std::fs::read_to_string(&legacy) else { continue };
            let parsed = if ext == "yaml" {
                serde_yml::from_str::<ShortcutsFile>(&text).ok()
            } else {
                toml::from_str::<ShortcutsFile>(&text).ok()
            };
            if let Some(file) = parsed {
                let store = Self { entries: file.shortcuts, path };
                let _ = store.save();
                return store;
            }
        }
        Self { entries: Vec::new(), path }
    }

    pub fn save(&self) -> Result<()> {
        if let Some(parent) = self.path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let nodes: Vec<cian_lua::shortcuts::Node> = self.entries.iter().map(Shortcut::to_node).collect();
        std::fs::write(&self.path, cian_lua::shortcuts::to_lua(&nodes))?;
        Ok(())
    }
}

/// A scrollbar the mouse can take hold of, recorded by the renderer each
/// frame with the geometry the pointer will be measured against.
///
/// The bars were drawn but not remembered, so there was nothing to hit: they
/// reported where you were and could not be used to go anywhere.
#[derive(Debug, Clone, Copy)]
pub(crate) struct ScrollTrack {
    pub(crate) rect: Rect,
    pub(crate) what: ScrollWhat,
    /// Rows (or columns) of content the track stands for.
    pub(crate) total: usize,
    /// How much of it is on screen — the thumb's share of the track.
    pub(crate) shown: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ScrollWhat {
    /// A file listing's cursor.
    Pane(FocusedPane),
    /// The editor panel, down and across.
    ViewerRows,
    ViewerCols,
}

/// Which version-control system a pane's directory belongs to. Both report the
/// same [`cian_core::git::RepoStatus`] display type, so the UI is identical.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Vcs {
    Git,
    Svn,
}

/// A pane's cached VCS status and the directory it was computed for.
struct GitState {
    cwd: PathBuf,
    /// Which VCS the status came from (`None` when the directory is in neither).
    kind: Option<Vcs>,
    status: Option<cian_core::git::RepoStatus>,
}

#[derive(Debug, Default, Clone, Copy)]
struct LayoutRects {
    left: Rect,
    right: Rect,
    shell: Rect,
}

impl LayoutRects {
    /// The rectangle a pane was drawn in this frame.
    fn for_pane(&self, pane: FocusedPane) -> Rect {
        match pane {
            FocusedPane::Left => self.left,
            FocusedPane::Right => self.right,
            FocusedPane::Shell => self.shell,
        }
    }
}

/// Which split a draggable border adjusts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DividerTarget {
    /// The horizontal border between the file panes and the shell panel.
    Main,
    /// The vertical border between the left and right file panes.
    Panes,
    /// A border inside the shell panel's split tree.
    ShellSplit { tab: usize, node: usize },
}

/// A border the user can grab and drag to re-proportion a split. Rebuilt every
/// frame during rendering, since it depends on the current geometry.
#[derive(Debug, Clone, Copy)]
struct Divider {
    /// The band of cells that counts as grabbing this border.
    zone: Rect,
    /// The area being divided; the drag position is mapped into this.
    parent: Rect,
    /// Whether the border moves horizontally or vertically.
    dir: Direction,
    target: DividerTarget,
}

impl Divider {
    /// Convert an absolute mouse position into a percentage for the first
    /// child, clamped so neither side can be squeezed out of existence.
    fn ratio_at(&self, col: u16, row: u16) -> u16 {
        let (pos, start, len) = match self.dir {
            Direction::Horizontal => (col, self.parent.x, self.parent.width),
            Direction::Vertical => (row, self.parent.y, self.parent.height),
        };
        if len == 0 {
            return 50;
        }
        let offset = pos.saturating_sub(start).min(len);
        let pct = (offset as u32 * 100 / len as u32) as u16;
        pct.clamp(MIN_SPLIT_PCT, 100 - MIN_SPLIT_PCT)
    }
}

/// Neither side of a split may shrink below this share of its parent, so a
/// border can never be dragged far enough to make a pane unusable.
const MIN_SPLIT_PCT: u16 = 15;

/// How often the panes are checked against the filesystem. Long enough to be
/// invisible in cost, short enough that a file appearing feels immediate.
const WATCH_INTERVAL: Duration = Duration::from_millis(1200);

/// How many copy/move destinations to remember.
const DEST_HISTORY_CAP: usize = 15;

/// How long an operation flash stays visible.
const FLASH_SECS: f32 = 0.45;

/// Default transition length. Long enough to read as motion, short enough that
/// it never gets in the way of fast keyboard work.
const DEFAULT_ANIM_MS: u64 = 150;

/// A layout transition in flight.
///
/// Transitions are *purely visual*: PTYs keep their old size for the duration
/// and are resized exactly once, when the transition lands. Resizing a PTY per
/// frame would send a SIGWINCH storm to the shell and make it reflow a dozen
/// times, which looks far worse than the animation looks good.
#[derive(Debug, Clone, Copy)]
struct Anim {
    kind: AnimKind,
    start: Instant,
    dur: Duration,
}

#[derive(Debug, Clone, Copy)]
enum AnimKind {
    /// A surface growing to fill the window, or shrinking back out of it.
    Zoom { from: Rect, to: Rect },
    /// One shell split pane growing to fill the shell panel (Shift+F12), or
    /// shrinking back into its slot. Like `Zoom`, but the backdrop keeps the
    /// splits so the pane visibly grows out of them.
    PaneZoom { from: Rect, to: Rect },
    /// A split's ratio easing between two values — used both when a split is
    /// created (the new pane grows in) and when one is closed (it shrinks away).
    Ratio { target: DividerTarget, from: u16, to: u16 },
}

impl Anim {
    /// Eased 0.0..=1.0 position through the transition.
    fn progress(&self) -> f32 {
        if self.dur.is_zero() {
            return 1.0;
        }
        let t = (self.start.elapsed().as_secs_f32() / self.dur.as_secs_f32()).clamp(0.0, 1.0);
        // Ease-out cubic: quick to start, settling gently. Reads as "snappy"
        // rather than "slow" at these durations.
        1.0 - (1.0 - t).powi(3)
    }

    fn done(&self) -> bool {
        self.start.elapsed() >= self.dur
    }
}

/// Linear interpolation between two rects at eased position `t`.
fn lerp_rect(a: Rect, b: Rect, t: f32) -> Rect {
    let f = |x: u16, y: u16| -> u16 {
        (x as f32 + (y as f32 - x as f32) * t).round().max(0.0) as u16
    };
    Rect {
        x: f(a.x, b.x),
        y: f(a.y, b.y),
        width: f(a.width, b.width).max(1),
        height: f(a.height, b.height).max(1),
    }
}

/// Rendering overrides applied while a transition is in flight.
#[derive(Debug, Default, Clone, Copy)]
struct AnimOverride {
    /// Use this ratio instead of the divider's stored one.
    ratio: Option<(DividerTarget, u16)>,
    /// Leave PTY sizes alone; they are applied once the transition lands.
    freeze_pty: bool,
    /// Draw the shell's split panes even when one is flagged maximized — used
    /// while a pane-zoom transition floats the growing pane above the splits.
    show_splits: bool,
}

impl AnimOverride {
    /// The ratio to render `target` at: the override if it applies, else the
    /// stored value clamped to a usable range.
    fn ratio_for(&self, target: DividerTarget, stored: u16) -> u16 {
        match self.ratio {
            Some((t, r)) if t == target => r,
            _ => stored.clamp(MIN_SPLIT_PCT, 100 - MIN_SPLIT_PCT),
        }
    }
}

/// Files being dragged from one pane to another.
///
/// cian cannot take part in the OS's drag and drop — a console application has
/// no window to be a drag source or target — but it owns the mouse events
/// inside its own surface, so dragging between its panes works.
#[derive(Debug, Clone)]
struct FileDrag {
    from: FocusedPane,
    paths: Vec<PathBuf>,
    /// Where the pointer is now, so the drop target can be highlighted.
    over: Option<FocusedPane>,
    /// True once the pointer has actually moved; a press and release without
    /// motion is a click, not a drag.
    moved: bool,
    /// The entry index the drag started on, kept so a drop can tell where the
    /// gesture began.
    anchor: usize,
}

pub struct App {
    pub left: PaneTabs,
    pub right: PaneTabs,
    pub shell: ShellPane,
    pub focused: FocusedPane,
    pub mode: Mode,
    pub command_buffer: String,
    /// Where the caret sits in [`Self::command_buffer`], as a **char** index
    /// (CJK is one char and two columns; the edit helpers all count chars).
    ///
 /// The `:` line had no cursor at all until it grew at the end
    /// and shrank from the end, and a mistyped path had to be backspaced away
    /// in full. The window's `:` is an `<input>` and had every one of these
    /// for free, which is how a difference this large stayed invisible —
    /// `parity.py` reads the words on screen, not what a key does.
    pub command_cursor: usize,
    /// `:mirror` — the other pane makes the same move this one makes.
    ///
    /// Into `docs/2026/` on the left takes the right side into its own
    /// `2026/`; stepping up a level steps both up. A jump with no relation to
    /// where the pane was (`:cd /var/log`) has no "same move" to make, and a
    /// target that does not exist is **said rather than silently skipped** —
    /// his call, and the right one: a mirror that quietly stops looks exactly
    /// like a mirror that broke.
    pub mirror: bool,
    /// The `:` lines already run, newest last, for ↑ and ↓.
    ///
    /// **This session only.** `state.toml` remembers directories and marks;
    /// a command history on disk is a record of what was typed, and typing it
    /// again is cheap next to explaining why a machine kept it.
    pub command_history: Vec<String>,
    /// Where ↑ has walked back to, and the line that was being typed when it
    /// started — so ↓ can come back to it.
    pub command_hist_at: Option<usize>,
    pub command_draft: String,
    /// In-progress text for [`Mode::Filter`].
    pub filter_buffer: String,
    pub message: Option<String>,
    pub last_file_pane: FocusedPane,
    pub should_quit: bool,
    pub visual_anchor: Option<usize>,
    clipboard: Option<arboard::Clipboard>,
    popup: Popup,
    layout_rects: LayoutRects,
    /// Percentage of the window given to the file panes; the shell gets the
    /// rest. Adjusted by dragging the border between them.
    main_pct: u16,
    /// Percentage of the file-pane area given to the left pane.
    panes_pct: u16,
    /// Draggable borders for the current frame, rebuilt during rendering.
    dividers: Vec<Divider>,
    /// `(tab, leaf, outer rect, inner PTY rect)` for each shell split pane on
    /// screen, so a click can land on the pane under the pointer and a drag can
    /// map to a terminal cell.
    shell_leaves: Vec<(usize, usize, Rect, Rect)>,
    /// Clickable tab-label rects, rebuilt each frame: which pane's strip, the
    /// tab index, and where it sits, so a tab can be switched with the mouse.
    tab_rects: Vec<(FocusedPane, usize, Rect)>,
    /// Clickable column-header rects (`Name`/`Size`/`Date`), rebuilt each
    /// frame; a click sorts by that column, a repeat flips the direction.
    sort_rects: Vec<(FocusedPane, cian_core::SortKey, Rect)>,
    /// Clickable path-segment rects on the active tab's title (a breadcrumb).
    /// The `usize` is how many trailing components to strip from the cwd.
    crumb_rects: Vec<(FocusedPane, usize, Rect)>,
    /// The ◀ / ▶ history arrows at the head of each pane title; the bool is
    /// true for forward.
    nav_rects: Vec<(FocusedPane, bool, Rect)>,
    /// Member list of the archive being browsed (`Enter` on a zip/tar),
    /// cached so navigation inside it does not re-scan — see [`arcview`].
    archive_cache: Option<arcview::ArchiveCache>,
    /// Show the invisible characters in the viewer: a trailing space, an
    /// ideographic space, a tab. Off by default (they are noise while reading)
    /// and turned on for the pass where they matter — `:ws`, or the toggles.
    show_ws: bool,
    /// The column ruler and the crosshair on the cursor's line and column.
    /// On by default: knowing which column you are in is most of what a fixed
    /// -width record is about, and counting them by eye is what the ruler
    /// exists to stop.
    show_ruler: bool,
    /// Cursor-follow preview (`:preview`): while on, the shell panel's area
    /// previews the file under the cursor whenever a file pane has focus.
    preview_on: bool,
    /// The loaded preview, cached by path (see [`preview::PreviewState`]).
    preview: Option<preview::PreviewState>,
    /// Protocol state for a previewed image, separate from the F3 popup's
    /// `img_proto` (which is cleared whenever that popup is closed).
    preview_gfx: Option<(PathBuf, ratatui_image::protocol::StatefulProtocol)>,
    /// Ask the main loop to wipe the terminal before the next frame.
    ///
    /// Terminal graphics (kitty / iTerm2 / sixel) paint into a layer the cell
    /// buffer does not model, so ratatui's damage tracking has no reason to
    /// repaint over a picture — leaving it stuck on screen above whatever came
    /// next. Every place an image stops being shown sets this, and the loop
    /// pays for one full clear exactly then.
    full_clear: bool,
    /// Ask the main loop to repaint every cell — without wiping the screen.
    ///
    /// The weaker half of [`App::full_clear`], and the one nearly everything
    /// actually wanted. A popup opening or closing needs the surface painted
    /// again, because a glyph whose ink overhangs its cell leaves the overhang
    /// behind (see [`App::popup_shape`]); it does not need the screen blanked
    /// first. It was blanking it anyway, and `Terminal::clear` is expensive in
    /// a way that shows: it asks the terminal where the cursor is and waits for
    /// the reply, wipes every cell, then writes the whole surface back. On a
    /// large window that last write is tens of kilobytes and the terminal
    /// paints it as it arrives — so every popup, `c` to copy included, flashed
    /// black and filled back in. Repainting over what is already there has no
    /// blank moment to see.
    full_repaint: bool,
    /// Terminal-graphics capability, when the terminal answered the startup
    /// query with a real protocol (kitty / iTerm2 / sixel). `None` falls back
    /// to the half-block cell renderer — including always in tests, which
    /// never query a terminal.
    gfx_picker: Option<ratatui_image::picker::Picker>,
    /// The decoded image + protocol state for the open image preview, keyed by
    /// path so a new image re-decodes. Lives outside `Popup` because the
    /// protocol state is neither `Debug` nor comparable.
    img_proto: Option<(PathBuf, ratatui_image::protocol::StatefulProtocol)>,
    /// The terminal advertised an image protocol and then would not draw with
    /// it. Set once and kept: it fails every frame, and half-blocks are a
    /// worse picture rather than no picture.
    gfx_failed: bool,
    /// The context menu's on-screen rect (inner area), for clicking its items.
    menu_rect: Rect,
    /// Parent context menus stashed while a submenu is open, so Esc/← drills
    /// back up instead of closing everything.
    menu_stack: Vec<Popup>,
    /// The viewer's text body rect, for mapping a mouse click to a line.
    /// `:key` — report every keystroke as cian received it, for finding out
    /// whether a binding is broken or the terminal simply never sent the key.
    /// The viewer's other open files. The active one is `popup`; these are the
    /// rest, in order, with `viewer_tab_idx` saying where the active one sits
    /// among them. Whole `Popup::Viewer` values, so a tab keeps its cursor,
    /// its folds and its unsaved edits while another is on screen.
    viewer_tabs: Vec<Popup>,
    viewer_tab_idx: usize,
    /// The other half of a split viewer: a whole second `Popup::Viewer`, drawn
    /// beside the first. `viewer_split_lr` says which way they are stacked and
    /// `viewer_split_focus` which one the keyboard is pointed at.
    viewer_split: Option<Box<Popup>>,
    viewer_split_lr: bool,
    viewer_split_focus: bool,
    /// The viewer put aside while a menu — or something the menu opened — is on
    /// screen, so choosing "ask the AI about this" does not throw away the file
    /// (and its unsaved edits) that the question was about.
    viewer_return: Option<Box<Popup>>,
    /// `=` in a split: the two halves compared, one mark per line of each.
    /// Recomputed whenever either buffer moves on, so it stays true while both
    /// are being edited — which is the whole point of doing it here rather
    /// than in a diff window.
    viewer_diff: Option<Box<ViewerDiff>>,
    /// What was last yanked in the viewer, kept inside cian as well as on the
    /// system clipboard. A machine reached over SSH often has no clipboard
    /// service at all, and copy-and-paste within one file should not depend on
    /// one being there.
    yank: Option<String>,
    /// Temp files that came out of an archive, and where they came from.
    /// Keyed by the temp path so a tab keeps its origin across a switch —
    /// saving one writes it back into the zip rather than leaving the edit in
    /// a temporary file nobody will look at again.
    arc_edits: std::collections::HashMap<PathBuf, (PathBuf, String)>,
    key_probe: bool,
    /// The message was raised by the last keystroke, rather than left over
    /// from an earlier one. Only a fresh message may take a footer.
    message_fresh: bool,
    /// Whether the terminal accepted the enhanced-keyboard request at startup.
    /// Reported by `:key`, because it is the first thing to suspect when every
    /// Ctrl combination goes quiet at once.
    kbd_enhanced: bool,
    /// Whether the "your IME is on" note has been made for the run of keys
    /// currently arriving. Cleared by the first key an input method could not
    /// have produced. See [`App::note_ime_is_on`].
    ime_warned: bool,
    /// Whether notepad style is in the middle of a run of typed characters,
    /// for coalescing them into one undo step. See `notepad_editor_key`.
    notepad_typing: bool,
    /// Which grammar the editor panel answers to. See [`EditStyle`].
    ///
    /// Live, and on `App` rather than on the panel: it is a property of who is
    /// sitting at the keyboard, not of the file they happen to have open, so it
    /// must not reset when the panel closes. `T` flips it; `init.lua` sets the
    /// one a machine starts with.
    edit_style: EditStyle,
    /// The viewer's bordered frame, whose top row holds the tab arrows.
    viewer_frame: Rect,
    viewer_rect: Rect,
    /// Where the viewer's outline column was drawn, so a click on an entry can
    /// jump to it. Zero-width when the column is not showing.
    outline_rect: Rect,
    /// Where each of the viewer's tabs was drawn in its title bar, so one can
    /// be clicked. Rebuilt every frame.
    viewer_tab_rects: Vec<(Rect, usize)>,
    /// Where the viewer's ✕ button was drawn, so a click can find it.
    viewer_close_rect: Rect,
    /// vi's marks — `ma` here, `'a` back — kept per file, so a mark set in
    /// one is not jumped to in another.
    vim_marks: std::collections::HashMap<(PathBuf, char), (usize, usize)>,
    /// Where the cursor was before each far jump (`G`, a search, a mark), and
    /// how far back through them `Ctrl+O` has walked.
    vim_jumps: Vec<(PathBuf, usize, usize)>,
    vim_jump_at: usize,
    /// The keys of the last change, replayed by `.`. Recorded while a command
    /// that alters the file is being typed — including what was typed into
    /// the editor, which is most of what `.` is for.
    vim_last_change: Option<Vec<KeyEvent>>,
    /// `m`, `'` or a backtick, waiting for the letter that names the mark.
    vim_mark_wait: Option<char>,
    /// True while `.` is replaying, so the replay is not recorded as itself.
    vim_replaying: bool,
    /// The terminal font size cian last asked for — see `font.rs`.
    font_level: i64,
    /// Which pane the viewer is docked in, when `Enter` opened it there
    /// rather than over the whole window. The viewer is the same viewer
    /// either way — it is only drawn somewhere smaller, and the pane it is
    /// docked in gets its listing back when the file closes.
    viewer_dock: Option<FocusedPane>,
    vim_recording: Option<Vec<KeyEvent>>,
    vim_obj: Option<char>,
    vim_wait: Option<char>,
    vim_last_find: Option<(char, char)>,
    /// `r` waiting for the character to stamp in, with the count it was given
    /// (`3rx` overwrites three).
    vim_replace: Option<usize>,
    /// A heavy preview waiting for the cursor to settle: what it is for, and
    /// when it was first asked for.
    preview_wanted: Option<(PathBuf, std::time::Instant)>,
    /// A picture being decoded on another thread, and the file it is for.
    ///
    /// Decoding is nearly all of the cost of showing one — several megabytes
    /// of PNG unpacked whole before anything can be scaled — and doing it
    /// while drawing a frame takes that time out of the interface. The cursor
    /// stopped dead on every large image.
    preview_decode: Option<(PathBuf, std::sync::mpsc::Receiver<Option<image::DynamicImage>>)>,
    /// The scrollbars on screen, for the mouse to grab.
    scroll_tracks: Vec<ScrollTrack>,
    /// The bar being dragged, so the pointer keeps it after leaving the track.
    scroll_drag: Option<ScrollWhat>,
    /// Consecutive Escs pressed in the panel with nothing left to peel off.
    /// One is a mistake, three in a row is a decision — and `:q!` is a lot to
    /// type when the answer is "get me out of here".
    viewer_escapes: u8,
    /// Which key that run is made of, so Esc and Backspace count separately.
    viewer_escape_key: Option<crossterm::event::KeyCode>,
    /// Whether the system clipboard actually took the last thing yanked.
    ///
    /// Writing it can fail — another program holding the pasteboard, a
    /// machine with no clipboard service at all — and the failure used to be
    /// discarded, which left `p` preferring a *stale* clipboard over the text
    /// just copied. The copy looked like it had worked and the paste produced
    /// something else entirely.
    yank_on_clipboard: bool,
    /// The two halves of a split, as drawn: clicking the one not in focus
    /// crosses to it.
    viewer_half_rects: [Rect; 2],
    /// The viewer's line-number gutter width, so a click maps to a char column.
    viewer_gutter: u16,
    /// Clickable regions of whatever popup is on screen, rebuilt every frame by
    /// `draw_popup`, so dialogs and pickers can be driven entirely by mouse.
    popup_zones: Vec<PopupZone>,
    /// The last copy/move that failed on a permission error, kept so a Windows
    /// user can retry it elevated. `(op, sources, destination dir)`.
    pending_elevation: Option<(PendingOp, Vec<PathBuf>, PathBuf, Conflict)>,
    /// The active shell pane's slot rect, stashed on pane-zoom so the shrink
    /// back knows where to land (the split rects are gone while zoomed).
    pane_zoom_return: Option<Rect>,
    /// Wall-clock start, used to phase the slow "recording" border pulse.
    started: Instant,
    /// The local side of an SFTP transfer being set up, carried through the SSH
    /// host/user picker: `(direction, files to upload, local save dir)`.
    scp_dir: Option<(ScpDir, Vec<PathBuf>, PathBuf)>,
    /// SFTP connection backing a remote pane, per file-pane side (Left=0,
    /// Right=1). Set while that pane is browsing a host; cleared on leave.
    remote_targets: [Option<(cian_scp::Target, String)>; 2],
    /// A pending remote mutation (mkdir/touch/rename/delete): which side to
    /// re-list, and the result message channel.
    #[allow(clippy::type_complexity)]
    remote_mut: Option<(FocusedPane, std::sync::mpsc::Receiver<Result<String, String>>)>,
    /// A remote-pane directory listing in flight, tagged with the side it fills.
    remote_pane_ls: Option<(FocusedPane, RemoteLsRx)>,
    /// A remote file being downloaded to a temp path so `F3` can view it.
    remote_view: Option<RemoteView>,
    /// 比べるために落としている最中のもの、と落とした複製。
    remote_diff: Option<RemoteDiff>,
    /// 「大きいけど落とすか」に答えたかどうかと、答えを待っている2つ。
    diff_fetch_agreed: bool,
    diff_fetch_pending: Option<(cian_core::Entry, cian_core::Entry)>,
    /// 差分を閉じたら消す複製（`dismiss_to_viewer` が見る）。
    diff_temps: Vec<PathBuf>,
    /// Runtime overrides for two config options, flipped from the toggles menu
    /// (`T`). `None` = follow init.lua; `Some(v)` = the user's live choice.
    notify_runtime: Option<bool>,
    verify_runtime: Option<bool>,
    /// Files opened in the viewer this session, most-recent first, for the recent
    /// entries in the file finder (`:files` / `:recent`).
    recent_files: Vec<PathBuf>,
    /// Local temp files opened from a remote pane (F3), mapped to where they came
    /// from, so saving one uploads it back. `(target, remote absolute path)`.
    remote_edits: std::collections::HashMap<PathBuf, (cian_scp::Target, String)>,
    /// A remote pane side to re-list once the running op finishes (e.g. after an
    /// upload landed files on it), since a synthetic listing does not auto-refresh.
    remote_refresh: Option<FocusedPane>,
    /// An SFTP transfer whose remote path is being entered, if any.
    scp_pending: Option<ScpPending>,
    /// Per-file chmod modes collected while prompting an upload one file at a
    /// time (index-aligned with `scp_pending.locals`).
    scp_upload_modes: Vec<Option<u32>>,
    /// The server connection being browsed for a download, reused for the
    /// directory listings and the transfer itself.
    scp_target: Option<(cian_scp::Target, String)>,
    /// A pending remote directory listing: the worker sends `(cwd, entries)` or
    /// an error message. Polled from the main loop.
    remote_ls: Option<RemoteLsRx>,
    /// Time and row of the last left-click in a file pane, to detect a
    /// double-click (which activates the entry).
    last_click: Option<(Instant, u16)>,
    /// An in-progress or finished text selection in a shell pane (its own
    /// selection, since cian holds the mouse the terminal would otherwise use).
    shell_sel: Option<ShellSel>,
    /// The border currently being dragged, if any.
    drag: Option<Divider>,
    /// Files picked up by the mouse and not yet dropped.
    file_drag: Option<FileDrag>,
    /// Directories recently copied or moved into, most recent first.
    dest_history: Vec<PathBuf>,
    /// Files awaiting a paste (see [`FileClipboard`]).
    file_clip: Option<FileClipboard>,
    /// Pane to briefly highlight after an operation landed there, and when it
    /// started. Makes it obvious *where* a copy/move/delete took effect.
    flash: Option<(FocusedPane, Instant)>,
    /// Layout transition in flight, if any.
    anim: Option<Anim>,
    /// Work to run when the current transition finishes (e.g. actually closing
    /// the pane that just finished shrinking away).
    anim_then: Option<PendingClose>,
    /// When the recording border last pulsed. State rather than a loop-local
    /// because both event loops — the terminal one and the windowed one — run
    /// the same `tick_background`, and the throttle has to survive between
    /// their turns.
    last_pulse: Instant,
    /// The last "still blank" second written to the log, so each is said once.
    blank_said: u64,
    /// What was on top last frame, and how far it was scrolled.
    ///
    /// A popup covers cells it does not own, and every renderer under cian
    /// repaints only what changed. When one opens, closes or scrolls, what
    /// changed is "most of the screen, in a way the cell diff cannot always
    /// see" — a glyph whose ink overhangs its cell leaves the overhang behind,
    /// and the leftovers pile up as white blocks along the lines and stay on
    /// the panes after the popup has gone. So the frame that changes a popup
    /// asks for the whole surface to be repainted, which is cheap once and
    /// exact.
    popup_shape: Option<(std::mem::Discriminant<Popup>, usize)>,
    /// 画面の下にある行が何行だったか。行数が変わると、上の枠が1行ずれる。
    /// ずれた分の古い字が残る端末があるので、変わったフレームで全部を塗り直す。
    bottom_lines: Option<u16>,
    /// Transition length; zero disables animation.
    anim_dur: Duration,
    /// The focused surface's rect from before it was zoomed.
    ///
    /// While zoomed, `layout_rects` describes the zoomed layout — the focused
    /// surface fills the window and the others are empty — so the rect to
    /// shrink back into is not recoverable from it and has to be kept.
    zoom_return: Option<Rect>,
    /// Show the contextual key-hint bar.
    show_key_hints: bool,
    /// How fast a transfer to or from a server may go, in bytes a second.
    ///
    /// `None` is "as fast as the link allows", which is the default and the
    /// wrong answer on somebody else's network in the middle of the day. Set
    /// with `cian.set_option("transfer_limit", "2M")` or `:limit 2M`.
    transfer_limit: Option<u64>,
    /// The active theme's preset name (e.g. "dracula"), or "custom" when the
    /// config tweaked colors past any named preset. Drives the `:theme` picker's
    /// initial highlight and the status readout.
    theme_name: String,
    /// Interface language for the key manual (Japanese by default).
    lang: Lang,
    /// Language for the key manual and the right-click menu specifically —
    /// `menu_lang` overrides `lang` for those two surfaces; else follows `lang`.
    menu_lang: Lang,
    /// Whether init.lua named `menu_lang` outright.
    ///
    /// If it did, it keeps it: switching languages from the menu moves
    /// everything else and leaves those two surfaces where they were asked to
    /// be. If it did not, they follow — which is what "switch to English" has
    /// to mean, and did not: the menu that the switch was chosen *from* stayed
    /// in Japanese, because it reads `menu_lang` and only `lang` was moved.
    menu_lang_pinned: bool,
    /// Cached git status per file pane `[left, right]`, recomputed when the
    /// pane's directory changes or on an explicit refresh.
    git: [Option<GitState>; 2],
    /// Cached free/total disk space of each file pane's mount `[left, right]`,
    /// refreshed alongside `git` when the pane's directory changes or after a
    /// file operation. `Some(cwd, None)` remembers a mount that could not be
    /// queried, so we don't re-probe it every frame.
    disk: [Option<(PathBuf, Option<cian_core::disk::Usage>)>; 2],
    /// A command to type into the shell once it is ready. Needed because the
    /// PTY spawns on a background thread, so the shell may not exist yet at
    /// the moment the user picks a connection.
    pending_shell_input: Option<String>,
    /// A target path chosen for a shortcut being added from somewhere other
    /// than the file cursor (e.g. the history list), consumed by the name step.
    pending_shortcut_target: Option<String>,
    /// A password waiting for ssh to ask for it. See [`PendingAuth`].
    pending_auth: Option<PendingAuth>,
    /// A copy/move/delete running on a worker thread.
    op_job: Option<OpJob>,
    /// Operations waiting for the running one to finish, oldest first.
    op_queue: std::collections::VecDeque<QueuedOp>,
    /// The progress popup was dismissed (`b`/Enter) to keep working while the
    /// op runs; the status line carries a chip instead. Reset when the queue
    /// drains.
    op_bar_hidden: bool,
    /// A recursive search running on a worker thread.
    find_job: Option<FindJob>,
    /// The grep-results popup stashed while viewing one hit in F3, so Esc from
    /// the viewer returns to the list rather than closing everything.
    find_return: Option<Box<Popup>>,
    /// AI helper config from `cian.ai{...}`; `None` disables every AI feature.
    ai: Option<cian_ai::AiConfig>,
    /// Whether the AI helper actually works (python + packages + sign-in),
    /// probed once on a background thread at startup and cached. `None` until
    /// the probe lands (treated as "not ready yet" — the AI menu stays hidden).
    ai_ready: Option<bool>,
    /// The in-flight AI availability probe (see [`App::spawn_ai_probe`]). Polled
    /// from the main loop; the check must never block the UI thread — it spawns
    /// python, which can take seconds on the first run.
    ai_probe: Option<std::sync::mpsc::Receiver<bool>>,
    /// When the app started, for the brief "starting up" splash.
    startup_at: Instant,
    /// A pending AI request running on a worker thread.
    ai_job: Option<AiJob>,
    /// Which way the input-method switch is currently thrown (`None` until
    /// the first sync). See `ime.rs`.
    ime_on: Option<bool>,
    /// A pending `:searchfiles` corpus search — its (name, path) hits, or an
    /// error — to panelize into the active pane when it lands.
    #[allow(clippy::type_complexity)]
    /// Past AI conversations this session, newest first, for the history
    /// picker (`Ctrl+R` in the chat). Each is a transcript plus the backend it
    /// spoke to, so reopening one still routes follow-ups correctly.
    ai_history: Vec<ai::StoredChat>,
    /// The chat transcript's on-screen body rect, the effective scroll offset,
    /// and the flat wrapped lines — rebuilt each frame so a mouse drag can map
    /// to a line range and copy it.
    ai_rect: Rect,
    ai_scroll: usize,
    ai_lines: Vec<String>,
    /// Images pasted into the open chat (Ctrl+V), as paths to temp PNGs. Sent
    /// with the next question and cleared then; also cleared on a new chat.
    chat_attachments: Vec<std::path::PathBuf>,
    /// The conversation so far, handed to the next chat request.
    ///
    /// Set where the question is typed and taken where it is sent, the same
    /// way `chat_attachments` is — `ai_request` cannot read it off the popup
    /// itself, because by then the new question has already been pushed onto
    /// the transcript and would be sent twice.
    ///
    /// **The transcript used to go nowhere.** `cian_ai::chat` sent `[system,
    /// user]`, so the six exchanges on screen were six unrelated questions and
    /// the second one was answered by something that had not heard the first.
    chat_prior: Vec<cian_ai::Turn>,
    /// The rename-review list body rect, stashed so a click can map to a row.
    rename_rect: Rect,
    /// The dupe-review list body rect, for the same reason.
    dupe_rect: Rect,
    /// A running duplicate scan, delivering its groups when finished.
    dupes_job: Option<std::sync::mpsc::Receiver<Vec<Vec<PathBuf>>>>,
    diff_job: Option<DiffJob>,
    /// When the panes were last checked against the filesystem.
    last_watch: Instant,
    /// Per-pane background overrides, indexed by [`Self::bg_slot`].
    /// Session-only: deliberately not persisted.
    pane_bg: [Option<Color>; 2],
    /// Per-pane theme override (#8) by preset name, indexed [left, right]. `None`
    /// follows the whole-app theme. Session-only.
    pane_theme: [Option<String>; 2],
    last_search_query: Option<String>,
    pub shortcuts: ShortcutStore,
    /// User-defined macros loaded from `macro.lua` (portable-aware).
    macros: Vec<cian_lua::macros::Macro>,
    /// Why `macro.lua` failed to load, if it did — shown when the menu is empty.
    macro_error: Option<String>,
    /// A layout macro currently building itself out across ticks.
    macro_run: Option<macro_run::MacroRun>,
    /// File/step-counter settings from `count.lua` (portable-aware).
    count_opts: cian_core::count::Options,
    /// A running count, delivering its report when finished.
    count_job: Option<std::sync::mpsc::Receiver<cian_core::count::Report>>,
    /// A disk-usage analysis in flight (its directory + the sized children).
    du_job: Option<std::sync::mpsc::Receiver<(PathBuf, Vec<cian_core::du::DuEntry>)>>,
    /// The file finder's tree walk, running while its picker is already open.
    file_scan: Option<crate::palette::FileScan>,
    /// A file the user asked to edit; the main loop suspends the TUI, runs the
    /// external editor, and restores. See [`crate::edit`].
    pending_edit: Option<edit::PendingEdit>,
    /// Reversible operations, newest last; `u` undoes the last one.
    undo_stack: Vec<UndoAction>,
    /// What `Ctrl+Y` / `:redo` would put back. Emptied by any new action, as
    /// a redo chain is everywhere else.
    redo_stack: Vec<UndoAction>,
    pending_g: bool,
    /// When true, only the focused surface is drawn, filling the window.
    pub zoomed: bool,
    /// When CIAN_DEBUG_KEYS is set, show each shell keypress in the status bar.
    debug_keys: bool,
    config: Config,
    /// User keymap overrides: plain character keys (no Ctrl) the user bound via
    /// `cian.set_keymap`. Only contains entries the user set; everything else
    /// falls through to the built-in defaults.
    keymap: HashMap<(char, KeyModifiers), Action>,
}


/// Hand something to whatever the desktop opens it with. The three-way
/// platform split lives in `cian-core`, so the GUI's engine shares it.
fn os_open(target: impl AsRef<std::ffi::OsStr>) -> Result<()> {
    cian_core::proc::open_with_desktop(target)?;
    Ok(())
}

/// The file cian writes runtime preferences to (theme, and room for more
/// later). It sits with the other config in the portable dir or `~/.config/cian`
/// and is managed by cian, not hand-edited — `:theme` keeps it in sync.
/// Remembered UI state lives in cian-lua, beside the config paths it uses.
/// The GUI's engine remembers the same things in the same file — a look chosen
/// in one and not the other would be two programs.
pub(crate) use cian_lua::{state_get, state_set};
// The two pure ones are used only by the tests that pin their behaviour down;
// naming them here as well would be an unused import in every other build.
#[cfg(test)]
pub(crate) use cian_lua::{state_get_in, state_with};

/// The theme name saved from a previous session's `:theme`, if any. Applied at
/// startup on top of init.lua so a chosen theme survives a restart.
fn load_saved_theme() -> Option<String> {
    state_get("theme")
}

/// Persist the chosen whole-app theme so the next launch keeps it.
///
/// **書けなかったら言う。** 何も表示しないと、「選んだのに次の起動で戻る」が
/// 起きたときに、書けていないのか読めていないのかが分からない
/// 返すのはメッセージの一行で、呼ぶ側が状態行に混ぜる。
pub(crate) fn save_theme_pref(name: &str) -> Option<String> {
    state_set("theme", name).err()
}

// `os_reveal` / `os_open_with` / `os_properties` moved to `cian_core::os`.
// The windowed engine had written its own `revealos` — one verb with two
// implementations, and the copies had drifted: the engine's built Explorer's
// argument with `Command::arg`, which mis-quotes a path holding a space, so
// reveal silently showed Documents from a OneDrive Desktop. Both call the one
// implementation now.

/// The user's home directory: `$HOME`, or `$USERPROFILE` on Windows.
fn home_dir() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .map(PathBuf::from)
}

/// Expand `~`, `$VAR`/`${VAR}` and `%VAR%` in a typed path.
///
/// A path is usually typed after copying it from somewhere, and the somewhere
/// is often a shell or an Explorer address bar, where these forms are normal.
/// Parse a `-n N` argument (or the bare `-N` shorthand `head`/`tail` accept).
fn parse_dash_n(args: &[&str]) -> Option<usize> {
    let mut it = args.iter().copied();
    while let Some(a) = it.next() {
        if a == "-n" {
            return it.next().and_then(|v| v.parse().ok());
        }
        // `-20` shorthand.
        if let Some(num) = a.strip_prefix('-') {
            if let Ok(n) = num.parse::<usize>() {
                return Some(n);
            }
        }
    }
    None
}

/// Pull a host name out of a terminal title like `user@host: ~/dir`, for a
/// log file name. Returns a filesystem-safe token, or None if there's no `@`.
fn host_from_title(title: &str) -> Option<String> {
    let after_at = title.split('@').nth(1)?;
    // The host runs up to the first `:`, space, or slash.
    let host: String = after_at
        .chars()
        .take_while(|c| !matches!(c, ':' | ' ' | '/' | '\t'))
        .filter(|c| c.is_alphanumeric() || matches!(c, '.' | '-' | '_'))
        .collect();
    if host.is_empty() {
        None
    } else {
        Some(host)
    }
}

/// Reverse the cells covered by a shell selection, so the drag is visible. The
/// selection is linear (like a terminal's): from the anchor to the end in
/// reading order, whole rows in between.
fn highlight_shell_selection(f: &mut Frame, sel: &ShellSel) {
    let inner = sel.inner;
    if inner.width == 0 || inner.height == 0 {
        return;
    }
    let (a, b) = (sel.anchor, sel.end);
    let (start, end) = if (a.0, a.1) <= (b.0, b.1) { (a, b) } else { (b, a) };
    let buf = f.buffer_mut();
    for gr in start.0..=end.0 {
        let first = if gr == start.0 { start.1 } else { 0 };
        let last = if gr == end.0 { end.1 } else { inner.width.saturating_sub(1) };
        for gc in first..=last {
            let x = inner.x + gc;
            let y = inner.y + gr;
            if let Some(cell) = buf.cell_mut((x, y)) {
                cell.set_style(Style::default().add_modifier(Modifier::REVERSED));
            }
        }
    }
}

/// Map an on-screen `(col, row)` to a `(grid_row, grid_col)` inside `inner`,
/// clamped to the area — for translating a mouse position to a terminal cell.
fn grid_pos(inner: Rect, col: u16, row: u16) -> (u16, u16) {
    let gr = row.saturating_sub(inner.y).min(inner.height.saturating_sub(1));
    let gc = col.saturating_sub(inner.x).min(inner.width.saturating_sub(1));
    (gr, gc)
}

/// Quote a path for a POSIX shell (single quotes, with the usual `'\''`
/// escape). On Windows the shell is usually PowerShell or cmd, whose quoting
/// differs, but a path with no odd characters passes through either way and
/// this at least keeps spaces together.
///
/// Deliberately not `cian_scp::shell_quote`, which quotes unconditionally. The
/// result here is spliced into a command line the user reads and edits (`%f`,
/// `%d`), so an ordinary path is left bare rather than dressed in quotes it
/// does not need.
fn shell_quote(s: &str) -> String {
    if s.is_empty() {
        return String::new();
    }
    if s.chars().all(|c| c.is_alphanumeric() || "._-/:\\".contains(c)) {
        return s.to_string();
    }
    format!("'{}'", s.replace('\'', "'\\''"))
}

/// The copy/move confirmation, with its collision list already worked out.
///
/// A free function rather than a method so the two callers that must assign
/// `self.popup` directly — they are replacing a popup, not opening one over a
/// docked viewer — reach the same computation as the four that go through
/// `App::confirm_transfer`. The point of the single door is the `clashes`
/// field: it is a promise about what is at the destination, and a caller that
/// built the popup by hand would be making that promise without checking.
pub(crate) fn transfer_popup(op: PendingOp, targets: Vec<PathBuf>, dest: PathBuf) -> Popup {
    let clashes = cian_core::ops::clashes(&targets, &dest);
    Popup::ConfirmTransfer { op, targets, dest, clashes }
}

/// The retry offer for a transfer the OS refused.
///
/// A free function so the op-done handler and the tests build the same thing —
/// the fields it carries are promises (which answer was already given, what
/// the machine said), and a second construction site is a second chance to
/// promise something that is not true.
pub(crate) fn transfer_retry_popup(
    op: PendingOp,
    targets: Vec<PathBuf>,
    dest: PathBuf,
    conflict: Conflict,
    how: RetryHow,
    why: String,
) -> Popup {
    Popup::ConfirmRetry { op, targets, dest, conflict, how, why }
}

/// Put native file references on the clipboard so Finder/Explorer can paste
/// the actual files (not just the path string).
/// Files on the OS clipboard, and putting them there. Both live in cian-core
/// now: three platforms, three unrelated mechanisms, and two front ends.
use cian_core::fileclip::{files as os_clipboard_files, put_files as os_clipboard_file_refs};
// The filter that keeps only paths that exist — the tests pin its behaviour
// down, because a clipboard query happily hands back plain text as a path.
#[cfg(test)]
use cian_core::fileclip::keep_existing;

fn shortcut_icon(target: &str) -> &'static str {
    if !theme::nerd_fonts() {
        return "";
    }
    if target.starts_with("http://")
        || target.starts_with("https://")
        || target.starts_with("file://")
    {
        return "\u{f0ac}"; // globe
    }
    let lower = target.to_lowercase();
    if lower.ends_with(".app") {
        return "\u{f179}"; // apple
    }
    let path = expand_tilde(Path::new(target));
    if path.is_dir() {
        return "\u{f07b}"; // folder
    }
    if path.exists() {
        let name = path
            .file_name()
            .and_then(|s| s.to_str())
            .map(|s| s.to_string())
            .unwrap_or_default();
        // Only the name matters here: this is used to pick an icon by extension.
        let entry = cian_core::Entry {
            name_lower: name.to_lowercase(),
            name,
            path: path.clone(),
            is_dir: false,
            len: 0,
            modified: None,
            cloud: false,
            is_parent: false,
        };
        return icon_for(&entry);
    }
    "\u{f15b}" // default file
}

/// A transfer ceiling as a number of bytes a second: `2M`, `500k`, `1.5MB/s`.
///
/// Written the way anyone writes a speed, and read the way everyone means it —
/// `M` is a million bytes here, not 1,048,576, because a line rented in
/// megabits is sold in powers of ten and a limit that is 5% out is a limit that
/// argues with the invoice.
pub(crate) use cian_core::parse_rate;


#[cfg(test)]
mod tests;
