'use strict';
// ファイルの操作（コピー・移動・削除など）と、入力欄・絞り込み・ファイルの検索を処理する。

// 反対ペインが開いている zip へ、rows を足す。zip へは移動できないため、移動の場合は断る。
// 書庫の中を見ているペインは入る前のフォルダを記録しているため、普通のコピーでは書庫の隣に置いてしまう。
async function addToArchive(which, kind, rows, dest) {
    const zip = dest.archive.split(/[\\/]/).pop();
    if (kind === 'move') {
        say(tr('zip takes copies only. move is not supported', 'zip へはコピー（追加）だけできます。移動はできません'), true);
        return;
    }
    if (!await confirm(tr(`Add ${rows.length} to ${zip}`, `${rows.length} 件を ${zip} に追加`),
        rows.map((r) => r.name).join('\n')
        + tr('\n\nthe archive is rebuilt with them in it', '\n\nアーカイブを作り直します'))) {
        say(tr('stopped', 'やめました'));
        return;
    }
    say(tr('rebuilding the archive…', 'アーカイブを作り直しています…'));
    const done = await ask('zipadd', { pane: which, paths: rows.map((r) => r.path) });
    if (!done) return;
    state.left = done.left;
    state.right = done.right;
    draw('left');
    draw('right');
    say(tr(`added ${done.added} to ${zip}`, `${done.added} 件を ${zip} に追加しました`));
}

// 確認のパネルに出す本文を返す。名前をすべて挙げ、反対ペインに同じ名前がある行は先頭に ↑ を付けて並べる。
// 手元のフォルダをサーバへ送る場合は、中のファイルの数と大きさも書く。数は転送が使う計画から取る。
async function operationBody(kind, pane, dest, rows) {
    const already = kind === 'delete'
        ? new Set()
        : new Set((dest.entries || []).filter((e) => !e.parent).map((e) => e.name));
    const clash = rows.filter((r) => already.has(r.name));
    const ordered = [...clash, ...rows.filter((r) => !already.has(r.name))];
    const mark = (r) => (already.has(r.name) ? '↑ ' : '   ');
    let body = ordered.map((r) => mark(r) + r.name).join('\n');
    if (dest.remote && !pane.remote && rows.some((r) => r.is_dir)) {
        const plan = await ask('transferplan', { paths: rows.map((r) => r.path) });
        if (plan) {
            const at = new Map(plan.rows.map((r) => [r.name, r]));
            body = ordered.map((row) => {
                const r = at.get(row.name) ?? row;
                return mark(row) + (r.is_dir
                    ? tr(`${r.name}/   (${r.files} files, ${human(r.bytes)})`,
                         `${r.name}/   （${r.files} ファイル・${human(r.bytes)}）`)
                    : r.name);
            }).join('\n')
                + tr(`\n\n${plan.files} files in all, ${human(plan.bytes)}`,
                     `\n\n合計 ${plan.files} ファイル・${human(plan.bytes)}`);
        }
    }
    if (clash.length) {
        body = tr(`${clash.length} of them are already there (marked ↑)`,
                  `うち ${clash.length} 件は同じ名前が既にあります（↑ 印）`) + '\n\n' + body;
    }
    return body;
}

// 確認のパネルで選ばれた答えに従って、操作を始める。r は1件だけの場合の名前を変えた転送、a は上書きか完全削除である。
async function startOperation(which, kind, verb, rows, dest, answer) {
    if (!answer) {
        say(tr('stopped', 'やめました'));
        return;
    }
    if (answer === 'r') {
        const name = await askFor(tr(`the name to ${verb} to`, `${verb}先の名前`), rows[0].name);
        if (!name) { say(tr('stopped', 'やめました')); return; }
        const r = await ask('transferas', {
            src: rows[0].path, dest: dest.cwd, name, move: kind === 'move',
        });
        if (r) { say(`${verb} → ${name}`); await reread(); }
        return;
    }
    const started = await ask(kind, {
        pane: which,
        conflict: answer === 'a' ? 'overwrite' : 'skip',
        mode: answer === 'a' ? 'permanent' : 'trash',
    });
    if (!started) return;
    if (started.renamed !== undefined) {
        await reread();
        say(tr(`moved ${started.renamed} on the server`, `サーバ上で ${started.renamed} 件を移動しました`));
        return;
    }
    if (started.remote) {
        beginOp(started, kind, dest.remote
            ? tr('upload', 'アップロード')
            : tr('download', 'ダウンロード'));
        return;
    }
    beginOp(started, kind, verb);
}

