//! 端末の画面に出たパスワードの入力要求を見つけ、`init.lua` に設定したパスワードを入力するための判定を行う。
//! OpenSSH は端末からパスワードを読むので、両前端は画面を監視して入力する。規則を両前端で共用するため cian-core に置く。

use std::time::Duration;

/// パスワードの入力要求を監視する時間の上限である。
/// 名前解決と接続が遅い場合も間に合い、パスワードを送れる状態が長く続かない長さにしている。
pub const AUTH_WINDOW: Duration = Duration::from_secs(20);

/// 画面の最後の空でない行が、パスワードの入力要求かを返す。ログの途中に出た「password」の語は、入力要求とみなさない。
/// ホスト鍵の確認（yes/no・fingerprint）もコロンで終わるが、利用者が答えるため false を返す。
pub fn looks_like_password_prompt(screen: &str) -> bool {
    let Some(last) = screen.lines().map(|l| l.trim_end()).rfind(|l| !l.is_empty()) else {
        return false;
    };
    let l = last.to_lowercase();
    if l.contains("yes/no") || l.contains("fingerprint") {
        return false;
    }
    (l.contains("password") || l.contains("passphrase")) && l.trim_end().ends_with(':')
}

/// ホストへ対話の接続を開く `ssh` のコマンドを返す。
/// 両前端がポートの指定を同じ形で組み立てるため、cian-core に置く。
pub fn ssh_command(user: &str, host: &str, port: Option<u16>) -> String {
    match port {
        Some(p) if p != 22 => format!("ssh {user}@{host} -p {p}"),
        _ => format!("ssh {user}@{host}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // パスワードの入力要求の判定と、`ssh` のコマンドの組み立てを確かめる。
    #[test]
    fn a_password_prompt_is_recognised_only_at_the_end_of_the_screen() {
        assert!(looks_like_password_prompt("root@10.0.2.31's password:"));
        assert!(looks_like_password_prompt("Password:"));
        assert!(looks_like_password_prompt("Enter passphrase for key '/x/id_ed25519':"));
        // 末尾の空行は無視する。
        assert!(looks_like_password_prompt("Password:\n\n  \n"));
    }

    #[test]
    fn things_that_must_not_be_mistaken_for_a_password_prompt() {
        // 出力の途中に出た「password」の語は、入力要求として扱わない。
        assert!(!looks_like_password_prompt("password rotation done\n$ "));
        assert!(!looks_like_password_prompt("Failed password for root\n$ "));
        assert!(!looks_like_password_prompt("password: hunter2\n$ "));
        // ホスト鍵の確認はコロンで終わるが、利用者が答えるため入力要求として扱わない。
        assert!(!looks_like_password_prompt(
            "The authenticity of host 'x' can't be established.\n\
             ED25519 key fingerprint is SHA256:abc.\n\
             Are you sure you want to continue connecting (yes/no)?:"
        ));
        assert!(!looks_like_password_prompt(""));
        assert!(!looks_like_password_prompt("$ "));
    }

    #[test]
    fn the_port_is_only_written_when_it_is_not_the_default() {
        assert_eq!(ssh_command("t", "h", None), "ssh t@h");
        assert_eq!(ssh_command("t", "h", Some(22)), "ssh t@h");
        assert_eq!(ssh_command("t", "h", Some(2222)), "ssh t@h -p 2222");
    }
}
