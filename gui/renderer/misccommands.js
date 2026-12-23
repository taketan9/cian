'use strict';
// 空き容量・最近のファイル・版・状態・下書きなどのコマンドを定義する。

async function cmdDf() {
    const r = await ask('df', { pane: state.focus });
    if (!r) return;
    const pct = r.total ? Math.round((r.used / r.total) * 100) : 0;
    show(tr('Disk space', 'ディスクの空き'), r.where, [
        { n: human(r.total), label: tr('Total', '全体') },
        { n: human(r.used), label: tr('Used', '使用中'), sub: `${pct}%` },
        { n: human(r.available), label: tr('Free', '空き') },
    ], { foot: tr('Esc close', 'Esc 閉じる') });
}

/// `:head`・`:tail` で、ファイルを開かずに先頭か末尾の行を表示する。ログの確認では、末尾で現在の状況を、先頭で開始の時刻を読むためである。
async function cmdPeek(args, tail) {
    const n = Number(((args || '').match(/-n\s*(\d+)/) || [, 10])[1]) || 10;
    const r = await ask('peek', { pane: state.focus, n, tail });
    if (!r) return;
    show(`${tail ? 'tail' : 'head'} -n ${n}  ${r.name}`, tr(`${r.rows.length} lines`, `${r.rows.length} 行`),
        r.rows.map((t, i2) => ({ n: String(tail ? '' : i2 + 1), label: t })),
        { foot: tr('Esc close', 'Esc 閉じる') });
}

/// `:recent` で、起動中に開いたファイルを新しい順に表示する。
const recentFiles = [];

function noteRecent(path, name) {
    const at = recentFiles.findIndex((x) => x.path === path);
    if (at >= 0) recentFiles.splice(at, 1);
    recentFiles.unshift({ path, name });
    if (recentFiles.length > 40) recentFiles.pop();
}

async function cmdRecent() {
    if (!recentFiles.length) { say(tr('nothing has been opened yet', 'まだ何も開いていません')); return; }
    show(tr('Recently opened', '最近開いたファイル'), tr(`${recentFiles.length} files`, `${recentFiles.length} 件`),
        recentFiles.map((x) => ({ label: x.name, sub: x.path, path: x.path })),
        {
            foot: tr('Enter go there   Esc close', 'Enter 移動   Esc 閉じる'),
            pick: (row) => { closeReport(); revealPath(row.path, false); },
        });
}

async function cmdVersion() {
    const w = await ask('where', {}) || {};
    // エンジンをビルドした日時と元のコミットを表示する。版の番号だけでは、ダウンロードした資材を動かしているかを判断できないためである。
    // 日時は、読む人の時計と同じ現地時刻で表示する。
    const built = w.built_at
        ? new Date(w.built_at * 1000).toLocaleString('ja-JP',
            { year: 'numeric', month: '2-digit', day: '2-digit', hour: '2-digit', minute: '2-digit' })
        : tr('(unknown)', '(不明)');
    show('cian', tr(`${w.version || '1.1.10'}. a window on cian-core`, `${w.version || '1.1.10'}。cian-core を使うウィンドウ版`), [
        { label: tr('Built', 'ビルド日時'), sub: built + (w.commit ? `   ${w.commit}` : '') },
        { label: tr('Typeface', '書体'), sub: `${resolvedFace()}   ${FONT.at}px` },
        { label: tr('Config', '設定'), sub: w.config || tr('(none)', '(なし)') },
        { label: tr('Written to', '書き込み先'), sub: w.writes || tr('(none)', '(なし)') },
        { label: tr('Engine', 'エンジン'), sub: 'cian-server（JSON lines / stdio）' },
    ], { foot: tr('Esc close', 'Esc 閉じる') });
}

async function cmdWc() {
    const r = await ask('wc', { pane: state.focus });
    if (!r) return;
    if (!r.rows.length) { say(tr('nothing to count', '数えられるファイルがありません')); return; }
    const sum = r.rows.reduce((a, x) => ({
        lines: a.lines + x.lines, words: a.words + x.words, bytes: a.bytes + x.bytes,
    }), { lines: 0, words: 0, bytes: 0 });
    show(tr('Lines, words, bytes', '行・単語・バイト'),
        tr(`${r.rows.length} files   ${sum.lines.toLocaleString()} lines   `, `${r.rows.length} ファイル   ${sum.lines.toLocaleString()} 行   `)
        + tr(`${sum.words.toLocaleString()} words   ${human(sum.bytes)}`, `${sum.words.toLocaleString()} 語   ${human(sum.bytes)}`),
        r.rows.map((x) => ({
            n: x.lines.toLocaleString(),
            label: x.name,
            sub: tr(`${x.words.toLocaleString()} words   ${human(x.bytes)}`, `${x.words.toLocaleString()} 語   ${human(x.bytes)}`),
        })),
        { foot: tr('Esc close', 'Esc 閉じる') });
}

