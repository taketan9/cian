//! エンジンが受け付ける要求のうち、検索と比較（検索・一覧化・フォルダの比較）を処理する。
//! 要求の名前と処理の対応は METHODS にあり、`methods::find` が名前から処理を引く。

use crate::*;

pub(super) const METHODS: &[(&str, super::Handler)] = &[
    ("search", Session::on_search),
    ("panelize", Session::on_panelize),
    ("compare", Session::on_compare),
    ("diskdiff", Session::on_diskdiff),
];

impl Session {
    // 名前で探すか、ファイルの中を grep する。2つはモードだけが違い、パターンの書き方（`/re/` は正規表現）は共通のため、方法を1つにする。
    pub(super) fn on_search(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let which = req.params["pane"].as_str().unwrap_or("left").to_string();
        let needle = req.params["needle"].as_str().unwrap_or("").to_string();
        if needle.is_empty() {
            anyhow::bail!("検索する文字列を入力してください");
        }
        let mode = match req.params["mode"].as_str() {
            Some("content") => cian_core::search::Mode::Content,
            _ => cian_core::search::Mode::Name,
        };
        let root = self.pane_mut(&which)?.cwd.clone();
        let query = cian_core::search::Query::parse(&needle, mode)
            .map_err(|e| anyhow::anyhow!(e))?;
        let stop = std::sync::atomic::AtomicBool::new(false);
        let mut hits = Vec::new();
        let outcome = cian_core::search::search(&root, &query, &stop, &mut |h| {
            if hits.len() < 2000 {
                hits.push(serde_json::json!({
                    "path": h.path.display().to_string(),
                    "rel": h.rel.display().to_string(),
                    "is_dir": h.is_dir,
                    "line": h.line.as_ref().map(|(n, t)| serde_json::json!({
                        "n": n,
                        "text": t.chars().take(400).collect::<String>(),
                    })),
                }));
            }
        });
        Ok(serde_json::json!({
            "root": root.display().to_string(),
            "needle": needle,
            "mode": if matches!(mode, cian_core::search::Mode::Content) { "content" } else { "name" },
            "truncated": matches!(outcome, cian_core::search::Outcome::Truncated),
            "hits": hits,
        }))
    }

    // パスの一覧を、ファイルの一覧としてペインに読み込む（端末版のパネル化）。検索結果にマークを付けて操作できるようになる。
    pub(super) fn on_panelize(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let which = req.params["pane"].as_str().unwrap_or("left").to_string();
        let paths: Vec<std::path::PathBuf> = paths_of(req);
        if paths.is_empty() {
            anyhow::bail!("一覧に表示するファイルがありません");
        }
        let label = req.params["label"].as_str().unwrap_or("結果").to_string();
        let pane = self.pane_mut(&which)?;
        let root = pane.cwd.clone();
        let entries: Vec<cian_core::Entry> = paths
            .iter()
            .map(|p| {
                let rel = p.strip_prefix(&root).unwrap_or(p);
                cian_core::Entry::flat(rel, p.clone(), p.is_dir())
            })
            .collect();
        pane.enter_flat(label, entries);
        self.view(&which)
    }

