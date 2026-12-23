## どれをダウンロードするか

Windows 用の3点と、照合用の `SHA256SUMS` を置いています。

| 使いたいもの | ダウンロードするもの |
|---|---|
| Windows のウィンドウ版 | `cian-src-win.zip`（約20MB）と `cian-server-win-x64.exe.zip`（約4MB）。展開して `node gui\pack.js` を1回実行すると、`cian.exe` ができます。`npm install` と Rust は不要です。手順は `cian-src-win.zip` の中の `packaging\windows\SRC.ja.txt` にあります |
| ウィンドウ版のエンジンの差し替え | `cian-server-win-x64.exe.zip`（約4MB）。画面のプログラムに変更が無い更新では、エンジンだけを差し替えます |
| Windows の端末版 | `cian-tui-win-x64.exe.zip`（約6MB）。1つの実行ファイルで、Electron とフォントの追加は不要です。お使いの端末（WezTerm・Windows Terminal）で実行します |
| ダウンロードしたファイルの照合 | `SHA256SUMS`。`sha256sum -c SHA256SUMS` か、PowerShell の `Get-FileHash` で確認します |

エンジンもソースから作る場合は、`cian-source-offline.zip`（約180MB）を使います。
通常のリリースには付けていません。GitHub Actions の `release` を `everything` を有効にして手動で実行すると、
実行結果の成果物（Artifacts）からダウンロードできます。

### 社内での組み立て

社内に持ち込むものは、`cian-src-win.zip` と `cian-server-win-x64.exe.zip` の2つ（合計で約24MB）です。
Node と Electron 本体は、社内にあるものを使います。

2つの zip を展開したあと、次のコマンドを実行します。`C:\` で始まるパスは、実際の場所に置き換えてください。

```
cd C:\work\cian-src-win
node gui\pack.js --out dist --platform win32 ^
  --electron C:\electron\electron-v38.0.0-win32-x64 ^
  --engine C:\downloads\cian-server-win-x64.exe --zip
```

`dist\cian\cian.exe` と `dist\cian-win-x64.zip` ができます。ほかの利用者には
`dist\cian-win-x64.zip` を渡してください。Electron も入っているため、受け取った利用者は、
展開して `cian.exe` をダブルクリックすると起動できます。

エンジンの組み立てには Rust と C コンパイラが必要です。社内で用意できない場合は、
ダウンロードしたエンジンを `--engine` で指定してください。ファイル名を変える必要はありません。

`cian-src-win.zip` には vim も入っています。組み立てると `cian.exe` の隣に置かれるため、
vim をインストールしていないパソコンでも `:vim` を使えます。

### 資材の形（ほかのツールから読むとき）

crmaine は、cian の資材を取得して組み込んでいます。**資材の名前・zip の中の配置・フォルダ名を
変えた版では、「形が変わった版」の表に1行追加します。** 取得する側が、組み込みに失敗する前に
対応できるようにするためです。

| 資材 | 中の形 |
|---|---|
| `cian-src-win.zip` | `cian-src-win/` の下に `gui/`（画面のプログラム一式。`vendor/` を含む）・`vim/`（`vim92/vim.exe` など）・`packaging/windows/`・`examples/`・`Cargo.toml` など |
| `cian-server-win-x64.exe.zip` | `cian-server-win-x64.exe` が1つ |
| `cian-tui-win-x64.exe.zip` | `cian-tui-win-x64.exe` が1つ |

**cian は、エンジンのあるフォルダから上へ3階層まで、`vim/` フォルダを探します。**
使うのは、`vim/` の直下か `vim/<版>/` の下にある `vim.exe` です。

形が変わった版:

| 版 | 変わったこと |
|---|---|
| v3.5.6 | `cian-src-win.zip` の `gui/` に、`startfolder.js` を追加した。`gui/main.js` が読み込むため、必ず一緒に取り込む。`gui/` をすべてコピーして取り込む場合は、変更は不要 |
| v3.5.4 | `cian-src-win.zip` の `gui/` に、`renderer/` フォルダを追加した。画面のソースを分割したためで、`gui/renderer.js` も残っている。`gui/` をすべてコピーして取り込む場合は、変更は不要 |
| v3.4.3 | `cian-src-win.zip` に `vim/` を追加した（10MB → 18MB） |
| v3.3.9 | 画面だけの zip（`cian-gui-win-x64.zip`）を廃止した。画面は `cian-src-win.zip` の `gui/` にある。エンジンと端末版は、zip にしていない `.exe` を廃止し、`.exe.zip` だけにした |

### リリースに付けていないもの

| 資材 | 代わりの入手方法 |
|---|---|
| `cian-win-x64.zip`（Electron を含むウィンドウ版。約120MB） | `cian-src-win.zip` の `gui\pack.js` で作成する |
| `cian-gui-win-x64.zip`（画面のプログラムだけの zip） | `cian-src-win.zip` の `gui/` を使う |
| zip にしていない `.exe` | `.exe.zip` を展開する。`.exe` の直接ダウンロードを止めるネットワークでも、zip は通る場合があるため |
| Mac の資材 | GitHub Actions の成果物からダウンロードする。リリースのたびに作成している |

```
gh run download <run-id> -n cian-gui-macos     # ウィンドウ版一式（エンジンを含む）
gh run download <run-id> -n cian-tui-macos     # 端末版
gh run download <run-id> -n cian-server-macos  # エンジンだけ
```

### 公開済みの版に資材を追加する場合（開発者向け）

`python3 scripts/release-asset.py <タグ> --zip <資材名>` を実行してください。手作業では追加しません。
スクリプトは、公開中のファイルから zip を作り、`SHA256SUMS` に追記してアップロードしたあと、
もう一度ダウンロードして照合します。手作業で照合を省くと、壊れた資材を公開しても気付けません。
資材を足した版のタグで `release` ワークフローを実行し直すと、資材を作り直し、足した資材の行が無い
`SHA256SUMS` で上書きします。作り直す場合は、新しい版を作ってください。

### Windows で SmartScreen が表示された場合

「詳細情報」を押下し、「実行」を押下すると起動します。cian の実行ファイルには署名が無いため、
発行元の分からないプログラムとして止められる場合があります。

表示されないようにするには、展開の方法を変えます。エクスプローラーの「すべて展開」は、
ダウンロードしたファイルに付くブロックの情報を、中のすべてのファイルに引き継ぎます。
`tar` は引き継ぎません。展開先のフォルダは、先に作成しておきます。

```
mkdir C:\work
tar -xf cian-src-win.zip -C C:\work
```

zip のプロパティで「許可する」をチェックしてから展開する方法でも、同じ結果になります。

### Mac で成果物をダウンロードした場合

macOS は、ブラウザでダウンロードしたファイルに隔離属性を付けます。cian は Apple の公証を
受けていないため、展開したフォルダで次のコマンドを一度だけ実行してください。

```
xattr -dr com.apple.quarantine .
```

詳しい手順は、`cian-gui-macos` の zip の中の `GUI.ja.txt` にあります。

---
