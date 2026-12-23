# エンジンのインターフェース：ウィンドウ版とエンジンの契約

ウィンドウ版（`gui/renderer.js` と `gui/renderer/`）は、要求の名前（方法）だけでエンジンを呼びます。
エンジンの中の処理は、ウィンドウ版のソースに現れません。エンジンは、受け取った名前から処理を
引きます。名前と処理の対応は、業務の領域ごとのファイル（`crates/cian-server/src/methods/`）の
`METHODS` にあります。

名前は、ウィンドウ版とエンジンのソースに別々に書いてあります。**片方だけを変えても、両方の
ビルドは通ります。** 利用者の側では、ボタンを押下しても何も起きない不具合になります。
この不具合を防ぐため、`scripts/protocol.py` が、両方のソースとこの文書の名前を照合します。
名前に過不足がある場合、検査は失敗します。

- 機能からコードを探すときは [feature-map.ja.md](feature-map.ja.md) を参照してください
- フォルダの役割は [folder-map.ja.md](folder-map.ja.md) を参照してください
- 設定の一覧は [config-reference.ja.md](config-reference.ja.md) を参照してください

---

## 1. ウィンドウ版が使える入口

ウィンドウ版の画面が画面の外の機能を呼ぶ手段は、`gui/preload.js` が渡す `window.cian` だけです。
ファイルシステム・子プロセス・`require` は、画面のコードから直接使えません。

| メンバ | 役割 |
| --- | --- |
| `call(method, params)` | ウィンドウ版 → エンジン。1件ごとに返事を待ちます。エンジンが要求を断った場合は、エンジンが書いた理由の文をそのまま例外として投げます |
| `onEvent(fn)` | エンジン → ウィンドウ版。エンジンが自分から送る通知（進捗・完了・接続）を受け取ります |
| `pathOf(file)` | ドロップされたファイルのパスを返します。今の Electron の `File` には `.path` が無いためです |
| `fullscreen()` / `frame(light)` | 全画面の切り替えと、タイトルバーの明るさの指定です。タイトルバーは OS が描くため、画面の明るさを本体のプロセスへ伝えます |
| `startDrag(paths)` | 指定したファイルを、デスクトップなどほかのアプリへドラッグする操作を始めます |

ウィンドウ版の中では、`ask(method, params)` が `cian.call` を呼びます。
**`ask()` は、左右のペインのカーソルの位置をすべての要求に添えます。** カーソルは
エンジンに問い合わせずに動くためです。添えない場合、エンジンの側のカーソルの位置が
古くなり、`j` を3回押下したあとの `r` で、3行上のファイルの名前を変えてしまいます。

## 2. 要求と返事の形

要求は1行の JSON です。返事も1行の JSON で、`ok` か `error` のどちらかが入ります。

```
→ {"id":7,"method":"list","params":{"pane":"left","path":"~/work"}}
← {"id":7,"ok":{"left":{…},"right":{…}}}
← {"id":7,"error":"~/work を読めません: Permission denied"}
```

- **`error` の文は状態行にそのまま表示します。** 利用者が読む文として書いてください
  （検査は `scripts/kotoba.py` の項目⑨です）
- `:mirror` によって反対のペインも動いた場合、返事に `mirrored` が付きます。
  ウィンドウ版は、その返事で反対のペインも描き直します
- 時間のかかる処理では、エンジンは操作番号（`op`）だけをすぐ返します。結果は、
  処理が終わったときに通知で送ります（下の表の `done`）

## 3. エンジンが自分から送る通知

| 通知 | いつ | ウィンドウ版がすること |
| --- | --- | --- |
| `progress` | コピー・移動・削除・チェックサムの途中。件数とバイト数が付きます | 進捗バーを描き直します |
| `done` | その操作が終わったとき。中止した場合は `cancelled` が true になります | 進捗バーを消し、結果を状態行に表示します |
| `connected` | SFTP の接続と認証が終わったとき（接続は、要求の処理とは別のスレッドで進めます） | `connectdone` を送り、ペインにサーバーの一覧を表示します。`host_key` が付いている場合は、ホスト鍵が記録と違います。確認の画面を出し、利用者が認めたら `hostkeyaccept` を送って接続し直します |
| `ai` | AI の答えの一部が届くたび | 会話のパネルの返事に書き足します |
| `started` | 順番を待っていた操作と、チェックサムの計算が始まったとき | 今は何もしません |
| `hash` | チェックサムの計算が終わったとき。中止した場合は `cancelled` が true になり、計算できた分だけが届きます | 結果をパネルに一覧で表示します |
| `finding` | ファイルを探している途中。見つけた件数が付きます | 件数を表示します |
| `found` | ファイルを探し終えたとき。件数の上限で打ち切った場合は `capped` が true になります | 入力した文字で絞り込み直します |
| `shell` | シェルの画面が変わったとき | シェルパネルを描き直します |
| `shellnote` | 指定のシェルを起動できず、別のシェルを起動したとき。理由の文が付きます | 理由を状態行に表示します |
| `shellexit` | シェルが終了したとき | 終了したシェルのペインを閉じます |

## 方法の一覧

