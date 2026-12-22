'use strict';
// ペインのマウス操作と、デスクトップからのファイルの受け取りを持つ。

// Dropping files in from the desktop.
//
// The one thing a window can do that a terminal can only imitate. It **moves**
// them, which is what the terminal build's drop does and what dragging between
// two folders means everywhere else — and it asks first, by name, because a
// drop is the easiest gesture in the whole program to make by accident.
for (const which of ['left', 'right']) {
    const pane = el[which];
    // Clicking a pane puts the keys in it — anywhere in it, and whether or
    // not there is a row under the pointer.
    //
    // The row handlers moved the *cursor* and the current pane, which is not
    // the same question: with the shell focused, clicking a listing left the
    // keyboard in the shell, so neither surface looked right. Registered on
    // the pane once rather than on every row every repaint, so an empty pane
    // and the path line take focus too.
    pane.addEventListener('mousedown', async (e) => {
        setShellFocus(false);
        state.focus = which;
        draw('left');
        draw('right');
        // The empty ground below the listing clears the marks (grid.rs:372).
        // A pane full of marks and no obvious way to drop them is a pane you
        // reach for Esc in and hope.
        // `state[which]` can be null — a pane the engine has not answered for
        // yet, and every teardown path. The handler is async and threw into a
        // promise nobody was holding, which is the quietest way for a click
        // to go wrong.
        if (e.target.classList.contains('rows') && state[which] && state[which].marked > 0) {
            const next = await ask('unmarkall', { pane: which });
            if (next) { state[which] = next; draw(which); say(tr('marks cleared', 'マークを解除しました')); }
        }
    });
    // The menu on the pane's own background, its path line, an empty listing —
    // cian-tui opens it for a right-click anywhere in the pane (mouse.rs), and
    // this had it only on a row with something under the pointer.
    pane.addEventListener('contextmenu', (e) => {
        e.preventDefault();
        setShellFocus(false);
        state.focus = which;
        draw('left');
        draw('right');
        openMenu(CONTEXT);
    });
    // The wheel takes the pane too. Two panes side by side and a wheel that
    // scrolls whichever one the pointer is over, while the keys stay in the
    // other, is two different answers to "where am I".
    pane.addEventListener('wheel', () => {
        if (state.focus === which && !(term.on && term.focused)) return;
        setShellFocus(false);
        state.focus = which;
        draw('left');
        draw('right');
    }, { passive: true });
    pane.addEventListener('dragover', (e) => {
        e.preventDefault();
        e.dataTransfer.dropEffect = 'move';
        pane.classList.add('dropping');
    });
    pane.addEventListener('dragleave', () => pane.classList.remove('dropping'));
    pane.addEventListener('drop', async (e) => {
        e.preventDefault();
        pane.classList.remove('dropping');
        const paths = [...e.dataTransfer.files]
            .map((f) => window.cian.pathOf(f))
            .filter(Boolean);
        if (!paths.length) { say(tr('the dropped items have no path I can read', '落とされたものの場所が分かりません'), true); return; }
        const dest = state[which];
        if (!dest) return;
        // A drop lands in `pane.cwd`, and on a remote pane that is still the
        // *local* directory from before the connection — the files would move
        // somewhere real and invisible, which is the worst combination.
        const names = paths.map((p) => p.split(/[\\/]/).pop());
        if (dest.remote) {
            if (!await confirm(tr(`Upload ${paths.length} to ${dest.remote}`, `${paths.length} 件を ${dest.remote} へアップロードします`), names.join('\n'))) {
                say(tr('stopped', 'やめました'));
                return;
            }
            const up = await ask('uploadpaths', { pane: which, paths });
            if (!up) return;
            state[which] = up;
            draw(which);
            if (up.errors.length) say(up.errors.join('  /  '), true);
            else say(tr(`uploaded ${up.ok}`, `${up.ok} 件をアップロードしました`));
            return;
        }
        if (!await confirm(tr(`Move ${paths.length} to ${dest.cwd}`, `${paths.length} 件を ${dest.cwd} へ移動します`), names.join('\n'))) {
            say(tr('stopped', 'やめました'));
            return;
        }
        const r = await ask('drop', { pane: which, paths });
        if (!r) return;
        beginOp(r, 'move', tr('move', '移動'));
    });
}
