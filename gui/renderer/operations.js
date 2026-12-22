'use strict';
// ファイルの操作（コピー・移動・削除など）と、入力欄・絞り込み・ファインダーを持つ。

/// Copy, move or delete whatever is marked — or the row under the cursor when
/// nothing is. The destination is the other pane, which is the whole idea of
/// two panes side by side.
async function operate(kind) {
    const which = state.focus;
    const pane = state[which];
    if (!pane) return;
    // And `d` deletes it, for the same reason.
    if (pane.archive && kind === 'delete') {
        const row = pane.entries[pane.cursor];
        if (row && !row.parent) { await archiveEdit(row, 'delete'); return; }
    }

    // What is about to happen, named, before anything happens. The count comes
    // from the same rule the engine will use, so the sheet cannot promise one
    // thing and the engine do another.
    const chosen = pane.entries.filter((r) => !r.parent && r.marked);
    const here = pane.entries[pane.cursor];
    const rows = chosen.length ? chosen : (here && !here.parent ? [here] : []);
    if (!rows.length) {
        say(tr('nothing to work on', '対象がありません'));
        return;
    }
    const dest = state[which === 'left' ? 'right' : 'left'];
    const verb = { copy: tr('copy', 'コピー'), move: tr('move', '移動'), delete: tr('delete', '削除') }[kind];
    // **The other pane may be standing inside a zip.** An archive view is
    // synthetic and the pane still remembers the directory it walked in from,
    // so an ordinary copy landed the files *beside* the archive and said
    // "copied" — right message, wrong place, nothing on screen to tell you.
    // cian-tui has asked "add to the zip?" since it could read one
    // (actions.rs:92). The engine refuses the plain copy as well; this is the
    // half that can name the archive in the question.
    if (kind !== 'delete' && dest.archive) {
        const zip = dest.archive.split(/[\\/]/).pop();
        if (kind === 'move') {
            say(tr('zip takes copies only. move is not supported', 'zip へはコピー（追加）だけです。移動はできません'), true);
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
        return;
    }
    // **A remote pane's `cwd` is where it was before it connected.** Naming
    // it here told you the copy was going to a local folder while the engine
    // sent it to a server — the sheet and the machine describing two different
    // operations, and the sheet is the one you read.
    const where = dest.remote
        ? `${dest.remote}:${dest.remote_path ?? ''}`
        : dest.archive ? dest.archive : dest.cwd;
    const head = kind === 'delete'
        ? tr(`${rows.length} to the trash`, `${rows.length} 件をゴミ箱へ`)
        : tr(`${verb} ${rows.length}: → ${where}`, `${rows.length} 件を${verb}: → ${where}`);
    // Every name, not a summary. "12 件" tells you nothing about whether the
    // twelve are the ones you meant.
    //
    // **And for a folder going to a server, what is inside it.** `proj/` is
    // one row and can be four thousand files over somebody else's network;
    // the sheet said "1 件" and the question could not be answered from what
    // it showed. The count comes from the planner the transfer itself runs
    // on, so the sheet cannot promise a number the job then disagrees with.
    // Local sources only — walking a remote tree to answer a dialog costs a
    // round trip per directory, and the answer would arrive after you had
    // decided.
    // **What the two answers are about.** "Yes" skips the same names and `a`
    // overwrites them, and the sheet used to list the sources and the
    // destination and nothing else — so the choice between those two was made
    // without knowing whether there were any same names, let alone which.
    // Answered from the destination pane's own listing: it is the directory
    // being copied into and it is already on screen, so this costs no round
    // trip and cannot disagree with what the eye can see. Same rule as the
    // terminal build (`cian_core::ops::clashes`).
    const already = kind === 'delete'
        ? new Set()
        : new Set((dest.entries || []).filter((e) => !e.parent).map((e) => e.name));
    const clash = rows.filter((r) => already.has(r.name));
    // Marked rows first: a collision at position twenty is exactly the one the
    // sheet most needs to show.
    const ordered = [...clash, ...rows.filter((r) => !already.has(r.name))];
    const mark = (r) => (already.has(r.name) ? '↑ ' : '   ');
    let body = ordered.map((r) => mark(r) + r.name).join('\n');
    if (dest.remote && !pane.remote && rows.some((r) => r.is_dir)) {
        const plan = await ask('transferplan', { paths: rows.map((r) => r.path) });
        if (plan) {
            // Ordered and marked like the plain list — the plan answers "how
            // big", not "what is already over there", and both questions are
            // being asked at once.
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
    // Above the list, so it is read before the names it is about.
    if (clash.length) {
        body = tr(`${clash.length} of them are already there (marked ↑)`,
                  `うち ${clash.length} 件は既に向こうにあります（↑ 印）`) + '\n\n' + body;
    }
    // The terminal build's three answers. The plain yes *skips* what already
    // exists — it used to overwrite, silently, which is the one outcome a
    // confirmation exists to prevent. `a` overwrites on purpose; `r` renames
    // a single item on the way over.
    const answer = kind === 'delete'
        ? await confirm(head, body, { yes: tr('to the trash', 'ゴミ箱へ'), extras: [{ key: 'a', label: tr('delete for good', '完全削除') }] })
        : await confirm(head, body, {
            yes: tr(`${verb} (skipping same names)`, `${verb}（同名はスキップ）`),
            extras: [
                { key: 'a', label: tr('overwrite', '上書き') },
                ...(rows.length === 1 ? [{ key: 'r', label: tr('rename', '名前を変えて') }] : []),
            ],
        });
    if (!answer) {
        say(tr('stopped', 'やめました'));
        return;
    }
    if (answer === 'r') {
        // A single-item move/copy can be renamed on the way, seeded with the
        // name it arrived with.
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
    // A move between two directories on the *same* server is a rename: the
    // engine does it there and back in one call, so there is no job to watch.
    if (started.renamed !== undefined) {
        await reread();
        say(tr(`moved ${started.renamed} on the server`, `サーバ上で ${started.renamed} 件を移しました`));
        return;
    }
    // A transfer reports through the same events as a local copy, so the bar
    // works unchanged — but the word on it should say which way it went.
    if (started.remote) {
        beginOp(started, kind, dest.remote
            ? tr('upload', 'アップロード')
            : tr('download', 'ダウンロード'));
        return;
    }
    beginOp(started, kind, verb);
}

/// Offer to try a refused transfer again.
///
/// **One question, one Yes** — and it names the tool, because `robocopy` is a
/// word anybody who has met this problem already knows, and a dialog that says
/// which program it is about to run is one you can decide about.
///
/// The order is the point. `robocopy /B` first: it spends the administrator
/// privileges cian already holds to read and write past the ACL, changing
/// nothing, which is what a share whose ACL does not name you actually calls
/// for. Elevation is offered only *after* that has been refused too — the one
/// thing it fixes is cian not running as administrator at all, and robocopy
/// will have just said so.
///
/// This used to offer both at once on two letters. The useful one was `b`,
/// which is a key only somebody who already understood the problem would ever
/// press — the opposite of what a dialog raised by a failure is for.
async function offerRetry(msg, verb) {
    const what = msg.elevate;
    const names = (what.paths || []).map((p) => p.split(/[\\/]/).pop());
    const kept = what.conflict === 'overwrite'
        ? tr('Same names already there are overwritten.', '既にある同名は上書きします。')
        : tr('Same names already there are skipped.', '既にある同名はスキップします。');

    // First offer: robocopy in backup mode.
    const why = (msg.errors || []).join('  /  ');
    const ok = await confirm(
        tr(`${names.length} could not be ${verb}ed`, `${names.length} 件を${verb}できませんでした`),
        `${what.dest}\n\n${why}\n\n`
            + tr('Retry by running robocopy with administrator privileges?\nNo permissions (ACLs) are changed.\n',
                 '管理者の権限で robocopy を実行してやり直しますか？\n権限（ACL）は変更しません。\n')
            + kept
            + tr('\n\nIt runs outside cian, so there is no progress bar.',
                 '\n\ncian の外で動くので進捗バーは出ません。'));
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

    // Second offer, and only because the first was tried: a new elevated
    // process. `ask` has already said why robocopy stopped.
    if (!await confirm(
        tr('robocopy could not either', 'robocopy でも通りませんでした'),
        tr('Retry through an elevated process? Windows will ask for permission.\nThis is the answer when cian is not running as administrator.',
           '昇格してやり直しますか？ Windows が確認を出します。\ncian を管理者として起動していないときは、こちらです。'))) {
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

/// Take up an operation the engine has just accepted — running now, or in
/// line behind one that is. A queued job gets no bar: there is nothing to
/// show yet, and the one on screen belongs to the job actually working.
function beginOp(started, kind, verb) {
    if (started.queued) {
        say(tr(`queued. ${started.queued} waiting (:queue lists them)`, `キューに追加。${started.queued} 件待ち（:queue で一覧）`));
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

/// Land the cursor on a row. Every jump goes through here so that a jump
/// made mid-visual extends the selection — `G` in visual means "to the end",
/// and a `G` that moved the cursor without re-painting silently didn't.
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
    // Over the network the rows' paths are the server's, not this disk's —
    // opening one locally would look for a directory that is not here.
    if (pane.remote) {
        if (row.parent) { await remoteStep({ up: true }); return; }
        // A file opens — downloaded and read, Ctrl+S uploads it back. Enter
        // means "read it" on a server the same as it does on this disk.
        if (!row.is_dir) { await lookInside(); return; }
        await remoteStep({});
        return;
    }
    // Inside an archive, Enter on a file reads it — the same thing Enter
    // means on a file everywhere else. It used to fall through to the engine,
    // which refused with "まだ開けません" long after F3 could open it: the
    // message had outlived the limitation it described.
    if (pane.archive && !row.is_dir && !row.parent) {
        await lookInside();
        return;
    }
    // An archive is a directory you can walk into, which is what the terminal
    // build does with Enter — reading a zip as a list of names is `:lsar`, and
    // it is a different question.
    if (!row.is_dir && !row.parent && /\.(zip|tar|gz|tgz|7z|rar|jar)$/i.test(row.name)) {
        const r = await ask('enterarchive', { pane: which });
        if (!r) return;
        state[which] = r.pane;
        draw(which);
        say(tr(`inside ${r.archive.split(/[\\/]/).pop()}`, `${r.archive.split(/[\\/]/).pop()} の中`));
        return;
    }
    // A file is read here rather than handed to the desktop — the same
    // division the terminal build makes. Ctrl+Enter is the other one.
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

/// Ask for a line of text. Resolves to null when the answer is no answer.
///
/// The same sheet as the confirm, with a field in it: one dialog to know
/// rather than two, and the keys mean the same thing in both.
function askFor(head, initial = '', opts = {}) {
    const sheet = el.ask.querySelector('.sheet');
    el.ask.querySelector('.head').textContent = head;
    // **Wide when the answer is long.** The sheet was 380px whatever it was
    // asking for, and a path does not fit in 380px — you typed into a box that
    // showed you the last thirty characters of what you had written. A new
    // name fits either way, so the cost of the wider box is nothing.
    sheet.classList.toggle('wide', !!opts.wide);
    const body = el.ask.querySelector('.body');
    body.textContent = '';
    const input = document.createElement('input');
    // A password is never shown, and never pre-filled. cian has nowhere to
    // keep one that would be better than not keeping one, so it is asked for
    // each time and held only until the connection is made.
    input.type = opts.secret ? 'password' : 'text';
    input.value = opts.secret ? '' : initial;
    input.className = 'field';
    // A prompt inside the field, when the command it takes has one — `:` is
    // information about what you type, not about what the box is.
    if (opts.hint) input.placeholder = opts.hint;
    body.append(input);
    // The command this came from, small and under the field. It used to *be*
    // the title — a box headed `:grep` says which command you are in and not
    // one word about what it will do. The sentence goes on top now and the
    // name stays here, because the name is still worth learning.
    if (opts.note) {
        const note = document.createElement('div');
        note.className = 'note';
        note.textContent = opts.note;
        body.append(note);
    }
    el.ask.hidden = false;
    input.focus();
    // The stem, not the suffix: renaming is nearly always about the name and
    // almost never about the `.txt`.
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
            // ↑↓ **without closing the box**, when the caller has somewhere to
            // step. cian-tui's search popup does this (keys.rs:713): several
            // files share a substring, and walking them should not mean
            // closing the search and typing it again.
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

/// Rename or delete one member of the open zip.
///
/// Rebuilt rather than patched, on the engine's side: a zip is a container
/// with an index, and rewriting one entry in place is how archives get
/// corrupted. Only zip — a tar would be rebuilt as a zip wearing a tar's
/// name, which is worse than refusing.
async function archiveEdit(row, kind) {
    const which = state.focus;
    // A row inside an archive carries `<archive>/<member>` as its path, so the
    // member is what follows the archive itself — the name alone would be
    // wrong for anything in a folder inside the zip.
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
        // The member keeps the folder it is in; only the last part is asked for.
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

/// Rename what the cursor is on.
async function rename() {
    const which = state.focus;
    const pane = state[which];
    const row = pane && pane.entries[pane.cursor];
    // Inside an archive, `r` renames the *member* — cian-tui's own key there
    // (arcview.rs). Browsing a zip should feel like browsing a folder, not
    // like looking at one through glass.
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

/// A new file, or a new directory.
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

/// One step back, whatever it was.
async function undo() {
    const r = await ask('undo', {});
    if (!r) return;
    state.left = r.left;
    state.right = r.right;
    draw('left'); draw('right');
    say(r.said);
}

/// Show or hide the dotfiles.
async function toggleHidden() {
    const which = state.focus;
    const r = await ask('hidden', { pane: which });
    if (!r) return;
    state[which] = r.pane;
    draw(which);
    if (menu.spec === TOGGLES) drawMenu();
    say(r.showing ? tr('dotfiles shown', '隠しファイルを表示') : tr('dotfiles hidden', '隠しファイルを非表示'));
}

/// `,` shows the four keys and lets you choose — it does not walk them.
///
/// It had walked them, which is a different thing: the terminal build opens a
/// picker on whichever key is in force, with n/s/d/e as direct picks, and
/// choosing the key already in force flips the direction. Walking meant `,`
/// took two presses to leave `name`, because the first one only reversed it.
// The words are cian-tui's `sort_label()` — the same four the column headings
// use, in both builds. This list said 日付 while the heading above it said 日時.
/// The four sort keys, their names, and the letter each answers to.
///
/// **A function, not a constant.** `tr()` returns a string, so a `const`
/// holding one holds whichever language was on when the file loaded — and
/// nothing short of a reload ever changes it again. Switching to English left
/// 名前 / サイズ / 日時 in the sort menu, notepad in the toggles and
/// クラシック / アイコン in the view row: six frozen words in a window that
/// was otherwise entirely translated. Everything made of words has to be
/// *asked* for at the moment it is drawn.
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
    // `r.by` is the engine's wire name (`date`), not a label: cian-tui says
    // 並び: 日時 ▲ and so does this.
    const word = (sorts().find(([k]) => k === key) || [, r.by])[1];
    say(tr(`sort: ${word} ${r.reverse ? '▼' : '▲'}`, `並び: ${word} ${r.reverse ? '▼' : '▲'}`));
}

/// `/` narrows what is here. A second `/`, with nothing typed yet, looks
/// underneath instead — one slash for this listing, two for the tree. The
/// terminal build settled on that and it reads itself.
/// The prompt row at the foot, and which of the three things is typing into it.
///
/// `/` narrows the listing, `//` searches the tree below it, `:` takes a
/// command — three different questions, one place to type them, which is
/// where cian-tui puts all three (its prompt line, above the hints). The
/// command line used to raise a modal sheet in the middle of the window and
/// the finder a full-screen scrim over the very listing it was searching.
///
/// The colour says which: green for the two that search, purple for the one
/// that runs — cian-tui's own, because they take the same letters and the
/// only thing telling them apart is the frame.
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
    // The badge and the frame both come from `drawStatus`, and neither was
    // called when a prompt opened — so the mode's colour only arrived on the
    // next thing that happened to `say()` something, and often never.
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
    // Seeded with what is already narrowing this pane, as the terminal build
    // seeds its box — reopening the filter to adjust it should not clear it.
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

/// The file finder: `//` opens it, typing narrows it, Enter goes there.
///
/// Ranking is the engine's — one fuzzy matcher rather than two that would
/// drift — and the round trip costs less than the ranking, because the engine
/// is a pipe away and not a network away.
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
    // Typed at the foot like everything else; the sheet above holds the hits.
    openPrompt('find');
    // Asked for before the walk has found anything, on purpose: the picker is
    // usable from the first keystroke and the tree arrives underneath it.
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
