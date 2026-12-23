# 機能から探す：どのソースを読めばよいか

ある機能を直すときに、どのソースから読めばよいかを示す文書です。

- **開発の約束**（破ると何が起きるかと、どの検査が確認するか）は
  [`CLAUDE.md`](../CLAUDE.md) にあります
- **Electron 版とエンジンの受け渡し**は [engine-protocol.ja.md](engine-protocol.ja.md) にあります
- **そう作った理由**は、ソースのコメントにあります。この文書は場所だけを示します

機能ごとに、**入口 → 中心 → 守り → テスト**の順に並べています。行番号は書きません。

> **注意**
> 今この文書にあるのは7つの機能です。残りは順に書き足します。
> 書いていない機能は、`crates/cian-server/src/methods/` の要求の名前から
> 中心の関数を辿ってください。

## 層の並び

どの機能も、層の並びは同じです。画面と操作の層は端末版と Electron 版で異なり、純ロジックの層は共通です。

| 前端 | 並び |
| --- | --- |
| 端末版（正） | 画面 `crates/cian-tui/src/render/` → 操作（キー `crates/cian-tui/src/keys.rs`、`:` のコマンド `crates/cian-tui/src/commands.rs`、ビューア `crates/cian-tui/src/viewer/`、そのほか `crates/cian-tui/src/actions/`） → 純ロジック `cian-core` |
| Electron 版 | 画面 `gui/index.html` と `gui/renderer/`（読み込みの最後に `gui/renderer.js`） → エンジン `crates/cian-server/src/methods/` → 純ロジック `cian-core` |

**`cian-core` は入出力と画面に依存しません。** 両方の前端が同じ判断を使うためです。
依存の向きは、端末版から `cian-core` への一方向に保ってください。

端末版の状態は `crates/cian-tui/src/lib.rs` の `App` が持ちます。起動は
`crates/cian-tui/src/startup.rs`、`App` の作成は `crates/cian-tui/src/app_new.rs`、
主ループは `crates/cian-tui/src/event_loop.rs` です。

**メニューの項目・ダイアログ・入力欄の種類を足すと、処理を書くまでコンパイルが失敗します。**
分岐の最後（`file_menu_item()`・`handle_popup_key()`・`draw_popup()`・`finish_misc_input()`・
`execute_command_action()`）は、残りの種類を `_` でまとめずに、1つずつ書いてあるためです。

## ファイル操作（コピー・移動・削除・リネーム）

| 段 | どこ |
| --- | --- |
| 入口 | `c` / `m`（コピー・移動）、`d`（削除）、`r`（リネーム）、`:renamepattern`（一括リネーム）、`:queue`（操作の一覧） |
| 中心 | 進捗つきのコピーと移動は `crates/cian-core/src/progress.rs` の `copy_many()` と `move_many()`。リネームは `crates/cian-core/src/ops.rs` の `rename_in_place()` と `rename_batch_paths()` |
| 操作の順番待ち | 端末版は `crates/cian-tui/src/actions/jobs.rs` の `start_op_queue()`、エンジンは `crates/cian-server/src/jobs.rs`。どちらも、コピーなどの操作を1件ずつ実行します |
| エンジンの要求 | `copy` / `move` / `delete` / `copyto` / `moveto` / `copyone` / `rename` / `renameplan` / `renameapply` / `undo` / `redo` / `queue` / `cancel` |
| 守り | コピー・移動・削除の前に、必ず確認を表示します。同じ名前のファイルは、利用者が「上書き」を選んだ場合だけ置き換えます。一括リネームは、1件でも失敗したら全件を元の名前に戻します。作成の取り消しは、`undo_create()` がゴミ箱へ移します。取り消しの記録には、作る前に無かったものだけを入れます |
| テスト | `an_unreadable_folder_stops_a_move_from_deleting_it`、`a_batch_that_fails_puts_every_file_back`、`undoing_a_create_moves_it_or_leaves_it`、`a_rename_that_fails_for_permission_is_not_reported_as_a_name_clash` |

## テキストエディタパネル（ファイルを読む・編集する）

| 段 | どこ |
| --- | --- |
| 入口 | `Enter`（選んだペインに開く）、`F3`（反対のペインに開く） |
| 中心 | 読み込みと文字コードは `crates/cian-core/src/viewer.rs` の `view_file()`。文字の編集は `crates/cian-core/src/textops.rs` と `crates/cian-core/src/substitute.rs` |
| 端末版の操作 | `crates/cian-tui/src/viewer/keys.rs` の `handle_viewer_key()`。タブと分割は `crates/cian-tui/src/viewer/tabs.rs`、保存は `crates/cian-tui/src/viewer/saving.rs` の `save_viewer_file()` |
| Electron 版の操作 | `gui/renderer/viewer.js`。編集は Monaco と monaco-vim、保存は `saveFile()` です |
| エンジンの要求 | `view` / `viewpath` / `save` / `saveas` / `encoding` / `eol` / `substitute` / `textop` / `outline` |
| 守り | 保存は、開いたときの文字コード・BOM・改行コードを維持します。開いた後にほかのプログラムが書き換えたファイルと、先頭だけを読んだファイルは、そのまま上書きしません |
| テスト | `closing_the_split_keeps_the_right_half`、`a_terminal_paste_lands_in_the_viewer_in_one_edit`、`q_in_a_split_closes_only_the_half_it_was_typed_into` |

