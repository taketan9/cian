//! cian のエンジンである。標準入力から1行に1つの JSON の要求を受け取り、`cian_core` で処理して、標準出力に JSON を返す。
//! 返事には要求と同じ `id` を付け、長い処理の経過は `event` を付けた行で通知する（`wire`）。

use std::io::BufRead;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};

use cian_core::Pane;

mod find;
mod methods;
mod jobs;
mod shell;
mod undo;
mod wire;

use find::Find;
use jobs::{Jobs, Kind};
use undo::{Stack, Undo};
use wire::Out;

/// 前端からの1つの要求である。
#[derive(Deserialize)]
struct Request {
    id: u64,
    method: String,
    #[serde(default)]
    params: serde_json::Value,
}

/// 前端に送るペインの情報である。`cian_core::Pane` をそのまま送ると、内部の項目を変えるたびに前端も直すことになるため、別の型にする。
#[derive(Serialize)]
struct PaneView {
    cwd: String,
    entries: Vec<Row>,
    cursor: usize,
    /// マークした行の数である。前端が状態行に表示する。
    marked: usize,
    /// ドットファイルを表示しているかである。切り替えのメニューが、項目の横に今の値を表示するために使う。
    hidden_shown: bool,
    /// 片側のタブの一覧（タブごとの場所の名前）である。
    tabs: Vec<String>,
    tab: usize,
    /// 一覧を絞り込んでいる語である。Esc で消す絞り込みがあるかを、前端が判断するために使う。
    filter: String,
    /// `:mask` で設定したマスクで、`filter` と違いディレクトリを移っても残る。一覧が空に見える理由を、ウィンドウ版が表示するために使う。
    mask: String,
    /// ペインが書庫の中を表示している場合の、書庫のパスである。中の項目はディスクに無く、開く方法が違うため、ウィンドウ版が見分けるのに使う。
    archive: Option<String>,
    /// ペインがサーバを表示している場合の `user@host` である。ウィンドウ版が、Enter・`..`・`c` をサーバへの操作として扱うために使う。
    remote: Option<String>,
    /// サーバの中の場所である。リモートのペインの `cwd` は接続前のローカルの場所のままのため、コピー先の表示には `remote_path` を使う。
    remote_path: Option<String>,
    /// ペインが表示するフラットな一覧（ブランチの表示やパネル化した検索）の名前である。ウィンドウ版が、Esc を元のディレクトリへ戻る操作として扱うために使う。
    flat: Option<String>,
    /// ペインの並び順である。左右のペインで違う並び順にできるため、ペインごとに送る。
    sort_key: &'static str,
    sort_reverse: bool,
}

/// 一覧の1行である。
#[derive(Serialize)]
struct Row {
    name: String,
    path: String,
    is_dir: bool,
    len: u64,
    /// epoch からの秒で、ファイルシステムが値を持たない場合は `null` である。
    modified: Option<u64>,
    /// クラウドにだけあり、まだダウンロードされていないファイルかを持つ。読むとダウンロードが始まる。
    cloud: bool,
    /// The synthetic `..` row: navigable, never a target.
    parent: bool,
    marked: bool,
}

impl PaneView {
    /// 片側の表示中のタブを、タブの一覧を付けて返す。
    fn of_side(side: &Side) -> PaneView {
        let mut v = PaneView::of(side.get());
        v.tabs = side
            .tabs
            .iter()
            .map(|p| {
                p.flat_label()
                    .map(str::to_string)
                    .or_else(|| p.remote_view().map(|(h, _)| h.to_string()))
                    .unwrap_or_else(|| {
                        p.cwd
                            .file_name()
                            .map(|s| s.to_string_lossy().into_owned())
                            .unwrap_or_else(|| p.cwd.display().to_string())
                    })
            })
            .collect();
        v.tab = side.at;
        v
    }

    fn of(pane: &Pane) -> Self {
        PaneView {
            cwd: pane.cwd.display().to_string(),
            cursor: pane.cursor,
            marked: pane.mark_count(),
            hidden_shown: pane.show_hidden,
            sort_key: pane.sort.key.label(),
            sort_reverse: pane.sort.reverse,
            flat: pane.flat_label().map(str::to_string),
            // タブの一覧は `of_side` が入れる。ペイン自身は、同じ側のタブの情報を持たないためである。
            tabs: Vec::new(),
            tab: 0,
            remote: pane.remote_view().map(|(host, _)| host.to_string()),
            remote_path: pane.remote_view().map(|(_, path)| path.to_string()),
            archive: pane.archive_view().map(|(a, _)| a.display().to_string()),
            filter: pane.filter.clone(),
            mask: pane.mask.clone(),
            entries: pane
                .entries
                .iter()
                .map(|e| Row {
                    name: e.name.clone(),
                    path: e.path.display().to_string(),
                    is_dir: e.is_dir,
                    len: e.len,
                    modified: e.modified.and_then(|t| {
                        t.duration_since(std::time::UNIX_EPOCH).ok().map(|d| d.as_secs())
                    }),
                    cloud: e.cloud,
                    parent: e.is_parent,
                    marked: pane.marks.contains(&e.path),
                })
                .collect(),
        }
    }
}

/// シェルのパネルの1つのタブで、配置とキーボードの入力先のペインを持つ。
struct ShellTab {
    root: shell::Node,
    focus: u64,
    /// フォーカスのあるペインだけを、パネル全体に表示しているかを持つ（Shift+F12）。隠れたペインのシェルは動き続ける。
    zoom: bool,
    /// タブの全ペインに同じ入力を送るか（シンクロ入力）を持つ。同じコマンドを複数のサーバで実行するときに使う。
    sync: bool,
    /// シンクロ入力を受けるペインで、空の場合は全ペインが受ける。端末版と同じく、シンクロ入力を無効にすると空に戻す。
    sync_members: std::collections::BTreeSet<u64>,
    /// 利用者がタブに付けた名前である。空の場合は番号を表示する。
    name: String,
}

/// 左右の片側で、タブの一覧を持つ。表示中のタブが、片側のペインになる。
struct Side {
    tabs: Vec<Pane>,
    at: usize,
}

impl Side {
    fn new(pane: Pane) -> Self {
        Side { tabs: vec![pane], at: 0 }
    }

    fn now(&mut self) -> &mut Pane {
        let at = self.at.min(self.tabs.len().saturating_sub(1));
        &mut self.tabs[at]
    }

    fn get(&self) -> &Pane {
        &self.tabs[self.at.min(self.tabs.len().saturating_sub(1))]
    }
}

