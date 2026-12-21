//! エンジンが受け付ける要求のうち、閲覧と編集（ビューア・エディタ・置換・Office・Markdown）を処理する。
//! 要求の名前と処理の対応は METHODS にあり、`methods::find` が名前から処理を引く。

use crate::*;

pub(super) const METHODS: &[(&str, super::Handler)] = &[
    ("open", Session::on_open),
    ("view", Session::on_view),
    ("save", Session::on_save),
    ("bytes", Session::on_bytes),
    ("nobom", Session::on_nobom),
    ("outline", Session::on_outline),
    ("whichedit", Session::on_whichedit),
    ("textop", Session::on_textop),
    ("eol", Session::on_eol),
    ("replaceplan", Session::on_replaceplan),
    ("replaceapply", Session::on_replaceapply),
    ("editexternal", Session::on_editexternal),
    ("office", Session::on_office),
    ("officelink", Session::on_office),
    ("reload", Session::on_reload),
    ("hexset", Session::on_hexset),
    ("hexsave", Session::on_hexsave),
    ("encoding", Session::on_encoding),
    ("substitute", Session::on_substitute),
    ("twofiles", Session::on_twofiles),
    ("savepair", Session::on_savepair),
    ("block", Session::on_block),
    ("viewpath", Session::on_viewpath),
    ("saveas", Session::on_saveas),
    ("mermaid", Session::on_mermaid),
    ("snippets", Session::on_snippets),
    ("check", Session::on_check),
    ("markdown", Session::on_markdown),
];

impl Session {
    // Hand the file to whatever the desktop opens it with. A
    // directory goes to the other pane instead, which is what the
    // terminal build's Ctrl+Enter does — one key, and the answer
    // depends on what is under the cursor.
    pub(super) fn on_open(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let which = req.params["pane"].as_str().unwrap_or("left").to_string();
        let other = if which == "left" { "right" } else { "left" };
        let (path, name, is_dir) = self.selected(&which)?;
        if is_dir {
            let there = self.pane_mut(other)?;
            *there = Pane::new(path)?;
            let view = serde_json::to_value(PaneView::of(there))?;
            return Ok(serde_json::json!({ "pane": other, "view": view, "name": name }));
        }
        cian_core::proc::open_with_desktop(&path)?;
        Ok(serde_json::json!({ "opened": name }))
    }

    // Read a file for the viewer.
    //
    // Decoding is the engine's job, not the window's. A browser reads
    // UTF-8 and nothing else, and half of what this meets on a
    // Japanese Windows machine is Shift_JIS — a log, a batch file,
    // something out of an old tool. Handing over raw bytes would mean
    // writing that detection a second time, in JavaScript.
    pub(super) fn on_view(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let which = req.params["pane"].as_str().unwrap_or("left").to_string();
        let (path, name, is_dir) = self.selected(&which)?;
        if is_dir {
            anyhow::bail!("{name} はディレクトリです");
        }
        let len = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
        // `view_file` rather than `read_text`, because it answers for
        // everything: text in whatever encoding, a hex dump for a
        // binary, extracted text for an Office file or a PDF. The
        // narrower read refused a binary with "looks binary", which is
        // true and leaves the person with nothing.
        let shown = cian_core::viewer::view_file(&path)?;
        let binary = matches!(shown.kind, cian_core::viewer::ViewKind::Binary);
        // The editable copy is only fetched for real text: a hex dump
        // is a rendering, and saving one back would write the dump.
        let file = if binary || shown.truncated {
            None
        } else {
            cian_core::grepedit::read_text(&path).ok()
        };
        let reply = serde_json::json!({
            "name": name,
            "path": path.display().to_string(),
            "lines": shown.lines,
            "bytes": len,
            "binary": binary,
            "truncated": shown.truncated,
            "encoding": format!("{:?}", shown.encoding),
            "eol": format!("{:?}", shown.eol),
            "bom": shown.bom,
            "lang": if binary {
                None
            } else {
                cian_core::highlight::detect(&path).map(|l| format!("{l:?}"))
            },
        });
        // Text and binary are remembered separately: one saves back
        // through its encoding, the other as bytes, and a single slot
        // would make `save` guess which it was holding.
        if binary {
            self.open = None;
            self.hex = Some((path.clone(), shown.clone()));
        } else {
            self.hex = None;
            self.open = file.map(|f| (path.clone(), f, cian_core::stamp::of(&path)));
        }
        self.shown = Some((path, shown));
        Ok(reply)
    }

