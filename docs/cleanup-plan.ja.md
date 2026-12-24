# ソースの整理と品質の底上げの計画

開発者向けの文書です。cian のソースを、作者以外の開発者が保守できる状態にするための段階と基準を書きます。
手本は、crmaine で先に実施した同じ作業です（crmaine の docs/cleanup-plan.md と docs/code-standards.md）。手順の正本は、skill の quality-uplift です。

ここには、段階の表・始めた時点の件数・既にある検査との対応・利用者に決めてもらうことを書きます。
各段階の結果は、段階を終えた時点でこの文書に追記します。

## 目的

- 1つのファイルを、AI が全体を読める大きさに近づけます。AI は1回に2,000行までしか読めず、離れた場所にある同じ処理を見落とすためです。
- 同じファイルを複数の担当で並行して直せるようにします。1つのファイルを2つの担当が直すと、後から適用した方が先の直しを上書きするためです。
- コメントを、作者以外の開発者が1回読んで意味を取れる形にします。書き方の正本は `CLAUDE.md` の「言葉の決まり」と、利用者の共通の指示（~/.claude/CLAUDE.md）です。

## 段階

上から順に実施します。各段階の終わりに `cargo test --workspace`・`cargo clippy --workspace --all-targets -- -D warnings`・`python3 scripts/verify.py` を実行し、すべて成功することを確かめます。

| 段階 | 作業 | 終わりの基準 |
| --- | --- | --- |
| 0 | 件数を測り、この計画書を書く | この文書に始めた時点の件数と段階の表がある（済み） |
| 1 | コメントの件数の上限の検査を作る。skill の comment-review と同じ判定でソースの全文のコメントを数え、ファイルごと・項目ごとの上限を記録ファイルに置く | 検査が `scripts/verify.py` の `GATES` と CI に入り、わざと増やして失敗した（済み。`scripts/comments.py`） |
| 2 | 行数・関数の長さ・重複の検査を作る。3,000行を超えるファイル・100行を超える関数・10行以上同じ処理が続く組を、記録ファイルより増えた場合に失敗させる | 各検査がわざと増やして失敗した（済み。`scripts/sizes.py`） |
| 3 | 使っていないものを削除する（呼ばれない関数・試験からしか呼ばれない関数） | 削除の一覧を利用者に見せ、削除した（済み） |
| 4 | 大きいファイルを業務の領域と層で分ける。巨大な試験のファイル（tests.rs（分割前））も機能ごとに分ける。移したコードのコメントは同じコミットで直す | 3,000行を超えるファイルが無いか、分けない理由がこの文書にある（済み） |
| 5 | 同じ処理をまとめる。エンジンの要求の振り分けのように1か所に分岐が集まる箇所は、パターン（レジストリなど）にする | 重複の組の件数が始めた時点より減った（済み） |
| 6 | 残りのコメントを全件直す（`scripts/` の検証用のスクリプトを含む） | コメントの指摘が全項目0件、または残す理由が記録にある（済み） |
| 7 | 文の通読。下の5段で、文として自然かを人と同じ方法で読む | 各段の報告と直しがコミットにある（済み） |
| 8 | 試験の見直し。確かめるべきことを確かめていない試験を探して直す | 直した試験ごとに本番のコードを壊し、試験が失敗した（済み） |
| 9 | 全体を通した確認。`scripts/verify.py` の全段・配布物からの起動・実際のキーでの操作 | 通しの結果を `CHANGELOG.md` と `UNREACHED.ja.md` に書いた（済み。Windows の画面を除く） |
| 10 | 文書を今の構成に合わせる（`docs/feature-map.ja.md`・`docs/folder-map.ja.md`・`CLAUDE.md`） | `scripts/designdoc.py` と `scripts/claudemd.py` が通る（済み） |

段階4〜6で移すコードのコメントは、移すコミットと同じコミットで直します。コードを移す際に全行を読むため、別に読み直すより手間が少ないためです。
ただし、コードを1文字も変えずに移すコミットと、コメントを直すコミットは分けます。移した後の差分が場所の移動だけであることを確かめられるためです。

### 文の通読の5段

| 段 | 対象 |
| --- | --- |
| 1 | マニュアル（`README.ja.md`・`crates/cian-tui/src/lib.rs` の画面内マニュアル） |
| 2 | 画面の文言と設定の説明（`tr()` の引数・`gui/renderer.js` の文字列・`crates/cian-lua/src/settings_schema.rs`） |
| 3 | ログ・エラー・エンジンの断り文・AI への指示文（`crates/cian-core/src/aiprompt.rs` など） |
| 4 | コメント（試験のファイルのコメント・失敗時のメッセージを含む） |
| 5 | 設計書と開発者向けの文書（`docs/`・`CLAUDE.md`。`CHANGELOG.md` と `gui/REQUESTS.ja.md` は経緯の記録のため対象外） |

直す観点は、書き方の決まり、主語と目的語の欠け、直訳調、AI 的な表現、冗長（1文80字超・1文に2つの事実）、語のゆれ（画面の名前にそろえる）です。

## コメントの件数の上限の検査

`scripts/comments.py` は、skill の comment-review と同じ判定でソースの全文のコメントを数えます。ファイルごと・項目ごとの上限は `scripts/comments.json` にあります。
CI は手元の skill を持たないため、判定はコピーの `scripts/comment_review.py` で行います。手元で実行した場合は、skill とコピーの中身が違うと失敗します。

