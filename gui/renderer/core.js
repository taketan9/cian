'use strict';
// 画面全体の状態（state・el）と、言語・状態行・一覧の描画・エンジンへの問い合わせを持つ。

/// Which language the interface speaks.
///
/// Japanese unless asked otherwise, which is the opposite way round from
/// cian-tui — that build is written in English and translates *to* Japanese.
/// The signature is deliberately the same, `tr(en, ja)`, so a line can be
/// moved between the two builds without being turned inside out, and so the
/// Japanese stays in the source where `scripts/parity.py` can see it.
///
/// From `cian.set_option("lang", "en")` in init.lua, and switchable at
/// runtime from the menu and the switches — as it is there, and like there it
/// is not remembered: the language belongs to init.lua, and a window that
/// remembered a different one would quietly disagree with the terminal build
/// on the same machine.
let lang = 'ja';

function tr(en, ja) {
    return lang === 'en' ? en : ja;
}

/// Switch, and repaint everything made of words.
///
/// Nothing is remembered. cian-tui's `ToggleId::Lang` is runtime-only too, and
/// for a reason worth keeping: the language belongs to `init.lua`, which both
/// builds read, and a window that quietly remembered a different one would
/// disagree with the terminal build on the same machine.
function setLang(next) {
    if (next === lang) return;
    lang = next;
    paintMarkup();
    // Everything a person is looking at right now. The listing carries the
    // column headings, the status row carries the chips, the hint bar is
    // nothing but words — and a menu that is open is redrawn where it stands.
    draw('left');
    draw('right');
    drawStatus();
    drawHints();
    if (menu.spec) drawMenu();
    say(tr('Language: English', '言語: 日本語'));
}

/// The handful of words written into index.html rather than drawn from here.
///
/// The markup keeps its Japanese — it is what `scripts/requests.py` checks for
/// the confirmation buttons (Taketan asked for「キャンセル」by name), and it is
/// what the window shows before this file has run. This puts them into
/// whichever language is on, and is called again when it changes.
function paintMarkup() {
    const set = (sel, en, ja) => {
        const n = document.querySelector(sel);
        if (n) n.textContent = tr(en, ja);
    };
    set('#p-foot', 'Esc = stop   b = to the background', tr('Esc = stop   b = to the background', 'Esc = 中止   b = バックグラウンドへ'));
    set('#ask [data-answer="no"]', 'Cancel  (Esc)', tr('Cancel  (Esc)', 'キャンセル  (Esc)'));
    const q = document.getElementById('find-q');
    if (q) q.placeholder = tr('/ to narrow', '/ で絞り込み');
}

/// The two panes as the engine last described them.
const state = { left: null, right: null, focus: 'left' };

const el = {
    hints: document.getElementById('hints'),
    work: document.getElementById('work'),
    gripPanes: document.getElementById('grip-panes'),
    gripMain: document.getElementById('grip-main'),
    panes: document.getElementById('panes'),
    left: document.querySelector('[data-pane="left"]'),
    right: document.querySelector('[data-pane="right"]'),
    status: document.getElementById('status'),
    stBadge: document.getElementById('st-badge'),
    stChips: document.getElementById('st-chips'),
    stMsg: document.getElementById('st-msg'),
    stShell: document.getElementById('st-shell'),
    ask: document.getElementById('ask'),
    settings: document.getElementById('settings'),
    seName: document.getElementById('se-name'),
    seAbout: document.getElementById('se-about'),
    seBody: document.getElementById('se-body'),
    seFoot: document.getElementById('se-foot'),
    seSave: document.getElementById('se-save'),
    seCancel: document.getElementById('se-cancel'),
    find: document.getElementById('find'),
    findHits: document.getElementById('find-hits'),
    findFoot: document.getElementById('find-foot'),
    fbar: document.getElementById('fbar'),
    fSign: document.getElementById('f-sign'),
    fInput: document.getElementById('f-input'),
    fCount: document.getElementById('f-count'),
    prog: document.getElementById('prog'),
    pHead: document.getElementById('p-head'),
    pNow: document.getElementById('p-now'),
    pFill: document.getElementById('p-fill'),
    pNum: document.getElementById('p-num'),
    shell: document.getElementById('shell'),
    sTabs: document.getElementById('s-tabs'),
    sTitle: document.getElementById('s-title'),
    sAbout: document.getElementById('s-about'),
    sPanes: document.getElementById('s-panes'),
    sPreview: document.getElementById('s-preview'),
    report: document.getElementById('report'),
    rName: document.getElementById('r-name'),
    rAbout: document.getElementById('r-about'),
    rQ: document.getElementById('r-q'),
    chat: document.getElementById('chat'),
    cName: document.getElementById('c-name'),
    cAbout: document.getElementById('c-about'),
    cBody: document.getElementById('c-body'),
    cIn: document.getElementById('c-in'),
    cHint: document.getElementById('c-hint'),
    rRows: document.getElementById('r-rows'),
    rFoot: document.getElementById('r-foot'),
    view: document.getElementById('view'),
    vName: document.getElementById('v-name'),
    vAbout: document.getElementById('v-about'),
    vBody: document.getElementById('v-body'),
    vPic: document.getElementById('v-pic'),
    vRead: document.getElementById('v-read'),
    vFoot: document.getElementById('v-foot'),
};

