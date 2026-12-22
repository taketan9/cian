'use strict';
// ビューアとエディタ（Monaco・vim の打ち方・画像・16進）を持つ。

/// The editor's runtime, loaded once and only when a file is opened.
///
/// **One component reads and writes.** The terminal build has no separate
/// editor either — its viewer becomes editable where you stand — and a
/// hand-written viewer beside a real editor would be two implementations of
/// the same motions and the same search, which is the pair that always drifts.
///
/// It is not in the repository. `node gui/vendor.js` puts it there out of
/// node_modules, trimmed to what actually runs; the release builds carry it.
let monacoLoading = null;

function loadMonaco() {
    if (monacoLoading) return monacoLoading;
    monacoLoading = new Promise((ok, no) => {
        const s = document.createElement('script');
        s.src = 'vendor/monaco/vs/loader.js';
        s.onerror = () => no(new Error(
            tr('gui/vendor is missing. run `node vendor.js` in gui/', 'gui/vendor がありません。gui/ で `node vendor.js` を実行してください')));
        s.onload = () => {
            // Absolute, because the editor starts a worker and a worker has
            // no idea what this page's directory was. A relative path sent it
            // looking for `file:///vendor/...` — the root of the disk — and
            // the editor came up as an exception with an empty window behind
            // it.
            const vs = new URL('vendor/monaco/vs', document.baseURI).href;
            // eslint-disable-next-line no-undef
            require.config({
                paths: { vs },
                'vs/nls': { availableLanguages: { '*': 'ja' } },
            });
            // eslint-disable-next-line no-undef
            require(['vs/editor/editor.main'], () => withVim().then(() => ok(window.monaco), no), no);
        };
        document.head.append(s);
    });
    return monacoLoading;
}

/// Reading a file, without leaving cian.
///
/// A window of lines is drawn rather than the whole file. The terminal build
/// works this way because a terminal has no choice; here it is a choice, and
/// the right one — a hundred thousand rows is a hundred thousand elements
/// otherwise, and the files worth opening in a viewer are exactly the long
/// ones. Which lines are on screen is arithmetic either way.
/// Add the vim grammar, which will not load itself.
///
/// monaco-vim ships a UMD bundle that checks for `define.amd` first — and
/// Monaco's own loader defines one, so it takes the AMD branch and goes
/// looking for `monaco-editor/esm/vs/editor/editor.api`, which is not in the
/// trimmed runtime and would not be the same copy of Monaco if it were. With
/// `define` out of sight for the length of the load it takes the plain-global
/// branch instead and picks up the `monaco` already on the window: one copy of
/// the editor, which is the only arrangement in which the vim keys reach the
/// editor the file is open in.
function withVim() {
    return new Promise((ok, no) => {
        const saved = window.define;
        window.define = undefined;
        const s = document.createElement('script');
        s.src = 'vendor/monaco-vim.js';
        const restore = () => { window.define = saved; };
        s.onload = () => { restore(); ok(); };
        s.onerror = () => { restore(); no(new Error(tr('vendor/monaco-vim.js is missing', 'vendor/monaco-vim.js がありません'))); };
        document.head.append(s);
    });
}

/// Reading and writing a file, without leaving cian.
///
/// **One component does both.** The terminal build has no separate editor —
/// its viewer becomes editable where you stand — and a hand-written viewer
/// beside a real editor would be two implementations of the same motions and
/// the same search. That pair always drifts; it is the reason the clipboard
/// rules and the copy guard live in cian-core.
/// The files open in the viewer, and which one is showing.
///
/// More than one because the answer to "which of these has the error" is found
/// by opening several and stepping between them, and closing one to look at
/// the next loses your place in the first.
const openFiles = { list: [], at: 0 };

const viewer = {
    on: false, opening: false, ed: null, vim: null,
    name: '', about: '', dirty: false, readOnly: false,
    /// The model's version at the last read or write.
    ///
    /// Dirtiness is this compared against the current version, not a flag set
    /// by the first edit. A flag says "changed" for ever, including after the
    /// edits have been undone back to what is on disk — and it also went up
    /// the moment the file was loaded, because filling an editor is a change
    /// like any other. Monaco's alternative version id is exactly this
    /// question already answered.
    base: 0,
};

/// Open or close the reading panel, and tell the hint bar.
///
/// The bar had a whole branch for the viewer (`hintsNow`) that nobody ever
/// saw: `drawHints()` is called from `say()`, and opening a file says nothing,
/// so a file open in front of you was advertised with the *listing's* keys —
/// ペイン, マーク, 並替, F3 閲覧 — none of which do anything while the editor
/// has the keyboard. cian-tui swaps its bar for the panel's; this is the one
/// door that makes the window do the same, rather than eight remembered calls.
function setViewerOn(on, dock = null) {
    viewer.on = on;
    // **嵌める先は開いた瞬間に決まる。** 端末版の Enter と同じである（mouse.rs:950
    // 「Enter reads it *here*: the same viewer, docked in the pane whose
    // listing it replaces」）。あとから決め直す手段は作らない: どこに嵌まって
    // いるかを二度書くと、片方だけ古くなる。
    viewerDock = on ? dock : null;
    // A diagram parked in the editor belongs to the file that was open. Left
    // behind, the next file inherits somebody else's picture at whatever line
    // number it happened to be on.
    if (!on) { clearDiagramZones(); zones.on = false; }
    applyDock();
    drawHints();
}

/// 本文のパネルを**どこに置くか**、その一か所である。
///
/// 嵌まっているなら `#panes` の子（区切りのパーセントが寸法を決める）、
/// 浮いているなら元の場所に戻して `position: fixed` でウィンドウを覆う。
/// **寸法を測って置かない。** 境界を掴んで動かしたとき、測ったペインだけが
/// 付いてこない（型④）。親を替えるだけなら、幅も高さも CSS が決める。
function applyDock() {
    const parent = viewerDock ? el.panes : viewHome.parent;
    if (el.view.parentElement !== parent) {
        // 戻すときは**元の隣**へ。重ね順は `z-index` で決まっているとはいえ、
        // 同じ数のペインが並んだときに決めるのは文書順である（`z-index` で決まる
        // のはそれ）。末尾に足して済ませない。
        if (viewerDock) el.panes.appendChild(el.view);
        else viewHome.parent.insertBefore(el.view, viewHome.next);
    }
    if (viewerDock) el.work.dataset.dock = viewerDock;
    else delete el.work.dataset.dock;
    markFocus();
    // `automaticLayout` は自分の枠を監視しているが、親が替わった直後の1枚は
    // 古い寸法で描かれる。一度だけ、こちらから言う。
    if (viewer.ed) viewer.ed.layout();
    if (pair.ed) pair.ed.layout();
    placeGrips();
    measureFoot();
}

/// パネルが**いまキーを持っているか**。
///
/// 「ファイルが開いているか」（`viewer.on`）とは別の問い。嵌まったパネルは、
/// 自分のペインに焦点があるあいだだけキーの持ち主で、隣の一覧に移れば
/// `j` や `k` は一覧のものに戻る。端末版の「A docked viewer owns the
/// keyboard only while the pane it sits in has the focus」（keys.rs:348）を
/// ウィンドウ版で言うと、この一行になる。
function viewerHasKeys() {
    if (!viewer.on) return false;
    // 浮いているパネルはウィンドウを覆っている。渡す先が画面に無い。
    if (!viewerDock) return true;
    if (term.on && term.focused) return false;
    return state.focus === viewerDock;
}

/// 開こうとしているファイルを、どこに置くか。
///
/// **一覧から開いたら、その一覧の場所を開く。** 端末版の Enter がそうで
/// （mouse.rs:950）、読んでいるあいだも隣の一覧とシェルが見えている。
/// ウィンドウいっぱいにするのは F12 のほう。
function dockForOpen() {
    // すでに開いているパネルの中で次のファイルを開いたとき（markdown の
    // リンクを選択する、タブを切り替える）は、いまの置き場所のままである。読んで
    // いるペインが移動するのは、リンクを選択した人が頼んでいないことだ。
    if (viewer.on) return viewerDock;
    // シェルにキーがあるなら浮かせる。端末版も同じ条件で嵌めない形にしてある
    // （viewer.rs:4801 `if self.focused != FocusedPane::Shell`）。一覧から
    // 開いたのでなければ、嵌める先の「その場所」が無い。
    if (term.on && term.focused) return null;
    return state.focus;
}

/// 浮いているときの `#view` の居場所である。**起動時の形を覚えておく**。
/// `#work` の外の兄弟で、`#chat` の手前に置く（`z-index` は 10 と 12）。
const viewHome = { parent: el.view.parentElement, next: el.view.nextElementSibling };

/// Which grammar the editor speaks.
///
/// notepad by default, because that is what a Windows desktop expects and
/// what was decided for this build. vim for Taketan, and for anyone else who
/// would rather. Where the choice is remembered is still open — the same
/// question as the look, and answering it in two places would be worse than
/// leaving it unanswered in one.
const STYLES = [['notepad'], ['vim']];
/// What to call a grammar on screen. Separate from `STYLES` above, which is
/// the *identity* of each — an id is written into the settings file and must
/// not change with the language; a label is read by a person and must.
function styleName(i) {
    return STYLES[i][0] === 'vim' ? 'vim' : tr('notepad', 'notepad');
}
/// vim, as in cian-tui (`edit_style: … unwrap_or(EditStyle::Vim)`, lib.rs:3013):
/// "the default, and the one cian was built around". This started on notepad,
/// so a window with no remembered setting and no `edit_style` in init.lua
/// opened files in a different grammar than the terminal build did — the one
/// difference in this pair that changes what every key in the editor means.
/// A remembered setting or init.lua still wins, as it does there.
let style = 1;

