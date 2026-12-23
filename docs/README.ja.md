# cian の設計書：どれを読むか

この索引は、cian を直すときに、どの文書から読めばよいかを示します。
利用者向けの説明は [`README.ja.md`](../README.ja.md)（操作の全体）にあります。

設計書は1つの文書にまとめず、役割ごとに分けています。1つにまとめると、
更新する人が直す場所を探しにくくなり、同じ説明の片方だけが古くなるためです。

## 文書の一覧

| 文書 | 読むとき | 作り方 |
| --- | --- | --- |
| [feature-map.ja.md](feature-map.ja.md) | 機能を直すとき。入口・中心・守り・テストの順に並べています | 手書き。書いた名前が実在するかは `scripts/designdoc.py` が確認します |
| [verify-plan.ja.md](verify-plan.ja.md) | 動作検証をするとき。何を・どのツールで・どの順で確かめるかを書いています | 手書き。ツールの一覧の正本は `scripts/verify.py` です |
| [sweep-plan.ja.md](sweep-plan.ja.md) | 固まる・落ちる・誤った結果を出す不具合を探すとき。探す手順を段ごとに書いています | 手書き |
| [sweep-findings.ja.md](sweep-findings.ja.md) | 上の手順で見つけた不具合と、その直し方を調べるとき | 手書き。見つけたものを通し番号で追記します |
| [engine-protocol.ja.md](engine-protocol.ja.md) | Electron 版とエンジンの受け渡しを変えるとき | 手書き。名前がソースと一致しているかは `scripts/protocol.py` が確認します（過不足のどちらも失敗とします） |
| [folder-map.ja.md](folder-map.ja.md) | 何かを消してよいか迷ったとき | 手書き。今の大きさは `du -sh` で確かめます |
| [cleanup-plan.ja.md](cleanup-plan.ja.md) | ソースの分割・削除・コメントの書き直しを進めるとき。段階と始めた時点の件数を書いています | 手書き。各段階の結果を追記します |
| [config-reference.ja.md](config-reference.ja.md) | 設定を足すとき。正本は `init.lua` ひとつです | 自動生成。`CIAN_UPDATE_DOCS=1 cargo test -p cian-lua config_reference` で作り直します |

## 設計書の外にあるもの

次の4つの内容は、設計書には書きません。同じ内容を2か所に置くと、
片方が古くなるためです。

| 内容 | 場所 |
| --- | --- |
| 開発の約束と、それを確認する検査の対応表 | [`CLAUDE.md`](../CLAUDE.md) |
| 依頼の記録ファイル（何を頼まれ、どこで満たしたか） | [`gui/REQUESTS.ja.md`](../gui/REQUESTS.ja.md) |
| 版ごとに、手元から確認できなかった範囲 | [`UNREACHED.ja.md`](../UNREACHED.ja.md) |
| リリース前に通す検査の手順 | `skills/itsumono-check`（壊れていないか）と `skills/massara-check`（人に渡せるか） |

## 書き方の約束

- **行番号は書きません。** ソースを直すたびにずれるためです。関数やファイルの名前で検索してください
- **1つの仕組みの説明は、1つの文書にだけ書きます。** ほかの文書からは、その文書への
  リンクを置きます
- 関数名は `名前()`、ファイルは `パス` の形で書きます。実在するかは
  `scripts/designdoc.py` が確認します。ソースの名前を変えたときは、設計書も直してください
- 文体は です・ます調です。体言止めは、表の中と見出しだけで使います
