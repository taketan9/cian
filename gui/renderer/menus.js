'use strict';
// 切り替えの一覧と、メニュー（右クリック・並べ替え・ビューア）を持つ。

/// The switches, on `T` — the key the terminal build puts them on.
///
/// Not a key each. cian-tui gathers the live settings into one menu rather
/// than spending a letter on every one of them, and a front end that scattered
/// them would be a second set of habits to learn.
const TOGGLES = {
    key: 'T',
    foot: () => tr("\u2191\u2193 choose  Enter toggle  Esc close", '↑↓ 選ぶ  Enter 切替  Esc 閉じる'),
    stay: true,
    // The rows are cian-tui's `toggle_rows()` (toggles.rs:41), in its order and
    // with its words — including its ON / OFF, which used to be four different
    // pairs here (出す・表示・する…). The window's own three come after, so the
    // shared part of the list is the same list in both builds.
    rows: () => {
        const pane = state[state.focus];
        const onoff = (b) => (b ? 'ON' : 'OFF');
        return [
            // the window's own three
            //
            // Put where it can be found. A view you can only leave by knowing
            // the words `:view classic` is a view you are stuck in — and
            // icons is the one that hides the listing you would have read the
            // help from.
            {
                label: tr("Mode", 'モード'),
                value: viewName(viewMode),
                run: () => {
                    const next = VIEWS[(VIEWS.indexOf(viewMode) + 1) % VIEWS.length];
                    setView(next);
                    drawMenu();
                    say(tr(`listing: ${viewName(next)}`, `一覧: ${viewName(next)}`));
                },
            },
            {
                label: tr("Dotfiles", '隠しファイル'),
                value: onoff(pane && pane.hidden_shown),
                run: () => toggleHidden(),
            },
            {
                label: tr("Input sync (all shells)", 'シンクロ入力（全シェル）'),
                value: onoff(term.sync),
                run: async () => { await cmdSync(); drawMenu(); },
            },
            {
                label: tr("Task-done notification", '完了通知'),
                value: onoff(switches.notify),
                run: () => {
                    switches.notify = !switches.notify;
                    drawMenu();
                    say(switches.notify
                        ? tr(`task-done notification on. anything longer than ${Math.round(notifyAfterMs / 1000)}s`, `完了通知 ON。${Math.round(notifyAfterMs / 1000)} 秒より長い処理が終わったら通知します`)
                        : tr('task-done notification off', '完了通知 OFF'));
                },
            },
            {
                label: tr("Verify transfers", '転送後ベリファイ'),
                value: onoff(switches.verify),
                run: async () => {
                    const r = await ask('switches', { verify: !switches.verify });
                    if (!r) return;
                    switches.verify = r.verify;
                    drawMenu();
                    say(switches.verify
                        ? tr('verify transfers on. read back and compared after sending (twice the round trips)', '転送後ベリファイ ON。送ったあと読み直して照合します（往復が倍になります）')
                        : tr('verify transfers off', '転送後ベリファイ OFF'));
                },
            },
            {
                label: tr("Cursor preview (shell panel)", 'カーソル追従プレビュー'),
                value: onoff(preview.on),
                run: () => { togglePreview(); drawMenu(); },
            },
            {
                // 印を先頭に置かない。置くと、この行だけ左端がずれる（端末版の
                // `toggles.rs` に同じ註）。**同じ言葉であること**が parity の
                // 見ているところなので、二つを一緒に動かす。
                label: tr("Read \u2601 cloud-only files", 'クラウド上（☁）のファイルも読む'),
                value: onoff(switches.cloud),
                run: async () => {
                    const r = await ask('switches', { cloud: !switches.cloud });
                    if (!r) return;
                    switches.cloud = r.cloud;
                    drawMenu();
                    say(switches.cloud
                        ? tr('⚠ searches and checksums will now actually download cloud-only files', '⚠ 検索やチェックサムがクラウド上のファイルを実際に落とすようになります')
                        : tr('☁ cloud-only files are left alone', '☁ クラウド上のファイルは読みません'));
                },
            },
            {
                label: tr('Language', '言語'),
                value: lang === 'en' ? 'English' : '日本語',
                run: () => { setLang(lang === 'en' ? 'ja' : 'en'); drawMenu(); },
            },
            // Named by what it *is*, not by on/off — as cian-tui names it, and
            // for its reason: neither of the two is the absence of the other.
            {
                label: tr("Editor keys", 'エディタのキー操作'),
                value: styleName(style),
                run: () => { setStyle(style + 1); drawMenu(); say(tr(`editor: ${styleName(style)}`, `エディタ: ${styleName(style)}`)); },
            },
            {
                label: tr("Theme (whole app)", 'テーマ（全体）'),
                value: palette || LOOKS[look][1],
                // Opens the gallery rather than cycling: there are twenty-one
                // of them now, and stepping through twenty-one with one key is
                // not choosing, it is waiting.
                run: () => { closeMenu(); cmdTheme(); },
            },
            {
                label: tr("Key hints", 'キーヒント'),
                value: onoff(hintsOn),
                run: () => {
                    hintsOn = !hintsOn;
                    drawHints();
                    drawMenu();
                    ask('remember', { key: 'gui_hints', value: hintsOn ? '1' : '0' });
                },
            },
        ];
    },
};

const SORT_MENU = {
    key: ',',
    foot: () => tr("\u2191\u2193 choose  Enter apply  n s d e direct  Esc close", '↑↓ 選ぶ  Enter 決定  n s d e で直接  Esc 閉じる'),
    stay: false,
    at: () => sorts().findIndex(([k]) => k === (state[state.focus]?.sort_key ?? 'name')),
    rows: () => sorts().map(([k, label, letter]) => ({
        label,
        value: k === (state[state.focus]?.sort_key ?? 'name') ? '●' : letter,
        run: () => applySort(k),
    })),
    // The letters, so the picker is skippable once it is in the fingers —
    // the terminal build has the same four.
    letters: Object.fromEntries(sorts().map(([k, , letter]) => [letter, () => applySort(k)])),
};

