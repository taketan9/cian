'use strict';
// 通知などの切り替えと、IME の追従と、OS に任せる操作（Finder・関連付け・全画面）を持つ。

/// The three switches cian-tui keeps in `T` and this build did not have at
/// all. Runtime-only in both, because they answer about *this session*: a
/// verify that had silently stayed on since last month would be a surprise
/// on the first big upload.
///
/// Defaults are cian-tui's: notify on, verify off, cloud reads off.
const switches = { notify: true, verify: false, cloud: false };

/// Say that a long job finished, when the person may have walked away.
///
/// cian-tui writes OSC 9 and lets the terminal decide; a window has the
/// desktop's own notifications, which is the same idea with a better answer.
/// Silent under `notify_min_secs`, because a notification for a job that took
/// two seconds is a notification you turn off.
/// `cian.set_option("notify_min_secs", n)` moves this; cian-tui's default is
/// five seconds and so is this.
let notifyAfterMs = 5000;

function notifyDone(ms, summary) {
    if (!switches.notify || ms < notifyAfterMs) return;
    try {
        // Control characters dropped, as the terminal build drops them — the
        // text comes from paths and error messages.
        const clean = String(summary).replace(/[\u0000-\u001f\u007f]/g, ' ').trim();
        new Notification('cian', { body: clean, silent: false });
    } catch { /* a desktop with no notifications is not an error */ }
}

/// `:ime` — the input method, put where this moment wants it.
///
/// The one thing a keyboard program cannot survive is an IME that stays on
/// where the keys are commands: `j` becomes か and nothing moves. When
/// cian.ime{…} names a helper, cian switches to the no-IME source wherever it
/// is being driven and puts back whatever was on wherever it is being typed
/// into. `:ime` toggles the herding and says what is configured.
const ime = { on: false, want: null, broken: false };

async function cmdIme() {
    const r = await ask('ime', {});
    if (!r) return;
    ime.on = !ime.on;
    ime.want = null;
    ime.broken = false;
    say(ime.on
        ? tr(`input method: on (now ${r.current || '?'}). it comes back only where text is typed`, `IME 連携: オン（いま ${r.current || '?'}）— 文字を打つ所だけ IME が戻ります`)
        : tr('input method: off', 'IME 連携: オフ'));
    if (ime.on) syncIme();
}

/// A physical key, when the input method has swallowed the character.
///
/// **This is the one thing the window can do that the terminal genuinely
/// cannot.** With a Japanese IME on, a terminal holds every letter in
/// composition until it is committed, so `j` never reaches cian at all — the
/// note in the terminal build says as much, and both builds answer it the
/// same way: drive an external helper (`macism`, `im-select`, the bundled
/// `cian-ime`) to switch the IME *off* whenever keys become commands.
///
/// A browser does not swallow the key. It reports the keydown with
/// `isComposing` set and `key` as `Process`, and it still says **which
/// physical key** was pressed. So the window can read the key and leave the
/// person's input method exactly where they left it: no helper to install, no
/// `im-select` on Windows, and nothing switching under them mid-sentence.
///
/// Letters and digits only. `code` is a *physical* position, so punctuation
/// differs between a JIS and an ANSI keyboard and guessing it would put the
/// wrong character under somebody's finger; cian's commands are letters and
/// digits, and the rest keeps the old road.
function keyFromCode(e) {
    const c = e.code || '';
    if (/^Key[A-Z]$/.test(c)) {
        const ch = c.slice(3);
        return e.shiftKey ? ch : ch.toLowerCase();
    }
    if (/^Digit[0-9]$/.test(c) && !e.shiftKey) return c.slice(5);
    return null;
}

/// Marks the keydown we made ourselves, so it is not re-read as a composing
/// one and turned into another.
const RESENT = Symbol('cian-resent');