/// Every look is one of two grounds. Monaco ships a light and a dark theme, and
/// the editor sitting in the wrong one is the sort of thing that reads as
/// broken rather than as unstyled.
function editorTheme() {
    if (palette) return palettes.get(palette).light ? 'vs' : 'vs-dark';
    return LOOKS[look][0] === 'inei' || LOOKS[look][0] === 'terminal' ? 'vs-dark' : 'vs';
}

/// Is the window dark right now? Asked by mermaid and the preview, which have
/// to choose a diagram theme and a code theme before they draw.
function isDark() {
    if (palette) return !palettes.get(palette).light;
    return LOOKS[look][0] === 'inei' || LOOKS[look][0] === 'terminal';
}

const MONACO_LANG = {
    Rust: 'rust', TypeScript: 'typescript', JavaScript: 'javascript', Python: 'python',
    Json: 'json', Toml: 'ini', Yaml: 'yaml', Markdown: 'markdown', Html: 'html',
    Css: 'css', Shell: 'shell', C: 'c', Cpp: 'cpp', Go: 'go', Java: 'java',
    Lua: 'lua', Sql: 'sql', Xml: 'xml', Ruby: 'ruby', Php: 'php',
};

async function lookInside() {
    const which = state.focus;
    const pane = state[which];
    const row = pane && pane.entries[pane.cursor];
    if (!row || row.parent) return;
    if (row.is_dir) { await enter(); return; }
    // Opening takes a second the first time — the editor's runtime has to load
    // — and `viewer.on` is not true until it has. Enter followed by F3 in that
    // second started a second open, and the second one's setValue landed on
    // the first one's editor.
    if (viewer.opening || viewer.on) return;
    viewer.opening = true;
    try {
        // Inside an archive the row names nothing on this disk, so the member
        // is extracted first and read from there.
        if (pane.remote) {
            await openRemoteMember(which);
        } else if (pane.archive) {
            await openArchiveMember(which);
        } else {
            await openInEditor(which);
        }
    } finally {
        viewer.opening = false;
    }
}

/// Which lines differ from the file on disk, drawn down the gutter.
///
/// **The editor knew it was dirty and not where.** One bit for the whole file
/// — so after ten minutes of typing the only way to find your own edits was to
/// remember them. Every other editor draws this and it is the cheapest
/// orientation there is.
///
/// The comparison is the engine's (`cian_core::diff`), not one written here.
/// A second line-differ in JavaScript would eventually disagree with the
/// first, and then the diff panel, the F7 hop and this gutter would be three
/// opinions about the same two files.
///
/// Debounced, because it reads the file and diffs it: on every keystroke that
/// is a round trip per character, and the answer is only interesting once the
/// hands stop.
let diskDiffAt = null;
let diskDiffMarks = [];

function markDiskDiff() {
    clearTimeout(diskDiffAt);
    diskDiffAt = setTimeout(() => { paintDiskDiff().catch(() => {}); }, 350);
}

async function paintDiskDiff() {
    if (!viewer.on || !viewer.ed || !viewer.path) return;
    const lines = viewer.ed.getModel().getLinesContent();
    const r = await ask('diskdiff', { path: viewer.path, lines });
    if (!r || !viewer.ed) return;
    const monaco = window.monaco;
    if (!monaco) return;
    const next = [];
    (r.marks || []).forEach((m, i) => {
        if (m === 'same') return;
        next.push({
            range: new monaco.Range(i + 1, 1, i + 1, 1),
            options: {
                isWholeLine: true,
                // In the gutter, not over the text: a colour behind the words
                // is a highlight and means "look here", and these lines are
                // not more important than the rest of the file — only newer.
                linesDecorationsClassName: m === 'new' ? 'gut-new' : 'gut-changed',
            },
        });
    });
    diskDiffMarks = viewer.ed.deltaDecorations(diskDiffMarks, next);
}

/// After a save the file *is* the disk, so the gutter has nothing to say.
function clearDiskDiff() {
    clearTimeout(diskDiffAt);
    if (viewer.ed && diskDiffMarks.length) {
        diskDiffMarks = viewer.ed.deltaDecorations(diskDiffMarks, []);
    }
    diskDiffMarks = [];
}

/// `jj` leaves insert mode — **and so do `ｊｊ` and `っｊ`.**
///
/// The first is the mapping half the vim world writes into its config, and
/// monaco-vim would take `Vim.map('jj', '<Esc>', 'insert')` for it. The other
/// two are why that is not enough here: with a Japanese IME on, pressing j
/// twice does not produce two `j` keystrokes at all. In kana mode it makes
/// `っｊ` — a sokuon and a half-formed consonant — and in full-width mode
/// `ｊｊ`. Those arrive as **committed text**, through composition, not as
/// keys, so nothing that maps keystrokes can see them.
///
/// So this watches what lands in the buffer instead. Three strings, one rule:
/// when insert mode has just taken one of them, take it back out and leave.
/// That nobody types `jj` on purpose is the reason it was chosen in the first
/// place, and it is as true of the other two.
///
/// Bounded: only the characters immediately before the cursor, only while vim
/// is actually in insert mode, and only for a small change — a paste or an
/// undo is not somebody pressing a key twice.
const JJ = ['jj', 'ｊｊ', 'っｊ'];

function armJJ() {
    if (!viewer.ed) return;
    if (viewer.jj) { viewer.jj.dispose(); viewer.jj = null; }
    viewer.jj = viewer.ed.onDidChangeModelContent((ev) => {
        if (!viewer.vim || !vimTyping()) return;
        if (!ev.changes.length || ev.changes.some((c) => c.text.length > 2)) return;
        const model = viewer.ed.getModel();
        const at = viewer.ed.getPosition();
        if (!model || !at) return;
        const before = model.getLineContent(at.lineNumber).slice(0, at.column - 1);
        const hit = JJ.find((seq) => before.endsWith(seq));
        if (!hit) return;
        viewer.ed.executeEdits('cian-jj', [{
            range: {
                startLineNumber: at.lineNumber, startColumn: at.column - hit.length,
                endLineNumber: at.lineNumber, endColumn: at.column,
            },
            text: '',
        }]);
        leaveVimInsert();
    });
}

/// 挿入モードから出る。Esc が出るのと同じ経路である。
///
/// **`viewer.vim` は編集器ではなくアダプタである。** `initVimMode` が返すのは
/// monaco-vim の CodeMirror 互換のラッパー（`handleKeyDown`・`state`・`editor`）で、
/// これらが取るのはそちらだ。Monaco の編集器を渡すと、ライブラリの中から
/// `Cannot read properties of undefined (reading 'vim')` が飛ぶ。
function leaveVimInsert() {
    if (!viewer.vim || !vimTyping()) return;
    // eslint-disable-next-line no-undef
    const V = MonacoVim.VimMode.Vim;
    if (V.exitInsertMode) V.exitInsertMode(viewer.vim);
    else V.handleKey(viewer.vim, '<Esc>');
}

/// F7 / Shift+F7 — the next and previous difference.
///
/// **`editor.action.diffReview.next` does not exist in this Monaco.** The
/// footer has advertised these two since the diff editor was added, and the
/// trigger was a no-op the whole time: `getSupportedActions()` on the pair
/// lists a hundred and one ids and not one of them matches `diff`. It was in
/// the set of keys the round had never pressed, which is exactly the argument
/// for pressing them — the same set held Ctrl+E and the vim Ctrl+C/X/V.
///
/// `getLineChanges()` is there, so the walk is arithmetic: find the first
/// change past the line the cursor is on, wrap at the end, and put the cursor
/// on it. Both editors move, because a difference is a fact about the pair.
function hopDiff(step) {
    const changes = (pair.ed.getLineChanges && pair.ed.getLineChanges()) || [];
    if (!changes.length) {
        say(tr('the two are identical', '2つに違いはありません'));
        return;
    }
    const mod = pair.ed.getModifiedEditor();
    const at = (mod.getPosition() || { lineNumber: 1 }).lineNumber;
    // A change that only deletes has `modifiedEndLineNumber === 0`; its place
    // in the modified file is the line it would have sat before.
    const lineOf = (c) => c.modifiedStartLineNumber || c.originalStartLineNumber || 1;
    let next;
    if (step > 0) next = changes.find((c) => lineOf(c) > at) || changes[0];
    else next = [...changes].reverse().find((c) => lineOf(c) < at) || changes[changes.length - 1];
    const line = lineOf(next);
    mod.setPosition({ lineNumber: line, column: 1 });
    mod.revealLineInCenter(line);
    const org = next.originalStartLineNumber || line;
    pair.ed.getOriginalEditor().revealLineInCenter(org);
    const n = changes.indexOf(next) + 1;
    say(tr(`difference ${n} / ${changes.length}   line ${line}`, `相違 ${n} / ${changes.length}   ${line} 行目`));
}

