# フォルダの役割：何が必要で、何を消してよいか

フォルダやファイルを消してよいか迷ったときに参照する文書です。大きさの目安は変わるため、
今の値は `du -sh <フォルダ>` で確かめてください。

- 機能からコードを探すときは [feature-map.ja.md](feature-map.ja.md) を参照してください
- エンジンとウィンドウ版の受け渡しは [engine-protocol.ja.md](engine-protocol.ja.md) を参照してください
- 設定の一覧は [config-reference.ja.md](config-reference.ja.md) を参照してください

---

## 消してよいもの（作り直せます）

| フォルダ・ファイル | 大きさの目安 | 作り直し方 |
| --- | --- | --- |
| `target/` | 数GB から 20GB 以上まで増えます | `cargo build`。作業の区切りで `cargo clean` を実行します（コミットと push が済み、検査が全部通っている場合） |
| `gui/node_modules/` | 500MB 台 | `npm install --prefix gui`（**ネットワークが必要です**） |
| `gui/vendor/` | 30MB 弱 | `node gui/vendor.js`（ネットワークが必要です。エディタの資材から、動作に必要な分だけを置き直します） |
| `vendor-font/` | 12MB | `release.yml` と同じ HackGen の zip をダウンロードし、書体のファイルを `vendor-font/cian.ttf` に置きます（ネットワークが必要です） |
| `vim/` | 25MB | `python3 scripts/fetch-vim.py`（ネットワークが必要です。`node gui/pack.js` を手元で試すときだけ使います） |
| `dist/` | 作った資材によって変わります | `node gui/pack.js --out dist` |
| `__pycache__/` | 数MB | Python が自動で作ります |
| `.DS_Store` | — | macOS が自動で作ります |

**ネットワークが必要なものは、ネットワークにつながらない環境では消さないでください。** 作り直せず、
次にビルドや梱包を実行したときに失敗します。

## 消してはいけないもの

| フォルダ・ファイル | 理由 |
| --- | --- |
| `.git` | リポジトリの履歴がすべて失われます。**`git fsck` が表示する dangling object も消しません** |
| `あふ/` | ある場合は消しません。あふの同梱ドキュメント（CP932）です。cian の仕様書として使っています。**`.gitignore` の対象のため GitHub には無く、手元にしかありません** |
| `gui/electron.txt` | この PC で Electron を置いた場所を書く、1行のファイルです。`run.bat` が読むため、`run.bat` を書き換えずに場所を指定できます。**資材には入れません。** 入れると、次の版を展開したときに上書きされるためです |
| `cian.ico` / `cian.png` | Windows の実行ファイルとウィンドウのアイコンです |

## 残すもの（GitHub の側）

**タグとリリースページは消しません。** 資材を消すのは、Taketan の指示があった場合だけです。

| 対象 | 決まり |
| --- | --- |
| タグ | 全部残します。中身は `git archive` で作り直せます |
| リリースページ | 全部残します |
| リリースの資材 | **1つ前の版は残します**（不具合が出たときに戻すためです）。それより古い版の資材は消せます |
| run の資材と cache | 消せますが、**直近2つの release run は残します**。Mac の資材はリリースに付かず、release run からしか取れないためです |

## フォルダごとの役割

| フォルダ | 中身 |
| --- | --- |
| `crates/cian-core/` | I/O と UI に依存しない純ロジックです。**`cian-tui → cian-core` の片方向依存を保ちます** |
| `crates/cian-tui/` | 端末版です。**2つの前端のうち、端末版を正とします。** ウィンドウ版のキーの割り当ては、端末版のキーの表に合わせます |
| `crates/cian-server/` | エンジンです。ウィンドウ版の要求を1件ずつ処理します |
| `crates/cian-lua/` | 設定（`init.lua`）の読み書きと、設定画面の項目の表です |
| `crates/cian-scp/` | SFTP と SCP の通信と、ホスト鍵の照合です |
| `crates/cian-pty/` | シェルパネルが使う疑似端末です |
| `crates/cian-ai/` | AI との通信です。同梱の Python の補助プログラム（`cian_ai.py`）を起動します |
| `crates/cian-bin/` | 端末版の実行ファイル `cian-tui` を作ります。パッケージの名前は `cian` です |
| `gui/` | Electron 版です。`gui/renderer/` が画面の部品（`index.html` が順に読み込み、最後に `renderer.js` が最初の描画を行います）、`main.js` がウィンドウを作る本体のプロセス、`preload.js` が画面と本体のプロセスの受け渡し、`engine.js` がエンジンとの受け渡し、`startfolder.js` が起動時に開くフォルダの選択、`vendor.js` がエディタの資材の用意、`pack.js` が梱包、`drive.js` が自動操作です |
| `scripts/` | 検査とツールです。検査の一覧は `python3 scripts/verify.py --list` で表示できます |
| `skills/` | リリース前に行う点検の手順です（`itsumono-check` と `massara-check`） |
| `packaging/` | 配布物に添える説明（`packaging/windows/`・`packaging/macos/`・`packaging/offline/`）、Mac の `.app` を作る手順、アイコンを作る `icon.py` です |
| `examples/` | 同梱する `init.lua` の見本です。設定の行は、すべてコメントアウトしてあります |
| `docs/` | 設計書です。どれを読むかは [README.ja.md](README.ja.md) に書いてあります |
