'use strict';
// エディタのコマンド（blame・文字コード・図・プレビュー・置換・行の絞り込み）を持つ。

/// the same line numbers is the same information at arm's length.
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
    // One decoration per line, each carrying its own text: Monaco draws the
    // gutter, so the width sorts itself out and the code does not move.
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

/// `:enc` — read the open file again in another encoding.
///
/// The bytes are already in the engine, so this decodes rather than re-reads.
/// That matters for a log something is still writing to: re-reading would show
/// a different file than the one being looked at.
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

/// The Markdown preview — the rendered document instead of the source.
///
/// **The one thing this build can do that the terminal cannot.** A terminal
/// draws Markdown in one face at one size; a window can set it, and a document
/// that is set properly is read faster than the same words in a grid.
///
/// The HTML comes from the engine, from the same parse cian-tui draws — so the
/// two never disagree about the program's own README — and it arrives already
/// escaped. A preview that runs what it finds is a preview that runs whatever
/// was in the repository somebody cloned.
let reading = false;

/// mermaid, loaded the first time a diagram appears — most Markdown has none,
/// and 3.4 MB is not a toll every preview should pay.
let mermaidLoading = null;

function loadMermaid() {
    if (mermaidLoading) return mermaidLoading;
    mermaidLoading = new Promise((ok, no) => {
        // The same trap monaco-vim fell into: a UMD bundle sees Monaco's AMD
        // `define` and takes the AMD branch, which cannot work here. With
        // `define` out of sight for the length of the load it lands on the
        // plain global instead.
        const savedDefine = window.define;
        window.define = undefined;
        const sc = document.createElement('script');
        sc.src = 'vendor/mermaid.js';
        sc.onload = () => {
            window.define = savedDefine;
            // strict: a README is a file from somewhere, and a diagram that
            // can run script is not a diagram.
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

/// Draw every ```mermaid fence in the preview.
///
/// The terminal build folds these into an arrow list, because a terminal
/// cannot draw; this is the drawing. A diagram that fails to parse keeps its
/// source on screen with the reason — a blank where a diagram should be says
/// nothing, and the source at least says what was meant.
let mermaidSeq = 0;

async function drawDiagrams() {
    const fences = [...el.vRead.querySelectorAll('code.language-mermaid')];
    if (!fences.length) return;
    let mermaid;
    try {
        mermaid = await loadMermaid();
    } catch (e) { say(e.message, true); return; }
    const dark = isDark();
    // mermaid ships trebuchet, which has no Japanese and falls back silently
    // to whatever the system picks. Hand it the page's own body face so a
    // diagram's labels are set in the same type as the prose around them.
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

/// The diagrams, drawn **inside the editor**, under the fence they come from.
///
/// Taketan asked for this and it is the thing a window can do that a terminal
/// cannot even approximate: a view zone is a strip of real DOM that Monaco
/// keeps parked at a line, so the source stays exactly where it was — still
/// editable, still searchable, still vim — with the picture sitting under the
/// ```mermaid fence that produced it.
///
/// The terminal build's answer to "show me the diagram" is to leave: a browser
/// (`:mermaid`) or a rendered document instead of the source. Both make you
/// choose between reading the diagram and editing the text that makes it.
const zones = { ids: [], nodes: [], on: false, seq: 0 };

/// Where each ```mermaid fence starts and ends, and what is between them.
///
/// The same fence rule `cian_core::mermaid::extract_blocks` uses — ``` or ~~~
/// with `mermaid` after it — but it has to be done here as well as there,
/// because the zones need the *line numbers* and the engine's extractor
/// returns only the text. Kept next to that fact so the two stay together.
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

/// Draw (or redraw) every fence's diagram as a zone under it.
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
            // The source is already on screen right above, so a failed
            // diagram says why rather than leaving a gap.
            node.textContent = tr(`could not read it as a diagram: ${String(e.message || e).split('\n')[0]}`, `図として読めませんでした: ${String(e.message || e).split('\n')[0]}`);
            node.classList.add('bad');
        }
        drawn.push({ line: f.end, node });
    }
    // A zone's height is given to Monaco in pixels, and a diagram's height is
    // whatever mermaid decided at the width it ends up with. Measuring a copy
    // off screen gets the wrong number — the copy lays out in a box with no
    // width — so the zone goes in at a guess and is measured **in place**,
    // then told its real height. The first version clipped every diagram.
    const specs = [];
    viewer.ed.changeViewZones((acc) => {
        for (const d of drawn) {
            const spec = { afterLineNumber: d.line, heightInPx: 200, domNode: d.node };
            specs.push(spec);
            zones.nodes.push(d.node);
            zones.ids.push(acc.addZone(spec));
        }
    });
    // One frame later the nodes have a width and the SVGs have scaled to it.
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

/// `Ctrl+E` — the rendered document and the source, back and forth.
///
/// In the capture phase, and this is the whole reason it works: Monaco binds
/// Ctrl+E itself (it moves to the end of the line), and a listener on the
/// bubble never got a look. Pressed on a Markdown file it did nothing at all
/// except step the cursor six columns right, which is a hard thing to read as
/// "this key is taken".
document.addEventListener('keydown', (e) => {
    if (!el.ask.hidden) return;
    if (!viewerHasKeys()) return;
    if (e.key !== 'e' && e.key !== 'E') return;
    if (!mod(e) || e.altKey) return;
    e.stopPropagation();
    e.preventDefault();
    togglePreview2();
}, true);

/// Ctrl+C / Ctrl+X / Ctrl+V keep meaning the clipboard in vim style.
///
/// This is cian-tui's rule, stated in one line at the top of its grammar
/// (viewer.rs `viewer_vim_key`): if CONTROL or ALT is held, the vim grammar
/// declines the key and it falls through to the ordinary handlers. So in the
/// terminal build's vim style these three are still copy, cut and paste.
///
/// monaco-vim disagrees — it wants Ctrl+V for visual block, Ctrl+C for
/// "back to normal" and Ctrl+X for decrement — so in the window, vim style
/// silently had no clipboard while notepad style did. Reported from Windows,
///
/// `stopPropagation` and *not* `preventDefault`: the point is to keep the
/// editor's own handler from seeing the chord while leaving the browser free
/// to perform the copy. Preventing the default would take the clipboard away
/// from both of them, which is the bug wearing a different hat.
document.addEventListener('keydown', (e) => {
    if (!viewerHasKeys() || !viewer.vim) return;
    if (!mod(e) || e.altKey || e.shiftKey) return;
    if (!/^[cxvCXV]$/.test(e.key)) return;
    e.stopPropagation();
}, true);

/// `u` と `Ctrl+R`：挿入1回ぶんを1手として取り消す（`vimUndo` の註）。
///
/// **横取りするのは、何も打ちかけていないときだけである。** `ru` は「u に置き換え」、
/// `fu` は「u を探す」、`2u` は「2手戻す」で、どれも monaco-vim に任せる。
/// ビジュアルの `u` は小文字にする命令なので、これも触らない。履歴に無い手
/// （`x` や `dd`）も触らない。もともと1手だ。
///
/// document の capture で受けるのは、Monaco の textarea より先に見るため
/// （その前に版を控えないと、挿入に入った手の「前」が分からない）。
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
        // monaco-vim 自身の `u` と同じく、選択を起点へ畳む。Monaco の取り消しは
        // 戻した字を選択した形で返すので、畳まないとカーソルが選択の終わりに来る。
 // 行末の外に残り、そこで `x` を押すと行ごと消えた。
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
        // Back to the source — with the diagrams still on screen, parked
        // under the fences that make them. Asked for by name: the point of a
        // window is not having to choose between reading the picture and
        // editing the text.
        const n = await drawDiagramZones();
        zones.on = !!n;
        say(n ? tr(`back to the source. the ${n} diagram(s) stay on screen`, `ソースに戻りました。図 ${n} 件はそのまま出しています`) : tr('back to the source', 'ソースに戻りました'));
        return;
    }
    const r = await ask('markdown', { lines: viewer.ed.getValue().split(/\r?\n/) });
    if (!r) return;
    // `innerHTML` on purpose, and only here: the engine escaped every piece of
    // text on the way out, and the markup is its own — not the file's.
    el.vRead.innerHTML = r.html;
    // The checkboxes are pressable here, the same as on the phone. Reading a
    // list is not a separate activity from crossing things off it, and going
    // back to the source to type an `x` between two brackets is not that.
    //
    // The line number came from the engine (`data-line`), so nothing here has
    // to work out which box this is — and it stays right when the note has a
    // front matter above it, which counting boxes would not.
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
            // Through the editor, so ⌘Z takes it back and the save is the
            // ordinary one — with its conflict check.
            viewer.ed.setValue(out.lines.join('\n'));
            await saveFile();
            await togglePreview2();
            await togglePreview2();
        });
    }
    // Links go to the desktop's browser rather than replacing the preview.
    // A file manager that navigates away from itself is a file manager you
    // have to restart.
    for (const a2 of el.vRead.querySelectorAll('a[href]')) {
        a2.addEventListener('click', (e) => {
            e.preventDefault();
            followMarkdownLink(a2.getAttribute('href'));
        });
    }
    reading = true;
    // The zones belong to the editor, and the editor is about to be hidden.
    clearDiagramZones();
    zones.on = false;
    el.vBody.hidden = true;
    el.vRead.hidden = false;
    el.vRead.scrollTop = 0;
    drawDiagrams();
    say(tr('preview. Ctrl+E goes back to the source', 'プレビュー。Ctrl+E でソースに戻ります'));
}

