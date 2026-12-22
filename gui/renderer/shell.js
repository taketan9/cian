'use strict';
// シェルのコマンド・描画・選択とコピー・キーを持つ。

/// `Ctrl+Shift+Enter` — the commands init.lua keeps, sent to the shell.
///
/// `enter: false` types the line and stops, which is for the commands worth
/// reading before running — the terminal build's distinction, kept.
/// `:shellname` — what this shell tab is for.
///
/// The terminal build wants this too: a tab strip is only worth having if the
/// labels tell the tabs apart, and `shell 2` never does. Empty puts the
/// number back.
async function cmdShellName(name) {
    if (!needShell()) return;
    const now = (term.names || [])[term.tab] || '';
    // An optional argument arrives as `''`, not `undefined` — so testing for
    // undefined renamed the tab to nothing the moment `:shellname` was typed
    // on its own, which is the one spelling that should ask.
    const want = name ? name : await askFor(tr('a name for this shell', 'このシェルの名前'), now);
    if (want === null) return;
    const r = await ask('shellrename', { name: want.trim() });
    if (!r) return;
    // takeShell lays the panes out again, and the strip is drawn from there.
    // Calling drawShell() by hand meant calling it with no screen at all.
    takeShell(r);
    say(want.trim() ? tr(`shell ${term.tab + 1}: ${want.trim()}`, `シェル ${term.tab + 1}: ${want.trim()}`) : tr('the name is gone', '名前を外しました'));
}

/// `:sessionlog` — everything this pane shows, teed to a file. On again to
/// stop. The frame turns carmine while it runs, which is the terminal
/// build's signal: a recorded shell should not look like an unrecorded one.
/// Put this shell pane in the sync group, or take it out.
///
/// With nobody chosen the group is every pane, so the first pane picked is the
/// one that *narrows* it — which is worth saying, because "1 pane in the
/// group" reads like less than "all of them" until you have done it once.
async function cmdSyncMember() {
    if (!needShell()) return;
    const r = await ask('shellsyncmember', {});
    if (!r) return;
    takeShell(r);
    say(r.members
        ? tr(`sync: only the ${r.members} chosen panes`, `シンクロ入力: 選んだ ${r.members} ペインだけに送ります`)
        : tr('sync: every pane', 'シンクロ入力: 全ペインに送ります'));
}

async function cmdShellLog() {
    if (!needShell()) return;
    const d = new Date();
    const p = (n) => String(n).padStart(2, '0');
    const name = `cian-shell-${d.getFullYear()}${p(d.getMonth() + 1)}${p(d.getDate())}-${p(d.getHours())}${p(d.getMinutes())}${p(d.getSeconds())}.log`;
    const r = await ask('shelllog', { pane: state.focus, name });
    if (!r) return;
    el.shell.classList.toggle('logging', !!r.logging);
    if (r.logging) say(tr(`recording: ${r.logging}`, `記録中: ${r.logging}`));
    else say(tr(`recording stopped: ${r.stopped || ''}`, `記録を止めました: ${r.stopped || ''}`));
}

async function cmdSnippets() {
    const r = await ask('snippets', {});
    if (!r) return;
    if (!r.rows.length) { say(tr('no snippets (init.lua’s cian.snippets)', 'スニペットがありません（init.lua の cian.snippets）')); return; }
    show(tr('Snippets', 'スニペット'), tr(`${r.rows.length} items`, `${r.rows.length} 件`), r.rows.map((x) => ({
        n: x.enter ? '⏎' : '',
        label: x.name,
        sub: x.cmd,
        cmd: x.cmd,
        enter: x.enter,
        confirm: x.confirm,
    })), {
        filter: true,
        hint: tr('type to narrow', 'フィルタ'),
        foot: tr('type to narrow   Enter sends it to the shell   Esc close', 'フィルタ   Enter シェルへ送る   Esc 閉じる'),
        pick: async (row) => {
            closeReport();
            // `confirm = true` in init.lua means "ask me before you send
            // this one" — it is put there for the snippets that do something.
            // The flag was being ignored, which made it a lie in the config.
            if (row.confirm && !await confirm(tr(`ran ${row.label}`, `${row.label} を実行`), row.cmd)) {
                say(tr('stopped', 'やめました'));
                return;
            }
            if (!term.on) await openShell();
            await ask('shellinput', { text: row.cmd + (row.enter ? '\n' : '') });
            setShellFocus(true);
            say(row.enter ? tr(`ran ${row.label}`, `${row.label} を実行`) : tr(`${row.label} is at the prompt. Enter runs it`, `${row.label} を置きました。Enter で実行`));
        },
    });
}