/// The operation currently running, if any, so its progress has somewhere to
/// land and Esc has something to call off.
let running = null;

/// Ask before doing. Resolves true only on a deliberate yes.
///
/// Nothing in cian reaches the disk without passing through here: the terminal
/// build's whole promise is that a slip costs nothing, and a front end that
/// quietly skipped the asking would not be the same program.
function confirm(head, body, choices = {}) {
    el.ask.querySelector('.head').textContent = head;
    el.ask.querySelector('.body').textContent = body;
    const yesBtn = el.ask.querySelector('[data-answer="yes"]');
    // The plain answer can be renamed per question — a transfer's Enter means
    // "skip what already exists", a delete's means "to the trash" — and the
    // stronger variants ride on their own letter, as the terminal build has
    // them: `a` is the "I really mean it" key, `r` renames on the way.
    yesBtn.textContent = tr(`${choices.yes ?? 'Do it'}  (Enter)`, `${choices.yes ?? '実行'}  (Enter)`);
    const extras = choices.extras ?? [];
    for (const x of extras) {
        const b = document.createElement('button');
        b.dataset.answer = x.key;
        b.textContent = `${x.label}  (${x.key})`;
        yesBtn.before(b);
    }
    el.ask.hidden = false;
    // The focus goes where Enter goes.
    //
    // It used to sit on the safe button, meaning to make leaning on the
    // keyboard harmless — but Enter answers yes here whatever has the focus,
    // so it was not protecting anything. All it did was put a ring around
    // やめる while the key labelled (Enter) did 実行, which reads as the
    // opposite of what happens. Being asked at all is the protection.
    yesBtn.focus();
    return new Promise((resolve) => {
        const done = (answer) => {
            el.ask.hidden = true;
            el.ask.removeEventListener('click', onClick);
            document.removeEventListener('keydown', onKey, true);
            for (const b of el.ask.querySelectorAll('.buttons button')) {
                if (b.dataset.answer !== 'yes' && b.dataset.answer !== 'no') b.remove();
            }
            yesBtn.textContent = tr('Do it  (Enter)', '実行  (Enter)');
            resolve(answer);
        };
        const onClick = (e) => {
            const a = e.target.dataset && e.target.dataset.answer;
            if (a === 'yes') done(true);
            else if (a === 'no') done(false);
            else if (a) done(a);
        };
        const onKey = (e) => {
            if (e.key === 'Escape' || e.key === 'n') { e.stopPropagation(); done(false); }
            else if (e.key === 'Enter' || e.key === 'y') { e.stopPropagation(); done(true); }
            else if (extras.some((x) => x.key === e.key)) { e.stopPropagation(); done(e.key); }
            else if (e.key !== 'Tab') { e.stopPropagation(); }
        };
        el.ask.addEventListener('click', onClick);
        // Captured, so the listing's own keys never see these.
        document.addEventListener('keydown', onKey, true);
    });
}

/// What kind of news a message carries — cian-tui's `message_color`
/// (render.rs:3223), classified from the text for the same reason: messages
/// come from a hundred call sites, and most already begin with a glyph or
/// contain an unambiguous word. The window had two states, "bad" and "not
/// bad", so a cancellation and a completion looked alike.
function messageKind(msg, bad) {
    if (bad) return 'bad';
    if (!msg) return '';
    if (/^✔|^保存|しました$|できました/.test(msg)) return 'good';
    if (/^⚠|中止|未保存|やめました/.test(msg)) return 'warn';
    if (/できません|失敗|ありません|知りません|エラー/.test(msg)) return 'bad';
    return '';
}

/// The transient half of the status line. The chips beside it are rebuilt by
/// drawStatus(); this is the one thing that changes because something was
/// *said* rather than because something *is*.
const status = { msg: '', bad: false };

function say(text, bad = false) {
    status.msg = text;
    status.bad = bad;
    drawStatus();
    // Every state change in this program passes through here on its way to
    // saying what happened, which makes it the one place the hint bar can be
    // kept honest without threading a call through eighty functions.
    drawHints();
}

/// Free space per pane, fetched when the pane lands somewhere new. Cached by
/// path: the status line redraws on every keystroke and a statvfs per `j`
/// would be a disk question asked two hundred times for one answer.
const disk = { left: { at: null, v: null }, right: { at: null, v: null } };
/// And the branch bar, cached the same way: it costs a `git status`, which is
/// a per-directory question and not a per-keystroke one.
const repo = { left: { at: null, v: null, drawn: null }, right: { at: null, v: null, drawn: null } };