/// `M` — everything you can do to the row under the cursor.
///
/// Built fresh each time from what the row actually is, so a directory is not
/// offered "extract" and a plain file is not offered it either. The terminal
/// build's menu does the same, and it is the discoverable half of a program
/// whose other half is a hundred and forty keys.
/// The context menu, built the way cian-tui builds it.
///
/// **Taken from the terminal build's own tree, group for group.** It was
/// twelve flat items here and about a hundred in five zones there, which is
/// most of what "全然違う" meant: in the terminal, `M` is how you reach
/// everything cian does without remembering a key for it, and a short flat
/// list is not that. The zones are its zones — launchers, then the frequent
/// file operations, then the groups, then the OS, then quit — so items sit
/// where the hand already expects them.
///
/// A group with nothing in it is not offered: an entry that can only refuse
/// is worse than no entry.
/// The viewer's own menu — cian-tui's `open_viewer_menu` (menu.rs:10), item
/// for item. Right-clicking an open file used to raise Monaco's own editor
/// menu, which is a menu about a text box rather than about the file.
///
/// The one that loses work is last and on its own, as it is there.
function viewerRows() {
    const v = [];
    // The AI heading is unconditional here as it is in the file menu — the
    // engine says so when no model is configured, which is a better answer
    // than a menu that quietly has one item fewer on some machines.
    // Only when it is configured, as in the listing's menu and as cian-tui
    // does here (menu.rs open_viewer_menu: `if self.ai.is_some() && ai_ready`).
    if (cfg.ai) v.push(group('AI - simple ▸', aiRows));
    v.push({ label: tr("Copy", 'コピー'), value: 'Ctrl+C', run: () => document.execCommand('copy') });
    if (cfg.ai) v.push({ label: tr("Summarise this file", 'このファイルを要約'), value: ':summary', run: cmdSummary });
    v.push({ label: tr("Save", '保存'), value: 'Ctrl+S', run: saveFile });
    v.push({ label: tr("Open in my editor", '外部エディタで開く'), value: ':edit', run: cmdEditExternal });
    v.push({ label: tr("Text encoding\u2026", '文字コードを指定…'), value: ':enc', run: () => cmdEncoding() });
    // `?` はキーの取り合いになりうる。vim の後方検索、IME、配列である。
    // **鍵の取り合いにならない経路**を一本、メニューに置く。

    v.push({ label: tr("Who changed each line", '各行の最終変更者'), value: ':blame', run: cmdBlame });
    // cian-tui's row here is `mermaid 図をブラウザで開く`; the window draws the
    // diagrams in the preview instead, so this is the same row by another road.
    v.push({ label: tr("Markdown preview", 'Markdown プレビュー'), value: 'Ctrl+E', run: togglePreview2 });
    v.push({ label: tr("Draw the mermaid diagrams", 'mermaid 図を描く'), value: ':mermaid', run: cmdMermaid });
    v.push({ label: tr("Mermaid diagrams in a browser", 'mermaid 図をブラウザで開く'), value: ':mermaid!', run: cmdMermaidOut });
    v.push({ label: tr("Jump by heading", '見出しから飛ぶ'), value: 'Ctrl+Shift+O', run: cmdOutline });
    // The `:` family, which notepad style has no command line to reach.
    v.push(group(tr("Line operations \u25b8", '行の操作 ▸'), lineOpRows));
    // Where the file lives, for when reading it raises a question about the
    // folder it is in. The cursor is already on it, so this is just the way
    // back out of the viewer.
    v.push({ label: tr("Show where this file is", 'このファイルの場所を開く'), value: '', run: () => closeView(false) });
    v.push({ label: tr("Editor keys: notepad / vim", 'エディタのキー操作: notepad / vim'), value: styleName(style), run: () => setStyle(style + 1) });
    v.push({ label: tr("Theme (whole app)", 'テーマ（全体）'), value: ':theme', run: () => cmdTheme() });
    v.push({ label: tr("Close without saving", '保存せずに閉じる'), value: '', run: () => closeView(false) });
    // `?` はこの中のキー、`:help` は cian 全体。**別のもの**で、
    // ここは `?` と書いておきながら全体のほうを開いていた。押した人は
    // 「? を押したのに違うものが出た」としか思えない。
    v.push({ label: tr("Keys in here", 'ここのキー一覧'), value: '?', run: viewerHelp });
    v.push({ label: tr("The whole manual", 'cian のキー一覧（全体）'), value: ':help', run: openHelp });
    // **`:key` に、ここから届く経路が無かった。**
    //
    // あれは押されたキーを全部飲み込む。それが目的なので正しい。だが
    // Enter も飲み込むので、**echo を点けてからファイルを開くことはできない**。
    // そしてエディタの中では `:` は vim のもので、cian のコマンド行ではない。
    // つまり「エディタでこのキーが動かない」を調べる手段が、エディタの中には
    // 一本も無かった。ファイルを開いてから、ここで点ける。
    v.push({ label: tr("Watch the keys", 'キーを見る'), value: ':key', run: toggleKeyEcho });
    return v;
}

const VIEWER_MENU = {
    key: 'M',
    foot: () => tr('↑↓ choose   Enter run   Esc close', '↑↓ 選ぶ   Enter 実行   Esc 閉じる'),
    stay: false,
    rows: viewerRows,
};

/// The line operations, as a menu rather than as `:` commands only.
///
/// **They were unreachable in notepad style, in both builds.** Every one of
/// them has a `:` command and nothing else, and the editor's command line is
/// vim's — so `:sort` exists for a person using vim keys and does not exist at
/// all for a person using the other grammar. The default grammar is vim, which
/// is why this went unnoticed: the style that could not reach them is the one
/// nobody testing was in.
///
/// Nothing new is implemented here. It is the same `textOp` and `setEol` the
/// commands call, given the second door the menu was already the right place
/// for.
function lineOpRows() {
    return [
        { label: tr("Sort the lines", '行をソート'), value: ':sort', run: () => textOp('sort') },
        { label: tr("Sort in reverse", '行を逆順ソート'), value: ':rsort', run: () => textOp('rsort') },
        { label: tr("Drop duplicate lines", '重複行を落とす'), value: ':uniq', run: () => textOp('uniq') },
        { label: tr("Replace\u2026", '置換…'), value: ':s/…/…/', run: () => cmdSubstitutePrompt() },
        { label: tr("Full-width ASCII \u2192 half-width", '全角ASCII → 半角'), value: ':han', run: () => textOp('han') },
        { label: tr("Half-width kana \u2192 full-width", '半角カナ → 全角'), value: ':zen', run: () => textOp('zen') },
        { label: tr("Leading tabs \u2192 spaces", '行頭のタブ → スペース'), value: ':expand', run: () => textOp('expand') },
        { label: tr("Leading spaces \u2192 tabs", '行頭のスペース → タブ'), value: ':unexpand', run: () => textOp('unexpand') },
        { label: tr("Re-indent to a consistent step", 'インデントを揃える'), value: ':reindent', run: () => textOp('reindent') },
        { label: tr("Line endings to LF", '改行を LF にする'), value: ':lf', run: () => setEol('lf') },
        { label: tr("Line endings to CRLF", '改行を CRLF にする'), value: ':crlf', run: () => setEol('crlf') },
    ];
}

