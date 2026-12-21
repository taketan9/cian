//! エンジンが受け付ける要求のうち、書庫（一覧・作成・展開・書庫の中の閲覧と編集）を処理する。
//! 要求の名前と処理の対応は METHODS にあり、`methods::find` が名前から処理を引く。

use crate::*;

pub(super) const METHODS: &[(&str, super::Handler)] = &[
    ("archivelist", Session::on_archivelist),
    ("compress", Session::on_compress),
    ("extract", Session::on_extract),
    ("enterarchive", Session::on_enterarchive),
    ("archiveview", Session::on_archiveview),
    ("archivesave", Session::on_archivesave),
    ("zipadd", Session::on_zipadd),
    ("archiveedit", Session::on_archiveedit),
];

impl Session {
    // ---- Archives ----
    pub(super) fn on_archivelist(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let which = req.params["pane"].as_str().unwrap_or("left").to_string();
        let (path, name, _) = self.selected(&which)?;
        if !cian_core::archive::is_archive(&path) {
            anyhow::bail!("{name} はアーカイブではありません");
        }
        let members = cian_core::archive::list(&path)?;
        Ok(serde_json::json!({
            "name": name,
            "path": path.display().to_string(),
            "members": members.iter().take(5000).map(|m| serde_json::json!({
                "name": m.name, "is_dir": m.is_dir,
                "size": m.size, "compressed": m.compressed,
            })).collect::<Vec<_>>(),
        }))
    }

    pub(super) fn on_compress(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let which = req.params["pane"].as_str().unwrap_or("left").to_string();
        let kind = req.params["kind"].as_str().unwrap_or("zip").to_string();
        let paths = self.targets(&which)?;
        if paths.is_empty() {
            anyhow::bail!("対象がありません");
        }
        let cwd = self.pane_mut(&which)?.cwd.clone();
        let stem = req.params["name"].as_str().map(str::to_string).unwrap_or_else(|| {
            paths[0].file_stem().map(|s| s.to_string_lossy().into_owned())
                .unwrap_or_else(|| "archive".into())
        });
        let ext = match kind.as_str() {
            "tar" => "tar",
            "targz" => "tar.gz",
            _ => "zip",
        };
        let dest = cwd.join(format!("{stem}.{ext}"));
        if dest.exists() {
            anyhow::bail!("{} はすでにあります", dest.display());
        }
        let report = quietly(|ctl| match kind.as_str() {
            "tar" => cian_core::archive::create_tar(&paths, &dest, false, ctl),
            "targz" => cian_core::archive::create_tar(&paths, &dest, true, ctl),
            _ => cian_core::archive::create_zip(
                &paths, &dest, req.params["password"].as_str(), ctl),
        });
        self.did(Undo::Created { path: dest.clone() });
        let pane = self.pane_mut(&which)?;
        pane.reload()?;
        Ok(serde_json::json!({
            "made": dest.file_name().map(|s| s.to_string_lossy().into_owned()),
            "ok": report.ok, "errors": report.errors,
            "pane": self.view(&which)?,
        }))
    }

    pub(super) fn on_extract(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let which = req.params["pane"].as_str().unwrap_or("left").to_string();
        let (path, name, _) = self.selected(&which)?;
        if !cian_core::archive::is_archive(&path) {
            anyhow::bail!("{name} はアーカイブではありません");
        }
        let cwd = self.pane_mut(&which)?.cwd.clone();
        // One member where the caller named one, the whole archive
        // otherwise. `extract` has taken a member list since it was
        // written; only the whole-archive call was ever made, so the
        // list screen could show a file it could not get out.
        let members: Vec<String> = match req.params["member"].as_str() {
            Some(m) if !m.is_empty() => vec![m.to_string()],
            _ => Vec::new(),
        };
        // **The whole archive goes into a new folder**, as the terminal
        // front end does: into the current folder, a `README.md` in the
        // archive silently overwrote the one already there.
        let into = if members.is_empty() {
            cian_core::archive::unique_dir(&cwd, &cian_core::archive::archive_stem(&name))
        } else {
            cwd.clone()
        };
        let report = quietly(|ctl| cian_core::archive::extract(
            &path, &members, &into, req.params["password"].as_str(), "", ctl));
        let pane = self.pane_mut(&which)?;
        pane.reload()?;
        Ok(serde_json::json!({
            "from": name, "ok": report.ok, "errors": report.errors,
            "pane": self.view(&which)?,
        }))
    }

