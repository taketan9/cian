//! The F3 viewer's own key handling and actions: vim-style motion and visual
//! selection, incremental search stepping, encoding re-decode, reveal-in-pane,
//! grep-hit stepping, and copying the selection. Split out of lib.rs as an
//! `impl App` block.
use super::*;

mod keys;
mod tabs;
mod textops;
mod editing;
mod saving;
mod vimkeys;
mod replacebar;
use cian_core::substitute::Pattern as Pat;

/// ビューアを開く際に、開き方（ファイル・文書・git の表示・無題）ごとに違う値である。
/// `into_popup` が、ほかの欄を開いた直後の値（カーソルは左上、選択・検索・取り消しの記録は空）で埋める。
pub(crate) struct ViewerOpen {
    pub(crate) title: String,
    pub(crate) view: cian_core::viewer::View,
    pub(crate) path: PathBuf,
    pub(crate) stamp: Option<cian_core::stamp::Stamp>,
    pub(crate) scroll: usize,
    pub(crate) line: usize,
    pub(crate) shape: Option<Box<Shape>>,
    pub(crate) git_lines: std::collections::HashMap<usize, cian_core::git::LineChange>,
    pub(crate) markdown: bool,
    pub(crate) source: Vec<String>,
    pub(crate) hl_lang: Option<cian_core::highlight::Lang>,
    pub(crate) editable: bool,
}

impl ViewerOpen {
    /// 題名 `title` と中身 `view` だけを持ち、ファイルに結び付かず編集できない形で始める。
    pub(crate) fn new(title: String, view: cian_core::viewer::View) -> Self {
        let source = view.lines.clone();
        ViewerOpen {
            title,
            view,
            path: PathBuf::new(),
            stamp: None,
            scroll: 0,
            line: 0,
            shape: None,
            git_lines: std::collections::HashMap::new(),
            markdown: false,
            source,
            hl_lang: None,
            editable: false,
        }
    }

    /// ビューアのパネルを作る。Markdown は描画した表示で開く。
    pub(crate) fn into_popup(self) -> Popup {
        Popup::Viewer {
            title: self.title,
            path: self.path,
            stamp: self.stamp,
            view: Box::new(self.view),
            scroll: self.scroll,
            line: self.line,
            col: 0,
            goal: 0,
            visual: None,
            anchor: (0, 0),
            find_input: None,
            sub_input: None,
            block_input: None,
            shape: self.shape,
            sub_walk: None,
            find_query: None,
            count: None,
            pending: None,
            git_lines: self.git_lines,
            markdown: self.markdown,
            preview: self.markdown,
            source: self.source,
            md_styles: Vec::new(),
            md_map: Vec::new(),
            md_width: 0,
            md_gen: 0,
            md_seek: None,
            blame: Vec::new(),
            hl_lang: self.hl_lang,
            hl: Vec::new(),
            editable: self.editable,
            editing: false,
            dirty: false,
            undo: Vec::new(),
            hscroll: 0,
            block_eol: false,
            replacing: false,
            replace: None,
            redo: Vec::new(),
        }
    }
}

/// The two-character sequences that leave insert mode — vim's oldest custom
/// mapping (`inoremap jj <Esc>`), which enough hands have that it is closer to
/// a convention than a preference.
///
/// Three of them rather than one, because on a Japanese keyboard the two keys
/// that produce them are the same two keys. With the IME on, `jj` commits as
/// the full-width `ｊｊ`; and if the second j arrives while the first is still
/// being composed, the IME hands over `っｊ` — the sokuon it builds from a
/// doubled consonant. All three are somebody pressing j twice, and only the
/// ASCII one is what vim itself would ever see.
///
/// The window build keeps the same list (`gui/renderer/viewer.js`, `const JJ`).
pub(crate) const JJ_ESCAPES: [&str; 3] = ["jj", "ｊｊ", "っｊ"];


