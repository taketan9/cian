//! コミットの SHA を実行ファイルに埋め込む。`cian --version` で、どのビルドが動いているかを見分けるためである。

use std::process::Command;

fn main() {
    let sha = Command::new("git")
        .args(["rev-parse", "--short", "HEAD"])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .and_then(|o| String::from_utf8(o.stdout).ok())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        // ダウンロードしたソースの書庫からビルドした場合は、git の情報が無いため `unknown` とする。
        .unwrap_or_else(|| "unknown".to_string());

    let dirty = Command::new("git")
        .args(["status", "--porcelain"])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| !o.stdout.is_empty())
        .unwrap_or(false);

    println!("cargo:rustc-env=CIAN_COMMIT={}{}", sha, if dirty { "-dirty" } else { "" });
    // 埋め込む値はコミットだけで決まるため、HEAD が変わった場合に実行し直す。
    println!("cargo:rerun-if-changed=../../.git/HEAD");
    // ブランチへのコミットでは HEAD ファイルの中身が変わらないため、HEAD が指す ref のファイルも監視する。
    // HEAD だけを監視すると、ブランチを切り替えるまで古いコミットの SHA が埋め込まれる。
    if let Ok(head) = std::fs::read_to_string("../../.git/HEAD") {
        if let Some(git_ref) = head.strip_prefix("ref: ") {
            // packed ref には個別のファイルが無い。無いファイルを渡すと cargo が毎回実行し直すため、SHA は古くならない。
            println!("cargo:rerun-if-changed=../../.git/{}", git_ref.trim());
        }
    }
}
