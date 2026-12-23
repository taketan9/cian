'use strict';
// 操作の一覧と、init.lua のキー割当の読み込みと、一覧のキーの処理を定義する。

/// `cian.set_keymap` が受け付ける動作の名前と、ウィンドウ版の処理の対応である。端末版も同じ init.lua から同じ名前を読む。
/// `unbind` は何もしない動作で、キーの既定の動作を止めるために使う。
const ACTIONS = {
    cursor_down: () => move(1),
    cursor_up: () => move(-1),
    cursor_top: () => jumpTo(0),
    cursor_bottom: () => jumpTo(state[state.focus].entries.length - 1),
    page_up: () => move(-20),
    page_down: () => move(20),
    parent: () => parent(),
    enter: () => enter(),
    quit: () => cmdQuit(),
    search: () => searchHere(),
    search_next: () => hopHere(1),
    search_prev: () => hopHere(-1),
    history: () => cmdHistory(),
    shortcuts: () => cmdShortcuts(),
    copy: () => operate('copy'),
    move: () => operate('move'),
    paste: () => paste(),
    cut: () => hold('cut'),
    delete: () => operate('delete'),
    rename: () => rename(),
    new_file: () => create(false),
    new_dir: () => create(true),
    open_other: () => openOut(),
    open_other_tab: () => tabNew(),
    sync_from_other: () => syncPane(true),
    sync_to_other: () => syncPane(false),
    // Ctrl+Enter は、フォルダなら反対ペインで、ファイルなら OS の関連付けで開く（端末版と同じ）。2つの名前が同じ関数を呼ぶ。
    open_external: () => openOut(),
    copy_path: () => copyPaths(),
    copy_file_ref: () => clipFiles(),
    mark_down: () => mark(false),
    mark_up: () => mark(false, -1),
    invert_marks: () => invert(),
    select_all: () => mark(true),
    visual: () => startVisual(),
    command: () => commandLine(),
    filter: () => startFilter(),
    find_recursive: () => runCommand(findCommand('find'), ''),
    grep_recursive: () => runCommand(findCommand('grep'), ''),
    sort: () => openMenu(SORT_MENU),
    jump_path: () => goToPath(),
    view: () => lookInsideAll(),
    diff: () => cmdCompare(),
    refresh: () => reread(),
    menu: () => openMenu(CONTEXT),
    ssh: () => cmdSshPicker(),
    new_tab: () => tabNew(),
    close_tab: () => tabClose(),
    manual: () => openHelp(),
    unbind: () => {},
};

/// init.lua が割り当てたキーを、keydown の綴り（"ctrl+alt+x"）で引けるように持つ。
const bound = new Map();

/// `cian.set_keymap("alt+g", …)` の指定を、keydown が作る綴りに変える。規則は端末版と同じで、修飾キーを先に並べる。
/// `shift` は修飾キーとして持たず、大文字に含める。端末が送る文字と同じ形にするためである。
function keySpec(spec) {
    const parts = String(spec).trim().split('+');
    let key = parts.pop();
    if (!key || [...key].length !== 1) return null;
    let ctrl = false;
    let alt = false;
    for (const m of parts) {
        const w = m.trim().toLowerCase();
        if (w === 'ctrl' || w === 'control' || w === 'c') ctrl = true;
        else if (w === 'alt' || w === 'opt' || w === 'option' || w === 'meta' || w === 'm') alt = true;
        else if (w === 'shift' || w === 's') key = key.toUpperCase();
        else return null;
    }
    return (ctrl ? 'ctrl+' : '') + (alt ? 'alt+' : '') + key;
}

/// Ctrl と ⌘ を同じ修飾キーとして扱う。Windows の Ctrl+C と Mac の ⌘C は、同じキーの別の名前のためである。
/// シェルのパネルだけは `shellBytes` が `ctrlKey` だけを読む。シェルの Ctrl は端末の制御文字（Ctrl+C は SIGINT）のためである。
function mod(e) {
    return e.ctrlKey || e.metaKey;
}

/// キーの表示名を返す。Mac では `Ctrl+` を `⌘` と表示し、Windows では `Ctrl+` のまま表示する。キーボードに書いてある文字に合わせるためである。
const MAC = navigator.platform.startsWith('Mac');
function keyLabel(k) {
    return MAC ? String(k).replace(/Ctrl\+/g, '⌘') : String(k);
}