    // Write the open file back, in the encoding it arrived in.
    pub(super) fn on_save(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        // **先頭しか読んでいないものは書かない**。ウィンドウ版は編集させて
        // いたので、6MB のログを1行直して保存すると、後ろの 2MB が消えた。
        // 端末版は前から断っている
        if self.open.is_none() {
            if let Some((_, s)) = &self.shown {
                if s.truncated {
                    anyhow::bail!("先頭しか読んでいないので保存できません（全部を直すなら別のエディタで）");
                }
            }
        }
        let Some((path, original, stamp)) = self.open.as_ref() else {
            anyhow::bail!("開いているファイルがありません");
        };
        // **Is this still the file that was opened?**
        //
        // It used to write regardless — the encoding, the BOM and the
        // line endings were all carried faithfully back onto whatever
        // happened to be there now. On a shared folder (a synced
        // library, a SharePoint mount, an NFS home) two people saving
        // one note meant the second silently erased the first, with
        // nothing on screen to say so, because nothing had looked.
        //
        // Refused rather than merged: cian is not a merge tool and
        // pretending otherwise on somebody else's writing is worse
        // than stopping. The window offers overwriting, saving
        // elsewhere, or looking at the difference.
        let forced = req.params["force"].as_bool().unwrap_or(false);
        if !forced {
            if let Some(st) = stamp {
                if cian_core::stamp::changed(path, st) {
                    let said = cian_core::stamp::describe(path, st);
                    return Ok(serde_json::json!({
                        "conflict": said,
                        "path": path.display().to_string(),
                    }));
                }
            }
        }
        let lines: Vec<String> = lines_of(req).unwrap_or_default();
        let file = cian_core::grepedit::TextFile { lines, ..original.clone() };
        cian_core::grepedit::write_text(path, &file)?;
        let name = path
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        let lines = file.lines.len();
        // The stamp is taken *after* the write, so the copy we now
        // hold is the one on disk.
        let st = cian_core::stamp::of(path);
        let path = path.clone();
        self.open = Some((path.clone(), file, st));
        // 比べるために落としてきたものなら、同じ手でサーバへ戻す。
        // **名乗るのは向こうの名前である。** 一時ファイルの名前を出しても、
        // どのファイルを保存したのか読む人には分からない。
        let name = self.remote_name(&path).unwrap_or(name);
        self.put_back(&path)?;
        Ok(serde_json::json!({ "saved": name, "lines": lines }))
    }

    // The file's bytes, for something the window can draw but not read
    // — an image, mostly. Capped, and refused outright above the cap
    // rather than truncated: half a PNG is not a smaller PNG.
    pub(super) fn on_bytes(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let which = req.params["pane"].as_str().unwrap_or("left").to_string();
        let (path, name, is_dir) = self.selected(&which)?;
        if is_dir {
            anyhow::bail!("{name} はディレクトリです");
        }
        // **大きさの上限では捕まらない。** 名前付きパイプも
        // `/dev/zero` も大きさを「0 バイト」と答えるため、上限を素通りし、
        // `fs::read` が返らなくなる（所見 S13・S14）。
        if let Some(what) = cian_core::attrs::special(&path) {
            return Err(special_refusal(&path, what));
        }
        const CAP: u64 = 24 * 1024 * 1024;
        let len = std::fs::metadata(&path)?.len();
        if len > CAP {
            anyhow::bail!("{name} は大きすぎます（{} MB）", len / 1024 / 1024);
        }
        let bytes = std::fs::read(&path)?;
        Ok(serde_json::json!({
            "name": name,
            "kind": mime_of(&path),
            "len": len,
            "b64": b64(&bytes),
        }))
    }

