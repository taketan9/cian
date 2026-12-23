//! 起動する外部エディタを決め、`PATH` にあるかを調べる。両方の前端が同じ規則で選ぶよう、cian-core に置く。
//! 前端ごとに書くと、同じ init.lua でも端末版とウィンドウ版で違うエディタが開くためである。

use std::path::PathBuf;

/// 使うエディタを決め、コマンドを語に分けて返す（開くファイルは含めない）。init.lua・`$VISUAL`・`$EDITOR`・PATH の nvim・vim・vi の順に探す。
/// init.lua の値は利用者が cian のために書いたもので、環境変数の値より優先する。
pub fn pick(
    configured: Option<&str>,
    visual: Option<&str>,
    editor_env: Option<&str>,
    found: impl Fn(&str) -> bool,
    beside: Option<&str>,
) -> Option<Vec<String>> {
    if let Some(cmd) = configured.or(visual).or(editor_env) {
        let words: Vec<String> = cmd.split_whitespace().map(|s| s.to_string()).collect();
        if !words.is_empty() {
            return Some(words);
        }
    }
    ["nvim", "vim", "vi"]
        .into_iter()
        .find(|n| found(n))
        .map(|n| vec![n.to_string()])
        .or_else(|| beside.map(|p| vec![p.to_string()]))
}

/// 実行ファイルの隣に置いた vim を探し、あればパスを返す。vim を入れられない会社の Windows でも `:vim` を使えるためである。
/// `vim/` の下から実行ファイルを持つ階層を探す。配布元の zip の `vim/vim92/` の数字は版で変わるためである。
pub fn beside_exe() -> Option<PathBuf> {
    beside(std::env::current_exe().ok()?.parent()?)
}

/// `start` から上へ3階層まで、`vim/` の下に実行できる vim があるかを探す。試験のため、[`beside_exe`] から分けてある。
/// ウィンドウ版のエンジンは `resources/app/` にあり、利用者が `vim/` を置く `cian.exe` の隣は2階層上のためである。
pub fn beside(start: &std::path::Path) -> Option<PathBuf> {
    let mut here = start.to_path_buf();
    for _ in 0..3 {
        if let Some(found) = vim_in(&here.join("vim")) {
            return Some(found);
        }
        match here.parent() {
            Some(up) => here = up.to_path_buf(),
            None => break,
        }
    }
    None
}

/// `dir` の直下か、`dir/vim92/` のような1つ下のディレクトリにある vim のパスを返す。
pub fn vim_in(dir: &std::path::Path) -> Option<PathBuf> {
    let exe = if cfg!(windows) { "vim.exe" } else { "vim" };
    if is_executable(&dir.join(exe)) {
        return Some(dir.join(exe));
    }
    // `dir` を読めない場合は、同梱の vim が無いものとして `None` を返す。
    let mut kids: Vec<PathBuf> = std::fs::read_dir(dir)
        .ok()?
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| p.is_dir())
        .collect();
    // 版のディレクトリが複数ある場合は、名前の順で最後のものを使う。`vim91` より `vim92` を選ぶためである。
    kids.sort();
    kids.into_iter().rev().find(|d| is_executable(&d.join(exe))).map(|d| d.join(exe))
}

/// シェルに渡す1語を返す。空白を含む場合は引用符で囲む。
/// 隣に置いた vim は `C:\Program Files\…` に置かれる場合があり、囲まないと2語に分かれるためである。
pub fn shell_word(w: &str) -> String {
    if w.contains(' ') {
        format!("\"{w}\"")
    } else {
        w.to_string()
    }
}

/// 指定されたエディタの、起動できる形を返す。PATH にあれば名前を返し、無ければ `vi` と `vim` に限って隣に置いた vim を返す。
/// `nvim` は代わりを返さない。指定と違うエディタが開くと、利用者の意図と違うためである。
pub fn named(name: &str) -> Option<String> {
    let beside = beside_exe();
    let beside = beside.as_deref().and_then(std::path::Path::to_str);
    choose(name, on_path, beside)
}

/// [`named`] の判断だけを行い、PATH とファイルシステムは調べない。
/// vim が PATH にある機械でも、同梱の vim を選ぶ場合を試験できるようにするためである。
pub fn choose(name: &str, found: impl Fn(&str) -> bool, beside: Option<&str>) -> Option<String> {
    if found(name) {
        return Some(name.to_string());
    }
    if matches!(name, "vi" | "vim") {
        return beside.map(|p| p.to_string());
    }
    None
}