/// `:s/old/new/g`, asked for rather than typed — the menu's way in.
async function cmdSubstitutePrompt() {
    const spec = await askFor(tr('replace s/old/new/g', '置換 s/古い/新しい/g'), 's///g');
    if (!spec) { say(tr('stopped', 'やめました')); return; }
    await cmdSubstitute(spec);
}

/// What init.lua turned on, as far as the menu is concerned. Filled from the
/// `settings` reply at startup; false until then, which is the safe way round
/// — a row that is missing for a moment beats a row that leads nowhere.
const cfg = { ai: false, snippets: false, macros: false, hosts: false, tabWidth: 0,
              /// The face `cian.font{ face = … }` asked for, so the opening line
              /// can say whether it is the one that drew. See [`applyFace`].
              faceAsked: null };

/// init.lua の `tab_width` を、いま開いているモデルに当てる。
///
/// **`create` の options ではなくモデルの側である。** タブ幅は Monaco では文書の
/// 性質（`ITextModelUpdateOptions`）で、エディタの表示設定ではない。作る
/// ときに渡しても適用されない。差分エディタは2つのモデルを持つので、両方に渡す。
function applyTabWidth() {
    if (!cfg.tabWidth) return;
    const opts = { tabSize: cfg.tabWidth };
    for (const m of (window.monaco ? window.monaco.editor.getModels() : [])) {
        m.updateOptions(opts);
    }
}

/// What this platform will do, from the engine — not from the user agent.
///
/// `navigator.platform` knows which browser this is, and the file manager is a
/// different question: "Open with…" is a Windows shell verb and the properties
/// panel exists on two of the three. cian-tui gates the same two rows on the
/// same facts (menu.rs `OsMenu`), so the engine answers for both.
const osCan = { open_with: false, properties: false, file_manager: 'Finder' };

/// Where the synced Office libraries are on this disk, from init.lua's
/// `cian.sharepoint{…}`. Empty until the engine answers, which is the safe way
/// round — the two Office rows appear a moment late rather than appearing and
/// then only being able to refuse.
let sharepoint = [];

/// Would the Office rows do anything for the row under the cursor?
///
/// The two tests `cloud_url` and `classify` do, run here: is this an Office
/// document, and is it inside a configured library. cian-tui asks the same
/// pair before it pushes the rows (menu.rs: `!sharepoint.is_empty() &&
/// office_target_ok()`).
function officeTarget(row) {
    if (!sharepoint.length || !row || row.is_dir || row.parent) return false;
    if (!/\.(docx?|docm|xlsx?|xlsm|xlm|pptx?|pptm|pdf)$/i.test(row.name)) return false;
    return sharepoint.some((root) => row.path && row.path.startsWith(root));
}