| コマンド | 動作 |
| --- | --- |
| `python3 scripts/comments.py` | 上限と比べます。増えた場合だけ失敗します（`scripts/verify.py` と CI から実行されます） |
| `python3 scripts/comments.py --list <ファイルか項目>` | 指摘のあるコメントを1行ずつ表示します |
| `python3 scripts/comments.py --update` | 直して減らした後に、上限を下げます。増えた項目がある場合は更新しません |

skill の判定に無い項目として「英語」を数えます。日本語を含まず、英単語が3つ以上並ぶコメントの塊です（決めたことの①）。

## 大きさの検査

`scripts/sizes.py` は、3,000行を超えるファイル・100行を超える関数・10行以上同じ処理が続く組を数え、記録ファイル `scripts/sizes.json` と比べます。
検査を作った時点で上限を超えていたものは、記録ファイルに載せてあります。ファイルと関数は、記録の行数より伸びた場合と、新しく上限を超えた場合に失敗します。重複は、組の数が増えた場合に失敗します。

| コマンド | 動作 |
| --- | --- |
| `python3 scripts/sizes.py` | 記録ファイルと比べます（`scripts/verify.py` と CI から実行されます） |
| `python3 scripts/sizes.py --list` | 上限を超えたファイル・関数と、重複の組を表示します |
| `python3 scripts/sizes.py --update` | 分けた・まとめた後に、記録ファイルを下げます。増えた項目がある場合は更新しません |

関数の行数は、Rust と JavaScript は中括弧の対応で、Python は ast モジュールで数えます。重複は、空行・コメント・括弧だけの行を除いた10行の並びで比べ、言語が違う組は数えません。

## 1回の作業の手順

1. 範囲（ファイル・関数）を決め、この文書の該当する段階の行に書きます。
2. コードを移します。`cargo build --workspace` と、Electron 版を変えた場合は `node gui/drive.js` で起動を確かめます。
3. 移したコードのコメントを直し、skill の comment-review の指摘を0件にします。
4. 関係する試験と `python3 scripts/kotoba.py` を実行します。
5. 全件の試験と `python3 scripts/verify.py` を実行し、結果を確かめます。終了コードは出力と別に確かめます。
6. コメントの件数の上限を、減った件数で下げます。
7. ファイルを名前で指定して、1つの機能を1つのコミットにします。`git add -A` は使いません。

## 始めた時点の件数（2026-12-22 に測定）

件数は古くなるため、今の値は段階1・2の検査の出力で確かめます。下の表は、減ったかを比べるための始めた時点の値です。
対象は git が管理するソース（`.rs`・`.js`・`.py`・`.html`・`.css`・`.sh`・`.lua`）で、`gui/vendor/` と `gui/node_modules/` は除きました。

### 規模

| 項目 | 値 |
| --- | --- |
| ソースの行数の合計 | 123,739行 |
| Rust のファイル | 100 |
| Rust の試験（`#[test]` の数） | 1,103 |

### 3,000行を超えるファイル

| ファイル | 行数 | 中身 |
| --- | --- | --- |
| tests.rs（分割前） | 17,280 | 端末版の試験のすべて |
| `gui/renderer.js` | 13,144 | Electron 版の画面のすべて |
| render.rs（分割前） | 8,598 | 端末版の描画（ファイルの一覧・ビューア・ダイアログ・状態行・AI の会話） |
| `crates/cian-server/src/main.rs` | 6,937 | エンジンの起動と要求の振り分け |
| `crates/cian-tui/src/lib.rs` | 5,415 | 端末版の状態（`App`）・画面内マニュアル |
| viewer.rs（分割前） | 5,233 | ビューアとエディタのキー操作・置換 |
| actions.rs（分割前） | 4,564 | ファイル操作と入力の確定 |

### 100行を超える関数

本体で76個、試験と検証で10個です。大きいものを挙げます（Rust と JS は中括弧の対応で、Python は ast モジュールで行数を数えました）。

| 関数 | 場所 | 行数 |
| --- | --- | --- |
| `handle_inner` | `crates/cian-server/src/main.rs` | 5,381 |
| `handle_viewer_key_inner` | viewer.rs（分割前） | 1,000 |
| `draw_viewer` | render.rs（分割前） | 876 |
| `handle_mouse_inner` | `crates/cian-tui/src/mouse.rs` | 766 |
| `draw_simple_dialog` | render.rs（分割前） | 710 |
| `run_command` | `crates/cian-tui/src/commands.rs` | 524 |
| `install_api` | `crates/cian-lua/src/lib.rs` | 523 |
| `viewer_edit_operator` | viewer.rs（分割前） | 435 |
| `draw_frame` | render.rs（分割前） | 405 |
| `drawSettings` | `gui/renderer.js` | 400 |

300行を超える本体の関数は17個、200行を超えて300行までは12個です。ファイルごとでは `render.rs` が15個、`renderer.js` が9個、`viewer.rs` が8個、`lib.rs` が7個です。

### 10行以上同じ処理が続く組

crmaine の check-duplicates.py と同じ数え方です（空行・コメント・括弧だけの行を除き、10行の並びが2か所以上で一致する組）。

| 対象 | 組 | 主な場所 |
| --- | --- | --- |
| 本体 | 17 | `crates/cian-core/src/archive.rs`（4組）・`crates/cian-scp/src/lib.rs` の送信と受信（2組）・`actions.rs` と `gitui.rs` と `viewer.rs`（3組）・`main.rs` と `ai.rs` |
| 試験と `gui/drive.js` | 10 | tests.rs（分割前）（7組）・`gui/drive.js`（3組） |
| `scripts/` | 0 | |

### コメントの指摘

skill の comment-review の判定（~/.claude/skills/comment-review/comment_diff.py）で、ソースの全文のコメントを数えました。1つのコメントの塊に同じ項目が複数あっても1件と数えます。

