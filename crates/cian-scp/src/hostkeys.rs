//! 接続先のサーバーのホスト鍵を記録し、次からの接続で照合する。鍵が変わった場合は、認証の情報を送る前に接続を止める。
//! 記録ファイルの場所は呼び出し側が渡す（`cian_lua::host_key_files`）。`~/.ssh/known_hosts` は読まず、書かない。

use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use anyhow::{anyhow, Context, Result};
use russh::keys::{Algorithm, HashAlg, PublicKey};

/// 同じプロセスの複数の接続が、記録ファイルを同時に書き換えないためのロックである。
static WRITING: Mutex<()> = Mutex::new(());

/// ホスト鍵が記録と違うため、接続を止めたことを表すエラーである。前端が確認の画面を出せるように、専用の型にする。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostKeyChanged {
    pub host: String,
    pub port: u16,
    /// 記録してある鍵の種類と指紋である。
    pub recorded: Vec<String>,
    /// サーバーが送ってきた鍵の種類と指紋である。
    pub now: String,
    /// サーバーが送ってきた鍵の全体（OpenSSH の形式）である。利用者が認めた場合に記録する。
    pub key: String,
}

impl std::fmt::Display for HostKeyChanged {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{}:{} のホスト鍵が記録と違うため、接続を止めました。接続し直すと、鍵を確認できます（記録: {}、今: {}）",
            self.host,
            self.port,
            self.recorded.join("、"),
            self.now
        )
    }
}

impl std::error::Error for HostKeyChanged {}

/// エラーが [`HostKeyChanged`] なら返す。呼び出し側が `.context()` を足しても見つかるように、原因の連なりをたどる。
pub fn host_key_changed(err: &anyhow::Error) -> Option<&HostKeyChanged> {
    err.chain().find_map(|e| e.downcast_ref::<HostKeyChanged>())
}

/// 記録ファイルの1行である。書式は `ホスト名 ポート 鍵の種類 鍵` で、空白で区切る。
#[derive(Debug, Clone)]
struct Record {
    host: String,
    port: u16,
    key: PublicKey,
}

/// ホスト鍵の記録の置き場所である。前から順に、読み書きの対象にする。
/// 実行ファイルの隣に書けない共用のマシンでは、後ろの利用者の設定のディレクトリに記録するためである。
#[derive(Debug, Clone, Default)]
pub struct HostKeyStore(pub Vec<PathBuf>);

impl HostKeyStore {
    /// `host` と `port` に記録してある鍵を、すべての記録ファイルから集める。
    fn keys_of(&self, host: &str, port: u16) -> Result<Vec<PublicKey>> {
        if self.0.is_empty() {
            return Err(anyhow!("ホスト鍵の記録の置き場所が分からないため、接続しません（環境変数の HOME と USERPROFILE がどちらもありません）"));
        }
        let mut keys = Vec::new();
        for path in &self.0 {
            keys.extend(load(path)?.into_iter().filter(|r| r.is(host, port)).map(|r| r.key));
        }
        Ok(keys)
    }

    /// 初めての接続先の鍵を記録する。どのファイルにも書けない場合は、照合を省かずにエラーを返す。
    fn learn(&self, host: &str, port: u16, key: &PublicKey) -> Result<()> {
        let line = line_of(host, port, key)?;
        let mut why = None;
        for path in &self.0 {
            match append(path, &line) {
                Ok(()) => return Ok(()),
                Err(e) => why = Some(e),
            }
        }
        Err(why.unwrap_or_else(|| anyhow!("記録の置き場所がありません"))
            .context("ホスト鍵を記録できないため、接続しません"))
    }

    /// 利用者が認めた鍵で、`changed` の接続先の記録を置き換える。確認の画面に出した鍵だけを記録する。
    pub fn accept(&self, changed: &HostKeyChanged) -> Result<()> {
        let key = PublicKey::from_openssh(&changed.key).context("ホスト鍵を読めません")?;
        let _g = WRITING.lock().unwrap_or_else(|e| e.into_inner());
        // 新しい鍵を先に書く場所を決め、ほかのファイルからは古い記録を除く。
        let mut placed = false;
        for path in &self.0 {
            let old = load(path)?;
            if !old.iter().any(|r| r.is(&changed.host, changed.port)) {
                continue;
            }
            let mut lines: Vec<String> = Vec::new();
            for r in old.iter().filter(|r| !r.is(&changed.host, changed.port)) {
                lines.push(line_of(&r.host, r.port, &r.key)?);
            }
            if !placed {
                lines.push(line_of(&changed.host, changed.port, &key)?);
            }
            replace(path, &lines)?;
            placed = true;
        }
        drop(_g);
        if placed { Ok(()) } else { self.learn(&changed.host, changed.port, &key) }
    }

