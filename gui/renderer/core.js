'use strict';
// 画面全体の状態（state・el）と、言語・状態行・一覧の描画・エンジンへの問い合わせを定義する。

/// 画面の言語である。初期設定は日本語で、init.lua の `cian.set_option("lang", "en")` で英語にする。
/// `tr(en, ja)` の形は端末版と同じにする。メニューで切り替えた言語は保存しない。言語は両前端が読む init.lua が決めるためである。
let lang = 'ja';

function tr(en, ja) {
    return lang === 'en' ? en : ja;
}

/// 言語を切り替え、文字を含む画面をすべて描き直す。切り替えた言語は保存しない（端末版の `ToggleId::Lang` と同じ）。
/// 保存すると、同じパソコンの端末版と言語が食い違うためである。
function setLang(next) {
    if (next === lang) return;
    lang = next;
    paintMarkup();
    // 表示中の画面をすべて描き直す。一覧の見出し・状態行・ヒントの行と、開いているメニューを描き直す。
    draw('left');
    draw('right');
    drawStatus();
    drawHints();
    if (menu.spec) drawMenu();
    say(tr('Language: English', '言語: 日本語'));
}

/// index.html に直接書いた文言を、現在の言語にする。言語を切り替えた際も呼ぶ。
/// index.html の文言は日本語のまま残す。`scripts/requests.py` が確認のボタンの「キャンセル」を照合し、起動直後にも表示するためである。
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

/// 左右のペインの状態を、エンジンが最後に返した形で持つ。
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

/// 実行中の操作である。進捗の表示先と、Esc で中断する対象にするためである。
let running = null;

/// 実行の前に確認する。利用者が明示的に実行を選んだ場合だけ true を返す。
/// ディスクを変える操作は、すべてこの関数を通す。`choices.refuse` に断る側の名前を渡すと、Enter は「断る」になる。
function confirm(head, body, choices = {}) {
    el.ask.querySelector('.head').textContent = head;
    el.ask.querySelector('.body').textContent = body;
    const yesBtn = el.ask.querySelector('[data-answer="yes"]');
    // 通常の答えの名前は質問ごとに変えられる（転送の Enter は「既存を飛ばす」、削除の Enter は「ゴミ箱へ」）。
    // 強い答えは端末版と同じく別の文字に割り当てる（`a` は上書き、`r` は名前を変えて実行）。
    const noBtn = el.ask.querySelector('[data-answer="no"]');
    const noText = noBtn.textContent;
    const yesKey = choices.refuse ? 'y' : 'Enter';
    yesBtn.textContent = tr(`${choices.yes ?? 'Do it'}  (${yesKey})`, `${choices.yes ?? '実行'}  (${yesKey})`);
    if (choices.refuse) noBtn.textContent = `${choices.refuse}  (Enter)`;
    // 強調の色は、Enter で選ばれるボタンに付ける。
    yesBtn.classList.toggle('go', !choices.refuse);
    noBtn.classList.toggle('go', Boolean(choices.refuse));
    const extras = choices.extras ?? [];
    for (const x of extras) {
        const b = document.createElement('button');
        b.dataset.answer = x.key;
        b.textContent = `${x.label}  (${x.key})`;
        yesBtn.before(b);
    }
    el.ask.hidden = false;
    // フォーカスは、Enter で選ばれるボタンに置く。Enter はフォーカスに関係なく決まるため、別のボタンに置くと表示と食い違う。
    (choices.refuse ? noBtn : yesBtn).focus();
    return new Promise((resolve) => {
        const done = (answer) => {
            el.ask.hidden = true;
            el.ask.removeEventListener('click', onClick);
            document.removeEventListener('keydown', onKey, true);
            for (const b of el.ask.querySelectorAll('.buttons button')) {
                if (b.dataset.answer !== 'yes' && b.dataset.answer !== 'no') b.remove();
            }
            yesBtn.textContent = tr('Do it  (Enter)', '実行  (Enter)');
            noBtn.textContent = noText;
            yesBtn.classList.add('go');
            noBtn.classList.remove('go');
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
            else if (e.key === 'Enter') { e.stopPropagation(); done(!choices.refuse); }
            else if (e.key === 'y') { e.stopPropagation(); done(true); }
            else if (extras.some((x) => x.key === e.key)) { e.stopPropagation(); done(e.key); }
            else if (e.key !== 'Tab') { e.stopPropagation(); }
        };
        el.ask.addEventListener('click', onClick);
        // capture で受け、一覧のキー処理に渡さない。
        document.addEventListener('keydown', onKey, true);
    });
}

