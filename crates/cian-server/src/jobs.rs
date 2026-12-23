//! 呼び出しより長く続く処理を扱う。呼び出しにはすぐ操作の番号を返す。処理は別のスレッドで行い、番号を付けて進捗を通知する。
//! 一度に実行するのは1つで、ほかは列で待つ（`:queue`）。長いコピーの最中に、ほかの操作を断らずに受け付けるためである。

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use cian_core::ops::{self, Conflict, DeleteMode, OpReport};
use cian_core::progress::{self, Ctl, Progress};

use crate::undo::{Stack, Undo};
use crate::wire::Out;

/// 実行中の操作が進捗を通知する間隔（ミリ秒）である。ファイルごとに通知すると、前端に大量の行を送ることになるためである。
const REPORT_EVERY_MS: u128 = 80;

/// 前端に伝える、実行中の操作の状態である。
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Copy,
    Move,
    Delete,
}

impl Kind {
    fn name(self) -> &'static str {
        match self {
            Kind::Copy => "copy",
            Kind::Move => "move",
            Kind::Delete => "delete",
        }
    }
}

/// 操作の種類と、確認のダイアログの答え（同じ名前がある場合の扱いと、削除の方法）である。
#[derive(Clone, Copy)]
pub struct Plan {
    pub kind: Kind,
    pub conflict: Conflict,
    pub delete: DeleteMode,
}

impl Plan {
    /// 端末版と同じ初期設定を返す。既にある名前は飛ばし、削除はゴミ箱へ送る。
    pub fn of(kind: Kind) -> Self {
        Plan { kind, conflict: Conflict::Skip, delete: DeleteMode::Trash }
    }
}

/// 列で待っている操作を、後で実行するために必要な情報である。
struct Pending {
    op: u64,
    plan: Plan,
    paths: Vec<PathBuf>,
    dest: Option<PathBuf>,
    out: Out,
    undo: Stack,
    redo: Stack,
}

impl Pending {
    /// `:queue` に、まだ始まっていないジョブのファイル数と行き先を表示する。
    fn line(&self, state: &'static str) -> serde_json::Value {
        serde_json::json!({
            "op": self.op,
            "kind": self.plan.kind.name(),
            "total": self.paths.len(),
            "dest": self.dest.as_ref().map(|p| p.display().to_string()),
            "state": state,
            "stopping": false,
        })
    }
}

/// スレッドで実行中の操作である。
struct Live {
    op: u64,
    kind: &'static str,
    total: usize,
    dest: Option<String>,
    cancel: Arc<AtomicBool>,
}

#[derive(Default)]
struct Inner {
    next: AtomicU64,
    /// 実行中の操作で、最大1つである。同じディスクで2つのコピーを同時に行っても、全体の時間は短くならないためである。
    running: Mutex<Option<Live>>,
    waiting: Mutex<VecDeque<Pending>>,
    /// ジョブの列に入れずに実行する、長い処理の一覧である。チェックサムは読むだけのため、コピーが終わるのを待たせない。
    /// 列で待つジョブとは別に持ち、`:queue` への表示と取り消しに使う。
    side: Mutex<Vec<Live>>,
}

/// 操作に番号を付けて実行し、一覧の取得と取り消しを受け付ける。
#[derive(Default)]
pub struct Jobs {
    inner: Arc<Inner>,
}

impl Jobs {
    /// 操作を始めるか、列に入れる。ファイルを変える前に、通知に付ける番号と、前に待っているジョブの数（`0` は開始済み）を返す。
    pub fn start(
        &self,
        plan: Plan,
        paths: Vec<PathBuf>,
        dest: Option<PathBuf>,
        out: Out,
        undo: Stack,
        redo: Stack,
    ) -> (u64, usize) {
        let op = self.inner.next.fetch_add(1, Ordering::Relaxed) + 1;
        let job = Pending { op, plan, paths, dest, out, undo, redo };
        // 2つのロックを同時には持たない。`start` 以外の関数も同じである。
        let busy = self.inner.running.lock().unwrap().is_some();
        if busy {
            let mut waiting = self.inner.waiting.lock().unwrap();
            waiting.push_back(job);
            return (op, waiting.len());
        }
        run(Arc::clone(&self.inner), job);
        (op, 0)
    }

    /// ジョブの列に入らないが同じ通知で報告する処理（接続）に、次の操作の番号を返す。カウンタを1つにし、番号の重複を防ぐ。
    pub fn next_op(&self) -> u64 {
        self.inner.next.fetch_add(1, Ordering::Relaxed) + 1
    }