/// `:log` で、実行中の版の情報・読んでいる設定ファイル・診断ログの書き込み先を表示する。`:log on`・`:log off` で診断ログを開始・停止する。
/// コピーが実行ファイルの隣にある場合は、ホームの設定ファイルより優先される。誤ったファイルを編集する原因を確かめるために使う。
async function cmdState(arg = '') {
    // エンジンの要求は `log` ではなく `diag` を使う。エンジンの `log` はコミットの履歴を返すためである。
    const r = await ask('diag', { action: arg.trim() });
    if (!r) return;
    // 開始・停止の操作をした場合だけ、結果を状態行に表示する。操作が無い場合は、一覧が全部を表示するためである。
    if (r.message) say(r.message);
    const built = r.built_at
        ? new Date(r.built_at * 1000).toLocaleString('ja-JP',
            { year: 'numeric', month: '2-digit', day: '2-digit', hour: '2-digit', minute: '2-digit' })
        : tr('(unknown)', '(不明)');
    const rows = [
        { label: tr('Version', '版'), sub: `${r.version || '?'}   ${r.commit || ''}` },
        // 保存先の行は2行目に置く。利用者が送る行であり、長い一覧は末尾まで読まれないためである。
        {
            label: tr('Saved to', '保存先'),
            sub: r.saved || tr('(could not be written)', '（書き出せませんでした）'),
        },
        { label: tr('Built', 'ビルド日時'), sub: built },
        // 前端の版は `process.versions` ではなく user agent から取る。画面のページは Node を持たないためである（gui/preload.js）。
        // 表示の不具合の原因を調べる際は、Chromium の版が要る。
        { label: tr('Front end', 'フロントエンド'), sub: (navigator.userAgent.match(/Electron\/[\d.]+|Chrome\/[\d.]+/g) || []).join('  ') || navigator.userAgent },
        { label: tr('Typeface', '書体'), sub: `${resolvedFace()}   ${FONT.at}px` },
        // 遅かった要求を表示する。エンジンは要求を1件ずつ処理するため、時間のかかった要求が、画面が反応しなかった原因を示す。
        // 診断ログを事前に開始していなくても、遅かった要求を読める。
        {
            label: tr('Slow requests', '遅かった要求'),
            sub: (r.slow && r.slow.length)
                ? r.slow.map((x) => `${x.method} ${x.ms}ms`).join('   ')
                : tr('none over 1s', '1秒を超えたものはありません'),
        },
        {
            label: tr('Diagnostics', '診断ログ'),
            // 指定した書き込み先ではなく、実際の書き込み先を表示する。書き込めないパスの場合は、一時ディレクトリに書くためである。
            sub: r.log || tr(`off. :log on writes to ${r.default_log}`, `オフです。:log on で ${r.default_log} に書きます`),
        },
        {
            label: tr('Portable', 'ポータブル'),
            sub: r.portable
                ? tr('YES. files next to the .exe win over the user config', 'はい。exe の隣のファイルがユーザ設定より優先されます')
                : tr('no', 'いいえ'),
        },
    ];
    for (const f of r.files || []) {
        rows.push({
            label: f.name,
            // 文は `tr()` の中で組み立てる。`tr()` の外で文字を足すと、`i18n.py` が日本語だけの断片が混ざっていると判定するためである。
            sub: f.path
                ? tr(`${f.path}${f.present ? '' : '   (not present)'}`,
                     `${f.path}${f.present ? '' : '   (ありません)'}`)
                : tr('(unresolved)', '(解決できません)'),
        });
    }
    rows.push({ label: tr('Written to', '書き込み先'), sub: r.config_dir || tr('(none)', '(なし)') });
    if (r.home && r.userprofile && r.home !== r.userprofile) {
        rows.push({
            label: 'HOME / USERPROFILE',
            sub: tr(`${r.home} / ${r.userprofile}. cian follows HOME`, `${r.home} / ${r.userprofile}。cian は HOME を使います`),
        });
    }
    // 2列目を省略せずに折り返す（`wrap`）。省略すると、パスの末尾の「(ありません)」が隠れ、ファイルの有無が読めないためである。
    show('cian', tr('what this build is, and where it reads from', 'この版と、読んでいる場所'), rows, {
        wrap: true,
        foot: tr('Esc close   (:log on / :log off for diagnostics)', 'Esc 閉じる   （:log on / :log off で診断ログ）'),
    });
}

