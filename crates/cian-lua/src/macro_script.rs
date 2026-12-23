//! スクリプトマクロを実行する。マクロの `run` 関数が `cx` を受け取り、コピー・移動・圧縮・シェルの実行などを順に行う。
//! 操作は呼び出したスレッドで同期して実行し、終わった後に呼び出し側が [`Outcome`] をペインに反映する。

use crate::{glob_match, home_dir};
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use mlua::{Lua, Table, Value};

/// スクリプトマクロを実行するときに渡す、ファイルのペインの状態である。
pub struct Ctx {
    /// アクティブなペインのディレクトリである。マクロの作業ディレクトリになる。
    pub dir: PathBuf,
    /// 反対側のペインのディレクトリである（コピーや移動の行き先に使う）。
    pub other: PathBuf,
    /// マークした項目である。マークが無ければカーソルの項目になる。
    pub marked: Vec<PathBuf>,
    /// カーソルの項目である。項目が無ければ `None` になる。
    pub cursor: Option<PathBuf>,
}

/// スクリプトマクロを実行した結果である。呼び出し側がペインとステータスに反映する。
#[derive(Default)]
pub struct Outcome {
    /// `cx.message(...)` に渡された文である。マクロが終わった後に表示する。
    pub messages: Vec<String>,
    /// マクロが失敗した場合の Lua のエラー（構文か実行時）である。
    /// ファイルの操作は取り消せないため、エラーの前に行った操作はそのまま残る。
    pub error: Option<String>,
    /// ファイルを変えた操作があれば true になり、呼び出し側がペインを読み直す。
    pub touched: bool,
}

struct Shared {
    ctx: Ctx,
    messages: Vec<String>,
    touched: bool,
}

/// マクロのファイル `source` から `macro_name` のスクリプトマクロを探し、`ctx` のペインに対して実行する。
pub fn run(source: &str, macro_name: &str, ctx: Ctx) -> Outcome {
    // 試験が消すファイルを、利用者のゴミ箱に入れないためである。
    #[cfg(test)]
    cian_core::test_trash::install();
    let lua = Lua::new();
    let shared = Rc::new(RefCell::new(Shared { ctx, messages: Vec::new(), touched: false }));

    let run_fn = match find_run(&lua, source, macro_name) {
        Ok(f) => f,
        Err(e) => return Outcome { error: Some(e), ..Default::default() },
    };
    let cx = match build_cx(&lua, &shared) {
        Ok(t) => t,
        Err(e) => return Outcome { error: Some(e.to_string()), ..Default::default() },
    };

    let call: mlua::Result<()> = run_fn.call(cx);
    let mut out = {
        let s = shared.borrow();
        Outcome { messages: s.messages.clone(), touched: s.touched, error: None }
    };
    if let Err(e) = call {
        out.error = Some(e.to_string());
    }
    out
}

/// マクロのファイルを評価し、名前の合うマクロの `run` 関数を取り出す。
fn find_run(lua: &Lua, source: &str, name: &str) -> Result<mlua::Function, String> {
    let val: Value = lua.load(source).set_name("macro").eval().map_err(|e| e.to_string())?;
    let Value::Table(t) = val else {
        return Err("macro file did not return a table".into());
    };
    // 1つのファイルには、マクロ1つ（{name=,run=}）か、マクロの一覧を書ける。
    let singles: Vec<Table> = if t.contains_key("name").unwrap_or(false) {
        vec![t]
    } else {
        t.sequence_values::<Table>().filter_map(|m| m.ok()).collect()
    };
    for m in singles {
        if m.get::<Option<String>>("name").ok().flatten().as_deref() == Some(name) {
            return m
                .get::<mlua::Function>("run")
                .map_err(|_| format!("macro {:?} has no `run` function", name));
        }
    }
    Err(format!("macro {:?} not found in the file", name))
}

// マクロに渡す `cx` の関数

fn to_lua_err(e: impl std::fmt::Display) -> mlua::Error {
    mlua::Error::runtime(e.to_string())
}

fn s(p: &Path) -> String {
    p.to_string_lossy().into_owned()
}

/// 利用者が書いたパスを解決する。`~` はホーム、相対パスは `base` の下、絶対パスはそのままにする。
fn resolve(base: &Path, raw: &str) -> PathBuf {
    if let Some(rest) = raw.strip_prefix("~/").or_else(|| (raw == "~").then_some("")) {
        if let Some(home) = home_dir() {
            return if rest.is_empty() { home } else { home.join(rest) };
        }
    }
    let p = Path::new(raw);
    if p.is_absolute() {
        p.to_path_buf()
    } else {
        base.join(p)
    }
}