    // Strip UTF-8 byte-order marks. UTF-16 ones are left alone:
    // without one, a UTF-16 file's byte order is guesswork.
    pub(super) fn on_nobom(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let which = req.params["pane"].as_str().unwrap_or("left").to_string();
        let paths: Vec<_> = self.targets(&which)?.into_iter().filter(|p| p.is_file()).collect();
        if paths.is_empty() {
            anyhow::bail!("対象がありません");
        }
        let (mut stripped, mut none, mut utf16, mut failed) = (0, 0, 0, 0);
        for p in &paths {
            match cian_core::ops::strip_utf8_bom(p) {
                Ok(Some(true)) => stripped += 1,
                Ok(Some(false)) => none += 1,
                Ok(None) => utf16 += 1,
                Err(_) => failed += 1,
            }
        }
        let pane = self.pane_mut(&which)?;
        pane.reload()?;
        Ok(serde_json::json!({
            "stripped": stripped, "none": none, "utf16": utf16, "failed": failed,
            "pane": self.view(&which)?,
        }))
    }

    // The headings and definitions in the open file, for jumping.
    pub(super) fn on_outline(&mut self, _req: &Request) -> anyhow::Result<serde_json::Value> {
        let Some((path, file, _)) = self.open.as_ref() else {
            anyhow::bail!("開いているファイルがありません");
        };
        let items = cian_core::outline::outline(path, &file.lines);
        Ok(serde_json::json!({
            "items": items.iter().map(|i| serde_json::json!({
                "line": i.line, "level": i.level, "text": i.text,
                "kind": format!("{:?}", i.kind),
            })).collect::<Vec<_>>(),
        }))
    }

    // ---- Line operations on the open file ----
    //
    // Done here rather than in the window because cian-core already
    // does them, correctly, for the terminal build. `:han` and `:zen`
    // in particular are a table of Japanese width mappings that nobody
    // should own two copies of.
    // `:%!cmd` — vi's filter. The window sends the stretch of lines it
    // wants replaced; this runs them through the shell and hands back
    // what came out, **in the file's own encoding both ways** (the
    // terminal build does the same, viewer.rs `filter_through_shell`).
    //
    // A non-zero exit returns `ok: false` and the command's own
    // complaint, and the window leaves the buffer alone: an empty
    // stdout from a failed command, written into the file, is the one
    // way a filter loses work while looking like it worked.
    // **Named `shellfilter`, not `filter`** — that one is the listing's
    // `/`, and two things called filter in one dispatcher is how the
    // wrong one gets called.
    // `:vi` / `:vim` / `:nvim`：名指しされたエディタの居場所である。
    //
    // ウィンドウ版はこれまで `vim %f` という文字列をシェルに打つだけで、
    // vim が入っていない機械では `command not found` で終わっていた。
    // **会社の Windows がそれだ。** 隣に置いたものを使うかどうかの
    // 判断は `cian_core::editor::named`（端末版と同じ1か所）。
    pub(super) fn on_whichedit(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let name = req.params["name"].as_str().unwrap_or("vi");
        let cmd = cian_core::editor::named(name)
            .map(|c| cian_core::editor::shell_word(&c));
        Ok(serde_json::json!({ "cmd": cmd }))
    }

    pub(super) fn on_textop(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let Some((_, file, _)) = self.open.as_ref() else {
            anyhow::bail!("開いているファイルがありません");
        };
        let lines: Vec<String> = lines_of(req).unwrap_or_else(|| file.lines.clone());
        let width = req.params["width"].as_u64().unwrap_or(4) as usize;
        use cian_core::textops as t;
        let out = match req.params["op"].as_str().unwrap_or("") {
            "sort" => t::sort(&lines, false),
            "rsort" => t::sort(&lines, true),
            "uniq" => t::uniq(&lines),
            "han" => lines.iter().map(|l| t::to_halfwidth(l)).collect(),
            "zen" => lines.iter().map(|l| t::to_fullwidth(l)).collect(),
            "expand" => t::expand_tabs(&lines, width),
            "expandall" => t::expand_all_tabs(&lines, width),
            "unexpand" => t::unexpand_tabs(&lines, width),
            "reindent" => t::reindent(&lines, width),
            other => anyhow::bail!("知らない操作: {other}"),
        };
        Ok(serde_json::json!({ "lines": out }))
    }