/// Zoom and pan a picture.
///
/// cian-tui draws images as half-blocks (`▀`, 24-bit colour) because that is
/// the most a terminal cell can hold, and at that fidelity zooming has nothing
/// to show. A window has the actual pixels, and "is that the right screenshot"
/// is usually a question about a detail — so: `+` / `-` / wheel to scale, `0`
/// for actual size, `f` to fit the window, and drag to move it around.
const pic = { at: 1, fit: true, node: null, ox: 0, oy: 0 };

function fitPicture(node, r) {
    pic.node = node;
    pic.at = 1;
    pic.fit = true;
    pic.ox = 0;
    pic.oy = 0;
    node.classList.add('zoomable');
    paintPicture(r);
    // Dragging moves the picture, which only means anything once it is bigger
    // than the box — but a gesture that works sometimes and is dead the rest
    // of the time reads as broken, so it always moves and simply has nowhere
    // to go when the whole picture fits.
    let from = null;
    node.addEventListener('mousedown', (e) => {
        from = { x: e.clientX - pic.ox, y: e.clientY - pic.oy };
        e.preventDefault();
    });
    window.addEventListener('mousemove', (e) => {
        if (!from || !pic.node) return;
        pic.ox = e.clientX - from.x;
        pic.oy = e.clientY - from.y;
        pic.fit = false;
        paintPicture();
    });
    window.addEventListener('mouseup', () => { from = null; });
    node.addEventListener('wheel', (e) => {
        e.preventDefault();
        zoomPicture(e.deltaY < 0 ? 1.15 : 1 / 1.15);
    }, { passive: false });
}

function paintPicture(r) {
    const n = pic.node;
    if (!n) return;
    if (pic.fit) {
        n.style.cssText = '';
        n.classList.add('fit');
    } else {
        n.classList.remove('fit');
        n.style.transformOrigin = 'center center';
        n.style.transform = `translate(${pic.ox}px, ${pic.oy}px) scale(${pic.at})`;
    }
    const size = n.naturalWidth ? `${n.naturalWidth} × ${n.naturalHeight}` : '';
    el.vAbout.textContent = pic.fit
        ? tr(`${size}   fitted to the window`, `${size}   ウィンドウに合わせています`)
        : `${size}   ${Math.round(pic.at * 100)}%`;
}

function zoomPicture(by) {
    if (!pic.node) return;
    // Coming out of "fit" starts from what is on screen, not from 1× — the
    // picture would otherwise jump to full size on the first press.
    if (pic.fit) {
        const box = pic.node.getBoundingClientRect();
        pic.at = pic.node.naturalWidth ? box.width / pic.node.naturalWidth : 1;
        pic.fit = false;
    }
    pic.at = Math.max(0.05, Math.min(20, pic.at * by));
    paintPicture();
}

/// Something the window can draw but not read: a picture, a PDF.
///
/// Tried before the text read, not after it fails. `read_text` refuses a PNG
/// with "looks binary", which is true and unhelpful — the answer to opening a
/// picture is the picture.
async function openAsPicture(which) {
    const r = await ask('bytes', { pane: which });
    if (!r || !r.kind) return false;
    setViewerOn(true);
    viewer.name = r.name;
    el.view.hidden = false;
    el.vBody.hidden = true;
    el.vPic.hidden = false;
    const node = document.createElement(r.kind === 'application/pdf' ? 'embed' : 'img');
    node.src = `data:${r.kind};base64,${r.b64}`;
    if (node.tagName === 'EMBED') { node.type = r.kind; node.style.cssText = 'width:100%;height:100%'; }
    node.addEventListener('load', () => {
        el.vAbout.textContent = node.naturalWidth
            ? `${node.naturalWidth} × ${node.naturalHeight}   ${human(r.len)}`
            : human(r.len);
        // The load lands after the first paint, so the zoom state has to be
        // written *again* here or the picture's own line goes back to saying
        // only its dimensions.
        if (node.classList.contains('zoomable')) paintPicture(r);
    });
    el.vPic.replaceChildren(node);
    if (node.tagName === 'IMG') {
        fitPicture(node, r);
        el.vFoot.textContent = tr('+ / − zoom   ·   0 actual size   ·   f fit   ·   drag to move   ·   E editor   ·   Shift+Enter where it is   ·   Esc ×3 closes', '+ / − 拡大・縮小   ·   0 原寸   ·   f ウィンドウに合わせる   ·   ドラッグで移動   ·   E 外部エディタ   ·   Shift+Enter 場所   ·   Esc ×3 閉じる');
    }
    el.vName.textContent = r.name;
    el.vAbout.textContent = human(r.len);
    el.vFoot.textContent = tr('Esc ×3 closes', 'Esc ×3 閉じる');
    return true;
}

/// Make the editor once, or reuse it.
///
/// Extracted because two things open it now — a file, and the list of names
/// `:renamelist` edits — and the second was reaching it by opening a file and
/// closing it again, which worked exactly as badly as it sounds.
function makeEditor(monaco, text, lang) {
    if (!viewer.ed) {
    // 開くたびに当てる。モデルは開くたびに新しく、既定の 4 で生まれる。
    queueMicrotask(applyTabWidth);
    viewer.ed = monaco.editor.create(el.vBody, {
        value: text,
        language: lang,
        theme: editorTheme(),
        automaticLayout: true,
        fontFamily: getComputedStyle(document.body).fontFamily,
        fontSize: parseFloat(getComputedStyle(document.body).fontSize),
        minimap: { enabled: false },
        // The one place this build differs from a code editor's defaults:
        // a file manager opens files it did not write, and reformatting
        // them on the way past is not its business.
        renderWhitespace: 'selection',
        scrollBeyondLastLine: false,
    });
    viewer.ed.onDidChangeModelContent(() => {
        // The gutter is asked for on every edit — debounced inside — because
        // *which* lines changed moves with every keystroke, while `dirty`
        // only flips twice in a session.
        markDiskDiff();
        const now = viewer.ed.getModel().getAlternativeVersionId();
        const dirty = now !== viewer.base;
        if (dirty === viewer.dirty) return;
        viewer.dirty = dirty;
        drawViewFoot();
    });
    viewer.ed.addCommand(monaco.KeyMod.CtrlCmd | monaco.KeyCode.KeyS, () => saveFile());
    // The outline needs a key of its own in here: `:` belongs to the editor
    // once a file is open, so the command line cannot reach it.
    viewer.ed.addCommand(
        monaco.KeyMod.CtrlCmd | monaco.KeyMod.Shift | monaco.KeyCode.KeyO,
        () => cmdOutline(),
    );
    viewer.ed.addCommand(
        monaco.KeyMod.CtrlCmd | monaco.KeyMod.Shift | monaco.KeyCode.KeyB,
        () => cmdBlame(),
    );
    // The rectangle's verbs. Monaco selects one; these are what vim does to
    // it, and they are the reason to select one at all.
    viewer.ed.addCommand(monaco.KeyMod.Alt | monaco.KeyMod.Shift | monaco.KeyCode.KeyI,
        () => blockEdit('insert'));
    viewer.ed.addCommand(monaco.KeyMod.Alt | monaco.KeyMod.Shift | monaco.KeyCode.KeyA,
        () => blockEdit('append'));
    viewer.ed.addCommand(monaco.KeyMod.Alt | monaco.KeyMod.Shift | monaco.KeyCode.KeyC,
        () => blockEdit('replace'));
    viewer.ed.addCommand(monaco.KeyMod.Alt | monaco.KeyMod.Shift | monaco.KeyCode.KeyD,
        () => blockEdit('delete'));
    // The rendered document, and back. The terminal build's key for it.
    // Ctrl+E is not registered here. It was, and it never ran: Monaco's own
    // binding for that chord won, so the key moved the cursor to the end of
    // the line instead of drawing the document. It is taken in a capture-phase
    // listener beside togglePreview2, ahead of the editor.
    viewer.ed.onDidChangeCursorPosition(drawViewFoot);
    } else {
    viewer.ed.updateOptions({ theme: editorTheme() });
    monaco.editor.setModelLanguage(viewer.ed.getModel(), lang);
    viewer.ed.setValue(text);
    }

}

/// `F3` on a marked set opens all of them; `F2` and `Shift+F2` step between.
async function lookInsideAll() {
    const pane = state[state.focus];
    const marked = pane.entries.filter((x) => x.marked && !x.is_dir);
    if (marked.length < 2) { await lookInside(); return; }
    openFiles.list = marked.map((x) => x.path);
    openFiles.at = 0;
    await openNth(0);
    say(tr(`opened ${marked.length} (F2 / Shift+F2 step between them)`, `${marked.length} 件を開きました（F2 / Shift+F2 で行き来）`));
}

async function openNth(at) {
    const n = openFiles.list.length;
    if (!n) return;
    openFiles.at = ((at % n) + n) % n;
    // The cursor has to move too: everything downstream — save, blame,
    // outline — asks the engine about "the selected file", and a viewer
    // showing one file while the engine holds another is the kind of
    // disagreement that writes to the wrong place.
    if (!await landOn(openFiles.list[openFiles.at])) return;
    if (viewer.on) await closeView(false);
    await lookInside();
    if (openFiles.list.length > 1) paintOpenFiles();
}