/// マクロの `copy`・`move` が、`paths` を `dest` のフォルダへ上書きでコピーするか移動する。
/// 戻り値は実際に動かした件数である。`dest` が無い場合は作る。
fn transfer_into<E: std::fmt::Display>(
    base: &Path,
    paths: &Value,
    dest: &str,
    op: fn(&Path, &Path, cian_core::ops::Conflict) -> Result<bool, E>,
) -> mlua::Result<usize> {
    let srcs = paths_arg(base, paths)?;
    let dest = resolve(base, dest);
    std::fs::create_dir_all(&dest).map_err(to_lua_err)?;
    let mut n = 0;
    for src in &srcs {
        if op(src, &dest, cian_core::ops::Conflict::Overwrite).map_err(to_lua_err)? {
            n += 1;
        }
    }
    Ok(n)
}

/// パスの引数を読む。文字列なら1つ、文字列の配列なら複数のパスとして扱う。
fn paths_arg(base: &Path, v: &Value) -> mlua::Result<Vec<PathBuf>> {
    match v {
        Value::String(str_) => Ok(vec![resolve(base, &str_.to_string_lossy())]),
        Value::Table(t) => {
            let mut out = Vec::new();
            for item in t.clone().sequence_values::<String>() {
                out.push(resolve(base, &item?));
            }
            Ok(out)
        }
        Value::Nil => Ok(Vec::new()),
        other => Err(mlua::Error::runtime(format!(
            "expected a path or a list of paths, got {}",
            other.type_name()
        ))),
    }
}


fn build_cx(lua: &Lua, shared: &Rc<RefCell<Shared>>) -> mlua::Result<Table> {
    let cx = lua.create_table()?;
    let dir = shared.borrow().ctx.dir.clone();

    cx_query(lua, &cx, &dir, shared)?;
    cx_operations(lua, &cx, &dir, shared)?;
    cx_files(lua, &cx, &dir, shared)?;
    cx_process(lua, &cx, &dir, shared)?;
    cx_paths(lua, &cx, &dir)?;
    Ok(cx)
}

/// マクロの `cx` に、場所と選択を取得する関数（dir・other・marked・cursor・list・glob）を入れる。
fn cx_query(lua: &Lua, cx: &Table, dir: &Path, shared: &Rc<RefCell<Shared>>) -> mlua::Result<()> {
    {
        let sh = Rc::clone(shared);
        cx.set("dir", lua.create_function(move |_, ()| Ok(s(&sh.borrow().ctx.dir)))?)?;
    }
    {
        let sh = Rc::clone(shared);
        cx.set("other", lua.create_function(move |_, ()| Ok(s(&sh.borrow().ctx.other)))?)?;
    }
    {
        let sh = Rc::clone(shared);
        cx.set(
            "marked",
            lua.create_function(move |_, ()| {
                Ok(sh.borrow().ctx.marked.iter().map(|p| s(p)).collect::<Vec<_>>())
            })?,
        )?;
    }
    {
        let sh = Rc::clone(shared);
        cx.set(
            "cursor",
            lua.create_function(move |_, ()| Ok(sh.borrow().ctx.cursor.as_deref().map(s)))?,
        )?;
    }
    // list(dir?) はディレクトリの項目をパスで返す。dir を省くと作業ディレクトリを読む。
    {
        let base = dir.to_path_buf();
        cx.set(
            "list",
            lua.create_function(move |_, arg: Option<String>| {
                let d = arg.map(|a| resolve(&base, &a)).unwrap_or_else(|| base.clone());
                let mut out = Vec::new();
                if let Ok(rd) = std::fs::read_dir(&d) {
                    for e in rd.flatten() {
                        out.push(s(&e.path()));
                    }
                }
                out.sort();
                Ok(out)
            })?,
        )?;
    }
    // glob(pattern) は作業ディレクトリのうち、`*` と `?` のパターンに合う名前を返す。
    {
        let base = dir.to_path_buf();
        cx.set(
            "glob",
            lua.create_function(move |_, pat: String| {
                let mut out = Vec::new();
                if let Ok(rd) = std::fs::read_dir(&base) {
                    for e in rd.flatten() {
                        let name = e.file_name().to_string_lossy().into_owned();
                        if glob_match(&pat, &name) {
                            out.push(s(&e.path()));
                        }
                    }
                }
                out.sort();
                Ok(out)
            })?,
        )?;
    }
    Ok(())
}

