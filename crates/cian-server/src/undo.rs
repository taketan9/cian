//! 最後のいくつかの操作を戻す。コピーは削除で戻すが、コピーが新しく作った名前だけをゴミ箱へ送る（`cian_core::ops::copy_creates`）。
//! 削除はゴミ箱へ送るため戻さない。移動した場所の履歴はパンくずの矢印が持ち、`u` はファイルの操作だけを戻す。

use std::path::PathBuf;
use std::sync::{Arc, Mutex};

/// 1つの戻す手順である。
#[derive(Debug, Clone)]
pub enum Undo {
    /// Rename `to` back to `from`.
    Rename { from: PathBuf, to: PathBuf },
    /// 作ったばかりのものを削除する。中身を記録していないため、やり直しはできない。
    Created { path: PathBuf },
    /// 各 `.0`（今の場所）を `.1`（元の場所）へ移動して戻す。
    Moved { pairs: Vec<(PathBuf, PathBuf)> },
    /// コピーが作ったファイルだけをゴミ箱へ送る。`srcs` と `dest` はやり直すために記録する。
    /// コピーは元のファイルを消さないため、やり直しはもう一度コピーする処理になる。
    Copied { srcs: Vec<PathBuf>, dest: PathBuf, paths: Vec<PathBuf> },
}

impl Undo {
    /// 押した人に向けて、戻した手順の名前を返す。向きは引数で受け取る。Ctrl+R も同じ手順を使い、「戻しました」では逆の意味になるためである。
    pub fn describe(&self, undoing: bool) -> String {
        let verb = if undoing { "戻しました" } else { "やり直しました" };
        match self {
            Undo::Rename { from, to } => {
                format!("{} → {} を{}", name_of(to), name_of(from), verb)
            }
            Undo::Created { path } => format!("{} を取り消しました", name_of(path)),
            Undo::Moved { pairs } => format!("{} 件の移動を{}", pairs.len(), verb),
            // 削除ではなくゴミ箱へ送ったと表示する。誤って押した人は、ファイルを取り戻せる場所を知る必要があるためである。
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

/// 手順のスタックで、移動を終えるワーカーのスレッドと共用する。移動の結果は、ワーカーで処理の後に分かるためである。
#[derive(Clone, Default)]
pub struct Stack(Arc<Mutex<Vec<Undo>>>);

/// `u` で戻せる手順の数である。誤操作と直前の2つを戻せる深さにし、バックアップの代わりにはしない。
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

    /// 一番上の手順が有る場合に、書き換える。やり直したコピーは、実行中に作ったファイルの一覧を、積んだ後で記録するためである。
    pub fn amend_top(&self, f: impl FnOnce(&mut Undo)) {
        if let Some(top) = self.0.lock().unwrap().last_mut() {
            f(top);
        }
    }

    /// スタックを空にする。戻した後に新しい操作をした場合、やり直しを再生すると、後の作業の上にファイルを戻してしまうためである。
    pub fn clear(&self) {
        self.0.lock().unwrap().clear();
    }
}

/// やり直しは、戻した手順を逆向きに読んだものである。名前の変更は2つの名前を、移動は2つの場所を入れ替える。
impl Undo {
    /// 手順を逆向きにして、やり直しのスタックに積む値を返す。戻した際に必要な情報が失われる手順（作成の取り消し）は `None` を返す。
    pub fn inverted(&self) -> Option<Undo> {
        match self {
            Undo::Rename { from, to } => Some(Undo::Rename { from: to.clone(), to: from.clone() }),
            Undo::Moved { pairs } => Some(Undo::Moved {
                pairs: pairs.iter().map(|(now, was)| (was.clone(), now.clone())).collect(),
            }),
            // `Copied` は自分自身が逆向きの手順になる。戻す対象とやり直す内容の両方を持ち、どちらを行うかは置かれたスタックで決まる。
            Undo::Copied { srcs, dest, paths } => Some(Undo::Copied {
                srcs: srcs.clone(),
                dest: dest.clone(),
                paths: paths.clone(),
            }),
            Undo::Created { .. } => None,
        }
    }
}