/// メッセージの種類を、文の中の記号と語から判定する（端末版の `message_color` と同じ）。
/// 呼び出し側では種類を決めない。メッセージを出す箇所が多いためである。種類の判定で、中断と完了を別の色で表示する。
function messageKind(msg, bad) {
    if (bad) return 'bad';
    if (!msg) return '';
    if (/^✔|^保存|しました$|できました/.test(msg)) return 'good';
    if (/^⚠|中止|未保存|やめました/.test(msg)) return 'warn';
    if (/できません|失敗|ありません|知りません|エラー/.test(msg)) return 'bad';
    return '';
}

/// 状態行のメッセージの部分である。チップは drawStatus() が状態から描き直し、メッセージは処理が報告した文を表示する。
const status = { msg: '', bad: false };

function say(text, bad = false) {
    status.msg = text;
    status.bad = bad;
    drawStatus();
    // 状態の変化はすべて say() でメッセージを表示する。そのため、ヒントの行も say() で描き直す。
    drawHints();
}

/// ペインごとの空き容量を、パスごとに記録する。状態行は打鍵のたびに描き直し、`j` のたびに容量を問い合わせないためである。
const disk = { left: { at: null, v: null }, right: { at: null, v: null } };
/// ブランチの状態も、同じくパスごとに記録する。`git status` を実行するため、打鍵のたびではなくディレクトリごとに問い合わせる。
const repo = { left: { at: null, v: null, drawn: null }, right: { at: null, v: null, drawn: null } };

async function freshenDisk(which) {
    const pane = state[which];
    const d = disk[which];
    if (!pane || pane.remote || pane.cwd === d.at) return;
    d.at = pane.cwd;
    try {
        // `ask()` を通さずに直接問い合わせる。答えられないペイン（書庫・切り替え中の一覧）でダイアログを出さず、チップを空にするためである。
        d.v = await window.cian.call('df', { pane: which });
    } catch { d.v = null; }
    try {
        const r = await window.cian.call('vcs', { pane: which });
        // `branch` ではなく `kind` で判定する。ブランチを返すのは git だけで、`branch` で判定すると svn の答えを使えないためである。
        repo[which].v = r && r.kind ? r : null;
    } catch { repo[which].v = null; }
    repo[which].at = pane.cwd;
    drawStatus();
    // 一覧を1回だけ描き直す。答えに行ごとの印が含まれ、印は行より後に届くためである。
    // 描き直しはディレクトリごとに1回にし、`at` とは別に記録する。`draw` が関数を再び呼び、無限に繰り返すのを防ぐためである。
    if (repo[which].v && repo[which].v.marks && repo[which].drawn !== pane.cwd) {
        repo[which].drawn = pane.cwd;
        draw(which);
    }
}

/// 状態行を、端末版（render.rs の draw_status）と同じ順で描く。モード・件数・マーク・カーソルのファイル・絞り込み・空き容量・実行中の操作・メッセージの順である。
/// モードとメッセージは常に表示し、ほかのチップは幅が足りない場合に左から CSS が省く。
function drawStatus() {
    const which = state.focus;
    const pane = state[which];
    // モードのチップは、フォーカスのある画面と、画面のモードを表す。
    const mode = term.on && term.focused ? ['S', '']
        : visual.on ? [which === 'left' ? 'L' : 'R', ' VISUAL']
        : filter.on ? [which === 'left' ? 'L' : 'R', ' FILTER']
        : [which === 'left' ? 'L' : 'R', ''];
    el.stBadge.textContent = mode[0] + mode[1];
    el.stBadge.className = mode[1] === ' VISUAL' ? 'visual' : mode[1] === ' FILTER' ? 'filter' : '';
    // フォーカスのある画面の枠も、モードと同じ色にする（端末版の `focus_badge_color` と同じ）。
    // `/` では絞り込んでいるペインの枠が緑に、`:` では紫になる。利用者は入力行ではなく一覧を見ているためである。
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
        // ミラーは反対のペインを動かすモードのため、現在のペインの状態行に表示する。
        if (mirrorOn) chip('mir', tr('mirror', 'ミラー'));
        // マスクを付けたまま移動すると、一覧が空に見える理由が画面に無くなるため、チップで表示する。
        if (pane.mask) chip('msk', tr(`mask ${pane.mask} (${pane.entries.length})`, `マスク ${pane.mask} (${pane.entries.length} 件)`));
        if (pane.filter) chip('flt', tr(`filter /${pane.filter} (${pane.entries.length})`, `フィルタ /${pane.filter} (${pane.entries.length} 件)`));
    }
    // ブランチを、先行・遅れの件数と変更したファイルの数と一緒に表示する（端末版と同じ）。変更が無い場合は緑、ある場合は黄色にする。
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
        // バイト数が分かる場合は百分率で表示する。`b` で進捗バーを隠した後も、進捗バーと同じ数を表示するためである。
        const pct = running.bytesTotal > 0
            ? `${Math.round((running.bytes / running.bytesTotal) * 100)}%`
            : `${running.done ?? 0} / ${running.total}`;
        chip('op', `↻ ${running.verb} ${pct}`);
    }
    // エンジンへの要求に時間がかかっている間は「実行中」と表示する。`:du` などは割合を出せず、キーが届いたことだけを表示する。
    if (busy.n > 0) chip('op', tr('⋯ running', '⋯ 実行中'));
    el.stChips.replaceChildren(...chips);
    el.stMsg.textContent = status.msg ? `◂ ${status.msg}` : '';
    const kind = messageKind(status.msg, status.bad);
    el.stMsg.className = kind;
    // 右端には実行中のシェルのタイトルを表示する。メッセージの表示中は、メッセージを優先する（端末版と同じ）。
    el.stShell.textContent = !status.msg && term.on ? el.sTitle.textContent : '';
}