struct Session {
    left: Side,
    right: Side,
    jobs: Jobs,
    out: Out,
    /// SFTP の転送に付ける番号である。SFTP の転送はジョブの列を通らないため、ジョブの番号とは別に数える。
    transfer_op: u64,
    undo: Stack,
    find: Find,
    /// 貼り付けのために保持している、コピーか切り取りの対象である。OS のクリップボードとは別に持つ。
    clip: Option<cian_core::clip::Clipboard>,
    /// cian が IME を切る前に、利用者が使っていた入力ソースである。文字を入力する場面で元に戻すために持つ。
    ime_saved: Option<String>,
    /// 転送の速さの上限（バイト毎秒）である。共用のネットワークで、ほかの利用者の通信を妨げないように設定する。
    limit_bps: Option<u64>,
    /// 取得して開いたサーバのファイルの、接続・リモートのパス・一時ファイルの場所である。保存の際に書き戻す先を知るために持つ。
    remote_member: Option<(cian_scp::Target, String, std::path::PathBuf)>,
    /// 比較のために取得した一時ファイルと、取得元（サーバ・サーバのパス）の対応である。保存するときに送り返し、閉じるときに削除する。
    /// 左右の両方がサーバのファイルの場合があるため、1件だけの `remote_member` とは別に、表で持つ。
    fetched: std::collections::HashMap<std::path::PathBuf, (cian_scp::Target, String)>,
    /// 展開して開いた書庫のメンバーの、書庫・メンバーの名前・一時ファイルの場所である。保存の際に書き戻す先を知るために持つ。
    member: Option<(std::path::PathBuf, String, std::path::PathBuf)>,
    /// 時間のかかった要求を、新しい順に持つ。画面が固まったという報告を受けたときに、原因の要求を調べるためである。
    /// 診断のログを有効にしていなくても `:log` で読めるように、`SLOW_MS` を超えたものだけを持つ。
    slow: Vec<(String, u128)>,
    pair: Option<(std::path::PathBuf, cian_core::grepedit::TextFile)>,
    /// ビューアで開いたファイルを、`view_file` が読んだ形で持つ。文字コードの読み直しには元のバイト列が要るためである。
    shown: Option<(std::path::PathBuf, cian_core::viewer::View)>,
    /// 16進のエディタで開いたファイルと、編集した内容である。文字コードを変換せずにそのまま保存するため、`open` と分けて持つ。
    hex: Option<(std::path::PathBuf, cian_core::viewer::View)>,
    /// ビューアが開いたファイルのパス・内容・読んだ時の印を持つ。保存は前端の指定ではなく `open` を使って書き戻す。
    /// 別のファイルへ書いたり、文字コード・BOM・改行を変えたりしないためである。印は、開いた後にファイルが変更されていないかの確認に使う。
    open: Option<(
        std::path::PathBuf,
        cian_core::grepedit::TextFile,
        Option<cian_core::stamp::Stamp>,
    )>,
    /// `:mirror` が有効な場合は、反対側のペインも同じ移動をする。
    mirror: bool,
    /// SFTP の転送の後に、全ファイルを読み直してチェックサムを確かめるかを持つ。通信量が約2倍になるため、初期設定では無効である。
    verify_transfers: bool,
    /// `u` で取り消した手順で、Ctrl+R でやり直せる。新しい操作をすると空にする。
    redo: Stack,
    /// すべてのタブのシェルである。シェルパネルを開かないで使うことも多いため、必要になるまで起動しない。
    shells: Vec<shell::Shell>,
    /// シェルのタブの一覧である。タブごとに、シェルの配置と入力先のシェルを持つ。
    tabs: Vec<ShellTab>,
    shell_at: usize,
    shell_next: u64,
    /// リモートのペインの接続先と接続の方法である。ディレクトリを移るたびにパスワードを訊かないように保持する。ファイルには保存しない。
    remotes: std::collections::HashMap<String, cian_scp::Target>,
    /// ワーカーが接続を終え、`connectdone` を待っている接続である。資格情報を含むため、`KEEP_CONNECT` より古いものは、次の接続ができたときに消す。
    connects: Arc<Mutex<std::collections::HashMap<u64, Made>>>,
}

impl Session {
    /// 記録に残す要求の時間の下限（ミリ秒）である。検査が失敗と見なす5秒より短くし、遅くなり始めた時点で記録に残す。
    const SLOW_MS: u128 = 1_000;

    /// 遅かった要求を残す件数である。調査に使うのは、直前の数件だけのためである。
    const SLOW_KEEP: usize = 10;

    /// 要求1件の所要時間を受け取り、`SLOW_MS` 以上なら記録する。
    fn note_slow(&mut self, method: &str, ms: u128) {
        if ms < Self::SLOW_MS {
            return;
        }
        cian_core::log::log(&format!("slow request: {method} took {ms}ms"));
        self.slow.insert(0, (method.to_string(), ms));
        self.slow.truncate(Self::SLOW_KEEP);
    }

    fn new(dir: std::path::PathBuf, out: Out) -> anyhow::Result<Self> {
        // 試験が消すファイルを、利用者のゴミ箱に入れないためである。
        #[cfg(test)]
        cian_core::test_trash::install();
        Ok(Session {
            // 転送の操作の番号は大きな値から始める。ウィンドウ版は番号で進捗バーを引くため、ジョブの列の番号と重ならないようにする。
            transfer_op: 1_000_000,
            left: Side::new(Pane::new(dir.clone())?),
            right: Side::new(Pane::new(dir)?),
            jobs: Jobs::default(),
            mirror: false,
            out,
            undo: Stack::default(),
            find: Find::default(),
            clip: None,
            slow: Vec::new(),
            open: None,
            shown: None,
            pair: None,
            member: None,
            remote_member: None,
            fetched: std::collections::HashMap::new(),
            ime_saved: None,
            hex: None,
            redo: Stack::default(),
            // 初期値は init.lua から読む。画面での切り替えは保存せず、エンジンが終了するまで適用する。
            verify_transfers: {
                let cfg = cian_lua::load();
                cian_core::cloud::set_include(cfg.options.read_cloud_files.unwrap_or(false));
                cfg.options.verify_transfers.unwrap_or(false)
            },
            // `cian.set_option("transfer_limit", "2M")` を読み、端末版と同じ設定で転送の速さを制限する。
            limit_bps: cian_lua::load().options.transfer_limit.as_deref()
                .and_then(cian_core::parse_rate),
            shells: Vec::new(),
            tabs: Vec::new(),
            shell_at: 0,
            shell_next: 1,
            remotes: std::collections::HashMap::new(),
            connects: Arc::new(Mutex::new(std::collections::HashMap::new())),
        })
    }

