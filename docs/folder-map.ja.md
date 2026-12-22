# フォルダの地図：何が要って、何が消してよいか

**消してよいか迷ったときに見る一枚です。** 大きさの目安は変わるので、
いまの数は `du -sh <フォルダ>` で取ってください。

- 機能からコードを引くときは [feature-map.ja.md](feature-map.ja.md) です
- エンジンとウィンドウ版の受け渡しは [engine-protocol.ja.md](engine-protocol.ja.md) です
- 設定の一覧は [config-reference.ja.md](config-reference.ja.md) です

---

## 消してよいもの（作り直せます）

| | 大きさの目安 | 作り直し方 |
| --- | --- | --- |
| `target/` | 10GB 近くまで育ちます | `cargo build`。**マイルストーンで `cargo clean` します**（コミットと push が済み、検査が全部通っているとき） |
| `gui/node_modules/` | 500MB 台 | `npm install --prefix gui`（**ネットワークが要ります**） |
| `gui/vendor/` | 30MB 弱 | `node gui/vendor.js`（同上。エディタの実行時部分を削って置き直します） |
| `vendor-font/` | 12MB | `release.yml` と同じ HackGen の zip から `vendor-font/cian.ttf` に置きます（同上） |
| `vim/` | 25MB | `python3 scripts/fetch-vim.py`（同上。`node gui/pack.js` を手元で試すときだけ要ります） |
| `dist/` | 作ったもの次第です | `node gui/pack.js --out dist` |
| `__pycache__/` | 数MB | Python が勝手に作ります |
| `.DS_Store` | — | macOS が勝手に作ります |

**ネットワークが要るものは、つながらない日に消さないでください。** 消した瞬間は困りませんが、
組み立てようとした日に止まります。

## 消してはいけないもの

| | なぜ |
| --- | --- |
| `.git` | 言うまでもありません。**`git fsck` に出る dangling object も消しません** |
| `あふ/` | あふの同梱ドキュメント（CP932）です。cian の仕様書そのもので、**gitignore なので GitHub には無く、手元にしかありません** |
| `gui/electron.txt` | この機械が Electron をどこに置いているかの1行です。`run.bat` が読みます。**資材には入れません**（次の版が上書きしてしまうため、`run.bat` を書き換えずに済ませる仕組みです） |
| `cian.ico` / `cian.png` | Windows の実行ファイルとウィンドウのアイコンです |

## 残すもの（GitHub の側）

**タグとリリースページは消しません。** 消すのは Taketan が言ってからです。

| | 決まり |
| --- | --- |
| タグ | 全部残します。中身は `git archive` で作り直せます |
| リリースページ | 全部残します |
| リリースの資材 | **ひとつ前の版は残します**（戻る先が要るためです）。それより古いものは消してよいです |
| run の資材と cache | 掃除してよいですが、**直近2つの release run は残します**。Mac の資材はリリースに付かないので、そこからしか取れません |

## フォルダごとの役割

| | 中身 |
| --- | --- |
| `crates/cian-core/` | I/O と UI に依存しない純ロジックです。**`cian-tui → cian-core` の片方向依存を保ちます** |
| `crates/cian-tui/` | 端末版です。**こちらが正で**、ウィンドウ版はここのキー表を見て同じ割り当てにします |
| `crates/cian-server/` | ウィンドウ版が話す相手（エンジン）です。要求を1件ずつ処理します |
| `crates/cian-lua/` | 設定（`init.lua`）の読み書きと、設定画面の項目の表です |
| `crates/cian-scp/` | SFTP です。`crates/cian-pty/` は端末の擬似端末です |
| `gui/` | Electron 版です。`gui/renderer/` が画面の部品（`index.html` が順に読み込み、最後に `renderer.js` が最初の描画を行います）、`engine.js` がエンジンとの受け渡し、`pack.js` が梱包、`drive.js` が自動操作です |
| `scripts/` | 検査とツールです。一覧は `python3 scripts/verify.py` が持ちます |
| `skills/` | リリース前に通す手順です（`itsumono-check` と `massara-check`） |
| `packaging/` | 配るときに添える説明と、Mac の `.app` を作る手順です |
| `examples/` | 同梱する `init.lua` の見本です。**全部コメントアウトしてあります** |
| `docs/` | 設計書です。索引は [README.ja.md](README.ja.md) です |
