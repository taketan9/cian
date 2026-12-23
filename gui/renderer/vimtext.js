'use strict';
// エディタの vim の取り消しとテキストオブジェクトと、行の変換のコマンドを定義する。

/// `ci{` などの括弧の内側を monaco-vim へ割り当てたかを記録する。
/// monaco-vim は割り当てを表の先頭に積むため、エディタを開き直すたびに足さない。
let innerBlockMapped = false;

/// monaco-vim の `ignoreCount` を常に 0 にし、書き込みを無視させる。Monaco は複数カーソルの挿入を1つの変更として届けるため、
/// 数が引かれずに残り、マクロと `.` が後の打鍵を記録から失うためである。
function neutraliseIgnoreCount() {
    // eslint-disable-next-line no-undef
    const gs = MonacoVim.VimMode.Vim.getVimGlobalState_();
    const log = gs && gs.macroModeState && gs.macroModeState.lastInsertModeChanges;
    if (!log || log.cianCounted) return;
    Object.defineProperty(log, 'cianCounted', { value: true });
    Object.defineProperty(log, 'ignoreCount', { get: () => 0, set: () => {}, configurable: true });
}

/// vim のキーが向かうエディタを返す。並べた画面ではフォーカスのある側（無ければ右）を返す。
function vimEditor() {
    if (pair.on && pair.ed) {
        const l = pair.ed.getOriginalEditor(), r = pair.ed.getModifiedEditor();
        return l.hasTextFocus() ? l : r;
    }
    return viewer.ed;
}

/// vim のキーが向かうエディタに付いている vim を返す。並べた画面は左右に1つずつ持つ。
function activeVim() {
    const ed = vimEditor();
    if (!ed) return null;
    if (pair.on) {
        const i = ed === pair.ed.getOriginalEditor() ? 0 : 1;
        const vim = pair.vims && pair.vims[i];
        return vim ? { ed, vim } : null;
    }
    return viewer.vim ? { ed, vim: viewer.vim } : null;
}
/// vim の取り消しの単位（挿入に入る打鍵から Esc まで）を、モデルごとに挿入の前後の版として記録する。
/// Monaco は挿入を2つ以上の単位に区切るため、`u` は記録した前の版まで一度に戻す。
const vimUndo = new WeakMap();
let vimPre = null;       // 挿入に入る打鍵の直前の版
let vimFrom = null;      // 実行中の挿入が始まった版
let vimInsert = false;

function vimUndoBook(model) {
    let b = vimUndo.get(model);
    if (!b) {
        b = { undo: new Map(), redo: new Map() };
        vimUndo.set(model, b);
        model.onDidChangeContent((e) => { if (!e.isUndoing && !e.isRedoing) b.redo.clear(); });
    }
    return b;
}

function noteVimMode(e, ed = viewer.ed) {
    const model = ed && ed.getModel();
    if (!model || !e) return;
    const now = model.getAlternativeVersionId();
    const inserting = e.mode === 'insert' || e.mode === 'replace';
    // 挿入に入るたびに `ignoreCount` を無効にする（`neutraliseIgnoreCount` を参照）。
    // `resetVimGlobalState_` が状態を作り直すと、無効にした設定が失われるためである。
    if (inserting) neutraliseIgnoreCount();
    if (inserting && !vimInsert) {
        vimFrom = vimPre ?? now;
    } else if (!inserting && vimInsert && vimFrom !== null) {
        if (now !== vimFrom) vimUndoBook(model).undo.set(now, vimFrom);
        vimFrom = null;
    }
    // 挿入を抜けたら Monaco の取り消しの単位を区切る。
    // 区切らないと、次の変更が今の挿入と同じ単位に混ざり、`u` が挿入の後の版に止まらないためである。
    if (!inserting && vimInsert) ed.pushUndoStop();
    vimInsert = inserting;
}

/// `to` の版になるまで Monaco の取り消し（やり直し）を重ね、版が動かなくなったら止める。
/// 目標を越えたら1手だけ戻す。戻りすぎると利用者の書いた文が通知なしに消えるためである。
function vimStepTo(to, how, ed = viewer.ed) {
    const model = ed.getModel();
    const back = how === 'undo';
    const v = () => model.getAlternativeVersionId();
    for (let n = 0; n < 500 && (back ? v() > to : v() < to); n++) {
        const before = v();
        ed.trigger('vim', how, null);
        if (v() === before) break;
    }
    if (back ? v() < to : v() > to) ed.trigger('vim', back ? 'redo' : 'undo', null);
}