async function freshenDisk(which) {
    const pane = state[which];
    const d = disk[which];
    if (!pane || pane.remote || pane.cwd === d.at) return;
    d.at = pane.cwd;
    try {
        // Straight through the bridge, not ask(): a pane that cannot answer
        // (an archive, a listing mid-change) is a chip that stays blank, not
        // a dialog.
        d.v = await window.cian.call('df', { pane: which });
    } catch { d.v = null; }
    try {
        const r = await window.cian.call('vcs', { pane: which });
        // On `kind`, not on `branch`: only git reports a branch, so keying on
        // it threw away every Subversion answer — and with it the menu's way
        // of telling which of the two groups belongs here.
        repo[which].v = r && r.kind ? r : null;
    } catch { repo[which].v = null; }
    repo[which].at = pane.cwd;
    drawStatus();
    // And the listing once, because the answer carries a badge per row now.
    // The status chip was the only thing this fed, so the first version of
    // the git column drew nothing: the marks arrive a moment after the rows
    // they belong to, and nothing asked for the rows again.
    //
    // Once per directory, tracked separately from `at`. Calling `draw` from
    // here re-enters this function, and the guard at the top is the *disk*
    // cache's — in a directory where something else reassigns `state` between
    // the two, that guard opens again and the pair spin. The window hung on
    // the first repository it was pointed at.
    if (repo[which].v && repo[which].v.marks && repo[which].drawn !== pane.cwd) {
        repo[which].drawn = pane.cwd;
        draw(which);
    }
}

/// The terminal build's status row (render.rs draw_status), chip for chip:
/// badge → counts → marks → the file under the cursor → the filter → the
/// disk → the running operation → the message. The badge and the message are
/// never dropped; the chips clip from the left (CSS does the dropping).
function drawStatus() {
    const which = state.focus;
    const pane = state[which];
    // The badge: which surface has the keys, and in what mode.
    const mode = term.on && term.focused ? ['S', '']
        : visual.on ? [which === 'left' ? 'L' : 'R', ' VISUAL']
        : filter.on ? [which === 'left' ? 'L' : 'R', ' FILTER']
        : [which === 'left' ? 'L' : 'R', ''];
    el.stBadge.textContent = mode[0] + mode[1];
    el.stBadge.className = mode[1] === ' VISUAL' ? 'visual' : mode[1] === ' FILTER' ? 'filter' : '';
    // …and the same colour on the frame of the surface that has the keys.
    //
    // cian-tui paints the *focused pane's border* with the mode's colour
    // (`focus_badge_color`, render.rs:2134) — so `/` turns the pane you are
    // narrowing green, and `:` turns it purple. The window painted only the
    // prompt row at the bottom of the screen, which is the one place the eye
    // is not: you look at the listing while you narrow it. Reported as the
    // green being in the wrong place, and it was.
    el.work.dataset.mode = term.on && term.focused ? 'shell'
        : visual.on ? 'visual'
        : filter.on ? (filter.mode === 'cmd' ? 'cmd' : 'search')
        : '';
    const chips = [];
    const chip = (cls, text) => {
        const s = document.createElement('span');
        s.className = cls;
        s.textContent = text;
        chips.push(s);
    };
    if (pane) {
        chip('n', tr(`${pane.entries.length} items`, `${pane.entries.length} 件`));
        if (pane.marked > 0) chip('mk', tr(`${pane.marked} marked`, `マーク ${pane.marked}`));
        const row = pane.entries[pane.cursor];
        if (row && !row.parent) chip('cur', row.name);
        // ミラーは*反対の*ペインを動かすモードなので、こちらのバーに出す。
        if (mirrorOn) chip('mir', tr('mirror', 'ミラー'));
        // **マスクは付けたまま歩くので、いちばん忘れられる。** 3つ先の
        // ディレクトリで空に見えて、理由が画面のどこにも無い、が防ぎたい形である。
        if (pane.mask) chip('msk', tr(`mask ${pane.mask} (${pane.entries.length})`, `マスク ${pane.mask} (${pane.entries.length} 件)`));
        if (pane.filter) chip('flt', tr(`filter /${pane.filter} (${pane.entries.length})`, `フィルタ /${pane.filter} (${pane.entries.length} 件)`));
    }
    // The branch, with ahead/behind and how many files are changed — green
    // when the tree is clean, amber when it is not. cian-tui's own chip
    // (render.rs), and the one line a developer glances at most.
    const g = repo[which]?.v;
    if (g && g.branch) {
        const bits = [`\u{e0a0} ${g.branch}`];
        if (g.ahead > 0) bits.push(`↑${g.ahead}`);
        if (g.behind > 0) bits.push(`↓${g.behind}`);
        if (g.changed > 0) bits.push(` ✚${g.changed}`);
        chip(g.changed > 0 ? 'git dirty' : 'git', bits.join(' '));
    }
    const d = disk[which]?.v;
    if (d && d.total > 0) {
        const usedPct = (d.total - d.available) / d.total;
        chip(`disk${usedPct >= 0.95 ? ' crit' : usedPct >= 0.8 ? ' warn' : ''}`,
            tr(`${human(d.available)} free / ${human(d.total)}`, `空き ${human(d.available)} / ${human(d.total)}`));
    }
    if (running) {
        // Per cent where the bytes are known — the same number the bar shows,
        // so the chip left behind by `b` is not a different measurement.
        const pct = running.bytesTotal > 0
            ? `${Math.round((running.bytes / running.bytesTotal) * 100)}%`
            : `${running.done ?? 0} / ${running.total}`;
        chip('op', `↻ ${running.verb} ${pct}`);
    }
    // Something is being asked of the engine and is taking a moment. It has
    // no percentage to report — `:du` cannot know how deep the tree is until
    // it has walked it — so this says only that the key landed.
    if (busy.n > 0) chip('op', tr('⋯ running', '⋯ 実行中'));
    el.stChips.replaceChildren(...chips);
    el.stMsg.textContent = status.msg ? `◂ ${status.msg}` : '';
    const kind = messageKind(status.msg, status.bad);
    el.stMsg.className = kind;
    // The active shell's own title on the right, the terminal build's rule:
    // suppressed while a message is showing — the message wins the space.
    el.stShell.textContent = !status.msg && term.on ? el.sTitle.textContent : '';
}

