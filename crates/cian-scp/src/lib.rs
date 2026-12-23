//! russh で、SSH の接続越しにファイルを転送する。1つの認証済みの接続で SFTP を先に試し、使えなければ SCP を使う。
//! サーバーのホスト鍵は、接続のたびに記録と照合する（[`hostkeys`]）。すべての転送が [`connect`] を通る。

mod hostkeys;

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

use anyhow::{anyhow, Context, Result};
use hostkeys::Verifier;
pub use hostkeys::{host_key_changed, HostKeyChanged, HostKeyStore};
use russh::client::{self, AuthResult};
use russh_sftp::client::SftpSession;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

/// 確認せずにダウンロードしてよい大きさの上限（4MB）である。上限を超える比較用のダウンロードは、先に利用者に確認する。
/// エディタが読む上限は 8MB のため、4〜8MB は確認し、8MB を超えるものはダウンロードせずに断る。
pub const ASK_ABOVE_BYTES: u64 = 4 * 1024 * 1024;

/// 接続先とユーザーを表す。パスワードは、呼び出し側が設定の値か `password_cmd` から先に求めておく。
#[derive(Clone)]
pub struct Target {
    pub host: String,
    pub port: u16,
    pub user: String,
    pub password: String,
    /// 使う秘密鍵のファイルである。無ければ `None` で、パスワードだけでログインする。
    /// `cian.ssh_hosts{ users = { { name = "…", key = "~/.ssh/id_ed25519" } } }` で指定する。
    pub key: Option<std::path::PathBuf>,
    /// 秘密鍵のパスフレーズである。無ければ `None` である。
    pub key_pass: Option<String>,
    /// ホスト鍵を記録し、照合するファイルである。空の場合は、照合できないため接続しない。
    pub host_keys: HostKeyStore,
}

/// 設定の鍵が断られ、代わりに使うパスワードも無かったことを表すエラーである。
/// 前端が鍵の拒否だけを見分け、パスワードを尋ねて再試行できるよう、専用の型にする。
#[derive(Debug, Clone)]
pub struct KeyRefused {
    /// 使った鍵のパスである。パスは画面に表示してよいが、パスフレーズは表示しない。
    pub key: std::path::PathBuf,
}

impl std::fmt::Display for KeyRefused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "the key {} was refused, and there is no password to try", self.key.display())
    }
}

impl std::error::Error for KeyRefused {}

/// エラーが [`KeyRefused`] なら返す。前端はパスワードを尋ねるかを、戻り値で決める。
/// 原因の連なりをたどるため、呼び出し側が `.context()` を足しても結果は変わらない。
pub fn key_refused(err: &anyhow::Error) -> Option<&KeyRefused> {
    err.chain().find_map(|e| e.downcast_ref::<KeyRefused>())
}

/// 転送の取り消しと進捗を表す。`cian_core::progress::Ctl` と同じ形である。
pub struct Ctl<'a> {
    pub cancel: &'a AtomicBool,
    /// 転送が進むたびに `(送ったバイト数, 全体のバイト数)` で呼ばれる。
    pub on_progress: &'a mut dyn FnMut(u64, u64),
    /// 転送の速さの上限（1秒あたりのバイト数）である。`None` なら制限しない。
    /// 共用のネットワークの帯域を、業務時間に使い切らないようにするためである。
    pub limit_bps: Option<u64>,
}

/// 転送を待たせて、速さを上限に合わせる。送ったバイト数にかかるはずの時間と、実際の経過時間の差だけ待つ。
/// 1回の読み書きの大きさまでは待たずに送るため、最初の書き込みはすぐに始まる。
pub struct Pacer {
    limit: Option<u64>,
    started: std::time::Instant,
    sent: u64,
}

impl Pacer {
    pub fn new(limit_bps: Option<u64>) -> Self {
        Self { limit: limit_bps.filter(|b| *b > 0), started: std::time::Instant::now(), sent: 0 }
    }

    /// さらに `n` バイト送った後に待つ時間を返す。待たなくてよければ `None` を返す。
    pub fn wait_after(&mut self, n: u64) -> Option<std::time::Duration> {
        let limit = self.limit?;
        self.sent += n;
        let owed = std::time::Duration::from_secs_f64(self.sent as f64 / limit as f64);
        let spent = self.started.elapsed();
        (owed > spent).then(|| owed - spent)
    }
}

/// 転送に使ったプロトコルを表す。前端が利用者に表示する。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Transport {
    Sftp,
    Scp,
}

impl Transport {
    pub fn label(self) -> &'static str {
        match self {
            Transport::Sftp => "SFTP",
            Transport::Scp => "SCP",
        }
    }
}

/// 1回の読み書きで送る大きさである。転送が遅くならず、進捗の更新と取り消しも遅れない大きさにしてある。
const CHUNK: usize = 64 * 1024;

/// 手元のファイル `local` をサーバーの `remote_path` へアップロードし、使ったプロトコルを返す。
/// SFTP を先に試し、使えなければ SCP を使う。`mode`（`0o777` などの権限）があれば、ファイルに設定する。
pub fn upload(
    target: &Target,
    local: &Path,
    remote_path: &str,
    mode: Option<u32>,
    ctl: &mut Ctl,
) -> Result<Transport> {
    on_runtime(|| async {
        let handle = connect(target).await?;
        let total = std::fs::metadata(local).map(|m| m.len()).unwrap_or(0);
        match open_sftp(&handle).await {
            Ok(sftp) => {
                sftp_upload(&sftp, local, remote_path, total, mode, ctl).await?;
                Ok(Transport::Sftp)
            }
            Err(_) => {
                scp_upload(&handle, local, remote_path, total, mode, ctl).await?;
                Ok(Transport::Scp)
            }
        }
    })
}