function pressSpec(e) {
    return (e.ctrlKey || e.metaKey ? 'ctrl+' : '') + (e.altKey ? 'alt+' : '') + e.key;
}

/// `:key` で、どの画面にいても、届いたキーを表示する。エディタやシェルでも、押しても何も起きないキーを調べられるようにする。
/// 同じ要素の capture は登録順に呼ばれるため、ビューアとシェルより先に読み込むファイルで登録する。
document.addEventListener('keydown', (e) => {
    if (!keyEcho.on) return;
    // 調べたキーは、ほかの処理に渡さない。試すキーの多くは切り取りや削除をする組み合わせで、表示と同時にファイルを消さないためである。
    if (e.key === 'Escape') { toggleKeyEcho(); return; }
    e.stopImmediatePropagation();
    e.preventDefault();
    const bits = [
        e.ctrlKey && 'Ctrl', e.altKey && 'Alt', e.shiftKey && 'Shift', e.metaKey && 'Meta',
    ].filter(Boolean);
    // キーを押した場所と、その場所のパネルの状態（vim のキー操作か、挿入モードか）も表示する。
    // 同じキーでも場所と状態で扱いが変わり、キーだけでは原因が分からないためである。
    let where;
    if (viewerHasKeys()) {
        // `tr()` をテンプレート文字列の中に書かない。外側の文字列が日本語を含む1つの文字列に見え、`scripts/i18n.py` が未翻訳と数えるためである。
        const surface = tr('editor', 'エディタ');
        where = `${surface}/${STYLES[style][0]}`;
        if (viewer.vim) where += vimTyping() ? tr('/typing', '/入力中') : tr('/normal', '/ノーマル');
        if (hex.editing) where += tr('/hex', '/16進');
    } else if (term.on && term.focused) {
        where = tr('shell', 'シェル');
    } else {
        where = tr('listing', '一覧');
    }
    say(`[${where}] ${[...bits, e.key].join('+')}   code=${e.code}   keyCode=${e.keyCode}`
        + tr('. Esc stops it', '。Esc で止める'));
}, true);

/// init.lua のキー割当を読み込む。動作の名前やキーが誤っている場合は、理由を表示する。
/// 何もしない割当を警告なしに残すと、利用者が誤った場所を探すためである。
function applyKeymaps(list) {
    bound.clear();
    const bad = [];
    for (const { key, action } of list || []) {
        const spec = keySpec(key);
        if (!spec) { bad.push(tr(`${key} (not a key I can read)`, `${key}（キーとして読めません）`)); continue; }
        if (!ACTIONS[action]) { bad.push(tr(`${action} (no such action)`, `${action}（その名前の動作はありません）`)); continue; }
        bound.set(spec, action);
    }
    keymapErrors = bad;
}

/// キー割当の誤りを、起動時の表示が終わるまで保持する。すぐに表示すると、次のメッセージで消えて読めないためである。
let keymapErrors = [];

