//! ファイルの検索で、現在の場所より下を打鍵ごとに順位を付けて返す。辿る処理はピッカーより先にワーカーで始める。
//! 主ループで全体を読むと、深い階層やネットワークのドライブで画面が止まるためである。順位付けは前端に重複させずエンジンで行う。

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use crate::wire::Out;

/// 辿る件数の上限である。全行を打鍵ごとに順位付けする手間があり、5万件を超える階層は絞って探すものだからである。
const CAP: usize = 50_000;

/// 一度に送り返す件数である。最初のまとまりが、ピッカーが開く間に届く大きさにする。
const BATCH: usize = 512;

/// ファイルの検索の1行である。
#[derive(Clone)]
pub struct Hit {
    /// 表示と照合に使う、辿り始めた場所からの相対パスである。
    pub rel: String,
    pub full: PathBuf,
    pub is_dir: bool,
}

/// 辿る処理と、それまでに見つかったものを持つ。
#[derive(Clone, Default)]
pub struct Find {
    hits: Arc<Mutex<Vec<Hit>>>,
    cancel: Arc<AtomicBool>,
}

impl Find {
    /// `root` の下で辿り直す。走っている辿りは中止する。新しく `//` を打った場合は、前の結果が要らないためである。
    pub fn start(&mut self, root: PathBuf, out: Out) {
        self.cancel.store(true, Ordering::Relaxed);
        *self = Find {
            hits: Arc::new(Mutex::new(Vec::new())),
            cancel: Arc::new(AtomicBool::new(false)),
        };
        let hits = Arc::clone(&self.hits);
        let cancel = Arc::clone(&self.cancel);

        std::thread::spawn(move || {
            let mut batch: Vec<Hit> = Vec::with_capacity(BATCH);
            let mut count = 0usize;
            let mut stopped_early = false;

            walk(&root, &mut |hit| {
                if cancel.load(Ordering::Relaxed) {
                    return false;
                }
                batch.push(hit);
                count += 1;
                if batch.len() >= BATCH {
                    hits.lock().unwrap().extend(batch.drain(..));
                    out.event("finding", serde_json::json!({ "found": count }));
                }
                if count >= CAP {
                    stopped_early = true;
                    return false;
                }
                true
            });

            if !batch.is_empty() {
                hits.lock().unwrap().extend(batch.drain(..));
            }
            if !cancel.load(Ordering::Relaxed) {
                out.event(
                    "found",
                    serde_json::json!({ "total": count, "capped": stopped_early }),
                );
            }
        });
    }

    /// 見つかった中から、検索の語に合う上位 `limit` 件を返す。辿り終える前でも、辿った範囲で順位を付けて返す。
    pub fn rank(&self, query: &str, limit: usize) -> Vec<Hit> {
        let hits = self.hits.lock().unwrap();
        if query.is_empty() {
            return hits.iter().take(limit).cloned().collect();
        }
        let order = cian_core::fuzzy::rank(query, hits.iter().map(|h| h.rel.as_str()));
        order.into_iter().take(limit).filter_map(|i| hits.get(i).cloned()).collect()
    }

    pub fn found(&self) -> usize {
        self.hits.lock().unwrap().len()
    }
}

/// `root` から外側へ幅優先で辿り、`cb` が止めるまで各項目を `cb` に渡す。上限は深い所で切れ、近い所から見つかる。
/// 深さ優先では上限を `target/` の中で使い切り、`gui/` のファイルが結果に出ないためである。
fn walk(root: &Path, cb: &mut dyn FnMut(Hit) -> bool) {
    let mut ring: Vec<PathBuf> = vec![root.to_path_buf()];
    while !ring.is_empty() {
        let mut next: Vec<PathBuf> = Vec::new();
        for dir in ring {
            let Ok(rd) = std::fs::read_dir(&dir) else { continue };
            for entry in rd.flatten() {
                let path = entry.path();
                let is_dir = entry.file_type().map(|t| t.is_dir()).unwrap_or(false);
                // `.git`・`.svn`・`.hg` の中は探さない。ファイルを探す人が求めておらず、リポジトリでは中身の大半を占めるためである。
                if is_dir && matches!(entry.file_name().to_str(), Some(".git" | ".svn" | ".hg")) {
                    continue;
                }
                let rel = path
                    .strip_prefix(root)
                    .unwrap_or(&path)
                    .to_string_lossy()
                    .into_owned();
                if !cb(Hit { rel, full: path.clone(), is_dir }) {
                    return;
                }
                if is_dir {
                    next.push(path);
                }
            }
        }
        ring = next;
    }
}