/// サーバーの `remote_path` を手元のファイルへダウンロードし、使ったプロトコルを返す。SFTP を先に試し、使えなければ SCP を使う。
pub fn download(
    target: &Target,
    remote_path: &str,
    local: &Path,
    ctl: &mut Ctl,
) -> Result<Transport> {
    on_runtime(|| async {
        let handle = connect(target).await?;
        match open_sftp(&handle).await {
            Ok(sftp) => {
                sftp_download(&sftp, remote_path, local, ctl).await?;
                Ok(Transport::Sftp)
            }
            Err(_) => {
                scp_download(&handle, remote_path, local, ctl).await?;
                Ok(Transport::Scp)
            }
        }
    })
}

/// サーバーのファイルを読み、中身を順に `on_bytes` へ渡す。呼び出し側は、読んだ中身のハッシュで転送を検証する。
/// SFTP だけを使うため、[`Err`] は「ファイルが壊れている」ではなく「検証できない」を表す。
pub fn remote_read(
    target: &Target,
    remote_path: &str,
    cancel: &AtomicBool,
    on_bytes: &mut dyn FnMut(&[u8]),
) -> Result<()> {
    on_runtime(|| async {
        let handle = connect(target).await?;
        let sftp = open_sftp(&handle)
            .await
            .context("this server has no SFTP subsystem, so a transfer cannot be verified")?;
        let mut src = sftp
            .open(remote_path)
            .await
            .with_context(|| format!("open remote {} for verify", remote_path))?;
        let mut buf = vec![0u8; CHUNK];
        loop {
            if cancel.load(Ordering::Relaxed) {
                return Err(anyhow!("cancelled"));
            }
            let n = src.read(&mut buf).await.context("read remote")?;
            if n == 0 {
                break;
            }
            on_bytes(&buf[..n]);
        }
        let _ = sftp.close().await;
        Ok(())
    })
}

/// サーバーのディレクトリの一覧の1項目である（ダウンロードの画面で使う）。
#[derive(Debug, Clone)]
pub struct RemoteEntry {
    pub name: String,
    pub is_dir: bool,
    pub size: u64,
    /// 名前がシンボリックリンクなら true である。`is_dir` はリンク先の種類を表す。
    pub link: bool,
}

/// サーバーのディレクトリと名前を `/` でつなぐ。SFTP は手元の OS に関わらず `/` だけを区切りに使うためである。
/// ウィンドウ版のエンジンもサーバーのパスを作るため、公開している。
pub fn remote_join(dir: &str, name: &str) -> String {
    join(dir, name)
}

/// サーバーのパスの1つ上を返す。`/` の上は `/` のままにし、空のパスは返さない。
pub fn remote_parent(path: &str) -> String {
    let trimmed = path.trim_end_matches('/');
    match trimmed.rsplit_once('/') {
        Some(("", _)) | None => "/".to_string(),
        Some((head, _)) => head.to_string(),
    }
}

fn join(dir: &str, name: &str) -> String {
    if dir.ends_with('/') {
        format!("{dir}{name}")
    } else {
        format!("{dir}/{name}")
    }
}

/// 転送を始める前に、作るディレクトリと送るファイルをすべて求めた計画である。
/// SFTP には再帰の転送が無いためである。先に全体の量を求めるため、進捗バーの分母が途中で変わらない。
#[derive(Debug, Default, Clone)]
pub struct Plan {
    /// 作るディレクトリを浅い順に並べる。SFTP には `mkdir -p` が無く、親を先に作る必要があるためである。
    pub dirs: Vec<String>,
    /// アップロードでは `(手元, サーバー)` の組を、送る順に並べる。
    pub files: Vec<(std::path::PathBuf, String)>,
}

/// 手元の `src` をサーバーの `dest_dir` へアップロードする計画を作る。フォルダなら、下のファイルとディレクトリをすべて含める。
/// シンボリックリンクはたどらずに飛ばす。たどると、指定していないものや同じ中身を二重に送るためである。
pub fn plan_upload(src: &Path, dest_dir: &str) -> Result<Plan> {
    let mut plan = Plan::default();
    let name = src
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(|| anyhow!("{} は名前に使えない字を含んでいます", src.display()))?;
    let meta = std::fs::symlink_metadata(src)
        .with_context(|| format!("read {}", src.display()))?;
    if meta.file_type().is_symlink() {
        return Ok(plan);
    }
    if meta.is_file() {
        plan.files.push((src.to_path_buf(), join(dest_dir, name)));
        return Ok(plan);
    }
    // 幅優先でたどる。`dirs` が親から子の順に並び、呼び出し側が並べ替えずに作れるためである。
    let root = join(dest_dir, name);
    plan.dirs.push(root.clone());
    let mut queue = std::collections::VecDeque::from([(src.to_path_buf(), root)]);
    while let Some((here, there)) = queue.pop_front() {
        let Ok(rd) = std::fs::read_dir(&here) else { continue };
        let mut kids: Vec<_> = rd.flatten().collect();
        // 並びを固定する。途中で失敗した場合に、前回の計画と比べられるようにするためである。
        kids.sort_by_key(|e| e.file_name());
        for e in kids {
            let Some(kid) = e.file_name().to_str().map(str::to_string) else { continue };
            let ft = match e.file_type() {
                Ok(ft) => ft,
                Err(_) => continue,
            };
            if ft.is_symlink() {
                continue;
            }
            let at = join(&there, &kid);
            if ft.is_dir() {
                plan.dirs.push(at.clone());
                queue.push_back((e.path(), at));
            } else {
                plan.files.push((e.path(), at));
            }
        }
    }
    Ok(plan)
}

