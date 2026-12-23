'use strict';
// `:` コマンドの一覧と、タブ・ショートカット・AI・リモートのコマンドを定義する。

// コマンドの一覧を、今の言語で作って返す。`:` で名前を入力しても、`C` のパレットで探しても、同じ一覧を使う。
// `findCommand` は `:` の打鍵ごとに呼ぶため、言語ごとに作った一覧を記録して使い回す。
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
    // `:md5` と `:sha256` は、端末版ではそれぞれ独立したコマンドである。
    { name: 'hash', alias: ['md5', 'sha256'], about: tr("checksum (sha256 by default; :hash md5 too)", 'チェックサム（既定 sha256、:hash md5 も）'), run: (a, as_) => cmdHash(as_ === 'md5' ? 'md5' : a) },
    { name: 'find', about: tr("find by name, through the whole tree", '名前で探す（この下すべて）'), arg: tr('name', '名前'), run: (a) => cmdSearch('name', a) },
    { name: 'grep', about: tr("search inside files, through the whole tree", 'ファイルの中を探す（この下すべて）'), arg: tr('a string, or /a regex/', '文字列か /正規表現/'), run: (a) => cmdSearch('content', a) },
    { name: 'branch', about: tr("flatten everything below here, one file per line", 'この配下の全ファイルを、1行に1つずつ1つの一覧に表示'), run: cmdBranch },
    { name: 'diff', alias: ['compare'], about: tr("compare the two panes (also =)", '左右を比較（= でも）'), run: cmdCompare },
    { name: 'diffedit', about: tr("open the two files side by side, both editable", '左右のファイルを並べて、どちらも編集できる形で開く'), run: cmdDiffEdit },
    { name: 'renamepattern', about: tr("bulk rename by a pattern: {name}_{n3}.{ext}", '一括リネーム: {name}_{n3}.{ext}'), arg: tr('pattern', 'パターン'), run: cmdRenamePattern },
    { name: 'zip', about: tr("zip the marks (:zip -e for a password)", 'マークを zip に（:zip -e でパスワード付き）'), arg: '-e', optional: true, run: (a) => cmdCompress('zip', /-e/.test(a || '')) },
    { name: 'tar', about: tr("tar the marks", 'マークを tar にまとめる'), run: () => cmdCompress('tar') },
    { name: 'targz', alias: ['tar.gz'], about: tr("tar.gz the marks", 'マークを tar.gz にまとめる'), run: () => cmdCompress('targz') },
    { name: 'unzip', alias: ['extract', 'untar'], about: tr("extract the archive under the cursor, here", 'カーソルのアーカイブをここに展開'), run: cmdExtract },
    { name: 'lsar', about: tr("list an archive\u2019s contents", 'アーカイブの中身を見る'), run: cmdArchiveList },
 // コミットログは `:gitlog`（別名 `:svnlog`）で開き、`:log` は診断に使う。どちらの VCS かはフォルダから決める。
    { name: 'gitlog', alias: ['svnlog'], about: tr("the commit log (git / svn)", 'コミットログ（git / svn）'), run: () => cmdLog(false) },
    { name: 'log', about: tr("what this build is, and where it reads from. :log on|off starts and stops a diagnostic log", 'この版と、読んでいる設定の場所。:log on|off で診断ログの開始と停止'), arg: tr('on / off / a path', 'on / off / パス'), optional: true, run: cmdState },
    { name: 'filelog', about: tr("this file's history", 'このファイルの履歴'), run: () => cmdLog(true) },
    { name: 'gitdiff', alias: ['gdiff', 'svndiff'], about: tr("the selected file's diff (git / svn)", '選択ファイルの差分（git / svn）'), run: () => cmdVcsDiff(null) },
    { name: 'stage', alias: ['add', 'svnadd'], about: tr("stage the selection (git or svn)", '選択をステージ（git・svn）'), run: () => cmdVcs('stage') },
    { name: 'unstage', alias: ['reset'], about: tr("unstage the selection (git or svn)", '選択をアンステージ（git・svn）'), run: () => cmdVcs('unstage') },
    { name: 'discard', alias: ['revert', 'svnrevert'], about: tr("discard worktree changes", '作業ツリーの変更を破棄'), run: () => cmdVcs('discard') },
    { name: 'duplicate', alias: ['dup', 'dedup'], about: tr("find files with identical contents", '中身が同じファイルを探す'), run: cmdDedup },
    { name: 'redo', about: tr("redo what u undid", 'u で取り消した操作をやり直す'), run: redo },
    { name: 'image', about: tr("how images are drawn (a window always draws them)", '画像の表示方式（ウィンドウ版では常に描画されます）'), run: () => say(tr('a window always draws images. just press F3', 'ウィンドウ版では画像は常に表示されます。F3 で開きます')) },
    // `finder` は `:files` の別名のため、`:view` の別名にしない。2つのコマンドに同じ別名があると、先の方にしか届かない。
    // `:view finder` は引数として受け付ける（cmdView が details に読み替える）。
    { name: 'view', alias: ['classic', 'details'], about: tr("which mode the window is in. :view classic | details", 'モード。:view classic | details'), arg: 'classic / details', optional: true, run: cmdView },
    { name: 'shell', about: tr("open the shell panel (also Shift+J)", 'シェルパネルを開く（Shift+J でも）'), run: openShell },
    { name: 'remote', alias: ['sftp'], about: tr("open a server in this pane (SFTP)", 'このペインでサーバを開く（SFTP）'), run: cmdSftpPicker },

    { name: 'ssh', about: tr("ssh to a host, in the shell panel (also Shift+S)", 'ホストへ ssh（シェルパネルで。Shift+S でも）'), run: cmdSshPicker },
    { name: 'paste', about: tr("paste the held files here (also Ctrl+V / y)", '保持したファイルをここへ貼り付け（Ctrl+V / y でも）'), run: paste },
    { name: 'local', about: tr("close the server and come back to this disk", 'サーバを閉じてローカルへ戻る'), run: cmdDisconnect },
    { name: 'aicmd', needsAi: true, about: tr("AI: a shell command from a description", 'AI: 説明からシェルコマンドを作る'), arg: tr('what you want', 'やりたいこと'), run: cmdAiCmd },
    { name: 'ailog', alias: ['logtriage', 'triage'], hidden: true, about: tr("AI: triage the selected log (:ai log)", 'AI: 選択したログを診断する（:ai log）'), run: cmdAiLog },
    // AI の入口は `:ai` と `:aicmd` の2つである。`:ai` は引数を省けば空の会話を開き、引数で用途を振り分ける（端末版の `new_ai_chat` と同じ）。
    // `:aicmd` はシェル向けで、答えが1行のコマンドのため別に残す。古い名前（`:aierror` など）は受け付けるが、一覧には出さない。
    { name: 'ai', alias: ['chat'], needsAi: true, about: tr("AI: ask. :ai commit / error / diff / log for what is on screen", 'AI: 質問する。:ai commit / error / diff / log で画面の内容を渡す'), arg: tr('what to ask, or commit / error / diff / log', '質問、または commit / error / diff / log'), optional: true, run: cmdAi },
    // `explain` は別名にしない。端末版では `:aierror` の別名のため、同じ名前が2つの用途を持つことになる。
    { name: 'aidiff', alias: ['explaindiff'], hidden: true, about: tr("AI: explain the diff on screen (:ai diff)", 'AI: 表示中の差分を説明する（:ai diff）'), run: cmdAiDiff },
    { name: 'office', about: tr("open the cloud copy of an Office document", 'Office 文書のクラウド側を開く'), run: () => cmdOffice('office') },
    { name: 'officelink', about: tr("write a .url to the cloud copy (this is the one to paste in a mail)", 'クラウド側への .url を作成（メールに貼り付ける場合に使います）'), run: () => cmdOffice('officelink') },
    // `:source` は端末版と同じく init.lua の読み直しにする。端末版で入力できる名前が、ウィンドウ版で動かなくならないためである。
    { name: 'reload', alias: ['source'], about: tr("reload init.lua", 'init.lua を読み直す'), run: cmdReload },
    { name: 'key', about: tr("report each key as received (again stops)", '受け取ったキーをそのまま表示（もう一度で止める）'), run: toggleKeyEcho },
    { name: 'bookmark', about: tr("bookmark where you are", 'いまの場所を登録する'), arg: tr('name', '名前'), optional: true, run: cmdBookmark },
    { name: 'macro', about: tr("run a macro (also @)", 'マクロを実行（@ でも）'), run: cmdMacros },
    { name: 'sync', alias: ['broadcast'], about: tr("shell: type into every pane at once (also Ctrl+S)", 'シェル: 全ペインにシンクロ入力（Ctrl+S でも）'), run: cmdSync },
    { name: 'snip', alias: ['snippet'], about: tr("a saved command, to the shell (also Ctrl+Shift+Enter)", '保存したコマンドをシェルへ（Ctrl+Shift+Enter でも）'), run: cmdSnippets },
    { name: 'sessionlog', about: tr("record the shell to a file, or stop", 'シェルの記録をファイルに保存する／止める'), run: cmdShellLog },
    { name: 'shellname', alias: ['tabname'], about: tr("name this shell tab (double-clicking the tab does it too)", 'このシェルタブに名前を付ける（タブのダブルクリックでも）'), arg: tr('name', '名前'), optional: true, run: cmdShellName },
    { name: 'zoom', about: tr("zoom whichever surface has the keys, and back (also F12)", 'いま選んでいる枠を広げる／戻す（F12 でも）'), run: zoomFocused },
    { name: 'df', about: tr("free space on the disk", 'ディスクの空き容量'), run: cmdDf },
    { name: 'wc', about: tr("lines / words / bytes", '行／単語／バイト数'), run: cmdWc },
    { name: 'head', about: tr("the first lines (:head -n 20)", '先頭だけ見る（:head -n 20）'), arg: tr('-n count', '-n 数'), optional: true, run: (a) => cmdPeek(a, false) },
    { name: 'tail', about: tr("the last lines (:tail -n 20)", '末尾だけ見る（:tail -n 20）'), arg: tr('-n count', '-n 数'), optional: true, run: (a) => cmdPeek(a, true) },
    { name: 'recent', alias: ['oldfiles'], about: tr("recently-opened files", '最近開いたファイル'), run: cmdRecent },
    { name: 'version', alias: ['about'], about: tr("the version, and where it lives", '版と、読んでいる設定の場所'), run: cmdVersion },
    { name: 'jump', about: tr("jump to a bookmark or somewhere you have been (also Z)", '登録した場所か履歴の場所へ移動（Z でも）'), run: cmdJump },
    { name: 'palette', about: tr("every command (also C)", 'コマンド一覧（C でも）'), run: openPalette },
    { name: 'markall', alias: ['selectall'], about: tr("mark everything (also Ctrl+A)", '全部マーク（Ctrl+A でも）'), run: () => mark(true) },
    { name: 'rename', alias: ['ren'], about: tr("rename (also r)", 'リネーム（r でも）'), run: rename },
    { name: 'files', alias: ['finder'], about: tr("fuzzy-find a file below here (also //)", 'この下のファイルをあいまい検索（// でも）'), run: openFinder },
    { name: 'where', alias: ['config'], about: tr("where cian reads and writes its config", 'cian が読み書きする設定ファイルの場所'), run: cmdWhere },
    // 設定画面を開くコマンドである。主な入口は右クリックと Shift+Enter のメニューで、`:settings` は名前を知っている利用者のための近道である。
    { name: 'settings', alias: ['prefs'], about: tr("the settings screen (also right-click / Shift+Enter)", '設定画面（右クリック / Shift+Enter でも）'), run: openSettings },
    // `:select` は、端末版と同じく `:mark` の別名にする。cian では「選択」はマークを指すためである。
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
    { name: 'vi', alias: ['vim', 'nvim'], about: tr("open the file in that editor, in a shell tab of its own", 'ファイルを、新規シェルタブの vi / vim / nvim で開く'), run: cmdEditorTab },
    { name: 'notepad', alias: ['editstyle', 'vimkey'], about: tr("editor keys: :notepad vim / notepad", 'エディタのキー操作: :notepad vim / notepad'), arg: 'vim / notepad', optional: true, run: cmdEditStyle },
    { name: 'new', alias: ['scratch'], about: tr("a scratch buffer (:w gives it a name)", '下書きを開く（:w で名前を付けて保存）'), run: cmdScratch },
    { name: 'limit', alias: ['speed', 'ratelimit'], about: tr("cap the transfer rate. :limit 2m / 500k / off", '転送の速さの上限。:limit 2m / 500k / off'), arg: '2m / 500k / off', optional: true, run: cmdLimit },
    { name: 'summary', alias: ['summarize', 'summarise'], about: tr("AI: summarise the open file", 'AI: 開いているファイルを要約'), run: cmdSummary },
    { name: 'aicommit', alias: ['commitmsg'], hidden: true, about: tr("AI: a commit message from the staged diff (:ai commit)", 'AI: ステージ済みの差分からコミットメッセージを作る（:ai commit）'), run: cmdAiCommit },
 // git と svn のコミットを `:commit` で受け付ける。どちらを使うかは、今のフォルダのリポジトリで決める。
    { name: 'commit', alias: ['svncommit'], about: tr("commit. git records it here, svn sends it to the server", 'コミット。git は手元に記録し、svn はサーバに送ります'), run: cmdCommit },
    { name: 'aierror', alias: ['explain'], hidden: true, about: tr("AI: explain the shell's last error (:ai error)", 'AI: シェルの直近のエラーを説明する（:ai error）'), run: cmdAiError },
    { name: 'ime', alias: ['inputmethod'], about: tr("input method. off in vim's normal mode (cian.ime)", 'IME 連携。vim のノーマルモードで自動オフ（cian.ime）'), run: cmdIme },
    { name: 'blame', about: tr("who last changed each line of the open file", '各行を最後に変えた人（開いているファイル）'), run: cmdBlame },
    { name: 'enc', alias: ['encoding'], about: tr("re-read the open file under another encoding", '開いているファイルの文字コードを変えて読み直す'), arg: 'utf8 / sjis / utf16le / utf16be', optional: true, run: cmdEncoding },
    { name: 'ws', about: tr("show or hide tabs, trailing spaces and the rest", 'タブ・行末の空白などを表示する／隠す'), run: toggleWs },
    { name: 'ruler', alias: ['cross'], about: tr("show or hide the column ruler", '桁の目盛りを表示する／隠す'), run: toggleRuler },
    { name: 's', about: tr("replace in the open file, s/old/new/g", '開いているファイルを置換 s/古い/新しい/g'), arg: 's/…/…/', run: cmdSubstitute },
    { name: 'g', about: tr("delete the matching lines (:g/re/d)", '一致した行を削除（:g/re/d）'), arg: tr('regex', '正規表現'), run: (a) => cmdLineFilter(a, false) },
    { name: 'v', about: tr("keep only the matching lines (:v/re/d)", '一致した行だけ残す（:v/re/d）'), arg: tr('regex', '正規表現'), run: (a) => cmdLineFilter(a, true) },
    { name: 'combine', alias: ['join'], about: tr("join the next line (:combine 3 for three; :combine! without a space)", '次の行を連結（:combine 3 で3行、:combine! は空白なし）'), arg: tr('how many lines', '行数'), optional: true, run: cmdCombine },
    { name: 'theme', alias: ['colorscheme', 'colourscheme'], about: tr("twenty-one palettes. choosing one dresses the window (also in T\u2019s menu)", '配色 21 種。選ぶとその場で変わります（T のメニューからも）'), arg: tr('name', '名前'), optional: true, run: cmdTheme },
    { name: 'redraw', alias: ['refresh!'], about: tr("redraw the screen", '画面を描き直す'), run: () => { draw('left'); draw('right'); say(tr('redrawn', '描き直しました')); } },
    { name: 'preview', about: tr("follow the cursor and show what it is on (again stops)", 'カーソルのファイルを追って表示（もう一度で止める）'), run: togglePreview },
    // 端末版の `:mermaid` は図をブラウザで開く。ウィンドウ版はプレビューに図を描き、`:mermaid!` でブラウザでも開く。
    { name: 'mermaid', alias: ['diagram'], about: tr("draw the mermaid diagrams (:mermaid! for a browser)", 'mermaid 図を描く（:mermaid! でブラウザ）'), run: (a, as_) => (as_ === 'mermaid!' ? cmdMermaidOut() : cmdMermaid()), alias: ['mermaid!'] },
 // `:render` は Markdown のプレビューである。`:source` は端末版と同じ init.lua の読み直しに使うため、`:render` の別名にしない。
    { name: 'render', about: tr("set the Markdown (also Ctrl+E)", 'Markdown を整形して表示（Ctrl+E でも）'), run: togglePreview2 },
    { name: 'queue', about: tr("what is running, and how to stop it", '実行中の操作を見る・止める'), run: cmdQueue },
    { name: 'tab', about: tr("a new tab (also t / F9)", '新しいタブ（t / F9 でも）'), run: () => tabNew() },
    { name: 'tabclose', about: tr("close the tab (also w / F10)", 'タブを閉じる（w / F10 でも）'), run: () => tabClose() },
    // 端末版と同じ短い名前と書き方（`:mkdir -p` など）で受け付ける。
    { name: 'mkdir', alias: ['md'], about: tr("make a folder (:mkdir -p a/b/c)", 'ディレクトリを作る（:mkdir -p a/b/c）'), arg: tr('name', '名前'), run: cmdMkdir },
    { name: 'touch', about: tr("no name: stamp the selection with now. a name: make that file", '名前なし: 選択の日時を今にする。名前あり: ファイルを作る'), arg: tr('name (leave it out to stamp the selection)', '名前（省略すると選択の日時を更新）'), optional: true, run: cmdTouch },
    { name: 'cp', alias: ['copy'], about: tr("copy. to the other pane with no argument, or :cp <where>", 'コピー。引数なしで反対ペインへ、:cp <行き先> で指定先へ'), arg: tr('where to', '行き先'), optional: true, run: (a) => a ? cmdTo('copyto', a) : operate('copy') },
    { name: 'mv', alias: ['move'], about: tr("move. to the other pane with no argument, or :mv <where>", '移動。引数なしで反対ペインへ、:mv <行き先> で指定先へ'), arg: tr('where to', '行き先'), optional: true, run: (a) => a ? cmdTo('moveto', a) : operate('move') },
    { name: 'rm', alias: ['del', 'delete'], about: tr("delete (to the trash)", '削除（ゴミ箱へ）'), run: () => operate('delete') },
    { name: 'pwd', about: tr("show this folder and put it on the clipboard", '今の場所を表示し、クリップボードへコピー'), run: cmdPwd },
    { name: 'ls', alias: ['dir'], about: tr("reload (:ls -a toggles the dotfiles)", '読み直す（:ls -a で隠しファイル切替）'), run: cmdLs },
    { name: 'q', alias: ['quit'], about: tr("quit (it asks)", '閉じる（確認します）'), run: cmdQuit },
    { name: 'each', about: tr("a command per marked file. {} is the path", 'マークしたファイルごとにコマンドを実行。{} がパス'), arg: tr('command', 'コマンド'), run: cmdEach },
    { name: 'nobom', alias: ['stripbom'], about: tr("strip UTF-8 BOMs (UTF-16 is left alone)", 'UTF-8 BOM を除去（UTF-16 は変えない）'), run: cmdNoBom },
    { name: 'renamelist', about: tr("rename by editing the list of names", '名前の一覧を編集してリネーム'), run: cmdRenameList },
    { name: 'outline', about: tr("the headings of the open file", '開いているファイルの見出し一覧'), run: cmdOutline },
    { name: 'sort', about: tr("sort the lines of the open file", '開いているファイルの行をソート'), run: () => textOp('sort') },
    { name: 'rsort', about: tr("sort the lines in reverse", '行を逆順ソート'), run: () => textOp('rsort') },
    { name: 'uniq', about: tr("drop duplicate lines", '重複行を削除'), run: () => textOp('uniq') },
    { name: 'han', about: tr("full-width ASCII \u2192 half-width", '全角ASCII → 半角'), run: () => textOp('han') },
    { name: 'zen', about: tr("half-width kana \u2192 full-width", '半角カナ → 全角'), run: () => textOp('zen') },
    { name: 'expand', about: tr("leading tabs \u2192 spaces", '行頭のタブ → スペース'), run: () => textOp('expand') },
    { name: 'unexpand', about: tr("leading spaces \u2192 tabs", '行頭のスペース → タブ'), run: () => textOp('unexpand') },
    { name: 'reindent', about: tr("re-indent to a consistent step", 'インデントを揃える'), run: () => textOp('reindent') },
    { name: 'lf', about: tr("line endings to LF", '改行を LF にする'), run: () => setEol('lf') },
    // `:cr` は CRLF とは別の改行（古い Mac の CR）にする。端末版のビューアにも同じコマンドがある（Eol::Cr）。
    // `:crlf` の別名にすると、CR を指定した利用者のファイルが CRLF になる。
    { name: 'cr', about: tr("line endings to CR (old Mac)", '改行を CR にする（古い Mac）'), run: () => setEol('cr') },
    { name: 'crlf', about: tr("line endings to CRLF", '改行を CRLF にする'), run: () => setEol('crlf') },
    { name: 'update', alias: ['svnupdate'], about: tr("svn update the working copy. svn only", 'svn update で作業コピーを更新。svn のみ'), run: () => cmdSvn('update') },
    { name: 'resolve', alias: ['svnresolve'], about: tr("svn resolve --accept working. svn only", 'svn resolve --accept working。svn のみ'), run: () => cmdSvn('resolve') },
 // `:select` は `:visual` の別名にしない。端末版では `:mark` の別名で、cian の言葉で「選択」はマークを指すためである。
    { name: 'visual', about: tr("visual selection (also v)", 'ビジュアル選択（v でも）'), run: startVisual },
    // `:back` は、端末版と同じく移動履歴の一覧を開く。1つ前のフォルダへ戻るのは Alt+← と `:cd -` である。
    { name: 'back', alias: ['history'], about: tr("this pane's directory history", 'このペインの移動履歴'), run: cmdHistory },
    { name: 'forward', about: tr("forward, one directory", 'ひとつ先のディレクトリへ'), run: () => step('forward') },

    { name: 'cd', alias: ['goto'], about: tr(":cd <path> / :cd .. / :cd - / :cd ~", ':cd <パス> / :cd .. / :cd - / :cd ~'), arg: tr('path', 'パス'), run: cmdCd },
    { name: 'mirror', about: tr("the other pane makes the same move", '反対のペインも同じように移動'), run: cmdMirror },
    // `:mask` の絞り込みは、`/` の絞り込みと違い、ディレクトリを移動しても残る。
    { name: 'mask', about: tr("a standing filter that follows you: :mask *.log", 'ディレクトリを移動しても残るフィルタ: :mask *.log'), arg: tr('*.log, or /regex/ (empty takes it off)', '*.log か /正規表現/（省略で解除）'), optional: true, run: cmdMask },
    { name: 'hidden', about: tr("show / hide dotfiles", '隠しファイルの表示切替'), run: toggleHidden },
    { name: 'refresh', alias: ['rescan'], about: tr("reload", '読み直す'), run: reread },
    { name: 'undo', about: tr("undo the last operation", '直前の操作を取り消す'), run: undo },
    // `:menu` は右クリックのメニュー、`:toggle` は切り替えのメニューを開く（端末版と同じ）。2つを別名にしない。
    { name: 'menu', about: tr("the right-click menu", '右クリックメニュー'), run: () => openMenu(CONTEXT) },
    { name: 'toggle', about: tr("the switches menu (T)", 'トグル（T）'), run: () => openMenu(TOGGLES) },
    { name: 'help', alias: ['h', 'man'], about: tr("the key manual", 'キー一覧'), run: openHelp },
  ];
}