    /// `:queue` のために、実行中のジョブを先頭にして列を返す。
    pub fn listing(&self) -> Vec<serde_json::Value> {
        let mut rows = Vec::new();
        if let Some(j) = self.inner.running.lock().unwrap().as_ref() {
            rows.push(serde_json::json!({
                "op": j.op,
                "kind": j.kind,
                "total": j.total,
                "dest": j.dest,
                "state": "running",
                "stopping": j.cancel.load(Ordering::Relaxed),
            }));
        }
        rows.extend(self.inner.waiting.lock().unwrap().iter().map(|j| j.line("waiting")));
        rows.extend(self.inner.side.lock().unwrap().iter().map(|j| {
            serde_json::json!({
                "op": j.op,
                "kind": j.kind,
                "total": j.total,
                "dest": j.dest,
                "state": "running",
                "stopping": j.cancel.load(Ordering::Relaxed),
            })
        }));
        rows
    }

    /// 操作を止めるか、始まる前に列から外す。実行中の操作はファイルの間で止め、ファイルの途中では止めない。
    /// 列から外した操作も `done` を送る。実行されないジョブを、前端が待ち続けないためである。
    pub fn cancel(&self, op: u64) -> bool {
        if let Some(j) = self.inner.running.lock().unwrap().as_ref() {
            if j.op == op {
                j.cancel.store(true, Ordering::Relaxed);
                return true;
            }
        }
        if let Some(j) = self.inner.side.lock().unwrap().iter().find(|j| j.op == op) {
            j.cancel.store(true, Ordering::Relaxed);
            return true;
        }
        let dropped = {
            let mut waiting = self.inner.waiting.lock().unwrap();
            match waiting.iter().position(|j| j.op == op) {
                Some(at) => waiting.remove(at),
                None => None,
            }
        };
        match dropped {
            Some(j) => {
                j.out.event(
                    "done",
                    serde_json::json!({
                        "op": op, "ok": 0, "skipped": 0,
                        "errors": [], "cancelled": true, "ms": 0,
                    }),
                );
                true
            }
            None => false,
        }
    }

    /// 選択したファイルのチェックサムを、要求を処理するスレッドの外で計算する。すぐに操作の番号を返し、結果は番号の付いた `hash` の通知で送る。
    /// エンジンは要求を1つずつ処理し、中で計算するとウィンドウ全体が止まるためである。大きいファイル1つでも進捗バーが動くように、バイト数も通知する。
    pub fn start_hash(
        &self,
        paths: Vec<PathBuf>,
        kind: cian_core::attrs::HashKind,
        out: Out,
    ) -> (u64, usize) {
        use cian_core::attrs::{hash_file_watching, special};

        let op = self.inner.next.fetch_add(1, Ordering::Relaxed) + 1;
        let total = paths.len();
        let shown = match kind {
            cian_core::attrs::HashKind::Md5 => "md5",
            cian_core::attrs::HashKind::Sha256 => "sha256",
        };
        let cancel = Arc::new(AtomicBool::new(false));
        self.inner.side.lock().unwrap().push(Live {
            op,
            kind: "hash",
            total,
            dest: None,
            cancel: Arc::clone(&cancel),
        });
        let inner = Arc::clone(&self.inner);
        std::thread::spawn(move || {
            out.event("started", serde_json::json!({ "op": op, "kind": "hash", "total": total }));
            let began = std::time::Instant::now();
            let mut last = std::time::Instant::now() - std::time::Duration::from_secs(1);
            let mut rows: Vec<serde_json::Value> = Vec::new();
            for (at, path) in paths.iter().enumerate() {
                if cancel.load(Ordering::Relaxed) {
                    break;
                }
                let name = path
                    .file_name()
                    .map(|s| s.to_string_lossy().into_owned())
                    .unwrap_or_else(|| path.display().to_string());
                // 通常ファイル以外は、読む前に断る。名前付きパイプは書く側が現れるまで返らず、`/dev/zero` は終わらないためである。
                if let Some(what) = special(path) {
                    rows.push(serde_json::json!({ "name": name, "sum": special_label(what) }));
                    continue;
                }
                let out_for_progress = out.clone();
                let told = &mut last;
                let mut tell = |done: u64, of: u64| {
                    if told.elapsed().as_millis() < REPORT_EVERY_MS {
                        return;
                    }
                    *told = std::time::Instant::now();
                    out_for_progress.event(
                        "progress",
                        serde_json::json!({
                            "op": op,
                            "done": at,
                            "total": total,
                            "bytes": done,
                            "bytes_total": of,
                            "path": name,
                            "ms": began.elapsed().as_millis() as u64,
                        }),
                    );
                };
                match hash_file_watching(path, kind, &cancel, &mut tell) {
                    Ok(Some(sum)) => rows.push(serde_json::json!({ "name": name, "sum": sum })),
                    // ファイルの途中で取り消した場合は、計算済みの行を返す。取り消すまでに計算した結果を、利用者が使えるようにするためである。
                    Ok(None) => break,
                    // 読めないファイルは、ファイルの行だけを失敗にする。要求全体を失敗にすると、ほかのファイルのチェックサムが返らないためである。
                    Err(e) => rows.push(serde_json::json!({
                        "name": name,
                        "sum": format!("（読めません: {}）", e.root_cause()),
                    })),
                }
            }
            // 一覧から外してから通知する。順序が逆だと、`hash` を受けて `:queue` を
            // 読み直した前端に、終わった処理が「実行中」と表示される。
            inner.side.lock().unwrap().retain(|j| j.op != op);
            out.event(
                "hash",
                serde_json::json!({
                    "op": op,
                    "kind": shown,
                    "rows": rows,
                    "cancelled": cancel.load(Ordering::Relaxed),
                    "ms": began.elapsed().as_millis() as u64,
                }),
            );
        });
        (op, 0)
    }
}

