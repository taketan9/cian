'use strict';
// 空き容量・最近のファイル・版・状態・スクラッチなどのコマンドを持つ。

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

/// `:head` / `:tail` — the ends of the file, without opening it. What a
/// log asks for first: the tail says what is happening, the head says when
/// it started.
async function cmdPeek(args, tail) {
    const n = Number(((args || '').match(/-n\s*(\d+)/) || [, 10])[1]) || 10;
    const r = await ask('peek', { pane: state.focus, n, tail });
    if (!r) return;
    show(`${tail ? 'tail' : 'head'} -n ${n}  ${r.name}`, tr(`${r.rows.length} lines`, `${r.rows.length} 行`),
        r.rows.map((t, i2) => ({ n: String(tail ? '' : i2 + 1), label: t })),
        { foot: tr('Esc close', 'Esc 閉じる') });
}

/// `:recent` — the files this session has opened, newest first.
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
            foot: tr('Enter go there   Esc close', 'Enter そこへ   Esc 閉じる'),
            pick: (row) => { closeReport(); revealPath(row.path, false); },
        });
}

async function cmdVersion() {
    const w = await ask('where', {}) || {};
    // When this engine was built, and from what. The version number is the
    // same on every build this year by design, so on its own it cannot answer
    // the only question anybody opens this to ask: am I running the thing I
    // just downloaded? Local time, because that is the clock beside the person
    // reading it.
    const built = w.built_at
        ? new Date(w.built_at * 1000).toLocaleString('ja-JP',
            { year: 'numeric', month: '2-digit', day: '2-digit', hour: '2-digit', minute: '2-digit' })
        : tr('(unknown)', '(不明)');
    show('cian', tr(`${w.version || '1.1.10'}. a window on cian-core`, `${w.version || '1.1.10'}. cian-core の上のウィンドウ版`), [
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

/// `:where` — which of the config files cian actually found.
///
/// The question exists because a copy beside the executable wins over the one
/// in the home directory, and that is not where anybody looks first. Editing
/// the wrong file and wondering why nothing changed is the failure this
/// answers.
/// `:log` — the one thing to type when something is wrong.
///
/// 「ログをとってくれ」 is the sentence, so this is the verb.
/// It answers what `:version`, `:where` and `:ime` answered separately, and
/// it is the only way to start a diagnostic log without restarting.
///
///   :log          this build, the config it reads, where the log goes
///   :log on       start writing diagnostics (`:log <path>` to choose where)
///   :log off      stop
async function cmdState(arg = '') {
    // `diag`, not `log`: the engine's `log` op is the commit log.
    const r = await ask('diag', { action: arg.trim() });
    if (!r) return;
    // An action says what it did on the status line; without one there is
    // nothing to say that the sheet does not show.
    if (r.message) say(r.message);
    const built = r.built_at
        ? new Date(r.built_at * 1000).toLocaleString('ja-JP',
            { year: 'numeric', month: '2-digit', day: '2-digit', hour: '2-digit', minute: '2-digit' })
        : tr('(unknown)', '(不明)');
    const rows = [
        { label: tr('Version', '版'), sub: `${r.version || '?'}   ${r.commit || ''}` },
        // Second, not last: this is the line someone is told to send, and a
        // sheet this long is scrolled past rather than read to the end.
        {
            label: tr('Saved to', '保存しました'),
            sub: r.saved || tr('(could not be written)', '（書き出せませんでした）'),
        },
        { label: tr('Built', 'ビルド日時'), sub: built },
        // The user agent rather than `process.versions`: the page does not
        // hold Node, deliberately (see gui/preload.js), and the Chromium
        // build is the half of the answer that explains a rendering fault.
        { label: tr('Front end', '前面'), sub: (navigator.userAgent.match(/Electron\/[\d.]+|Chrome\/[\d.]+/g) || []).join('  ') || navigator.userAgent },
        { label: tr('Typeface', '書体'), sub: `${resolvedFace()}   ${FONT.at}px` },
        // **固まったという報告に、何が遅かったかを添えられるようにする。**
        // エンジンは要求を1本ずつ処理するので、固まっている間に走っている
        // 1件が診断結果である。診断ログを事前に入れていなくても読める。
        {
            label: tr('Slow requests', '遅かった要求'),
            sub: (r.slow && r.slow.length)
                ? r.slow.map((x) => `${x.method} ${x.ms}ms`).join('   ')
                : tr('none over 1s', '1秒を超えたものはありません'),
        },
        {
            label: tr('Diagnostics', '診断ログ'),
            // Where it is *going*, not where it was asked to go: an
            // unwritable path falls back to the temp directory rather than to
            // silence, and that difference is the reason to look here.
            sub: r.log || tr(`off. :log on writes to ${r.default_log}`, `オフです。:log on で ${r.default_log} に書きます`),
        },
        {
            label: tr('Portable', 'ポータブル'),
            sub: r.portable
                ? tr('YES. files next to the .exe win over the user config', 'はい。exe の隣のファイルがユーザ設定に優先します')
                : tr('no', 'いいえ'),
        },
    ];
    for (const f of r.files || []) {
        rows.push({
            label: f.name,
            // 文の組み立てを `tr()` の中で終わらせる。外で足すと、`i18n.py` が
            // 「日本語だけの断片が地の文に混ざっている」と読む。実際そう
            // 見えるのは正しくて、訳す単位は行のほうだ。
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
            sub: tr(`${r.home} / ${r.userprofile}. cian follows HOME`, `${r.home} / ${r.userprofile}。cian は HOME を見ます`),
        });
    }
    // **`wrap`, or the paths are cut.** Every row here is an absolute path,
    // and the sheet's second column ellipsises by default — which hid the
    // half of `…/config/keymap.lua (ありません)` that says whether the file is
    // there at all. What is being read is the whole question this screen is
    // open to answer.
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

/// `:copyto` / `:moveto` — somewhere that is not the other pane.
async function cmdTo(what, dest) {
    const r = await ask(what, { pane: state.focus, dest });
    if (!r) return;
    beginOp(r, r.kind, r.kind === 'move' ? tr('move', '移動') : tr('copy', 'コピー'));
    if (!r.queued) say(tr(`${r.count} → ${r.dest}`, `${r.count} 件を ${r.dest} へ`));
}

/// `:vi` / `:vim` / `:nvim` — the file, in that editor, in a new shell tab.
/// The tab is the terminal build's arrangement: the editor gets a real
/// terminal, and closing it brings you back to the files rather than to a
/// desktop window somewhere.
async function cmdEditorTab(_arg, invokedAs) {
    const pane = state[state.focus];
    const row = pane.entries[pane.cursor];
    if (!row || row.parent || row.is_dir) { say(tr('choose a file first', 'ファイルを選んでください'), true); return; }
    const want = invokedAs && invokedAs !== 'vi' ? invokedAs : 'vi';
    // **PATH に無くても、隣に置いてあれば使う。** 会社の Windows には vim が
    // 入っておらず入れることもできない。ここまでは `vim %f` をそのまま
    // シェルに打っていたので、そういう機械では `command not found` で
    // 終わっていた。どれを起動するかは engine が答える（`cian_core::editor`、
    // 端末版と同じ1か所）。括りも向こうで済んでいる。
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

/// `:scratch` — an empty buffer to think in. `:w` (or Ctrl+S) asks for a
/// name and it becomes a real file where you stand; closing it unsaved
/// costs nothing, which is the point of a scratchpad.
async function cmdScratch() {
    let monaco;
    try {
        monaco = await loadMonaco();
    } catch (e) { say(e.message, true); return; }
    if (viewer.on) await closeView(false);
    // 下書きも一覧のあった場所に嵌まる。端末版の空ファイルと同じ扱いである
    // （viewer.rs:4801「Docked where you were, like anything else opened
    // from a listing」）。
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
    el.vAbout.textContent = tr('it exists nowhere until it is saved', '保存されるまでどこにもありません');
    el.vFoot.textContent = tr('Ctrl+S saves it under a name   ·   Esc ×3 throws it away', 'Ctrl+S 名前を付けて保存   ·   Esc ×3 捨てる');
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

/// `:aicommit` — the staged diff in, a Conventional Commits message out,
/// **shown, not committed**. Enter commits with it; Esc walks away. The
/// model drafts; the person signs.
/// `:commit`：ステージ済みの変更を、自分で書いたメッセージでコミットする。
///
/// これが無いあいだ、git へのコミットは `:aicommit` からしか行けなかった。AI に
/// 下書きを作らせてからでないと確定に辿り着けないので、**社内の endpoint に
/// 届かない機械では git にコミットできない**。svn の側には最初から素のコミットが
/// あって（`cmdSvn('commit')`）、git にだけ無かった。
///
/// 訊き方も svn のコミットと同じにしてある。同じことをする2つの入口が違う
/// 訊き方をすると、どちらを使っているのか分からなくなる。
/// `:commit` — 一語で両方。どちらのリポジトリかはディレクトリが知っている。
///
/// **同じ語だが、取り返しのつかなさが違う。** git のコミットはこの機械の中で
/// 終わる。svn のコミットは成功した瞬間にサーバへ届く。名前を揃えたので、
/// その差は訊く画面が言う。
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

/// `:ai` は一語で、AI に訊くこと全部を受ける。
///
/// **引数は4つのキーワードか、質問そのものである。** `commit` `error` `diff` `log` は
/// 「いま画面にあるものを渡す」で、それ以外は会話への質問になる。一語の質問
/// （`:ai commit` と打って「commit とは何か」を訊きたい人）は想定していない。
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

/// The drafted message, with a way to change it before it is signed.
///
/// **`e` edits it.** cian-tui's `CommitMessage` popup has a preview mode and a
/// typing mode on that key (keys.rs:1813), and it matters more than it looks:
/// the model drafts, and the person is the one whose name goes on the commit.
/// A draft you can only accept or throw away is a draft you throw away and
/// retype.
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
        tr('Enter commits it as it stands   e edits it   Esc cancels', 'Enter でこのままコミット   e で直す   Esc 取消'),
        msg.split('\n').map((t) => ({ label: t })), {
            foot: tr('Enter commit   e edit   Esc cancel', 'Enter コミット   e 直す   Esc 取消'),
            act: {
                e: async () => {
                    closeReport();
                    // One line in the box, the rest kept: a commit subject is
                    // the line that gets read, and it is the line worth fixing.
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

/// The bulk-rename confirmation, callable with rows from anywhere — the