/// The open files, as a strip of tabs you can click.
///
/// cian-tui puts them in a tab strip (`mouse.rs:243`); the window had
/// `◂ [2/5] ▸ name`, which says *how many* and never says **what**. F3 on
/// five marked files then gave you one name and a pair of arrows, and there
/// was no way to tell from the screen that four other files were open at all,
/// let alone which. Reported as exactly that: 「複数ファイルがタブ表示されて
/// いることが分かりにくい」.
///
/// So: one tab per file, named, the current one lit, each clickable, with the
/// arrows kept for the hand that is already on F2. The strip scrolls sideways
/// rather than squeezing — a tab too narrow to read its name is not a tab.
function paintOpenFiles() {
    const n = openFiles.list.length;
    if (n <= 1) { el.vName.textContent = viewer.name; return; }
    const arrow = (glyph, step, what) => {
        const b = document.createElement('span');
        b.className = 'vnavb';
        b.textContent = glyph;
        b.title = what;
        b.addEventListener('mousedown', (e) => {
            e.stopPropagation();
            openNth(openFiles.at + step);
        });
        return b;
    };
    const strip = document.createElement('span');
    strip.className = 'vtabs';
    let here = null;
    openFiles.list.forEach((path, i) => {
        const tab = document.createElement('span');
        tab.className = 'vtab' + (i === openFiles.at ? ' on' : '');
        // The name, not the path: the path is what the tab is *for*, and it
        // is in the tooltip for when two files share a name.
        tab.textContent = path.split(/[\\/]/).pop();
        tab.title = path;
        if (i === openFiles.at) here = tab;
        tab.addEventListener('mousedown', (e) => {
            e.stopPropagation();
            if (i !== openFiles.at) openNth(i);
        });
        strip.append(tab);
    });
    el.vName.replaceChildren(
        arrow('◂', -1, tr('previous file', '前のファイル')),
        strip,
        arrow('▸', 1, tr('next file', '次のファイル')),
    );
    // The lit tab may be off the end of a long strip.
    here?.scrollIntoView({ block: 'nearest', inline: 'nearest' });
}


/// A link in the rendered markdown.
///
/// **Relative links used to say "not opened yet".** A README is mostly links
/// to its neighbours — `./CONTRIBUTING.md`, `docs/setup.md`, `#usage` — so a
/// preview that opens only `http:` opens almost nothing a repository's own
/// documentation points at.
///
/// Three kinds, and each goes where it means:
///   * `http:` / `mailto:` — the desktop's browser, as before. A file manager
///     that navigates away from itself is one you have to restart.
///   * `#anchor` — inside this preview. The engine's markdown gives headings
///     an `id`, so this is a scroll, not a load.
///   * anything else — a path beside the open file. It opens the way F3 does,
///     so the tab strip and Esc behave as they always do.
async function followMarkdownLink(href) {
    if (!href) return;
    if (/^https?:|^mailto:/i.test(href)) { ask('openurl', { url: href }); return; }
    if (href.startsWith('#')) {
        // `decodeURIComponent`, because a Japanese heading arrives percent
        // encoded and `getElementById` wants the character it stands for.
        let id = href.slice(1);
        try { id = decodeURIComponent(id); } catch { /* leave it as typed */ }
        const to = el.vRead.querySelector(`[id="${CSS.escape(id)}"]`)
            || el.vRead.querySelector(`[id="${CSS.escape(href.slice(1))}"]`);
        if (!to) { say(tr(`no heading called ${id}`, `${id} という見出しはありません`), true); return; }
        to.scrollIntoView({ block: 'start', behavior: 'smooth' });
        return;
    }
    // A path, relative to the file being previewed — and only the path: a
    // `docs/x.md#usage` link is a file and an anchor, and the file is the
    // half that has to exist.
    const here = openFiles.list[openFiles.at] || '';
    const dir = here.replace(/[\\/][^\\/]*$/, '');
    const sep = here.includes('\\') ? '\\' : '/';
    const clean = decodeURI(href.split('#')[0].split('?')[0]);
    if (!clean) return;
    const target = /^([a-zA-Z]:[\\/]|[\\/])/.test(clean)
        ? clean
        : `${dir}${sep}${clean.replace(/\//g, sep)}`;
    const r = await ask('stat', { path: target });
    if (!r) return;
    if (!r.exists) { say(tr(`${clean} is not there`, `${clean} は見つかりません`), true); return; }
    if (r.is_dir) {
        // A folder is a place, not a document: close the reader and go there,
        // which is what Enter on a folder does everywhere else.
        await closeView(false);
        await revealPath(target, true);
        return;
    }
    await closeView(false);
    if (!await landOn(target)) return;
    openFiles.list = [target];
    openFiles.at = 0;
    await lookInside();
}

/// Reading a file that only exists inside an archive.
///
/// It is extracted first, because everything downstream — the viewer, the
/// editor, the encoding switch — works on a path. Ctrl+S puts it back, and
/// the engine remembers which member it came from: a temporary file with no
/// idea where it came from is a file that can only be lost.
const member = { on: false };

/// A file on the server: downloaded, opened, and Ctrl+S uploads it back.
/// The same shape as an archive member, for the same reason — everything
/// downstream works on a path.
const remoteMember = { on: false };

async function openRemoteMember(which) {
    say(tr('fetching…', '落としています…'));
    const r = await ask('remoteview', { pane: which });
    if (!r) return false;
    remoteMember.on = true;
    const f = await ask('viewpath', { path: r.path });
    if (!f) { remoteMember.on = false; return false; }
    await showFile(f);
    el.vName.textContent = tr(`${r.name} (on the server)`, `${r.name}（サーバ上）`);
    el.vFoot.textContent = tr('Ctrl+S writes it back to the server   ·   Esc ×3 closes', 'Ctrl+S でサーバへ書き戻す   ·   Esc ×3 閉じる');
    return true;
}

async function openArchiveMember(which) {
    const r = await ask('archiveview', { pane: which });
    if (!r) return false;
    member.on = true;
    member.writable = !!r.writable;
    const at = { path: r.path, name: r.name };
    // The listing is inside the archive, so the ordinary read cannot find the
    // file; it is opened from the temporary by path instead.
    const f = await ask('viewpath', { path: at.path });
    if (!f) { member.on = false; return false; }
    await showFile(f);
    el.vName.textContent = tr(`${at.name} (inside the archive)`, `${at.name}（アーカイブの中）`);
    el.vFoot.textContent = member.writable
        ? tr('Ctrl+S writes it back into the archive   ·   Esc ×3 closes', 'Ctrl+S でアーカイブに書き戻す   ·   Esc ×3 閉じる')
        : tr('read-only (writing back into a tar is not built yet)   ·   Esc ×3 closes', '読むだけ（tar への書き戻しはまだ）   ·   Esc ×3 閉じる');
    return true;
}

async function openInEditor(which) {
    const pane = state[which];
    const row = pane && pane.entries[pane.cursor];
    if (row && /\.(png|jpe?g|gif|webp|bmp|svg|avif|ico|pdf)$/i.test(row.name)) {
        if (await openAsPicture(which)) return;
    }
    const f = await ask('view', { pane: which });
    if (!f) return;
    await showFile(f);
}

/// Put a file the engine has read into the editor.
///
/// Split out because two things reach here now — a file in the listing,
/// and a member extracted from an archive — and the second was going to
/// need a copy of all of it.
async function showFile(f) {
    let monaco;
    try {
        monaco = await loadMonaco();
    } catch (e) {
        say(e.message, true);
        return;
    }

    const enc = { Utf8: 'UTF-8', ShiftJis: 'Shift_JIS', Utf16Le: 'UTF-16LE', Utf16Be: 'UTF-16BE' };
    // Named, always. Which encoding it turned out to be is the question a
    // Japanese Windows machine asks of every file it did not write, and the
    // answer decides whether saving it is safe.
    viewer.about = [
        f.binary ? tr('binary (hex)', 'バイナリ（16進）') : (enc[f.encoding] || f.encoding),
        f.bom ? 'BOM' : null,
        f.binary ? null : f.eol.toUpperCase(),
        tr(`${f.lines.length} lines`, `${f.lines.length} 行`),
        human(f.bytes),
        f.truncated ? tr('※ the head only', '※先頭のみ') : null,
    ].filter(Boolean).join('  ·  ');
    // A hex dump is a rendering of the file, not the file. Saving one back
    // would write the dump, so it opens read-only and says so.
    // A file shown only up to the limit is read-only too: saving it wrote back
    // only the part that was read, and the rest of the file was gone
 // The terminal front end has always refused it.
    viewer.readOnly = !!f.binary || !!f.truncated;
    viewer.name = f.name;
    // Where it came from, so the gutter can ask the engine what is on disk.
    // A hex dump has no line-for-line disk to compare against.
    viewer.path = f.binary ? null : (f.path || null);
    viewer.dirty = false;
    clearDiskDiff();
    setViewerOn(true, dockForOpen());
    if (f.path) noteRecent(f.path, f.name);
    el.view.hidden = false;

    const text = f.lines.join('\n');
    const lang = MONACO_LANG[f.lang] || 'plaintext';
    makeEditor(monaco, text, lang);
    viewer.ed.updateOptions({ readOnly: viewer.readOnly });
    // After the text is in, not before: loading it is a change to the model,
    // and a file is not modified by having been opened.
    viewer.base = viewer.ed.getModel().getAlternativeVersionId();
    viewer.dirty = false;
    // A different file has different sections.
    sections = null;
    setStyle(style);
    el.vName.textContent = f.name;
    el.vAbout.textContent = viewer.about;
    viewer.ed.setPosition({ lineNumber: 1, column: 1 });
    viewer.ed.focus();
    drawViewFoot();
}

