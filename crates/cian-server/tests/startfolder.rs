//! ウィンドウ版が、起動時に渡されたフォルダを正しく選ぶことを確かめる。

/// 配布物と開発用の起動の、両方の引数の並びを `gui/startfolder.js` に渡して比べる。
/// 失敗すると、渡したフォルダの代わりにホームが開く。配布物には、アプリのパスの引数が無い。
#[test]
fn the_window_opens_the_folder_it_was_given() {
    const SCRIPT: &str = r#"
        const { startFolder } = require(process.argv[1]);
        const want = [
            [["cian.exe", "C:\\work"], undefined, "C:\\work"],
            [["cian.exe", "--flag", "C:\\work", "C:\\other"], undefined, "C:\\work"],
            [["cian.exe"], undefined, null],
            [["cian.exe", "--flag"], undefined, null],
            [["electron", "gui", "/work"], true, "/work"],
            [["electron", "gui"], true, null],
        ];
        for (const [argv, dev, folder] of want) {
            const got = startFolder(argv, dev);
            if (got !== folder) throw new Error(`${argv.join(" ")}: ${got}`);
        }
    "#;
    let module = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../gui/startfolder.js");
    let Ok(out) = std::process::Command::new("node").arg("-e").arg(SCRIPT).arg(&module).output() else {
        assert!(std::env::var_os("CI").is_none(), "node が無いため、試験を実行できない");
        eprintln!("node が無いため、試験を飛ばす");
        return;
    };
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
}
