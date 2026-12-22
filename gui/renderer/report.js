'use strict';
// 結果の一覧（検索・比較などの報告）を持つ。

// Anything that answers with a list.
//
// A search, disk usage, checksums, the history: one screen, not one per
// question. They differ in what Enter does and in nothing else, so the screen
// takes a `pick` and the rest is the same rows, the same j/k, the same Esc.
// Written the other way, cian's twenty-odd reports would be twenty-odd
// almost-identical lists, and they would stop agreeing within a month.
const report = { on: false, rows: [], at: 0, pick: null, act: null, move: null, leave: null };

/// Show a list. `rows` are `{ n, label, sub, path }` — `n` is the right-aligned
/// left column (a size, a line number, nothing), `label` the thing itself,
/// `sub` the dimmed remainder.
function show(title, about, rows, opts = {}) {
    report.on = true;
    report.rows = rows;
    // The unfiltered set, kept so narrowing is reversible by backspacing —
    // a filter that discards what it hides can only ever be typed forwards.
    report.all = rows;
    report.about = about;
    report.query = !!opts.filter;
    // A list you answer per row rather than all at once. cian-tui's four
    // review screens (junk, dupes, structure, rename) are all this shape:
    // the model proposes, and a person ticks off the ones they meant. All-or-
    // nothing turns "mostly right" into "start again by hand".
    report.checks = !!opts.checks;
    if (report.checks) for (const r of rows) if (r.on === undefined) r.on = true;
    // **開いた場所は「いま選ばれているもの」に合わせる。** 既定の0行目のままだと、配色の
    // 一覧が白磁にカーソルを置いて開くのに画面は別の配色、という食い違いが
 // 出る。一覧の中で一度離れて戻らないと、自分が
    // どこに居るのか分からない。
    report.at = Math.max(0, Math.min(rows.length - 1, Number.isInteger(opts.at) ? opts.at : 0));
    report.pick = opts.pick || null;
    report.act = opts.act || null;
    // Called as the cursor passes, not on Enter. For a list whose rows *are*
    // the thing — the palettes — where reading a name is no substitute for
    // seeing it.
    report.move = opts.move || null;
    // Called when the list is dismissed rather than chosen from — for a list
    // that has been changing things while you looked at it.
    report.leave = opts.leave || null;
    // A sheet raised by a search wears the search colour, as the pane does
    // while you are typing into it — `Ctrl+F` and `Shift+F` end in a list,
    // and the list is where you are still searching.
    if (opts.mode) el.report.dataset.mode = opts.mode;
    else delete el.report.dataset.mode;
    // Line the second column up.
    //
    // `.hit .p` grows to fill, so the path beside each name started at a
    // different x on every row — fine for a list whose second column is a
    // count, unreadable for one whose second column is a path you are
    // comparing down. Asked for on the bookmarks (`s`), and true of any list
    // built this way, so the option lives here rather than there: the widest
    // name decides one column width for the whole list. Capped, because one
    // very long name must not push every path off the right-hand edge.
    if (opts.align) {
        const widest = rows.reduce((n, r) => Math.max(n, String(r.label || '').length), 0);
        el.report.dataset.align = '1';
        el.report.style.setProperty('--name-w', `${Math.min(widest + 2, 34)}ch`);
    } else {
        delete el.report.dataset.align;
        el.report.style.removeProperty('--name-w');
    }
    // 折り返すか、1行で切るか。パスの一覧は切るのが正しく（末尾のほうが手がかりになる）、
    // 説明の一覧は折り返すのが正しい（後半が本文であるため）。
    if (opts.wrap) el.report.dataset.wrap = '1';
    else delete el.report.dataset.wrap;
    el.rName.textContent = title;
    el.rAbout.textContent = about;
    el.rFoot.textContent = opts.foot
        || (report.checks ? tr('Space off/on   a all   n none   Enter run   Esc cancel', 'Space 外す／戻す   a 全部   n 全部外す   Enter 実行   Esc 取消')
            : report.query ? tr('type to narrow   ↑↓ choose   Enter open   Esc close', 'フィルタ   ↑↓ 選ぶ   Enter 開く   Esc 閉じる')
            : rows.length ? tr('↑↓ choose   Enter open   Esc close', '↑↓ 選ぶ   Enter 開く   Esc 閉じる') : tr('Esc close', 'Esc 閉じる'));
    el.rQ.hidden = !report.query;
    el.rQ.value = '';
    el.rQ.placeholder = opts.hint || tr('type to narrow', 'フィルタ');
    el.report.hidden = false;
    drawReport();
    drawCheckCount();
    if (report.query) el.rQ.focus();
}

