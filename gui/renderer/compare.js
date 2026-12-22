'use strict';
// フォルダとファイルの比較と、比較の結果からの複写と保存を持つ。

/// `=` — one key, and what the two cursors point at decides the answer.
/// Which encoding the comparison is being read under. cian-tui's `e` on this
/// screen: two Shift_JIS files read as UTF-8 differ on every line that holds a
/// Japanese character, which is a comparison that says nothing about the files.
const DIFF_ENCS = [null, 'sjis', 'utf8', 'utf16le', 'utf16be'];
const ENC_NAME = { sjis: 'Shift_JIS', utf8: 'UTF-8', utf16le: 'UTF-16LE', utf16be: 'UTF-16BE' };
let diffEnc = null;

/// サーバのファイルを、比べるために落としてよいか。
///
/// **エンジンは訊けない**（画面を持たない）ので、`needs_ok` を返してここで訊く。
/// 20MB を超えたときだけである。頼まれていない転送を確認なしに始めないための一呼吸。
/// 承知したら同じ操作を `ok` 付きで呼び直す（`cian-scp::ASK_ABOVE_BYTES`）。
async function okToFetch(r) {
    if (!r || !r.needs_ok) return false;
    return confirm(
        tr(`${r.name} is ${r.mb}MB on the server`, `${r.name} はサーバにある ${r.mb}MB のファイルです`),
        tr('comparing copies it here first', '比べるには、まず手元へ複製します'));
}

