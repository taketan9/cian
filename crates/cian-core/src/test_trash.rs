//! 試験が、本物のゴミ箱の代わりに使う置き場である。`cargo test` が、利用者のゴミ箱にファイルを入れないようにする。
//! 呼ぶのは各クレートの `#[cfg(test)]` の中だけである。配布物では呼ばれず、ゴミ箱の動作は変わらない。

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use anyhow::{Context, Result};

/// 名前に `REFUSED` の文字を含むファイルは、置き場へ移さずに失敗させる。ゴミ箱を使えない場合の動作を確かめるためである。
pub const REFUSED: &str = "trash-refuses-this";

/// 元のパスと、置き場でのパスの対応である。`install` を呼ぶまでは空で、本物のゴミ箱を使う。
static MOVED: OnceLock<Mutex<HashMap<PathBuf, PathBuf>>> = OnceLock::new();

/// 試験のプロセスが使うゴミ箱を、一時フォルダの中の置き場に替える。何度呼んでもよい。
pub fn install() {
    MOVED.get_or_init(Default::default);
}

/// `path` にあったファイルの、置き場でのパスを返す。移していない場合は None を返す。
pub fn moved_to(path: &Path) -> Option<PathBuf> {
    MOVED.get()?.lock().unwrap().get(&real(path)).cloned()
}

/// 親のシンボリックリンクを解決したパスを返す。同じ一時フォルダを、2通りのパスで書ける OS があるためである。
fn real(path: &Path) -> PathBuf {
    let parent = path.parent().and_then(|p| p.canonicalize().ok());
    match (parent, path.file_name()) {
        (Some(parent), Some(name)) => parent.join(name),
        _ => path.to_path_buf(),
    }
}

/// 置き場に替えてある場合だけ、`src` を移して結果を返す。替えていない場合は None を返す。
pub(crate) fn send(src: &Path) -> Option<Result<()>> {
    Some(move_aside(src, MOVED.get()?))
}

fn move_aside(src: &Path, moved: &Mutex<HashMap<PathBuf, PathBuf>>) -> Result<()> {
    let name = src.file_name().context("名前の無いパスは移せない")?;
    if name.to_string_lossy().contains(REFUSED) {
        anyhow::bail!("試験のために、ゴミ箱へ移す処理を失敗させた");
    }
    let mut moved = moved.lock().unwrap();
    let dir = std::env::temp_dir()
        .join(format!("cian-test-trash-{}", std::process::id()))
        .join(moved.len().to_string());
    std::fs::create_dir_all(&dir)?;
    let dest = dir.join(name);
    std::fs::rename(src, &dest)?;
    moved.insert(real(src), dest);
    Ok(())
}