| 項目 | 件数 | 主な中身 |
| --- | --- | --- |
| 長さ | 8,022 | 3行以上の塊・1行90字超・1文80字超 |
| ダッシュ | 2,293 | 大半は、見出しの前後を罫線の記号で囲んだコメント。`scripts/kotoba.py` の項目⑥は罫線を数えないため0件です |
| 太字 | 1,110 | `**…**` |
| 指示語 | 575 | この・その・ここ・それ |
| AI 的な言い回し | 80 | 必ず・確実に・することで など |
| 経緯 | 40 | 以前は・〜に直した など |
| macOS | 35 | Mac だけの事情の説明 |
| 日付 | 16 | 値の説明として残している日付を含みます |
| 作った言い回し | 12 | 大半は `scripts/kotoba.py` の言い換えの表そのもの |
| 合計 | 12,183 | |

領域ごとの件数です。

| 領域 | 件数 |
| --- | --- |
| `crates/cian-tui`（本体） | 3,878 |
| `gui/` | 2,912 |
| `crates/cian-core` | 1,495 |
| tests.rs（分割前） | 1,131 |
| `crates/cian-server` | 1,060 |
| `scripts/` | 887 |
| `crates/cian-lua` | 484 |
| そのほか（`cian-scp`・`cian-pty`・`cian-ai`・`cian-bin`・`examples`・`packaging`） | 336 |

### コメントの言語

コメントの塊の約8割が英語です。英語のコメントは、上の項目のうち長さ・ダッシュ・太字だけが数えられ、指示語・AI 的な言い回し・文体の検査（`scripts/kotoba.py` の項目⑧・⑩）の対象になりません。

| 領域 | 英語の塊 | 日本語の塊 |
| --- | --- | --- |
| `crates/cian-tui` | 4,294 | 198 |
| `crates/cian-core` | 1,252 | 109 |
| `gui/` | 880 | 472 |
| `crates/cian-server` | 463 | 87 |
| `crates/cian-lua` | 218 | 209 |
| `scripts/` | 26 | 538 |
| そのほか | 244 | 41 |
| 合計 | 7,378（18,928行） | 1,654（6,474行） |

### 使っていないものの候補

名前の出現を数えた候補です。段階3で1件ずつ確かめた結果は、下の「段階3の結果」にあります。

## 既にある検査と段階の対応

cian には既に多くの検査があります。作り直さず、足りない部分だけを足します。

| 段階 | 既にある検査 | 足りないこと |
| --- | --- | --- |
| 1 コメントの上限 | `scripts/kotoba.py` の項目⑤（作った言い回し）・⑥（文中のダッシュ）・⑦（日付）・⑧（敬体）・⑩（体言止め）。手元の Mac だけで動く hook と pre-commit（差分のコメントだけを見る） | 長さ・太字・指示語・AI 的な言い回し・経緯・見出しの罫線を、全文で数えて上限と比べる検査。CI では動いていない |
| 2 行数・関数・重複 | `scripts/audit.py` の重複（似ている関数の組を表示する。終了コードは常に0で、失敗しない）。Rust の依存の向き（`cian-tui → cian-core`）は、逆向きにすると Cargo のビルドが失敗する | 3,000行の上限・100行の関数の上限・10行の重複の組を、記録ファイルより増えたら失敗させる検査 |
| 3 使っていないもの | Rust の `dead_code` の警告（`cargo clippy -D warnings`）。`scripts/audit.py` の死にコード（使われない `pub`・`#[allow(dead_code)]`・辿り着けないメニュー項目とコマンド）と、JS の二重の定義と未定義の呼び出し | 試験からしか呼ばれない関数。`gui/renderer.js` のどこからも呼ばれない関数 |
| 4 分割 | 無し | 段階2の行数の検査が、分けた後の増加を止めます |
| 5 重複のまとめ | `scripts/audit.py` の重複（表示だけ） | 段階2の重複の検査が、まとめた後の増加を止めます |
| 6 コメントの全件 | 段階1と同じ | 段階1の検査の上限を0に近づけます |
| 7 文の通読 | `scripts/kotoba.py` の項目①〜④（画面の文言を語の一覧で数える）・`scripts/i18n.py`・`scripts/parity.py`・`scripts/names.py`。`skills/massara-check` | 文として自然かを読む手順（機械では数えられないため、担当が通読します） |
| 8 試験の見直し | `scripts/mutate.sh`（記録ファイル `gui/REQUESTS.ja.md` の検査を壊して確かめる）。`scripts/sweep.py`・`scripts/states.py`・`scripts/inject.py` | 試験そのものが本番の関数を通っているかの見直し |
| 9 全体の確認 | `scripts/verify.py`（`GATES`・本物で動かすもの・届かないものの一覧）・`scripts/tui-drive.py`・`gui/drive.js`・`scripts/remote.py`。CI の `scripts/buildstamp.py`・`scripts/winstart.py` | 無し（既にある手順で行います） |
| 10 文書 | `scripts/designdoc.py`・`scripts/protocol.py`・`scripts/claudemd.py`・`scripts/configcover.py`・`scripts/settingscover.py`・設定の一覧の生成の試験 | 無し |

## 段階3の結果（使っていないものの削除）

Rust と JavaScript の関数は、本体のコードで名前が現れる回数を数え、定義の行しか無いものを候補にしました。Python の関数は ast モジュールで同じように数えました。候補は1件ずつ、呼び出しを消したコミットを `git log -S` で辿って確かめました。

