'use strict';
// 名前の一括変更・書庫・バージョン管理・重複の検出・移動のコマンドを定義する。

/// 名前を一括で変える前に、新しい名前の一覧を表示する。利用者が、変更の前に全件の名前を確かめられるようにするためである。
async function cmdRenamePattern(pattern) {
    const r = await ask('renameplan', { pane: state.focus, pattern });
    if (!r) return;
    const changing = r.rows.filter((x) => !x.same);
    if (!changing.length) { say(tr('no name would change', '変わる名前がありません')); return; }
    const clashes = changing.filter((x) => x.clash);
    show(tr(`Bulk rename   ${r.pattern}`, `一括リネーム   ${r.pattern}`),
        tr(`${changing.length} would change`, `${changing.length} 件が変わります`) + (clashes.length ? tr(`   ★ ${clashes.length} already exist`, `   ★ ${clashes.length} 件は既にある名前`) : ''),
        r.rows.map((x) => ({
            n: x.clash ? '★' : (x.same ? '=' : '→'),
            label: x.from,
            sub: x.to,
        })),
        {
            foot: clashes.length
                ? tr('★ names already exist. Enter does the rest   Esc cancels', '★ の名前は既にあります。Enter で残りだけ実行   Esc 取消')
                : tr('Enter run   Esc cancel', 'Enter 実行   Esc 取消'),
            pick: async () => {
                closeReport();
                const rows = changing.filter((x) => !x.clash);
                if (!rows.length) { say(tr('no row can be run', '実行できる行がありません'), true); return; }
                if (!await confirm(tr(`Rename ${rows.length}`, `${rows.length} 件の名前を変えます`),
                    rows.map((x) => `${x.from}  →  ${x.to}`).join('\n'))) { say(tr('stopped', 'やめました')); return; }
                const done = await ask('renameapply', { rows });
                if (!done) return;
                await reread();
                tellRenamed(done);
            },
        });
}

/// 一括リネームの結果を表示する。元の名前に戻せないファイルがある場合は、今の名前の一覧を開く。
/// 状態行の1行では、残ったファイルをすべて表示できないためである。
function tellRenamed(done) {
    if (!done.errors.length) { say(tr(`renamed ${done.renamed}`, `${done.renamed} 件の名前を変えました`)); return; }
    say(done.errors.join('  /  '), true);
    if (!done.stranded.length) return;
    show(tr('Bulk rename failed', '一括リネームに失敗しました'),
        tr(`${done.stranded.length} files could not be put back`, `${done.stranded.length} 件を元の名前に戻せませんでした`),
        done.stranded.map((x) => ({ label: x.now, sub: tr(`was ${x.from}`, `元の名前: ${x.from}`) })),
        { foot: tr('Esc close', 'Esc 閉じる') });
}

async function cmdCompress(kind, encrypted = false) {
    const pane = state[state.focus];
    const rows = pane.entries.filter((x) => x.marked);
    const what = rows.length ? rows : [pane.entries[pane.cursor]].filter((x) => x && !x.parent);
    if (!needTargets(what)) return;
    const name = await askFor(tr('a name for the archive (no extension)', 'アーカイブの名前（拡張子なし）'), what[0].name.replace(/\.[^.]*$/, ''));
    if (name === null || !name) return;
    let password;
    if (encrypted) {
        password = await askFor(tr('a password for the zip', 'zip のパスワード'), '', { secret: true });
        if (password === null || !password) return;
    }
    say(tr(`making the ${kind}…`, `${kind} を作っています…`));
    const r = await ask('compress', { pane: state.focus, kind, name, password });
    if (!r) return;
    state[state.focus] = r.pane;
    draw(state.focus);
    if (r.errors.length) say(r.errors.join('  /  '), true);
    else say(tr(`made ${r.made} (${r.ok} files)`, `${r.made} を作りました（${r.ok} 件）`));
}

async function cmdExtract() {
    const r = await ask('extract', { pane: state.focus });
    if (!r) return;
    state[state.focus] = r.pane;
    draw(state.focus);
    if (r.errors.length) say(r.errors.join('  /  '), true);
    else say(tr(`extracted ${r.from} (${r.ok} files)`, `${r.from} を展開しました（${r.ok} 件）`));
}