/// マークした項目（無ければカーソルの行）を、コピー・移動・削除する。コピーと移動の先は、もう片方のペインである。
async function operate(kind) {
    const which = state.focus;
    const pane = state[which];
    if (!pane) return;
    // 書庫の中では、d は書庫の中のファイルを削除する。
    if (pane.archive && kind === 'delete') {
        const row = pane.entries[pane.cursor];
        if (row && !row.parent) { await archiveEdit(row, 'delete'); return; }
    }
    // 対象はエンジンと同じ規則で決める。マークした行があればマークした行、無ければカーソルの行である。
    const chosen = pane.entries.filter((r) => !r.parent && r.marked);
    const here = pane.entries[pane.cursor];
    const rows = chosen.length ? chosen : (here && !here.parent ? [here] : []);
    if (!rows.length) {
        say(tr('nothing to work on', '対象がありません'));
        return;
    }
    const dest = state[which === 'left' ? 'right' : 'left'];
    const verb = { copy: tr('copy', 'コピー'), move: tr('move', '移動'), delete: tr('delete', '削除') }[kind];
    if (kind !== 'delete' && dest.archive) {
        await addToArchive(which, kind, rows, dest);
        return;
    }
    // リモートペインの行き先は、接続先とサーバのパスで書く。`cwd` は接続する前の手元のフォルダを指すためである。
    const where = dest.remote
        ? `${dest.remote}:${dest.remote_path ?? ''}`
        : dest.archive ? dest.archive : dest.cwd;
    const head = kind === 'delete'
        ? tr(`${rows.length} to the trash`, `${rows.length} 件をゴミ箱へ`)
        : tr(`${verb} ${rows.length}: → ${where}`, `${rows.length} 件を${verb}: → ${where}`);
    const body = await operationBody(kind, pane, dest, rows);
    // 端末版と同じ3つの答えを出す。そのまま答えると同じ名前を飛ばし、a で上書きし、r で名前を変える。
    const answer = kind === 'delete'
        ? await confirm(head, body, { yes: tr('to the trash', 'ゴミ箱へ'), extras: [{ key: 'a', label: tr('delete for good', '完全削除') }] })
        : await confirm(head, body, {
            yes: tr(`${verb} (skipping same names)`, `${verb}（同名はスキップ）`),
            extras: [
                { key: 'a', label: tr('overwrite', '上書き') },
                ...(rows.length === 1 ? [{ key: 'r', label: tr('rename', '名前を変更') }] : []),
            ],
        });
    await startOperation(which, kind, verb, rows, dest, answer);
}

/// 拒否された転送を、別の方法でやり直すかを利用者に確認する。確認では、実行するツールの名前（robocopy）を示す。
/// 先に `robocopy /B` を勧め、拒否された場合だけ管理者での再実行を勧める。ACL に名前が無い共有は robocopy で通るためである。
async function offerRetry(msg, verb) {
    const what = msg.elevate;
    const names = (what.paths || []).map((p) => p.split(/[\\/]/).pop());
    const kept = what.conflict === 'overwrite'
        ? tr('Same names already there are overwritten', '同じ名前が既にある項目は上書きします')
        : tr('Same names already there are skipped', '同じ名前が既にある項目はスキップします');

    // 1つ目の提案として、robocopy をバックアップモードで実行するかを確認する。
    const why = (msg.errors || []).join('  /  ');
    const ok = await confirm(
        tr(`${names.length} could not be ${verb}ed`, `${names.length} 件を${verb}できませんでした`),
        `${what.dest}\n\n${why}\n\n`
            + tr('Retry by running robocopy with administrator privileges?\nNo permissions (ACLs) are changed.\n',
                 '管理者の権限で robocopy を実行してやり直しますか？\n権限（ACL）は変更しません。\n')
            + kept
            + tr('\n\nIt runs outside cian, so there is no progress bar.',
                 '\n\ncian の外で実行するため、進捗バーは表示されません。'));
    if (!ok) { say(why, true); return; }

    say(tr('running robocopy with administrator privileges…', '管理者の権限で robocopy を実行しています…'));
    const done = await ask('elevate', { ...what, mode: 'backup' });
    if (done) {
        state.left = done.left;
        state.right = done.right;
        draw('left');
        draw('right');
        say(tr(`${verb} ${done.done} with robocopy`, `robocopy で ${done.done} 件を${verb}しました`));
        return;
    }

    // 2つ目の提案として、管理者の権限で新しいプロセスを起動するかを確認する。robocopy が止まった理由は `ask` が既に表示している。
    if (!await confirm(
        tr('robocopy could not either', 'robocopy でも失敗しました'),
        tr('Retry through an elevated process? Windows will ask for permission.\nThis is the answer when cian is not running as administrator.',
           '昇格してやり直しますか？ Windows が確認を出します。\ncian を管理者として起動していない場合は、昇格が必要です。'))) {
        return;
    }
    say(tr('waiting for the elevated copy…', '管理者権限のコピーを待っています…'));
    const up = await ask('elevate', { ...what, mode: 'elevate' });
    if (!up) return;
    state.left = up.left;
    state.right = up.right;
    draw('left');
    draw('right');
    say(tr(`${verb} ${up.done} as administrator`, `管理者として ${up.done} 件を${verb}しました`));
}