    // 左右を比べる。`=` は1つのキーなので、方法も1つにする。2つのファイルは行ごとに、2つのディレクトリは再帰で比べる。
    pub(super) fn on_compare(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        // 前の比較で取得した一時ファイルを、次の比較の前に削除する。ウィンドウが閉じ損ねた場合も、サーバの中身を残さないためである。
        // 直後の `twofiles` は `=` が取得した一時ファイルを使い回すため、同じファイルを二度取得しない。
        self.drop_fetched();
        let ok = req.params["ok"].as_bool().unwrap_or(false);
        let (lp0, ln, ld) = self.selected("left")?;
        let (rp0, rn, rd) = self.selected("right")?;
        if ld != rd {
            anyhow::bail!("{ln} と {rn} は種類が違います");
        }
        // ディレクトリ同士はパスをそのまま使う（サーバのものは `here_or_fetched` が断る）。大きさの上限は両側に掛ける。
        // `=` は差分を取った後に並べる画面へ進む。一覧の段階で上限を外しても、次の段階で断られるためである。
        let (lp, rp) = if ld {
            self.both_sides_are_here("比べられません")?;
            (lp0, rp0)
        } else {
            let cap = Some(cian_core::grepedit::MAX_BYTES);
            let l = match self.here_or_fetched("left", ok, cap)? {
                Ok(p) => p,
                Err(len) => return Ok(big(&ln, len)),
            };
            let r = match self.here_or_fetched("right", ok, cap)? {
                Ok(p) => p,
                Err(len) => return Ok(big(&rn, len)),
            };
            (l, r)
        };
        let stop = std::sync::atomic::AtomicBool::new(false);
        if ld {
            let d = cian_core::dirdiff::compare(&lp, &rp, &stop, &mut |_| {});
            let rows: Vec<_> = d.entries.iter().take(5000).map(dir_row_json).collect();
            return Ok(serde_json::json!({
                "kind": "dirs",
                "left": lp.display().to_string(),
                "right": rp.display().to_string(),
                "truncated": d.truncated,
                "rows": rows,
            }));
        }
        // 文字コードの指定がある場合は、両側を指定の文字コードで読んでから比べる（端末版の `e`）。
        // Shift_JIS のファイルを UTF-8 で読むと、日本語を含む行がすべて違う行になるためである。
        use cian_core::viewer::TextEncoding as E;
        let enc = match req.params["enc"].as_str() {
            Some("utf8") => Some(E::Utf8),
            Some("sjis") => Some(E::ShiftJis),
            Some("utf16le") => Some(E::Utf16Le),
            Some("utf16be") => Some(E::Utf16Be),
            _ => None,
        };
        let d = match enc {
            Some(enc) => cian_core::diff::diff_files_with_encoding(&lp, &rp, enc)?,
            None => cian_core::diff::diff_files(&lp, &rp)?,
        };
        // 初期設定では前後3行を残して折りたたむ。変わった箇所を見る画面で、同じ行が続くと変更が埋もれるためである。
        // 端末版の `f` と同じく、`folded` が false の場合は折りたたまずに返す。
        let folded = if req.params["folded"].as_bool().unwrap_or(true) {
            cian_core::diff::fold(&d.rows, 3)
        } else {
            d.rows.clone()
        };
        let rows: Vec<_> = folded.iter().take(20_000).map(diff_row_json).collect();
        Ok(serde_json::json!({
            "kind": "files",
            "left": ln, "right": rn,
            // 名前に加えてパスも返す。`>` と `<` は片側を反対側へコピーするため、コピー先のパスが要る。
            "left_path": lp.display().to_string(),
            "right_path": rp.display().to_string(),
            "added": d.added, "removed": d.removed, "changed": d.changed,
            "truncated": d.truncated,
            "summary": cian_core::diff::summary(&d),
            "rows": rows,
        }))
    }

    // 画面の内容のうち、ディスクの内容と違う行を返す。編集した場所を行の横に表示するためである。
    // 比較は `cian_core::diff` で行う。ウィンドウ版で別に比べると、差分のパネルや F7 の移動と結果が食い違うためである。
    pub(super) fn on_diskdiff(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let path = std::path::PathBuf::from(arg(req, "path"));
        let now: Vec<String> = req.params["lines"]
            .as_array()
            .map(|a| {
                a.iter().map(|v| v.as_str().unwrap_or("").to_string()).collect()
            })
            .unwrap_or_default();
        // ファイルがまだ無い場合（新しいバッファや、編集中に削除されたファイル）は、全行を新しい行として返す。エラーにはしない。
        let disk = match cian_core::grepedit::read_text(&path) {
            Ok(text) => text.lines,
            Err(_) => Vec::new(),
        };
        let (_, mine) = cian_core::diff::marks(&disk, &now);
        Ok(serde_json::json!({
            "marks": mine
                .iter()
                .map(|m| match m {
                    cian_core::diff::Mark::Same => "same",
                    cian_core::diff::Mark::Changed => "changed",
                    cian_core::diff::Mark::Only => "new",
                })
                .collect::<Vec<_>>(),
        }))
    }
}

/// ファイルの比較の1行を、画面に送る形にする。
fn diff_row_json(r: &cian_core::diff::Row) -> serde_json::Value {
    match r {
        cian_core::diff::Row::Same { left, right } => serde_json::json!({
            "kind": "same", "ln": left.no, "rn": right.no,
            "left": left.text, "right": right.text,
        }),
        cian_core::diff::Row::Changed { left, right } => serde_json::json!({
            "kind": "changed", "ln": left.no, "rn": right.no,
            "left": left.text, "right": right.text,
        }),
        cian_core::diff::Row::Removed { left } => serde_json::json!({
            "kind": "removed", "ln": left.no, "left": left.text,
        }),
        cian_core::diff::Row::Added { right } => serde_json::json!({
            "kind": "added", "rn": right.no, "right": right.text,
        }),
        cian_core::diff::Row::Skipped { lines } => serde_json::json!({
            "kind": "skipped", "lines": lines,
        }),
    }
}

/// フォルダの比較の1行（片方にだけ在る・中身が違う）を、画面に送る形にする。
fn dir_row_json(e: &cian_core::dirdiff::Entry) -> serde_json::Value {
    serde_json::json!({
        "rel": e.rel.display().to_string(),
        "is_dir": e.is_dir,
        "status": match e.status {
            cian_core::dirdiff::Status::OnlyLeft => "left",
            cian_core::dirdiff::Status::OnlyRight => "right",
            cian_core::dirdiff::Status::Differ => "differ",
        },
    })
}