function contextRows() {
    const pane = state[state.focus];
    const row = pane && pane.entries[pane.cursor];
    const has = row && !row.parent;
    const inShell = term.on && term.focused;
    const v = [];

    // first, because it is the switch reached for most
    //
 // 「クラシックやアイコン・cian モードへの遷移はトグル・
    // メニューの最上位に移動してほしい」. It changes what the window *is* —
    // a file manager or a wall of tiles — and everything below is a thing to
    // do inside whichever one you are in.
    if (!inShell) {
        v.push(group(tr('Mode ▸', 'モード ▸'), () => VIEWS.map((m) => ({
            label: viewName(m) + (m === viewMode ? '  \u25cf' : ''),
            value: `:view ${m}`,
            run: () => { closeMenu(); setView(m); say(tr(`listing: ${viewName(m)}`, `一覧: ${viewName(m)}`)); },
        }))));
    }

    // launchers
    //
    // Each only when it has something to offer, which is the rule cian-tui
    // follows (menu.rs open_context_menu: `if ai`, `if !snippets.is_empty()`,
    // `if !macros.is_empty()`). Offered unconditionally here, three of the
    // first four rows led to "there is nothing here" on a machine with no
    // init.lua — and pushed everything that does work further down.
    if (cfg.ai) v.push(group('AI - simple ▸', aiRows));
    if (cfg.snippets) v.push({ label: tr("Snippets", 'スニペット'), value: ':snip', run: cmdSnippets });
    if (cfg.macros) v.push({ label: tr("Macros", 'マクロ'), value: '@', run: cmdMacros });
    // Bookmarks are a launcher too, so cian-tui keeps them in this cluster
    // rather than down among the connect rows — but only in a file pane.
    if (!inShell) v.push({ label: tr("Shortcuts", 'ショートカット'), value: 's', run: cmdShortcuts });

    if (inShell) {
        // `:` is a character in a shell, so the command line needs a way in
        // that is not a keystroke — which is why cian-tui puts this row here
        // and only here (menu.rs). In a file pane the key works, and a row
        // that duplicates a working key is a row in the way.
        v.push({ label: tr("Command", 'コマンド入力'), value: 'Ctrl+Enter', run: () => commandLine() });
        // The shell's own menu: what can be done to a terminal, not to a file.
        v.push({ label: tr("Paste", '貼り付け'), value: 'Ctrl+V', run: shellPaste });
        v.push({ label: tr("Copy the selection", '選択をコピー'), value: 'Ctrl+C', run: shellCopy });
 // **Where Ctrl+C went.** the shell's Ctrl+C/X/V are the
        // clipboard now, which is what hands coming from Windows expect —
        // so the interrupt needs somewhere to live, and this is the menu
        // that is already one keystroke away. Right-click opens the same one.
        v.push({ label: tr("Interrupt  (sends Ctrl+C)", '中断  （Ctrl+C を送る）'), value: 'Ctrl+Q', run: () => ask('shellinput', { text: '\x03' }) });
        v.push(group(tr('Session ▸', 'セッション ▸'), () => [
            // Named for what it will do, as cian-tui names it (`StartLog` /
            // `StopLog`, chosen in `submenu_children` from whether this pane is
            // already recording). One row that says "start／stop" makes the
            // reader work out which of the two they are about to get.
            el.shell.classList.contains('logging')
                ? { label: tr("Stop session log  \u25cf", 'セッションログ停止  ●'), value: ':sessionlog', run: cmdShellLog }
                : { label: tr("Start session log", 'セッションログ開始'), value: ':sessionlog', run: cmdShellLog },
            { label: tr("Text encoding", '文字コード'), value: 'e', run: () => cmdEncoding() },
            // 同じ理由である。シェルでも `:` は文字なので、ここが唯一の経路である。
            { label: tr("Watch the keys", 'キーを見る'), value: ':key', run: toggleKeyEcho },
        ]));
        v.push(group(tr('Window ▸', 'ウィンドウ ▸'), () => [
            { label: tr("Split left / right", '左右に分割'), value: 'S-F8', run: () => splitShell(false) },
            { label: tr("Split top / bottom", '上下に分割'), value: 'S-F9', run: () => splitShell(true) },
            { label: tr("New tab", '新規タブ'), value: 'F9', run: shellTab },
            // Whichever close matches what is active — a split pane when this
            // tab is split, otherwise the tab (cian-tui `WindowMenu`). The
            // window only ever offered the split one, so from an unsplit shell
            // the menu's close key answered nothing.
            ...(shellPaneCount() > 1
                ? [{ label: tr("Close split pane", '分割パネルを閉じる'), value: 'S-F10', run: () => closePane() }]
                : [{ label: tr("Close tab", 'タブを閉じる'), value: 'F10', run: () => shellCloseTab() }]),
            { label: tr("Zoom", 'ズーム'), value: 'F12', run: zoomFocused },
            { label: tr("This pane only", 'このペインだけ'), value: 'S-F12', run: () => ask('shellpanezoom', {}).then((r) => r && takeShell(r)) },
        ]));
        v.push({ label: tr("Name this shell", 'このシェルに名前を付ける'), value: ':shellname', run: cmdShellName });
        // cian-tui offers this only when there is more than one pane to
        // synchronise (menu.rs: `if active_pane_count() > 1`). One pane
        // "broadcasting" to itself is a row that describes nothing.
        if (shellPaneCount() > 1) {
            // cian-tui offers the member row only while sync is on: with it
            // off the group is a thing that does not exist yet, and narrowing
            // nothing is not an action.
            if (term.sync) {
                v.push({ label: tr("Stop synchronize  \u21c4", 'シンクロ入力を停止  ⇄'), value: 'Ctrl+S', run: cmdSync });
                v.push({ label: tr("Toggle this pane in sync group  \u21c4", 'このペインをシンクロ入力に含める/外す  ⇄'), value: '', run: cmdSyncMember });
            } else {
                v.push({ label: tr("Synchronize input  \u21c4", 'シンクロ入力を開始  ⇄'), value: 'Ctrl+S', run: cmdSync });
            }
        }
        v.push({ label: tr("Back to the files", 'ファイルへ戻る'), value: 'Esc', run: () => { setShellFocus(false); say(tr('files', 'ファイル')); } });
        // and on into the shared block below — the shell menu used to stop
        // here, so connecting to a server, changing the colours and quitting
        // were all unreachable by mouse from the shell. cian-tui runs both
        // menus through the same tail for exactly that reason.
    }

    // the frequent file operations
    if (has && !inShell) {
        // cian-tui's order, item for item (menu.rs `open_context_menu`):
        // copy, the two ways of copying *what it is*, cut, paste, rename,
        // delete, open in a tab. The window had `開く` first and the three
        // copies scattered, which is a different menu wearing the same words.
        v.push({ label: tr("Copy", 'コピー'), value: 'Ctrl+C', run: () => hold('copy') });
        v.push({ label: tr("Copy path text", 'パスをコピー'), value: 'p', run: copyPaths });
        v.push({ label: tr("Copy file(s). paste into Finder/Explorer", 'ファイルをコピー。Finder/エクスプローラに貼り付け'), value: 'Shift+P', run: clipFiles });
        v.push({ label: tr("Cut", '切り取り'), value: 'Ctrl+X', run: () => hold('cut') });
        v.push({ label: tr("Paste", '貼り付け'), value: 'Ctrl+V', run: paste });
        v.push({ label: tr("Rename", 'リネーム'), value: 'r', run: rename });
        v.push({ label: tr("Delete", '削除'), value: 'd', run: () => operate('delete') });
        v.push({ label: tr("Open in a new tab", '新規タブで開く'), value: 't', run: tabNew });
        // cian-tui's EditTab: the file in $EDITOR, in a shell tab of its own.
        // It was reachable only by knowing `:vim`.
        v.push({ label: tr("Edit in new tab", '新規タブで編集'), value: ':vim', run: () => cmdEditorTab('') });
        v.push(group(tr("File \u25b8", 'ファイル操作 ▸'), () => [
            { label: tr("Copy to other pane", '反対ペインへコピー'), value: 'c', run: () => operate('copy') },
            { label: tr("Move to other pane", '反対ペインへ移動'), value: 'm', run: () => operate('move') },
            { label: tr("Copy to", '指定先へコピー'), value: ':copyto', run: () => commandLine('copyto ') },
            { label: tr("Rename by pattern", 'パターンでリネーム'), value: ':renamepattern', run: cmdRenamePattern },
            { label: tr("Rename in editor", 'エディタでリネーム'), value: ':renamelist', run: cmdRenameList },
        ]));
        // cian-tui nests this one: `アーカイブ ▸` holds `圧縮 ▸` and, only on
        // an archive, `ここに解凍`. Same two levels here.
        v.push(group(tr("Archive \u25b8", 'アーカイブ ▸'), () => {
            const rows = [group(tr("Compress \u25b8", '圧縮 ▸'), () => [
                { label: '→ .zip', value: ':zip', run: () => cmdCompress('zip') },
                { label: tr("\u2192 .zip  (password)", '→ .zip  (パスワード)'), value: ':zip -e', run: () => cmdCompress('zipenc') },
                { label: '→ .tar.gz', value: ':targz', run: () => cmdCompress('targz') },
            ])];
            if (isArchive(row)) {
                rows.push({ label: tr("List contents", '中身を見る'), value: ':lsar', run: cmdArchiveList });
                rows.push({ label: tr("Extract here", 'ここに解凍'), value: ':extract', run: cmdExtract });
            }
            return rows;
        }));
    }

    // Inspect and the version control groups belong to a listing; cian-tui
    // keeps them inside the non-shell branch, and a shell has no cursor for
    // them to act on.
    if (!inShell) {
        v.push(group(tr("Inspect \u25b8", '調べる ▸'), () => [
            { label: tr("Attributes", '属性'), value: ':attr', run: cmdAttr },
            { label: tr("Checksum", 'チェックサム'), value: ':hash', run: () => cmdHash('') },
            { label: tr("Compare left \u2194 right", '左右を比較'), value: '=', run: cmdCompare },
            { label: tr("Count files & steps", 'ファイル・ステップ数を数える'), value: ':count', run: cmdCount },
            { label: tr("Disk usage", '容量分析'), value: ':du', run: cmdDu },
            { label: tr("Find duplicate files", '重複ファイルを検出'), value: ':duplicate', run: cmdDedup },
        ]));
        // One of the two, and only where there is a repository. Both were
        // offered everywhere, so a plain directory showed thirteen version
        // control rows that could only answer "not a repository" — and in a
        // git checkout, `svn ▸` sat there claiming otherwise. cian-tui matches
        // on the kind and pushes one (menu.rs `match self.vcs_kind()`).
        const kind = repo[state.focus] && repo[state.focus].v && repo[state.focus].v.kind;
        if (kind === 'git') {
            v.push(group('Git ▸', () => [
                { label: tr("Stage", 'ステージ'), value: 'git add', run: () => cmdVcs('stage') },
                { label: tr("Unstage", 'アンステージ'), value: 'git reset', run: () => cmdVcs('unstage') },
                { label: tr("Discard changes", '変更を破棄'), value: 'git checkout', run: () => cmdVcs('discard') },
                { label: tr("Diff vs HEAD", 'HEADとの差分'), value: 'git diff', run: () => cmdVcsDiff(null) },
                { label: tr("History / log", '履歴 / ログ'), value: 'git log', run: () => cmdLog(false) },
                { label: tr("Commit", 'コミット'), value: ':commit', run: cmdCommit },
                // cian-tui's GitHistory is one row (repo, or the file's own
                // history). The file-scoped one has no counterpart there, so
                // it keeps its own row rather than changing what the shared
                // one means.
                { label: tr("This file's history", 'このファイルの履歴'), value: ':filelog', run: () => cmdLog(true) },
            ]));
        } else if (kind === 'svn') {
            v.push(group('SVN ▸', () => [
                { label: tr("Add", '追加'), value: 'svn add', run: () => cmdSvn('stage') },
                { label: tr("Discard changes", '変更を破棄'), value: 'svn revert', run: () => cmdSvn('discard') },
                { label: tr("Resolve conflict", '競合を解決'), value: ':resolve', run: () => cmdSvn('resolve') },
                { label: tr("Diff vs BASE", 'BASEとの差分'), value: 'svn diff', run: () => cmdVcsDiff('svn') },
                { label: tr("History / log", '履歴 / ログ'), value: 'svn log', run: () => cmdLog(false, 'svn') },
                { label: tr("Update", '更新'), value: ':update', run: () => cmdSvn('update') },
                { label: tr("Commit", 'コミット'), value: ':commit', run: () => cmdSvn('commit') },
            ]));
        }
    }
    // shared: connect, then appearance, then the way out
    v.push({ label: tr("SSH connect", 'SSH接続'), value: ':ssh', run: cmdSshPicker });
    // cian-tui offers the remote pane right under SSH (menu.rs RemotePane).
    // The window had `:sftp` as a command only, so the one way to reach a
    // server by mouse was the ssh picker — which opens a shell, not a pane.
    v.push({ label: tr("Open server in pane", 'サーバをペインで開く'), value: ':sftp', run: cmdSftpPicker });
    // cian-tui offers this group only when init.lua names a host — with none
    // configured the two rows can only say so (menu.rs: `if has_hosts`).
    if (cfg.hosts) {
        v.push(group(tr("Transfer \u25b8", '転送 ▸'), () => [
            { label: tr("Upload \u2192 server", 'アップロード → サーバ'), value: '', run: () => cmdSend('up') },
            { label: tr("Download \u2190 server", 'ダウンロード ← サーバ'), value: '', run: () => cmdSend('down') },
        ]));
    }
    v.push({ label: tr("Running operations", '動いている処理'), value: ':queue', run: cmdQueue });
    // Appearance sits at the top level in cian-tui (ThemePick, between
    // Background and Lang), not folded into the view group. It was two levels
    // down here, which is how someone with twenty-one palettes in front of
    // them came to ask whether themes could be chosen at all.
    // cian-tui's appearance zone, in its order: Background, then the whole-app
    // theme (menu.rs pushes them adjacent, ahead of Lang and the view group).
    // Menu-only, as it is there: cian-tui gives this no key and no `:` verb.
    if (!inShell) v.push({ label: tr("Background color", '背景色'), value: '', run: cmdPaneGround });
    v.push({ label: tr("Theme (whole app)", 'テーマ（全体）'), value: ':theme', run: cmdTheme });
    // Labelled with the language it switches *to*, so the row is clear
    // whichever language the menu is currently in — cian-tui's own reasoning
    // for the same row (`MenuItem::Lang`).
    v.push({
        label: lang === 'en' ? '日本語に切替' : 'Switch to English',
        value: '',
        run: () => setLang(lang === 'en' ? 'ja' : 'en'),
    });
    v.push({ label: tr("Full screen", '全画面'), value: 'F11', run: cmdFullscreen });
    v.push({ label: tr("Zoom this surface", 'この枠を広げる'), value: 'F12', run: zoomFocused });
    // The listing's own groups, and the OS group: both act on a file under a
    // cursor, so cian-tui leaves them out of the shell menu.
    if (!inShell) {
        // cian-tui's ViewMenu, dotfiles, then the switches. Its glyphs too —
        // they are what the corner switcher shows.
        //
 // **並びは一つに揃えた**: クラシック → 詳細一覧である。
        // 最上位の `モード ▸` は `VIEWS` を並べ、ここは同じ順を写す。端末版の
        // `menu.rs` も同じ順にする。順番が二つあるのは順番が無いのと同じで、
        // どちらが「正しい並び」か言えなくなる。
        v.push(group(tr("View \u25b8", '表示 ▸'), () => [
            { label: tr("\u25a5 Classic", '▥ クラシック'), value: ':view classic', run: () => { setView('classic'); say(tr('listing: classic', '一覧: クラシック')); } },
            { label: tr("\u25a4 Details", '▤ 詳細一覧'), value: ':view details', run: () => { setView('details'); say(tr('listing: details', '一覧: 詳細一覧')); } },
            { label: tr("Show / hide dotfiles", 'ドットファイルの表示切替'), value: ':hidden', run: toggleHidden },
            { label: tr("Theme (this pane)", 'テーマ（このペイン）'), value: '', run: cmdPaneTheme },
            { label: tr("Switches\u2026", 'トグル…'), value: 'T', run: () => openMenu(TOGGLES) },
        ]));
        v.push(group(tr("Open / reveal  \u25b8", '開く / 場所 ▸'), () => {
            // cian-tui's OsMenu, row for row and gated the same way: a row that
            // could only answer "not on this platform" is worse than no row.
            const rows = [
                { label: tr("Open", '開く'), value: 'Ctrl+Enter', run: openOut },
            ];
            if (osCan.open_with) {
                rows.push({ label: tr("Open with", 'プログラムから開く'), value: '', run: cmdOpenWith });
            }
            // Only where there are libraries to resolve against and the file
            // is one of theirs — an item that can only ever refuse is not
            // worth the row (cian-tui's words for its own version of this).
            if (officeTarget(row)) {
                rows.push({ label: tr("Open in Office (the cloud copy)", 'Office で開く（クラウド側）'), value: ':office', run: () => cmdOffice('office') });
                rows.push({ label: tr("Shortcut to the cloud copy", 'クラウド側へのショートカットを作成'), value: ':officelink', run: () => cmdOffice('officelink') });
            }
            rows.push({ label: tr("Open in my editor", '外部エディタで開く'), value: ':edit', run: cmdEditExternal });
            rows.push({ label: tr(`Show in ${osCan.file_manager}`, `${osCan.file_manager} で表示`), value: ':revealos', run: cmdRevealOs });
            if (osCan.properties) {
                rows.push({ label: ON_MAC ? tr("Get Info", '情報を見る') : tr("Properties", 'プロパティ'), value: '', run: cmdProperties });
            }
            return rows;
        }));
    }
 // 設定。**右クリックと Shift+Enter から開ける**（依頼）。
    // コマンドを覚えないと開けない設定画面は、設定画面を必要とする人には
    // 開けない。
    v.push({ label: tr("Settings\u2026", '設定…'), value: ':settings', run: openSettings });
    // cian-tui ends Quit then Manual — the way out, then the way to find out.
    v.push({ label: tr("Quit cian", 'cian を終了'), value: 'q', run: cmdQuit });
    v.push({ label: tr("Key manual", 'キー一覧'), value: '?', run: openHelp });
    return v;
}

