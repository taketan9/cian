//! cian のエンジンで、`cian_core` をパイプ越しに使わせる。標準入力と標準出力で、1行に1つの JSON を受け取り、返す。
//! 返事は答える `id` を持ち、長い処理は `id` の代わりに `event` を持つ行で通知する（`wire`）。記録で読め、手で打てる形にするためである。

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

/// 前端からの1つの呼び出しである。
#[derive(Deserialize)]
struct Request {
    id: u64,
    method: String,
    #[serde(default)]
    params: serde_json::Value,
}

/// 描く側に渡すペインの形である。`cian_core::Pane` をそのまま送らない。エンジンの全項目が約束事の一部になるためである。
#[derive(Serialize)]
struct PaneView {
    cwd: String,
    entries: Vec<Row>,
    cursor: usize,
    /// マークした行の数である。状態行に出す数で、数えるのはエンジンの役割とする。
    marked: usize,
    /// ドットファイルを表示しているかである。切り替えのメニューが今の値を名前の横に出すため、エンジンの値を返す。
    hidden_shown: bool,
    /// 片側のタブ（タブごとにパンくずを1つ）と、表示中のタブである。
    tabs: Vec<String>,
    tab: usize,
    /// 一覧を絞る語である。Esc が消すものが有るかを知るために使う。行の数からは、絞った結果か元の件数かを区別できないためである。
    filter: String,
    /// 常設のマスクである。`filter` と違いディレクトリを移っても残る。ウィンドウ版が、空に見えるフォルダの理由を表示するために使う。
    mask: String,
    /// ペインが中を表示している書庫である。行のパスはディスクに無く、開く方法が違うことを、ウィンドウ版が知るためである。
    archive: Option<String>,
    /// ペインがサーバを表示している場合の `user@host` である。Enter・`..`・`c` がネットワーク越しの操作になることを、ウィンドウ版が知るためである。
    remote: Option<String>,
    /// 接続先の中の場所である。リモートのペインの `cwd` はローカルの元の場所を指す。確認のダイアログに実際のコピー先を表示するために使う。
    remote_path: Option<String>,
    /// ペインが表示するフラットな一覧（ブランチの表示やパネル化した検索）の名前である。Esc がディレクトリへ戻ることを、ウィンドウ版が知るためである。
    flat: Option<String>,
    /// ペインの並び順である。並び順はペインごとに持つ。ウィンドウ版が全体で1つの並び順を持つと、Tab の後に違うペインの並び順を表示するためである。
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
    /// 一覧には有るが、ダウンロードされていないファイルである。読むとネットワークから取得する。
    cloud: bool,
    /// The synthetic `..` row: navigable, never a target.
    parent: bool,
    marked: bool,
}

impl PaneView {
    /// 片側の有効なタブを、片側のタブの列を付けて返す。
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
            // `of_side` が埋める。ペイン単体は同じ側のタブを知らないためである。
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
    /// Shift+F12 で、フォーカスのあるペインだけを全体の大きさで表示する。ほかのペインは隠れるだけで、動き続ける。
    zoom: bool,
    /// タブの全ペインに同時に入力する。同じコマンドを複数のサーバで実行するためで、タブごとに持つ。
    sync: bool,
    /// 同期の入力を受けるペインで、空の場合は全ペインが受ける。端末版の `Shells::sync_members` と同じく、同期を無効にすると空に戻す。
    sync_members: std::collections::BTreeSet<u64>,
    /// タブの目的を表す名前で、空の場合は番号を表示する。名前があると、タブを開かずに区別できるためである。
    name: String,
}