    /// 前端が送ったカーソルの位置を、エンジンのペインに反映する。カーソルを動かしただけでは、前端はエンジンに要求を送らないためである。
    /// ペインを操作する要求には、カーソルの位置が付いている。各処理の前に、`take_cursor` でまとめて反映する。
    fn take_cursor(&mut self, req: &Request) {
        // 両方のペインのカーソルを毎回反映する。左右の比較（`=`）が、両方のカーソルの行を使うためである。
        for which in ["left", "right"] {
            let Some(at) = req.params["cursors"][which].as_u64() else { continue };
            if let Ok(pane) = self.pane_mut(which) {
                // 一覧の範囲に収める。前端が最後に描画した後に、一覧の件数が減っている場合があるためである。
                pane.cursor = (at as usize).min(pane.entries.len().saturating_sub(1));
            }
        }
    }

    /// 比べる側のファイルを、ローカルのパスにして返す。サーバのペインは一時ファイルへ取得してパスを返し、取得元を `fetched` に記録する。
    /// 大きいファイルで `ok` が無い場合は、取得せずに `needs_ok` を返し、ウィンドウ版に確認させる。
    fn here_or_fetched(&mut self, which: &str, ok: bool, ceiling: Option<u64>)
        -> anyhow::Result<Result<std::path::PathBuf, u64>> {
        let (path, name, is_dir) = self.selected(which)?;
        let Some(target) = self.remotes.get(which).cloned() else {
            return Ok(Ok(path));
        };
        if is_dir {
            anyhow::bail!("サーバのディレクトリは比べられません。先に手元へコピーしてください");
        }
        let len = {
            let pane = self.pane_mut(which)?;
            pane.entries.get(pane.cursor).map(|e| e.len).unwrap_or(0)
        };
        // 編集の画面で開けない大きさの場合は、取得する前に断る。取得してから断ると、利用者を無駄に待たせるためである。
        if let Some(c) = ceiling {
            if len > c {
                anyhow::bail!("{}MB を超えるファイルは並べられません", c / (1024 * 1024));
            }
        }
        if !ok && len > cian_scp::ASK_ABOVE_BYTES {
            return Ok(Err(len));
        }
        let remote_path = path.display().to_string();
        // 取得済みの場合は、取得済みのファイルを使う。`=` は compare の直後に twofiles を呼ぶため、同じファイルの取得と確認を2回行わないようにする。
        if let Some(at) = self
            .fetched
            .iter()
            .find(|(at, (_, rp))| rp == &remote_path && at.exists())
            .map(|(at, _)| at.clone())
        {
            return Ok(Ok(at));
        }
        let dir = Self::fetch_dir();
        std::fs::create_dir_all(&dir)?;
        let at = dir.join(format!("{which}-{name}"));
        let stop = std::sync::atomic::AtomicBool::new(false);
        let mut noop = |_: u64, _: u64| {};
        let mut ctl = cian_scp::Ctl {
            cancel: &stop,
            on_progress: &mut noop,
            limit_bps: self.limit_bps,
        };
        cian_scp::download(&target, &remote_path, &at, &mut ctl)?;
        self.fetched.insert(at.clone(), (target, remote_path));
        Ok(Ok(at))
    }

    /// 比較のために取得した一時ファイルを、すべて削除する。保存せずに閉じた場合も削除する。
    fn drop_fetched(&mut self) {
        for at in self.fetched.keys() {
            let _ = std::fs::remove_file(at);
        }
        self.fetched.clear();
        // 空になった一時ディレクトリも削除する。使い終わったディレクトリが残り続けないためである。
        let _ = std::fs::remove_dir(Self::fetch_dir());
    }

    fn fetch_dir() -> std::path::PathBuf {
        std::env::temp_dir().join(format!("cian-compare-{}", std::process::id()))
    }

    /// `at` がサーバから取得した一時ファイルの場合に、サーバでのファイル名を返す。
    fn remote_name(&self, at: &std::path::Path) -> Option<String> {
        let (_, remote) = self.fetched.get(at)?;
        Some(remote.rsplit('/').next().unwrap_or(remote).to_string())
    }

    fn put_back(&mut self, at: &std::path::Path) -> anyhow::Result<()> {
        let Some((target, remote_path)) = self.fetched.get(at).cloned() else {
            return Ok(());
        };
        let stop = std::sync::atomic::AtomicBool::new(false);
        let mut noop = |_: u64, _: u64| {};
        let mut ctl = cian_scp::Ctl {
            cancel: &stop,
            on_progress: &mut noop,
            limit_bps: self.limit_bps,
        };
        cian_scp::upload(&target, at, &remote_path, None, &mut ctl)?;
        Ok(())
    }

    fn both_sides_are_here(&mut self, verb: &str) -> anyhow::Result<()> {
        for which in ["left", "right"] {
            if self.pane_mut(which)?.remote_view().is_some() {
                anyhow::bail!("サーバのファイルは{verb}。先に手元へコピーしてください");
            }
        }
        Ok(())
    }

    fn selected(&mut self, which: &str) -> anyhow::Result<(std::path::PathBuf, String, bool)> {
        let pane = self.pane_mut(which)?;
        let Some(e) = pane.entries.get(pane.cursor).filter(|e| !e.is_parent) else {
            anyhow::bail!("対象がありません");
        };
        Ok((e.path.clone(), e.name.clone(), e.is_dir))
    }

    /// 書庫の中で1つ上へ移る。最上位より上では書庫を出て、書庫のファイルにカーソルを置く。
    fn archive_up(
        &mut self,
        which: &str,
        archive: &std::path::Path,
        sub: &str,
    ) -> anyhow::Result<serde_json::Value> {
        if sub.is_empty() {
            let dir = archive.parent().unwrap_or(archive).to_path_buf();
            let name = archive.file_name().map(|s| s.to_string_lossy().into_owned());
            let pane = self.pane_mut(which)?;
            *pane = Pane::new(dir)?;
            if let Some(name) = name {
                if let Some(i) = pane.entries.iter().position(|e| e.name == name) {
                    pane.cursor = i;
                }
            }
            return self.view(which);
        }
        // "a/b/" → "a/"; "a/" → "".
        let parent = sub
            .trim_end_matches('/')
            .rsplit_once('/')
            .map(|(head, _)| format!("{head}/"))
            .unwrap_or_default();
        let child = sub.trim_end_matches('/').rsplit('/').next().map(str::to_string);
        let members = cian_core::archive::list(archive)?;
        let rows = cian_core::archive::archive_rows(archive, &members, &parent);
        let pane = self.pane_mut(which)?;
        pane.enter_archive(archive.to_path_buf(), parent, rows);
        // 通常の移動と同じく、出てきたディレクトリにカーソルを置く。
        if let Some(child) = child {
            if let Some(i) = pane.entries.iter().position(|e| e.name == child) {
                pane.cursor = i;
            }
        }
        self.view(which)
    }