/// Attach or drop the vim grammar. Called on open and whenever the switch is
/// flipped, so the running editor changes under you rather than needing to be
/// closed and reopened.
function setStyle(i, remember = true) {
    style = (i + STYLES.length) % STYLES.length;
    if (remember) ask('remember', { key: 'gui_editor', value: STYLES[style][0] });
    if (!viewer.ed) return;
    if (viewer.vim) { viewer.vim.dispose(); viewer.vim = null; }
    // Cleared before vim takes the line. Otherwise the footer keeps whatever
    // was last written into it and vim's mode line appends to it — two status
    // lines in one, which is how it looked the first time.
    el.vFoot.textContent = '';
    // **monaco-vim は vim を外すとき、渡された要素を `display:none` にする。**
    // ふつうのエディタはこの足元そのものを渡しているので、vim のエディタを
    // 一度閉じると足元が隠れ、次に vim を付けるまで戻らない。notepad の
    // 流儀で開いても案内が出ないのはそれだった。CSS の既定（flex）へ戻す。
    el.vFoot.style.display = '';
    if (STYLES[style][0] === 'vim') {
        // eslint-disable-next-line no-undef
        viewer.vim = MonacoVim.initVimMode(viewer.ed, el.vFoot);
        // The IME follows the mode: off when keys are commands, back when
        // they are text. monaco-vim announces every change, and syncIme reads
        // the mode back out of the footer — one rule for the whole window
        // rather than one for the editor and none for anywhere else.
        viewer.vim.on('vim-mode-change', () => queueMicrotask(syncIme));
        // 取り消しの単位（`vimUndo` の註）。立て直したら数え直す。
        vimFrom = null; vimInsert = false;
        viewer.vim.on('vim-mode-change', (e) => noteVimMode(e, viewer.ed));
        // `:w` and `:q` where the fingers put them. Without these, vim style
        // would still need Ctrl+S and Esc — which is exactly the seam that
        // makes a vim mode feel like a costume.
        armVimGrammar();
        armJJ();
    }
    // Sections, in both grammars: `]]` and `[[` walk the outline the way they
    // walk headings in vim.
    // (`armJJ` is defined below.)
    if (viewer.ed) {
        viewer.ed.addCommand(monaco.KeyMod.CtrlCmd | monaco.KeyCode.BracketRight,
            () => hopSection(1));
        viewer.ed.addCommand(monaco.KeyMod.CtrlCmd | monaco.KeyCode.BracketLeft,
            () => hopSection(-1));
    }
    drawViewFoot();
}

/// vim の文法への登録である。`:w` などの ex、`]]`、`za`、`cit` のタグ探し、`ci{` の
/// 内側である。**どのエディタのものでもなく、monaco-vim 全体のもの**なので一度だけである。
///
/// ふつうのエディタで vim を立てたときにだけ登録していたので、起動して
/// いきなり `=` で並べると、並べた側の vim には `:w` も `cit` も無かった
/// （並べた画面に vim を付けたときに気づいた）。どちらの経路から
/// 先に来ても、ここを通る。
let vimGrammarArmed = false;
function armVimGrammar() {
    if (vimGrammarArmed) return;
    vimGrammarArmed = true;
    neutraliseIgnoreCount();
    // eslint-disable-next-line no-undef
    const ex = MonacoVim.VimMode.Vim;
    ex.defineEx('write', 'w', saveFile);
    ex.defineEx('quit', 'q', () => closeView(false));
    ex.defineEx('wq', 'wq', async () => { if (await saveFile()) closeView(false); });
    ex.defineEx('outline', 'outline', () => cmdOutline());
    ex.defineEx('blame', 'blame', () => cmdBlame());
    ex.defineEx('enc', 'enc', (_cm, params) => cmdEncoding((params.args || [])[0]));
    ex.defineEx('ws', 'ws', () => toggleWs());
    ex.defineEx('ruler', 'ruler', () => toggleRuler());
    ex.defineEx('preview', 'preview', () => togglePreview2());
    // cian-tui's viewer verbs, reachable from vim's command line the way
    // they are there. Without these, `:mermaid` and `:summary` answered
    // "Not an editor command" — they existed in the dictionary the listing
    // reads, and the viewer has a different one.
    ex.defineEx('mermaid', 'mermaid', (_cm, p) => ((p.argString || '').trim() === '!' || p.commandName === 'mermaid!' ? cmdMermaidOut() : cmdMermaid()));
    ex.defineEx('summary', 'summary', () => cmdSummary());
    ex.defineEx('edit', 'edit', () => cmdEditExternal());
    ex.defineEx('theme', 'theme', (_cm, p) => cmdTheme((p.args || [])[0]));
    // `argString` だけである。`args` は同じものを分割したもので、足すと
    // `:combine 3` が "33" になり、数として読めずに既定の2行に落ちる
 // `:%!` を入れたとき、同じ書き方で `sort` が
    // `sortsort` になって見つかった。**この行はずっとそうだった。**
    ex.defineEx('combine', 'combine', (_cm, p) => cmdCombine(((p.argString || (p.args || []).join(' ')) || '').trim()));
    // The line operations, which until now could not be reached at all:
    // each needs a file open, and cian's own `:` belongs to the listing,
    // which declines every key while a file is open. They were in the
    // command table, in the help, and unreachable — found by measuring
    // the code for twins, not by anybody using it. Here is where a vim
    // user would look for them anyway.
    for (const op of ['sort', 'rsort', 'uniq', 'han', 'zen', 'expand', 'unexpand', 'reindent']) {
        ex.defineEx(op, op, () => textOp(op));
    }
    // `:s/old/new/g`. monaco-vim has its own substitute, but it does not
    // know cian's — the engine holds the same one the terminal build
    // uses, so the two builds agree on what a pattern means.
    // vi の filter。monaco-vim は範囲を解釈して `line1`/`line2` を渡す
    // （`:%!` なら1行目から最終行、`:'<,'>!` なら選択範囲）。名前が `!`
    // なので `defineEx` の綴りも `!` で、短縮形も同じである。
    // **`argString` だけである。** monaco-vim は同じものを `args`（分割済み）と
    // `argString`（生）の両方に入れるので、足すと `sort` が `sortsort` に
    // なる。
    //
    // 範囲は `p.line` / `p.lineEnd`（0始まり）に入る。`line1`/`line2`
    // ではない。取り違えていたせいで `:.!tr a-z A-Z` がファイル全体を
    // 大文字にする。名前が似ているため取り違えやすく、範囲の名前は
    // `monaco-vim.js` の `parseInput_` にある。
    ex.defineEx('!', '!', (_cm, p) => filterThroughShell(
        ((p.argString || (p.args || []).join(' ')) || '').trim(),
        p.line !== undefined ? p.line + 1 : undefined,
        p.lineEnd !== undefined ? p.lineEnd + 1 : undefined,
    ));
    ex.defineEx('subst', 's', (_cm, p) => cmdSubstitute('s' + (p.argString || '')));
    // `:g/re/d` and `:v/re/d`, spelled as vim spells them.
    ex.defineEx('global', 'g', (_cm, p) => runGlobal(p, false));
    ex.defineEx('vglobal', 'v', (_cm, p) => runGlobal(p, true));
    // `]]` and `[[`, which monaco-vim does not have. `%` it does — it is
    // `moveToMatchedSymbol` and it works; the first version of this
    // replaced it with a worse one, which is what comes of adding a
    // feature without checking whether it is already there.
    // eslint-disable-next-line no-undef
    const vim = MonacoVim.VimMode.Vim;
    vim.defineAction('cianNextSection', () => hopSection(1));
    vim.defineAction('cianPrevSection', () => hopSection(-1));
    vim.mapCommand(']]', 'action', 'cianNextSection', {}, { isJump: true });
    vim.mapCommand('[[', 'action', 'cianPrevSection', {}, { isJump: true });
    // Folding, which monaco-vim also leaves out. Monaco does the folding;
    // this is only the key.
    vim.defineAction('cianFold', () => { const ed = vimEditor(); if (ed) ed.trigger('cian', 'editor.toggleFold'); });
    vim.mapCommand('za', 'action', 'cianFold');
    vim.mapCommand('zA', 'action', 'cianFold');
    // `it` / `at` は、タグの中身とタグごとを指す。monaco-vim は `t` の対象を
    // 持っているが、探すのを CodeMirror の xml-fold に任せていて、Monaco
    // の上にはそれが無い（`tagObject` の註）。
    // eslint-disable-next-line no-undef
    MonacoVim.VimMode.findEnclosingTag = tagObject;
    // eslint-disable-next-line no-undef
    MonacoVim.VimMode.findMatchingTag = () => undefined;
    // `i{` `i(` `i[` `i<` とその別名を登録する。行をまたぐ内側を vim と同じ形に
    // 合わせる（`innerBlock` の註）。**文脈は normal だけである。** 演算子の後はここに
    // 当たり、ビジュアルの `vi{` は今までどおり monaco-vim に任せる。
    // ふつうの `i`（挿入）は完全一致が先に決まるので、次の字を待たない。
    // 割り当ては表の先頭に積まれるので、立て直すたびに足さない。
    if (!innerBlockMapped) {
        innerBlockMapped = true;
        vim.defineMotion('cianInnerBlock', innerBlock);
        for (const [keys, o, c] of [['(', '(', ')'], [')', '(', ')'], ['b', '(', ')'],
            ['[', '[', ']'], [']', '[', ']'], ['{', '{', '}'], ['}', '{', '}'], ['B', '{', '}'],
            ['<', '<', '>'], ['>', '<', '>']]) {
            vim.mapCommand('i' + keys, 'motion', 'cianInnerBlock',
                { textObjectInner: true, cianOpen: o, cianClose: c }, { context: 'normal' });
        }
    }
}

