'use strict';
// エディタのコマンド（blame・文字コード・図・プレビュー・置換・行の絞り込み）を定義する。

/// `:blame` の表示状態と、行番号の欄に置いた装飾の一覧である。
let blameOn = false;
let blameMarks = [];

async function cmdBlame() {
    if (!needViewer()) return;
    if (blameOn) {
        blameMarks = viewer.ed.deltaDecorations(blameMarks, []);
        blameOn = false;
        say(tr('blame hidden', 'blame を消しました'));
        return;
    }
    const r = await ask('blame', { pane: state.focus });
    if (!r) return;
    // 行ごとに1つの装飾を置き、装飾に最終変更者の文字を持たせる。行番号の欄は Monaco が描くため、コードの位置は動かない。
    blameMarks = viewer.ed.deltaDecorations(blameMarks, r.lines.map((b, i) => ({
        range: new (window.monaco.Range)(i + 1, 1, i + 1, 1),
        options: {
            isWholeLine: true,
            before: {
                content: padCells(`${b.date} ${b.author}`, 22),
                inlineClassName: 'blame',
            },
        },
    })));
    blameOn = true;
    say(tr(`blame for ${r.lines.length} lines (:blame again hides it)`, `${r.lines.length} 行の blame（もう一度 :blame で消えます）`));
}

/// `:enc` で、開いているファイルを別の文字コードで読み直す。エンジンが持つバイト列を変換し、ファイルは読み直さない。
/// 書き込み中のログをディスクから読み直すと、表示中とは別の中身になるためである。
async function cmdEncoding(name) {
    if (!needViewer()) return;
    const r = await ask('encoding', { as: name || undefined });
    if (!r) return;
    const model = viewer.ed.getModel();
    model.applyEdits([{ range: model.getFullModelRange(), text: r.lines.join('\n') }]);
    viewer.base = model.getAlternativeVersionId();
    viewer.dirty = false;
    const pretty = { Utf8: 'UTF-8', ShiftJis: 'Shift_JIS', Utf16Le: 'UTF-16LE', Utf16Be: 'UTF-16BE' };
    el.vAbout.textContent = `${pretty[r.encoding] || r.encoding}  ·  ${r.eol.toUpperCase()}`
        + tr(`  ·  ${r.lines.length} lines`, `  ·  ${r.lines.length} 行`);
    say(tr(`encoding: ${pretty[r.encoding] || r.encoding}`, `文字コード: ${pretty[r.encoding] || r.encoding}`));
}

/// Markdown のプレビューで、ソースの代わりに整形した文書を表示する。HTML は、端末版と同じ解析でエンジンが作る。
/// エンジンは文字をエスケープして返す。クローンしたリポジトリの文書に含まれるスクリプトを実行しないためである。
let reading = false;

/// mermaid は、最初に図を表示する時に読み込む。3.4 MB あり、図の無い Markdown のプレビューで読み込まないためである。
let mermaidLoading = null;

function loadMermaid() {
    if (mermaidLoading) return mermaidLoading;
    mermaidLoading = new Promise((ok, no) => {
        // 読み込みの間だけ `define` を隠す。UMD の部品は Monaco の AMD の `define` を見ると AMD として読み込まれ、動かないためである。
        const savedDefine = window.define;
        window.define = undefined;
        const sc = document.createElement('script');
        sc.src = 'vendor/mermaid.js';
        sc.onload = () => {
            window.define = savedDefine;
            // `securityLevel` は strict にする。README は外部のファイルで、図からスクリプトを実行させないためである。
            window.mermaid.initialize({ startOnLoad: false, securityLevel: 'strict' });
            ok(window.mermaid);
        };
        sc.onerror = () => {
            window.define = savedDefine;
            no(new Error(tr('vendor/mermaid.js is missing. run node gui/vendor.js', 'vendor/mermaid.js がありません。node gui/vendor.js')));
        };
        document.head.append(sc);
    });
    return mermaidLoading;
}

