'use strict';
// シェルのパネルの開閉と、分割の配置を処理する。

// シェルの画面の解釈はエンジン（cian-pty）が行い、ウィンドウ版はエンジンが返す格子を描くだけである。
// node-pty はネイティブのビルドを要し、エスケープの解釈を2か所に持つと両前端の表示が食い違うためである。
const term = { on: false, focused: false, rows: 24, cols: 80, tabs: 1, tab: 0, showing: null, names: [], at: { row: 0, col: 0 } };

/// シェルの1文字の枠の大きさを、`.sgrid` と同じ規則で10行を描いて測る。
/// 書体はパソコンごとに違い、一覧の行の高さを借りるとシェルの行数を少なく見積もるためである。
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

/// パネル全体の大きさを文字数で返す。エンジンが各ペインの割合で割り、ペインごとの幅を決める。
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

/// パネルを閉じずに、キー入力をファイルの一覧へ戻す。
function blurShell() {
    setShellFocus(false);
    say(tr('back to the files (Shift+J returns to the shell)', 'ファイルへ戻りました（Shift+J でシェルへ）'));
}

/// シェルが表示している分割のペインの数を、画面の枠から数える。
/// メニューは、ペインが1つの場合に「すべてのペインへ入力する」を出さないために、ペインの数を使う。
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

/// シェルの分割の境目ごとに、マウスで動かせるつまみを置く。境目の位置はエンジンが送る。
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
            // 分割全体の枠を、境目から求める。境目の比率は、分割全体の枠に対する割合である。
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

/// 境目を持つ分割がパネルのどれだけを占め、手前の端が境目からどれだけ離れているかを返す。
/// エンジンは境目だけを送るため、境目の両側のペインの枠から分割の幅を求める。
function dividerSpan(d) {
    let lo = d.down ? d.y : d.x;
    let hi = lo;
    for (const n of el.sPanes.querySelectorAll('.sgrid')) {
        const st = n.style;
        const a = parseFloat(d.down ? st.top : st.left) / 100;
        const b = a + parseFloat(d.down ? st.height : st.width) / 100;
        // 境目に接するペインの枠だけを数える。
        if (Math.abs(b - (d.down ? d.y : d.x)) < 0.002) lo = Math.min(lo, a);
        if (Math.abs(a - (d.down ? d.y : d.x)) < 0.002) hi = Math.max(hi, b);
    }
    return { before: (d.down ? d.y : d.x) - lo, total: Math.max(0.01, hi - lo) };
}

function layoutShell(panes) {
    // 分割が2つ以上の場合だけ、キー入力のあるペインに枠を描く。
    // ペインが1つの場合は、パネルの上端の色と枠の線が二重に並ぶためである。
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
    // 目的のペインに着くまで、エンジンにフォーカスを1つずつ進めさせる。
    // ペインの並びはエンジンが持っており、ウィンドウ版に階層を持たせないためである。
    for (let i = 0; i < 8 && term.showing !== id; i++) {
        const r = await ask('shellfocus', { step: 1 });
        if (!r) return;
        takeShell(r);
    }
    setShellFocus(true);
}