/// `:ws` — the characters you cannot see but a compiler can.
///
/// A trailing space, a tab where spaces were meant, an ideographic space that
/// arrived from a Japanese editor and looks exactly like a normal one. All
/// three break things silently, which is why showing them is a mode rather
/// than a hunt.
let wsOn = false;
function toggleWs() {
    if (!viewer.ed) { say(tr('open a file first', '先にファイルを開いてください'), true); return; }
    wsOn = !wsOn;
    viewer.ed.updateOptions({
        renderWhitespace: wsOn ? 'all' : 'selection',
        renderControlCharacters: wsOn,
        // The ideographic space is not whitespace to Monaco, so it needs the
        // unicode highlighter to be pointed at it — and it is the one of the
        // three that a person cannot spot by eye at all.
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

/// `:s/old/new/g` — the same substitution language as the grep-wide replace,
/// because it is the same question asked of one file instead of many.
async function cmdSubstitute(spec) {
    await rewriteBuffer('substitute', { spec }, (r) => tr(`replaced ${r.changed}`, `${r.changed} 箇所を置換しました`));
}

/// The replace plan, with each line kept or dropped one at a time.
///
/// **Everything starts checked.** The common case is "yes, all of them", and
/// unchecking the exceptions is less work than checking the rest — which is
/// the terminal build's reasoning and it is right. Space unchecks; the count
/// on the header says how many are still going.
function showReplacePlan(spec, plan) {
    // On `show`'s own tick boxes rather than a second set kept beside it —
    // this screen had the only hand-rolled ones, and four review screens
    // needed the same thing.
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
                // `f` — off with the whole file under the cursor, or back on
                // if none of it is picked. cian-tui's key on this screen
                // (keys.rs:1295), and the usual shape of "not this one, it is
                // generated": a hundred hits across twelve files, and one of
                // the twelve is a lock file.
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
                    if (done.stale) bits.push(tr(`${done.stale} lines had changed and were left alone`, `${done.stale} 行は変わっていたので触りませんでした`));
                    say(bits.join('   '), done.errors.length > 0);
                },
        });
}