async function cmdArchiveList() {
    const r = await ask('archivelist', { pane: state.focus });
    if (!r) return;
    show(r.name, tr(`${r.members.length} members`, `${r.members.length} 件`),
        r.members.map((m) => ({
            n: m.is_dir ? '' : human(m.size),
            label: m.name,
            sub: m.is_dir ? '' : tr(`${human(m.compressed)} packed`, `圧縮後 ${human(m.compressed)}`),
            member: m.name,
            is_dir: m.is_dir,
        })),
        {
            // 書庫の一覧から、Enter で選択中の1件を、`a` で全件を展開する（端末版の書庫のパネルと同じ）。
            // 一覧を読んだ後に `:unzip` を入力させないためである。
            foot: tr('Enter extract this one   a extract all   Esc close', 'Enter この1件を展開   a 全部展開   Esc 閉じる'),
            pick: async (row) => {
                if (row.is_dir) return;
                closeReport();
                const done = await ask('extract', { pane: state.focus, member: row.member });
                if (!done) return;
                await reread();
                say(tr(`extracted ${row.member}`, `${row.member} を展開しました`));
            },
            act: {
                a: async () => {
                    closeReport();
                    const done = await ask('extract', { pane: state.focus });
                    if (!done) return;
                    await reread();
                    say(tr(`extracted ${r.name}`, `${r.name} を展開しました`));
                },
            },
        });
}

// ---- バージョン管理・重複の検出・やり直し ----

async function cmdLog(justThisFile) {
    const r = await ask('log', { pane: state.focus, file: justThisFile });
    if (!r) return;
    show(r.of ? tr(`history of ${r.of}`, `${r.of} の履歴`) : tr('Commit log', 'コミットログ'),
        tr(`${r.kind}   ${r.commits.length} commits`, `${r.kind}   ${r.commits.length} 件`),
        r.commits.map((c) => ({ n: c.date, label: c.subject, sub: `${c.author}  ${c.hash}`, hash: c.hash })),
        {
            foot: tr('Enter the diff of that commit   Esc close', 'Enter そのコミットの差分   Esc 閉じる'),
            pick: (row) => cmdVcsDiff(row.hash),
        });
}

/// 差分を、符号（`+`・`-`）を独立した列に置いて表示する。符号が行頭の文字に混ざると、追加と削除の行を見分けにくいためである。
async function cmdVcsDiff(hash) {
    const r = await ask('vcsdiff', { pane: state.focus, ...(hash ? { hash } : {}) });
    if (!r) return;
    show(hash ? tr(`Diff ${hash}`, `差分 ${hash}`) : tr('Diff', '差分'), tr(`${r.lines.length} lines`, `${r.lines.length} 行`),
        r.lines.map((t) => ({
            n: t.startsWith('+') ? '+' : t.startsWith('-') ? '-' : t.startsWith('@') ? '@' : '',
            label: t,
        })),
        { foot: tr('Esc close', 'Esc 閉じる') });
}

async function cmdVcs(what) {
    // 変更の破棄は、3つの操作のうち作業を失う唯一の操作のため、実行の前に確認する（端末版の ConfirmDiscard と同じ）。
    if (what === 'discard') {
        const pane = state[state.focus];
        const rows = pane.entries.filter((x) => !x.parent && x.marked);
        const here = pane.entries[pane.cursor];
        const targets = rows.length ? rows : (here && !here.parent ? [here] : []);
        if (!targets.length) { say(tr('nothing to work on', '対象がありません')); return; }
        const ok = await confirm(
            tr(`Discard changes in ${targets.length}`, `${targets.length} 件の変更を破棄`),
            tr(`${targets.map((x) => x.name).join('\n')}\n\nthis cannot be undone`, `${targets.map((x) => x.name).join('\n')}\n\n元には戻せません`),
        );
        if (!ok) { say(tr('stopped', 'やめました')); return; }
    }
    const r = await ask(what, { pane: state.focus });
    if (!r) return;
    state[state.focus] = r.pane;
    draw(state.focus);
    const verb = { stage: 'git add', unstage: 'git reset', discard: tr('Discard', '破棄') }[what];
    say(tr(`${verb} ${r.count}`, `${r.count} 件を ${verb} しました`));
}