    /// ペインを可変で借用せずに、ペインのディレクトリを返す。`list` が処理を決める前に必要とするためである。
    fn pane_cwd(&self, which: &str) -> std::path::PathBuf {
        match which {
            "right" => self.right.get().cwd.clone(),
            _ => self.left.get().cwd.clone(),
        }
    }

    fn targets(&self, which: &str) -> anyhow::Result<Vec<std::path::PathBuf>> {
        let pane = match which {
            "left" => self.left.get(),
            "right" => self.right.get(),
            other => anyhow::bail!("そのペインはありません: {other}"),
        };
        let marked: Vec<_> = pane
            .entries
            .iter()
            .filter(|e| !e.is_parent && pane.marks.contains(&e.path))
            .map(|e| e.path.clone())
            .collect();
        if !marked.is_empty() {
            return Ok(marked);
        }
        match pane.entries.get(pane.cursor).filter(|e| !e.is_parent) {
            Some(e) => Ok(vec![e.path.clone()]),
            None => Ok(Vec::new()),
        }
    }

    /// 取り消しの記録に手順を積み、やり直しの記録を空にする。ファイルを変えた処理は、すべて `did` を呼ぶ。
    /// 取り消しとやり直しの処理だけは、`did` を使わずに直接積む。
    fn did(&self, step: Undo) {
        did_step(&self.undo, &self.redo, step);
    }

    fn other_cwd(&self, which: &str) -> std::path::PathBuf {
        match which {
            "left" => self.right.get().cwd.clone(),
            _ => self.left.get().cwd.clone(),
        }
    }

    fn pane_mut(&mut self, which: &str) -> anyhow::Result<&mut Pane> {
        Ok(self.side_mut(which)?.now())
    }

    /// 片側のペインの情報を、ウィンドウ版に送る形にして返す。ペインを返す返事は、すべて `view` で作る。
    fn view(&mut self, which: &str) -> anyhow::Result<serde_json::Value> {
        Ok(serde_json::to_value(PaneView::of_side(self.side_mut(which)?))?)
    }

    /// プロンプトの入力途中の文字を消してから、コマンドを入力する。消さないと、入力途中の文字の後ろにコマンドが続くためである。
    /// コマンドを送る処理は、すべて `write_command` を使う。貼り付けと `shellinput` は、入力途中の文字を残すため使わない。
    fn write_command(&mut self, line: &str) -> anyhow::Result<()> {
        let Some(sh) = self.shell_now() else {
            anyhow::bail!("シェルが開いていません");
        };
        let (started, screen) = (sh.program.clone(), sh.contents());
        let clear = cian_core::shellwhere::line_clear(&started, screen.as_deref());
        let Some(sh) = self.shell_now() else {
            anyhow::bail!("シェルが開いていません");
        };
        sh.write(clear);
        sh.write(line.as_bytes());
        // コマンドの実行には CR を送る。LF を送ると、PowerShell が続きの入力を待つためである。
        sh.write(cian_core::shellwhere::ENTER);
        Ok(())
    }

    fn shell_now(&mut self) -> Option<&mut shell::Shell> {
        let id = self.tabs.get(self.shell_at)?.focus;
        self.shells.iter_mut().find(|s| s.id == id).filter(|s| s.alive())
    }

    /// シェルパネルの情報を、ウィンドウ版に送る形にして返す。表示中のタブの、全ペインの位置と画面を含む。
    fn shell_reply(&self) -> serde_json::Value {
        let Some(tab) = self.tabs.get(self.shell_at) else {
            return serde_json::json!({ "gone": true });
        };
        let mut places = Vec::new();
        if tab.zoom {
            // 拡大中は、フォーカスのあるペインの位置だけをパネル全体として返す。
            places.push((tab.focus, 0.0, 0.0, 1.0, 1.0));
        } else {
            tab.root.places(0.0, 0.0, 1.0, 1.0, &mut places);
        }
        let panes: Vec<_> = places
            .iter()
            .filter_map(|(id, x, y, w, h)| {
                let sh = self.shells.iter().find(|s| s.id == *id)?;
                Some(serde_json::json!({
                    "id": id,
                    "x": x, "y": y, "w": w, "h": h,
                    "focused": *id == tab.focus,
                    "screen": sh.screen(),
                }))
            })
            .collect();
        // ドラッグで動かせる仕切りの位置を返す。拡大中は表示するペインが1つのため、仕切りを返さない。
        let mut cuts = Vec::new();
        if !tab.zoom {
            tab.root.dividers(0.0, 0.0, 1.0, 1.0, &mut cuts);
        }
        let dividers: Vec<_> = cuts
            .iter()
            .map(|(id, down, x, y, w, h)| serde_json::json!({
                "id": id, "down": down, "x": x, "y": y, "w": w, "h": h,
            }))
            .collect();
        serde_json::json!({
            "panes": panes,
            "dividers": dividers,
            "tabs": self.tabs.len(),
            "tab": self.shell_at,
            "showing": tab.focus,
            "sync": tab.sync,
            "names": self.tabs.iter().map(|t| t.name.clone()).collect::<Vec<_>>(),
        })
    }

    /// シェルを起動し、番号を返す。
    fn new_shell(&mut self, cwd: &std::path::Path, rows: u16, cols: u16) -> anyhow::Result<u64> {
        let id = self.shell_next;
        self.shell_next += 1;
        // `cian.set_option("shell", …)` を、シェルを開くたびに読み直す。`init.lua` を変更した後に開くシェルに、新しい指定を適用するためである。
        let program = cian_lua::load().options.shell.unwrap_or_else(cian_pty::default_shell);
        let sh = shell::Shell::start(id, cwd, rows, cols, &program, self.out.clone())?;
        self.shells.push(sh);
        Ok(id)
    }

    /// どのタブにも属していないシェルを終了させ、一覧から取り除く。
    fn prune_shells(&mut self) {
        let mut alive = Vec::new();
        for tab in &self.tabs {
            tab.root.leaves(&mut alive);
        }
        self.shells.retain(|s| alive.contains(&s.id));
    }

    fn side_mut(&mut self, which: &str) -> anyhow::Result<&mut Side> {
        match which {
            "left" => Ok(&mut self.left),
            "right" => Ok(&mut self.right),
            other => Err(anyhow::anyhow!("そのペインはありません: {other}")),
        }
    }

    /// 1つの要求に答える。エラーは、利用者が画面で読む文で返す。
    fn handle(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        // `:mirror` のために、要求の前後でペインの場所を比べる。ペインを移す処理ごとに書くと、書き忘れた処理だけ追従しなくなるためである。
        let was = self.mirror_anchor(req);
        let out = self.handle_inner(req);
        let moved = self.mirror_follow(was);
        // 反対側のペインも移った場合は、同じ返事に含める。含めないと、次の更新まで反対側の表示が変わらないためである。
        match (out, moved) {
            (Ok(mut v), Some(other)) => {
                if let Some(map) = v.as_object_mut() {
                    map.insert("mirrored".into(), other);
                }
                Ok(v)
            }
            (out, _) => out,
        }
    }