/// `:cd` を端末版と同じ4つの書き方で受け付ける。`-` は1つ前のフォルダで、ペインの履歴で `back` と同じ動作をする。
/// `~` などはエンジンが、エンジンを起動した場所ではなくペインのフォルダから解決する。
async function cmdCd(dest) {
    if (dest.trim() === '-') { await step('back'); return; }
    await goToPath(dest.trim());
}

/// `q` / `:q` で、確認を出してから cian を終了する（端末版の `start_quit_confirm` と同じ）。
/// シェルで動いているプログラムが止まるため、確認の文で終了を確かめる理由を伝える。
async function cmdQuit() {
    if (!await confirm(tr('Quit cian', 'cian を終了します'),
        term.on ? tr('anything running in the shell ends', 'シェルで実行中のプログラムも終了します') : '')) {
        say(tr('stopped', 'やめました'));
        return;
    }
    window.close();
}

async function cmdMkdir(spec) {
    // `-p a/b/c` なら途中のフォルダもまとめて作り、無ければ今のフォルダに1つ作る。
    const deep = /^-p\s+/.test(spec);
    const name = spec.replace(/^-p\s+/, '').trim();
    if (!name) { say(tr('no name given', '名前がありません'), true); return; }
    const r = await ask('create', { pane: state.focus, name, dir: true, deep });
    if (!r) return;
    state[state.focus] = r.pane ?? r;
    draw(state.focus);
    say(tr(`created ${name}`, `${name} を作りました`));
}