async function cmdSync() {
    if (!needShell()) return;
    const r = await ask('shellsync', {});
    if (!r) return;
    takeShell(r);
    say(r.sync ? tr('sync: every pane', 'シンクロ入力: 全ペインに送ります') : tr('sync stopped', 'シンクロ入力を止めました'));
}

async function splitShell(down) {
    const r = await ask('shellsplit', { pane: state.focus, down, ...shellSize() });
    if (!r) return;
    takeShell(r);
    say(down ? tr('split top / bottom', '上下に分割') : tr('split left / right', '左右に分割'));
}

/// Close one shell pane — the focused one, or the named one when a shell
/// has ended on its own.
///
/// Asked for first when it is a deliberate close, as the terminal build asks:
/// a split pane may be holding a program that is still running, and Shift+F10
/// is one key away from Shift+F9.
async function closePane(id) {
    const byHand = id === undefined;
    if (byHand && !await confirm(tr('Close this split pane', 'この分割パネルを閉じます'),
        tr('anything running in it ends', '動いているプログラムがあれば終わります'))) { say(tr('stopped', 'やめました')); return; }
    const r = await ask('shellpaneclose', id === undefined ? {} : { id });
    if (!r) return;
    if (r.gone) { closeShell(); say(tr('the shell is closed', 'シェルを閉じました')); return; }
    takeShell(r);
    if (byHand) say(tr('the split pane is closed', '分割パネルを閉じました'));
}

async function shellTab() {
    if (!term.on) { await openShell(); return; }
    const r = await ask('shelltab', { pane: state.focus, ...shellSize() });
    if (!r) return;
    takeShell(r);
    sayShellTab();
}

async function goTabOfShell(at) {
    const r = await ask('shellgo', { at });
    if (!r) return;
    takeShell(r);
    sayShellTab();
}

async function shellGo(how) {
    const r = await ask('shellgo', how);
    if (!r) return;
    takeShell(r);
    sayShellTab();
}

/// Close the whole shell tab — every split pane in it.
///
/// Asked for, as the terminal build asks: F10 sits one key from F9, and the
/// difference between them is a tab appearing and a tab with four panes in it
/// disappearing.
async function shellCloseTab() {
    if (!await confirm(tr('Close this shell tab (splits and all)', 'このシェルタブを閉じます（分割ごと）'),
        tr('anything running in it ends', '動いているプログラムがあれば終わります'))) { say(tr('stopped', 'やめました')); return; }
    const r = await ask('shellclose', {});
    if (!r) return;
    if (r.gone) { closeShell(); say(tr('the shell is closed', 'シェルを閉じました')); return; }
    takeShell(r);
    sayShellTab();
}