/// コピーと移動の取り消しの記録を、作業の前に作る。作業の後では、行き先のファイルを、コピーが作ったのか元からあったのか判別できないためである。
/// 移動は元の場所と移動先の組を持ち、コピーは新しく作るファイルを `copy_creates` で調べる。作るものが無いコピーと削除は記録を作らない。
fn undo_step_for(kind: Kind, paths: &[PathBuf], dest: Option<&std::path::Path>) -> Option<Undo> {
    match (kind, dest) {
        (Kind::Move, Some(d)) => Some(Undo::Moved {
            pairs: paths
                .iter()
                .filter_map(|p| p.file_name().map(|n| (d.join(n), p.clone())))
                .collect(),
        }),
        (Kind::Copy, Some(d)) => match ops::copy_creates(paths, d) {
            made if made.is_empty() => None,
            // 元と行き先も持つ。`Ctrl+R` で同じコピーをやり直すためである。
            made => Some(Undo::Copied { srcs: paths.to_vec(), dest: d.to_path_buf(), paths: made }),
        },
        _ => None,
    }
}

/// 権限が足りずに失敗したコピーか移動を、画面が管理者で再実行できるように、元・先・競合の答えを返す。
/// 競合の答えも渡す。利用者が「飛ばす」と答えたファイルを、再実行で上書きしないためである。
fn elevate_json(plan: &Plan, paths: &[PathBuf], dest: Option<&std::path::Path>) -> serde_json::Value {
    serde_json::json!({
        "kind": if matches!(plan.kind, Kind::Move) { "move" } else { "copy" },
        "paths": paths.iter().map(|p| p.display().to_string()).collect::<Vec<_>>(),
        "dest": dest.map(|d| d.display().to_string()),
        "conflict": if matches!(plan.conflict, Conflict::Skip) { "skip" } else { "overwrite" },
    })
}

/// 操作が終わった通知の中身（成功・飛ばした数・失敗・取り消したか・管理者で再実行するための値・かかった時間）を作る。
/// かかった時間は、進捗の通知が無かった理由が、停滞か、すぐ終わったためかを画面が区別するために返す。
fn done_json(
    op: u64,
    report: &OpReport,
    stopped: bool,
    plan: &Plan,
    paths: &[PathBuf],
    dest: Option<&std::path::Path>,
    began: std::time::Instant,
) -> serde_json::Value {
    serde_json::json!({
        "op": op,
        "ok": report.ok,
        "skipped": report.skipped,
        "errors": report.errors,
        "cancelled": stopped,
        // Windows で権限が足りない場合は、管理者で再実行するための元・先・競合の答えを返す。
        "elevate": (report.permission_denied && cfg!(windows)).then(|| elevate_json(plan, paths, dest)),
        "ms": began.elapsed().as_millis() as u64,
    })
}

