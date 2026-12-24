'use strict';
// シェルのコマンド・描画・選択とコピー・キーを処理する。

/// `:shellname` で、今のシェルのタブに名前を付ける。名前を空にすると、番号の表示に戻る。
async function cmdShellName(name) {
    if (!needShell()) return;
    const now = (term.names || [])[term.tab] || '';
    // 引数を省いた場合は `''` が届くため、空文字なら名前を入力させる。
    const want = name ? name : await askFor(tr('a name for this shell', 'このシェルの名前'), now);
    if (want === null) return;
    const r = await ask('shellrename', { name: want.trim() });
    if (!r) return;
    // タブの列は takeShell がペインを配置し直すときに描く。drawShell() を直接呼ぶと、画面の無い状態で描くためである。
    takeShell(r);
    say(want.trim() ? tr(`shell ${term.tab + 1}: ${want.trim()}`, `シェル ${term.tab + 1}: ${want.trim()}`) : tr('the name is gone', '名前を外しました'));
}

/// 今のシェルのペインを、同時入力の対象に加える、または外す。
/// 1つも選んでいない場合は全ペインが対象のため、最初に選んだペインで対象が1つに絞られることを伝える。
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
            // init.lua で `confirm = true` を指定したコマンドは、シェルへ送る前に確認を出す。
            if (row.confirm && !await confirm(tr(`Run ${row.label}`, `${row.label} を実行します`), row.cmd)) {
                say(tr('stopped', 'やめました'));
                return;
            }
            if (!term.on) await openShell();
            await ask('shellinput', { text: row.cmd + (row.enter ? '\n' : '') });
            setShellFocus(true);
            say(row.enter ? tr(`ran ${row.label}`, `${row.label} を実行`) : tr(`${row.label} is at the prompt. Enter runs it`, `${row.label} を入力しました。Enter で実行`));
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

/// シェルのペインを1つ閉じる。引数が無い場合はフォーカスのあるペイン、ある場合は終わったシェルのペインである。
/// 利用者が閉じる場合は確認を出す（端末版と同じ）。ペインで動いているプログラムを誤って止めないためである。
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

