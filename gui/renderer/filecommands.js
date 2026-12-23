'use strict';
// ファイルの情報を出すコマンド（件数・容量・属性・ハッシュ・検索）とビジュアル選択を持つ。

async function cmdCount() {
    const r = await ask('count', { pane: state.focus });
    if (!r) return;
    const most = r.by_ext.reduce((n, e) => Math.max(n, e.steps), 0) || 1;
    const rows = r.by_ext.map((e) => ({
        n: e.steps.toLocaleString(),
        bar: e.steps / most,
        label: e.ext,
        sub: tr(`${e.files} files`, `${e.files} ファイル`),
    }));
    show(tr('Files and steps', 'ファイル数とステップ数'),
        tr(`${r.files.toLocaleString()} files   ${r.steps.toLocaleString()} steps`, `${r.files.toLocaleString()} ファイル   ${r.steps.toLocaleString()} ステップ`)
        + tr(`   (code ${r.steps.toLocaleString()} / blank ${r.blank.toLocaleString()} / comment ${r.comments.toLocaleString()})`, `   （実行 ${r.steps.toLocaleString()} / 空白 ${r.blank.toLocaleString()} / コメント ${r.comments.toLocaleString()}）`)
        + (r.truncated ? tr('   ※ stopped at the cap', '   ※上限で打ち切り') : ''),
        rows, { foot: tr('Esc close', 'Esc 閉じる') });
}

async function cmdDu(path) {
    const r = await ask('du', { pane: state.focus, ...(path ? { path } : {}) });
    if (!r) return;
    const big = r.rows.reduce((n, x) => Math.max(n, x.size), 0) || 1;
    const total = r.rows.reduce((n, x) => n + x.size, 0);
    const rows = r.rows.map((x) => ({
        n: human(x.size),
        // 1行に2つの比を持たせる。バーは最も大きい項目に対する比、百分率はフォルダ全体に対する比である。
        bar: x.size / big,
        label: x.is_dir ? `${x.name}/` : x.name,
        sub: total ? `${(x.size * 100 / total).toFixed(1)}%` : '',
        path: x.path,
        is_dir: x.is_dir,
    }));
    const up = r.cwd.replace(/[\\/][^\\/]+$/, '') || r.cwd;
    show(tr('Disk usage', '容量分析'), tr(`${r.cwd}   ${human(total)} in all`, `${r.cwd}   合計 ${human(total)}`), rows, {
        foot: tr('Enter in   ← / Bksp up   Esc close', 'Enter 入る   ← / Bksp 親へ   Esc 閉じる'),
        pick: (row) => { if (row.is_dir) cmdDu(row.path); },
        act: {
            // `-`・Backspace・← で親のフォルダの使用量へ戻る（端末版と同じ）。戻る手段が無いと、画面から出られないためである。
            '-': () => { if (up !== r.cwd) cmdDu(up); },
            Backspace: () => { if (up !== r.cwd) cmdDu(up); },
            ArrowLeft: () => { if (up !== r.cwd) cmdDu(up); },
        },
    });
}

async function cmdAttr() {
    const r = await ask('attr', { pane: state.focus });
    if (!r) return;
    const rows = [
        { label: tr('Kind', '種類'), sub: r.is_dir ? tr('Folder', 'ディレクトリ') : tr('File', 'ファイル') },
        { label: tr('Mode', 'モード'), sub: r.mode || tr('(none)', '(なし)') },
        { label: tr('Read-only', '読み取り専用'), sub: r.readonly ? tr('yes', 'はい') : tr('no', 'いいえ') },
        { label: tr('Owner', '所有者'), sub: r.owner || tr('(none)', '(なし)') },
        { label: tr('Size', 'サイズ'), sub: r.size === null ? '—' : tr(`${human(r.size)} (${r.size.toLocaleString()} bytes)`, `${human(r.size)}（${r.size.toLocaleString()} バイト）`) },
        { label: tr('Where', '場所'), sub: r.path },
    ];
    show(tr('Attributes', '属性'), r.name, rows, { foot: tr('Esc close', 'Esc 閉じる') });
}

async function cmdChmod(spec) {
    const r = await ask('chmod', { pane: state.focus, spec });
    if (!r) return;
    await reread();
    say(tr(`set ${r.changed} to ${r.spec}`, `${r.changed} 件を ${r.spec} にしました`));
}

async function cmdReadonly(onOff) {
    const on = !/^(off|no|false|0|解除)$/i.test((onOff || '').trim());
    const r = await ask('readonly', { pane: state.focus, on });
    if (!r) return;
    await reread();
    say(tr(`made ${r.changed} ${on ? 'read-only' : 'writable'}`, `${r.changed} 件を${on ? '読み取り専用に' : '書き込み可に'}しました`));
}

