'use strict';
// `:` の入力欄（履歴・補完・実行）とコマンドパレットを持つ。

function findCommand(name) {
    // Aliases carry the terminal build's other spellings (`:duplicate`,
    // `:dup`) without a second palette entry per spelling.
    return commands().find((c) => c.name === name || (c.alias || []).includes(name));
}

/// `:` — the name, then whatever it takes.
function commandLine(initial = '') {
    // On the prompt row at the foot, where cian-tui puts its command line —
    // not in a sheet in the middle of the window. Purple, because `/` above
    // it is green and the two take the same letters.
    openPrompt('cmd', initial);
}

/// Run whatever was typed on the command line.
/// `:` の行で走らせた line。新しいものが末尾。**この起動のあいだだけ**
/// （端末版と同じである。何を打ったかの記録を機械に残す理由がない）。
const cmdLine = { history: [], at: null, draft: '' };

/// ↑ と ↓。打ちかけの行は `draft` に置いておき、↓ で戻れるようにする。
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

/// Tab は、動詞か、キャレットの下の語をパスとして補う。
///
/// **候補が一致するところまでしか埋めない。** 選んでしまう Tab は、取り消す
/// 羽目になる Tab だ。候補が複数あるときは名前を状態行に出す（端末版と同じ）。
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
        // 別名も候補に。**打てば動くものは、Tab で書けるべき**だ。ウィンドウ版で
        // 重複検出の本名は `dup` で `duplicate` は別名、端末版はその逆で、
        // 名前だけ見ていると同じ `dupli` が前端によって当たったり外れたりする。
        hits = commands()
            .filter((c) => !c.hidden && !(c.needsAi && !cfg.ai))
            .flatMap((c) => [c.name, ...(c.alias || [])])
            .filter((n) => n.startsWith(word));
    } else {
        // エンジンに訊く。歩くのは端末版と同じ関数（cian-core）。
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
    // 走らせる前に覚える。失敗した行こそ ↑ で戻したい。
    if (cmdLine.history[cmdLine.history.length - 1] !== text) {
        cmdLine.history.push(text);
        if (cmdLine.history.length > 200) cmdLine.history.shift();
    }
    cmdLine.at = null;
    // `!` is a prefix, not a name: everything after it is the command line
    // itself, spaces and all.
    if (text.startsWith('!')) {
        await cmdBang(text.slice(1).trim());
        return;
    }
    const at = text.indexOf(' ');
    const name = at < 0 ? text : text.slice(0, at);
    const arg = at < 0 ? '' : text.slice(at + 1).trim();
    const cmd = findCommand(name);
    if (cmd && cmd.name !== name) {
        // Called by an alias: the spelling used is information (`:icons` is
        // `:view icons`, `:nvim` names its editor), so it rides along.
        await runCommand(cmd, arg, name);
        return;
    }
    if (!cmd) {
        // Named, not "unknown command": the name typed is the one thing the
        // person can compare against the list.
        say(tr(`:${name}?. C lists every command`, `:${name} は知りません。C でコマンド一覧`), true);
        return;
    }
    await runCommand(cmd, arg);
}

async function runCommand(cmd, arg, invokedAs) {
    let a = arg;
    // Only where there is no sensible default, and only where there is no
    // sensible *nothing*: `:theme` with no name shows the list, which is a
    // better answer than a prompt. `:hash` means sha256 and `:readonly` means
    // on; stopping to ask would be a prompt with one likely answer, which is
    // the kind of question that trains people to hit Enter.
    if (cmd.arg && !a && !cmd.optional) {
        // What it does, not what it is called. `Shift+F` opened a box headed
        // `:find` and `Ctrl+F` one headed `:grep`, which are the two names
        // hardest to tell apart from the outside — and neither says whether it
        // is about to look at names or inside files. Every command already
        // carries the sentence (`about`) and the word for its field (`arg`);
        // they were being thrown away right here.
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

/// `C` — every command, fuzzy.
function openPalette() {
    // **使うときだけ生えてくる。** `cian.ai{}` を書いていない機械では、一覧の
    // 先頭に AI が並んでいた。いちばんよく開くパネルの、いちばん上に、その機械では
 // 何もできないものが。打てば今までどおり「未設定です」と
    // 答えるので、経路は塞いでいない。`hidden` は `:ai` の引数に畳んだ古い名前である。
    const rows = commands()
        .filter((c) => !c.hidden && !(c.needsAi && !cfg.ai))
        .map((c) => ({ label: `:${c.name}`, sub: c.about, cmd: c }));
    show(tr('command', 'コマンド'), tr(`${rows.length}`, `${rows.length} 個`), rows, {
        // The one the help has always called あいまい検索 and which walked
        // a hundred and thirty rows with j and k until now.
        filter: true,
        hint: tr('type to narrow (:name or the description)', 'フィルタ（:name か説明）'),
        foot: tr('type to narrow   ↑↓ choose   Enter run   Esc close', 'フィルタ   ↑↓ 選ぶ   Enter 実行   Esc 閉じる'),
        pick: (row) => { closeReport(); runCommand(row.cmd, ''); },
    });
}

// ---- The commands themselves ----