/// Narrow the list to what was typed.
///
/// A plain case-insensitive substring, over the label and whatever is beside
/// it. Deliberately *not* fuzzy: the file finder's ranking lives in Rust so
/// there is only one of it, and a second matcher written here would drift
/// from it within a month. These lists are a hundred-odd known names, where
/// "contains what I typed" is both predictable and enough.
function filterReport() {
    const q = el.rQ.value.trim().toLowerCase();
    report.rows = q
        ? report.all.filter((r) => `${r.label} ${r.sub || ''}`.toLowerCase().includes(q))
        : report.all;
    report.at = 0;
    el.rAbout.textContent = q
        ? tr(`${report.rows.length} / ${report.all.length}`, `${report.rows.length} / ${report.all.length} 件`)
        : report.about;
    drawReport();
    // The preview follows the narrowing, not just the arrows: with the
    // palettes, the top row of what you have typed *is* the answer you are
    // looking at.
    if (report.move && report.rows[report.at]) report.move(report.rows[report.at]);
}

/// How many are ticked, said where the total was. The number is the whole
/// point of ticking, and a list that does not show it makes you count.
function drawCheckCount() {
    if (!report.checks) return;
    const on = report.rows.filter((r) => r.on).length;
    el.rAbout.textContent = tr(`${on} / ${report.rows.length}   ${report.about}`, `${on} / ${report.rows.length} 件   ${report.about}`);
}

function closeReport(abandoned = false) {
    if (abandoned && report.leave) report.leave();
    // **比べるために落とした複製は、シートを閉じたときにも消す。**
    // 消していたのは並べた画パネルを閉じたときだけで、`=` が「2つは同一です」で
    // 終わったときや、一覧で見て閉じたときは、誰も消さない。
 // 一時領域に、サーバから落とした CSV が残っていた。
    // 並べた画面が開いているあいだは消さない（保存で上げ直す先だ）。
    if (comparing && !pair.on) {
        comparing = false;
        ask('dropfetched', {}).catch(() => {});
    }
    report.on = false;
    report.move = null;
    report.leave = null;
    report.rows = [];
    report.all = [];
    report.query = false;
    el.rQ.hidden = true;
    el.rQ.blur();
    el.report.hidden = true;
}

function drawReport() {
    const frag = document.createDocumentFragment();
    report.rows.forEach((row, i) => {
        const div = document.createElement('div');
        div.className = 'hit' + (i === report.at ? ' on' : '')
            + (report.checks && !row.on ? ' off' : '');
        if (report.checks) {
            const box = document.createElement('span');
            box.className = 'box';
            box.textContent = row.on ? '✓' : '·';
            box.addEventListener('mousedown', (e) => {
                // The click ticks the box and does *not* run the list —
                // cian-tui's review rows toggle on click (lib.rs:955).
                e.stopPropagation();
                row.on = !row.on;
                report.at = i;
                drawReport();
            });
            div.append(box);
        }
        if (row.n !== undefined && row.n !== null) {
            const n = document.createElement('span');
            n.className = 'n';
            n.textContent = row.n;
            div.append(n);
        }
        // A proportion, drawn rather than written. `row.bar` is 0..1 and the
        // strip sits behind the name: "what is big here" is a question about
        // relative size, and a column of numbers makes you do the comparing.
        // A terminal can only spend cells on this; a window can put it under
        // the text and cost nothing.
        if (typeof row.bar === 'number') {
            const b = document.createElement('span');
            b.className = 'bar';
            b.style.width = `${Math.max(1, Math.round(row.bar * 100))}%`;
            div.append(b);
            div.classList.add('barred');
        }
        const l = document.createElement('span');
        l.className = 'p';
        l.textContent = row.label;
        div.append(l);
        if (row.sub) {
            const sub = document.createElement('span');
            sub.className = 'sub';
            sub.textContent = row.sub;
            div.append(sub);
        }
        div.addEventListener('mousedown', () => {
            report.at = i;
            drawReport();
            if (report.pick) report.pick(row);
        });
        frag.append(div);
    });
    el.rRows.replaceChildren(frag);
    const on = el.rRows.children[report.at];
    if (on) on.scrollIntoView({ block: 'nearest' });
}

