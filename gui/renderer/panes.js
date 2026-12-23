'use strict';
// ペインの切り替え・パスの移動・コピーと貼り付け・読み直しと、入力欄と進捗バーのキーを処理する。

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

/// `o` は現在のペインを反対ペインの場所へ移動し、`O` は反対ペインを現在のペインの場所へ移動する。
/// 向きを取り違えやすいため、メッセージには「完了」ではなく移動したペインと場所を表示する。
async function syncPane(pullToHere) {
    const here = state.focus;
    const there = here === 'left' ? 'right' : 'left';
    const [to, from] = pullToHere ? [here, there] : [there, here];
    const path = state[from].cwd;
    // 移動先が既に同じ場所の場合は、端末版（`sync_active_from_other`）と同じくメッセージを表示して止める。
    // 一覧を作り直すと、エンジンの `list` がペインを作り直し、移動の履歴が消えるためである。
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

/// `p` で、マークしたファイルか、カーソルの位置のファイルのパスを文字としてクリップボードへ送る。
/// ファイルそのもののコピーは Ctrl+C で行う。2つを混ぜると、フォルダにパスの文字を貼り付けてしまうためである。
async function copyPaths() {
    const pane = state[state.focus];
    const marked = pane.entries.filter((x) => x.marked);
    const rows = marked.length ? marked : [pane.entries[pane.cursor]].filter(Boolean);
    if (!rows.length) return;
    const text = rows.map((x) => x.path).join('\n');
    await navigator.clipboard.writeText(text);
    say(tr(`${rows.length} paths copied`, `${rows.length} 件のパスをコピー`));
}

/// 選択したファイルを、後で貼り付けるために記録する。反対ペインへ直接送る `c`・`m` と違い、移動先がまだ画面に無い場合に使う。
/// キーは Windows と同じ文字にする。利用者の手が Windows のキーに慣れているためである。
async function hold(op) {
    const r = await ask('clip', { pane: state.focus, op });
    if (!r) return;
    say(tr(`${r.held} ${r.op === 'cut' ? 'cut' : 'copied'}`, `${r.held} 件を${r.op === 'cut' ? '切り取り' : 'コピー'}`));
}

async function paste() {
    const r = await ask('paste', { pane: state.focus });
    if (!r) return;
    // コピーか移動かは、記録を持つエンジンが決める。押下したキーから推測せず、エンジンが返す種類で表示する。
    const verb = r.kind === 'move' ? tr('move', '移動') : tr('copy', 'コピー');
    beginOp(r, r.kind, verb);
}

/// F5 で、両ペインの一覧をディスクから読み直す。エンジンが持つ一覧ではなく、ディスクの変化を表示するためである。
async function reread() {
    for (const which of ['left', 'right']) {
        const pane = await ask('list', { pane: which, path: state[which].cwd });
        if (!pane) return;
        state[which] = pane;
        draw(which);
    }
    say(tr('reloaded', '読み直しました'));
}

/// 絞り込みの入力欄を表示している間のキーを処理する。
document.addEventListener('keydown', (e) => {
    if (!filter.on) return;
    // `stopImmediatePropagation` で止める。どのハンドラも `document` にあり、`stopPropagation` では一覧のキーも動くためである。
    // 一覧を開く `:` のコマンドの後に、一覧の Enter が最初の行を選ぶのを防ぐ。入力欄の表示中は、入力欄がキーを受け取る。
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
        // 空の絞り込み欄で `/` を2回入力した場合は、現在の一覧ではなく下の階層を検索する。
        endFilter(true);
        openFinder();
    }
    // 入力欄を開いたままでも、カーソルを移動できる（端末版の絞り込みと同じ）。3文字入力して ↓ と Enter を押下する操作を1回で行うためである。
    // 検索の入力欄では、矢印キーで検索結果の行を移動する。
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

// 検索のキーは入力行のハンドラが処理する。同じ打鍵を2つのハンドラで処理すると、結果が2つ返るためである。

// 打鍵のたびに順位を付け直し、待ち時間は置かない。エンジンとの往復は速く、待ち時間を置くと一覧の表示が遅れるだけのためである。


/// 進捗バーの表示中は、進捗バーがキーを受け取る（端末版の keys.rs と同じ）。Esc は処理を止め、`b` は表示だけを隠す。
/// 一覧のハンドラより先に登録し、2つのキーが一覧に届かないようにする。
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
        say(tr('running in the background. :queue manages it', 'バックグラウンドで実行中です。:queue で管理できます'));
        return;
    }
    // ほかのキーは一覧に渡さずに止める。進捗バーの表示中に入力した `d` が、裏の一覧でファイルを削除するためである。
    e.stopPropagation();
    e.preventDefault();
}, true);
