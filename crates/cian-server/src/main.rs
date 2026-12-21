//! The engine, spoken over a pipe.
//!
//! cian's file manager lives in [`cian_core`] and knows nothing about how it is
//! drawn — the terminal front end proves that, and this is the second caller.
//! One JSON object per line in, one per line out, over stdin and stdout.
//!
//! **A line each way, not a stream.** The protocol has to be readable in a log
//! and typeable by hand when something is wrong at a customer's desk, and both
//! of those rule out anything framed by byte counts.
//!
//! ```text
//! → {"id":1,"method":"list","params":{"pane":"left","path":"/tmp"}}
//! ← {"id":1,"ok":{"cwd":"/tmp","entries":[…]}}
//! ← {"id":1,"error":"no such directory: /nope"}
//! ```
//!
//! Every reply carries the `id` it answers, so the caller may have several in
//! flight. A long operation also speaks unasked, on lines carrying `event`
//! instead of `id` — see [`wire`].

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

/// One call from the front end.
#[derive(Deserialize)]
struct Request {
    id: u64,
    method: String,
    #[serde(default)]
    params: serde_json::Value,
}

/// What a pane looks like to whoever is drawing it.
///
/// Deliberately not `cian_core::Pane` itself: that carries the undo stacks, the
/// history and the marks as a set, and a front end needs none of it to paint a
/// listing. Sending the whole thing would make every field of the engine part
/// of the protocol.
#[derive(Serialize)]
struct PaneView {
    cwd: String,
    entries: Vec<Row>,
    cursor: usize,
    /// How many rows are marked. The front end could count them, but this is
    /// the number it puts on the status line and counting is the engine's job.
    marked: usize,
    /// Whether dotfiles are showing. The switches menu puts the current value
    /// beside the name, so it has to come from the engine rather than from
    /// whatever the front end last remembered asking for.
    hidden_shown: bool,
    /// This side's tabs — one crumb each — and which is showing.
    tabs: Vec<String>,
    tab: usize,
    /// The filter narrowing this listing, when one is. Esc has to know
    /// whether there is anything to clear, and guessing from the row count
    /// cannot tell "filtered to 3" from "a folder with 3 things in it".
    filter: String,
    /// The standing mask, when one is set. Unlike `filter` it survives a
    /// directory change, so the window has to draw it wherever you land —
    /// a folder that looks empty three levels down, with nothing to say why,
    /// is the failure this field exists to prevent.
    mask: String,
    /// The archive this pane is looking inside, if it is. The window needs it
    /// for the same reason it needs `remote`: the rows name nothing on this
    /// disk, so opening one has to go a different way.
    archive: Option<String>,
    /// `user@host` when this pane is showing a server. The window needs it to
    /// know that Enter, `..` and `c` all mean something over the network.
    remote: Option<String>,
    /// …and *where* on it. The window used to name `cwd` when it asked
    /// "copy 3 → here?", which on a remote pane is the local directory it
    /// walked in from — so the question described a copy that was not the one
    /// about to happen.
    remote_path: Option<String>,
    /// The label of the flat listing showing here, if one is — a branch view
    /// or a panelized search. The window needs it to know that Esc means
    /// "back to the directory" rather than "nothing to cancel".
    flat: Option<String>,
    /// How this pane is ordered. Sorting is per pane in the core; a window
    /// that remembers one global "current sort" describes the wrong pane the
    /// moment the other one is sorted — its picker cursor and the ▲▼ in the
    /// column header both lied after a Tab.
    sort_key: &'static str,
    sort_reverse: bool,
}

/// One line of a listing.
#[derive(Serialize)]
struct Row {
    name: String,
    path: String,
    is_dir: bool,
    len: u64,
    /// Seconds since the epoch, or `null` where the filesystem has no opinion.
    modified: Option<u64>,
    /// Listed but not downloaded — reading it would pull it over the network.
    cloud: bool,
    /// The synthetic `..` row: navigable, never a target.
    parent: bool,
    marked: bool,
}

