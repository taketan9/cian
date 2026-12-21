//! 入力されたパスの ~ と環境変数を展開する。

use crate::*;

pub(super) fn expand_path(input: &str) -> PathBuf {
    let mut out = String::with_capacity(input.len());
    let b: Vec<char> = input.chars().collect();
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            // %VAR% (Windows)
            '%' => {
                if let Some(end) = b[i + 1..].iter().position(|c| *c == '%') {
                    let name: String = b[i + 1..i + 1 + end].iter().collect();
                    if let Some(v) = std::env::var_os(&name) {
                        out.push_str(&v.to_string_lossy());
                        i += end + 2;
                        continue;
                    }
                }
                out.push('%');
                i += 1;
            }
            // $VAR and ${VAR} (Unix)
            '$' => {
                let (name, adv) = if b.get(i + 1) == Some(&'{') {
                    match b[i + 2..].iter().position(|c| *c == '}') {
                        Some(end) => (b[i + 2..i + 2 + end].iter().collect::<String>(), end + 3),
                        None => (String::new(), 1),
                    }
                } else {
                    let end = b[i + 1..]
                        .iter()
                        .position(|c| !c.is_alphanumeric() && *c != '_')
                        .unwrap_or(b.len() - i - 1);
                    (b[i + 1..i + 1 + end].iter().collect::<String>(), end + 1)
                };
                match (name.is_empty(), std::env::var_os(&name)) {
                    (false, Some(v)) => {
                        out.push_str(&v.to_string_lossy());
                        i += adv;
                    }
                    _ => {
                        out.push('$');
                        i += 1;
                    }
                }
            }
            c => {
                out.push(c);
                i += 1;
            }
        }
    }
    // Quotes survive copy-paste from shells and Explorer; strip a matched pair.
    let t = out.trim();
    let unquoted = |q: char| t.strip_prefix(q).and_then(|x| x.strip_suffix(q));
    let t = unquoted('"').or_else(|| unquoted('\'')).unwrap_or(t);
    expand_tilde(Path::new(t))
}

pub(super) fn expand_tilde(p: &Path) -> PathBuf {
    if let Some(s) = p.to_str() {
        if let Some(rest) = s.strip_prefix("~/") {
            if let Some(home) = home_dir() {
                return home.join(rest);
            }
        }
        if s == "~" {
            if let Some(home) = home_dir() {
                return home;
            }
        }
    }
    p.to_path_buf()
}