/// `ci{` `di(` で、行をまたぐ括弧の内側を vim の `current_block`（textobject.c）と同じ範囲で切る。
/// monaco-vim は開きが行末の場合に改行から切り始め、括弧を1行につなげるためである。
function innerBlock(cm, head, motionArgs, vim) {
    const open = motionArgs.cianOpen, close = motionArgs.cianClose;
    const re = new RegExp('[\\' + open + '\\' + close + ']');
    const P = (line, ch) => ({ line, ch });
    const text = (l) => cm.getLine(l);
    const off = text(head.line).charAt(head.ch) === open ? 1 : 0;
    const a = cm.scanForBracket(P(head.line, head.ch + off), -1, undefined, { bracketRegex: re });
    const b = cm.scanForBracket(P(head.line, head.ch + off), 1, undefined, { bracketRegex: re });
    if (!a || !b) return null;
    let o = a.pos, c = b.pos;
    if (o.line > c.line || (o.line === c.line && o.ch > c.ch)) [o, c] = [c, o];

    // 1. 始まり
    let s = P(o.line, o.ch + 1);
    if (s.ch >= text(o.line).length && o.line < c.line) s = P(o.line + 1, 0);

    // 2. 終わり（vim の decl と inindent(1)）
    const decl = (p) => p.ch > 0 ? [P(p.line, p.ch - 1), false]
        : p.line === 0 ? [p, true]
        : [P(p.line - 1, Math.max(0, text(p.line - 1).length - 1)), true];
    const inIndent = (p) => {
        const t = text(p.line);
        let n = 0;
        while (n < t.length && (t[n] === ' ' || t[n] === '\t')) n++;
        return n >= p.ch + 1;
    };
    let sol = c.ch === 0;
    let [cur] = decl(c);
    while (inIndent(cur)) {
        sol = true;
        const [q, crossed] = decl(cur);
        cur = q;
        if (crossed) break;
    }
    const before = (x, y) => x.line < y.line || (x.line === y.line && x.ch < y.ch);
    let e;
    if (sol) {
        e = cur.ch + 1 < text(cur.line).length ? P(cur.line, cur.ch + 1)
            : cur.line < cm.lastLine() ? P(cur.line + 1, 0) : P(cur.line, text(cur.line).length);
    } else if (!before(cur, s)) {
        e = P(cur.line, cur.ch + 1);
    } else {
        e = s;
    }

    // 3. 排他の規則
    if (sol && e.ch === 0 && e.line > s.line) {
        const first = text(s.line).search(/\S/);
        if (s.ch <= (first < 0 ? text(s.line).length : first)) {
            motionArgs.linewise = true;
            if (vim.inputState.operatorArgs) vim.inputState.operatorArgs.linewise = true;
            return [P(s.line, 0), P(e.line - 1, 0)];
        }
        e = P(e.line - 1, text(e.line - 1).length);
    }
    return [s, e];
}

