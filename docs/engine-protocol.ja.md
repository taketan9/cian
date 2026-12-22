# エンジンIF：ウィンドウ版とエンジンの契約

**ウィンドウ版（`gui/renderer.js` と `gui/renderer/`）はエンジンの中身を知りません。** 知っているのは
方法の名前だけです。ウィンドウ版は名前で頼み、エンジンは名前から処理を引きます。名前と処理の
対応は、業務の領域ごとのファイル（`crates/cian-server/src/methods/`）の `METHODS` にあります。

名前は両方のソースに別々に書いてあります。**片方だけ変えても両方のビルドは
通り、症状は「ボタンを押しても何も起きない」になります。** そのため、この
契約は `scripts/protocol.py` が検査します。**この文書が挙げる名前が
ソースと一致しない場合、検査が失敗します**（過不足のどちらも失敗とします）。

- 機能からコードを引くときは [feature-map.ja.md](feature-map.ja.md) です
- フォルダの地図は [folder-map.ja.md](folder-map.ja.md) です
- 設定の一覧は [config-reference.ja.md](config-reference.ja.md) です

---

## 1. ウィンドウ版が持つ入口

ウィンドウ版が外に触れる手段は、`gui/preload.js` が渡す `window.cian` だけです。
ファイルシステムも子プロセスも `require` も、ウィンドウ版からは触れません。

| メンバ | 役割 |
| --- | --- |
| `call(method, params)` | ウィンドウ版 → エンジン。1件ごとに返事を待ちます。断られた場合は、エンジンが書いた日本語の理由をそのまま投げます |
| `onEvent(fn)` | エンジン → ウィンドウ版。頼んでいないのに届くもの（進捗・完了・接続）を受け取ります |
| `pathOf(file)` | 落とされたファイルの場所です。`File.path` が無くなった代わりです |
| `fullscreen()` / `frame(light)` | ウィンドウそのものの操作です。枠はページが塗る対象ではないため、ここだけ外へ渡します |
| `startDrag(paths)` | デスクトップへのドラッグです |

ウィンドウ版の中では `ask(method, params)` が `cian.call` を1か所で包みます。
**両方のペインのカーソル位置は、この1か所で全部の要求に添えます。**
添え忘れるとエンジンの持つカーソルが古くなり、`j` を3回押したあとの `r` が
3行上のファイルを改名します。

## 2. 要求と返事の形

要求は1行の JSON です。返事も1行で、`ok` か `error` のどちらかを持ちます。

```
→ {"id":7,"method":"list","params":{"pane":"left","path":"~/work"}}
← {"id":7,"ok":{"left":{…},"right":{…}}}
← {"id":7,"error":"~/work を読めません: Permission denied"}
```

- **`error` の文は状態行にそのまま出ます。** 人が読む文として書いてください
  （検査は `scripts/kotoba.py` の項目⑨です）
- 返事に `mirrored` が付く場合、`:mirror` が反対のペインも動かしたという
  意味です。ウィンドウ版は同じ息で反対側を描き直します
- 重い処理は返事を待たせません。操作番号（`op`）をすぐ返し、結果は通知で
  届きます（下の `done`）

## 3. エンジンが頼まれずに送る通知

| 通知 | いつ | ウィンドウ版がすること |
| --- | --- | --- |
| `progress` | コピー・移動・削除・チェックサムの途中。件数とバイト数が乗ります | 進捗バーを描き直します |
| `done` | その操作が終わったとき。中止された場合は `cancelled` が立ちます | 進捗バーを消し、結果を状態行に出します |
| `connected` | SFTP の握手が終わったとき（接続は worker で進みます） | `connectdone` でペインに入れます |
| `ai` | AI の答えが届くたび（1語ずつ） | 返事の枠に書き足します |

## 方法の一覧

**エンジンが分岐する名前です。** ウィンドウ版がこのどれかを `ask()` に渡します。
名前を変えるときは、ウィンドウ版とこの表の両方を直してください。

**ペインと移動**（19 件）

| | | | |
| --- | --- | --- | --- |
| `back` | `bookmark` | `enter` | `forward` |
| `history` | `leaveflat` | `list` | `mirror` |
| `panelize` | `parent` | `peekdir` | `reload` |
| `remember` | `state` | `tabclose` | `tabgo` |
| `tabnew` | `viewpath` | `where` |  |