    /// `:mirror` が有効な場合に、要求が指定するペインの今の場所を返す。
    fn mirror_anchor(&mut self, req: &Request) -> Option<(String, std::path::PathBuf)> {
        if !self.mirror {
            return None;
        }
        let which = req.params["pane"].as_str()?.to_string();
        let pane = self.pane_mut(&which).ok()?;
        (!pane.is_synthetic_view()).then(|| (which, pane.cwd.clone()))
    }

    /// 反対側のペインに同じ移動をさせ、新しい表示を返す。
    fn mirror_follow(
        &mut self,
        was: Option<(String, std::path::PathBuf)>,
    ) -> Option<serde_json::Value> {
        let (which, was) = was?;
        let now = self.pane_mut(&which).ok()?.cwd.clone();
        if now == was {
            return None;
        }
        let other = if which == "left" { "right" } else { "left" };
        let pane = self.pane_mut(other).ok()?;
        if pane.is_synthetic_view() {
            return None;
        }
        let here = pane.cwd.clone();
        match cian_core::ops::mirror_step(&was, &now, &here) {
            cian_core::ops::MirrorStep::Go(target) => {
                let pane = self.pane_mut(other).ok()?;
                pane.jump_to(target).ok()?;
                let side = if other == "left" { &self.left } else { &self.right };
                serde_json::to_value(PaneView::of_side(side)).ok()
            }
            // 反対側に同じディレクトリが無く、追従できない場合は、理由を `said` で返して状態行に表示させる。
            cian_core::ops::MirrorStep::Missing(target) => Some(serde_json::json!({
                "said": format!("ミラー: 反対のペインに移動先がありません: {}", target.display()),
            })),
            cian_core::ops::MirrorStep::NotAStep => Some(serde_json::json!({
                "said": "ミラー: 離れた場所への移動のため、反対のペインは動かしていません",
            })),
        }
    }

    fn handle_inner(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        self.take_cursor(req);
        match methods::find(&req.method) {
            Some(handle) => handle(self, req),
            None => Err(anyhow::anyhow!("その要求は受け付けていません: {}", req.method)),
        }
    }
}

/// 大きいファイルを取得してよいかの確認を、ウィンドウ版に求める返事を作る。
/// 利用者が了承した場合は、ウィンドウ版が `ok: true` を付けて同じ要求を送り直す。
fn big(name: &str, len: u64) -> serde_json::Value {
    serde_json::json!({
        "needs_ok": true,
        "name": name,
        "mb": (len as f64 / 1024.0 / 1024.0 * 10.0).round() / 10.0,
    })
}

/// 異常終了したエンジンが残した一時ファイルを削除する。一時ディレクトリは、エンジンごとに分けてある（`cian-compare-<pid>`）。
/// 1時間以上更新されていない、別のエンジンのディレクトリだけを削除する。動作中のエンジンのファイルを消さないためである。
fn sweep_old_fetches() {
    let mine = format!("cian-compare-{}", std::process::id());
    let Ok(entries) = std::fs::read_dir(std::env::temp_dir()) else { return };
    for e in entries.flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        if !name.starts_with("cian-compare-") || name == mine {
            continue;
        }
        let old = e
            .metadata()
            .and_then(|m| m.modified())
            .map(|t| t.elapsed().map(|d| d.as_secs() > 3600).unwrap_or(false))
            .unwrap_or(false);
        if old {
            let _ = std::fs::remove_dir_all(e.path());
        }
    }
}

fn main() -> anyhow::Result<()> {
    // `--version` に、端末版と同じ形（版と git の SHA）で答える。
    // 答えないと、`--version` が開く場所のパスとして扱われ、起動に失敗する。
    if std::env::args().skip(1).any(|a| matches!(a.as_str(), "-v" | "-V" | "--version")) {
        println!("cian {} ({})", env!("CARGO_PKG_VERSION"), env!("CIAN_COMMIT"));
        return Ok(());
    }
    sweep_old_fetches();
    // 起動時に開く場所を決める。引数・init.lua の `home`・ホームディレクトリ・現在のディレクトリの順に使う。
    // 端末版の `default_home` と違い、デスクトップは探さない。
    let start = match std::env::args().nth(1) {
        Some(p) => std::path::PathBuf::from(p),
        None => cian_lua::load()
            .options
            .home
            .as_deref()
            .map(shellexpand)
            .map(std::path::PathBuf::from)
            .filter(|p| p.is_dir())
            .or_else(cian_lua::home_dir)
            .map_or_else(std::env::current_dir, Ok)?,
    };
    let out = Out::start();
    let mut session = Session::new(start, out.clone())?;

    let stdin = std::io::stdin();
    for line in stdin.lock().lines() {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        // 要求として読めない行にも失敗を返す。返さないと、前端が返事を待ち続けるためである。
        match serde_json::from_str::<Request>(&line) {
            Ok(req) => {
                // 要求ごとの所要時間を測る。要求はすべて `main` のループで処理するため、1か所で測れる。
                let at = std::time::Instant::now();
                let done = session.handle(&req);
                session.note_slow(&req.method, at.elapsed().as_millis());
                match done {
                    Ok(ok) => out.reply(req.id, ok),
                    Err(e) => out.fail(req.id, e),
                }
            }
            Err(e) => out.send(serde_json::json!({
                "id": serde_json::Value::Null,
                "error": format!("bad request: {e}"),
            })),
        }
    }
    Ok(())
}

/// パスを、シェルのコマンドに書ける形にする。単一引用符で囲み、パスの中の単一引用符は `sh` の書き方でエスケープする。
fn quote(s: &str) -> String {
    if cfg!(windows) {
        format!("\"{}\"", s.replace('"', "\\\""))
    } else {
        format!("'{}'", s.replace('\'', "'\\''"))
    }
}

/// ブラウザが使う MIME の型を返す。ウィンドウが描ける画像だけを返し、ほかは画像として扱わない。
fn mime_of(path: &std::path::Path) -> Option<&'static str> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    Some(match ext.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "bmp" => "image/bmp",
        "svg" => "image/svg+xml",
        "avif" => "image/avif",
        "ico" => "image/x-icon",
        "pdf" => "application/pdf",
        _ => return None,
    })
}

