'use strict';
// ヘルプ画面を持つ。

/// What `?` shows.
///
/// **Taken from cian's own key table, not written afresh.** Two keys in this
/// front end had drifted — sorting had wandered off `,`, and the look cycle had
/// taken `T`, which is the switches — and both were found by reading the
/// terminal build's list rather than by anyone noticing while using it. A help
/// screen written from memory would have recorded the drift as if it were the
/// design.
/// Built when `?` is pressed, not when the file loads.
///
/// `tr()` answers for the language that is on *now*, and a `const` array
/// evaluated at startup would freeze whichever language the window opened in
/// — the switch would work everywhere except the two screens made entirely of
/// words.
/// The editor's own keys, as a list you can read while the file waits behind
/// it. cian-tui's `?` in the viewer, over the section the help already has —
/// one list rather than two that would drift.
function viewerHelp() {
    const want = tr("Reading and writing (F3 / Enter)", '読み書き（F3・Enter）');
    const section = helpRows().find(([name]) => name === want);
    // **キーは `label`、説明は `sub`。**
    //
    // 前は逆で、キーを `n`（行番号のための右詰め 9ch の列）に入れ、説明を
    // `label` に入れていた。だから短いキーは右に寄り、長いキーは列から
    // はみ出し、`align` は説明のほうを揃えていた。届いた画像がそのまま
    // 「ぐっちゃぐちゃ」で、そのとおりであった。
    const rows = (section ? section[1] : []).map(([k, what]) => ({ label: keyLabel(k), sub: what }));
    show(tr('The editor', 'エディタ'),
        tr('the keys in here. Esc goes back to the file', 'この中のキーです。Esc でファイルに戻ります'),
        rows, {
            align: true,
            // 読むための一覧なので、説明は折り返す。1行に詰めて `…` で
            // 切ると、いちばん知りたい後半が消える。
            wrap: true,
            foot: tr('↑↓ scroll   Esc back to the file', '↑↓ 送る   Esc ファイルに戻る'),
        });
}