async function cmdWhere() {
    const r = await ask('where', {});
    if (!r) return;
    show(tr('Where the config lives', '設定の場所'), tr('written to: ', '書き込み先: ') + (r.writes || tr('(unknown)', '(不明)')), [
        { label: 'init.lua', sub: r.config || tr('(none)', '(なし)') },
        { label: 'state.toml', sub: r.state || tr('(none)', '(なし)') },
        { label: 'shortcuts.lua', sub: r.shortcuts || tr('(none)', '(なし)') },
        { label: 'macro.lua', sub: r.macros || tr('(none)', '(なし)') },
    ], { foot: tr('Esc close', 'Esc 閉じる') });
}

async function cmdMarkGlob(glob, on) {
    const r = await ask('markglob', { pane: state.focus, glob, on });
    if (!r) return;
    state[state.focus] = r;
    draw(state.focus);
    say(tr(`${glob}: ${r.matched} ${on ? 'marked' : 'unmarked'}`, `${glob}: ${r.matched} 件を${on ? 'マーク' : '解除'}`));
}

/// `:copyto`・`:moveto` で、反対ペイン以外の場所へコピーか移動をする。
async function cmdTo(what, dest) {
    const r = await ask(what, { pane: state.focus, dest });
    if (!r) return;
    beginOp(r, r.kind, r.kind === 'move' ? tr('move', '移動') : tr('copy', 'コピー'));
    if (!r.queued) say(tr(`${r.count} → ${r.dest}`, `${r.count} 件を ${r.dest} へ`));
}

/// `:vi`・`:vim`・`:nvim` で、ファイルをエディタで開き、シェルの新しいタブに表示する（端末版と同じ）。
/// タブを閉じると、ファイルの一覧に戻る。
async function cmdEditorTab(_arg, invokedAs) {
    const pane = state[state.focus];
    const row = pane.entries[pane.cursor];
    if (!row || row.parent || row.is_dir) { say(tr('choose a file first', 'ファイルを選んでください'), true); return; }
    const want = invokedAs && invokedAs !== 'vi' ? invokedAs : 'vi';
    // エディタは、PATH に無くても cian の隣に置いてあれば使う。vim を入れられない Windows でも、エディタを開けるようにするためである。
    // 起動するコマンドと引数の括りは、エンジン（`cian_core::editor`、端末版と共通）が返す。
    const w = await ask('whichedit', { name: want });
    if (!w || !w.cmd) {
        say(want === 'nvim'
            ? tr(`${want} is not on PATH`, `${want} が PATH にありません`)
            : tr('vim is not on PATH. put one in a vim folder next to cian, or install it',
                 'vim が PATH にありません。cian の隣の vim フォルダに置くか、インストールしてください'),
            true);
        return;
    }
    const editor = w.cmd;
    if (!term.on) await openShell();
    const t = await ask('shelltab', { pane: state.focus, ...shellSize() });
    if (!t) return;
    takeShell(t);
    setShellFocus(true);
    await ask('run', { pane: state.focus, line: `${editor} %f` });
    say(tr(`opened in ${want} (F10 closes the tab)`, `${want} で開きました（F10 でタブごと閉じる）`));
}

async function cmdEditStyle(arg, invokedAs) {
    const want = (arg || (invokedAs === 'notepad' ? 'notepad' : '')).trim();
    const at = STYLES.findIndex(([v]) => v === want);
    if (at < 0) { say(tr(':editstyle vim, or :editstyle notepad', ':editstyle vim か :editstyle notepad'), true); return; }
    setStyle(at);
    say(tr(`editor: ${styleName(at)}`, `エディタ: ${styleName(at)}`));
}

/// `:scratch` で、空の下書きを開く。`:w`（または Ctrl+S）で名前を尋ね、現在のディレクトリにファイルとして保存する。
/// 保存せずに閉じても、何も残らない。
async function cmdScratch() {
    let monaco;
    try {
        monaco = await loadMonaco();
    } catch (e) { say(e.message, true); return; }
    if (viewer.on) await closeView(false);
    // 下書きは、一覧があった場所に表示する。端末版で空のファイルを開いた場合と同じ扱いである（viewer.rs）。
    setViewerOn(true, dockForOpen());
    scratch.on = true;
    viewer.name = tr('Scratch', '下書き');
    el.view.hidden = false;
    el.vBody.hidden = false;
    el.vPic.hidden = true;
    makeEditor(monaco, '', 'plaintext');
    viewer.base = viewer.ed.getModel().getAlternativeVersionId();
    viewer.dirty = false;
    setStyle(style);
    el.vName.textContent = tr('Scratch', '下書き');
    el.vAbout.textContent = tr('it exists nowhere until it is saved', 'まだファイルとして保存していません');
    el.vFoot.textContent = tr('Ctrl+S saves it under a name   ·   Esc ×3 throws it away', 'Ctrl+S 名前を付けて保存   ·   Esc ×3 破棄');
    viewer.ed.focus();
}