/// `cit` / `dat` で、カーソルを含む最も内側のタグの要素を探し、CodeMirror の `{line, ch}` で返す。
/// monaco-vim は探索を CodeMirror の xml-fold に任せており、Monaco の上では長さ0の範囲を返すためである。
function tagObject(cm, head) {
    const model = cm.editor.getModel();
    const text = model.getValue();
    const at = cm.indexFromPos(head);
    const re = /<!--[\s\S]*?-->|<[!?][^>]*>|<(\/?)([A-Za-z][\w:.-]*)((?:\s+[^\s=>\/]+(?:\s*=\s*(?:"[^"]*"|'[^']*'|[^\s>]+))?)*)\s*(\/?)>/g;
    const open = [];
    let best = null;
    for (let m; (m = re.exec(text));) {
        if (!m[2] || m[4]) continue;
        const from = m.index, to = m.index + m[0].length;
        const name = m[2].toLowerCase();
        if (!m[1]) { open.push({ name, from, to }); continue; }
        let i = open.length - 1;
        while (i >= 0 && open[i].name !== name) i--;
        if (i < 0) continue;
        const o = open[i];
        open.length = i;
        if (o.from <= at && at < to && (!best || to - o.from < best.close.to - best.open.from)) {
            best = { open: { from: o.from, to: o.to }, close: { from, to } };
        }
    }
    if (!best) return undefined;
    const pos = (i) => cm.posFromIndex(i);
    return {
        open: { from: pos(best.open.from), to: pos(best.open.to) },
        close: { from: pos(best.close.from), to: pos(best.close.to) },
    };
}

/// バッファ全体をエンジンへ渡し、返った行を Monaco の編集として置き換える（行の変換は cian-core が持つ）。
/// setValue ではなく編集として置き換え、`u` で取り消せるようにする。
async function rewriteBuffer(method, params, said) {
    if (!needViewer()) return null;
    const lines = viewer.ed.getValue().split(/\r?\n/);
    const r = await ask(method, { ...params, lines });
    if (!r) return null;
    const model = viewer.ed.getModel();
    viewer.ed.executeEdits('cian', [{
        range: model.getFullModelRange(),
        text: r.lines.join('\n'),
    }]);
    viewer.ed.pushUndoStop();
    say(said(r, lines));
    return r;
}

/// `:%!cmd` で、指定した範囲の行をシェルのコマンドに通して置き換える（端末版の `filter_through_shell` と同じ）。
/// ファイルの文字コードのまま渡して読み戻し、失敗した場合はバッファを変えず、成功した場合は一手で取り消せる。
async function filterThroughShell(cmd, from, to) {
    if (!needViewer()) return;
    if (from === undefined) {
        // 範囲の無い `:!cmd` は、一覧の側の `:!` と意味が重なるため、エディタでは断って正しい書き方を示す。
        say(tr("give it a range: :%!cmd, :.!cmd, or :'<,'>!cmd",
               "範囲を付けてください: :%!cmd、:.!cmd、:'<,'>!cmd"), true);
        return;
    }
    const model = viewer.ed.getModel();
    const last = model.getLineCount();
    const lo = Math.max(1, Math.min(from, last));
    let hi = Math.max(lo, Math.min(to ?? from, last));
    // 範囲の末尾がファイル末尾の空行なら外す。Monaco は "a\nb\n" を3行として持ち、空行が `sort` の先頭に来るためである。
    if (hi === last && hi > lo && model.getLineContent(hi) === '') hi -= 1;
    const lines = [];
    for (let n = lo; n <= hi; n++) lines.push(model.getLineContent(n));

    const r = await ask('shellfilter', { cmd, lines });
    if (!r) return;
    if (!r.ok) {
        // 失敗した場合はバッファを変えず、コマンドの出力を理由として出す。出力がコマンド名を含まない場合だけ、先頭にコマンド名を足す。
        // 端末版の `filter_failure` と同じ決め方である。
        const why = r.err || `exit ${r.code}`;
        const prog = cmd.split(/\s+/)[0];
        const head = prog && why.includes(prog) ? '' : `${cmd}: `;
        say(tr(`${head}${why}. nothing changed`, `${head}${why}。何も変えていません`), true);
        return;
    }
    viewer.ed.executeEdits('cian', [{
        range: new (window.monaco.Range)(lo, 1, hi, model.getLineMaxColumn(hi)),
        text: r.lines.join('\n'),
    }]);
    viewer.ed.pushUndoStop();
    say(tr(`${cmd}: ${hi - lo + 1} line(s) → ${r.lines.length}`, `${cmd}: ${hi - lo + 1} 行 → ${r.lines.length} 行`));
}

async function textOp(op) {
    await rewriteBuffer('textop', { op },
        (r, lines) => tr(`:${op}   ${lines.length} → ${r.lines.length} lines`, `:${op}   ${lines.length} 行 → ${r.lines.length} 行`));
}

async function setEol(kind) {
    const r = await ask('eol', { kind });
    if (!r) return;
    say(tr(`line endings set to ${r.eol.toUpperCase()} (written on save)`, `改行を ${r.eol.toUpperCase()} にしました（保存時に反映）`));
}

async function cmdSvn(what) {
    // git のリポジトリで `:update`・`:resolve` を実行した場合は、svn 専用であることを伝える。
    // エンジンの返事は「svn の作業コピーではない」だけで、未実装なのか対象外なのかを利用者が区別できないためである。
    if ((what === 'update' || what === 'resolve')
        && repo[state.focus] && repo[state.focus].v && repo[state.focus].v.kind === 'git') {
        say(what === 'update'
            ? tr("update is svn's. the git version is a pull, which merges, and that stays in your own git",
                 'update は svn 専用です。git で同じ操作をする pull は、merge を伴うため cian では使えません')
            : tr("resolve is svn's. git's conflicts are settled in your own git",
                 'resolve は svn 専用です。git の競合は git のコマンドで解決してください'));
        return;
    }
    let message;
    if (what === 'commit') {
        // コミットメッセージの入力欄に、送信先がサーバーであることを書く。`:commit` は git と svn で同じ名前のため、入力欄でしか区別できない。
        message = await askFor(tr('Commit message. committing sends it to the server', 'コミットメッセージ。コミットするとサーバに届きます'), '');
        if (message === null || !message.trim()) return;
    }
    const r = await ask('svn', { pane: state.focus, what, message });
    if (!r) return;
    state[state.focus] = r.pane;
    draw(state.focus);
    say(r.said);
}

async function cmdNoBom() {
    const pane = state[state.focus];
    const rows = pane.entries.filter((x) => x.marked);
    const what = rows.length ? rows : [pane.entries[pane.cursor]].filter((x) => x && !x.parent);
    if (!needTargets(what)) return;
    if (!await confirm(tr(`Strip UTF-8 BOMs from ${what.length}`, `${what.length} 件から UTF-8 BOM を除去します`),
        what.map((x) => x.name).join('\n'))) { say(tr('stopped', 'やめました')); return; }
    const r = await ask('nobom', { pane: state.focus });
    if (!r) return;
    state[state.focus] = r.pane;
    draw(state.focus);
    const parts = [tr(`${r.stripped} stripped`, `BOM除去 ${r.stripped} 件`)];
    if (r.none) parts.push(tr(`${r.none} had none`, `もともと無し ${r.none} 件`));
    if (r.utf16) parts.push(tr(`${r.utf16} UTF-16 left alone`, `UTF-16 はそのまま ${r.utf16} 件`));
    if (r.failed) parts.push(tr(`${r.failed} failed`, `失敗 ${r.failed} 件`));
    say(parts.join('   '), r.failed > 0);
}

async function cmdEach(line) {
    if (!term.on) await openShell();
    const r = await ask('each', { pane: state.focus, line });
    if (!r) return;
    say(tr(`ran on ${r.ran}`, `${r.ran} 件に実行しました`));
}