document.addEventListener('keydown', (e) => {
    if (!el.ask.hidden) return;
    if (!report.on) return;
    e.stopPropagation();
    const last = report.rows.length - 1;
    const go = (to) => {
        report.at = Math.max(0, Math.min(last, to));
        drawReport();
        if (report.move && report.rows[report.at]) report.move(report.rows[report.at]);
    };
    const k = e.key;
    const ctrl = e.ctrlKey || e.metaKey;
    // What means the same thing whether or not there is a box to type in.
    // Ctrl+n / Ctrl+p are here because with a filter the letters are text,
    // and the terminal build's palette takes exactly these (keys.rs:813).
    if (k === 'Escape') closeReport(true);
    else if (k === 'ArrowDown' || (ctrl && k === 'n')) go(report.at + 1);
    else if (k === 'ArrowUp' || (ctrl && k === 'p')) go(report.at - 1);
    else if (k === 'PageDown') go(report.at + 20);
    else if (k === 'PageUp') go(report.at - 20);
    else if (k === 'Enter' && report.checks && report.pick) {
        // The ticked ones, not the row under the cursor.
        report.pick(report.rows.filter((r) => r.on));
    }
    else if (k === 'Enter' && report.pick && report.rows[report.at]) report.pick(report.rows[report.at]);
    else if (report.checks && (k === ' ' || k === 'a' || k === 'n')) {
        if (k === ' ') { const r = report.rows[report.at]; if (r) r.on = !r.on; }
        else for (const r of report.rows) r.on = (k === 'a');
        // The cursor stays put. A list that jumps to the top on every tick is
        // a list you cannot work down.
        drawReport();
        drawCheckCount();
    }
    else if (report.query) {
        // Everything else is text. Not swallowed and not acted on: the box
        // has the focus and the character belongs to it.
        return;
    }
    else if (k === 'q') closeReport(true);
    else if (k === 'j') go(report.at + 1);
    else if (k === 'k') go(report.at - 1);
    else if (k === 'g') go(0);
    else if (k === 'G') go(last);
    else if (report.act && report.act[k]) report.act[k]();
    else if (k === 'y') {
        // The whole list, as text. cian-tui's Notice copies with `y`/`c`, and
        // the reason is the same here: a result screen is a thing you paste
        // into a ticket, and without this you retype it off the screen.
        const text = report.rows
            .map((r) => [r.n, r.label, r.sub].filter(Boolean).join('\t'))
            .join('\n');
        navigator.clipboard.writeText(text);
        say(tr(`${report.rows.length} lines copied`, `${report.rows.length} 行をコピー`));
    }
    else return;
    e.preventDefault();
}, true);

document.addEventListener('input', (e) => {
    if (report.on && report.query && e.target === el.rQ) filterReport();
});

/// Bytes, the way a person reads them.
function human(n) {
    if (n < 1024) return `${n} B`;
    const u = ['KB', 'MB', 'GB', 'TB'];
    let v = n / 1024;
    let i = 0;
    while (v >= 1024 && i < u.length - 1) { v /= 1024; i += 1; }
    return `${v < 10 ? v.toFixed(1) : Math.round(v)} ${u[i]}`;
}