    /// サーバーが送ってきた鍵を照合する。初めての接続先なら記録し、記録と違えば [`HostKeyChanged`] を返す。
    pub(crate) fn check(&self, host: &str, port: u16, key: &PublicKey) -> Result<()> {
        let _g = WRITING.lock().unwrap_or_else(|e| e.into_inner());
        let known = self.keys_of(host, port)?;
        if known.is_empty() {
            return self.learn(host, port, key);
        }
        if known.iter().any(|k| k.key_data() == key.key_data()) {
            return Ok(());
        }
        Err(anyhow::Error::new(HostKeyChanged {
            host: host.to_string(),
            port,
            recorded: known.iter().map(shown).collect(),
            now: shown(key),
            key: key.to_openssh().context("ホスト鍵を文字列にできません")?,
        }))
    }

    /// サーバーに求める鍵の種類を、記録してある種類が先になる順に並べる。
    /// 複数の種類の鍵を持つサーバーが、記録と違う種類の鍵を送り、変わったと誤って判定するのを防ぐためである。
    pub(crate) fn preferred(&self, host: &str, port: u16) -> Result<Vec<Algorithm>> {
        let known = self.keys_of(host, port)?;
        let has = |a: &Algorithm| {
            known.iter().any(|k| k.algorithm() == *a || (k.algorithm().is_rsa() && a.clone().is_rsa()))
        };
        let (mut first, rest): (Vec<_>, Vec<_>) =
            russh::Preferred::DEFAULT.key.iter().cloned().partition(has);
        first.extend(rest);
        Ok(first)
    }
}

impl Record {
    /// ホスト名は大文字と小文字を区別しないで比べる。
    fn is(&self, host: &str, port: u16) -> bool {
        self.port == port && self.host.eq_ignore_ascii_case(host)
    }
}

/// 鍵の種類と SHA-256 の指紋を、`ssh` の表示と同じ書き方で返す。
fn shown(key: &PublicKey) -> String {
    format!("{} {}", key.algorithm().as_str(), key.fingerprint(HashAlg::Sha256))
}

/// 記録の1行を作る。空白を含むホスト名は区切りと見分けられないため、記録せずにエラーにする。
fn line_of(host: &str, port: u16, key: &PublicKey) -> Result<String> {
    if host.is_empty() || host.starts_with('#') || host.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err(anyhow!("ホスト名に使えない文字があります: {host:?}"));
    }
    let key = PublicKey::from(key.key_data().clone()).to_openssh().context("ホスト鍵を文字列にできません")?;
    Ok(format!("{} {port} {key}", host.to_ascii_lowercase()))
}

/// 記録ファイルを読む。無いファイルは空として扱い、読めない行が1つでもあればエラーにする。
/// 読めない行を飛ばすと、鍵が変わった接続先を初めての接続先として扱うためである。
fn load(path: &Path) -> Result<Vec<Record>> {
    let text = read(path)?;
    let mut out = Vec::new();
    for (n, line) in text.lines().enumerate() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let record = parse(line).ok_or_else(|| {
            anyhow!(
                "ホスト鍵の記録 {} の {} 行目を読めないため、接続しません。行を直すか削除してください",
                path.display(),
                n + 1
            )
        })?;
        out.push(record);
    }
    Ok(out)
}

/// 記録ファイルの中身を返す。ファイルが無い場合は空の文字列である。
/// 名前付きパイプなどを開くと、読み終わらずに待ち続けるため、普通のファイルかを先に確かめる。
fn read(path: &Path) -> Result<String> {
    use std::io::ErrorKind::{NotADirectory, NotFound};
    let text = std::fs::metadata(path).and_then(|m| match m.is_file() {
        true => std::fs::read_to_string(path),
        false => Err(std::io::Error::other("普通のファイルではありません")),
    });
    match text {
        Err(e) if matches!(e.kind(), NotFound | NotADirectory) => Ok(String::new()),
        t => t.map_err(|e| anyhow!("ホスト鍵の記録 {} を読めないため、接続しません: {e}", path.display())),
    }
}

fn parse(line: &str) -> Option<Record> {
    let (host, rest) = line.split_once(' ')?;
    let (port, key) = rest.split_once(' ')?;
    Some(Record {
        host: host.to_string(),
        port: port.parse().ok()?,
        key: PublicKey::from_openssh(key).ok()?,
    })
}