/// マクロの `cx` に、ファイルを操作する関数（copy・move・delete・rename・mkdir・zip）を入れる。どの関数も、終わった後にペインを読み直させる。
fn cx_operations(lua: &Lua, cx: &Table, dir: &Path, shared: &Rc<RefCell<Shared>>) -> mlua::Result<()> {
    // copy(paths, dest_dir) は paths を dest_dir へコピーする。
    {
        let base = dir.to_path_buf();
        let sh = Rc::clone(shared);
        cx.set(
            "copy",
            lua.create_function(move |_, (paths, dest): (Value, String)| {
                let n = transfer_into(&base, &paths, &dest, cian_core::ops::copy_one)?;
                sh.borrow_mut().touched = true;
                Ok(n)
            })?,
        )?;
    }
    // move(paths, dest_dir) は paths を dest_dir へ移動する。
    {
        let base = dir.to_path_buf();
        let sh = Rc::clone(shared);
        cx.set(
            "move",
            lua.create_function(move |_, (paths, dest): (Value, String)| {
                let n = transfer_into(&base, &paths, &dest, cian_core::ops::move_one)?;
                sh.borrow_mut().touched = true;
                Ok(n)
            })?,
        )?;
    }
    // delete(paths) は `d` と同じく、ゴミ箱へ移す。
    {
        let base = dir.to_path_buf();
        let sh = Rc::clone(shared);
        cx.set(
            "delete",
            lua.create_function(move |_, paths: Value| {
                let srcs = paths_arg(&base, &paths)?;
                let report = cian_core::ops::delete_many(&srcs, cian_core::ops::DeleteMode::Trash);
                sh.borrow_mut().touched = true;
                Ok(report.ok)
            })?,
        )?;
    }
    // rename(path, new_name) は同じディレクトリの中で名前を変える。
    {
        let base = dir.to_path_buf();
        let sh = Rc::clone(shared);
        cx.set(
            "rename",
            lua.create_function(move |_, (path, new): (String, String)| {
                let src = resolve(&base, &path);
                let parent = src.parent().unwrap_or(&base);
                let dst = parent.join(&new);
                std::fs::rename(&src, &dst).map_err(to_lua_err)?;
                sh.borrow_mut().touched = true;
                Ok(s(&dst))
            })?,
        )?;
    }
    // mkdir(name) は作業ディレクトリの下に、親ディレクトリを含めて作る。
    {
        let base = dir.to_path_buf();
        let sh = Rc::clone(shared);
        cx.set(
            "mkdir",
            lua.create_function(move |_, name: String| {
                let p = resolve(&base, &name);
                std::fs::create_dir_all(&p).map_err(to_lua_err)?;
                sh.borrow_mut().touched = true;
                Ok(s(&p))
            })?,
        )?;
    }
    // zip(paths, out) は paths を1つの .zip にまとめる。
    {
        let base = dir.to_path_buf();
        let sh = Rc::clone(shared);
        cx.set(
            "zip",
            lua.create_function(move |_, (paths, out): (Value, String)| {
                let srcs = paths_arg(&base, &paths)?;
                let dest = resolve(&base, &out);
                let cancel = std::sync::atomic::AtomicBool::new(false);
                let mut prog = |_: &cian_core::progress::Progress| {};
                let mut ctl = cian_core::progress::Ctl { cancel: &cancel, on_progress: &mut prog };
                let report = cian_core::archive::create_zip(&srcs, &dest, None, &mut ctl);
                sh.borrow_mut().touched = true;
                if let Some(err) = report.errors.first() {
                    return Err(mlua::Error::runtime(err.clone()));
                }
                Ok(s(&dest))
            })?,
        )?;
    }
    Ok(())
}