// ヘルプ（?）の移動・検索・コマンドの章を、（章の名前, [キー, 説明] の一覧）の並びで返す。
function helpRowsMoveAndFind() {
  return [
    [tr("Navigation", '移動'), [
        ['j / k / ↑ ↓', tr("one down / up", 'ひとつ下 / 上')],
        ['Shift+D / Shift+U', tr("ten lines at a time", '10行ずつ')],
        ['gg / G', tr("top / bottom", '先頭 / 末尾')],
        ['Enter', tr("enter a folder / read the file / go into an archive", 'ディレクトリへ入る / ファイルを読む / アーカイブの中へ')],
        [tr("F3 inside an archive", 'アーカイブの中で F3'), tr("read and edit a member; Ctrl+S writes it back", '中のファイルを読む・直す。Ctrl+S で書き戻す')],
        ['Ctrl+Enter', tr("a folder opens in the other pane; a file in its default app", 'ディレクトリは反対ペインへ / ファイルは既定のアプリで')],
        ['Backspace', tr("up one level", '親ディレクトリへ')],
        ['z', tr("go to a typed path", '入力したパスへ移動')],
        ['Tab', tr("the other pane", '反対のペインへ')],
        ['t / F9', tr("new tab, here (it asks first)", '新規タブ（いまの場所で開く。先に訊きます）')],
        ['w  /  F10', tr("close the tab (F10 asks first)", 'タブを閉じる（F10 は確認あり）')],
        ['F1 / F2', tr("previous / next tab (Shift+Tab also goes forward)", '前 / 次のタブ（Shift+Tab でも次へ）')],
        ['← → / Ctrl+h / Ctrl+l', tr("focus the left / right pane", '左 / 右のペインにフォーカス')],
        ['Shift+H / Shift+L', tr("move focus between panes (Shift+J goes to the shell, Esc comes back)", 'ペイン間でフォーカス移動（Shift+J はシェルへ、Esc で戻る）')],
        ['F5', tr("reload", '読み直す')],
        [':view', tr("how the listing is laid out. classic (two panes) / details. Also on T", '一覧の見せ方。classic（2画面） / details（詳細一覧）。T でも')],
        ['Ctrl+= / Ctrl+- / Ctrl+0', tr("bigger / smaller / back to the base size", '文字を大きく / 小さく / 元に戻す')],
    ]],
    [tr("Find", '探す'), [
        ['f  →  n / N', tr("search this listing, next, previous", 'この一覧を検索・次・前')],
        ['/', tr("narrow this listing", 'この一覧を絞り込み')],
        ['/ /  、Ctrl+P', tr("fuzzy-find a file anywhere below here", 'この下のどこかにあるファイルをあいまい検索')],
        ['Shift+F', tr("find by name, through the whole tree. :find", '名前で探す（この下すべて）。:find')],
        ['Ctrl+F / Ctrl+G', tr("search inside files (:grep)", 'ファイルの中を探す（:grep）')],
        [tr('  p on the results', '  結果で p'), tr("load the hits into a pane and use the ordinary keys on them", '一覧に読み込んで、いつものキーで操作する')],
        [tr('  r on the results', '  結果で r'), tr("replace across every matched file, confirming line by line", 'マッチした全ファイルを一括置換（1行ずつ確認）')],
        ['  Ctrl+N / Ctrl+Shift+N', tr("next / previous hit without closing the file", 'ファイルを開いたまま次 / 前のヒットへ')],
        ['b', tr("branch view: everything below here, one file per line (b / Esc leaves)", 'ブランチビュー：この配下を1ファイル1行に平坦化（b / Esc で戻る）')],
        ['h', tr("this pane's directory history (also :back)", 'このペインの移動履歴（:back でも）')],
        ['Z', tr("fuzzy-jump to a recent or bookmarked directory (also :jump)", '最近 / ブックマークのディレクトリへあいまいジャンプ（:jump でも）')],
        ['s', tr("the shortcuts menu", 'ショートカットメニュー')],
        [':bookmark', tr("bookmark where you are", 'いまの場所を登録する')],
        [tr("drop", 'ドラッグして落とす'), tr("from the desktop into a pane. it MOVES (it asks first)", 'デスクトップからペインへ移動します（先に確認）')],
        ['Alt+← / Alt+→', tr("back / forward through this pane\u2019s history", '前 / 先のディレクトリへ')],
        [',', tr("sort by name / size / date / extension (n s d e go straight there; the same key reverses)", 'ソート：名前／サイズ／日時／拡張子（n s d e で直接、同じキーで昇降反転）')],
        ['T', tr("the switches: dotfiles, input sync, notifications\u2026 (also :toggle)", 'トグル：隠しファイル/シンクロ入力/通知…（:toggle でも）')],
    ]],
    [tr("Commands", 'コマンド'), [
        [':', tr("type a command (:count :du :grep \u2026)", 'コマンドを打つ（:count :du :grep …）')],
        ['C  、Ctrl+Shift+P  、Ctrl+,', tr("the command palette: fuzzy-find any command", 'コマンドパレット：全コマンドをあいまい検索')],
        [':count', tr("count files and steps (the marks, or the whole tree)", 'ファイル・ステップ数を数える（マーク or ツリー全体）')],
        [':du', tr("disk usage. what is big here (Enter goes in)", '容量分析。何が大きいか（Enter で中へ）')],
        [':attr / :chmod / :readonly', tr("see and change the attributes", '属性を見る・変える')],
        [':hash', tr("checksum (sha256 by default; :hash md5 too)", 'チェックサム（既定 sha256、:hash md5 も）')],
        ['=  /  :diff', tr("compare left and right. two files line by line, two folders recursively", '左右を比較。ファイル同士は行差分、ディレクトリ同士は再帰')],
        [tr('  Enter on a comparison', '  比較で Enter'), tr("open them side by side. both editable, Ctrl+S saves both", '並べて開く。左右とも編集でき、Ctrl+S で両方保存')],
        ['  F7 / Shift+F7', tr("next / previous difference", '次 / 前の相違へ')],
        ['  > / <', tr("folder compare: copy that entry to the other side", 'ディレクトリ比較：そのエントリを反対側へコピー')],
        ['  c / w', tr("the comparison to the clipboard / to a file", '比較結果をクリップボードへ / ファイルに保存')],
        [':renamepattern', tr("bulk rename, {name}_{n3}.{ext} (the plan first)", '一括リネーム {name}_{n3}.{ext}（先にプレビュー）')],
        [':renamelist', tr("rename by editing the list of names (Ctrl+S applies)", '名前の一覧を編集してリネーム（Ctrl+S で適用）')],
        [':zip / :tar / :targz', tr("pack the marks into an archive", 'マークをアーカイブにまとめる')],
        [':unzip / :lsar', tr("extract here / list the contents", 'ここに展開 / 中身を見る')],
        [':gitlog / :filelog', tr("the commit log / this file's history (git and svn)", 'コミットログ / このファイルの履歴（git・svn）')],
        [':gitdiff', tr("the selected file's diff", '選択ファイルの差分')],
        [':stage / :unstage / :discard', tr("git add / reset / discard the changes", 'git add / reset / 変更の破棄')],
        [':commit', tr("commit with a message you write. git records it here, svn sends it to the server", '自分で書いたメッセージでコミット。git は手元に記録、svn はサーバに届きます')],
        [':svnupdate :svncommit :svnresolve', tr("the three svn ones", 'svn の3つ')],
        [':dup', tr("find duplicate files. same contents (also :duplicate)", '重複ファイルを検出。中身が同じもの（:duplicate でも）')],
        [':df / :wc / :stat', tr("free space / lines, words, bytes / attributes", '空き容量 / 行・単語・バイト / 属性')],
        [':mark *.rs  :unmark *', tr("mark by wildcard", 'ワイルドカードでマーク')],
        [':copyto / :moveto', tr("somewhere other than the opposite pane", '反対ペイン以外の場所へ')],
        [':edit', tr("open in the external editor ($EDITOR)", '外部エディタ（$EDITOR）で開く')],
        [':where', tr("where the config files actually are", '設定ファイルがどこにあるか')],
        [':key', tr("report each key as received (for a key that does nothing)", '押したキーをそのまま表示（動かないキーの調査に）')],
        [':reload', tr("re-read init.lua", 'init.lua を読み直す')],
        [':office / :officelink', tr("open the cloud copy of an Office document / write a .url to it", 'Office 文書のクラウド側を開く / .url を作る')],
    ]],
  ];
}