/// Bytes, in the width a listing can spare. A directory shows `—` as the
/// terminal build has it — a dash is "not a number here", where a blank reads
/// as a cell that failed to load. `..` alone shows nothing.
function size(row) {
    if (row.parent) return '';
    if (row.is_dir) return '—';
    const u = ['B', 'K', 'M', 'G', 'T', 'P', 'E'];
    let n = row.len, i = 0;
    while (n >= 1024 && i < u.length - 1) { n /= 1024; i++; }
    return (i === 0 ? n : n.toFixed(n < 10 ? 1 : 0)) + u[i];
}

/// Which surface the keys are actually in, said on `#work` so the stylesheet
/// can tell "this is the current pane" from "this is where you are typing".
/// The file pane wore the accent frame while the shell had the keyboard.
/// Whether one surface is filling the window (`F12`).
///
/// **A bool, not a name.** *Which* surface it is is not a second thing to
/// remember — it is whichever has the keys, asked at the moment of painting.
/// This used to store the answer instead (`'files'` / `'shell'`), decided when
/// F12 was pressed and never revisited: zoom the listing, press `Shift+J`, and
/// the keys went to the shell while the screen went on showing the listing.
/// You were typing into a surface that was `display: none`.
let zoomOn = false;

/// どのペインに読むパネルが嵌まっているか（`'left'` / `'right'` / 嵌まって
/// いなければ `null`）。
///
/// **端末版がこれで**（`viewer_dock`）、ファイルを開くと一覧のあった場所に
/// パネルが嵌まる。左に一覧・右に本文・下に一覧・本文・シェルの3つのパネルが残り、キーは
/// そのあいだを行ったり来たりできる。ウィンドウ版だけがウィンドウ全部を本文にしていて、
/// 一覧にもシェルにも戻れなかった。
///
/// **`viewer` の中ではなくここ。** `markFocus()` は起動のいちばん早い段階から
/// 呼ばれるのに、`const viewer` は 5000 行あとで、それまで触ると
/// ReferenceError になる（`let` の死角）。パネルの寸法と焦点の話は `zoomOn` と
/// 同じ段に置く。
let viewerDock = null;

/// Where the keys are, on the element the CSS reads.
///
/// The zoom target rides along because it is the same question: one surface
/// fills the window, and it is the focused one. Written here so it cannot be
/// set from somewhere that does not also know the focus has moved.
function markFocus() {
    const where = term.on && term.focused ? 'shell' : 'files';
    el.work.dataset.focus = where;
    el.work.dataset.zoom = zoomOn ? where : '';
    // 嵌まったパネルも表示領域の1つ。枠（3px）と、F12 で埋める側を、ペインと
    // まったく同じ言葉（`.active`）で言う。別の言葉で言うと、同じ問いに
    // 答える規則が2通りになる。
    el.view.classList.toggle('active', !!viewerDock && where === 'files' && state.focus === viewerDock);
    syncDockFocus();
}

/// 嵌まったパネルと一覧のあいだで、**DOM の焦点**も渡す。
///
/// cian のなかの「どこにキーがあるか」は `state.focus` が答えるが、ブラウザは
/// それを知らない。Monaco は自分の隠し textarea に焦点を握ったままで、
/// 一覧に移ったあと、こちらが拾わなかった1文字（`;` や `u`）がそのまま
/// ファイルに入る。渡すのではなく**手放させる**のが要点だ。
///
/// **変わった瞬間だけ動かす。** `draw()` は一覧を描き直すたびにここへ来るので、
/// 毎回 `focus()` を呼ぶと、パネルの `:` 欄に打っている途中でエディタ本体に
/// 焦点を奪われる。`stopPropagation` が同じ要素の先に登録されたハンドラを
/// 止められないのと同じ形が、焦点でも起きる。
let dockHadKeys = null;
function syncDockFocus() {
    const has = !!viewerDock && viewerHasKeys();
    const was = dockHadKeys;
    dockHadKeys = viewerDock ? has : null;
    if (!viewerDock || has === was) return;
    if (has) {
        const ed = pair.on ? pair.ed : viewer.ed;
        if (ed) ed.focus();
    } else {
        // **挿入したまま出ていかせない。**
        //
        // 端末版にはこの状態が無い。パネルから出る鍵は編集中には開かない
        // （`editing: false` を要求している）。ウィンドウ版はマウスがあるので、
        // 挿入の途中で隣の一覧をクリックできてしまい、「パネルは挿入中、
        // キーは一覧」という、どちらの前端の設計にも無い状態が作れた。
        // 下の blur と二重の備えだ: 焦点が外れそこねても、受けるほうが
        // 文字を待っていなければ本文は汚れない。
        leaveVimInsert();
        if (document.activeElement && el.view.contains(document.activeElement)) {
            document.activeElement.blur();
        }
    }
}