/// 一覧のサイズの欄の文字を返す。ディレクトリはダッシュの記号を表示する（端末版と同じ）。空欄だと読み込みの失敗に見えるためである。`..` は何も表示しない。
function size(row) {
    if (row.parent) return '';
    if (row.is_dir) return '—';
    const u = ['B', 'K', 'M', 'G', 'T', 'P', 'E'];
    let n = row.len, i = 0;
    while (n >= 1024 && i < u.length - 1) { n /= 1024; i++; }
    return (i === 0 ? n : n.toFixed(n < 10 ? 1 : 0)) + u[i];
}

/// 1つの画面がウィンドウを埋めているか（`F12`）を表す。どの画面かは記録せず、描く時点でフォーカスのある画面を使う。
/// 画面の名前を記録すると、F12 の後に Shift+J でフォーカスを移した場合に、表示とフォーカスがずれるためである。
let zoomOn = false;

/// 読むためのパネルを並べたペインである（端末版の `viewer_dock` と同じ）。値は `'left'`・`'right'`・`null` である。
/// core.js に置く。起動直後に呼ぶ `markFocus()` が、後で定義する `viewer` を読むと ReferenceError になるためである。
let viewerDock = null;

/// フォーカスのある画面を、CSS が読む要素に書く。F12 で広げる対象も同じ関数で決め、フォーカスとずれないようにする。
function markFocus() {
    const where = term.on && term.focused ? 'shell' : 'files';
    el.work.dataset.focus = where;
    el.work.dataset.zoom = zoomOn ? where : '';
    // 並べたパネルも、ペインと同じ `.active` で枠と F12 の対象を表す。別の名前を使うと、同じ判定の規則が2つになるためである。
    el.view.classList.toggle('active', !!viewerDock && where === 'files' && state.focus === viewerDock);
    syncDockFocus();
}

/// 並べたパネルと一覧の間で、DOM のフォーカスも移す。Monaco にフォーカスが残ると、一覧で処理しなかった文字がファイルに入るためである。
/// 移すのは、操作する画面が変わった時だけにする。`draw()` のたびに移すと、パネルの `:` 欄の入力中にエディタへ移るためである。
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
        // 挿入モードのまま一覧へ移る場合は、挿入モードを抜ける。マウスで一覧を押下すると、挿入モードのままフォーカスが一覧に移るためである。
        // 下の blur と合わせ、フォーカスが外れなかった場合も本文に文字が入らないようにする。
        leaveVimInsert();
        if (document.activeElement && el.view.contains(document.activeElement)) {
            document.activeElement.blur();
        }
    }
}

/// シェルにフォーカスを移す唯一の関数である。`term.focused` と枠の class を同じ関数で切り替え、2つがずれないようにする。
function setShellFocus(on) {
    term.focused = on;
    el.shell.classList.toggle('on', on);
    // プレビューはシェルのパネルを使うため、シェルにフォーカスを移すとプレビューを消し、外すと再び表示する（端末版の preview.rs と同じ）。
    if (preview.on) {
        if (on) paintPreview(null);
        else { preview.at = null; showPreview(); }
    }
    markFocus();
    // 広げている間にフォーカスを移すと、ウィンドウを埋める画面が変わるため、新しく表示した画面に大きさを伝える。
    if (zoomOn) afterZoom();
}

/// 一覧の件数が VIRTUAL_FROM を超えると、画面に見える行だけを作る。下回る場合は全行を作る（`draw` のコメントを参照）。
const VIRTUAL_FROM = 300;
/// 見える範囲の上下に余分に作る行の数である。少しのスクロールで、描き直しを待たずに行を表示するためである。
const VIRTUAL_PAD = 12;
/// ペインごとに、予約した描き直しを1つ持つ。次のスクロールで取り消す。
const scrollSoon = { left: 0, right: 0 };

/// 作らなかった行の代わりに置く空白の要素を作る。スクロールバーの長さを全行の長さに保つためである。
function spacer(px) {
    const d = document.createElement('div');
    d.style.height = `${px}px`;
    d.style.flex = '0 0 auto';
    return d;
}

