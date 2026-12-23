//! Windows でビルドする場合、`cian-tui.exe` にアイコンとプロパティの文言を埋め込む。
//! エクスプローラーとスタートメニューは exe の中のアイコンを読み、隣に置いた `cian.ico` は使わないためである。

fn main() {
    stamp();
    commit();
}

#[cfg(not(windows))]
fn stamp() {}

#[cfg(windows)]
fn stamp() {
    // `packaging/icon.py` がリポジトリの最上位に書き出したアイコンを使う。
    let icon = concat!(env!("CARGO_MANIFEST_DIR"), "/../../cian.ico");
    // アイコンが無い場合はビルドを止める。警告だけでビルドを続けると、アイコンの無い exe を配布してしまうためである。
    assert!(
        std::path::Path::new(icon).exists(),
        "cian.ico is missing from the repository root — run `python3 packaging/icon.py`"
    );
    println!("cargo:rerun-if-changed={icon}");
    let mut res = winresource::WindowsResource::new();
    res.set_icon(icon)
        // プロパティに出す製品名と説明を設定する。設定しないと、ダイアログがクレートの名前を表示するためである。
        .set("ProductName", "cian")
        .set("FileDescription", "cian — the terminal build");
    res.compile().expect("stamping cian-tui.exe with its icon");
}

/// HEAD が変わったら再ビルドさせ、`cian-tui --version` がどのコミットのビルドかを表示できるようにする。
/// 表示が無いと、PATH 上の古い exe を動かしていても利用者が見分けられないためである。
fn commit() {
    println!("cargo:rerun-if-changed=../../.git/HEAD");
    if let Ok(head) = std::fs::read_to_string("../../.git/HEAD") {
        if let Some(git_ref) = head.strip_prefix("ref: ") {
            println!("cargo:rerun-if-changed=../../.git/{}", git_ref.trim());
        }
    }
}