/// Pull the contents of each ```mermaid ...``` fenced block out of `source`.
/// Push an undo snapshot, bounding what the stack can hold: 100 steps, and
/// oldest-first eviction once the retained buffers pass ~32MB (a viewer file
/// is capped at 4MB, so a burst of whole-file edits cannot pile up memory).
/// One step back through the buffer's history, and the same step forward.
///
/// They are one pair of functions rather than two bodies because they are the
/// same move in opposite directions: pop from one stack, push what was there
/// onto the other, and the cursor follows the snapshot. `false` means the
/// stack was empty and nothing moved — the caller says so.
fn undo_step(
    undo: &mut Vec<ViewerSnap>,
    redo: &mut Vec<ViewerSnap>,
    lines: &mut Vec<String>,
    line: &mut usize,
    col: &mut usize,
    goal: &mut usize,
    dirty: &mut bool,
) -> bool {
    let Some(snap) = undo.pop() else { return false };
    redo.push(ViewerSnap { lines: lines.clone(), line: *line, col: *col, bytes: None });
    *lines = snap.lines;
    *line = snap.line.min(lines.len().saturating_sub(1));
    *col = snap.col;
    *goal = *col;
    // The stack bottom is the buffer as loaded, so an emptied stack means we
    // are back at the original.
    *dirty = !undo.is_empty();
    true
}

fn redo_step(
    undo: &mut Vec<ViewerSnap>,
    redo: &mut Vec<ViewerSnap>,
    lines: &mut Vec<String>,
    line: &mut usize,
    col: &mut usize,
    goal: &mut usize,
    dirty: &mut bool,
) -> bool {
    let Some(snap) = redo.pop() else { return false };
    undo.push(ViewerSnap { lines: lines.clone(), line: *line, col: *col, bytes: None });
    *lines = snap.lines;
    *line = snap.line.min(lines.len().saturating_sub(1));
    *col = snap.col;
    *goal = *col;
    *dirty = true;
    true
}

/// Record the buffer before an edit. Taking `redo` as well is the point: an
/// edit made after an undo forks the history, and vim throws the branch that
/// was undone away rather than leaving a "forward" that no longer leads
/// anywhere.
/// Keep the cursor's line on screen.
///
/// A free function taking the two fields rather than a method, because every
/// caller is already inside the `&mut self.popup` borrow and cannot call one.
/// It was written out at each of the six of them, which is how the seventh
/// would have drifted from the rest.
/// Keep the cursor roughly where it sat on screen when the view changes
/// under it: a third of the way down, rather than snapping to the top.
/// ビューアの `:` が答える語。**一覧側の `:` から回すためにある。**
///
/// ウィンドウ版の `:` はパネルが一つなので、`:sort` も `:blame` も一覧から打てる。端末版は
/// ビューアの中の `:` にしか無く、「ウィンドウ版では打てるのに端末では打てない」が43語
/// あった。機能はどちらにもあるので、**打つ場所を揃える**:
/// 一覧の `:` でこれらを受けたら、開いているビューアへそのまま渡す。
///
/// この表と下の `run_substitute` の分岐は**一致していなければならない**。
/// `viewer_verbs_are_all_answered` が、語ごとに viewer.rs の中を確かめている。
/// **機能ごとに1行**。同じ行に並ぶのは同じことをする綴りで、行が分かれて
/// いれば別の機能である。`names.py` がこの形で「本名と別名」を読む。
pub(crate) const VIEWER_VERBS: &[&[&str]] = &[
    &["sort"],
    &["rsort"],
    &["uniq"],
    &["han"],
    &["zen"],
    &["expand"],
    &["unexpand"],
    &["reindent"],
    &["ws"],
    &["lf"],
    &["crlf"],
    &["cr"],
    &["combine", "join"],
    &["outline"],
    &["blame"],
    &["enc", "encoding"],
    &["ruler", "cross"],
    &["mermaid", "diagram"],
    &["summary", "summarise", "summarize"],
    // `render` だけである。`preview` `source` `md` は**一覧の `:` では別の意味**
    // （カーソル追従プレビュー・init.lua 再読込・mkdir）なので、ビューアの中
    // でしか通さない。ウィンドウ版も同じ割り当てだ。
    &["render"],
];

/// ビューアがこの語を答えるか。
pub(crate) fn viewer_answers(verb: &str) -> bool {
    VIEWER_VERBS.iter().any(|g| g.contains(&verb))
}

/// Which stretch of the file a `!` filter was pointed at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FilterScope {
    /// `:%!cmd` — the whole file.
    All,
    /// `:.!cmd` — the line the cursor is on.
    Line,
    /// `:'<,'>!cmd` — the v/V selection.
    Selection,
}