/// エンジンが受け付けた処理を、画面で追い始める。キューで待っている処理には進捗バーを出さない。
/// 進捗バーは、実行中の処理だけに使うためである。
function beginOp(started, kind, verb) {
    if (started.queued) {
        say(tr(`queued. ${started.queued} waiting (:queue lists them)`, `キューに追加しました。${started.queued} 件待ちです（:queue で一覧）`));
        return;
    }
    running = {
        op: started.op, kind, verb,
        total: started.count, done: 0, bytes: 0, bytesTotal: 0, ms: 0, path: '',
    };
    prog.hidden = false;
    prog.stalledAt = performance.now();
    drawProg();
    say(tr(`${verb}… 0 / ${started.count}`, `${verb}中… 0 / ${started.count}`));
}

/// カーソルを指定した行へ移す。ビジュアルの最中は範囲を広げるため、行の移動はすべてこの関数を通す。
function jumpTo(at) {
    const pane = state[state.focus];
    if (!pane || !pane.entries.length) return;
    pane.cursor = Math.max(0, Math.min(pane.entries.length - 1, at));
    draw(state.focus);
    if (visual.on) paintVisual();
    if (preview.on) showPreview();
}

async function clearMarksAndFilter() {
    const which = state.focus;
    if (state[which].filter) {
        const p = await ask('filter', { pane: which, text: '' });
        if (p) state[which] = p.pane ?? p;
    }
    if (state[which].marked > 0) {
        const p = await ask('unmarkall', { pane: which });
        if (p) state[which] = p;
    }
    draw(which);
    say(tr('marks and filter cleared', 'マークとフィルタを解除しました'));
}

function move(delta) {
    const pane = state[state.focus];
    if (!pane || !pane.entries.length) return;
    const last = pane.entries.length - 1;
    pane.cursor = Math.min(last, Math.max(0, pane.cursor + delta));
    draw(state.focus);
    if (visual.on) paintVisual();
    if (preview.on) showPreview();
}

async function enter() {
    const which = state.focus;
    const pane = state[which];
    if (!pane) return;
    const row = pane.entries[pane.cursor];
    if (!row) return;
    // リモートのペインの行は、サーバーのパスを持つ。手元のディレクトリとして開かないため、別の処理に回す。
    if (pane.remote) {
        if (row.parent) { await remoteStep({ up: true }); return; }
        // リモートのファイルは、ダウンロードしてビューアで開く。Ctrl+S で保存すると、サーバーへアップロードし直す。
        if (!row.is_dir) { await lookInside(); return; }
        await remoteStep({});
        return;
    }
    // 書庫の中のファイルで Enter を押下した場合は、ほかのファイルと同じくビューアで開く。
    if (pane.archive && !row.is_dir && !row.parent) {
        await lookInside();
        return;
    }
    // 書庫のファイルで Enter を押下した場合は、フォルダのように中へ入る（端末版と同じ）。名前の一覧を出すのは `:lsar` である。
    if (!row.is_dir && !row.parent && /\.(zip|tar|gz|tgz|7z|rar|jar)$/i.test(row.name)) {
        const r = await ask('enterarchive', { pane: which });
        if (!r) return;
        state[which] = r.pane;
        draw(which);
        say(tr(`inside ${r.archive.split(/[\\/]/).pop()}`, `${r.archive.split(/[\\/]/).pop()} の中`));
        return;
    }
    // ファイルで Enter を押下した場合は、デスクトップに渡さずビューアで開く（端末版と同じ）。デスクトップに渡すのは Ctrl+Enter である。
    if (!row.is_dir && !row.parent) {
        await lookInside();
        return;
    }
    const next = await ask('enter', { pane: which, cursor: pane.cursor });
    if (!next) return;
    state[which] = next;
    draw(which);
    say(next.cwd);
}