/// `]]` / `[[` — the next or previous section.
///
/// The outline decides what a section is, which is the same answer `:outline`
/// gives. Two ideas of "section" in one editor would be one too many.
let sections = null;

async function hopSection(step) {
    if (!viewer.on || !viewer.ed) return;
    if (!sections) {
        const r = await ask('outline', {});
        sections = r ? r.items.map((i) => i.line) : [];
    }
    if (!sections.length) { say(tr('no headings here', '見出しがありません')); return; }
    const now = viewer.ed.getPosition().lineNumber - 1;
    const to = step > 0
        ? sections.find((n) => n > now)
        : [...sections].reverse().find((n) => n < now);
    if (to === undefined) { say(step > 0 ? tr('that is the last heading', '最後の見出しです') : tr('that is the first heading', '最初の見出しです')); return; }
    viewer.ed.setPosition({ lineNumber: to + 1, column: 1 });
    viewer.ed.revealLineInCenter(to + 1);
}

/// `:g/re/d` from vim's command line. Only `d` is supported as the action,
/// which is the one everybody means — `:g/re/s/…` is `:s` with a filter and
/// that is a different command.
function runGlobal(params, keep) {
    const raw = (params.argString || (params.args || []).join(' ') || '').trim();
    const m = raw.match(/^\/(.*)\/\s*d\s*$/);
    if (!m) { say(tr('write it as :g/regex/d', ':g/正規表現/d の形で書いてください'), true); return; }
    cmdLineFilter(m[1], keep);
}

function drawViewFoot() {
    // The list of names is not a file, so the footer must not offer to save
    // one — it applies a rename, and saying 保存 there would describe
    // something that is not about to happen.
    if (renameList.on) {
        el.vFoot.textContent = tr(`${renameList.paths.length} names   one per line, and keep the order`, `${renameList.paths.length} 件   1行に1つ、順番は変えないこと`)
            + tr('   ·   Ctrl+S applies   Esc ×3 cancels', '   ·   Ctrl+S 適用   Esc ×3 取消');
        return;
    }
    if (viewer.readOnly) {
        el.vFoot.textContent = hex.editing
            ? tr(`hex edit. 0-9 a-f overwrite   ·   offset ${hex.at.toString(16).padStart(8, '0')}`, `16進編集。0-9 a-f で上書き   ·   ${hex.at.toString(16).padStart(8, '0')} 番地`)
              + tr(`${hex.half ? ' (waiting for the low digit)' : ''}   ·   Ctrl+S saves (keeping a .bak)   Esc back`, `${hex.half ? '（あと1けた）' : ''}   ·   Ctrl+S 保存（.bak を残します）   Esc 戻る`)
            : tr('hex. i edits   ·   Esc ×3 closes', '16進表示。i で編集   ·   Esc ×3 閉じる');
        return;
    }
    // In vim style the footer is vim's own — its mode line and its `:` prompt
    // live there, and writing over them would take the command line away.
    if (viewer.vim) return;
    const at = viewer.ed && viewer.ed.getPosition();
    const where = at ? `${at.lineNumber} : ${at.column}` : '';
    el.vFoot.textContent = [
        where,
        viewer.dirty ? tr('unsaved', '未保存') : null,
        styleName(style),
        tr('Ctrl+S saves   Esc ×3 closes', 'Ctrl+S 保存   Esc ×3 閉じる'),
    ].filter(Boolean).join('   ·   ');
}

async function saveFile() {
    // **並べた画面を先に見る。** 並べた画面は `viewer.ed` を捨てて作る
    // （同じ要素に Monaco を2つ立てられない）ので、先に `viewer.ed` を見ると
    // 必ず「開いていない」で戻り、**保存も言い訳もせずに**終わっていた
    if (pair.on) return savePair();
    if (!viewer.ed) return false;
    if (scratch.on) { return saveScratch(); }
    if (remoteMember.on) {
        say(tr('sending to the server…', 'サーバへ送っています…'));
        const r = await ask('remotesave', { lines: viewer.ed.getValue().split(/\r?\n/) });
        if (!r) return false;
        viewer.base = viewer.ed.getModel().getAlternativeVersionId();
        viewer.dirty = false;
        // The file *is* the disk now, so the gutter has nothing left to say.
        clearDiskDiff();
        drawViewFoot();
        say(tr(`${r.saved} written back to the server`, `${r.saved} をサーバへ書き戻しました`));
        return true;
    }
    if (member.on) {
        if (!member.writable) { say(tr('writing back into a tar is not built yet', 'tar への書き戻しはまだです'), true); return false; }
        const r = await ask('archivesave', { lines: viewer.ed.getValue().split(/\r?\n/) });
        if (!r) return false;
        viewer.base = viewer.ed.getModel().getAlternativeVersionId();
        viewer.dirty = false;
        // The file *is* the disk now, so the gutter has nothing left to say.
        clearDiskDiff();
        drawViewFoot();
        say(tr(`${r.saved} written back into ${r.archive}`, `${r.saved} を ${r.archive} に書き戻しました`));
        return true;
    }
    if (viewer.readOnly) { say(tr('the hex view cannot be saved', '16進表示は保存できません'), true); return false; }
    // The editor is holding a list of names rather than a file's contents.
    if (renameList.on) {
        const ok = await applyRenameList();
        if (ok) { renameList.on = false; await closeView(false); }
        return ok;
    }
    const lines = viewer.ed.getValue().split(/\r?\n/);
    let r = await ask('save', { lines });
    if (!r) return false;
    // **Somebody else wrote to it while it was open.** The engine refuses
    // rather than writing, and this is the question that gets asked — because
    // the alternative is what used to happen: the save went through and their
    // work was gone, with nothing on screen to say it had been there.
    //
    // Not merged. cian is not a merge tool, and guessing on top of somebody
    // else's writing is worse than stopping.
    if (r.conflict) {
        const pick = await confirm(tr('It changed while you had it open', '開いている間に、ファイルが変わりました'),
            `${r.conflict}\n\n` + tr('Overwriting loses what they wrote.', '上書きすると、外で書き換えられた内容が消えます。'),
            {
                yes: tr('look at the difference', '差分を見る'),
                extras: [
                    { key: 'o', label: tr('overwrite anyway', 'それでも上書き') },
                    { key: 'a', label: tr('save as…', '別名で保存…') },
                ],
            });
        if (!pick) { say(tr('stopped. nothing was written', 'やめました。何も書いていません')); return false; }
        if (pick === 'a') return saveAsPrompt();
        if (pick !== 'o') { await showDiskDiff(); return false; }
        r = await ask('save', { lines, force: true });
        if (!r) return false;
    }
    viewer.base = viewer.ed.getModel().getAlternativeVersionId();
    viewer.dirty = false;
    clearDiskDiff();
    drawViewFoot();
    say(tr(`saved ${r.saved} (${r.lines} lines)`, `${r.saved} を保存しました（${r.lines} 行）`));
    // The listing shows a size and a date; both just changed.
    await reread();
    return true;
}

/// What is on disk now, beside what is in the editor.
///
/// The reader's own two-pane comparison, on a copy of the file as it stands —
/// so the question "what did they change" is answered by the thing that
/// already answers it, rather than by a second diff written for this dialog.
async function showDiskDiff() {
    const fresh = await ask('viewpath', { path: viewer.path });
    if (!fresh) return;
    show(tr('What is on disk now', 'いまディスクにあるもの'),
        tr('yours is still in the editor. nothing has been written', 'あなたの編集はエディタに残っています。まだ何も書いていません'),
        (fresh.lines || []).map((t, i) => ({ n: String(i + 1), label: t })),
        { foot: tr('Esc back to your copy', 'Esc 自分の編集に戻る') });
}

/// Write somewhere else instead, leaving theirs alone.
async function saveAsPrompt() {
    const here = (viewer.path || '').replace(/[\\/][^\\/]*$/, '');
    const name = await askFor(tr('save as', '別名で保存'), `${viewer.name}`, {
        wide: true,
        hint: tr('a name beside the original', '元と同じフォルダに、別の名前で'),
    });
    if (!name) { say(tr('stopped', 'やめました')); return false; }
    const sep = here.includes('\\') ? '\\' : '/';
    const r = await ask('saveas', { path: `${here}${sep}${name}`, lines: viewer.ed.getValue().split(/\r?\n/) });
    if (!r) return false;
    viewer.base = viewer.ed.getModel().getAlternativeVersionId();
    viewer.dirty = false;
    clearDiskDiff();
    drawViewFoot();
    say(tr(`saved as ${r.saved}`, `${r.saved} として保存しました`));
    await reread();
    return true;
}