/// 1つのジョブをスレッドで実行し、終わったら次のジョブを始める。
fn run(inner: Arc<Inner>, job: Pending) {
    let cancel = Arc::new(AtomicBool::new(false));
    *inner.running.lock().unwrap() = Some(Live {
        op: job.op,
        kind: job.plan.kind.name(),
        total: job.paths.len(),
        dest: job.dest.as_ref().map(|p| p.display().to_string()),
        cancel: Arc::clone(&cancel),
    });

    std::thread::spawn(move || {
        let Pending { op, plan, paths, dest, out, undo, redo } = job;
        let total = paths.len();
        out.event(
            "started",
            serde_json::json!({ "op": op, "kind": plan.kind.name(), "total": total }),
        );
        let began = std::time::Instant::now();

        let undo_step = undo_step_for(plan.kind, &paths, dest.as_deref());

        // 通知の間隔を空ける。コールバックは1MB ごとに呼ばれ、毎回通知しても画面の表示が追いつかないためである。
        let mut last = std::time::Instant::now() - std::time::Duration::from_secs(1);
        let out_for_progress = out.clone();
        let mut on_progress = |p: &Progress| {
            if last.elapsed().as_millis() < REPORT_EVERY_MS {
                return;
            }
            last = std::time::Instant::now();
            out_for_progress.event(
                "progress",
                serde_json::json!({
                    "op": op,
                    "done": p.files_done,
                    "total": p.files_total.max(total),
                    "bytes": p.bytes_done,
                    "bytes_total": p.bytes_total,
                    "path": p.current,
                    "ms": began.elapsed().as_millis() as u64,
                }),
            );
        };
        let mut ctl = Ctl { cancel: &cancel, on_progress: &mut on_progress };

        // バイト数を数えながらコピーする cian-core の関数を使う。`copy_one` では、大きなファイル1つが終わるまで進捗が動かないためである。
        let report: OpReport = match (plan.kind, dest.as_ref()) {
            (Kind::Copy, Some(d)) => progress::copy_many(&paths, d, plan.conflict, &mut ctl),
            (Kind::Move, Some(d)) => progress::move_many(&paths, d, plan.conflict, &mut ctl),
            (Kind::Delete, _) => ops::delete_many(&paths, plan.delete),
            // 行き先の無いコピーと移動は始める前に断る。`_` の分岐は match を網羅するためだけに置く。
            _ => {
                let mut r = OpReport::default();
                r.note_error("no destination");
                r
            }
        };

        let stopped = cancel.load(Ordering::Relaxed);
        if !stopped && report.ok > 0 {
            if let Some(step) = undo_step {
                crate::did_step(&undo, &redo, step);
            }
        }
        // 実行枠を空けてから `done` を送る。逆の順では、`done` を受けて `:queue` を読み直した前端に、終わったジョブが「実行中」と表示される。
        // `Drop` に任せずに `run` の中で空ける。終わったスレッドがロックを持ったまま、次のジョブが始まるのを防ぐためである。
        *inner.running.lock().unwrap() = None;
        out.event("done", done_json(op, &report, stopped, &plan, &paths, dest.as_deref(), began));

        let next = inner.waiting.lock().unwrap().pop_front();
        if let Some(next) = next {
            run(inner, next);
        }
    });
}

/// サーバとの転送で数える、成功・失敗・ファイルの数である。フォルダは転送の前に辿るため、ファイルの数は辿った時点で変わる。
struct RemoteTally {
    ok: usize,
    errors: Vec<String>,
    total: usize,
}

/// 進捗を送る関数である。引数は（済んだ数・全体の数・名前・済んだバイト・全体のバイト・間引かずに送るか）。
type RemoteReport<'a> = dyn FnMut(usize, usize, &str, u64, u64, bool) + 'a;

/// サーバとの1回の転送の、向きによらない条件（移動か・取り消し・速度の上限・操作の番号）である。
struct RemoteRun<'a> {
    cut: bool,
    cancel: &'a AtomicBool,
    limit: Option<u64>,
    op: u64,
}