async function parent() {
    const which = state.focus;
    const next = await ask('parent', { pane: which });
    if (!next) return;
    state[which] = next;
    draw(which);
    say(next.cwd);
}

/// 1行の文字を入力させる。利用者が取り消した場合は null を返す。確認のシートと同じシートに入力欄を足して使う。
function askFor(head, initial = '', opts = {}) {
    const sheet = el.ask.querySelector('.sheet');
    el.ask.querySelector('.head').textContent = head;
    // `opts.wide` を指定した場合は、シートを広げる。パスのように長い入力が、380px の欄に収まらないためである。
    sheet.classList.toggle('wide', !!opts.wide);
    const body = el.ask.querySelector('.body');
    body.textContent = '';
    const input = document.createElement('input');
    // パスワードは表示せず、初期値も入れない。cian はパスワードを保存せず、接続するまでの間だけ持つ。
    input.type = opts.secret ? 'password' : 'text';
    input.value = opts.secret ? '' : initial;
    input.className = 'field';
    // コマンドに入力の例がある場合は、入力欄の中に薄く表示する。
    if (opts.hint) input.placeholder = opts.hint;
    body.append(input);
    // 入力欄の下に、元のコマンドの名前を小さく表示する。見出しには何が起きるかを書き、利用者がコマンドの名前を知るために名前も残す。
    if (opts.note) {
        const note = document.createElement('div');
        note.className = 'note';
        note.textContent = opts.note;
        body.append(note);
    }
    el.ask.hidden = false;
    input.focus();
    // 名前の変更では、拡張子を除いた部分を選んだ状態にする。変更するのはほとんどが名前の部分のためである。
    const dot = opts.secret ? -1 : initial.lastIndexOf('.');
    if (dot > 0) input.setSelectionRange(0, dot);
    else input.select();

    return new Promise((resolve) => {
        const done = (value) => {
            el.ask.hidden = true;
            body.textContent = '';
            el.ask.removeEventListener('click', onClick);
            document.removeEventListener('keydown', onKey, true);
            resolve(value);
        };
        const onClick = (e) => {
            const a = e.target.dataset && e.target.dataset.answer;
            if (a) done(a === 'yes' ? input.value : null);
        };
        const onKey = (e) => {
            if (e.key === 'Escape') { e.stopPropagation(); done(null); }
            else if (e.key === 'Enter') { e.stopPropagation(); done(input.value); }
            // 呼び出し側が `opts.onStep` を渡した場合は、入力欄を閉じずに ↑↓ で順に移る（端末版の検索と同じ）。
            else if (opts.onStep && (e.key === 'ArrowDown' || e.key === 'ArrowUp')) {
                e.stopPropagation();
                e.preventDefault();
                opts.onStep(input.value, e.key === 'ArrowDown' ? 1 : -1);
            }
            else e.stopPropagation();
        };
        el.ask.addEventListener('click', onClick);
        document.addEventListener('keydown', onKey, true);
    });
}

