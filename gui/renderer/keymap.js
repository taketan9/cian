'use strict';
// 操作の一覧と、init.lua のキーの割り当てを読んで一覧のキーを処理する部分を持つ。

/// The 49 action names `cian.set_keymap` accepts, each pointing at what this
/// build already does for that key.
///
/// The terminal build resolves the same names out of the same init.lua; a
/// binding that worked in one and not the other would be two programs wearing
/// one name. `unbind` is the one that does nothing on purpose — it exists so
/// a key can be made to shadow its own default.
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
    // One function, because Ctrl+Enter is one key with two answers here: a
    // folder to the other pane, a file to your own application. Both names
    // land on it, and which half happens is decided by what is under the
    // cursor — as it is in the terminal build.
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

/// What init.lua bound, keyed the way a keydown arrives: "ctrl+alt+x".
const bound = new Map();

/// `cian.set_keymap("alt+g", …)` → the string a keydown makes.
///
/// The terminal build's own spec parser, in the terminal build's order:
/// modifiers before the key, `shift` folded into an upper-case letter rather
/// than carried as a flag — because that is what a terminal actually
/// delivers, and a window that disagreed would need its own documentation.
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

/// **Ctrl と ⌘ は同じ修飾キー。**
///
/// 「Windows で Ctrl+なにか としているショートカットを、Mac では
/// Meta+なにか と一律読み替えて」という指摘のとおりで、`Ctrl+C` と `⌘C` は
/// 二つの鍵ではなく、二つの機械が同じ鍵に付けている名前である。
/// 23 箇所は既に両方を見ていて、残りが Ctrl だけを見ていた。つまり
/// Mac では `⌘h` でペインが移らず、`Ctrl+n` だけが下に動いた。ばらついた
/// のは、site ごとに書いていたから。**一つの関数にすれば、次に足すものも
/// 迷わない。**
///
/// **シェルパネルだけは別。** そこでの Ctrl は端末の制御文字（Ctrl+C は
/// SIGINT）で、Mac の ⌘C は「コピー」である。名前が同じでも別のものなので、
/// `shellBytes` は `ctrlKey` だけを見る。
function mod(e) {
    return e.ctrlKey || e.metaKey;
}

/// キーの見せ方。Mac では `Ctrl+` を `⌘` と書く。押す鍵は同じでも、
/// 手元のキーボードに書いてある文字は違う。
const MAC = navigator.platform.startsWith('Mac');
function keyLabel(k) {
    return MAC ? String(k).replace(/Ctrl\+/g, '⌘') : String(k);
}

function pressSpec(e) {
    return (e.ctrlKey || e.metaKey ? 'ctrl+' : '') + (e.altKey ? 'alt+' : '') + e.key;
}