| 削除したもの | 場所 | 理由 |
| --- | --- | --- |
| OS のアイコンを表示する関数と、ホストの受信処理 | `gui/renderer.js`・`gui/preload.js`・`gui/main.js` | アイコン表示を外した際に、呼び出しだけが消えて関数が残っていた |
| AI の調べ物の結果に「途中で打ち切った」と添える関数 | `gui/renderer.js` | 呼び出す2つのコマンド（`aijunk`・`aisearch`）を外した際に残っていた |
| 状態の印を文字列にする関数と、文字列から戻す関数 | `crates/cian-core/src/stamp.rs` | ノートを撤去した後は、往復を確かめる試験からしか呼ばれていなかった。試験も削除した |
| パスを正規化する関数 | `crates/cian-core/src/lib.rs` | 試験からしか呼ばれていなかった。試験は `dunce` を直接呼ぶ形にした |
| 常に飛ばす計測の試験4つ | `crates/cian-core/src/lib.rs`・render.rs（分割前）・tests.rs（分割前） | `#[ignore]` で実行されず、外部のデータ（環境変数 `CIANPERF_DATA`）を要るものもあった |
| 文字の桁を数える関数 | `scripts/tui-drive.py` | どこからも呼ばれていなかった |

残したものと理由です。

| 残したもの | 場所 | 理由 |
| --- | --- | --- |
| 試験の入口の関数（`open_palette_for_test`・`start_file_scan_for_test`・`start_ai_chat`） | `crates/cian-tui/src/palette.rs`・`crates/cian-tui/src/ai.rs` | `#[cfg(test)]` が付いており、配布物には入らない。試験が状態を直接作るための入口である（決めたことの③） |
| 設定の一覧を作る関数（`config_reference_markdown`） | `crates/cian-lua/src/settings_schema.rs` | 試験から呼んで `docs/config-reference.ja.md` を作り直す（決めたことの③） |
| 1フレームの描画にかかる時間を測る試験（`frame_cost`） | tests.rs（分割前） | 実行のコマンドが文書にあり、描画を変える前後で測るために使う |
| トレイトの実装（`set_window_title`・`check_server_key`） | `crates/cian-pty/src/lib.rs`・`crates/cian-scp/src/lib.rs` | 呼び出しはライブラリの側にあり、名前で現れない |

## 段階4の結果（分割）

### エンジンの要求の振り分け

`crates/cian-server/src/main.rs` の1つの関数（5,381行）にあった165個の分岐を、要求ごとの関数に分け、業務の領域ごとのファイル（`crates/cian-server/src/methods/`）に置きました。
各ファイルの `METHODS` に要求の名前と関数の組を並べ、`crates/cian-server/src/methods/mod.rs` が名前から関数を引きます（レジストリ）。
分岐の中身は1文字も変えずに移し、字下げだけを関数の深さに合わせました。

| ファイル | 領域 |
| --- | --- |
| `panes.rs` | ペインの一覧・カーソル・マーク・タブ・履歴・絞り込み・並べ替え |
| `files.rs` | ファイル操作（コピー・移動・削除・名前の変更・属性・取り消し） |
| `view.rs` | 閲覧と編集（ビューア・エディタ・置換・Office・Markdown） |
| `search.rs` | 検索と比較 |
| `archive.rs` | 書庫 |
| `vcs.rs` | バージョン管理（git と svn） |
| `shell.rs` | シェルの端末 |
| `remote.rs` | リモート（SSH と SFTP） |
| `settings.rs` | 設定・ショートカット・ブックマーク・マクロ・テーマ |
| `ai.rs` | AI |
| `desktop.rs` | OS との連携 |

同じ名前が2つの表にあると、後の表の処理が使われなくなります。名前が重複した場合は試験の `every_method_name_is_in_one_table_only` が失敗し、`scripts/protocol.py` は表から名前を読みます。
分けた結果、100行を超える関数が11個残りました（最大は `on_transfer` の193行）。関数を段に分ける作業で減らします。

### 端末版の描画（render）

描画の関数を、描く対象ごとに `crates/cian-tui/src/render/` の12のファイルへ移しました。`crates/cian-tui/src/render/mod.rs` には、画面全体を組み立てる関数と、どのファイルからも使う部品が残ります。

| ファイル | 描く対象 |
| --- | --- |
| `pane.rs` | ファイルの一覧のペイン（タブ・見出し・行・アイコン） |
| `shell.rs` | シェルの端末のペイン |
| `status.rs` | 状態行・コマンドの入力行・キーの案内・進捗バー |
| `preview.rs` | プレビューのパネルと画像 |
| `style.rs` | 色と文字の形（構文の色・コントラスト・選択の背景） |
| `chat.rs` | AI の会話・会話の履歴・コミットのメッセージ |
| `dialogs.rs` | 確認のダイアログと、一覧の見直しのダイアログ |
| `editor.rs` | テーマの選択と、エディタのモードと入力欄 |
| `lists.rs` | マニュアル・コンテキストメニュー・SSH・スニペット・検索の結果などの一覧 |
| `viewer.rs` | ビューアとエディタの本体 |
| `compare.rs` | フォルダの比較・差分・書庫の中 |
| `pickers.rs` | パレット・ディスクの使用量・git のログ・マクロと、並べ替え・文字コード・色の選択 |

### 端末版のビューア（viewer）

ビューアの `impl App` の関数を、操作の種類ごとに `crates/cian-tui/src/viewer/` の7つのファイルへ移しました。

