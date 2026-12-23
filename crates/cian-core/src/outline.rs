//! ファイルの見出し・関数・章を、構文解析ではなく正規表現で探してアウトラインを作る。
//! 入れ子の深さは `##` のような印か行頭の字下げで決め、同じ一覧を折りたたみにも使う。

use std::path::Path;

use regex::Regex;

/// エントリの種類である。一覧で、種類ごとに色を分けて表示するために使う。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// 文書の見出しなど、文章の範囲に名前を付けるものである。
    Heading,
    /// 型・クラス・モジュール・名前空間など、ほかのエントリを含むものである。
    Type,
    /// 関数・メソッド・プロシージャ・make のターゲットである。
    Function,
    /// 設定の章・ラベル・SQL の文など、中にほかのエントリを含まないものである。
    Section,
}

/// アウトラインの1つのエントリである。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    /// エントリが始まる行の番号（0 始まり）である。
    pub line: usize,
    /// 深さ（0 が最も外側）である。一覧の字下げと、折りたたむ範囲を決める。
    pub level: usize,
    /// 一覧に表示する文である。行の前後の空白を除き、`##` のような記号は残す。
    /// `### Details` と `## Notes` が並ぶ一覧で、見出しの段の違いが分かるようにするためである。
    pub text: String,
    pub kind: Kind,
}

/// 行を見分ける正規表現と、見分けた行の種類を組にした規則である。
struct Rule {
    re: Regex,
    kind: Kind,
    /// true の場合は、深さを字下げではなく、正規表現の1つ目の組の長さで決める。
    /// Markdown の `#` のように、見出しが字下げされない書式で使う。
    level_from_capture: bool,
}

fn rule(pat: &str, kind: Kind) -> Rule {
    Rule { re: Regex::new(pat).expect("built-in outline pattern"), kind, level_from_capture: false }
}