    // Walk into an archive as though it were a directory.
    //
    // The rows come from cian-core, which is where they came from for
    // the terminal build too — two front ends disagreeing about what
    // is inside one zip would be a strange thing to ship.
    pub(super) fn on_enterarchive(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let which = req.params["pane"].as_str().unwrap_or("left").to_string();
        let sub = req.params["sub"].as_str().unwrap_or("").to_string();
        let archive = match req.params["archive"].as_str() {
            Some(p) => std::path::PathBuf::from(p),
            None => self.selected(&which)?.0,
        };
        if !cian_core::archive::is_archive(&archive) {
            anyhow::bail!("アーカイブではありません");
        }
        let members = cian_core::archive::list(&archive)?;
        let rows = cian_core::archive::archive_rows(&archive, &members, &sub);
        let pane = self.pane_mut(&which)?;
        pane.enter_archive(archive.clone(), sub.clone(), rows);
        Ok(serde_json::json!({
            "archive": archive.display().to_string(),
            "sub": sub,
            "pane": self.view(&which)?,
        }))
    }

    // Read a member of the archive being browsed.
    //
    // Extracted to a temporary file and opened from there, because
    // everything downstream — the viewer, the editor, the encoding
    // switch — works on a path. The temporary is remembered so a save
    // knows which member it came from.
    pub(super) fn on_archiveview(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let which = req.params["pane"].as_str().unwrap_or("left").to_string();
        let (archive, sub) = {
            let pane = self.pane_mut(&which)?;
            let Some((a, s)) = pane.archive_view() else {
                anyhow::bail!("アーカイブの中ではありません");
            };
            (a.to_path_buf(), s.to_string())
        };
        let (_, name, is_dir) = self.selected(&which)?;
        if is_dir {
            anyhow::bail!("{name} はディレクトリです");
        }
        let member = format!("{sub}{name}");
        let dir = std::env::temp_dir().join(format!("cian-arc-{}", std::process::id()));
        std::fs::create_dir_all(&dir)?;
        let report = quietly(|ctl| cian_core::archive::extract(
            &archive, std::slice::from_ref(&member), &dir, None, &sub, ctl));
        if report.ok == 0 {
            anyhow::bail!("{name} を取り出せませんでした");
        }
        let at = dir.join(&name);
        let writable = zip_writable(&archive);
        self.member = Some((archive, member, at.clone()));
        Ok(serde_json::json!({
            "path": at.display().to_string(),
            "name": name,
            "writable": writable,
        }))
    }

    // Put an edited member back into the archive it came from.
    //
    // Rebuilt rather than patched: a zip is a container with an index,
    // and rewriting one entry in place is how archives get corrupted.
    // cian-core's `zip_modify` writes a fresh one, which is slower and
    // is the only version that is safe to interrupt.
    pub(super) fn on_archivesave(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let Some((archive, member, at)) = self.member.clone() else {
            anyhow::bail!("アーカイブから開いたファイルがありません");
        };
        // zip only, and said so. `zip_modify` rebuilds a zip; pointed
        // at a tar it would write a zip with a tar's name, which is
        // strictly worse than refusing.
        if !zip_writable(&archive) {
            anyhow::bail!("書き戻せるのは zip だけです（tar はまだ）");
        }
        // The window sends what it is holding, and that is written to
        // the temporary before it is packed. Relying on something else
        // having written the temporary already is how a save reports
        // success and repacks the file it extracted a moment ago —
        // which is exactly what the first version did.
        if let Some(lines) = lines_of(req) {
            let original = cian_core::grepedit::read_text(&at)?;
            let file = cian_core::grepedit::TextFile { lines, ..original };
            cian_core::grepedit::write_text(&at, &file)?;
        }
        let prefix = member.rsplit_once('/').map(|(h, _)| format!("{h}/")).unwrap_or_default();
        let report = quietly(|ctl| cian_core::archive::zip_modify(
            &archive, std::slice::from_ref(&member), &[], std::slice::from_ref(&at), &prefix, ctl));
        if !report.errors.is_empty() {
            anyhow::bail!("{}", report.errors.join(" / "));
        }
        Ok(serde_json::json!({
            "saved": member,
            "archive": archive.file_name().map(|s| s.to_string_lossy().into_owned()),
        }))
    }

