//! cian がモデルに渡す指示の文を1か所に置く。両方の前端が同じ指示の文を使うためである。
//! 指示の文は改行を含む raw 文字列で書く。人が読んで正しさを判断できるよう、`\` で行をつながない。





/// シェルが動いている場所（`target`）で実行する、1行のコマンドを書かせる指示の文を作る。
/// コマンド1つで済まない依頼をモデルが断る条件を含める。依頼の一部しか満たさないコマンドを、利用者が依頼どおりと思って実行するためである。
pub fn cmd(target: &str) -> String {
    format!(
        r#"Translate the user's request into ONE command line to run in {target}.

The command is pasted into that shell exactly as written and run there, so:
- Do NOT wrap it in `ssh` and do NOT add a hostname or any login/connection step — the shell is already at the right place.
- Do NOT `cd` somewhere else; it already runs where it runs.
- Use the command style and flags native to that system, and quote paths with spaces the way that shell quotes them.
- Output ONLY the command — no explanation, no markdown, no code fences, no leading prompt character.

The directory listing is there so you can use the real names. Prefer naming files over a wildcard when the listing shows you exactly which ones are meant.

**A remote pane is not the shell's disk.** When the pane is a remote listing over SFTP, the shell is still wherever it is — usually the local machine — so a command naming those files would run against paths that are not there. If the task is about the pane's files and the shell cannot reach them, refuse and say which two machines are involved.

**Two refusals, and they matter more than being helpful.** If the task cannot be done as one command line, answer with a single line beginning `# ` that says so in one sentence — do not invent a command that half does it. And never fold a destructive step (delete, overwrite, force-push, reset --hard) into a command that was asked to do something else; if deleting is what was asked for, write it plainly and alone so it can be read before it is run."#
    )
}

/// ステージした差分からコミットのメッセージを書かせる指示の文である。
pub const COMMIT: &str = r#"You write a git commit message for the given staged diff. Use the Conventional Commits style: a concise subject line under ~70 characters (an optional type prefix like feat:/fix:/refactor: is fine), then a blank line and a short body of bullet points explaining WHY, only if it adds something. Output ONLY the commit message — no code fences, no preamble."#;

/// シェルパネルで起きたエラーを説明させる指示の文を作る。直し方は OS で違うため、OS の名前を受け取る。
/// OS の名前は [`os_name`] で取る。両方の前端が同じ名前を渡すためである。
pub fn shell_error(os: &str) -> String {
    format!(
        "You explain shell/terminal errors for a developer on {os}. Given the recent terminal output, say plainly what went wrong and the most likely fix (a command or a change). If there is no error, say the output looks fine. Be concise; plain text, no markdown headings."
    )
}

/// モデルに伝える OS の名前を返す。名前は Windows・macOS・Linux の3つである。
/// 両方の前端が `os_name` を呼び、同じ名前を伝える。
pub fn os_name() -> &'static str {
    if cfg!(windows) {
        "Windows"
    } else if cfg!(target_os = "macos") {
        "macOS"
    } else {
        "Linux"
    }
}

/// ログファイルの末尾から、対処の要るエラーと警告を選び出させる指示の文である。
pub const LOG: &str = r#"You triage a log file for an operator (often RHEL/AIX or Oracle). From the tail below: list the errors and warnings that matter, each with its key line; note a rough timeline if the timestamps show one; then give the single most likely cause and the next thing to check. Ignore routine INFO noise. Be concise; plain text, no markdown headings."#;