    // Change the line endings the open file will be written with.
    pub(super) fn on_eol(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let Some((_, file, _)) = self.open.as_mut() else {
            anyhow::bail!("開いているファイルがありません");
        };
        // **`cr` も受ける。** 端末版のビューアは3つとも持っていて
        // （Eol::Cr は古い Mac の改行）、ウィンドウ版だけ無かった。_ が LF に
        // 落ちるので、`:cr` と打った人は通知なしに LF にされていた。
        file.eol = match req.params["kind"].as_str() {
            Some("crlf") => cian_core::viewer::Eol::Crlf,
            Some("cr") => cian_core::viewer::Eol::Cr,
            _ => cian_core::viewer::Eol::Lf,
        };
        Ok(serde_json::json!({ "eol": format!("{:?}", file.eol) }))
    }

    // ---- Replace across every file a grep matched ----
    //
    // The plan first, and every line of it: this writes to files that
    // are not open and cannot be undone with `u`. Seeing each line
    // before and after is the only thing that makes it safe.
    pub(super) fn on_replaceplan(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let paths: Vec<std::path::PathBuf> = paths_of(req);
        let spec = req.params["spec"].as_str().unwrap_or("");
        let sub = cian_core::substitute::parse(spec).map_err(|e| anyhow::anyhow!(e))?;
        let (changes, skipped) = cian_core::grepedit::plan(&paths, &sub);
        Ok(serde_json::json!({
            "changes": changes.iter().map(|c| serde_json::json!({
                "path": c.path.display().to_string(),
                "line": c.line, "before": c.before, "after": c.after,
            })).collect::<Vec<_>>(),
            "skipped": skipped.iter().map(|s| serde_json::json!({
                "path": s.path.display().to_string(), "why": s.why,
            })).collect::<Vec<_>>(),
        }))
    }

    pub(super) fn on_replaceapply(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let changes: Vec<cian_core::grepedit::Change> = req.params["changes"]
            .as_array()
            .map(|a| a.iter().filter_map(|v| Some(cian_core::grepedit::Change {
                path: std::path::PathBuf::from(v["path"].as_str()?),
                line: v["line"].as_u64()? as usize,
                before: v["before"].as_str()?.to_string(),
                after: v["after"].as_str()?.to_string(),
                picked: true,
            })).collect())
            .unwrap_or_default();
        if changes.is_empty() {
            anyhow::bail!("置換する行がありません");
        }
        let r = cian_core::grepedit::apply(&changes);
        for which in ["left", "right"] {
            let _ = self.pane_mut(which).map(|p| p.reload());
        }
        Ok(serde_json::json!({
            "files": r.files, "lines": r.lines, "stale": r.stale, "errors": r.errors,
        }))
    }

    // Hand the file to the editor named in init.lua, or the one the
    // environment names.
    pub(super) fn on_editexternal(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let which = req.params["pane"].as_str().unwrap_or("left").to_string();
        let (path, name, is_dir) = self.selected(&which)?;
        if is_dir {
            anyhow::bail!("{name} はディレクトリです");
        }
        // **init.lua が先。** ここは `$VISUAL`/`$EDITOR` しか見て
        // いなかったので、`cian.set_option("editor", "code")` は端末版
        // でだけ適用されていた。同じ設定で二つの前端が別のものを開く。
        // 判断は `cian_core::editor` が行う（端末版と同じ1か所である）。
        let cfg = cian_lua::load();
        let words = cian_core::editor::resolve(cfg.options.editor.as_deref())
            .unwrap_or_else(|| {
                vec![if cfg!(windows) { "notepad".into() } else { "vi".into() }]
            });
        let editor = words.join(" ");
        cian_core::proc::quiet(&words[0])
            .args(&words[1..])
            .arg(&path)
            .spawn()
            .map_err(|e| anyhow::anyhow!("{editor}: {e}"))?;
        Ok(serde_json::json!({ "editor": editor, "name": name }))
    }