| ファイル | 操作 |
| --- | --- |
| `keys.rs` | キーをモードごとの処理へ振り分ける |
| `tabs.rs` | タブ・分割・差分の表示・検索の移動 |
| `textops.rs` | 文字コードの選び直し・折りたたみ・シェルのフィルタ・置換（:s） |
| `editing.rs` | 編集の演算子・矩形の編集・挿入のキー・16進のエディタ |
| `saving.rs` | 保存・取り消し・クリップボード・貼り付け・Markdown のプレビュー |
| `vimkeys.rs` | vim のキー（回数・移動・演算子・マーク・ジャンプ） |
| `replacebar.rs` | 置換のバー・新しいファイル・名前を付けて保存・外部のエディタ・Mermaid |

### 端末版の最上位（lib.rs）と操作（actions）

`crates/cian-tui/src/lib.rs` は、型の定義と `App` を残し、関数を11のファイルへ移しました。`App` の定義は最上位に残し、分けたファイルにはそれぞれ `impl App` を書きます。

| ファイル | 中身 |
| --- | --- |
| `menu_item.rs` | コンテキストメニューの項目と、その表示名と説明 |
| `keyinput.rs` | 押されたキーを、端末に送るバイト列へ変える処理 |
| `textedit.rs` | 入力欄の文字列を、文字の位置で編集する処理 |
| `paths.rs` | 入力されたパスの展開 |
| `manual.rs` | マニュアルの章と行 |
| `startup.rs` | 起動の準備と、版と使い方の文言 |
| `event_loop.rs` | 入力と描画を繰り返す主ループ |
| `app_new.rs` | `App` を作る処理 |
| `focus.rs` | ペインの参照・フォーカスの移動・OS で開く操作 |
| `session_log.rs` | シェルの出力の記録 |
| `background.rs` | 裏で動いている処理の結果の受け取り |

actions.rs（分割前）の `impl App` は、操作の種類ごとに `crates/cian-tui/src/actions/` の11のファイルへ移しました（ファイル操作・報告・ショートカット・シェルへの送信・開く操作・差分・属性・検索・設定とテーマ・処理の実行・入力の確定）。

分けたことで、`scripts/i18n.py` の取りこぼしが見つかりました。`scripts/i18n.py` はファイルの最初の `#[cfg(test)]` から後ろを読まないため、先頭近くに `#[cfg(test)] mod ai_parse;` がある lib.rs は、ほぼ全体が検査されていませんでした。
中身を持つ試験のモジュールでだけ切る形に直し、日本語しか無い1件に英語を付けました。lib.rs の末尾に日本語だけの文字列を足すと失敗することを確かめました。

### 端末版の試験（tests）

tests.rs（分割前）の試験を、試験の本文が呼ぶ関数（`viewer_on` など）と試験の名前の語で領域に振り分け、`crates/cian-tui/src/tests/` の14のファイルへ移しました。補助の関数は `crates/cian-tui/src/tests/mod.rs` に残し、各ファイルは `use super::*;` で使います。
分ける前と後で、試験の本数（cian-tui で 628本）は同じです。

| ファイル | 試験の対象 |
| --- | --- |
| `editor.rs` | エディタの編集（vim の演算子・挿入・取り消し・保存） |
| `viewer.rs` | ビューアの表示・検索・移動・文字コード |
| `viewpanel.rs` | ビューアのパネル（ドッキング・分割・タブ・フォーカス・マウス） |
| `ai.rs` | AI の会話・履歴・AI への指示 |
| `remote.rs` | SSH・SFTP・リモートのペイン |
| `shell.rs` | シェルの端末のペイン |
| `compare.rs` | 差分・フォルダの比較・書庫 |
| `theme.rs` | テーマ・色・コントラスト |
| `render.rs` | 画面の描画（幅・枠・状態行・キーの案内） |
| `mouse.rs` | マウスの操作 |
| `popups.rs` | ダイアログ・メニュー・パレット・設定 |
| `files.rs` | ファイル操作 |
| `search.rs` | 検索・grep・絞り込み・パスへの移動 |
| `panes.rs` | ファイルの一覧のペイン |

`scripts/audit.py`・`scripts/deadline.py`・`scripts/i18n.py`・`scripts/kotoba.py`・`scripts/widths.py` は、`tests.rs` という名前で試験を除外していました。`tests` というフォルダの中も試験として扱う形に直しました。

### ウィンドウ版の画面（gui/renderer.js）

`gui/renderer.js`（13,060行）を、元の並びのまま連続した区間に切り、`gui/renderer/` の26のファイルへ移しました。`gui/renderer.js` には、読み込みの最後に動く部分（書体の大きさ・前回の状態の復元・最初の描画）だけを残しました。
`gui/index.html` は、元と同じ順にファイルを読み込みます。元の順を保つのは、キーを受け取る処理（listener）が登録の順に動くためです。順が変わると、別の処理が先にキーを受け取ります。
crmaine の組み立てが、同梱した cian の renderer.js の有無を確かめているため、`gui/renderer.js` の名前は残しました。

| ファイル | 持つもの |
| --- | --- |
| `core.js` | 画面全体の状態（`state`・`el`）・言語・状態行・一覧の描画・エンジンへの問い合わせ |
| `operations.js` | ファイルの操作・入力欄・絞り込み・ファインダー |
| `look.js` | 配色・表示の切り替え・アイコン・キーの案内 |
| `menus.js` | 切り替えの一覧とメニュー |
| `help.js`・`panes.js`・`keymap.js` | ヘルプ・ペインの操作・キーの割り当て |
| `settings.js`・`chat.js`・`report.js` | 設定画面・AI との会話・結果の一覧 |
| `viewer.js`・`vimtext.js`・`editorcommands.js` | ビューアとエディタ |
| `commands.js`・`cmdline.js`・`filecommands.js`・`misccommands.js` | `:` コマンド |
| `compare.js`・`archive.js` | 比較・書庫・バージョン管理 |
| `shellpanel.js`・`shell.js` | シェルのパネル |
| `themes.js`・`system.js`・`layout.js`・`drop.js`・`events.js` | テーマと表示幅・OS との受け渡し・大きさの配分・ファイルの受け取り・エンジンからの通知 |