/// The one owner of "the keys are in the shell now".
///
/// Ten places set `term.focused` and nine of them also had to remember the
/// class beside it — so the frame and the flag drifted apart, and the tenth
/// site somebody adds next month would have drifted too. Same shape as the
/// undo stacks: if two things must move together, one function moves them.
function setShellFocus(on) {
    term.focused = on;
    el.shell.classList.toggle('on', on);
    // The preview borrows this panel's pixels; giving the shell the keys
    // gives them straight back, and taking them away brings the preview
    // again. cian-tui's bargain exactly (preview.rs): the PTY never stopped.
    if (preview.on) {
        if (on) paintPreview(null);
        else { preview.at = null; showPreview(); }
    }
    markFocus();
    // While zoomed, moving the keys moves which surface fills the window — so
    // the one that just appeared has to be told how big it now is.
    if (zoomOn) afterZoom();
}

/// Above this many entries a listing draws only what is on screen. Below it,
/// everything is built exactly as before — see the note in `draw`.
const VIRTUAL_FROM = 300;
/// Rows built above and below the visible window, so a small scroll does not
/// have to wait for a repaint to have something to show.
const VIRTUAL_PAD = 12;
/// One pending repaint per pane, cancelled by the next scroll event.
const scrollSoon = { left: 0, right: 0 };

/// A blank block standing in for rows that were not built. Keeps the
/// scrollbar the length it would have been.
function spacer(px) {
    const d = document.createElement('div');
    d.style.height = `${px}px`;
    d.style.flex = '0 0 auto';
    return d;
}

/// How tall one row is, measured rather than assumed: `--cell-h` follows the
/// font size, which Ctrl+= changes.
function rowHeight(rows) {
    const probe = rows.querySelector('.row');
    const h = probe ? probe.getBoundingClientRect().height : 0;
    if (h > 0) return h;
    const css = parseFloat(getComputedStyle(document.documentElement).getPropertyValue('--cell-h'));
    return css > 0 ? css : 26;
}

// ペインのタブが2つ以上ある場合だけ、タブの列を描く。タブが1つの列は、何も伝えないためである。
function drawTabStrip(which, root, pane) {
    const strip = root.querySelector('.tabs');
    if (!pane.tabs || pane.tabs.length < 2) {
        strip.replaceChildren();
    } else {
        strip.replaceChildren(...pane.tabs.map((name, i) => {
            const t = document.createElement('span');
            t.textContent = name;
            if (i === pane.tab) t.className = 'on';
            t.addEventListener('mousedown', () => goTab(which, { at: i }));
            return t;
        }));
    }
}

// ペインが見ている場所を、パンくずと履歴の ◀ ▶ で描く。
// リモートペインは `cwd` ではなく接続先とサーバのパスを出す。`cwd` は繋ぐ前の手元のフォルダを指すためである。
function drawCrumb(which, root, pane) {
    const where = pane.remote
        ? `${pane.remote}:${pane.remote_path ?? ''}`
        : pane.archive
            ? tr(`inside ${pane.archive.split(/[\\/]/).pop()}`, `${pane.archive.split(/[\\/]/).pop()} の中`)
            : (pane.flat ? `${pane.flat} — ${pane.cwd}` : pane.cwd);
    const crumb = root.querySelector('.crumb');
    const cut = Math.max(where.lastIndexOf('/'), where.lastIndexOf('\\'));
    const here = cut >= 0 && cut < where.length - 1 ? where.slice(cut + 1) : '';
    const parents = here ? where.slice(0, cut + 1) : where;
    const path = document.createElement('span');
    path.className = 'path';
    // 手元のフォルダでは、親フォルダを1つずつ押下して移動できるようにする。
    const clickable = !pane.remote && !pane.archive && !pane.flat;
    if (clickable) {
        let sofar = '';
        for (const seg of parents.split(/(?<=[\\/])/)) {
            sofar += seg;
            const at = sofar;
            const s2 = document.createElement('span');
            s2.className = 'seg';
            s2.textContent = seg;
            if (at.length > 1) {
                s2.addEventListener('mousedown', (e) => {
                    e.stopPropagation();
                    setShellFocus(false);
                    state.focus = which;
                    landOn(at.replace(/[\\/]$/, '') || '/', true).then(() => say(state[which].cwd));
                });
            }
            path.append(s2);
        }
    } else {
        path.append(document.createTextNode(parents));
    }
    const tail = document.createElement('span');
    tail.className = 'here';
    tail.textContent = here;
    path.append(tail);
    const nav = document.createElement('span');
    nav.className = 'nav';
    for (const [glyph, fwd, what] of [['◀', false, tr("back", '戻る')], ['▶', true, tr("forward", '進む')]]) {
        const b = document.createElement('span');
        b.className = 'navb';
        b.textContent = glyph;
        b.title = what;
        b.addEventListener('mousedown', (e) => {
            e.stopPropagation();
            setShellFocus(false);
            state.focus = which;
            step(fwd ? 'forward' : 'back');
        });
        nav.append(b);
    }
    crumb.replaceChildren(nav, path);
}