/// `:mirror` で、反対のペインが同じ移動をするかを切り替える。移動の追随はエンジンが行い、`ask` が `mirrored` を受け取って描き直す。
async function cmdMirror() {
    const r = await ask('mirror', {});
    if (!r) return;
    mirrorOn = r.on;
    drawStatus();
    say(r.on
        ? tr('mirror on. the other pane makes the same move', 'ミラー オン。反対のペインが同じ動きをします')
        : tr('mirror off', 'ミラー オフ'));
}

/// `:mask *.log` で、フォルダを移動しても残る絞り込みを設定する。引数を省くと解除する。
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
            : tr('usage: :mask *.log   (no mask is set)', '使い方: :mask *.log   （マスクは設定していません）'));
        return;
    }
    const n = r.entries.filter((e) => !e.parent).length;
    say(tr(`mask ${text}. ${n} shown`, `マスク ${text}。${n} 件`));
}

/// `:touch` で、名前を省いた場合は選んだもの（マーク、無ければカーソルの行）の日時を今にし、名前を指定した場合は指定した名前のファイルを作る。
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

/// grep の結果の一覧と今の位置である。結果の画面を閉じた後も、ビューアから次の結果へ移れるようにする。
const hits = { list: [], at: -1, needle: '' };

/// `Ctrl+N` / `Ctrl+Shift+N` で、次（前）の grep の結果を開き、結果の行までスクロールする。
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

