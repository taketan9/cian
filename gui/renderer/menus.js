'use strict';
// 切り替えの一覧と、メニュー（右クリック・並べ替え・ビューア）を定義する。

/// `T` で開く切り替えのメニュー（端末版と同じキー）。設定ごとにキーを割り当てず、1つのメニューにまとめる。
const TOGGLES = {
    key: 'T',
    foot: () => tr("\u2191\u2193 choose  Enter toggle  Esc close", '↑↓ 選ぶ  Enter 切替  Esc 閉じる'),
    stay: true,
    // 行は端末版の `toggle_rows()`（toggles.rs）と同じ順・同じ言葉（ON / OFF を含む）で並べ、ウィンドウ版だけの3つを後ろに足す。
    rows: () => {
        const pane = state[state.focus];
        const onoff = (b) => (b ? 'ON' : 'OFF');
        return [
            // ウィンドウ版だけの3つの行。表示の種類は `:view classic` を知らなくても戻れるように、メニューに置く。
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
                // 印を行の先頭に置かない。置くと、クラウドの行だけ左端がずれる（端末版の `toggles.rs` に同じコメントがある）。
                // parity が両前端の言葉の一致を照合するため、2か所を一緒に変える。
                label: tr("Read \u2601 cloud-only files", 'クラウド上（☁）のファイルも読む'),
                value: onoff(switches.cloud),
                run: async () => {
                    const r = await ask('switches', { cloud: !switches.cloud });
                    if (!r) return;
                    switches.cloud = r.cloud;
                    drawMenu();
                    say(switches.cloud
                        ? tr('⚠ searches and checksums will now actually download cloud-only files', '⚠ 検索やチェックサムが、クラウド上のファイルをダウンロードします')
                        : tr('☁ cloud-only files are left alone', '☁ クラウド上のファイルは読みません'));
                },
            },
            {
                label: tr('Language', '言語'),
                value: lang === 'en' ? 'English' : '日本語',
                run: () => { setLang(lang === 'en' ? 'ja' : 'en'); drawMenu(); },
            },
            // ON / OFF ではなく操作の名前（notepad / vim）で表示する（端末版と同じ）。どちらも、もう片方が無い状態ではないためである。
            {
                label: tr("Editor keys", 'エディタのキー操作'),
                value: styleName(style),
                run: () => { setStyle(style + 1); drawMenu(); say(tr(`editor: ${styleName(style)}`, `エディタ: ${styleName(style)}`)); },
            },
            {
                label: tr("Theme (whole app)", 'テーマ（全体）'),
                value: palette || LOOKS[look][1],
                // 配色は数が多いため、1つずつ巡らずに一覧を開いて選ばせる。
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
    // 並べ替えのメニューでは、キーの文字（端末版と同じ4つ）で直接選べる。
    letters: Object.fromEntries(sorts().map(([k, , letter]) => [letter, () => applySort(k)])),
};

/// ビューアのメニューを、端末版の `open_viewer_menu`（menu.rs）と同じ項目で作る。
/// 保存せずに閉じる行は、作業を失うため最後に分けて置く（端末版と同じ）。
function viewerRows() {
    const v = [];
    // AI の行は、AI を設定した場合だけ出す（端末版の `open_viewer_menu` と同じ条件）。
    if (cfg.ai) v.push(group('AI - simple ▸', aiRows));
    v.push({ label: tr("Copy", 'コピー'), value: 'Ctrl+C', run: () => document.execCommand('copy') });
    if (cfg.ai) v.push({ label: tr("Summarise this file", 'このファイルを要約'), value: ':summary', run: cmdSummary });
    v.push({ label: tr("Save", '保存'), value: 'Ctrl+S', run: saveFile });
    v.push({ label: tr("Open in my editor", '外部エディタで開く'), value: ':edit', run: cmdEditExternal });
    v.push({ label: tr("Text encoding\u2026", '文字コードを指定…'), value: ':enc', run: () => cmdEncoding() });
    // `?` は vim の後方検索・IME・配列とキーが重なるため、キーを使わない手段としてメニューにも置く。

    v.push({ label: tr("Who changed each line", '各行の最終変更者'), value: ':blame', run: cmdBlame });
    // 端末版の行は「mermaid 図をブラウザで開く」で、ウィンドウ版はプレビューの中に図を描く。
    v.push({ label: tr("Markdown preview", 'Markdown プレビュー'), value: 'Ctrl+E', run: togglePreview2 });
    v.push({ label: tr("Draw the mermaid diagrams", 'mermaid 図を描く'), value: ':mermaid', run: cmdMermaid });
    v.push({ label: tr("Mermaid diagrams in a browser", 'mermaid 図をブラウザで開く'), value: ':mermaid!', run: cmdMermaidOut });
    v.push({ label: tr("Jump by heading", '見出しから飛ぶ'), value: 'Ctrl+Shift+O', run: cmdOutline });
    // `:` のコマンドの行の操作を、コマンド行の無い notepad の操作からも選べるようにする。
    v.push(group(tr("Line operations \u25b8", '行の操作 ▸'), lineOpRows));
    // ビューアを閉じ、ファイルのある一覧へ戻る。一覧のカーソルは既にファイルの行にある。
    v.push({ label: tr("Show where this file is", 'このファイルの場所を開く'), value: '', run: () => closeView(false) });
    v.push({ label: tr("Editor keys: notepad / vim", 'エディタのキー操作: notepad / vim'), value: styleName(style), run: () => setStyle(style + 1) });
    v.push({ label: tr("Theme (whole app)", 'テーマ（全体）'), value: ':theme', run: () => cmdTheme() });
    v.push({ label: tr("Close without saving", '保存せずに閉じる'), value: '', run: () => closeView(false) });
    // `?` はビューアのキーの一覧を、`:help` は cian 全体のキーの一覧を開く。2つは別の画面である。
    v.push({ label: tr("Keys in here", 'ここのキー一覧'), value: '?', run: viewerHelp });
    v.push({ label: tr("The whole manual", 'cian のキー一覧（全体）'), value: ':help', run: openHelp });
    // `:key` は押下したキーをすべて受け取り、エディタの中では `:` が vim のコマンド行のため、メニューにも置く。
    // ファイルを開いてからメニューで `:key` を有効にすると、エディタで動作しないキーを調べられる。
    v.push({ label: tr("Watch the keys", 'キーを見る'), value: ':key', run: toggleKeyEcho });
    return v;
}

const VIEWER_MENU = {
    key: 'M',
    foot: () => tr('↑↓ choose   Enter run   Esc close', '↑↓ 選ぶ   Enter 実行   Esc 閉じる'),
    stay: false,
    rows: viewerRows,
};

/// 行の操作（`:sort` など）を、`:` のコマンドだけでなくメニューからも選べるようにする。
/// notepad の操作では `:` が vim のコマンド行に届かず、行の操作を選べないためである。処理はコマンドと同じ `textOp`・`setEol` を使う。
function lineOpRows() {
    return [
        { label: tr("Sort the lines", '行をソート'), value: ':sort', run: () => textOp('sort') },
        { label: tr("Sort in reverse", '行を逆順ソート'), value: ':rsort', run: () => textOp('rsort') },
        { label: tr("Drop duplicate lines", '重複行を削除'), value: ':uniq', run: () => textOp('uniq') },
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

/// `:s/old/new/g` を、メニューから入力欄で尋ねて実行する。
async function cmdSubstitutePrompt() {
    const spec = await askFor(tr('replace s/old/new/g', '置換 s/古い/新しい/g'), 's///g');
    if (!spec) { say(tr('stopped', 'やめました')); return; }
    await cmdSubstitute(spec);
}

/// init.lua で有効にした機能を、メニューの表示のために持つ。起動時の `settings` の返事で埋め、それまでは false にする。
/// 何も起きない行を出すより、一時的に行が無い方が利用者を誤らせないためである。
const cfg = { ai: false, snippets: false, macros: false, hosts: false, tabWidth: 0,
              /// `cian.font{ face = … }` で指定した書体名である。起動時の行で、指定した書体で描けたかを伝える（`applyFace` を参照）。
              faceAsked: null };

/// init.lua の `tab_width` を、今開いているモデルに設定する。Monaco のタブ幅はエディタではなくモデルの設定である。
/// 差分のエディタは2つのモデルを持つため、両方に設定する。
function applyTabWidth() {
    if (!cfg.tabWidth) return;
    const opts = { tabSize: cfg.tabWidth };
    for (const m of (window.monaco ? window.monaco.editor.getModels() : [])) {
        m.updateOptions(opts);
    }
}

/// OS で使える操作を、ユーザーエージェントではなくエンジンから受け取る（端末版の `OsMenu` と同じ判定）。
/// 「プログラムから開く」は Windows だけ、プロパティは2つの OS だけが持つためである。
const osCan = { open_with: false, properties: false, file_manager: 'Finder' };

/// init.lua の `cian.sharepoint{…}` が指定した、同期された Office のライブラリのパスである。
/// エンジンの返事が届くまでは空にし、Office の行は返事が届いてから出す。
let sharepoint = [];

/// カーソルの行が Office の行の対象かを返す。Office の文書で、設定したライブラリの中にある場合に true を返す。
/// 端末版と同じ条件である（menu.rs の `office_target_ok()`）。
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

    // 表示の種類の切り替えを、最もよく使う切り替えとしてメニューの先頭に置く（利用者の依頼）。
    if (!inShell) {
        v.push(group(tr('Mode ▸', 'モード ▸'), () => VIEWS.map((m) => ({
            label: viewName(m) + (m === viewMode ? '  \u25cf' : ''),
            value: `:view ${m}`,
            run: () => { closeMenu(); setView(m); say(tr(`listing: ${viewName(m)}`, `一覧: ${viewName(m)}`)); },
        }))));
    }

    // 起動する機能の行は、使えるものがある場合だけ出す（端末版の `open_context_menu` と同じ条件）。
    // init.lua を書いていない利用者に、使えない機能の行を先頭で見せないためである。
    if (cfg.ai) v.push(group('AI - simple ▸', aiRows));
    if (cfg.snippets) v.push({ label: tr("Snippets", 'スニペット'), value: ':snip', run: cmdSnippets });
    if (cfg.macros) v.push({ label: tr("Macros", 'マクロ'), value: '@', run: cmdMacros });
    // ブックマークも起動する機能の行に置く（端末版と同じ）。ファイルのペインの場合だけ出す。
    if (!inShell) v.push({ label: tr("Shortcuts", 'ショートカット'), value: 's', run: cmdShortcuts });

    if (inShell) {
        contextShellRows(v, pane, row);
    }

    // よく使うファイル操作の行。
    if (has && !inShell) {
        contextFileRows(v, pane, row);
    }

    // 調べる行とバージョン管理の行は、一覧のカーソルに対して動くため、シェルでは出さない（端末版と同じ）。
    if (!inShell) {
        contextInspectRows(v, row, has);
    }
    // 共通の行：接続・見た目・終了の順に並べる。
    v.push({ label: tr("SSH connect", 'SSH接続'), value: ':ssh', run: cmdSshPicker });
    // リモートのペインを開く行を、SSH の直下に置く（端末版の `RemotePane` と同じ）。
    v.push({ label: tr("Open server in pane", 'サーバをペインで開く'), value: ':sftp', run: cmdSftpPicker });
    // 転送のグループは、init.lua がホストを指定した場合だけ出す（端末版の `has_hosts` と同じ条件）。
    if (cfg.hosts) {
        v.push(group(tr("Transfer \u25b8", '転送 ▸'), () => [
            { label: tr("Upload \u2192 server", 'アップロード → サーバ'), value: '', run: () => cmdSend('up') },
            { label: tr("Download \u2190 server", 'ダウンロード ← サーバ'), value: '', run: () => cmdSend('down') },
        ]));
    }
    v.push({ label: tr("Running operations", '動いている処理'), value: ':queue', run: cmdQueue });
    // 背景色とテーマ（全体）を、端末版と同じ順で最上位に並べる（端末版の `ThemePick`）。キーと `:` のコマンドは割り当てない。
    if (!inShell) v.push({ label: tr("Background color", '背景色'), value: '', run: cmdPaneGround });
    v.push({ label: tr("Theme (whole app)", 'テーマ（全体）'), value: ':theme', run: cmdTheme });
    // 言語の行は、切り替えた後の言語で表示する（端末版の `MenuItem::Lang` と同じ）。どちらの言語のメニューからも読めるためである。
    v.push({
        label: lang === 'en' ? '日本語に切替' : 'Switch to English',
        value: '',
        run: () => setLang(lang === 'en' ? 'ja' : 'en'),
    });
    v.push({ label: tr("Full screen", '全画面'), value: 'F11', run: cmdFullscreen });
    v.push({ label: tr("Zoom this surface", 'この枠を広げる'), value: 'F12', run: zoomFocused });
    // 一覧のグループと OS のグループは、カーソルのファイルに対して動くため、シェルのメニューでは出さない（端末版と同じ）。
    if (!inShell) {
        contextListingRows(v, pane, row);
    }
 // 設定の画面を、右クリックと Shift+Enter のメニューから開けるようにする（利用者の依頼）。
    v.push({ label: tr("Settings\u2026", '設定…'), value: ':settings', run: openSettings });
    // 端末版と同じく、終了・キー一覧の順で最後に並べる。
    v.push({ label: tr("Quit cian", 'cian を終了'), value: 'q', run: cmdQuit });
    v.push({ label: tr("Key manual", 'キー一覧'), value: '?', run: openHelp });
    return v;
}

// シェルにフォーカスがある場合の行（貼り付け・履歴・ペインの操作）を v に足す。
function contextShellRows(v, pane, row) {
    // シェルでは `:` が文字のため、コマンド入力の行をシェルのメニューだけに置く（端末版と同じ）。
    v.push({ label: tr("Command", 'コマンド入力'), value: 'Ctrl+Enter', run: () => commandLine() });
    // シェルのメニュー：ファイルではなく、シェルに対する操作を並べる。
    v.push({ label: tr("Paste", '貼り付け'), value: 'Ctrl+V', run: shellPaste });
    v.push({ label: tr("Copy the selection", '選択をコピー'), value: 'Ctrl+C', run: shellCopy });
 // シェルの Ctrl+C/X/V はクリップボードの操作のため、中断の行をメニューに置く。右クリックでも同じメニューを開く。
    v.push({ label: tr("Interrupt  (sends Ctrl+C)", '中断  （Ctrl+C を送る）'), value: 'Ctrl+Q', run: () => ask('shellinput', { text: '\x03' }) });
    v.push(group(tr('Session ▸', 'セッション ▸'), () => [
        // セッションログの行は、記録中かどうかで「開始」と「停止」を分けて出す（端末版の `StartLog` / `StopLog` と同じ）。
        el.shell.classList.contains('logging')
            ? { label: tr("Stop session log  \u25cf", 'セッションログ停止  ●'), value: ':sessionlog', run: cmdShellLog }
            : { label: tr("Start session log", 'セッションログ開始'), value: ':sessionlog', run: cmdShellLog },
        { label: tr("Text encoding", '文字コード'), value: 'e', run: () => cmdEncoding() },
        // `:key` をシェルのメニューにも置く。シェルでも `:` は文字のため、メニューだけが `:key` へ届く手段である。
        { label: tr("Watch the keys", 'キーを見る'), value: ':key', run: toggleKeyEcho },
    ]));
    v.push(group(tr('Window ▸', 'ウィンドウ ▸'), () => [
        { label: tr("Split left / right", '左右に分割'), value: 'S-F8', run: () => splitShell(false) },
        { label: tr("Split top / bottom", '上下に分割'), value: 'S-F9', run: () => splitShell(true) },
        { label: tr("New tab", '新規タブ'), value: 'F9', run: shellTab },
        // 閉じる行は、分割している場合は分割したペイン、していない場合はタブを閉じる（端末版の `WindowMenu` と同じ）。
        ...(shellPaneCount() > 1
            ? [{ label: tr("Close split pane", '分割パネルを閉じる'), value: 'S-F10', run: () => closePane() }]
            : [{ label: tr("Close tab", 'タブを閉じる'), value: 'F10', run: () => shellCloseTab() }]),
        { label: tr("Zoom", 'ズーム'), value: 'F12', run: zoomFocused },
        { label: tr("This pane only", 'このペインだけ'), value: 'S-F12', run: () => ask('shellpanezoom', {}).then((r) => r && takeShell(r)) },
    ]));
    v.push({ label: tr("Name this shell", 'このシェルに名前を付ける'), value: ':shellname', run: cmdShellName });
    // 同時入力の行は、ペインが2つ以上ある場合だけ出す（端末版の `active_pane_count() > 1` と同じ条件）。
    if (shellPaneCount() > 1) {
        // 同時入力の対象を選ぶ行は、同時入力が有効な間だけ出す（端末版と同じ）。
        if (term.sync) {
            v.push({ label: tr("Stop synchronize  \u21c4", 'シンクロ入力を停止  ⇄'), value: 'Ctrl+S', run: cmdSync });
            v.push({ label: tr("Toggle this pane in sync group  \u21c4", 'このペインをシンクロ入力に含める/外す  ⇄'), value: '', run: cmdSyncMember });
        } else {
            v.push({ label: tr("Synchronize input  \u21c4", 'シンクロ入力を開始  ⇄'), value: 'Ctrl+S', run: cmdSync });
        }
    }
    v.push({ label: tr("Back to the files", 'ファイルへ戻る'), value: 'Esc', run: () => { setShellFocus(false); say(tr('files', 'ファイル')); } });
    // シェルのメニューも、シェルの行の後に共通の行（接続・見た目・終了）を続ける（端末版と同じ）。
}

// カーソルの行に対する、よく使うファイル操作の行を v に足す。
function contextFileRows(v, pane, row) {
    // 端末版の `open_context_menu` と同じ順（コピー・パスのコピー・名前のコピー・切り取り・貼り付け・名前の変更・削除・タブで開く）で並べる。
    v.push({ label: tr("Copy", 'コピー'), value: 'Ctrl+C', run: () => hold('copy') });
    v.push({ label: tr("Copy path text", 'パスをコピー'), value: 'p', run: copyPaths });
    v.push({ label: tr("Copy file(s). paste into Finder/Explorer", 'ファイルをコピー。Finder/エクスプローラに貼り付け'), value: 'Shift+P', run: clipFiles });
    v.push({ label: tr("Cut", '切り取り'), value: 'Ctrl+X', run: () => hold('cut') });
    v.push({ label: tr("Paste", '貼り付け'), value: 'Ctrl+V', run: paste });
    v.push({ label: tr("Rename", 'リネーム'), value: 'r', run: rename });
    v.push({ label: tr("Delete", '削除'), value: 'd', run: () => operate('delete') });
    v.push({ label: tr("Open in a new tab", '新規タブで開く'), value: 't', run: tabNew });
    // カーソルのファイルを、シェルの新しいタブで $EDITOR で開く（端末版の `EditTab`）。
    v.push({ label: tr("Edit in new tab", '新規タブで編集'), value: ':vim', run: () => cmdEditorTab('') });
    v.push(group(tr("File \u25b8", 'ファイル操作 ▸'), () => [
        { label: tr("Copy to other pane", '反対ペインへコピー'), value: 'c', run: () => operate('copy') },
        { label: tr("Move to other pane", '反対ペインへ移動'), value: 'm', run: () => operate('move') },
        { label: tr("Copy to", '指定先へコピー'), value: ':copyto', run: () => commandLine('copyto ') },
        { label: tr("Rename by pattern", 'パターンでリネーム'), value: ':renamepattern', run: cmdRenamePattern },
        { label: tr("Rename in editor", 'エディタでリネーム'), value: ':renamelist', run: cmdRenameList },
    ]));
    // `アーカイブ ▸` の中に `圧縮 ▸` と、書庫の場合だけ「ここに解凍」を置く（端末版と同じ2段）。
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

// 一覧の調べもの（情報・比較）と、バージョン管理の群を v に足す。
function contextInspectRows(v, row, has) {
    v.push(group(tr("Inspect \u25b8", '調べる ▸'), () => [
        { label: tr("Attributes", '属性'), value: ':attr', run: cmdAttr },
        { label: tr("Checksum", 'チェックサム'), value: ':hash', run: () => cmdHash('') },
        { label: tr("Compare left \u2194 right", '左右を比較'), value: '=', run: cmdCompare },
        { label: tr("Count files & steps", 'ファイル・ステップ数を数える'), value: ':count', run: cmdCount },
        { label: tr("Disk usage", '容量分析'), value: ':du', run: cmdDu },
        { label: tr("Find duplicate files", '重複ファイルを検出'), value: ':duplicate', run: cmdDedup },
    ]));
    // バージョン管理の行は、リポジトリの種類（git か svn）に合う方だけを出す（端末版の `vcs_kind()` と同じ）。
    // リポジトリでないフォルダには出さない。
    const kind = repo[state.focus] && repo[state.focus].v && repo[state.focus].v.kind;
    if (kind === 'git') {
        v.push(group('Git ▸', () => [
            { label: tr("Stage", 'ステージ'), value: 'git add', run: () => cmdVcs('stage') },
            { label: tr("Unstage", 'アンステージ'), value: 'git reset', run: () => cmdVcs('unstage') },
            { label: tr("Discard changes", '変更を破棄'), value: 'git checkout', run: () => cmdVcs('discard') },
            { label: tr("Diff vs HEAD", 'HEADとの差分'), value: 'git diff', run: () => cmdVcsDiff(null) },
            { label: tr("History / log", '履歴 / ログ'), value: 'git log', run: () => cmdLog(false) },
            { label: tr("Commit", 'コミット'), value: ':commit', run: cmdCommit },
            // ファイルの履歴の行は、端末版の `GitHistory` に当たる行が無いため、ウィンドウ版の行として別に置く。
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

// 一覧そのものの群と、OS の群を v に足す。
function contextListingRows(v, pane, row) {
    // 表示のグループを、端末版の `ViewMenu` と同じ記号で、ドットファイル・切り替えの順に並べる。
    // 種類の順は `VIEWS` と同じ（クラシック → 詳細一覧）にし、端末版の `menu.rs` も同じ順にする。
    v.push(group(tr("View \u25b8", '表示 ▸'), () => [
        { label: tr("\u25a5 Classic", '▥ クラシック'), value: ':view classic', run: () => { setView('classic'); say(tr('listing: classic', '一覧: クラシック')); } },
        { label: tr("\u25a4 Details", '▤ 詳細一覧'), value: ':view details', run: () => { setView('details'); say(tr('listing: details', '一覧: 詳細一覧')); } },
        { label: tr("Show / hide dotfiles", 'ドットファイルの表示切替'), value: ':hidden', run: toggleHidden },
        { label: tr("Theme (this pane)", 'テーマ（このペイン）'), value: '', run: cmdPaneTheme },
        { label: tr("Switches\u2026", 'トグル…'), value: 'T', run: () => openMenu(TOGGLES) },
    ]));
    v.push(group(tr("Open / reveal  \u25b8", '開く / 場所 ▸'), () => {
        // OS のグループを、端末版の `OsMenu` と同じ行と条件で作る。動いている OS で使えない行は出さない。
        const rows = [
            { label: tr("Open", '開く'), value: 'Ctrl+Enter', run: openOut },
        ];
        if (osCan.open_with) {
            rows.push({ label: tr("Open with", 'プログラムから開く'), value: '', run: cmdOpenWith });
        }
        // Office の行は、カーソルのファイルが設定したライブラリの中にある場合だけ出す。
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

/// A row that opens a submenu instead of doing something.
/// 選択に加える修飾キーを決める。macOS では Ctrl+クリックが右クリックになるため ⌘ を、Windows では Ctrl を使う。
const ON_MAC = navigator.userAgent.includes('Mac');
const ADD_TO_MARKS = (e) => (ON_MAC ? e.metaKey && !e.ctrlKey : e.ctrlKey);

function group(label, rows) {
    return { label, value: '▸', group: rows };
}

function isArchive(row) {
    return row && !row.is_dir && /\.(zip|tar|gz|tgz|bz2|xz|7z|rar|jar)$/i.test(row.name);
}

/// AI のグループを、端末版の `submenu_children` と同じ3つの形で、同じ名前で作る。どの形もチャットを先頭に置く。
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

/// メニューのカーソルが行を通るたびに、`spec.move` を呼ぶ。配色のように、見て選ぶメニューのためである。
/// メニューは中央の小さなパネルのため、周りのペインで配色の結果が見える。
function menuMoved(spec, rows) {
    if (spec.move) spec.move(rows[menu.at]);
}

/// すべてのメニュー（切り替え・並べ替えなど）を、同じ処理で描き、カーソルを動かし、行を実行する。
const menu = { spec: null, at: 0, byKey: false };

/// サブメニューを開いた元を積み、← と Esc で1段ずつ戻れるようにする。
const menuStack = [];

function openMenu(spec) {
    if (!spec.child) menuStack.length = 0;
    menu.spec = spec;
    menu.at = Math.max(0, spec.at ? spec.at() : 0);
    // 開いた直後のカーソルは、キーボードのものとして扱う。行がマウスの下に現れると `mouseenter` が起き、カーソルが移るためである。
    // マウスを実際に動かした場合は、`mousemove` が `menu.byKey` を戻す。
    menu.byKey = true;
    el.find.hidden = false;
    // 言語で変わる文は関数で渡す。定数にすると、起動時の言語のまま変わらないためである。
    el.findFoot.textContent = typeof spec.foot === 'function' ? spec.foot() : spec.foot;
    drawMenu();
}

/// 行を実行する。サブメニューの行なら開き、ほかの行なら実行してメニューを閉じる。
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
            // サブメニューの行は毎回コピーを返す。menuRows() が渡された配列に「◂ 戻る」を足すため、同じ配列では行が重なる。
            rows: () => rows.slice(),
        });
        return;
    }
    // 行が別のメニューを開いた場合は、メニューを閉じない（「トグル…」と2つの配色の一覧）。
    const before = menu.spec;
    row.run();
    if (!spec.stay && menu.spec === before) closeMenu();
}

/// 1段上のメニューへ戻る。最上位なら閉じる（端末版の `menu_back()` と同じ）。
function menuBack() {
    if (menuStack.length) openMenu(menuStack.pop());
    else closeMenu();
}

function closeMenu() {
    // 選ばずに閉じた場合は、`spec.leave` を呼び、カーソルが行を通るたびに変わった設定を元に戻す。
    if (menu.spec && menu.spec.leave) menu.spec.leave();
    menuStack.length = 0;
    menu.spec = null;
    el.find.hidden = true;
}

/// `leave` を呼ばずにメニューを閉じる。行を選んで閉じる場合に使う。
function closeMenuChosen() {
    if (menu.spec) menu.spec.leave = null;
    closeMenu();
}

/// メニューの行を返す。端末版と同じく、サブメニューの末尾に「◂ 戻る」を足す。
/// 描く処理とキーの処理が同じ関数を使い、カーソルと実行する行がずれないようにする。
function menuRows() {
    const rows = menu.spec.rows();
    if (menuStack.length) rows.push({ label: tr("\u25c2 Back", '◂ 戻る'), value: 'Esc', back: true });
    return rows;
}

/// メニューを作り直さずに、カーソルの表示だけを移す。
/// 作り直すと、止まっているマウスの下に新しい行が現れて `mouseenter` が起き、カーソルがマウスの行へ戻るためである。
function paintMenuCursor() {
    // マウスを実際に動かすまで、カーソルはキーボードのものとして扱う。スクロールが `mouseenter` を起こすため、スクロールの前に設定する。
    menu.byKey = true;
    const hits = el.findHits.children;
    for (let i = 0; i < hits.length; i += 1) hits[i].classList.toggle('on', i === menu.at);
    hits[menu.at]?.scrollIntoView({ block: 'nearest' });
}

// マウスを実際に動かした場合だけ、カーソルをマウスに渡す。キャプチャで登録し、上のパネルに止められないようにする。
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
        // マウスを動かした場合だけ、マウスの下の行へカーソルを移す（端末版と同じ）。
        // スクロールでも行がマウスの下に来て `mouseenter` が起きるため、`menu.byKey` の間は移さない。
        div.addEventListener('mouseenter', () => {
            if (menu.at === i || menu.byKey) return;
            menu.at = i;
            // `paintMenuCursor()` は呼ばない。呼ぶとカーソルがキーボードに戻るが、今カーソルを動かしたのはマウスである。
            const hits = el.findHits.children;
            for (let n = 0; n < hits.length; n += 1) hits[n].classList.toggle('on', n === menu.at);
        });
        // 右クリックで1段上のメニューへ戻る。マウスの Esc として扱う。
        div.addEventListener('contextmenu', (e) => {
            e.preventDefault();
            e.stopPropagation();
            menuBack();
        });
        frag.append(div);
    });
    el.findHits.replaceChildren(frag);
    // カーソルの行が画面に入るようにスクロールする。`nearest` で、見えている行は動かさない。
    if (cursorRow) cursorRow.scrollIntoView({ block: 'nearest' });
}

// シートの外を押下するとシートを閉じる（端末版と同じ）。
function dismissFind() {
    if (menu.spec) closeMenu();
    else if (finder.open) closeFinder();
    else if (help.on) closeHelp();
}

// ペインに並べたビューアを押下したら、キー入力もビューアのペインへ移す（端末版の `inside_panel` と同じ）。
// 移さないと、隣の一覧と Monaco の両方が入力を受け、文字が二重に入るためである。
el.view.addEventListener('mousedown', () => {
    if (!viewerDock) return;
    if (term.on && term.focused) setShellFocus(false);
    if (state.focus !== viewerDock) focusPane(viewerDock);
}, true);

// 開いたファイルを右クリックすると、Monaco ではなく cian のメニューを開く。
// Monaco は自分の要素で `contextmenu` を止めるため、キャプチャで登録する。
el.view.addEventListener('contextmenu', (e) => {
    if (!viewer.on) return;
    e.preventDefault();
    e.stopPropagation();
    openMenu(VIEWER_MENU);
}, true);

el.find.addEventListener('mousedown', (e) => {
    if (e.target !== e.currentTarget) return;   // シートの外側を押下した場合だけ閉じる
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
        // 1段上のメニューへ戻る（端末版の「戻る」の行と同じ）。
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
    // `stopImmediatePropagation` で、同じ要素に後から登録したハンドラにも Enter を渡さない。
    // 渡すと、Enter で開いた一覧が同じ Enter で最初の行を選んで閉じるためである。
    e.stopImmediatePropagation();
}, true);