/// Leaving. An unsaved file asks first — the only door out of an editor that
/// can lose work.
async function closeView(ask_first = true) {
    if (ask_first && (viewer.dirty || pairDirty())) {
        if (!await confirm(tr(`${viewer.name} has unsaved edits`, `${viewer.name} は未保存です`), tr('closing loses them', '閉じると編集は失われます'))) {
            // **断ったら、編集に戻す。** 確認のダイアログが焦点を持っていったまま
            // なので、いいえ と答えた人の次の打鍵がどこにも入らなかった。
            const ed = vimEditor();
            if (ed) ed.focus();
            return;
        }
    }
    setViewerOn(false);
    viewer.dirty = false;
    renameList.on = false;
    stopHex();
    reading = false;
    el.vRead.hidden = true;
    el.vRead.replaceChildren();
    member.on = false;
    remoteMember.on = false;
    scratch.on = false;
    if (pair.vims) { for (const v of pair.vims) v.dispose(); pair.vims = null; }
    if (pair.ed) { pair.ed.dispose(); pair.ed = null; }
 // **落とした複製は、閉じたら消す**。大きさに関係なく。
    // 保存せずに閉じたなら複製ごと捨てる。単体で開いたリモートのファイルも同じである。
    if (pair.base || remoteMember.on || comparing) ask('dropfetched', {}).catch(() => {});
    comparing = false;
    pair.base = null;
    pair.on = false;
    // Only when the door is being used, not when stepping between files.
    if (ask_first) openFiles.list = [];
    if (viewer.vim) { viewer.vim.dispose(); viewer.vim = null; }
    el.vPic.replaceChildren();
    pic.node = null;
    el.vPic.hidden = true;
    el.vBody.hidden = false;
    el.view.hidden = true;
    el.status.focus?.();
}

/// Editing a binary, one byte at a time.
///
/// **Overwrite only.** Offsets never shift and the file cannot change size,
/// which is the difference between editing a binary and corrupting one: an
/// inserted byte moves everything after it, and in a binary those offsets are
/// usually written down inside the file itself.
///
/// Two hex digits make a byte, so the first one is remembered and shown as
/// pending rather than applied — half a byte written is a byte nobody meant.
const hex = { editing: false, at: 0, half: null };

function startHex() {
    if (!viewer.readOnly) return;
    hex.editing = true;
    hex.at = 0;
    hex.half = null;
    viewer.ed.updateOptions({ readOnly: true });
    markHexByte();
    drawViewFoot();
    say(tr('hex edit. 0-9 a-f overwrite, Ctrl+S saves', '16進編集。0-9 a-f で上書き、Ctrl+S で保存'));
}

function stopHex() {
    hex.editing = false;
    hex.half = null;
    if (viewer.ed) viewer.ed.deltaDecorations(hexMark, []);
    hexMark = [];
    drawViewFoot();
}

let hexMark = [];

/// Show which byte the next digit lands on. A hex editor with no cursor is a
/// hex editor you overwrite the wrong byte with.
function markHexByte() {
    if (!viewer.ed) return;
    const line = Math.floor(hex.at / 16) + 1;
    // The dump is `oooooooo  xx xx …` — two hex digits per byte, a space
    // between, and an extra space after the eighth.
    const col = 11 + (hex.at % 16) * 3 + (hex.at % 16 >= 8 ? 1 : 0);
    hexMark = viewer.ed.deltaDecorations(hexMark, [{
        range: new (window.monaco.Range)(line, col, line, col + 2),
        options: { inlineClassName: 'hexcur' },
    }]);
    viewer.ed.revealLineInCenterIfOutsideViewport(line);
}

async function hexDigit(ch) {
    const v = parseInt(ch, 16);
    if (Number.isNaN(v)) return;
    if (hex.half === null) {
        hex.half = v;
        drawViewFoot();
        return;
    }
    const byte = (hex.half << 4) | v;
    hex.half = null;
    const r = await ask('hexset', { at: hex.at, byte });
    if (!r) return;
    // One line back, not the file: a dump of a large binary is a lot of text
    // to resend because two digits changed.
    // Through the model, not the editor: `executeEdits` is a no-op while the
    // editor is read-only, and the editor has to stay read-only or the digits
    // would be typed into the dump as text. The first version saved the right
    // bytes and showed the old ones.
    const model = viewer.ed.getModel();
    const line = r.line + 1;
    model.applyEdits([{
        range: new (window.monaco.Range)(line, 1, line, model.getLineMaxColumn(line)),
        text: r.text,
    }]);
    viewer.dirty = true;
    hex.at += 1;
    markHexByte();
    drawViewFoot();
}

async function saveHex() {
    const r = await ask('hexsave', {});
    if (!r) return;
    viewer.dirty = false;
    await reread();
    say(tr(`saved ${r.saved} (the original is in ${r.backup})`, `${r.saved} を保存しました（元は ${r.backup} に残しました）`));
}

/// Three of the same key in a row is the way out.
///
/// The terminal build's rule, taken rather than invented — and the reason it
/// exists is worth keeping with it. One press must not close a file with
/// unsaved work in it, and Esc is pressed by reflex, so a single Esc closing
/// the editor would make it the most dangerous key on the keyboard in the one
/// grammar where it is hit without thinking. Three in a row is not a stray
/// keystroke.
///
/// It counts silently. A tally along the bottom, raised by a key pressed in
/// error, is noise exactly when it is least wanted; `?` says how to leave.
const wayOut = { key: null, times: 0 };

/// Whether vim is taking text right now.
///
/// Read off the mode line, because that is where vim itself says so — and
/// because this listener runs in the capture phase, before monaco-vim has
/// seen the key, the line still reads INSERT on the press that leaves insert
/// mode. Which is what is wanted: that press is leaving insert, not asking to
/// leave the file.
/// 並べた画面の vim が、何かの途中かを返す。挿入・ビジュアル・打ちかけ・`:` の入力が対象である。
/// document の capture で見るので、monaco-vim がその Esc を受け取る**前**の状態だ。
function pairVimBusy(e) {
    if (e && e.target && e.target.closest && e.target.closest('.pair-vim')) return true;
    const a = activeVim();
    const st = a && a.vim.state && a.vim.state.vim;
    if (!st) return false;
    const is = st.inputState;
    return Boolean(st.insertMode || st.visualMode || (is && (is.operator
        || is.keyBuffer.length || is.prefixRepeat.length || is.motionRepeat.length)));
}

function vimTyping() {
    return !!viewer.vim && /INSERT|REPLACE/.test(el.vFoot.textContent || '');
}