/// バイト列を Base64 にする。オフライン用のソース一式に含める crate を増やさないように、自前で実装する。
fn b64(bytes: &[u8]) -> String {
    const A: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let b = [chunk[0], *chunk.get(1).unwrap_or(&0), *chunk.get(2).unwrap_or(&0)];
        let n = ((b[0] as u32) << 16) | ((b[1] as u32) << 8) | b[2] as u32;
        out.push(A[(n >> 18) as usize & 63] as char);
        out.push(A[(n >> 12) as usize & 63] as char);
        out.push(if chunk.len() > 1 { A[(n >> 6) as usize & 63] as char } else { '=' });
        out.push(if chunk.len() > 2 { A[n as usize & 63] as char } else { '=' });
    }
    out
}

/// リモートの項目をペインの行にする。行の `path` はサーバの絶対パスである。最上位の `/` 以外では、先頭に `..` の行を付ける。
fn remote_rows(dir: &str, entries: &[cian_scp::RemoteEntry]) -> Vec<cian_core::Entry> {
    let mut rows = Vec::with_capacity(entries.len() + 1);
    let parent = cian_scp::remote_parent(dir);
    if parent != dir {
        rows.push(cian_core::Entry::remote("..", parent, true, 0, true));
    }
    for e in entries {
        rows.push(cian_core::Entry::remote(
            e.name.clone(),
            cian_scp::remote_join(dir, &e.name),
            e.is_dir,
            e.size,
            false,
        ));
    }
    rows
}

/// ファイルの末尾 `cap` バイトを文字列で返す。文字として読めないバイトは置き換える。
fn read_tail(path: &std::path::Path, cap: u64) -> String {
    use std::io::{Read, Seek, SeekFrom};
    let Ok(mut f) = std::fs::File::open(path) else { return String::new() };
    let len = f.metadata().map(|m| m.len()).unwrap_or(0);
    if len > cap {
        let _ = f.seek(SeekFrom::Start(len - cap));
    }
    let mut buf = Vec::new();
    let _ = f.read_to_end(&mut buf);
    String::from_utf8_lossy(&buf).into_owned()
}

/// ファイルの更新時刻を今にする。既にあるファイルに `:touch` を実行した場合に使う。
fn filetime_now(path: &std::path::Path) -> std::io::Result<()> {
    let f = std::fs::OpenOptions::new().append(true).open(path)?;
    f.set_modified(std::time::SystemTime::now())
}

/// シェルと同じ `*` と `?` のパターンを、名前全体に一致する正規表現に変換する。ほかの記号は、文字のまま照合する。
fn glob_to_regex(pattern: &str) -> anyhow::Result<regex::Regex> {
    let mut out = String::from("^");
    for c in pattern.to_lowercase().chars() {
        match c {
            '*' => out.push_str(".*"),
            '?' => out.push('.'),
            c => out.push_str(&regex::escape(&c.to_string())),
        }
    }
    out.push('$');
    Ok(regex::Regex::new(&out)?)
}

/// 先頭の `~` をホームディレクトリに展開する。`$` を含むファイル名を開けるように、環境変数は展開しない。
fn shellexpand(path: &str) -> String {
    // SharePoint のアドレスを、WebDAV の `\\host@SSL\DavWWWRoot\…` のパスに変換する。
    // 利用者が入力したパスはすべて `shellexpand` に渡すため、`z` でも設定でも同じ変換になる。
    let path = &cian_core::sharepoint::to_unc(path);
    let Some(rest) = path.strip_prefix('~') else { return path.to_string() };
    match std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }) {
        Some(home) => format!("{}{rest}", home.to_string_lossy()),
        None => path.to_string(),
    }
}

/// `lines` の引数があれば返す。ウィンドウ版で編集中の内容で、エンジンが最後に読んだ内容より新しい場合がある。
fn lines_of(req: &Request) -> Option<Vec<String>> {
    req.params["lines"]
        .as_array()
        .map(|a| a.iter().map(|v| v.as_str().unwrap_or("").to_string()).collect())
}

/// 文字列の引数を、前後の空白を除いて返す。無い場合は空を返す。入力の末尾の空白が、ファイル名に入らないようにするためである。
fn arg(req: &Request, key: &str) -> String {
    req.params[key].as_str().unwrap_or("").trim().to_string()
}

/// 進捗を通知しない `Ctl` を作り、書庫の操作を実行する。進捗バーを表示しない、短い操作に使う。
fn quietly<T>(f: impl FnOnce(&mut cian_core::progress::Ctl) -> T) -> T {
    let stop = std::sync::atomic::AtomicBool::new(false);
    let mut noop = |_: &cian_core::progress::Progress| {};
    let mut ctl = cian_core::progress::Ctl { cancel: &stop, on_progress: &mut noop };
    f(&mut ctl)
}

/// ウィンドウ版が起動時に使う背景色と、明るい配色かどうかを返す。`gui_look` はウィンドウ版の見た目（白磁・陰翳・端末譲り）で、`theme` はパレットである。
/// `hakuji` はパレットの名前ではないため、`by_name` は `None` を返す。`expect` で終了させず、既定の色を返す。
fn ground_of() -> serde_json::Value {
    const HAKUJI: (u32, bool) = (0x00f7_f8f8, true);
    let look = cian_lua::state_get("gui_look");
    let (bg, light) = match look.as_deref() {
        Some("inei") => (0x0014_110f, false),
        Some("terminal") => (0x000c_0c0c, false),
        // 初期設定は白磁で、白磁の後にパレットを選んだ場合はパレットを使う。
        _ => cian_lua::state_get("theme")
            .as_deref()
            .and_then(cian_core::theme::by_name)
            .map(|s| (s.bg, s.is_light()))
            .unwrap_or(HAKUJI),
    };
    serde_json::json!({ "bg": format!("#{bg:06x}"), "light": light })
}

fn zip_writable(archive: &std::path::Path) -> bool {
    cian_core::archive::is_archive(archive)
}

/// 書庫の種類（zip か tar）を判別し、種類に合った関数で中身を変更する。
fn archive_modify(
    archive: &std::path::Path,
    drop_members: &[String],
    rename_members: &[(String, String)],
    add_sources: &[std::path::PathBuf],
    add_prefix: &str,
) -> cian_core::ops::OpReport {
    let tar = matches!(
        cian_core::archive::kind(archive),
        Some(cian_core::archive::Kind::Tar | cian_core::archive::Kind::TarGz)
    );
    quietly(|ctl| {
        if tar {
            cian_core::archive::tar_modify(
                archive, drop_members, rename_members, add_sources, add_prefix, ctl,
            )
        } else {
            cian_core::archive::zip_modify(
                archive, drop_members, rename_members, add_sources, add_prefix, ctl,
            )
        }
    })
}