/// マクロの `cx` に、ファイルを読み書きする関数（read・write）を入れる。
fn cx_files(lua: &Lua, cx: &Table, dir: &Path, shared: &Rc<RefCell<Shared>>) -> mlua::Result<()> {
    // read(path) と write(path, text) はファイルを文字列で読み書きする。
    {
        let base = dir.to_path_buf();
        cx.set(
            "read",
            lua.create_function(move |_, path: String| {
                std::fs::read_to_string(resolve(&base, &path)).map_err(to_lua_err)
            })?,
        )?;
    }
    {
        let base = dir.to_path_buf();
        let sh = Rc::clone(shared);
        cx.set(
            "write",
            lua.create_function(move |_, (path, text): (String, String)| {
                let p = resolve(&base, &path);
                if let Some(parent) = p.parent() {
                    std::fs::create_dir_all(parent).map_err(to_lua_err)?;
                }
                std::fs::write(&p, text).map_err(to_lua_err)?;
                sh.borrow_mut().touched = true;
                Ok(s(&p))
            })?,
        )?;
    }
    Ok(())
}

/// マクロの `cx` に、シェルのコマンドを実行する関数（sh）と、画面に表示する文を受け取る関数（message）を入れる。
fn cx_process(lua: &Lua, cx: &Table, dir: &Path, shared: &Rc<RefCell<Shared>>) -> mlua::Result<()> {
    // sh(cmd) は作業ディレクトリでシェルのコマンドを実行し、{code,out,err} を返す。
    {
        let base = dir.to_path_buf();
        let sh = Rc::clone(shared);
        cx.set(
            "sh",
            lua.create_function(move |lua, cmd: String| {
                let out = cian_core::proc::shell(&cmd)
                    .current_dir(&base)
                    .output()
                    .map_err(to_lua_err)?;
                let t = lua.create_table()?;
                t.set("code", out.status.code().unwrap_or(-1))?;
                t.set("out", String::from_utf8_lossy(&out.stdout).into_owned())?;
                t.set("err", String::from_utf8_lossy(&out.stderr).into_owned())?;
                // シェルのコマンドはファイルを変えることがあるため、ペインを読み直させる。
                sh.borrow_mut().touched = true;
                Ok(t)
            })?,
        )?;
    }

    // message(text) は、マクロが終わった後に表示する文を足す。
    {
        let sh = Rc::clone(shared);
        cx.set(
            "message",
            lua.create_function(move |_, text: String| {
                sh.borrow_mut().messages.push(text);
                Ok(())
            })?,
        )?;
    }
    Ok(())
}