// 一覧の列の見出しを描き、並べ替えている列に ↑ か ↓ を付ける。見出しを押下すると、押下した列で並べ替える。
function drawColumnHeader(root, pane) {
    const head = root.querySelector('.dhead');
    if (head.dataset.built !== `${viewMode}/${lang}`) {
        head.dataset.built = `${viewMode}/${lang}`;
        head.replaceChildren();
        const cols = viewMode === 'details'
            ? [['glyph', '', null], ['name', tr("Name", '名前'), 'name'], ['cloud', '', null],
               ['size', tr("Size", 'サイズ'), 'size'], ['kind', tr("Kind", '種類'), 'ext'], ['when', tr("Date", '日時'), 'date']]
            : [['cloud', '', null], ['mark', '', null], ['glyph', '', null],
               ['name', tr("Name", '名前'), 'name'], ['size', tr("Size", 'サイズ'), 'size'], ['when', tr("Date", '日時'), 'date']];
        for (const [cls, label, key] of cols) {
            const c = document.createElement('span');
            c.className = cls;
            c.textContent = label;
            c.dataset.key = key || '';
            if (key) {
                c.classList.add('sortable');
                c.addEventListener('mousedown', () => applySort(key));
            }
            head.append(c);
        }
    }
    if (!head.hidden) {
        for (const c of head.children) {
            c.textContent = c.textContent.replace(/ [↑↓]$/, '');
            if (c.dataset.key && c.dataset.key === pane.sort_key) {
                c.textContent += pane.sort_reverse ? ' ↓' : ' ↑';
            }
        }
    }
}

// 1行の列（git・アイコン・名前・☁・大きさ・種類・日時）を、表示モードの並び順で返す。
function rowCells(which, row) {
    const name = document.createElement('span');
    name.className = 'name';
    name.textContent = row.parent ? '..' : row.name;
    if (viewMode === 'details') {
        const g = document.createElement('span');
        g.className = 'glyph';
        g.textContent = glyphFor(row);
        const cl = document.createElement('span');
        cl.className = 'cloud';
        cl.textContent = row.cloud ? '☁' : '';
        const len = document.createElement('span');
        len.className = 'size';
        len.textContent = size(row);
        const kind = document.createElement('span');
        kind.className = 'kind';
        kind.textContent = kindOf(row);
        const gb = gitBadge(which, row);
        const w = document.createElement('span');
        w.className = 'when';
        w.textContent = when(row);
        return [gb, g, name, cl, len, kind, w];
    } else {
        const mk = document.createElement('span');
        mk.className = 'mark';
        mk.textContent = row.marked ? '●' : '';
        const g = document.createElement('span');
        g.className = 'glyph';
        g.textContent = iconFor(row);
        const cl = document.createElement('span');
        cl.className = 'cloud';
        cl.textContent = row.cloud ? '☁' : '';
        const len = document.createElement('span');
        len.className = 'size';
        len.textContent = size(row);
        const w = document.createElement('span');
        w.className = 'when';
        w.textContent = when(row);
        return [gitBadge(which, row), cl, mk, g, name, len, w];
    }
}

// 一覧の i 行目の要素を作る。押下・ダブルクリック・右クリック・ドラッグの処理も付ける。
// 修飾キー付きの押下はカーソルを動かさずにマークを足す。修飾キーは Mac が Cmd、ほかは Ctrl である。
function rowNode(which, pane, row, i) {
    const div = document.createElement('div');
    div.className = 'row'
        + (row.is_dir ? ' dir' : '')
        + kindClassOf(row)
        + (row.marked ? ' marked' : '')
        + (i === pane.cursor ? ' cursor' : '');
    if (!row.parent && !pane.remote && !pane.archive && window.cian.startDrag) {
        div.draggable = true;
        div.addEventListener('dragstart', (e) => {
            const marked = pane.entries.filter((x) => x.marked && !x.parent);
            const paths = (marked.length ? marked : [row]).map((x) => x.path);
            e.preventDefault();
            window.cian.startDrag(paths);
        });
    }
    div.append(...rowCells(which, row));
    div.addEventListener('mousedown', async (e) => {
        state.focus = which;
        if (ADD_TO_MARKS(e)) {
            e.preventDefault();
            const next = await ask('mark', { pane: which, at: i });
            if (next) { state[which] = next; draw(which); }
            return;
        }
        pane.cursor = i;
        draw('left'); draw('right');
    });
    div.addEventListener('dblclick', () => { state.focus = which; enter(); });
    div.addEventListener('contextmenu', (e) => {
        e.preventDefault();
        state.focus = which;
        pane.cursor = i;
        draw('left'); draw('right');
        openMenu(CONTEXT);
    });
    return div;
}