/// ダウンロードの計画を作る。サーバーから取るファイルと、先に作る手元のディレクトリを求める。
/// `dirs` は [`Plan`] と同じ形にするため、手元のパスを文字列で持つ。
pub fn plan_download(target: &Target, src: &str, dest_dir: &Path) -> Result<Plan> {
    let mut plan = Plan::default();
    let name = src.rsplit('/').next().unwrap_or(src).to_string();
    if name.is_empty() {
        return Err(anyhow!("{src} は名前に使えない字を含んでいます"));
    }
    // ディレクトリかどうかを、`list_dir` が成功するかで判定する。ファイルなら `list_dir` は失敗する。
    let Ok((_, entries)) = list_dir(target, src) else {
        plan.files.push((dest_dir.join(&name), src.to_string()));
        return Ok(plan);
    };
    let root = dest_dir.join(&name);
    plan.dirs.push(root.display().to_string());
    let mut queue = std::collections::VecDeque::from([(src.to_string(), root, entries)]);
    while let Some((there, here, entries)) = queue.pop_front() {
        for e in entries {
            if e.link {
                continue;
            }
            let at_remote = join(&there, &e.name);
            let at_local = here.join(&e.name);
            if e.is_dir {
                plan.dirs.push(at_local.display().to_string());
                if let Ok((_, kids)) = list_dir(target, &at_remote) {
                    queue.push_back((at_remote, at_local, kids));
                }
            } else {
                plan.files.push((at_local, at_remote));
            }
        }
    }
    Ok(plan)
}

/// SFTP でサーバーのディレクトリの一覧を返す。ディレクトリを先に、次に名前の順に並べる。
/// 正規化した絶対パスも返す。`.` などの相対パスで開いた場合も、上の階層へ移れるようにするためである。
pub fn list_dir(target: &Target, remote_path: &str) -> Result<(String, Vec<RemoteEntry>)> {
    on_runtime(|| async {
        let handle = connect(target).await?;
        let sftp = open_sftp(&handle)
            .await
            .context("this server has no SFTP subsystem, so remote browsing is unavailable")?;
        // `.` などの相対パスを絶対パスにする。サーバーが断った場合は、渡されたパスを使う。
        let canon = sftp
            .canonicalize(remote_path)
            .await
            .unwrap_or_else(|_| remote_path.to_string());
        let read = sftp.read_dir(remote_path).await.context("read remote directory")?;
        let mut out = Vec::new();
        for entry in read {
            let name = entry.file_name();
            if name == "." || name == ".." {
                continue;
            }
            let meta = entry.metadata();
            let mut is_dir = meta.is_dir();
            let mut size = meta.size.unwrap_or(0);
            // 一覧（READDIR）の応答では、シンボリックリンクの行き先の種類が分からない。`stat` で行き先の種類を調べる。
            // 調べないと、`/var/www` のようなリンクのディレクトリがファイルとして表示され、開けないためである。
            let link = entry.file_type().is_symlink();
            if link {
                if let Ok(target) = sftp.metadata(join(&canon, &name)).await {
                    is_dir = target.is_dir();
                    size = target.size.unwrap_or(size);
                }
            }
            out.push(RemoteEntry { is_dir, size, name, link });
        }
        // ディレクトリを先に、次に小文字にした名前の順に並べる。
        // 小文字への変換は、比べるたびではなく項目ごとに1回だけ行う。
        out.sort_by_cached_key(|e| (!e.is_dir, e.name.to_lowercase()));
        let _ = sftp.close().await;
        Ok((canon, out))
    })
}

/// サーバーにディレクトリを1階層だけ作る。親のディレクトリが必要である。
pub fn make_dir(target: &Target, path: &str) -> Result<()> {
    on_runtime(|| async {
        let handle = connect(target).await?;
        let sftp = open_sftp(&handle).await.context("SFTP subsystem unavailable")?;
        let r = sftp.create_dir(path).await.with_context(|| format!("mkdir {path}"));
        let _ = sftp.close().await;
        r
    })
}

/// サーバーに空のファイルを作る。既にあるパスは上書きせずにエラーにする。
pub fn make_file(target: &Target, path: &str) -> Result<()> {
    on_runtime(|| async {
        let handle = connect(target).await?;
        let sftp = open_sftp(&handle).await.context("SFTP subsystem unavailable")?;
        let r = async {
            if sftp.metadata(path).await.is_ok() {
                anyhow::bail!("{path} は既にあります");
            }
            sftp.create(path).await.with_context(|| format!("touch {path}"))?;
            Ok(())
        }
        .await;
        let _ = sftp.close().await;
        r
    })
}

/// サーバーのファイルの権限を、利用者が入力した8進数の値に設定する。
/// SFTP の `set_metadata` には権限だけを渡す。ほかの属性を渡すと、利用者が指定していない属性も変わるためである。
pub fn chmod(target: &Target, path: &str, mode: u32) -> Result<()> {
    on_runtime(|| async {
        let handle = connect(target).await?;
        let sftp = open_sftp(&handle).await.context("SFTP subsystem unavailable")?;
        let attrs = russh_sftp::protocol::FileAttributes {
            permissions: Some(mode & 0o7777),
            ..Default::default()
        };
        let r = sftp
            .set_metadata(path, attrs)
            .await
            .with_context(|| format!("chmod {mode:o} {path}"));
        let _ = sftp.close().await;
        r
    })
}

/// サーバーの中で、項目の名前を変えるか移動する。
pub fn rename(target: &Target, from: &str, to: &str) -> Result<()> {
    on_runtime(|| async {
        let handle = connect(target).await?;
        let sftp = open_sftp(&handle).await.context("SFTP subsystem unavailable")?;
        let r = sftp.rename(from, to).await.with_context(|| format!("rename {from} → {to}"));
        let _ = sftp.close().await;
        r
    })
}

