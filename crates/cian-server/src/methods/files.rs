//! エンジンが受け付ける要求のうち、ファイル操作（コピー・移動・削除・名前の変更・属性・取り消し）を処理する。
//! 要求の名前と処理の対応は METHODS にあり、`methods::find` が名前から処理を引く。

use crate::*;

pub(super) const METHODS: &[(&str, super::Handler)] = &[
    ("copy", Session::on_copy),
    ("move", Session::on_copy),
    ("delete", Session::on_copy),
    ("clip", Session::on_clip),
    ("paste", Session::on_paste),
    ("count", Session::on_count),
    ("attr", Session::on_attr),
    ("chmod", Session::on_chmod),
    ("readonly", Session::on_readonly),
    ("touchnow", Session::on_touchnow),
    ("hash", Session::on_hash),
    ("du", Session::on_du),
    ("renameplan", Session::on_renameplan),
    ("renameapply", Session::on_renameapply),
    ("dedup", Session::on_dedup),
    ("drop", Session::on_drop),
    ("clipfiles", Session::on_clipfiles),
    ("df", Session::on_df),
    ("wc", Session::on_wc),
    ("copyto", Session::on_copyto),
    ("moveto", Session::on_copyto),
    ("transferas", Session::on_transferas),
    ("copyone", Session::on_copyone),
    ("writefile", Session::on_writefile),
    ("grepdel", Session::on_grepdel),
    ("combine", Session::on_combine),
    ("elevate", Session::on_elevate),
    ("stat", Session::on_stat),
    ("transferplan", Session::on_transferplan),
    ("rename", Session::on_rename),
    ("create", Session::on_create),
    ("undo", Session::on_undo),
    ("redo", Session::on_undo),
];

/// 一括リネームが失敗した理由の文と、元の名前に戻せなかったファイルの一覧（元のパスと今の名前）を返す。
fn rename_refused(why: cian_core::ops::Refused) -> (String, Vec<serde_json::Value>) {
    use cian_core::ops::Refused;
    match why {
        Refused::Exists(name) => (format!("{name} は既にあります"), Vec::new()),
        Refused::Duplicate(name) => (format!("{name} に変えるファイルが2つ以上あります"), Vec::new()),
        Refused::Failed { name, why } => (
            format!("一括リネームに失敗したため、すべて元の名前に戻しました（{name}: {why}）"),
            Vec::new(),
        ),
        Refused::Stranded { name, why, left } => (
            format!("一括リネームに失敗し、元の名前に戻せないファイルがあります（{name}: {why}）"),
            left.iter()
                .map(|(from, now)| serde_json::json!({
                    "from": from.display().to_string(),
                    "now": now.file_name().unwrap_or_default().to_string_lossy(),
                }))
                .collect(),
        ),
    }
}

impl Session {
    // コピー・移動・削除を始める。ファイルを変える前に、進捗の通知に付ける番号を返す。
    pub(super) fn on_copy(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let which = req.params["pane"].as_str().unwrap_or("left").to_string();
        // `paths` の指定があれば使い、無ければペインのマークを使う。重複ファイルの画面で選んだファイルは、ペインのマークに反映されないためである。
        let named = paths_of(req);
        let paths = if named.is_empty() { self.targets(&which)? } else { named };
        if paths.is_empty() {
            anyhow::bail!("対象がありません");
        }
        // ローカルとリモートをまたぐかを確かめる。リモートのペインの `cwd` は接続前のローカルの場所のままで、通常のコピーではサーバに送られないためである。
        if matches!(req.method.as_str(), "copy" | "move") {
            if let Some(reply) = self.copy_across_remote(&which, req.method == "move", &paths)? {
                return Ok(reply);
            }
            if let Some(reply) = self.copy_into_archive(&which, req.method == "move", paths.len())? {
                return Ok(reply);
            }
        }
        let (kind, dest) = match req.method.as_str() {
            "copy" => (Kind::Copy, Some(self.other_cwd(&which))),
            "move" => (Kind::Move, Some(self.other_cwd(&which))),
            _ => (Kind::Delete, None),
        };
        // ウィンドウ版の確認の答えを読み、初期値は端末版と同じにする。同じ名前のファイルは、上書きの指定が無ければ飛ばす。削除はゴミ箱へ送る。
        let conflict = match req.params["conflict"].as_str() {
            Some("overwrite") => cian_core::ops::Conflict::Overwrite,
            _ => cian_core::ops::Conflict::Skip,
        };
        let mode = match req.params["mode"].as_str() {
            Some("permanent") => cian_core::ops::DeleteMode::Permanent,
            _ => cian_core::ops::DeleteMode::Trash,
        };
        let count = paths.len();
        let (op, queued) = self.jobs.start(
            jobs::Plan { kind, conflict, delete: mode },
            paths, dest, self.out.clone(),
            self.undo.clone(), self.redo.clone(),
        );
        Ok(serde_json::json!({ "op": op, "count": count, "queued": queued }))
    }

