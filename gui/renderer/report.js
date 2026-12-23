'use strict';
// 結果の一覧（検索・比較などの報告）を表示する。

// 結果を一覧で返すもの（検索・使用量・チェックサム・履歴など）を、1つの画面で表示する。
// 一覧ごとに違うのは Enter で起きること（`pick`）だけで、行の表示と j/k と Esc は共通である。
const report = { on: false, rows: [], at: 0, pick: null, act: null, move: null, leave: null };

/// 一覧を表示する。`rows` の各行は `{ n, label, sub, path }` で、`n` は右寄せの左の列（大きさ・行番号）、`sub` は薄く出す残りである。
function show(title, about, rows, opts = {}) {
    report.on = true;
    report.rows = rows;
    // 絞り込む前の全行を持ち、Backspace で絞り込みを戻せるようにする。
    report.all = rows;
    report.about = about;
    report.query = !!opts.filter;
    // 行ごとにチェックして選ぶ一覧（端末版の4つの確認画面と同じ）。提案のうち、利用者が望むものだけを選べるようにする。
    report.checks = !!opts.checks;
    if (report.checks) for (const r of rows) if (r.on === undefined) r.on = true;
    // 一覧を開いたときのカーソルは、今選ばれている項目（`opts.at`）に置く。
    // 0行目に置くと、配色の一覧でカーソルの配色と画面の配色が食い違うためである。
    report.at = Math.max(0, Math.min(rows.length - 1, Number.isInteger(opts.at) ? opts.at : 0));
    report.pick = opts.pick || null;
    report.act = opts.act || null;
    // カーソルが行を通るたびに呼ぶ処理である。配色の一覧のように、名前ではなく画面で見て選ぶ一覧に使う。
    report.move = opts.move || null;
    // 一覧を選ばずに閉じたときに呼ぶ処理である。見ている間に設定を変えていく一覧が、元に戻すために使う。
    report.leave = opts.leave || null;
    // 検索から開いた一覧は、検索の色で表示する。`Ctrl+F` と `Shift+F` は一覧で終わり、一覧の中でも検索を続けるためである。
    if (opts.mode) el.report.dataset.mode = opts.mode;
    else delete el.report.dataset.mode;
    // `opts.align` を指定した場合は、最も長い名前に合わせて2列目の開始位置を揃える。
    // パスを上下に見比べる一覧で、行ごとに開始位置がずれると読めないためである。幅には上限を置く。
    if (opts.align) {
        const widest = rows.reduce((n, r) => Math.max(n, String(r.label || '').length), 0);
        el.report.dataset.align = '1';
        el.report.style.setProperty('--name-w', `${Math.min(widest + 2, 34)}ch`);
    } else {
        delete el.report.dataset.align;
        el.report.style.removeProperty('--name-w');
    }
    // パスの一覧は1行に収めて先頭を省略し、説明の一覧は折り返す。
    // パスは末尾のファイル名で見分けられ、説明は後半まで読まないと意味が分からないためである。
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

/// 入力した文字を含む行だけに一覧を絞り込む（大文字と小文字は区別しない）。
/// あいまい検索は Rust の側に1つだけ置き、シートの絞り込みは単純な部分一致にする。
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
    // 絞り込んだ後も、先頭の行で `report.move` を呼ぶ。配色の一覧では、絞り込んだ先頭の行が今見ている配色になるためである。
    if (report.move && report.rows[report.at]) report.move(report.rows[report.at]);
}

/// チェックした件数を、全体の件数を出していた位置に表示する。
function drawCheckCount() {
    if (!report.checks) return;
    const on = report.rows.filter((r) => r.on).length;
    el.rAbout.textContent = tr(`${on} / ${report.rows.length}   ${report.about}`, `${on} / ${report.rows.length} 件   ${report.about}`);
}

function closeReport(abandoned = false) {
    if (abandoned && report.leave) report.leave();
    // 比較のためにダウンロードしたサーバーのファイルのコピーは、シートを閉じたときに消す。
    // 並べた画面が開いている間は、保存でアップロードし直す元のため消さない。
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
                // チェックボックスを押下した場合は、チェックを切り替えるだけで、一覧の処理を実行しない（端末版と同じ）。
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
        // `row.bar`（0〜1）の比を、名前の後ろに棒の長さで描く。大きさを数字の列で比べさせないためである。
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
    // 入力欄の有無にかかわらず同じ意味のキーを先に扱う。
    // 絞り込みの入力中は文字が入力になるため、Ctrl+n / Ctrl+p で上下に移る（端末版のパレットと同じ）。
    if (k === 'Escape') closeReport(true);
    else if (k === 'ArrowDown' || (ctrl && k === 'n')) go(report.at + 1);
    else if (k === 'ArrowUp' || (ctrl && k === 'p')) go(report.at - 1);
    else if (k === 'PageDown') go(report.at + 20);
    else if (k === 'PageUp') go(report.at - 20);
    else if (k === 'Enter' && report.checks && report.pick) {
        // カーソルの行ではなく、チェックした行をすべて渡す。
        report.pick(report.rows.filter((r) => r.on));
    }
    else if (k === 'Enter' && report.pick && report.rows[report.at]) report.pick(report.rows[report.at]);
    else if (report.checks && (k === ' ' || k === 'a' || k === 'n')) {
        if (k === ' ') { const r = report.rows[report.at]; if (r) r.on = !r.on; }
        else for (const r of report.rows) r.on = (k === 'a');
        // チェックを切り替えてもカーソルを動かさない。続けて下の行を選べるようにするためである。
        drawReport();
        drawCheckCount();
    }
    else if (report.query) {
        // ほかのキーは入力欄の文字として扱い、シートの処理は何もしない。
        return;
    }
    else if (k === 'q') closeReport(true);
    else if (k === 'j') go(report.at + 1);
    else if (k === 'k') go(report.at - 1);
    else if (k === 'g') go(0);
    else if (k === 'G') go(last);
    else if (report.act && report.act[k]) report.act[k]();
    else if (k === 'y') {
        // 一覧の全体を文としてクリップボードへコピーする（端末版の `y`/`c` と同じ）。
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

/// バイト数を、利用者が読む単位（B・KB・MB など）の文字列にする。
function human(n) {
    if (n < 1024) return `${n} B`;
    const u = ['KB', 'MB', 'GB', 'TB'];
    let v = n / 1024;
    let i = 0;
    while (v >= 1024 && i < u.length - 1) { v /= 1024; i += 1; }
    return `${v < 10 ? v.toFixed(1) : Math.round(v)} ${u[i]}`;
}