/// `paths` の引数を返す。ウィンドウ版で選んだ、ローカルのファイルの一覧である。
fn paths_of(req: &Request) -> Vec<std::path::PathBuf> {
    req.params["paths"]
        .as_array()
        .map(|a| a.iter().filter_map(|v| v.as_str()).map(std::path::PathBuf::from).collect())
        .unwrap_or_default()
}





/// パスを読まない理由を、画面に表示する文で返す。名前付きパイプや `/dev/zero` は実在するため、「ありません」とは書かない。
/// ビューアなど複数の処理が、同じ文で断るために使う。
fn special_refusal(path: &std::path::Path, what: cian_core::attrs::Special) -> anyhow::Error {
    use cian_core::attrs::Special;
    anyhow::anyhow!(
        "{} {}",
        path.display(),
        match what {
            Special::Missing => "がありません",
            Special::Directory => "はディレクトリです",
            Special::Fifo => "は名前付きパイプです。読むと書く側が現れるまで返りません",
            Special::Device => "はデバイスです。読み終わりがありません",
            Special::Socket => "はソケットです",
            Special::Other => "は通常ファイルではありません",
        }
    )
}

/// `connectdone` が来ない接続を残す時間である。パスワードを長くメモリに残さないように、上限を決める。
const KEEP_CONNECT: std::time::Duration = std::time::Duration::from_secs(300);

/// 接続に使うパスワードの取得方法である。`password_cmd` は時間がかかることがあり、ワーカーで実行する必要があるため、区別する。
enum Secret {
    /// 既に分かっている値である（`init.lua` に書いたものか、ウィンドウ版で入力したもの）。
    Given(String),
    /// ワーカーで、時間の上限を付けてコマンドを実行して得る。
    FromCommand(String),
}

/// ワーカーが接続を終え、`connectdone` を待っている接続である。
struct Made {
    target: cian_scp::Target,
    label: String,
    resolved: String,
    entries: Vec<cian_scp::RemoteEntry>,
    at: std::time::Instant,
}

/// 要求を処理するスレッドの外で接続し、終わったら通知する。結果は、成功・鍵が拒否されたためパスワードが必要・失敗（理由つき）の3つである。
fn connect_in_background(
    op: u64,
    mut target: cian_scp::Target,
    secret: Secret,
    start: String,
    label: String,
    stash: Arc<Mutex<std::collections::HashMap<u64, Made>>>,
    out: Out,
) {
    std::thread::spawn(move || {
        let began = std::time::Instant::now();
        // 接続先の名前を付けて失敗を返す。`Connection refused` のような英語の理由だけでは、どこに接続できなかったかが分からないためである。
        let fail = |what: String| {
            out.event(
                "connected",
                serde_json::json!({
                    "op": op,
                    "who": label,
                    "error": format!("{label} に接続できません: {what}"),
                }),
            );
        };
        target.password = match secret {
            Secret::Given(p) => p,
            // `cian_lua` を通して実行する。端末版と同じ関数を使い、時間の上限も同じにするためである。
            Secret::FromCommand(cmd) => match cian_lua::run_password_cmd(&cmd) {
                Ok(p) => p,
                // 失敗の理由に `password_cmd` の名前を付ける。利用者が、`init.lua` のどの設定を直せばよいか分かるようにするためである。
                Err(why) => {
                    fail(format!("password_cmd が {why}"));
                    return;
                }
            },
        };
        match cian_scp::list_dir(&target, &start) {
            Ok((resolved, entries)) => {
                {
                    let mut held = stash.lock().unwrap();
                    held.retain(|_, m| m.at.elapsed() < KEEP_CONNECT);
                    held.insert(
                        op,
                        Made {
                            target,
                            label: label.clone(),
                            resolved: resolved.clone(),
                            entries,
                            at: std::time::Instant::now(),
                        },
                    );
                }
                out.event(
                    "connected",
                    serde_json::json!({
                        "op": op,
                        "who": label,
                        "path": resolved,
                        "ms": began.elapsed().as_millis() as u64,
                    }),
                );
            }
            Err(e) => {
                // ホスト鍵が変わった場合は、確認に使う鍵の内容も送る。`error` も付けるのは、確認の画面を持たない
                // 前端が、待ち続けずに失敗として扱えるようにするためである。
                if let Some(c) = cian_scp::host_key_changed(&e) {
                    out.event(
                        "connected",
                        serde_json::json!({
                            "op": op,
                            "who": label,
                            "error": format!("{label} に接続できません: {c}"),
                            "host_key": {
                                "host": c.host, "port": c.port, "key": c.key,
                                "recorded": c.recorded, "now": c.now,
                            },
                        }),
                    );
                    return;
                }
                // サーバが鍵を拒否した場合は、失敗にせず鍵の名前を返す。ウィンドウ版が、パスワードの入力を求めるためである。
                match cian_scp::key_refused(&e).map(|k| k.key.clone()) {
                    Some(key) => out.event(
                        "connected",
                        serde_json::json!({
                            "op": op,
                            "who": label,
                            "need_password": true,
                            "key": key.display().to_string(),
                        }),
                    ),
                    None => fail(e.to_string()),
                }
            }
        }
    });
}

/// AI への問い合わせをワーカーで実行し、答えを `ai` の通知で送る。答えを待つ間も、エンジンがほかの要求を処理するためである。
/// `wrap` は、AI の答えを通知の中身に変換する。答えが使えない場合はエラーを返す。
fn ai_in_background(
    out: Out,
    cfg: cian_ai::AiConfig,
    system: String,
    user: String,
    wrap: impl FnOnce(String) -> Result<serde_json::Value, String> + Send + 'static,
) {
    ai_in_background_with(out, cfg, system, Vec::new(), user, Vec::new(), wrap)
}

/// `ai_in_background` と同じ処理を、それまでの会話を付けて行う。使うのはチャットだけである。
/// ほかの機能は、決まった形式の答えを解析する。会話を付けると、答えの形式が変わることがあるため、付けない。
fn ai_in_background_with(
    out: Out,
    cfg: cian_ai::AiConfig,
    system: String,
    prior: Vec<cian_ai::Turn>,
    user: String,
    images: Vec<String>,
    wrap: impl FnOnce(String) -> Result<serde_json::Value, String> + Send + 'static,
) {
    std::thread::spawn(move || match cian_ai::chat_with(&cfg, &system, &prior, &user, &images) {
        Ok(answer) => match wrap(answer) {
            Ok(v) => out.event("ai", v),
            Err(e) => out.event("ai", serde_json::json!({ "error": e })),
        },
        Err(e) => out.event("ai", serde_json::json!({ "error": e.to_string() })),
    });
}

