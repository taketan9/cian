'use strict';
// シェルのパネルの開閉と、分割の配置を持つ。

// The shell.
//
// **The terminal is in the engine.** Electron's usual answer is node-pty — a
// native module wanting a C++ toolchain and a rebuild against Electron's ABI,
// which is the several gigabytes this project already refused once. cian-pty
// is portable-pty and vt100, both plain Rust, and it is the same emulator the
// terminal build reads its shell through. So the window here knows nothing
// about escape sequences: it is handed a grid and it draws it. Interpreting
// them is a job with twenty years of edge cases in it, and a second answer to
// any of them is how two front ends stop looking like one program.
const term = { on: false, focused: false, rows: 24, cols: 80, tabs: 1, tab: 0, showing: null, names: [], at: { row: 0, col: 0 } };

/// How many cells fit. Measured from a real character rather than assumed:
/// the font is whatever the machine had, and three of the four looks disagree
/// about the size.
/// How big one character cell is, measured in the box the shell is drawn in.
///
/// The probe used to be a bare span dropped into the panel, which inherited
/// the *listing's* line height (--cell-h, made for rows you click on) and was
/// then multiplied by a hopeful 1.25 — so the panel was told it had seven
/// rows where twelve fitted, and two thirds of the shell was empty. It wears
/// `.sgrid` now, so it is measured under the rules the real thing is drawn
/// under, and ten lines are measured rather than one so rounding cannot
/// accumulate.
function measureCell() {
    const probe = document.createElement('div');
    probe.className = 'sgrid';
    probe.textContent = Array.from({ length: 10 }, () => 'M'.repeat(100)).join('\n');
    probe.style.cssText = 'position:absolute;visibility:hidden;left:-9999px;top:0;'
        + 'width:auto;height:auto;padding:0';
    el.sPanes.append(probe);
    const box = probe.getBoundingClientRect();
    const w = box.width / 100;
    const h = box.height / 10;
    probe.remove();
    return { w: w || 8, h: h || 20 };
}

/// The whole panel in cells. The engine divides this by each pane's share, so
/// a pane knows the width it actually has rather than the panel's — a shell
/// that thinks it is full width wraps at the wrong column, which is the
/// classic broken-split look.
function shellSize() {
    const { w, h } = measureCell();
    const box = el.sPanes.getBoundingClientRect();
    return {
        cols: Math.max(20, Math.floor((box.width - 16) / w)),
        rows: Math.max(4, Math.floor((box.height - 8) / h)),
    };
}

async function openShell(opts = {}) {
    const takeKeys = opts.focus !== false;
    el.shell.hidden = false;
    term.on = true;
    setShellFocus(takeKeys);
    const size = shellSize();
    term.rows = size.rows;
    term.cols = size.cols;
    const r = await ask('shellopen', { pane: state.focus, ...size });
    if (!r) { closeShell(); return; }
    takeShell(r);
    if (takeKeys) say(tr('shell. Esc goes back to the files', 'シェル。Esc でファイルへ戻る'));
    else draw('left');
}

function closeShell() {
    term.on = false;
    setShellFocus(false);
    el.shell.hidden = true;
}

/// Focus without closing. The panel stays visible while the files have the
/// keys — which is the point of docking it rather than opening it instead.
function blurShell() {
    setShellFocus(false);
    say(tr('back to the files (Shift+J returns to the shell)', 'ファイルへ戻りました（Shift+J でシェルへ）'));
}

/// A reply that carries a screen and the strip that belongs beside it.
/// How many split panes the shell is showing. Counted from the boxes on the
/// screen, which is the same thing the engine's `active_pane_count()` counts —
/// the menu asks so it can leave "type into all of them" out when there is
/// only one of them.
function shellPaneCount() {
    return el.sPanes.querySelectorAll('.sgrid').length || 1;
}

function takeShell(r) {
    if (r.gone) { closeShell(); return; }
    term.tabs = r.tabs ?? 1;
    term.tab = r.tab ?? 0;
    term.showing = r.showing ?? null;
    term.sync = !!r.sync;
    if (r.names) term.names = r.names;
    el.shell.classList.toggle('sync', term.sync);
    if (r.panes) { layoutShell(r.panes); layoutShellDividers(r.dividers); }
}