/// A row that opens a submenu instead of doing something.
///
/// `rows` is a function, not a list: what a group offers depends on what is
/// under the cursor at the moment it is opened, and a list built when the
/// parent was drawn would be a list about the file you were on then.
/// Which modifier means "add this to the selection". Not the same key
/// everywhere: Ctrl+click is the secondary click on macOS.
const ON_MAC = navigator.userAgent.includes('Mac');
const ADD_TO_MARKS = (e) => (ON_MAC ? e.metaKey && !e.ctrlKey : e.ctrlKey);

function group(label, rows) {
    return { label, value: '▸', group: rows };
}

function isArchive(row) {
    return row && !row.is_dir && /\.(zip|tar|gz|tgz|bz2|xz|7z|rar|jar)$/i.test(row.name);
}

/// The AI group, in cian-tui's three shapes (menu.rs `submenu_children`,
/// `MenuItem::AiMenu`): chat leads all three, then what the surface underneath
/// is for. The names are its names — this list said 自由に訊く・不要さがし・
/// 畳み方の案 for rows the terminal build calls チャット・ゴミファイル検出・
/// ディレクトリ構成を提案, which is one program with two vocabularies.
function aiRows() {
    if (viewerHasKeys()) {
        return [
            { label: tr("Chat", 'チャット'), value: ':ai', run: () => cmdAiAsk('') },
            { label: tr("Improve this writing", 'この文章を推敲'), value: '', run: () => cmdAiOverText('writing') },
            { label: tr("Explain / write this command", 'コマンドを説明・作成'), value: '', run: () => cmdAiOverText('command') },
            { label: tr("Review and fix this code", 'このコードを点検・修正'), value: '', run: () => cmdAiOverText('code') },
        ];
    }
    if (term.on && term.focused) {
        return [
            { label: tr("Chat", 'チャット'), value: ':ai', run: () => cmdAiAsk('') },
            { label: tr("Command from description", '説明からコマンド生成'), value: ':aicmd', run: promptAiCmd },
            { label: tr("Explain the last error", '直近のエラーを説明'), value: ':explain', run: cmdAiError },
        ];
    }
    return [
        { label: tr("Chat", 'チャット'), value: ':ai', run: () => cmdAiAsk('') },
        { label: tr("Triage this log", 'このログを診断'), value: ':ailog', run: cmdAiLog },
        { label: tr("Draft commit message", 'コミットメッセージ生成'), value: ':aicommit', run: cmdAiCommit },
    ];
}

