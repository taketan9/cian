//! 利用者のマクロ（`macro.lua` と `macro/*.lua`）を読む。主な種類はレイアウトで、シェルのペインを一度に分割して並べる。
//! 1つ目のペインは今いるシェルのペインで、後のペインは前のペインから `dir` の向き（right か down）に分割する。

use std::path::Path;

use mlua::{Lua, Table, Value};

/// マクロの1つを表す。通常はレイアウト（名前と、作るシェルのペイン）である。
/// 表に `run` 関数があればスクリプトマクロで、`panes` は空、`script` にファイルのソースを持つ。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Macro {
    pub name: String,
    pub panes: Vec<PaneStep>,
    /// レイアウトを作り終えた後に、全ペインへ同じ入力を同時に送る（シンクロ入力）かを持つ。
    pub sync: bool,
    /// レイアウトを作る前に、F12 と同じくシェルパネルを最大化するかを持つ。
    pub zoom: bool,
    /// スクリプトマクロの場合に、マクロを書いたファイルのソースを持つ。呼び出し側がソースを評価し直して `run` を呼ぶ。
    pub script: Option<String>,
}

impl Macro {
    /// レイアウトではなく、ファイルを操作するスクリプトマクロなら true を返す。
    pub fn is_script(&self) -> bool {
        self.script.is_some()
    }
}

/// レイアウトマクロの1つのペインを表す。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PaneStep {
    /// 元のペインから分割する向きである。1つ目のペインでは使わない。
    pub dir: Split,
    /// 分割する元のペインの番号（1 始まり、`panes` の順）である。`None` なら直前に作ったペインを使う。
    /// 番号を指定すると、ペイン1の右にペイン2、ペイン1の下にペイン3を置くような格子を作れる。
    pub from: Option<usize>,
    /// ペインで実行するコマンドである。cian が入力して Enter を送り、`steps` より先に実行する。
    pub cmd: Option<String>,
    /// `cmd` の後にペインで順に行う操作である。行の入力・秒数の待機・文字が表示されるまでの待機を並べ、
    /// ツールの中でのログイン（`sqlplus /nolog` → `connect …`）などに使う。
    pub steps: Vec<Step>,
    /// ペインの背景色である（`"#rrggbb"`・色の名前・`"r,g,b"`）。解釈は前端が行う。
    pub bg: Option<String>,
    /// ペインの出力を記録するログの保存先のディレクトリである。`None` なら記録しない。
    pub log: Option<String>,
    /// 分割した後に、分割の元のペインに残す大きさの割合（5〜95 の百分率）である。`None` なら半分ずつにする。
    /// 33 の後に 50 を指定すると、3等分の列を作れる。
    pub ratio: Option<u16>,
}

/// ペインの中で行う操作の1つを表す。Lua では文字列が `Send` になる。
/// 表は `{ send = }`・`{ wait = 秒 }`・`{ expect = "文字", timeout = 秒 }` のどれかである。
#[derive(Debug, Clone, PartialEq)]
pub enum Step {
    /// 1行を入力し、Enter を送る。
    Send(String),
    /// 次の操作の前に、指定した秒数だけ待つ。
    Wait(f64),
    /// ペインに `text` が表示されるまで待つ。大文字と小文字は区別せず、`timeout` 秒が過ぎたら次へ進む。
    /// パスワードの入力の要求など、表示を確かめてから次の行を送る場合に使う。
    Expect { text: String, timeout: f64 },
}

/// `expect` の待ち時間の既定（秒）である。過ぎたら次の操作へ進む。
const DEFAULT_EXPECT_TIMEOUT: f64 = 30.0;

/// 前のペインに対してペインを分割する向きを表す。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Split {
    /// 左右に並べる（縦の区切り線）。
    #[default]
    Right,
    /// 上下に並べる（横の区切り線）。
    Down,
}

impl Split {
    fn parse(s: &str) -> Self {
        match s.trim().to_lowercase().as_str() {
            "down" | "bottom" | "below" | "vertical" | "v" | "d" => Split::Down,
            _ => Split::Right,
        }
    }
}

/// `macro.lua` のファイルを読み、マクロの一覧に変換する。
pub fn load(path: &Path) -> Result<Vec<Macro>, String> {
    let src = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
    parse(&src)
}