// ヘルプ（?）のサーバ・AI・シェルの章を、（章の名前, [キー, 説明] の一覧）の並びで返す。
function helpRowsServersAiShell() {
  return [
    [tr("Servers (SFTP)", 'サーバ（SFTP）'), [
        ['Shift+S', tr("the SSH picker. the hosts in init.lua\u2019s cian.ssh", 'SSHピッカー。init.lua の cian.ssh から選ぶ')],
        [':remote  /  :ssh', tr("or type one. user@host[:port][:/path]", '手で打つなら。user@host[:port][:/path]')],
        ['Enter / Backspace', tr("move around on the server", 'サーバの中を移動')],
        ['c', tr("to the other pane. which side you stand on decides upload or download", '反対ペインへ。カーソルのある側でアップロードかダウンロードかが決まる')],
        [tr("a / A / r / d", 'a / A / r / d'), tr("the same keys on the server (a delete there has no trash. it is gone)", 'サーバ上でも同じキー（削除はゴミ箱なし＝戻せません）')],
        ['Enter / F3', tr("open a file on the server. Ctrl+S writes it back there", 'サーバのファイルを開く。Ctrl+S でサーバへ書き戻す')],
        [tr("Ctrl+V / a drop", 'Ctrl+V / ドロップ'), tr("upload a local file", 'ローカルのファイルをアップロード')],
        [':local', tr("close the server and come back to this disk", 'サーバを閉じてローカルへ戻る')],
        [tr("the frame changes", '枠が変わります'), tr("a pane showing a server wears a different colour of frame", 'サーバを表示しているペインは色の違う枠になります')],
    ]],
    [tr("AI (when init.lua configures it)", 'AI（init.lua で設定したとき）'), [
        [tr(":ai <question>", ':ai 質問'), tr("ask. the question is typed into the chat, and sent when you press Enter", '訊く。質問は会話欄に入るだけで、送るのは Enter を押したとき')],
        [':ai commit', tr("a commit message from the staged diff (Enter signs it)", 'ステージ済み差分からコミットメッセージ（Enter で署名）')],
        [':ai error', tr("explain the shell's last error", 'シェルの直近のエラーを説明')],
        [':ai diff', tr("explain the diff on screen (x on the comparison)", '表示中の差分を説明（差分画面で x）')],
        [':ai log', tr("triage the selected log (errors, likely cause, what to check next)", '選択中のログを診断（エラー・原因・次の確認）')],
        [tr(":aicmd <description>", ':aicmd 説明'), tr("a shell command from a description. it is placed, never run", '説明からシェルコマンドを生成します。置くだけで、実行はしません')],
        [':ime', tr("switch the input method off in vim's normal mode (init.lua's cian.ime)", 'vim のノーマルモードで IME を自動オフ（init.lua の cian.ime）')],
        [tr("  with the IME on", '  IME オンのまま'), tr("the listing keys still work. this build reads the physical key, so no helper is needed", '一覧のキーはそのまま使えます。ウィンドウ版は物理キーを読みます（ヘルパー不要）')],
    ]],
    [tr("Shell panel", 'シェル'), [
        ['Shift+J  /  :shell', tr("the shell panel (it lives in the lower half)", 'シェルパネル（下半分に出る）')],
        ['Esc', tr("back to the files (twice hands Esc to the shell)", 'ファイルへ戻る（Esc 2回でシェルへ渡る）')],
        ['Shift+PgUp / PgDn', tr("back through the output that scrolled past", '流れた出力を遡る')],
        ['Ctrl+Q', tr("interrupt what is running (the same \u005cx03 as Ctrl+C)", '走っているものを中断（Ctrl+C と同じものを送る）')],
        [tr(":!command", ':!コマンド'), tr("run in the shell. % the selection, %f the file, %d the folder", 'シェルで実行。% 選択、%f ファイル、%d ディレクトリ')],
        ['Ctrl+Shift+Enter / :snip', tr("a saved command, sent to the shell (cian.snippets)", '保存したコマンドを選んでシェルへ（cian.snippets）')],
        [':vi / :vim / :nvim', tr("open the file in that editor, in a shell tab of its own", 'そのエディタを新しいシェルタブで開く')],
        [tr(":each command", ':each コマンド'), tr("run once per marked file. {} is the path", 'マーク各ファイルに実行。{} がパス')],
        ['F9 / F10', tr("open / close a shell tab (while the panel has the keys)", 'シェルのタブを開く / 閉じる（パネルにいるとき）')],
        ['F1 / F2', tr("previous / next shell tab", '前 / 次のシェルタブ')],
        ['Shift+F8 / Shift+F9', tr("split left-right / top-bottom", '左右 / 上下に分割')],
        ['Shift+F10', tr("close the split pane (it asks)", '分割パネルを閉じる（確認あり）')],
        ['Shift+F1 / Shift+F2', tr("previous / next pane", '前 / 次のペインへ')],
        ['F1-F8', tr("go straight to shell tab 1-8", 'シェルタブ 1-8 に切替')],
        [tr("Ctrl+Shift+arrows", 'Ctrl+Shift+矢印'), tr("move the dividers", '分割の境界を動かす')],
        ['Ctrl+S  /  :sync', tr("type into every pane at once (one command, four machines)", '全ペインにシンクロ入力（1回打てば全部のシェルへ）')],
        ['F12  /  :zoom', tr("zoom whichever surface has the keys", 'いま選んでいる枠を広げる（もう一度で戻る）')],
        ['Shift+F12', tr("show only this pane / back to the split", 'いまのペインだけを表示／分割に戻す')],
        [':sessionlog', tr("record the shell to a file (again stops it)", 'シェルの記録をファイルに保存する（もう一度で止める）')],
        [tr("drag to select", 'ドラッグで選択'), tr("it is on the clipboard the moment you let go", '放した瞬間にクリップボードへ')],
        [':preview', tr("follow the cursor and show what it is on (again stops)", 'カーソルのファイルを追って表示（もう一度で止める）')],
        ['@  /  :macro', tr("run a macro. it splits and opens the layout it describes", 'マクロを実行します。レイアウトどおりに分割して開きます')],
    ]],
  ];
}