/// シェルのタブを、分割したペインごと閉じる。F10 は F9 の隣のため、閉じる前に確認を出す（端末版と同じ）。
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
    // 表示していないタブのペインも動き続け、画面を送ってくる。描く先の枠が無い場合は描かない。
    // 描くと、別のタブの出力が表示中のタブに重なるためである。
    const node = into || el.sPanes.querySelector(`.sgrid[data-id="${screen.id}"]`);
    if (!node) return;
    if (screen.id === term.showing) {
        term.rows = screen.rows;
        term.cols = screen.cols;
        // エンジンが送った最後のカーソルの桁を `term.at` に記録する。
        // `drive.js` が、`.cur` の手前の桁数と `term.at` を比べ、桁と字数の取り違えを検出する。
        term.at = { row: screen.cursor.row, col: screen.cursor.col };
        // タブの列を、端末版と同じ表記で、タブが1つの場合も描く。F9 でタブを増やせることを利用者が知るためである。
        el.sTabs.replaceChildren(...Array.from({ length: Math.max(1, term.tabs) }, (_, i) => {
            const t = document.createElement('span');
            // 名前があるタブは名前で表示する。`shell 1..4` のままでは、タブを開かないと区別できないためである。
            const name = (term.names || [])[i];
            t.textContent = name || `shell ${i + 1}`;
            t.title = name ? `${name}（shell ${i + 1}）` : `shell ${i + 1}`;
            if (i === term.tab) t.className = 'on';
            t.addEventListener('mousedown', () => goTabOfShell(i));
            // タブをダブルクリックすると、名前を変更する。
            t.addEventListener('dblclick', () => { goTabOfShell(i); cmdShellName(); });
            return t;
        }));
        // シェルが設定したタイトル（`user@host: cwd` など）を表示する。
        el.sTitle.textContent = screen.title || '';
        el.sAbout.textContent = `${screen.cols}×${screen.rows}`
            + (screen.scrollback ? tr(`   ↑ ${screen.scrollback} lines back`, `   ↑ ${screen.scrollback} 行戻っています`) : '');
    }
    const frag = document.createDocumentFragment();
    screen.lines.forEach((runs, row) => {
        const div = document.createElement('div');
        // カーソルは、カーソルの位置の連なり（同じ見た目のセルの並び）を分けて描く。
        // 位置は `text.length` ではなく、`cellWidth` で端末の桁（全角は2桁）として数える。エンジンが桁で数えるためである。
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
            // カーソルの桁にある字を探す。`[...text]` は符号点ごとに回すため、代用対（絵文字など）も1字として扱う。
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
        // 折り返しの続きの行に印を付ける。`shellSelectionText` が印を読み、コピーした文から折り返しの改行を除く。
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

/// キーを、シェルへ送るバイト列にする。印字できる文字はそのまま送り、Ctrl+英字はアルファベットの順番の制御文字にする。
function shellBytes(e) {
    const k = e.key;
    // IME の切り替えのキー（`半角/全角`・Alt+`）は null を返し、ブラウザーの既定の動作に任せる。シェルへ送ると IME が切り替わらないためである。
    // `e.key` は環境で値が変わるため、物理位置（`Backquote`）で調べる。修飾キーの無い `Backquote` は US 配列の文字のため対象外である。
    const imeNamed = ['Zenkaku', 'Hankaku', 'ZenkakuHankaku', 'KanjiMode',
                      'Convert', 'NonConvert', 'Eisu', 'Kana', 'KanaMode'];
    if (imeNamed.includes(k)) return null;
    if (e.code === 'Backquote'
        && (e.altKey || imeNamed.includes(k) || k === 'Process' || k === 'Unidentified')) {
        return null;
    }
    if (e.altKey && k === '@') return null;
    // シェルの Ctrl は `mod()` で ⌘ と同じに扱わない。Ctrl+C は SIGINT で、Mac の ⌘C はコピーのため、別のキーである。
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

/// シェルの文字をマウスで選び、ボタンを離した時点でクリップボードへコピーする（端末版と同じ）。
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

/// シェルで選んだ範囲を、画面の行ではなく元の文として返す。折り返しの続きは改行なしでつなぎ、折り返していない行は行末の空白を除く。
/// `selection.toString()` は画面の桁で切った形を返し、別の場所へ貼り付けると長い1行が途中で切れるためである。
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
        // 選択範囲に含まれない行は飛ばす。
        if (range.compareBoundaryPoints(Range.END_TO_START, whole) >= 0) continue;
        if (range.compareBoundaryPoints(Range.START_TO_END, whole) <= 0) continue;
        const part = whole.cloneRange();
        if (range.compareBoundaryPoints(Range.START_TO_START, part) > 0) {
            part.setStart(range.startContainer, range.startOffset);
        }
        if (range.compareBoundaryPoints(Range.END_TO_END, part) < 0) {
            part.setEnd(range.endContainer, range.endOffset);
        }
        // 折り返している行は右端までが中身のため、行末の空白を残す。
        // 除くと、続きの行とつないだときに、元からある空白が消えるためである。
        const wrap = div.dataset.wrap === '1';
        out.push({ text: wrap ? part.toString() : part.toString().replace(/[ \t]+$/, ''), wrap });
    }
    if (!out.length) return sel.toString();
    return out.map((r, i) => (i === out.length - 1 || r.wrap ? r.text : `${r.text}\n`)).join('');
}

/// シェルのパネルの中に選択範囲があるかを返す。
function shellHasSelection() {
    const sel = window.getSelection();
    return !!(sel && !sel.isCollapsed && el.sPanes.contains(sel.anchorNode));
}

/// `Shift+←` / `Shift+→` で、シェルの選択範囲を1字ずつ広げる。
/// 選択が無い場合は、フォーカスのあるペインの末尾（プロンプトの位置）から始める。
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
    // パネルは編集できる要素ではないため、`Selection.modify` で選択範囲を広げる。行の折り返しは `modify` が扱う。
    sel.modify('extend', forward ? 'forward' : 'backward', 'character');
    say(tr('selecting. Ctrl+C copies, Esc clears', '選択中です。Ctrl+C でコピー、Esc で解除できます'));
}

/// シェルの選択範囲をクリップボードへコピーする。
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

