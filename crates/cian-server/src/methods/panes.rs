//! エンジンが受け付ける要求のうち、ペインの一覧・カーソル・マーク・タブ・履歴・絞り込み・並べ替えを処理する。
//! 要求の名前と処理の対応は METHODS にあり、`methods::find` が名前から処理を引く。

use crate::*;

pub(super) const METHODS: &[(&str, super::Handler)] = &[
    ("state", Session::on_state),
    ("list", Session::on_list),
    ("enter", Session::on_enter),
    ("parent", Session::on_parent),
    ("mark", Session::on_mark),
    ("markall", Session::on_markall),
    ("invert", Session::on_invert),
    ("setmarks", Session::on_setmarks),
    ("unmarkall", Session::on_unmarkall),
    ("tabnew", Session::on_tabnew),
    ("tabclose", Session::on_tabclose),
    ("tabgo", Session::on_tabgo),
    ("queue", Session::on_queue),
    ("markglob", Session::on_markglob),
    ("peekdir", Session::on_peekdir),
    ("peek", Session::on_peek),
    ("limit", Session::on_limit),
    ("switches", Session::on_switches),
    ("leaveflat", Session::on_leaveflat),
    ("back", Session::on_back),
    ("forward", Session::on_back),
    ("history", Session::on_history),
    ("complete", Session::on_complete),
    ("filter", Session::on_filter),
    ("mask", Session::on_mask),
    ("mirror", Session::on_mirror),
    ("hidden", Session::on_hidden),
    ("sort", Session::on_sort),
    ("find", Session::on_find),
    ("rank", Session::on_rank),
    ("reveal", Session::on_reveal),
    ("cancel", Session::on_cancel),
];

impl Session {
    // 両方のペインの今の状態を返す。前端が起動時と、状態を変える可能性のある操作の後に頼む。
    pub(super) fn on_state(&mut self, _req: &Request) -> anyhow::Result<serde_json::Value> {
        Ok(serde_json::json!({
            "left": PaneView::of_side(&self.left),
            "right": PaneView::of_side(&self.right),
        }))
    }

    // Read a directory into a pane.
    pub(super) fn on_list(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let which = req.params["pane"].as_str().unwrap_or("left").to_string();
        let path = req.params["path"].as_str().map(|raw| {
            // `~` と相対パスは、エンジンのプロセスの場所ではなくペインの場所から解決する。`..` を素のまま判定すると、プロセスの場所を見るためである。
            let p = std::path::PathBuf::from(shellexpand(raw));
            // 変換した SharePoint のアドレスは絶対パスとして扱う。`\\host@SSL\…` を最上位と判断するのは Windows だけである。
            // ほかの OS ではペインのディレクトリに連結され、エラーが入力していないパスを表示するためである。
            if p.is_absolute() || raw != cian_core::sharepoint::to_unc(raw) {
                p
            } else {
                self.pane_cwd(&which).join(p)
            }
        });
        // パスにできない SharePoint のリンクは、移る前に断る。リンクの種類と、代わりにコピーするものを表示する。
        // 正しいのに開けないリンクには、サインインの手順を表示する。
        if let Some(raw) = req.params["path"].as_str() {
            if let Some(why) = cian_core::sharepoint::refuse(raw) {
                anyhow::bail!("{why}");
            }
        }
        let sp = req.params["path"]
            .as_str()
            .map(|raw| raw != cian_core::sharepoint::to_unc(raw))
            .unwrap_or(false);
        let pane = self.pane_mut(&which)?;
        if let Some(p) = path {
            if !p.is_dir() {
                if sp {
                    anyhow::bail!(
                        "{} を開けません{}",
                        p.display(),
                        cian_core::sharepoint::hint()
                    );
                }
                anyhow::bail!("{} はディレクトリではありません", p.display());
            }
            // `Pane::new` ではなく `go_to` で移る。新しいペインを作ると、履歴・マーク・並び順・隠しファイルの設定が消えるためである。
            pane.go_to(p)?;
        } else {
            pane.reload()?;
        }
        self.view(&which)
    }