impl PaneView {
    /// The active tab of a side, with the side's tab strip attached.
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
            // Filled in by `of_side`; a bare pane does not know its siblings.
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

/// The two panes and whatever is running over them.
/// One tab of the shell panel: its layout, and which pane has the keyboard.
struct ShellTab {
    root: shell::Node,
    focus: u64,
    /// Shift+F12 — this tab is showing only its focused pane, full size.
    /// The others keep running; they are hidden, not paused.
    zoom: bool,
    /// Type into every pane of this tab at once.
    ///
    /// The reason splits exist for a lot of people: four servers side by side
    /// and the same command on all four. Per tab rather than global, because
    /// the tab you built for that is not the tab you keep a shell in.
    sync: bool,
    /// Which panes hear the synced input. Empty means "all of them", which is
    /// what a fresh sync starts as — the subset is for the case where one of
    /// the four is the box you must not type into. cian-tui's
    /// `Shells::sync_members`, with the same rule: turning sync off clears it,
    /// so the next sync starts as all again.
    sync_members: std::collections::BTreeSet<u64>,
    /// What this tab is *for*, when it has been said. Empty means the tab
    /// shows its number instead.
    ///
    /// Four tabs called `shell 1`..`shell 4` are four tabs you have to open
    /// to tell apart, and the whole reason for a second one is that the first
    /// is busy with something in particular. `Aserver` answers that at a
    /// glance; `shell 2` never can.
    name: String,
}

/// One side of the window, and the tabs it holds.
///
/// The active tab *is* the pane as far as everything else is concerned —
/// `pane_mut` hands back a `&mut Pane` exactly as it always did, so the forty
/// call sites that operate on "this pane" did not have to learn what a tab is.
/// Only the handful that switch or close one know there is a list.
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
    /// A counter for transfer progress, kept apart from the job queue's.
    /// SFTP does not go through that queue — see the note in `transfer`.
    transfer_op: u64,
    undo: Stack,
    find: Find,
    /// Held for a later paste. Independent of the system clipboard, and of
    /// which pane is focused — that is the point of it.
    clip: Option<cian_core::clip::Clipboard>,
    /// The input source the person was typing with before cian switched it
    /// off for normal mode. Held so `restore` puts back *their* choice, not a
    /// guess.
    ime_saved: Option<String>,
    /// Ceiling on transfer speed, bytes a second. A copy to a server is a
    /// copy over somebody else's network, and a file manager that takes all
    /// of it is one you cannot run during the day.
    limit_bps: Option<u64>,
    /// A file on the server, opened by downloading it: the connection, the
    /// remote path, and where the copy is. Same shape and same reason as the
    /// archive member below.
    remote_member: Option<(cian_scp::Target, String, std::path::PathBuf)>,
    /// 比べるために落とした複製を覚える。キーは `一時ファイル → (どのサーバ, 向こうのパス)`。
    ///
    /// 保存はここを見て上げ直し、閉じたときにここを見て消す。**表にしてあるのは
    /// 左右の2つが同時に在りうるから**で、単体で開いたときの `remote_member` とは
    /// 別に持つ（片方だけ閉じることがある）。
    fetched: std::collections::HashMap<std::path::PathBuf, (cian_scp::Target, String)>,
    /// A member of an archive, opened by extracting it: which archive, which
    /// member, and where the copy is. Kept so a save knows where to put it
    /// back — a temporary file with no idea where it came from is a file that
    /// can only be lost.
    member: Option<(std::path::PathBuf, String, std::path::PathBuf)>,
    /// The right-hand file of a side-by-side comparison, when one is up.
    /// `open` holds the left; both are kept so a save on either goes back
    /// through the encoding that side arrived with.
    /// 時間のかかった要求を、新しい順に。
    ///
    /// **ウィンドウが固まったという報告は、何が返らなかったのかが分からないまま届く。**
    /// エンジンは要求を1本ずつ処理するので、固まっている間に走っている1件が
    /// そのまま診断結果である。診断ログを事前に入れていなくても `:log` で読めるよう、
    /// しきい値を超えたものだけをここに持つ。
    slow: Vec<(String, u128)>,
    pair: Option<(std::path::PathBuf, cian_core::grepedit::TextFile)>,
    /// The file open in the viewer, as `view_file` read it — kept whether it
    /// is text or a binary, because re-decoding needs the raw bytes and a
    /// second read would be a second answer to "what is in this file".
    shown: Option<(std::path::PathBuf, cian_core::viewer::View)>,
    /// A binary open in the hex editor, as it was read plus whatever has been
    /// overwritten. Separate from `open` because the two save differently:
    /// text goes back through its encoding, bytes go back as bytes.
    hex: Option<(std::path::PathBuf, cian_core::viewer::View)>,
    /// The file the viewer has open, as it was read.
    ///
    /// A save writes back through this rather than through anything the front
    /// end says, so it cannot land on another path and cannot lose the
    /// encoding, BOM or line ending the file arrived with. Getting those wrong
    /// turns a one-line edit into a diff on every line — and on a Shift_JIS
    /// log, into a file the tool that wrote it can no longer read.
    /// …and what the file looked like when it was read, so a save can tell
    /// whether it is still writing over the thing it opened. Kept in the same
    /// place as the path and the text rather than beside them: three facts
    /// about one file, and a stamp that can fall out of step with the path it
    /// belongs to is worse than no stamp.
    open: Option<(
        std::path::PathBuf,
        cian_core::grepedit::TextFile,
        Option<cian_core::stamp::Stamp>,
    )>,
    /// `:mirror` — the other pane makes the same move this one makes.
    mirror: bool,
    /// Re-read and checksum every file after an SFTP transfer.
    ///
    /// Off by default, as in cian-tui: it doubles the traffic, and the answer
    /// it gives is only worth that on a link you do not trust.
    verify_transfers: bool,
    /// What `u` has taken back, waiting for Ctrl+R.
    ///
    /// Cleared by anything else that pushes onto the undo stack: once you have
    /// done something new, the branch you undid is gone. A redo stack that
    /// survives that puts files back on top of work done since.
    redo: Stack,
    /// The shell panel's tabs, and which one is showing.
    ///
    /// Started on demand rather than at launch: most sessions never open the
    /// panel, and a shell process per window that nobody asked for is a
    /// process nobody accounts for. More than one because a long build in tab
    /// one is the reason you want tab two.
    /// Every shell alive, whichever tab or split it belongs to.
    shells: Vec<shell::Shell>,
    /// One tree per tab: how that tab's shells are arranged, and which of them
    /// has the keyboard.
    tabs: Vec<ShellTab>,
    shell_at: usize,
    shell_next: u64,
    /// Where a remote pane is connected, and how.
    ///
    /// Held rather than asked for each time: SFTP wants a password, and a file
    /// manager that asks again for every directory you walk into is one nobody
    /// uses twice. Kept only in memory — never written anywhere.
    remotes: std::collections::HashMap<String, cian_scp::Target>,
    /// Connections a worker has finished making, waiting to be adopted by
    /// `connectdone`.
    ///
    /// **A credential lives in here.** One the window never comes back for —
    /// the person pressed Esc, or closed the pane — would otherwise sit in
    /// memory until cian exits, so anything older than `KEEP_CONNECT` is
    /// dropped whenever another one lands.
    connects: Arc<Mutex<std::collections::HashMap<u64, Made>>>,
}