/// `path` の拡張子から、アウトラインの規則を選んで返す。
/// 規則は呼ぶたびに作る。小さな正規表現を作る時間は、走査するファイルを読む時間よりずっと短いためである。
fn rules(path: &Path) -> Vec<Rule> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(|e| e.to_lowercase())
        .unwrap_or_default();
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("").to_lowercase();

    match ext.as_str() {
        "md" | "markdown" | "mdown" => vec![Rule {
            re: Regex::new(r"^(#{1,6})\s+\S").unwrap(),
            kind: Kind::Heading,
            level_from_capture: true,
        }],
        "rs" => vec![
            rule(r"^\s*(?:pub(?:\([^)]*\))?\s+)?(?:default\s+)?(?:unsafe\s+)?(?:impl|trait|struct|enum|union|mod)\b", Kind::Type),
            rule(r"^\s*(?:pub(?:\([^)]*\))?\s+)?(?:default\s+)?(?:const\s+)?(?:async\s+)?(?:unsafe\s+)?(?:extern\s+\S+\s+)?fn\s+\w", Kind::Function),
            rule(r"^\s*macro_rules!\s+\w", Kind::Function),
        ],
        "py" | "pyw" => vec![
            rule(r"^\s*class\s+\w", Kind::Type),
            rule(r"^\s*(?:async\s+)?def\s+\w", Kind::Function),
        ],
        "js" | "mjs" | "cjs" | "jsx" | "ts" | "tsx" => vec![
            rule(r"^\s*(?:export\s+)?(?:default\s+)?(?:abstract\s+)?(?:class|interface|enum|type)\s+\w", Kind::Type),
            rule(r"^\s*(?:export\s+)?(?:default\s+)?(?:async\s+)?function\s*\*?\s*\w", Kind::Function),
            // `const handler = (…) => {` と、クラスの中のメソッドの省略形を見分ける。
            rule(r"^\s*(?:export\s+)?(?:const|let|var)\s+\w+\s*(?::[^=]+)?=\s*(?:async\s+)?(?:function\b|\(|\w+\s*=>)", Kind::Function),
            rule(r"^\s{2,}(?:public|private|protected|static|async|get|set)?\s*\w+\s*\([^;]*\)\s*\{\s*$", Kind::Function),
        ],
        "java" | "cs" | "kt" | "scala" | "groovy" => vec![
            rule(r"^\s*(?:public|private|protected|internal)?\s*(?:static\s+)?(?:final\s+|abstract\s+|sealed\s+|data\s+)*(?:class|interface|enum|record|object|trait)\s+\w", Kind::Type),
            rule(r"^\s+(?:public|private|protected|internal|fun|def)[^;=]*\([^;]*\)\s*(?:\{|throws|:)", Kind::Function),
        ],
        "c" | "h" | "cpp" | "cc" | "cxx" | "hpp" | "hh" => vec![
            rule(r"^\s*(?:typedef\s+)?(?:struct|union|enum|class|namespace)\s+\w", Kind::Type),
            // 宣言ではなく定義だけを見つけるため、`;` で終わる行を除く。
            rule(r"^[A-Za-z_][\w \t\*&:<>,]*\**\s*\w+\s*\([^;]*\)\s*(?:const\s*)?\{?\s*$", Kind::Function),
            rule(r"^\s*#\s*(?:define|pragma\s+mark)\s+\w", Kind::Section),
        ],
        "sh" | "bash" | "ksh" | "zsh" => vec![
            rule(r"^\s*(?:function\s+)?\w[\w\-]*\s*\(\s*\)\s*\{?", Kind::Function),
            rule(r"^\s*function\s+\w[\w\-]*\s*\{?", Kind::Function),
            // 長いシェルスクリプトは、`###` や `# ---` のコメントで区切られていることが多いため、章として扱う。
            rule(r"^#{2,}\s*\S|^#\s*-{3,}", Kind::Section),
        ],
        "sql" | "pks" | "pkb" | "prc" | "trg" => vec![
            rule(r"(?i)^\s*create\s+(?:or\s+replace\s+)?(?:package|procedure|function|trigger|view|table|index|type|materialized)\b", Kind::Type),
            rule(r"(?i)^\s*(?:alter|drop|truncate)\s+\w", Kind::Section),
            rule(r"(?i)^\s*(?:procedure|function)\s+\w", Kind::Function),
        ],
        "lua" => vec![
            rule(r"^\s*(?:local\s+)?function\s+[\w.:]+", Kind::Function),
            rule(r"^\s*(?:local\s+)?[\w.]+\s*=\s*function\b", Kind::Function),
        ],
        "yaml" | "yml" => vec![rule(r"^\s*[\w.\-]+:\s*$", Kind::Section)],
        "toml" | "ini" | "cfg" | "conf" | "properties" | "service" => {
            vec![rule(r"^\s*\[[^\]]+\]\s*$", Kind::Section)]
        }
        "html" | "htm" | "xhtml" | "jsp" | "vue" | "svg" | "xml" => {
            vec![rule(r"(?i)^\s*<(?:h[1-6]|section|article|head|body|template|script|style)\b", Kind::Section)]
        }
        "css" | "scss" | "less" => vec![rule(r"^\s*[.#@\w\[][^{;]*\{\s*$", Kind::Section)],
        "go" => vec![
            rule(r"^\s*type\s+\w", Kind::Type),
            rule(r"^\s*func\s+", Kind::Function),
        ],
        "rb" => vec![
            rule(r"^\s*(?:class|module)\s+\w", Kind::Type),
            rule(r"^\s*def\s+\w", Kind::Function),
        ],
        "ps1" | "psm1" => vec![rule(r"(?i)^\s*function\s+[\w\-]+", Kind::Function)],
        "bat" | "cmd" => vec![rule(r"^\s*:\w", Kind::Section)],
        "mk" | "mak" => vec![rule(r"^[\w./$(){}%\-]+\s*:(?:[^=]|$)", Kind::Section)],
        _ => {
            // 拡張子の無いファイルのうち、アウトラインを作る価値のあるものを選ぶ。
            if name == "makefile" || name == "gnumakefile" {
                vec![rule(r"^[\w./$(){}%\-]+\s*:(?:[^=]|$)", Kind::Section)]
            } else {
                Vec::new()
            }
        }
    }
}

/// `path` の種類の規則で、`lines` のアウトラインを作る。
/// 空の結果は「規則が無い種類のファイル」を表すため、呼ぶ側が規則の無いことを利用者に表示する。
pub fn outline(path: &Path, lines: &[String]) -> Vec<Item> {
    let rules = rules(path);
    if rules.is_empty() {
        return Vec::new();
    }
    let mut raw: Vec<(usize, usize, String, Kind)> = Vec::new();
    for (i, line) in lines.iter().enumerate() {
        // 1行につき最初に一致した規則だけを使う。後にある大まかな規則が、同じ行をもう一度エントリにしないためである。
        for r in &rules {
            let Some(caps) = r.re.captures(line) else { continue };
            let depth = if r.level_from_capture {
                caps.get(1).map(|m| m.len().saturating_sub(1)).unwrap_or(0)
            } else {
                indent_of(line)
            };
            raw.push((i, depth, line.trim().to_string(), r.kind));
            break;
        }
    }
    // 字下げの桁数を、実際に現れた深さの順に 0・1・2… の段に直す。
    // 8桁で字下げしたファイルでも、アウトラインがパネルの外まで字下げされないためである。
    let mut depths: Vec<usize> = raw.iter().map(|(_, d, _, _)| *d).collect();
    depths.sort_unstable();
    depths.dedup();
    raw.into_iter()
        .map(|(line, depth, text, kind)| Item {
            line,
            level: depths.iter().position(|d| *d == depth).unwrap_or(0),
            text,
            kind,
        })
        .collect()
}

