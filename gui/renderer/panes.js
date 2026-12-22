'use strict';
// ペインの切り替え・パスの移動・コピーと貼り付け・読み直しと、入力欄と進捗バーのキーを持つ。

function focusPane(which) {
    state.focus = which;
    draw('left');
    draw('right');
}

async function invert() {
    const which = state.focus;
    const pane = await ask('invert', { pane: which });
    if (!pane) return;
    state[which] = pane;
    draw(which);
    say(pane.marked ? tr(`${pane.marked} marked`, `${pane.marked} 件をマーク`) : tr('nothing marked', 'マークなし'));
}

/// `o` brings this pane to the other one; `O` sends the other one here.
///
/// The pair is easy to get backwards, so the message names the direction
/// rather than saying "done" — the same reason `u` names what it undid.
async function syncPane(pullToHere) {
    const here = state.focus;
    const there = here === 'left' ? 'right' : 'left';
    const [to, from] = pullToHere ? [here, there] : [there, here];
    const path = state[from].cwd;
    // Said and stopped, as cian-tui says and stops (`sync_active_from_other`).
    // A move to where you already are is not a move: it used to re-list, and
    // the engine's `list` then rebuilt the pane, so `o` on two panes already
    // together threw that pane's history away and put its own directory at
    // the top of what was left.
    if (state[to].cwd === path) {
        say(tr('panes already in the same directory', '両ペインは既に同じディレクトリです'));
        return;
    }
    const pane = await ask('list', { pane: to, path });
    if (!pane) return;
    state[to] = pane;
    draw(to);
    say(tr(`${to === 'left' ? 'left' : 'right'} to ${path}`, `${to === 'left' ? '左' : '右'}を ${path} へ`));
}

async function goToPath(given) {
    const path = given || await askFor(tr('where to', '移動先'), state[state.focus].cwd, {
        wide: true,
        hint: tr('a path. ~ and environment variables are expanded', 'パス。~ や環境変数も展開します'),
    });
    if (!path) return;
    const which = state.focus;
    const pane = await ask('list', { pane: which, path });
    if (!pane) return;
    state[which] = pane;
    draw(which);
    say(pane.cwd);
}

/// `p` puts the paths on the clipboard — the marked ones, or the one under
/// the cursor. The text, not the files: copying the files is Ctrl+C, and
/// conflating the two is how you paste a path into a folder.
async function copyPaths() {
    const pane = state[state.focus];
    const marked = pane.entries.filter((x) => x.marked);
    const rows = marked.length ? marked : [pane.entries[pane.cursor]].filter(Boolean);
    if (!rows.length) return;
    const text = rows.map((x) => x.path).join('\n');
    await navigator.clipboard.writeText(text);
    say(tr(`${rows.length} paths copied`, `${rows.length} 件のパスをコピー`));
}

/// F5 goes back to the disk. `refresh()` above asks the engine what it
/// already holds, which is right at startup and wrong here — the point of
/// the key is that something changed underneath us.
/// Hold the selection for a later paste.
///
/// The pair to `c`/`m`, which go straight to the other pane. This one is for
/// when the destination is not on screen yet: hold here, walk there, paste.
/// The Windows letters, because that is what the hands do.
async function hold(op) {
    const r = await ask('clip', { pane: state.focus, op });
    if (!r) return;
    say(tr(`${r.held} ${r.op === 'cut' ? 'cut' : 'copied'}`, `${r.held} 件を${r.op === 'cut' ? '切り取り' : 'コピー'}`));
}

async function paste() {
    const r = await ask('paste', { pane: state.focus });
    if (!r) return;
    // The engine decides whether this is a copy or a move — it is holding the
    // register — so the verb comes back with the job rather than being
    // guessed here from which key was pressed.
    const verb = r.kind === 'move' ? tr('move', '移動') : tr('copy', 'コピー');
    beginOp(r, r.kind, verb);
}

async function reread() {
    for (const which of ['left', 'right']) {
        const pane = await ask('list', { pane: which, path: state[which].cwd });
        if (!pane) return;
        state[which] = pane;
        draw(which);
    }
    say(tr('reloaded', '読み直しました'));
}