    /// コピーと移動で、片方のペインがサーバの場合に、転送を始めて返事を返す。
    /// 両方がローカルの場合は None を返す。ローカル同士のコピーは、呼び出し側が通常の方法で行う。
    fn copy_across_remote(
        &mut self,
        which: &str,
        cut: bool,
        paths: &[std::path::PathBuf],
    ) -> anyhow::Result<Option<serde_json::Value>> {
        let other = if which == "left" { "right" } else { "left" };
        let here_remote = self.pane_mut(which)?.remote_view().is_some();
        let there = {
            let p = self.pane_mut(other)?;
            (p.remote_view().map(|(_, path)| path.to_string()), p.cwd.clone())
        };
        let (there_remote, there_local) = there;
        if here_remote || there_remote.is_some() {
            let src_t = self.remotes.get(which).cloned();
            let dst_t = self.remotes.get(other).cloned();
            let plan = match (here_remote, &there_remote) {
                // Local → server.
                (false, Some(dest)) => {
                    let Some(target) = dst_t else {
                        anyhow::bail!("反対のペインはサーバに接続していません")
                    };
                    // フォルダも送る。`plan_upload` がフォルダの中を調べ、転送の処理がファイルより先にフォルダを作る。
                    jobs::Remote::Up {
                        target,
                        files: paths.to_vec(),
                        dest: dest.clone(),
                    }
                }
                // Server → local.
                (true, None) => {
                    let Some(target) = src_t else {
                        anyhow::bail!("このペインはサーバに接続していません")
                    };
                    jobs::Remote::Down {
                        target,
                        files: paths.iter().map(|p| p.display().to_string()).collect(),
                        dest: there_local,
                    }
                }
                // サーバからサーバへ、手元の PC を経由して送る。
                (true, Some(dest)) => {
                    let (Some(src), Some(dst)) = (src_t, dst_t) else {
                        anyhow::bail!("左右のどちらかのペインがサーバに接続していません")
                    };
                    // 同じサーバの中の移動は、名前の変更で行う。手元を経由すると、すべてのデータを往復させることになり、時間がかかるためである。
                    let same = src.host == dst.host
                        && src.port == dst.port
                        && src.user == dst.user;
                    if same && cut {
                        let mut moved = 0usize;
                        for p in paths {
                            let from = p.display().to_string();
                            let name =
                                from.rsplit('/').next().unwrap_or(&from).to_string();
                            cian_scp::rename(
                                &src,
                                &from,
                                &cian_scp::remote_join(dest, &name),
                            )?;
                            moved += 1;
                        }
                        return Ok(Some(serde_json::json!({
                            "renamed": moved, "remote": true,
                        })));
                    }
                    jobs::Remote::Across {
                        src,
                        dst,
                        files: paths.iter().map(|p| p.display().to_string()).collect(),
                        dest: dest.clone(),
                    }
                }
                (false, None) => unreachable!("neither side is remote"),
            };
            let count = paths.len();
            let (op, queued) = self.jobs.start_remote(plan, cut, self.limit_bps, self.out.clone());
            return Ok(Some(serde_json::json!({
                "op": op, "count": count, "queued": queued, "remote": true,
            })));
        }
        Ok(None)
    }

    /// コピーで、もう一方のペインが zip の中を表示している場合に、zip へ追加する件数を返す。
    /// zip の中でない場合は None を返す。zip への書き込みは、利用者が画面で確認した後に `zipadd` が行う。
    fn copy_into_archive(&mut self, which: &str, cut: bool, count: usize) -> anyhow::Result<Option<serde_json::Value>> {
        let into = {
            let other = self.pane_mut(if which == "left" { "right" } else { "left" })?;
            other.archive_view().map(|(a, sub)| (a.to_path_buf(), sub.to_string()))
        };
        if let Some((archive, sub)) = into {
            if cut {
                anyhow::bail!("zip へはコピー（追加）だけできます。移動はできません");
            }
            if !zip_writable(&archive) {
                anyhow::bail!("この形式のアーカイブは書き換えられません");
            }
            // `copy` は書き込まず、確認のダイアログに出す内容だけを返す。書き込むのは `zipadd` である。
            return Ok(Some(serde_json::json!({
                "zipadd": {
                    "archive": archive.display().to_string(),
                    "sub": sub,
                    "count": count,
                }
            })));
        }
        Ok(None)
    }

    // 選択したファイルを、後で貼り付けるために記録する。反対側のペインへ直接送る `c`・`m` と違い、行き先を後から開ける。
    pub(super) fn on_clip(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let which = req.params["pane"].as_str().unwrap_or("left").to_string();
        let op = match req.params["op"].as_str() {
            Some("cut") => cian_core::clip::Op::Cut,
            _ => cian_core::clip::Op::Copy,
        };
        let paths = self.targets(&which)?;
        if paths.is_empty() {
            anyhow::bail!("対象がありません");
        }
        let count = paths.len();
        self.clip = Some(cian_core::clip::Clipboard { paths, op });
        Ok(serde_json::json!({
            "held": count,
            "op": if op == cian_core::clip::Op::Cut { "cut" } else { "copy" },
        }))
    }

    pub(super) fn on_paste(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let which = req.params["pane"].as_str().unwrap_or("left").to_string();
        let dest = self.pane_mut(&which)?.cwd.clone();
        // `plan` の2つ目の引数は、OS のクリップボードを読む処理である。エンジンは読まないため、空を返す `Vec::new` を渡す。
        let (paths, op) =
            match cian_core::clip::plan(self.clip.as_ref(), Vec::new, &dest) {
                cian_core::clip::Paste::Empty => {
                    anyhow::bail!("クリップボードは空です")
                }
                cian_core::clip::Paste::AlreadyHere => {
                    anyhow::bail!("既にこのディレクトリです")
                }
                cian_core::clip::Paste::Go { paths, op, .. } => (paths, op),
            };
        let kind = if op == cian_core::clip::Op::Cut { Kind::Move } else { Kind::Copy };
        if !cian_core::clip::survives(op) {
            self.clip = None;
        }
        let count = paths.len();
        // 端末版の貼り付けと同じく、同じ名前のファイルは飛ばす。上書きすると、元のファイルを戻せないためである。
        let (job, queued) = self.jobs.start(
            jobs::Plan::of(kind), paths, Some(dest), self.out.clone(),
            self.undo.clone(), self.redo.clone(),
        );
        // コピーと移動のどちらを行ったかを返す。貼り付けのキーは共通で、前端にはどちらになったか分からないためである。
        Ok(serde_json::json!({
            "op": job,
            "queued": queued,
            "count": count,
            "kind": if matches!(kind, Kind::Move) { "move" } else { "copy" },
        }))
    }