async function cmdDedup() {
    say(tr('comparing the contents…', '中身を突き合わせています…'));
    const r = await ask('dedup', { pane: state.focus });
    if (!r) return;
    if (!r.groups.length) { say(tr('no two files have the same contents', '同じ中身のファイルはありません')); return; }
    // 各組の先頭のファイルはチェックしない状態で表示する。全部をチェックすると、組のファイルが1つも残らないためである。
    const rows = [];
    r.groups.forEach((g, i) => {
        g.forEach((p, j) => rows.push({
            n: j === 0 ? `${i + 1}` : '', label: p, path: p, on: j !== 0,
        }));
    });
    show(tr('Files with identical contents', '中身が同じファイル'), tr(`${r.groups.length} groups. the first of each is the one kept`, `${r.groups.length} 組。各組の1つ目は残します`), rows, {
        checks: true,
        foot: tr('Space off/on   a all   n none   Enter delete the chosen   Esc cancel', 'Space 外す／戻す   a 全部   n 全部外す   Enter 選んだ分を削除   Esc 取消'),
        pick: async (chosen) => {
            if (!chosen.length) { say(tr('no row is chosen', '選ばれている行がありません'), true); return; }
            closeReport();
            const ok = await confirm(tr(`${chosen.length} to the trash`, `${chosen.length} 件をゴミ箱へ`),
                chosen.map((x) => x.path).join('\n'));
            if (!ok) { say(tr('stopped', 'やめました')); return; }
            const done = await ask('delete', {
                pane: state.focus, paths: chosen.map((x) => x.path), mode: 'trash',
            });
            if (!done) return;
            beginOp(done, 'delete', tr('delete', '削除'));
        },
    });
}

/// `:view` と、端末版と同じ別名を処理する。`:icons` だけを入力した場合は `:view icons` として扱う。
async function cmdView(arg, invokedAs) {
    const mode = (arg || invokedAs || '').trim();
    // `grid`・`icons`・`finder` のアイコンモードは廃止したため、詳細一覧へ切り替える。
    // 廃止したモードを入力した利用者に、エラーではなく詳細一覧を表示するためである。
    const map = { grid: 'details', icons: 'details', finder: 'details' };
    if (!mode || mode === 'view') {
        setView(VIEWS[(VIEWS.indexOf(viewMode) + 1) % VIEWS.length]);
    } else {
        setView(map[mode] || mode);
    }
    say(tr(`mode: ${viewName(viewMode)}`, `モード: ${viewName(viewMode)}`));
}

async function redo() {
    const r = await ask('redo', {});
    if (!r) return;
    state.left = r.left;
    state.right = r.right;
    draw('left');
    draw('right');
    say(r.said);
}

/// `Z` で、最近開いた場所とショートカットの一覧を表示し、選択した場所へ移動する（端末版の `Z` と同じ）。
async function cmdJump() {
    // ショートカットを先に、最近開いた場所を後に並べる。名前を付けた場所の方が、通っただけの場所より使われるためである。
    const rows = [];
    const seen = new Set();
    const marks = await ask('shortcuts', {});
    if (marks) {
        for (const x of marks.rows) {
            if (x.target && !seen.has(x.target)) {
                seen.add(x.target);
                rows.push({ n: '★', label: x.name, sub: x.target, target: x.target });
            }
        }
    }
    for (const which of ['left', 'right']) {
        const r = await ask('history', { pane: which });
        if (!r) continue;
        for (const p of [r.cwd, ...r.back, ...r.forward]) {
            if (!seen.has(p)) {
                seen.add(p);
                rows.push({ n: '', label: p, target: p });
            }
        }
    }
    if (!rows.length) { say(tr('you have not been anywhere yet', '移動の履歴がまだありません')); return; }
    show(tr('where to', '行き先'), tr(`${rows.length} (★ = bookmarked)`, `${rows.length} 件（★ = 登録済み）`), rows, {
        // 一覧を入力した文字で絞り込めるようにする。パスの一覧は、数文字を入力する方が矢印キーより速いためである。
        filter: true,
        hint: tr('type to narrow (part of a path)', 'フィルタ（パスの一部）'),
        foot: tr('type to narrow   Enter go there   Esc close', 'フィルタ   Enter 移動   Esc 閉じる'),
        pick: (row) => { closeReport(); revealPath(row.target, true); },
    });
}
