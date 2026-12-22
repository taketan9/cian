'use strict';
// `:` コマンドの一覧と、タブ・ショートカット・AI・リモートのコマンドを持つ。

// The commands, and the two ways to reach them.
//
// `:` for the name you already know, `C` for fuzzy-finding the one you don't.
// Both run the same table, which is the point: a command added here gets a
// prompt, a palette entry and a help line without any of them being written.
// The terminal build reached the same arrangement, and for the same reason —
// it has far more commands than it has keys.
/// The dictionary, built for the language that is on.
///
/// Same reason as `helpRows`: a list of descriptions frozen at startup is a
/// list that stops agreeing with the rest of the window the moment somebody
/// switches. Cached per language, because `findCommand` runs on every `:`
/// keystroke and this is a hundred and thirty-odd objects.
let commandsFor = { lang: null, list: null };

function commands() {
  if (commandsFor.lang === lang) return commandsFor.list;
  commandsFor = { lang, list: buildCommands() };
  return commandsFor.list;
}

function buildCommands() {
  return [...buildCommandsFirst(), ...buildCommandsSecond()];
}

// `:` で打てるコマンドの前半を返す。1件は名前・別名・説明・引数・実行する関数を持つ。
function buildCommandsFirst() {
  return [
    { name: 'count', alias: ['step'], about: tr("count files, lines and steps", 'ファイル・ステップ数を数える'), run: cmdCount },
    { name: 'du', alias: ['diskusage'], about: tr("disk usage. what's biggest here", '容量分析。何が大きいか'), run: cmdDu },
    { name: 'attr', alias: ['stat'], about: tr("permissions & owner", '属性を見る'), run: cmdAttr },
    { name: 'chmod', about: tr("change the mode (e.g. :chmod 644)", 'モードを変える（例 :chmod 644）'), arg: tr('Mode', 'モード'), run: cmdChmod },
    { name: 'readonly', about: tr("set / clear read-only (on by default)", '読み取り専用にする / 解除（既定 on）'), run: cmdReadonly },
    // `:md5` and `:sha256` are verbs of their own in cian-tui (commands.rs:402).
    { name: 'hash', alias: ['md5', 'sha256'], about: tr("checksum (sha256 by default; :hash md5 too)", 'チェックサム（既定 sha256、:hash md5 も）'), run: (a, as_) => cmdHash(as_ === 'md5' ? 'md5' : a) },
    { name: 'find', about: tr("find by name, through the whole tree", '名前で探す（この下すべて）'), arg: tr('name', '名前'), run: (a) => cmdSearch('name', a) },
    { name: 'grep', about: tr("search inside files, through the whole tree", 'ファイルの中を探す（この下すべて）'), arg: tr('a string, or /a regex/', '文字列か /正規表現/'), run: (a) => cmdSearch('content', a) },
    { name: 'branch', about: tr("flatten everything below here, one file per line", 'この配下を1ファイル1行に平坦化'), run: cmdBranch },
    { name: 'diff', alias: ['compare'], about: tr("compare the two panes (also =)", '左右を比較（= でも）'), run: cmdCompare },
    { name: 'diffedit', about: tr("open the two files side by side, both editable", '左右のファイルを並べて、どちらも編集できる形で開く'), run: cmdDiffEdit },
    { name: 'renamepattern', about: tr("bulk rename by a pattern: {name}_{n3}.{ext}", '一括リネーム: {name}_{n3}.{ext}'), arg: tr('pattern', 'パターン'), run: cmdRenamePattern },
    { name: 'zip', about: tr("zip the marks (:zip -e for a password)", 'マークを zip に（:zip -e でパスワード付き）'), arg: '-e', optional: true, run: (a) => cmdCompress('zip', /-e/.test(a || '')) },
    { name: 'tar', about: tr("tar the marks", 'マークを tar にまとめる'), run: () => cmdCompress('tar') },
    { name: 'targz', alias: ['tar.gz'], about: tr("tar.gz the marks", 'マークを tar.gz にまとめる'), run: () => cmdCompress('targz') },
    { name: 'unzip', alias: ['extract', 'untar'], about: tr("extract the archive under the cursor, here", 'カーソルのアーカイブをここに展開'), run: cmdExtract },
    { name: 'lsar', about: tr("list an archive\u2019s contents", 'アーカイブの中身を見る'), run: cmdArchiveList },
 // `:log` went to diagnostics, so the commit log took the
    // name a person says out loud. Both spellings reach one function: which
    // VCS answers is the directory's business, not the verb's.
    { name: 'gitlog', alias: ['svnlog'], about: tr("the commit log (git / svn)", 'コミットログ（git / svn）'), run: () => cmdLog(false) },
    { name: 'log', about: tr("what this build is, and where it reads from. :log on|off starts and stops a diagnostic log", 'この版と、読んでいる設定の場所。:log on|off で診断ログの開始と停止'), arg: tr('on / off / a path', 'on / off / パス'), optional: true, run: cmdState },
    { name: 'filelog', about: tr("this file's history", 'このファイルの履歴'), run: () => cmdLog(true) },
    { name: 'gitdiff', alias: ['gdiff', 'svndiff'], about: tr("the selected file's diff (git / svn)", '選択ファイルの差分（git / svn）'), run: () => cmdVcsDiff(null) },
    { name: 'stage', alias: ['add', 'svnadd'], about: tr("stage the selection (git or svn)", '選択をステージ（git・svn）'), run: () => cmdVcs('stage') },
    { name: 'unstage', alias: ['reset'], about: tr("unstage the selection (git or svn)", '選択をアンステージ（git・svn）'), run: () => cmdVcs('unstage') },
    { name: 'discard', alias: ['revert', 'svnrevert'], about: tr("discard worktree changes", '作業ツリーの変更を破棄'), run: () => cmdVcs('discard') },
    { name: 'duplicate', alias: ['dup', 'dedup'], about: tr("find files with identical contents", '中身が同じファイルを探す'), run: cmdDedup },
    { name: 'redo', about: tr("redo what u undid", 'u で取り消した操作をやり直す'), run: redo },
    { name: 'image', about: tr("how images are drawn (a window always draws them)", '画像の表示方式（ウィンドウ版では常に描画されます）'), run: () => say(tr('a window always draws images. just press F3', 'ウィンドウ版では画像は常に表示されます。F3 でどうぞ')) },
    // `finder` is NOT an alias here: it is `:files`'s, and a spelling that
    // lives on two commands reaches only the first — the fuzzy finder its own
    // about-text promised could never open. `:view finder` still works as an
    // argument (cmdView maps it to details).
    { name: 'view', alias: ['classic', 'details'], about: tr("which mode the window is in. :view classic | details", 'モード。:view classic | details'), arg: 'classic / details', optional: true, run: cmdView },
    { name: 'shell', about: tr("open the shell panel (also Shift+J)", 'シェルパネルを開く（Shift+J でも）'), run: openShell },
    { name: 'remote', alias: ['sftp'], about: tr("open a server in this pane (SFTP)", 'このペインでサーバを開く（SFTP）'), run: cmdSftpPicker },

    { name: 'ssh', about: tr("ssh to a host, in the shell panel (also Shift+S)", 'ホストへ ssh（シェルパネルで。Shift+S でも）'), run: cmdSshPicker },
    { name: 'paste', about: tr("paste the held files here (also Ctrl+V / y)", '保持したファイルをここへ貼り付け（Ctrl+V / y でも）'), run: paste },
    { name: 'local', about: tr("close the server and come back to this disk", 'サーバを閉じてローカルへ戻る'), run: cmdDisconnect },
    { name: 'aicmd', needsAi: true, about: tr("AI: a shell command from a description", 'AI: 説明からシェルコマンドを作る'), arg: tr('what you want', 'やりたいこと'), run: cmdAiCmd },
    { name: 'ailog', alias: ['logtriage', 'triage'], hidden: true, about: tr("AI: triage the selected log (:ai log)", 'AI: 選択したログを診断する（:ai log）'), run: cmdAiLog },
    // The argument is optional now that this opens a conversation rather than
    // asking one question: `:ai` on its own is cian-tui's `new_ai_chat`, an
    // empty window with the caret in it. It was required, so `:ai` stopped to
    // demand a question before it would show you the place to type one.
 // **AI の入口は2語**。`:ai` が引数で振り分け、`:aicmd` だけは
    // 別に残る（シェル向けで、答えが会話ではなく一行のコマンドだから）。
    // 古い名前（`:aierror` `:aidiff` `:ailog` `:aicommit`）は通るが一覧には
    // 出さない。説明が「ローカルモデル」だったのは誤りで、既定は社内の endpoint である。
    { name: 'ai', alias: ['chat'], needsAi: true, about: tr("AI: ask. :ai commit / error / diff / log for what is on screen", 'AI: 訊く。:ai commit / error / diff / log で画面のものを渡す'), arg: tr('what to ask, or commit / error / diff / log', '訊きたいこと、または commit / error / diff / log'), optional: true, run: cmdAi },
    // Not `explain`: that word is cian-tui's `:aierror` (commands.rs:327), and
    // having it mean "explain the diff" here made one name do two jobs.
    { name: 'aidiff', alias: ['explaindiff'], hidden: true, about: tr("AI: explain the diff on screen (:ai diff)", 'AI: 表示中の差分を説明する（:ai diff）'), run: cmdAiDiff },
    { name: 'office', about: tr("open the cloud copy of an Office document", 'Office 文書のクラウド側を開く'), run: () => cmdOffice('office') },
    { name: 'officelink', about: tr("write a .url to the cloud copy (this is the one to paste in a mail)", 'クラウド側への .url を作る（メールに貼るのはこれ）'), run: () => cmdOffice('officelink') },
    // `:source` はここにある。端末版がその意味で持っている語で、ウィンドウ版では
 // Markdown のプレビューに付いていた（外した）。**消すだけ
    // では端末版で打てる語がウィンドウ版で死ぬ**ので、端末版の意味でこちらへ足す。
    { name: 'reload', alias: ['source'], about: tr("reload init.lua", 'init.lua を読み直す'), run: cmdReload },
    { name: 'key', about: tr("report each key as received (again stops)", '受け取ったキーをそのまま表示（もう一度で止める）'), run: toggleKeyEcho },
    { name: 'bookmark', about: tr("bookmark where you are", 'いまの場所を登録する'), arg: tr('name', '名前'), optional: true, run: cmdBookmark },
    { name: 'macro', about: tr("run a macro (also @)", 'マクロを実行（@ でも）'), run: cmdMacros },
    { name: 'sync', alias: ['broadcast'], about: tr("shell: type into every pane at once (also Ctrl+S)", 'シェル: 全ペインにシンクロ入力（Ctrl+S でも）'), run: cmdSync },
    { name: 'snip', alias: ['snippet'], about: tr("a saved command, to the shell (also Ctrl+Shift+Enter)", '保存したコマンドをシェルへ（Ctrl+Shift+Enter でも）'), run: cmdSnippets },
    { name: 'sessionlog', about: tr("record the shell to a file, or stop", 'シェルの記録をファイルに保存する／止める'), run: cmdShellLog },
    { name: 'shellname', alias: ['tabname'], about: tr("name this shell tab (double-clicking the tab does it too)", 'このシェルタブに名前を付ける（タブを二度押しでも）'), arg: tr('name', '名前'), optional: true, run: cmdShellName },
    { name: 'zoom', about: tr("zoom whichever surface has the keys, and back (also F12)", 'いま選んでいる枠を広げる／戻す（F12 でも）'), run: zoomFocused },
    { name: 'df', about: tr("free space on the disk", 'ディスクの空き容量'), run: cmdDf },
    { name: 'wc', about: tr("lines / words / bytes", '行／単語／バイト数'), run: cmdWc },
    { name: 'head', about: tr("the first lines (:head -n 20)", '先頭だけ見る（:head -n 20）'), arg: tr('-n count', '-n 数'), optional: true, run: (a) => cmdPeek(a, false) },
    { name: 'tail', about: tr("the last lines (:tail -n 20)", '末尾だけ見る（:tail -n 20）'), arg: tr('-n count', '-n 数'), optional: true, run: (a) => cmdPeek(a, true) },
    { name: 'recent', alias: ['oldfiles'], about: tr("recently-opened files", '最近開いたファイル'), run: cmdRecent },
    { name: 'version', alias: ['about'], about: tr("the version, and where it lives", '版と居場所'), run: cmdVersion },
    { name: 'jump', about: tr("jump to a bookmark or somewhere you have been (also Z)", '登録した場所と履歴へ飛ぶ（Z でも）'), run: cmdJump },
    { name: 'palette', about: tr("every command (also C)", 'コマンド一覧（C でも）'), run: openPalette },
    { name: 'markall', alias: ['selectall'], about: tr("mark everything (also Ctrl+A)", '全部マーク（Ctrl+A でも）'), run: () => mark(true) },
    { name: 'rename', alias: ['ren'], about: tr("rename (also r)", 'リネーム（r でも）'), run: rename },
    { name: 'files', alias: ['finder'], about: tr("fuzzy-find a file below here (also //)", 'この下のファイルをあいまい検索（// でも）'), run: openFinder },
    { name: 'where', alias: ['config'], about: tr("where cian reads and writes its config", 'cian が読み書きする設定ファイルの場所'), run: cmdWhere },
    // 設定画面である。**開き口は右クリックと Shift+Enter のメニュー**で、これは
    // その名前を知っている人のための近道である（`:` を使う人はいる）。
    { name: 'settings', alias: ['prefs'], about: tr("the settings screen (also right-click / Shift+Enter)", '設定画面（右クリック / Shift+Enter でも）'), run: openSettings },
    // 同じく `:select`。cian の語彙では「選択」はマークのこと。
    { name: 'mark', alias: ['select'], about: tr("mark by wildcard (:mark *.rs)", 'ワイルドカードでマーク（:mark *.rs）'), arg: tr('pattern', 'パターン'), run: (a) => cmdMarkGlob(a, true) },
    { name: 'unmark', alias: ['deselect'], about: tr("unmark by wildcard", 'ワイルドカードでマークを外す'), arg: tr('pattern', 'パターン'), run: (a) => cmdMarkGlob(a, false) },
    { name: 'copyto', about: tr("copy to a named place", '指定した場所へコピー'), arg: tr('where to', '行き先'), run: (a) => cmdTo('copyto', a) },
  ];
}