/// サーバーのファイルを削除する。ディレクトリなら中身ごと削除する。
/// SFTP の `rmdir` は空のディレクトリしか消せないため、先に中身を消す。
pub fn remove(target: &Target, path: &str, is_dir: bool) -> Result<()> {
    on_runtime(|| async {
        let handle = connect(target).await?;
        let sftp = open_sftp(&handle).await.context("SFTP subsystem unavailable")?;
        let r = if is_dir {
            remove_tree(&sftp, path).await.with_context(|| format!("remove {path}"))
        } else {
            sftp.remove_file(path).await.with_context(|| format!("remove {path}"))
        };
        let _ = sftp.close().await;
        r
    })
}

/// サーバーのディレクトリを中身ごと削除する。ファイルを消しながら深さ優先でたどり、空になったディレクトリを深い順に消す。
async fn remove_tree(sftp: &SftpSession, root: &str) -> Result<()> {
    let mut to_scan = vec![root.to_string()];
    let mut dirs: Vec<String> = Vec::new(); // 親を子より先に並べる
    while let Some(dir) = to_scan.pop() {
        let entries = sftp.read_dir(&dir).await.with_context(|| format!("read {dir}"))?;
        dirs.push(dir.clone());
        for entry in entries {
            let name = entry.file_name();
            if name == "." || name == ".." {
                continue;
            }
            let child = format!("{}/{}", dir.trim_end_matches('/'), name);
            if entry.metadata().is_dir() {
                to_scan.push(child);
            } else {
                sftp.remove_file(&child).await.with_context(|| format!("remove {child}"))?;
            }
        }
    }
    // 子は親より後に並ぶため、逆順に消すと深いディレクトリから空になる。
    for dir in dirs.iter().rev() {
        sftp.remove_dir(dir).await.with_context(|| format!("rmdir {dir}"))?;
    }
    Ok(())
}

// SFTP の転送

async fn sftp_upload(
    sftp: &SftpSession,
    local: &Path,
    remote_path: &str,
    total: u64,
    mode: Option<u32>,
    ctl: &mut Ctl<'_>,
) -> Result<()> {
    let mut src = tokio::fs::File::open(local)
        .await
        .with_context(|| format!("open {}", local.display()))?;
    // 隣の一時ファイルに書いてから、元のファイルの位置へ名前を変える。直接書くと、
    // 取り消しや切断でサーバーのファイルが0バイトで残るためである。
    let part = format!("{remote_path}.cian-part");
    let mut dst = sftp
        .create(&part)
        .await
        .with_context(|| format!("create remote {}", part))?;
    let sent = sftp_send(&mut src, &mut dst, total, ctl).await;
    if let Err(e) = sent {
        drop(dst);
        let _ = sftp.remove_file(&part).await;
        return Err(e);
    }
    dst.shutdown().await.context("finish remote file")?;
    drop(dst);
    // 多くのサーバーで、SFTP の rename は既にあるファイルを置き換えない。
    if sftp.rename(&part, remote_path).await.is_err() {
        let _ = sftp.remove_file(remote_path).await;
        if let Err(e) = sftp.rename(&part, remote_path).await {
            let _ = sftp.remove_file(&part).await;
            return Err(anyhow!("put {remote_path} in place: {e}"));
        }
    }
    sftp_finish(sftp, local, remote_path, mode).await;
    Ok(())
}

async fn sftp_send(
    src: &mut tokio::fs::File,
    dst: &mut russh_sftp::client::fs::File,
    total: u64,
    ctl: &mut Ctl<'_>,
) -> Result<()> {
    pump(src, dst, total, ctl, "read local", "write remote").await
}

async fn sftp_finish(sftp: &SftpSession, local: &Path, remote_path: &str, mode: Option<u32>) {
    // 指定の権限と、手元のファイルの更新日時を、1回の要求で設定する。
    // サーバーが断っても中身は送り終えているため、失敗は無視する。
    let mtime = local_mtime_secs(local);
    if mode.is_some() || mtime.is_some() {
        let attrs = russh_sftp::protocol::FileAttributes {
            permissions: mode,
            // SFTP は2つの日時を一緒に設定する。更新日時だけを送ると、アクセス日時が 0 になるサーバーがあるためである。
            atime: mtime,
            mtime,
            ..Default::default()
        };
        let _ = sftp.set_metadata(remote_path, attrs).await;
    }
    let _ = sftp.close().await;
}

/// 手元のファイルの更新日時を、SFTP の形（エポックからの秒数）で返す。
fn local_mtime_secs(path: &Path) -> Option<u32> {
    let t = std::fs::metadata(path).ok()?.modified().ok()?;
    let secs = t.duration_since(std::time::UNIX_EPOCH).ok()?.as_secs();
    u32::try_from(secs).ok()
}

/// ダウンロードしたファイルに、サーバーの更新日時を設定する。
fn set_local_mtime_secs(path: &Path, secs: u32) {
    let t = filetime::FileTime::from_unix_time(i64::from(secs), 0);
    let _ = filetime::set_file_mtime(path, t);
}