/// マクロの `cx` に、パスを扱う関数（名前・拡張子・結合・有無・種類・大きさ）を入れる。
fn cx_paths(lua: &Lua, cx: &Table, dir: &Path) -> mlua::Result<()> {
    // パスを扱う関数は、ファイルの中身を読まず、ファイルを変えない。
    cx.set(
        "basename",
        lua.create_function(|_, p: String| {
            Ok(Path::new(&p).file_name().map(|x| x.to_string_lossy().into_owned()).unwrap_or(p))
        })?,
    )?;
    cx.set(
        "stem",
        lua.create_function(|_, p: String| {
            Ok(Path::new(&p).file_stem().map(|x| x.to_string_lossy().into_owned()).unwrap_or(p))
        })?,
    )?;
    cx.set(
        "ext",
        lua.create_function(|_, p: String| {
            Ok(Path::new(&p)
                .extension()
                .map(|x| x.to_string_lossy().into_owned())
                .unwrap_or_default())
        })?,
    )?;
    {
        let base = dir.to_path_buf();
        cx.set(
            "join",
            lua.create_function(move |_, (a, b): (String, String)| {
                let a = resolve(&base, &a);
                Ok(s(&a.join(b)))
            })?,
        )?;
    }
    {
        let base = dir.to_path_buf();
        cx.set(
            "exists",
            lua.create_function(move |_, p: String| Ok(resolve(&base, &p).exists()))?,
        )?;
    }
    {
        let base = dir.to_path_buf();
        cx.set(
            "isdir",
            lua.create_function(move |_, p: String| Ok(resolve(&base, &p).is_dir()))?,
        )?;
    }
    // size(path) はファイルの大きさをバイトで返す。読めない場合とディレクトリは 0 を返す。
    {
        let base = dir.to_path_buf();
        cx.set(
            "size",
            lua.create_function(move |_, p: String| {
                Ok(std::fs::metadata(resolve(&base, &p)).map(|m| m.len()).unwrap_or(0))
            })?,
        )?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ctx(dir: &Path) -> Ctx {
        Ctx { dir: dir.to_path_buf(), other: dir.to_path_buf(), marked: Vec::new(), cursor: None }
    }

    #[test]
    fn glob_matches_wildcards_case_insensitively() {
        assert!(glob_match("*.log", "app.LOG"));
        assert!(glob_match("app.?", "app.c"));
        assert!(glob_match("*", "anything"));
        assert!(!glob_match("*.log", "app.txt"));
        assert!(glob_match("a*z", "abcz"));
        assert!(!glob_match("a*z", "abc"));
    }

    #[test]
    fn a_macro_can_glob_zip_and_delete() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("a.log"), b"one").unwrap();
        std::fs::write(d.path().join("b.log"), b"two").unwrap();
        std::fs::write(d.path().join("keep.txt"), b"stay").unwrap();

        let src = r#"return {
          name = "archive",
          run = function(cx)
            local logs = cx.glob("*.log")
            cx.message("found " .. #logs)
            cx.zip(logs, "logs.zip")
            cx.delete(logs)
          end,
        }"#;
        let out = run(src, "archive", ctx(d.path()));
        assert!(out.error.is_none(), "no error: {:?}", out.error);
        assert!(out.touched, "the filesystem changed");
        assert_eq!(out.messages, vec!["found 2".to_string()]);
        assert!(d.path().join("logs.zip").is_file(), "zip was created");
        assert!(!d.path().join("a.log").exists(), "logs were removed");
        let kept = cian_core::test_trash::moved_to(&d.path().join("a.log")).expect("ゴミ箱へ移していない");
        assert_eq!(std::fs::read(kept).unwrap(), b"one");
        assert!(d.path().join("keep.txt").exists(), "the non-log stayed");
    }

    #[test]
    fn a_macro_can_sort_files_into_folders_by_extension() {
        let d = tempfile::tempdir().unwrap();
        for n in ["one.txt", "two.txt", "pic.png"] {
            std::fs::write(d.path().join(n), b"x").unwrap();
        }
        let src = r#"return {
          name = "sort",
          run = function(cx)
            for _, p in ipairs(cx.glob("*")) do
              local e = cx.ext(p)
              if e ~= "" then
                cx.mkdir(e)
                cx.move({ p }, e)
              end
            end
          end,
        }"#;
        let out = run(src, "sort", ctx(d.path()));
        assert!(out.error.is_none(), "{:?}", out.error);
        assert!(d.path().join("txt/one.txt").is_file());
        assert!(d.path().join("txt/two.txt").is_file());
        assert!(d.path().join("png/pic.png").is_file());
    }

    #[test]
    fn a_missing_macro_or_run_is_reported_not_panicked() {
        let d = tempfile::tempdir().unwrap();
        let out = run(r#"return { name = "x", run = function(cx) end }"#, "nope", ctx(d.path()));
        assert!(out.error.as_deref().unwrap().contains("not found"));

        let out2 = run(r#"return { name = "x", panes = {} }"#, "x", ctx(d.path()));
        assert!(out2.error.as_deref().unwrap().contains("no `run`"));
    }

    #[test]
    fn shipped_sample_macros_load_as_scripts_and_run() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../examples/macro/Escript.lua");
        let src = std::fs::read_to_string(&path).expect("examples/macro/Escript.lua");
        // 見本はどれも、`run` 関数を持つスクリプトマクロとして読める。
        let macros = crate::macros::parse(&src).expect("Escript.lua parses");
        assert!(macros.len() >= 8, "a good handful of samples");
        assert!(macros.iter().all(|m| m.is_script()), "every sample is a script macro");

        // 「拡張子ごとに仕分け」の見本を、一時ディレクトリで実際に動かす。
        let d = tempfile::tempdir().unwrap();
        for n in ["one.txt", "pic.png"] {
            std::fs::write(d.path().join(n), b"x").unwrap();
        }
        let out = run(&src, "拡張子ごとに仕分け", ctx(d.path()));
        assert!(out.error.is_none(), "{:?}", out.error);
        assert!(d.path().join("txt/one.txt").is_file());
        assert!(d.path().join("png/pic.png").is_file());
    }

    #[test]
    fn a_runtime_error_in_the_macro_is_captured() {
        let d = tempfile::tempdir().unwrap();
        let out = run(
            r#"return { name = "boom", run = function(cx) error("kaboom") end }"#,
            "boom",
            ctx(d.path()),
        );
        assert!(out.error.as_deref().unwrap().contains("kaboom"));
    }
}