// `:` で打てるコマンドの後半を返す。
function buildCommandsSecond() {
  return [
    { name: 'moveto', about: tr("move to a named place", '指定した場所へ移動'), arg: tr('where to', '行き先'), run: (a) => cmdTo('moveto', a) },
    { name: 'revealos', alias: ['showinfinder'], about: tr("reveal in Finder / Explorer", 'Finder / エクスプローラで表示'), run: cmdRevealOs },
    { name: 'edit', alias: ['e'], about: tr("open in the external editor ($EDITOR)", '外部エディタで開く（$EDITOR）'), run: cmdEditExternal },
    { name: 'vi', alias: ['vim', 'nvim'], about: tr("open the file in that editor, in a shell tab of its own", 'そのエディタを新しいシェルタブで開く'), run: cmdEditorTab },
    { name: 'notepad', alias: ['editstyle', 'vimkey'], about: tr("editor keys: :notepad vim / notepad", 'エディタのキー操作: :notepad vim / notepad'), arg: 'vim / notepad', optional: true, run: cmdEditStyle },
    { name: 'new', alias: ['scratch'], about: tr("a scratch buffer (:w gives it a name)", '下書きを開く（:w で名前を付けて保存）'), run: cmdScratch },
    { name: 'limit', alias: ['speed', 'ratelimit'], about: tr("cap the transfer rate. :limit 2m / 500k / off", '転送の速さの上限。:limit 2m / 500k / off'), arg: '2m / 500k / off', optional: true, run: cmdLimit },
    { name: 'summary', alias: ['summarize', 'summarise'], about: tr("AI: summarise the open file", 'AI: 開いているファイルを要約'), run: cmdSummary },
    { name: 'aicommit', alias: ['commitmsg'], hidden: true, about: tr("AI: a commit message from the staged diff (:ai commit)", 'AI: ステージ済みの差分からコミットメッセージを作る（:ai commit）'), run: cmdAiCommit },
 // 一語で両方。どちらのリポジトリかはディレクトリが知っている。
    { name: 'commit', alias: ['svncommit'], about: tr("commit. git records it here, svn sends it to the server", 'コミット。git は手元に、svn はサーバに届きます'), run: cmdCommit },
    { name: 'aierror', alias: ['explain'], hidden: true, about: tr("AI: explain the shell's last error (:ai error)", 'AI: シェルの直近のエラーを説明する（:ai error）'), run: cmdAiError },
    { name: 'ime', alias: ['inputmethod'], about: tr("input method. off in vim's normal mode (cian.ime)", 'IME 連携。vim のノーマルモードで自動オフ（cian.ime）'), run: cmdIme },
    { name: 'blame', about: tr("who last changed each line of the open file", '各行を最後に変えた人（開いているファイル）'), run: cmdBlame },
    { name: 'enc', alias: ['encoding'], about: tr("re-read the open file under another encoding", '開いているファイルの文字コードを変えて読み直す'), arg: 'utf8 / sjis / utf16le / utf16be', optional: true, run: cmdEncoding },
    { name: 'ws', about: tr("show or hide tabs, trailing spaces and the rest", 'タブ・行末の空白などを見せる／隠す'), run: toggleWs },
    { name: 'ruler', alias: ['cross'], about: tr("show or hide the column ruler", '桁の目盛りを出す／消す'), run: toggleRuler },
    { name: 's', about: tr("replace in the open file, s/old/new/g", '開いているファイルを置換 s/古い/新しい/g'), arg: 's/…/…/', run: cmdSubstitute },
    { name: 'g', about: tr("delete the matching lines (:g/re/d)", '一致した行を削除（:g/re/d）'), arg: tr('regex', '正規表現'), run: (a) => cmdLineFilter(a, false) },
    { name: 'v', about: tr("keep only the matching lines (:v/re/d)", '一致した行だけ残す（:v/re/d）'), arg: tr('regex', '正規表現'), run: (a) => cmdLineFilter(a, true) },
    { name: 'combine', alias: ['join'], about: tr("join the next line (:combine 3 for three; :combine! without a space)", '次の行を連結（:combine 3 で3行、:combine! は空白なし）'), arg: tr('how many lines', '行数'), optional: true, run: cmdCombine },
    { name: 'theme', alias: ['colorscheme', 'colourscheme'], about: tr("twenty-one palettes. choosing one dresses the window (also in T\u2019s menu)", '配色 21 種。選ぶとその場で変わります（T のメニューにも）'), arg: tr('name', '名前'), optional: true, run: cmdTheme },
    { name: 'redraw', alias: ['refresh!'], about: tr("redraw the screen", '画面を描き直す'), run: () => { draw('left'); draw('right'); say(tr('redrawn', '描き直しました')); } },
    { name: 'preview', about: tr("follow the cursor and show what it is on (again stops)", 'カーソルのファイルを追って表示（もう一度で止める）'), run: togglePreview },
    // cian-tui's `:mermaid` opens the file's diagrams in a browser. The window
    // draws them in the preview, but the browser is still the place you go to
    // make one big enough to read — so the verb exists here too, and does the
    // same thing.
    { name: 'mermaid', alias: ['diagram'], about: tr("draw the mermaid diagrams (:mermaid! for a browser)", 'mermaid 図を描く（:mermaid! でブラウザ）'), run: (a, as_) => (as_ === 'mermaid!' ? cmdMermaidOut() : cmdMermaid()), alias: ['mermaid!'] },
 // **`:source` は外した**。端末版ではそれが init.lua の
    // 読み直しで、設定を直して `:source` と打った人にここで Markdown が
    // 組まれるのは、同じ語が前端で別の機能を指す `:history` と同じ形である。
    { name: 'render', about: tr("set the Markdown (also Ctrl+E)", 'Markdown を組んで表示（Ctrl+E でも）'), run: togglePreview2 },
    { name: 'queue', about: tr("what is running, and how to stop it", '実行中の操作を見る・止める'), run: cmdQueue },
    { name: 'tab', about: tr("a new tab (also t / F9)", '新しいタブ（t / F9 でも）'), run: () => tabNew() },
    { name: 'tabclose', about: tr("close the tab (also w / F10)", 'タブを閉じる（w / F10 でも）'), run: () => tabClose() },
    // The short ones the terminal build has, spelled the same way. A person who
    // knows `:mkdir -p` should not have to find out that this one is different.
    { name: 'mkdir', alias: ['md'], about: tr("make a folder (:mkdir -p a/b/c)", 'ディレクトリを作る（:mkdir -p a/b/c）'), arg: tr('name', '名前'), run: cmdMkdir },
    { name: 'touch', about: tr("no name: stamp the selection with now. a name: make that file", '名前なし: 選択の日時をいまに。名前あり: そのファイルを作る'), arg: tr('name (leave it out to stamp the selection)', '名前（省略すると選択の日時を更新）'), optional: true, run: cmdTouch },
    { name: 'cp', alias: ['copy'], about: tr("copy. to the other pane with no argument, or :cp <where>", 'コピー。引数なしで反対ペインへ、:cp <行き先> でそこへ'), arg: tr('where to', '行き先'), optional: true, run: (a) => a ? cmdTo('copyto', a) : operate('copy') },
    { name: 'mv', alias: ['move'], about: tr("move. to the other pane with no argument, or :mv <where>", '移動。引数なしで反対ペインへ、:mv <行き先> でそこへ'), arg: tr('where to', '行き先'), optional: true, run: (a) => a ? cmdTo('moveto', a) : operate('move') },
    { name: 'rm', alias: ['del', 'delete'], about: tr("delete (to the trash)", '削除（ゴミ箱へ）'), run: () => operate('delete') },
    { name: 'pwd', about: tr("show this folder and put it on the clipboard", 'いまの場所を表示してクリップボードへ'), run: cmdPwd },
    { name: 'ls', alias: ['dir'], about: tr("reload (:ls -a toggles the dotfiles)", '読み直す（:ls -a で隠しファイル切替）'), run: cmdLs },
    { name: 'q', alias: ['quit'], about: tr("quit (it asks)", '閉じる（確認します）'), run: cmdQuit },
    { name: 'each', about: tr("a command per marked file. {} is the path", 'マーク各ファイルにコマンド。{} がパス'), arg: tr('command', 'コマンド'), run: cmdEach },
    { name: 'nobom', alias: ['stripbom'], about: tr("strip UTF-8 BOMs (UTF-16 is left alone)", 'UTF-8 BOM を除去（UTF-16 は触らない）'), run: cmdNoBom },
    { name: 'renamelist', about: tr("rename by editing the list of names", '名前の一覧を編集してリネーム'), run: cmdRenameList },
    { name: 'outline', about: tr("the headings of the open file", '開いているファイルの見出し一覧'), run: cmdOutline },
    { name: 'sort', about: tr("sort the lines of the open file", '開いているファイルの行をソート'), run: () => textOp('sort') },
    { name: 'rsort', about: tr("sort the lines in reverse", '行を逆順ソート'), run: () => textOp('rsort') },
    { name: 'uniq', about: tr("drop duplicate lines", '重複行を落とす'), run: () => textOp('uniq') },
    { name: 'han', about: tr("full-width ASCII \u2192 half-width", '全角ASCII → 半角'), run: () => textOp('han') },
    { name: 'zen', about: tr("half-width kana \u2192 full-width", '半角カナ → 全角'), run: () => textOp('zen') },
    { name: 'expand', about: tr("leading tabs \u2192 spaces", '行頭のタブ → スペース'), run: () => textOp('expand') },
    { name: 'unexpand', about: tr("leading spaces \u2192 tabs", '行頭のスペース → タブ'), run: () => textOp('unexpand') },
    { name: 'reindent', about: tr("re-indent to a consistent step", 'インデントを揃える'), run: () => textOp('reindent') },
    { name: 'lf', about: tr("line endings to LF", '改行を LF にする'), run: () => setEol('lf') },
    // 端末版のビューアが `cr` を持っている（Eol::Cr）。CRLF とは別の改行で、
    // 別名にすると「CR にしたつもりで CRLF になる」が起きる。
    { name: 'cr', about: tr("line endings to CR (old Mac)", '改行を CR にする（古い Mac）'), run: () => setEol('cr') },
    { name: 'crlf', about: tr("line endings to CRLF", '改行を CRLF にする'), run: () => setEol('crlf') },
    { name: 'update', alias: ['svnupdate'], about: tr("svn update the working copy. svn only", 'svn update で作業コピーを更新。svn のみ'), run: () => cmdSvn('update') },
    { name: 'resolve', alias: ['svnresolve'], about: tr("svn resolve --accept working. svn only", 'svn resolve --accept working。svn のみ'), run: () => cmdSvn('resolve') },
 // **`:select` は外した**。端末版ではマーク（`:mark` の別名）で、
    // cian の語彙では「選択」はビジュアル選択ではなくマークのこと。
    { name: 'visual', about: tr("visual selection (also v)", 'ビジュアル選択（v でも）'), run: startVisual },
    // `:back` is cian-tui's name for the history popup (commands.rs:248), not
    // for stepping one directory back — that is Alt+← and `:cd -`, as it is
    // there. The two builds had the same word doing two different things.
    { name: 'back', alias: ['history'], about: tr("this pane's directory history", 'このペインの移動履歴'), run: cmdHistory },
    { name: 'forward', about: tr("forward, one directory", 'ひとつ先のディレクトリへ'), run: () => step('forward') },

    { name: 'cd', alias: ['goto'], about: tr(":cd <path> / :cd .. / :cd - / :cd ~", ':cd <パス> / :cd .. / :cd - / :cd ~'), arg: tr('path', 'パス'), run: cmdCd },
    { name: 'mirror', about: tr("the other pane makes the same move", '反対のペインが同じ動きをする'), run: cmdMirror },
    // AFXW のマスク。`/` の絞り込みと違って、ディレクトリを移っても残り続ける。
    { name: 'mask', about: tr("a standing filter that follows you: :mask *.log", '付けたまま歩くフィルタ: :mask *.log'), arg: tr('*.log, or /regex/ (empty takes it off)', '*.log か /正規表現/（省略で解除）'), optional: true, run: cmdMask },
    { name: 'hidden', about: tr("show / hide dotfiles", '隠しファイルの表示切替'), run: toggleHidden },
    { name: 'refresh', alias: ['rescan'], about: tr("reload", '読み直す'), run: reread },
    { name: 'undo', about: tr("undo the last operation", '直前の操作を取り消す'), run: undo },
    // Two commands, not one alias for both: cian-tui's `:menu` is the
    // right-click menu and `:toggle` is the switches (commands.rs:164/219).
    // Here they were aliases of each other, both landing on the switches — so
    // `:menu` opened something else entirely.
    { name: 'menu', about: tr("the right-click menu", '右クリックメニュー'), run: () => openMenu(CONTEXT) },
    { name: 'toggle', about: tr("the switches menu (T)", 'トグル（T）'), run: () => openMenu(TOGGLES) },
    { name: 'help', alias: ['h', 'man'], about: tr("the key manual", 'キー一覧'), run: openHelp },
  ];
}