    // 現在のディレクトリより下のファイル数と行数を集計する。計算は cian-core が行う。
    pub(super) fn on_count(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let which = req.params["pane"].as_str().unwrap_or("left").to_string();
        let paths = self.targets(&which)?;
        let o = cian_core::count::Options::default();
        let r = cian_core::count::count(&paths, &o);
        Ok(serde_json::json!({
            "files": r.total.files,
            "steps": r.total.steps(&o),
            "lines": r.total.total,
            "blank": r.total.blank,
            "comments": r.total.comment,
            "truncated": r.truncated,
            "by_ext": r.by_ext.iter().take(20).map(|(e, c)| serde_json::json!({
                "ext": if e.is_empty() { "(拡張子なし)" } else { e },
                "files": c.files,
                "steps": c.steps(&o),
            })).collect::<Vec<_>>(),
        }))
    }

    pub(super) fn on_attr(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let which = req.params["pane"].as_str().unwrap_or("left").to_string();
        let (path, name, _) = self.selected(&which)?;
        let a = cian_core::attrs::read_attrs(&path)?;
        Ok(serde_json::json!({
            "name": name,
            "path": path.display().to_string(),
            "mode": a.mode.map(|m| format!("{:o}", m & 0o7777)),
            "readonly": a.readonly,
            "owner": a.owner,
            "size": a.size,
            "is_dir": a.is_dir,
        }))
    }

    pub(super) fn on_chmod(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let which = req.params["pane"].as_str().unwrap_or("left").to_string();
        let spec = req.params["spec"].as_str().unwrap_or("").trim().to_string();
        if spec.is_empty() {
            anyhow::bail!("モードを指定してください（例: 644）");
        }
        // サーバのペインでは、SFTP で権限を変更する。
        if let Some(target) = self.remotes.get(&which).cloned() {
            let mode = u32::from_str_radix(spec.trim_start_matches("0o"), 8)
                .map_err(|_| anyhow::anyhow!("8進数で入力してください（例: 644）"))?;
            let paths = self.targets(&which)?;
            for p in &paths {
                cian_scp::chmod(&target, &p.display().to_string(), mode)?;
            }
            let pane = self.pane_mut(&which)?;
            pane.reload()?;
            return Ok(serde_json::json!({ "changed": paths.len(), "spec": spec }));
        }
        let paths = self.targets(&which)?;
        for p in &paths {
            cian_core::attrs::set_mode(p, &spec)?;
        }
        let pane = self.pane_mut(&which)?;
        pane.reload()?;
        Ok(serde_json::json!({ "changed": paths.len(), "spec": spec }))
    }

    pub(super) fn on_readonly(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let which = req.params["pane"].as_str().unwrap_or("left").to_string();
        let on = req.params["on"].as_bool().unwrap_or(true);
        let paths = self.targets(&which)?;
        for p in &paths {
            cian_core::attrs::set_readonly(p, on)?;
        }
        let pane = self.pane_mut(&which)?;
        pane.reload()?;
        Ok(serde_json::json!({ "changed": paths.len(), "on": on }))
    }

    // 名前を付けずに `:touch` を実行した場合に、選択したファイルの更新時刻を今にする。名前を付けた場合は `create` が扱う。
    pub(super) fn on_touchnow(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let which = req.params["pane"].as_str().unwrap_or("left").to_string();
        let paths = self.targets(&which)?;
        for p in &paths {
            cian_core::ops::touch_now(p)?;
        }
        let pane = self.pane_mut(&which)?;
        pane.reload()?;
        Ok(serde_json::json!({ "changed": paths.len() }))
    }

    // チェックサムをワーカーで計算する。エンジンは要求を1つずつ処理し、大きなファイルではウィンドウ全体が止まるためである。
    // 呼び出しには操作の番号を返し、`jobs::start_hash` が番号を付けて進捗を通知し、最後に `hash` の通知を送る。
    pub(super) fn on_hash(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let which = req.params["pane"].as_str().unwrap_or("left").to_string();
        let kind = match req.params["kind"].as_str() {
            Some("md5") => cian_core::attrs::HashKind::Md5,
            _ => cian_core::attrs::HashKind::Sha256,
        };
        // 対象の件数に上限を付ける。結果は1つの通知でまとめて送り、多すぎると読みにくいためである。
        let paths: Vec<std::path::PathBuf> =
            self.targets(&which)?.into_iter().take(200).collect();
        if paths.is_empty() {
            anyhow::bail!("ファイルが選択されていません");
        }
        let count = paths.len();
        let (op, queued) = self.jobs.start_hash(paths, kind, self.out.clone());
        Ok(serde_json::json!({ "op": op, "queued": queued, "count": count }))
    }

    // 現在のディレクトリより下で、容量の大きい項目を探す。数分かかることがあるため、途中で取り消せるようにワーカーで実行する。
    pub(super) fn on_du(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let which = req.params["pane"].as_str().unwrap_or("left").to_string();
        let dir = match req.params["path"].as_str() {
            Some(p) => std::path::PathBuf::from(p),
            None => self.pane_mut(&which)?.cwd.clone(),
        };
        let stop = std::sync::atomic::AtomicBool::new(false);
        let rows = cian_core::du::analyze(&dir, &stop, &mut |_| {});
        Ok(serde_json::json!({
            "cwd": dir.display().to_string(),
            "rows": rows.iter().take(500).map(|e| serde_json::json!({
                "name": e.name,
                "path": e.path.display().to_string(),
                "size": e.size,
                "is_dir": e.is_dir,
            })).collect::<Vec<_>>(),
        }))
    }