async fn sftp_download(
    sftp: &SftpSession,
    remote_path: &str,
    local: &Path,
    ctl: &mut Ctl<'_>,
) -> Result<()> {
    let meta = sftp.metadata(remote_path).await.ok();
    let total = meta.as_ref().and_then(|m| m.size).unwrap_or(0);
    // 更新日時は転送の前に読む。大きさを読む要求で日時も得られ、日時は書き終えた後に設定するためである。
    let remote_mtime = meta.as_ref().and_then(|m| m.mtime);
    let mut src = sftp
        .open(remote_path)
        .await
        .with_context(|| format!("open remote {}", remote_path))?;
    // 隣の一時ファイルに書いてから、元のファイルの位置へ名前を変える。直接書くと、
    // 取り消したときに、ダウンロードの前からあったファイルが消えるためである。
    let part = partial(local);
    let mut dst = tokio::fs::File::create(&part)
        .await
        .with_context(|| format!("create {}", part.display()))?;
    let got = sftp_fetch(&mut src, &mut dst, total, ctl).await;
    if let Err(e) = got {
        drop(dst);
        let _ = tokio::fs::remove_file(&part).await;
        return Err(e);
    }
    dst.flush().await.context("finish local file")?;
    // ファイルを閉じてから日時を設定する。閉じる前に設定すると、残りの書き込みで日時が変わるためである。
    drop(dst);
    tokio::fs::rename(&part, local)
        .await
        .with_context(|| format!("put {} in place", local.display()))?;
    if let Some(secs) = remote_mtime {
        set_local_mtime_secs(local, secs);
    }
    let _ = sftp.close().await;
    Ok(())
}

/// ダウンロードが終わるまで書く一時ファイルのパスを返す。
fn partial(local: &Path) -> std::path::PathBuf {
    let mut name = local.file_name().map(|n| n.to_os_string()).unwrap_or_default();
    name.push(".cian-part");
    local.with_file_name(name)
}

async fn sftp_fetch(
    src: &mut russh_sftp::client::fs::File,
    dst: &mut tokio::fs::File,
    total: u64,
    ctl: &mut Ctl<'_>,
) -> Result<()> {
    pump(src, dst, total, ctl, "read remote", "write local").await
}

/// 転送で、`src` から `dst` へ `CHUNK` ずつ送り、進捗を送る。速度の上限がある場合は、上限に合わせて待つ。
/// 読み書きに失敗した場合は、`reading`・`writing` を添えたエラーを返す。取り消しは毎回の読み込みの前に確かめる。
async fn pump(
    src: &mut (impl AsyncReadExt + Unpin),
    dst: &mut (impl AsyncWriteExt + Unpin),
    total: u64,
    ctl: &mut Ctl<'_>,
    reading: &'static str,
    writing: &'static str,
) -> Result<()> {
    let mut buf = vec![0u8; CHUNK];
    let mut done = 0u64;
    let mut pacer = Pacer::new(ctl.limit_bps);
    (ctl.on_progress)(0, total);
    loop {
        if ctl.cancel.load(Ordering::Relaxed) {
            return Err(anyhow!("cancelled"));
        }
        let n = src.read(&mut buf).await.context(reading)?;
        if n == 0 {
            return Ok(());
        }
        dst.write_all(&buf[..n]).await.context(writing)?;
        done += n as u64;
        (ctl.on_progress)(done, total);
        // 速さの上限があれば、上限に合わせて待つ（[`Pacer`]）。
        if let Some(wait) = pacer.wait_after(n as u64) {
            tokio::time::sleep(wait).await;
        }
    }
}

// 従来の SCP の転送。一方が `scp -t DIR`（受け取る側）か `scp -f FILE`（送る側）を実行する。
// 制御のメッセージと中身は同じチャネルを通り、各段階に状態のバイト（0 成功・1 警告・2 失敗）で応答する。

/// SCP の応答の1バイトを読む。0 以外なら、サーバーのメッセージを含むエラーを返す。
async fn read_ack<S: AsyncReadExt + Unpin>(stream: &mut S) -> Result<()> {
    let mut b = [0u8; 1];
    stream.read_exact(&mut b).await.context("read scp ack")?;
    match b[0] {
        0 => Ok(()),
        code => {
            let msg = read_line(stream).await.unwrap_or_default();
            Err(anyhow!("サーバーの scp が{}を返しました: {}", if code == 1 { "警告" } else { "エラー" }, msg.trim()))
        }
    }
}

/// `\n` まで読み、`\n` を除いた1行を返す。
async fn read_line<S: AsyncReadExt + Unpin>(stream: &mut S) -> Result<String> {
    let mut out = Vec::new();
    let mut b = [0u8; 1];
    loop {
        stream.read_exact(&mut b).await.context("read scp line")?;
        if b[0] == b'\n' {
            break;
        }
        out.push(b[0]);
    }
    Ok(String::from_utf8_lossy(&out).into_owned())
}

/// パスをリモートのシェル用に単一引用符で囲む。`scp -t` と `scp -f` の引数はシェルが展開するためである。
/// 中の単一引用符は、引用符を閉じてからエスケープして書き、引用符を開き直す。
fn shell_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

async fn scp_upload(
    handle: &client::Handle<Verifier>,
    local: &Path,
    remote_path: &str,
    total: u64,
    mode: Option<u32>,
    ctl: &mut Ctl<'_>,
) -> Result<()> {
    // `remote_path` は保存先のファイルのパスである。scp -t はディレクトリを受け取り、
    // 名前は C の行で送るため、2つに分ける。
    let (dir, name) = match remote_path.rsplit_once('/') {
        Some((d, n)) if !n.is_empty() => (if d.is_empty() { "/" } else { d }, n.to_string()),
        _ => (".", remote_path.to_string()),
    };
    let channel = handle.channel_open_session().await.context("open channel")?;
    channel
        .exec(true, format!("scp -t {}", shell_quote(dir)))
        .await
        .context("start remote scp -t")?;
    let mut stream = channel.into_stream();

    let mut src = tokio::fs::File::open(local)
        .await
        .with_context(|| format!("open {}", local.display()))?;
    scp_send(&mut stream, &name, total, mode, &mut src, ctl).await
}

