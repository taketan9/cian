'use strict';
// 画面（ウィンドウ版）の読み込みの最後に動き、書体の大きさと、前回の状態の復元と、最初の描画を行う。
// 画面の部品は renderer/ の各ファイルにあり、index.html が順に読み込む。画面はエンジンに問い合わせて描くだけである。

function base(p) {
    return String(p).split(/[\\/]/).pop();
}

/// `Ctrl+=`・`Ctrl+-`・`Ctrl+0` で変えるウィンドウ版の文字の大きさ（px）である。
/// 端末版の `font_level`（pt）とは単位が違うため、設定 `gui_font` に別に保存する。
const FONT = { min: 10, max: 28, at: 15 };

/// 配色（look）ごとの基準の大きさを返す。端末譲りは小さめにする。Ctrl+0 は基準に戻す。
/// 基準と同じ大きさではインラインの style を消す。残すと、配色の 14px・19px より常に優先されるためである。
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
        // 行の高さを文字の大きさに合わせて広げる。広げないと、一覧の文字が上下の行と重なるためである。
        r.setProperty('--cell-h', `${Math.round(FONT.at * 1.45)}px`);
    }
    if (viewer.ed) viewer.ed.updateOptions({ fontSize: FONT.at });
    if (term.on) ask('shellresize', shellSize());
    // 下端のバーの高さが変わるため、ペインに測り直させる。測り直さないと、最後の行がバーの下に隠れる。
    measureFoot();
    if (remember) ask('remember', { key: 'gui_font', value: String(FONT.at) });
}

/// 前回の状態を、最初の描画の前に復元する。既定の配色が一瞬表示されないようにするためである。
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
    // init.lua に `cian.ime{}` がある場合は、IME の追従を最初から有効にする。端末版と同じ動作にするためである。
    // `:ime` は、追従を止める手段と診断のために残す。
    if (s.ime) { ime.on = true; syncIme(); }
    if (s.font) {
        const px = Number(s.font);
        if (px >= FONT.min && px <= FONT.max) setFont(px, false);
    }
    if (s.view && VIEWS.includes(s.view)) setView(s.view, false);
    if (s.hints === '0') { hintsOn = false; drawHints(); }
    // ペインの区切りの位置を復元する。復元した値は保存し直さない。
    const pct = (v, fallback) => (Number.isFinite(Number(v)) && Number(v) > 0 ? Number(v) : fallback);
    layout.main = pct(s.main_pct, layout.main);
    layout.panes = pct(s.panes_pct, layout.panes);
    applyLayout(false);
    applyKeymaps(s.keymaps);
    // 18 の配色と、端末版で最後に選んだ配色を取得する。両前端は1つのプログラムで、設定 `theme` も1つのためである。
    const t = await ask('themes', {});
    if (t) {
        for (const p of t.list) palettes.set(p.name, p);
        if (Array.isArray(t.grounds)) grounds = t.grounds;
        // ウィンドウ版の配色（陰翳・端末譲り）を `theme` より後に選んだ場合だけ、ウィンドウ版の配色を使う。
        // setPalette は gui_look を白磁に戻すため、白磁以外の gui_look が残っていれば後から選んだものである。
        if (t.now && palettes.has(t.now) && (!s.look || s.look === 'hakuji')) {
            setPalette(t.now, false);
        }
    }
    // init.lua はエンジンの2つのスイッチ（verify・cloud）を設定できるため、既定値を仮定せず実際の値を問い合わせる。
    // 引数の無い `switches` は値を返すだけで、何も変えない。
    const sw = await ask('switches', {});
    if (sw) { switches.verify = !!sw.verify; switches.cloud = !!sw.cloud; }
    // init.lua に利用者が書いた設定を適用する。state.toml の値より後に適用し、手で書いた設定を優先する。
    // state.toml が同じ設定を既に持つ場合は、state.toml の値を残す。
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
    // 表示の言語を、端末版と同じ `cian.set_option("lang", "en")` で切り替える。
    if (c.lang === 'en' || c.lang === 'ja') { lang = c.lang; paintMarkup(); }
    // `hidden` はエンジンの切り替えのため、init.lua が有効を指定し、まだ無効の場合だけ切り替える。
    if (c.show_hidden === true && state.left && !state.left.hidden_shown) await toggleHidden();
    // `cian.set_option("tab_width", n)` を Monaco に適用する。開いているエディタと、次に開くエディタの両方に適用する。
    if (Number.isFinite(c.tab_width) && c.tab_width > 0) {
        cfg.tabWidth = c.tab_width;
        applyTabWidth();
    }
    applyFace(c.font_face);
    cfg.ai = c.ai === true;
    cfg.snippets = c.snippets === true;
    cfg.macros = c.macros === true;
    cfg.hosts = c.ssh_hosts === true;
    // OS の機能の有無を一度だけ問い合わせて保持する。右クリックのメニューはキー入力と同時に作り、返事を待てないためである。
    if (s.os) Object.assign(osCan, s.os);
    if (Array.isArray(s.sharepoint)) sharepoint = s.sharepoint;
    // Lua の設定エラーを、keymap のエラーと同じ一覧に入れる。利用者にはどちらも「設定が適用されない」という同じ問題のためである。
    keymapErrors = [...(s.config_errors || []), ...keymapErrors];
}