分ける前に、読み込みの時点で動くコード（関数の外の呼び出し）が、後のファイルで宣言される名前を使っていないことを、構文の解析（acorn）で確かめました。該当は0件です。

画面のソースを読む検査（`scripts/audit.py`・`configcover.py`・`i18n.py`・`keycover.py`・`kotoba.py`・`names.py`・`parity.py`・`protocol.py`・`widths.py`）と `gui/drive.js` は、`scripts/guisrc.py` が `gui/index.html` から取った一覧を読む形に直しました。一覧を `index.html` から取るのは、ファイルを足したときにそのファイルだけ検査から外れることを防ぐためです。
どの検査も、分ける前と同じ件数を報告することを確かめました（報告の中のファイル名と行番号だけが変わります）。`gui/pack.js` の出口の検証も、`index.html` が読み込むファイルをすべて確かめます。

依頼の記録の50行は、依頼を満たすコードがあるファイル（37行）か `gui/renderer` のフォルダ（12行）に向け直しました。画面のどこにも出てはいけない語を調べる1行（4）は、`gui/renderer.js+gui/renderer` と書き、両方を合わせて調べます。この書き方のために、`scripts/requests.py` は `+` でつないだ対象を読むようにしました。

### 依頼の記録（gui/REQUESTS.ja.md）

依頼の記録の各行には、依頼を満たすコードがあるファイルと、確かめる条件が書いてあります。分けたことで19行が分ける前のファイルを指したため、利用者の確認を得て、次のように直しました。条件そのものは弱めていません。

| 直し方 | 行 |
| --- | --- |
| 同じ条件のまま、コードが移った先のファイルに向け直す | 24・27・40・153・155・179・204・690・694・724 |
| 条件の部品が複数のファイルに分かれたため、フォルダを指定する（`scripts/requests.py` がフォルダの中をつなげて読む） | 214・232・686・707・708 |
| 振り分けの書き方が変わったため、条件を表の書き方 `("zipadd", Session::on_zipadd)` に合わせる | 29・36・39・707 |
| 見出しの罫線を外したコメントに、条件を合わせる | 121 |

フォルダを指定した行は、部品の1つを消すと失敗し、フォルダが無い場合も失敗することを確かめました。

### 分けたフォルダを読まない検査

ファイルを分けると、`crates/*/src/*.rs` の形でファイルを集める検査は、フォルダの中を読まなくなります。検査は失敗せず、対象が減ったまま通ります。
そのため、`scripts/widths.py`・`scripts/kotoba.py`・`scripts/i18n.py` はフォルダの中まで読む形に、`scripts/audit.py`・`scripts/names.py`・`scripts/parity.py` と試験の `include_str!` は分けた後のファイルを読む形に直しました。
`scripts/widths.py` と `scripts/kotoba.py` は、分けたファイルに誤りを足すと失敗することを確かめました。

### 大きさの検査の数え方

`scripts/sizes.py` は、関数の始まりを探す正規表現の先頭を `^\s*` と書いていました。`\s` は改行にも当たるため、関数の上の空行とコメントまで関数の行数に数えていました。
行の頭の空白だけ（`^[ \t]*`）に直した結果、100行を超える関数は96個ではなく90個になりました。始めた時点の件数の表は、直す前の数え方の値です。

## 段階5の結果（重複と長い関数）

| 項目 | 前 | 後 |
| --- | --- | --- |
| 10行以上同じ処理が続く組 | 28組 | 0組 |
| 100行を超える関数 | 90個 | 2個 |

残した2個は、`crates/cian-tui/src/app_new.rs` の `new`（`App` の全項目に初期値を入れる処理）と、`crates/cian-tui/src/menu_item.rs` の `label`（`scripts/parity.py` が書き方を照合する表）です。どちらも途中で分けると、項目の一覧が2か所に分かれます。

### 分けたことで弱くなった点

`match` を複数の関数に分けた箇所の一部は、最後の分岐を `_ => return false` にしています。`Popup` や `MenuItem` の種類を足して処理を書き忘れても、コンパイルは成功します。

### 直した検査

- `scripts/sizes.py` は、本体が `{` で始まらないアロー関数を、次の関数の終わりまで数えていました。式の終わりまで数える形に直しました。
- `gui/drive.js` の `--commands` は、`:new` の下書きを閉じないまま次のコマンドを入力していました。下書きは Esc を3回押下して閉じます。
- 画面の文の句点を調べる試験（`nothing_cian_says_ends_in_a_full_stop`）と、フォントに無い字を調べる試験（`no_glyph_the_font_lacks_reaches_the_screen`）は、`crates/cian-tui/src` の直下だけを読んでいました。`crates/cian-tui/src/actions`・`crates/cian-tui/src/render`・`crates/cian-tui/src/viewer` も読む形に直し、ビューアのファイルに誤りを足すと失敗することを確かめました。

## 段階6の結果（コメント）

全部のソースのコメントを日本語の である調 に書き直し、別の関数に付いていた説明を本来の関数へ移しました。コメントを除いたコードが、書き直しの前と同じであることをファイルごとに照合しました。
残った指摘の件数は `python3 scripts/comments.py` が表示します。残したのは、検査の例外の理由・規則そのものを書いた行・1行で書く必要があるコマンドの例・画面の文言の決まりの全文です。

