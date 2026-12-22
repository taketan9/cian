'use strict';
// 名前の一括変更・書庫・バージョン管理・重複の検出・移動のコマンドを持つ。

/// The plan first, always — the hundred new names before any of them exists.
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
                if (done.errors.length) say(done.errors.join('  /  '), true);
                else say(tr(`renamed ${done.renamed}`, `${done.renamed} 件の名前を変えました`));
            },
        });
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
            // cian-tui's Archive popup extracts from here: Enter for the one
            // under the cursor, `a` for all of it. Reading the list and then
            // having to know `:unzip` is two screens for one intention.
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

// ---- Version control, duplicates, redo ----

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

/// A diff, shown the way a diff reads: the sign in its own column, so `+` and
/// `-` line up down the page instead of hiding at the start of the text.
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
    // Discarding is the one of the three that loses work, and it was the one
    // that did not ask. cian-tui raises ConfirmDiscard for it.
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
    // The first of each group starts unticked: a duplicate set with every
    // copy ticked is a set with nothing left. cian-tui's DupeReview is for
    // choosing which copies to lose, and one of them has to stay.
    const rows = [];
    r.groups.forEach((g, i) => {
        g.forEach((p, j) => rows.push({
            n: j === 0 ? `${i + 1}` : '', label: p, path: p, on: j !== 0,
        }));
    });
    show(tr('Files with identical contents', '中身が同じファイル'), tr(`${r.groups.length} groups. the first of each is the one kept`, `${r.groups.length} 組。各組の1つ目は残す側`), rows, {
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

/// `:view`, and the terminal build's aliases for it — `:icons` on its own
/// means `:view icons`, which is how fingers actually type it.
async function cmdView(arg, invokedAs) {
    const mode = (arg || invokedAs || '').trim();
    // `grid` と `icons` はアイコンモードのこと。**引退させたのは彼の判断**
 // クラシックが基本、Explorer/Finder ふうが要るなら詳細
 // 一覧で足りる。描く側も 消したので、もう戻せる分岐は無い。
    // それでも打った人を「そんなモードは無い」で突き放さず、詳細一覧へ案内する。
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

/// `Z` — the places this session has been, newest first.
///
/// The terminal build's jump list is history plus bookmarks; bookmarks need
/// somewhere to live, which is the same open question as the look and the
/// editor style, so this is the half that needs nothing written down.
async function cmdJump() {
    // Recents and bookmarks together, which is what the terminal build's `Z`
    // is: "fuzzy-jump to a recent / bookmarked directory". Bookmarks first —
    // a place worth naming outranks a place merely visited.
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
    if (!rows.length) { say(tr('you have not been anywhere yet', 'まだどこにも行っていません')); return; }
    show(tr('where to', '行き先'), tr(`${rows.length} (★ = bookmarked)`, `${rows.length} 件（★ = 登録済み）`), rows, {
        // The terminal build calls `Z` a *fuzzy* jump, and a list of paths is
        // exactly the list where typing three letters beats arrowing.
        filter: true,
        hint: tr('type to narrow (part of a path)', 'フィルタ（パスの一部）'),
        foot: tr('type to narrow   Enter go there   Esc close', 'フィルタ   Enter そこへ   Esc 閉じる'),
        pick: (row) => { closeReport(); revealPath(row.target, true); },
    });
}