    // カーソルの行の中へ入るか、親のディレクトリへ出る。
    pub(super) fn on_enter(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let which = req.params["pane"].as_str().unwrap_or("left").to_string();
        let at = req.params["cursor"].as_u64().map(|n| n as usize);
        let pane = self.pane_mut(&which)?;
        if let Some(n) = at {
            pane.cursor = n.min(pane.entries.len().saturating_sub(1));
        }
        // 書庫の中の行のパスはディスクに無いため、通常の移動ではディレクトリが見つからない。ディレクトリの行は、接頭辞の一覧を表示する。
        if let Some((archive, sub)) = pane.archive_view() {
            let (archive, sub) = (archive.to_path_buf(), sub.to_string());
            let Some(row) = pane.entries.get(pane.cursor) else {
                anyhow::bail!("対象がありません");
            };
            if row.is_parent {
                return self.archive_up(&which, &archive, &sub);
            }
            if !row.is_dir {
                // ウィンドウ版は書庫のメンバーを自分で読む（Enter と F3 は展開して開く経路を通る）。
                // 次の `bail!` に来るのは古い前端のため、メッセージで操作を案内する。
                anyhow::bail!("アーカイブ内のファイルは F3 で開いてください");
            }
            let deeper = format!("{sub}{}/", row.name);
            let members = cian_core::archive::list(&archive)?;
            let rows = cian_core::archive::archive_rows(&archive, &members, &deeper);
            let pane = self.pane_mut(&which)?;
            pane.enter_archive(archive, deeper, rows);
            return self.view(&which);
        }
        let was = pane.cwd.clone();
        pane.enter_selected()?;
        let _ = was;
        self.view(&which)
    }

    pub(super) fn on_parent(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let which = req.params["pane"].as_str().unwrap_or("left").to_string();
        let pane = self.pane_mut(&which)?;
        if let Some((archive, sub)) = pane.archive_view() {
            let (archive, sub) = (archive.to_path_buf(), sub.to_string());
            return self.archive_up(&which, &archive, &sub);
        }
        pane.go_parent()?;
        self.view(&which)
    }

    // マークを切り替える。`at` は行の番号で、無い場合はカーソルの行を対象にする。
    pub(super) fn on_mark(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let which = req.params["pane"].as_str().unwrap_or("left").to_string();
        let at = req.params["at"].as_u64().map(|n| n as usize);
        let pane = self.pane_mut(&which)?;
        let row = at.unwrap_or(pane.cursor);
        pane.toggle_mark_at(row);
        // マークした後にカーソルを1行下へ動かす。1回の押下でマークして次の行へ進むためである。
        if at.is_none() && pane.cursor + 1 < pane.entries.len() {
            pane.cursor += 1;
        }
        self.view(&which)
    }

    pub(super) fn on_markall(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let which = req.params["pane"].as_str().unwrap_or("left").to_string();
        mark_all(self.pane_mut(&which)?);
        self.view(&which)
    }

    pub(super) fn on_invert(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let which = req.params["pane"].as_str().unwrap_or("left").to_string();
        let pane = self.pane_mut(&which)?;
        for i in 0..pane.entries.len() {
            pane.toggle_mark_at(i);
        }
        self.view(&which)
    }

    // 指定した行だけをマークし、ほかは外す。範囲選択は動くたびに起点からマークし直すため、切り替えではなく集合を指定する。
    pub(super) fn on_setmarks(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let which = req.params["pane"].as_str().unwrap_or("left").to_string();
        let want: std::collections::HashSet<String> = req.params["paths"]
            .as_array()
            .map(|a| a.iter().filter_map(|v| v.as_str()).map(str::to_string).collect())
            .unwrap_or_default();
        let pane = self.pane_mut(&which)?;
        pane.clear_marks();
        for i in 0..pane.entries.len() {
            if want.contains(&pane.entries[i].path.display().to_string()) {
                pane.set_mark_at(i);
            }
        }
        self.view(&which)
    }

    pub(super) fn on_unmarkall(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let which = req.params["pane"].as_str().unwrap_or("left").to_string();
        let pane = self.pane_mut(&which)?;
        pane.clear_marks();
        self.view(&which)
    }

    // 左右がそれぞれタブの一覧を持ち、有効なタブがペインになる。新しいタブは今の場所で開く。
    pub(super) fn on_tabnew(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let which = req.params["pane"].as_str().unwrap_or("left").to_string();
        let here = self.pane_mut(&which)?.cwd.clone();
        let fresh = Pane::new(here)?;
        let side = self.side_mut(&which)?;
        side.tabs.insert(side.at + 1, fresh);
        side.at += 1;
        Ok(serde_json::to_value(PaneView::of_side(side))?)
    }