/// `:q` — with the question, as the terminal build asks it. A window's ✕
/// button exists, so anyone typing :q is a person whose hands close things
/// by keyboard — and a typo away from :w.
/// `:cd`, the four ways the terminal build spells it. `-` is the previous
/// directory — the pane's own history already remembers it, so it is `back`
/// by another name. `~` and relatives resolve in the engine, against the
/// pane rather than against wherever the engine process was started.
async function cmdCd(dest) {
    if (dest.trim() === '-') { await step('back'); return; }
    await goToPath(dest.trim());
}

/// `q` / `:q` — 終わる。
///
/// **`q` が何にも割り当てられていなかった。** `:q` はあったが、端末版は
/// 一覧の `q` で終了の確認を出す（`start_quit_confirm`、keys.rs:2350）。
/// 押して何も起きないキーは、無いキーより悪い。
///
/// 訊くのは端末版と同じである。シェルで何か動いているかもしれない、というのが
/// 訊く理由なので、それを言う。
async function cmdQuit() {
    if (!await confirm(tr('Quit cian', 'cian を終了します'),
        term.on ? tr('anything running in the shell ends', 'シェルで動いているものは終わります') : '')) {
        say(tr('stopped', 'やめました'));
        return;
    }
    window.close();
}

async function cmdMkdir(spec) {
    // `-p a/b/c` makes the whole chain; without it, one directory here.
    const deep = /^-p\s+/.test(spec);
    const name = spec.replace(/^-p\s+/, '').trim();
    if (!name) { say(tr('no name given', '名前がありません'), true); return; }
    const r = await ask('create', { pane: state.focus, name, dir: true, deep });
    if (!r) return;
    state[state.focus] = r.pane ?? r;
    draw(state.focus);
    say(tr(`created ${name}`, `${name} を作りました`));
}