/// 記録ファイルの末尾に1行を足す。書き直さずに足すため、同時に動くもう片方の前端の記録は失われない。
fn append(path: &Path, line: &str) -> Result<()> {
    let failed = || format!("{} に書けません", path.display());
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).with_context(failed)?;
    }
    // 末尾に改行が無いファイルでは、前の行につながって読めなくなるため、先に改行を書く。
    let old = read(path)?;
    let gap = if old.is_empty() || old.ends_with('\n') { "" } else { "\n" };
    let mut f =
        std::fs::OpenOptions::new().create(true).append(true).open(path).with_context(failed)?;
    f.write_all(format!("{gap}{line}\n").as_bytes()).with_context(failed)?;
    f.sync_all().with_context(failed)
}

/// 記録ファイルの全体を、一時ファイルと rename で置き換える。途中で失敗しても、元の記録が残る。
fn replace(path: &Path, lines: &[String]) -> Result<()> {
    let failed = || format!("ホスト鍵の記録 {} を書き換えられません", path.display());
    let tmp = path.with_extension(format!("tmp-{}", std::process::id()));
    let text: String = lines.iter().map(|l| format!("{l}\n")).collect();
    let r = std::fs::write(&tmp, text).and_then(|()| std::fs::rename(&tmp, path));
    if r.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    r.with_context(failed)
}

/// 鍵交換の間に呼ばれ、サーバーの鍵を照合する。照合が済むまで、cian は認証の情報を送らない。
pub(crate) struct Verifier {
    pub(crate) store: HostKeyStore,
    pub(crate) host: String,
    pub(crate) port: u16,
    /// 照合を終えたかどうかである。呼び出し側は、真になったことを確かめてから認証する。
    pub(crate) checked: Arc<std::sync::atomic::AtomicBool>,
}

impl Verifier {
    pub(crate) fn new(target: &crate::Target) -> Self {
        Self {
            store: target.host_keys.clone(),
            host: target.host.clone(),
            port: target.port,
            checked: Default::default(),
        }
    }
}

impl russh::client::Handler for Verifier {
    type Error = anyhow::Error;