書き直す際に見つけた、使っていない項目 `message_fresh` と、判定をしない試験 `probe_rows` は削除しました。

`scripts/verify.py` の使用例など、長い説明の一部は短くなりました。設計書に戻すかどうかは、下の「段階10の結果」に書いてあります。

## 段階7の結果（文の通読）

ファイルが重ならない10組に分けて、文を1つずつ読みました。段2と段3は、同じファイルに文言とエラーの文が混ざっているため、1つにまとめました。
直した文の多くは、主語と条件の欠け、話し言葉、「—」でつないだ文でした。実在しないキーの案内や、コードと合わない説明も、ソースで確かめて直しました。

`CLAUDE.md` は、作業の決まりそのものを書いた文書のため、段5の対象から外しました。直す場合は、利用者の確認を取ります。

## 段階8の結果（試験の見直し）

| 形 | 直し方 |
| --- | --- |
| 対象が無い、または0件の場合も合格する | 件数の下限を置く。試験に必要なツールが無い場合は、CI でだけ失敗させる |
| 本番の関数を呼ばない・一部しか見ていない | 利用者に見える結果（内容・状態・メッセージ）を比べる |
| 名前と、確かめている内容が違う | 名前に合う確認を足すか、名前を直す |

直した試験ごとに本番のコードを壊し、試験が失敗することを確かめました。検査のスクリプトも、対象のソースを壊して失敗することを確かめました。

端末版の分岐の最後を `_` で受けると、種類を足したときの書き忘れを検知できません。メニュー・ダイアログのキーと描画・入力欄・割り当てできる操作の5か所は、残りの種類を1つずつ書く形にしました。
ダイアログごとの文とボタンを選ぶ関数は `_` のままです。画面を足した場合は、`every_popup_behaves` の試験が、一覧に無い画面を検知します。

## 段階9の結果（全体の確認）

`scripts/verify.py` の全段と、`node gui/pack.js` で作った Mac の配布物からの起動を確かめました。配布物では、一覧の表示・キーでのファイルの表示・書体の読み込み・版とコミットの表示を確かめました。
Windows の画面は、版を公開した後に、3.5.6 の資材で確かめました。見つけた不具合と直した内容は、下の「3.5.6 を Windows の画面で確かめて見つけた不具合」にあります。

確かめる間に見つけた次の不具合は、利用者の確認を取って直しました。内容は [CHANGELOG.md](../CHANGELOG.md) にあります。

- 作成の取り消しで、元からあるファイルが消える
- 作成の取り消しが、作成した後に編集したファイルを、ゴミ箱を使わずに削除する
- 配布物を起動するときに渡したフォルダを開かず、ホームを開く
- `password_cmd` に複数のコマンドを書くと、時間の上限を過ぎても待ち続ける
- 切り替えのメニューで変えたエディタのキー操作が、開いているファイルに適用されない
- `:officelink` が、同じ名前の `.url` があっても、確認せずに上書きする

次の不具合は、直していません。直す前に利用者の確認を取ります。

| 不具合 | 場所 |
| --- | --- |
| 名前の変更を取り消せなかった場合も、取り消しの記録から外れ、やり直しの記録に入る | `crates/cian-server/src/methods/files.rs`・`crates/cian-tui/src/actions/jobs.rs` |
| ビューアの `:` と `/` の入力欄で、Ctrl+V を押下しても貼り付けられない | `crates/cian-tui/src/viewer/keys.rs` |
| ウィンドウ版で権限の無いファイルを開くと、開けない理由が表示されない | `crates/cian-server/src/wire.rs` |

### 3.5.6 を Windows の画面で確かめて見つけた不具合

Release の 3.5.6 の資材を、Windows 11 の仮想環境で動かして見つけました。6件とも、利用者の確認を取って直しました。直した後の画面は、Mac の端末と、試しに作った Windows 版（`e8bef2c`）で確かめました。6件とも正しく動きました。

| 不具合 | 直した内容 |
| --- | --- |
| 端末版で、消えるはずの文字が画面に残る | 塗り直しの回に、空白も含めて全部のセルを端末へ送ります（`crates/cian-tui/src/event_loop.rs` の `paint_frame`） |
| README のとおりに `cian.sharepoint` を書くと、`init.lua` の全体が構文エラーになる | `path = …` を受け付け、README の例を直しました。`["local"] = …` も引き続き使えます |
| 端末版の SFTP で `password_cmd` が時間切れになると、理由が違い、待つ間は画面が止まる | 別のスレッドで待ち、失敗した理由を表示します（`crates/cian-tui/src/secret_wait.rs`）。60秒の上限は変えていません |
| 端末版の `:touch` で作ったファイルを、`u` で取り消せない | 新しく作ったファイルだけを、取り消しの記録に入れます |
| `:officelink` の動作が、前端で違う | 両方の前端で、文書と同じ場所に作り、対象を Office の文書と PDF にそろえました |
| 日本語の画面に、英語の文が残る | 端末版の文に日本語を足し、残りを見つける試験を足しました（`crates/cian-tui/src/tests/wording.rs`） |

6件の差分を読み直して、シェルの SSH のパスワードが、違うサーバーに届く経路を見つけ、直しました。端末版は、接続の直後にシェルを切り替えた場合と、最初のシェルの起動を待つ間に別のタブを開いた場合です。両方の前端に、同じシェルで続けて接続した場合と、入力待ちのシェルで接続を始めた場合もありました。試験は `crates/cian-tui/src/tests/remote.rs` と `crates/cian-server/src/shell.rs` にあります。