エンジンが受け付ける要求の名前です。ウィンドウ版は、このうちの1つを `ask()` に渡します。
名前を変えるときは、エンジン・ウィンドウ版・この表の3か所を直してください。
表は、要求を処理するファイル（`crates/cian-server/src/methods/` の下）ごとに分けてあります。

**ペイン（一覧・マーク・タブ・履歴・絞り込み・並べ替え）**（32 件。`panes.rs`）

| | | | |
| --- | --- | --- | --- |
| `back` | `cancel` | `complete` | `enter` |
| `filter` | `find` | `forward` | `hidden` |
| `history` | `invert` | `leaveflat` | `limit` |
| `list` | `mark` | `markall` | `markglob` |
| `mask` | `mirror` | `parent` | `peek` |
| `peekdir` | `queue` | `rank` | `reveal` |
| `setmarks` | `sort` | `state` | `switches` |
| `tabclose` | `tabgo` | `tabnew` | `unmarkall` |

**ファイル操作**（33 件。`files.rs`）

| | | | |
| --- | --- | --- | --- |
| `attr` | `chmod` | `clip` | `clipfiles` |
| `combine` | `copy` | `copyone` | `copyto` |
| `count` | `create` | `dedup` | `delete` |
| `df` | `drop` | `du` | `elevate` |
| `grepdel` | `hash` | `move` | `moveto` |
| `paste` | `readonly` | `redo` | `rename` |
| `renameapply` | `renameplan` | `stat` | `touchnow` |
| `transferas` | `transferplan` | `undo` | `wc` |
| `writefile` |  |  |  |

**閲覧と編集**（28 件。`view.rs`）

| | | | |
| --- | --- | --- | --- |
| `block` | `bytes` | `check` | `editexternal` |
| `encoding` | `eol` | `hexsave` | `hexset` |
| `markdown` | `mermaid` | `nobom` | `office` |
| `officelink` | `open` | `outline` | `reload` |
| `replaceapply` | `replaceplan` | `save` | `saveas` |
| `savepair` | `snippets` | `substitute` | `textop` |
| `twofiles` | `view` | `viewpath` | `whichedit` |

**検索と比較**（4 件。`search.rs`）

| | | | |
| --- | --- | --- | --- |
| `compare` | `diskdiff` | `panelize` | `search` |

**書庫**（8 件。`archive.rs`）

| | | | |
| --- | --- | --- | --- |
| `archiveedit` | `archivelist` | `archivesave` | `archiveview` |
| `compress` | `enterarchive` | `extract` | `zipadd` |

**リモート（SFTP）**（13 件。`remote.rs`）

| | | | |
| --- | --- | --- | --- |
| `connect` | `connectdone` | `disconnect` | `dropfetched` |
| `hostkeyaccept` | `remotelist` | `remoteop` | `remotesave` |
| `remoteview` | `sshhosts` | `transfer` | `uploadclip` |
| `uploadpaths` |  |  |  |

**シェル**（21 件。`shell.rs`）

| | | | |
| --- | --- | --- | --- |
| `each` | `run` | `shellclose` | `shellfilter` |
| `shellfocus` | `shellgo` | `shellinput` | `shelllog` |
| `shellopen` | `shellpaneclose` | `shellpanezoom` | `shellrename` |
| `shellresize` | `shellresizepane` | `shellscroll` | `shellsetratio` |
| `shellsplit` | `shellsync` | `shellsyncmember` | `shelltab` |
| `sshshell` |  |  |  |

**git と svn**（11 件。`vcs.rs`）

| | | | |
| --- | --- | --- | --- |
| `aicommit` | `blame` | `branch` | `commit` |
| `discard` | `log` | `stage` | `svn` |
| `unstage` | `vcs` | `vcsdiff` |  |

**AI**（3 件。`ai.rs`）

| | | | |
| --- | --- | --- | --- |
| `ai` | `aierror` | `aihistory` |  |

**設定**（19 件。`settings.rs`）

| | | | |
| --- | --- | --- | --- |
| `bookmark` | `diag` | `ime` | `macrorun` |
| `macros` | `remember` | `settings` | `settings_hosts_read` |
| `settings_hosts_write` | `settings_keys_read` | `settings_keys_write` | `settings_read` |
| `settings_snips_read` | `settings_snips_write` | `settings_write` | `shortcutedit` |
| `shortcuts` | `themes` | `where` |  |

**OS との連携**（4 件。`desktop.rs`）

| | | | |
| --- | --- | --- | --- |
| `openurl` | `openwith` | `properties` | `revealos` |

## 通知の一覧

次の11個です。いつ届くかは、「3. エンジンが自分から送る通知」の表に書いてあります。

| | | | |
| --- | --- | --- | --- |
| `ai` | `connected` | `done` | `finding` |
| `found` | `hash` | `progress` | `shell` |
| `shellexit` | `shellnote` | `started` |  |

## 端末版はここに出てこない

端末版（`cian-tui`）は、エンジンを通さずに `cian-core` の関数を直接呼びます。
エンジンを使うのはウィンドウ版だけです。入力できるコマンドの名前が両方の前端で同じかは
`scripts/names.py` が、同じ機能を同じ言葉で表示しているかは `scripts/parity.py` が確認します。