/// The filter's keys, while it is up.
document.addEventListener('keydown', (e) => {
    if (!filter.on) return;
    // **Immediate**, not `stopPropagation`. The two are not the same thing:
    // `stopPropagation` stops the event reaching further *nodes*, and every
    // one of these handlers is on `document`, so the listing's keys ran on
    // the same keystroke regardless. It did not show while a prompt only ever
    // closed itself — but a `:` command that opens a list (`:ssh`, `:recent`)
    // opens it *during* this handler, and the listing's Enter then picked the
    // first row of the list that had just appeared. You typed the command,
    // were shown nothing, and landed on whichever row happened to be first.
    // (Found on `:notes`, back when amber mode was in this window.)
    // While a prompt is up it owns the keyboard; this is that sentence.
    e.stopImmediatePropagation();
    const k = e.key;
    const mode = filter.mode;
    if (k === 'Escape') {
        if (mode === 'filter') { endFilter(false); say(tr('filter cleared', '絞り込みを解除')); }
        else if (mode === 'find') { closeFinder(); say(tr('stopped', 'やめました')); }
        else { closePrompt(); say(tr('stopped', 'やめました')); }
    }
    else if (k === 'Enter') {
        if (mode === 'filter') endFilter(true);
        else if (mode === 'find') goToHit();
        else { const line = el.fInput.value; closePrompt(); runTypedCommand(line); }
    }
    else if (k === '/' && mode === 'filter' && el.fInput.value === '') {
        // Two slashes: this listing was not it, so look underneath.
        endFilter(true);
        openFinder();
    }
    // The cursor still walks while the box is open — the terminal build's
    // filter mode does the same, and it is what makes "type three letters,
    // arrow down, Enter" one motion. In the finder the arrows walk the hits.
    else if (k === 'ArrowDown' || (mod(e) && k === 'n')) {
        if (mode === 'find') { finder.at = Math.min(finder.rows.length - 1, finder.at + 1); drawHits(finder.rows.length); }
        else if (mode === 'filter') move(1);
        else if (mode === 'cmd') walkCmdHistory(1);
        else return;
    }
    else if (k === 'ArrowUp' || (mod(e) && k === 'p')) {
        if (mode === 'find') { finder.at = Math.max(0, finder.at - 1); drawHits(finder.rows.length); }
        else if (mode === 'filter') move(-1);
        else if (mode === 'cmd') walkCmdHistory(-1);
        else return;
    }
    // Tab は `:` の行だけである。絞り込みと検索の欄では、Tab は今までどおり外へ出る。
    else if (k === 'Tab' && mode === 'cmd') completeCmdLine();
    else return;
    e.preventDefault();
}, true);

document.addEventListener('input', (e) => {
    if (!filter.on || e.target !== el.fInput) return;
    if (filter.mode === 'filter') applyFilter(el.fInput.value);
    else if (filter.mode === 'find') rankNow();
});

// The finder's keys are the prompt row's now — it types there like the other
// two, so a second handler for the same keystrokes would be a second answer.

// Each keystroke re-ranks. Not debounced: the answer comes from a pipe, and
// waiting on a timer to save a round trip that costs nothing would only make
// the picker feel slower than it is.


/// While the bar is up it owns the keyboard — two keys, the terminal build's
/// (keys.rs, the progress popup): Esc stops the work, `b` stops only the
/// screen. Registered before the listing's handler so neither reaches it.
document.addEventListener('keydown', (e) => {
    if (!running || prog.hidden) return;
    if (e.key === 'Escape') {
        e.stopPropagation();
        e.preventDefault();
        window.cian.call('cancel', { op: running.op });
        say(tr('stopping…', '中止しています…'));
        return;
    }
    if (e.key === 'b' || e.key === 'Enter') {
        e.stopPropagation();
        e.preventDefault();
        hideProg();
        say(tr('running in the background. :queue manages it', 'バックグラウンドで実行中。:queue で管理'));
        return;
    }
    // Everything else is swallowed rather than passed on. A `d` typed at a
    // bar is a `d` meant for the listing behind it, and that one deletes.
    e.stopPropagation();
    e.preventDefault();
}, true);