    // `:renamepattern` で変更後の名前の一覧を返す。多数のファイルの名前を変える前に、利用者が確認できるようにするためである。
    pub(super) fn on_renameplan(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let which = req.params["pane"].as_str().unwrap_or("left").to_string();
        let pattern = req.params["pattern"].as_str().unwrap_or("").to_string();
        let paths = self.targets(&which)?;
        let names: Vec<String> = paths
            .iter()
            .map(|p| p.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default())
            .collect();
        let planned = cian_core::rename::plan_batch(&pattern, &names, Default::default())
            .map_err(|e| anyhow::anyhow!("{e}"))?;
        let rows: Vec<_> = names.iter().zip(planned.iter()).zip(paths.iter())
            .map(|((from, to), p)| serde_json::json!({
                "from": from, "to": to,
                "path": p.display().to_string(),
                "same": from == to,
                "clash": p.with_file_name(to).exists() && from != to,
            }))
            .collect();
        Ok(serde_json::json!({ "pattern": pattern, "rows": rows }))
    }

    pub(super) fn on_renameapply(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let rows = req.params["rows"].as_array().cloned().unwrap_or_default();
        let mut pairs: Vec<(std::path::PathBuf, std::path::PathBuf)> = Vec::new();
        for row in &rows {
            let (Some(path), Some(to)) = (row["path"].as_str(), row["to"].as_str()) else {
                continue;
            };
            let from = std::path::PathBuf::from(path);
            if from.parent().is_none() || from.file_name().is_none() {
                anyhow::bail!("{}: 親フォルダがありません", from.display());
            }
            let to = from.with_file_name(to);
            pairs.push((from, to));
        }
        // 全部のフォルダの分を1回で渡す。1件でも失敗した場合に、ほかのフォルダの分も元の名前に戻すためである。
        let (done, errors, stranded) = match cian_core::ops::rename_batch_paths(&pairs) {
            Ok(n) => {
                for (from, to) in pairs {
                    self.did(Undo::Rename { from, to });
                }
                (n, Vec::new(), Vec::new())
            }
            Err(e) => {
                let (said, left) = rename_refused(e);
                (0, vec![said], left)
            }
        };
        for which in ["left", "right"] {
            let _ = self.pane_mut(which).map(|p| p.reload());
        }
        Ok(serde_json::json!({ "renamed": done, "errors": errors, "stranded": stranded }))
    }

    // 内容が同じファイルを探す。名前ではなく内容で比べる。同じ写真のコピーは、名前が違うことが多いためである。
    pub(super) fn on_dedup(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let which = req.params["pane"].as_str().unwrap_or("left").to_string();
        let paths = self.targets(&which)?;
        let stop = std::sync::atomic::AtomicBool::new(false);
        let groups = cian_core::dedup::find_duplicates(&paths, &stop);
        Ok(serde_json::json!({
            "groups": groups.iter().map(|g| g.iter()
                .map(|p| p.display().to_string()).collect::<Vec<_>>())
                .collect::<Vec<_>>(),
        }))
    }

    // デスクトップからペインにドロップされたファイルを移動する。
    pub(super) fn on_drop(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let which = req.params["pane"].as_str().unwrap_or("left").to_string();
        let paths: Vec<std::path::PathBuf> = paths_of(req);
        if paths.is_empty() {
            anyhow::bail!("ドロップされたファイルがありません");
        }
        let dest = self.pane_mut(&which)?.cwd.clone();
        let count = paths.len();
        let (op, queued) = self.jobs.start(
            jobs::Plan::of(Kind::Move), paths, Some(dest), self.out.clone(),
            self.undo.clone(), self.redo.clone(),
        );
        Ok(serde_json::json!({ "op": op, "count": count, "queued": queued }))
    }

    // ファイル自体を OS のクリップボードに置き、Finder や Explorer でファイルとして貼り付けられるようにする。`p` はパスの文字列を置く。
    pub(super) fn on_clipfiles(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let which = req.params["pane"].as_str().unwrap_or("left").to_string();
        let paths = self.targets(&which)?;
        if paths.is_empty() {
            anyhow::bail!("対象がありません");
        }
        cian_core::fileclip::put_files(&paths)?;
        Ok(serde_json::json!({ "count": paths.len() }))
    }

    // ペインのディレクトリがあるディスクの空き容量を返す。
    pub(super) fn on_df(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let which = req.params["pane"].as_str().unwrap_or("left").to_string();
        let at = self.pane_mut(&which)?.cwd.clone();
        let d = cian_core::inspect::disk_space(&at)?;
        Ok(serde_json::json!({
            "where": at.display().to_string(),
            "total": d.total,
            "available": d.available,
            "used": d.used(),
        }))
    }

    // 選択したファイルの行数・単語数・バイト数を返す。
    pub(super) fn on_wc(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let which = req.params["pane"].as_str().unwrap_or("left").to_string();
        let paths = self.targets(&which)?;
        let mut rows = Vec::new();
        for p in paths.iter().take(500) {
            if p.is_dir() {
                continue;
            }
            if let Ok(c) = cian_core::inspect::count(p) {
                rows.push(serde_json::json!({
                    "name": p.file_name().map(|s| s.to_string_lossy().into_owned()),
                    "lines": c.lines, "words": c.words, "bytes": c.bytes,
                }));
            }
        }
        Ok(serde_json::json!({ "rows": rows }))
    }