    // ---- Office documents synced from a cloud drive ----
    //
    // `:office` opens the *cloud* copy in the web app; `:officelink`
    // makes a .url pointing at it. The distinction matters at work: a
    // local path in an email is a path only you can open.
    pub(super) fn on_office(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let which = req.params["pane"].as_str().unwrap_or("left").to_string();
        let (path, name, _) = self.selected(&which)?;
        let cfg = cian_lua::load();
        let Some(url) = cian_core::office::cloud_url(&path, &cian_core::office::SyncMap::from_pairs(&cfg.sharepoint)) else {
            anyhow::bail!("{name} のクラウド側が分かりません（init.lua の cian.sync{{…}}）");
        };
        if req.method == "officelink" {
            let at = path.with_extension("url");
            std::fs::write(&at, cian_core::office::url_shortcut(&url))?;
            self.did(Undo::Created { path: at.clone() });
            let pane = self.pane_mut(&which)?;
            pane.reload()?;
            let mut reply = self.view(&which)?;
            reply["made"] = serde_json::json!(
                at.file_name().map(|s| s.to_string_lossy().into_owned()));
            return Ok(reply);
        }
        // The app's own URI where there is one — that opens Word
        // rather than a browser tab pretending to be Word.
        let target = cian_core::office::classify(&path)
            .and_then(|doc| cian_core::office::app_uri(doc, &url))
            .unwrap_or_else(|| url.clone());
        cian_core::proc::open_with_desktop(&target)?;
        Ok(serde_json::json!({ "opened": name, "url": url }))
    }

    // Re-read init.lua. Says what it could not change, rather than
    // pretending a restart is never needed.
    pub(super) fn on_reload(&mut self, _req: &Request) -> anyhow::Result<serde_json::Value> {
        let cfg = cian_lua::load();
        Ok(serde_json::json!({
            "ai": cfg.ai.is_some(),
            "sync_maps": cfg.sharepoint.len(),
            "ssh_hosts": cfg.ssh_hosts.len(),
        }))
    }

    // ---- Hex editing ----
    //
    // Overwrite only. Offsets never shift and the file cannot change
    // size, which is the difference between editing a binary and
    // corrupting one — an inserted byte moves every offset after it,
    // and in a binary those offsets are usually written down inside
    // the file itself.
    pub(super) fn on_hexset(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let Some((_, view)) = self.hex.as_mut() else {
            anyhow::bail!("16進で開いているファイルがありません");
        };
        let at = req.params["at"].as_u64().unwrap_or(0) as usize;
        let val = req.params["byte"].as_u64().unwrap_or(0) as u8;
        view.hex_set_byte(at, val);
        let line = at / 16;
        Ok(serde_json::json!({
            "line": line,
            "text": view.lines.get(line),
        }))
    }

    // Write the bytes back, keeping the original as `.bak`.
    //
    // The backup is not optional. A hex edit is the one change in here
    // nobody can read back to check, so the version that was working
    // has to survive it.
    pub(super) fn on_hexsave(&mut self, _req: &Request) -> anyhow::Result<serde_json::Value> {
        let Some((path, view)) = self.hex.as_ref() else {
            anyhow::bail!("16進で開いているファイルがありません");
        };
        let bak = path.with_extension(format!(
            "{}.bak",
            path.extension().map(|e| e.to_string_lossy().into_owned()).unwrap_or_default()
        ));
        std::fs::copy(path, &bak)?;
        std::fs::write(path, view.raw_bytes())?;
        let name = path
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        let bak_name = bak
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        for which in ["left", "right"] {
            let _ = self.pane_mut(which).map(|p| p.reload());
        }
        Ok(serde_json::json!({ "saved": name, "backup": bak_name }))
    }

