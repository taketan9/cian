'use strict';
// ペインとシェルの大きさの配分と、プレビューを持つ。

/// The two dividers, moved by Ctrl+Shift+arrow.
///
/// `main` is the share given to the *files* and `panes` the share given to
/// the left pane, which is how the terminal build holds them (`main_pct`,
/// `panes_pct`). The help has listed this key since the beginning and the
/// listing had no handler for it at all — only the shell's inner splits did.
const layout = { main: 75, panes: 50 };
const MIN_PCT = 15;
const STEP_PCT = 4;

function applyLayout(remember = true) {
    const clamp = (v) => Math.max(MIN_PCT, Math.min(100 - MIN_PCT, v));
    layout.main = clamp(layout.main);
    layout.panes = clamp(layout.panes);
    const r = document.documentElement.style;
    r.setProperty('--main-pct', `${layout.main}%`);
    r.setProperty('--panes-pct', `${layout.panes}%`);
    if (term.on) ask('shellresize', shellSize());
    // Measured after the boxes have moved, not from the percentages.
    requestAnimationFrame(placeGrips);
    if (remember) {
        ask('remember', { key: 'gui_main_pct', value: String(Math.round(layout.main)) });
        ask('remember', { key: 'gui_panes_pct', value: String(Math.round(layout.panes)) });
    }
}

/// Put the two grips on the seams they move.
///
/// Measured from the real boxes rather than computed from the percentages:
/// the seam between the panes is a 1px flex gap and the one above the shell
/// is a border, and neither is at exactly the fraction — the borders, the
/// gap and the foot bars all move it.
function placeGrips() {
    const panes = el.panes.getBoundingClientRect();
    // 左のペインを返す。パネルが左に嵌まっていればそれが左のペインである。隠れたペインを
    // 測ると矩形は 0 で、縦の掴み手がウィンドウの左端に寄る（型④）。
    const left = (viewerDock === 'left' ? el.view : el.left).getBoundingClientRect();
    el.gripPanes.style.top = `${panes.top}px`;
    el.gripPanes.style.height = `${panes.height}px`;
    el.gripPanes.style.left = `${left.right - 4}px`;
    // **広げているあいだは、境界を掴めない。**
    //
    // F12 で1つのペインがウィンドウを埋めているとき、動かす境界はもう画面に無い。それでも
    // 掴めたままで、シェルを広げると `#panes` は `display: none` なのに、その
 // 上を縦の掴み手が横切っていた。見えない境界を
    // 動かすと、戻したときに知らない割り方になっている。
    const zoomed = !!el.work.dataset.zoom;
    el.gripPanes.hidden = zoomed || el.panes.classList.contains('one');
    const shellShown = term.on && !el.shell.hidden && !zoomed;
    el.gripMain.hidden = !shellShown;
    if (shellShown) {
        el.gripMain.style.top = `${el.shell.getBoundingClientRect().top - 4}px`;
    }
}

/// Drag a divider. The percentage follows the pointer directly — a divider
/// that moves by a step per drag is a scrollbar, not a divider.
function startGripDrag(which, e) {
    e.preventDefault();
    document.body.classList.add('dragging');
    const work = el.work.getBoundingClientRect();
    const move = (ev) => {
        if (which === 'panes') {
            layout.panes = ((ev.clientX - work.left) / work.width) * 100;
        } else {
            layout.main = ((ev.clientY - work.top) / work.height) * 100;
        }
        applyLayout(false);
        placeGrips();
    };
    const done = () => {
        document.removeEventListener('mousemove', move);
        document.removeEventListener('mouseup', done);
        document.body.classList.remove('dragging');
        // Written down once, at the end — not on every pixel of the drag.
        applyLayout();
        saySplit();
    };
    document.addEventListener('mousemove', move);
    document.addEventListener('mouseup', done);
}

/// Move a divider from the keyboard — **the one door**, wherever the keys are.
///
/// In the shell the arrow first tries the nearest inner split along that axis;
/// only when there is none does it move the outer divider along the same axis.
/// That is the terminal build's rule (`keys.rs resize_split`), and it is what
/// makes the key mean "make the thing I am looking at bigger" in both places.
///
/// **Every arrow, not two.** With no inner split, Left/Right used to do
/// nothing from the shell — reported as「シェルパネルで
/// Meta+Shift+矢印でウィンドウのサイズ変更ができなかった。ファイラパネルではできる」。
/// The panel's own capture handler was calling `shellresizepane` directly and
/// stopping the event, so this function was never reached at all: a second
/// copy of the rule that had only half of it.
function resizeSplit(key) {
    if (term.on && term.focused) {
        const wider = key === 'ArrowRight' || key === 'ArrowDown';
        const down = key === 'ArrowUp' || key === 'ArrowDown';
        ask('shellresizepane', { wider, down }).then((r) => {
            if (r && r.moved) { takeShell(r); return; }
            // No split that way: the outer divider along the same axis.
            if (key === 'ArrowUp') layout.main -= STEP_PCT;
            else if (key === 'ArrowDown') layout.main += STEP_PCT;
            else if (key === 'ArrowRight') layout.panes += STEP_PCT;
            else if (key === 'ArrowLeft') layout.panes -= STEP_PCT;
            applyLayout();
            // Said, as it is from the listing. From inside the shell the pane
            // divider is off-screen above, so without a line the key looks
            // like it did nothing at all — which is what it used to do.
            saySplit();
            if (r) takeShell(r);
        });
        return;
    }
    if (key === 'ArrowRight') layout.panes += STEP_PCT;
    else if (key === 'ArrowLeft') layout.panes -= STEP_PCT;
    // Down gives the files more room, which is to say the shell less.
    else if (key === 'ArrowDown') layout.main += STEP_PCT;
    else if (key === 'ArrowUp') layout.main -= STEP_PCT;
    else return;
    applyLayout();
    saySplit();
}