/// ウィンドウの大きさが変わったら、シェルの PTY の大きさを合わせる。合わせないと、全画面のプログラムが違う大きさで描く。
/// ドラッグ中は何度も発生するため、間引いてから送る。
let resizeTimer = null;

// シェルの上のホイールで、端末版（mouse.rs）と同じくスクロールバックを移動する。
// パネルが `overflow: hidden` のため、処理しないとホイールで何も起きない。
el.sPanes.addEventListener('wheel', (e) => {
    if (!term.on) return;
    e.preventDefault();
    // ホイールを上へ回すと過去へ戻る。端末版（mouse.rs）と同じ向きである。
    scrollShell(e.deltaY < 0 ? 3 : -3);
}, { passive: false });

// シェルの上で右クリックすると、シェル用のメニューを開く。
el.sPanes.addEventListener('contextmenu', (e) => {
    e.preventDefault();
    setShellFocus(true);
    openMenu(CONTEXT);
});

el.gripPanes.addEventListener('mousedown', (e) => startGripDrag('panes', e));
el.gripMain.addEventListener('mousedown', (e) => startGripDrag('main', e));

// Monaco が差分の計算を取り消した `Canceled` の reject を、未処理の例外として数えないようにする。
// drive.js の「例外 0 件」の基準が崩れるためである。`Canceled` 以外の reject は今までどおり表示する。
window.addEventListener('unhandledrejection', (e) => {
    if (e.reason && (e.reason.name === 'Canceled' || e.reason.message === 'Canceled')) {
        e.preventDefault();
    }
});

window.addEventListener('resize', () => {
    measureFoot();
    placeGrips();
    if (viewer.ed) viewer.ed.layout();
    // シェルの大きさは、下の ResizeObserver が合わせる。ドラッグ・文字の大きさ・ヒントの行の有無のどれで変わっても検知するためである。
});

recall().then(() => {
    // 起動時にシェルを開き、端末版と同じ3つのパネル（2つのペインとシェル）にする。
    // フォーカスは一覧に残し、Shift+J でシェルに移す。
    if (!term.on) openShell({ focus: false });
});

/// PTY の大きさを、シェルを描く枠の大きさと同じに保つ。時間を決めて測ると、レイアウトが終わる前の値を送るおそれがある。
/// 枠の大きさが実際に変わったときに測り直すため、ResizeObserver を使う。
new ResizeObserver(() => {
    if (!term.on) return;
    const size = shellSize();
    if (size.cols === term.cols && size.rows === term.rows) return;
    term.cols = size.cols;
    term.rows = size.rows;
    clearTimeout(resizeTimer);
    resizeTimer = setTimeout(() => ask('shellresize', size), 60);
}).observe(el.sPanes);

/// 同梱フォントが読み込まれた後に、シェルの1文字の大きさを測り直す。ResizeObserver はフォントの差し替えを検知しないためである。
/// 代わりのフォントで測ると行数が1つ多くなり、入力中の最後の行が `.sgrid` の外に切れる。
document.fonts.ready.then(() => {
    if (term.on) {
        const size = shellSize();
        if (size.rows !== term.rows || size.cols !== term.cols) {
            term.rows = size.rows;
            term.cols = size.cols;
            ask('shellresize', size);
        }
    }
    // 一覧も同じ方法で行数を数え、ヒントの行の高さが他の部品の配置に影響するため、ヒントを描き直す。
    drawHints();
    // 起動時のあいさつは、一覧と設定が揃った後に表示する。先に表示すると `refresh()` に上書きされるためである。
    // `recall()` も待つのは、`cian.font{ face }` の書体が設定と一緒に届くためである。
    Promise.all([refresh(), recall()]).then(greet);
});

drawHints();

/// 起動時のあいさつを表示する。init.lua の誤りがあれば誤りを、無ければ使っている書体と大きさを表示する。
/// 書体と設定が揃う前に呼ぶと代わりのフォントを測ってしまうため、最後に呼ぶ。
function greet() {
    if (keymapErrors.length) {
        say(tr(`init.lua keymap: ${keymapErrors.join('  /  ')}`, `init.lua の keymap: ${keymapErrors.join('  /  ')}`), true);
        return;
    }
    const face = resolvedFace();
    const size = getComputedStyle(document.body).fontSize;
    // `cian.font{ face = … }` の書体が PC に無い場合は、あいさつの代わりに警告を表示する。
    // ブラウザは見つからない書体を通知せずに飛ばし、警告しないと利用者が気づかないためである。
    if (cfg.faceAsked && !faceIsHere(cfg.faceAsked)) {
        say(tr(
            `${cfg.faceAsked} is not installed. drawing in ${face} ${size}`,
            `${cfg.faceAsked} は入っていません。${face} ${size} で描いています`,
        ), true);
        return;
    }
    // 状態行のメッセージの部分だけを使う。状態行の全体を読むと、バッジと件数があいさつに混ざるためである。
    say(`${status.msg}   ·   ${face} ${size}`);
}