/// `:key` — 何が届いているかを見る。**どこにいても。**
///
/// これは一覧のキー処理の中にあった。つまり**一覧でしか動かなかった**。
/// エディタでは viewer の capture が先に止め、シェルではシェルの capture が
/// 先に止めるので、いちばん知りたい二つの場所で答えが出なかった。
/// 「押しても何も起きない」を追うためのツールが、押しても何も起きない場所で
/// 使えない、というのはツールのほうの穴である。
///
/// **いちばん早い capture** に置く。同じ node の capture は登録順なので、
/// ビューア（renderer/viewer.js）とシェル（renderer/shell.js）より前に読むファイルに置けば先に届く。
/// ダイアログの listener だけは開いた時点で足されるので後になるが、
/// ダイアログが開いているときにキーを調べたい場面は無い。
document.addEventListener('keydown', (e) => {
    if (!keyEcho.on) return;
    // 飲み込む。この機能は「何も起きないキー」を試すためのもので、最初に
    // 試されるのは大抵は和音である。その半分は切り取り・削除・上書きをする。
    // Ctrl+X を表示して**かつ**ファイルを切り取るのは、最悪の答え方である。
    if (e.key === 'Escape') { toggleKeyEcho(); return; }
    e.stopImmediatePropagation();
    e.preventDefault();
    const bits = [
        e.ctrlKey && 'Ctrl', e.altKey && 'Alt', e.shiftKey && 'Shift', e.metaKey && 'Meta',
    ].filter(Boolean);
    // どこで押されたかも言う。同じキーが場所によって別の扱いを受けるので、
    // 「どこで」が抜けていると答えが半分になる。
    // どこで押されたか **と、そのパネルがいまどういう状態か**。
    //
    // `code=Slash` まで出ているのに `?` がキー一覧を開かない、という報告が
    // あった。キーは届いていて、残る条件は「エディタが vim の流儀か」と
    // 「挿入モードでないか」の二つだけである。それを言わない限り、一往復ぶん
    // 当て推量が要る。**押されたキーの話だけでは足りない。**
    let where;
    if (viewerHasKeys()) {
        // `tr()` をテンプレート literal の中に書かない。中身は訳されて
        // いても、外側の literal は日本語を含む一つの文字列に見えるので、
        // scripts/i18n.py が「まだ日本語だけ」と数える。検査のほうを
        // 対象から外すより、書き方を変えるほうが安い。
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

/// Take what init.lua bound. Names that are not actions and keys that are not
/// keys are said out loud — a binding that silently does nothing is worse than
/// no binding, because the person goes looking in the wrong place.
function applyKeymaps(list) {
    bound.clear();
    const bad = [];
    for (const { key, action } of list || []) {
        const spec = keySpec(key);
        if (!spec) { bad.push(tr(`${key} (not a key I can read)`, `${key}（キーとして読めません）`)); continue; }
        if (!ACTIONS[action]) { bad.push(tr(`${action} (no such action)`, `${action}（そんな動作はありません）`)); continue; }
        bound.set(spec, action);
    }
    keymapErrors = bad;
}

/// What was wrong with the bindings, held until the opening line is out of
/// the way. A config error that scrolls past in 200ms is a config error
/// nobody sees, and a binding that silently does nothing sends the person
/// looking in the wrong place.
let keymapErrors = [];

document.addEventListener('keydown', (e) => {
    // **訊いている間、キーボードはその欄のものである。** `askFor` と `confirm` は
    // 呼ばれたときにハンドラを登録するので**いちばん後ろ**に並び、`stopPropagation`
    // でも `stopImmediatePropagation` でも、先に並んだここを止められない。
    // grep の結果で `r` を押し、式を打って Enter を1回押す。その打鍵が欄と
    // ここの両方に届き、後ろの結果の1件目が開く。
    // 止める側ではなく、出ない側で決める。
    if (!el.ask.hidden) return;
    // The chat first, because it opens *over* the viewer (summarise the file
    // you are reading) as well as over the listing.
    //
    // Handled here rather than on the textarea, deliberately. A listener on
    // the node would be a second receiver on the same path, and this program
    // has lost four rounds to that: `stopPropagation` silences other *nodes*
    // and not the other handlers on `document`, and a capture listener
    // silences the bubble phase on the same node. One receiver, one order.
    if (chat.on) { chatKey(e); return; }
    // 設定画面は、開いているあいだ**それだけを表示するパネルである。** Esc で閉じ、
    // それ以外は欄のものなので、一覧の 27 分岐へ回さない。回すと、
    // エンドポイントに `j` と打っただけでカーソルが動く。
    if (settings.on) {
        if (settings.capturing) { captureKey(e); return; }
        if (e.key === 'Escape') { e.preventDefault(); closeSettings(); }
        return;
    }
    // Not while the panel has the keys. The editor no longer stops every key
    // on its way past — it cannot, or its own bindings never fire — so the
    // listing's keys have to decline for themselves.
    //
    // **「開いている」ではなく「キーがそこにある」。** 嵌まったパネルは隣の
    // 一覧と並んで出ているので、焦点が一覧にあるあいだ `j` も `k` も一覧の
    // ものだ。端末版の `docked_elsewhere`（keys.rs:348）と同じ線。
    if (viewerHasKeys()) return;
    // **And not before there is a listing to steer.**
    //
    // Twenty-seven branches below read a field off a pane — `.remote`,
    // `.entries`, `.cwd` — and every one of them was a crash waiting for the
    // moment a pane is null: the first keystroke before the engine has
    // answered, and the gap while one is being replaced. `Backspace` found it
    // in the standard round. One guard here rather than twenty-seven, because
    // the assumption is the same in all of them: a key aimed at a listing
    // needs a listing.
    if (!state.left || !state.right || !state[state.focus]) return;
    // What init.lua bound comes before what cian ships: rebinding a key is
    // saying "not the default", and a default that still fired would make the
    // binding a suggestion.
    const mine = bound.get(pressSpec(e));
    if (mine) {
        e.preventDefault();
        e.stopPropagation();
        ACTIONS[mine]();
        return;
    }
    // cian's own keys first; anything not claimed here is left to Chromium,
    // which is what makes Ctrl+C and friends work without being written out.
    const k = e.key;
    // Every bare letter is guarded with !ctrl && !meta. Four chords in this
    // chain were dead because their plain letter matched first — and Ctrl+D
    // *deleted*, because `d` did not care about its modifiers. An unclaimed
    // chord now falls through to the report at the bottom instead of quietly
    // running the letter it happens to contain.
    const bare = !e.ctrlKey && !e.metaKey;
    // The dividers, and *first*: the plain arrows below carry no modifier
    // guard, so tested later this key would have moved the cursor instead —
    // the same shape as the four chords that were dead in this chain before.
    if (mod(e) && e.shiftKey && k.startsWith('Arrow')) resizeSplit(k);
    else if (k === 'ArrowDown' || (k === 'j' && bare)) move(1);
    else if (k === 'ArrowUp' || (k === 'k' && bare)) move(-1);
    else if (k === 'PageDown') move(20);
    else if (k === 'PageUp') move(-20);
    else if (k === 'D' && bare) move(10);
    else if (k === 'U' && bare) move(-10);
    else if (k === 'G' && bare) jumpTo(state[state.focus].entries.length - 1);
    else if (k === 'g' && bare) {
        // `gg`, two keystrokes and therefore a small state machine — a lone
        // `g` means nothing here, as in vim.
        const now = performance.now();
        if (now - lastGG < 1000) { lastGG = 0; jumpTo(0); }
        else lastGG = now;
    }
    else if (k === ' ' && e.shiftKey && bare) mark(false, -1);
    else if (k === 'Home') jumpTo(0);
    else if (k === 'End') jumpTo(state[state.focus].entries.length - 1);
    // Shift+H / Shift+L cross the panes, as in the terminal build.
    else if (k === 'H' && bare) focusPane('left');
    else if (k === 'L' && bare) focusPane('right');
    else if (k === 'ArrowLeft' && !e.altKey) focusPane('left');
    else if (k === 'h' && mod(e)) focusPane('left');
    else if (k === 'ArrowRight' && !e.altKey) focusPane('right');
    else if (k === 'l' && mod(e)) focusPane('right');
    // `l` はアーカイブの中でだけ「入る」。ヒント行が `Enter/l 入る` と
    // 書いているのはその画面だけで、書いてある以上のことはしない。
    // 両前端とも、書いてあるのに割り当てが無かった。
    else if (k === 'l' && bare && state[state.focus].archive) enter();
    // Shift+Tab before Tab, which swallowed it — the same shape as Enter below.
    else if (k === 'Tab' && e.shiftKey) goTab(state.focus, { step: 1 });
    else if (k === 'Tab') { state.focus = state.focus === 'left' ? 'right' : 'left'; draw('left'); draw('right'); }
    // The most-modified Enter first: Ctrl+Shift lands on the Ctrl arm if it
    // is tested second, and the snippet launcher was unreachable for it.
    else if (k === 'Enter' && mod(e) && e.shiftKey) cmdSnippets();
    else if (k === 'Enter' && mod(e)) openOut();
    // Before the plain Enter, which used to swallow it: the menu was written,
    // listed in the help, and never once opened from this key. A modified key
    // has to be tested before the key it modifies.
    else if (k === 'Enter' && e.shiftKey) openMenu(CONTEXT);
    // Visual selection first: Enter there means "keep these", and entering a
    // directory in the middle of choosing files is never what was meant.
    else if (k === 'Enter' && visual.on) endVisual(true);
    else if (k === 'Enter') enter();
    else if (k === 'Backspace' && state[state.focus].remote) remoteStep({ up: true });
    else if (k === 'Backspace') parent();
    else if (k === ' ' && bare) mark(false);
    else if (k === 'a' && mod(e)) mark(true);
    // `c` is `c` either way: whether it is a copy or an upload is decided by
    // which pane you are standing in, which the program already knows.
    else if (k === 'c' && !e.ctrlKey && !e.metaKey
             && (state.left.remote || state.right.remote)) transfer();
    else if (k === 'c' && !e.ctrlKey && !e.metaKey) operate('copy');
    else if (k === 'm' && bare) {
        // Moving across the network is a download that then deletes the
        // original, and nothing here does the second half yet. `c` copies;
        // saying so beats an error per file from a move that never could.
        if (state[state.focus].remote) say(tr('moving to or from a server is not built yet. use c to copy', 'サーバとの移動はまだです。c でコピーしてください'), true);
        else operate('move');
    }
    else if (k === 'd' && bare) {
        if (state[state.focus].remote) remoteOp('delete'); else operate('delete');
    }
    else if (k === 'T' && bare) openMenu(TOGGLES);
    else if (k === 'M' && bare) openMenu(CONTEXT);
    // `q` — 終了。cian-tui は確認を出してから終わる（keys.rs:2350）。
    // 一画面表示（詳細一覧・アイコン）では**文字**として扱うのも同じである。
    // そこは端末ではなくデスクトップの見た目で、頭文字でファイルを探すのが
    // 当たり前だから、ディレクトリ名を打っている人に「出ますか」と訊かない。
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
    // `w` closes, F10 asks — cian-tui's split (keys.rs:2394 / 2407). An F-key
    // is easy to hit by accident and a tab can be the only thing holding a
    // place you walked to; `w` is deliberate enough not to need the question.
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
    // Modified before bare, or bare `z` (go to a path) would answer first.
    //
    // The undo every other program on both platforms has. `u` was the only
    // way in, so the key a hand reaches for after a copy went to the one
    // place in cian that has no undo of its own — nowhere.
    // Both cases of the letter: with Shift down the key *is* `Z`, and Chromium
    // does not always agree with itself about that while a modifier is held.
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
    // Three ways in, as cian-tui advertises three (`Ctrl+Shift+P, Ctrl+,, C`).
    // The window had only `C`, so the two a VS Code hand reaches for first
    // both did nothing. Modified before bare, or `,` would open the sort
    // picker and `P` the file clipboard.
    else if (k === 'P' && e.shiftKey && mod(e)) openPalette();
    else if (k === ',' && mod(e)) openPalette();
    else if (k === 'C' && bare) openPalette();
    // `//` has this as its second name in the terminal build's manual.
    else if (k === 'p' && mod(e) && !e.shiftKey) openFinder();
    // The modified ones first: `f` on its own would otherwise swallow Ctrl+F.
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
    // The file clipboard holds *local* paths. A remote row's path names a
    // place on the server, and holding it would paste a path that exists
    // nowhere on this disk — quietly, later, somewhere else.
    else if ((k === 'c' || k === 'x') && mod(e) && state[state.focus].remote) {
        say(tr('a file on a server cannot be held on the clipboard. use c', 'サーバ上のファイルはクリップボードに持てません。c で転送してください'), true);
    }
    // Pasting into a server pane uploads what the register holds. The
    // register's paths never travel to the window — the engine owns both
    // halves of the gesture.
    else if (((k === 'v' && mod(e)) || (k === 'y' && bare)) && state[state.focus].remote) {
        uploadHeld();
    }
    else if (k === 'c' && mod(e)) hold('copy');
    else if (k === 'x' && mod(e)) hold('cut');
    else if ((k === 'v' && mod(e)) || (k === 'y' && bare)) paste();
    else if (k === '/' && bare) startFilter();
    else if (k === ',' && bare) openMenu(SORT_MENU);
    // Esc backs out of whatever the listing is showing that is not a
    // directory. A branch view and a panelized search are both "here is a set
    // of files"; leaving them is the same gesture.
    else if (k === 'Escape' && visual.on) endVisual(false);
    // A preview is showing but the keys are here, so Esc has to reach it from
    // the listing — `viewer.on` is false precisely so that j and k still move.
    else if (k === 'Escape' && preview.on) togglePreview();
    else if (k === 'Escape' && state[state.focus] && state[state.focus].flat) leaveFlat();
    // Leaving a server is Esc, as the terminal build has it (":remote … Esc
    // leaves"). :local stays as the spoken form of the same thing.
    else if (k === 'Escape' && state[state.focus] && state[state.focus].remote) cmdDisconnect();
    // The terminal build's listing Esc: clear marks and filter. Both at once,
    // because "get me back to the plain listing" is one intention.
    else if (k === 'Escape' && state[state.focus]
             && (state[state.focus].marked > 0 || state[state.focus].filter)) clearMarksAndFilter();
    else if (k === 'Escape' && running) {
        window.cian.call('cancel', { op: running.op });
        say(tr('stopping…', '中止しています…'));
    }
    else {
        // Nothing claimed it. Said out loud rather than swallowed: a key that
        // does nothing and a key that is not bound look identical from the
        // outside, and the terminal build grew `:key` for exactly this.
        if (k.length === 1 || k.startsWith('Arrow') || k.startsWith('F')) {
            console.log(`key: ${JSON.stringify(k)} code=${e.code}`
                + (e.ctrlKey ? ' ctrl' : '') + (e.metaKey ? ' meta' : '')
                + (e.shiftKey ? ' shift' : '') + (e.altKey ? ' alt' : ''));
        }
        return;
    }
    e.preventDefault();
});

// The AI chat.
//
// cian-tui's `Popup::AiChat` in a window: the same transcript, the same six
// doors into it (`:ai`, summarise, explain the error, explain the diff,
// triage the log, the three over a selection), and the same words on screen —
// あなた / AI - simple — because `parity.py` counts them and because someone
// who learned one build must not have to learn a second vocabulary.
//
// **The window had no chat at all.** It asked one question, printed the
// answer into a read-only list, and that was the end of it; "and the bigger
// one?" meant starting again with the whole context retyped.