async function cmdCompare() {
    say(tr('comparing…', '比べています…'));
    comparing = true;
    let agreed = false;
    let r = await ask('compare', { folded: diffFolded, enc: diffEnc || undefined });
    if (r && r.needs_ok) {
        if (!await okToFetch(r)) { say(tr('stopped', 'やめました')); return; }
        agreed = true;
        say(tr('fetching…', '取り寄せています…'));
        r = await ask('compare', { folded: diffFolded, enc: diffEnc || undefined, ok: true });
    }
    if (!r) return;
    if (r.kind === 'dirs') {
        // Same as the file case, and for the same reason (actions.rs:1276):
        // two identical folders used to open a list with nothing in it.
        if (!r.rows.length) {
            show(tr('The two folders are identical', '2つのディレクトリは同一です'),
                `${r.left}  ↔  ${r.right}`, [], { foot: tr('Esc close', 'Esc 閉じる') });
            return;
        }
        const mark = { left: tr('◀ left only', '◀ 左だけ'), right: tr('right only ▶', '右だけ ▶'), differ: tr('≠ differ', '≠ 違う') };
        const roots = { left: r.left, right: r.right };
        show(tr('Folder comparison', 'ディレクトリ比較'), tr(`${r.left}   ↔   ${r.right}   ${r.rows.length}${r.truncated ? ' (stopped at the cap)' : ''}`, `${r.left}   ↔   ${r.right}   ${r.rows.length} 件${r.truncated ? '（打ち切り）' : ''}`),
            r.rows.map((x) => ({
                n: mark[x.status],
                label: x.rel + (x.is_dir ? '/' : ''),
                rel: x.rel,
                status: x.status,
            })),
            {
                foot: tr('Enter takes both panes there   > to the right   < to the left   ] match the right   [ match the left   c copy   w save   Esc', 'Enter 両ペインをそこへ   > 右へ   < 左へ   ] 右を揃える   [ 左を揃える   c コピー   w 保存   Esc'),
                // Enter takes both panes to the entry, which is what you want
                // after finding the difference: cian-tui does it, and without
                // it you memorise a path and type it twice.
                pick: async (row) => {
                    closeReport();
                    const dir = (root) => `${root}/${row.rel}`.replace(/[\\/][^\\/]+$/, '');
                    await landOn(dir(r.left), true);
                    state.focus = state.focus === 'left' ? 'right' : 'left';
                    await landOn(dir(r.right), true);
                    state.focus = state.focus === 'left' ? 'right' : 'left';
                    draw('left'); draw('right');
                    say(row.rel);
                },
                act: {
                    '>': () => copyAcross(roots, 'left', 'right'),
                    '<': () => copyAcross(roots, 'right', 'left'),
                    ']': () => syncTree(roots, 'left', 'right'),
                    '[': () => syncTree(roots, 'right', 'left'),
                    c: () => copyReport(tr('Folder comparison', 'ディレクトリ比較')),
                    w: () => saveReport(`${r.left} ↔ ${r.right}`),
                },
            });
        return;
    }
    if (r.kind === 'files') {
        // Said in a sheet, not whispered in the status line.
        //
        // "a screen saying identical over an empty list is a screen that
        // wasted a keystroke" was the argument for a one-liner, and the
        // terminal build had already been through it and come back the other
        // way: "the compare felt unresponsive when identical folders only
        // whispered a message" (actions.rs:1276). It is exactly what
        // happened here — `=` reported as doing nothing at all. The keystroke
        // is not wasted; "they are the same" is the answer.
        if (!r.added && !r.removed && !r.changed) {
            show(tr('The two files are identical', '2つのファイルは同一です'),
                `${r.left}  ↔  ${r.right}`, [], { foot: tr('Esc close', 'Esc 閉じる') });
            return;
        }
        // Two files go to the **diff editor**, not to a list of lines.
        //
        // cian-tui shows a list because a terminal has no diff editor; the
        // window has had one all along, one keystroke behind the list. Side by
        // side, coloured within the line, foldable, and both halves editable —
        // that is what a comparison is *for*, and it was the second thing you
        // reached rather than the first. `L` still gets the list, which keeps
        // what a list is better at: `f` to unfold, `c` and `w` to take it out
        // of the window, `x` to ask about it.
        // **承知は引き継ぐ。** `=` は差分と並べる画面でエンジンに二度訊くので、
        // 渡さないと同じファイルについて二度訊かれる。
        if (!compareAsList) { closeReport(); await cmdDiffEdit(agreed); return; }
        compareAsList = false;
    }
    // A difference is read by its differences, so the identical runs between
    // them are folded away — the engine did that; here they are one row
    // saying how many went past.
    const glyph = { same: ' ', changed: '~', removed: '-', added: '+', skipped: '⋯' };
    const rows = r.rows.map((x) => {
        if (x.kind === 'skipped') return { n: '⋯', label: tr(`：${x.lines} identical lines ──`, `：同じ ${x.lines} 行 ──`), sub: '' };
        return {
            n: `${glyph[x.kind]} ${x.ln ?? ''}`.trim(),
            label: x.left ?? '',
            sub: x.right ?? '',
        };
    });
    const encNote = diffEnc ? `   [${ENC_NAME[diffEnc]}]` : '';
    show(tr('File comparison', 'ファイル比較'), `${r.left}   ↔   ${r.right}   ${r.summary}${encNote}`, rows, {
        foot: tr('Enter side by side   / search   n/N next, prev   f unfold   e encoding   > to the right   < to the left   x AI   c copy   w save   Esc', 'Enter 並べて編集   / 検索   n/N 次・前   f 畳みを解く   e 文字コード   > 右へ   < 左へ   x AI   c コピー   w 保存   Esc'),
        pick: () => { closeReport(); cmdDiffEdit(); },
        act: {
            c: () => copyReport(`${r.left} ↔ ${r.right}`),
            w: () => saveReport(`${r.left} ↔ ${r.right}`),
            // The same three cian-tui puts on this screen. A long diff is a
            // list you search, and the folded runs are folded until you want
            // one of them.
            '/': () => diffFind(),
            n: () => diffHop(1),
            N: () => diffHop(-1),
            // Re-running from the list stays in the list. Without this,
            // changing the folding or the encoding threw you into the diff
            // editor — the answer to a question you asked *of the list*.
            f: () => { diffFolded = !diffFolded; compareAsList = true; closeReport(); cmdCompare(); },
            x: () => { closeReport(); runCommand(findCommand('aidiff'), ''); },
            // cian-tui's `e` on this screen, cycling the same list its viewer
            // offers. Both sides are decoded again and compared afresh.
            e: () => {
                diffEnc = DIFF_ENCS[(DIFF_ENCS.indexOf(diffEnc) + 1) % DIFF_ENCS.length];
                compareAsList = true;
                closeReport();
                cmdCompare();
            },
            // And `>` / `<`: put one side's file over the other. The whole
            // point of standing two files next to each other is often to make
            // one of them the other, and the window could only look.
            '>': () => copyOneOver(r, 'right'),
            '<': () => copyOneOver(r, 'left'),
        },
    });
}

