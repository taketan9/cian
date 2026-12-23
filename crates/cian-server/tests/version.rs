//! エンジンが `--version` に、版と commit を答えることを確かめる。
//! 答えないと、`--version` が開く場所のパスとして扱われて起動に失敗し、どのビルドかを確かめられない。

use std::process::Command;

#[test]
fn the_engine_says_which_build_it_is() {
    for flag in ["--version", "-V", "-v"] {
        let out = Command::new(env!("CARGO_BIN_EXE_cian-server"))
            .arg(flag)
            .output()
            .unwrap_or_else(|e| panic!("エンジンを起動できません: {e}"));
        assert!(out.status.success(), "{flag} が失敗しました");
        let line = String::from_utf8_lossy(&out.stdout).trim().to_string();
        assert!(line.starts_with("cian "), "{flag} の答えが版で始まりません: {line}");
        assert!(
            line.contains('(') && line.ends_with(')'),
            "{flag} の答えに git の SHA がありません: {line}"
        );
    }
}