function drawShell(screen, into) {
    // A pane that is not on screen keeps running — that is the point of tabs —
    // and keeps sending screens. Without its own box to go in, drawing it
    // would let a build scrolling in another tab stamp itself over this one.
    const node = into || el.sPanes.querySelector(`.sgrid[data-id="${screen.id}"]`);
    if (!node) return;
    if (screen.id === term.showing) {
        term.rows = screen.rows;
        term.cols = screen.cols;
        // エンジンが言った最後のカーソルの**桁を覚える。** 画面に出ている位置と
        // 突き合わせられるように残す。桁と字数の取り違えは目では言えず、
        // `drive.js` が「`.cur` の手前の桁数がこれと同じか」で見る。
        term.at = { row: screen.cursor.row, col: screen.cursor.col };
        // The tab strip, spelled the way the terminal build spells it, and
        // drawn even for one tab — the strip is where you learn that F9 makes
        // another, which a heading reading "シェル" never told anybody.
        el.sTabs.replaceChildren(...Array.from({ length: Math.max(1, term.tabs) }, (_, i) => {
            const t = document.createElement('span');
            // Its name where it has one. Four tabs called `shell 1..4` are
            // four tabs you have to open to tell apart, and the reason for
            // the second one is always that the first is busy with something
            // in particular.
            const name = (term.names || [])[i];
            t.textContent = name || `shell ${i + 1}`;
            t.title = name ? `${name}（shell ${i + 1}）` : `shell ${i + 1}`;
            if (i === term.tab) t.className = 'on';
            t.addEventListener('mousedown', () => goTabOfShell(i));
            // Double-click to rename, the way every tab strip renames.
            t.addEventListener('dblclick', () => { goTabOfShell(i); cmdShellName(); });
            return t;
        }));
        // What the shell itself says it is: `user@host: cwd`, which is the
        // only part of this bar carrying information.
        el.sTitle.textContent = screen.title || '';
        el.sAbout.textContent = `${screen.cols}×${screen.rows}`
            + (screen.scrollback ? tr(`   ↑ ${screen.scrollback} lines back`, `   ↑ ${screen.scrollback} 行戻っています`) : '');
    }
    const frag = document.createDocumentFragment();
    screen.lines.forEach((runs, row) => {
        const div = document.createElement('div');
        // The cursor is drawn by splitting the run it lands in, because a cell
        // is not an element here — runs are, and a run is however many cells
        // looked the same.
        // **桁で数える、字数ではなく。** エンジンは端末の桁で数えていて
        // （全角は2桁、続きのセルは飛ばす）、カーソルの位置も桁で来る。ここが
        // `text.length`（UTF-16 の単位）で歩いていたので、行に全角があると
        // その字数ぶんカーソルが右へずれた。日本語を含むパスを貼り付けると
 // 目に見えてずれる。`cellWidth` は端末版の
        // `unicode-width` に当たるもので、ウィンドウ版ではもう1か所で使っている。
        let col = 0;
        for (const run of runs) {
            const text = run.t;
            const wide = cellWidth(text);
            const onThisRun = !screen.hidden && screen.cursor.row === row
                && screen.cursor.col >= col && screen.cursor.col < col + wide;
            if (!onThisRun) {
                div.append(styled(run, text));
                col += wide;
                continue;
            }
            // カーソルの桁に当たる**字**を探す。`[...text]` は符号点ごとに
            // 回すので、代用対（絵文字など）も1字として扱える。
            const chars = [...text];
            let seen = 0;
            let i = 0;
            while (i < chars.length && seen + cellWidth(chars[i]) <= screen.cursor.col - col) {
                seen += cellWidth(chars[i]);
                i += 1;
            }
            if (i > 0) div.append(styled(run, chars.slice(0, i).join('')));
            const cur = styled(run, chars[i] || ' ');
            cur.classList.add('cur');
            div.append(cur);
            if (i + 1 < chars.length) div.append(styled(run, chars.slice(i + 1).join('')));
            col += wide;
        }
        if (!div.childNodes.length) div.append(document.createTextNode(' '));
        // **この行は折り返しの続きか。** 画面の行は桁で切った升目で、長い1行は
        // 何行にもなって並ぶ。印が無いと、ここから拾った文字列は画面の桁で
        // 切られた形になる（`shellSelectionText` が読む）。
        if (screen.wrapped && screen.wrapped[row]) div.dataset.wrap = '1';
        frag.append(div);
    });
    node.replaceChildren(frag);
}

function styled(run, text) {
    const span = document.createElement('span');
    span.textContent = text;
    if (run.f) span.style.color = run.f.startsWith('c') ? `var(--${run.f})` : run.f;
    if (run.b) span.style.background = run.b.startsWith('c') ? `var(--${run.b})` : run.b;
    if (run.bold) span.style.fontWeight = '600';
    if (run.it) span.style.fontStyle = 'italic';
    if (run.ul) span.style.textDecoration = 'underline';
    if (run.inv) span.classList.add('inv');
    return span;
}