/// Ask for the list rather than the diff editor, once. Set by `L` from the
/// editor and cleared the moment the list is drawn — a preference nobody set
/// is not a preference.
let compareAsList = false;

/// Whether the identical runs in a file comparison are folded. cian-tui's
/// `f`, and off by default for the same reason: a diff is read by its
/// differences, and the sameness between them is noise until it is not.
let diffFolded = true;

/// `]` / `[` — make one side match the other, whole.
///
/// The per-entry `>` and `<` are for picking; this is for "these two should
/// be the same". Named and counted before anything happens, because it is
/// the one action on this screen that can overwrite work in bulk.
async function syncTree(roots, from, to) {
    const rows = report.rows.filter((x) => x.status !== 'same');
    // Only what is missing on `to` or differs — an entry that exists only on
    // the destination side is not made by copying anything.
    const going = rows.filter((x) => x.status === 'differ'
        || x.status === (from === 'left' ? 'left' : 'right'));
    if (!going.length) { say(tr('nothing goes that way', 'その向きに送るものはありません')); return; }
    closeReport();
    const ok = await confirm(
        tr(`Match ${going.length} ${from === 'left' ? 'left → right' : 'right → left'}`, `${going.length} 件を ${from === 'left' ? '左 → 右' : '右 → 左'} に揃えます`),
        `${going.map((x) => x.rel).slice(0, 20).join('\n')}`
        + (going.length > 20 ? tr(`\n… and ${going.length - 20} more`, `\n… 他 ${going.length - 20} 件`) : '')
        + tr('\n\nsame names are overwritten', '\n\n同じ名前は上書きされます'),
    );
    if (!ok) { say(tr('stopped', 'やめました')); return; }
    let done = 0;
    for (const row of going) {
        const src = `${roots[from]}/${row.rel}`;
        const dest = `${roots[to]}/${row.rel}`.replace(/[\\/][^\\/]+$/, '');
        const r = await ask('copyone', { src, dest });
        if (r) done += 1;
    }
    await reread();
    say(tr(`matched ${done}`, `${done} 件を揃えました`));
}

/// `/` and `n`/`N` on a file comparison — the diff is a list, and a long one.
let diffNeedle = '';

async function diffFind() {
    const q = await askFor(tr('search the comparison', '比較結果を検索'), diffNeedle);
    if (q === null || !q) return;
    diffNeedle = q;
    diffHop(1);
}

function diffHop(step) {
    if (!report.on || !diffNeedle) return;
    const q = diffNeedle.toLowerCase();
    const n = report.rows.length;
    for (let i = 1; i <= n; i++) {
        const at = ((report.at + step * i) % n + n) % n;
        const row = report.rows[at];
        if (`${row.label} ${row.sub || ''}`.toLowerCase().includes(q)) {
            report.at = at;
            drawReport();
            return;
        }
    }
    say(tr(`${diffNeedle}. not found`, `${diffNeedle} は見つかりません`), true);
}

/// `>` / `<` in a directory comparison — put this entry on the other side.
///
/// The row knows where it is missing from, so the direction is checked rather
/// than assumed: copying a file that only exists on the right *to* the right
/// is a no-op that would still ask for a confirmation, and copying the wrong
/// way over a newer file is the mistake this screen exists to prevent.
/// Overwrite one side of a file comparison with the other.
///
/// cian-tui's `>` / `<` on the diff screen — with its confirmation, because
/// this is the one key here that destroys something. The name says which file
/// is about to stop existing as it is.
async function copyOneOver(r, to) {
    const from = to === 'right' ? 'left' : 'right';
    const src = r[`${from}_path`];
    const dst = r[`${to}_path`];
    if (!src || !dst) { say(tr('the paths are not known', 'パスが分かりません'), true); return; }
    if (!await confirm(tr(`Overwrite ${r[to]} with ${r[from]}`, `${r[to]} を ${r[from]} で上書きします`),
        tr(`${src}\n  →  ${dst}\n\nwhat ${r[to]} holds now is lost`, `${src}\n  →  ${dst}\n\n${r[to]} のいまの中身は失われます`))) {
        say(tr('stopped', 'やめました'));
        return;
    }
    const done = await ask('copyone', { src, dest: dst.replace(/[\\/][^\\/]*$/, '') });
    if (!done) return;
    closeReport();
    await reread();
    say(tr(`${r[from]} written over ${r[to]}`, `${r[from]} を ${r[to]} へ上書きしました`));
}

