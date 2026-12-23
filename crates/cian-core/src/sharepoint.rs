//! SharePoint のアドレスを、Windows が WebDAV（WebClient サービス）で開ける UNC パスに変える。
//! cian は SharePoint に認証せず、サインインはブラウザが行う（[`hint`]）。変換の規則は、crmaine の `todo_scan.py` と同じである。

/// `https://host/rest` を `(host, rest)` に分ける。SharePoint の URL でなければ `("", "")` を返す。
/// 場所は形ごとに、パスそのもの・`/:x:/r/` の後・フォルダを開いたときのクエリの `id`・`Forms/AllItems.aspx` の手前にある。
fn split(url: &str) -> (String, String) {
    let t = url.trim();
    let Some(rest) = t.strip_prefix("https://").or_else(|| t.strip_prefix("HTTPS://")) else {
        return (String::new(), String::new());
    };
    let Some(slash) = rest.find('/') else { return (String::new(), String::new()) };
    let host = rest[..slash].to_string();
    let after = &rest[slash + 1..];
    let (body, query) = match after.find('?') {
        Some(i) => (&after[..i], &after[i + 1..]),
        None => (after, ""),
    };
    let body = body.split('#').next().unwrap_or(body);

    // クエリが場所を持つ場合は、クエリを使う。ブラウザで開いたフォルダは、`id` に本当のパスを持つためである。
    for (k, v) in query.split('&').filter_map(|kv| kv.split_once('=')) {
        let k = k.to_ascii_lowercase();
        if !matches!(k.as_str(), "id" | "rootfolder" | "viewpath") {
            continue;
        }
        let v = decode(v);
        if v.starts_with('/') {
            return (host, v.trim_matches('/').to_string());
        }
    }

    // `/:x:/r/…` の文字は種類（x=Excel・w=Word・f=フォルダ）で、`r` は本当のパスが続く印である。
    // `:` は削る。Windows のパスは `:` を含めず、残すと、権限の不足のように見えるエラーになるためである。
    let body = strip_prefix_marker(body);
    let body = decode(body);
    let parts: Vec<&str> = body.split('/').filter(|x| !x.is_empty()).collect();
    // `…/Forms/AllItems.aspx` はライブラリの入口のページのため、ライブラリそのものを場所とする。
    let parts = if parts.len() >= 2
        && parts[parts.len() - 2].eq_ignore_ascii_case("forms")
        && parts[parts.len() - 1].to_ascii_lowercase().ends_with(".aspx")
    {
        &parts[..parts.len() - 2]
    } else {
        &parts[..]
    };
    (host, parts.join("/"))
}

/// 先頭の `:x:/r/` を削る（貼り付けで `:` が欠けた `:x/r/` も削る）。
fn strip_prefix_marker(body: &str) -> &str {
    let Some(b) = body.strip_prefix(':') else { return body };
    let mut it = b.char_indices();
    let Some((_, c)) = it.next() else { return body };
    if !c.is_ascii_alphabetic() {
        return body;
    }
    // `:x:/r/` と、`:` が1つ欠けた `:x/r/` を受ける。2つ目の `:` は無くてもよく、`r` の前の `/` は必要である。
    let after = &b[c.len_utf8()..];
    let after = after.strip_prefix(':').unwrap_or(after);
    let Some(after) = after.strip_prefix('/') else { return body };
    match after.strip_prefix("r/").or_else(|| after.strip_prefix("R/")) {
        Some(rest) => rest,
        None => body,
    }
}

/// パーセントの符号を、バイトに戻してから UTF-8 として読む。
/// `%E5%8B%A4` は3つの符号で1文字のため、1文字ずつ戻すと文字化けする。
fn decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let (Some(h), Some(l)) = (hex(b[i + 1]), hex(b[i + 2])) {
                out.push(h * 16 + l);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex(c: u8) -> Option<u8> {
    match c {
        b'0'..=b'9' => Some(c - b'0'),
        b'a'..=b'f' => Some(c - b'a' + 10),
        b'A'..=b'F' => Some(c - b'A' + 10),
        _ => None,
    }
}

/// SharePoint の URL を WebDAV の UNC パスに変える。ほかの値は変えずに返す。
/// 呼び出し側は、設定したパスを種類を確かめずに渡せる。
pub fn to_unc(path: &str) -> String {
    let (host, rest) = split(path);
    if host.is_empty() {
        return path.trim().to_string();
    }
    format!("\\\\{host}@SSL\\DavWWWRoot\\{}", rest.replace('/', "\\"))
}

/// URL がパスに変えられない理由を返す。変えられる場合は `None` を返す。
/// 読む前に断り、利用者にどの URL をコピーし直せばよいかを伝えるためである。
pub fn refuse(url: &str) -> Option<String> {
    let (host, rest) = split(url);
    if host.is_empty() {
        return None;
    }
    let body = url.split('?').next().unwrap_or(url);
    let head = body
        .strip_prefix("https://")
        .and_then(|r| r.find('/').map(|i| &r[i + 1..]))
        .unwrap_or("");
    // `/:x:/s/…` は場所ではなく、共有のトークンである。`strip_prefix_marker` は `/r/` の場合だけ削るため、`/:x:/s/` は残る。
    // トークンからはファイルの場所が分からない。推測すると、別の人の文書を開く危険がある。
    let a_token = head.starts_with(':') && strip_prefix_marker(head) == head;
    let what = if a_token {
        "共有リンク（`/:x:/s/…` の形）"
    } else if rest.is_empty() {
        "サイトの入口だけ"
    } else if rest.to_ascii_lowercase().ends_with(".aspx") {
        "ページ（.aspx）の URL"
    } else {
        return None;
    };
    Some(format!(
        "このリンクにはファイルの場所が含まれていません（{what}）。\
         資料を開き、アドレス欄の URL をコピーしてください\
         （`/sites/.../資料.xlsx` のように、途中にフォルダの名前が入る形です）"
    ))
}

/// パスは正しいのに開けない場合に、利用者が行う手順を返す。手順は crmaine の案内と同じである。
/// 呼び出し側は、開けなかったパスの後ろに続けて表示する。
pub fn hint() -> &'static str {
    "（Windows が SharePoint にサインインしていない可能性があります。\
     サインインの状態は、サインアウトや再起動で失われます。\
     ① Edge で資料のフォルダを開きます \
     ② 開いたタブを Internet Explorer モードで再読み込みします\
     （「Edge で表示してください」と表示されれば、サインインは成功しています）\
     ③ エクスプローラーのアドレス欄に同じパスを入力して開きます。\
     開けない場合は、「WebClient」サービスが動いているかを確認してください）"
}