/// プレビューの ```mermaid の囲みをすべて図として描く。端末版は矢印の一覧で表示する。
/// 解析できない図は、ソースと理由を表示する。空白を表示すると、何が描かれるはずだったか分からないためである。
let mermaidSeq = 0;

async function drawDiagrams() {
    const fences = [...el.vRead.querySelectorAll('code.language-mermaid')];
    if (!fences.length) return;
    let mermaid;
    try {
        mermaid = await loadMermaid();
    } catch (e) { say(e.message, true); return; }
    const dark = isDark();
    // 図の書体を本文と同じにする。mermaid の既定の trebuchet は日本語を持たず、OS が選ぶ書体で表示されるためである。
    const body = getComputedStyle(el.vRead).fontFamily;
    mermaid.initialize({
        startOnLoad: false,
        securityLevel: 'strict',
        theme: dark ? 'dark' : 'default',
        fontFamily: body,
        themeVariables: { fontFamily: body },
    });
    for (const code of fences) {
        const src = code.textContent;
        const pre = code.parentElement;
        try {
            mermaidSeq += 1;
            const { svg } = await mermaid.render(`cian-mermaid-${mermaidSeq}`, src);
            const box = document.createElement('div');
            box.className = 'diagram';
            box.innerHTML = svg;
            pre.replaceWith(box);
        } catch (e) {
            const why = document.createElement('div');
            why.className = 'diagram-error';
            why.textContent = tr(`could not read it as a diagram: ${String(e.message || e).split('\n')[0]}`, `図として読めませんでした: ${String(e.message || e).split('\n')[0]}`);
            pre.before(why);
        }
    }
}

/// 図を、エディタの中で ```mermaid の囲みの下に描く。Monaco の view zone は行に固定した DOM で、ソースは編集できるまま残る。
/// 利用者が、図を読むこととソースを編集することを同時に行えるようにするためである。
const zones = { ids: [], nodes: [], on: false, seq: 0 };

