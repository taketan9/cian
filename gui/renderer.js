'use strict';
// 画面（ウィンドウ版）の読み込みの最後に動き、書体の大きさと、前回の状態の復元と、最初の描画を行う。
// 画面の部品は renderer/ の各ファイルにあり、index.html が順に読み込む。画面はエンジンに問い合わせて描くだけである。

function base(p) {
    return String(p).split(/[\\/]/).pop();
}

/// `Ctrl+=` / `Ctrl+-` / `Ctrl+0` — the window's own type size.
///
/// The terminal build cannot do this: the font belongs to the emulator, so it
/// asks the emulator to change it and remembers a point size in `font_level`.
/// This build owns its window, so it just changes it — and keeps the number
/// under `gui_font`, because pixels here and points there are not the same
/// number even though they are the same idea.
const FONT = { min: 10, max: 28, at: 15 };

/// What size this look starts from — 端末譲り is deliberately tighter. Ctrl+0
/// returns here, and an inline override is only written when the choice
/// differs from it: a permanent inline style silently beat the look's own
/// 14px/19px forever after the first Ctrl+=.
function baseFont() {
    return document.documentElement.dataset.look === 'terminal' ? 14 : 15;
}

function setFont(px, remember = true) {
    FONT.at = Math.max(FONT.min, Math.min(FONT.max, px));
    const r = document.documentElement.style;
    if (FONT.at === baseFont()) {
        r.removeProperty('--size');
        r.removeProperty('--cell-h');
    } else {
        r.setProperty('--size', `${FONT.at}px`);
        // The rows have to grow with the type or the listing keeps its old
        // spacing and the text collides with it.
        r.setProperty('--cell-h', `${Math.round(FONT.at * 1.45)}px`);
    }
    if (viewer.ed) viewer.ed.updateOptions({ fontSize: FONT.at });
    if (term.on) ask('shellresize', shellSize());
    // The foot bars grew or shrank with everything else; the panes have to be
    // told, or the last row hides under them.
    measureFoot();
    if (remember) ask('remember', { key: 'gui_font', value: String(FONT.at) });
}