window.addEventListener('keydown', (e) => {
    // Only while keys are commands. In a text field the composition is the
    // point, and a listing key fired from under it would be a `d` that
    // deletes a file while somebody types a filename.
    //
    // **And never in the editor.** This road works because the listing has no
    // text field: `preventDefault` on the keydown is the whole of it. Monaco
    // *does* have one, and a composition already under way does not go
    // through keydown at all — it arrives as `compositionupdate` and `input`
    // straight into the textarea. So in vim's normal mode with the IME on,
    // this fired the physical letters as commands (`a`, `i` — both of which
    // enter insert mode) **and the IME then committed the Japanese into the
    // buffer it had just opened**. Reported as あいう appearing on the line
    // and the line below it, which is exactly two of those letters landing.
    //
    // Without this, normal mode with the IME on does nothing at all, which is
    // what vim in a terminal does. Getting the physical key *and* leaving the
    // IME on is not something a page can do — it needs the input source
    // switched off, which is `:ime` (see `syncIme`, and cian-ime.swift).
    if (e[RESENT] || wantsTextInput() || viewerHasKeys()) return;
    // 229 is what a browser reports for "the IME has this one"; `isComposing`
    // is the modern spelling and not every platform sets it on the first key.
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

/// Is cian taking text right now, rather than being driven by commands?
///
/// The terminal build's whole rule, in this window's terms (ime.rs
/// `wants_text_input`): everything that reads a typed string says yes; the
/// file panes and a viewer being *read* say no. It used to be wired to
/// monaco-vim's mode changes alone, so the `:` line, the filter, every
/// askFor prompt, the finder and the shell were never herded at all — and in
/// notepad style, which is the default, nothing was.
function wantsTextInput() {
    // The viewer first, because Monaco holds the focus in a hidden textarea
    // whether or not it is taking text — the generic test below would say
    // "typing" in vim's normal mode, which is precisely the case this exists
    // to switch the IME *off* for.
    if (viewerHasKeys() && viewer.ed) return STYLES[style][0] === 'vim' ? vimTyping() : true;
    if (term.on && term.focused) return true;
    const at = document.activeElement;
    return !!at && (at.tagName === 'INPUT' || at.tagName === 'TEXTAREA' || at.isContentEditable);
}

/// Put the input method where this moment wants it.
///
/// Cheap to call — it compares one boolean and does nothing until the answer
/// changes — so it runs after every keystroke and every focus change rather
/// than being remembered at each of the dozen places that open a prompt.
function syncIme() {
    if (!ime.on || ime.broken) return;
    const want = wantsTextInput();
    if (ime.want === want) return;
    ime.want = want;
    window.cian.call('ime', { do: want ? 'restore' : 'off' }).catch((e) => {
        // Said once, and then left alone. A helper that is not there fails
        // on every switch, and a message per keystroke would bury the one
        // that matters.
        ime.broken = true;
        say(tr(`input-method handling stopped. ${e.message}`, `IME 連携を止めました。${e.message}`), true);
    });
}

// Once per turn round the event loop, which is where the terminal build calls
// it. A capture listener always fires (an overlay's stopPropagation cannot
// reach it), and the microtask runs after the handlers have moved the state
// the answer depends on.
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

/// `:revealos` — hand the file to Finder, with it selected.
async function cmdRevealOs() {
    const r = await ask('revealos', { pane: state.focus });
    if (r) say(tr(`showed ${r.revealed} in ${osCan.file_manager}`, `${r.revealed} を ${osCan.file_manager} で表示しました`));
}

/// The OS "Open with…" picker (Windows only — the engine says so).
async function cmdOpenWith() {
    const r = await ask('openwith', { pane: state.focus });
    if (r) say(tr(`handed ${r.opened} to “Open with”`, `${r.opened} を「プログラムから開く」に渡しました`));
}

/// The OS properties / Get-Info panel.
async function cmdProperties() {
    const r = await ask('properties', { pane: state.focus });
    if (r) say(tr(`opened ${ON_MAC ? 'Get Info' : 'Properties'} for ${r.shown}`, `${r.shown} の${ON_MAC ? '情報' : 'プロパティ'}を開きました`));
}

async function cmdEditExternal() {
    const r = await ask('editexternal', { pane: state.focus });
    if (!r) return;
    say(tr(`opened ${r.name} in ${r.editor}`, `${r.name} を ${r.editor} で開きました`));
}

/// F12 — give the shell the window, or give it back.
///
/// Two thirds of the height is not enough to read a build's output and too
/// much to keep a listing usable; the answer everywhere else is a key that
/// swaps between them rather than a compromise that suits neither.
/// F12 — the surface the keys are in fills the window.
///
/// The terminal build's `toggle_zoom` (keys.rs:363) zooms *the focused
/// surface*: standing in a file pane, that pane; standing in the shell, the
/// shell. This only ever grew the shell, whichever pane you were in — so F12
/// from a listing made the thing you were not looking at bigger.
/// `F11` — fill the screen, or stop.
///
/// The neighbour of F12 and a different question: F12 gives one *surface* the
/// room inside the window, F11 gives the window the room on the screen. The
/// terminal build has neither, having already been handed a whole terminal.
async function cmdFullscreen() {
    try {
        const on = await window.cian.fullscreen();
        say(on ? tr('full screen (F11 comes back)', '全画面（F11 で戻る）') : tr('left full screen', '全画面をやめました'));
    } catch (e) {
        say(tr(`cannot go full screen: ${e.message}`, `全画面にできません: ${e.message}`), true);
        return;
    }
    // The window changed shape, so the shell's idea of its own size is stale —
    // the same reason zoomFocused ends this way.
    if (term.on) ask('shellresize', shellSize());
    measureFoot();
}

function zoomFocused() {
    zoomOn = !zoomOn;
    // `markFocus` decides which surface that means, now and every time the
    // focus moves afterwards.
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

/// The shell's box just changed, so its idea of its own size is stale — and
/// the foot bar has a different amount of room. Called by everything that can
/// change which surface is filling the window, which is now the focus keys too.
function afterZoom() {
    if (term.on) ask('shellresize', shellSize());
    measureFoot();
    // 掴み手も、埋めているペインが変わったら置き直す（広げているあいだは隠れる）。
    placeGrips();
}
