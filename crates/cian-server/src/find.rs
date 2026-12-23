//! 現在の場所より下のファイルを探し、入力のたびに合う順で返す。ファイルを集める処理は、ピッカーが開く前にワーカーで始める。
//! 主ループで集めると、深い階層やネットワークのドライブで画面が止まるためである。順位付けもエンジンで行う。

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use crate::wire::Out;

/// 集める件数の上限である。入力のたびに全件の順位を付けるため、件数が多すぎると表示が遅くなる。
const CAP: usize = 50_000;

/// 一度に送り返す件数である。ピッカーが開いた直後に、最初の結果が表示される大きさにする。
const BATCH: usize = 512;

/// ファイルの検索で見つかった1件である。
#[derive(Clone)]
pub struct Hit {
    /// 表示と照合に使う、検索を始めた場所からの相対パスである。
    pub rel: String,
    pub full: PathBuf,
    pub is_dir: bool,
}

/// ファイルを集める処理と、集めた結果を持つ。
#[derive(Clone, Default)]
pub struct Find {
    hits: Arc<Mutex<Vec<Hit>>>,
    cancel: Arc<AtomicBool>,
}

impl Find {
    /// `root` の下を集め直す。実行中の処理は中止する。検索を始め直した場合に、前の場所の結果を混ぜないためである。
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

    /// 見つかった中から、検索の語に合う上位 `limit` 件を返す。集め終える前でも、集めた分から返す。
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

/// `root` に近い階層から順に（幅優先で）項目を読み、`cb` が止めるまで1件ずつ `cb` に渡す。
/// 深さ優先では、`target/` のような大きいフォルダの中で件数の上限に達し、近くのファイルが結果に出ないためである。
fn walk(root: &Path, cb: &mut dyn FnMut(Hit) -> bool) {
    let mut ring: Vec<PathBuf> = vec![root.to_path_buf()];
    while !ring.is_empty() {
        let mut next: Vec<PathBuf> = Vec::new();
        for dir in ring {
            let Ok(rd) = std::fs::read_dir(&dir) else { continue };
            for entry in rd.flatten() {
                let path = entry.path();
                let is_dir = entry.file_type().map(|t| t.is_dir()).unwrap_or(false);
                // `.git`・`.svn`・`.hg` の中は探さない。利用者が探すファイルは無く、件数の上限の大半を使ってしまうためである。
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