impl Session {
    /// この時間を超えた要求だけを記録に残す。単位はミリ秒である。
    ///
    /// 5秒は待てる上限であり、検査が失敗と見なす値である。ここは
    /// その手前に置く。5秒だけを記録すると、4秒の要求が毎回あっても
    /// 記録に出ず、**遅くなっていく過程が見えない。**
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
            // A high start, so a transfer's op can never collide with a job
            // queue id — the window keys its progress bar on the number.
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
            // init.lua has the say; the toggle moves it for this session.
            // cian-tui reads the same two options (lib.rs:4971 for the cloud
            // one, which is process-wide in cian-core).
            verify_transfers: {
                let cfg = cian_lua::load();
                cian_core::cloud::set_include(cfg.options.read_cloud_files.unwrap_or(false));
                cfg.options.verify_transfers.unwrap_or(false)
            },
            // `cian.set_option("transfer_limit", "2M")`. cian-tui reads it at
            // startup (lib.rs:3095) and the window ignored it entirely, so a
            // config written to be kind to somebody's network was kind in
            // only one of the two builds.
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

    /// The paths an operation acts on: the marked rows, or the one under the
    /// cursor when nothing is marked. Never the `..` row — it is navigable but
    /// is not a thing to copy.
    /// Where the front end says its cursor is.
    ///
    /// **The front end owns the cursor.** It moves on every `j` without asking,
    /// because a round trip per keystroke to redraw one highlighted row would
    /// be absurd — but that left the engine's own idea of it only being
    /// updated by `enter` and `mark`. Three presses of `j` and then `r`
    /// renamed whatever had been under the cursor three rows ago.
    ///
    /// So every request that names a pane states the cursor too, and it is
    /// taken here, once, rather than in each of the handlers that consult it.
    fn take_cursor(&mut self, req: &Request) {
        // Both panes, every time. `compare` needs the row under each cursor —
        // `=` is one key and the answer is what the two of them are pointing
        // at — and a request that could only state one of them made that
        // impossible to ask for.
        for which in ["left", "right"] {
            let Some(at) = req.params["cursors"][which].as_u64() else { continue };
            if let Ok(pane) = self.pane_mut(which) {
                // Clamped rather than trusted: the listing can have changed
                // under the front end between its last draw and this request.
                pane.cursor = (at as usize).min(pane.entries.len().saturating_sub(1));
            }
        }
    }