/// `:touch` — `touch(1)` の二つの半分を、名前の有無で分ける。
///
/// **名前なし: 選んでいるもの（マーク、無ければカーソル）の日時をいまにする。**
/// **名前あり: そのファイルを作る。** 後者だけでは、選択に新しい日時を
/// 打つ手段が無い。
/// `:mirror` — 反対のペインが同じ動きをする。
///
/// 入り切りだけがここの仕事であり、**追随はエンジンが行う**（両方のペインを
/// 持っているのは向こうで、`ask` が `mirrored` を受け取って描き直す）。
async function cmdMirror() {
    const r = await ask('mirror', {});
    if (!r) return;
    mirrorOn = r.on;
    drawStatus();
    say(r.on
        ? tr('mirror on. the other pane makes the same move', 'ミラー オン。反対のペインが同じ動きをします')
        : tr('mirror off', 'ミラー オフ'));
}

/// `:mask *.log` — 付けたまま歩くフィルタ。引数なしで解除する。
async function cmdMask(spec) {
    const text = (spec || '').trim();
    const was = state[state.focus].mask || '';
    const r = await ask('mask', { pane: state.focus, text });
    if (!r) return;
    state[state.focus] = r;
    draw(state.focus);
    if (!text) {
        say(was
            ? tr(`mask off (was ${was})`, `マスクを外しました（${was}）`)
            : tr('usage: :mask *.log   (no mask is set)', '使い方: :mask *.log   （いまマスクはありません）'));
        return;
    }
    const n = r.entries.filter((e) => !e.parent).length;
    say(tr(`mask ${text}. ${n} shown`, `マスク ${text}。${n} 件`));
}

async function cmdTouch(name) {
    if (!name) {
        const r = await ask('touchnow', { pane: state.focus });
        if (!r) return;
        await reread();
        say(tr(`timestamp on ${r.changed} item(s)`, `${r.changed} 件の日時を更新しました`));
        return;
    }
    const r = await ask('create', { pane: state.focus, name, dir: false, touch: true });
    if (!r) return;
    state[state.focus] = r.pane ?? r;
    draw(state.focus);
    say(tr(`created ${name}`, `${name} を作りました`));
}

async function cmdPwd() {
    const cwd = state[state.focus].cwd;
    await navigator.clipboard.writeText(cwd);
    say(tr(`${cwd}. on the clipboard`, `${cwd} をクリップボードへ`));
}

async function cmdLs(arg) {
    if (/-a/.test(arg || '')) { await toggleHidden(); return; }
    await reread();
}

/// Where the grep results are, so the viewer can walk them.
///
/// Kept after the report closes: opening a hit and then stepping to the next
/// is the whole point of a grep, and it cannot be done from a screen that had
/// to be closed to open the file.
const hits = { list: [], at: -1, needle: '' };

/// `Ctrl+N` / `Ctrl+Shift+N` — the next or previous grep hit, opened and
/// scrolled to its line.
async function hopHit(step) {
    if (!hits.list.length) { say(tr('no grep results', 'grep の結果がありません'), true); return; }
    hits.at = (hits.at + step + hits.list.length) % hits.list.length;
    const h = hits.list[hits.at];
    if (!await landOn(h.path)) return;
    if (viewer.on) await closeView(false);
    await lookInside();
    if (viewer.ed && h.line) {
        viewer.ed.setPosition({ lineNumber: h.line, column: 1 });
        viewer.ed.revealLineInCenter(h.line);
    }
    say(`${hits.needle}   ${hits.at + 1} / ${hits.list.length}   ${h.path.split(/[\\/]/).pop()}`);
}

/// `:queue` — what is running, and a way to stop one without stopping the
/// rest. A file manager copying ten thousand files should be able to say which
/// ten thousand.
async function cmdQueue() {
    const r = await ask('queue', {});
    if (!r) return;
    if (!r.jobs.length) { say(tr('nothing is running', '動いている操作はありません')); return; }
    const verb = { copy: tr('copy', 'コピー'), move: tr('move', '移動'), delete: tr('delete', '削除') };
    const waiting = r.jobs.filter((j) => j.state === 'waiting').length;
    show(tr('Operation queue', '操作キュー'), waiting ? tr(`1 running, ${waiting} waiting`, `実行中 1 件、待ち ${waiting} 件`) : tr('1 running', '実行中 1 件'),
        r.jobs.map((j) => ({
            // The runner is marked, because "what is happening now" and "what
            // is about to" are different questions and the list answers both.
            n: j.state === 'running' ? '▶' : `#${j.op}`,
            label: tr(`${verb[j.kind] || j.kind}  ${j.total}`, `${verb[j.kind] || j.kind}  ${j.total} 件`),
            sub: j.stopping ? tr('stopping…', '止めています…')
                : j.state === 'waiting' ? tr(`waiting   ${j.dest || ''}`, `待機中   ${j.dest || ''}`) : (j.dest || ''),
            op: j.op,
        })), {
            foot: tr('x stop (or cancel, if it is waiting)   b leave it running   Esc close', 'x 中止（待機中なら取り消し）   b 動かしたまま閉じる   Esc 閉じる'),
            act: {
                x: async () => {
                    const row = report.rows[report.at];
                    if (!row) return;
                    await ask('cancel', { op: row.op });
                    say(tr(`stopping #${row.op}`, `#${row.op} を中止しています`));
                    closeReport();
                },
                // `b` puts it out of the way and leaves it running — the
                // terminal build's word for it. Nothing is cancelled; the
                // screen is. The bar goes with it, for the same reason.
                b: () => {
                    hideProg();
                    closeReport();
                    say(tr('it is still running (:queue comes back to it)', '操作は動いたままです（:queue で戻れます）'));
                },
            },
        });
}

/// `@` — the macros in `macro.lua`.
///
/// **A layout macro builds a grid of shell panes in the terminal build, and
/// there are no splits here yet — so each pane becomes a tab.** The shells,
/// their commands and their scripted steps all run; only the arrangement is
/// lost. Said out loud in the list rather than discovered.
async function cmdMacros() {
    const r = await ask('macros', {});
    if (!r) return;
    if (!r.macros.length) {
        say(tr(`no macros (${r.where || 'macro.lua'})`, `マクロがありません（${r.where || 'macro.lua'}）`));
        return;
    }
    show(tr('Macros', 'マクロ'), r.where || '', r.macros.map((m) => ({
        n: m.script ? tr('script', 'スクリプト') : tr(`${m.panes} panes`, `${m.panes}枚`),
        label: m.name,
        sub: m.script
            ? tr('Lua. it moves files and says what it did', 'Lua です。ファイルを操作して、結果を表示します')
            : tr('opened as tabs', 'タブとして開きます'),
        name: m.name,
        script: m.script,
    })), {
        foot: tr('Enter run   Esc close', 'Enter 実行   Esc 閉じる'),
        pick: async (row) => {
            closeReport();
            if (!term.on) await openShell();
            const done = await ask('macrorun', {
                pane: state.focus, name: row.name, ...shellSize(),
            });
            if (!done) return;
            // Two kinds behind one name. A layout macro hands back shell
            // panels; a script macro has already run and hands back what it
            // did — and it used to be refused outright, so half of anybody's
            // `macro.lua` worked and half said "not yet".
            if (done.script) {
                state.left = done.left;
                state.right = done.right;
                draw('left');
                draw('right');
                const lines = done.messages || [];
                if (done.error) {
                    // The error *and* whatever it managed to say first: a
                    // macro that stopped halfway has still done what it did.
                    show(tr(`${row.name}. stopped`, `${row.name} は途中で止まりました`),
                        done.error, lines.map((t) => ({ label: t })),
                        { foot: tr('Esc close', 'Esc 閉じる') });
                } else if (lines.length > 1) {
                    show(row.name, tr('what it did', '結果'),
                        lines.map((t) => ({ label: t })),
                        { foot: tr('Esc close', 'Esc 閉じる') });
                } else {
                    say(lines[0] || tr(`macro done: ${row.name}`, `マクロ完了: ${row.name}`));
                }
                return;
            }
            takeShell(done);
            setShellFocus(true);
            say(tr(`${done.name}. ${done.opened} panes opened as tabs`, `${done.name}. ${done.opened} 枚をタブで開きました`));
        },
    });
}

// ---- Tabs ----
//
// One list per side, and the active tab *is* that pane. A tab opens where you
// are standing, which is what makes it useful: the reason to open one is
// nearly always "keep this, and go somewhere else for a moment".

async function tabNew() {
    const which = state.focus;
    // Asked, as cian-tui asks (`ask_new_tab`, actions.rs:2793): a tab opens
    // silently, looks like the pane it came from, and nobody notices one has
    // appeared until there are several. One keystroke, and the tab is
    // something that was decided rather than something that happened.
    if (!await confirm(tr('New tab', '新しいタブ'), tr('Open another tab in this pane?', 'このペインにタブをもう一つ開きますか？'))) return;
    const pane = await ask('tabnew', { pane: which });
    if (!pane) return;
    state[which] = pane;
    draw(which);
    say(tr(`tab ${pane.tab + 1} / ${pane.tabs.length}`, `タブ ${pane.tab + 1} / ${pane.tabs.length}`));
}

async function tabClose(ask_first = false) {
    const which = state.focus;
    if (ask_first && !await confirm(tr('Close this tab', 'このタブを閉じます'), state[which].cwd)) {
        say(tr('stopped', 'やめました'));
        return;
    }
    const pane = await ask('tabclose', { pane: which });
    if (!pane) return;
    state[which] = pane;
    draw(which);
    say(pane.cwd);
}

async function goTab(which, how) {
    const pane = await ask('tabgo', { pane: which, ...how });
    if (!pane) return;
    state[which] = pane;
    state.focus = which;
    draw('left');
    draw('right');
    say(pane.cwd);
}