// 一覧の行を描く。行の数が VIRTUAL_FROM 以上の場合は、見えている行の前後だけを作り、残りは空白の要素で高さを保つ。
// カーソルを動かすたびに全行を作り直すと、5,000行のフォルダで1打鍵に約0.6秒かかるためである。
function drawRows(which, root, pane) {
    const rows = root.querySelector('.rows');
    const frag = document.createDocumentFragment();
    rows.classList.toggle('details', viewMode === 'details');
    rows.classList.toggle('classic', viewMode === 'classic');
    // 端末版と同じく、ペインの幅が足りない場合は日時と大きさの列を外す。
    const ch = FONT.at / 2;
    root.classList.toggle('no-when', viewMode !== 'details' && root.clientWidth < 52 * ch);
    root.classList.toggle('no-size', viewMode !== 'details' && root.clientWidth < 34 * ch);
    root.classList.toggle('no-cloud', !pane.entries.some((e) => e.cloud));
    drawColumnHeader(root, pane);
    const virtual = pane.entries.length >= VIRTUAL_FROM;
    const cellH = virtual ? rowHeight(rows) : 0;
    let from = 0;
    let to = pane.entries.length;
    if (virtual) {
        const seen = Math.max(1, Math.ceil(rows.clientHeight / cellH));
        const top = Math.floor(rows.scrollTop / cellH);
        const lo = Math.min(top, pane.cursor);
        const hi = Math.max(top + seen, pane.cursor);
        from = Math.max(0, lo - VIRTUAL_PAD);
        to = Math.min(pane.entries.length, hi + VIRTUAL_PAD);
        if (from > 0) frag.append(spacer(from * cellH));
    }
    pane.entries.slice(from, to).forEach((row, n) => frag.append(rowNode(which, pane, row, from + n)));
    if (virtual && to < pane.entries.length) frag.append(spacer((pane.entries.length - to) * cellH));
    rows.replaceChildren(frag);

    const at = virtual
        ? rows.querySelector('.row.cursor')
        : rows.children[pane.cursor];
    if (at) at.scrollIntoView({ block: 'nearest' });
    if (virtual && !rows.dataset.watching) {
        rows.dataset.watching = '1';
        rows.addEventListener('scroll', () => {
            if (scrollSoon[which]) return;
            scrollSoon[which] = requestAnimationFrame(() => {
                scrollSoon[which] = 0;
                if (state[which]) draw(which);
            });
        }, { passive: true });
    }
}

function draw(which) {
    const pane = state[which];
    const root = el[which];
    root.classList.toggle('active', state.focus === which);
    markFocus();
    if (!pane) return;
    root.classList.toggle('remote', !!pane.remote);
    drawTabStrip(which, root, pane);
    drawCrumb(which, root, pane);
    drawRows(which, root, pane);
    // 再描画のたびに状態行を描き直す。ディスクの空きは、別の場所へ移った場合だけ読み直す。
    drawStatus();
    freshenDisk(which);
    placeGrips();
}

/// How many engine calls are outstanding and have been slow enough to be
/// worth admitting to.
///
/// `:du` over a big tree takes seconds, and the window said nothing at all
/// while it did — no way to tell "working" from "the key did not land".
/// Anything under a quarter of a second stays silent, because a chip that
/// flashes on every keystroke is worse than no chip.
const busy = { n: 0 };
/// `:mirror` が入っているか。状態の正は engine で、これはチップを描くための複製。
let mirrorOn = false;
const BUSY_AFTER_MS = 250;

async function ask(method, params) {
    let slow = null;
    let counted = false;
    slow = setTimeout(() => {
        counted = true;
        busy.n += 1;
        drawStatus();
    }, BUSY_AFTER_MS);
    try {
        // Every request states where both cursors are. The cursor moves here,
        // on every `j`, without asking the engine — so the engine's own copy
        // went stale, and `r` after three presses of `j` renamed a file three
        // rows up. Both, not just the focused one, because `=` compares what
        // the two of them are pointing at. Stated once, here, rather than
        // remembered at each of the dozen call sites.
        if (state.left && state.right) {
            params = {
                cursors: { left: state.left.cursor, right: state.right.cursor },
                ...params,
            };
        }
        const reply = await window.cian.call(method, params);
        // **ミラーが動かしたもう片方は、同じ息で届く。** そうしないと、次に
        // 何かが起きるまで反対のペインは古い場所を描いたままになる。engine が
        // 両方のペインを持っているので、追随させるのもエンジンの仕事である
        // （cian-server `mirror_follow`）。
        if (reply && reply.mirrored) {
            const m = reply.mirrored;
            if (m.said) say(m.said);
            else {
                const other = state.focus === 'left' ? 'right' : 'left';
                state[other] = m;
                draw(other);
            }
            delete reply.mirrored;
        }
        return reply;
    } catch (e) {
        say(String(e.message || e), true);
        return null;
    } finally {
        clearTimeout(slow);
        if (counted) { busy.n -= 1; drawStatus(); }
    }
}

/// `Shift+P` — the files themselves, for Finder or Explorer to paste.
///
/// `p` puts the path text on the clipboard. These are two different things and
/// the terminal build keeps them on two keys for a reason: pasting a path into
/// a folder is not pasting a file into it.
async function clipFiles() {
    const r = await ask('clipfiles', { pane: state.focus });
    if (!r) return;
    say(tr(`${r.count} on the clipboard (Finder can paste them)`, `${r.count} 件をクリップボードへ（Finder で貼り付けられます）`));
}

async function refresh() {
    const s = await ask('state', {});
    if (!s) return;
    state.left = s.left;
    state.right = s.right;
    draw('left'); draw('right');
    say(tr(`${state.left.entries.length} / ${state.right.entries.length} items`, `${state.left.entries.length} 件 / ${state.right.entries.length} 件`));
}