    pub(super) fn on_zipadd(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        // Takes the *source* pane, like `copy` does, and finds the
        // archive on the other side itself. The window would otherwise
        // need the sub-path inside the zip, which it has never been
        // sent — and adding a field for one caller to hand straight
        // back is a second place for it to be wrong.
        let which = req.params["pane"].as_str().unwrap_or("left").to_string();
        let named = paths_of(req);
        let paths = if named.is_empty() { self.targets(&which)? } else { named };
        let (archive, sub) = {
            let other = self.pane_mut(if which == "left" { "right" } else { "left" })?;
            match other.archive_view() {
                Some((a, sub)) => (a.to_path_buf(), sub.to_string()),
                None => anyhow::bail!("反対のペインはアーカイブを開いていません"),
            }
        };
        if paths.is_empty() {
            anyhow::bail!("追加する対象がありません");
        }
        if !zip_writable(&archive) {
            anyhow::bail!("これは書き換えられない形式です");
        }
        let report = archive_modify(&archive, &[], &[], &paths, &sub);
        if !report.errors.is_empty() {
            anyhow::bail!("{}", report.errors.join(" / "));
        }
        // **Read the zip again, not the directory** — an archive view
        // is synthetic and `reload()` would only re-sort the rows it
        // already holds, so the addition would not appear until you
        // walked out and back in.
        let members = cian_core::archive::list(&archive)?;
        for side in ["left", "right"] {
            let pane = self.pane_mut(side)?;
            let here = pane.archive_view().map(|(a, s)| (a.to_path_buf(), s.to_string()));
            if let Some((a, s)) = here {
                if a == archive {
                    let rows = cian_core::archive::archive_rows(&a, &members, &s);
                    pane.enter_archive(a, s, rows);
                }
            }
        }
        Ok(serde_json::json!({
            "added": report.ok,
            "left": PaneView::of(self.left.get()),
            "right": PaneView::of(self.right.get()),
        }))
    }

    pub(super) fn on_archiveedit(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let which = req.params["pane"].as_str().unwrap_or("left").to_string();
        let member = arg(req, "member");
        let to = arg(req, "to");
        let archive = {
            let pane = self.pane_mut(&which)?;
            let Some((a, _)) = pane.archive_view() else {
                anyhow::bail!("アーカイブを開いていません");
            };
            a.to_path_buf()
        };
        if !zip_writable(&archive) {
            anyhow::bail!("これは書き換えられない形式です");
        }
        if member.is_empty() {
            anyhow::bail!("対象がありません");
        }
        let report = if to.is_empty() {
            archive_modify(&archive, std::slice::from_ref(&member), &[], &[], "")
        } else {
            archive_modify(&archive, &[], &[(member.clone(), to.clone())], &[], "")
        };
        if !report.errors.is_empty() {
            anyhow::bail!("{}", report.errors.join(" / "));
        }
        // **Read the zip again, not the directory.** An archive view is
        // synthetic — its rows were made from the member list when you
        // walked in — so `reload()` only re-sorts and re-filters the
        // rows it already holds. The zip on disk had the new name and
        // the listing kept the old one until you left the directory
        // and came back, which is where "renamed it but the pane still
        // shows the old name" came from.
        let (archive, sub) = {
            let pane = self.pane_mut(&which)?;
            let Some((a, sub)) = pane.archive_view() else {
                anyhow::bail!("アーカイブを開いていません");
            };
            (a.to_path_buf(), sub.to_string())
        };
        let members = cian_core::archive::list(&archive)?;
        let rows = cian_core::archive::archive_rows(&archive, &members, &sub);
        let pane = self.pane_mut(&which)?;
        let was = pane.cursor;
        pane.enter_archive(archive, sub, rows);
        // Stay where the hand was. A rebuilt listing that jumps to the
        // top makes renaming three files in a row three journeys.
        pane.cursor = was.min(pane.entries.len().saturating_sub(1));
        let mut reply = self.view(&which)?;
        reply["member"] = serde_json::json!(member);
        reply["to"] = serde_json::json!(to);
        Ok(reply)
    }
}