/// What a key means to a shell.
///
/// Not a lookup table of everything — the printable characters are themselves,
/// and only the ones that are not a character need naming. Ctrl+letter is the
/// arithmetic it has always been: the letter's position in the alphabet.
function shellBytes(e) {
    const k = e.key;
    // The input method's own keys are the input method's.
    //
    // On a Japanese Windows keyboard **Alt+` is how you turn 全角/半角 on and
    // off**, and `半角/全角` is the same switch under its own key. Both were
    // taken here — Alt+backtick became the two bytes `ESC` `` ` `` and went
    // to the shell, so the IME never saw it and the switch appeared dead.
    //
    // `null` rather than an encoding: the caller leaves the browser default
    // alone for an unencodable key, which is exactly what handing a key back
    // to Windows means.
    // **`e.key` では当たらない。** 日本語キーボードの `半角/全角` は
    // `Backquote` の位置にあり、`key` は環境によって `Zenkaku` だったり
    // `Process` だったり `Unidentified` だったりする。Alt+` も、JIS では
    // バッククォート自体が別の位置にあるので `key === '`'` で待っていても
    // 来ない。**物理位置で見る。** ただし修飾なしの `Backquote` は US 配列で
    // ただのバッククォートなので、決して飲み込まない。
    const imeNamed = ['Zenkaku', 'Hankaku', 'ZenkakuHankaku', 'KanjiMode',
                      'Convert', 'NonConvert', 'Eisu', 'Kana', 'KanaMode'];
    if (imeNamed.includes(k)) return null;
    if (e.code === 'Backquote'
        && (e.altKey || imeNamed.includes(k) || k === 'Process' || k === 'Unidentified')) {
        return null;
    }
    if (e.altKey && k === '@') return null;
    // **ここだけは Ctrl のままである。** シェルの Ctrl は端末の制御文字で、
    // Ctrl+C は SIGINT。Mac の ⌘C は「コピー」で、名前が同じでも別のもの
    // なので、`mod()` で一緒にしてはいけない。
    if (e.ctrlKey && k.length === 1) {
        const up = k.toUpperCase();
        if (up >= 'A' && up <= 'Z') return String.fromCharCode(up.charCodeAt(0) - 64);
    }
    const named = {
        Enter: '\r', Tab: '\t', Backspace: '\x7f', Escape: '\x1b',
        ArrowUp: '\x1b[A', ArrowDown: '\x1b[B', ArrowRight: '\x1b[C', ArrowLeft: '\x1b[D',
        Home: '\x1b[H', End: '\x1b[F', Delete: '\x1b[3~',
        PageUp: '\x1b[5~', PageDown: '\x1b[6~',
    };
    if (named[k]) return named[k];
    if (k.length === 1) return e.altKey ? `\x1b${k}` : k;
    return null;
}

/// Select text in the shell with the mouse; it is on the clipboard the
/// moment the button comes up. The terminal build's gesture — a terminal
/// where selecting is copying is a terminal you never reach for Cmd+C in.
document.addEventListener('mouseup', () => {
    if (!term.on) return;
    const sel = window.getSelection();
    if (!sel || sel.isCollapsed) return;
    if (!el.sPanes.contains(sel.anchorNode)) return;
    const text = shellSelectionText();
    if (!text.trim()) return;
    navigator.clipboard.writeText(text);
    say(tr(`${text.length} characters copied`, `${text.length} 文字をコピー`));
});

/// シェルで選んだところを、**画面の形ではなく元の文**にして返す。
///
/// 端末の画面は桁で区切った升目なので、`selection.toString()` は見たままを
/// 返す。長い1行は画面の桁で切られ、改行が挿し込まれ、短い行は右端まで
/// 空白で埋まっている。測ると、600 字の1行が `[149,149,149,149,4]` の
/// 5つに割れて戻った。字は1つも失われていないが、拾った経路や
/// SQL を他所へ貼ると切れた形で届く。「コピーすると文字がロストする」の
/// 正体はこれだった。
///
/// 直し方は端末が昔からやっていることと同じ: **折り返しの続きは改行なしで
/// つなぎ、折り返していない行の行末の空白は落とす**。続きかどうかはエンジンが
/// `vt100` から持ってきて（`row_wrapped`）、行に印として付けてある。
///
/// 行ごとに選択範囲と重ねて取るのは、途中から途中までを選んだときのためである。
/// 行まるごとで読むと、選んでいない前後まで付いてくる。
function shellSelectionText() {
    const sel = window.getSelection();
    if (!sel || sel.isCollapsed || sel.rangeCount === 0) return '';
    if (!el.sPanes.contains(sel.anchorNode)) return '';
    const range = sel.getRangeAt(0);
    const rows = [...el.sPanes.querySelectorAll('.sgrid > div')];
    const out = [];
    for (const div of rows) {
        const whole = document.createRange();
        whole.selectNodeContents(div);
        // 重なっていない行は飛ばす。
        if (range.compareBoundaryPoints(Range.END_TO_START, whole) >= 0) continue;
        if (range.compareBoundaryPoints(Range.START_TO_END, whole) <= 0) continue;
        const part = whole.cloneRange();
        if (range.compareBoundaryPoints(Range.START_TO_START, part) > 0) {
            part.setStart(range.startContainer, range.startOffset);
        }
        if (range.compareBoundaryPoints(Range.END_TO_END, part) < 0) {
            part.setEnd(range.endContainer, range.endOffset);
        }
        // 折り返している行は右端まで中身なので、空白を落とさない。落とすと、
        // 続きとつないだ境目で本物の空白が消える。
        const wrap = div.dataset.wrap === '1';
        out.push({ text: wrap ? part.toString() : part.toString().replace(/[ \t]+$/, ''), wrap });
    }
    if (!out.length) return sel.toString();
    return out.map((r, i) => (i === out.length - 1 || r.wrap ? r.text : `${r.text}\n`)).join('');
}