/// `:queue` で、実行中と待ち中の処理を一覧にし、1つだけを止められるようにする。
async function cmdQueue() {
    const r = await ask('queue', {});
    if (!r) return;
    if (!r.jobs.length) { say(tr('nothing is running', '実行中の操作はありません')); return; }
    const verb = { copy: tr('copy', 'コピー'), move: tr('move', '移動'), delete: tr('delete', '削除') };
    const waiting = r.jobs.filter((j) => j.state === 'waiting').length;
    show(tr('Operation queue', '操作キュー'), waiting ? tr(`1 running, ${waiting} waiting`, `実行中 1 件、待ち ${waiting} 件`) : tr('1 running', '実行中 1 件'),
        r.jobs.map((j) => ({
            // 実行中の処理には ▶ を付け、待ち中の処理と区別する。
            n: j.state === 'running' ? '▶' : `#${j.op}`,
            label: tr(`${verb[j.kind] || j.kind}  ${j.total}`, `${verb[j.kind] || j.kind}  ${j.total} 件`),
            sub: j.stopping ? tr('stopping…', '中止しています…')
                : j.state === 'waiting' ? tr(`waiting   ${j.dest || ''}`, `待機中   ${j.dest || ''}`) : (j.dest || ''),
            op: j.op,
        })), {
            foot: tr('x stop (or cancel, if it is waiting)   b leave it running   Esc close', 'x 中止（待機中なら取り消し）   b 実行したまま閉じる   Esc 閉じる'),
            act: {
                x: async () => {
                    const row = report.rows[report.at];
                    if (!row) return;
                    await ask('cancel', { op: row.op });
                    say(tr(`stopping #${row.op}`, `#${row.op} を中止しています`));
                    closeReport();
                },
                // `b` で、処理を止めずに一覧と進捗バーを隠す（端末版と同じキー）。
                b: () => {
                    hideProg();
                    closeReport();
                    say(tr('it is still running (:queue comes back to it)', '操作は実行を続けています（:queue で戻れます）'));
                },
            },
        });
}