/// `:g/re/d` and `:v/re/d` — drop or keep every matching line.
///
/// The one line operation that filters rather than transforms, and the one
/// people reach for on a log: "everything except the heartbeats", once.
async function cmdLineFilter(pattern, keep) {
    if (!needViewer()) return;
    const lines = viewer.ed.getValue().split(/\r?\n/);
    const r = await ask('grepdel', { lines, pattern, keep });
    if (!r) return;
    replaceAll(r.lines);
    say(keep ? tr(`kept only the matching lines; dropped ${r.removed}`, `${r.removed} 行を落として、一致した行だけ残しました`) : tr(`deleted ${r.removed} lines`, `${r.removed} 行を削除しました`));
}

/// `:combine` — join the next line up, with a space or without.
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

/// Put a whole new set of lines in, through the edit stack so `u` takes it
/// back. Every line operation ends here, which is why it is one function.
function replaceAll(lines) {
    const model = viewer.ed.getModel();
    viewer.ed.executeEdits('cian', [{
        range: model.getFullModelRange(),
        text: lines.join('\n'),
    }]);
    viewer.ed.pushUndoStop();
}

/// `Ctrl+Q` / `Alt+V` — a rectangle, and what can be done to one.
///
/// Monaco has rectangular *selection*; what it does not have is vim's verbs
/// for it — `I` and `A` put text down the left or right edge of every line at
/// once, which is the whole reason anybody selects a rectangle. Columns are
/// display columns, so a line with a tab in it lines up the way it looks.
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