/// ウィンドウの片側と、片側が持つタブの一覧である。有効なタブがペインとして扱われ、`pane_mut` は今までどおり `&mut Pane` を返す。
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
    /// 転送の進捗の番号のカウンタで、ジョブの列のカウンタとは別に持つ。SFTP の転送はジョブの列を通らないためである。
    transfer_op: u64,
    undo: Stack,
    find: Find,
    /// 後の貼り付けのために預かった選択である。OS のクリップボードとも、フォーカスのあるペインとも関係しない。
    clip: Option<cian_core::clip::Clipboard>,
    /// cian がノーマルモードのために切り替える前の入力ソースである。`restore` が利用者の選んでいた入力ソースに戻すために持つ。
    ime_saved: Option<String>,
    /// 転送の速さの上限（バイト毎秒）である。サーバへのコピーは他人のネットワークを使うため、昼間も使える速さに絞る。
    limit_bps: Option<u64>,
    /// 取得して開いたサーバのファイルの、接続・リモートのパス・一時ファイルの場所である。保存の際に書き戻す先を知るために持つ。
    remote_member: Option<(cian_scp::Target, String, std::path::PathBuf)>,
    /// 比べるために取得した一時ファイルを、`一時ファイル → (サーバ, サーバのパス)` で記録する。保存は表を引いて送り直し、閉じる際に表を引いて消す。
    /// 左右の2つが同時にある場合があるため表にし、単体で開いた `remote_member` とは別に持つ。
    fetched: std::collections::HashMap<std::path::PathBuf, (cian_scp::Target, String)>,
    /// 展開して開いた書庫のメンバーの、書庫・メンバーの名前・一時ファイルの場所である。保存の際に書き戻す先を知るために持つ。
    member: Option<(std::path::PathBuf, String, std::path::PathBuf)>,
    /// 時間のかかった要求を、新しい順に持つ。エンジンは要求を1つずつ処理するため、固まった間の1件が診断の結果になる。
    /// 診断のログを有効にしていなくても `:log` で読めるように、`SLOW_MS` を超えたものだけを持つ。
    slow: Vec<(String, u128)>,
    pair: Option<(std::path::PathBuf, cian_core::grepedit::TextFile)>,
    /// ビューアで開いたファイルを、`view_file` が読んだ形で持つ。文字コードの読み直しには元のバイト列が要るためである。
    shown: Option<(std::path::PathBuf, cian_core::viewer::View)>,
    /// 16進のエディタで開いたバイナリと、上書きした内容である。文字列は文字コードを通し、バイト列はそのまま保存するため、`open` と分ける。
    hex: Option<(std::path::PathBuf, cian_core::viewer::View)>,
    /// ビューアが開いたファイルのパス・内容・読んだ時の印を持つ。保存は前端の指定ではなく `open` を使って書き戻す。
    /// 別のパスへ書かず、文字コード・BOM・改行を変えないためである。印は、開いたファイルの上に書くのかを確かめるために持つ。
    open: Option<(
        std::path::PathBuf,
        cian_core::grepedit::TextFile,
        Option<cian_core::stamp::Stamp>,
    )>,
    /// `:mirror` が有効な場合は、反対側のペインも同じ移動をする。
    mirror: bool,
    /// SFTP の転送の後に、全ファイルを読み直してチェックサムを確かめる。初期設定では無効で、通信量が2倍になるためである。
    verify_transfers: bool,
    /// `u` で戻し、Ctrl+R を待つ手順である。戻すスタックに新しい手順が積まれた場合は空にする。
    redo: Stack,
    /// すべてのシェルで、属するタブと分割を問わない。シェルは要求があった時に起動する。パネルを開かないセッションが多いためである。
    shells: Vec<shell::Shell>,
    /// タブごとの階層で、シェルの配置と、キーボードの入力先のシェルを持つ。
    tabs: Vec<ShellTab>,
    shell_at: usize,
    shell_next: u64,
    /// リモートのペインの接続先と接続の方法である。ディレクトリごとにパスワードを訊かないために持ち、メモリの中だけに置く。
    remotes: std::collections::HashMap<String, cian_scp::Target>,
    /// ワーカーが作り終え、`connectdone` を待つ接続である。中に資格情報を持つため、`KEEP_CONNECT` より古いものは次の接続が届いた際に消す。
    connects: Arc<Mutex<std::collections::HashMap<u64, Made>>>,
}

impl Session {
    /// 記録に残す要求の時間の下限（ミリ秒）である。検査が失敗と見なす5秒より手前に置き、遅くなっていく過程を記録に出す。
    const SLOW_MS: u128 = 1_000;

    /// 何件まで残すか。固まった直前の数件だけが読まれるためである。
    const SLOW_KEEP: usize = 10;

    /// 要求1件の所要時間を受け取り、遅ければ残す。
    fn note_slow(&mut self, method: &str, ms: u128) {
        if ms < Self::SLOW_MS {
            return;
        }
        cian_core::log::log(&format!("slow request: {method} took {ms}ms"));
        self.slow.insert(0, (method.to_string(), ms));
        self.slow.truncate(Self::SLOW_KEEP);
    }