async function copyAcross(roots, from, to) {
    const row = report.rows[report.at];
    if (!row) return;
    if (row.status === (from === 'left' ? 'right' : 'left')) {
        say(tr(`${row.rel} is not on the ${from === 'left' ? 'left' : 'right'}`, `${row.rel} は${from === 'left' ? '左' : '右'}にありません`), true);
        return;
    }
    const src = `${roots[from]}/${row.rel}`;
    const destDir = `${roots[to]}/${row.rel}`.replace(/[\\/][^\\/]*$/, '');
    if (!await confirm(tr(`Copy ${row.rel} to the ${to === 'right' ? 'right' : 'left'}`, `${row.rel} を${to === 'right' ? '右' : '左'}へコピー`), `${src}\n  →  ${destDir}`)) {
        say(tr('stopped', 'やめました'));
        return;
    }
    const r = await ask('copyone', { src, dest: destDir });
    if (!r) return;
    say(tr(`copied ${row.rel}`, `${row.rel} をコピーしました`));
}

/// `c` / `w` on any report — the list as text, to the clipboard or to a file.
///
/// A comparison is something people paste into a ticket. Reading it off the
/// screen and retyping it is the alternative, and that is where the typos in
/// change requests come from.
async function copyReport(title) {
    const text = report.rows
        .map((x) => [x.n, x.label, x.sub].filter(Boolean).join('\t'))
        .join('\n');
    await navigator.clipboard.writeText(`${title}\n${text}`);
    say(tr(`${report.rows.length} lines on the clipboard`, `${report.rows.length} 行をクリップボードへ`));
}

async function saveReport(title) {
    const name = await askFor(tr('a name to save it as', '保存する名前'), 'compare.txt');
    if (name === null || !name) return;
    const text = report.rows
        .map((x) => [x.n, x.label, x.sub].filter(Boolean).join('\t'))
        .join('\n');
    const r = await ask('writefile', { pane: state.focus, name, text: `${title}\n${text}\n` });
    if (!r) return;
    await reread();
    say(tr(`saved to ${r.wrote}`, `${r.wrote} に保存しました`));
}

/// `=` in the comparison, or `:diffedit` — the two files side by side, both
/// editable.
///
/// The report screen answers "what differs"; this answers "let me fix it".
/// Same two files, a different question — and fixing a difference by reading
/// it in one window and typing in another is how the wrong half gets edited.
const pair = { on: false, ed: null, vims: null, base: null };

/// 並べた画面に、保存していない編集があるか。版の番号で見る。取り消して
/// 元に戻したなら、編集は無かったことになる（ふつうのエディタと同じ規則）。
function pairDirty() {
    if (!pair.on || !pair.ed || !pair.base) return false;
    const m = pair.ed.getModel();
    return m.original.getAlternativeVersionId() !== pair.base[0]
        || m.modified.getAlternativeVersionId() !== pair.base[1];
}

/// いま比べている最中か。落とした複製を、いつ消してよいかの目印である。
let comparing = false;