/// Is there a selection standing inside the shell panel?
function shellHasSelection() {
    const sel = window.getSelection();
    return !!(sel && !sel.isCollapsed && el.sPanes.contains(sel.anchorNode));
}

/// Grow the shell's selection by one character (`Shift+←` / `Shift+→`).
///
/// Starts collapsed at the **end** of the focused pane when there is nothing
/// to grow — that is where the prompt is, so `Shift+←` walks back into the
/// output rather than into empty space below it.
function extendShellSelection(forward) {
    const sel = window.getSelection();
    if (!sel) return;
    if (!shellHasSelection()) {
        const pane = el.sPanes.querySelector('.sgrid.on') || el.sPanes.querySelector('.sgrid');
        if (!pane) return;
        const r = document.createRange();
        r.selectNodeContents(pane);
        r.collapse(false);
        sel.removeAllRanges();
        sel.addRange(r);
    }
    // `modify` is what a browser runs for Shift+Arrow in editable text; the
    // panel is not editable, so it has to be asked for by name. It handles the
    // line wrapping itself.
    sel.modify('extend', forward ? 'forward' : 'backward', 'character');
    say(tr('selecting. Ctrl+C copies, Esc clears', '選択中。Ctrl+C でコピー、Esc で解除'));
}

/// The selection in the shell, onto the clipboard.
function shellCopy() {
    const text = shellSelectionText();
    if (!text) {
        say(tr('nothing selected. drag to select, or use the menu to interrupt',
               '選択がありません。ドラッグで選ぶか、メニューから中断できます'), true);
        return;
    }
    navigator.clipboard.writeText(text);
    say(tr(`${text.length} characters copied`, `${text.length} 文字をコピー`));
}

/// The clipboard, into the shell.
async function shellPaste() {
    const text = await navigator.clipboard.readText().catch(() => '');
    if (!text) {
        say(tr('the clipboard is empty', 'クリップボードが空です'), true);
        return;
    }
    await ask('shellinput', { text });
}

