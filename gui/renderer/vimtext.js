'use strict';
// エディタの vim の取り消しとテキストオブジェクトと、行の変換のコマンドを持つ。

/// A line operation on whatever the editor is holding.
///
/// The lines go down to cian-core and come back changed. `:han` and `:zen`
/// alone are a table of Japanese width mappings, and nobody should own two
/// copies of that.
/// Hand the whole buffer to the engine and take back what it returns.
///
/// The line work — sort, uniq, the substitutions — belongs on the engine's
/// side, where cian-core already holds it and the terminal build already
/// calls it. What is left here is the same six lines every time, and putting
/// the answer back **through the editor's own edit stack rather than
/// setValue** is the part that matters: it has to be undoable with the key
/// that undoes everything else in here.
/// vim の取り消しの単位である。**挿入に入る打鍵から、抜ける Esc までが1手である。**
///
/// vim では `ciwfoo<Esc>` の後の `u` は1回で元の単語に戻る。`.` で繰り返せる
/// 単位と同じで、「消す」と「打つ」は1つの変更だ。monaco-vim はここを2つに
/// 割っていた（`cit` を直したときに一周で気づいた）。
///
/// **区切りを消すのではなく、取り消し方を合わせる。** 割れている理由は2つ
/// あって、monaco-vim の adapter が `replaceRange` のたびに区切りを打つことと、
/// **Monaco 自身が「ふつうの編集」の後に打鍵が来ると区切る**ことだ。前者を
/// 外しても後者が残る。だから Monaco の手はそのままにして、挿入の前後の版
/// （`getAlternativeVersionId`、取り消すと前の値に戻る番号）を履歴に記録し、
/// その直後の `u` は前の版まで一度に戻す。`Ctrl+R` はその逆。
///
/// 履歴はモデルごと。**ふつうの編集が入ったら「やり直し」の側は捨てる**。
/// Monaco の redo の山が消えるのと同じ規則で、捨てないと、戻った先で
/// Ctrl+R が関係の無い手を何手も進める。
let innerBlockMapped = false;

/// vim のキーがいま向かっているエディタを返す。並べた画面では**焦点のある側**
/// （無ければ右＝書き換える側）を返し、それ以外はふつうのエディタを返す。
/// monaco-vim の「複数カーソルの編集は、カーソルの数だけ変更が届く」という
/// 前提を外す。
///
/// **Monaco は6カーソルの挿入を1つの変更として届ける。** monaco-vim は最初の
/// 1つを記録したら残りを読み飛ばす仕掛け（`ignoreCount`）を持っていて、届く数が
/// 足りないので**引かれないまま残る**。残った数だけ、その後の打鍵が記録から
/// 消える。矩形で6行に足した後にマクロを録ると、` // NOT NULL` が
/// `OT NULL` になった。同じ挿入の中でも
/// 起きて、矩形で `XY` と入れた後の `.` は `X` しか繰り返さなかった。
///
/// 前提が成り立たない以上、数える仕掛けごと止めるのが正しい。常に 0 を返し、
/// 書き込みは捨てる。読み飛ばしはもともと Monaco では要らない（1つしか来ない）。
function neutraliseIgnoreCount() {
    // eslint-disable-next-line no-undef
    const gs = MonacoVim.VimMode.Vim.getVimGlobalState_();
    const log = gs && gs.macroModeState && gs.macroModeState.lastInsertModeChanges;
    if (!log || log.cianCounted) return;
    Object.defineProperty(log, 'cianCounted', { value: true });
    Object.defineProperty(log, 'ignoreCount', { get: () => 0, set: () => {}, configurable: true });
}

function vimEditor() {
    if (pair.on && pair.ed) {
        const l = pair.ed.getOriginalEditor(), r = pair.ed.getModifiedEditor();
        return l.hasTextFocus() ? l : r;
    }
    return viewer.ed;
}