/// 開いている zip の中の1つのファイルの名前を変える、または削除する。エンジンは zip を作り直して書き換える。
/// zip のみが対象である。tar を作り直すと、tar の名前の zip になるためである。
async function archiveEdit(row, kind) {
    const which = state.focus;
    // 書庫の中の行のパスは `<書庫>/<中のファイル>` のため、書庫の後ろの部分を中のファイルのパスとして取り出す。
    const pane = state[which];
    const member = row.path.startsWith(`${pane.archive}/`)
        ? row.path.slice(pane.archive.length + 1)
        : row.name;
    if (kind === 'delete') {
        if (!await confirm(tr(`Delete ${row.name} from the archive`, `${row.name} をアーカイブから削除`),
            tr('the archive is rebuilt without it', 'アーカイブを作り直します'))) {
            say(tr('stopped', 'やめました'));
            return;
        }
    }
    let to = '';
    if (kind === 'rename') {
        const next = await askFor(tr(`a new name for ${row.name}`, `${row.name} の新しい名前`), row.name);
        if (next === null || next === row.name) { say(tr('stopped', 'やめました')); return; }
        // 中のファイルのフォルダはそのまま残し、最後の名前だけを入力させる。
        const head = member.includes('/') ? member.slice(0, member.lastIndexOf('/') + 1) : '';
        to = head + next;
    }
    say(tr('rebuilding the archive…', 'アーカイブを作り直しています…'));
    const r = await ask('archiveedit', { pane: which, member, to });
    if (!r) return;
    state[which] = r;
    draw(which);
    say(kind === 'delete'
        ? tr(`removed ${row.name} from the archive`, `${row.name} をアーカイブから削除しました`)
        : tr(`renamed to ${to.split('/').pop()}`, `${to.split('/').pop()} に変えました`));
}

/// カーソルの行の名前を変更する。
async function rename() {
    const which = state.focus;
    const pane = state[which];
    const row = pane && pane.entries[pane.cursor];
    // 書庫の中では、`r` で書庫の中のファイルの名前を変更する（端末版と同じ）。
    if (pane && pane.archive && row && !row.parent) { await archiveEdit(row, 'rename'); return; }
    if (!row || row.parent) {
        say(tr('nothing to work on', '対象がありません'));
        return;
    }
    const name = await askFor(tr(`a new name for ${row.name}`, `${row.name} の新しい名前`), row.name);
    if (name === null || name === row.name) {
        say(tr('stopped', 'やめました'));
        return;
    }
    const next = await ask('rename', { pane: which, name });
    if (!next) return;
    state[which] = next;
    draw(which);
    say(`${row.name} → ${name}`);
}

/// 新しいファイル、またはフォルダを作成する。
async function create(dir) {
    const which = state.focus;
    const name = await askFor(dir ? tr('name for the new folder', '新しいディレクトリの名前') : tr('name for the new file', '新しいファイルの名前'));
    if (name === null || !name.trim()) {
        say(tr('stopped', 'やめました'));
        return;
    }
    const next = await ask('create', { pane: which, name, dir });
    if (!next) return;
    state[which] = next;
    draw(which);
    say(tr(`created ${name}`, `${name} を作りました`));
}

/// 直前の操作を1つ取り消す。
async function undo() {
    const r = await ask('undo', {});
    if (!r) return;
    state.left = r.left;
    state.right = r.right;
    draw('left'); draw('right');
    say(r.said);
}

/// ドットで始まるファイルの表示と非表示を切り替える。
async function toggleHidden() {
    const which = state.focus;
    const r = await ask('hidden', { pane: which });
    if (!r) return;
    state[which] = r.pane;
    draw(which);
    if (menu.spec === TOGGLES) drawMenu();
    say(r.showing ? tr('dotfiles shown', '隠しファイルを表示') : tr('dotfiles hidden', '隠しファイルを非表示'));
}

/// 並べ替えの4つのキー・名前・選ぶ文字を返す。名前は端末版の `sort_label()` と同じ語である。
/// 定数にしないのは、`tr()` を描くたびに呼び、表示の言語の切り替えを反映するためである。
function sorts() {
    return [['name', tr("Name", '名前'), 'n'], ['size', tr("Size", 'サイズ'), 's'],
            ['date', tr("Date", '日時'), 'd'], ['ext', tr('Extension', '拡張子'), 'e']];
}
async function applySort(key, reverse) {
    const which = state.focus;
    const r = await ask('sort', { pane: which, key, ...(reverse === undefined ? {} : { reverse }) });
    if (!r) return;
    state[which] = r.pane;
    draw(which);
    // `r.by` はエンジンの名前（`date`）のため、表示には並べ替えの名前を使う（端末版と同じ「並び: 日時 ▲」）。
    const word = (sorts().find(([k]) => k === key) || [, r.by])[1];
    say(tr(`sort: ${word} ${r.reverse ? '▼' : '▲'}`, `並び: ${word} ${r.reverse ? '▼' : '▲'}`));
}

