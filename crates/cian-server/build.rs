//! `:version` が commit と時刻でビルドを見分けられるように、build.rs が印を埋め込む。版番号は版の間で変わらないためである。
//! git や `.git` が無いソース（オフライン用のソース一式）では commit を空にし、時刻だけで見分ける。

use std::process::Command;

fn main() {
    icon();
    // HEAD が動いた場合に build.rs を実行し直す。キャッシュしたビルドに古い印が残らないためである。
    for p in [".git/HEAD", ".git/refs/heads"] {
        println!("cargo:rerun-if-changed=../../{p}");
    }

    let commit = Command::new("git")
        .args(["rev-parse", "--short", "HEAD"])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .and_then(|o| String::from_utf8(o.stdout).ok())
        .map(|s| s.trim().to_string())
        .unwrap_or_default();
    println!("cargo:rustc-env=CIAN_COMMIT={commit}");

    // ビルドの時刻を epoch からの秒で渡す。日付の crate を1行のために足さないため、整形は表示する側が行う。
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    println!("cargo:rustc-env=CIAN_BUILT_AT={secs}");
}

#[cfg(not(windows))]
fn icon() {}

/// exe にアイコンを埋め込む。エンジンの exe は単独で配布されるため、汎用のアイコンでは cian の一部と分からない。
#[cfg(windows)]
fn icon() {
    let icon = concat!(env!("CARGO_MANIFEST_DIR"), "/../../cian.ico");
    assert!(
        std::path::Path::new(icon).exists(),
        "cian.ico is missing from the repository root — run `python3 packaging/icon.py`"
    );
    println!("cargo:rerun-if-changed={icon}");
    let mut res = winresource::WindowsResource::new();
    res.set_icon(icon)
        .set("ProductName", "cian")
        .set("FileDescription", "cian-server — the engine the window talks to");
    res.compile().expect("stamping cian-server.exe with its icon");
}