/// クリップボードの文字をシェルへ貼り付ける。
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
    // 一覧やメニューが処理したキーは送らない。選んだ項目がシェルへフォーカスを移すと、選択の Enter がシェルにも入力されるためである。
    if (e.defaultPrevented) return;
    // Ctrl+C / X / V は制御文字ではなくクリップボードの操作にする（利用者の依頼）。中断は右クリックと Shift+Enter のメニューに置く。
    // 対象は C・X・V の3つだけである。流れた出力は切り取れないため、Ctrl+X はコピーとして扱う。
    if (e.ctrlKey && !e.altKey && !e.metaKey && /^[cxvCXV]$/.test(e.key)) {
        e.stopPropagation();
        e.preventDefault();
        if (e.key.toLowerCase() === 'v') shellPaste();
        else shellCopy();
        return;
    }
    // `Shift+←` / `Shift+→` で、キーボードからシェルの文字を選ぶ（端末版と同じ）。コピーは `Ctrl+C` で、マウスと同じ `shellCopy` を使う。
    if (e.shiftKey && !e.ctrlKey && !e.altKey && !e.metaKey
        && (e.key === 'ArrowLeft' || e.key === 'ArrowRight')) {
        e.stopPropagation();
        e.preventDefault();
        extendShellSelection(e.key === 'ArrowRight');
        return;
    }
    // 選択範囲がある場合の Esc は、選択を解除するだけで、シェルのパネルに留まる。
    if (e.key === 'Escape' && shellHasSelection()) {
        e.stopPropagation();
        e.preventDefault();
        window.getSelection().removeAllRanges();
        say(tr('selection cleared', '選択を解除しました'));
        return;
    }
    // Esc でキー入力をファイルの一覧へ戻す。シェルへ Esc を送るには2回続けて押下する（端末版と同じ）。vi などが Esc を使うためである。
    if (e.key === 'Escape' && !escTwice()) {
        e.stopPropagation();
        e.preventDefault();
        blurShell();
        return;
    }
    // パネルのキーを、シェルより先に扱う。Shift+Enter でメニューを開く（端末版と同じ）。
    // シェルでは `:` が文字のため、シェルから cian のコマンド入力へ移る手段は Shift+Enter のメニューだけである。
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
    // F11 は、シェルにキー入力がある場合もウィンドウを全画面にする。ウィンドウを動かすキーは、どの画面にフォーカスがあっても同じに動作させる。
    if (e.key === 'F11') {
        e.stopPropagation();
        e.preventDefault();
        cmdFullscreen();
        return;
    }
    if (e.key === 'F10' && !e.shiftKey) { e.stopPropagation(); e.preventDefault(); shellCloseTab(); return; }
    // 端末版と同じ3つのキー（分割・逆向きの分割・ペインを閉じる）を扱う。
    if (e.shiftKey && (e.key === 'F8' || e.key === 'F9' || e.key === 'F10')) {
        e.stopPropagation();
        e.preventDefault();
        if (e.key === 'F10') closePane();
        else splitShell(e.key === 'F9');
        return;
    }
    // Ctrl+Q で、シェルに中断（`\x03`、Ctrl+C と同じ1バイト）を送る。Ctrl+C をコピーに割り当てたためである。
    // 端末の流れ制御（XON）の Ctrl+Q は送らない。対になる Ctrl+S を同時入力に使っており、画面を止める手段が無いためである。
    if (e.key === 'q' && mod(e) && !e.shiftKey) {
        e.stopPropagation();
        e.preventDefault();
        ask('shellinput', { text: '\x03' });
        say(tr('interrupt sent (Ctrl+C)', '中断を送りました（Ctrl+C）'));
        return;
    }
    // シェルの Ctrl+S は保存ではなく、分割したすべてのペインへ同時に入力するかを切り替える。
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
    // Ctrl+Shift+矢印で、フォーカスのあるペインの境目を動かす。`resizeSplit` を通し、内側の分割が無い場合の処理も共通にする。
    // シェルのキーのハンドラはキャプチャで登録しており、止めたイベントは一覧の側の同じキーの処理へ届かない。
    if (mod(e) && e.shiftKey && e.key.startsWith('Arrow')) {
        e.stopPropagation();
        e.preventDefault();
        resizeSplit(e.key);
        return;
    }
    // F1〜F8 で、押下した番号のタブへ移る。ペインの操作は Shift 付きのキーである。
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
    // Shift+PageUp / PageDown で、シェルへ送らずに流れた出力を遡る。
    if (e.shiftKey && (e.key === 'PageUp' || e.key === 'PageDown')) {
        e.stopPropagation();
        e.preventDefault();
        // 正の値で履歴を遡る（cian-pty の `scroll_back` と同じ向き）。
        scrollShell(e.key === 'PageUp' ? term.rows : -term.rows);
        return;
    }
    const bytes = shellBytes(e);
    if (bytes === null) {
        // シェルが変換できないキーも、一覧へは渡さない。ブラウザーの既定の動作は止めず、IME の切り替えのキーを OS へ届ける。
        e.stopPropagation();
        return;
    }
    e.stopPropagation();
    e.preventDefault();
    ask('shellinput', { text: bytes });
}, true);

/// Esc を短い間に2回押下すると、シェルへ Esc を送る。1回なら、キー入力をファイルの一覧へ戻す。間に別のキーを押下すると数え直す。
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
    // 履歴を遡っている位置を、端末版と同じ表記で表示する。古い出力を見ていることを利用者が分かるようにするためである。
    const back = r.panes && r.panes.find((p) => p.focused);
    const at = back && back.screen ? back.screen.scrollback : 0;
    say(at ? tr(`${at} lines back. typing returns to the end`, `${at} 行前の出力を表示中です。何か入力すると最新に戻ります`) : tr('at the newest output', '最新の出力'));
}