const CONTEXT = {
    key: 'M',
    foot: () => tr('↑↓ choose   Enter run   ← / Esc back', '↑↓ 選ぶ   Enter 実行   ← / Esc 戻る'),
    stay: false,
    rows: contextRows,
};

/// Called as the menu cursor passes a row, for a menu whose rows *are* the
/// thing being chosen — a colour is looked at, not read. The sheet is a small
/// centred panel, so the panes are visible around it and the preview is
/// actually on screen; the full-width report is not (which is why the colour
/// pickers use this and not `show()`).
function menuMoved(spec, rows) {
    if (spec.move) spec.move(rows[menu.at]);
}

/// One menu driver, not one per menu.
///
/// The switches and the sort picker are the same object with different rows,
/// and a third near-copy of "draw a list, move a cursor, run the row" is how
/// they would start behaving differently from each other.
const menu = { spec: null, at: 0, byKey: false };

/// Where a submenu came from, so ← and Esc go back one level rather than
/// dropping you out of the menu entirely — which in a tree this size means
/// starting the whole search again.
const menuStack = [];

function openMenu(spec) {
    if (!spec.child) menuStack.length = 0;
    menu.spec = spec;
    menu.at = Math.max(0, spec.at ? spec.at() : 0);
    // **開いた瞬間も、カーソルはキーボードのものである。** 行はいま作られて、止まって
    // いるマウスの下に現れる。それで `mouseenter` が走り、カーソルがマウスの
    // 乗っている行へ飛んでいた。`T` を押して Enter を叩くと、マウスがたまたま
    // 乗っている行が切り替わる。一周の最初の段がそれで「言語」を押し、画面が
 // 英語になった。作り直しと巻き上げの2つは塞いであり
    // （`paintMenuCursor` の註）、開くときが3つ目だった。マウスが本当に動けば
    // `mousemove` が返してくれる。
    menu.byKey = true;
    el.find.hidden = false;
    // A function when the text depends on the language: a menu built as a
    // `const` had its foot translated once, at startup, and then said the
    // wrong language for ever after the first switch.
    el.findFoot.textContent = typeof spec.foot === 'function' ? spec.foot() : spec.foot;
    drawMenu();
}