    pub(super) fn on_tabclose(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let which = req.params["pane"].as_str().unwrap_or("left").to_string();
        let side = self.side_mut(&which)?;
        if side.tabs.len() <= 1 {
            anyhow::bail!("最後のタブは閉じられません");
        }
        side.tabs.remove(side.at);
        side.at = side.at.min(side.tabs.len() - 1);
        Ok(serde_json::to_value(PaneView::of_side(side))?)
    }

    pub(super) fn on_tabgo(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let which = req.params["pane"].as_str().unwrap_or("left").to_string();
        let side = self.side_mut(&which)?;
        let n = side.tabs.len();
        side.at = match req.params["at"].as_i64() {
            Some(at) => (at.rem_euclid(n as i64)) as usize,
            None => {
                let step = req.params["step"].as_i64().unwrap_or(1);
                ((side.at as i64 + step).rem_euclid(n as i64)) as usize
            }
        };
        Ok(serde_json::to_value(PaneView::of_side(side))?)
    }

    // 実行中のジョブの一覧を返す。止める処理は別の方法が持つ。
    pub(super) fn on_queue(&mut self, _req: &Request) -> anyhow::Result<serde_json::Value> {
        Ok(serde_json::json!({ "jobs": self.jobs.listing() }))
    }

    // パターンでマークする。`*.rs` は正規表現ではなく glob として読む。利用者は `*` を glob の意味で入力するためである。
    pub(super) fn on_markglob(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let which = req.params["pane"].as_str().unwrap_or("left").to_string();
        let pattern = req.params["glob"].as_str().unwrap_or("*").to_string();
        let on = req.params["on"].as_bool().unwrap_or(true);
        let re = glob_to_regex(&pattern)?;
        let pane = self.pane_mut(&which)?;
        let hits: Vec<usize> = pane
            .entries
            .iter()
            .enumerate()
            .filter(|(_, e)| !e.is_parent && re.is_match(&e.name.to_lowercase()))
            .map(|(i, _)| i)
            .collect();
        for i in &hits {
            if on {
                pane.set_mark_at(*i);
            } else if pane.is_marked(*i) {
                pane.toggle_mark_at(*i);
            }
        }
        let n = hits.len();
        let mut reply = self.view(&which)?;
        reply["matched"] = serde_json::json!(n);
        Ok(reply)
    }