/// Mark the row under the cursor, or every row.
/// Mark, and step. `Space` steps down and `Shift+Space` up — the terminal
/// build has both, because marking a run upwards is as common as downwards
/// and doing it with Space and k is two hands' worth of keys.
async function mark(all, step = 1) {
    const which = state.focus;
    const next = await ask(all ? 'markall' : 'mark', { pane: which });
    if (!next) return;
    if (!all && step < 0) {
        // The engine always steps down after marking; going up is two steps
        // back from where it left the cursor.
        next.cursor = Math.max(0, next.cursor - 2);
    }
    state[which] = next;
    draw(which);
    say(next.marked ? tr(`${next.marked} marked`, `${next.marked} 件マーク`) : tr('nothing marked', 'マークなし'));
}

/// The bar, while an operation is running.
///
/// Shown for as long as the work takes, as the terminal build shows it, and
/// dismissed with `b` *without cancelling* — the status chip carries the rest.
/// `op_bar_hidden` there, `prog.hidden` here.
const prog = { hidden: false, stalledAt: 0 };

/// A path shortened from the middle, keeping both ends — the terminal
/// build's `truncate_middle`. Both ends carry: the head says which volume or
/// project, the tail says which file. Cutting either off answers half the
/// question the line exists to answer.
///
/// **桁で測る、UTF-16 の単位ではなく。** 端末版の `truncate_middle` は
/// 「全角は2つぶん」で予算を切っていて、こちらは `text.length` で切っていた
/// **同じパスを二つの前端が違う長さに詰めていた**（日本語のフォルダ名が
/// あるとウィンドウ版は倍近く残し、枠からはみ出す）。`scripts/widths.py`。
function truncateMiddle(text, max = 68) {
    if (cellWidth(text) <= max) return text;
    const keep = max - 1;
    const headBudget = Math.ceil(keep / 2);
    const tailBudget = keep - headBudget;
    const take = (chars, budget) => {
        let out = '';
        let used = 0;
        for (const ch of chars) {
            const w = cellWidth(ch);
            if (used + w > budget) break;
            out += ch;
            used += w;
        }
        return out;
    };
    const head = take([...text], headBudget);
    const tail = take([...text].reverse(), tailBudget);
    return `${head}…${[...tail].reverse().join('')}`;
}

/// 進捗の枠を畳む。**`prog` は状態、`el.prog` が枠**で、状態だけ畳んでも枠は
/// 残る。転送の終わりがそれで、「100%」のまま画面に居座っていた。畳む手段を
/// 1つにして、`drawProg()` の呼び忘れが起きないようにする。
function hideProg() {
    prog.hidden = true;
    drawProg();
}

/// 経過の言い方である。
///
/// **ミリ秒は短い仕事のためのものである。** 2GB のチェックサムが終わったとき、
/// 状態行は「チェックサム 1 件（103262 ms）」と言った。正しい数であるが、
/// 読める形ではない。1秒を超えたら秒で、1分を超えたら
/// 分と秒で言う。`always` は状態行の中の言い方で、始まったばかりでも
/// 「0秒」と言う（刻みが ms と秒で跳ぶと、動いて見えないためである）。
function tookText(ms, always = false) {
    const n = Math.max(0, Math.round(ms || 0));
    if (!always && n < 1000) return `${n} ms`;
    const secs = Math.round(n / 1000);
    return secs >= 60
        ? tr(`${Math.floor(secs / 60)}m${secs % 60}s`, `${Math.floor(secs / 60)}分${secs % 60}秒`)
        : tr(`${secs}s`, `${secs}秒`);
}

function drawProg() {
    if (!running || prog.hidden) { el.prog.hidden = true; return; }
    el.prog.hidden = false;
    el.pHead.textContent = tr(`${running.verb}`, `${running.verb}中`);
    el.pNow.textContent = truncateMiddle(running.path || '');
    // By bytes where they are known, by files otherwise — cian-core's own
    // rule (Progress::fraction), so the bar and the numbers cannot disagree.
    const frac = running.bytesTotal > 0
        ? running.bytes / running.bytesTotal
        : (running.total > 0 ? running.done / running.total : 0);
    el.pFill.style.width = `${Math.round(Math.min(1, frac) * 100)}%`;
    const elapsed = tookText(running.ms ?? 0, true);
    const bytes = running.bytesTotal > 0
        ? `${human(running.bytes)} / ${human(running.bytesTotal)}   `
        : '';
    // Stalled: the work has not reported for a while. Said plainly, because a
    // bar that has not moved in twenty seconds is otherwise indistinguishable
    // from a program that has died.
    const still = prog.stalledAt && performance.now() - prog.stalledAt > 8000
        ? tr(`   ⚠ nothing for ${Math.round((performance.now() - prog.stalledAt) / 1000)}s`, `   ⚠ ${Math.round((performance.now() - prog.stalledAt) / 1000)} 秒動いていません`)
        : '';
    el.pNum.textContent =
        tr(`${Math.round(Math.min(1, frac) * 100)}%   ${bytes}(${running.done} / ${running.total})   ·   ${elapsed}${still}`, `${Math.round(Math.min(1, frac) * 100)}%   ${bytes}(${running.done} / ${running.total} 件)   ·   ${elapsed}${still}`);
}