/// Place the panes where the engine said, and draw each one's screen.
///
/// Absolute positions from fractions, because the layout is a tree the engine
/// has already turned into rectangles. Deriving it again here out of nested
/// boxes would be the same arithmetic written twice.
/// A draggable handle on each inner split boundary.
///
/// cian-tui reaches these through `DividerTarget::ShellSplit`; a window has a
/// pointer, and four shells side by side with a boundary that can only be
/// moved by Ctrl+Shift+arrow is four shells you leave at whatever width they
/// started. The boxes come from the engine, which is where the tree is.
function layoutShellDividers(dividers) {
    for (const n of [...el.sPanes.querySelectorAll('.scut')]) n.remove();
    for (const d of dividers || []) {
        const cut = document.createElement('div');
        cut.className = `scut ${d.down ? 'h' : 'v'}`;
        cut.style.left = `${d.x * 100}%`;
        cut.style.top = `${d.y * 100}%`;
        if (d.down) cut.style.width = `${d.w * 100}%`;
        else cut.style.height = `${d.h * 100}%`;
        cut.addEventListener('mousedown', (e) => {
            e.preventDefault();
            e.stopPropagation();
            // The split's own box, taken from the divider: the boundary sits
            // inside it, so its extent is what the ratio is a fraction of.
            const box = el.sPanes.getBoundingClientRect();
            const spanStart = d.down ? d.y - dividerSpan(d).before : d.x - dividerSpan(d).before;
            const span = dividerSpan(d).total;
            const move = (ev) => {
                const at = d.down
                    ? (ev.clientY - box.top) / box.height
                    : (ev.clientX - box.left) / box.width;
                const ratio = span > 0 ? (at - spanStart) / span : 0.5;
                ask('shellsetratio', { id: d.id, down: d.down, ratio })
                    .then((r) => r && takeShell(r));
            };
            const up = () => {
                window.removeEventListener('mousemove', move);
                window.removeEventListener('mouseup', up);
                el.work.classList.remove('dragging');
                if (term.on) ask('shellresize', shellSize());
            };
            el.work.classList.add('dragging');
            window.addEventListener('mousemove', move);
            window.addEventListener('mouseup', up);
        });
        el.sPanes.append(cut);
    }
}

/// How much of the panel the split holding this divider covers, and how far
/// its near edge is from the divider. Worked out from the panes either side —
/// the engine sends the boundary, and the two boxes it separates say how wide
/// the thing being divided is.
function dividerSpan(d) {
    let lo = d.down ? d.y : d.x;
    let hi = lo;
    for (const n of el.sPanes.querySelectorAll('.sgrid')) {
        const st = n.style;
        const a = parseFloat(d.down ? st.top : st.left) / 100;
        const b = a + parseFloat(d.down ? st.height : st.width) / 100;
        // Only the boxes this boundary actually touches.
        if (Math.abs(b - (d.down ? d.y : d.x)) < 0.002) lo = Math.min(lo, a);
        if (Math.abs(a - (d.down ? d.y : d.x)) < 0.002) hi = Math.max(hi, b);
    }
    return { before: (d.down ? d.y : d.x) - lo, total: Math.max(0.01, hi - lo) };
}

function layoutShell(panes) {
    // "Which pane has the keys" is a question only a split can ask. With one
    // pane the answer is the panel's own top edge, already accented, and
    // drawing the frame as well put a second accent line a few pixels under
    // the first — see the stylesheet.
    el.shell.classList.toggle('split', panes.length > 1);
    const have = new Map([...el.sPanes.children].map((n) => [Number(n.dataset.id), n]));
    const want = new Set(panes.map((p) => p.id));
    for (const [id, node] of have) if (!want.has(id)) node.remove();
    for (const p of panes) {
        let node = have.get(p.id);
        if (!node) {
            node = document.createElement('div');
            node.className = 'sgrid';
            node.dataset.id = p.id;
            node.addEventListener('mousedown', () => focusPaneOf(p.id));
            el.sPanes.append(node);
        }
        node.style.left = `${p.x * 100}%`;
        node.style.top = `${p.y * 100}%`;
        node.style.width = `${p.w * 100}%`;
        node.style.height = `${p.h * 100}%`;
        node.classList.toggle('on', p.focused && term.focused);
        if (p.screen) drawShell(p.screen, node);
    }
}

async function focusPaneOf(id) {
    // Step until it lands: the engine owns the order, and asking it to move
    // one at a time is cheaper than teaching the window the tree.
    for (let i = 0; i < 8 && term.showing !== id; i++) {
        const r = await ask('shellfocus', { step: 1 });
        if (!r) return;
        takeShell(r);
    }
    setShellFocus(true);
}