/// Do what a row says: open its submenu, or run it and close.
function runMenuRow(row, spec) {
    if (!row) return;
    if (row.back) { menuBack(); return; }
    if (row.group) {
        const rows = row.group();
        if (!rows.length) { say(tr(`${row.label}. nothing to do here`, `${row.label} にできることがありません`), true); return; }
        menuStack.push(spec);
        openMenu({
            key: spec.key,
            foot: () => tr("\u2191\u2193 choose   Enter run   \u2190 / Esc back", '↑↓ 選ぶ   Enter 実行   ← / Esc 戻る'),
            child: true,
            // A *copy* each time. The submenu closed over one array, and
            // menuRows() appends the `◂ 戻る` row to what it is given — so
            // asking twice put two of them on, and the drawing and the keys
            // ask separately.
            rows: () => rows.slice(),
        });
        return;
    }
    // What the row opened, if it opened anything. `トグル…` and the two
    // colour pickers all answer by raising another menu — and this line then
    // closed it again, one statement after it appeared. The switches menu was
    // therefore reachable by `T` and not by the menu row that names it.
    const before = menu.spec;
    row.run();
    if (!spec.stay && menu.spec === before) closeMenu();
}

/// Up one level, or out. cian-tui's `menu_back()` — written once here now
/// that the mouse wants it too (right-click inside a submenu).
function menuBack() {
    if (menuStack.length) openMenu(menuStack.pop());
    else closeMenu();
}

function closeMenu() {
    // A menu that has been changing something while you looked at it gets to
    // put it back when you leave without choosing — the same promise `show()`
    // keeps with `leave`, and the reason Esc on the colour pickers restores
    // the ground rather than leaving whatever the cursor last passed over.
    if (menu.spec && menu.spec.leave) menu.spec.leave();
    menuStack.length = 0;
    menu.spec = null;
    el.find.hidden = true;
}

/// Close without the `leave` promise — for the row that *chose* something.
function closeMenuChosen() {
    if (menu.spec) menu.spec.leave = null;
    closeMenu();
}

/// The rows the menu is showing, including the `◂ 戻る` cian-tui ends every
/// submenu with. One function, because the drawing and the keys both need
/// them and a Back row added to only one of the two lists puts the cursor and
/// the row it runs one apart.
function menuRows() {
    const rows = menu.spec.rows();
    if (menuStack.length) rows.push({ label: tr("\u25c2 Back", '◂ 戻る'), value: 'Esc', back: true });
    return rows;
}

/// Move the highlight without rebuilding the menu.
///
/// **`mouseenter` fires when the element arrives under the pointer, not only
/// when the pointer arrives over the element.** `drawMenu()` replaces every
/// row, so pressing ↓ built a fresh row underneath a pointer that had not
/// moved — which fired mouseenter, which put `menu.at` straight back where
/// the mouse was resting. The highlight could not be moved off whatever the
/// pointer happened to be over, in T and in M both, while the listing was
/// fine because it binds no such handler.
///
/// The heuristic version of this fix compared pointer coordinates and could
/// not tell the two cases apart — they have identical coordinates. Not
/// rebuilding the rows is the whole fix: no element is created, so no
/// synthetic mouseenter exists to be filtered.
function paintMenuCursor() {
    // The keyboard has the cursor until the pointer is actually moved. Set
    // *before* the scroll, because the scroll is the thing that fires the
    // event this is guarding against.
    menu.byKey = true;
    const hits = el.findHits.children;
    for (let i = 0; i < hits.length; i += 1) hits[i].classList.toggle('on', i === menu.at);
    hits[menu.at]?.scrollIntoView({ block: 'nearest' });
}

// A real pointer movement, as opposed to the list moving underneath a
// stationary one. Captured, so an overlay cannot hide it.
document.addEventListener('mousemove', () => { menu.byKey = false; }, true);