#[cfg(test)]
mod tests {
    use super::*;

    /// ブラウザのアドレス欄からコピーした、普通の形の URL を確かめる。
    #[test]
    fn an_address_bar_url_becomes_a_path() {
        assert_eq!(
            to_unc("https://jri.sharepoint.com/sites/Team/Shared Documents/勤怠.xlsx"),
            r"\\jri.sharepoint.com@SSL\DavWWWRoot\sites\Team\Shared Documents\勤怠.xlsx"
        );
    }

    /// パーセントの符号を文字に戻すことと、Office Online が付けるクエリを除くことを確かめる。
    #[test]
    fn the_escapes_and_the_query_come_off() {
        assert_eq!(
            to_unc("https://x.sharepoint.com/sites/T/Shared%20Documents/a.xlsx?web=1&e=abc"),
            r"\\x.sharepoint.com@SSL\DavWWWRoot\sites\T\Shared Documents\a.xlsx"
        );
    }

    /// フォルダを開いたときの形を確かめる。見えるパスは表示用のページで、本当のパスは `id` にある。
    /// `id` を見ないと、存在しない `…\Forms\AllItems.aspx` を返す。
    #[test]
    fn a_folder_url_keeps_its_id_rather_than_the_view_page() {
        assert_eq!(
            to_unc("https://x.sharepoint.com/sites/T/Docs/Forms/AllItems.aspx?id=%2Fsites%2FT%2FDocs%2F2026&viewid=1"),
            r"\\x.sharepoint.com@SSL\DavWWWRoot\sites\T\Docs\2026"
        );
    }

    /// `id` が無い場合は、入口のページをライブラリそのものとして扱うことを確かめる。
    #[test]
    fn the_library_front_door_means_the_library() {
        assert_eq!(
            to_unc("https://x.sharepoint.com/sites/T/Docs/Forms/AllItems.aspx"),
            r"\\x.sharepoint.com@SSL\DavWWWRoot\sites\T\Docs"
        );
    }

    /// `/:x:/r/…` が本当のパスを持つことと、`:` を削ることを確かめる。Windows のパスは `:` を含めないためである。
    #[test]
    fn the_prefix_and_its_colons_are_dropped() {
        assert_eq!(
            to_unc("https://x.sharepoint.com/:x:/r/sites/T/Docs/a.xlsx?d=w1&csf=1"),
            r"\\x.sharepoint.com@SSL\DavWWWRoot\sites\T\Docs\a.xlsx"
        );
        assert!(!to_unc("https://x.sharepoint.com/:x:/r/sites/T/a.xlsx").contains(':'),
                "no colon may reach a Windows path — except the one in @SSL");
    }

    /// ほかの形の値を変えずに返すことを確かめる。呼び出し側は、設定したパスを種類を確かめずに渡せる。
    #[test]
    fn a_plain_path_is_left_alone() {
        for p in [r"C:\notes", "/home/me/notes", "~/notes", ""] {
            assert_eq!(to_unc(p), p);
        }
    }

    /// 共有リンクは場所を持たないため、試す前に断り、何をコピーすればよいかを伝えることを確かめる。
    /// トークンからパスを推測すると、別の人の文書を開く危険がある。
    #[test]
    fn a_share_link_is_refused_with_a_reason() {
        let said = refuse("https://x.sharepoint.com/:x:/s/Team/EQ1a2b3c").unwrap();
        assert!(said.contains("共有リンク"), "{said}");
        assert!(said.contains("アドレス欄"), "and says what to copy: {said}");
        assert!(refuse("https://x.sharepoint.com/sites/T/Docs/a.xlsx").is_none());
        assert!(refuse(r"C:\notes").is_none(), "not a SharePoint URL at all");
    }
}
