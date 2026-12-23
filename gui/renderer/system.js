'use strict';
// 通知などの切り替えと、IME の追従と、OS に任せる操作（Finder・関連付け・全画面）を処理する。

/// 端末版の `T` のメニューにある3つの切り替え（完了の通知・転送の検証・クラウドの読み込み）の状態である。
/// 起動中だけ有効で、初期値は端末版と同じ（通知は有効、検証とクラウドは無効）である。
const switches = { notify: true, verify: false, cloud: false };

/// 長い処理が終わったことを、デスクトップに通知する。`notify_min_secs`（初期値は5秒）より短い処理では通知しない。
/// `cian.set_option("notify_min_secs", n)` で秒数を変更できる。
let notifyAfterMs = 5000;

function notifyDone(ms, summary) {
    if (!switches.notify || ms < notifyAfterMs) return;
    try {
        // 通知の文から制御文字を除く（端末版と同じ）。文はパスとエラーメッセージから作るためである。
        const clean = String(summary).replace(/[\u0000-\u001f\u007f]/g, ' ').trim();
        new Notification('cian', { body: clean, silent: false });
    } catch { /* a desktop with no notifications is not an error */ }
}

/// `:ime` で、IME を状況に合わせて切り替える機能の有効と無効を切り替え、設定の内容を表示する。
/// cian.ime{…} がツールを指定した場合、コマンドを受ける場面では IME を切り、入力の場面では元に戻す。
const ime = { on: false, want: null, broken: false };

async function cmdIme() {
    const r = await ask('ime', {});
    if (!r) return;
    ime.on = !ime.on;
    ime.want = null;
    ime.broken = false;
    say(ime.on
        ? tr(`input method: on (now ${r.current || '?'}). it comes back only where text is typed`, `IME 連携: オン（いま ${r.current || '?'}）。文字を入力する欄だけ IME を元に戻します`)
        : tr('input method: off', 'IME 連携: オフ'));
    if (ime.on) syncIme();
}

/// IME が文字を確定前に持っている場合、押下された物理キーから文字を求める。
/// 英字と数字だけを対象にする。記号は JIS と ANSI の配列で位置が違い、別の文字になるためである。
function keyFromCode(e) {
    const c = e.code || '';
    if (/^Key[A-Z]$/.test(c)) {
        const ch = c.slice(3);
        return e.shiftKey ? ch : ch.toLowerCase();
    }
    if (/^Digit[0-9]$/.test(c) && !e.shiftKey) return c.slice(5);
    return null;
}

/// cian が自分で送り直した keydown に付ける印である。IME の入力として再び読まないためである。
const RESENT = Symbol('cian-resent');

window.addEventListener('keydown', (e) => {
    // キーがコマンドとして働く場面だけで扱う。入力欄とエディタでは扱わない。
    // エディタで扱うと、vim のノーマルモードで `a`・`i` が挿入を始め、IME が挿入した位置へ日本語を確定するためである。
    if (e[RESENT] || wantsTextInput() || viewerHasKeys()) return;
    // keyCode 229 は、IME が持っているキーをブラウザーが示す値である。`isComposing` は最初のキーで立たない環境がある。
    if (!e.isComposing && e.keyCode !== 229 && e.key !== 'Process') return;
    const key = keyFromCode(e);
    if (!key) return;
    e.preventDefault();
    e.stopImmediatePropagation();
    const out = new KeyboardEvent('keydown', {
        key,
        code: e.code,
        shiftKey: e.shiftKey,
        ctrlKey: e.ctrlKey,
        altKey: e.altKey,
        metaKey: e.metaKey,
        bubbles: true,
        cancelable: true,
    });
    out[RESENT] = true;
    document.dispatchEvent(out);
}, true);

/// cian が今、コマンドではなく文字の入力を受けているかを返す（端末版の `wants_text_input` と同じ規則）。
/// 文字を受ける欄はすべて true、ファイルの一覧と読んでいるビューアは false を返す。
function wantsTextInput() {
    // ビューアを先に調べる。Monaco は文字を受けていないときも隠れた textarea にフォーカスを持ち、下の判定が誤るためである。
    if (viewerHasKeys() && viewer.ed) return STYLES[style][0] === 'vim' ? vimTyping() : true;
    if (term.on && term.focused) return true;
    const at = document.activeElement;
    return !!at && (at.tagName === 'INPUT' || at.tagName === 'TEXTAREA' || at.isContentEditable);
}