/// マクロの一覧を返す Lua のソース `src` を評価し、マクロの一覧に変換する。
pub fn parse(src: &str) -> Result<Vec<Macro>, String> {
    let lua = Lua::new();
    let val: Value = lua
        .load(src)
        .set_name("macro.lua")
        .eval()
        .map_err(|e| e.to_string())?;
    let mut out = match val {
        // 1つのマクロ（{ name =, panes = }）か、マクロの一覧を受け付ける。
        // macro/ の下のファイルは1つのマクロを書き、macro.lua は一覧を書くためである。
        Value::Table(t) => {
            if t.contains_key("name").map_err(|e| e.to_string())? {
                vec![macro_from(&t)?]
            } else {
                let mut v = Vec::new();
                for m in t.sequence_values::<Table>() {
                    v.push(macro_from(&m.map_err(|e| e.to_string())?)?);
                }
                v
            }
        }
        Value::Nil => Vec::new(),
        other => return Err(format!("a macro file must return a table, got {}", other.type_name())),
    };
    // スクリプトマクロは実行のたびにファイルを評価し直すため、元のソースを持たせる。
    // `run` のクロージャは、`parse` の中の `Lua` より長く生きられないためである。
    for m in &mut out {
        if m.is_script() {
            m.script = Some(src.to_string());
        }
    }
    Ok(out)
}

fn macro_from(t: &Table) -> Result<Macro, String> {
    let name: String = t.get("name").map_err(|_| "a macro is missing its name".to_string())?;
    // `run` 関数があればスクリプトマクロとして扱い、`panes` を読まない。
    // `script` のソースは、後で `parse` が入れる。
    let is_script = matches!(t.get::<Value>("run"), Ok(Value::Function(_)));
    let sync = t.get::<Option<bool>>("sync").unwrap_or(None).unwrap_or(false);
    let zoom = t.get::<Option<bool>>("zoom").unwrap_or(None).unwrap_or(false);
    if is_script {
        return Ok(Macro { name, panes: Vec::new(), sync, zoom, script: Some(String::new()) });
    }
    let mut panes = Vec::new();
    if let Ok(Value::Table(pt)) = t.get::<Value>("panes") {
        for p in pt.clone().sequence_values::<Table>() {
            panes.push(pane_from(&p.map_err(|e| e.to_string())?)?);
        }
    }
    if panes.is_empty() {
        return Err(format!("macro {:?} has no panes (and no `run` function)", name));
    }
    Ok(Macro { name, panes, sync, zoom, script: None })
}

fn pane_from(t: &Table) -> Result<PaneStep, String> {
    let dir = t
        .get::<Option<String>>("dir")
        .unwrap_or(None)
        .map(|s| Split::parse(&s))
        .unwrap_or_default();
    let from = t.get::<Option<usize>>("from").unwrap_or(None).filter(|n| *n > 0);
    let cmd = t.get::<Option<String>>("cmd").unwrap_or(None).filter(|s| !s.is_empty());
    let bg = t.get::<Option<String>>("bg").unwrap_or(None).filter(|s| !s.is_empty());
    let log = t.get::<Option<String>>("log").unwrap_or(None).filter(|s| !s.is_empty());
    let ratio = t.get::<Option<u16>>("ratio").unwrap_or(None).map(|r| r.clamp(5, 95));
    let mut steps = Vec::new();
    if let Ok(Value::Table(st)) = t.get::<Value>("steps") {
        for s in st.sequence_values::<Value>() {
            if let Some(step) = step_from(s.map_err(|e| e.to_string())?)? {
                steps.push(step);
            }
        }
    }
    Ok(PaneStep { dir, from, cmd, steps, bg, log, ratio })
}

/// `steps` の1項目を読む。文字列なら `Send`、表なら `send`・`wait`・`expect` のどれかとして読む。
fn step_from(v: Value) -> Result<Option<Step>, String> {
    match v {
        Value::String(s) => {
            let line = s.to_str().map_err(|e| e.to_string())?.to_string();
            Ok(Some(Step::Send(line)))
        }
        Value::Table(t) => {
            if let Some(send) = t.get::<Option<String>>("send").map_err(|e| e.to_string())? {
                Ok(Some(Step::Send(send)))
            } else if let Some(secs) = t.get::<Option<f64>>("wait").map_err(|e| e.to_string())? {
                Ok(Some(Step::Wait(secs.max(0.0))))
            } else if let Some(text) = t.get::<Option<String>>("expect").map_err(|e| e.to_string())? {
                let timeout = t
                    .get::<Option<f64>>("timeout")
                    .map_err(|e| e.to_string())?
                    .filter(|s| *s > 0.0)
                    .unwrap_or(DEFAULT_EXPECT_TIMEOUT);
                Ok(Some(Step::Expect { text, timeout }))
            } else {
                Err("a step table needs one of `send`, `wait`, or `expect`".into())
            }
        }
        Value::Nil => Ok(None),
        other => Err(format!("a step must be a string or a table, got {}", other.type_name())),
    }
}