// ヘルプ（?）の読み書きの章を、（章の名前, [キー, 説明] の一覧）の並びで返す。
function helpRowsReading() {
  return [
    [tr("Reading and writing (F3 / Enter)", '読み書き（F3・Enter）'), [
        [tr("where it opens", '開く場所'), tr("in the pane you opened it from. the other listing and the shell stay where they are", '開いたペインの中に開きます。反対の一覧も下のシェルもそのまま残ります')],
        ['F12', tr("fill the window with it, and back", 'ウィンドウいっぱいに広げる／戻す')],
        ['Shift+H / Shift+L', tr("to the left / right listing (vim style, while reading)", '左 / 右の一覧へ（vim のキー操作で、読んでいるとき）')],
        ['Shift+J', tr("to the shell below", '下のシェルへ')],
        ['Tab', tr("to the listing beside it", '隣の一覧へ')],
        [tr("images, PDFs", '画像・PDF'), tr("F3 or Enter shows it as it is (with its dimensions)", 'F3 か Enter でそのまま表示（寸法も出ます）')],
        [tr("a binary", 'バイナリ'), tr("shown in hex; i edits. 0-9 a-f overwrite, Ctrl+S saves (keeping a .bak)", '16進で表示。i で編集。0-9 a-f で上書き、Ctrl+S 保存（.bak を残す）')],
        [tr("  overwrite only", '  上書きのみ'), tr("nothing shifts, so the file cannot change size", 'ずれないので、ファイルの大きさは変わりません')],
        ['Ctrl+S', tr("save (same encoding, same line endings, same BOM)", '保存（元の文字コード・改行・BOM のまま）')],
        ['Esc ×3', tr("close. three in a row (unsaved, the third asks)", '閉じる。3回連続（未保存なら3回目で確認）')],
        ['Backspace ×3', tr("the same, in vim style and only in normal mode", '同じ。vim でノーマルモードのときだけ')],
        ['F3', tr("closes on one press", '1回で閉じる')],
        [tr("F3 with marks", 'F3（マーク中）'), tr("opens every marked file", 'マークした全部を開く')],
        ['F2 / Shift+F2', tr("next / previous open file", '次 / 前の開いているファイル')],
        ['Ctrl+Shift+O', tr("jump by heading (:outline in vim style)", '見出し一覧から飛ぶ（vim では :outline）')],
        ['Ctrl+Shift+B', tr("who last changed each line (:blame in vim style; again hides it)", '各行を最後に変えた人（vim では :blame、もう一度で消す）')],
        [tr("\u2500\u2500 the rest are typed at the command line in vim style \u2500\u2500", '── 以下は vim のキー操作のコマンド行からである。'), tr("set \u201cEditor keys\u201d to vim in T's menu", 'T のメニューで「エディタのキー操作」を vim に')],
        [':sort :rsort :uniq', tr("sort the lines / reverse / drop duplicates", '行をソート / 逆順 / 重複を落とす')],
        [tr(":s/old/new/g", ':s/古い/新しい/g'), tr("replace in the open file", '開いているファイルを置換')],
        [':han :zen', tr("full-width ASCII \u2192 half / half-width kana \u2192 full", '全角ASCII→半角 / 半角カナ→全角')],
        [':expand :unexpand :reindent', tr("tabs \u2194 spaces, and a consistent indent", 'タブ↔スペース、インデントを揃える')],
        [':lf :crlf', tr("change the line endings (written on save)", '改行コードを変える（保存時に反映）')],
        [tr(":%!cmd", ':%!コマンド'), tr("filter through a command. :.!cmd for this line, :'<,'>!cmd for the selection", "コマンドに通す。この行なら :.!cmd、選択範囲は :'<,'>!cmd")],
        [tr("  the bytes", '  渡すもの'), tr("the file's own encoding, both ways. a command that fails changes nothing", 'ファイルの文字コードのまま渡して読み戻します。失敗したときは何も変えません')],
        // cian-tui's words for this pair, and its default: vim is what cian
        // was built around, notepad is the one you hand to a colleague.
        [tr("Editor keys", 'エディタのキー操作'), tr("vim (the default) / notepad. back in the listing, inside T\u2019s menu (:editstyle vim / :notepad too)", 'notepad / vim（既定）。一覧に戻って T のメニューの中（:editstyle vim / :notepad でも）')],
        [tr("  in vim style", '  vim のとき'), tr("opens in normal mode. :w saves, :q closes, :wq both", 'ノーマルモードで開く。:w 保存 :q 閉じる :wq 両方')],
        ['  % ', tr("to the matching bracket (monaco-vim's)", '対応する括弧へ（monaco-vim のもの）')],
        ['  ]] / [[', tr("next / previous heading", '次 / 前の見出しへ')],
        ['  za', tr("fold and unfold", '折り畳む・開く')],
        ['  :enc', tr("re-read under another encoding (no argument cycles)", '文字コードを変えて読み直す（引数なしで順に）')],
        ['  :ws / :ruler', tr("the invisible characters / the column ruler", '見えない文字 / 桁の目盛り')],
        ['Ctrl+E', tr("set the Markdown / back to the source (:render, or :preview in vim style)", 'Markdown を組んで表示 / ソースへ戻る（:render・vim では :preview）')],
        [tr("  :s/old/new/g", '  :s/古い/新しい/g'), tr("replace in this file", 'このファイルを置換')],
        ['  :g/re/d  :v/re/d', tr("delete the matching lines / keep only them", '一致した行を削除 / 一致した行だけ残す')],
        ['  :combine [n][!]', tr("join the next line (! without a space)", '次の行を連結（! は空白なし）')],
        [tr("rectangle", '矩形'), tr("Alt+Shift+arrows selects; Alt+Shift+I/A/C/D for left edge / right edge / replace / delete", 'Alt+Shift+矢印 で選び、Alt+Shift+I/A/C/D で 左端/右端/置換/削除')],
        // **vim の人は Ctrl+V を先に押す。** ここでは貼り付けなので何も起きず、
        // 案内も出ないので止まる。
 // monaco-vim は vim と同じく <C-q> でも矩形に入るので、
        // それを書く。Ctrl+C/X/V を貼り付けに回した結果、Ctrl+X の「引く」が
        // 消えていることも併せて書く（註は `cxvCXV` にある）。
        ['  Ctrl+Q', tr("vim's block selection (Ctrl+V stays paste)", 'vim の矩形選択（Ctrl+V は貼り付けのまま）')],
        ['  Ctrl+A', tr("add 1 to the number under the cursor (Ctrl+X is cut, so there is no key to subtract)", 'カーソルの数に1を足す（Ctrl+X は切り取りなので、引くキーはありません）')],
        ['Ctrl+] / Ctrl+[', tr("move by heading (works in notepad style too)", '見出し移動（notepad のキー操作でも使えます）')],
        [tr("  in notepad style", '  notepad のとき'), tr("Ctrl+C/V/Z/F and the rest of the Windows hand", 'Ctrl+C/V/Z/F など Windows の手が使える')],
        ['jj  /  ｊｊ  /  っｊ', tr("leave insert mode. the last two are what a Japanese IME makes of pressing j twice", '挿入モードを抜ける。後ろ2つは、IME オンで j を2回押したときに出るもの')],
        ['ZZ  /  ZQ', tr("save and close / close without saving", '保存して閉じる ／ 保存せずに閉じる')],
    ]],
  ];
}