/// What the last session chose. Applied before the first draw, so the window
/// never flashes the default look on its way to the chosen one.
async function recall() {
    const s = await ask('settings', {});
    if (!s) return;
    if (s.look) {
        const at = LOOKS.findIndex(([v]) => (v || 'hakuji') === s.look);
        if (at >= 0) setLook(at, false);
    }
    if (s.style) {
        const at = STYLES.findIndex(([v]) => v === s.style);
        if (at >= 0) setStyle(at, false);
    }
    // Configured is on. The terminal build has no switch — `sync_ime` runs
    // whenever `cian.ime{}` exists — and the window asked you to type `:ime`
    // first, so the same init.lua behaved differently in the two builds.
    // `:ime` stays, as the way to stop it and as the diagnosis.
    if (s.ime) { ime.on = true; syncIme(); }
    if (s.font) {
        const px = Number(s.font);
        if (px >= FONT.min && px <= FONT.max) setFont(px, false);
    }
    if (s.view && VIEWS.includes(s.view)) setView(s.view, false);
    if (s.hints === '0') { hintsOn = false; drawHints(); }
    // Where the dividers were left. Applied without saving them straight back.
    const pct = (v, fallback) => (Number.isFinite(Number(v)) && Number(v) > 0 ? Number(v) : fallback);
    layout.main = pct(s.main_pct, layout.main);
    layout.panes = pct(s.panes_pct, layout.panes);
    applyLayout(false);
    applyKeymaps(s.keymaps);
    // The eighteen, and whichever of them the terminal build was last set to
    // — because they are one program and `theme` is one setting.
    const t = await ask('themes', {});
    if (t) {
        for (const p of t.list) palettes.set(p.name, p);
        if (Array.isArray(t.grounds)) grounds = t.grounds;
        // `theme` wins unless one of the window's own looks (陰翳・端末譲り)
        // was chosen *after* it — setPalette resets gui_look to 白磁, so a
        // surviving non-白磁 look is by definition the later choice.
        if (t.now && palettes.has(t.now) && (!s.look || s.look === 'hakuji')) {
            setPalette(t.now, false);
        }
    }
    // init.lua can set the two the engine owns, so ask what it actually
    // holds rather than assuming the defaults. Written as one round trip with
    // nothing to change: `switches` with no argument only answers.
    const sw = await ask('switches', {});
    if (sw) { switches.verify = !!sw.verify; switches.cloud = !!sw.cloud; }
    // …and the rest of what init.lua asked for. state.toml holds what the app
    // chose; this holds what the person wrote, and it comes second because a
    // setting written by hand should not be overwritten by whatever the app
    // happened to do last — except where the app's own key is the same
    // question, in which case state.toml has already answered it above.
    const c = s.cfg || {};
    if (!s.view && c.view && VIEWS.includes(c.view)) setView(c.view, false);
    if (!s.style && c.edit_style) {
        const at = STYLES.findIndex(([v]) => v === (c.edit_style === 'vi' ? 'vim' : c.edit_style));
        if (at >= 0) setStyle(at, false);
    }
    if (s.hints === null && c.key_hints === false) { hintsOn = false; drawHints(); }
    if (typeof c.notify === 'boolean') switches.notify = c.notify;
    if (Number.isFinite(c.notify_min_secs)) notifyAfterMs = c.notify_min_secs * 1000;
    if (c.preview === true) preview.on = true;
    // `cian.set_option("lang", "en")`, the same option cian-tui reads.
    if (c.lang === 'en' || c.lang === 'ja') { lang = c.lang; paintMarkup(); }
    // `hidden` is a toggle on the engine, so ask for it only when init.lua
    // wants it on and it is not already.
    if (c.show_hidden === true && state.left && !state.left.hidden_shown) await toggleHidden();
    // What the context menu needs before it can decide which launcher rows
    // exist at all. Kept rather than re-asked: the menu is built synchronously
    // on a keystroke, and a row that appears a moment after the menu does is
    // worse than one that never appears.
    // `cian.set_option("tab_width", n)`。**端末版は `viewer::set_tab_width`
    // でずっと適用されていて、ウィンドウ版は受け取って何もしていなかった。** Monaco の既定の 4
    // のままである。開いているものにも、次に開くものにも当てる。
    if (Number.isFinite(c.tab_width) && c.tab_width > 0) {
        cfg.tabWidth = c.tab_width;
        applyTabWidth();
    }
    applyFace(c.font_face);
    cfg.ai = c.ai === true;
    cfg.snippets = c.snippets === true;
    cfg.macros = c.macros === true;
    cfg.hosts = c.ssh_hosts === true;
    // Same reason, for the OS group: asked once, used synchronously.
    if (s.os) Object.assign(osCan, s.os);
    if (Array.isArray(s.sharepoint)) sharepoint = s.sharepoint;
    // Lua's own complaints go in the same queue as mine — from where the
    // person stands they are one thing: "my config did not take".
    keymapErrors = [...(s.config_errors || []), ...keymapErrors];
}

/// The window changed shape, so the shell's idea of its own size is stale.
///
/// Nothing watched for this: a PTY opened at 82×7 stayed 82×7 however far the
/// window was dragged, and every full-screen program in it drew to the wrong
/// rectangle. Debounced, because a drag is a hundred of these.
let resizeTimer = null;

// The wheel over the shell walks its scrollback, as it does in cian-tui
// (mouse.rs) — the panel is `overflow: hidden`, so without this the gesture
// did nothing at all and Shift+PageUp was the only way back.
el.sPanes.addEventListener('wheel', (e) => {
    if (!term.on) return;
    e.preventDefault();
    // Wheel up goes back, as it does in cian-tui (mouse.rs:754).
    scrollShell(e.deltaY < 0 ? 3 : -3);
}, { passive: false });

// Right-click in the shell opens the shell's own menu — it opened nothing.
el.sPanes.addEventListener('contextmenu', (e) => {
    e.preventDefault();
    setShellFocus(true);
    openMenu(CONTEXT);
});

el.gripPanes.addEventListener('mousedown', (e) => startGripDrag('panes', e));
el.gripMain.addEventListener('mousedown', (e) => startGripDrag('main', e));

// **Monaco が「やめた」と言うのは、壊れたという意味ではない。**
//
// 差分を閉じると、まだ走っていた差分計算が捨てられる。Monaco はそれを
// `Canceled` という拒否で表し、誰も受けないので未処理の拒否になる。
// ページは何も壊れていないのに、外から見ると例外が1つ出たことになる
// （`drive.js` は CDP の `Runtime.exceptionThrown` を数えるので、これが
// 混ざると「例外 0 件」という基準が当てにならなくなる）。
//
// **`Canceled` という名前のものだけ**を対象から外す。ほかの拒否は今までどおり
// 表に出す。ここを広く取ると、本物の失敗が一緒に消える。
window.addEventListener('unhandledrejection', (e) => {
    if (e.reason && (e.reason.name === 'Canceled' || e.reason.message === 'Canceled')) {
        e.preventDefault();
    }
});