impl RemoteRun<'_> {
    /// 手元のファイルとフォルダを、サーバの `dest` へ送る。フォルダは先に計画を立て、フォルダを作ってからファイルを送る。
    fn up(&self, target: &cian_scp::Target, files: &[PathBuf], dest: &str, t: &mut RemoteTally, report: &mut RemoteReport) {
        // SFTP にはフォルダごと送る命令が無いため、先に中を調べて一覧を作る。進捗バーの全体の数も、最初から正しく表示できる。
        let mut steps: Vec<(std::path::PathBuf, String)> = Vec::new();
        for f in files {
            match cian_scp::plan_upload(f, dest) {
                Ok(p) => {
                    for d in &p.dirs {
                        // 既にあるフォルダは失敗にしない。同じ転送の2回目では、すべてのフォルダが既にあるためである。
                        let _ = cian_scp::make_dir(target, d);
                    }
                    steps.extend(p.files);
                }
                Err(e) => t.errors.push(format!("{}: {e}", f.display())),
            }
        }
        t.total = steps.len();
        for (i, (from, at)) in steps.iter().enumerate() {
            if self.cancel.load(Ordering::Relaxed) {
                break;
            }
            let shown = at.rsplit('/').next().unwrap_or(at).to_string();
            let mut on = |b: u64, of: u64| report(i, t.total, &shown, b, of, false);
            let mut ctl = cian_scp::Ctl { cancel: self.cancel, on_progress: &mut on, limit_bps: self.limit };
            match cian_scp::upload(target, from, at, None, &mut ctl) {
                Ok(_) => t.ok += 1,
                Err(e) => t.errors.push(format!("{shown}: {e}")),
            }
        }
        // 移動の場合は、すべて届いた後でだけ送り元を消す。途中で消すと、ファイルが両側に分かれ、どれを移し終えたか分からなくなるためである。
        if self.cut && t.errors.is_empty() && !self.cancel.load(Ordering::Relaxed) {
            for f in files {
                let r = if f.is_dir() {
                    std::fs::remove_dir_all(f)
                } else {
                    std::fs::remove_file(f)
                };
                if let Err(e) = r {
                    t.errors.push(format!("{}: {e}", f.display()));
                }
            }
        }
    }

    /// サーバのファイルとフォルダを、手元の `dest` へ取得する。
    fn down(&self, target: &cian_scp::Target, files: &[String], dest: &std::path::Path, t: &mut RemoteTally, report: &mut RemoteReport) {
        let mut steps: Vec<(std::path::PathBuf, String)> = Vec::new();
        // 送り元のそれぞれがフォルダだったかを記録する。移動の場合に、消すときの呼び方を選ぶためである。
        let mut dirs: Vec<bool> = Vec::new();
        for f in files {
            match cian_scp::plan_download(target, f, dest) {
                Ok(p) => {
                    dirs.push(!p.dirs.is_empty());
                    for d in &p.dirs {
                        let _ = std::fs::create_dir_all(d);
                    }
                    steps.extend(p.files);
                }
                Err(e) => {
                    dirs.push(false);
                    t.errors.push(format!("{f}: {e}"));
                }
            }
        }
        t.total = steps.len();
        for (i, (at, from)) in steps.iter().enumerate() {
            if self.cancel.load(Ordering::Relaxed) {
                break;
            }
            let shown = from.rsplit('/').next().unwrap_or(from).to_string();
            let mut on = |b: u64, of: u64| report(i, t.total, &shown, b, of, false);
            let mut ctl = cian_scp::Ctl { cancel: self.cancel, on_progress: &mut on, limit_bps: self.limit };
            match cian_scp::download(target, from, at, &mut ctl) {
                Ok(_) => t.ok += 1,
                Err(e) => t.errors.push(format!("{shown}: {e}")),
            }
        }
        // 移動の場合は、すべて届いた後でだけ送り元を消す。`remove` はフォルダの中身ごと消すため、挙げた1件につき1回の呼び出しで済む。
        if self.cut && t.errors.is_empty() && !self.cancel.load(Ordering::Relaxed) {
            for (f, was_dir) in files.iter().zip(dirs.iter()) {
                if let Err(e) = cian_scp::remove(target, f, *was_dir) {
                    t.errors.push(format!("{f}: {e}"));
                }
            }
        }
    }

    /// サーバ `src` のファイルを、手元の一時ファイルを経由して、サーバ `dst` の `dest` へ送る。
    fn across(
        &self,
        (src, dst): (&cian_scp::Target, &cian_scp::Target),
        files: &[String],
        dest: &str,
        t: &mut RemoteTally,
        report: &mut RemoteReport,
    ) {
        for (i, f) in files.iter().enumerate() {
            if self.cancel.load(Ordering::Relaxed) {
                break;
            }
            let name = f.rsplit('/').next().unwrap_or(f).to_string();
            // 手元の一時ファイルを経由して送る。2つ目の送信が失敗した場合も一時ファイルを消す。残すと、利用者が気づかないうちにディスクの空きが減るためである。
            let tmp = std::env::temp_dir()
                .join(format!("cian-relay-{}-{}-{}", std::process::id(), self.op, i));
            let shown = name.clone();
            let step = {
                let mut on = |b: u64, of: u64| report(i, t.total, &shown, b, of, false);
                let mut ctl =
                    cian_scp::Ctl { cancel: self.cancel, on_progress: &mut on, limit_bps: None };
                cian_scp::download(src, f, &tmp, &mut ctl).and_then(|_| {
                    let at = cian_scp::remote_join(dest, &name);
                    cian_scp::upload(dst, &tmp, &at, None, &mut ctl)
                })
            };
            let _ = std::fs::remove_file(&tmp);
            match step {
                Ok(_) => {
                    t.ok += 1;
                    if self.cut {
                        if let Err(e) = cian_scp::remove(src, f, false) {
                            t.errors.push(format!("{name}: {e}"));
                        }
                    }
                }
                Err(e) => t.errors.push(format!("{name}: {e}")),
            }
        }
    }
}