/// Where the two dividers stand now. One sentence, so the shell and the
/// listing report a move the same way.
function saySplit() {
    say(tr(`files ${Math.round(layout.main)}%   left pane ${Math.round(layout.panes)}%`,
           `ファイル ${Math.round(layout.main)}%   左ペイン ${Math.round(layout.panes)}%`));
}

/// `:preview` — follow the cursor.
///
/// Off by default and deliberately: reading every file the cursor passes over
/// is a lot of disk for a feature you want on the ten seconds you are looking
/// for something. On, it is the fastest way to find "the one with the error
/// in it".
const preview = { on: false, at: null };

function togglePreview() {
    preview.on = !preview.on;
    if (preview.on) {
        // The panel is where it draws, so the panel has to be there. cian-tui
        // always has one; here it is opened, and the shell inside it runs
        // untouched underneath — Shift+J gives it the keys and the pixels back.
        if (!term.on) openShell().then(() => { blurShell(); showPreview(); });
        else showPreview();
        say(tr('preview on. the shell panel follows the cursor (Shift+J for the shell)',
               'プレビュー: シェルパネルがカーソルを追います（Shift+J でシェルに戻る）'));
    } else {
        preview.at = null;
        paintPreview(null);
        say(tr('preview stopped', 'プレビューを止めました'));
    }
}

/// Show the preview, or hand the panel back to the shell.
///
/// **The whole panel, not the whole screen.** This used to call
/// `lookInside()`, which opens the editor over everything — that is opening a
/// file, not glancing at one, and it buried the listing you were walking. The
/// terminal build borrows the shell panel's area (preview.rs) and leaves the
/// PTY running behind it; so does this.
function paintPreview(body) {
    const showing = preview.on && !!body && !(term.on && term.focused);
    el.shell.classList.toggle('previewing', showing);
    el.sPreview.hidden = !showing;
    if (!showing) { el.sPreview.replaceChildren(); return; }
    el.sPreview.replaceChildren(body);
    el.sPreview.scrollTop = 0;
}

function previewNote(text) {
    const p = document.createElement('div');
    p.className = 'note';
    p.textContent = text;
    return p;
}

let previewSoon = null;
function showPreview() {
    if (!preview.on) return;
    // A beat behind the cursor. Held down, `j` would otherwise read every file
    // it passes, and the one you stop on is the only one that matters.
    clearTimeout(previewSoon);
    previewSoon = setTimeout(async () => {
        if (!preview.on) return;
        const which = state.focus;
        const pane = state[which];
        const row = pane && pane.entries[pane.cursor];
        if (!row || row.parent) { paintPreview(null); return; }
        // A server pane would download every file the cursor passed over,
        // which is the terminal build's reason for declining it too.
        if (pane.remote) { paintPreview(previewNote(tr('a server pane. no preview (it would download every file)', 'サーバのペインです。プレビューしません（毎回ダウンロードになります）'))); return; }
        if (preview.at === row.path) return;
        preview.at = row.path;
        if (row.is_dir) {
            const r = await ask('peekdir', { path: row.path }).catch(() => null);
            if (preview.at !== row.path) return;
            paintPreview(r ? dirPreview(r) : previewNote(tr('cannot read this folder', 'このディレクトリは読めません')));
            return;
        }
        if (/\.(png|jpe?g|gif|webp|bmp|svg|avif|ico)$/i.test(row.name)) {
            // `bytes` reads the row under this pane's cursor, which is what a
            // preview is about — no second way of naming the same file.
            const r = await ask('bytes', { pane: which }).catch(() => null);
            if (preview.at !== row.path) return;
            if (!r || !r.kind) { paintPreview(previewNote(row.name)); return; }
            const img = document.createElement('img');
            img.src = `data:${r.kind};base64,${r.b64}`;
            paintPreview(img);
            return;
        }
        const f = await ask('viewpath', { path: row.path }).catch(() => null);
        if (preview.at !== row.path) return;
        if (!f) { paintPreview(previewNote(row.name)); return; }
        // A glance, not a browser: the head of the file is what a preview is.
        const head = f.lines.slice(0, 400).join('\n');
        const box = document.createElement('div');
        box.textContent = head || tr('(empty)', '（空です）');
        paintPreview(box);
    }, 250);
}

/// A directory, as rows. Capped for the same reason the terminal build caps
/// it: a preview is a glance, and entering it is one keypress away.
function dirPreview(r) {
    const box = document.createElement('div');
    for (const e of (r.entries || []).slice(0, 500)) {
        const line = document.createElement('div');
        line.className = 'dirrow' + (e.is_dir ? ' d' : '');
        line.textContent = (e.is_dir ? '▸ ' : '  ') + e.name;
        box.append(line);
    }
    if (!box.childNodes.length) box.append(previewNote(tr('(empty)', '（空です）')));
    return box;
}
