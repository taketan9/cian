//! AI の返事から、コマンド・コミットメッセージ・長さを抑えた文を取り出す純粋な関数を置く。

/// AI が返したシェルのコマンドを整える。``` の行と前後の「`」を外し、空でない最初の行を返す。
/// AI が後ろに説明の文を足す場合があるため、2行目以降は使わない。
pub(crate) fn clean_ai_command(raw: &str) -> String {
    for line in raw.lines() {
        let t = line.trim();
        if t.is_empty() || t.starts_with("```") {
            continue;
        }
        return t.trim_matches('`').trim().to_string();
    }
    String::new()
}

/// AI が書いたコミットメッセージから、囲みの ``` と前後の空行を外す。AI が全体を ``` で囲む場合があるためである。
pub(crate) fn clean_ai_commit_message(raw: &str) -> String {
    let mut lines: Vec<&str> = raw.lines().collect();
    // 先頭が ``` の行なら、先頭の行と、最後の ``` から後ろを外す。
    if lines.first().map(|l| l.trim_start().starts_with("```")).unwrap_or(false) {
        lines.remove(0);
        if let Some(pos) = lines.iter().rposition(|l| l.trim() == "```") {
            lines.truncate(pos);
        }
    }
    let text = lines.join("\n");
    text.trim().to_string()
}

/// 差分を `max_bytes` 程度までに切る。行の切れ目で切り、切った場合は末尾に印を足す。AI に送る量を抑えるためである。
pub(crate) fn truncate_diff_for_ai(diff: &str, max_bytes: usize) -> String {
    if diff.len() <= max_bytes {
        return diff.to_string();
    }
    let mut out = String::with_capacity(max_bytes + 64);
    for line in diff.lines() {
        if out.len() + line.len() + 1 > max_bytes {
            break;
        }
        out.push_str(line);
        out.push('\n');
    }
    out.push_str("\n[diff truncated — summarise from what is shown above]\n");
    out
}

/// 文を `max_bytes` 程度までに切り、切った場合は末尾に印を足す。
/// 行の切れ目で切る。1行だけで上限を超える場合は、字の切れ目で切る。
pub(crate) fn truncate_text_for_ai(text: &str, max_bytes: usize) -> String {
    if text.len() <= max_bytes {
        return text.to_string();
    }
    let mut out = String::with_capacity(max_bytes + 64);
    for line in text.lines() {
        if out.len() + line.len() + 1 > max_bytes {
            // 1行目だけで上限を超える場合は、字の途中で切れない位置までを取る。
            if out.is_empty() {
                let mut end = max_bytes.min(line.len());
                while end > 0 && !line.is_char_boundary(end) {
                    end -= 1;
                }
                out.push_str(&line[..end]);
            }
            break;
        }
        out.push_str(line);
        out.push('\n');
    }
    out.push_str("\n[truncated — summarise from what is shown above]\n");
    out
}
