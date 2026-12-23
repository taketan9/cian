'use strict';
// ペインとシェルの大きさの配分と、プレビューを処理する。

/// Ctrl+Shift+矢印で動かす2つの境界の位置である。`main` はファイルの割合、`panes` は左ペインの割合である。
/// 割合の持ち方は、端末版（`main_pct`・`panes_pct`）と同じにする。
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
    // つまみの位置は、割合からではなく、枠を動かした後の実際の位置から測る。
    requestAnimationFrame(placeGrips);
    if (remember) {
        ask('remember', { key: 'gui_main_pct', value: String(Math.round(layout.main)) });
        ask('remember', { key: 'gui_panes_pct', value: String(Math.round(layout.panes)) });
    }
}

/// マウスでつかむ2つのつまみを、動かす境界の上に置く。
/// 位置は割合から計算せず、実際の枠から測る。枠線・隙間・下端のバーで、境界は割合の位置からずれるためである。
function placeGrips() {
    const panes = el.panes.getBoundingClientRect();
    // 左側に表示している枠を測る。パネルを左に並べている間は、ペインではなくパネルを測る。
    // 隠れたペインを測ると大きさが 0 になり、縦のつまみがウィンドウの左端に置かれるためである。
    const left = (viewerDock === 'left' ? el.view : el.left).getBoundingClientRect();
    el.gripPanes.style.top = `${panes.top}px`;
    el.gripPanes.style.height = `${panes.height}px`;
    el.gripPanes.style.left = `${left.right - 4}px`;
    // F12 で1つのペインを広げている間は、境界のつまみを隠す。見えない境界を動かすと、戻した時に割合が変わっているためである。
    const zoomed = !!el.work.dataset.zoom;
    el.gripPanes.hidden = zoomed || el.panes.classList.contains('one');
    const shellShown = term.on && !el.shell.hidden && !zoomed;
    el.gripMain.hidden = !shellShown;
    if (shellShown) {
        el.gripMain.style.top = `${el.shell.getBoundingClientRect().top - 4}px`;
    }
}

/// 境界をドラッグで動かす。割合はポインタの位置にそのまま合わせる。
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
        // 割合はドラッグの終わりに1回だけ保存し、動いた画素ごとには保存しない。
        applyLayout();
        saySplit();
    };
    document.addEventListener('mousemove', move);
    document.addEventListener('mouseup', done);
}

/// キーボードで境界を動かす唯一の入口である。シェルでは、同じ向きの内側の分割を先に動かし、無い場合は外側の境界を動かす。
/// 規則は端末版（`keys.rs` の `resize_split`）と同じで、4つの矢印キーのどれでも動く。
function resizeSplit(key) {
    if (term.on && term.focused) {
        const wider = key === 'ArrowRight' || key === 'ArrowDown';
        const down = key === 'ArrowUp' || key === 'ArrowDown';
        ask('shellresizepane', { wider, down }).then((r) => {
            if (r && r.moved) { takeShell(r); return; }
            // 押下した向きに内側の分割が無い場合は、同じ向きの外側の境界を動かす。
            if (key === 'ArrowUp') layout.main -= STEP_PCT;
            else if (key === 'ArrowDown') layout.main += STEP_PCT;
            else if (key === 'ArrowRight') layout.panes += STEP_PCT;
            else if (key === 'ArrowLeft') layout.panes -= STEP_PCT;
            applyLayout();
            // 一覧と同じく、境界の位置を状態行に表示する。シェルからはペインの境界が見えず、表示しないと何も起きないように見えるためである。
            saySplit();
            if (r) takeShell(r);
        });
        return;
    }
    if (key === 'ArrowRight') layout.panes += STEP_PCT;
    else if (key === 'ArrowLeft') layout.panes -= STEP_PCT;
    // ↓ でファイルの割合を広げ、シェルの割合を狭める。
    else if (key === 'ArrowDown') layout.main += STEP_PCT;
    else if (key === 'ArrowUp') layout.main -= STEP_PCT;
    else return;
    applyLayout();
    saySplit();
}

/// 2つの境界の位置を状態行に表示する。シェルと一覧で、同じ文で表示するためである。
function saySplit() {
    say(tr(`files ${Math.round(layout.main)}%   left pane ${Math.round(layout.panes)}%`,
           `ファイル ${Math.round(layout.main)}%   左ペイン ${Math.round(layout.panes)}%`));
}

/// `:preview` で、カーソルの位置のファイルをプレビューする。初期設定ではオフである。
/// オンにすると、カーソルが通過するファイルを全部読むため、ディスクの読み込みが増える。
const preview = { on: false, at: null };

function togglePreview() {
    preview.on = !preview.on;
    if (preview.on) {
        // プレビューはシェルのパネルに表示するため、パネルを開く。シェルは裏で動き続け、Shift+J でシェルに戻る。
        if (!term.on) openShell().then(() => { blurShell(); showPreview(); });
        else showPreview();
        say(tr('preview on. the shell panel follows the cursor (Shift+J for the shell)',
               'プレビュー ON。シェルパネルがカーソルに追従します（シェルは Shift+J）'));
    } else {
        preview.at = null;
        paintPreview(null);
        say(tr('preview stopped', 'プレビューを止めました'));
    }
}

/// プレビューをシェルのパネルに表示するか、パネルをシェルに戻す。端末版（preview.rs）と同じく、画面全体ではなくパネルだけを使う。
/// エディタで画面全体を覆うと、移動中の一覧が隠れるためである。シェルの PTY は裏で動き続ける。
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
    // カーソルの移動から少し遅らせて読む。`j` を押し続けた場合に、通過したファイルを全部読まないためである。
    clearTimeout(previewSoon);
    previewSoon = setTimeout(async () => {
        if (!preview.on) return;
        const which = state.focus;
        const pane = state[which];
        const row = pane && pane.entries[pane.cursor];
        if (!row || row.parent) { paintPreview(null); return; }
        // サーバーのペインはプレビューしない。カーソルが通過するたびにダウンロードするためである（端末版と同じ）。
        if (pane.remote) { paintPreview(previewNote(tr('a server pane. no preview (it would download every file)', 'サーバのペインです。プレビューしません（毎回ダウンロードが必要なため）'))); return; }
        if (preview.at === row.path) return;
        preview.at = row.path;
        if (row.is_dir) {
            const r = await ask('peekdir', { path: row.path }).catch(() => null);
            if (preview.at !== row.path) return;
            paintPreview(r ? dirPreview(r) : previewNote(tr('cannot read this folder', 'このディレクトリは読めません')));
            return;
        }
        if (/\.(png|jpe?g|gif|webp|bmp|svg|avif|ico)$/i.test(row.name)) {
            // `bytes` は、ペインのカーソルの位置のファイルを読む。同じファイルを別の方法で指定しないためである。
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
        // ファイルの先頭の部分だけを表示する。
        const head = f.lines.slice(0, 400).join('\n');
        const box = document.createElement('div');
        box.textContent = head || tr('(empty)', '（空です）');
        paintPreview(box);
    }, 250);
}

/// ディレクトリの中身を行として表示する。端末版と同じく件数に上限を置く。中に入るには、キーを1回押下すれば足りるためである。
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