/// `s` — the folders worth going back to.
///
/// The terminal build's own `shortcuts.lua`, read and written through the same
/// renderer. A second bookmark list would be the worst kind of two-programs
/// problem: which folders you had saved would depend on which one you saved
/// them from.
/// `s` — the bookmarks, and the keys that change them.
///
/// cian-tui edits them from this very popup (`a` add, `A` add a folder, `d`
/// delete, `r` rename, `p` copy the target) and the window could only read
/// the list and jump. Same letters, same file — `shortcuts.lua`, which both
/// builds read, so a bookmark made in one is there in the other.
/// Which folder of the bookmarks is open, as a list of row names.
///
/// cian-tui shows one level at a time and walks into a folder on Enter
/// (keys.rs, over `sc_level(entries, path)`). The window laid the whole tree
/// out flat and put two spaces of indent in front of each name to suggest the
/// nesting — so a folder was permanently open, and the path in the second
/// column inherited the indent and sat at a margin of its own.
let scPath = [];

// エンジンが深さ優先で返したショートカットの行 rows を階層に組み直し、開いていた階層（scPath）の中身を返す。
// 開いていたまとめが改名・削除で無くなった場合は、無くなった階層から先を閉じる。
function shortcutLevel(rows) {
    const roots = [];
    const stack = [{ kids: roots, depth: -1 }];
    for (const x of rows) {
        while (stack.length > 1 && stack[stack.length - 1].depth >= x.depth) stack.pop();
        const node = { ...x, kids: x.group ? [] : null };
        stack[stack.length - 1].kids.push(node);
        if (x.group) stack.push({ kids: node.kids, depth: x.depth });
    }
    let here = roots;
    const open = [];
    for (const name of scPath) {
        const found = here.find((n) => n.group && n.name === name);
        if (!found) break;
        open.push(name);
        here = found.kids;
    }
    scPath = open;
    return here;
}

/// `s` — the bookmarks.
///
/// `keepLevel` is for the calls this function makes to itself: walking into a
/// group, and re-reading the list after an edit, both want the level they are
/// already standing in. **Opening it from the key does not.** `scPath` is
/// module state, so making a group, walking into it and closing the popup
/// left the path set — and the next `s` opened *inside that group*, with a
/// 戻る row as the only clue that there was anything above it. A bookmark list
/// that does not open at the top is a bookmark list you have to navigate out
/// of before you can use it.
async function cmdShortcuts(keepLevel = false) {
    if (!keepLevel) scPath = [];
    const r = await ask('shortcuts', {});
    if (!r) return;
    const here = shortcutLevel(r.rows);

    const rows = here.map((x) => ({
        n: x.group ? '▸' : '',
        label: x.name,
        sub: x.group ? tr(`${x.kids.length} items`, `${x.kids.length} 件`) : (x.target || ''),
        target: x.target,
        at: x.at,
        group: x.group,
        plain: x.name,
    }));
    if (scPath.length) {
        rows.unshift({ n: '◂', label: tr('back', '戻る'), sub: scPath.join(' / '), up: true, plain: '' });
    }
    // Even with nothing in it: `a` has to have somewhere to be pressed.
    const edit = async (params, done) => {
        const res = await ask('shortcutedit', params);
        if (!res) return;
        say(res.said);
        if (done) done();
        closeReport();
        cmdShortcuts(true);
    };
    show(tr('Shortcuts', 'ショートカット') + (scPath.length ? ` / ${scPath.join(' / ')}` : ''),
        rows.length ? (r.where || '') : tr('nothing bookmarked yet', '登録がありません'), rows, {
        // The paths line up under each other; a column you read down has to
        // start in the same place on every row.
        align: true,
        foot: tr('Enter open / go   a add   A group   r rename   d delete   p path   Esc close', 'Enter 開く／そこへ   a 追加   A まとめる   r 名前   d 削除   p パス   Esc 閉じる'),
        // Enter on a folder walks into it, as the terminal build's does; on a
        // bookmark it goes there. Nothing else opens a level, so a folder that
        // is not entered stays shut.
        pick: (row) => {
            if (row.up) { scPath.pop(); closeReport(); cmdShortcuts(true); return; }
            if (row.group) { scPath.push(row.plain); closeReport(); cmdShortcuts(true); return; }
            if (row.target) { closeReport(); revealPath(row.target, true); }
        },
        act: {
            a: async () => {
                const name = await askFor(tr('a name for this place', 'ここを登録する名前'), state[state.focus].cwd.split(/[\\/]/).pop() || '');
                if (name === null) return;
                const made = await ask('bookmark', { pane: state.focus, name: name.trim() });
                if (!made) return;
                say(tr(`bookmarked ${made.name}`, `${made.name} を登録しました`));
                closeReport();
                cmdShortcuts(true);
            },
            A: async () => {
                const name = await askFor(tr('a name for the group', 'まとめの名前'), '');
                if (name === null || !name.trim()) return;
                await edit({ do: 'group', value: name.trim() });
            },
            r: async () => {
                const row = report.rows[report.at];
                if (!row) return;
                const name = await askFor(tr('a new name', '新しい名前'), row.plain);
                if (name === null || !name.trim()) return;
                await edit({ do: 'rename', at: row.at, value: name.trim() });
            },
            d: async () => {
                const row = report.rows[report.at];
                if (!row) return;
                // Asked, like everything else that loses something. A folder
                // takes its contents with it, and that is worth saying.
                const ok = await confirm(
                    row.group ? tr(`delete ${row.plain} and everything in it`, `${row.plain} を中身ごと削除`) : tr(`delete ${row.plain}`, `${row.plain} を削除`),
                    row.target || '',
                );
                if (!ok) return;
                await edit({ do: 'delete', at: row.at });
            },
            p: async () => {
                const row = report.rows[report.at];
                if (!row || !row.target) return;
                await navigator.clipboard.writeText(row.target);
                say(tr(`${row.target} copied`, `${row.target} をコピー`));
            },
        },
    });
}

async function cmdBookmark(name) {
    const r = await ask('bookmark', { pane: state.focus, name });
    if (!r) return;
    say(tr(`bookmarked ${r.name}`, `${r.name} を登録しました`));
}

// ---- The AI, where a site has configured one ----
//
// The prompts live in the engine, word for word the terminal build's. Two
// front ends asking the same model differently would give two different
// answers to the same question, which is the kind of difference nobody can
// debug.

/// `:aicmd` — a description in, a command out, into the shell's prompt but
/// **not run**. A model that guesses wrong is a model that guesses wrong; the
/// person presses Enter, not the program.
/// What to do with the answer when it arrives. The engine runs the model on a
/// worker — it waits on a python process talking to somebody else's network —
/// so this is a question asked and an answer heard, not a call.
let aiWaiting = null;

/// 右クリックから選んだときは、**やりたいことを先に訊く。**
///
/// メニューの行は `cmdAiCmd('')` を呼んでいて、エンジンが「やりたいことを
/// 書くこと」と断る一行が状態行に出るだけだった。ダイアログが開かないので、
/// 選んでも**何も起きないように見える**。
/// 端末版は同じ項目で入力ダイアログを開く（`MenuItem::AiShellCmd` →
/// `start_ai_shell_prompt`）。`:aicmd` はパレットでも引数が必須で、
/// 引数を省ける `:ai` とはそこが違う。
async function promptAiCmd() {
    const what = await askFor(
        tr("describe what you want to do", 'やりたいことを説明してください'),
        '',
        { hint: tr("what you want", 'やりたいこと'), note: ':aicmd', wide: true },
    );
    if (what === null) return;
    if (!what.trim()) { say(tr("nothing to describe", 'やりたいことが空です'), true); return; }
    await cmdAiCmd(what.trim());
}