/// Read a filter off the viewer's command line: the range, then the command.
///
/// **Only the three spellings a hand types.** vi accepts arbitrary line
/// ranges (`:12,30!sort`); those are not here because nothing in cian's viewer
/// numbers lines for the typing hand, and a range that cannot be seen is a
/// range that gets typed wrong. A bare `:!cmd` is deliberately absent too:
/// that one means "run and show me" in vi, and in cian it already means
/// something else at the pane's command line.
/// 失敗した filter の一行である。
///
/// **頭にコマンドを足すのは、相手が名乗っていないときだけである。** シェルの
/// `command not found: xyz` に `xyz:` を被せると、同じ名前が1行に二度出る。
/// 逆に終了コードしか返さない相手（`grep` が1を返して何も報告しないなど）では、
/// **何が失敗したのかがこの行にしか無い**ので足す。
///
/// 見るのは最初の語だけである。シェルが名乗るのはプログラム名で、引数までは
/// 繰り返さない。
pub(crate) fn filter_failure(line: &str, why: &str, ja: bool) -> String {
    let named = line
        .split_whitespace()
        .next()
        .is_some_and(|prog| why.contains(prog));
    let head = if named {
        String::new()
    } else {
        format!("{line}: ")
    };
    if ja {
        format!("{head}{why}。何も変えていません")
    } else {
        format!("{head}{why}. nothing changed")
    }
}

pub(crate) fn split_filter(cmd: &str) -> Option<(FilterScope, &str)> {
    for (prefix, scope) in [
        ("'<,'>!", FilterScope::Selection),
        ("%!", FilterScope::All),
        (".!", FilterScope::Line),
    ] {
        if let Some(rest) = cmd.strip_prefix(prefix) {
            let rest = rest.trim();
            if !rest.is_empty() {
                return Some((scope, rest));
            }
        }
    }
    None
}

fn scroll_margin(_old_scroll: usize, line: usize) -> usize {
    line.min(6)
}

fn clamp_scroll(line: usize, scroll: &mut usize, body_h: usize) {
    if line < *scroll {
        *scroll = line;
    } else if line >= *scroll + body_h {
        *scroll = line + 1 - body_h;
    }
}

fn push_viewer_undo(
    undo: &mut Vec<ViewerSnap>,
    redo: &mut Vec<ViewerSnap>,
    lines: &[String],
    line: usize,
    col: usize,
) {
    redo.clear();
    undo.push(ViewerSnap { lines: lines.to_vec(), line, col, bytes: None });
    let bytes = |s: &ViewerSnap| s.lines.iter().map(|l| l.len() + 1).sum::<usize>();
    let mut total: usize = undo.iter().map(bytes).sum();
    while undo.len() > 100 || (total > 32 * 1024 * 1024 && undo.len() > 1) {
        total -= bytes(&undo[0]);
        undo.remove(0);
    }
}

// moved to `cian_core::mermaid::extract_blocks` — the window wants the same
// extractor, and two of them would drift the first time a fence style changed.

// `mermaid_html` moved to `cian_core::mermaid::page`.

#[cfg(test)]
mod mermaid_tests {
    use cian_core::mermaid::{extract_blocks as extract_mermaid_blocks, page as mermaid_html};

    fn lines(s: &str) -> Vec<String> {
        s.lines().map(str::to_string).collect()
    }

    #[test]
    fn extracts_only_mermaid_fences() {
        let src = lines(
            "# t\n\n```rust\nlet x=1;\n```\n\n```mermaid\ngraph TD\nA-->B\n```\n\ntext\n\n```mermaid\nsequenceDiagram\nA->>B: hi\n```\n",
        );
        let blocks = extract_mermaid_blocks(&src);
        assert_eq!(blocks.len(), 2, "two mermaid blocks, the rust one skipped");
        assert!(blocks[0].contains("graph TD") && blocks[0].contains("A-->B"));
        assert!(blocks[1].contains("sequenceDiagram"));
        assert!(!blocks.iter().any(|b| b.contains("let x=1")));
    }

    #[test]
    fn html_escapes_and_embeds_script() {
        let html = mermaid_html(&["graph TD\nA-->B & <C>\n".into()], "<script>1</script>");
        assert!(html.contains("class=\"mermaid\""));
        assert!(html.contains("A--&gt;B &amp; &lt;C&gt;"), "angle brackets & amp escaped: {html}");
        assert!(html.contains("<script>1</script>"), "the script tag is embedded");
    }
}