/// `name` が `PATH` 上の実行ファイルかを返す。Windows では `.exe`・`.cmd`・`.bat` も試す。
pub fn on_path(name: &str) -> bool {
    let Some(path) = std::env::var_os("PATH") else { return false };
    let exts: &[&str] = if cfg!(windows) { &["", ".exe", ".cmd", ".bat"] } else { &[""] };
    std::env::split_paths(&path).any(|dir| {
        exts.iter().any(|ext| {
            let cand: PathBuf = dir.join(format!("{name}{ext}"));
            is_executable(&cand)
        })
    })
}

#[cfg(unix)]
fn is_executable(p: &std::path::Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(p).map(|m| m.is_file() && m.permissions().mode() & 0o111 != 0).unwrap_or(false)
}

#[cfg(not(unix))]
fn is_executable(p: &std::path::Path) -> bool {
    p.is_file()
}

/// 2つの環境変数を読み、設定に合うエディタを返す。判断は [`pick`] が行い、`resolve` は実際の環境を読む。
pub fn resolve(configured: Option<&str>) -> Option<Vec<String>> {
    let visual = std::env::var("VISUAL").ok().filter(|s| !s.trim().is_empty());
    let editor = std::env::var("EDITOR").ok().filter(|s| !s.trim().is_empty());
    let beside = beside_exe();
    let beside = beside.as_deref().and_then(std::path::Path::to_str);
    pick(configured, visual.as_deref(), editor.as_deref(), on_path, beside)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_written_down_wins_over_the_environment() {
        // init.lua の値を先に使い、引数も含めてそのまま返す。
        let cmd = pick(Some("code -w"), Some("hx"), Some("nano"), |_| false, None);
        assert_eq!(cmd, Some(vec!["code".into(), "-w".into()]));
        assert_eq!(pick(None, Some("hx"), Some("nano"), |_| false, None), Some(vec!["hx".into()]));
        assert_eq!(pick(None, None, Some("nano"), |_| false, None), Some(vec!["nano".into()]));
    }

    #[test]
    fn with_nothing_said_it_is_the_first_one_on_the_path() {
        assert_eq!(pick(None, None, None, |n| n == "vim" || n == "vi", None), Some(vec!["vim".into()]));
        assert_eq!(pick(None, None, None, |n| n == "nvim" || n == "vim", None), Some(vec!["nvim".into()]));
        assert_eq!(pick(None, None, None, |n| n == "vi", None), Some(vec!["vi".into()]));
        // 何も無い場合は、何も返さない。
        assert_eq!(pick(None, None, None, |_| false, None), None);
    }

    #[test]
    fn an_empty_setting_is_not_a_setting() {
        // init.lua の `editor = ""` を、空のコマンドにしない。
        assert_eq!(pick(Some("   "), None, None, |n| n == "vi", None), Some(vec!["vi".into()]));
    }
    /// vim が無い会社の Windows を想定する。PATH に何も無い場合だけ、隣の vim を使う。
    /// 利用者が入れた vim がある場合は、利用者の `_vimrc` が読まれる PATH の vim を使う。
    #[test]
    fn the_one_next_to_the_exe_is_the_last_resort() {
        let beside = Some("C:/cian/vim/vim92/vim.exe");
        // PATH に何も無い場合は、隣の vim を使う
        assert_eq!(
            pick(None, None, None, |_| false, beside),
            Some(vec!["C:/cian/vim/vim92/vim.exe".into()])
        );
        // PATH に vim がある場合は、PATH の vim を使う
        assert_eq!(
            pick(None, None, None, |n| n == "vim", beside),
            Some(vec!["vim".into()])
        );
        // init.lua で指定した場合は、指定したエディタを最も優先する
        assert_eq!(
            pick(Some("code -w"), None, None, |_| false, beside),
            Some(vec!["code".into(), "-w".into()])
        );
        // 隣にも無い場合は、何も返さない
        assert_eq!(pick(None, None, None, |_| false, None), None);
    }
    /// 配布元の zip は `vim/vim92/vim.exe` の形で、版の数字は変わる。
    /// 名前を決め打ちせずに探すことと、`vim/` の直下に置かれた vim も見つけることを確かめる。
    #[cfg(unix)]
    #[test]
    fn the_bundled_vim_is_found_whatever_the_version_directory_is_called() {
        use std::os::unix::fs::PermissionsExt;
        let put = |dir: &std::path::Path| {
            std::fs::create_dir_all(dir).unwrap();
            let exe = dir.join("vim");
            std::fs::write(&exe, "#!/bin/sh\n").unwrap();
            std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o755)).unwrap();
            exe
        };
        // 版のディレクトリの中に vim がある
        let t = tempfile::tempdir().unwrap();
        let want = put(&t.path().join("vim").join("vim92"));
        assert_eq!(vim_in(&t.path().join("vim")), Some(want));

        // `vim/` の直下に vim がある
        let t = tempfile::tempdir().unwrap();
        let want = put(&t.path().join("vim"));
        assert_eq!(vim_in(&t.path().join("vim")), Some(want));

        // 版のディレクトリが2つある場合は、新しいほうを使う
        let t = tempfile::tempdir().unwrap();
        put(&t.path().join("vim").join("vim91"));
        let want = put(&t.path().join("vim").join("vim92"));
        assert_eq!(vim_in(&t.path().join("vim")), Some(want));

        // 版のディレクトリはあるが中に vim が無い場合は、同梱の vim が無いものとして扱う
        let t = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(t.path().join("vim").join("vim92")).unwrap();
        assert_eq!(vim_in(&t.path().join("vim")), None);
        assert_eq!(vim_in(&t.path().join("nothing-here")), None);
    }
    /// ウィンドウ版のエンジンは `resources/app/` にあり、利用者が置く `cian.exe` の隣はエンジンから2階層上である。
    /// 2階層上まで探さないと、端末版だけが同梱の vim を使うことになる。
    #[cfg(unix)]
    #[test]
    fn the_window_engine_finds_a_vim_two_floors_above_it() {
        use std::os::unix::fs::PermissionsExt;
        let t = tempfile::tempdir().unwrap();
        let top = t.path().join("cian");
        let app = top.join("resources").join("app");
        std::fs::create_dir_all(&app).unwrap();
        // 利用者は `vim/` を cian.exe の隣に置く
        let vimdir = top.join("vim").join("vim92");
        std::fs::create_dir_all(&vimdir).unwrap();
        let exe = vimdir.join("vim");
        std::fs::write(&exe, "#!/bin/sh\n").unwrap();
        std::fs::set_permissions(&exe, std::fs::Permissions::from_mode(0o755)).unwrap();

        assert_eq!(beside(&app), Some(exe.clone()), "ウィンドウ版のエンジンの2階層上で見つかる");
        assert_eq!(beside(&top), Some(exe), "端末版は隣で見つかる");
        // 4階層上は探さない。cian と関係の無い vim を使わないためである
        let deep = app.join("a").join("b");
        std::fs::create_dir_all(&deep).unwrap();
        assert_eq!(beside(&deep), None, "探すのは3階層まで");
    }
    /// 指定したエディタが無い場合の代わりを確かめる。`nvim` は代わりを返さない。指定と違うエディタが開くためである。
    #[test]
    fn a_named_editor_falls_back_to_the_bundled_one_only_when_it_is_vim() {
        let beside = Some("C:/cian/vim/vim92/vim.exe");
        let none: fn(&str) -> bool = |_| false;
        assert_eq!(choose("vim", none, beside), Some("C:/cian/vim/vim92/vim.exe".into()));
        assert_eq!(choose("vi", none, beside), Some("C:/cian/vim/vim92/vim.exe".into()));
        assert_eq!(choose("nvim", none, beside), None, "nvim は vim ではない");
        // PATH に vim があれば、PATH の vim を使う。利用者の _vimrc が読まれるためである
        assert_eq!(choose("vim", |n| n == "vim", beside), Some("vim".into()));
        // 隣にも無い場合は `None` を返す
        assert_eq!(choose("vim", none, None), None);
    }

    /// 空白を含む実行ファイル名を確かめる。隣の vim が `C:\\Program Files\\…` に置かれた場合に起きる。
    /// 両方の前端が、同じ囲み方をする。
    #[test]
    fn a_word_with_a_space_in_it_is_quoted() {
        assert_eq!(shell_word("vim"), "vim");
        assert_eq!(shell_word("C:/Program Files/v/vim.exe"), "\"C:/Program Files/v/vim.exe\"");
    }
}