/// 下端の入力行の状態と、入力の種類（`/` の絞り込み・`//` の探索・`:` のコマンド）である。
/// 入力行の色で区別する（探す2つは緑、実行する `:` は紫。端末版と同じ）。
const filter = { on: false, mode: null, resolve: null };

const PROMPT_SIGN = { filter: '/', find: '//', cmd: ':' };

function openPrompt(mode, seed = '', note = '') {
    filter.on = true;
    filter.mode = mode;
    el.fbar.dataset.mode = mode === 'cmd' ? 'cmd' : 'search';
    el.fSign.textContent = PROMPT_SIGN[mode];
    el.fbar.hidden = false;
    el.fInput.value = seed;
    el.fCount.textContent = note;
    el.fInput.focus();
    el.fInput.select();
    // 入力行を開いたら、モードの色を表示するために状態行とキーの案内を描き直す。
    drawStatus();
    drawHints();
}

function closePrompt() {
    filter.on = false;
    filter.mode = null;
    el.fbar.hidden = true;
    el.fInput.blur();
    drawStatus();
    drawHints();
}

function startFilter() {
    // 絞り込みの入力欄に、今のペインの絞り込みを初期値として入れる（端末版と同じ）。開き直したときに消えないためである。
    openPrompt('filter', state[state.focus]?.filter ?? '');
}

function endFilter(keep) {
    closePrompt();
    if (!keep) applyFilter('');
}

async function applyFilter(text) {
    const which = state.focus;
    const next = await ask('filter', { pane: which, text });
    if (!next) return;
    state[which] = next;
    draw(which);
    const n = next.entries.length;
    el.fCount.textContent = tr(`${n} items`, `${n} 件`);
    say(text ? tr(`narrowed: ${text}. ${n}`, `絞り込み: ${text}。${n} 件`) : tr(`${n} items`, `${n} 件`));
}

/// ファイルの探索。`//` で開き、入力で絞り込み、Enter で移動する。順位付けはエンジンのあいまい検索が行う。
const finder = { open: false, rows: [], at: 0, walking: false };

async function openFinder() {
    const which = state.focus;
    finder.open = true;
    finder.rows = [];
    finder.at = 0;
    finder.walking = true;
    el.find.hidden = false;
    el.findFoot.textContent = tr('looking…', '探しています…');
    el.findHits.replaceChildren();
    // 入力は下端の入力行で受け、見つかったものは上のシートに表示する。
    openPrompt('find');
    // 探索が何も見つける前に `find` を送る。入力はすぐに受け付け、見つかったものは後から加わる。
    await ask('find', { pane: which });
    rankNow();
}

function closeFinder() {
    finder.open = false;
    el.find.hidden = true;
    if (filter.mode === 'find') closePrompt();
}

async function rankNow() {
    if (!finder.open) return;
    const r = await ask('rank', { query: el.fInput.value, limit: 200 });
    if (!r || !finder.open) return;
    finder.rows = r.rows;
    finder.at = Math.min(finder.at, Math.max(0, r.rows.length - 1));
    drawHits(r.of);
}

function drawHits(of) {
    const frag = document.createDocumentFragment();
    finder.rows.forEach((row, i) => {
        const div = document.createElement('div');
        div.className = 'hit' + (row.is_dir ? ' d' : '') + (i === finder.at ? ' on' : '');
        const p = document.createElement('span');
        p.className = 'p';
        p.textContent = row.rel;
        div.append(p);
        div.addEventListener('mousedown', () => { finder.at = i; goToHit(); });
        frag.append(div);
    });
    el.findHits.replaceChildren(frag);
    const on = el.findHits.children[finder.at];
    if (on) on.scrollIntoView({ block: 'nearest' });
    el.findFoot.textContent = finder.walking
        ? tr(`${finder.rows.length} / ${of} (still looking)`, `${finder.rows.length} / ${of} 件（まだ探しています）`)
        : tr(`${finder.rows.length} / ${of}`, `${finder.rows.length} / ${of} 件`);
}

async function goToHit() {
    const row = finder.rows[finder.at];
    if (!row) return;
    const which = state.focus;
    closeFinder();
    const next = await ask('reveal', { pane: which, path: row.path });
    if (!next) return;
    state[which] = next;
    draw(which);
    say(row.rel);
}
