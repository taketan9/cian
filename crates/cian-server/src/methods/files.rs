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

impl Session {
    // The operations. Each answers with the number it will report
    // under, before it has touched anything.
    pub(super) fn on_copy(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let which = req.params["pane"].as_str().unwrap_or("left").to_string();
        // Named paths where the caller has them, marks otherwise.
        //
        // A review screen has already decided which rows it means —
        // the dupes it ticked are not the pane's marks and must not
        // have to become them first. Marking them to delete them
        // would leave the marks behind on whatever survived.
        let named = paths_of(req);
        let paths = if named.is_empty() { self.targets(&which)? } else { named };
        if paths.is_empty() {
            anyhow::bail!("対象がありません");
        }
        // **Does this cross the local/remote boundary?** A remote
        // pane's `cwd` still points at the directory it walked in
        // from, so an ordinary copy went *there* and reported "1
        // copied" while the server was never touched. Same shape as
        // the zip below, and the same silence.
        if matches!(req.method.as_str(), "copy" | "move") {
            let other = if which == "left" { "right" } else { "left" };
            let here_remote = self.pane_mut(&which)?.remote_view().is_some();
            let there = {
                let p = self.pane_mut(other)?;
                (p.remote_view().map(|(_, path)| path.to_string()), p.cwd.clone())
            };
            let (there_remote, there_local) = there;
            if here_remote || there_remote.is_some() {
                let cut = req.method == "move";
                let src_t = self.remotes.get(&which).cloned();
                let dst_t = self.remotes.get(other).cloned();
                let plan = match (here_remote, &there_remote) {
                    // Local → server.
                    (false, Some(dest)) => {
                        let Some(target) = dst_t else {
                            anyhow::bail!("そのペインはサーバに繋がっていません")
                        };
                        // Directories go too now — `plan_upload`
                        // walks the tree and the job makes each
                        // folder before the files in it. They used to
                        // be filtered out here, because SFTP has no
                        // recursive put and half a folder is worse
                        // than none.
                        jobs::Remote::Up {
                            target,
                            files: paths.clone(),
                            dest: dest.clone(),
                        }
                    }
                    // Server → local.
                    (true, None) => {
                        let Some(target) = src_t else {
                            anyhow::bail!("このペインはサーバに繋がっていません")
                        };
                        jobs::Remote::Down {
                            target,
                            files: paths.iter().map(|p| p.display().to_string()).collect(),
                            dest: there_local,
                        }
                    }
                    // Server → server, relayed through here.
                    (true, Some(dest)) => {
                        let (Some(src), Some(dst)) = (src_t, dst_t) else {
                            anyhow::bail!("どちらかのペインがサーバに繋がっていません")
                        };
                        // **The same server twice is a rename, not a
                        // round trip.** Relaying a move between two
                        // directories on one machine would pull every
                        // byte down and push it back up to end where
                        // the server could have put it instantly —
                        // and would break the atomicity a rename has.
                        let same = src.host == dst.host
                            && src.port == dst.port
                            && src.user == dst.user;
                        if same && cut {
                            let mut moved = 0usize;
                            for p in &paths {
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
                            return Ok(serde_json::json!({
                                "renamed": moved, "remote": true,
                            }));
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
                return Ok(serde_json::json!({
                    "op": op, "count": count, "queued": queued, "remote": true,
                }));
            }
        }
        // **Is the other pane inside a zip?** `enter_archive` leaves
        // `cwd` alone — an archive view is synthetic, and the pane
        // still remembers the directory it walked in from. So the
        // copy went to *that* directory, dropped the file beside the
        // archive, and said "copied": right message, wrong place, no
        // way to tell from the screen. The terminal build has asked
        // "add to the zip?" since it could read one (actions.rs:92).
        if matches!(req.method.as_str(), "copy" | "move") {
            let into = {
                let other = self.pane_mut(if which == "left" { "right" } else { "left" })?;
                other.archive_view().map(|(a, sub)| (a.to_path_buf(), sub.to_string()))
            };
            if let Some((archive, sub)) = into {
                if req.method == "move" {
                    anyhow::bail!("zip へはコピー（追加）だけです。移動はできません");
                }
                if !zip_writable(&archive) {
                    anyhow::bail!("これは書き換えられない形式です");
                }
                // The window asks before this call, the way it asks
                // before every other write; the engine answers with
                // what it would do so the sheet can name it.
                // What it *would* do, so the window can name it in
                // the confirmation. Nothing is written until `zipadd`.
                return Ok(serde_json::json!({
                    "zipadd": {
                        "archive": archive.display().to_string(),
                        "sub": sub,
                        "count": paths.len(),
                    }
                }));
            }
        }
        let (kind, dest) = match req.method.as_str() {
            "copy" => (Kind::Copy, Some(self.other_cwd(&which))),
            "move" => (Kind::Move, Some(self.other_cwd(&which))),
            _ => (Kind::Delete, None),
        };
        // The window's answer to the confirmation, with the terminal
        // build's defaults: an existing destination is skipped unless
        // overwriting was asked for by name, and a delete goes to the
        // trash unless "permanent" was.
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

    // Hold the selection for a later paste, and drop it somewhere
    // else. `c`/`m` go straight to the other pane; this is the other
    // half of the pair, for when the destination is not on screen yet.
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
        // The engine has no system clipboard of its own — the window
        // is the only thing here that can see one, and it has not been
        // asked for yet. `plan` takes the fallback as a closure for
        // exactly this: the day it can, it is one argument.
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
        // Skip, as the terminal build's paste does: what is already
        // there survives, and pasting again is cheap.
        let (job, queued) = self.jobs.start(
            jobs::Plan::of(kind), paths, Some(dest), self.out.clone(),
            self.undo.clone(), self.redo.clone(),
        );
        // Which it is, said back: the key pressed was "paste" either
        // way, and only the register knew whether that meant a copy.
        Ok(serde_json::json!({
            "op": job,
            "queued": queued,
            "count": count,
            "kind": if matches!(kind, Kind::Move) { "move" } else { "copy" },
        }))
    }

    // ---- What is here, measured rather than felt ----
    //
    // Every one of these already exists in cian-core, written and
    // tested for the terminal build. The engine's whole job is to let
    // the window ask; none of the answering happens here.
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
        // On a server it is the same intention and a different call.
        // cian-tui's remote pane answers the local keys (A/a/r/d);
        // `:chmod` is the one that stopped at the boundary, so a mode
        // on a server meant leaving cian for a shell.
        if let Some(target) = self.remotes.get(&which).cloned() {
            let mode = u32::from_str_radix(spec.trim_start_matches("0o"), 8)
                .map_err(|_| anyhow::anyhow!("8進で書いてください（例: 644）"))?;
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

    // `:touch` with no name: the clock on what is selected, moved to
    // now. Making a file is the `create` op with
    // `touch: true`, the other half of the same verb — which half you
    // get depends on whether a name was typed, as in `touch(1)`.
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

    // Checksums, on a worker. **A checksum of something large is the
    // one "quick look" in here that is not quick**, and the engine
    // answers one request at a time — so computing it here held the
    // whole window for as long as the disk took (所見 S3). The call
    // hands back an operation number; `jobs::start_hash` reports
    // progress against it and ends with a `hash` event.
    pub(super) fn on_hash(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let which = req.params["pane"].as_str().unwrap_or("left").to_string();
        let kind = match req.params["kind"].as_str() {
            Some("md5") => cian_core::attrs::HashKind::Md5,
            _ => cian_core::attrs::HashKind::Sha256,
        };
        // The cap is the same as before, and it is on the selection
        // rather than on the time: two hundred checksums is a list
        // nobody reads, and the rows all travel in one event.
        let paths: Vec<std::path::PathBuf> =
            self.targets(&which)?.into_iter().take(200).collect();
        if paths.is_empty() {
            anyhow::bail!("ファイルが選択されていません");
        }
        let count = paths.len();
        let (op, queued) = self.jobs.start_hash(paths, kind, self.out.clone());
        Ok(serde_json::json!({ "op": op, "queued": queued, "count": count }))
    }

    // What is biggest here. On a worker with a cancel flag, because
    // pointed at a home directory it is minutes rather than seconds.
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

    // ---- Bulk rename ----
    //
    // The plan first, always. `:renamepattern` can rename a hundred
    // files, and the one thing that makes that safe is seeing the
    // hundred new names before any of them exists.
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
        let mut done = 0usize;
        let mut errors: Vec<String> = Vec::new();
        // **入れ替え（a↔b）を通すために、フォルダごとに二段で改名する。**
        //
        // ここは1件ずつ `rename_in_place` を呼んでいて、`a → b` の
        // 時点で `b` がまだ在るので断られる。断らずに上書きすると
        // `b` が消える。ただし一括では巡回を解く手順が
        // 要る。端末版は前から二段でやっていて、ウィンドウ版だけ素朴な繰り返し
        // だった。`ops::rename_batch` に出して両方から呼ぶ。
        let mut by_dir: std::collections::BTreeMap<std::path::PathBuf, Vec<(String, String)>> =
            Default::default();
        for row in &rows {
            let (Some(path), Some(to)) = (row["path"].as_str(), row["to"].as_str()) else {
                continue;
            };
            let from = std::path::PathBuf::from(path);
            let (Some(dir), Some(name)) = (from.parent(), from.file_name()) else {
                errors.push(format!("{}: 親フォルダがありません", from.display()));
                continue;
            };
            by_dir
                .entry(dir.to_path_buf())
                .or_default()
                .push((name.to_string_lossy().into_owned(), to.to_string()));
        }
        for (dir, pairs) in by_dir {
            match cian_core::ops::rename_batch(&dir, &pairs) {
                Ok(n) => {
                    for (from, to) in &pairs {
                        self.did(Undo::Rename {
                            from: dir.join(from),
                            to: dir.join(to),
                        });
                    }
                    done += n;
                }
                // ウィンドウ版の画面は日本語で言う（エンジンのほかの断りと揃える）。
                Err(e) => errors.push(match &e {
                    cian_core::ops::Refused::Exists(name) => {
                        format!("{name} はすでにあります")
                    }
                    cian_core::ops::Refused::Duplicate(name) => {
                        format!("{name} へ行く名前が2つあります")
                    }
                    cian_core::ops::Refused::Failed { .. } => e.to_string(),
                }),
            }
        }
        for which in ["left", "right"] {
            let _ = self.pane_mut(which).map(|p| p.reload());
        }
        Ok(serde_json::json!({ "renamed": done, "errors": errors }))
    }

    // Files with the same contents. Compared by content, not by name —
    // which is the whole reason to ask, since two copies of a photo
    // rarely share a name.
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

    // Files dropped onto a pane from the desktop. A move, like a drag
    // between two folders anywhere else.
    pub(super) fn on_drop(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let which = req.params["pane"].as_str().unwrap_or("left").to_string();
        let paths: Vec<std::path::PathBuf> = paths_of(req);
        if paths.is_empty() {
            anyhow::bail!("落とされたものがありません");
        }
        let dest = self.pane_mut(&which)?.cwd.clone();
        let count = paths.len();
        let (op, queued) = self.jobs.start(
            jobs::Plan::of(Kind::Move), paths, Some(dest), self.out.clone(),
            self.undo.clone(), self.redo.clone(),
        );
        Ok(serde_json::json!({ "op": op, "count": count, "queued": queued }))
    }

    // The files themselves onto the OS clipboard, so Finder or
    // Explorer pastes the files rather than their names. `p` puts the
    // path text there; conflating the two is how you end up pasting a
    // path into a folder.
    pub(super) fn on_clipfiles(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let which = req.params["pane"].as_str().unwrap_or("left").to_string();
        let paths = self.targets(&which)?;
        if paths.is_empty() {
            anyhow::bail!("対象がありません");
        }
        cian_core::fileclip::put_files(&paths)?;
        Ok(serde_json::json!({ "count": paths.len() }))
    }

    // Free space on the disk this pane is on.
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

    // Lines, words and bytes, for the selection.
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

    // Copy or move to somewhere that is not the other pane.
    pub(super) fn on_copyto(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let which = req.params["pane"].as_str().unwrap_or("left").to_string();
        let dest = req.params["dest"].as_str().unwrap_or("").trim().to_string();
        if dest.is_empty() {
            anyhow::bail!("行き先がありません");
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

    // One named file to one named directory. Used by the comparison
    // screen's `>` and `<`, where the two sides are not the two panes.
    // A single item copied or moved under a new name — the `r` answer
    // on the transfer sheet. The terminal build's shape (actions.rs,
    // TransferAs): a move is one rename; a copy lands under its own
    // name first and is then renamed, so the copy machinery stays one.
    pub(super) fn on_transferas(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let src = std::path::PathBuf::from(req.params["src"].as_str().unwrap_or(""));
        let dest_dir = std::path::PathBuf::from(req.params["dest"].as_str().unwrap_or(""));
        let name = arg(req, "name");
        // **断る理由を分けて言う。** 「正しくありません」は、空だった
        // のか区切り文字が入っていたのかを言っていない。直すのに
        // 要るのはそこ。どちらの言い方も、この前端に既にある
        // （`名前を入れてください` / `名前に区切り文字は使えません`）。
        if name.is_empty() {
            anyhow::bail!("名前を入れてください");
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
            // A directory has to land under its own name first. If
            // that spot is taken, going through it would overwrite a
            // bystander on the way — refusing is the only safe answer.
            let landed = dest_dir.join(src.file_name().unwrap_or_default());
            if landed != target && landed.exists() {
                anyhow::bail!("{} が既にあり、経由できません", landed.display());
            }
            cian_core::ops::copy_one(&src, &dest_dir, cian_core::ops::Conflict::Overwrite)?;
            if landed != target {
                std::fs::rename(&landed, &target)?;
            }
        } else {
            // A file goes straight to its new name — no stop at the
            // old one, which may be occupied by something unrelated.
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

    // Write text the window composed — a comparison saved as a file.
    pub(super) fn on_writefile(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let which = req.params["pane"].as_str().unwrap_or("left").to_string();
        let name = arg(req, "name");
        // **断る理由を分けて言う。** 「正しくありません」は、空だった
        // のか区切り文字が入っていたのかを言っていない。直すのに
        // 要るのはそこ。どちらの言い方も、この前端に既にある
        // （`名前を入れてください` / `名前に区切り文字は使えません`）。
        if name.is_empty() {
            anyhow::bail!("名前を入れてください");
        }
        if name.contains('/') || name.contains('\\') {
            anyhow::bail!("名前に区切り文字は使えません: {name}");
        }
        let at = self.pane_mut(&which)?.cwd.join(&name);
        if at.exists() {
            anyhow::bail!("{name} はすでにあります");
        }
        std::fs::write(&at, req.params["text"].as_str().unwrap_or(""))?;
        self.did(Undo::Created { path: at });
        let pane = self.pane_mut(&which)?;
        pane.reload()?;
        Ok(serde_json::json!({ "wrote": name }))
    }

    // `:g/re/d` and `:v/re/d` — keep or drop every matching line.
    //
    // The one line operation that is a *filter* rather than a
    // transform, and the one people reach for on a log: "everything
    // except the heartbeats", in one command.
    pub(super) fn on_grepdel(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let lines: Vec<String> = lines_of(req).unwrap_or_default();
        let pattern = arg(req, "pattern");
        let keep = req.params["keep"].as_bool().unwrap_or(false);
        let re = regex::Regex::new(&pattern)
            .map_err(|e| anyhow::anyhow!("正規表現が読めません: {e}"))?;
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

    // `:combine` — join lines onto one, with a space or without.
    pub(super) fn on_combine(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let lines: Vec<String> = lines_of(req).unwrap_or_default();
        let at = req.params["at"].as_u64().unwrap_or(0) as usize;
        let count = (req.params["count"].as_u64().unwrap_or(2) as usize).max(2);
        let space = req.params["space"].as_bool().unwrap_or(true);
        if at >= lines.len() {
            anyhow::bail!("行がありません");
        }
        let end = (at + count).min(lines.len());
        // Trimmed on the way in, because joining "foo   " to "  bar"
        // with a space is three spaces nobody asked for.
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

    // Rename or delete a member of the open zip.
    //
    // cian-tui's `r` and `d` while a listing is *inside* an archive
    // (arcview.rs) — the half that makes browsing one feel like
    // browsing a folder rather than looking at one through glass. Same
    // `zip_modify`, same reason it rebuilds rather than patches.
    // Add files to the zip the *other* pane is standing in. Split
    // from `archiveedit` (which works on a member of the archive you
    // are looking at) because the archive here is the destination,
    // not the thing under the cursor.
    // Redo a transfer that hit "permission denied" with administrator
    // rights (Windows UAC). The elevated process does the work itself,
    // so there is no progress to show — cian waits and reports.
    //
    // cian-tui has had this since the first Windows session; this
    // build said "permission denied" and stopped, which on a managed
    // machine is most of what a copy into Program Files ever says.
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
        // **Two answers, one method.** `mode: "backup"` spends the
        // administrator privileges this process already holds to read
        // and write past the ACL, changing nothing; anything else
        // starts a new elevated process. Which is right depends on
        // whether cian is already running as administrator, and only
        // the person at the keyboard knows that — so the window asks
        // and passes the answer through rather than guessing here.
        if req.params["mode"].as_str() == Some("backup") {
            // The refused transfer's own answer, carried back in.
            // Defaulting to Skip is the safe half of the guess: a
            // retry that leaves an existing file alone can be run
            // again, and one that overwrote it cannot be undone.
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

    // What a transfer would actually move, before it is agreed to.
    //
    // **A folder confirmed as "1 件" is not a confirmation.** The sheet
    // named the rows and the rows were `proj/` — one line standing for
    // four thousand files and half a gigabyte over somebody else's
    // network, and no way to tell from the question.
    //
    // Counted with `plan_upload`, the same planner the transfer runs
    // on, so the sheet cannot promise a number the job then disagrees
    // with. Local sources only: walking a remote tree to answer a
    // dialog costs a round trip per directory, and the answer would
    // arrive after the person had already decided.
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

    // Rename in place. The name is a bare filename, never a path —
    // moving something is what `move` is for, and a rename that could
    // also move would make one confirm dialog have to explain two
    // things.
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
        // **断る理由は、起きたことに合わせる。** 既にある名前は
        // `rename_in_place` が断るが、失敗の理由はそれだけではない。
        // 書き込めないディレクトリでは権限で失敗し、その場合に
        // 「すでにあります」と言うと、利用者は在りもしない同名の
        // ファイルを探すことになる。会社の共有フォルダと ACL では
        // こちらのほうが多い。
        cian_core::ops::rename_in_place(&from, &to).map_err(|e| {
            if dest.symlink_metadata().is_ok() {
                anyhow::anyhow!("{to} はすでにあります")
            } else {
                anyhow::anyhow!("{to} に変えられません: {}", e.root_cause())
            }
        })?;
        self.did(Undo::Rename { from: from.clone(), to: dest });
        let pane = self.pane_mut(&which)?;
        pane.reload()?;
        self.view(&which)
    }

    // A new file or a new directory, in the pane being looked at.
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
            // `:mkdir -p a/b/c`. The undo remembers the *outermost*
            // one made, because removing that removes the chain — and
            // remembering the innermost would leave the rest behind.
            let full = at.join(&name);
            std::fs::create_dir_all(&full)?;
            let first = name.split(['/', '\\']).next().unwrap_or(&name);
            at.join(first)
        } else if dir {
            cian_core::ops::create_dir(&at, &name)?
        } else if req.params["touch"].as_bool().unwrap_or(false) && at.join(&name).exists() {
            // `:touch` on something that is already there bumps its
            // time rather than failing, which is what touch means.
            let full = at.join(&name);
            std::fs::OpenOptions::new().append(true).open(&full)?;
            filetime_now(&full)?;
            full
        } else {
            cian_core::ops::create_file(&at, &name)?
        };
        self.did(Undo::Created { path: made });
        let pane = self.pane_mut(&which)?;
        pane.reload()?;
        self.view(&which)
    }

    // One step back, whatever it was.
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
                // Straight off the disk rather than into the trash. It
                // was made a moment ago and never had anything in it;
                // putting it in the bin would leave litter to explain.
                if path.is_dir() {
                    std::fs::remove_dir(path)?;
                } else {
                    std::fs::remove_file(path)?;
                }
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
            // The one step whose two directions are different work:
            // undoing a copy deletes what it made, redoing it copies
            // again. The others are their own inverse and do not care
            // which stack they came off.
            Undo::Copied { srcs, dest, .. } if !undoing => {
                // Worked out **before** the copy: afterwards every
                // destination exists and `copy_creates` — which
                // answers "what is not there yet" — comes back empty,
                // leaving the `u` that follows with nothing to take.
                let made = cian_core::ops::copy_creates(srcs, dest);
                for src in srcs {
                    // Skip, not overwrite: undo took only what this
                    // copy created, so anything wearing one of those
                    // names now belongs to somebody else.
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
            }
            Undo::Copied { srcs, dest, paths } => {
                // Only what is still there. The list was drawn up
                // before the copy ran, so a file it never managed to
                // write is on it — and `delete_many` would report a
                // missing one as an error the person cannot act on.
                let here: Vec<_> =
                    paths.iter().filter(|p| p.exists()).cloned().collect();
                // To the trash, which is the point: this is the one
                // step that undoes by deleting, and it stays a step
                // that can itself be walked back.
                let r = cian_core::ops::delete_many(
                    &here,
                    cian_core::ops::DeleteMode::Trash,
                );
                if let Some(first) = r.errors.first().cloned() {
                    // **Put back what could not be taken.** The step
                    // came off the stack before it ran, so bailing
                    // here would spend the only chance to undo this
                    // copy on an attempt that did nothing — and the
                    // commonest cause is a permission macOS is
                    // withholding, which is exactly the case where
                    // the person fixes it and presses the key again.
                    // Only the survivors: re-listing a file already
                    // in the trash would fail the retry every time.
                    let left: Vec<_> =
                        here.into_iter().filter(|p| p.exists()).collect();
                    if !left.is_empty() {
                        // And off the redo stack: half of it is still
                        // on disk, so "do it again" no longer has one
                        // meaning.
                        self.redo.pop();
                        self.undo.push(Undo::Copied {
                            srcs: srcs.clone(),
                            dest: dest.clone(),
                            paths: left,
                        });
                    }
                    anyhow::bail!("{first}");
                }
            }
        }
        self.left.now().reload()?;
        self.right.now().reload()?;
        Ok(serde_json::json!({
            "said": said,
            "left": PaneView::of(self.left.get()),
            "right": PaneView::of(self.right.get()),
        }))
    }
}