async function cmdDiffEdit(agreed = false) {
    comparing = true;
    let r = await ask('twofiles', agreed ? { ok: true } : {});
    if (r && r.needs_ok) {
        if (!await okToFetch(r)) { say(tr('stopped', 'やめました')); return; }
        say(tr('fetching…', '取り寄せています…'));
        r = await ask('twofiles', { ok: true });
    }
    if (!r) return;
    let monaco;
    try {
        monaco = await loadMonaco();
    } catch (e) { say(e.message, true); return; }

    if (viewer.on) await closeView(false);
    if (report.on) closeReport();
    setViewerOn(true);
    pair.on = true;
    viewer.name = `${r.left.name} ↔ ${r.right.name}`;
    el.view.hidden = false;
    el.vBody.hidden = false;
    el.vPic.hidden = true;
    el.vName.textContent = viewer.name;
    el.vAbout.textContent = tr('both sides are editable. Ctrl+S saves both', '左右とも編集できます。Ctrl+S でどちらも保存');
    // **Esc は1回で閉じる**（下の keydown の註）。ここはずっと「×3」と
    // 言っていたため、3回押させていた。
    el.vFoot.textContent = tr('F7 / Shift+F7 next / previous difference   ·   L as a list   ·   Ctrl+S saves   ·   Esc closes', 'F7 / Shift+F7 次 / 前の相違   ·   L 一覧で見る   ·   Ctrl+S 保存   ·   Esc 閉じる');

    const lang = MONACO_LANG[r.lang] || 'plaintext';
    // A fresh diff editor each time: reusing one across different file pairs
    // means old models hanging on to files nobody has open.
    if (pair.ed) pair.ed.dispose();
    // **And the plain editor has to let go of this node first.**
    //
    // `replaceChildren()` empties the element but tells Monaco nothing, so
    // the ordinary editor was still holding it — and building the diff editor
    // on the same node printed `Element already has context attribute:
    // vbody` into the console every time. It surfaced at the tail of the
    // standard round, once the round grew far enough to compare two files
    // after opening one.
    if (viewer.ed) { viewer.ed.dispose(); viewer.ed = null; viewer.vim = null; }
    el.vBody.replaceChildren();
    pair.ed = monaco.editor.createDiffEditor(el.vBody, {
        theme: editorTheme(),
        automaticLayout: true,
        fontFamily: getComputedStyle(document.body).fontFamily,
        fontSize: FONT.at,
        originalEditable: true,
        renderSideBySide: true,
        minimap: { enabled: false },
    });
    pair.ed.setModel({
        original: monaco.editor.createModel(r.left.lines.join('\n'), lang),
        modified: monaco.editor.createModel(r.right.lines.join('\n'), lang),
    });
    const m = pair.ed.getModel();
    pair.base = [m.original.getAlternativeVersionId(), m.modified.getAlternativeVersionId()];
    // **左右とも、ふつうのエディタと同じ手で扱う。** これまでは素の Monaco で、
    // vim の流儀でも vim のキーが無く、焦点もどこにも無かった。開いた直後に
 // 打った `$ b ciw` は後ろへ抜けていた。
    const sides = [pair.ed.getOriginalEditor(), pair.ed.getModifiedEditor()];
    for (const ed of sides) ed.addCommand(monaco.KeyMod.CtrlCmd | monaco.KeyCode.KeyS, () => saveFile());
    if (STYLES[style][0] === 'vim') {
        // 状態行は左右に1つずつ。monaco-vim は渡された要素に自分の欄を
        // 足していくので、共有すると2つのモード表示と2つの `:` が混ざる。
        // 差分送りの案内は上の行へ移す。
        el.vAbout.textContent = tr('both sides are editable. Ctrl+S or :w saves both   ·   F7 / Shift+F7 differences   ·   Esc in normal mode closes',
            '左右とも編集できます。Ctrl+S か :w でどちらも保存   ·   F7 / Shift+F7 相違   ·   ノーマルモードの Esc で閉じる');
        el.vFoot.textContent = '';
        // 隠されたままになることがある（註は `setStyle` にある）。並べた画面の状態行は
        // この中に作るので、隠れていると `:` の欄に焦点が渡らず、`:w` が
        // 打てなかった。一周でだけ落ちて、そこで見つかった。
        el.vFoot.style.display = '';
        armVimGrammar();
        pair.vims = sides.map((ed) => {
            const bar = document.createElement('span');
            bar.className = 'pair-vim';
            el.vFoot.append(bar);
            // eslint-disable-next-line no-undef
            const v = MonacoVim.initVimMode(ed, bar);
            v.on('vim-mode-change', (e) => noteVimMode(e, ed));
            return v;
        });
        vimFrom = null; vimInsert = false;
    }
    sides[1].focus();
    say(`${r.left.name} ↔ ${r.right.name}`);
}

async function savePair() {
    if (!pair.ed) return false;
    const m = pair.ed.getModel();
    const l = await ask('save', { lines: m.original.getValue().split(/\r?\n/) });
    const r = await ask('savepair', { lines: m.modified.getValue().split(/\r?\n/) });
    if (!l && !r) return false;
    if (l && r) pair.base = [m.original.getAlternativeVersionId(), m.modified.getAlternativeVersionId()];
    await reread();
    say(tr(`saved ${[l && l.saved, r && r.saved].filter(Boolean).join('  and  ')}`, `${[l && l.saved, r && r.saved].filter(Boolean).join('  と  ')} を保存しました`));
    return Boolean(l && r);
}