window.addEventListener('resize', () => {
    measureFoot();
    placeGrips();
    if (viewer.ed) viewer.ed.layout();
    // The shell is handled by the observer below, which sees the panel's box
    // change for any reason — a drag, a font change, the hint bar going away
    // — rather than only for this one.
});

recall().then(() => {
    // The third surface, from the start.
    //
    // cian-tui's normal layout is three — the two file panes and the shell —
    // and a window where the shell only exists after Shift+J is a window
    // where the shell is not part of the program. Opened without focus: the
    // keys still belong to the listing until Shift+J asks for them.
    if (!term.on) openShell({ focus: false });
});

/// Keep the PTY's size equal to the box it is drawn in.
///
/// Watched rather than timed. The shell is opened before the hint bar has
/// been drawn and before the panel has its final height, so any single
/// re-measure is a guess about when layout finishes — and a PTY told the
/// wrong number paints its bottom rows off the end of the panel. This fires
/// when the box actually changes, which is the condition itself.
new ResizeObserver(() => {
    if (!term.on) return;
    const size = shellSize();
    if (size.cols === term.cols && size.rows === term.rows) return;
    term.cols = size.cols;
    term.rows = size.rows;
    clearTimeout(resizeTimer);
    resizeTimer = setTimeout(() => ask('shellresize', size), 60);
}).observe(el.sPanes);

/// Measure again once the bundled font is actually in.
///
/// The observer above watches the *box*, which is the right thing to watch
/// for a panel that changes size — and blind to this: the box does not move
/// when the font underneath it is swapped. cian.ttf is twelve megabytes, so
/// the first `measureCell()` can run against the fallback, and a fallback one
/// pixel shorter per line is one row too many in the panel. The rows that do
/// not fit are clipped by `.sgrid`'s `overflow: hidden`, and the row that
/// gets clipped is the last one — the one being typed on.
///
/// Reported from a Windows machine, where the font takes longer
/// to arrive and the software renderer changes when layout settles. Not
/// reproduced on a Mac, where it loads before anything asks.
document.fonts.ready.then(() => {
    if (term.on) {
        const size = shellSize();
        if (size.rows !== term.rows || size.cols !== term.cols) {
            term.rows = size.rows;
            term.cols = size.cols;
            ask('shellresize', size);
        }
    }
    // The listing counts rows the same way, and the hint bar's own height
    // feeds the space everything else is laid out in.
    drawHints();
    // …and the opening line goes after that listing, not before it: this
    // `refresh()` is what used to paint over the greeting. `recall()` is
    // awaited too, because the face it reports is the one `cian.font{ face }`
    // asked for and that arrives with the settings.
    Promise.all([refresh(), recall()]).then(greet);
});

drawHints();

/// The opening line: what init.lua got wrong, or what cian is drawing in.
///
/// **Called last, on purpose.** It used to sit in the first `refresh().then`,
/// which is before `fonts.ready` and before the config has arrived — so it
/// measured the fallback, named it as the answer, and was then painted over
/// by the `refresh()` that `fonts.ready` runs. Written, correct-looking in the
/// source, and never once on screen.
function greet() {
    if (keymapErrors.length) {
        say(tr(`init.lua keymap: ${keymapErrors.join('  /  ')}`, `init.lua の keymap: ${keymapErrors.join('  /  ')}`), true);
        return;
    }
    const face = resolvedFace();
    const size = getComputedStyle(document.body).fontSize;
    // `cian.font{ face = … }` named something this machine does not have.
    // Worth interrupting the greeting for: the browser walks past a name it
    // cannot find without a word, so the only other way to find out is to
    // notice that the letters are not the ones that were asked for.
    if (cfg.faceAsked && !faceIsHere(cfg.faceAsked)) {
        say(tr(
            `${cfg.faceAsked} is not installed. drawing in ${face} ${size}`,
            `${cfg.faceAsked} は入っていません。${face} ${size} で描いています`,
        ), true);
        return;
    }
    // The message half only — the whole bar carries chips now, and reading
    // the element back would fold the badge and counts into the greeting.
    say(`${status.msg}   ·   ${face} ${size}`);
}