    // 指定されたディレクトリへ、コピーか移動をする。
    pub(super) fn on_copyto(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let which = req.params["pane"].as_str().unwrap_or("left").to_string();
        let dest = req.params["dest"].as_str().unwrap_or("").trim().to_string();
        if dest.is_empty() {
            anyhow::bail!("行き先を指定してください");
        }
        let dest = std::path::PathBuf::from(shellexpand(&dest));
        if !dest.is_dir() {
            anyhow::bail!("{} はディレクトリではありません", dest.display());
        }
        let paths = self.targets(&which)?;
        if paths.is_empty() {
            anyhow::bail!("対象がありません");
        }
        let kind = if req.method == "copyto" { Kind::Copy } else { Kind::Move };
        let count = paths.len();
        let (op, queued) = self.jobs.start(
            jobs::Plan::of(kind), paths, Some(dest.clone()), self.out.clone(),
            self.undo.clone(), self.redo.clone(),
        );
        Ok(serde_json::json!({
            "op": op, "count": count, "queued": queued,
            "kind": if matches!(kind, Kind::Move) { "move" } else { "copy" },
            "dest": dest.display().to_string(),
        }))
    }

    // 1つの項目を新しい名前でコピーか移動する（転送のダイアログの `r`）。端末版と同じく、移動は名前の変更1回で行う。
    // コピーは、ファイルなら新しい名前へ直接行い、ディレクトリなら元の名前で置いてから名前を変える。
    pub(super) fn on_transferas(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let src = std::path::PathBuf::from(req.params["src"].as_str().unwrap_or(""));
        let dest_dir = std::path::PathBuf::from(req.params["dest"].as_str().unwrap_or(""));
        let name = arg(req, "name");
        // 名前が空の場合と、区切り文字が入っている場合を分けて表示する。利用者が直す箇所を分かるようにするためである。
        if name.is_empty() {
            anyhow::bail!("名前を入力してください");
        }
        if name.contains('/') || name.contains('\\') {
            anyhow::bail!("名前に区切り文字は使えません: {name}");
        }
        if !src.exists() {
            anyhow::bail!("{} がありません", src.display());
        }
        let target = dest_dir.join(&name);
        if target.exists() {
            anyhow::bail!("{} は既にあります", target.display());
        }
        if req.params["move"].as_bool().unwrap_or(false) {
            std::fs::rename(&src, &target)?;
            self.did(Undo::Moved { pairs: vec![(target.clone(), src)] });
        } else if src.is_dir() {
            // ディレクトリは、いったん元の名前でコピー先に置く。同じ名前の項目が既にある場合は、上書きせずに断る。
            let landed = dest_dir.join(src.file_name().unwrap_or_default());
            if landed != target && landed.exists() {
                anyhow::bail!("{} が既にあるため、名前を変えてコピーできません", landed.display());
            }
            cian_core::ops::copy_one(&src, &dest_dir, cian_core::ops::Conflict::Overwrite)?;
            if landed != target {
                std::fs::rename(&landed, &target)?;
            }
        } else {
            // ファイルは新しい名前へ直接コピーする。元の名前で置くと、コピー先にある同じ名前のファイルを上書きすることがあるためである。
            std::fs::copy(&src, &target)?;
        }
        for which in ["left", "right"] {
            let _ = self.pane_mut(which).map(|p| p.reload());
        }
        Ok(serde_json::json!({ "to": target.display().to_string() }))
    }

    pub(super) fn on_copyone(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let src = std::path::PathBuf::from(req.params["src"].as_str().unwrap_or(""));
        let dest = std::path::PathBuf::from(req.params["dest"].as_str().unwrap_or(""));
        if !src.exists() {
            anyhow::bail!("{} がありません", src.display());
        }
        std::fs::create_dir_all(&dest)?;
        cian_core::ops::copy_one(&src, &dest, cian_core::ops::Conflict::Overwrite)?;
        for which in ["left", "right"] {
            let _ = self.pane_mut(which).map(|p| p.reload());
        }
        Ok(serde_json::json!({ "copied": src.display().to_string() }))
    }

    // ウィンドウ版が作った文字列（比較の結果など）を、ファイルに書く。
    pub(super) fn on_writefile(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let which = req.params["pane"].as_str().unwrap_or("left").to_string();
        let name = arg(req, "name");
        // 名前が空の場合と、区切り文字が入っている場合を分けて表示する。利用者が直す箇所を分かるようにするためである。
        if name.is_empty() {
            anyhow::bail!("名前を入力してください");
        }
        if name.contains('/') || name.contains('\\') {
            anyhow::bail!("名前に区切り文字は使えません: {name}");
        }
        let at = self.pane_mut(&which)?.cwd.join(&name);
        if at.exists() {
            anyhow::bail!("{name} は既にあります");
        }
        std::fs::write(&at, req.params["text"].as_str().unwrap_or(""))?;
        self.did(Undo::Created { path: at });
        let pane = self.pane_mut(&which)?;
        pane.reload()?;
        Ok(serde_json::json!({ "wrote": name }))
    }

    // `:g/re/d` は正規表現に合う行を消し、`:v/re/d` は合う行だけを残す。
    pub(super) fn on_grepdel(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let lines: Vec<String> = lines_of(req).unwrap_or_default();
        let pattern = arg(req, "pattern");
        let keep = req.params["keep"].as_bool().unwrap_or(false);
        let re = regex::Regex::new(&pattern)
            .map_err(|e| anyhow::anyhow!("正規表現として読めません: {e}"))?;
        let out: Vec<String> = lines
            .iter()
            .filter(|l| re.is_match(l) == keep)
            .cloned()
            .collect();
        Ok(serde_json::json!({
            "lines": out,
            "removed": lines.len() - out.len(),
        }))
    }

