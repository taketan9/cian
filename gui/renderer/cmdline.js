'use strict';
// `:` の入力欄（履歴・補完・実行）とコマンドパレットを処理する。

function findCommand(name) {
    // 別名（`:duplicate`・`:dup` など）でも同じコマンドを探す。端末版の別の綴りを、パレットの項目を増やさずに受け付けるためである。
    return commands().find((c) => c.name === name || (c.alias || []).includes(name));
}

/// `:` で、コマンドの名前と引数を入力する行を開く。
function commandLine(initial = '') {
    // 入力欄は、端末版と同じく画面の下端の入力行に表示する。色は紫にし、同じ文字を入力する緑の `/` と見分けられるようにする。
    openPrompt('cmd', initial);
}

/// `:` の行で実行したコマンドの履歴を、新しいものを末尾にして記録する。履歴は起動中だけ持つ（端末版と同じ）。
const cmdLine = { history: [], at: null, draft: '' };

/// ↑ と ↓ で履歴の行を呼び出す。入力途中の行は `draft` に残し、↓ で戻せるようにする。
function walkCmdHistory(step) {
    const n = cmdLine.history.length;
    if (!n) return;
    if (cmdLine.at === null) {
        if (step > 0) return;
        cmdLine.draft = el.fInput.value;
        cmdLine.at = n - 1;
    } else if (step < 0) {
        cmdLine.at = Math.max(0, cmdLine.at - 1);
    } else if (cmdLine.at + 1 < n) {
        cmdLine.at += 1;
    } else {
        cmdLine.at = null;
    }
    el.fInput.value = cmdLine.at === null ? cmdLine.draft : cmdLine.history[cmdLine.at];
    const end = el.fInput.value.length;
    el.fInput.setSelectionRange(end, end);
}

/// Tab で、コマンドの名前か、キャレットの位置の語をパスとして補完する。
/// 補完は候補が一致する部分までにする。候補が複数ある場合は、端末版と同じく候補の名前を状態行に表示する。
async function completeCmdLine() {
    const value = el.fInput.value;
    const caret = el.fInput.selectionStart ?? value.length;
    const head = value.slice(0, caret);
    const tail = value.slice(caret);
    const cut = head.lastIndexOf(' ') + 1;
    const before = head.slice(0, cut);
    const word = head.slice(cut);

    let hits;
    if (!before.trim()) {
        // 別名も補完の候補に入れる。入力すれば動く名前は、Tab でも補完できる必要があるためである。
        // 重複検出の本名と別名は前端ごとに逆のため、名前だけでは同じ `dupli` が前端によって補完されない。
        hits = commands()
            .filter((c) => !c.hidden && !(c.needsAi && !cfg.ai))
            .flatMap((c) => [c.name, ...(c.alias || [])])
            .filter((n) => n.startsWith(word));
    } else {
        // パスの候補はエンジンに問い合わせる。候補を探す処理は、端末版と同じ関数（cian-core）を使う。
        const r = await ask('complete', { pane: state.focus, word });
        hits = (r && r.hits) || [];
    }
    hits = [...new Set(hits)].sort();
    if (!hits.length) return;
    const common = hits.reduce((acc, h) => {
        let n = 0;
        while (n < acc.length && n < h.length && acc[n] === h[n]) n += 1;
        return acc.slice(0, n);
    });
    if (common.length > word.length) {
        el.fInput.value = before + common + tail;
        const end = (before + common).length;
        el.fInput.setSelectionRange(end, end);
    }
    if (hits.length > 1) {
        const shown = hits.slice(0, 8);
        if (hits.length > shown.length) shown.push(`… +${hits.length - shown.length}`);
        say(shown.join('  '));
    }
}

async function runTypedCommand(line) {
    const text = line.trim();
    if (!text) return;
    // 実行の前に履歴へ記録する。失敗した行も ↑ で呼び戻せるようにするためである。
    if (cmdLine.history[cmdLine.history.length - 1] !== text) {
        cmdLine.history.push(text);
        if (cmdLine.history.length > 200) cmdLine.history.shift();
    }
    cmdLine.at = null;
    // `!` は名前ではなく接頭辞として扱い、後ろの文字列を空白も含めてコマンドの行として渡す。
    if (text.startsWith('!')) {
        await cmdBang(text.slice(1).trim());
        return;
    }
    const at = text.indexOf(' ');
    const name = at < 0 ? text : text.slice(0, at);
    const arg = at < 0 ? '' : text.slice(at + 1).trim();
    const cmd = findCommand(name);
    if (cmd && cmd.name !== name) {
        // 別名で呼ばれた場合は、入力した名前も渡す。`:icons` は `:view icons` を意味し、`:nvim` はエディタを指定するためである。
        await runCommand(cmd, arg, name);
        return;
    }
    if (!cmd) {
        // 不明なコマンドは、入力した名前を添えて表示する。利用者が一覧と見比べられるのは名前だけのためである。
        say(tr(`:${name}?. C lists every command`, `:${name} というコマンドはありません。C でコマンド一覧`), true);
        return;
    }
    await runCommand(cmd, arg);
}

async function runCommand(cmd, arg, invokedAs) {
    let a = arg;
    // 引数が要り、既定値も「無し」も無いコマンドだけ、引数を尋ねる。
    // `:theme` は一覧を、`:hash` は sha256 を、`:readonly` はオンを既定にし、答えの決まった質問を出さないためである。
    if (cmd.arg && !a && !cmd.optional) {
        // 入力欄の見出しには、コマンドの名前ではなく動作の説明（`about`）と欄の名前（`arg`）を表示する。
        // `:find` と `:grep` のような名前では、名前と中身のどちらを探すのか利用者に分からないためである。
        a = await askFor(cmd.about, '', {
            hint: cmd.arg,
            note: `:${cmd.name}`,
            wide: true,
        });
        if (a === null) return;
    }
    try {
        await cmd.run(a, invokedAs);
    } catch (e) {
        say(String(e.message || e), true);
    }
}

/// `C` で、全コマンドの一覧をあいまい検索で表示する。
function openPalette() {
    // AI のコマンドは、`cian.ai{}` を設定した場合だけ一覧に表示する。入力した場合は、従来どおり「未設定です」と表示する。
    // `hidden` は、`:ai` の引数にまとめた古い名前である。
    const rows = commands()
        .filter((c) => !c.hidden && !(c.needsAi && !cfg.ai))
        .map((c) => ({ label: `:${c.name}`, sub: c.about, cmd: c }));
    show(tr('command', 'コマンド'), tr(`${rows.length}`, `${rows.length} 個`), rows, {
        // 一覧を、入力した文字でコマンドの名前と説明から絞り込めるようにする。
        filter: true,
        hint: tr('type to narrow (:name or the description)', 'フィルタ（:name か説明）'),
        foot: tr('type to narrow   ↑↓ choose   Enter run   Esc close', 'フィルタ   ↑↓ 選ぶ   Enter 実行   Esc 閉じる'),
        pick: (row) => { closeReport(); runCommand(row.cmd, ''); },
    });
}

// ---- 各コマンドの処理 ----