// ヘルプ（?）のマーク・ファイル操作・ウィンドウの章を、（章の名前, [キー, 説明] の一覧）の並びで返す。
function helpRowsMarksAndWindow() {
  return [
    [tr("Marks and file operations", 'マークと操作'), [
        ['Space', tr("toggle the mark and step down", 'マーク切替して下へ')],
        ['Shift+Space', tr("toggle the mark and step up", 'マーク切替して上へ')],
        ['v', tr("visual selection (Enter confirms, Esc cancels)", 'ビジュアル選択（Enter 確定・Esc 取消）')],
        [':nobom', tr("strip UTF-8 BOMs (UTF-16 is left alone)", 'UTF-8 BOM を除去（UTF-16 は触らない）')],
        ['Ctrl+A  、:markall', tr("mark everything here. in the viewer, select the whole file", 'ここにある全部をマーク。ビューアではファイル全体を選択')],
        ['V', tr("invert the marks", '全マークを反転')],
        ['c / m / d', tr("copy / move to the other pane / delete (to the trash)", '反対ペインへコピー / 移動 / 削除（ゴミ箱へ）')],
        ['Ctrl+C / Ctrl+X', tr("hold the files (copy / cut)", 'ファイルを保持（コピー / 切り取り）')],
        ['Ctrl+V / y', tr("paste the held files here", '保持したファイルをここへ貼り付け')],
        ['r', tr('Rename', 'リネーム')],
        ['a / A', tr("new file / new folder", '新規ファイル / 新規ディレクトリ')],
        ['p', tr("the path, as text, to the clipboard", 'パス文字列をクリップボードへ')],
        ['Shift+P', tr("the file itself to the clipboard (Finder and Explorer can paste it)", 'ファイルそのものをクリップボードへ（Finder/エクスプローラで貼れます）')],
        [tr("drag a row", '行をドラッグ'), tr("to the desktop or another application. the file itself (the terminal build cannot do this)", 'デスクトップや他のアプリへ、ファイルそのものを渡します（端末版にはできません）')],
        // **Both halves were the wrong way round.** `o` brings the *other*
        // pane's directory here and `O` sends this one across (keys.rs:2604,
        // and cian-tui's own help says so in as many words) — the window's
        // one-line version had it backwards, so pressing `o` expecting to
        // push did the opposite and read as a key that was not implemented.
        // Written out as two rows now, in the terminal build's own words,
        // because the pair is exactly where a single line invites a mix-up.
        ['o', tr("this pane → the other pane’s directory", 'このペインを反対ペインと同じ場所に')],
        ['O', tr("the other pane → this pane’s directory", '反対ペインをこのペインと同じ場所に')],
        ['u / Ctrl+z', tr("undo the last operation", '直前の操作を取り消す')],
        ['Ctrl+r / Ctrl+Shift+z', tr("redo it", 'やり直す')],
        [tr("M / Shift+Enter / right-click", 'M / Shift+Enter / 右クリック'), tr("what can be done to this entry", 'このエントリにできること')],
        ['Esc', tr("clear marks and filter \u2192 then stop what is running", 'マーク・フィルタ解除 → 実行中の操作を中止')],
        [':queue', tr("what is running. x stops one of them", '実行中の操作を見る。x で1つだけ止める')],
    ]],
    // The window and how it looks. It was absent at first, which is why the
    // first person to run this asked whether themes could be chosen at all —
    // twenty-one of them, and `?` did not say the word once.
    [tr("The window and how it looks", 'ウィンドウと見た目'), [
        [tr(":theme  /  \u201cTheme\u201d in T\u2019s menu", ':theme  /  T のメニューの「配色」'), tr("twenty-one palettes. \u2191\u2193 dresses the window as you pass", '配色は 21 種です。↑↓ で選ぶとその場で変わります')],
        [tr(":theme <name>", ':theme 名前'), tr("straight to one by name (dracula, nord, solarized-light \u2026)", '名前で直に（dracula, nord, solarized-light …）')],
        ['F11', tr("full screen, and back", '全画面／戻す')],
        ['F12', tr("zoom whichever surface has the keys (files or shell)", 'キーのある枠を広げる／戻す（ファイルでもシェルでも）')],
        ['Ctrl+= / Ctrl+- / Ctrl+0', tr("bigger / smaller / back", '文字を大きく / 小さく / 戻す')],
        [tr("Ctrl+Shift+arrows", 'Ctrl+Shift+矢印'), tr("move the pane divider (dragging it works too)", 'ペインの境界を動かす（境界のドラッグでも）')],
        [':where', tr("where the config files being read actually are", 'いま読んでいる設定ファイルの場所')],
        [':version', tr("which build this is. the first thing to ask when a fix seems not to have landed", 'いま動いている版です。直らないときは、まずこれを確認してください')],
    ]],
  ];
}