function drawMenu() {
    const rows = menuRows();
    const frag = document.createDocumentFragment();
    let cursorRow = null;
    rows.forEach((row, i) => {
        const div = document.createElement('div');
        div.className = 'hit' + (i === menu.at ? ' on' : '');
        if (i === menu.at) cursorRow = div;
        const l = document.createElement('span');
        l.className = 'p';
        l.textContent = row.label;
        const v = document.createElement('span');
        v.textContent = keyLabel(row.value);
        div.append(l, v);
        div.addEventListener('mousedown', () => {
            menu.at = i;
            runMenuRow(row, menu.spec);
        });
        // The pointer moves the cursor, as it does in cian-tui (mouse.rs:609).
        // Without it the highlight and the pointer disagree about which row
        // a click is going to land on.
        // The pointer moves the cursor, as it does in cian-tui (mouse.rs:609)
        // — but only when the pointer is what moved.
        //
        // **`mouseenter` fires when the row arrives under the pointer too**,
        // and there are two ways for that to happen. Rebuilding the list was
        // the first, and not rebuilding it fixed that one. Scrolling is the
        // second, and it is the one that bit at the bottom of a long menu:
        // ↓ past the last visible row scrolls the list, the row under the
        // resting mouse changes, mouseenter fires, and the cursor jumps back
        // to the pointer. So the keyboard holds the cursor until a genuine
        // `mousemove` says otherwise. Coordinates cannot tell these apart —
        // in both cases the pointer is exactly where it was.
        div.addEventListener('mouseenter', () => {
            if (menu.at === i || menu.byKey) return;
            menu.at = i;
            // Not `paintMenuCursor()`: that would hand the cursor back to the
            // keyboard, and the pointer is what just moved it.
            const hits = el.findHits.children;
            for (let n = 0; n < hits.length; n += 1) hits[n].classList.toggle('on', n === menu.at);
        });
        // Right-click climbs one level, which is the mouse's Esc here.
        div.addEventListener('contextmenu', (e) => {
            e.preventDefault();
            e.stopPropagation();
            menuBack();
        });
        frag.append(div);
    });
    el.findHits.replaceChildren(frag);
    // Keep the highlight on screen. ↓ moved `menu.at` past the bottom of a
    // long menu and nothing scrolled after it, so the chosen row was somewhere
    // below the fold and the menu looked as though the key had stopped
    // working. `nearest` so a row already in view does not jump.
    if (cursorRow) cursorRow.scrollIntoView({ block: 'nearest' });
}

// Clicking away from a sheet closes it. cian-tui works out whether the click
// landed on the popup's ink and sends Esc when it did not (mouse.rs:966) —
// here the sheet simply swallowed the click and stayed open, which is the one
// thing every window in the world does differently.
function dismissFind() {
    if (menu.spec) closeMenu();
    else if (finder.open) closeFinder();
    else if (help.on) closeHelp();
}

// Written out rather than looped: a call through a destructured name is a
// call the audit cannot follow to a definition, and a checker that shrugs at
// one call shrugs at the next one too.
// Right-click on an open file opens cian's menu, not Monaco's. Monaco's is a
// menu about a text box — cut, copy, the command palette — where the question
// is about the file: save it, re-read it in another encoding, who changed
// this line, close it without saving.
// Captured, because Monaco handles `contextmenu` on its own container and
// stops it there — a listener waiting for the bubble never hears the click.
/// 嵌まったパネルを**クリックしたら、キーもそこへ移す。**
///
/// Monaco は押された時点で自分の textarea に焦点を取る。こちらの
/// `state.focus` がまだ隣の一覧を指していると、打った字が二重に入る
/// （一覧が拾い、拾い残しが Monaco に入る）。端末版も同じことを
/// `inside_panel` で見ている（mouse.rs:145）。
el.view.addEventListener('mousedown', () => {
    if (!viewerDock) return;
    if (term.on && term.focused) setShellFocus(false);
    if (state.focus !== viewerDock) focusPane(viewerDock);
}, true);

el.view.addEventListener('contextmenu', (e) => {
    if (!viewer.on) return;
    e.preventDefault();
    e.stopPropagation();
    openMenu(VIEWER_MENU);
}, true);

el.find.addEventListener('mousedown', (e) => {
    if (e.target !== e.currentTarget) return;   // the sheet itself, not its ink
    dismissFind();
});
el.report.addEventListener('mousedown', (e) => {
    if (e.target !== e.currentTarget) return;
    closeReport(true);
});

document.addEventListener('keydown', (e) => {
    if (!menu.spec) return;
    e.stopPropagation();
    const spec = menu.spec;
    const rows = menuRows();
    const pick = spec.letters && spec.letters[e.key];
    if ((e.key === 'Escape' || e.key === 'ArrowLeft' || e.key === 'h') && menuStack.length) {
        // Up one level, not out. The terminal build's `Back` row, on the key
        // a vi user's hand is already on.
        menuBack();
    }
    else if (e.key === 'Escape' || e.key === spec.key) closeMenu();
    else if (e.key === 'ArrowDown' || e.key === 'j') { menu.at = (menu.at + 1) % rows.length; paintMenuCursor(); menuMoved(spec, rows); }
    else if (e.key === 'ArrowUp' || e.key === 'k') { menu.at = (menu.at + rows.length - 1) % rows.length; paintMenuCursor(); menuMoved(spec, rows); }
    else if (pick) { closeMenu(); pick(); }
    else if (e.key === 'Enter' || e.key === ' ' || e.key === 'ArrowRight' || e.key === 'l') {
        runMenuRow(rows[menu.at], spec);
    } else return;
    e.preventDefault();
    // Not `stopPropagation`: that stops the event travelling *onward*, and
    // every one of these handlers is on `document`, so it stops nothing here.
    // The row this Enter ran may have opened a list — and that list's handler,
    // registered later on the same element, then saw the same Enter and picked
    // its first row. `テーマ（全体）` from this menu therefore chose 白磁 and
    // closed before anyone could look at the gallery, which is what was
    // reported on Windows as "配色が選べない" and diagnosed as the menu being
    // two levels deep. It was two faults wearing one symptom.
    e.stopImmediatePropagation();
}, true);