/// 1行の高さを、実際の行を測って返す。`--cell-h` は文字の大きさに従い、Ctrl+= で変わるためである。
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
// リモートペインは `cwd` ではなく接続先とサーバのパスを出す。`cwd` は接続する前の手元のフォルダを指すためである。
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

/// エンジンへの要求のうち、時間がかかっている件数である。`:du` のような長い処理の間に、動いていることを表示するためである。
/// 0.25 秒以内に終わる要求は数えない。打鍵のたびにチップが点滅するためである。
const busy = { n: 0 };
/// `:mirror` の状態である。状態の正はエンジンにあり、ウィンドウ版の変数はチップを描くためのコピーである。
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
        // すべての要求に、左右のカーソルの位置を添える。カーソルはエンジンに問い合わせずに動き、エンジンの位置が古くなるためである。
        // `=` が左右のカーソルの行を比べるため、両方を送る。
        if (state.left && state.right) {
            params = {
                cursors: { left: state.left.cursor, right: state.right.cursor },
                ...params,
            };
        }
        const reply = await window.cian.call(method, params);
        // ミラーで動いた反対のペインも、同じ応答で描き直す。描き直さないと、反対のペインが古い場所を表示し続ける（エンジンの `mirror_follow`）。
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

/// `Shift+P` で、ファイルそのものをクリップボードに送り、Finder やエクスプローラで貼り付けられるようにする。
/// `p` はパスの文字を送る。フォルダにパスを貼り付けても、ファイルは貼り付けられないため、2つのキーに分ける（端末版と同じ）。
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

/// カーソルの行か全行をマークし、カーソルを移す。`Space` は下へ、`Shift+Space` は上へ移す（端末版と同じ）。
async function mark(all, step = 1) {
    const which = state.focus;
    const next = await ask(all ? 'markall' : 'mark', { pane: which });
    if (!next) return;
    if (!all && step < 0) {
        // エンジンはマークの後に常に1行下へ移すため、上へ移す場合は2行戻す。
        next.cursor = Math.max(0, next.cursor - 2);
    }
    state[which] = next;
    draw(which);
    say(next.marked ? tr(`${next.marked} marked`, `${next.marked} 件マーク`) : tr('nothing marked', 'マークなし'));
}

/// 操作の実行中に出す進捗バーの状態である。`b` で中断せずに隠し、残りは状態行のチップで表示する（端末版の `op_bar_hidden` と同じ）。
const prog = { hidden: false, stalledAt: 0 };

/// パスを、両端を残して中央を省く（端末版の `truncate_middle` と同じ）。先頭でボリュームを、末尾でファイルを読めるようにするためである。
/// 長さは UTF-16 の単位ではなく表示の桁で測る。字数で測ると、日本語のパスが枠からはみ出すためである（`scripts/widths.py`）。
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

/// 進捗の枠を閉じる唯一の関数である。`prog` は状態、`el.prog` は枠で、状態だけを変えると枠が「100%」のまま残るためである。
function hideProg() {
    prog.hidden = true;
    drawProg();
}

/// 経過時間を文字にする。1秒を超えたら秒で、1分を超えたら分と秒で表示する。ミリ秒の大きな数は読みにくいためである。
/// `always` は状態行の表示で、開始直後も「0秒」と表示する。単位が ms と秒で切り替わると、動いて見えないためである。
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
    // バイト数が分かる場合はバイト数で、分からない場合はファイル数で割合を出す（cian-core の Progress::fraction と同じ）。
    const frac = running.bytesTotal > 0
        ? running.bytes / running.bytesTotal
        : (running.total > 0 ? running.done / running.total : 0);
    el.pFill.style.width = `${Math.round(Math.min(1, frac) * 100)}%`;
    const elapsed = tookText(running.ms ?? 0, true);
    const bytes = running.bytesTotal > 0
        ? `${human(running.bytes)} / ${human(running.bytesTotal)}   `
        : '';
    // 報告がしばらく無い場合は、止まっていることを表示する。表示しないと、止まった処理と終了したプログラムを区別できないためである。
    const still = prog.stalledAt && performance.now() - prog.stalledAt > 8000
        ? tr(`   ⚠ nothing for ${Math.round((performance.now() - prog.stalledAt) / 1000)}s`, `   ⚠ ${Math.round((performance.now() - prog.stalledAt) / 1000)} 秒間、進捗がありません`)
        : '';
    el.pNum.textContent =
        tr(`${Math.round(Math.min(1, frac) * 100)}%   ${bytes}(${running.done} / ${running.total})   ·   ${elapsed}${still}`, `${Math.round(Math.min(1, frac) * 100)}%   ${bytes}(${running.done} / ${running.total} 件)   ·   ${elapsed}${still}`);
}