async function cmdAiCmd(want) {
    const r = await ask('ai', { pane: state.focus, what: 'cmd', text: want });
    if (!r) return;
    say(tr('thinking…', '考えています…'));
    aiWaiting = async (answer) => {
        // Shown before it is put anywhere. It was typed straight into the
        // shell prompt — never run, which is the important half — but
        // cian-tui asks first (AiShellConfirm), and a command you did not ask
        // to see sitting on your prompt is a command you might Enter on
        // reflex.
        const line = answer.trim().split('\n')[0].replace(/^[$#>]\s*/, '');
        if (!line) { say(tr('the answer came back empty', '返事が空でした'), true); return; }
        const ok = await confirm(tr('Put this command at the prompt?', 'このコマンドをプロンプトに置きますか'),
            tr(`${line}\n\nit is only placed; nothing is run`, `${line}\n\n置くだけで実行はしません`));
        if (!ok) { say(tr('stopped', 'やめました')); return; }
        if (!term.on) await openShell();
        await ask('shellinput', { text: line });
        setShellFocus(true);
        say(tr('Enter runs it, Ctrl+C throws it away. nothing has run', 'Enter で実行、Ctrl+C で捨てる。実行はしていません'));
    };
}

async function cmdAiLog() {
    const pane = state[state.focus];
    const name = pane.entries[pane.cursor]?.name || '';
    const r = await ask('ai', { pane: state.focus, what: 'log' });
    if (!r) return;
    openChat(tr('Triage this log', 'このログを診断'), tr(`Triage the log: ${name}`, `ログを診断: ${name}`));
    answerIntoChat();
}

/// `:ai <質問>` — 会話を開いて、質問を**打ち込む**。送らない。
///
/// 送るのは Enter を押したときである。何がこの機械から出ていくかを最後に見るのは
/// 確かめられるようにするためで、F3 の要約を鍵の後ろに置いてあるのと同じ理由である。
/// 端末版も同じ（`new_ai_chat_with`）。ここだけ即送信だと、同じ一行が前端に
/// よって「下書き」だったり「送信」だったりすることになる。
async function cmdAiAsk(question) {
    openChat(tr('Chat', 'チャット'));
    const q = (question || '').trim();
    if (q) {
        el.cIn.value = q;
        el.cIn.focus();
        // キャレットは末尾に。打ち足してから送れる。
        el.cIn.setSelectionRange(q.length, q.length);
    }
}

/// The three things a file open in front of you is usually wanted for —
/// cian-tui's `AiOverText` (ai.rs:476), prompt for prompt.
///
/// The window had one row here that pre-filled the command line with
/// `ai この選択を直して` and two that were a plain chat wearing a different
/// name. Same words on the menu, three different actions behind them.
/// A function, not a constant: the second half of each pair is a *title*, and
/// a title is words on a screen. See `sorts()` for what a `const` does to one.
function aiOverText() {
    return {
    writing: [
        'You are an editor. Improve the passage below: fix grammar and '
        + "typos, tighten wording, and keep the author's voice and "
        + 'language (answer in the language it is written in). Give the '
        + 'rewritten text first, then a short list of what you changed '
        + 'and why. Do not invent facts.',
        tr('Improve this writing', 'この文章を推敲'),
    ],
    command: [
        'You help an operator on RHEL/AIX. If the text below is a shell '
        + 'command, explain what it does, flag anything destructive, and '
        + 'suggest a safer or shorter form. If it is a description of a '
        + 'task, write the command that does it and explain each part. '
        + 'Plain text, no markdown headings.',
        tr('Explain / write this command', 'コマンドを説明・作成'),
    ],
    code: [
        'You review code. For the excerpt below: point out bugs, '
        + 'error handling that is missing, and anything that will not do '
        + 'what it looks like it does — most important first. Then give '
        + 'the corrected code. Say so plainly if you find nothing wrong.',
        tr('Review and fix this code', 'このコードを点検・修正'),
    ],
    };
}

/// `:mermaid` — the open file's diagrams, drawn here.
///
/// **cian-tui opens a browser because a terminal cannot draw a diagram.** That
/// is a workaround for a limitation this build does not have, and porting it
/// unchanged was porting the limitation: the window has been rendering these
/// inline in the Markdown preview all along. So `:mermaid` now shows the
/// diagrams — all of them, full width, nothing else — in the reading panel.
///
/// The browser is still worth having and is still one row away
/// (`:mermaid!` / `ブラウザで開く`): it is how a diagram gets printed, zoomed
/// past the window's width, or handed to somebody who does not have cian.
async function cmdMermaid() {
    if (!viewer.on || !viewer.ed) {
        say(tr('open a file first (F3)', '先にファイルを開いてください（F3）'), true);
        return;
    }
    // The engine's extractor, not a second one written here.
    const r = await ask('mermaid', { text: viewer.ed.getModel().getValue(), open: false });
    if (!r) return;
    const frag = document.createElement('div');
    for (const src of r.blocks) {
        const pre = document.createElement('pre');
        const code = document.createElement('code');
        code.className = 'language-mermaid';
        code.textContent = src;
        pre.append(code);
        frag.append(pre);
    }
    el.vRead.replaceChildren(frag);
    el.vRead.hidden = false;
    el.vBody.hidden = true;
    reading = true;
    await drawDiagrams();
    say(tr(`${r.blocks.length} mermaid. Ctrl+E or Esc for the source, :mermaid! for a browser`, `mermaid ${r.blocks.length} 件。Ctrl+E か Esc でソースへ、:mermaid! でブラウザ`));
}

/// `:mermaid!` — the same diagrams, in a browser.
///
/// For printing, for a diagram wider than the window, and for handing to
/// somebody without cian. Offline when `mermaid.min.js` sits beside the
/// config, exactly as cian-tui does it.
async function cmdMermaidOut() {
    if (!viewer.on || !viewer.ed) {
        say(tr('open a file first (F3)', '先にファイルを開いてください（F3）'), true);
        return;
    }
    const r = await ask('mermaid', { text: viewer.ed.getModel().getValue() });
    if (!r) return;
    say(tr(`opened ${r.blocks} mermaid block(s) in the browser (${r.offline ? 'offline' : 'via CDN'})`, `mermaid を ${r.blocks} 件ブラウザで開きました（${r.offline ? 'offline' : 'via CDN'}）`));
}

/// `:summary` — what this file is, for someone about to work on it.
///
/// cian-tui's `summarize_viewer` (ai.rs:303), prompt and bound alike. Unlike
/// the scans, this sends the file's **text** to the model, which is why it is
/// an explicit row rather than something the viewer does on opening.
async function cmdSummary() {
    if (!viewer.on || !viewer.ed) {
        say(tr('open a file first (F3)', '先にファイルを開いてください（F3）'), true);
        return;
    }
    const body = viewer.ed.getModel().getValue().slice(0, 24000);
    if (!body.trim()) { say(tr('nothing to summarise', '要約する対象がありません'), true); return; }
    const r = await ask('ai', {
        pane: state.focus, what: 'text',
        system: 'You summarise a file\'s contents for a developer. Give a '
            + 'short, plain-text summary: what it is, its purpose, and the key '
            + 'points or structure. Be concise; no preamble, no markdown headings.',
        text: body,
    });
    if (!r) return;
    openChat(
        tr('Summarise this file', 'このファイルを要約'),
        tr(`Summarise ${viewer.name}`, `${viewer.name} を要約`),
        body,
    );
    answerIntoChat();
}

async function cmdAiOverText(kind) {
    if (!viewer.on || !viewer.ed) {
        say(tr('open a file first (F3)', '先にファイルを開いてください（F3）'), true);
        return;
    }
    const [system, title] = aiOverText()[kind];
    // The selection when there is one, the file when there is not — which is
    // what cian-tui sends (`selected_text().unwrap_or(whole)`). A model has a
    // limit and a file may be larger than it; the head is the part that says
    // what the thing is.
    const model = viewer.ed.getModel();
    const sel = viewer.ed.getSelection();
    const text = (sel && !sel.isEmpty() ? model.getValueInRange(sel) : model.getValue()).slice(0, 16000);
    if (!text.trim()) {
        say(tr('there is nothing in it', '中身がありません'), true);
        return;
    }
    const r = await ask('ai', { pane: state.focus, what: 'text', system, text });
    if (!r) return;
    openChat(title, `${title} — ${viewer.name}`, text);
    answerIntoChat();
}

/// `:aidiff` — explain what is on the comparison screen.
///
/// Only from a comparison, because "explain the diff" with no diff up is a
/// question about nothing.
async function cmdAiDiff() {
    if (!report.on || !report.rows.length) {
        say(tr('compare something first, with =', '先に = で比較してください'), true);
        return;
    }
    const text = report.rows.map((x) => `${x.n || ''} ${x.label} ${x.sub || ''}`).join('\n');
    const r = await ask('ai', {
        pane: state.focus, what: 'text',
        system: 'You explain a diff to the person who is about to act on it. '
            + 'Say what changed and, where it is clear, why it matters. '
            + 'Be concise; plain text, no markdown headings.',
        text: text.slice(0, 16000),
    });
    if (!r) return;
    openChat(
        tr('The diff, explained', '差分の説明'),
        tr('Explain this diff', 'この差分を説明'),
        text.slice(0, 16000),
    );
    answerIntoChat();
}

async function cmdOffice(what) {
    const r = await ask(what, { pane: state.focus });
    if (!r) return;
    if (r.made) {
        state[state.focus] = r;
        draw(state.focus);
        say(tr(`created ${r.made}`, `${r.made} を作りました`));
        return;
    }
    say(tr(`opened ${r.opened} in the cloud`, `${r.opened} をクラウドで開きました`));
}

async function cmdReload() {
    const r = await ask('reload', {});
    if (!r) return;
    // Said plainly rather than "reloaded": some of init.lua is read once, at
    // startup, and claiming otherwise sends people looking for a bug.
    say(tr(`init.lua re-read (AI ${r.ai ? 'yes' : 'no'}, `, `init.lua を読み直しました（AI ${r.ai ? 'あり' : 'なし'}、`)
        + tr(`${r.sync_maps} sync maps, ${r.ssh_hosts} hosts). borders and the like need a restart`, `同期 ${r.sync_maps} 件、SSH ${r.ssh_hosts} 件）— 枠線などは再起動が要ります`));
}

/// `:key` — show what the window actually received.
///
/// The first thing to ask when a key "does nothing": did it arrive, and as
/// what? On this build it also answers whether a menu accelerator ate it,
/// which is a Windows-only failure invisible from a Mac.
const keyEcho = { on: false };

function toggleKeyEcho() {
    keyEcho.on = !keyEcho.on;
    say(keyEcho.on
        ? tr('key echo: each key is shown and nothing is run (Esc stops)', 'キー表示: 押したキーを出すだけで、何も実行しません（Esc で止める）')
        : tr('key echo stopped', 'キー表示を止めました'));
}

// ---- A server, in this pane ----
//
// Not a transfer dialog. The rows are rows, `Enter` walks into a directory,
// `..` climbs, and `c` across to the other pane is an upload or a download
// depending on which side you are standing on. That is the terminal build's
// arrangement, and the reason it is worth having at all: nothing new to learn.

/// `Shift+S` — the hosts init.lua declares, picked rather than typed.
///
/// Whether a password is stored comes over as a yes or a no; the password
/// itself never leaves the engine, which resolves it (or runs password_cmd)
/// at connect time.
/// The hosts from `init.lua`'s `cian.ssh`, as picker rows. Two callers wanted
/// the same list in the same shape and had a copy each.
function sshRows(hosts) {
    const rows = [];
    for (const h of hosts) {
        for (const u of h.users) {
            rows.push({
                // Which credential is configured, not merely that one is.
                // This said 鍵あり ("has a key") for a *password* — the one
                // word it could not mean.
                n: u.keyed ? tr('key', '鍵') : (u.stored ? tr('saved', '保存') : ''),
                label: `${u.name}@${h.name}`,
                sub: `${h.host}:${h.port}`,
                host: h.at,
                user: u.at,
                stored: u.stored,
                keyed: u.keyed,
                who: `${u.name}@${h.host}`,
            });
        }
    }
    return rows;
}

/// `:ssh` / Shift+S — **a shell on the far machine**, in the shell panel.
///
/// This used to open an SFTP listing in a pane, which is what `:sftp` is for.
/// The terminal build has always run `ssh user@host` in its shell here
/// (`App::ssh_connect`), so the same word did two different things depending
/// on which build you were in — and the window's answer was the one nobody
/// asked for: you press SSH接続 to get a prompt, not a file list.
async function cmdSshPicker() {
    const r = await ask('sshhosts', {});
    if (!r) return;
    if (!r.hosts.length) {
        say(tr('no hosts in init.lua’s cian.ssh', 'init.lua の cian.ssh にサーバがありません'), true);
        return;
    }
    const rows = sshRows(r.hosts);
    show('SSH', tr(`${rows.length} hosts (init.lua’s cian.ssh). opens a shell`, `${rows.length} 件（init.lua の cian.ssh）。シェルで開きます`), rows, {
        filter: true,
        hint: tr('type to narrow (host or user)', 'フィルタ（ホスト名・ユーザー）'),
        foot: tr('type to narrow   Enter connect   Esc close', 'フィルタ   Enter 接続   Esc 閉じる'),
        pick: async (row) => {
            closeReport();
            if (!term.on) await openShell();
            setShellFocus(true);
            const c = await ask('sshshell', { pane: state.focus, host: row.host, user: row.user, ...shellSize() });
            if (!c) return;
            takeShell(c);
            // Said, because a password is about to be typed by the program
            // rather than by the person, and that should never be a surprise.
            say(c.keyed
                ? tr(`→ ${c.who}`, `→ ${c.who}`)
                : tr(`→ ${c.who} (the password goes in when it is asked for)`, `→ ${c.who}（訊かれたらパスワードを送ります）`));
        },
    });
}

/// The connection being made right now, and the promise waiting on it.
///
/// One at a time: a second attempt abandons the first, the same way `aiWaiting`
/// does. The engine still finishes the one that was abandoned — it cannot be
/// called off mid-handshake — but nothing adopts it, so the pane is not
/// turned into a server's after the person has walked away.
let connectWaiting = null;

/// Ask for a connection and wait for the engine to finish making it.
///
/// **The handshake is not a reply.** The engine answers one request at a
/// time, so waiting for it inside the call froze the whole window for up to
/// twenty seconds — a sleeping host or a firewall that drops rather than
/// refuses is enough to spend all of it (所見 S4). The call now returns an
/// operation number, the answer arrives as a `connected` event, and
/// `connectdone` installs it. The shape handed back is the one the callers
/// already knew: a pane, or a request for a password.
async function connectThrough(pane, who, params) {
    const started = await ask('connect', params);
    if (!started) return null;
    // An engine that answered outright (a pane that does not exist, a host
    // with no name) has already said so.
    if (!started.connecting) return started;
    say(tr(`connecting to ${who}…`, `${who} に接続しています`));
    const ev = await new Promise((resolve) => {
        if (connectWaiting) connectWaiting.resolve(null);
        connectWaiting = { op: started.op, resolve };
    });
    if (!ev) return null;
    if (ev.need_password) return ev;
    if (ev.error) { say(ev.error, true); return null; }
    return ask('connectdone', { pane, op: started.op });
}

/// Connect `pane` to a picked host row, and hand back what `connect` answered.
///
/// **The password box came up for a login that did not need one.** A user with
/// `key = "~/.ssh/id_ed25519"` was asked anyway, because the window counted
/// only `password` / `password_cmd` as "something to log in with"; you pressed
/// Enter on an empty box and the key let you in. A box you learn to dismiss is
/// worse than no box — it teaches you to type past questions.
///
/// So: nothing configured, ask first. A key configured, do not — the engine
/// offers it before any password, which is what the README says and what `ssh`
/// itself does. The one moment the question is worth asking is *after* the key
/// comes back refused, and the engine says so in as many words rather than
/// failing, because the commonest reason is that this particular server has
/// never been given that key.
///
/// Both callers wanted this and had a copy each, one of which is how the retry
/// would have gone missing from the other.
async function connectPreset(pane, row) {
    const go = (password) => connectThrough(pane, row.who, {
        pane, preset_host: row.host, preset_user: row.user, password,
    });
    const askPass = () => askFor(
        tr(`password for ${row.who}`, `${row.who} のパスワード`), '', { secret: true });
    let password;
    if (!row.stored) {
        password = await askPass();
        if (password === null) return null;
    }
    let c = await go(password);
    if (!c || !c.need_password) return c;
    // Named, because *which* key was turned down is the thing you need in
    // order to fix it, and it is the only part of a key that is safe to show.
    say(tr(`the key ${c.key} was refused by ${c.who}`, `鍵 ${c.key} が ${c.who} に断られました`), true);
    password = await askPass();
    if (password === null) return null;
    c = await go(password);
    if (c && c.need_password) {
        // An empty box, twice. Say what the state is rather than leaving the
        // pane where it was with nothing said.
        say(tr(`no password given. ${row.who} is not connected`,
            `パスワードが空です。${row.who} には繋いでいません`), true);
        return null;
    }
    return c;
}

/// `:sftp` / `:remote` — **a server's files, in this pane.**
///
/// Offers what `init.lua` holds first. It went straight to a `user@host` box,
/// so a machine with five hosts configured made you type one of them out —
/// "init.lua でセットしているサーバの設定が有効にならなかった", which was
/// exactly right: the configuration was never consulted. F2 still takes one
/// by hand, for a host that is not in the file.
async function cmdSftpPicker() {
    const r = await ask('sshhosts', {});
    if (!r) return;
    if (!r.hosts.length) { await cmdConnect(); return; }
    const rows = sshRows(r.hosts);
    show('SFTP', tr(`${rows.length} hosts (init.lua’s cian.ssh)`, `${rows.length} 件（init.lua の cian.ssh）`), rows, {
        // A host list is long the moment there is more than a handful, and
        // cian-tui narrows it as you type.
        filter: true,
        hint: tr('type to narrow (host or user)', 'フィルタ（ホスト名・ユーザー）'),
        foot: tr('type to narrow   Enter connect   F2 type one   Esc close', 'フィルタ   Enter 接続   F2 手で入力   Esc 閉じる'),
        act: { F2: () => { closeReport(); cmdConnect(); } },
        pick: async (row) => {
            closeReport();
            const c = await connectPreset(state.focus, row);
            if (!c) return;
            state[state.focus] = c.pane;
            draw(state.focus);
            say(`${c.host}  ${c.path}`);
        },
    });
}

/// `転送 ▸` — send the marked files to a configured server, or fetch from one.
///
/// cian-tui's `SendMenu` picks a host and then opens a *modal* remote browser
/// to choose the far end. The window already browses a server in a pane, which
/// is the same journey in this build's own idiom and better: the far side is a
/// listing you can navigate, mark in and sort, not a dialog. So this connects
/// the **opposite** pane to the host and hands you back to `c`, which is the
/// key that already means "across" in both builds.
async function cmdSend(dir) {
    const here = state[state.focus];
    if (dir === 'up') {
        const rows = (here.entries || []).filter((r) => r.marked && !r.parent);
        const one = here.entries[here.cursor];
        if (!rows.length && (!one || one.parent)) {
            // Folders go too — `plan_upload` walks the tree — so this asks
            // for "something", as the terminal build now does.
            say(tr('choose something to upload', 'アップロードするものを選んでください'), true);
            return;
        }
    }
    const other = state.focus === 'left' ? 'right' : 'left';
    const r = await ask('sshhosts', {});
    if (!r) return;
    if (!r.hosts.length) {
        say(tr('no hosts in init.lua’s cian.ssh. :sftp takes one by hand', 'init.lua の cian.ssh にサーバがありません。:sftp で手入力できます'), true);
        return;
    }
    const rows = sshRows(r.hosts);
    show(dir === 'up' ? tr('Upload → server', 'アップロード → サーバ') : tr('Download ← server', 'ダウンロード ← サーバ'),
        tr(`${rows.length} hosts (init.lua’s cian.ssh). opening in the ${other === 'left' ? 'left' : 'right'} pane`, `${rows.length} 件（init.lua の cian.ssh）— ${other === 'left' ? '左' : '右'}のペインに開きます`),
        rows, {
            filter: true,
            hint: tr('type to narrow (host or user)', 'フィルタ（ホスト名・ユーザー）'),
            foot: tr('type to narrow   Enter connect   Esc close', 'フィルタ   Enter 接続   Esc 閉じる'),
            pick: async (row) => {
                closeReport();
                const c = await connectPreset(other, row);
                if (!c) return;
                state[other] = c.pane;
                draw(other);
                // Back to the key that already means "across". The far side is
                // a listing now, so the folder is chosen by walking to it.
                say(dir === 'up'
                    ? tr(`${c.host}  ${c.path}. walk to where it goes, then c`, `${c.host}  ${c.path}。送り先まで移動して c`)
                    : tr(`${c.host}  ${c.path}. mark what to fetch and press c there`, `${c.host}  ${c.path}。取ってくるものをマークして、そちらで c`));
            },
        });
}

async function cmdConnect() {
    const spec = await askFor('user@host[:port][:/path]', '');
    if (spec === null || !spec.trim()) return;
    const m = spec.trim().match(/^([^@]+)@([^:/]+)(?::(\d+))?(?::?(\/.*))?$/);
    if (!m) { say(tr('write it as user@host', 'user@host の形で書いてください'), true); return; }
    const [, user, host, port, path] = m;
    // Asked for, never stored. cian has nowhere to keep a password that would
    // be better than not keeping one.
    const password = await askFor(tr(`password for ${user}@${host}`, `${user}@${host} のパスワード`), '', { secret: true });
    if (password === null) return;
    const r = await connectThrough(state.focus, `${user}@${host}`, {
        pane: state.focus, user, host,
        port: port ? Number(port) : 22,
        path: path || '.',
        password,
    });
    if (!r) return;
    // A hand-typed connection sends no key, so this is all but unreachable —
    // said anyway, because a refusal nobody reports is the one that gets
    // read as "nothing happened".
    if (r.need_password) {
        say(tr(`the key ${r.key} was refused by ${r.who}`, `鍵 ${r.key} が ${r.who} に断られました`), true);
        return;
    }
    state[state.focus] = r.pane;
    draw(state.focus);
    say(`${r.host}  ${r.path}`);
}

async function cmdDisconnect() {
    const pane = await ask('disconnect', { pane: state.focus });
    if (!pane) return;
    state[state.focus] = pane;
    draw(state.focus);
    say(pane.cwd);
}

/// The same keys, over the network.
///
/// `a`, `A`, `r`, `d` behave as they do locally — the rows look the same, so
/// they should act the same. The one difference is said out loud rather than
/// discovered: a remote delete is a delete, because SFTP has no trash.
async function remoteOp(what) {
    const which = state.focus;
    const pane = state[which];
    let name;
    if (what === 'mkdir' || what === 'touch') {
        name = await askFor(what === 'mkdir' ? tr('name for the new folder', '新しいディレクトリの名前') : tr('name for the new file', '新しいファイルの名前'), '');
        if (name === null || !name) return;
    } else if (what === 'rename') {
        const row = pane.entries[pane.cursor];
        if (!row || row.parent) return;
        name = await askFor(tr(`a new name for ${row.name}`, `${row.name} の新しい名前`), row.name);
        if (name === null || !name) return;
    } else if (what === 'delete') {
        const marked = pane.entries.filter((x) => x.marked);
        const rows = marked.length ? marked : [pane.entries[pane.cursor]].filter((x) => x && !x.parent);
        if (!rows.length) { say(tr('nothing to work on', '対象がありません'), true); return; }
        if (!await confirm(
            tr(`Delete ${rows.length} from the server`, `${rows.length} 件をサーバから削除します`),
            tr('there is no trash there. this cannot be undone\n\n', 'ゴミ箱はありません。元に戻せません\n\n') + rows.map((x) => x.name).join('\n'),
        )) { say(tr('stopped', 'やめました')); return; }
    }
    const r = await ask('remoteop', { pane: which, what, name });
    if (!r) return;
    state[which] = r;
    draw(which);
    say(r.said);
}

async function remoteStep(opts) {
    const which = state.focus;
    const r = await ask('remotelist', { pane: which, ...opts });
    if (!r) return;
    state[which] = r.pane;
    draw(which);
    say(r.path);
}

async function uploadHeld() {
    const which = state.focus;
    say(tr('uploading…', 'アップロード中…'));
    const r = await ask('uploadclip', { pane: which });
    if (!r) return;
    state[which] = r;
    draw(which);
    if (r.errors.length) say(r.errors.join('  /  '), true);
    else say(tr(`uploaded ${r.ok}`, `${r.ok} 件をアップロードしました`));
}

async function transfer() {
    const which = state.focus;
    const other = which === 'left' ? 'right' : 'left';
    const pane = state[which];
    const rows = pane.entries.filter((x) => x.marked);
    const what = rows.length ? rows : [pane.entries[pane.cursor]].filter((x) => x && !x.parent);
    if (!needTargets(what)) return;
    const up = !!state[other].remote;
    const relay = up && !!state[which].remote;
    const head = relay
        ? tr(`Send ${what.length} to the other server`, `${what.length} 件を反対のサーバへ`)
        : tr(`${up ? 'Upload' : 'Download'} ${what.length}`, `${what.length} 件を ${up ? 'アップロード' : 'ダウンロード'}`);
    // Named for what it does: there is no server-to-server SFTP, so the file
    // comes here and goes out again, and a person watching the bytes twice
    // should know why.
    const body = what.map((x) => x.name).join('\n')
        + (relay ? tr('\n\nthey pass through this machine on the way', '\n\nこのパソコンを経由します') : '');
    if (!await confirm(head, body)) { say(tr('stopped', 'やめました')); return; }
    say(tr(`${head}…`, `${head}中…`));
    // The bar, before the transfer rather than after it. SFTP does not go
    // through the job queue, so there is no op id to key on yet — the engine's
    // first progress event carries it and the bar adopts it. Until this, a
    // transfer of a 400MB file said "uploading…" once and then nothing, while
    // cian-scp had been counting the bytes all along with nobody listening.
    running = {
        op: null, kind: 'transfer', verb: head,
        total: what.length, done: 0, bytes: 0, bytesTotal: 0, ms: 0, path: '',
    };
    prog.hidden = false;
    prog.stalledAt = performance.now();
    drawProg();
    const r = await ask('transfer', { pane: which });
    running = null;
    // **`prog` は状態、`el.prog` が枠。** ここは状態だけを畳んで `drawProg()` を
    // 呼んでおらず、転送が終わってもウィンドウ版が「100%」のまま残っていた。そして
    // ウィンドウ版のハンドラは `running` が空になると何も報告しないので、Esc も b も後ろの一覧へ
    // 抜けていた（Esc で接続が切れる）。ほかの2か所は呼んでいる
    hideProg();
    if (!r) return;
    state.left = r.left;
    state.right = r.right;
    draw('left');
    draw('right');
    if (r.errors.length) say(r.errors.join('  /  '), true);
    else if (r.direction === 'relay') {
        say(tr(`sent ${r.ok} to the other server`, `${r.ok} 件を反対のサーバへ送りました`));
    } else {
        say(tr(`${r.direction === 'up' ? 'uploaded' : 'downloaded'} ${r.ok}`, `${r.ok} 件を${r.direction === 'up' ? 'アップロード' : 'ダウンロード'}しました`));
    }
}

/// `:!cmd` — run it in the shell, in this pane's directory. `%` is the
/// selection, `%f` the file, `%d` the directory; the engine substitutes them,
/// quoted, because a path with a space in it is the common case.
async function cmdBang(line) {
    if (!term.on) await openShell();
    const r = await ask('run', { pane: state.focus, line });
    if (!r) return;
    say(r.sent);
}

/// `:renamelist` — edit the names as a list, apply the list.
///
/// The other bulk rename. `:renamepattern` is for a rule; this is for the
/// hundred names that follow no rule, which is most of them. Editing them as
/// text is the only way that is not a hundred prompts, and it is what every
/// filer that has this feature does.
async function cmdRenameList() {
    const pane = state[state.focus];
    const rows = pane.entries.filter((x) => x.marked);
    const what = rows.length ? rows : pane.entries.filter((x) => !x.parent);
    if (!needTargets(what)) return;

    let monaco;
    try {
        monaco = await loadMonaco();
    } catch (e) { say(e.message, true); return; }

    // The editor, on a list rather than a file. Nothing is written until it is
    // closed, and the line count has to still match — a list one line short is
    // a rename that would pair the wrong names together, silently.
    renameList.on = true;
    renameList.paths = what.map((x) => x.path);
    setViewerOn(true);
    viewer.name = tr('the list of names', '名前の一覧');
    el.view.hidden = false;
    el.vBody.hidden = false;
    el.vPic.hidden = true;
    makeEditor(monaco, what.map((x) => x.name).join('\n'), 'plaintext');
    viewer.base = viewer.ed.getModel().getAlternativeVersionId();
    viewer.dirty = false;
    setStyle(style);
    el.vName.textContent = tr('Edit the list of names', '名前の一覧を編集');
    el.vAbout.textContent = tr(`${what.length} names   one per line, and keep the order`, `${what.length} 件   1行に1つ、順番は変えないこと`);
    el.vFoot.textContent = tr('Ctrl+S applies   Esc ×3 cancels', 'Ctrl+S 適用   Esc ×3 取消');
    viewer.ed.focus();
}

const renameList = { on: false, paths: [] };

async function applyRenameList() {
    const names = viewer.ed.getValue().split(/\r?\n/).map((s) => s.trim()).filter(Boolean);
    if (names.length !== renameList.paths.length) {
        say(tr(`the count does not match (${names.length} lines / ${renameList.paths.length} files)`, `行数が合いません（${names.length} 行 / ${renameList.paths.length} 件）`), true);
        return false;
    }
    const rows = renameList.paths
        .map((path, i) => ({ path, to: names[i] }))
        .filter((x, i) => x.to !== state[state.focus].entries.find((e) => e.path === x.path)?.name
            || names[i] !== names[i]);
    const changing = rows.filter((x) => x.to !== x.path.split(/[\\/]/).pop());
    if (!changing.length) { say(tr('no name would change', '変わる名前がありません')); return true; }
    if (!await confirm(tr(`Rename ${changing.length}`, `${changing.length} 件の名前を変えます`),
        changing.map((x) => `${x.path.split(/[\\/]/).pop()}  →  ${x.to}`).join('\n'))) {
        say(tr('stopped', 'やめました'));
        return false;
    }
    const done = await ask('renameapply', { rows: changing });
    if (!done) return false;
    await reread();
    if (done.errors.length) say(done.errors.join('  /  '), true);
    else say(tr(`renamed ${done.renamed}`, `${done.renamed} 件の名前を変えました`));
    return true;
}

/// The open file's headings, and a way to land on one.
///
/// Closing the list rather than keeping it beside the text: a file manager's
/// editor is a place you go to change one thing, and a permanent outline
/// column would be a third of the width spent on navigation you use twice.
async function cmdOutline() {
    if (!viewer.on) { say(tr('open a file first', '先にファイルを開いてください'), true); return; }
    const r = await ask('outline', {});
    if (!r) return;
    if (!r.items.length) { say(tr('no headings found', '見出しが見つかりません')); return; }
    show(tr(`headings in ${viewer.name}`, `${viewer.name} の見出し`), tr(`${r.items.length} items`, `${r.items.length} 件`),
        r.items.map((i) => ({
            n: String(i.line + 1),
            label: '  '.repeat(i.level) + i.text,
            line: i.line,
        })),
        {
            foot: tr('Enter go there   Esc close', 'Enter そこへ   Esc 閉じる'),
            pick: (row) => {
                closeReport();
                viewer.ed.revealLineInCenter(row.line + 1);
                viewer.ed.setPosition({ lineNumber: row.line + 1, column: 1 });
                viewer.ed.focus();
            },
        });
}