/// `@` で、`macro.lua` のマクロを一覧にして実行する。
/// 端末版はシェルのペインを分割して並べるが、ウィンドウ版は各ペインをタブにする。並べ方だけが変わることを一覧に書く。
async function cmdMacros() {
    const r = await ask('macros', {});
    if (!r) return;
    if (!r.macros.length) {
        say(tr(`no macros (${r.where || 'macro.lua'})`, `マクロがありません（${r.where || 'macro.lua'}）`));
        return;
    }
    show(tr('Macros', 'マクロ'), r.where || '', r.macros.map((m) => ({
        n: m.script ? tr('script', 'スクリプト') : tr(`${m.panes} panes`, `${m.panes} ペイン`),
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
            // マクロには2種類ある。配置のマクロはシェルのパネルを返し、スクリプトのマクロは実行済みで結果を返す。
            if (done.script) {
                state.left = done.left;
                state.right = done.right;
                draw('left');
                draw('right');
                const lines = done.messages || [];
                if (done.error) {
                    // 途中で止まった場合も、エラーと止まるまでに出した文を表示する。止まる前に実行した分は残っているためである。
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
            say(tr(`${done.name}. ${done.opened} panes opened as tabs`, `${done.name}: ${done.opened} ペインをタブで開きました`));
        },
    });
}

// ---- タブ ----
// タブは左右のペインごとに持ち、今のタブがペインの表示になる。新しいタブは今のフォルダで開く。

async function tabNew() {
    const which = state.focus;
    // 新しいタブを開く前に確認を出す（端末版の `ask_new_tab` と同じ）。確認が無いと、タブが増えたことに利用者が気づかないためである。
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

/// ショートカットの一覧で、今開いているフォルダの階層を、行の名前の並びとして持つ。
/// 端末版と同じく1階層ずつ表示し、Enter でフォルダの中へ入る。
let scPath = [];

// エンジンが深さ優先で返したショートカットの行 rows を階層に組み直し、開いていた階層（scPath）の中身を返す。
// 開いていたグループが名前の変更や削除で無くなった場合は、無くなった階層から先を閉じる。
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

/// `s` でショートカット（ブックマーク）の一覧を開く。キーから開いた場合は、最上位の階層から表示する。
/// `keepLevel` は、フォルダへ入る場合と編集の後に読み直す場合に、今の階層を保つために使う。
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
    // 一覧が空でも画面を開く。`a` で追加できるようにするためである。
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
        // パスの列の開始位置を揃える。上下に読み比べるためである。
        align: true,
        foot: tr('Enter open / go   a add   A group   r rename   d delete   p path   Esc close', 'Enter 開く／移動   a 追加   A グループ作成   r 名前   d 削除   p パス   Esc 閉じる'),
        // Enter で、フォルダなら中へ入り、ショートカットならその場所へ移動する（端末版と同じ）。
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
                const name = await askFor(tr('a name for the group', 'グループの名前'), '');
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
                // 削除の前に確認を出す。フォルダは中身ごと削除されることも伝える。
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

// ---- AI（AI を設定した場合だけ使う） ----
// AI へのプロンプトはエンジンが持ち、端末版と同じ文を使う。両前端で同じ質問に違う答えを返さないためである。

/// AI の答えが届いたときに呼ぶ処理である。エンジンは AI を別のスレッドで動かすため、答えは後から届く。
let aiWaiting = null;

/// 右クリックのメニューから選んだ場合は、先にやりたいことを入力させる（端末版の `start_ai_shell_prompt` と同じ）。
/// `:aicmd` は引数が必須で、空のまま呼ぶとエンジンが断る文が状態行に出るだけのためである。
async function promptAiCmd() {
    const what = await askFor(
        tr("describe what you want to do", 'やりたいことを説明してください'),
        '',
        { hint: tr("what you want", 'やりたいこと'), note: ':aicmd', wide: true },
    );
    if (what === null) return;
    if (!what.trim()) { say(tr("nothing to describe", 'やりたいことを入力してください'), true); return; }
    await cmdAiCmd(what.trim());
}

/// `:aicmd` で、説明から AI にコマンドを作らせ、シェルの入力行へ入れる。実行は利用者が Enter で行う。
async function cmdAiCmd(want) {
    const r = await ask('ai', { pane: state.focus, what: 'cmd', text: want });
    if (!r) return;
    say(tr('thinking…', '考えています…'));
    aiWaiting = async (answer) => {
        // AI が返したコマンドは、シェルへ入れる前に確認を出す（端末版の `AiShellConfirm` と同じ）。確認なしで入れると、利用者が誤って Enter を押下するためである。
        const line = answer.trim().split('\n')[0].replace(/^[$#>]\s*/, '');
        if (!line) { say(tr('the answer came back empty', 'AI の答えが空でした'), true); return; }
        const ok = await confirm(tr('Put this command at the prompt?', 'このコマンドをプロンプトに入力しますか'),
            tr(`${line}\n\nit is only placed; nothing is run`, `${line}\n\n入力するだけで、実行はしません`));
        if (!ok) { say(tr('stopped', 'やめました')); return; }
        if (!term.on) await openShell();
        await ask('shellinput', { text: line });
        setShellFocus(true);
        say(tr('Enter runs it, Ctrl+C throws it away. nothing has run', 'Enter で実行、Ctrl+C で破棄。まだ実行はしていません'));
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

/// `:ai <質問>` で会話を開き、質問を入力欄に入れる。送信は利用者が Enter を押下したときに行う（端末版の `new_ai_chat_with` と同じ）。
/// AI に送る文を、送信の前に利用者が確認できるようにするためである。
async function cmdAiAsk(question) {
    openChat(tr('Chat', 'チャット'));
    const q = (question || '').trim();
    if (q) {
        el.cIn.value = q;
        el.cIn.focus();
        // キャレットを末尾に置き、利用者が文を足してから送れるようにする。
        el.cIn.setSelectionRange(q.length, q.length);
    }
}

/// 開いているファイルに対する AI の3つの用途を、端末版の `AiOverText` と同じプロンプトで返す。
/// 各組の2つ目は画面の見出しのため、言語を切り替えたら反映されるよう関数にする。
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

/// `:mermaid` で、開いているファイルの図だけを、ビューアのパネルに全幅で描く。
/// ブラウザで開くのは `:mermaid!` で、印刷や、ウィンドウより大きく表示する場合に使う。
async function cmdMermaid() {
    if (!viewer.on || !viewer.ed) {
        say(tr('open a file first (F3)', '先にファイルを開いてください（F3）'), true);
        return;
    }
    // 図の取り出しはエンジンが行い、ウィンドウ版では行わない。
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

/// `:mermaid!` で、同じ図をブラウザで開く。設定の隣に `mermaid.min.js` があればオフラインで描く（端末版と同じ）。
async function cmdMermaidOut() {
    if (!viewer.on || !viewer.ed) {
        say(tr('open a file first (F3)', '先にファイルを開いてください（F3）'), true);
        return;
    }
    const r = await ask('mermaid', { text: viewer.ed.getModel().getValue() });
    if (!r) return;
    say(tr(`opened ${r.blocks} mermaid block(s) in the browser (${r.offline ? 'offline' : 'via CDN'})`, `mermaid を ${r.blocks} 件ブラウザで開きました（${r.offline ? 'オフライン' : 'CDN 経由'}）`));
}

/// `:summary` で、開いているファイルの要約を AI に頼む（端末版の `summarize_viewer` と同じ）。
/// ファイルの本文を AI へ送るため、開いたときに自動では行わず、利用者が選んだ場合だけ行う。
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
    // 選択があれば選択を、無ければファイル全体を送る（端末版と同じ）。AI の上限を超える場合は先頭を送る。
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

/// `:aidiff` で、比較の画面の内容を AI に説明させる。比較の画面を開いていない場合は断る。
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
    // init.lua の一部は起動時にしか読まないため、再起動が必要な項目があることを状態行に書く。
    say(tr(`init.lua re-read (AI ${r.ai ? 'yes' : 'no'}, `, `init.lua を読み直しました（AI ${r.ai ? 'あり' : 'なし'}、`)
        + tr(`${r.sync_maps} sync maps, ${r.ssh_hosts} hosts). borders and the like need a restart`, `同期 ${r.sync_maps} 件、SSH ${r.ssh_hosts} 件）。枠線などは再起動後に反映されます`));
}

/// `:key` で、ウィンドウが受け取ったキーをそのまま表示する。
/// キーが動作しない場合に、キーが届いたか、メニューのショートカットに取られたかを調べるために使う。
const keyEcho = { on: false };

function toggleKeyEcho() {
    keyEcho.on = !keyEcho.on;
    say(keyEcho.on
        ? tr('key echo: each key is shown and nothing is run (Esc stops)', 'キー表示: 押下したキーを表示するだけで、何も実行しません（Esc で止める）')
        : tr('key echo stopped', 'キー表示を止めました'));
}

// ---- サーバーをペインで開く ----
// リモートの行も手元と同じに扱う。`Enter` で中へ入り、`..` で上へ戻り、`c` で反対のペインとの間で送る（端末版と同じ）。

/// init.lua の `cian.ssh` のホストを、選ぶ一覧の行にする。パスワードはエンジンの外へ出さず、保存の有無だけを受け取る。
function sshRows(hosts) {
    const rows = [];
    for (const h of hosts) {
        for (const u of h.users) {
            rows.push({
                // 設定してある認証の種類（鍵か保存したパスワードか）を表示する。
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

/// `:ssh` / Shift+S で、選んだホストへ `ssh user@host` を実行するシェルを開く（端末版と同じ）。
/// ペインにサーバーのファイルを開くのは `:sftp` である。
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
            // パスワードを cian が入力する場合は、状態行に接続先を出して利用者に伝える。
            say(c.keyed
                ? tr(`→ ${c.who}`, `→ ${c.who}`)
                : tr(`→ ${c.who} (the password goes in when it is asked for)`, `→ ${c.who}（パスワードを求められたら送ります）`));
        },
    });
}

/// 今接続中の処理と、接続の完了を待つ Promise である。接続は1つずつで、新しい接続を始めると前の接続の答えを待たない。
/// エンジンは前の接続も最後まで進めるが、ペインには反映しない。
let connectWaiting = null;

/// 接続を頼み、エンジンが接続を終えるまで待つ。接続は処理番号を返し、答えは `connected` の通知で届く。
/// 返事を待つと、応答しないホストに対してウィンドウが最大20秒止まるためである。
async function connectThrough(pane, who, params) {
    const started = await ask('connect', params);
    if (!started) return null;
    // エンジンがすぐに断った場合（無いペイン・名前の無いホスト）は、エンジンが既に理由を出している。
    if (!started.connecting) return started;
    say(tr(`connecting to ${who}…`, `${who} に接続しています`));
    const ev = await new Promise((resolve) => {
        if (connectWaiting) connectWaiting.resolve(null);
        connectWaiting = { op: started.op, resolve };
    });
    if (!ev) return null;
    if (ev.need_password) return ev;
    if (ev.host_key) {
        if (!await trustHostKey(ev.host_key)) {
            say(tr(`${who} is not connected. its host key has changed`, `${who} に接続していません。ホスト鍵が記録と違います`), true);
            return null;
        }
        return connectThrough(pane, who, params);
    }
    if (ev.error) { say(ev.error, true); return null; }
    return ask('connectdone', { pane, op: started.op });
}

/// ホスト鍵が変わったサーバーに接続するかを確認し、認めた場合だけ、記録を置き換えて true を返す。
/// Enter は「接続しない」にする。読まずに Enter を押した場合に、なりすましたサーバーを認めないためである。
async function trustHostKey(k) {
    const body = [
        `${k.host}:${k.port}`, '',
        tr('this server\u2019s host key is not the one recorded last time', 'サーバのホスト鍵が、前回の接続で記録した鍵と違います'),
        tr('it may have been rebuilt, or something may be standing in for it', 'サーバを入れ替えた場合のほか、別のサーバがなりすましている場合にも表示されます'),
        tr('check the new fingerprint with whoever runs it before you connect', '接続する前に、今の鍵の指紋をサーバの管理者に確かめてください'), '',
        tr('recorded:', '記録した鍵:'), ...k.recorded.map((x) => `  ${x}`),
        tr('now:', '今の鍵:'), `  ${k.now}`,
    ].join('\n');
    const yes = await confirm(tr('The host key has changed', 'ホスト鍵が変わりました'), body, {
        yes: tr('Trust the new key', '新しい鍵を記録して接続'),
        refuse: tr('Do not connect', '接続しない'),
    });
    if (yes !== true) return false;
    return Boolean(await ask('hostkeyaccept', { host: k.host, port: k.port, key: k.key }));
}

/// 選んだホストの行で `pane` を接続し、`connect` の答えを返す。パスワードも鍵も設定が無い場合だけ、先にパスワードを入力させる。
/// 鍵を設定した場合は、エンジンが鍵を先に試し、鍵が拒否されたときだけパスワードを入力させる（`ssh` と同じ順）。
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
    // 拒否された鍵の名前を出す。直すにはどの鍵かが要り、鍵の名前は表示しても安全なためである。
    say(tr(`the key ${c.key} was refused by ${c.who}`, `鍵 ${c.key} が ${c.who} に拒否されました`), true);
    password = await askPass();
    if (password === null) return null;
    c = await go(password);
    if (c && c.need_password) {
        // パスワードが2回とも空の場合は、接続していないことを状態行に出す。
        say(tr(`no password given. ${row.who} is not connected`,
            `パスワードが空です。${row.who} には接続していません`), true);
        return null;
    }
    return c;
}

/// `:sftp` / `:remote` で、サーバーのファイルを今のペインに開く。先に init.lua のホストを一覧で選ばせる。
/// init.lua に無いホストは、F2 で入力して接続できる。
async function cmdSftpPicker() {
    const r = await ask('sshhosts', {});
    if (!r) return;
    if (!r.hosts.length) { await cmdConnect(); return; }
    const rows = sshRows(r.hosts);
    show('SFTP', tr(`${rows.length} hosts (init.lua’s cian.ssh)`, `${rows.length} 件（init.lua の cian.ssh）`), rows, {
        // ホストの一覧は、入力した文字で絞り込めるようにする（端末版と同じ）。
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

/// `転送 ▸` で、マークしたファイルを設定したサーバーへ送る、またはサーバーから取ってくる。
/// 反対のペインをホストへ接続し、送り先はペインで移動して `c` で送る（端末版の `SendMenu` と違い、ダイアログを開かない）。
async function cmdSend(dir) {
    const here = state[state.focus];
    if (dir === 'up') {
        const rows = (here.entries || []).filter((r) => r.marked && !r.parent);
        const one = here.entries[here.cursor];
        if (!rows.length && (!one || one.parent)) {
            // フォルダも送れる（`plan_upload` が階層をたどる）ため、何かを選ぶよう伝える（端末版と同じ）。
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
        tr(`${rows.length} hosts (init.lua’s cian.ssh). opening in the ${other === 'left' ? 'left' : 'right'} pane`, `${rows.length} 件（init.lua の cian.ssh）。${other === 'left' ? '左' : '右'}のペインに開きます`),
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
                // 送り先はペインで移動して選び、`c` で送るよう伝える。
                say(dir === 'up'
                    ? tr(`${c.host}  ${c.path}. walk to where it goes, then c`, `${c.host}  ${c.path}。送り先まで移動して c を押下してください`)
                    : tr(`${c.host}  ${c.path}. mark what to fetch and press c there`, `${c.host}  ${c.path}。ダウンロードするものをマークして c を押下してください`));
            },
        });
}

async function cmdConnect() {
    const spec = await askFor('user@host[:port][:/path]', '');
    if (spec === null || !spec.trim()) return;
    const m = spec.trim().match(/^([^@]+)@([^:/]+)(?::(\d+))?(?::?(\/.*))?$/);
    if (!m) { say(tr('write it as user@host', 'user@host の形で書いてください'), true); return; }
    const [, user, host, port, path] = m;
    // パスワードは毎回入力させ、保存しない。
    const password = await askFor(tr(`password for ${user}@${host}`, `${user}@${host} のパスワード`), '', { secret: true });
    if (password === null) return;
    const r = await connectThrough(state.focus, `${user}@${host}`, {
        pane: state.focus, user, host,
        port: port ? Number(port) : 22,
        path: path || '.',
        password,
    });
    if (!r) return;
    // 入力したホストへの接続は鍵を送らないため、鍵の拒否はほぼ起きないが、起きた場合は伝える。
    if (r.need_password) {
        say(tr(`the key ${r.key} was refused by ${r.who}`, `鍵 ${r.key} が ${r.who} に拒否されました`), true);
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

/// リモートのペインでも、`a`・`A`・`r`・`d` を手元と同じに動かす。
/// SFTP にはゴミ箱が無いため、リモートの削除は元に戻せないことを伝える。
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
            tr('there is no trash there. this cannot be undone\n\n', 'サーバにはゴミ箱が無いため、元に戻せません\n\n') + rows.map((x) => x.name).join('\n'),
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
        ? tr(`Send ${what.length} to the other server`, `${what.length} 件を反対のサーバへ送信`)
        : tr(`${up ? 'Upload' : 'Download'} ${what.length}`, `${what.length} 件を ${up ? 'アップロード' : 'ダウンロード'}`);
    // サーバーからサーバーへ直接は送れないため、ファイルが手元のパソコンを経由することを確認の文に書く。
    const body = what.map((x) => x.name).join('\n')
        + (relay ? tr('\n\nthey pass through this machine on the way', '\n\nこのパソコンを経由します') : '');
    if (!await confirm(head, body)) { say(tr('stopped', 'やめました')); return; }
    say(tr(`${head}…`, `${head}中…`));
    // 転送の前に進捗バーを出す。SFTP はキューを通らず処理番号が無いため、エンジンの最初の進捗の通知の番号を使う。
    running = {
        op: null, kind: 'transfer', verb: head,
        total: what.length, done: 0, bytes: 0, bytesTotal: 0, ms: 0, path: '',
    };
    prog.hidden = false;
    prog.stalledAt = performance.now();
    drawProg();
    const r = await ask('transfer', { pane: which });
    running = null;
    // `prog` は状態、`el.prog` は進捗バーの要素である。`hideProg()` で両方を消す。
    // 状態だけを消すと、転送が終わっても進捗バーが「100%」のまま残り、Esc と b が後ろの一覧へ渡るためである。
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

/// `:!cmd` で、今のペインのフォルダでシェルのコマンドを実行する。`%`（選択）・`%f`（ファイル）・`%d`（フォルダ）はエンジンが引用符付きで置き換える。
async function cmdBang(line) {
    if (!term.on) await openShell();
    const r = await ask('run', { pane: state.focus, line });
    if (!r) return;
    say(r.sent);
}

/// `:renamelist` で、名前の一覧をエディタで編集し、閉じたときに名前を変える。規則の無い名前の変更に使う（規則には `:renamepattern`）。
async function cmdRenameList() {
    const pane = state[state.focus];
    const rows = pane.entries.filter((x) => x.marked);
    const what = rows.length ? rows : pane.entries.filter((x) => !x.parent);
    if (!needTargets(what)) return;

    let monaco;
    try {
        monaco = await loadMonaco();
    } catch (e) { say(e.message, true); return; }

    // 一覧をエディタで開く。閉じるまで何も変えず、行数が変わった場合は変えない。行数がずれると、違う名前同士を組にするためである。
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
    tellRenamed(done);
    return true;
}

/// `:outline` で、開いているファイルの見出しを一覧にし、選んだ見出しへ移る。一覧は選んだら閉じる。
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
            foot: tr('Enter go there   Esc close', 'Enter 移動   Esc 閉じる'),
            pick: (row) => {
                closeReport();
                viewer.ed.revealLineInCenter(row.line + 1);
                viewer.ed.setPosition({ lineNumber: row.line + 1, column: 1 });
                viewer.ed.focus();
            },
        });
}