/// 接続済みのストリームで、SCP の受け取る側（サーバー）と通信し、ファイルの見出しを送ってから `src` を送り、保存を確かめる。
/// メモリ上のパイプで試験できるように、転送の型を引数で受け取る。
async fn scp_send<S, R>(
    stream: &mut S,
    name: &str,
    total: u64,
    mode: Option<u32>,
    src: &mut R,
    ctl: &mut Ctl<'_>,
) -> Result<()>
where
    S: AsyncReadExt + AsyncWriteExt + Unpin,
    R: AsyncReadExt + Unpin,
{
    read_ack(stream).await?; // リモートの準備ができた
    // C の行の権限が、作るファイルの権限になる（既定は 0644）。
    let header = format!("C{:04o} {} {}\n", mode.unwrap_or(0o644) & 0o7777, total, name);
    stream.write_all(header.as_bytes()).await.context("send scp header")?;
    stream.flush().await.ok();
    read_ack(stream).await?; // 見出しが受け付けられた

    pump(src, stream, total, ctl, "read local", "send file bytes").await?;
    stream.write_all(&[0u8]).await.context("finish file")?; // ファイルの終わりを送る
    stream.flush().await.ok();
    read_ack(stream).await?; // 保存が済んだ
    stream.shutdown().await.ok();
    Ok(())
}

async fn scp_download(
    handle: &client::Handle<Verifier>,
    remote_path: &str,
    local: &Path,
    ctl: &mut Ctl<'_>,
) -> Result<()> {
    let channel = handle.channel_open_session().await.context("open channel")?;
    channel
        .exec(true, format!("scp -f {}", shell_quote(remote_path)))
        .await
        .context("start remote scp -f")?;
    let mut stream = channel.into_stream();

    // `sftp_download` と同じく、隣の一時ファイルに先に書く。失敗したときに、元からあったファイルを失わないためである。
    let part = partial(local);
    let mut dst = tokio::fs::File::create(&part)
        .await
        .with_context(|| format!("create {}", part.display()))?;
    match scp_recv(&mut stream, &mut dst, ctl).await {
        Ok(()) => {
            dst.flush().await.context("finish local file")?;
            drop(dst);
            tokio::fs::rename(&part, local)
                .await
                .with_context(|| format!("put {} in place", local.display()))
        }
        Err(e) => {
            drop(dst);
            let _ = tokio::fs::remove_file(&part).await;
            Err(e)
        }
    }
}