document.addEventListener('keydown', (e) => {
    if (!el.ask.hidden) return;
    if (!viewerHasKeys()) return;
    // The picture keys. A terminal draws images as half-blocks, where zooming
    // has nothing to show; this window has the pixels.
    if (pic.node && !e.ctrlKey && !e.metaKey && !e.altKey) {
        if (e.key === '+' || e.key === '=') {
            e.stopPropagation(); e.preventDefault(); zoomPicture(1.25); return;
        }
        if (e.key === '-') { e.stopPropagation(); e.preventDefault(); zoomPicture(1 / 1.25); return; }
        if (e.key === '0') {
            e.stopPropagation(); e.preventDefault();
            pic.fit = false; pic.at = 1; pic.ox = 0; pic.oy = 0; paintPicture(); return;
        }
        if (e.key === 'f') {
            e.stopPropagation(); e.preventDefault();
            pic.fit = true; pic.ox = 0; pic.oy = 0; paintPicture(); return;
        }
    }
    // **嵌まっているパネルから出る鍵である。**
    //
    // `Shift+H` 左の一覧へ、`Shift+L` 右の一覧へ、`Shift+J` 下のシェルへ移る。
    // 端末版とまったく同じ3つを使う（viewer.rs:800）。一覧の側はもともと `Shift+J`
    // でシェルへ行くので、覚えることは増えない。`Tab` も端末版と同じく
    // 反対側へ渡る（keys.rs:307「A floating panel covers the window; there is
    // no other side of it to cross to」。嵌まっていれば、向こう側がある）。
    //
    // vim の `H` `L` は画面の上端・下端、`J` は行の連結だが、**ウィンドウ側の割り当てのほうを
    // 採る**のは端末版がそう決めたから。連結は `:combine` が持っている。
    // **vim の流儀で、読んでいるときだけである。** notepad の流儀はいつでも文字を
    // キー入力を受けているペインなので、`Shift+H` は大文字の H だ（端末版も `editing: false`
    // を要求している）。
    if (viewerDock && viewer.vim && !vimTyping() && !hex.editing && !viewer.zPending
        && !el.vFoot.querySelector('input')
        && !e.ctrlKey && !e.metaKey && !e.altKey) {
        // 物理位置で見る。`?` と `ZZ` と同じ理由（配列と IME で `key` はぶれる）。
        const to = e.shiftKey
            ? ({ KeyH: 'left', KeyL: 'right', KeyJ: 'shell' })[e.code]
            : (e.key === 'Tab' ? (viewerDock === 'left' ? 'right' : 'left') : null);
        if (to) {
            e.stopPropagation();
            e.preventDefault();
            if (to === 'shell') {
                if (term.on) { setShellFocus(true); say(tr('shell', 'シェル')); } else openShell();
            } else {
                focusPane(to);
            }
            return;
        }
    }
    // F12 は、嵌まっているパネルをウィンドウいっぱいに広げる／戻す。
    //
    // 一覧とシェルの F12 と同じ鍵で同じこと（端末版 viewer.rs:757「F12 zooms
    // the pane the panel is docked in — the same zoom the listings and the
    // shell have」）。ここで受けるのは、キーがパネルにあるあいだ一覧のハンドラが
    // 降りているからである。鍵が1つでも、ハンドラはパネルごとに必要になる。
    // **嵌まっているときだけである。** ウィンドウを覆っているパネルの下で広げても、見える
    // ものは何も変わらないのに「左ペインを広げました」と言う。画面に出ない
    // 変化を言葉だけが報告する、いちばん質の悪い形になる。
    if (viewerDock && e.key === 'F12' && !e.shiftKey && !e.ctrlKey && !e.metaKey && !e.altKey) {
        e.stopPropagation();
        e.preventDefault();
        zoomFocused();
        return;
    }
    // `ZZ` saves and closes, `ZQ` closes without saving.
    //
    // The two the fingers reach for first when leaving vim, and monaco-vim
    // has neither — `mapCommand('ZZ', …)` does not take, so this counts the
    // `Z` itself. `Z` alone is a prefix in vim and commands nothing, so
    // holding it costs nothing; anything else clears it.
    if (viewer.vim && !vimTyping() && !hex.editing
        && !e.ctrlKey && !e.metaKey && !e.altKey) {
        // 物理位置で見る。`?` と同じ理由（配列と IME で `key` はぶれる）。
        if (e.code === 'KeyZ' && e.shiftKey) {
            e.stopPropagation();
            e.preventDefault();
            if (viewer.zPending) {
                viewer.zPending = false;
                saveFile().then((ok) => { if (ok) closeView(false); });
            } else {
                viewer.zPending = true;
            }
            return;
        }
        if (viewer.zPending && e.code === 'KeyQ' && e.shiftKey) {
            viewer.zPending = false;
            e.stopPropagation();
            e.preventDefault();
            // `ZQ` is "leave, and I mean it" — `closeView(false)` is the door
            // that does not ask, which is the whole of what ZQ means.
            closeView(false);
            return;
        }
        viewer.zPending = false;
    }
    // `?` — what can be done *in here*, which is not the same question as
    // what cian can do.
    //
    // **The hint bar has advertised `? キー一覧` since the bar was written and
    // nothing was bound to it**, so the key went to vim, which reads `?` as
    // "search backwards" and put up a box saying `? (javaScript regexp)`.
    // cian-tui binds it (viewer.rs:1065) to the viewer's own manual; this is
    // the same idea over the section the window's help already has.
    //
    // Only in vim style, and only when the keys are commands: in notepad
    // style `?` is a character, and so it is in the middle of a word.
    // `e.key` で当てるだけでは足りない。日本語キーボードでは同じ刻印が
    // 違う `key` で届きうるし、IME が拾っている間は `Process` になる。
    // `?` は JIS でも US でも `Slash` の位置なので、物理キーでも受ける。
    if ((e.key === '?' || (e.code === 'Slash' && e.shiftKey))
        && viewer.vim && !vimTyping() && !hex.editing
        && !e.ctrlKey && !e.metaKey && !e.altKey) {
        e.stopPropagation();
        e.preventDefault();
        viewerHelp();
        return;
    }
    // Shift+Enter opens the file's own menu, the key cian-tui puts it on in
    // the viewer as well as in a listing. Before the editor sees it: in
    // notepad style a plain Enter is a newline, and this one is not.
    if (e.key === 'Enter' && e.shiftKey && !hex.editing) {
        e.stopPropagation();
        e.preventDefault();
        openMenu(VIEWER_MENU);
        return;
    }
    // The hex editor owns its keys while it is on.
    if (hex.editing) {
        if (e.key === 'Escape') { e.stopPropagation(); e.preventDefault(); stopHex(); return; }
        if (e.key === 's' && mod(e)) {
            e.stopPropagation();
            e.preventDefault();
            saveHex();
            return;
        }
        if (/^[0-9a-fA-F]$/.test(e.key) && !e.ctrlKey && !e.metaKey) {
            e.stopPropagation();
            e.preventDefault();
            hexDigit(e.key);
            return;
        }
        // Moving between bytes, so a mistake is walked back to rather than
        // restarted from the top.
        const step = { ArrowRight: 1, ArrowLeft: -1, ArrowDown: 16, ArrowUp: -16 }[e.key];
        if (step) {
            e.stopPropagation();
            e.preventDefault();
            hex.at = Math.max(0, hex.at + step);
            hex.half = null;
            markHexByte();
            drawViewFoot();
            return;
        }
    }
    if (viewer.readOnly && !hex.editing && e.key === 'i') {
        e.stopPropagation();
        e.preventDefault();
        startHex();
        return;
    }
    // Not while the question is up. Esc answers it — and counting those
    // presses toward another way out would mean declining to close three
    // times and being asked a fourth.
    if (!el.ask.hidden) { wayOut.key = null; wayOut.times = 0; return; }

    // F3 is nobody's editing key, so it is the one door that opens on a single
    // press. Esc and Backspace are both, which is why they take three.
    // Between the differences, when two files are side by side.
    if (e.key === 'F7' && pair.ed) {
        e.stopPropagation();
        e.preventDefault();
        hopDiff(e.shiftKey ? -1 : 1);
        return;
    }
    // `L` — the same comparison as a list. The editor is the better way to
    // *read* a difference; the list is the better way to take one out of the
    // window (`c`, `w`) or ask about it (`x`), and it folds the identical runs
    // away. Both, one key apart, rather than one of them behind the other.
    if (e.key === 'L' && pair.on && !e.ctrlKey && !e.metaKey) {
        e.stopPropagation();
        e.preventDefault();
        compareAsList = true;
        closeView(false).then(() => cmdCompare());
        return;
    }
    // Reading the rendered document: Esc goes back to the source rather than
    // out of the file, because "back one step" is what Esc means everywhere
    // else in here. (Ctrl+E does both directions, and is taken in the capture
    // listener in renderer/editorcommands.js — Monaco claims that chord.)
    if (reading && e.key === 'Escape') {
        e.stopPropagation();
        e.preventDefault();
        togglePreview2();
        return;
    }
    if (e.key === 'F3') {
        e.stopPropagation();
        e.preventDefault();
        wayOut.key = null;
        wayOut.times = 0;
        closeView();
        return;
    }
    // Between the open files, when there is more than one.
    // The grep's hits, from inside the file one of them opened.
    if (e.key === 'n' && mod(e)) {
        e.stopPropagation();
        e.preventDefault();
        hopHit(e.shiftKey ? -1 : 1);
        return;
    }
    if ((e.key === 'F2') && openFiles.list.length > 1) {
        e.stopPropagation();
        e.preventDefault();
        openNth(openFiles.at + (e.shiftKey ? -1 : 1));
        return;
    }

    // A comparison closes on one Esc.
    //
    // The three-press rule exists for a file you are *editing*: Esc is vim's
    // way out of half a command, and a single one must not throw the file
    // away. A side-by-side comparison is something you opened to look at, and
    // three presses to put it down is three presses. `closeView` still asks
    // if either side has unsaved edits, which is the thing the rule was
    // protecting.
    //
    // **vim が何かの途中なら、Esc はそちらのものである。** 並べた画面にも vim を
 // 付けたので、挿入を抜ける Esc・ビジュアルを抜ける Esc・
    // `c` の打ちかけを取り消す Esc・`:` の入力を閉じる Esc で比較ごと閉じて
    // しまう。何もしていないノーマルモードなら、今までどおり1回で閉じる
    // 比較は Esc 一回で閉じられなければならない。
    if (e.key === 'Escape' && pair.on && !pairVimBusy(e)) {
        e.stopPropagation();
        e.preventDefault();
        wayOut.key = null;
        wayOut.times = 0;
        closeView();
        return;
    }
    // Backspace deletes in notepad style, so it is not offered as a way out
    // there. In vim style it is, but not while insert mode has the keyboard.
    const doors = viewer.vim
        ? (vimTyping() ? [] : ['Escape', 'Backspace'])
        : ['Escape'];
    if (!doors.includes(e.key)) {
        wayOut.key = null;
        wayOut.times = 0;
        return;
    }
    // The same key three times. Esc, Backspace, Esc is three presses and no
    // intent — it is a hand looking for something.
    if (wayOut.key !== e.key) {
        wayOut.key = e.key;
        wayOut.times = 0;
    }
    wayOut.times += 1;
    if (wayOut.times < 3) return;
    wayOut.key = null;
    wayOut.times = 0;
    // Not stopped on the way through: the editor still gets its Esc, which is
    // how vim leaves whatever it was in the middle of. The third press asks
    // only when there is something to lose.
    closeView();
}, true);

/// Ctrl+Enter: a folder to the other pane, a file to your own application.
///
/// One key with two answers, because that is the terminal build's — and the
/// two share a question ("open this somewhere other than here") rather than
/// being two features that happen to sit on one chord.
async function openOut() {
    const r = await ask('open', { pane: state.focus });
    if (!r) return;
    if (r.view) {
        state[r.pane] = r.view;
        draw(r.pane);
        say(tr(`opened ${r.name} on the ${r.pane === 'left' ? 'left' : 'right'}`, `${r.name} を${r.pane === 'left' ? '左' : '右'}で開きました`));
    } else {
        say(tr(`opened ${r.opened} in its default app`, `${r.opened} を既定のアプリで開きました`));
    }
}
