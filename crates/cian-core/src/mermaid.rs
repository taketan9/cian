//! 文書の ```mermaid の囲みを取り出し、ブラウザが図を描けるページに変換する。
//! 両前端が `:mermaid` を同じ意味で扱えるように、取り出しとページの生成を mermaid.rs にまとめている。

/// `source` から ```mermaid の囲みの中身を1つずつ取り出して返す。
pub fn extract_blocks(source: &[String]) -> Vec<String> {
    let mut blocks = Vec::new();
    let mut i = 0;
    while i < source.len() {
        let t = source[i].trim_start();
        let is_mermaid_fence = (t.starts_with("```") || t.starts_with("~~~"))
            && t.trim_start_matches(['`', '~']).trim().eq_ignore_ascii_case("mermaid");
        if is_mermaid_fence {
            i += 1;
            let mut body = String::new();
            while i < source.len()
                && !(source[i].trim_start().starts_with("```") || source[i].trim_start().starts_with("~~~"))
            {
                body.push_str(&source[i]);
                body.push('\n');
                i += 1;
            }
            i += 1; // 閉じる側の ``` を読み飛ばす
            if !body.trim().is_empty() {
                blocks.push(body);
            }
        } else {
            i += 1;
        }
    }
    blocks
}

/// 取り出した図を、単独で開けるページに埋め込んで返す。
/// `script` は mermaid を読み込む要素で、ページの隣に置いたコピーか CDN を指す。
pub fn page(blocks: &[String], script: &str) -> String {
    let escape = |s: &str| s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;");
    let mut body = String::new();
    for b in blocks {
        body.push_str("<pre class=\"mermaid\">\n");
        body.push_str(&escape(b));
        body.push_str("</pre>\n");
    }
    format!(
        "<!doctype html><html><head><meta charset=\"utf-8\"><title>cian — mermaid</title>\
<style>body{{background:#0f1116;color:#cdd0d8;font-family:system-ui,sans-serif;margin:0;padding:20px}}\
h3{{margin:0 0 12px;font-weight:600}}\
.mermaid{{background:#fff;border-radius:10px;padding:16px;margin:16px 0;overflow:auto}}</style>\
</head><body><h3>cian — mermaid</h3>{body}{script}</body></html>"
    )
}