/// 接続済みのストリームで、SCP の送る側（サーバー）と通信し、ファイルの中身を `dst` へ書く。
/// メモリ上のパイプで試験できるように、転送の型を引数で受け取る。
async fn scp_recv<S, W>(stream: &mut S, dst: &mut W, ctl: &mut Ctl<'_>) -> Result<()>
where
    S: AsyncReadExt + AsyncWriteExt + Unpin,
    W: AsyncWriteExt + Unpin,
{
    stream.write_all(&[0u8]).await.context("scp start")?; // リモートに開始を伝える
    stream.flush().await.ok();

    // ファイルの C の行が届くまで、ディレクトリと時刻のメッセージを読み飛ばす。
    let line = loop {
        let l = read_line(stream).await?;
        match l.as_bytes().first() {
            Some(b'C') => break l,
            Some(b'T') => {
                stream.write_all(&[0u8]).await.ok(); // 時刻の行に応答して続ける
                stream.flush().await.ok();
            }
            Some(1) | Some(2) => return Err(anyhow!("サーバーの scp がエラーを返しました: {}", l[1..].trim())),
            _ => return Err(anyhow!("サーバーの scp の応答を解釈できません: {:?}", l)),
        }
    };
    // C<権限> <大きさ> <名前>
    let mut parts = line[1..].splitn(3, ' ');
    let _mode = parts.next().unwrap_or("");
    let total: u64 = parts.next().unwrap_or("0").trim().parse().unwrap_or(0);
    stream.write_all(&[0u8]).await.context("ack C-line")?; // 送信の開始を求める
    stream.flush().await.ok();

    let mut buf = vec![0u8; CHUNK];
    let mut done = 0u64;
    let mut pacer = Pacer::new(ctl.limit_bps);
    (ctl.on_progress)(0, total);
    while done < total {
        if ctl.cancel.load(Ordering::Relaxed) {
            return Err(anyhow!("cancelled"));
        }
        let want = ((total - done) as usize).min(buf.len());
        let n = stream.read(&mut buf[..want]).await.context("read remote bytes")?;
        if n == 0 {
            return Err(anyhow!("ファイルの途中で接続が切れました"));
        }
        dst.write_all(&buf[..n]).await.context("write local")?;
        done += n as u64;
        (ctl.on_progress)(done, total);
        // 速さの上限があれば、上限に合わせて待つ（[`Pacer`]）。
        if let Some(wait) = pacer.wait_after(n as u64) {
            tokio::time::sleep(wait).await;
        }
    }
    read_ack(stream).await?; // 中身の後の状態を読む
    stream.write_all(&[0u8]).await.ok(); // 最後の応答
    stream.flush().await.ok();
    dst.flush().await.context("finish local file")?;
    stream.shutdown().await.ok();
    Ok(())
}

// 接続

/// 非同期の処理を、専用の単一スレッドのランタイムで最後まで実行する。非同期ではない普通のスレッドから呼べるようにするためである。
fn on_runtime<F, Fut, T>(f: F) -> Result<T>
where
    F: FnOnce() -> Fut,
    Fut: std::future::Future<Output = Result<T>>,
{
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .context("start async runtime")?;
    rt.block_on(f())
}

/// 接続とログインを待つ時間の上限（20秒）である。名前解決・TCP・鍵交換・認証のすべてを含む。
/// 上限が無いと、接続を受け付けても応答しないホストでエンジンが待ち続け、ウィンドウの表示が更新されなくなるためである。
const HANDSHAKE: std::time::Duration = std::time::Duration::from_secs(20);

/// 接続して認証する。[`HANDSHAKE`] を過ぎたら中止する。
async fn connect(target: &Target) -> Result<client::Handle<Verifier>> {
    match tokio::time::timeout(HANDSHAKE, connect_now(target)).await {
        Ok(r) => r,
        Err(_) => Err(anyhow!(
            "{}:{} did not answer within {}s",
            target.host,
            target.port,
            HANDSHAKE.as_secs()
        )),
    }
}

/// 接続して認証する。返したハンドルが SSH の接続を持つため、転送が終わるまで破棄しない。
async fn connect_now(target: &Target) -> Result<client::Handle<Verifier>> {
    // 記録してある種類の鍵を先に求める。鍵を複数持つサーバーが、別の種類の鍵を送るのを防ぐためである。
    let preferred = russh::Preferred {
        key: target.host_keys.preferred(&target.host, target.port)?.into(),
        ..Default::default()
    };
    let config = std::sync::Arc::new(client::Config { preferred, ..Default::default() });
    let verifier = Verifier::new(target);
    let checked = verifier.checked.clone();
    let mut handle = client::connect(config, (target.host.as_str(), target.port), verifier)
        .await
        .map_err(|e| match host_key_changed(&e) {
            // 前端がそのまま表示するため、`connect …` の説明を付けない。
            Some(_) => e,
            None => e.context(format!("connect {}:{}", target.host, target.port)),
        })?;
    // 照合を通らずに鍵交換が終わった場合は、認証の情報を送らずに止める。
    if !checked.load(Ordering::SeqCst) {
        return Err(anyhow!("サーバーがホスト鍵を送らなかったため、接続しません"));
    }

    // 鍵があれば鍵を先に、パスワードを後に試す（`ssh` と同じ順）。鍵が断られてもパスワードを試す。
    // 鍵が断られる理由の多くは、接続先のサーバーに鍵を登録していないことである。
    if let Some(path) = &target.key {
        let key = russh::keys::load_secret_key(path, target.key_pass.as_deref())
            .with_context(|| format!("read the key {}", path.display()))?;
        let with_alg = russh::keys::PrivateKeyWithHashAlg::new(
            std::sync::Arc::new(key),
            // RSA の鍵では SHA-256 を使う（ほかの種類では使わない）。
            // russh の既定の SHA-1 は、今の sshd が断るためである。
            Some(russh::keys::HashAlg::Sha256),
        );
        if let AuthResult::Success = handle
            .authenticate_publickey(target.user.clone(), with_alg)
            .await
            .context("authenticate with the key")?
        {
            return Ok(handle);
        }
        if target.password.is_empty() {
            return Err(anyhow::Error::new(KeyRefused { key: path.clone() }));
        }
    }
    match handle
        .authenticate_password(target.user.clone(), target.password.clone())
        .await
        .context("authenticate")?
    {
        AuthResult::Success => {}
        AuthResult::Failure { .. } => {
            return Err(anyhow!("認証できませんでした（パスワードが違う可能性があります）"))
        }
    }
    Ok(handle)
}

/// 認証済みの接続で SFTP のセッションを開く。サーバーに SFTP が無ければ失敗し、呼び出し側は SCP を使う。
async fn open_sftp(handle: &client::Handle<Verifier>) -> Result<SftpSession> {
    let channel = handle.channel_open_session().await.context("open channel")?;
    channel.request_subsystem(true, "sftp").await.context("request sftp subsystem")?;
    let sftp = SftpSession::new(channel.into_stream()).await.context("start sftp")?;
    Ok(sftp)
}

#[cfg(test)]
mod tests {
    //! SCP の通信を、メモリ上の双方向のパイプの先に置いた模擬のリモートと行う。
    //! 応答・C の行・中身の形を、本物の SSH サーバー無しで確かめる。
    use super::*;

    fn no_cancel() -> AtomicBool {
        AtomicBool::new(false)
    }

    #[test]
    fn a_refused_key_stays_recognisable_under_a_context_layer() {
        // ウィンドウ版は鍵の拒否のときだけパスワードを尋ねるため、`.context()` を足しても見分けられる必要がある。
        // ほかのエラーを鍵の拒否と判定すると、ホストが停止しているだけでもパスワードを尋ねてしまう。
        let refused = anyhow::Error::new(KeyRefused { key: "/home/u/.ssh/id_ed25519".into() })
            .context("connect example.com:22");
        assert_eq!(
            key_refused(&refused).map(|k| k.key.clone()),
            Some(std::path::PathBuf::from("/home/u/.ssh/id_ed25519")),
        );
        assert!(key_refused(&anyhow!("connection refused")).is_none());
        assert!(refused.to_string().contains("connect example.com:22"));
    }

    #[test]
    fn shell_quote_wraps_and_escapes() {
        assert_eq!(shell_quote("/tmp/x"), "'/tmp/x'");
        assert_eq!(shell_quote("a b"), "'a b'");
        assert_eq!(shell_quote("it's"), "'it'\\''s'");
    }

    #[test]
    fn scp_send_speaks_the_sink_protocol() {
        let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        rt.block_on(async {
            let payload = b"hello scp world".to_vec();
            let (mut ours, mut remote) = tokio::io::duplex(4096);

            // サーバーの側で動く模擬の `scp -t` である。
            let expect = payload.clone();
            let server = tokio::spawn(async move {
                remote.write_all(&[0u8]).await.unwrap(); // 準備ができた
                let header = read_line(&mut remote).await.unwrap();
                remote.write_all(&[0u8]).await.unwrap(); // 見出しを受け付けた
                let size: usize = header[1..].split(' ').nth(1).unwrap().parse().unwrap();
                let mut body = vec![0u8; size];
                remote.read_exact(&mut body).await.unwrap();
                let mut z = [0u8; 1];
                remote.read_exact(&mut z).await.unwrap(); // ファイルの終わりの 0
                assert_eq!(z[0], 0);
                remote.write_all(&[0u8]).await.unwrap(); // 保存が済んだ
                (header, body, expect)
            });

            let cancel = no_cancel();
            let mut prog = |_a: u64, _b: u64| {};
            let mut ctl = Ctl { cancel: &cancel, on_progress: &mut prog, limit_bps: None };
            let mut src = std::io::Cursor::new(payload.clone());
            scp_send(&mut ours, "file.txt", payload.len() as u64, Some(0o777), &mut src, &mut ctl)
                .await
                .unwrap();

            let (header, body, expect) = server.await.unwrap();
            assert_eq!(header, format!("C0777 {} file.txt", expect.len()));
            assert_eq!(body, expect);
        });
    }

    #[test]
    fn scp_recv_reads_the_source_protocol() {
        let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        rt.block_on(async {
            let payload = b"downloaded bytes!!".to_vec();
            let (mut ours, mut remote) = tokio::io::duplex(4096);

            // サーバーの側で動く模擬の `scp -f` である。
            let sent = payload.clone();
            let server = tokio::spawn(async move {
                let mut z = [0u8; 1];
                remote.read_exact(&mut z).await.unwrap(); // クライアントが開始を求めた
                // 先に T（時刻）の行を送り、クライアントが応答することを確かめる。
                remote.write_all(b"T1700000000 0 1700000000 0\n").await.unwrap();
                remote.read_exact(&mut z).await.unwrap(); // T の行への応答
                let header = format!("C0644 {} dl.bin\n", sent.len());
                remote.write_all(header.as_bytes()).await.unwrap();
                remote.read_exact(&mut z).await.unwrap(); // C の行への応答
                remote.write_all(&sent).await.unwrap();
                remote.write_all(&[0u8]).await.unwrap(); // 中身の後の状態
                remote.read_exact(&mut z).await.unwrap(); // 最後の応答
            });

            let cancel = no_cancel();
            let mut prog = |_a: u64, _b: u64| {};
            let mut ctl = Ctl { cancel: &cancel, on_progress: &mut prog, limit_bps: None };
            let mut dst: Vec<u8> = Vec::new();
            scp_recv(&mut ours, &mut dst, &mut ctl).await.unwrap();

            server.await.unwrap();
            assert_eq!(dst, payload);
        });
    }

    #[test]
    fn scp_recv_surfaces_a_remote_error() {
        let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        rt.block_on(async {
            let (mut ours, mut remote) = tokio::io::duplex(1024);
            let server = tokio::spawn(async move {
                let mut z = [0u8; 1];
                remote.read_exact(&mut z).await.unwrap();
                // 状態 1 とメッセージの行は、クライアントが報告する警告かエラーである。
                remote.write_all(&[1u8]).await.unwrap();
                remote.write_all(b"scp: /nope: No such file\n").await.unwrap();
            });
            let cancel = no_cancel();
            let mut prog = |_a: u64, _b: u64| {};
            let mut ctl = Ctl { cancel: &cancel, on_progress: &mut prog, limit_bps: None };
            let mut dst: Vec<u8> = Vec::new();
            let err = scp_recv(&mut ours, &mut dst, &mut ctl).await.unwrap_err();
            assert!(err.to_string().contains("No such file"), "got: {err}");
            server.await.unwrap();
        });
    }

    /// フォルダの計画は、下のすべてのファイルと、先に作るディレクトリを親から子の順に含む。
    #[test]
    fn an_upload_plan_covers_the_whole_tree() {
        let d = tempfile::tempdir().unwrap();
        let root = d.path().join("proj");
        std::fs::create_dir_all(root.join("src/deep")).unwrap();
        std::fs::create_dir(root.join("docs")).unwrap();
        std::fs::write(root.join("README.md"), b"r").unwrap();
        std::fs::write(root.join("src/main.rs"), b"m").unwrap();
        std::fs::write(root.join("src/deep/x.rs"), b"x").unwrap();

        let plan = plan_upload(&root, "/srv/app").unwrap();
        assert_eq!(
            plan.dirs,
            vec!["/srv/app/proj", "/srv/app/proj/docs", "/srv/app/proj/src", "/srv/app/proj/src/deep"],
            "parents before children"
        );
        let remote: Vec<&str> = plan.files.iter().map(|(_, r)| r.as_str()).collect();
        assert_eq!(
            remote,
            vec![
                "/srv/app/proj/README.md",
                "/srv/app/proj/src/main.rs",
                "/srv/app/proj/src/deep/x.rs",
            ]
        );
    }

    /// ファイルを1つ渡した場合の計画は、送るファイルが1つで、作るディレクトリは無いことを確かめる。
    #[test]
    fn a_file_is_a_plan_of_one() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("note.txt");
        std::fs::write(&f, b"hi").unwrap();
        let plan = plan_upload(&f, "/srv").unwrap();
        assert!(plan.dirs.is_empty());
        assert_eq!(plan.files.len(), 1);
        assert_eq!(plan.files[0].1, "/srv/note.txt");
    }

    /// シンボリックリンクはたどらずに飛ばす。ループするリンクをたどると、計画が終わらないためである。
    #[test]
    fn a_link_is_left_alone() {
        let d = tempfile::tempdir().unwrap();
        let root = d.path().join("proj");
        std::fs::create_dir(&root).unwrap();
        std::fs::write(root.join("real.txt"), b"r").unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(root.join("real.txt"), root.join("link.txt")).unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(&root, root.join("loop")).unwrap();
        let plan = plan_upload(&root, "/srv").unwrap();
        let names: Vec<&str> = plan.files.iter().map(|(_, r)| r.as_str()).collect();
        assert_eq!(names, vec!["/srv/proj/real.txt"], "{plan:?}");
        assert_eq!(plan.dirs, vec!["/srv/proj"], "the loop was not entered");
    }
}