**選ぶ・絞る**（16 件）

| | | | |
| --- | --- | --- | --- |
| `complete` | `each` | `filter` | `find` |
| `hidden` | `invert` | `limit` | `mark` |
| `markall` | `markglob` | `mask` | `rank` |
| `search` | `setmarks` | `sort` | `unmarkall` |

**ファイルの操作**（25 件）

| | | | |
| --- | --- | --- | --- |
| `cancel` | `chmod` | `clip` | `clipfiles` |
| `copy` | `copyone` | `copyto` | `create` |
| `delete` | `drop` | `elevate` | `move` |
| `moveto` | `paste` | `queue` | `readonly` |
| `redo` | `rename` | `renameapply` | `renameplan` |
| `savepair` | `touchnow` | `undo` | `uploadclip` |
| `uploadpaths` |  |  |  |

**中身を見る・書き戻す**（27 件）

| | | | |
| --- | --- | --- | --- |
| `attr` | `block` | `bytes` | `editexternal` |
| `encoding` | `eol` | `hexsave` | `hexset` |
| `markdown` | `mermaid` | `nobom` | `office` |
| `officelink` | `open` | `openurl` | `openwith` |
| `outline` | `peek` | `properties` | `reveal` |
| `revealos` | `save` | `saveas` | `stat` |
| `view` | `whichedit` | `writefile` |  |

**数える・比べる**（16 件）

| | | | |
| --- | --- | --- | --- |
| `check` | `combine` | `compare` | `count` |
| `dedup` | `df` | `diskdiff` | `du` |
| `grepdel` | `hash` | `replaceapply` | `replaceplan` |
| `substitute` | `textop` | `twofiles` | `wc` |

**書庫**（8 件）

| | | | |
| --- | --- | --- | --- |
| `archiveedit` | `archivelist` | `archivesave` | `archiveview` |
| `compress` | `enterarchive` | `extract` | `zipadd` |

**リモート（SFTP）**（13 件）

| | | | |
| --- | --- | --- | --- |
| `connect` | `connectdone` | `disconnect` | `dropfetched` |
| `remotelist` | `remoteop` | `remotesave` | `remoteview` |
| `sshhosts` | `sshshell` | `transfer` | `transferas` |
| `transferplan` |  |  |  |

**シェル**（20 件）

| | | | |
| --- | --- | --- | --- |
| `diag` | `run` | `shellclose` | `shellfilter` |
| `shellfocus` | `shellgo` | `shellinput` | `shelllog` |
| `shellopen` | `shellpaneclose` | `shellpanezoom` | `shellrename` |
| `shellresize` | `shellresizepane` | `shellscroll` | `shellsetratio` |
| `shellsplit` | `shellsync` | `shellsyncmember` | `shelltab` |

**バージョン管理**（10 件）

| | | | |
| --- | --- | --- | --- |
| `blame` | `branch` | `commit` | `discard` |
| `log` | `stage` | `svn` | `unstage` |
| `vcs` | `vcsdiff` |  |  |

**AI**（4 件）

| | | | |
| --- | --- | --- | --- |
| `ai` | `aicommit` | `aierror` | `aihistory` |

**設定と画面**（17 件）

| | | | |
| --- | --- | --- | --- |
| `ime` | `macrorun` | `macros` | `settings` |
| `settings_hosts_read` | `settings_hosts_write` | `settings_keys_read` | `settings_keys_write` |
| `settings_read` | `settings_snips_read` | `settings_snips_write` | `settings_write` |
| `shortcutedit` | `shortcuts` | `snippets` | `switches` |
| `themes` |  |  |  |

## 通知の一覧

`ai` ・ `connected` ・ `done` ・ `progress` の4つです。上の表に、いつ届くかを
書いてあります。

## 端末版はここに出てこない

**`cian-tui` はエンジンを通しません。** `cian-core` の関数を直接呼びます。
エンジンはウィンドウ版のためだけに在ります。両前端で打てる名前が揃っているかは
`scripts/names.py` が、同じものを同じ言葉で呼んでいるかは
`scripts/parity.py` が見ます。