    // `:combine` で、行を1行に連結する。間に空白を入れるかどうかを選べる。
    pub(super) fn on_combine(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let lines: Vec<String> = lines_of(req).unwrap_or_default();
        let at = req.params["at"].as_u64().unwrap_or(0) as usize;
        let count = (req.params["count"].as_u64().unwrap_or(2) as usize).max(2);
        let space = req.params["space"].as_bool().unwrap_or(true);
        if at >= lines.len() {
            anyhow::bail!("行がありません");
        }
        let end = (at + count).min(lines.len());
        // 連結する前に各行の前後の空白を取り除く。残すと、連結した箇所に余分な空白が入るためである。
        let joined = lines[at..end]
            .iter()
            .map(|l| l.trim())
            .collect::<Vec<_>>()
            .join(if space { " " } else { "" });
        let mut out = lines[..at].to_vec();
        out.push(joined);
        out.extend_from_slice(&lines[end..]);
        Ok(serde_json::json!({ "lines": out, "joined": end - at }))
    }

    // アクセスを拒否されたコピーか移動を、管理者の権限で実行し直す（Windows の UAC）。
    // 別のプロセスが処理するため進捗は表示せず、終わるまで待って結果を返す。
    pub(super) fn on_elevate(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let dest = std::path::PathBuf::from(arg(req, "dest"));
        let move_after = req.params["kind"].as_str() == Some("move");
        let paths = paths_of(req);
        if paths.is_empty() || dest.as_os_str().is_empty() {
            anyhow::bail!("やり直す対象がありません");
        }
        let items: Vec<cian_core::elevate::CopyItem> = paths
            .iter()
            .map(|src| cian_core::elevate::CopyItem {
                src: src.clone(),
                dest_dir: dest.clone(),
            })
            .collect();
        let n = items.len();
        // `mode: "backup"` は、cian 自身の管理者の権限で、ACL に関わらず読み書きする。ほかの値では、管理者のプロセスを新しく起動する。
        // どちらを使うかは利用者がウィンドウ版で選ぶ。cian を管理者として起動している場合は `backup` を使う。
        if req.params["mode"].as_str() == Some("backup") {
            // 同じ名前のファイルの扱いは、失敗した転送の答えを引き継ぐ。答えが無い場合は、元に戻せない上書きを避けて飛ばす。
            let conflict = if req.params["conflict"].as_str() == Some("overwrite") {
                cian_core::ops::Conflict::Overwrite
            } else {
                cian_core::ops::Conflict::Skip
            };
            let report = cian_core::backup::backup_copy(&items, move_after, conflict);
            if let Some(first) = report.errors.first() {
                anyhow::bail!("{first}");
            }
        } else {
            cian_core::elevate::elevated_copy(&items, move_after)?;
        }
        self.left.now().reload()?;
        self.right.now().reload()?;
        Ok(serde_json::json!({
            "done": n,
            "left": PaneView::of(self.left.get()),
            "right": PaneView::of(self.right.get()),
        }))
    }

    pub(super) fn on_stat(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let path = std::path::PathBuf::from(arg(req, "path"));
        let meta = std::fs::metadata(&path).ok();
        Ok(serde_json::json!({
            "exists": meta.is_some(),
            "is_dir": meta.as_ref().map(|m| m.is_dir()).unwrap_or(false),
            "len": meta.as_ref().map(|m| m.len()).unwrap_or(0),
        }))
    }

    // 転送の確認で表示する、ファイルの数と大きさを返す。フォルダを「1 件」と表示しても、中身の量が分からないためである。
    // 転送と同じ `plan_upload` で数える。サーバのフォルダの中は数えない。ディレクトリごとに通信が必要で、確認の表示に時間がかかるためである。
    pub(super) fn on_transferplan(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let paths = paths_of(req);
        let mut files = 0usize;
        let mut bytes = 0u64;
        let mut rows = Vec::new();
        for p in &paths {
            let plan = cian_scp::plan_upload(p, "/").unwrap_or_default();
            let n = plan.files.len();
            let b: u64 = plan
                .files
                .iter()
                .filter_map(|(f, _)| std::fs::metadata(f).ok().map(|m| m.len()))
                .sum();
            files += n;
            bytes += b;
            rows.push(serde_json::json!({
                "name": p.file_name().map(|s| s.to_string_lossy().into_owned()),
                "is_dir": p.is_dir(),
                "files": n,
                "bytes": b,
            }));
        }
        Ok(serde_json::json!({ "files": files, "bytes": bytes, "rows": rows }))
    }

    // 同じディレクトリの中で名前を変える。パスは受け付けず、別のディレクトリへの移動は `move` が行う。
    pub(super) fn on_rename(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let which = req.params["pane"].as_str().unwrap_or("left").to_string();
        let to = req.params["name"].as_str().unwrap_or("").trim().to_string();
        if to.is_empty() {
            anyhow::bail!("名前が空です");
        }
        if to.contains('/') || to.contains('\\') {
            anyhow::bail!("名前に区切り文字は使えません: {to}");
        }
        let (from, _, _) = self.selected(&which)?;
        let dest = from.with_file_name(&to);
        // 同じ名前がある場合と、権限が無いなどのほかの失敗を分けて表示する。
        // 権限の失敗を「既にあります」と表示すると、利用者が、存在しない同名のファイルを探すことになるためである。
        cian_core::ops::rename_in_place(&from, &to).map_err(|e| {
            if dest.symlink_metadata().is_ok() {
                anyhow::anyhow!("{to} は既にあります")
            } else {
                anyhow::anyhow!("{to} に変えられません: {}", e.root_cause())
            }
        })?;
        self.did(Undo::Rename { from: from.clone(), to: dest });
        let pane = self.pane_mut(&which)?;
        pane.reload()?;
        self.view(&which)
    }

