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
    // ファイルを OS が関連付けたアプリで開く。ディレクトリの場合は、端末版の Ctrl+Enter と同じく反対側のペインで開く。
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

    // ビューアのためにファイルを読む。文字コードの判定はエンジンが行う。ブラウザは UTF-8 しか読まず、Shift_JIS のファイルも多いためである。
    pub(super) fn on_view(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let which = req.params["pane"].as_str().unwrap_or("left").to_string();
        let (path, name, is_dir) = self.selected(&which)?;
        if is_dir {
            anyhow::bail!("{name} はディレクトリです");
        }
        let len = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
        // `read_text` ではなく `view_file` を使う。どの文字コードの文字列も、バイナリの16進表示も、Office や PDF の文字も返すためである。
        let shown = cian_core::viewer::view_file(&path)?;
        let binary = matches!(shown.kind, cian_core::viewer::ViewKind::Binary);
        // 編集用のコピーは、文字列のファイルの場合だけ取得する。16進の表示を書き戻すと、表示の文字列をファイルに書くためである。
        let file = if binary || shown.truncated {
            None
        } else {
            cian_core::grepedit::read_text(&path).ok()
        };
        Ok(self.hold_view(path, name, len, shown, file))
    }

    // 開いているファイルを、読んだ時の文字コードで書き戻す。
    pub(super) fn on_save(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        // 先頭しか読んでいないファイルは保存しない。保存すると、読んでいない後ろの部分が消えるためである。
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
        // 開いた時のファイルのままかを確かめ、変わっていた場合は保存を断る。共有フォルダで2人が保存すると、後の人が前の人の内容を消すためである。
        // cian は合成をしないため、ウィンドウ版は上書き・別名で保存・差分の表示を選ばせる。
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
        // 書いた後に印を取り直し、手元の内容がディスクの内容と同じ状態にする。
        let st = cian_core::stamp::of(path);
        let path = path.clone();
        self.open = Some((path.clone(), file, st));
        // 比べるために取得したファイルなら、同じ手段でサーバへ戻す。表示する名前は、一時ファイルではなくサーバのファイルの名前にする。
        let name = self.remote_name(&path).unwrap_or(name);
        self.put_back(&path)?;
        Ok(serde_json::json!({ "saved": name, "lines": lines }))
    }

    // ウィンドウ版が描くが読めないファイル（主に画像）のバイト列を返す。上限を超えたものは切り詰めずに断る。
    pub(super) fn on_bytes(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let which = req.params["pane"].as_str().unwrap_or("left").to_string();
        let (path, name, is_dir) = self.selected(&which)?;
        if is_dir {
            anyhow::bail!("{name} はディレクトリです");
        }
        // 特殊なファイルは大きさの上限の前に断る。名前付きパイプや `/dev/zero` は大きさを 0 と答え、`fs::read` が返らないためである（所見 S13・S14）。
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

    // UTF-8 の BOM を取り除く。UTF-16 の BOM は残す。BOM が無いと、UTF-16 のバイト順が分からないためである。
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

    // 開いているファイルの見出しと定義を、移動のために返す。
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

    // `:vi`・`:vim`・`:nvim` で指定したエディタの場所を返す。判断は端末版と同じ `cian_core::editor::named` が行う。
    // シェルに `vim %f` を打つだけでは、vim の入っていない機械で `command not found` になるためである。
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
            other => anyhow::bail!("対応していない操作です: {other}"),
        };
        Ok(serde_json::json!({ "lines": out }))
    }

    // 開いているファイルを書く際の改行を変える。
    pub(super) fn on_eol(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let Some((_, file, _)) = self.open.as_mut() else {
            anyhow::bail!("開いているファイルがありません");
        };
        // `cr` も受け付ける。端末版のビューアは3種類を持ち、`_` に落とすと `:cr` が通知せずに LF になるためである。
        file.eol = match req.params["kind"].as_str() {
            Some("crlf") => cian_core::viewer::Eol::Crlf,
            Some("cr") => cian_core::viewer::Eol::Cr,
            _ => cian_core::viewer::Eol::Lf,
        };
        Ok(serde_json::json!({ "eol": format!("{:?}", file.eol) }))
    }

    // grep が見つけた全ファイルで置換する。置換は `u` で戻せず開いていないファイルにも書くため、先に全行の前後を計画として返す。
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

    // `init.lua` が指定するエディタか、環境変数が指定するエディタで、ファイルを開く。
    pub(super) fn on_editexternal(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let which = req.params["pane"].as_str().unwrap_or("left").to_string();
        let (path, name, is_dir) = self.selected(&which)?;
        if is_dir {
            anyhow::bail!("{name} はディレクトリです");
        }
        // `init.lua` の設定を `$VISUAL`・`$EDITOR` より優先する。判断は端末版と同じ `cian_core::editor` が行う。
        // 両方の前端が、同じ設定で同じエディタを開くためである。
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

    // クラウドのドライブと同期した Office の文書を扱う。`:office` はクラウドのコピーを Web アプリで開き、`:officelink` は .url を作る。
    pub(super) fn on_office(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let which = req.params["pane"].as_str().unwrap_or("left").to_string();
        let (path, name, _) = self.selected(&which)?;
        let cfg = cian_lua::load();
        let Some(url) = cian_core::office::cloud_url(&path, &cian_core::office::SyncMap::from_pairs(&cfg.sharepoint)) else {
            anyhow::bail!("{name} のクラウドのアドレスが分かりません（init.lua の cian.sharepoint{{…}} で設定できます）");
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
        // アプリの URI が有る場合は URI を使う。ブラウザではなく Word が開くためである。
        let target = cian_core::office::classify(&path)
            .and_then(|doc| cian_core::office::app_uri(doc, &url))
            .unwrap_or_else(|| url.clone());
        cian_core::proc::open_with_desktop(&target)?;
        Ok(serde_json::json!({ "opened": name, "url": url }))
    }

    // `init.lua` を読み直す。再起動しないと変わらない設定は、変えられなかったと返す。
    pub(super) fn on_reload(&mut self, _req: &Request) -> anyhow::Result<serde_json::Value> {
        let cfg = cian_lua::load();
        Ok(serde_json::json!({
            "ai": cfg.ai.is_some(),
            "sync_maps": cfg.sharepoint.len(),
            "ssh_hosts": cfg.ssh_hosts.len(),
        }))
    }

    // 16進の編集は上書きだけを行う。挿入すると後ろのオフセットがずれ、バイナリが中に持つオフセットと合わなくなるためである。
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

    // バイト列を書き戻し、元のファイルを `.bak` として残す。16進の編集は読んで確かめられないため、動いていた版を残す。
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

    // 開いているファイルを、別の文字コードで読み直す。ディスクから読み直さず、手元のバイト列を解釈し直す。
    // 書き込み中のログを読み直すと、見ていた内容と違うファイルになるためである。
    pub(super) fn on_encoding(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let Some((path, view)) = self.shown.as_mut() else {
            anyhow::bail!("開いているファイルがありません");
        };
        let want = match req.params["as"].as_str() {
            Some("utf8") => cian_core::viewer::TextEncoding::Utf8,
            Some("sjis") => cian_core::viewer::TextEncoding::ShiftJis,
            Some("utf16le") => cian_core::viewer::TextEncoding::Utf16Le,
            Some("utf16be") => cian_core::viewer::TextEncoding::Utf16Be,
            // 名前が無い場合は、次の文字コードに切り替える。端末版の `:enc` と同じく、文字化けが直るまで押下して使う。
            _ => view.encoding.next(),
        };
        view.redecode(want);
        let path = path.clone();
        let lines = view.lines.clone();
        let enc = format!("{:?}", view.encoding);
        let eol = format!("{:?}", view.eol);
        // 編集用のコピーも新しい文字コードに揃える。揃えないと、保存が読んだ時の文字コードで書くためである。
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

    // 開いているファイルで `:s/old/new/` を実行する。grep の全体置換と同じ置換の書き方を使う。
    pub(super) fn on_substitute(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let spec = req.params["spec"].as_str().unwrap_or("");
        let lines: Vec<String> = lines_of(req).unwrap_or_default();
        let sub = cian_core::substitute::parse(spec).map_err(|e| anyhow::anyhow!(e))?;
        let hits = cian_core::substitute::find(&sub, &lines, None);
        if hits.is_empty() {
            anyhow::bail!("置換する文字列が見つかりません");
        }
        let out = cian_core::substitute::apply(&lines, &hits);
        Ok(serde_json::json!({ "lines": out, "changed": hits.len() }))
    }

    // 比較の両側を文字列で返し、並べて編集するエディタに渡す。`compare` は報告の画面の行を返し、`twofiles` は直すための内容を返す。
    pub(super) fn on_twofiles(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let ok = req.params["ok"].as_bool().unwrap_or(false);
        let (_, ln, ld) = self.selected("left")?;
        let (_, rn, rd) = self.selected("right")?;
        if ld || rd {
            anyhow::bail!("並べて編集できるのは、ファイル同士の場合だけです");
        }
        // サーバのファイルは取得してから並べる。大きいファイルは先に訊くため、`needs_ok` を返してウィンドウ版に決めさせる（`here_or_fetched`）。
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
        // 左右の両方を記録する。どちらで `save` しても、読んだ時の文字コードで書き戻すためである。
        self.open = Some((lp.clone(), l.clone(), cian_core::stamp::of(&lp)));
        self.pair = Some((rp.clone(), r.clone()));
        Ok(serde_json::json!({
            "left": { "name": ln, "lines": l.lines, "encoding": format!("{:?}", l.encoding) },
            "right": { "name": rn, "lines": r.lines, "encoding": format!("{:?}", r.encoding) },
            "lang": lang,
        }))
    }

    // 比較の右側を保存する。
    pub(super) fn on_savepair(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let Some((path, original)) = self.pair.as_ref() else {
            anyhow::bail!("並べて編集しているファイルがありません");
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

    // 矩形の編集を行う。切り取りと、左端か右端への文字の挿入である。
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
            other => anyhow::bail!("対応していない矩形の操作です: {other}"),
        };
        Ok(serde_json::json!({ "lines": out }))
    }

    /// ビューアに出す1つのファイルを、エンジンが保存のために持ち、画面に返す値を作る。
    /// `file` は編集できる文字のコピーで、二進のファイルと編集させないファイルでは None である。
    fn hold_view(
        &mut self,
        path: std::path::PathBuf,
        name: String,
        len: u64,
        shown: cian_core::viewer::View,
        file: Option<cian_core::grepedit::TextFile>,
    ) -> serde_json::Value {
        let binary = matches!(shown.kind, cian_core::viewer::ViewKind::Binary);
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
        // 文字と二進は別の欄に持つ。文字は元の文字コードで、二進はバイトのまま保存するため、1つの欄では保存の側が種類を推測することになる。
        if binary {
            self.open = None;
            self.hex = Some((path.clone(), shown.clone()));
        } else {
            self.hex = None;
            self.open = file.map(|f| (path.clone(), f, cian_core::stamp::of(&path)));
        }
        self.shown = Some((path, shown));
        reply
    }

    pub(super) fn on_viewpath(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let path = std::path::PathBuf::from(arg(req, "path"));
        // 名前付きパイプや `/dev/zero` は実在するが、読むと返らない。「ありません」ではなく、何であるかを返す。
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
        Ok(self.hold_view(path, name, len, shown, file))
    }

    // バッファを別の名前で書き、元のファイルは残す。衝突した場合に、相手と自分の両方の内容を残す手段である。
    // 開いているファイルの文字コード・BOM・改行で書く。UTF-8 に変わると、元のファイルと比べられないためである。
    pub(super) fn on_saveas(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let to = std::path::PathBuf::from(arg(req, "path"));
        if to.as_os_str().is_empty() {
            anyhow::bail!("保存先を入力してください");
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
        // エディタが開くファイルを新しいファイルに切り替える。次の Ctrl+S が、元のファイルへ書かないためである。
        let st = cian_core::stamp::of(&to);
        self.open = Some((to, file, st));
        Ok(serde_json::json!({ "saved": name }))
    }

    // `:mermaid` で、ファイルの図をブラウザで大きく表示する。抽出とページは端末版と同じものを使う。
    // 設定の隣に `mermaid.min.js` が有れば CDN より優先する。オフラインの機械では CDN に接続できないためである。
    pub(super) fn on_mermaid(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let text = req.params["text"].as_str().unwrap_or("");
        let lines: Vec<String> = text.lines().map(str::to_string).collect();
        let blocks = cian_core::mermaid::extract_blocks(&lines);
        if blocks.is_empty() {
            anyhow::bail!("mermaid ブロックがありません");
        }
        // ウィンドウ版は図を自分で描くため、図のブロックだけを返す。ブロックの抽出をエンジンの1か所に置き、`~~~` の扱いを揃えるためである。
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

    // `init.lua` が定めるスニペットを、Ctrl+Shift+Enter のために返す。
    pub(super) fn on_snippets(&mut self, _req: &Request) -> anyhow::Result<serde_json::Value> {
        let cfg = cian_lua::load();
        Ok(serde_json::json!({
            "rows": cfg.snippets.iter().map(|sn| serde_json::json!({
                // `confirm` を渡す。渡さないと「実行の前に確認する」と指定したスニペットが、確認なしにシェルへ送られるためである。
                "name": sn.name, "cmd": sn.cmd, "enter": sn.enter,
                "confirm": sn.confirm,
            })).collect::<Vec<_>>(),
        }))
    }

    // 開いている Markdown のファイルで、指定の行のタスクのチェックを切り替える（`markdown::set_check`）。
    // ウィンドウ版は返った行をエディタに戻して通常どおり保存するため、プレビューのチェックも入力と同じ衝突の確認を通る。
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

    // 開いているファイルを、プレビュー用の HTML にする。端末版と同じ解析を使い、ウィンドウ版には解釈の済んだ HTML を渡す。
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