    /// The row under the cursor, which is never `..`.
    ///
    /// Four handlers had written this out, and the parent guard is the whole
    /// point of it: without it `r` renames the directory you are standing in
    /// and `view` tries to read it. One place, so the guard cannot be the one
    /// thing a fifth handler forgets.
    /// Both panes are on this machine — for the operations that read the two
    /// files themselves.
    ///
    /// **比べる二つは、どちらも手元のものとして読んでいる。** サーバに繋いだ
    /// ペインのパスはサーバの中のパスで、手元には無い。読もうとして
 /// `stat /opt/…` が赤く出るだけだった。
    /// 落としてから比べる方法はまだ無いので、**何をすればいいかを言って断る**。
    /// 比べる側のファイルを、手元のパスにして返す。
    ///
    /// サーバのペインなら**一時ファイルへ落として**そのパスを返し、どこから来たかを
    /// `fetched` に覚える（保存は上げ直し、閉じたら消す）。`ok` が立っていない
    /// うちは、大きいものを通知なしに落とさない。先に訊くために `needs_ok` を返す。
    fn here_or_fetched(&mut self, which: &str, ok: bool, ceiling: Option<u64>)
        -> anyhow::Result<Result<std::path::PathBuf, u64>> {
        let (path, name, is_dir) = self.selected(which)?;
        let Some(target) = self.remotes.get(which).cloned() else {
            return Ok(Ok(path));
        };
        if is_dir {
            anyhow::bail!("サーバのディレクトリは比べられません。先に手元へ落としてください");
        }
        let len = {
            let pane = self.pane_mut(which)?;
            pane.entries.get(pane.cursor).map(|e| e.len).unwrap_or(0)
        };
        // **開けない大きさなら、落とす前に断る。** 並べて直す画面は 8MB で
        // 断る（grep と同じ上限にし、開けるものは直せるように揃えてある）ので、
        // 落としてから断るのは待たせるだけだ。
        if let Some(c) = ceiling {
            if len > c {
                anyhow::bail!("{}MB を超えるので並べられません", c / (1024 * 1024));
            }
        }
        if !ok && len > cian_scp::ASK_ABOVE_BYTES {
            return Ok(Err(len));
        }
        let remote_path = path.display().to_string();
        // もう落としてあるなら、それを使う（`=` は compare の直後に twofiles を
        // 呼ぶ。二度落とす理由が無い）。落とし直さないので、大きさの確認も
        // もう一度は訊かない。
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

 /// 落とした複製を片付ける。**閉じたら消す**。保存せずに
    /// 閉じたなら複製ごと捨てる。大きさに関係なく残さない。
    fn drop_fetched(&mut self) {
        for at in self.fetched.keys() {
            let _ = std::fs::remove_file(at);
        }
        self.fetched.clear();
        // 空になった置き場も畳む。**残るのは中身ではなく空のディレクトリ**だが、サーバから
        // 落としたものの入れ物が溜まり続けるのは気持ちのいい話ではない。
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
                anyhow::bail!("サーバのファイルは{verb}。先に手元へ落としてください");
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

    /// Climb one level inside an archive; past the root, leave it and land on
    /// the archive file, which is where you were when you went in.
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
        // Land on the directory just left, as real navigation does.
        if let Some(child) = child {
            if let Some(i) = pane.entries.iter().position(|e| e.name == child) {
                pane.cursor = i;
            }
        }
        self.view(which)
    }

    /// This pane's directory without borrowing the pane mutably — `list`
    /// needs it while it is still deciding what to do.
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

    /// Where a transfer goes: the directory the other pane is showing. Two
    /// panes side by side, and you copy between them — that is the whole idea,
    /// and it is why the destination never has to be typed.
    /// A new step onto the undo stack — and the redo stack emptied, because
    /// once something new has happened the branch that was undone is gone.
    /// Every "something happened" site goes through here; only the undo/redo
    /// handler itself pushes raw, since its pushes are the walk, not a step.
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

    /// This side, as the window wants it: the active tab's listing *and* the
    /// tab strip.
    ///
    /// Every reply that hands back a pane goes through here. Returning a bare
    /// pane worked until there were tabs, and then every operation would have
    /// quietly dropped the strip — a tab bar that vanishes when you rename a
    /// file is worse than no tab bar.
    fn view(&mut self, which: &str) -> anyhow::Result<serde_json::Value> {
        Ok(serde_json::to_value(PaneView::of_side(self.side_mut(which)?))?)
    }

    /// The pane with the keyboard, in the tab that is showing.
    /// コマンドを**プロンプトを空にしてから**打ち込む。
    ///
    /// 書き込みはいまの行の後ろに足すので、打ちかけの字が残っていればその後ろに
    /// 繋がる。`clear` と打ったまま「右クリック ▸ SSH接続」を選ぶと
    /// `clearssh user@host` が走る。**コマンドを打ち込む経路は全部ここを通す。** 貼り付けと生の
    /// バイト（`shellinput`）は通さない。あれは行を置き換える話ではない。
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

    /// The panel as the window needs it: every pane of the showing tab, where
    /// it sits, and its screen.
    ///
    /// Places are worked out here because the tree is here. The window puts
    /// boxes where it is told; it does not need to know what a split is.
    fn shell_reply(&self) -> serde_json::Value {
        let Some(tab) = self.tabs.get(self.shell_at) else {
            return serde_json::json!({ "gone": true });
        };
        let mut places = Vec::new();
        if tab.zoom {
            // Zoomed: the focused pane is the whole panel and the rest are
            // off screen. Sizing follows automatically, because sizes come
            // from these boxes.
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
        // The dividers, so the window can put a handle on each one. Empty
        // while a tab is zoomed: there is one pane on screen and nothing to
        // divide.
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

    /// Start a shell and hand back its id.
    fn new_shell(&mut self, cwd: &std::path::Path, rows: u16, cols: u16) -> anyhow::Result<u64> {
        let id = self.shell_next;
        self.shell_next += 1;
        // `cian.set_option("shell", …)`, which the terminal build has honoured
        // since it had a shell panel and this one never did. Read per panel
        // rather than cached: `init.lua` is reloadable, and a shell opened
        // after a reload should be the shell that was just asked for.
        let program = cian_lua::load().options.shell.unwrap_or_else(cian_pty::default_shell);
        let sh = shell::Shell::start(id, cwd, rows, cols, &program, self.out.clone())?;
        self.shells.push(sh);
        Ok(id)
    }

    /// Forget every shell no tab still points at.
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

    /// Answer one call. The error is a string because it is going to a person,
    /// through a dialog, not to code that will match on it.
    fn handle(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        // `:mirror` — measured around every call rather than inside each of
        // the ops that can move a pane (enter, up, goto, a bookmark, the
        // history…). One door, the same reasoning as cian-tui's `handle_key`.
        let was = self.mirror_anchor(req);
        let out = self.handle_inner(req);
        let moved = self.mirror_follow(was);
        // The window drew one pane from this answer; when the other one moved
        // too it has to hear about it in the same breath, or the mirror is
        // invisible until something else happens to refresh.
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

    /// Where the pane this call names is standing, when the mirror is on.
    fn mirror_anchor(&mut self, req: &Request) -> Option<(String, std::path::PathBuf)> {
        if !self.mirror {
            return None;
        }
        let which = req.params["pane"].as_str()?.to_string();
        let pane = self.pane_mut(&which).ok()?;
        (!pane.is_synthetic_view()).then(|| (which, pane.cwd.clone()))
    }

    /// Make the other pane take the same step, and hand back its new view.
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
            // Said, not skipped: the window puts `mirror_said` on the status
            // line. A mirror that quietly stops looks like one that broke.
            cian_core::ops::MirrorStep::Missing(target) => Some(serde_json::json!({
                "said": format!("mirror: no {}", target.display()),
            })),
            cian_core::ops::MirrorStep::NotAStep => Some(serde_json::json!({
                "said": "mirror: that was a jump, not a step",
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

/// 「大きいけれど落とすか」をウィンドウ版に訊かせる返事を組む。
///
/// エンジンは訊けない（画面を持たない）ので、**訊くべきだという事実**を返して
/// ウィンドウ版に決めさせる。承知したら `ok: true` を付けて同じ操作を呼び直す。
fn big(name: &str, len: u64) -> serde_json::Value {
    serde_json::json!({
        "needs_ok": true,
        "name": name,
        "mb": (len as f64 / 1024.0 / 1024.0 * 10.0).round() / 10.0,
    })
}

/// 落ちた回の置き土産を掃く。
///
/// **サーバから落とした複製は、一時領域に残ると中身の話になる。** ふつうは
/// 閉じたときに消すが、エンジンが殺されたときは誰も消さない。置き場は
/// エンジンごと（`cian-compare-<pid>`）なので、**自分のものでなく、1時間以上
/// 触られていないもの**だけを畳む。動いている別のエンジンの作業を取り上げない
/// ための2条件だ。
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
    // 開く場所である。**引数が無いときは init.lua の `home`。** 端末版の
    // `default_home` と同じ順で、書いてあるものが先。ウィンドウ版は場所を渡さずに
    // 起こすことがあり（`main.js` がフォルダを与えられなかったとき）、
    // そこで `home` が通知なしに落ちていた。無ければホーム、それも無ければ
    // いま居るところである。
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
        // A line that is not a request at all still gets an answer, because a
        // front end waiting on an id it will never be sent is the worst way
        // for this to go wrong.
        match serde_json::from_str::<Request>(&line) {
            Ok(req) => {
                // **固まりは、返らない1件として現れる。** 所要時間をここで
                // 測るのは、要求を処理する経路がここ1本しかないためである。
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

/// A path, safe to hand to a shell.
///
/// Single quotes with the single quote itself escaped the only way `sh`
/// accepts — close, escape, reopen. A space in a path is the common case and
/// an apostrophe in a filename is not rare enough to leave broken.
fn quote(s: &str) -> String {
    if cfg!(windows) {
        format!("\"{}\"", s.replace('"', "\\\""))
    } else {
        format!("'{}'", s.replace('\'', "'\\''"))
    }
}

/// What a browser will call this.
///
/// Only the ones a window can actually draw. Anything else is not offered as
/// an image at all, rather than handed over to be shown as a broken one.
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

/// Base64, written out rather than pulled in.
///
/// One dependency avoided is one fewer crate in the offline bundle, and this
/// is a dozen lines that have not changed since 1987.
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

/// Remote entries as pane rows.
///
/// The row's `path` holds the *remote* absolute path, which is what every
/// remote operation needs and what nothing on this disk should ever be asked
/// to open. The `..` row is synthetic; navigation intercepts it. As on a
/// local pane, the root has no way up — `/` is its own parent, and a `..`
/// there is a row that does nothing.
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

/// The last `cap` bytes of a file, decoded loosely.
///
/// A log's meaning is at its end: the head of a hundred-megabyte log is the
/// day it was created, and the question is always about today.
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

/// Set a file's modification time to now.
///
/// `:touch` on a file that already exists means "say this changed", which is
/// what half the uses of touch are for — a build that keys off mtime, a script
/// waiting on a marker.
fn filetime_now(path: &std::path::Path) -> std::io::Result<()> {
    let f = std::fs::OpenOptions::new().append(true).open(path)?;
    f.set_modified(std::time::SystemTime::now())
}

/// A shell-style glob as a regex, anchored.
///
/// `*.rs` is what a person types and `.*\.rs` is what they mean; treating the
/// input as a regex would make `.` match anything and quietly mark the wrong
/// files. Only `*` and `?` are special, which is the whole of what a filename
/// pattern has ever meant.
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

/// `~` at the start means home. Nothing else is expanded: a path typed into a
/// file manager is a path, not a shell line.
fn shellexpand(path: &str) -> String {
    // A SharePoint address is a path once Windows has been told how to read
    // it — `\\host@SSL\DavWWWRoot\…`, over WebDAV. Converted here because
    // this is the one door every typed path comes through, so `z`, the config
    // and anything later that takes a folder all understand one without each
    // having to learn how.
    let path = &cian_core::sharepoint::to_unc(path);
    let Some(rest) = path.strip_prefix('~') else { return path.to_string() };
    match std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }) {
        Some(home) => format!("{}{rest}", home.to_string_lossy()),
        None => path.to_string(),
    }
}

/// The `lines` argument, when a request carries one.
///
/// Four handlers had written this out — the text operations, the two saves and
/// the substitute — and all four mean the same thing: the window's current
/// idea of the file's contents, which may be ahead of what the engine last
/// read. Written four times it is four chances for one of them to start
/// treating a missing `lines` differently from the rest.
fn lines_of(req: &Request) -> Option<Vec<String>> {
    req.params["lines"]
        .as_array()
        .map(|a| a.iter().map(|v| v.as_str().unwrap_or("").to_string()).collect())
}

/// A trimmed string argument, or empty when it was not given.
///
/// The trim is the point: a name typed into a prompt picks up whatever the
/// person's finger left on the end of it, and `"report.txt "` is a filename
/// nobody meant and every filesystem accepts.
fn arg(req: &Request, key: &str) -> String {
    req.params[key].as_str().unwrap_or("").trim().to_string()
}

/// Run an archive operation with a progress handle that reports to nobody.
///
/// The four archive calls all want a `Ctl`, and none of them has anywhere to
/// report: they answer in the time it takes to answer, so there is no bar to
/// feed. Passed in rather than returned, because a `Ctl` borrows the flag and
/// the closure it was built from and cannot outlive either.
fn quietly<T>(f: impl FnOnce(&mut cian_core::progress::Ctl) -> T) -> T {
    let stop = std::sync::atomic::AtomicBool::new(false);
    let mut noop = |_: &cian_core::progress::Progress| {};
    let mut ctl = cian_core::progress::Ctl { cancel: &stop, on_progress: &mut noop };
    f(&mut ctl)
}

/// Whether an edited member can go back into this archive.
///
/// `zip_modify` rebuilds zips; handed a tar it would write a zip under a
/// tar's name. The terminal build draws the same line ("F3 inside a *zip* …
/// it goes back into the zip"), so the answer is by container, up front.
/// Can this archive be written back to at all?
///
/// Every readable kind, now that a tarball can be rewritten — the name stays
/// `zip_writable` at the call sites' request rather than being renamed
/// everywhere at once. What it excludes is what `cian_core::archive::kind`
/// does not recognise.
/// The ground the window should open on, and which way round it is.
///
/// **Two axes, and I conflated them.** `gui_look` is the window's own look —
/// 白磁 / 陰翳 / 端末譲り, three of them — while `theme` is one of the
/// eighteen palettes in `cian_core::theme`. `by_name("hakuji")` is `None`
/// because hakuji is not a palette, and asking for it with `expect` **killed
/// the engine on a `settings` call**: the window then never opened at all.
/// A question about a colour must not be able to end the process.
///
/// The precedence is the renderer's own (`setPalette` resets `gui_look` to
/// 白磁, so a surviving non-白磁 look is by definition the later choice).
fn ground_of() -> serde_json::Value {
    const HAKUJI: (u32, bool) = (0x00f7_f8f8, true);
    let look = cian_lua::state_get("gui_look");
    let (bg, light) = match look.as_deref() {
        Some("inei") => (0x0014_110f, false),
        Some("terminal") => (0x000c_0c0c, false),
        // 白磁 — and then a palette, if one was chosen after it.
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

/// Change an archive, whichever kind it is.
///
/// **`tar` used to be the answer "no".** Every path into archive editing said
/// 「書き換えられるのは zip だけです（tar はまだ）」, which is a refusal that
/// gets written once and read for months. One function so the four call sites
/// do not each have to learn the difference.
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

/// The `paths` argument. Four handlers take one — panelize, drop, the
/// desktop-drop upload and its clipboard twin — and all four mean the same
/// list of local files chosen in the window.
fn paths_of(req: &Request) -> Vec<std::path::PathBuf> {
    req.params["paths"]
        .as_array()
        .map(|a| a.iter().filter_map(|v| v.as_str()).map(std::path::PathBuf::from).collect())
        .unwrap_or_default()
}





/// Why this path is not going to be read, in the reader's own language.
///
/// **「ありません」は誤りであった。** 名前付きパイプも `/dev/zero` も実在する。
/// 読むと返らないだけで、消えているわけではない（所見 S5・S6）。
///
/// One function because there are now four doors onto the same room — the
/// viewer, the bytes a window draws with, the first lines of a file, and the
/// checksums — and a sentence kept in four places is a sentence that will be
/// right in three of them.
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

/// How long a finished-but-unadopted connection is kept.
///
/// Long enough for a window that is busy drawing, short enough that a
/// password does not sit in memory for the afternoon.
const KEEP_CONNECT: std::time::Duration = std::time::Duration::from_secs(300);

/// Where the password for a connection comes from.
///
/// Spelled out as a type because one of the two cases must not run on the
/// thread that answers requests: `password_cmd` is someone else's program,
/// and the engine has no idea what it does before it does it.
enum Secret {
    /// Already known — stored in `init.lua`, or typed into the window.
    Given(String),
    /// To be asked for by running this, on a worker, with a deadline.
    FromCommand(String),
}

/// A connection a worker finished making, waiting for `connectdone`.
struct Made {
    target: cian_scp::Target,
    label: String,
    resolved: String,
    entries: Vec<cian_scp::RemoteEntry>,
    at: std::time::Instant,
}

/// Make a connection off the request thread and say so when it is made.
///
/// The three ways it can end are the three the window already knows how to
/// answer: it worked, the key was refused and a password would help, or it
/// failed and here is why.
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
        // **誰に繋げなかったのかを言う。** 下から上がってくる理由は
        // `connect 127.0.0.1:1: Connection refused` のような英語の一行で、
        // それだけが状態行に出ても、何をしようとして駄目だったのかが
        // 読めない。主語をこちらで付ける。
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
            // Through `cian_lua`, which is where the deadline lives — the
            // terminal build resolves the same secret by the same route, and
            // a deadline in only one of them is a deadline in neither.
            Secret::FromCommand(cmd) => match cian_lua::run_password_cmd(&cmd) {
                Ok(p) => p,
                // Named, because the fix is in `init.lua` and the person has
                // to know which line to look at.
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
                // The one failure worth answering with a question instead of
                // a message: the key is configured but this server has never
                // been given it. Say so, name the key, and let the window
                // come back with a password.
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

/// One AI request, off the main loop, answered by an event.
///
/// Every AI command is this shape — chat on a worker, wrap the answer,
/// emit "ai" — and it was written out six times before the audit counted
/// them. `wrap` turns the raw answer into the event's payload and may
/// refuse it.
fn ai_in_background(
    out: Out,
    cfg: cian_ai::AiConfig,
    system: String,
    user: String,
    wrap: impl FnOnce(String) -> Result<serde_json::Value, String> + Send + 'static,
) {
    ai_in_background_with(out, cfg, system, Vec::new(), user, Vec::new(), wrap)
}

/// The same, carrying the conversation so far.
///
/// Only a chat has one. The other four callers parse what comes back — a
/// commit message, a rename plan — and an earlier turn in the request is an
/// earlier turn's shape in the answer.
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

/// The AI config, or the one sentence that says how to get one.
fn ai_config() -> anyhow::Result<cian_ai::AiConfig> {
    cian_ai::AiConfig::from_lua(&cian_lua::load())
        .ok_or_else(|| anyhow::anyhow!("AI が設定されていません（init.lua の cian.ai{{…}}）"))
}

/// Read a transferred file back and compare it with what was sent.
///
/// cian-tui's own (`ssh.rs`), copied rather than re-invented: the local file
/// is hashed here and the remote one is streamed through the same hasher, so
/// nothing has to be downloaded twice to answer the question. An upload that
/// arrived short is a success as far as SFTP is concerned, and this is the
/// only thing that notices.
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
        Err(e) => return Err(format!("ベリファイ: 手元のファイルが読めません: {e}")),
    };
    let mut hasher = Hasher::new(kind);
    if let Err(e) = cian_scp::remote_read(target, remote_path, cancel, &mut |b| hasher.update(b)) {
        return Err(format!("ベリファイできません: {e}"));
    }
    let remote = hasher.finish();
    if remote == local {
        Ok(())
    } else {
        let short = |s: &str| s.chars().take(12).collect::<String>();
        Err(format!("中身が違います。手元 {}… ≠ 向こう {}…", short(&local), short(&remote)))
    }
}

/// The two stacks moved together. Free-standing so the worker in `jobs.rs`
/// and the tests reach the same rule the session uses.
fn did_step(undo: &crate::undo::Stack, redo: &crate::undo::Stack, step: Undo) {
    undo.push(step);
    redo.clear();
}

/// Ctrl+A: everything marked, always, as the terminal build has it
/// (actions.rs `mark_all`). It used to clear when anything was marked, so
/// Ctrl+A on a partial selection *unselected* — the opposite of what was
/// asked. Esc is the clearing gesture; `..` is skipped by `set_mark_at`.
fn mark_all(pane: &mut Pane) {
    for i in 0..pane.entries.len() {
        pane.set_mark_at(i);
    }
}

/// One `cian.ssh` login, as the window sees it.
///
/// `stored` is not "a password is stored" but **"there is something here to
/// log in with"**, because that is the only question the window asks it: it
/// decides whether to put a password box in front of you. A key counts — the
/// engine offers the key first — and while it did not, a key-only login was
/// asked for a password it then did not use.
fn ssh_user_row(at: usize, u: &cian_lua::SshUser) -> serde_json::Value {
    serde_json::json!({
        "at": at,
        "name": u.name,
        "stored": u.has_secret(),
        // Which credential it is. For the label only — the picker used to
        // print 鍵あり ("has a key") for a stored *password*.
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
        // And the secret itself never rides along.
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
        // One thing marked by hand — the state the toggle used to punish.
        let at = pane.entries.iter().position(|e| !e.is_parent).unwrap();
        pane.set_mark_at(at);
        mark_all(&mut pane);
        assert_eq!(pane.mark_count(), 3, "all three, not zero");
        // And `..` never rides along into an operation.
        assert!(pane.entries.iter().filter(|e| e.is_parent)
            .all(|e| !pane.marks.contains(&e.path)));
        // A second press keeps them — clearing is Esc's job.
        mark_all(&mut pane);
        assert_eq!(pane.mark_count(), 3);
        std::fs::remove_dir_all(&dir).ok();
    }

    /// The server's root has no way up. Everywhere else the `..` row is the
    /// first thing in the listing — that is what a local pane does, and a
    /// home full of dot-directories is where it went missing.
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
        // The failure this pins: undo a move, then rename something, then
        // Ctrl+R — the stale branch must be gone, not replayed on top of the
        // rename. `Stack::push` does not clear it; `Session::did` must.
        let undo = crate::undo::Stack::default();
        let redo = crate::undo::Stack::default();
        redo.push(Undo::Rename { from: "/a".into(), to: "/b".into() });
        did_step(&undo, &redo, Undo::Created { path: "/c".into() });
        assert!(redo.pop().is_none(), "the undone branch is gone");
        assert!(undo.pop().is_some());
    }
}