/// ローカルとリモートをまたぐ転送である。リモートのペインの `cwd` は、接続前のローカルの場所のままである。`other_cwd()` を行き先にすると、ローカルにコピーされる。
/// 端末版の `try_remote_pane_transfer` と同じ4つの場合を、エンジンで扱う。
pub enum Remote {
    /// ローカルのファイルをサーバのディレクトリへ送る。
    Up { target: cian_scp::Target, files: Vec<PathBuf>, dest: String },
    /// リモートのファイルをローカルのディレクトリへ受け取る。
    Down { target: cian_scp::Target, files: Vec<String>, dest: PathBuf },
    /// サーバからサーバへ、手元の PC を経由して送る。SFTP にはサーバ間の転送が無く、サーバ同士が接続できないこともあるためである。
    Across {
        src: cian_scp::Target,
        dst: cian_scp::Target,
        files: Vec<String>,
        dest: String,
    },
}

impl Remote {
    fn count(&self) -> usize {
        match self {
            Remote::Up { files, .. } => files.len(),
            Remote::Down { files, .. } | Remote::Across { files, .. } => files.len(),
        }
    }

    fn kind(&self) -> &'static str {
        match self {
            Remote::Up { .. } => "upload",
            Remote::Down { .. } => "download",
            Remote::Across { .. } => "relay",
        }
    }
}

impl Jobs {
    /// ローカルとリモートをまたぐ転送を始める。ローカルの操作と同じ `started`・`progress`・`done` で通知し、番号も同じ連番を使う。
    /// ローカルの列には入れない。ネットワークの転送とディスクのコピーは、同時に行っても互いに遅くなりにくいためである。
    pub fn start_remote(
        &self,
        plan: Remote,
        cut: bool,
        limit: Option<u64>,
        out: Out,
    ) -> (u64, usize) {
        let op = self.inner.next.fetch_add(1, Ordering::Relaxed) + 1;
        // 始めは、選択した項目の数を進捗の合計にする。フォルダの中のファイルを数え終えたら、実際の数を進捗バーに送る。
        let total = plan.count();
        let kind = plan.kind();
        let cancel = Arc::new(AtomicBool::new(false));
        // 実行中のジョブとして登録し、`:queue` に載せて Ctrl+C で止められるようにする。
        *self.inner.running.lock().unwrap() = Some(Live {
            op,
            kind,
            total,
            dest: None,
            cancel: Arc::clone(&cancel),
        });
        let inner = Arc::clone(&self.inner);
        std::thread::spawn(move || {
            out.event("started", serde_json::json!({ "op": op, "kind": kind, "total": total }));
            let began = std::time::Instant::now();
            // ローカルのコピーと同じく、通知の頻度を絞る。コールバックは少量のデータごとに呼ばれ、毎回通知しても画面の表示が追いつかないためである。
            let mut last = std::time::Instant::now() - std::time::Duration::from_secs(1);
            // `of`（合計）はクロージャに借用させず、引数で渡す。ファイルを数え終えた後に、合計が変わるためである。
            let mut report = |done: usize, all: usize, name: &str, bytes: u64, of: u64, force: bool| {
                if !force && last.elapsed().as_millis() < REPORT_EVERY_MS {
                    return;
                }
                last = std::time::Instant::now();
                out.event(
                    "progress",
                    serde_json::json!({
                        "op": op,
                        "done": done,
                        "total": all,
                        "bytes": bytes,
                        "bytes_total": of,
                        "path": name,
                        "ms": began.elapsed().as_millis() as u64,
                    }),
                );
            };
            let mut t = RemoteTally { ok: 0, errors: Vec::new(), total };
            let run = RemoteRun { cut, cancel: &cancel, limit, op };
            match &plan {
                Remote::Up { target, files, dest } => run.up(target, files, dest, &mut t, &mut report),
                Remote::Down { target, files, dest } => run.down(target, files, dest, &mut t, &mut report),
                Remote::Across { src, dst, files, dest } => run.across((src, dst), files, dest, &mut t, &mut report),
            }
            let RemoteTally { ok, errors, total } = t;
            let stopped = cancel.load(Ordering::Relaxed);
            report(ok, total, "", 0, 0, true);
            // 実行枠を空けてから `done` を送る。理由は、ローカルのジョブの `run` と同じである。
            {
                let mut running = inner.running.lock().unwrap();
                if running.as_ref().map(|j| j.op) == Some(op) {
                    *running = None;
                }
            }
            out.event(
                "done",
                serde_json::json!({
                    "op": op,
                    "ok": ok,
                    "skipped": 0,
                    "errors": errors,
                    "cancelled": stopped,
                    "elevate": serde_json::Value::Null,
                    "ms": began.elapsed().as_millis() as u64,
                }),
            );
        });
        (op, 0)
    }
}

