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
    // 左右のペインの今の状態を返す。前端が、起動時と、ペインが変わる可能性のある操作の後に呼ぶ。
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
            // `~` と相対パスは、エンジンのプロセスの場所ではなくペインの場所から解決する。`..` のような相対パスを、利用者はペインの場所を基準に入力するためである。
            let p = std::path::PathBuf::from(shellexpand(raw));
            // 変換した SharePoint のアドレスは絶対パスとして扱う。Windows 以外では相対パスと判定され、
            // ペインの場所と連結した、利用者が入力していないパスがエラーに表示されるためである。
            if p.is_absolute() || raw != cian_core::sharepoint::to_unc(raw) {
                p
            } else {
                self.pane_cwd(&which).join(p)
            }
        });
        // パスに変換できない SharePoint のリンクは、移動する前に断る。リンクの種類と、代わりにコピーするアドレスを表示する。
        // アドレスは正しいのに開けない場合は、サインインの手順を表示する。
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

    // カーソル位置のディレクトリに入るか、親のディレクトリへ移る。
    pub(super) fn on_enter(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let which = req.params["pane"].as_str().unwrap_or("left").to_string();
        let at = req.params["cursor"].as_u64().map(|n| n as usize);
        let pane = self.pane_mut(&which)?;
        if let Some(n) = at {
            pane.cursor = n.min(pane.entries.len().saturating_sub(1));
        }
        // 書庫の表示中は、通常の移動を使わない。中の項目はディスクに無いため、書庫の中の一覧を作り直して表示する。
        if let Some((archive, sub)) = pane.archive_view() {
            let (archive, sub) = (archive.to_path_buf(), sub.to_string());
            let Some(row) = pane.entries.get(pane.cursor) else {
                anyhow::bail!("対象がありません");
            };
            if row.is_parent {
                return self.archive_up(&which, &archive, &sub);
            }
            if !row.is_dir {
                // ウィンドウ版は、書庫の中のファイルを `archiveview` で開く。
                // `enter` では開けないため、使うキーをメッセージで案内する。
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
        // マークした後にカーソルを1行下へ動かす。同じキーを続けて押下すると、連続した行をマークできる。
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

    // 指定した行だけをマークし、ほかは外す。範囲選択で、カーソルが動くたびに範囲全体を指定し直すために使う。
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

    // 指定の側に、今と同じ場所を開いた新しいタブを足す。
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

    // 実行中と待機中のジョブの一覧を返す。
    pub(super) fn on_queue(&mut self, _req: &Request) -> anyhow::Result<serde_json::Value> {
        Ok(serde_json::json!({ "jobs": self.jobs.listing() }))
    }

    // 名前がパターンに合う項目をマークする。パターンは `*.rs` のような glob で、正規表現ではない。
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

    // ディレクトリの中身を、ペインを移さずに読む。プレビューが、カーソル位置のフォルダの中を表示するために使う。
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
            // プレビューの表示用のため、1000件で打ち切る。端末版も `LIST_CAP` で打ち切る。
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

    // 選択したファイルの、先頭か末尾の行だけを返す。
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

    // 端末版の `T` のメニューと同じ切り替えの値を返し、指定があれば変更する。どちらの前端も、値を保存しない。
    // 保存すると、前回有効にしたベリファイが、次の起動の後の大きな転送でも動作し、時間がかかるためである。
    pub(super) fn on_switches(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        if let Some(v) = req.params["verify"].as_bool() {
            self.verify_transfers = v;
        }
        if let Some(v) = req.params["cloud"].as_bool() {
            // 検索・集計・重複の検索がどれも参照するため、cian-core がプロセス全体の設定として持つ。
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

    // ペインの履歴を1つ戻るか、1つ進む。履歴はペインごとに持つ。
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

    // ウィンドウ版の `:` の行で Tab を押下した際の補完の候補を返す。端末版と同じ `path_completions` を使う。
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

    // マスク（`:mask *.log`）を設定する。`filter` の絞り込みはディレクトリを移ると消えるが、マスクは残る。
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

    // `:mirror` の入と切を切り替える。左右のペインはエンジンが管理するため、
    // 状態もエンジンが持つ。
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
        // 同じ項目での並べ替えを繰り返すと、順序を逆にする。`reverse` の指定がある場合は指定に従う。
        // 逆にするだけでは、更新日時の新しい順で開きたい場合に、2回に1回は古い順になるためである。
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

    // ペインのディレクトリより下のファイルを、ワーカーで集め始める。ピッカーは、集め終えるのを待たずに結果を順に表示する。
    pub(super) fn on_find(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let which = req.params["pane"].as_str().unwrap_or("left").to_string();
        let root = match which.as_str() {
            "left" => self.left.get().cwd.clone(),
            _ => self.right.get().cwd.clone(),
        };
        self.find.start(root.clone(), self.out.clone());
        Ok(serde_json::json!({ "root": root.display().to_string() }))
    }

    // 集めたファイルのうち、入力した語に合うものを、合う順に返す。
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

    // 指定のパスへペインを移す。ディレクトリなら中を開き、ファイルなら親のディレクトリを開いてファイルにカーソルを置く。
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