Windows の画面で確かめる間に、ウィンドウ版の一覧で選択に使った Enter が、シェルにも入力されることを見つけ、直しました（`gui/renderer/shell.js`）。シェルがパスワードを待っている場合に、空のパスワードを送っていました。直した後の動作は、作り直した Windows 版（`18aeb90`）の両方の前端で確かめました。試験は `gui/drive.js` にあります。

`scripts/verify.py` の「ウィンドウ版 AI（CLI）」の段は、手元の Claude CLI がログインしていないため省きました。今回の修正と関係がなく、Ollama の段が成功しているためです。

直して確かめる間に、次のことを見つけました。どれも直していません。ファイルの内容が失われるものはありません。

| 見つけたこと | 場所 |
| --- | --- |
| 端末版の `:mkdir` で作ったディレクトリと、`:officelink` で作った `.url` を、`u` で取り消せない。ウィンドウ版は取り消せる | `crates/cian-tui/src/commands.rs`・`crates/cian-tui/src/actions/search.rs` |
| ウィンドウ版のシェルで SSH に接続するとき、`password_cmd` を待つ間（最大60秒）は、ほかの操作に応答しない。失敗した場合は、理由を表示せずに接続する | `crates/cian-server/src/methods/shell.rs` の `on_sshshell` |
| ファイル操作・書庫・接続の失敗の詳しい理由と、`init.lua` の書き間違いの説明に、英語が残っている。両方の前端が使うクレートで文を作り、表示の言語を渡していない | `crates/cian-core`・`crates/cian-lua`・`crates/cian-scp` |
| `cian -h` の使い方が英語である | `crates/cian-tui/src/startup.rs` の `usage_text` |
| 端末版の状態行の色を文の語で決めるため、`fail` や `error` を含むホスト名では、正常な表示も赤になる | `crates/cian-tui/src/render/status.rs` の `message_color` |

## 段階10の結果（文書）

段階6で短くした説明は、次のように決めました。

| 説明 | 決めたこと |
| --- | --- |
| `scripts/verify.py` の使用例 | 戻さない。[verify-plan.ja.md](verify-plan.ja.md) に同じ表がある |
| `scripts/release-asset.py` の注意（ワークフローを実行し直すと `SHA256SUMS` を上書きする） | `packaging/release-notes.md` の、資材を後から足す説明に書いた |
| `examples/cian-ime.ps1` の設定の例 | 戻さない。`examples/init.lua` に同じ例がある |
| `crates/cian-ai/cian_ai.py` の JSON の形 | [feature-map.ja.md](feature-map.ja.md) の AI の章に書いた |

## 分け方の案（段階4）

crmaine と同じく、行数ではなく業務の領域と層で分けます。cian のクレートは、既に層ごとに分かれています。

| 層 | cian のクレート |
| --- | --- |
| 入口（画面・要求の受け取り） | `crates/cian-tui`（端末版）・`crates/cian-server`（エンジン）・`gui/`（Electron 版） |
| ドメイン（入出力を持たない判断） | `crates/cian-core` |
| インフラ（外部との入出力） | `crates/cian-pty`・`crates/cian-scp`・`crates/cian-ai`・`crates/cian-lua` |

業務の領域は、ファイル操作・閲覧と編集・書庫・差分とバージョン管理（git・svn）・リモート（SSH・SFTP・クラウド）・AI・シェルと端末・設定とマクロ・画面の共通部品です。

| ファイル | 分け方の案 |
| --- | --- |
| `crates/cian-server/src/main.rs` | `handle_inner` の要求の分岐を、領域ごとのモジュールに分ける。要求の名前から処理を引く表（レジストリ）にし、`scripts/protocol.py` が名前の一致を確かめる |
| renderer.js（分割前） | 領域ごとのスクリプトに分け、`gui/index.html` から順に読み込む。読み込む順番で画面が開かなくなる危険があるため、`node gui/drive.js` で確かめながら少しずつ移す |
| render.rs（分割前） | 描画する対象（ファイルの一覧・ビューア・ダイアログ・状態行・プレビュー・AI の会話）ごとに、render という名前のフォルダの下のモジュールへ分ける |
| viewer.rs（分割前） | キー操作・編集の操作・置換を分ける |
| `crates/cian-tui/src/lib.rs` | 画面内マニュアルの文を別のモジュールへ分ける。`App` はクレートの最上位に置いたままにする |
| actions.rs（分割前） | ファイル操作と入力の確定を分ける |
| tests.rs（分割前） | 機能ごとの試験のファイルに分ける（目安は1ファイル3,000行以下） |

## 決めたこと

段階1を始める前に、利用者が次の4つを決めました。

| 番号 | 論点 | 決めたこと |
| --- | --- | --- |
| ① | 英語のコメント（塊の約8割）を、日本語の である調 に書き直すか | 書き直す。順番は作業する側が決める。分割で移すコードは、移すコミットの後に直す |
| ② | 見出しの前後を囲む罫線の記号と太字を、コメントから外すか | 外す。判定は crmaine と同じにそろえ、`scripts/kotoba.py` の項目⑥の罫線の除外も外す |
| ③ | 削除の範囲。試験からしか呼ばれない関数のうち、試験の入口として作った関数（`*_for_test`）と文書を作る関数を残すか | 2つは残し、理由をこの文書に書く。そのほかの候補は1件ずつ確かめて削除する |
| ④ | 分割の範囲。`gui/renderer.js` と tests.rs（分割前） も3,000行以下に分けるか | 両方分ける。`gui/renderer.js` は最後に回す |