    // 指定のペインのディレクトリに、新しいファイルかディレクトリを作る。
    pub(super) fn on_create(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let which = req.params["pane"].as_str().unwrap_or("left").to_string();
        let name = arg(req, "name");
        let dir = req.params["dir"].as_bool().unwrap_or(false);
        if name.is_empty() {
            anyhow::bail!("名前が空です");
        }
        let pane = self.pane_mut(&which)?;
        let at = pane.cwd.clone();
        let made = if dir && req.params["deep"].as_bool().unwrap_or(false) {
            // `:mkdir -p a/b/c` の取り消しのために、作る前には無かったディレクトリのうち、一番上のものを記録する。
            // 元からあるディレクトリを記録すると、取り消したときに消える。
            let full = at.join(&name);
            let top = full.ancestors().take_while(|p| !p.exists()).last().map(|p| p.to_path_buf());
            std::fs::create_dir_all(&full)?;
            top
        } else if dir {
            Some(cian_core::ops::create_dir(&at, &name)?)
        } else if req.params["touch"].as_bool().unwrap_or(false) && at.join(&name).exists() {
            // 既にあるファイルに `:touch` を実行した場合は、コマンドの touch と同じく、失敗にせず更新時刻を今にする。
            let full = at.join(&name);
            std::fs::OpenOptions::new().append(true).open(&full)?;
            filetime_now(&full)?;
            // 作っていないため、取り消しの記録に入れない。入れると、取り消したときに元からあるファイルが消える。
            None
        } else {
            Some(cian_core::ops::create_file(&at, &name)?)
        };
        if let Some(path) = made {
            self.did(Undo::Created { path });
        }
        let pane = self.pane_mut(&which)?;
        pane.reload()?;
        self.view(&which)
    }

    // 直前の操作を1つ取り消すか、取り消した操作を1つやり直す。
    pub(super) fn on_undo(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let taking = if req.method == "undo" { &self.undo } else { &self.redo };
        let Some(step) = taking.pop() else {
            anyhow::bail!(
                "{}操作はありません",
                if req.method == "undo" { "取り消せる" } else { "やり直せる" }
            );
        };
        let undoing = req.method == "undo";
        if undoing {
            if let Some(back) = step.inverted() {
                self.redo.push(back);
            }
        } else if let Some(back) = step.inverted() {
            self.undo.push(back);
        }
        let said = step.describe(undoing);
        match &step {
            Undo::Rename { from, to } => {
                let name = from
                    .file_name()
                    .map(|s| s.to_string_lossy().into_owned())
                    .unwrap_or_default();
                cian_core::ops::rename_in_place(to, &name)?;
            }
            Undo::Created { path } => {
                use cian_core::ops::NotUndone;
                cian_core::ops::undo_create(path).map_err(|e| match e {
                    NotUndone::Refused(why) => why,
                    NotUndone::Trash(why) => {
                        // ファイルは残っているため、もう一度取り消せるように記録へ戻す。
                        self.undo.push(step.clone());
                        why.context(format!("{} をゴミ箱へ移せないため、残しました", path.display()))
                    }
                })?;
            }
            Undo::Moved { pairs } => {
                for (now, was) in pairs {
                    if let Some(parent) = was.parent() {
                        cian_core::ops::move_one(
                            now,
                            parent,
                            cian_core::ops::Conflict::Skip,
                        )?;
                    }
                }
            }
            // `Copied` だけは、取り消しとやり直しで処理が違う。取り消しは作ったファイルをゴミ箱へ移し、やり直しはもう一度コピーする。
            Undo::Copied { srcs, dest, .. } if !undoing => self.redo_copy(srcs, dest)?,
            Undo::Copied { srcs, dest, paths } => self.undo_copy(srcs, dest, paths)?,
        }
        self.left.now().reload()?;
        self.right.now().reload()?;
        Ok(serde_json::json!({
            "said": said,
            "left": PaneView::of(self.left.get()),
            "right": PaneView::of(self.right.get()),
        }))
    }

    /// コピーをやり直す。新しく作るファイルを、コピーの前に調べて取り消しの記録に入れる。
    /// コピーの後では行き先にすべてのファイルがあり、`copy_creates` が空を返すためである。
    fn redo_copy(&mut self, srcs: &[std::path::PathBuf], dest: &std::path::Path) -> anyhow::Result<()> {
        let made = cian_core::ops::copy_creates(srcs, dest);
        for src in srcs {
            // 同じ名前のファイルがあれば飛ばす。取り消しの後に、利用者が作った別のファイルを上書きしないためである。
            cian_core::ops::copy_one(
                src,
                dest,
                cian_core::ops::Conflict::Skip,
            )?;
        }
        self.undo.amend_top(|top| {
            if let Undo::Copied { paths, .. } = top {
                *paths = made;
            }
        });
        Ok(())
    }

    /// コピーを取り消す。コピーが作ったファイルのうち、残っているものをゴミ箱へ移す。
    /// 移せなかったファイルは取り消しの記録に戻し、もう一度取り消せるようにする。
    fn undo_copy(
        &mut self,
        srcs: &[std::path::PathBuf],
        dest: &std::path::Path,
        paths: &[std::path::PathBuf],
    ) -> anyhow::Result<()> {
        // `paths` はコピーの前に作るため、コピーに失敗したファイルも含む。実際にあるファイルだけを対象にし、無意味なエラーを出さない。
        let here: Vec<_> =
            paths.iter().filter(|p| p.exists()).cloned().collect();
        // 完全には削除せず、ゴミ箱へ移す。誤って取り消した場合に、ファイルを戻せるようにするためである。
        let r = cian_core::ops::delete_many(
            &here,
            cian_core::ops::DeleteMode::Trash,
        );
        if let Some(first) = r.errors.first().cloned() {
            // 移せなかったファイルだけを取り消しの記録に戻す。権限が無くて失敗した場合に、利用者が権限を直してからもう一度取り消せるようにするためである。
            let left: Vec<_> =
                here.into_iter().filter(|p| p.exists()).collect();
            if !left.is_empty() {
                // やり直しの記録からは外す。一部のファイルが残っており、やり直す内容が決まらないためである。
                self.redo.pop();
                self.undo.push(Undo::Copied {
                    srcs: srcs.to_vec(),
                    dest: dest.to_path_buf(),
                    paths: left,
                });
            }
            anyhow::bail!("{first}");
        }
        Ok(())
    }
}