function helpRows() {
  return [...helpRowsMoveAndFind(), ...helpRowsServersAiShell(), ...helpRowsReading(), ...helpRowsMarksAndWindow()];
}

const help = { on: false };

function openHelp() {
    help.on = true;
    el.find.hidden = false;
    el.find.classList.add('help');
    el.findFoot.textContent = tr('Esc or ? closes. the same keys as cian in a terminal', 'Esc か ? で閉じる。端末版の cian と同じキーです');
    const frag = document.createDocumentFragment();
    for (const [group, rows] of helpRows()) {
        const h = document.createElement('div');
        h.className = 'group';
        h.textContent = group;
        frag.append(h);
        for (const [keys, what] of rows) {
            const div = document.createElement('div');
            div.className = 'hit';
            const l = document.createElement('span');
            l.className = 'k';
            l.textContent = keyLabel(keys);
            const v = document.createElement('span');
            v.className = 'w';
            v.textContent = what;
            div.append(l, v);
            frag.append(div);
        }
    }
    el.findHits.replaceChildren(frag);
    el.findHits.scrollTop = 0;
}

function closeHelp() {
    help.on = false;
    el.find.classList.remove('help');
    el.find.hidden = true;
}

/// Help's keys. It scrolls, because the terminal build's help did not and
/// the bottom of it could not be read.
document.addEventListener('keydown', (e) => {
    if (!help.on) return;
    e.stopPropagation();
    if (e.key === 'Escape' || e.key === '?') closeHelp();
    else if (e.key === 'ArrowDown' || e.key === 'j') el.findHits.scrollTop += 40;
    else if (e.key === 'ArrowUp' || e.key === 'k') el.findHits.scrollTop -= 40;
    else if (e.key === 'PageDown' || e.key === ' ') el.findHits.scrollTop += el.findHits.clientHeight - 40;
    else if (e.key === 'PageUp') el.findHits.scrollTop -= el.findHits.clientHeight - 40;
    else if (e.key === 'g') el.findHits.scrollTop = 0;
    else if (e.key === 'G') el.findHits.scrollTop = el.findHits.scrollHeight;
    else return;
    e.preventDefault();
}, true);
