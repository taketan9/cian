//! 直前の操作から順に取り消す。コピーの取り消しでは、コピーが新しく作った名前だけをゴミ箱へ送る（`cian_core::ops::copy_creates`）。
//! `u` はファイルの操作だけを戻す。削除は対象外で、ゴミ箱から戻す。開いた場所の履歴は、パンくずの矢印で戻る。

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

/// 取り消せる操作の1つを表す。
#[derive(Debug, Clone)]
pub enum Undo {
    /// 名前の変更である。`to` の名前を `from` に戻す。
    Rename { from: PathBuf, to: PathBuf },
    /// 新しく作ったファイルかディレクトリをゴミ箱へ移す。作る前には無かったものだけを記録する。やり直しはできない。
    Created { path: PathBuf },
    /// 各 `.0`（今の場所）を `.1`（元の場所）へ移動して戻す。
    Moved { pairs: Vec<(PathBuf, PathBuf)> },
    /// コピーが作ったファイルだけをゴミ箱へ送る。`srcs` と `dest` はやり直すために記録する。
    /// コピーは元のファイルを消さないため、やり直しはもう一度コピーする処理になる。
    Copied { srcs: Vec<PathBuf>, dest: PathBuf, paths: Vec<PathBuf> },
}

impl Undo {
    /// 利用者に表示する、戻した操作の説明を返す。`undoing` が false の場合は、Ctrl+R のやり直しとして書く。
    pub fn describe(&self, undoing: bool) -> String {
        let verb = if undoing { "戻しました" } else { "やり直しました" };
        match self {
            Undo::Rename { from, to } => {
                format!("{} → {} を{}", name_of(to), name_of(from), verb)
            }
            Undo::Created { path } => format!("{} の作成を取り消しました（ゴミ箱へ）", name_of(path)),
            Undo::Moved { pairs } => format!("{} 件の移動を{}", pairs.len(), verb),
            // ゴミ箱へ移したことを表示する。誤って取り消した場合に、どこから戻せるかを利用者に伝えるためである。
            Undo::Copied { srcs, paths, .. } => {
                if undoing {
                    format!("{} 件のコピーを取り消しました（ゴミ箱へ）", paths.len())
                } else {
                    format!("{} 件をもう一度コピーしました", srcs.len())
                }
            }
        }
    }
}

fn name_of(p: &std::path::Path) -> String {
    p.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| p.display().to_string())
}

/// 手順のスタックで、移動を終えるワーカーのスレッドと共用する。移動の結果は、ワーカーの処理が終わるまで分からないためである。
#[derive(Clone, Default)]
pub struct Stack(Arc<Mutex<Vec<Undo>>>);

/// `u` で戻せる手順の数である。誤操作に気づいて戻すための数で、バックアップの代わりにはしない。
const DEPTH: usize = 32;

impl Stack {
    pub fn push(&self, step: Undo) {
        let mut v = self.0.lock().unwrap();
        v.push(step);
        if v.len() > DEPTH {
            v.remove(0);
        }
    }

    pub fn pop(&self) -> Option<Undo> {
        self.0.lock().unwrap().pop()
    }

    /// 一番上の手順があれば書き換える。やり直したコピーが作ったファイルの一覧を、手順を積んだ後に記録するためである。
    pub fn amend_top(&self, f: impl FnOnce(&mut Undo)) {
        if let Some(top) = self.0.lock().unwrap().last_mut() {
            f(top);
        }
    }

    /// スタックを空にする。取り消した後に新しい操作をした場合に、古いやり直しが、新しい操作の結果を上書きしないようにするためである。
    pub fn clear(&self) {
        self.0.lock().unwrap().clear();
    }
}

/// やり直しの手順は、取り消した手順を逆にして作る。名前の変更は2つの名前を、移動は2つの場所を入れ替える。
impl Undo {
    /// 手順を逆にして、やり直しのスタックに積む値を返す。やり直しに必要な情報が残らない手順（作成）では `None` を返す。
    pub fn inverted(&self) -> Option<Undo> {
        match self {
            Undo::Rename { from, to } => Some(Undo::Rename { from: to.clone(), to: from.clone() }),
            Undo::Moved { pairs } => Some(Undo::Moved {
                pairs: pairs.iter().map(|(now, was)| (was.clone(), now.clone())).collect(),
            }),
            // `Copied` は同じ値を返す。取り消しとやり直しの両方に必要な情報を持ち、積まれたスタックでどちらを行うかが決まる。
            Undo::Copied { srcs, dest, paths } => Some(Undo::Copied {
                srcs: srcs.clone(),
                dest: dest.clone(),
                paths: paths.clone(),
            }),
            Undo::Created { .. } => None,
        }
    }
}