/// cian が読めるマクロをすべて返し、読めなかったファイルの理由も返す。`macro.lua` の後に `macro/*.lua` をファイル名の順に読む。
/// 読めないファイルがあっても、読めたマクロは返す。1つのエラーで残りのマクロが一覧から消えないためである。
pub fn load_all() -> (Vec<Macro>, Option<String>) {
    let mut macros = Vec::new();
    let mut errors: Vec<String> = Vec::new();

    if let Some(path) = crate::config_read_path("macro.lua").filter(|p| p.exists()) {
        match load(&path) {
            Ok(mut m) => macros.append(&mut m),
            Err(e) => errors.push(format!("macro.lua: {e}")),
        }
    }

    if let Some(dir) = crate::config_read_path("macro").filter(|p| p.is_dir()) {
        let mut files: Vec<std::path::PathBuf> = std::fs::read_dir(&dir)
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().and_then(|x| x.to_str()) == Some("lua"))
            // 言語別の参照用コピー（`Foo.en.lua`・`Foo.ja.lua`）は読まない。
            // 同梱の見本を設定ディレクトリに置いた場合に、同じマクロを二重に読むためである。
            .filter(|p| {
                let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
                !name.ends_with(".en.lua") && !name.ends_with(".ja.lua")
            })
            .collect();
        files.sort();
        for f in files {
            let label = f.file_name().and_then(|n| n.to_str()).unwrap_or("macro").to_string();
            match load(&f) {
                Ok(mut m) => macros.append(&mut m),
                Err(e) => errors.push(format!("{label}: {e}")),
            }
        }
    }

    let error = if errors.is_empty() { None } else { Some(errors.join("; ")) };
    (macros, error)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_a_layout_macro() {
        let src = r##"
            return {
              { name = "Prod", panes = {
                { cmd = "ssh admin@db", bg = "#402018", log = "~/logs" },
                { dir = "right", cmd = "ssh admin@app" },
                { dir = "down", steps = { "sqlplus /nolog", "connect u/p@db" } },
              }},
            }
        "##;
        let macros = parse(src).unwrap();
        assert_eq!(macros.len(), 1);
        let m = &macros[0];
        assert_eq!(m.name, "Prod");
        assert_eq!(m.panes.len(), 3);
        assert_eq!(m.panes[0].cmd.as_deref(), Some("ssh admin@db"));
        assert_eq!(m.panes[0].bg.as_deref(), Some("#402018"));
        assert_eq!(m.panes[0].log.as_deref(), Some("~/logs"));
        assert_eq!(m.panes[0].dir, Split::Right); // 1つ目のペインの既定の向きである
        assert_eq!(m.panes[1].dir, Split::Right);
        assert_eq!(m.panes[2].dir, Split::Down);
        assert_eq!(
            m.panes[2].steps,
            vec![Step::Send("sqlplus /nolog".into()), Step::Send("connect u/p@db".into())]
        );
    }

    #[test]
    fn ratio_parses_and_clamps() {
        let src = r#"return { { name = "g", panes = {
            { cmd = "a" },
            { from = 1, dir = "right", ratio = 33, cmd = "b" },
            { from = 1, dir = "down",  ratio = 200, cmd = "c" },
        } } }"#;
        let m = &parse(src).unwrap()[0];
        assert_eq!(m.panes[0].ratio, None);
        assert_eq!(m.panes[1].ratio, Some(33));
        assert_eq!(m.panes[2].ratio, Some(95), "clamped to 95");
    }

    #[test]
    fn shipped_grid6_macro_parses() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../examples/macro/Cgrid6.lua");
        if !path.exists() {
            eprintln!("example macro not found; skipping");
            return;
        }
        let ms = parse(&std::fs::read_to_string(&path).unwrap()).expect("Cgrid6.lua parses");
        let m = &ms[0];
        assert_eq!(m.panes.len(), 6, "six panes");
        assert!(!m.sync && m.zoom);
        assert_eq!(m.panes[0].from, None);
        // 3等分の割合では、2つの列の上のペインが 33% を残す。
        assert_eq!(m.panes[2].ratio, Some(33));
        assert_eq!(m.panes[3].ratio, Some(33));
        assert_eq!(m.panes[5].from, Some(4), "pane 6 splits off pane 4");
    }

    #[test]
    fn shipped_grid_macro_parses() {
        // 2×2 の SSH ログインの見本を読む。4つのペインを作り、シンクロ入力は無効で、
        // どのペインも expect と send の組でログインする。
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../examples/macro/Cgrid4.lua");
        if !path.exists() {
            eprintln!("example macro not found; skipping");
            return;
        }
        let src = std::fs::read_to_string(&path).unwrap();
        let ms = parse(&src).expect("Cgrid4.lua parses");
        let m = &ms[0];
        assert_eq!(m.panes.len(), 4, "four panes");
        assert!(!m.sync, "sync is off");
        assert!(m.zoom, "zoom is on");
        assert_eq!(m.panes[0].from, None, "pane 1 is the current shell");
        assert_eq!(m.panes[3].from, Some(2), "pane 4 splits off pane 2");
        let expected = ["ssh A@ABCserver", "ssh B@DEFserver", "ssh C@GHIserver", "ssh D@JKLserver"];
        for (p, want) in m.panes.iter().zip(expected) {
            assert_eq!(p.cmd.as_deref(), Some(want), "each pane sshes to its own host");
            assert!(matches!(p.steps.first(), Some(Step::Expect { .. })), "waits for the prompt");
            assert!(matches!(p.steps.last(), Some(Step::Send(_))), "sends the password");
        }
    }

    #[test]
    fn steps_can_wait_and_expect() {
        let src = r#"return { { name = "login", panes = { {
            cmd = "ssh admin@db",
            steps = {
              { expect = "password:", timeout = 15 },
              { send = "hunter2" },
              { wait = 2 },
              "sqlplus /nolog",
              { expect = "SQL>" },
            },
        } } } }"#;
        let m = &parse(src).unwrap()[0];
        assert_eq!(
            m.panes[0].steps,
            vec![
                Step::Expect { text: "password:".into(), timeout: 15.0 },
                Step::Send("hunter2".into()),
                Step::Wait(2.0),
                Step::Send("sqlplus /nolog".into()),
                Step::Expect { text: "SQL>".into(), timeout: 30.0 }, // default timeout
            ]
        );
    }

    #[test]
    fn a_step_table_without_a_verb_is_an_error() {
        assert!(parse(r#"return { { name = "x", panes = { { steps = { { foo = 1 } } } } } }"#).is_err());
    }

    #[test]
    fn direction_synonyms_and_defaults() {
        assert_eq!(Split::parse("down"), Split::Down);
        assert_eq!(Split::parse("BOTTOM"), Split::Down);
        assert_eq!(Split::parse("right"), Split::Right);
        assert_eq!(Split::parse("anything else"), Split::Right);
    }

    #[test]
    fn empty_and_nil_are_ok() {
        assert_eq!(parse("return {}").unwrap(), Vec::new());
        assert_eq!(parse("return nil").unwrap(), Vec::new());
    }

    #[test]
    fn a_macro_without_panes_is_an_error() {
        assert!(parse(r#"return { { name = "empty" } }"#).is_err());
    }

    #[test]
    fn a_non_table_return_is_an_error() {
        assert!(parse("return 7").is_err());
    }

    #[test]
    fn from_and_zoom_parse() {
        let m = &parse(
            r#"return { { name = "grid", zoom = true, panes = {
                { cmd = "a" },
                { from = 1, dir = "right", cmd = "b" },
                { from = 1, dir = "down", cmd = "c" },
            } } }"#,
        )
        .unwrap()[0];
        assert!(m.zoom);
        assert_eq!(m.panes[0].from, None, "first pane has no source");
        assert_eq!(m.panes[1].from, Some(1));
        assert_eq!(m.panes[2].from, Some(1));
    }

    #[test]
    fn sync_flag_parses() {
        let on = &parse(r#"return { { name = "x", sync = true, panes = { { cmd = "a" } } } }"#).unwrap()[0];
        assert!(on.sync);
        let off = &parse(r#"return { { name = "x", panes = { { cmd = "a" } } } }"#).unwrap()[0];
        assert!(!off.sync, "sync defaults to false");
    }

    #[test]
    fn a_single_macro_file_parses() {
        // macro/ の下のファイルの形である。一覧ではなく、1つのマクロを書く。
        let macros = parse(r#"return { name = "Solo", panes = { { cmd = "echo hi" } } }"#).unwrap();
        assert_eq!(macros.len(), 1);
        assert_eq!(macros[0].name, "Solo");
        assert_eq!(macros[0].panes.len(), 1);
    }
}