## 設定（`init.lua`）

| 段 | どこ |
| --- | --- |
| 入口 | 起動時の読み込み、`:reload`、ウィンドウ版の設定画面（`:settings`） |
| 中心 | 読み込みは `crates/cian-lua/src/lib.rs` の `load()`。項目の定義は `crates/cian-lua/src/settings_schema.rs` |
| 場所の決め方 | `config_read_path()` と `config_write_path()`。実行ファイルの隣を、利用者の設定のディレクトリより優先します |
| 書き込み | 設定画面の保存は `crates/cian-lua/src/settings_edit.rs`。利用者のコメントと並びを変えずに、値だけを書き換えます |
| 画面 | `gui/renderer/settings.js` の `openSettings()` と `saveSettings()`。端末版に設定画面はありません |
| エンジンの要求 | `settings` / `themes` / `where` / `diag` |
| 守り | 書き込む前に、保存する内容が Lua として読めるかを確かめます。読めない場合は保存しません |
| テスト | `the_config_reference_is_the_one_the_schema_makes`、`the_shipped_sample_survives_block_edits` |

## シェルパネル（画面の下のシェル）

| 段 | どこ |
| --- | --- |
| 入口 | 端末版は `Shift+J`、Electron 版も `Shift+J`（`gui/renderer/shellpanel.js` の `openShell()`） |
| 中心 | 疑似端末は `crates/cian-pty`。今のシェルを返すのは、端末版では `crates/cian-tui/src/panes.rs` の `active_session()`。エンジンでは `crates/cian-server/src/shell.rs` がシェルを管理します |
| コマンドの送信 | 端末版は `run_in_shell()`、エンジンは `write_command()`。**シェルへコマンドを送る処理は、必ずこの2つのどちらかを通してください** |
| 守り | コマンドを送る前に、プロンプトの入力途中の文字を消します（`cian_core::shellwhere::line_clear()`）。消すためのキーはシェルによって違うため、判定をこの関数に集めています |
| 生のバイト列 | 貼り付けと `Ctrl+C` は `shellinput` で送り、入力途中の文字を消しません。入力途中の行に続けて入力する操作のためです |
| テスト | `the_line_is_cleared_with_what_that_shell_understands`、`the_far_shell_wins_over_the_one_cian_started`、`scripts/tui-drive.py` の ⑨ |

**入力途中の文字を消さないと、残った文字とコマンドがつながり、別のコマンドになります。**
たとえば、`clear` と入力して Enter を押下せずに「SSH接続」を選択すると、シェルは
`clearssh user@host` を実行します。

## リモートペイン（SFTP でサーバーを参照する）

| 段 | どこ |
| --- | --- |
| 入口 | `Shift+S`（接続先の一覧）、`:remote`、`:ssh`、右クリックの「SSH接続」 |
| 中心 | 通信は `crates/cian-scp`。端末版は `crates/cian-tui/src/ssh.rs` の `ssh_connect()`、Electron 版は `gui/renderer/commands.js` の `cmdSshPicker()` と `remoteStep()` |
| エンジンの要求 | 接続は `connect` / `connectdone` / `hostkeyaccept` / `disconnect` / `sshhosts`、参照と変更は `remotelist` / `remoteview` / `remotesave` / `remoteop`、転送は `transfer` / `transferas` / `transferplan` / `uploadpaths` / `uploadclip` / `dropfetched`。シェルで接続する `sshshell` は、`crates/cian-server/src/methods/shell.rs` にあります |
| 接続先の設定 | `init.lua` の `cian.ssh{}`。`ssh.lua` があればそちらが正本です。書き込み先は設定画面に表示されます |
| 表示 | ペインの上部には、サーバーのパスを表示します。パスは `PaneView.remote_path` から取ってください。**`cwd` は接続前のローカルのパスです** |
| 守り | 画面で入力されたパスワードは保存しません。接続のたびに入力を求め、接続が終わるまでの間だけ保持します |
| ホスト鍵の照合 | `crates/cian-scp/src/hostkeys.rs`。すべての接続が通る `connect_now()` が、認証の情報を送る前に照合します。確認の画面は、端末版が `answer_host_key()`、Electron 版が `trustHostKey()`。**接続の処理を足す場合も、`connect()` を通してください** |
| テスト | `a_remote_pane_wears_carmine_even_when_it_has_the_keys`、`enter_on_a_remote_directory_lists_it`、`a_remote_side_is_refused_before_anything_is_fetched`、`a_changed_key_stops_before_the_password_is_sent`。`cargo test` は SFTP で通信しないため、変えたら `python3 scripts/remote.py` を実行します |

## 書庫（zip と tar を参照・作成する）