const scratch = { on: false };

async function saveScratch() {
    const name = await askFor(tr('a name to save it as', '保存する名前'), 'scratch.txt');
    if (name === null || !name) return false;
    const r = await ask('writefile', {
        pane: state.focus, name,
        text: viewer.ed.getValue() + '\n',
    });
    if (!r) return false;
    scratch.on = false;
    viewer.dirty = false;
    await reread();
    say(tr(`saved to ${r.wrote}`, `${r.wrote} に保存しました`));
    await closeView(false);
    return true;
}

async function cmdLimit(spec) {
    const r = await ask('limit', { spec });
    if (!r) return;
    say(r.bps ? tr(`transfer cap: ${human(r.bps)}/s`, `転送の上限: ${human(r.bps)}/s`) : tr('transfer cap: none', '転送の上限: なし'));
}

/// `:commit` で、ステージ済みの変更を、利用者が書いたメッセージでコミットする。git と svn のどちらかは、ディレクトリから判定する。
/// svn のコミットは成功した時点でサーバーに届くため、確認の画面で git との違いを表示する。`:aicommit` は AI が下書きしたメッセージを使う。
async function cmdCommit() {
    const kind = repo[state.focus] && repo[state.focus].v && repo[state.focus].v.kind;
    if (kind === 'svn') { await cmdSvn('commit'); return; }
    if (kind !== 'git') {
        say(tr('not a version-controlled directory', 'バージョン管理下のディレクトリではありません'));
        return;
    }
    const message = await askFor(tr('Commit message. it stays in the repository here', 'コミットメッセージ。手元のリポジトリに記録します'), '');
    if (message === null || !message.trim()) return;
    const done = await ask('commit', { pane: state.focus, message });
    if (!done) return;
    state[state.focus] = done.pane;
    draw(state.focus);
    say(tr('committed', 'コミットしました'));
}

/// `:ai` で、AI への質問をすべて受け付ける。引数が `commit`・`error`・`diff`・`log` の場合は、画面にあるものを AI に渡す。
/// ほかの引数は、会話への質問として送る。
async function cmdAi(arg = '') {
    const a = arg.trim();
    if (a === 'commit') return cmdAiCommit();
    if (a === 'error') return cmdAiError();
    if (a === 'diff') return cmdAiDiff();
    if (a === 'log') return cmdAiLog();
    return cmdAiAsk(arg);
}

async function cmdAiCommit() {
    const r = await ask('aicommit', { pane: state.focus });
    if (!r) return;
    say(tr('drafting a commit message…', 'コミットメッセージを作っています…'));
    aiWaiting = (answer) => showCommitDraft(answer.trim());
}

/// AI が下書きしたコミットメッセージを表示する。Enter でコミットし、`e` でメッセージを編集する（端末版の `CommitMessage` と同じ）。
/// 受け入れるか破棄するかだけでは、利用者が全文を入力し直すことになるためである。
function showCommitDraft(msg) {
    const commit = async (text) => {
        closeReport();
        if (!await confirm(tr('Commit with this message', 'この文でコミットします'), text)) {
            say(tr('stopped', 'やめました'));
            return;
        }
        const done = await ask('commit', { pane: state.focus, message: text });
        if (!done) return;
        state[state.focus] = done.pane;
        draw(state.focus);
        say(tr('committed', 'コミットしました'));
    };
    show(tr('Commit message (a draft)', 'コミットメッセージ（案）'),
        tr('Enter commits it as it stands   e edits it   Esc cancels', 'Enter でこのままコミット   e で編集   Esc 取消'),
        msg.split('\n').map((t) => ({ label: t })), {
            foot: tr('Enter commit   e edit   Esc cancel', 'Enter コミット   e 編集   Esc 取消'),
            act: {
                e: async () => {
                    closeReport();
                    // 編集の欄には1行目だけを表示し、残りの行は保持する。コミットの件名が最も読まれる行のためである。
                    const first = msg.split('\n')[0];
                    const rest = msg.split('\n').slice(1).join('\n');
                    const edited = await askFor(tr('the commit message', 'コミットメッセージ'), first);
                    if (edited === null) { say(tr('stopped', 'やめました')); return; }
                    showCommitDraft(rest.trim() ? `${edited}\n${rest}` : edited);
                },
            },
            pick: () => commit(msg),
        });
}

/// 一括の名前の変更（`:renamepattern`）の確認は、archive.js の cmdRenamePattern が表示する。