#[cfg(test)]
mod rename_tests {
    use super::*;

    /// 2つのフォルダにまたがる一括リネームで1件が失敗した場合に、もう片方のフォルダの分も戻ることを確かめる。
    /// 失敗すると、一部のフォルダのファイルだけ名前が変わったまま残る。
    #[test]
    fn a_failure_in_one_folder_puts_the_other_back() {
        let d = tempfile::tempdir().unwrap();
        for dir in ["one", "two"] {
            std::fs::create_dir(d.path().join(dir)).unwrap();
            std::fs::write(d.path().join(dir).join("a.txt"), dir).unwrap();
        }
        let (out, _rx) = Out::piped();
        let mut s = Session::new(d.path().to_path_buf(), out).unwrap();
        let row = |dir: &str, to: &str| {
            serde_json::json!({ "path": d.path().join(dir).join("a.txt").display().to_string(), "to": to })
        };
        // 255 バイトを超える名前は OS が受け付けないため、2件目が実際に失敗する。
        let rows = serde_json::json!({ "rows": [row("one", "b.txt"), row("two", &"x".repeat(300))] });
        let req = Request { id: 1, method: "renameapply".into(), params: rows };
        let r = s.on_renameapply(&req).unwrap();
        assert_eq!(r["renamed"], 0);
        assert_eq!(r["stranded"], serde_json::json!([]), "全件を戻せている");
        assert!(r["errors"][0].as_str().unwrap().contains("すべて元の名前に戻しました"), "{r}");
        for dir in ["one", "two"] {
            assert_eq!(std::fs::read_to_string(d.path().join(dir).join("a.txt")).unwrap(), dir);
        }
    }
}

#[cfg(test)]
mod undo_create_tests {
    use super::*;
    use cian_core::test_trash::{moved_to, REFUSED};

    /// 一時フォルダを左右のペインに開いた Session を作る。
    fn session() -> (tempfile::TempDir, Session) {
        let d = tempfile::tempdir().unwrap();
        let s = Session::new(d.path().to_path_buf(), Out::piped().0).unwrap();
        (d, s)
    }

    fn create(s: &mut Session, params: serde_json::Value) {
        s.on_create(&Request { id: 1, method: "create".into(), params }).unwrap();
    }

    fn undo(s: &mut Session) -> Result<String, String> {
        let req = Request { id: 2, method: "undo".into(), params: serde_json::json!({}) };
        s.on_undo(&req).map(|r| r["said"].as_str().unwrap().to_string()).map_err(|e| e.to_string())
    }

    /// 既にあるファイルに `:touch` を実行して取り消しても、ファイルと中身が残ることを確かめる。
    #[test]
    fn undoing_a_touch_keeps_a_file_that_was_already_there() {
        let (d, mut s) = session();
        let file = d.path().join("mine.txt");
        std::fs::write(&file, "元からある中身").unwrap();
        create(&mut s, serde_json::json!({ "name": "mine.txt", "touch": true }));
        let _ = undo(&mut s);
        assert_eq!(std::fs::read_to_string(&file).ok().as_deref(), Some("元からある中身"));
    }

    /// `:mkdir -p` の取り消しが、元からあるディレクトリを残し、新しく作った階層だけを片付けることを確かめる。
    #[test]
    fn undoing_mkdir_p_keeps_directories_that_were_already_there() {
        let (d, mut s) = session();
        std::fs::create_dir(d.path().join("old")).unwrap();
        create(&mut s, serde_json::json!({ "name": "old", "dir": true, "deep": true }));
        let _ = undo(&mut s);
        assert!(d.path().join("old").is_dir(), "元からある空のディレクトリが消えている");

        create(&mut s, serde_json::json!({ "name": "old/new/deep", "dir": true, "deep": true }));
        let r = undo(&mut s);
        assert!(d.path().join("old").is_dir(), "元からある親のディレクトリが消えている");
        let new = d.path().join("old").join("new");
        assert!(r.is_ok() && !new.exists() && moved_to(&new).is_some(), "{r:?}");
    }

    /// 作成した後に編集したファイルを、作成の取り消しがゴミ箱へ移すことと、移せない場合は残すことを確かめる。
    #[test]
    fn undoing_a_create_never_destroys_what_was_written() {
        let (d, mut s) = session();
        create(&mut s, serde_json::json!({ "name": "cian-undo-test.txt" }));
        let file = d.path().join("cian-undo-test.txt");
        std::fs::write(&file, "後から書いた中身").unwrap();
        let r = undo(&mut s);
        assert!(r.as_ref().is_ok_and(|said| said.contains("ゴミ箱")) && !file.exists(), "{r:?}");
        let kept = moved_to(&file).expect("ゴミ箱へ移していない");
        assert_eq!(std::fs::read_to_string(kept).unwrap(), "後から書いた中身");

        create(&mut s, serde_json::json!({ "name": REFUSED }));
        let stuck = d.path().join(REFUSED);
        std::fs::write(&stuck, "後から書いた中身").unwrap();
        for again in ["1回目", "2回目"] {
            let r = undo(&mut s);
            assert!(r.as_ref().is_err_and(|why| why.contains("残しました")), "{again}: {r:?}");
            assert_eq!(std::fs::read_to_string(&stuck).unwrap(), "後から書いた中身", "{again}");
        }
    }
}