/// チェックサムは処理として頼み、結果は `hash` の通知で受け取る。
/// 返事を待つと、大きなファイルの計算の間ウィンドウが止まり、Ctrl+C と `:queue` でも止められないためである。
async function cmdHash(kind) {
    const k = /md5/i.test(kind || '') ? 'md5' : 'sha256';
    const r = await ask('hash', { pane: state.focus, kind: k });
    if (!r) return;
    // 動いている処理があれば、進捗バーを奪わず、状態行に計算中と出すだけにする。
    // `running` は1枠しかなく、コピーの最中に奪うとコピーの進捗が見えなくなるためである。
    if (running) {
        say(tr(`computing ${k}…`, `${k} を計算しています`));
        return;
    }
    beginOp(r, 'hash', tr('computing', '計算'));
}

async function cmdSearch(mode, needle) {
    if (!needle) return;
    say(tr(`searching ${mode === 'content' ? 'inside' : 'by name'}…`, `${mode === 'content' ? 'ファイルの中を' : '名前を'}検索しています…`));
    const r = await ask('search', { pane: state.focus, needle, mode });
    if (!r) return;
    const rows = r.hits.map((h) => ({
        n: h.line ? String(h.line.n) : null,
        label: h.rel + (h.is_dir ? '/' : ''),
        sub: h.line ? h.line.text.trim() : '',
        path: h.path,
        is_dir: h.is_dir,
    }));
    // 見つかった場所を記録し、検索の画面を閉じた後も Ctrl+N で順に移れるようにする。
    hits.list = r.hits.map((h) => ({ path: h.path, line: h.line ? h.line.n : 0 }));
    hits.at = -1;
    hits.needle = needle;
    // 状態行の「探しています…」を、見つかった件数で置き換える。
    // 置き換えないと、探索の途中か、終わって何も見つからなかったかを利用者が区別できないためである。
    say(rows.length
        ? tr(`${rows.length} found`, `${rows.length} 件見つかりました`)
        : tr('nothing matched', '見つかりませんでした'));
    show(mode === 'content' ? `grep ${needle}` : `find ${needle}`,
        tr(`${r.root}   ${rows.length}${r.truncated ? ' (stopped at the cap)' : ''}`, `${r.root}   ${rows.length} 件${r.truncated ? '（打ち切り）' : ''}`),
        rows, {
            // 探索の途中は、検索の入力欄を開いたペインと同じく、シートを検索の色で表示する。
            mode: 'search',
            foot: tr('Enter go there   p into a pane   r replace across   Esc close', 'Enter 移動   p 一覧に読み込む   r 一括置換   Esc 閉じる'),
            pick: (row) => {
                closeReport();
                hits.at = rows.indexOf(row) - 1;
                if (row.n) hopHit(1);
                else revealPath(row.path, row.is_dir);
            },
            act: {
                r: async () => {
                    // grep で見つかったすべてのファイルを一括で置換する。先に置換の計画を全行表示する。
                    // 開いていないファイルへ書き込み、`u` で元に戻せないためである。
                    const spec = await askFor(tr('replace s/old/new/g', '置換 s/古い/新しい/g'), `s/${needle}//g`);
                    if (spec === null || !spec.trim()) return;
                    const paths = [...new Set(rows.map((x) => x.path))];
                    const plan = await ask('replaceplan', { paths, spec });
                    if (!plan) return;
                    if (!plan.changes.length) { say(tr('no line would change', '変わる行がありません')); return; }
                    closeReport();
                    showReplacePlan(spec, plan);
                },
                p: async () => {
                    const paths = rows.map((x) => x.path);
                    const which = state.focus;
                    const pane = await ask('panelize', {
                        pane: which, paths, label: `${mode === 'content' ? 'grep' : 'find'} ${needle}`,
                    });
                    if (!pane) return;
                    closeReport();
                    state[which] = pane;
                    draw(which);
                    say(tr(`${paths.length} loaded into the pane (Esc leaves)`, `${paths.length} 件を一覧に読み込みました（Esc で戻る）`));
                },
            },
        });
}

/// カーソルを指定したパスへ移す。今のフォルダと違う場合だけ、パスのフォルダを読み込む。
/// 読み直すとマークと絞り込みが消えるため、同じフォルダでは読み直さない。
async function landOn(path, isDir = false) {
    const which = state.focus;
    const dir = isDir ? path : path.replace(/[\\/][^\\/]*$/, '');
    if (state[which].cwd !== dir) {
        const pane = await ask('list', { pane: which, path: dir });
        if (!pane) return false;
        state[which] = pane;
    }
    if (!isDir) {
        const at = state[which].entries.findIndex((x) => x.path === path);
        if (at >= 0) state[which].cursor = at;
    }
    draw(which);
    return true;
}

async function revealPath(path, isDir) {
    if (await landOn(path, isDir)) say(state[state.focus].cwd);
}

async function cmdBranch() {
    const which = state.focus;
    if (state[which].flat) { await leaveFlat(); return; }
    say(tr('gathering everything below here…', 'この配下のファイルを集めています…'));
    const r = await ask('branch', { pane: which });
    if (!r) return;
    state[which] = r.pane;
    draw(which);
    say(tr(`${r.found} found (b or Esc leaves)`, `${r.found} 件（b か Esc で戻る）`));
}

async function leaveFlat() {
    const which = state.focus;
    const pane = await ask('leaveflat', { pane: which });
    if (!pane) return;
    state[which] = pane;
    draw(which);
    say(pane.cwd);
}