/// ```mermaid の囲みの開始と終了の行と、中身を返す。規則は `cian_core::mermaid::extract_blocks` と同じである。
/// view zone には行番号が要り、エンジンの抽出は中身だけを返すため、ウィンドウ版でも同じ規則で探す。
function mermaidFences(lines) {
    const out = [];
    for (let i = 0; i < lines.length; i++) {
        const t = lines[i].trimStart();
        const open = (t.startsWith('```') || t.startsWith('~~~'))
            && t.replace(/^[`~]+/, '').trim().toLowerCase() === 'mermaid';
        if (!open) continue;
        let j = i + 1;
        const body = [];
        while (j < lines.length
               && !(lines[j].trimStart().startsWith('```') || lines[j].trimStart().startsWith('~~~'))) {
            body.push(lines[j]);
            j++;
        }
        if (body.join('\n').trim()) out.push({ end: Math.min(j + 1, lines.length), src: body.join('\n') });
        i = j;
    }
    return out;
}

function clearDiagramZones() {
    if (!viewer.ed || !zones.ids.length) return;
    viewer.ed.changeViewZones((acc) => {
        for (const id of zones.ids) acc.removeZone(id);
    });
    zones.ids = [];
    zones.nodes = [];
}

/// すべての囲みの図を、囲みの下の view zone として描く（描き直す）。
async function drawDiagramZones() {
    if (!viewer.ed) return;
    clearDiagramZones();
    const lines = viewer.ed.getModel().getValue().split(/\r?\n/);
    const fences = mermaidFences(lines);
    if (!fences.length) return 0;
    let mermaid;
    try {
        mermaid = await loadMermaid();
    } catch (e) { say(e.message, true); return 0; }
    const body = getComputedStyle(document.body).fontFamily;
    mermaid.initialize({
        startOnLoad: false,
        securityLevel: 'strict',
        theme: isDark() ? 'dark' : 'default',
        fontFamily: body,
        themeVariables: { fontFamily: body },
    });
    const drawn = [];
    for (const f of fences) {
        const node = document.createElement('div');
        node.className = 'zone-diagram';
        try {
            zones.seq += 1;
            const { svg } = await mermaid.render(`cian-zone-${zones.seq}`, f.src);
            node.innerHTML = svg;
        } catch (e) {
        // 図にできない場合は、空白にせずに理由を表示する。ソースは真上に表示されているためである。
            node.textContent = tr(`could not read it as a diagram: ${String(e.message || e).split('\n')[0]}`, `図として読めませんでした: ${String(e.message || e).split('\n')[0]}`);
            node.classList.add('bad');
        }
        drawn.push({ line: f.end, node });
    }
    // view zone の高さは、仮の値で置いてから、置いた場所で測り直して Monaco に渡す。
    // 画面の外で測ると、幅の無い枠で配置され、高さを誤るためである。
    const specs = [];
    viewer.ed.changeViewZones((acc) => {
        for (const d of drawn) {
            const spec = { afterLineNumber: d.line, heightInPx: 200, domNode: d.node };
            specs.push(spec);
            zones.nodes.push(d.node);
            zones.ids.push(acc.addZone(spec));
        }
    });
    // 2フレーム待つと、図の要素に幅が付き、SVG が幅に合わせて縮む。
    await new Promise((ok) => requestAnimationFrame(() => requestAnimationFrame(ok)));
    let changed = false;
    for (let i = 0; i < specs.length; i++) {
        const inner = zones.nodes[i].firstElementChild;
        const h = Math.ceil((inner ? inner.getBoundingClientRect().height : 0) + 16);
        if (h > 20 && Math.abs(h - specs[i].heightInPx) > 1) {
            specs[i].heightInPx = h;
            changed = true;
        }
    }
    if (changed) {
        viewer.ed.changeViewZones((acc) => {
            for (const id of zones.ids) acc.layoutZone(id);
        });
    }
    return drawn.length;
}

/// `Ctrl+E` で、整形した文書とソースを切り替える。キャプチャ段階で受け取る。
/// Monaco が Ctrl+E を行末への移動に使い、バブリング段階のハンドラにはキーが届かないためである。
document.addEventListener('keydown', (e) => {
    if (!el.ask.hidden) return;
    if (!viewerHasKeys()) return;
    if (e.key !== 'e' && e.key !== 'E') return;
    if (!mod(e) || e.altKey) return;
    e.stopPropagation();
    e.preventDefault();
    togglePreview2();
}, true);

/// vim のキー操作でも、Ctrl+C・Ctrl+X・Ctrl+V をクリップボードの操作にする（端末版の `viewer_vim_key` と同じ）。
/// `stopPropagation` で monaco-vim にキーを渡さず、`preventDefault` は呼ばない。ブラウザのコピーと貼り付けを動かすためである。
document.addEventListener('keydown', (e) => {
    if (!viewerHasKeys() || !viewer.vim) return;
    if (!mod(e) || e.altKey || e.shiftKey) return;
    if (!/^[cxvCXV]$/.test(e.key)) return;
    e.stopPropagation();
}, true);

/// vim のキー操作で `u` と `Ctrl+R` を押下した場合に、挿入1回分を1手として取り消す（`vimUndo` を参照）。
/// 入力の途中（`ru`・`fu`・`2u`）とビジュアルの `u` は monaco-vim に任せる。キーは textarea より先に capture で受ける。
document.addEventListener('keydown', (e) => {
    const act = viewerHasKeys() && activeVim();
    if (!act) return;
    const { ed, vim } = act;
    const model = ed.getModel();
    const st = vim.state && vim.state.vim;
    if (!model || !st) return;
    if (!st.insertMode) vimPre = model.getAlternativeVersionId();
    const is = st.inputState;
    const idle = !st.insertMode && !st.visualMode && is && !is.operator
        && !is.keyBuffer.length && !is.prefixRepeat.length && !is.motionRepeat.length;
    if (!idle || e.altKey || e.metaKey) return;
    const book = vimUndoBook(model);
    const now = model.getAlternativeVersionId();
    if (!e.ctrlKey && e.key === 'u' && book.undo.has(now)) {
        const from = book.undo.get(now);
        vimStepTo(from, 'undo', ed);
        if (model.getAlternativeVersionId() === from) book.redo.set(from, now);
        // monaco-vim の `u` と同じく、選択を起点へ畳む。Monaco の取り消しは戻した字を選択した形で返すためである。
        // 畳まないと、カーソルが行末の外に残り、`x` で行ごと消える。
        vim.setCursor(vim.getCursor('anchor'));
    } else if (e.ctrlKey && !e.shiftKey && e.key === 'r' && book.redo.has(now)) {
        vimStepTo(book.redo.get(now), 'redo', ed);
    } else {
        return;
    }
    e.preventDefault();
    e.stopImmediatePropagation();
}, true);

async function togglePreview2() {
    if (!needViewer()) return;
    if (reading) {
        reading = false;
        el.vRead.hidden = true;
        el.vBody.hidden = false;
        viewer.ed.focus();
        // ソースに戻る際は、図を囲みの下に表示したままにする。利用者が図を読みながらソースを編集できるようにするためである。
        const n = await drawDiagramZones();
        zones.on = !!n;
        say(n ? tr(`back to the source. the ${n} diagram(s) stay on screen`, `ソースに戻りました。図 ${n} 件は表示したままです`) : tr('back to the source', 'ソースに戻りました'));
        return;
    }
    const r = await ask('markdown', { lines: viewer.ed.getValue().split(/\r?\n/) });
    if (!r) return;
    // エンジンが文字をエスケープして返すため、プレビューの表示だけは `innerHTML` を使う。タグはエンジンが作ったものである。
    el.vRead.innerHTML = r.html;
    // プレビューのチェックボックスを押下できるようにする。行番号はエンジンが `data-line` で渡す。
    // チェックボックスを数えて行を探すと、先頭に front matter がある文書で行がずれるためである。
    for (const box of el.vRead.querySelectorAll('.box[data-line]')) {
        box.classList.add('press');
        box.addEventListener('click', async () => {
            const line = Number(box.dataset.line);
            if (!Number.isInteger(line)) return;
            const done = box.textContent !== '☑';
            const out = await ask('check', {
                lines: viewer.ed.getValue().split(/\r?\n/), line, done,
            });
            if (!out) return;
            // エディタを通して書き換える。⌘Z で戻せるようにし、通常の保存（競合の検査を含む）で保存するためである。
            viewer.ed.setValue(out.lines.join('\n'));
            await saveFile();
            await togglePreview2();
            await togglePreview2();
        });
    }
    // リンクは、プレビューを置き換えずに OS のブラウザで開く。cian の画面がほかのページへ移動しないようにするためである。
    for (const a2 of el.vRead.querySelectorAll('a[href]')) {
        a2.addEventListener('click', (e) => {
            e.preventDefault();
            followMarkdownLink(a2.getAttribute('href'));
        });
    }
    reading = true;
    // view zone はエディタに属し、エディタを隠すため、先に消す。
    clearDiagramZones();
    zones.on = false;
    el.vBody.hidden = true;
    el.vRead.hidden = false;
    el.vRead.scrollTop = 0;
    drawDiagrams();
    say(tr('preview. Ctrl+E goes back to the source', 'プレビュー。Ctrl+E でソースに戻ります'));
}

/// `:ws` で、見えない文字（行末の空白・タブ・全角の空白）を表示する。どれも見た目では区別できず、警告なしに不具合の原因になるためである。
let wsOn = false;
function toggleWs() {
    if (!viewer.ed) { say(tr('open a file first', '先にファイルを開いてください'), true); return; }
    wsOn = !wsOn;
    viewer.ed.updateOptions({
        renderWhitespace: wsOn ? 'all' : 'selection',
        renderControlCharacters: wsOn,
        // 全角の空白は Monaco の空白の扱いに入らないため、Unicode の強調表示で表示する。
        unicodeHighlight: { ambiguousCharacters: wsOn, invisibleCharacters: wsOn },
    });
    say(wsOn ? tr('invisible characters shown', '見えない文字を表示') : tr('invisible characters hidden', '見えない文字を隠しました'));
}

let rulerOn = false;
function toggleRuler() {
    if (!viewer.ed) { say(tr('open a file first', '先にファイルを開いてください'), true); return; }
    rulerOn = !rulerOn;
    viewer.ed.updateOptions({ rulers: rulerOn ? [80, 100, 120] : [] });
    say(rulerOn ? tr('column ruler: 80 / 100 / 120', '桁の目盛り: 80 / 100 / 120') : tr('ruler hidden', '目盛りを消しました'));
}

/// `:s/old/new/g` で、開いているファイルを置換する。書き方は、grep の結果の一括置換と同じにする。
async function cmdSubstitute(spec) {
    await rewriteBuffer('substitute', { spec }, (r) => tr(`replaced ${r.changed}`, `${r.changed} 箇所を置換しました`));
}

/// 置換の計画を表示し、行ごとに置換するかを選ばせる。初期状態は全行をチェックする（端末版と同じ）。
/// 利用者の多くは全部を置換するため、例外だけを外す方が手数が少ない。Space でチェックを外す。
function showReplacePlan(spec, plan) {
    // チェックボックスは `show` の機能を使い、別の仕組みを持たない。確認の画面4つが同じ機能を使うためである。
    show(tr(`Replace ${spec}`, `置換 ${spec}`),
        tr(`${new Set(plan.changes.map((c) => c.path)).size} files`, `${new Set(plan.changes.map((c) => c.path)).size} ファイル`)
        + (plan.skipped.length ? tr(`   ${plan.skipped.length} skipped`, `   飛ばした ${plan.skipped.length} 件`) : ''),
        plan.changes.map((c) => ({
            n: String(c.line + 1),
            label: c.path.split(/[\\/]/).pop() + '  ' + c.before,
            sub: c.after,
            change: c,
        })),
        {
            checks: true,
            foot: tr('Space off/on   a all   n none   f the rest of this file   Enter run   Esc cancel',
                'Space 外す／戻す   a 全部   n 全部外す   f このファイルの残り   Enter 実行   Esc 取消'),
                // `f` で、カーソルの位置のファイルの行をまとめて外す（端末版の keys.rs と同じ）。外した行が無い場合は全部をチェックし直す。
                // 自動生成のファイル（ロックファイルなど）だけを置換から外すためである。
                act: {
                    f: () => {
                        const row = report.rows[report.at];
                        if (!row || !row.change) return;
                        const path = row.change.path;
                        const mine = report.all.filter((r) => r.change && r.change.path === path);
                        const anyOn = mine.some((r) => r.on);
                        for (const r of mine) r.on = !anyOn;
                        drawReport();
                        drawCheckCount();
                        say(tr(`${path.split(/[\\/]/).pop()}: ${anyOn ? 'off' : 'on'}`,
                            `${path.split(/[\\/]/).pop()}: ${anyOn ? '外しました' : '戻しました'}`));
                    },
                },
                pick: async (chosen) => {
                    const going = chosen.map((r) => r.change);
                    if (!going.length) { say(tr('no row is chosen', '選ばれている行がありません'), true); return; }
                    closeReport();
                    if (!await confirm(tr(`Replace ${going.length} lines`, `${going.length} 行を置換します`),
                        tr(`${new Set(going.map((c) => c.path)).size} files. u cannot undo this`, `${new Set(going.map((c) => c.path)).size} ファイル。u では戻せません`))) {
                        say(tr('stopped', 'やめました'));
                        return;
                    }
                    const done = await ask('replaceapply', { changes: going });
                    if (!done) return;
                    await reread();
                    const bits = [tr(`replaced ${done.lines} lines in ${done.files} files`, `${done.files} ファイル ${done.lines} 行を置換`)];
                    if (done.stale) bits.push(tr(`${done.stale} lines had changed and were left alone`, `${done.stale} 行は変更されていたため、置換しませんでした`));
                    say(bits.join('   '), done.errors.length > 0);
                },
        });
}

/// `:g/re/d` と `:v/re/d` で、一致する行を消すか、一致する行だけを残す。ログからハートビートの行を外す場合などに使う。
async function cmdLineFilter(pattern, keep) {
    if (!needViewer()) return;
    const lines = viewer.ed.getValue().split(/\r?\n/);
    const r = await ask('grepdel', { lines, pattern, keep });
    if (!r) return;
    replaceAll(r.lines);
    say(keep ? tr(`kept only the matching lines; dropped ${r.removed}`, `${r.removed} 行を削除し、一致した行だけ残しました`) : tr(`deleted ${r.removed} lines`, `${r.removed} 行を削除しました`));
}

/// `:combine` で、次の行を空白付きか空白無しで現在の行につなげる。
async function cmdCombine(spec) {
    if (!needViewer()) return;
    const bang = /!$/.test(spec || '');
    const count = Math.max(2, Number((spec || '').replace('!', '').trim()) || 2);
    const lines = viewer.ed.getValue().split(/\r?\n/);
    const at = viewer.ed.getPosition().lineNumber - 1;
    const r = await ask('combine', { lines, at, count, space: !bang });
    if (!r) return;
    replaceAll(r.lines);
    viewer.ed.setPosition({ lineNumber: at + 1, column: 1 });
    say(tr(`joined ${r.joined} lines`, `${r.joined} 行を連結しました`));
}

/// 行の全体を、編集の履歴を通して置き換える。`u` で戻せるようにするためである。行の操作はすべてこの関数を使う。
function replaceAll(lines) {
    const model = viewer.ed.getModel();
    viewer.ed.executeEdits('cian', [{
        range: model.getFullModelRange(),
        text: lines.join('\n'),
    }]);
    viewer.ed.pushUndoStop();
}

/// `Ctrl+Q`・`Alt+V` の矩形選択で、vim の `I`・`A` のように各行の左端か右端へ同時に入力する。
/// 列は表示の桁で数えるため、タブを含む行も見た目どおりにそろう。
async function blockEdit(what) {
    if (!needViewer()) return;
    const sels = viewer.ed.getSelections() || [];
    if (!sels.length) { say(tr('there is no rectangle selected', '矩形選択がありません'), true); return; }
    const top = Math.min(...sels.map((s) => s.startLineNumber)) - 1;
    const bottom = Math.max(...sels.map((s) => s.endLineNumber)) - 1;
    const left = Math.min(...sels.map((s) => Math.min(s.startColumn, s.endColumn))) - 1;
    const right = Math.max(...sels.map((s) => Math.max(s.startColumn, s.endColumn))) - 1;
    let text = '';
    if (what !== 'delete') {
        text = await askFor(
            { insert: tr('text for the left edge', '左端に入れる文字'), append: tr('text for the right edge', '右端に足す文字'), replace: tr('text to replace it with', '置き換える文字') }[what],
            '',
        );
        if (text === null) return;
    }
    const lines = viewer.ed.getValue().split(/\r?\n/);
    const r = await ask('block', { lines, what, top, bottom, left, right, text });
    if (!r) return;
    replaceAll(r.lines);
    say({ delete: tr('rectangle deleted', '矩形を削除'), insert: tr('inserted at the left edge', '左端に挿入'), append: tr('added at the right edge', '右端に追加'), replace: tr('rectangle replaced', '矩形を置換') }[what]);
}