/// チェックサムの一覧で、通常ファイルではない行の「値」の欄に出す言葉を返す。
fn special_label(what: cian_core::attrs::Special) -> &'static str {
    use cian_core::attrs::Special;
    match what {
        Special::Directory => "（ディレクトリ）",
        Special::Missing => "（ありません）",
        Special::Fifo => "（名前付きパイプ）",
        Special::Device => "（デバイス）",
        Special::Socket => "（ソケット）",
        Special::Other => "（通常ファイルではありません）",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wire::Line;
    use std::sync::mpsc::Receiver;

    /// コピーに時間のかかる大きさのファイルを2つ入れた、作業用ディレクトリを作る。
    /// 小さいファイルでは、2つ目の `start` を呼ぶ前に1つ目のコピーが終わり、列で待つ動作を確かめられないためである。
    fn sandbox(name: &str) -> (PathBuf, PathBuf, Vec<PathBuf>) {
        let root = std::env::temp_dir().join(format!("cian-jobs-{}-{}", name, std::process::id()));
        let from = root.join("from");
        let to = root.join("to");
        std::fs::create_dir_all(&from).unwrap();
        std::fs::create_dir_all(&to).unwrap();
        let big = vec![7u8; 48 * 1024 * 1024];
        let mut paths = Vec::new();
        for i in 0..2 {
            let at = from.join(format!("big-{i}.bin"));
            std::fs::write(&at, &big).unwrap();
            paths.push(at);
        }
        (root, to, paths)
    }

    /// `want` 件の `done` の通知が届くまで、届いた順に返す。
    fn wait_done(rx: &Receiver<Line>, want: usize) -> Vec<serde_json::Value> {
        let mut out = Vec::new();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
        while out.len() < want && std::time::Instant::now() < deadline {
            match rx.recv_timeout(std::time::Duration::from_secs(30)) {
                Ok(line) => {
                    let v: serde_json::Value = serde_json::from_str(&line).unwrap();
                    if v["event"] == "done" {
                        out.push(v);
                    }
                }
                Err(_) => break,
            }
        }
        out
    }

    /// 指定の種類の最初の通知を返す。時間の上限までに届かない場合は `None` を返す。
    fn wait_event(rx: &Receiver<Line>, name: &str) -> Option<serde_json::Value> {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
        while std::time::Instant::now() < deadline {
            match rx.recv_timeout(std::time::Duration::from_secs(30)) {
                Ok(line) => {
                    let v: serde_json::Value = serde_json::from_str(&line).unwrap();
                    if v["event"] == name {
                        return Some(v);
                    }
                }
                Err(_) => break,
            }
        }
        None
    }

    #[test]
    fn checksums_arrive_as_an_event_and_say_what_they_summed() {
        // チェックサムをワーカーで計算し、正しい値が通知で届くことを確かめる。要求の処理の中で計算すると、ウィンドウ全体が止まるためである。
        let root = std::env::temp_dir().join(format!("cian-hash-{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        let mut paths = Vec::new();
        for i in 0..2 {
            let at = root.join(format!("f{i}.bin"));
            std::fs::write(&at, format!("contents {i}\n")).unwrap();
            paths.push(at);
        }
        let (out, rx) = Out::piped();
        let jobs = Jobs::default();
        let kind = cian_core::attrs::HashKind::Sha256;

        let (op, queued) = jobs.start_hash(paths.clone(), kind, out);
        assert_eq!(queued, 0, "a checksum never waits in the copy queue");

        let started = wait_event(&rx, "started").expect("it says it has started");
        assert_eq!(started["op"], op);
        assert_eq!(started["kind"], "hash");

        let ev = wait_event(&rx, "hash").expect("the rows arrive");
        assert_eq!(ev["op"], op);
        assert_eq!(ev["kind"], "sha256");
        assert_eq!(ev["cancelled"], false);
        let rows = ev["rows"].as_array().unwrap();
        assert_eq!(rows.len(), 2);
        let cancel = AtomicBool::new(false);
        for (row, path) in rows.iter().zip(paths.iter()) {
            let want = cian_core::attrs::hash_file(path, kind, &cancel).unwrap().unwrap();
            assert_eq!(row["name"], path.file_name().unwrap().to_string_lossy().as_ref());
            assert_eq!(row["sum"], want, "the sum is the file's own");
        }
        // 終わった後に、`:queue` の一覧が空になることを確かめる。
        assert!(jobs.listing().is_empty());
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn a_checksum_is_listed_and_stoppable_without_taking_the_copy_s_seat() {
        // チェックサムが、コピーの実行枠を使わず、`:queue` に載ることを確かめる。載っていない処理は、利用者が止められないためである。
        let (root, to, big) = sandbox("side");
        let (out, rx) = Out::piped();
        let (undo, redo) = (Stack::default(), Stack::default());
        let jobs = Jobs::default();

        let (copy, _) = jobs.start(
            Plan::of(Kind::Copy), big.clone(), Some(to.clone()),
            out.clone(), undo, redo,
        );
        let (hash, _) =
            jobs.start_hash(big.clone(), cian_core::attrs::HashKind::Sha256, out.clone());

        let listing = jobs.listing();
        let ops: Vec<u64> = listing.iter().map(|r| r["op"].as_u64().unwrap()).collect();
        assert!(ops.contains(&copy), "the copy still holds its own place");
        assert!(ops.contains(&hash), "and the checksum has one of its own");
        assert!(jobs.cancel(hash), "a checksum can be called off");

        // 2つの通知を届いた順に受け取る。1つずつ待つと、先に届いたもう一方の通知を読み落とし、ジョブの速さで結果が変わるためである。
        let (mut said_hash, mut said_copy) = (None, false);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
        while (said_hash.is_none() || !said_copy) && std::time::Instant::now() < deadline {
            match rx.recv_timeout(std::time::Duration::from_secs(30)) {
                Ok(line) => {
                    let v: serde_json::Value = serde_json::from_str(&line).unwrap();
                    if v["event"] == "done" && v["op"] == copy {
                        said_copy = true;
                    }
                    if v["event"] == "hash" {
                        said_hash = Some(v);
                    }
                }
                Err(_) => break,
            }
        }
        let hash = said_hash.expect("the checksum reported its end");
        assert_eq!(hash["cancelled"], true);
        // `cancelled` は、取り消しを無視して最後まで計算した場合も true になる。計算した件数も確かめる。
        let summed = hash["rows"].as_array().unwrap().len();
        assert!(summed < big.len(), "取り消した後も、{summed} 件すべてを計算している");
        assert!(said_copy, "and so did the copy it ran beside");
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn a_second_operation_waits_its_turn_and_then_runs() {
        // 実行中に始めた2つ目の操作が列に入り、1つ目の後に実行されることを確かめる。
        let (root, to, paths) = sandbox("queue");
        let (out, rx) = Out::piped();
        let (undo, redo) = (Stack::default(), Stack::default());
        let jobs = Jobs::default();

        let (first, ahead) = jobs.start(
            Plan::of(Kind::Copy), paths.clone(), Some(to.clone()),
            out.clone(), undo.clone(), redo.clone(),
        );
        assert_eq!(ahead, 0, "the first one starts");
        let second_dest = root.join("to2");
        std::fs::create_dir_all(&second_dest).unwrap();
        let (second, ahead) = jobs.start(
            Plan::of(Kind::Copy), paths.clone(), Some(second_dest.clone()),
            out.clone(), undo, redo,
        );
        assert_eq!(ahead, 1, "the second one waits rather than being refused");

        // 待つ間も、`:queue` が実行中の1件と待ちの1件を返すことを確かめる。
        let listing = jobs.listing();
        assert_eq!(listing.len(), 2);
        assert_eq!(listing[0]["state"], "running");
        assert_eq!(listing[1]["state"], "waiting");
        assert_eq!(listing[1]["op"], second);

        let dones = wait_done(&rx, 2);
        assert_eq!(dones.len(), 2, "both finished");
        assert_eq!(dones[0]["op"], first);
        assert_eq!(dones[1]["op"], second);
        for d in &dones {
            assert_eq!(d["ok"], 2);
            assert_eq!(d["cancelled"], false);
        }
        // 列が空になり、実行枠を持つジョブが残らないことを確かめる。
        assert!(jobs.listing().is_empty());
        assert!(second_dest.join("big-0.bin").exists(), "the queued copy really ran");
        std::fs::remove_dir_all(&root).ok();
    }

    #[test]
    fn cancelling_a_waiting_job_takes_it_out_of_the_line() {
        // 始まる前に取り消したジョブも `done` を送ることを確かめる。送らないと、前端が実行されないジョブを待ち続けるためである。
        let (root, to, paths) = sandbox("cancel");
        let (out, rx) = Out::piped();
        let (undo, redo) = (Stack::default(), Stack::default());
        let jobs = Jobs::default();

        jobs.start(
            Plan::of(Kind::Copy), paths.clone(), Some(to.clone()),
            out.clone(), undo.clone(), redo.clone(),
        );
        let never = root.join("never");
        std::fs::create_dir_all(&never).unwrap();
        let (second, _) = jobs.start(
            Plan::of(Kind::Copy), paths.clone(), Some(never.clone()),
            out.clone(), undo, redo,
        );
        assert!(jobs.cancel(second), "a waiting job can be called off");

        let dones = wait_done(&rx, 2);
        let called_off = dones.iter().find(|d| d["op"] == second).expect("it said done");
        assert_eq!(called_off["cancelled"], true);
        assert!(!never.join("big-0.bin").exists(), "and never ran");
        std::fs::remove_dir_all(&root).ok();
    }
}