document.addEventListener('keydown', (e) => {
    if (!el.ask.hidden) return;
    if (!term.on || !term.focused) return;
    // **Ctrl+C / X / V are the clipboard here, not control characters.**
    //
 // 「Shell パネルで Ctrl+c/x/v などの Ctrl シリーズを許可して
    // ほしい。デフォルトの Ctrl+C のキャンセルは右クリックおよび Shift+Enter
    // で表示できる中に含めて」. So the interrupt moved to the menu and these
    // three do what they do everywhere else in the window.
    //
    // **Only these three.** Ctrl+A is the start of the line, Ctrl+R is the
    // history, Ctrl+U throws the line away — a shell without them is not a
    // shell, and none of them is what anybody means by 「Ctrl シリーズ」.
    //
    // Nothing can be cut out of what has already scrolled past, so Ctrl+X
    // copies. Silently doing nothing would be worse; pretending to cut and
    // leaving the text there would be worse still.
    if (e.ctrlKey && !e.altKey && !e.metaKey && /^[cxvCXV]$/.test(e.key)) {
        e.stopPropagation();
        e.preventDefault();
        if (e.key.toLowerCase() === 'v') shellPaste();
        else shellCopy();
        return;
    }
    // **Shift+← / Shift+→ select, from the keyboard.**
    //
    // The shell could only be selected by dragging, which is fine when the
    // hand is already on the mouse and useless when it is not — and what gets
    // selected out of a shell is usually a path or an error message, which is
    // to say something you have just been reading with your hands on the keys.
    //
    // Here the panel is HTML rather than a grid of cells, so this is the
    // browser's own selection: `Selection.modify` extends it a character at a
    // time, and wraps across lines by itself. With nothing selected yet it
    // starts collapsed at the end of the focused pane — where the prompt is,
    // and where the eye is — so `Shift+←` walks back through the output, the
    // same as in the terminal build. `Ctrl+C` copies it, through the same
    // `shellCopy` a drag uses.
    if (e.shiftKey && !e.ctrlKey && !e.altKey && !e.metaKey
        && (e.key === 'ArrowLeft' || e.key === 'ArrowRight')) {
        e.stopPropagation();
        e.preventDefault();
        extendShellSelection(e.key === 'ArrowRight');
        return;
    }
    // Esc drops a standing selection first and stays here. Everywhere else in
    // cian Esc cancels the innermost thing, and leaving the shell *and*
    // clearing the highlight on one press would leave no way to abandon a
    // selection except by going somewhere.
    if (e.key === 'Escape' && shellHasSelection()) {
        e.stopPropagation();
        e.preventDefault();
        window.getSelection().removeAllRanges();
        say(tr('selection cleared', '選択を解除しました'));
        return;
    }
    // Esc hands the keys back to the files. A shell wants Esc too — vi lives
    // in one — so it is the one key that has to be pressed twice to reach it,
    // the same bargain the terminal build makes.
    if (e.key === 'Escape' && !escTwice()) {
        e.stopPropagation();
        e.preventDefault();
        blurShell();
        return;
    }
    // The panel's own keys, before the shell's. F-keys are cian's here for
    // the same reason they are in the terminal build: a shell almost never
    // wants them, and a panel with no way to open a second tab is a panel you
    // leave to run one thing.
    // The menu. In a shell `:` is a character, so this is the only way to
    // cian's command line from here — which is exactly why cian-tui puts
    // `コマンド入力` at the top of the shell menu and advertises `S-Enter` on
    // the shell's hint row. The window advertised it too, on the *file* row,
    // and had it nowhere: from the shell the menu was right-click only.
    if (e.key === 'Enter' && e.shiftKey) {
        e.stopPropagation();
        e.preventDefault();
        openMenu(CONTEXT);
        return;
    }
    if (e.key === 'F9' && !e.shiftKey) { e.stopPropagation(); e.preventDefault(); shellTab(); return; }
    if (e.key === 'F12' && e.shiftKey) {
        e.stopPropagation();
        e.preventDefault();
        ask('shellpanezoom', {}).then((r) => {
            if (!r) return;
            takeShell(r);
            say(r.zoom ? tr('this pane only (Shift+F12 comes back)', 'このペインだけを表示（Shift+F12 で戻る）') : tr('back to the split', '分割に戻しました'));
        });
        return;
    }
    if (e.key === 'F12') {
        e.stopPropagation();
        e.preventDefault();
        zoomFocused();
        return;
    }
    // **F11 もウィンドウの話である。** F12 はここに書いてあったのに F11 は無く、シェルに
    // キーがあるあいだ全画面にできなかった。そのまま子プロセスへ流れて
 // いた。ウィンドウそのものを動かすキーは、どちらのペインに
    // キーがあっても同じように動くのが筋である。
    if (e.key === 'F11') {
        e.stopPropagation();
        e.preventDefault();
        cmdFullscreen();
        return;
    }
    if (e.key === 'F10' && !e.shiftKey) { e.stopPropagation(); e.preventDefault(); shellCloseTab(); return; }
    // The terminal build's three: split, split the other way, close the pane.
    if (e.shiftKey && (e.key === 'F8' || e.key === 'F9' || e.key === 'F10')) {
        e.stopPropagation();
        e.preventDefault();
        if (e.key === 'F10') closePane();
        else splitShell(e.key === 'F9');
        return;
    }
    // **Ctrl+Q は中断。** `Ctrl+C` をコピーに割り当てた人は、走っているものを
 // 止める手が右クリックのメニューしか無くなる。
    // 送るのは `Ctrl+C` と同じ `\x03`：シェルにとっては同じ1バイトで、
    // 端末が持つ「止めろ」はこれひとつ。
    //
    // 端末の流れ制御（XOFF/XON）の `Ctrl+Q` は、ここで止めるので届かない。
    // `Ctrl+S` を送って画面を止める手段がそもそも無い（下で同時入力に使って
    // いる）ので、対になる `Ctrl+Q` も要らない。
    if (e.key === 'q' && mod(e) && !e.shiftKey) {
        e.stopPropagation();
        e.preventDefault();
        ask('shellinput', { text: '\x03' });
        say(tr('interrupt sent (Ctrl+C)', '中断を送りました（Ctrl+C）'));
        return;
    }
    // Ctrl+S here is not save — there is nothing to save in a shell — it is
    // "say this to all of them", which is what splits are for.
    if (e.key === 's' && mod(e)) {
        e.stopPropagation();
        e.preventDefault();
        ask('shellsync', {}).then((r) => {
            if (!r) return;
            takeShell(r);
            say(r.sync ? tr('sync: every pane', 'シンクロ入力: 全ペインに送ります') : tr('sync stopped', 'シンクロ入力を止めました'));
        });
        return;
    }
    // Ctrl+Shift+arrow drags the border the focused pane sits against.
    //
    // **Through `resizeSplit`, not past it.** This handler is on `document`
    // in the *capture* phase, so its `stopPropagation` keeps the event from
    // ever reaching the listing's bubble handler — where the same key lives.
    // Written out again here, it was the half of the rule without the
    // fallback, and in a shell with no inner split the key did nothing at all.
    if (mod(e) && e.shiftKey && e.key.startsWith('Arrow')) {
        e.stopPropagation();
        e.preventDefault();
        resizeSplit(e.key);
        return;
    }
    // F1-F8 go straight to a tab; the pane keys are the Shift ones.
    if (/^F[1-8]$/.test(e.key) && !e.shiftKey && !mod(e)) {
        e.stopPropagation();
        e.preventDefault();
        goTabOfShell(Number(e.key.slice(1)) - 1);
        return;
    }
    if (e.shiftKey && (e.key === 'F1' || e.key === 'F2')) {
        e.stopPropagation();
        e.preventDefault();
        ask('shellfocus', { step: e.key === 'F1' ? -1 : 1 }).then((r) => r && takeShell(r));
        return;
    }
    if (e.key === 'F1' || e.key === 'F2') {
        e.stopPropagation();
        e.preventDefault();
        shellGo({ step: e.key === 'F1' ? -1 : 1 });
        return;
    }
    // Scrolling back through what has gone past, rather than into the shell.
    if (e.shiftKey && (e.key === 'PageUp' || e.key === 'PageDown')) {
        e.stopPropagation();
        e.preventDefault();
        // Positive goes *back* through the history (cian-pty `scroll_back`,
        // and cian-tui passes `page` for PageUp). This had the sign the other
        // way round, so Shift+PageUp asked to go forward from the live end —
        // clamped at zero, a no-op. The panel's scrollback has never been
        // reachable from this window.
        scrollShell(e.key === 'PageUp' ? term.rows : -term.rows);
        return;
    }
    const bytes = shellBytes(e);
    if (bytes === null) {
        // A key the shell cannot encode still must not fall through to the
        // listing — F3 used to open the viewer over a shell being typed in.
        // Propagation stops; **the browser default is left alone**, which is
        // how the input method's own switch (Alt+` and 半角/全角) reaches
        // Windows rather than being typed into the shell.
        e.stopPropagation();
        return;
    }
    e.stopPropagation();
    e.preventDefault();
    ask('shellinput', { text: bytes });
}, true);

/// Two Escs in quick succession go through to the shell; one comes back to the
/// files. Anything else in between resets it.
let lastEsc = 0;
function escTwice() {
    const now = performance.now();
    const twice = now - lastEsc < 500;
    lastEsc = twice ? 0 : now;
    return twice;
}

async function scrollShell(lines) {
    const r = await ask('shellscroll', { lines });
    if (!r) return;
    takeShell(r);
    // Where you are in the history, said as cian-tui says it — a panel
    // showing old output with no sign that it is old is a panel you think
    // has stopped.
    const back = r.panes && r.panes.find((p) => p.focused);
    const at = back && back.screen ? back.screen.scrollback : 0;
    say(at ? tr(`${at} lines back. typing returns to the end`, `${at} 行さかのぼり中。何か入力すると戻ります`) : tr('at the newest output', '最新の出力'));
}