    fn new(dir: std::path::PathBuf, out: Out) -> anyhow::Result<Self> {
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
            // 初期値は init.lua が決め、切り替えはセッションの間だけ値を変える。端末版も同じ2つの設定を読む。
            verify_transfers: {
                let cfg = cian_lua::load();
                cian_core::cloud::set_include(cfg.options.read_cloud_files.unwrap_or(false));
                cfg.options.verify_transfers.unwrap_or(false)
            },
            // `cian.set_option("transfer_limit", "2M")` を読む。端末版も起動時に読み、ウィンドウ版も同じ設定で転送を絞るためである。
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

    /// 前端が示すカーソルの位置を、エンジンのペインに取り込む。カーソルは前端が打鍵ごとに動かし、エンジンには送らないためである。
    /// ペインを指定する要求は、どれもカーソルの位置を送る。各処理ではなく、`take_cursor` で1回だけ取り込む。
    fn take_cursor(&mut self, req: &Request) {
        // 両方のペインのカーソルを毎回取り込む。`compare` は `=` の1回の押下で、両方のカーソルの行を必要とするためである。
        for which in ["left", "right"] {
            let Some(at) = req.params["cursors"][which].as_u64() else { continue };
            if let Ok(pane) = self.pane_mut(which) {
                // 前端の値を信用せず、一覧の範囲に収める。前端の最後の描画の後に、一覧が変わった場合があるためである。
                pane.cursor = (at as usize).min(pane.entries.len().saturating_sub(1));
            }
        }
    }

    /// 比べる側のファイルを、ローカルのパスにして返す。サーバのペインは一時ファイルへ取得してパスを返し、取得元を `fetched` に記録する。
    /// `ok` が無い間は大きいファイルを通知なしに取得せず、先に訊くために `needs_ok` を返す。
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
        // 開けない大きさの場合は、取得する前に断る。並べて直す画面は grep と同じ 8MB の上限で断り、取得した後に断ると待たせるだけになるためである。
        if let Some(c) = ceiling {
            if len > c {
                anyhow::bail!("{}MB を超えるファイルは並べられません", c / (1024 * 1024));
            }
        }
        if !ok && len > cian_scp::ASK_ABOVE_BYTES {
            return Ok(Err(len));
        }
        let remote_path = path.display().to_string();
        // 取得済みの場合は、取得済みのファイルを使う。`=` は compare の直後に twofiles を呼ぶため、二度取得せず、大きさも二度訊かない。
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

 /// 取得した一時ファイルを、閉じた際に削除する。保存せずに閉じた場合も、大きさに関係なく削除する。
    fn drop_fetched(&mut self) {
        for at in self.fetched.keys() {
            let _ = std::fs::remove_file(at);
        }
        self.fetched.clear();
        // 空になった置き場のディレクトリも削除する。サーバから取得したファイルの入れ物が溜まり続けないためである。
        let _ = std::fs::remove_dir(Self::fetch_dir());
    }

    fn fetch_dir() -> std::path::PathBuf {
        std::env::temp_dir().join(format!("cian-compare-{}", std::process::id()))
    }

    /// 保存した先がサーバから落としたものなら、上げ直す。
    /// 保存した先がサーバから落としたものなら、向こうでの名前を返す。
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

    /// 戻すスタックに手順を積み、やり直しのスタックを空にする。何かが起きた箇所は、すべて `did` を通す。
    /// 戻すとやり直しの処理だけは、手順ではなく移動のため、直接積む。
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

    /// ウィンドウ版が必要とする形で片側を返す。有効なタブの一覧とタブの列である。ペインを返す返事は、すべて `view` を通す。
    fn view(&mut self, which: &str) -> anyhow::Result<serde_json::Value> {
        Ok(serde_json::to_value(PaneView::of_side(self.side_mut(which)?))?)
    }

    /// プロンプトを空にしてから、コマンドを打ち込む。書き込みは今の行の後ろに足し、打ちかけの字に続いてしまうためである。
    /// コマンドを打ち込む経路はすべて `write_command` を通す。貼り付けと生のバイト（`shellinput`）は行を置き換えないため通さない。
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
        // 走らせる改行は CR である。LF では PowerShell が継続プロンプトで待つ。
        sh.write(cian_core::shellwhere::ENTER);
        Ok(())
    }

