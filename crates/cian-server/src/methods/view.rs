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
    // ファイルを OS が関連付けたアプリで開く。ディレクトリの場合は、反対側のペインで開く（端末版の Ctrl+Enter と同じ）。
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

    // ビューアのためにファイルを読む。Shift_JIS などのファイルも読めるように、エンジンが文字コードを判定する。
    pub(super) fn on_view(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let which = req.params["pane"].as_str().unwrap_or("left").to_string();
        let (path, name, is_dir) = self.selected(&which)?;
        if is_dir {
            anyhow::bail!("{name} はディレクトリです");
        }
        let len = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
        // `view_file` は、文字コードを判定した文字列・バイナリの16進表示・Office や PDF から取り出した文字を返す。
        let shown = cian_core::viewer::view_file(&path)?;
        let binary = matches!(shown.kind, cian_core::viewer::ViewKind::Binary);
        // 保存に使う内容は、テキストを全部読めた場合だけ持つ。16進表示の文字列や、途中までの内容を、ファイルに書かないためである。
        let file = if binary || shown.truncated {
            None
        } else {
            cian_core::grepedit::read_text(&path).ok()
        };
        Ok(self.hold_view(path, name, len, shown, file))
    }

    // 開いているファイルを、読んだ時の文字コードで書き戻す。
    pub(super) fn on_save(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        // 先頭だけを読んだ大きいファイルは保存しない。保存すると、読んでいない後ろの部分が消えるためである。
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
        // 開いた後にファイルが変更されていた場合は、保存を断る。共有フォルダなどで、ほかの利用者が保存した内容を消さないためである。
        // ウィンドウ版は、上書き・別名で保存・差分の表示のどれかを利用者に選んでもらう。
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
        // 書いた後に印を取り直す。取り直さないと、次の保存で、自分の保存をほかの利用者の変更と誤るためである。
        let st = cian_core::stamp::of(path);
        let path = path.clone();
        self.open = Some((path.clone(), file, st));
        // 比較のためにサーバから取得したファイルなら、サーバへ書き戻す。表示する名前も、サーバでのファイル名にする。
        let name = self.remote_name(&path).unwrap_or(name);
        self.put_back(&path)?;
        Ok(serde_json::json!({ "saved": name, "lines": lines }))
    }

    // ウィンドウ版が表示する画像などの、ファイルの中身を Base64 で返す。上限より大きいファイルは断る。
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

    // UTF-8 の BOM を取り除く。UTF-16 の BOM は残す。取り除くと、UTF-16 のバイトの順序が分からなくなるためである。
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

    // 開いているファイルの、見出しと定義の一覧を返す。選んだ行へ移動するために使う。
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

    // `:vi`・`:vim`・`:nvim` で指定されたエディタの実行ファイルを探し、場所を返す。
    // PATH に無くても、cian に同梱した vim などを使えるようにするためである。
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

    // 開いているファイルを保存するときの、改行の種類を変える。
    pub(super) fn on_eol(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let Some((_, file, _)) = self.open.as_mut() else {
            anyhow::bail!("開いているファイルがありません");
        };
        // `cr` も受け付ける。受け付けないと、`:cr` を実行したときに、エラーを出さずに LF にしてしまうためである。
        file.eol = match req.params["kind"].as_str() {
            Some("crlf") => cian_core::viewer::Eol::Crlf,
            Some("cr") => cian_core::viewer::Eol::Cr,
            _ => cian_core::viewer::Eol::Lf,
        };
        Ok(serde_json::json!({ "eol": format!("{:?}", file.eol) }))
    }

    // grep で見つけたファイルの置換について、変更前後の行の一覧を返す。置換は `u` で戻せないため、実行の前に利用者が確認する。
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
        // `init.lua` の設定を `$VISUAL`・`$EDITOR` より優先する。端末版と同じ
        // `cian_core::editor` で決めるため、同じ設定なら両方の前端で同じエディタが開く。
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

    // 同期フォルダにある Office の文書の、クラウド側のファイルを扱う。`:office` はアプリで開き、`:officelink` は .url のショートカットを作る。
    pub(super) fn on_office(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let which = req.params["pane"].as_str().unwrap_or("left").to_string();
        let (path, name, is_dir) = self.selected(&which)?;
        // ショートカットの対象を、端末版と同じく Office の文書だけにする。
        if req.method == "officelink" && (is_dir || cian_core::office::classify(&path).is_none()) {
            anyhow::bail!("{name} は Office の文書ではないため、ショートカットを作りません");
        }
        let cfg = cian_lua::load();
        let Some(url) = cian_core::office::cloud_url(&path, &cian_core::office::SyncMap::from_pairs(&cfg.sharepoint)) else {
            anyhow::bail!("{name} のクラウドのアドレスが分かりません（init.lua の cian.sharepoint{{…}} で設定できます）");
        };
        if req.method == "officelink" {
            return self.write_office_link(&which, &path, &url);
        }
        // アプリの URI がある場合は、URI を使う。ブラウザではなく、Word などのアプリで開くためである。
        let target = cian_core::office::classify(&path)
            .and_then(|doc| cian_core::office::app_uri(doc, &url))
            .unwrap_or_else(|| url.clone());
        cian_core::proc::open_with_desktop(&target)?;
        Ok(serde_json::json!({ "opened": name, "url": url }))
    }

    /// 文書と同じ場所に、`url` を指すショートカットを作る。返事の `made` は、番号を付けた場合も含めて、実際に付いた名前である。
    fn write_office_link(&mut self, which: &str, path: &std::path::Path, url: &str) -> anyhow::Result<serde_json::Value> {
        let dir = path.parent().unwrap_or(path);
        let stem = path.file_stem().unwrap_or_default().to_string_lossy();
        let at = cian_core::office::create_url_shortcut(dir, &stem, url)?;
        self.did(Undo::Created { path: at.clone() });
        self.pane_mut(which)?.reload()?;
        let mut reply = self.view(which)?;
        reply["made"] = serde_json::json!(at.file_name().map(|s| s.to_string_lossy().into_owned()));
        Ok(reply)
    }

    // `init.lua` を読み直す。再起動しないと適用されない設定は、適用できなかったことを返す。
    pub(super) fn on_reload(&mut self, _req: &Request) -> anyhow::Result<serde_json::Value> {
        let cfg = cian_lua::load();
        Ok(serde_json::json!({
            "ai": cfg.ai.is_some(),
            "sync_maps": cfg.sharepoint.len(),
            "ssh_hosts": cfg.ssh_hosts.len(),
        }))
    }

    // 16進の編集では、上書きだけができる。バイトを挿入すると後ろの位置がずれ、ファイルの中に記録された位置と合わなくなるためである。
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

    // バイト列を書き戻し、元のファイルを `.bak` として残す。16進の編集は内容の誤りに気づきにくいため、元に戻せるようにする。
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

    // 開いているファイルを、別の文字コードで読み直す。開いたときに読んだバイト列を使う。
    // ディスクから読み直すと、書き込み中のログなどでは、表示中の内容が変わるためである。
    pub(super) fn on_encoding(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let Some((path, view)) = self.shown.as_mut() else {
            anyhow::bail!("開いているファイルがありません");
        };
        let want = match req.params["as"].as_str() {
            Some("utf8") => cian_core::viewer::TextEncoding::Utf8,
            Some("sjis") => cian_core::viewer::TextEncoding::ShiftJis,
            Some("utf16le") => cian_core::viewer::TextEncoding::Utf16Le,
            Some("utf16be") => cian_core::viewer::TextEncoding::Utf16Be,
            // 名前が無い場合は、次の文字コードに切り替える。端末版の `:enc` と同じく、文字化けが直るまで繰り返し実行できる。
            _ => view.encoding.next(),
        };
        view.redecode(want);
        let path = path.clone();
        let lines = view.lines.clone();
        let enc = format!("{:?}", view.encoding);
        let eol = format!("{:?}", view.eol);
        // 保存に使う内容も、新しい文字コードに変える。変えないと、開いたときの文字コードで保存されるためである。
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

    // 比較の両側を文字列で返し、並べて編集するエディタに渡す。`compare` は差分の一覧を返し、`twofiles` は編集するための全文を返す。
    pub(super) fn on_twofiles(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let ok = req.params["ok"].as_bool().unwrap_or(false);
        let (_, ln, ld) = self.selected("left")?;
        let (_, rn, rd) = self.selected("right")?;
        if ld || rd {
            anyhow::bail!("並べて編集できるのは、ファイル同士の場合だけです");
        }
        // サーバのファイルは取得してから並べる。大きいファイルの場合は、`needs_ok` を返してウィンドウ版に確認させる（`here_or_fetched`）。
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
        // 左右の両方を記録する。どちらを保存しても、開いたときの文字コードで書き戻すためである。
        self.open = Some((lp.clone(), l.clone(), cian_core::stamp::of(&lp)));
        self.pair = Some((rp.clone(), r.clone()));
        Ok(serde_json::json!({
            "left": { "name": ln, "lines": l.lines, "encoding": format!("{:?}", l.encoding) },
            "right": { "name": rn, "lines": r.lines, "encoding": format!("{:?}", r.encoding) },
            "lang": lang,
        }))
    }

    // 並べて編集している右側のファイルを保存する。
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

    // 矩形で選択した範囲を編集する。切り取り・置き換えと、左端か右端への文字の挿入ができる。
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

    /// ビューアに表示するファイルを、後の保存のために記録し、ウィンドウ版に返す値を作る。
    /// `file` は保存に使う内容で、バイナリのファイルと、編集させないファイルでは None である。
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
        // テキストは `open` に、バイナリは `hex` に分けて持つ。テキストは元の文字コードに変換し、バイナリは変換せずに保存するためである。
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
        // 名前付きパイプや `/dev/zero` は、読み込みが終わらないため、開かずに種類を返す。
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

    // 編集中の内容を別の名前で保存し、元のファイルは残す。ほかの利用者の変更と重なった場合に、両方の内容を残せる。
    // 開いているファイルの文字コード・BOM・改行で書く。文字コードが変わると、元のファイルとの差分が全行になるためである。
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
        // 編集中のファイルを、新しいファイルに切り替える。切り替えないと、次の Ctrl+S が元のファイルを上書きするためである。
        let st = cian_core::stamp::of(&to);
        self.open = Some((to, file, st));
        Ok(serde_json::json!({ "saved": name }))
    }

    // `:mermaid` で、ファイルの中の図をブラウザで表示する。
    // 設定ファイルの隣に `mermaid.min.js` があれば使い、無ければ CDN から読み込む。オフラインの PC では CDN に接続できないためである。
    pub(super) fn on_mermaid(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let text = req.params["text"].as_str().unwrap_or("");
        let lines: Vec<String> = text.lines().map(str::to_string).collect();
        let blocks = cian_core::mermaid::extract_blocks(&lines);
        if blocks.is_empty() {
            anyhow::bail!("mermaid ブロックがありません");
        }
        // `open` が false の場合は、図のブロックだけを返す。ウィンドウ版が、画面の中に図を描くために使う。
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

    // `init.lua` のスニペットの一覧を返す。Ctrl+Shift+Enter の画面に表示するために使う。
    pub(super) fn on_snippets(&mut self, _req: &Request) -> anyhow::Result<serde_json::Value> {
        let cfg = cian_lua::load();
        Ok(serde_json::json!({
            "rows": cfg.snippets.iter().map(|sn| serde_json::json!({
                // `confirm` も渡す。渡さないと、送る前に確認する指定のスニペットが、確認なしに送られるためである。
                "name": sn.name, "cmd": sn.cmd, "enter": sn.enter,
                "confirm": sn.confirm,
            })).collect::<Vec<_>>(),
        }))
    }

    // 開いている Markdown のファイルで、指定の行のタスクのチェックを切り替える（`markdown::set_check`）。
    // ウィンドウ版は、返された行をエディタに反映してから保存する。ほかの利用者の変更の確認も、通常の保存と同じく行われる。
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

    // 開いているファイルを、プレビュー用の HTML にする。端末版と同じ関数で解析する。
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

#[cfg(test)]
mod office_link_tests {
    use super::*;

    /// 既にある `.url` を変えずに番号を付けて作り、付いた名前を返し、取り消しで新しい方だけを片付けることを確かめる。
    #[test]
    fn an_office_link_keeps_the_shortcut_that_is_there() {
        let d = tempfile::tempdir().unwrap();
        let old = d.path().join("plan.url");
        std::fs::write(&old, "元からある中身").unwrap();
        let mut s = Session::new(d.path().to_path_buf(), Out::piped().0).unwrap();
        let r = s.write_office_link("left", &d.path().join("plan.docx"), "https://example.invalid/p").unwrap();
        assert_eq!(std::fs::read_to_string(&old).unwrap(), "元からある中身");
        assert_eq!(r["made"], "plan-1.url");
        assert!(d.path().join("plan-1.url").is_file());
        s.on_undo(&Request { id: 1, method: "undo".into(), params: serde_json::json!({}) }).unwrap();
        assert!(old.is_file() && !d.path().join("plan-1.url").exists());
    }

    /// Office の文書以外では、ショートカットを作らずに理由を返すことを確かめる。
    #[test]
    fn an_office_link_is_only_for_office_documents() {
        let d = tempfile::tempdir().unwrap();
        std::fs::create_dir(d.path().join("dir.docx")).unwrap();
        for name in ["note.txt", "other.url", "plan.docx"] {
            std::fs::write(d.path().join(name), "x").unwrap();
        }
        let mut s = Session::new(d.path().to_path_buf(), Out::piped().0).unwrap();
        let mut ask = |name: &str| {
            let pane = s.pane_mut("left").unwrap();
            pane.cursor = pane.entries.iter().position(|e| e.name == name).unwrap();
            let req = Request { id: 1, method: "officelink".into(), params: serde_json::json!({ "pane": "left" }) };
            s.on_office(&req).unwrap_err().to_string()
        };
        for name in ["note.txt", "other.url", "dir.docx"] {
            let said = ask(name);
            assert!(said.contains(name) && said.contains("Office の文書ではない"), "{said}");
        }
        // 文書の場合は次の段へ進み、同期したライブラリの外にあることを理由に止まる。
        assert!(ask("plan.docx").contains("クラウドのアドレスが分かりません"));
        assert_eq!(std::fs::read_dir(d.path()).unwrap().count(), 4, "ショートカットを作っている");
    }
}