/// そのエディタに付いている vim。並べた画面は左右に1つずつ持つ。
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
const vimUndo = new WeakMap();
let vimPre = null;       // 挿入に入る打鍵の直前の版
let vimFrom = null;      // いま続いている挿入が始まった版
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
    // 挿入に入るたびに見る。`resetVimGlobalState_` で枠が作り直されたときも、
    // 次の挿入で掛け直る（`neutraliseIgnoreCount` の註）。
    if (inserting) neutraliseIgnoreCount();
    if (inserting && !vimInsert) {
        vimFrom = vimPre ?? now;
    } else if (!inserting && vimInsert && vimFrom !== null) {
        if (now !== vimFrom) vimUndoBook(model).undo.set(now, vimFrom);
        vimFrom = null;
    }
    // **挿入を抜けたら手を区切る。** vim ではそこで1つの変更が終わる。区切らない
    // と、次の変更の「消す」がこの挿入の「打つ」と同じ手に混ざり、`u` を重ねても
    // 「この挿入の後」の版を一度も通らない。止まる場所を見失って、仕込みより
 // 前まで戻った（一周の⑦）。
    if (!inserting && vimInsert) ed.pushUndoStop();
    vimInsert = inserting;
}

/// 履歴に記録されている手なら、`to` の版になるまで Monaco の手を重ねて戻す／進める。
/// 版が動かなくなったら止まる。山が尽きたのに回り続けないようにするためである。
///
/// **行き過ぎない。** 版の番号は新しい状態ほど大きく、取り消すと小さくなる。
/// だから取り消しは「目標以下になったら止まる」で、下回っていたら1手だけ
/// やり直す（やり直しはその逆）。手が混ざって目標ちょうどに止まれないとき、
/// **戻り足りないほうが、戻りすぎるより安全だ。** 戻りすぎは人の書いたものを
/// 通知なしに消す。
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

/// `ci{` `di(`：行をまたぐ括弧の内側を、本物の vim と同じ形に切る。
///
/// **monaco-vim は括弧を1行につないでいた。** `joined() {` / `return …;` / `}`
/// の中で `ci{` を打つと `joined() {X}` になる。本物の vim（9.1 で確かめた）は
/// `{` と `}` を元の行に残し、間の1行に打つ。
/// monaco-vim の内側は「開きの直後から閉じの手前まで」で、開きが行末にあると
/// 行末の改行から始まる。それが括弧をつなげていた。
///
/// 手順は vim の `current_block`（textobject.c）そのまま:
///
///   1. 始まりは開きの直後。開きが行末なら**次の行の頭**
///   2. 終わりは閉じから1字戻り、字下げの中にいる間は戻り続ける。閉じが行頭か、
///      前が字下げだけなら「行頭の閉じ」（`sol`）で、終わりは次の字（＝行頭）
///   3. `sol` のときは排他の規則（`:help exclusive`）。始まりが行の最初の
///      非空白以前なら**行単位**、そうでなければ前の行の終わりまで
///
/// `{ a;` のように開きの後ろに字がある形、`b; }` のように閉じの前に字がある
/// 形も、この手順で本物の vim の答えと一致する。括弧の種類は問わない（vim でも
/// 同じ関数だ）。端末版は最初からこの答えを出している。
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

/// `cit` / `dat` の「タグ」を見つける。monaco-vim の `t` の対象の中身。
///
/// **monaco-vim は `t` を持っているのに、動かなかった。** 探すのを CodeMirror の
/// xml-fold（`findMatchingTag` / `findEnclosingTag`）に任せていて、Monaco の上
/// にはそれが無い。無いと長さ0の範囲が返り、`cit` は「カーソルの位置で挿入に
/// 入る」だけになる。**中身が消えず、打った字がそこに入る。**
/// 動画を撮っていて見つかった。`ci{` や `ci"` は別の経路で
/// 探しているので動いていて、仕組みが無いのではなく、ここだけ空だった。
///
/// 探し方は vim と同じである。**探すのはカーソルを含む、いちばん内側の要素である。** 開きタグの
/// 上でも閉じタグの上でも、その要素になる。閉じない要素（`<br>` `<img>`）は、
/// 閉じタグが来たときに対の開きまで降りて読み捨てる。`<br/>`・註・宣言は
/// 中身を持たないので数えない。
///
/// 返すのは CodeMirror の位置（0 始まりの `{line, ch}`）。monaco-vim がそのまま
/// 使う形である。`cm` は monaco-vim の adapter で、位置の換算はそちらに任せる。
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

