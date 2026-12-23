//! エンジンが `--version` に、版と commit を答えることを確かめる。
//! 答えないと、`--version` が開く場所のパスとして扱われて起動に失敗し、どのビルドかを確かめられない。

use std::process::Command;

/// 作業中のフォルダが git のリポジトリかを返す。ソース一式だけを渡した環境では、エンジンは commit を空で答えるためである。
fn in_a_git_repo() -> bool {
    Command::new("git")
        .args(["rev-parse", "--short", "HEAD"])
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .output()
        .is_ok_and(|o| o.status.success())
}

#[test]
fn the_engine_says_which_build_it_is() {
    for flag in ["--version", "-V", "-v"] {
        let out = Command::new(env!("CARGO_BIN_EXE_cian-server"))
            .arg(flag)
            .output()
            .unwrap_or_else(|e| panic!("エンジンを起動できません: {e}"));
        assert!(out.status.success(), "{flag} が失敗しました");
        let line = String::from_utf8_lossy(&out.stdout).trim().to_string();
        let commit = line
            .strip_prefix(concat!("cian ", env!("CARGO_PKG_VERSION"), " ("))
            .and_then(|rest| rest.strip_suffix(')'))
            .unwrap_or_else(|| panic!("{flag} の答えが「cian 版 (commit)」の形ではありません: {line}"));
        if in_a_git_repo() {
            assert!(
                commit.len() >= 4 && commit.chars().all(|c| c.is_ascii_hexdigit()),
                "{flag} の答えに git の SHA がありません: {line}"
            );
        }
    }
}