    // Read the open file again in another encoding.
    //
    // The bytes are already here, so this decodes rather than reads —
    // which matters because the file on disk may be a log something is
    // still writing to, and re-reading it would show a different file
    // than the one being looked at.
    pub(super) fn on_encoding(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let Some((path, view)) = self.shown.as_mut() else {
            anyhow::bail!("開いているファイルがありません");
        };
        let want = match req.params["as"].as_str() {
            Some("utf8") => cian_core::viewer::TextEncoding::Utf8,
            Some("sjis") => cian_core::viewer::TextEncoding::ShiftJis,
            Some("utf16le") => cian_core::viewer::TextEncoding::Utf16Le,
            Some("utf16be") => cian_core::viewer::TextEncoding::Utf16Be,
            // No name means the next one round, which is how the
            // terminal build's `:enc` is used: press it until the
            // mojibake stops.
            _ => view.encoding.next(),
        };
        view.redecode(want);
        let path = path.clone();
        let lines = view.lines.clone();
        let enc = format!("{:?}", view.encoding);
        let eol = format!("{:?}", view.eol);
        // The editable copy has to agree, or a save would write back
        // through the encoding the file *was* read with.
        if let Ok(mut f) = cian_core::grepedit::read_text(&path) {
            f.lines = lines.clone();
            f.encoding = match want {
                cian_core::viewer::TextEncoding::Utf8 => cian_core::viewer::TextEncoding::Utf8,
                other => other,
            };
            let st = cian_core::stamp::of(&path);
            self.open = Some((path, f, st));
        }
        Ok(serde_json::json!({ "lines": lines, "encoding": enc, "eol": eol }))
    }

    // `:s/old/new/` inside the open file.
    //
    // The same substitution language as the grep-wide replace, because
    // it is the same question asked of one file instead of many —
    // learning two spellings of `s///` would be absurd.
    pub(super) fn on_substitute(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let spec = req.params["spec"].as_str().unwrap_or("");
        let lines: Vec<String> = lines_of(req).unwrap_or_default();
        let sub = cian_core::substitute::parse(spec).map_err(|e| anyhow::anyhow!(e))?;
        let hits = cian_core::substitute::find(&sub, &lines, None);
        if hits.is_empty() {
            anyhow::bail!("見つかりません");
        }
        let out = cian_core::substitute::apply(&lines, &hits);
        Ok(serde_json::json!({ "lines": out, "changed": hits.len() }))
    }

    // Both sides of a comparison, as text, for an editor that shows
    // them next to each other and lets you change either.
    //
    // Separate from `compare`, which answers with rows for the report
    // screen. This is the same two files asked for differently: there,
    // "what differs"; here, "let me fix it".
    pub(super) fn on_twofiles(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let ok = req.params["ok"].as_bool().unwrap_or(false);
        let (_, ln, ld) = self.selected("left")?;
        let (_, rn, rd) = self.selected("right")?;
        if ld || rd {
            anyhow::bail!("ファイル同士でないと並べられません");
        }
        // **サーバのものは落としてから並べる。** 大きいものは先に訊く
        // ので、`needs_ok` を返してウィンドウ版に決めさせる（`here_or_fetched`）。
        let cap = Some(cian_core::grepedit::MAX_BYTES);
        let lp = match self.here_or_fetched("left", ok, cap)? {
            Ok(p) => p,
            Err(len) => return Ok(big(&ln, len)),
        };
        let rp = match self.here_or_fetched("right", ok, cap)? {
            Ok(p) => p,
            Err(len) => return Ok(big(&rn, len)),
        };
        let l = cian_core::grepedit::read_text(&lp)?;
        let r = cian_core::grepedit::read_text(&rp)?;
        let lang = cian_core::highlight::detect(&lp).map(|x| format!("{x:?}"));
        // Both remembered, so `save` on either writes back through the
        // encoding it arrived with.
        self.open = Some((lp.clone(), l.clone(), cian_core::stamp::of(&lp)));
        self.pair = Some((rp.clone(), r.clone()));
        Ok(serde_json::json!({
            "left": { "name": ln, "lines": l.lines, "encoding": format!("{:?}", l.encoding) },
            "right": { "name": rn, "lines": r.lines, "encoding": format!("{:?}", r.encoding) },
            "lang": lang,
        }))
    }

    // Save the right-hand side of a comparison.
    pub(super) fn on_savepair(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let Some((path, original)) = self.pair.as_ref() else {
            anyhow::bail!("並べているファイルがありません");
        };
        let lines: Vec<String> = lines_of(req).unwrap_or_default();
        let file = cian_core::grepedit::TextFile { lines, ..original.clone() };
        cian_core::grepedit::write_text(path, &file)?;
        let name = path
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        let n = file.lines.len();
        let path = path.clone();
        self.pair = Some((path.clone(), file));
        let name = self.remote_name(&path).unwrap_or(name);
        self.put_back(&path)?;
        Ok(serde_json::json!({ "saved": name, "lines": n }))
    }