/// IME を、`wantsTextInput()` の答えに合わせて切り替える。答えが変わったときだけ切り替えるため、打鍵ごとに呼べる。
function syncIme() {
    if (!ime.on || ime.broken) return;
    const want = wantsTextInput();
    if (ime.want === want) return;
    ime.want = want;
    window.cian.call('ime', { do: want ? 'restore' : 'off' }).catch((e) => {
        // ツールが無い場合は、IME の切り替えを止めて一度だけ伝える。打鍵ごとにエラーを出すと、ほかのメッセージが埋もれるためである。
        ime.broken = true;
        say(tr(`input-method handling stopped. ${e.message}`, `IME 連携を止めました。${e.message}`), true);
    });
}

// keydown ごとに、イベントの処理を終えた後で `syncIme` を呼ぶ。
// キャプチャで登録するため、ほかの処理の stopPropagation でも止まらない。
document.addEventListener('keydown', () => queueMicrotask(syncIme), true);
document.addEventListener('focusin', syncIme);
document.addEventListener('focusout', () => queueMicrotask(syncIme));

async function cmdAiError() {
    const r = await ask('aierror', {});
    if (!r) return;
    openChat(
        tr('The last error, explained', '直近のエラーの説明'),
        tr('Explain the last error', '直近のエラーを説明'),
    );
    answerIntoChat();
}

/// `:revealos` で、ファイルを選んだ状態で OS のファイル管理（Finder・エクスプローラー）に表示する。
async function cmdRevealOs() {
    const r = await ask('revealos', { pane: state.focus });
    if (r) say(tr(`showed ${r.revealed} in ${osCan.file_manager}`, `${r.revealed} を ${osCan.file_manager} で表示しました`));
}

/// OS の「プログラムから開く」を表示する（Windows のみ。ほかの OS ではエンジンが断る）。
async function cmdOpenWith() {
    const r = await ask('openwith', { pane: state.focus });
    if (r) say(tr(`handed ${r.opened} to “Open with”`, `${r.opened} を「プログラムから開く」に渡しました`));
}

/// OS のプロパティ（情報を見る）のパネルを表示する。
async function cmdProperties() {
    const r = await ask('properties', { pane: state.focus });
    if (r) say(tr(`opened ${ON_MAC ? 'Get Info' : 'Properties'} for ${r.shown}`, `${r.shown} の${ON_MAC ? '情報' : 'プロパティ'}を開きました`));
}

async function cmdEditExternal() {
    const r = await ask('editexternal', { pane: state.focus });
    if (!r) return;
    say(tr(`opened ${r.name} in ${r.editor}`, `${r.name} を ${r.editor} で開きました`));
}

/// `F11` で、ウィンドウを全画面にする、または戻す。
async function cmdFullscreen() {
    try {
        const on = await window.cian.fullscreen();
        say(on ? tr('full screen (F11 comes back)', '全画面（F11 で戻る）') : tr('left full screen', '全画面をやめました'));
    } catch (e) {
        say(tr(`cannot go full screen: ${e.message}`, `全画面にできません: ${e.message}`), true);
        return;
    }
    // ウィンドウの大きさが変わったため、シェルに新しい大きさを送り、下端の行を測り直す。
    if (term.on) ask('shellresize', shellSize());
    measureFoot();
}

/// F12 で、フォーカスのある画面（ファイルのペインかシェル）をウィンドウいっぱいに広げる、または戻す（端末版の `toggle_zoom` と同じ）。
function zoomFocused() {
    zoomOn = !zoomOn;
    // 広げる対象は `markFocus` が決める。フォーカスが移るたびに、広げる対象も移る。
    markFocus();
    if (!zoomOn) {
        say(tr('back', '戻しました'));
    } else if (term.on && term.focused) {
        say(tr('the shell is zoomed (F12 comes back)', 'シェルを広げました（F12 で戻る）'));
    } else {
        say(tr(`the ${state.focus === 'left' ? 'left' : 'right'} pane is zoomed (F12 comes back)`, `${state.focus === 'left' ? '左' : '右'}ペインを広げました（F12 で戻る）`));
    }
    afterZoom();
}

/// シェルの枠と下端の行の大きさが変わったため、シェルに新しい大きさを送り、下端の行を測り直す。
function afterZoom() {
    if (term.on) ask('shellresize', shellSize());
    measureFoot();
    // 広げたペインが変わった場合は、境界のつまみも置き直す（広げている間は隠す）。
    placeGrips();
}