async function step(dir) {
    const which = state.focus;
    const pane = await ask(dir, { pane: which });
    if (!pane) return;
    state[which] = pane;
    draw(which);
    say(pane.cwd);
}

async function cmdHistory() {
    const r = await ask('history', { pane: state.focus });
    if (!r) return;
    const rows = [
        ...r.back.map((p) => ({ n: '←', label: p })),
        // 「いまここ」は口語すぎる、と言われた。一覧の中で自分の位置を示す
        // 語は「現在地」とする。地図でも案内でも使われている、説明の要らない語である。
        { n: '', label: r.cwd, sub: tr('current', '現在地') },
        ...r.forward.map((p) => ({ n: '→', label: p })),
    ];
    show(tr('History', '履歴'), r.cwd, rows, {
        foot: tr('Enter go there   a bookmark here   Esc close', 'Enter 移動   a ここを登録   Esc 閉じる'),
        pick: (row) => { closeReport(); revealPath(row.label, true); },
        act: {
            // `a` で、履歴で選んでいる行の場所をブックマークに追加する（端末版と同じキー）。
            a: async () => {
                const row = report.rows[report.at];
                if (!row) return;
                const name = await askFor(tr('a name for this place', 'この場所を登録する名前'),
                    row.label.split(/[\\/]/).pop() || row.label);
                if (name === null) return;
                const made = await ask('bookmark', { path: row.label, name: name.trim() });
                if (made) say(tr(`bookmarked ${made.name}`, `${made.name} を登録しました`));
            },
        },
    });
}

let lastGG = 0;

/// `v` で、Space を押下し続けずに範囲をマークする。始めた行から今の行までを毎回マークし直す。
/// `Enter` か2回目の `v` で確定し、`Esc` で始める前のマークへ戻す。
const visual = { on: false, from: 0, was: null };

async function startVisual() {
    const pane = state[state.focus];
    if (!pane) return;
    if (visual.on) { await endVisual(true); return; }
    visual.on = true;
    visual.from = pane.cursor;
    visual.was = pane.entries.filter((x) => x.marked).map((x) => x.path);
    await paintVisual();
    say(tr('visual selection. Enter confirms, Esc cancels', 'ビジュアル選択。Enter で確定、Esc で取消'));
}

async function paintVisual() {
    const which = state.focus;
    const pane = state[which];
    const lo = Math.min(visual.from, pane.cursor);
    const hi = Math.max(visual.from, pane.cursor);
    const want = new Set(visual.was);
    pane.entries.forEach((x, i) => { if (i >= lo && i <= hi && !x.parent) want.add(x.path); });
    const next = await ask('setmarks', { pane: which, paths: [...want] });
    if (!next) return;
    next.cursor = pane.cursor;
    state[which] = next;
    draw(which);
    say(tr(`visual: ${next.marked}`, `ビジュアル: ${next.marked} 件`));
}

async function endVisual(keep) {
    if (!visual.on) return;
    visual.on = false;
    if (!keep) {
        const which = state.focus;
        const next = await ask('setmarks', { pane: which, paths: visual.was });
        if (next) { state[which] = next; draw(which); }
        say(tr('cancelled', '取り消しました'));
    } else {
        say(tr(`${state[state.focus].marked} marked`, `${state[state.focus].marked} 件をマーク`));
    }
    visual.was = null;
}

/// `f` は今の一覧の中を探し、`n`/`N` で一致した行へ移る。
/// `/` は一覧を絞り込み、`Shift+F` は下の階層全体を探す点が、`f` と違う。
let here = { needle: '', at: -1 };

async function searchHere() {
    const needle = await askFor(tr('search this listing', 'この一覧を検索'), here.needle, {
        // 入力欄を開いたまま、↑↓ で一致した行を順に移る（端末版と同じ）。同じ名前のファイルから目的の1つを選ぶためである。
        onStep: (value, step) => {
            if (!value.trim()) return;
            here.needle = value;
            hopHere(step);
        },
    });
    if (needle === null || !needle) return;
    here.needle = needle;
    here.at = -1;
    hopHere(1);
}

function hopHere(step) {
    const pane = state[state.focus];
    if (!pane || !here.needle) return;
    const q = here.needle.toLowerCase();
    const hits = [];
    pane.entries.forEach((x, i) => {
        if (!x.parent && x.name.toLowerCase().includes(q)) hits.push(i);
    });
    if (!hits.length) { say(tr(`${here.needle}. not found`, `${here.needle} は見つかりません`), true); return; }
    if (here.at < 0) {
        // 最初の移動は、一覧の先頭からではなく、今のカーソルの位置から数える。
        const ahead = hits.findIndex((n) => n > pane.cursor);
        here.at = step > 0 ? (ahead < 0 ? 0 : ahead) : (ahead <= 0 ? hits.length - 1 : ahead - 1);
    } else {
        here.at = (here.at + step + hits.length) % hits.length;
    }
    pane.cursor = hits[here.at];
    draw(state.focus);
    say(`${here.needle}   ${here.at + 1} / ${hits.length}`);
}

// ---- 左右の比較・一括の名前の変更・書庫 ----
