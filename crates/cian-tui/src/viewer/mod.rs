//! F3 のビューアのキー操作と機能（vim 式の移動と選択・検索・文字コードの切り替え・grep の一致の移動など）を持つ。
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

/// 挿入モードを抜ける2文字の並びである。vim の `inoremap jj <Esc>` と同じ操作である。ウィンドウ版は `const JJ` に持つ。
/// IME がオンの場合、j を2回押すと、確定の仕方で全角の `ｊｊ` か促音の `っｊ` が届くため、3つを受け付ける。
pub(crate) const JJ_ESCAPES: [&str; 3] = ["jj", "ｊｊ", "っｊ"];


/// 取り消しを1段進める。`undo` から1つ取り出して戻し、戻す前の本文とカーソルを `redo` に積む。
/// 取り消す記録が無い場合は何も変えず `false` を返す。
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
    // 最も古い記録は読み込んだ時の本文のため、`undo` が空になれば未保存の変更は無い。
    *dirty = !undo.is_empty();
    true
}

/// 取り消した変更を1段やり直す。動きは [`undo_step`] の逆で、やり直す記録が無い場合は `false` を返す。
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

/// 一覧の `:` で入力された場合に、ビューアへ渡す語である。同じ行の語は別名である。形は `names.py` も読む。
/// `run_substitute` と一致させる。`the_listing_colon_reaches_the_viewers_verbs_too` が確かめる。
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
    // `preview`・`source`・`md` は入れない。一覧の `:` では別の機能（プレビュー・設定の再読込・mkdir）を指すためである。
    &["render"],
];

/// `verb` がビューアの `:` で動く語かを返す。
pub(crate) fn viewer_answers(verb: &str) -> bool {
    VIEWER_VERBS.iter().any(|g| g.contains(&verb))
}

/// `!` のフィルターに渡す範囲である。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FilterScope {
    /// `:%!cmd` はファイル全体を渡す。
    All,
    /// `:.!cmd` はカーソルの行を渡す。
    Line,
    /// `:'<,'>!cmd` は v か V で選択した範囲を渡す。
    Selection,
}

/// 失敗したフィルターの説明を1行で作る。`why` に最初の語（プログラム名）が無い場合だけ、頭にコマンドを足す。
/// シェルの `command not found: xyz` に足すと名前が重なり、`grep` の終了コードだけでは何の失敗か分からない。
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

/// ビューアの `:` の入力を、範囲とコマンドに分ける。範囲は `%`・`.`・`'<,'>` の3つだけを受け付ける。
/// 行番号の範囲は扱わない。範囲の無い `:!cmd` は、一覧の `:` で別の機能を指すため受け付けない。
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

/// 表示を切り替えたときに、カーソルの行より上に残す行数を返す。カーソルが画面の上端に付かないようにする。
fn scroll_margin(_old_scroll: usize, line: usize) -> usize {
    line.min(6)
}

/// カーソルの行が画面に入るように `scroll` を直す。
/// 呼び出し側が `&mut self.popup` を借用中のため、メソッドではなく関数にする。
fn clamp_scroll(line: usize, scroll: &mut usize, body_h: usize) {
    if line < *scroll {
        *scroll = line;
    } else if line >= *scroll + body_h {
        *scroll = line + 1 - body_h;
    }
}

/// 編集の前の本文を取り消しの記録に積み、やり直しの記録を空にする。取り消した後に編集すると、やり直す先が無くなる。
/// 記録は100段・約32MBを上限とし、古い方から削除する。大きいファイルの編集でメモリーを使い切らないためである。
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

// Mermaid の囲みの抽出とページの生成は `cian_core::mermaid` が持つ。ウィンドウ版と同じ結果にするためである。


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