| 段 | どこ |
| --- | --- |
| 入口 | 一覧の行で `Enter`（中に入ります）、`:unzip` / `:extract` / `:untar`（展開）、`:zip` / `:tar` / `:targz`（作成）、右クリックの「圧縮」 |
| 中心 | すべて `crates/cian-core/src/archive.rs` にあります。判定は `kind()`、一覧は `list()`、展開は `extract()`、作成は `create_zip()` と `create_tar()`、中身の変更は `zip_modify()` と `tar_modify()` |
| 対応する形式 | `.zip` `.jar` `.xpi` `.whl` `.epub` `.tar` `.tar.gz` `.tgz` の8つです。`.gz` 単体・`.bz2` `.xz` `.zst` `.7z` `.rar` は対応していません |
| エンジンの要求 | `archivelist` / `archiveview` / `archiveedit` / `archivesave` / `enterarchive` / `extract` / `compress` / `zipadd` |
| 守り | 展開先のフォルダの外を指す項目は、展開しません（`safe_join()`）。リンクの行き先も同じ関数で判定します。暗号化された zip の中身は変更しません |
| テスト | `crates/cian-core/src/archive.rs` の試験のすべて。`a_link_in_a_tar_comes_out_as_a_link`、`member_paths_cannot_escape_the_destination`、`creates_tar_and_tar_gz_that_round_trip` |

> **補足**
> **対応する形式は `.zip` と `.tar.gz` の系統のままとします**（Taketan が決めました）。
> `.7z` `.rar` `.bz2` `.xz` `.zst` に対応するには、形式ごとにクレートを足す必要があります。
>
> **一覧のアイコンと色は、中に入れる形式にだけ付けます。** 判定は
> `cian_core::archive::is_archive()` だけで行い、拡張子の一覧を前端のソースには書きません。
> 検査は `the_archive_look_matches_what_can_be_opened`（cian-core）と
> `only_archives_cian_can_open_look_like_archives`（端末版）の2本です。
> `.7z` などは、種類の欄には「7-Zip」と表示しますが、書庫のアイコンと色は付けません。

## AI（設定したときだけ有効）

| 段 | どこ |
| --- | --- |
| 入口 | `:ai`（質問）、`:aicmd`（説明からコマンドを作成）、右クリックの「AI - simple」 |
| 有効の判定 | `init.lua` の `endpoint` が空のときは無効です。設定していない状態が初期設定です |
| 通信 | `crates/cian-ai` の `chat_with()`。同梱の Python の補助プログラム `crates/cian-ai/cian_ai.py` を、質問のたびに1回起動します |
| 中心 | AI への指示文の作成は `crates/cian-core/src/aiprompt.rs`、接続先の判定は `crates/cian-core/src/shellwhere.rs` の `describe()`、履歴は `crates/cian-core/src/chatlog.rs` |
| 会話のパネル | 端末版は `crates/cian-tui/src/render/chat.rs`、Electron 版は `gui/renderer/chat.js` |
| エンジンの要求 | `ai` / `aierror` / `aihistory`。`:ai commit` の `aicommit` は、`crates/cian-server/src/methods/vcs.rs` にあります |
| 端末版の入口 | `crates/cian-tui/src/ai.rs` の `start_ai_shell_prompt()` が入力欄を表示し、`start_ai_shell_cmd()` が要求を送ります |
| Electron 版の入口 | `gui/renderer/commands.js` の `promptAiCmd()` が入力欄を表示し、`cmdAiCmd()` が要求を送ります |
| 守り | AI が作成したコマンドは、利用者の確認を取ってからプロンプトに入力するだけで、実行しません。質問も入力欄に書き込むだけで、利用者が Enter を押下したときに送信します |
| テスト | `ai_chat_round_trips_a_mock_reply`、`clean_ai_command_strips_fences_and_prose`、`ai_context_facts_are_folded_into_prompts` |

**`:aicmd` は引数が必須です。** `:ai` は引数を省略できますが、`:aicmd` に
やりたいことの説明が無い場合は、エンジンが要求を断ります。メニューから呼び出す場合は、
先に入力欄を表示し、説明を入力してもらう作りにしてください。

### 補助プログラムとの受け渡し

`cian_ai.py` は、1回の起動で1件の質問を処理します。標準入力から JSON を1件読み、
標準出力に JSON を1件書きます。形を変える場合は、`crates/cian-ai/src/lib.rs` の
`ChatRequest` と `cian_ai.py` の両方を直してください。

| 向き | 中身 |
| --- | --- |
| 質問 | `messages`（`role` と `content` の一覧。古い順）・`model`・`endpoint`・`api_version`・`auth_mode`・`api_key`・`api_base_url`・`max_tokens`。画像がある場合だけ `images`（ファイルのパスの一覧） |
| 答え | 成功は `{"ok": true, "content": "…"}`、失敗は `{"ok": false, "error": "…"}` |
| `--check` | 通信せずに、`auth_mode` に必要なパッケージを読み込めるかだけを確かめます |

`auth_mode` は `broker`・`apikey`・`cli`・`mock` のどれかです。`cli` は Claude CLI に質問し、
`mock` は質問をそのまま返します。