    // Rectangular edits: cut, or put text down the left or right edge.
    pub(super) fn on_block(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let lines: Vec<String> = lines_of(req).unwrap_or_default();
        let b = cian_core::textops::Block {
            top: req.params["top"].as_u64().unwrap_or(0) as usize,
            bottom: req.params["bottom"].as_u64().unwrap_or(0) as usize,
            left: req.params["left"].as_u64().unwrap_or(0) as usize,
            right: req.params["right"].as_u64().unwrap_or(0) as usize,
        };
        let text = arg(req, "text");
        use cian_core::textops as t;
        let out = match req.params["what"].as_str().unwrap_or("") {
            "delete" => t::block_delete(&lines, b),
            "insert" => t::block_insert(&lines, b, &text),
            "append" => t::block_append(&lines, b, &text),
            "replace" => t::block_replace(&lines, b, &text),
            other => anyhow::bail!("知らない矩形操作: {other}"),
        };
        Ok(serde_json::json!({ "lines": out }))
    }

    pub(super) fn on_viewpath(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let path = std::path::PathBuf::from(arg(req, "path"));
        // **「ありません」は誤りであった。** 名前付きパイプも `/dev/zero` も
        // 実在する。読むと返らないだけで、消えているわけではない
        // （所見 S5・S6）。何であるかを言う。
        if let Some(what) = cian_core::attrs::special(&path) {
            return Err(special_refusal(&path, what));
        }
        let name = path
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        let len = std::fs::metadata(&path)?.len();
        let shown = cian_core::viewer::view_file(&path)?;
        let binary = matches!(shown.kind, cian_core::viewer::ViewKind::Binary);
        let file = if binary { None } else { cian_core::grepedit::read_text(&path).ok() };
        let reply = serde_json::json!({
            "name": name,
            "path": path.display().to_string(),
            "lines": shown.lines,
            "bytes": len,
            "binary": binary,
            "truncated": shown.truncated,
            "encoding": format!("{:?}", shown.encoding),
            "eol": format!("{:?}", shown.eol),
            "bom": shown.bom,
            "lang": if binary {
                None
            } else {
                cian_core::highlight::detect(&path).map(|l| format!("{l:?}"))
            },
        });
        if binary {
            self.open = None;
            self.hex = Some((path.clone(), shown.clone()));
        } else {
            self.hex = None;
            self.open = file.map(|f| (path.clone(), f, cian_core::stamp::of(&path)));
        }
        self.shown = Some((path, shown));
        Ok(reply)
    }

    // Does this path exist, and is it a folder?
    //
    // For the markdown preview: a README links to its neighbours, and
    // `./CONTRIBUTING.md` has to be told apart from `docs/` and from
    // a link that points at nothing — three different things to do,
    // and the window cannot read a disk to find out which.
    // Write the buffer somewhere else, leaving what is there alone.
    //
    // The way out of a conflict that keeps both: theirs stays where it
    // is, yours lands beside it under another name. Written through
    // the *open* file's encoding, BOM and line endings — a copy that
    // silently becomes UTF-8 is a copy that cannot be compared with
    // the original it was made from.
    pub(super) fn on_saveas(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let to = std::path::PathBuf::from(arg(req, "path"));
        if to.as_os_str().is_empty() {
            anyhow::bail!("保存場所が空です");
        }
        if to.exists() {
            anyhow::bail!("{} は既にあります", to.display());
        }
        let Some((_, original, _)) = self.open.as_ref() else {
            anyhow::bail!("開いているファイルがありません");
        };
        let lines: Vec<String> = lines_of(req).unwrap_or_default();
        let file = cian_core::grepedit::TextFile { lines, ..original.clone() };
        cian_core::grepedit::write_text(&to, &file)?;
        let name = to
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        // The editor is now looking at the new file, not the old one:
        // a second Ctrl+S must not go back to the one we stepped away
        // from.
        let st = cian_core::stamp::of(&to);
        self.open = Some((to, file, st));
        Ok(serde_json::json!({ "saved": name }))
    }