/// `:%!cmd` — vi の filter。**エディタの中だけ**、シェルは下の段と同じものである。
///
/// 端末版（viewer.rs `filter_through_shell`）と同じ約束を守る:
/// ファイルの文字コードのまま渡して同じもので読み戻す（UTF-16 だけ UTF-8）、
/// **失敗したらバッファを変えない**、そして一手で取り消せる。
///
/// 範囲は3つである。`%` はファイル全体、`.` はカーソル行、`'<,'>` は選択範囲である。
/// monaco-vim が範囲を解釈して `line1`/`line2` を渡してくるので、ここでは
/// 「どこからどこまで」を数字で受け取る。
async function filterThroughShell(cmd, from, to) {
    if (!needViewer()) return;
    if (from === undefined) {
        // 範囲の無い `:!cmd` は vi では「走らせて見せる」で、filter ではない。
        // cian の一覧側の `:!` が既にその意味なので、ここでは断って綴りを言う。
        say(tr("give it a range: :%!cmd, :.!cmd, or :'<,'>!cmd",
               "範囲を付けてください: :%!cmd、:.!cmd、:'<,'>!cmd"), true);
        return;
    }
    const model = viewer.ed.getModel();
    const last = model.getLineCount();
    const lo = Math.max(1, Math.min(from, last));
    let hi = Math.max(lo, Math.min(to ?? from, last));
    // **ファイル末尾の改行は「行」ではない。** Monaco は "a\nb\n" を3行
    // （a, b, ""）として持つので、`%` の範囲をそのまま送ると空行が1つ混ざり、
    // `sort` がそれを先頭に持ってくる。vim が
    // `%` を「3行」ではなく「2行」と読むのと同じ理由で、末尾の空行は外す。
    if (hi === last && hi > lo && model.getLineContent(hi) === '') hi -= 1;
    const lines = [];
    for (let n = lo; n <= hi; n++) lines.push(model.getLineContent(n));

    const r = await ask('shellfilter', { cmd, lines });
    if (!r) return;
    if (!r.ok) {
        // バッファはそのままである。理由はコマンド自身の言葉で。
        //
        // **頭にコマンドを足すのは、相手が名乗っていないときだけである。** シェルの
        // `command not found: xyz` に `xyz:` を被せると、同じ名前が1行に二度
        // 出る。逆に終了コードしか返さない相手（`grep` が1を返して何も報告しないなど）
        // では、何が失敗したのかがこの行にしか無いので足す。端末版も同じ
        // 決め方をしている（端末版は viewer.rs の `filter_failure`）。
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
    // **git の中では、無いのではなく入れていない。** エンジンは「svn の作業
    // コピーではない」としか言えず、それだと忘れられているのか断られて
    // いるのかが分からない。端末版はここで理由を言う（gitui.rs `svn_update`）
    // ので、ウィンドウ版も同じことを言う。`:update` と `:resolve` は svn 専用だと
    // 決めたのであって、作り忘れではない。
    if ((what === 'update' || what === 'resolve')
        && repo[state.focus] && repo[state.focus].v && repo[state.focus].v.kind === 'git') {
        say(what === 'update'
            ? tr("update is svn's. the git version is a pull, which merges, and that stays in your own git",
                 'update は svn のものです。git の同じ手は pull で、merge を伴うので cian には入れていません')
            : tr("resolve is svn's. git's conflicts are settled in your own git",
                 'resolve は svn のものです。git の競合は自分の git で解決してください'));
        return;
    }
    let message;
    if (what === 'commit') {
        // 届く先を欄に書く。`:commit` は git と svn で同じ語になったので、
        // 「これは手元では終わらない」と言えるのはここしかない。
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