    // ディレクトリの中身を、中へ移らずに読む。`:preview` がカーソルの下のフォルダを表示するためで、ほかの一覧の方法はペインを移す。
    pub(super) fn on_peekdir(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let path = std::path::PathBuf::from(arg(req, "path"));
        if !path.is_dir() {
            anyhow::bail!("ディレクトリではありません");
        }
        let mut rows: Vec<(bool, String)> = std::fs::read_dir(&path)?
            .filter_map(|e| e.ok())
            .filter_map(|e| {
                let name = e.file_name().into_string().ok()?;
                Some((e.file_type().ok()?.is_dir(), name))
            })
            // プレビューは一覧を見せるだけのため、1000件で打ち切る。端末版も `LIST_CAP` で打ち切り、中へは1回の押下で入れる。
            .take(1000)
            .collect();
        rows.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.to_lowercase().cmp(&b.1.to_lowercase())));
        Ok(serde_json::json!({
            "entries": rows.iter().take(500).map(|(d, n)| serde_json::json!({
                "is_dir": d, "name": n,
            })).collect::<Vec<_>>(),
            "more": rows.len() > 500,
        }))
    }

    // 選択したファイルを開かずに、先頭か末尾の行を返す。
    pub(super) fn on_peek(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let which = req.params["pane"].as_str().unwrap_or("left").to_string();
        let (path, name, is_dir) = self.selected(&which)?;
        if is_dir {
            anyhow::bail!("{name} はディレクトリです");
        }
        let n = req.params["n"].as_u64().unwrap_or(10) as usize;
        let end = if req.params["tail"].as_bool().unwrap_or(false) {
            cian_core::inspect::End::Tail
        } else {
            cian_core::inspect::End::Head
        };
        // 先頭だけ読む経路でも、特殊なファイルは開く前に止める。名前付きパイプでは `File::open` が書く側を待つためである（所見 S12）。
        if let Some(what) = cian_core::attrs::special(&path) {
            return Err(special_refusal(&path, what));
        }
        let rows = cian_core::inspect::peek(&path, end, n)?;
        Ok(serde_json::json!({ "name": name, "rows": rows }))
    }

    // 転送の速さの上限を設定する（`:limit 2m`・`:limit 500k`・`:limit off`）。引数が無い場合は今の値を返す。
    pub(super) fn on_limit(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let spec = arg(req, "spec");
        if !spec.is_empty() {
            self.limit_bps = if matches!(spec.as_str(), "off" | "none" | "0") {
                None
            } else {
                let (num, mul) = match spec.chars().last() {
                    Some('k' | 'K') => (&spec[..spec.len() - 1], 1024u64),
                    Some('m' | 'M') => (&spec[..spec.len() - 1], 1024 * 1024),
                    _ => (spec.as_str(), 1),
                };
                let n: u64 = num.trim().parse()
                    .map_err(|_| anyhow::anyhow!("速さの指定を読めません: {spec}（例: 2m / 500k / off）"))?;
                Some(n * mul)
            };
        }
        Ok(serde_json::json!({ "bps": self.limit_bps }))
    }

    // 端末版が `T` のメニューに持つ切り替えを返し、設定する。どちらの前端でも保存しない。
    // セッションごとの判断であり、前回の検証の設定が残ると、大きな送信の際に予期せず動作するためである。
    pub(super) fn on_switches(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        if let Some(v) = req.params["verify"].as_bool() {
            self.verify_transfers = v;
        }
        if let Some(v) = req.params["cloud"].as_bool() {
            // cian-core のプロセス全体の設定にする。検索・チェックサム・重複の検索がどれも参照するため、引数で渡さない。
            cian_core::cloud::set_include(v);
        }
        Ok(serde_json::json!({
            "verify": self.verify_transfers,
            "cloud": cian_core::cloud::include(),
        }))
    }

    // フラットな一覧を抜けて、元のディレクトリへ戻る。
    pub(super) fn on_leaveflat(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let which = req.params["pane"].as_str().unwrap_or("left").to_string();
        let pane = self.pane_mut(&which)?;
        if !pane.is_flat() {
            anyhow::bail!("表示中の一覧は、通常のディレクトリです");
        }
        pane.leave_flat()?;
        self.view(&which)
    }

    // ペインの履歴を戻る。2つのペインは別の場所を表示するため、履歴はペインごとに持つ。
    pub(super) fn on_back(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let which = req.params["pane"].as_str().unwrap_or("left").to_string();
        let pane = self.pane_mut(&which)?;
        let moved = if req.method == "back" { pane.go_back()? } else { pane.go_forward()? };
        if !moved {
            anyhow::bail!(
                "{}履歴がありません",
                if req.method == "back" { "戻れる" } else { "進める" }
            );
        }
        self.view(&which)
    }

    pub(super) fn on_history(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let which = req.params["pane"].as_str().unwrap_or("left").to_string();
        let pane = self.pane_mut(&which)?;
        Ok(serde_json::json!({
            "cwd": pane.cwd.display().to_string(),
            "back": pane.history.iter().take(40)
                .map(|p| p.display().to_string()).collect::<Vec<_>>(),
            "forward": pane.forward.iter().take(40)
                .map(|p| p.display().to_string()).collect::<Vec<_>>(),
        }))
    }

    // ウィンドウ版の `:` の行で Tab を押下した際の補完である。端末版と同じ `path_completions` を使い、前端で動作を揃える。
    pub(super) fn on_complete(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let which = req.params["pane"].as_str().unwrap_or("left").to_string();
        let word = req.params["word"].as_str().unwrap_or("").to_string();
        let cwd = self.pane_mut(&which)?.cwd.clone();
        Ok(serde_json::json!({
            "hits": cian_core::ops::path_completions(&cwd, &word),
        }))
    }

    // 一覧を、語を含む名前に絞る。大文字と小文字を区別しない。マーク・操作・状態行の件数は、表示している行を対象にする。
    pub(super) fn on_filter(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let which = req.params["pane"].as_str().unwrap_or("left").to_string();
        let text = req.params["text"].as_str().unwrap_or("").to_string();
        let pane = self.pane_mut(&which)?;
        if text.is_empty() {
            pane.clear_filter();
        } else {
            pane.set_filter(text);
        }
        self.view(&which)
    }

    // 常設のマスク（`:mask *.log`）を設定する。`filter` は `go_to` のたびに消えるが、マスクは消えない。
    pub(super) fn on_mask(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let which = req.params["pane"].as_str().unwrap_or("left").to_string();
        let spec = req.params["text"].as_str().unwrap_or("").trim().to_string();
        if !spec.is_empty() && cian_core::mask_matcher(&spec).is_none() {
            anyhow::bail!("読めないマスクです: {spec}");
        }
        let pane = self.pane_mut(&which)?;
        pane.set_mask(spec);
        self.view(&which)
    }

    // `:mirror` の入り切りを切り替える。状態はエンジンが持つ。両方の
    // ペインを持っているのはエンジンで、ウィンドウ版は結果を描くだけである。
    pub(super) fn on_mirror(&mut self, _req: &Request) -> anyhow::Result<serde_json::Value> {
        self.mirror = !self.mirror;
        Ok(serde_json::json!({ "on": self.mirror }))
    }

    pub(super) fn on_hidden(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let which = req.params["pane"].as_str().unwrap_or("left").to_string();
        let pane = self.pane_mut(&which)?;
        let now = !pane.show_hidden;
        pane.set_show_hidden(now);
        Ok(serde_json::json!({
            "pane": PaneView::of(pane),
            "showing": now,
        }))
    }

    pub(super) fn on_sort(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        use cian_core::{Sort, SortKey};
        let which = req.params["pane"].as_str().unwrap_or("left").to_string();
        let key = match req.params["key"].as_str().unwrap_or("name") {
            "size" => SortKey::Size,
            "date" | "modified" => SortKey::Modified,
            "ext" | "extension" => SortKey::Extension,
            _ => SortKey::Name,
        };
        let pane = self.pane_mut(&which)?;
        // 同じキーを2回押下すると並びを逆にし、呼び出し側が順序を指定した場合は指定に従う。
        // cian の表示は新しい順で開く。切り替えだけでは、2回に1回は古い順になるためである。
        let reverse = match req.params["reverse"].as_bool() {
            Some(want) => want,
            None => pane.sort.key == key && !pane.sort.reverse,
        };
        pane.set_sort(Sort { key, reverse });
        Ok(serde_json::json!({
            "pane": PaneView::of(pane),
            "by": key.label(),
            "reverse": reverse,
        }))
    }

    // ペインのディレクトリより下を、ワーカーで辿る。ピッカーは空で開いて結果を順に足し、辿り終えるのを待たない。
    pub(super) fn on_find(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let which = req.params["pane"].as_str().unwrap_or("left").to_string();
        let root = match which.as_str() {
            "left" => self.left.get().cwd.clone(),
            _ => self.right.get().cwd.clone(),
        };
        self.find.start(root.clone(), self.out.clone());
        Ok(serde_json::json!({ "root": root.display().to_string() }))
    }

    // 入力した語に対して、見つかった中の上位を返す。あいまい検索の照合をエンジンの1か所に置くためである。
    pub(super) fn on_rank(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let query = req.params["query"].as_str().unwrap_or("");
        let limit = req.params["limit"].as_u64().unwrap_or(200) as usize;
        let rows: Vec<_> = self
            .find
            .rank(query, limit)
            .into_iter()
            .map(|h| {
                serde_json::json!({
                    "rel": h.rel,
                    "path": h.full.display().to_string(),
                    "is_dir": h.is_dir,
                })
            })
            .collect();
        Ok(serde_json::json!({ "rows": rows, "of": self.find.found() }))
    }

    // 見つかったパスへペインを移す。ディレクトリならディレクトリの中へ、ファイルならファイルのフォルダへ移り、カーソルを置く。
    pub(super) fn on_reveal(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let which = req.params["pane"].as_str().unwrap_or("left").to_string();
        let path = PathBuf::from(req.params["path"].as_str().unwrap_or(""));
        let (dir, name) = if path.is_dir() {
            (path.clone(), None)
        } else {
            (
                path.parent().map(|p| p.to_path_buf()).unwrap_or_default(),
                path.file_name().map(|s| s.to_string_lossy().into_owned()),
            )
        };
        let pane = self.pane_mut(&which)?;
        let was = pane.cwd.clone();
        *pane = Pane::new(dir)?;
        if let Some(n) = name {
            if let Some(i) = pane.entries.iter().position(|e| e.name == n) {
                pane.cursor = i;
            }
        }
        let _ = was;
        self.view(&which)
    }

    pub(super) fn on_cancel(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let op = req.params["op"].as_u64().unwrap_or(0);
        Ok(serde_json::json!({ "stopping": self.jobs.cancel(op) }))
    }
}