fn indent_of(line: &str) -> usize {
    line.chars().take_while(|c| *c == ' ' || *c == '\t').map(|c| if c == '\t' { 4 } else { 1 }).sum()
}

/// エントリの範囲を、エントリの行から、同じか浅い段の次のエントリの前の行まで（末尾を含む）で返す。
/// 下に何も無い1行だけのエントリは、折りたたむ行が無いため `None` を返す。
pub fn extent(items: &[Item], idx: usize, total_lines: usize) -> Option<(usize, usize)> {
    let item = items.get(idx)?;
    let end = items[idx + 1..]
        .iter()
        .find(|n| n.level <= item.level)
        .map(|n| n.line.saturating_sub(1))
        .unwrap_or(total_lines.saturating_sub(1));
    (end > item.line).then_some((item.line, end))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn on(name: &str, src: &str) -> Vec<Item> {
        let lines: Vec<String> = src.lines().map(str::to_string).collect();
        outline(&PathBuf::from(name), &lines)
    }
    fn texts(items: &[Item]) -> Vec<&str> {
        items.iter().map(|i| i.text.as_str()).collect()
    }

    #[test]
    fn markdown_nests_by_hashes() {
        let items = on("doc.md", "# Top\nprose\n## Second\n### Third\n#not a heading\n## Back\n");
        assert_eq!(texts(&items), ["# Top", "## Second", "### Third", "## Back"]);
        assert_eq!(items.iter().map(|i| i.level).collect::<Vec<_>>(), [0, 1, 2, 1]);
    }

    #[test]
    fn rust_separates_types_from_functions() {
        let items = on(
            "a.rs",
            "use std::io;\nstruct Config {\n    field: u8,\n}\npub async fn run() {}\n    fn helper() {}\n// fn commented() {}\n",
        );
        assert_eq!(texts(&items), ["struct Config {", "pub async fn run() {}", "fn helper() {}"]);
        assert_eq!(items[0].kind, Kind::Type);
        assert_eq!(items[1].kind, Kind::Function);
        // 字下げした行が、1段深くなることを確かめる。
        assert!(items[2].level > items[1].level);
    }

    /// シェルの関数の2つの書き方と、長いスクリプトを区切る `###` のコメントを、エントリにすることを確かめる。
    #[test]
    fn shell_finds_both_function_forms_and_banners() {
        let items = on(
            "run.sh",
            "#!/bin/sh\n### setup\nmain() {\n  echo hi\n}\nfunction cleanup {\n  :\n}\nVAR=1\n",
        );
        assert_eq!(texts(&items), ["### setup", "main() {", "function cleanup {"]);
    }

    #[test]
    fn sql_finds_the_statements_that_name_things() {
        let items = on(
            "p.sql",
            "-- header\nCREATE OR REPLACE PACKAGE BODY pkg AS\n  PROCEDURE do_it IS\n  BEGIN\n    NULL;\n  END;\nEND;\nalter table t add x;\n",
        );
        assert_eq!(
            texts(&items),
            ["CREATE OR REPLACE PACKAGE BODY pkg AS", "PROCEDURE do_it IS", "alter table t add x;"],
        );
    }

    #[test]
    fn a_file_type_with_no_rules_says_so_by_being_empty() {
        assert!(on("notes.txt", "anything\nat all\n").is_empty());
        assert!(on("no-extension", "x\n").is_empty());
        // 拡張子が無くても、Makefile にはアウトラインを作る。
        assert_eq!(texts(&on("Makefile", "all: build\n\tgo build\nCFLAGS = -g\n")), ["all: build"]);
    }

    /// 折りたたみの範囲が、同じか浅い段の次のエントリの前で終わることを確かめる。
    /// 「この章を畳む」がファイル全体ではなく章だけを畳むためである。
    #[test]
    fn an_entry_extends_to_the_next_one_at_its_level() {
        let items = on("d.md", "# One\na\n## Under\nb\nc\n# Two\nd\n");
        let total = 7;
        assert_eq!(extent(&items, 0, total), Some((0, 4)), "# One holds ## Under");
        assert_eq!(extent(&items, 1, total), Some((2, 4)), "## Under stops at # Two");
        assert_eq!(extent(&items, 2, total), Some((5, 6)), "the last runs to the end");

        // 下に何も無いエントリは、折りたたむ範囲を返さない。
        let flat = on("e.md", "# One\n# Two\n");
        assert_eq!(extent(&flat, 0, 2), None);
    }
}