    // `:mermaid` — the file's diagrams, in a browser.
    //
    // The window draws them in the preview already; this is the other
    // half of what cian-tui's `:mermaid` is for, which is a diagram big
    // enough to read. Same extractor, same page, and the same
    // preference for a local `mermaid.min.js` beside the config over
    // the CDN — an offline machine has no CDN.
    pub(super) fn on_mermaid(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let text = req.params["text"].as_str().unwrap_or("");
        let lines: Vec<String> = text.lines().map(str::to_string).collect();
        let blocks = cian_core::mermaid::extract_blocks(&lines);
        if blocks.is_empty() {
            anyhow::bail!("mermaid ブロックがありません");
        }
        // The window draws them itself; it only needs the blocks, and
        // taking them from here keeps one extractor rather than a
        // second one in JavaScript that would disagree about what a
        // fence is the first time somebody used `~~~`.
        if !req.params["open"].as_bool().unwrap_or(true) {
            return Ok(serde_json::json!({ "blocks": blocks }));
        }
        let dir = std::env::temp_dir().join("cian-mermaid");
        std::fs::create_dir_all(&dir)?;
        let local = cian_lua::config_read_path("mermaid.min.js").filter(|p| p.exists());
        let script = match &local {
            Some(js) => {
                let _ = std::fs::copy(js, dir.join("mermaid.min.js"));
                "<script src=\"mermaid.min.js\"></script>\n<script>mermaid.initialize({startOnLoad:true});</script>".to_string()
            }
            None => "<script type=\"module\">import mermaid from \"https://cdn.jsdelivr.net/npm/mermaid@11/dist/mermaid.esm.min.mjs\";mermaid.initialize({startOnLoad:true});</script>".to_string(),
        };
        let page = dir.join("diagram.html");
        std::fs::write(&page, cian_core::mermaid::page(&blocks, &script))?;
        cian_core::proc::open_with_desktop(page.display().to_string())?;
        Ok(serde_json::json!({
            "blocks": blocks.len(),
            "offline": local.is_some(),
        }))
    }

    // The snippets init.lua declares, for Ctrl+Shift+Enter.
    pub(super) fn on_snippets(&mut self, _req: &Request) -> anyhow::Result<serde_json::Value> {
        let cfg = cian_lua::load();
        Ok(serde_json::json!({
            "rows": cfg.snippets.iter().map(|sn| serde_json::json!({
                // `confirm` was read from init.lua and then dropped
                // here, so a snippet marked "ask me first" was sent
                // straight to the shell — the one flag whose whole
                // purpose is to stop that.
                "name": sn.name, "cmd": sn.cmd, "enter": sn.enter,
                "confirm": sn.confirm,
            })).collect::<Vec<_>>(),
        }))
    }

    // Tick or untick one task in the open Markdown file, by the line
    // it is on — `markdown::set_check`. Lines in, lines out: the
    // window puts them back into the editor and saves the ordinary
    // way, so a checkbox pressed in the preview goes through the same
    // conflict check as typing does.
    pub(super) fn on_check(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let lines: Vec<String> = match lines_of(req) {
            Some(l) => l,
            None => match self.open.as_ref() {
                Some((_, f, _)) => f.lines.clone(),
                None => anyhow::bail!("開いているファイルがありません"),
            },
        };
        let line = req.params["line"].as_u64().unwrap_or(0) as usize;
        let done = req.params["done"].as_bool().unwrap_or(false);
        let out = cian_core::markdown::set_check(&lines.join("\n"), line, done);
        Ok(serde_json::json!({
            "lines": out.lines().map(str::to_string).collect::<Vec<_>>(),
        }))
    }

    // The open file as HTML, for the preview.
    //
    // Rendered here because the reading is here — the same parse the
    // terminal build draws, turned into a document instead of into
    // styled lines. The window is handed markup it did not have to
    // understand, which is also what keeps a README from running.
    pub(super) fn on_markdown(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let lines: Vec<String> = match lines_of(req) {
            Some(l) => l,
            None => match self.open.as_ref() {
                Some((_, f, _)) => f.lines.clone(),
                None => anyhow::bail!("開いているファイルがありません"),
            },
        };
        Ok(serde_json::json!({ "html": cian_core::markdown::to_html(&lines) }))
    }
}