document.addEventListener('keydown', (e) => {
    // 「訊いている間、キーボードはその欄のもの」として、一覧のキーを処理しない。
    // `askFor` と `confirm` は後から登録され、一覧のハンドラを止められず、入力欄の Enter で一覧の1件目が開くためである。
    if (!el.ask.hidden) return;
    // 会話のパネルを最初に処理する。会話のパネルは、一覧とビューアの上に開くためである。
    // キーは textarea ではなく `document` の1つのハンドラで受ける。受け取る処理を2つにすると、止める順序が分からなくなるためである。
    if (chat.on) { chatKey(e); return; }
    // 設定画面の表示中は、Esc 以外のキーを入力欄に渡し、一覧の分岐へ回さない。回すと、欄に `j` を入力しただけでカーソルが動く。
    if (settings.on) {
        if (settings.capturing) { captureKey(e); return; }
        if (e.key === 'Escape') { e.preventDefault(); closeSettings(); }
        return;
    }
    // パネルにフォーカスがある間は、一覧のキーを処理しない。パネルを並べて表示していても、フォーカスが一覧にあれば一覧がキーを受け取る。
    // 判定は端末版の `docked_elsewhere`（keys.rs）と同じである。
    if (viewerHasKeys()) return;
    // ペインの一覧が届く前は、キーを処理しない。下の分岐はペインの項目を読み、ペインが null の場合に例外を出すためである。
    if (!state.left || !state.right || !state[state.focus]) return;
    // init.lua の割当を、cian の既定より先に処理する。割り当てたキーで既定の動作も動くと、割当の意味が無くなるためである。
    const mine = bound.get(pressSpec(e));
    if (mine) {
        e.preventDefault();
        e.stopPropagation();
        ACTIONS[mine]();
        return;
    }
    // cian のキーを先に処理し、処理しないキーは Chromium に任せる。Ctrl+C などは Chromium の標準の動作で動く。
    const k = e.key;
    // 修飾キー無しの文字は、すべて !ctrl && !meta で確かめる。確かめないと、Ctrl+D が `d`（削除）として動くためである。
    // 処理しない組み合わせは、末尾の表示に回る。
    const bare = !e.ctrlKey && !e.metaKey;
    // 境界の移動を最初に処理する。後で処理すると、修飾キーを確かめない矢印キーの分岐がカーソルを動かすためである。
    if (mod(e) && e.shiftKey && k.startsWith('Arrow')) resizeSplit(k);
    else if (k === 'ArrowDown' || (k === 'j' && bare)) move(1);
    else if (k === 'ArrowUp' || (k === 'k' && bare)) move(-1);
    else if (k === 'PageDown') move(20);
    else if (k === 'PageUp') move(-20);
    else if (k === 'D' && bare) move(10);
    else if (k === 'U' && bare) move(-10);
    else if (k === 'G' && bare) jumpTo(state[state.focus].entries.length - 1);
    else if (k === 'g' && bare) {
        // `gg` は2回の打鍵で動く。vim と同じく、`g` を1回押下しただけでは何もしない。
        const now = performance.now();
        if (now - lastGG < 1000) { lastGG = 0; jumpTo(0); }
        else lastGG = now;
    }
    else if (k === ' ' && e.shiftKey && bare) mark(false, -1);
    else if (k === 'Home') jumpTo(0);
    else if (k === 'End') jumpTo(state[state.focus].entries.length - 1);
    // Shift+H・Shift+L でペインを移る（端末版と同じ）。
    else if (k === 'H' && bare) focusPane('left');
    else if (k === 'L' && bare) focusPane('right');
    else if (k === 'ArrowLeft' && !e.altKey) focusPane('left');
    else if (k === 'h' && mod(e)) focusPane('left');
    else if (k === 'ArrowRight' && !e.altKey) focusPane('right');
    else if (k === 'l' && mod(e)) focusPane('right');
    // `l` は書庫の中でだけ「入る」として動く。ヒントの行が `Enter/l 入る` と表示するのは書庫の画面だけのためである。
    else if (k === 'l' && bare && state[state.focus].archive) enter();
    // Shift+Tab を Tab より先に処理する。後で処理すると、Tab の分岐が Shift+Tab も受け取るためである。
    else if (k === 'Tab' && e.shiftKey) goTab(state.focus, { step: 1 });
    else if (k === 'Tab') { state.focus = state.focus === 'left' ? 'right' : 'left'; draw('left'); draw('right'); }
    // 修飾キーが最も多い Enter を先に処理する。Ctrl+Shift+Enter を後で処理すると、Ctrl+Enter の分岐が受け取るためである。
    else if (k === 'Enter' && mod(e) && e.shiftKey) cmdSnippets();
    else if (k === 'Enter' && mod(e)) openOut();
    // Shift+Enter を Enter より先に処理する。修飾キー付きのキーは、修飾キー無しのキーより先に確かめる必要があるためである。
    else if (k === 'Enter' && e.shiftKey) openMenu(CONTEXT);
    // ビジュアル選択中の Enter は、選択の確定として先に処理する。ファイルの選択中にディレクトリへ入らないためである。
    else if (k === 'Enter' && visual.on) endVisual(true);
    else if (k === 'Enter') enter();
    else if (k === 'Backspace' && state[state.focus].remote) remoteStep({ up: true });
    else if (k === 'Backspace') parent();
    else if (k === ' ' && bare) mark(false);
    else if (k === 'a' && mod(e)) mark(true);
    // `c` は、現在のペインがサーバーかどうかで、コピーかアップロードかを決める。
    else if (k === 'c' && !e.ctrlKey && !e.metaKey
             && (state.left.remote || state.right.remote)) transfer();
    else if (k === 'c' && !e.ctrlKey && !e.metaKey) operate('copy');
    else if (k === 'm' && bare) {
        // サーバーとの移動は未実装で、`c` でコピーするよう表示する。移動には、ダウンロードの後に元を削除する処理が要るためである。
        if (state[state.focus].remote) say(tr('moving to or from a server is not built yet. use c to copy', 'サーバとの移動には対応していません。c でコピーしてください'), true);
        else operate('move');
    }
    else if (k === 'd' && bare) {
        if (state[state.focus].remote) remoteOp('delete'); else operate('delete');
    }
    else if (k === 'T' && bare) openMenu(TOGGLES);
    else if (k === 'M' && bare) openMenu(CONTEXT);
    // `q` で終了する。端末版と同じく、確認を表示してから終わる（keys.rs）。
    // 1画面の表示では `q` を文字として扱う。頭文字でファイルを探す利用者に、終了を尋ねないためである。
    else if (k === 'q' && bare && !ONE_PANE.includes(viewMode)) cmdQuit();
    else if (k === 'Z' && bare) cmdJump();
    else if (k === 's' && bare) cmdShortcuts();
    else if (k === 'S' && bare) cmdSshPicker();
    else if (k === '@' && bare) cmdMacros();
    else if (k === 'F11') cmdFullscreen();
    else if (k === 'F12') zoomFocused();
    else if ((k === '=' || k === '+') && mod(e)) { setFont(FONT.at + 1); say(tr(`text ${FONT.at}px`, `文字の大きさ ${FONT.at}px`)); }
    else if (k === '-' && mod(e)) { setFont(FONT.at - 1); say(tr(`text ${FONT.at}px`, `文字の大きさ ${FONT.at}px`)); }
    else if (k === '0' && mod(e)) { setFont(baseFont()); say(tr('text back to its base size', '文字の大きさを戻しました')); }
    else if ((k === 't' && bare) || k === 'F9') tabNew();
    // `w` はタブを閉じ、F10 は確認してから閉じる（端末版の keys.rs と同じ）。F キーは誤って押下しやすいためである。
    else if (k === 'w' && bare) tabClose();
    else if (k === 'F10') tabClose(true);
    else if (k === 'F1') goTab(state.focus, { step: -1 });
    else if (k === 'F2') goTab(state.focus, { step: 1 });
    else if (k === 'J' && bare) { if (term.on) { setShellFocus(true); say(tr('shell', 'シェル')); } else openShell(); }
    else if (k === 'r' && bare) {
        if (state[state.focus].remote) remoteOp('rename'); else rename();
    }
    else if (k === 'a' && bare) {
        if (state[state.focus].remote) remoteOp('touch'); else create(false);
    }
    else if (k === 'A' && bare) {
        if (state[state.focus].remote) remoteOp('mkdir'); else create(true);
    }
    // 修飾キー付きの `z` を先に処理する（Ctrl+Z で取り消し、Ctrl+Shift+Z でやり直し）。修飾キー無しの `z` はパスへの移動である。
    // Shift を押していると `Z` が届く場合があるため、大文字と小文字の両方を確かめる。
    else if ((k === 'z' || k === 'Z') && mod(e)) { if (e.shiftKey) redo(); else undo(); }
    else if (k === 'u' && bare) undo();
    else if (k === 'V' && bare) invert();
    else if (k === 'v' && bare) startVisual();
    else if (k === 'o' && bare) syncPane(true);
    else if (k === 'O' && bare) syncPane(false);
    else if (k === 'z' && bare) goToPath();
    else if (k === 'P' && bare) clipFiles();
    else if (k === 'p' && bare) copyPaths();
    else if (k === 'F5') reread();
    else if (k === '?' && bare) openHelp();
    else if (k === 'F3') lookInsideAll();
    else if (k === ':' && bare) commandLine();
    // コマンドのパレットは、端末版と同じく Ctrl+Shift+P・Ctrl+,・C の3つで開く。
    // 修飾キー付きを先に処理する。後で処理すると、`,` が並べ替えを、`P` がファイルのクリップボードを開くためである。
    else if (k === 'P' && e.shiftKey && mod(e)) openPalette();
    else if (k === ',' && mod(e)) openPalette();
    else if (k === 'C' && bare) openPalette();
    // Ctrl+P は、端末版のマニュアルで `//` の別名として書いてある。
    else if (k === 'p' && mod(e) && !e.shiftKey) openFinder();
    // 修飾キー付きを先に処理する。後で処理すると、`f` の分岐が Ctrl+F を受け取るためである。
    else if ((k === 'f' || k === 'g') && mod(e)) runCommand(findCommand('grep'), '');
    else if (k === 'f' && bare) searchHere();
    else if (k === 'F' && bare) runCommand(findCommand('find'), '');
    else if (k === 'n' && bare) hopHere(1);
    else if (k === 'N' && bare) hopHere(-1);
    else if (k === 'b' && bare) cmdBranch();
    else if (k === '=' && bare) cmdCompare();
    else if ((k === 'r' || k === 'y') && mod(e)) redo();
    else if (k === 'h' && bare) cmdHistory();
    else if (k === 'ArrowLeft' && e.altKey) step('back');
    else if (k === 'ArrowRight' && e.altKey) step('forward');
    // サーバーの行はクリップボードに入れない。クリップボードはローカルのパスを持ち、サーバーのパスを貼り付けると存在しないパスになるためである。
    else if ((k === 'c' || k === 'x') && mod(e) && state[state.focus].remote) {
        say(tr('a file on a server cannot be held on the clipboard. use c', 'サーバ上のファイルはクリップボードに入れられません。c で転送してください'), true);
    }
    // サーバーのペインに貼り付けると、記録したファイルをアップロードする。記録したパスはエンジンが持ち、ウィンドウ版には送らない。
    else if (((k === 'v' && mod(e)) || (k === 'y' && bare)) && state[state.focus].remote) {
        uploadHeld();
    }
    else if (k === 'c' && mod(e)) hold('copy');
    else if (k === 'x' && mod(e)) hold('cut');
    else if ((k === 'v' && mod(e)) || (k === 'y' && bare)) paste();
    else if (k === '/' && bare) startFilter();
    else if (k === ',' && bare) openMenu(SORT_MENU);
    // Esc で、ディレクトリ以外の表示（ブランチの表示・検索結果の一覧）から抜ける。
    else if (k === 'Escape' && visual.on) endVisual(false);
    // プレビューの表示中もキーは一覧にあるため、一覧の Esc でプレビューを閉じる。`viewer.on` は j と k で一覧を動かすために false にしている。
    else if (k === 'Escape' && preview.on) togglePreview();
    else if (k === 'Escape' && state[state.focus] && state[state.focus].flat) leaveFlat();
    // Esc でサーバーから抜ける（端末版と同じ）。`:local` も同じ動作をする。
    else if (k === 'Escape' && state[state.focus] && state[state.focus].remote) cmdDisconnect();
    // Esc でマークと絞り込みを同時に解除する（端末版と同じ）。どちらも元の一覧に戻すための操作のためである。
    else if (k === 'Escape' && state[state.focus]
             && (state[state.focus].marked > 0 || state[state.focus].filter)) clearMarksAndFilter();
    else if (k === 'Escape' && running) {
        window.cian.call('cancel', { op: running.op });
        say(tr('stopping…', '中止しています…'));
    }
    else {
        // どの分岐も処理しなかったキーは、開発者ツールのコンソールに書き出す。何もしないキーと割り当ての無いキーは、外から区別できないためである。
        if (k.length === 1 || k.startsWith('Arrow') || k.startsWith('F')) {
            console.log(`key: ${JSON.stringify(k)} code=${e.code}`
                + (e.ctrlKey ? ' ctrl' : '') + (e.metaKey ? ' meta' : '')
                + (e.shiftKey ? ' shift' : '') + (e.altKey ? ' alt' : ''));
        }
        return;
    }
    e.preventDefault();
});

// AI の会話は、端末版の `Popup::AiChat` と同じ記録・入口・語（あなた・AI - simple）で表示する。
// 語は `parity.py` が照合する。処理は chat.js にある。
