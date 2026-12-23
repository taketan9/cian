'use strict';
// ペインのマウス操作と、デスクトップからのファイルの受け取りを処理する。

// デスクトップからドロップしたファイルを、ドロップ先のペインのフォルダへ移動する。
// ドロップは誤って起きやすい操作のため、移動の前に名前を並べて確認を出す。
for (const which of ['left', 'right']) {
    const pane = el[which];
    // ペインのどこを押下しても、キー入力を押下したペインへ移す。行ごとではなくペインに一度だけ登録し、空のペインとパスの行も対象にする。
    pane.addEventListener('mousedown', async (e) => {
        setShellFocus(false);
        state.focus = which;
        draw('left');
        draw('right');
        // 一覧の下の空いたところを押下すると、マークをすべて外す（端末版と同じ）。
        // `state[which]` はエンジンの返事が届く前と閉じる途中で null になるため、先に確かめる。
        if (e.target.classList.contains('rows') && state[which] && state[which].marked > 0) {
            const next = await ask('unmarkall', { pane: which });
            if (next) { state[which] = next; draw(which); say(tr('marks cleared', 'マークを解除しました')); }
        }
    });
    // ペインの背景・パスの行・空の一覧を右クリックしても、メニューを開く。
    // 端末版はペインのどこを右クリックしてもメニューを開くためである。
    pane.addEventListener('contextmenu', (e) => {
        e.preventDefault();
        setShellFocus(false);
        state.focus = which;
        draw('left');
        draw('right');
        openMenu(CONTEXT);
    });
    // ホイールを回したペインへキー入力も移す。キー入力とスクロールが別のペインに向くと、利用者が今どのペインにいるか分からなくなるためである。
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
        if (!paths.length) { say(tr('the dropped items have no path I can read', 'ドロップされた項目の場所が分かりません'), true); return; }
        const dest = state[which];
        if (!dest) return;
        // リモートのペインでは、ドロップしたファイルをアップロードする。`pane.cwd` へ移動すると、画面に見えない手元のディレクトリへ移るためである。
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