    fn shell_now(&mut self) -> Option<&mut shell::Shell> {
        let id = self.tabs.get(self.shell_at)?.focus;
        self.shells.iter_mut().find(|s| s.id == id).filter(|s| s.alive())
    }

    /// ウィンドウ版に渡すパネルの形で、表示中のタブの全ペインの位置と画面である。位置は分割の階層を持つエンジンが計算する。
    fn shell_reply(&self) -> serde_json::Value {
        let Some(tab) = self.tabs.get(self.shell_at) else {
            return serde_json::json!({ "gone": true });
        };
        let mut places = Vec::new();
        if tab.zoom {
            // 拡大中はフォーカスのあるペインがパネル全体を占め、ほかは画面の外に置く。大きさは枠から決まるため、自動で合う。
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
        // 仕切りの位置を返し、ウィンドウ版が仕切りごとにつまみを置く。拡大中は画面のペインが1つのため、仕切りを返さない。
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
        // `cian.set_option("shell", …)` を読む。パネルごとに読み直す。`init.lua` を読み直した後に開くシェルが、新しい指定に従うためである。
        let program = cian_lua::load().options.shell.unwrap_or_else(cian_pty::default_shell);
        let sh = shell::Shell::start(id, cwd, rows, cols, &program, self.out.clone())?;
        self.shells.push(sh);
        Ok(id)
    }

    /// どのタブも指していないシェルを取り除く。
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

    /// 1つの呼び出しに答える。エラーはダイアログで人が読むため、照合するコードではなく文字列にする。
    fn handle(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        // `:mirror` は、ペインを動かす各操作の中ではなく、すべての呼び出しの前後で測る。端末版の `handle_key` と同じく、入口を1つにするためである。
        let was = self.mirror_anchor(req);
        let out = self.handle_inner(req);
        let moved = self.mirror_follow(was);
        // ウィンドウ版は返事で1つのペインを描く。反対側も動いた場合は同じ返事で伝える。伝えないと、次の更新まで追従が表示されないためである。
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

    /// `:mirror` が有効な場合に、呼び出しが指定するペインの今の場所を返す。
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
            // 鏡の追従を止めた場合は、`mirror_said` を返して状態行に表示させる。通知せずに止まると、壊れたように見えるためである。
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

/// 大きいファイルを取得するかを、ウィンドウ版に訊かせる返事を作る。エンジンは画面を持たず、訊くべきだという事実を返す。
/// 利用者が承知した場合は、ウィンドウ版が `ok: true` を付けて同じ操作を呼び直す。
fn big(name: &str, len: u64) -> serde_json::Value {
    serde_json::json!({
        "needs_ok": true,
        "name": name,
        "mb": (len as f64 / 1024.0 / 1024.0 * 10.0).round() / 10.0,
    })
}

/// 異常終了したエンジンが残した一時ファイルを削除する。置き場はエンジンごと（`cian-compare-<pid>`）である。
/// 自分のものでなく、1時間以上触られていない置き場だけを削除する。動いている別のエンジンの作業を消さないためである。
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
    // どのビルドかを答える。端末版と同じ形（版と git の SHA）である。
    // 答えない場合、引数は開く場所として読まれ、パスとして失敗する。
    if std::env::args().skip(1).any(|a| matches!(a.as_str(), "-v" | "-V" | "--version")) {
        println!("cian {} ({})", env!("CARGO_PKG_VERSION"), env!("CIAN_COMMIT"));
        return Ok(());
    }
    sweep_old_fetches();
    // 開く場所は、引数が無い場合は init.lua の `home` を使う。端末版の `default_home` と同じ順で、無ければホーム、ホームも無ければ今の場所である。
    // `main.js` がフォルダを渡さずにエンジンを起動する場合があるためである。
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
        // 要求として読めない行にも答える。前端が来ない `id` を待ち続けないためである。
        match serde_json::from_str::<Request>(&line) {
            Ok(req) => {
                // 固まりは返らない1件として現れるため、所要時間を `main` のループで測る。要求を処理する経路は、`main` のループ1本だけである。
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

/// パスをシェルに渡せる形にする。単一引用符で囲み、中の単一引用符は `sh` が受け付ける形（閉じ・エスケープ・開き）で書く。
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

/// Base64 を依存なしで書く。オフライン用のソース一式に crate を1つ増やさないためである。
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

/// リモートの項目をペインの行にする。行の `path` はリモートの絶対パスで、`..` の行は移動の処理が受け取る。最上位の `/` には `..` を付けない。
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

/// ファイルの末尾 `cap` バイトを、緩く解釈して返す。ログは末尾に意味があるためである。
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

/// ファイルの更新時刻を今にする。既にあるファイルへの `:touch` は、変わったことを通知する用途で使うためである。
fn filetime_now(path: &std::path::Path) -> std::io::Result<()> {
    let f = std::fs::OpenOptions::new().append(true).open(path)?;
    f.set_modified(std::time::SystemTime::now())
}

/// シェル風の glob を、両端を固定した正規表現にする。特別な文字は `*` と `?` だけで、`.` を任意の文字に一致させないためである。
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

/// 先頭の `~` をホームに展開し、ほかは展開しない。ファイラーに入力したパスはパスであり、シェルの行ではないためである。
fn shellexpand(path: &str) -> String {
    // SharePoint のアドレスを、WebDAV の `\\host@SSL\DavWWWRoot\…` のパスに変換する。
    // 入力したパスはすべて `shellexpand` を通るため、`z` や設定も同じ変換を受ける。
    let path = &cian_core::sharepoint::to_unc(path);
    let Some(rest) = path.strip_prefix('~') else { return path.to_string() };
    match std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }) {
        Some(home) => format!("{}{rest}", home.to_string_lossy()),
        None => path.to_string(),
    }
}

/// `lines` の引数が有る場合に返す。ウィンドウ版が持つファイルの今の内容で、エンジンが最後に読んだ内容より新しい場合がある。
fn lines_of(req: &Request) -> Option<Vec<String>> {
    req.params["lines"]
        .as_array()
        .map(|a| a.iter().map(|v| v.as_str().unwrap_or("").to_string()).collect())
}

/// 前後の空白を取り除いた文字列の引数を返し、無い場合は空を返す。入力の末尾に残った空白が、ファイル名に入らないためである。
fn arg(req: &Request, key: &str) -> String {
    req.params[key].as_str().unwrap_or("").trim().to_string()
}

/// 進捗を誰にも報告しないハンドルで、書庫の操作を実行する。書庫の4つの呼び出しは `Ctl` を求めるが、進捗バーを持たないためである。
fn quietly<T>(f: impl FnOnce(&mut cian_core::progress::Ctl) -> T) -> T {
    let stop = std::sync::atomic::AtomicBool::new(false);
    let mut noop = |_: &cian_core::progress::Progress| {};
    let mut ctl = cian_core::progress::Ctl { cancel: &stop, on_progress: &mut noop };
    f(&mut ctl)
}

/// ウィンドウ版が開く背景と、明暗の向きを返す。`gui_look` はウィンドウ版の見た目（白磁・陰翳・端末譲り）で、`theme` はパレットである。
/// `hakuji` はパレットではなく、`by_name` は `None` を返す。`expect` を使わず、色の問い合わせでエンジンを終了させない。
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

/// 書庫を、種類を問わず変更する。4つの呼び出し側が、zip と tar の違いを知らずに済むように1つの関数にする。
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

/// `paths` の引数を返す。パネル化・ドロップ・デスクトップからの送信・クリップボードからの送信の4つが、ウィンドウ版で選んだローカルのファイルの一覧として使う。
fn paths_of(req: &Request) -> Vec<std::path::PathBuf> {
    req.params["paths"]
        .as_array()
        .map(|a| a.iter().filter_map(|v| v.as_str()).map(std::path::PathBuf::from).collect())
        .unwrap_or_default()
}





/// パスを読まない理由を、利用者の言葉で返す。名前付きパイプや `/dev/zero` は実在し、読むと返らないだけで、「ありません」では誤りである。
/// ビューア・バイト列・先頭の行・チェックサムの4か所が使うため、文を1つの関数に置く。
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

/// 作り終えて引き取られない接続を残す時間である。描画中のウィンドウ版を待てる長さにし、パスワードを長くメモリに置かない。
const KEEP_CONNECT: std::time::Duration = std::time::Duration::from_secs(300);

/// 接続のパスワードの出どころである。`password_cmd` は他人のプログラムで、要求を処理するスレッドで実行してはならないため、型で分ける。
enum Secret {
    /// 既に分かっている値である（`init.lua` に書いたものか、ウィンドウ版で入力したもの）。
    Given(String),
    /// ワーカーで、時間の上限を付けてコマンドを実行して得る。
    FromCommand(String),
}

/// ワーカーが作り終え、`connectdone` を待つ接続である。
struct Made {
    target: cian_scp::Target,
    label: String,
    resolved: String,
    entries: Vec<cian_scp::RemoteEntry>,
    at: std::time::Instant,
}

/// 要求を処理するスレッドの外で接続し、終わったら通知する。結果は、成功・鍵が断られパスワードが要る・失敗と理由、の3つである。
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
        // どこへ接続できなかったかを書き添える。下から来る理由は `Connection refused` のような英語の1行で、何をしようとしたかが読めないためである。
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
            // `cian_lua` を通して実行する。時間の上限は `cian_lua` が持ち、端末版も同じ経路で同じパスワードを引くためである。
            Secret::FromCommand(cmd) => match cian_lua::run_password_cmd(&cmd) {
                Ok(p) => p,
                // 失敗の理由に `password_cmd` の名前を付ける。直す場所は `init.lua` で、利用者がどの行を見るかを知るためである。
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
                // 鍵は設定済みだが、サーバに鍵が登録されていない場合だけは、失敗ではなく質問で答える。鍵の名前を返し、ウィンドウ版がパスワードを訊き直す。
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

/// 1つの AI の要求を主ループの外で実行し、通知で答える。AI のコマンドはどれも、ワーカーで会話し、返事を包み、`ai` を通知する形である。
/// `wrap` は返事を通知の中身にし、断る場合もある。
fn ai_in_background(
    out: Out,
    cfg: cian_ai::AiConfig,
    system: String,
    user: String,
    wrap: impl FnOnce(String) -> Result<serde_json::Value, String> + Send + 'static,
) {
    ai_in_background_with(out, cfg, system, Vec::new(), user, Vec::new(), wrap)
}

/// `ai_in_background` と同じ処理を、前の会話を付けて行う。会話を持つのはチャットだけである。
/// ほかの4つの呼び出し側は返事を解析する。前の会話を付けると、返事が前の会話の形になるためである。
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

/// AI の設定を返す。無い場合は、設定の方法を1文で返す。
fn ai_config() -> anyhow::Result<cian_ai::AiConfig> {
    cian_ai::AiConfig::from_lua(&cian_lua::load())
        .ok_or_else(|| anyhow::anyhow!("AI が設定されていません（init.lua の cian.ai{{…}}）"))
}

/// 転送したファイルを読み直し、送った内容と比べる。ローカルのファイルとリモートのファイルを同じハッシュで計算し、二度取得しない。
/// SFTP は短く届いた送信も成功と扱い、比べる処理だけが不一致を検知するためである。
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

/// 戻すとやり直しの2つのスタックを一緒に動かす。`jobs.rs` のワーカーと試験が、セッションと同じ規則を使えるように独立の関数にする。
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

/// ウィンドウ版が見る `cian.ssh` の1つのログインである。`stored` は、パスワードの保存ではなく、ログインに使えるものが有るかを表す。
/// ウィンドウ版はパスワードの欄を出すかを `stored` で決め、エンジンは鍵を先に試すため、鍵も数える。
fn ssh_user_row(at: usize, u: &cian_lua::SshUser) -> serde_json::Value {
    serde_json::json!({
        "at": at,
        "name": u.name,
        "stored": u.has_secret(),
        // 資格情報の種類を返す。表示の名前にだけ使い、パスワードを保存したホストに「鍵あり」と表示しないためである。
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
        // 秘密の値は行に含めない。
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
        // 移動を戻し、名前を変え、Ctrl+R を押下した場合に、古いやり直しが消えていることを確かめる。
        // 消すのは `Stack::push` ではなく `Session::did` である。
        let undo = crate::undo::Stack::default();
        let redo = crate::undo::Stack::default();
        redo.push(Undo::Rename { from: "/a".into(), to: "/b".into() });
        did_step(&undo, &redo, Undo::Created { path: "/c".into() });
        assert!(redo.pop().is_none(), "the undone branch is gone");
        assert!(undo.pop().is_some());
    }
}