    async fn check_server_key(&mut self, key: &PublicKey) -> Result<bool, Self::Error> {
        self.store.check(&self.host, self.port, key)?;
        self.checked.store(true, std::sync::atomic::Ordering::SeqCst);
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use russh::keys::ssh_key::private::Ed25519Keypair;
    use russh::keys::PrivateKey;
    use russh::server::{Auth, Config, Handler};
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// 試験だけで使う ECDSA の鍵である。どのサーバーにも登録していない。
    const ECDSA: &str = "-----BEGIN OPENSSH PRIVATE KEY-----\n\
        b3BlbnNzaC1rZXktdjEAAAAABG5vbmUAAAAEbm9uZQAAAAAAAAABAAAAaAAAABNlY2RzYS\n\
        1zaGEyLW5pc3RwMjU2AAAACG5pc3RwMjU2AAAAQQTd5JphOofJ6MTA5EgZShFbnD8RzedZ\n\
        jCRz8oUV0tt9BY22YqL0DGYP9Ny/QPaRL7GPCri8ZiREo0vz4Sz8qEupAAAAoMC6Ni3Auj\n\
        YtAAAAE2VjZHNhLXNoYTItbmlzdHAyNTYAAAAIbmlzdHAyNTYAAABBBN3kmmE6h8noxMDk\n\
        SBlKEVucPxHN51mMJHPyhRXS230FjbZiovQMZg/03L9A9pEvsY8KuLxmJESjS/PhLPyoS6\n\
        kAAAAgYyHoRu7TkTrvfgRjgIxaPZ/i4Ch/fTjS5AKPYIprOpYAAAAEdGVzdAECAwQ=\n\
        -----END OPENSSH PRIVATE KEY-----\n\
        ";

    fn ed25519(seed: u8) -> PrivateKey {
        PrivateKey::from(Ed25519Keypair::from_seed(&[seed; 32]))
    }

    /// パスワードの認証を受け付け、認証の情報を受け取った回数を数えるサーバーである。
    #[derive(Clone)]
    struct Login(Arc<AtomicUsize>);

    impl Handler for Login {
        type Error = russh::Error;

        async fn auth_password(&mut self, _: &str, _: &str) -> Result<Auth, Self::Error> {
            self.0.fetch_add(1, Ordering::SeqCst);
            Ok(Auth::Accept)
        }
    }

    /// `keys` を持つ SSH サーバーを 127.0.0.1 で起動し、ポートと、認証の情報を受け取った回数を返す。
    /// 返した `Runtime` を破棄すると、サーバーが止まる。
    fn serve(keys: Vec<PrivateKey>) -> (tokio::runtime::Runtime, u16, Arc<AtomicUsize>) {
        let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(1).enable_all().build().unwrap();
        let listener = rt.block_on(tokio::net::TcpListener::bind(("127.0.0.1", 0))).unwrap();
        let port = listener.local_addr().unwrap().port();
        let logins = Arc::new(AtomicUsize::new(0));
        let (config, seen) = (Arc::new(Config { keys, ..Default::default() }), logins.clone());
        rt.spawn(async move {
            while let Ok((socket, _)) = listener.accept().await {
                let (config, seen) = (config.clone(), seen.clone());
                tokio::spawn(async move {
                    if let Ok(session) = russh::server::run_stream(config, socket, Login(seen)).await {
                        let _ = session.await;
                    }
                });
            }
        });
        (rt, port, logins)
    }

    fn target(port: u16, files: &[&Path]) -> crate::Target {
        crate::Target {
            host: "127.0.0.1".into(),
            port,
            user: "u".into(),
            password: "secret".into(),
            key: None,
            key_pass: None,
            host_keys: HostKeyStore(files.iter().map(|p| p.to_path_buf()).collect()),
        }
    }

    fn login(t: &crate::Target) -> Result<()> {
        crate::on_runtime(|| async { crate::connect(t).await.map(|_| ()) })
    }

    /// 記録した鍵が `port` のものだったことにする。同じポートで鍵を入れ替えたサーバーと同じ状態になる。
    fn remember(file: &Path, port: u16, key: &PrivateKey) {
        std::fs::write(file, format!("{}\n", line_of("127.0.0.1", port, key.public_key()).unwrap())).unwrap();
    }

    /// 初めての接続で鍵を記録し、同じ鍵なら次も接続でき、記録が増えないことを確かめる。
    #[test]
    fn the_first_connection_records_the_key_and_the_next_one_matches() {
        let d = tempfile::tempdir().unwrap();
        let file = d.path().join("cian").join("known_hosts");
        let (_rt, port, logins) = serve(vec![ed25519(1)]);
        let t = target(port, &[&file]);
        login(&t).unwrap();
        let recorded = std::fs::read_to_string(&file).unwrap();
        assert_eq!(recorded.lines().count(), 1, "{recorded}");
        assert!(recorded.starts_with(&format!("127.0.0.1 {port} ssh-ed25519 ")), "{recorded}");
        login(&t).unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), recorded, "同じ鍵を2回記録している");
        assert_eq!(logins.load(Ordering::SeqCst), 2);
    }

    /// 鍵が変わった場合に、認証の情報を送る前に接続を止め、記録を変えないことを確かめる。
    /// 失敗すると、なりすましたサーバーにパスワードを送ってしまう。
    #[test]
    fn a_changed_key_stops_before_the_password_is_sent() {
        let d = tempfile::tempdir().unwrap();
        let file = d.path().join("known_hosts");
        let (_rt, port, logins) = serve(vec![ed25519(2)]);
        remember(&file, port, &ed25519(1));
        let before = std::fs::read_to_string(&file).unwrap();
        let t = target(port, &[&file]);
        for _ in 0..2 {
            let e = login(&t).unwrap_err();
            let changed = host_key_changed(&e).unwrap_or_else(|| panic!("{e:#}"));
            assert_eq!((changed.host.as_str(), changed.port), ("127.0.0.1", port));
            assert_eq!(changed.recorded, [shown(ed25519(1).public_key())]);
            assert_eq!(changed.now, shown(ed25519(2).public_key()));
            assert!(changed.now.contains("SHA256:"), "ssh と同じ書き方の指紋を表示する: {}", changed.now);
        }
        assert_eq!(logins.load(Ordering::SeqCst), 0, "パスワードを送っている");
        assert_eq!(std::fs::read_to_string(&file).unwrap(), before, "認めていない鍵を記録している");
    }

    /// 利用者が認めた場合だけ、記録を新しい鍵に置き換えて接続できることを確かめる。ほかの接続先の記録は変えない。
    #[test]
    fn accepting_replaces_only_that_servers_record() {
        let d = tempfile::tempdir().unwrap();
        let file = d.path().join("known_hosts");
        let (_rt, port, logins) = serve(vec![ed25519(2)]);
        remember(&file, port, &ed25519(1));
        let other = line_of("127.0.0.1", port.wrapping_add(1), ed25519(9).public_key()).unwrap();
        append(&file, &other).unwrap();
        let t = target(port, &[&file]);
        let e = login(&t).unwrap_err();
        t.host_keys.accept(host_key_changed(&e).unwrap()).unwrap();
        login(&t).unwrap();
        assert_eq!(logins.load(Ordering::SeqCst), 1);
        let text = std::fs::read_to_string(&file).unwrap();
        assert_eq!(text.lines().count(), 2, "古い鍵が残っている: {text}");
        assert!(text.contains(&other), "ポートが違う接続先の記録が消えている: {text}");
    }

    /// 記録ファイルに読めない行がある場合に、照合を省かずに接続を止め、直す場所を示すことを確かめる。
    #[test]
    fn a_broken_record_file_stops_the_connection() {
        let d = tempfile::tempdir().unwrap();
        let file = d.path().join("known_hosts");
        let (_rt, port, logins) = serve(vec![ed25519(1)]);
        remember(&file, port, &ed25519(1));
        append(&file, "壊れた行").unwrap();
        let said = login(&target(port, &[&file])).unwrap_err().to_string();
        assert!(said.contains("2 行目") && said.contains("known_hosts"), "{said}");
        assert_eq!(logins.load(Ordering::SeqCst), 0);
    }

    /// 記録できない場合に、照合を省かずに接続を止めることを確かめる。別の場所に書ける場合は、書ける場所に記録する。
    #[test]
    fn a_key_that_cannot_be_recorded_stops_the_connection() {
        let d = tempfile::tempdir().unwrap();
        // 普通のファイルの下にはフォルダを作れないため、どの OS でも書き込みが失敗する。
        std::fs::write(d.path().join("plain"), "x").unwrap();
        let blocked = d.path().join("plain").join("known_hosts");
        let (_rt, port, logins) = serve(vec![ed25519(1)]);
        assert!(login(&target(port, &[&blocked])).is_err());
        assert!(login(&target(port, &[])).is_err(), "置き場所が無いのに接続している");
        assert_eq!(logins.load(Ordering::SeqCst), 0);
        let spare = d.path().join("known_hosts");
        login(&target(port, &[&blocked, &spare])).unwrap();
        assert!(spare.exists(), "書ける場所に記録していない");
    }

    /// 鍵を複数持つサーバーで、記録してある種類の鍵を求め、変わったと誤って判定しないことを確かめる。
    #[test]
    fn a_server_with_two_kinds_of_key_is_not_a_change() {
        let d = tempfile::tempdir().unwrap();
        let file = d.path().join("known_hosts");
        let ecdsa = PrivateKey::from_openssh(ECDSA).unwrap();
        // 初めは ECDSA の鍵だけを持っていたサーバーに、russh が先に選ぶ Ed25519 の鍵が加わった場合である。
        let (_rt, port, _) = serve(vec![ed25519(1), ecdsa.clone()]);
        remember(&file, port, &ecdsa);
        login(&target(port, &[&file])).unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap().lines().count(), 1);
    }

    /// 記録した種類の鍵が無くなり、別の種類の鍵だけになった場合は、変わったと判定することを確かめる。
    /// 判定しないと、別の種類の鍵を送るだけで、なりすましが照合を通る。
    #[test]
    fn a_different_kind_of_key_alone_is_a_change() {
        let d = tempfile::tempdir().unwrap();
        let file = d.path().join("known_hosts");
        let (_rt, port, logins) = serve(vec![PrivateKey::from_openssh(ECDSA).unwrap()]);
        remember(&file, port, &ed25519(1));
        let e = login(&target(port, &[&file])).unwrap_err();
        assert!(host_key_changed(&e).is_some(), "{e:#}");
        assert_eq!(logins.load(Ordering::SeqCst), 0);
    }

    /// ホスト名とポートの組で区別し、ホスト名の大文字と小文字は区別しないことを確かめる。
    #[test]
    fn a_record_belongs_to_a_host_and_a_port() {
        let d = tempfile::tempdir().unwrap();
        let store = HostKeyStore(vec![d.path().join("known_hosts")]);
        let (one, two) = (ed25519(1), ed25519(2));
        store.check("Web1.example", 22, one.public_key()).unwrap();
        store.check("web1.example", 2222, two.public_key()).unwrap();
        store.check("web2.example", 22, two.public_key()).unwrap();
        store.check("WEB1.example", 22, one.public_key()).unwrap();
        assert!(store.check("web1.example", 22, two.public_key()).is_err());
        assert!(store.check("a b", 22, one.public_key()).is_err(), "区切りと見分けられない名前を記録している");
    }
}