/// AI の設定を返す。設定が無い場合は、設定する場所を示すエラーを返す。
fn ai_config() -> anyhow::Result<cian_ai::AiConfig> {
    cian_ai::AiConfig::from_lua(&cian_lua::load())
        .ok_or_else(|| anyhow::anyhow!("AI が設定されていません（init.lua の cian.ai{{…}}）"))
}

/// 転送したファイルを読み直し、送った内容と比べる。サーバのファイルは一時ファイルに保存せず、読みながらハッシュを計算する。
/// SFTP は、途中で切れた送信も成功として返すことがあるためである。
fn verify_transfer(
    target: &cian_scp::Target,
    remote_path: &str,
    local_path: &std::path::Path,
    cancel: &std::sync::atomic::AtomicBool,
) -> Result<(), String> {
    use cian_core::attrs::{hash_file, HashKind, Hasher};
    let kind = HashKind::Sha256;
    let local = match hash_file(local_path, kind, cancel) {
        Ok(Some(h)) => h,
        Ok(None) => return Err("ベリファイを中止しました".into()),
        Err(e) => return Err(format!("ベリファイできません。手元のファイルが読めません: {e}")),
    };
    let mut hasher = Hasher::new(kind);
    if let Err(e) = cian_scp::remote_read(target, remote_path, cancel, &mut |b| hasher.update(b)) {
        return Err(format!("ベリファイできません。サーバのファイルが読めません: {e}"));
    }
    let remote = hasher.finish();
    if remote == local {
        Ok(())
    } else {
        let short = |s: &str| s.chars().take(12).collect::<String>();
        Err(format!("内容が一致しません。手元 {}… ≠ サーバ {}…", short(&local), short(&remote)))
    }
}

/// 取り消しの記録に手順を積み、やり直しの記録を空にする。`jobs.rs` のワーカーと試験からも使えるように、独立の関数にする。
fn did_step(undo: &crate::undo::Stack, redo: &crate::undo::Stack, step: Undo) {
    undo.push(step);
    redo.clear();
}

/// Ctrl+A は、端末版の `mark_all` と同じく常に全部をマークする。マークを外すのは Esc で、`..` は `set_mark_at` が飛ばす。
fn mark_all(pane: &mut Pane) {
    for i in 0..pane.entries.len() {
        pane.set_mark_at(i);
    }
}

/// ウィンドウ版が見る `cian.ssh` の1つのログインである。`stored` は、ログインに使う設定（パスワード・`password_cmd`・鍵）があるかを表す。
/// ウィンドウ版は、`stored` が false の場合だけパスワードの欄を表示する。
fn ssh_user_row(at: usize, u: &cian_lua::SshUser) -> serde_json::Value {
    serde_json::json!({
        "at": at,
        "name": u.name,
        "stored": u.has_secret(),
        // 鍵の設定があるかを返す。ウィンドウ版が、一覧に「鍵」と「保存」のどちらを表示するかを決めるために使う。
        "keyed": u.key_path().is_some(),
    })
}

#[cfg(test)]
mod ssh_row_tests {
    use super::*;

    #[test]
    fn a_key_is_something_to_log_in_with() {
        let mut u = cian_lua::SshUser::plain("u");
        u.key = Some("~/.ssh/id_ed25519".into());
        let row = ssh_user_row(0, &u);
        assert_eq!(row["stored"], serde_json::json!(true), "no password box for a key");
        assert_eq!(row["keyed"], serde_json::json!(true));
    }

    #[test]
    fn a_stored_password_is_not_a_key() {
        let mut u = cian_lua::SshUser::plain("u");
        u.password = Some("s3cret".into());
        let row = ssh_user_row(1, &u);
        assert_eq!(row["stored"], serde_json::json!(true));
        assert_eq!(row["keyed"], serde_json::json!(false), "the badge must not claim a key");
        // パスワードそのものは、行に含めない。
        assert_eq!(row.as_object().unwrap().len(), 4);
        assert!(!row.to_string().contains("s3cret"));
    }

    #[test]
    fn a_bare_name_is_asked_for_a_password() {
        let row = ssh_user_row(2, &cian_lua::SshUser::plain("root"));
        assert_eq!(row["stored"], serde_json::json!(false));
        assert_eq!(row["keyed"], serde_json::json!(false));
        assert_eq!(row["name"], serde_json::json!("root"));
        assert_eq!(row["at"], serde_json::json!(2));
    }
}

#[cfg(test)]
mod markall_tests {
    use super::*;

    #[test]
    fn a_partial_selection_becomes_everything_not_nothing() {
        let dir = std::env::temp_dir().join(format!("cian-markall-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for n in ["a.txt", "b.txt", "c.txt"] {
            std::fs::write(dir.join(n), "x").unwrap();
        }
        let mut pane = Pane::new(dir.clone()).unwrap();
        // 手で1つだけマークした状態から始める。
        let at = pane.entries.iter().position(|e| !e.is_parent).unwrap();
        pane.set_mark_at(at);
        mark_all(&mut pane);
        assert_eq!(pane.mark_count(), 3, "all three, not zero");
        // `..` が操作の対象に入らないことを確かめる。
        assert!(pane.entries.iter().filter(|e| e.is_parent)
            .all(|e| !pane.marks.contains(&e.path)));
        // 2回目の押下でもマークを残す。マークを外すのは Esc である。
        mark_all(&mut pane);
        assert_eq!(pane.mark_count(), 3);
        std::fs::remove_dir_all(&dir).ok();
    }

    /// サーバの最上位には `..` の行を付けず、ほかの場所では一覧の先頭に `..` を置くことを確かめる。ローカルのペインと同じ動作である。
    #[test]
    fn remote_rows_carry_an_up_row_everywhere_but_the_root() {
        let entries = vec![cian_scp::RemoteEntry { name: ".cache".into(), is_dir: true, size: 0, link: false }];
        let home = remote_rows("/home/u", &entries);
        assert!(home[0].is_parent, "`..` leads");
        assert_eq!(home[0].path.to_string_lossy(), "/home", "and points one level up");
        let root = remote_rows("/", &entries);
        assert!(root.iter().all(|e| !e.is_parent), "no `..` at `/`");
        assert_eq!(root.len(), 1);
    }
}

#[cfg(test)]
mod undo_stack_tests {
    use super::*;

    #[test]
    fn something_new_empties_the_redo_side() {
        // 取り消した後に新しい操作をすると、古いやり直しが消えることを確かめる。
        // 消すのは `Stack::push` ではなく `did_step` である。
        let undo = crate::undo::Stack::default();
        let redo = crate::undo::Stack::default();
        redo.push(Undo::Rename { from: "/a".into(), to: "/b".into() });
        did_step(&undo, &redo, Undo::Created { path: "/c".into() });
        assert!(redo.pop().is_none(), "the undone branch is gone");
        assert!(undo.pop().is_some());
    }
}
