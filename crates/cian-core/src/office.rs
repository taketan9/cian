//! よく使う文書の形式から文字を取り出し、F3 でプレビューする。Office や変換ツールの無い Windows でも読めるよう、外部のツールは使わない。
//! Office の XML 形式と PDF を読み、古いバイナリ形式は読める文字を探す。レイアウトは再現しない。

use std::io::Read;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};

/// cian が文字を取り出せる文書の形式を表す。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Doc {
    Docx,
    Xlsx,
    Pptx,
    Pdf,
    /// 2007年より前の Word（`.doc`）である。OLE のバイナリで、読める文字を探すだけである。
    LegacyWord,
    /// 2007年より前の Excel（`.xls`）である。OLE のバイナリで、読める文字を探すだけである。
    LegacyExcel,
    /// 2007年より前の PowerPoint（`.ppt`）である。OLE のバイナリで、読める文字を探すだけである。
    LegacyPpt,
}

impl Doc {
    /// 古いバイナリ形式から読める文字を探すだけの場合に true を返す。
    /// 呼び出し側が、元の文書どおりの表示ではないことを、利用者に伝えるためである。
    pub fn is_best_effort(self) -> bool {
        matches!(self, Doc::LegacyWord | Doc::LegacyExcel | Doc::LegacyPpt)
    }

    /// プレビューの見出しに表示する、短い名前を返す。
    pub fn label(self) -> &'static str {
        match self {
            Doc::Docx => "Word",
            Doc::Xlsx => "Excel",
            Doc::Pptx => "PowerPoint",
            Doc::Pdf => "PDF",
            Doc::LegacyWord => "Word (legacy .doc)",
            Doc::LegacyExcel => "Excel (legacy .xls)",
            Doc::LegacyPpt => "PowerPoint (legacy .ppt)",
        }
    }
}

/// `path` を拡張子で分類する。プレビューできる文書でなければ `None` を返す。
pub fn classify(path: &Path) -> Option<Doc> {
    let ext = path.extension()?.to_str()?.to_lowercase();
    Some(match ext.as_str() {
        "docx" | "docm" => Doc::Docx,
        "xlsx" | "xlsm" => Doc::Xlsx,
        "pptx" | "pptm" => Doc::Pptx,
        "pdf" => Doc::Pdf,
        "doc" => Doc::LegacyWord,
        // `.xlm` は `.xls` の打ち間違いとして多いため、`.xls` と同じに扱う。
        "xls" | "xlm" => Doc::LegacyExcel,
        "ppt" => Doc::LegacyPpt,
        _ => return None,
    })
}

/// 同期したフォルダと、同じファイルのクラウドのアドレスの組を表す。
/// 同期したフォルダは普通のディレクトリと見分けられないため、推測せず、利用者が `init.lua` に書いた組を使う。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SyncMap {
    /// ライブラリを同期する、手元のフォルダである。
    pub local: PathBuf,
    /// SharePoint か OneDrive のアドレスである。末尾の `/` は持たない。
    pub url: String,
}

impl SyncMap {
    /// 設定に書いた組を、`~` を展開して返す。
    /// 両方の前端が同じ `cian.sharepoint{…}` を読むため、先頭の `~` の展開を cian-core で行う。
    pub fn from_pairs(pairs: &[(String, String)]) -> Vec<SyncMap> {
        pairs
            .iter()
            .map(|(local, url)| SyncMap {
                local: expand_home(local),
                url: url.trim_end_matches('/').to_string(),
            })
            .collect()
    }
}

fn expand_home(path: &str) -> PathBuf {
    let Some(rest) = path.strip_prefix('~') else { return PathBuf::from(path) };
    match std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" }) {
        Some(home) => PathBuf::from(format!("{}{rest}", home.to_string_lossy())),
        None => PathBuf::from(path),
    }
}

/// `path` が組のフォルダの下にある場合に、クラウドのアドレスを返す。最も長く一致した組を使う。
/// ライブラリの中に別のライブラリを同期した場合、ファイルが属するのは内側のライブラリのためである。
pub fn cloud_url(path: &Path, maps: &[SyncMap]) -> Option<String> {
    let best = maps
        .iter()
        .filter(|m| path.starts_with(&m.local))
        .max_by_key(|m| m.local.as_os_str().len())?;
    let rest = path.strip_prefix(&best.local).ok()?;
    let mut url = best.url.trim_end_matches('/').to_string();
    for part in rest.components() {
        url.push('/');
        url.push_str(&percent_encode(&part.as_os_str().to_string_lossy()));
    }
    Some(url)
}

/// パスの1区切りをパーセントの符号に変える。文書の名前に出てきて URL を壊す文字だけを変え、汎用の変換はしない。
fn percent_encode(seg: &str) -> String {
    let mut out = String::with_capacity(seg.len());
    for b in seg.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char)
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// `url` の文書を、種類（`doc`）に合うデスクトップのアプリで開く URI を返す。`ofe|u|` は Office の「編集用に開く」である。
/// クラウドの文書をアプリに渡すと共同編集とチェックアウトが動き、同期した手元のファイルを開くと、ほかの人の編集と食い違う場合があるためである。
pub fn app_uri(doc: Doc, url: &str) -> Option<String> {
    let scheme = match doc {
        Doc::Docx | Doc::LegacyWord => "ms-word",
        Doc::Xlsx | Doc::LegacyExcel => "ms-excel",
        Doc::Pptx | Doc::LegacyPpt => "ms-powerpoint",
        Doc::Pdf => return None,
    };
    Some(format!("{scheme}:ofe|u|{url}"))
}

/// `url` を指す Windows の `.url` ショートカットの中身を返す。
/// `.url` は INI の文書で、どの Windows でも追加のソフトなしで開け、メールで送っても使える。
pub fn url_shortcut(url: &str) -> String {
    format!("[InternetShortcut]\r\nURL={url}\r\n")
}

/// `url` を指すショートカットを `dir` に新しく作り、作ったパスを返す。
/// `stem.url` が既にあれば、上書きせずに、[`crate::archive::unique_dir`] と同じく `-1`・`-2`… を付ける。
pub fn create_url_shortcut(dir: &Path, stem: &str, url: &str) -> std::io::Result<PathBuf> {
    let mut n = 0u32;
    loop {
        let name = if n == 0 { format!("{stem}.url") } else { format!("{stem}-{n}.url") };
        let at = dir.join(name);
        // `create_new` で開く。空きを確かめた直後に別のファイルが作られても、上書きしないためである。
        match std::fs::OpenOptions::new().write(true).create_new(true).open(&at) {
            Ok(mut f) => {
                let wrote = std::io::Write::write_all(&mut f, url_shortcut(url).as_bytes());
                if wrote.is_err() {
                    // 途中まで書いたショートカットは開けないため、残さない。
                    let _ = std::fs::remove_file(&at);
                }
                return wrote.map(|()| at);
            }
            Err(_) if at.symlink_metadata().is_ok() => n += 1,
            Err(e) => return Err(e),
        }
    }
}

/// PDF を読む大きさの上限である。PDF は非常に大きい場合があり、プレビューには一部で足りる。
const PDF_READ_LIMIT: u64 = 48 * 1024 * 1024;
/// 取り出す行数の上限である。巨大な表でも、ビューアが応答しなくならないようにするためである。
const MAX_LINES: usize = 50_000;

/// `path` の文書の種類と、取り出した文字（表示用の行）を返す。
/// 種類は、呼び出し側がプレビューの見出しと、元の文書どおりの表示ではないという注意に使う。
pub fn extract(path: &Path) -> Result<(Doc, Vec<String>)> {
    let doc = classify(path).context("not a previewable document")?;
    let mut lines = match doc {
        Doc::Docx => docx(path)?,
        Doc::Xlsx => xlsx(path)?,
        Doc::Pptx => pptx(path)?,
        Doc::Pdf => pdf(path)?,
        Doc::LegacyWord | Doc::LegacyExcel | Doc::LegacyPpt => legacy(path)?,
    };
    if lines.len() > MAX_LINES {
        lines.truncate(MAX_LINES);
        lines.push(String::new());
        lines.push(format!("… (truncated at {} lines)", MAX_LINES));
    }
    if lines.iter().all(|l| l.trim().is_empty()) {
        lines = vec![
            "(no extractable text)".to_string(),
            String::new(),
            "This document has no text cian can read out — it may be scanned".to_string(),
            "images, or use fonts whose character mapping isn't embedded.".to_string(),
        ];
    }
    Ok((doc, lines))
}

// OOXML (docx/xlsx/pptx)

type Zip = zip::ZipArchive<std::fs::File>;

fn open_zip(path: &Path) -> Result<Zip> {
    let f = std::fs::File::open(path).with_context(|| format!("open {}", path.display()))?;
    zip::ZipArchive::new(f).with_context(|| format!("{} is not a readable zip", path.display()))
}

/// zip の中の `name` の項目を UTF-8 で読む（OOXML の部品は UTF-8 である）。無ければ `None` を返す。
fn entry(zip: &mut Zip, name: &str) -> Option<String> {
    let mut f = zip.by_name(name).ok()?;
    let mut buf = Vec::new();
    f.read_to_end(&mut buf).ok()?;
    Some(String::from_utf8_lossy(&buf).into_owned())
}

fn docx(path: &Path) -> Result<Vec<String>> {
    let mut zip = open_zip(path)?;
    let xml = entry(&mut zip, "word/document.xml").context("no word/document.xml (not a .docx?)")?;
    let text = ooxml_text(&xml, "w:t", &["w:p"], &["w:br", "w:cr"], &["w:tab"]);
    Ok(tidy_lines(&text))
}

fn pptx(path: &Path) -> Result<Vec<String>> {
    let mut zip = open_zip(path)?;
    let mut names: Vec<String> = zip
        .file_names()
        .filter(|n| n.starts_with("ppt/slides/slide") && n.ends_with(".xml"))
        .map(|s| s.to_string())
        .collect();
    names.sort_by_key(|n| number_in(n));
    let mut out = Vec::new();
    for (idx, name) in names.iter().enumerate() {
        let Some(xml) = entry(&mut zip, name) else { continue };
        let text = ooxml_text(&xml, "a:t", &["a:p"], &["a:br"], &[]);
        out.push(format!("── Slide {} ──", idx + 1));
        out.extend(tidy_lines(&text));
        out.push(String::new());
    }
    Ok(out)
}

fn xlsx(path: &Path) -> Result<Vec<String>> {
    let mut zip = open_zip(path)?;
    let shared = entry(&mut zip, "xl/sharedStrings.xml")
        .map(|x| shared_strings(&x))
        .unwrap_or_default();
    let titles = entry(&mut zip, "xl/workbook.xml")
        .map(|x| workbook_sheet_names(&x))
        .unwrap_or_default();
    let mut names: Vec<String> = zip
        .file_names()
        .filter(|n| n.starts_with("xl/worksheets/sheet") && n.ends_with(".xml"))
        .map(|s| s.to_string())
        .collect();
    names.sort_by_key(|n| number_in(n));
    let mut out = Vec::new();
    for (idx, name) in names.iter().enumerate() {
        let Some(xml) = entry(&mut zip, name) else { continue };
        let title = titles.get(idx).cloned().unwrap_or_else(|| format!("Sheet{}", idx + 1));
        out.push(format!("── {} ──", title));
        out.extend(sheet_lines(&xml, &shared));
        out.push(String::new());
    }
    Ok(out)
}

/// Word と PowerPoint が共用する、タグを順に読む小さな取り出し処理である。`text_el` の中の文字を集め、段落の終わりと `br` で改行する。
/// `tab` でタブを入れる。XML を完全には解析しない。OOXML の文字の部分は形が決まっており、タグを順に読むだけで取り出せるためである。
fn ooxml_text(xml: &str, text_el: &str, para_ends: &[&str], breaks: &[&str], tabs: &[&str]) -> String {
    let mut out = String::new();
    let mut depth = 0u32; // `text_el` の中の入れ子の深さである
    let b = xml.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'<' {
            let Some(rel) = xml[i..].find('>') else { break };
            let close = i + rel;
            let inner = &xml[i + 1..close]; // e.g. "w:t xml:space=\"preserve\"", "/w:p", "w:br/"
            let is_close = inner.starts_with('/');
            let self_closing = inner.ends_with('/');
            let name = tag_name(inner);
            if name == text_el {
                if is_close {
                    depth = depth.saturating_sub(1);
                } else if !self_closing {
                    depth += 1;
                }
            } else if (is_close && para_ends.contains(&name)) || breaks.contains(&name) {
                out.push('\n');
            } else if tabs.contains(&name) {
                out.push('\t');
            }
            i = close + 1;
        } else {
            let next = xml[i..].find('<').map(|r| i + r).unwrap_or(b.len());
            if depth > 0 {
                out.push_str(&decode_entities(&xml[i..next]));
            }
            i = next;
        }
    }
    out
}

/// タグの中身から要素の名前を返す。先頭の `/` と属性を除く（`"w:t xml:space=…"` → `"w:t"`、`"/w:p"` → `"w:p"`）。
fn tag_name(inner: &str) -> &str {
    let s = inner.strip_prefix('/').unwrap_or(inner);
    let end = s
        .find([' ', '/', '\t', '\n', '\r', '>'])
        .unwrap_or(s.len());
    &s[..end]
}

/// `slide12.xml` や `sheet3.xml` の末尾の数を返す。並べる順に使う。
fn number_in(name: &str) -> u32 {
    let digits: String = name
        .rsplit(|c: char| !c.is_ascii_digit())
        .find(|s| !s.is_empty())
        .unwrap_or("0")
        .to_string();
    digits.parse().unwrap_or(0)
}

/// 共有の文字列の表を返す。`<si>` ごとに1つの文字列を作り、中の `<t>` をつなげる。
fn shared_strings(xml: &str) -> Vec<String> {
    between_all(xml, "<si>", "</si>")
        .iter()
        .map(|si| tag_contents(si, "t").join(""))
        .collect()
}

/// `xl/workbook.xml` の `<sheet>` から、シートの表示名をブックの順で返す。
fn workbook_sheet_names(xml: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut i = 0;
    while let Some(rel) = xml[i..].find("<sheet ") {
        let start = i + rel;
        let Some(gt) = xml[start..].find('>') else { break };
        let tag = &xml[start..start + gt];
        if let Some(name) = attr(tag, "name") {
            out.push(decode_entities(&name));
        }
        i = start + gt + 1;
    }
    out
}

/// ワークシートの行を、セルを `│` で区切った行で返す。
fn sheet_lines(xml: &str, shared: &[String]) -> Vec<String> {
    let mut lines = Vec::new();
    for row in between_all(xml, "<row", "</row>") {
        let mut cells = row_cells(&row, shared);
        cells.sort_by_key(|(c, _)| *c);
        // 末尾の空のセルを削る。値の少ない行が、区切りの `│` だけで長くなるのを防ぐためである。
        while cells.last().map(|(_, v)| v.trim().is_empty()).unwrap_or(false) {
            cells.pop();
        }
        lines.push(cells.iter().map(|(_, v)| v.replace('\n', " ")).collect::<Vec<_>>().join(" │ "));
    }
    lines
}

/// `<row>` のセルを `(列の番号, 値)` の組に読む。
fn row_cells(row: &str, shared: &[String]) -> Vec<(u32, String)> {
    let mut out = Vec::new();
    let mut i = 0;
    while let Some(rel) = row[i..].find("<c") {
        let cstart = i + rel;
        let after = row[cstart + 2..].chars().next();
        if !matches!(after, Some(' ') | Some('>') | Some('/')) {
            i = cstart + 2;
            continue;
        }
        let Some(gtrel) = row[cstart..].find('>') else { break };
        let gt = cstart + gtrel;
        let opentag = &row[cstart..=gt];
        let col = attr(opentag, "r").map(|r| col_index(&r)).unwrap_or(out.len() as u32);
        let typ = attr(opentag, "t").unwrap_or_default();
        if opentag.ends_with("/>") {
            i = gt + 1;
            continue; // 中身の無い自己終了のセルである
        }
        let cend = row[gt..].find("</c>").map(|r| gt + r).unwrap_or(row.len());
        let body = &row[gt + 1..cend];
        let val = match typ.as_str() {
            "s" => tag_contents(body, "v")
                .first()
                .and_then(|s| s.trim().parse::<usize>().ok())
                .and_then(|idx| shared.get(idx).cloned())
                .unwrap_or_default(),
            "inlineStr" | "str" => tag_contents(body, "t").join(""),
            _ => tag_contents(body, "v").first().cloned().unwrap_or_default(),
        };
        out.push((col, val));
        i = cend + 4;
    }
    out
}

/// セルの参照から列の番号を返す（`"A1"` → 0、`"B7"` → 1、`"AA3"` → 26）。
fn col_index(cell_ref: &str) -> u32 {
    let mut n: u32 = 0;
    for c in cell_ref.chars() {
        if c.is_ascii_alphabetic() {
            n = n * 26 + (c.to_ascii_uppercase() as u32 - 'A' as u32 + 1);
        } else {
            break;
        }
    }
    n.saturating_sub(1)
}

/// 開始タグの属性 `key` の値を返す（例: `attr("<c r=\"A1\">", "r")`）。
fn attr(tag: &str, key: &str) -> Option<String> {
    let pat = format!("{}=\"", key);
    let start = tag.find(&pat)? + pat.len();
    let end = tag[start..].find('"')? + start;
    Some(tag[start..end].to_string())
}

/// すべての `<name …>…</name>` の中の文字を、実体参照を戻して返す。自己終了のタグは何も返さない。
/// 表の XML の `<t>` と `<v>` に使う。
fn tag_contents(xml: &str, name: &str) -> Vec<String> {
    let mut out = Vec::new();
    let open = format!("<{}", name);
    let close = format!("</{}>", name);
    let mut i = 0;
    while let Some(rel) = xml[i..].find(&open) {
        let start = i + rel + open.len();
        let after = xml[start..].chars().next();
        if !matches!(after, Some('>') | Some(' ') | Some('/') | Some('\t') | Some('\n') | Some('\r')) {
            i = start; // 例: `<t` を探して `<title` に一致した場合
            continue;
        }
        let Some(gt) = xml[start..].find('>') else { break };
        let content_start = start + gt + 1;
        if xml[start..content_start].ends_with("/>") {
            i = content_start;
            continue;
        }
        let Some(cl) = xml[content_start..].find(&close) else { break };
        out.push(decode_entities(&xml[content_start..content_start + cl]));
        i = content_start + cl + close.len();
    }
    out
}

/// `open` と `close` で囲まれた部分を、順にすべて返す。入れ子は扱わない。
fn between_all(xml: &str, open: &str, close: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut i = 0;
    while let Some(rel) = xml[i..].find(open) {
        let start = i + rel + open.len();
        let Some(crel) = xml[start..].find(close) else { break };
        out.push(xml[start..start + crel].to_string());
        i = start + crel + close.len();
    }
    out
}

/// OOXML の文字に出てくる XML の実体参照を戻す。
fn decode_entities(s: &str) -> String {
    if !s.contains('&') {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(amp) = rest.find('&') {
        out.push_str(&rest[..amp]);
        let tail = &rest[amp..];
        if let Some(semi) = tail.find(';') {
            let ent = &tail[1..semi];
            match ent {
                "amp" => out.push('&'),
                "lt" => out.push('<'),
                "gt" => out.push('>'),
                "quot" => out.push('"'),
                "apos" => out.push('\''),
                _ if ent.starts_with("#x") || ent.starts_with("#X") => {
                    if let Some(c) = u32::from_str_radix(&ent[2..], 16).ok().and_then(char::from_u32) {
                        out.push(c);
                    }
                }
                _ if ent.starts_with('#') => {
                    if let Some(c) = ent[1..].parse::<u32>().ok().and_then(char::from_u32) {
                        out.push(c);
                    }
                }
                _ => {
                    out.push('&');
                    out.push_str(ent);
                    out.push(';');
                }
            }
            rest = &tail[semi + 1..];
        } else {
            out.push('&');
            rest = &tail[1..];
        }
    }
    out.push_str(rest);
    out
}

/// 取り出した文字を表示用の行にまとめる。末尾の空白を削り、続く空行を1つにする。タブはビューアが展開する。
fn tidy_lines(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for line in text.split('\n') {
        let line = line.trim_end().to_string();
        if line.is_empty() && out.last().map(|l| l.is_empty()).unwrap_or(true) {
            continue; // 先頭の空行と、2つ続く空行を出さない
        }
        out.push(line);
    }
    while out.last().map(|l| l.is_empty()).unwrap_or(false) {
        out.pop();
    }
    out
}

// PDF

fn pdf(path: &Path) -> Result<Vec<String>> {
    let mut f = std::fs::File::open(path).with_context(|| format!("open {}", path.display()))?;
    let mut data = Vec::new();
    f.by_ref().take(PDF_READ_LIMIT).read_to_end(&mut data)?;

    let mut text = String::new();
    let mut i = 0;
    while let Some(rel) = find_sub(&data[i..], b"stream") {
        let kw = i + rel;
        // ストリームの辞書はストリームの直前にある。Flate のフィルターは辞書に書かれる。
        let dict = &data[kw.saturating_sub(500)..kw];
        let flate = window_contains(dict, b"FlateDecode");
        // データは "stream" と、その後の改行（CR は無い場合がある、LF）の後から始まる。
        let mut ds = kw + 6;
        if data.get(ds) == Some(&b'\r') {
            ds += 1;
        }
        if data.get(ds) == Some(&b'\n') {
            ds += 1;
        }
        let Some(erel) = find_sub(&data[ds..], b"endstream") else { break };
        let raw = &data[ds..ds + erel];
        let decoded = if flate { inflate(raw).unwrap_or_default() } else { raw.to_vec() };
        // 表示する文字を持つのは内容のストリームだけである。フォントや画像などは飛ばす。
        if window_contains(&decoded, b"BT") || window_contains(&decoded, b"Tj") || window_contains(&decoded, b"TJ") {
            text.push_str(&pdf_content_text(&decoded));
            text.push('\n');
        }
        i = ds + erel + 9;
    }
    Ok(tidy_lines(&text))
}

/// 復号した PDF の内容のストリームから、`(…)` の文字列を取り出す。行の位置を決める演算子（`Td`・`TD`・`T*`・`'`・`"`）で改行する。
/// 独自の CMap を使う CID や Type0 の文字は扱わない。単純な文字の表示だけを使う PDF を対象にしている。
fn pdf_content_text(b: &[u8]) -> String {
    let mut out = String::new();
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'(' => {
                let (s, ni) = read_pdf_string(b, i + 1);
                out.push_str(&s);
                i = ni;
            }
            b'\'' | b'"' => {
                out.push('\n');
                i += 1;
            }
            b'T' if i + 1 < b.len() => {
                match b[i + 1] {
                    b'*' | b'd' | b'D' => out.push('\n'),
                    _ => {}
                }
                i += 2;
            }
            _ => i += 1,
        }
    }
    out
}

/// `(` の直後から PDF の文字列を読む。`\` のエスケープと、対になった括弧を扱う。
/// バイトは Latin-1 として読む。単純な PDF の多くは WinAnsi か PdfDoc の文字を使うためである。
fn read_pdf_string(b: &[u8], mut i: usize) -> (String, usize) {
    let mut bytes = Vec::new();
    let mut depth = 1;
    while i < b.len() {
        match b[i] {
            b'\\' => {
                i += 1;
                if i >= b.len() {
                    break;
                }
                match b[i] {
                    b'n' => bytes.push(b'\n'),
                    b'r' => bytes.push(b'\r'),
                    b't' => bytes.push(b'\t'),
                    b'b' => bytes.push(8),
                    b'f' => bytes.push(12),
                    b'(' => bytes.push(b'('),
                    b')' => bytes.push(b')'),
                    b'\\' => bytes.push(b'\\'),
                    b'\n' => {} // line continuation
                    b'\r' => {
                        if b.get(i + 1) == Some(&b'\n') {
                            i += 1;
                        }
                    }
                    d @ b'0'..=b'7' => {
                        let mut val = (d - b'0') as u32;
                        let mut k = 1;
                        while k < 3 && i + 1 < b.len() && (b'0'..=b'7').contains(&b[i + 1]) {
                            i += 1;
                            val = val * 8 + (b[i] - b'0') as u32;
                            k += 1;
                        }
                        bytes.push(val as u8);
                    }
                    other => bytes.push(other),
                }
                i += 1;
            }
            b'(' => {
                depth += 1;
                bytes.push(b'(');
                i += 1;
            }
            b')' => {
                depth -= 1;
                if depth == 0 {
                    i += 1;
                    break;
                }
                bytes.push(b')');
                i += 1;
            }
            c => {
                bytes.push(c);
                i += 1;
            }
        }
    }
    (bytes.iter().map(|&c| c as char).collect(), i)
}

/// Flate で圧縮した PDF のストリームを zlib で展開する（miniz の Rust 版を使い、C は使わない）。
fn inflate(raw: &[u8]) -> Option<Vec<u8>> {
    let mut d = flate2::read::ZlibDecoder::new(raw);
    let mut out = Vec::new();
    d.read_to_end(&mut out).ok()?;
    Some(out)
}

// legacy binary

/// 2007年より前の OLE のバイナリ（`.doc`・`.xls`・`.ppt`）から、印字できる文字の並びを取り出す。
/// UTF-16LE（Word の文字の持ち方）と Latin-1 の両方で試し、読める文字が多いほうを使う。
fn legacy(path: &Path) -> Result<Vec<String>> {
    let data = std::fs::read(path).with_context(|| format!("read {}", path.display()))?;
    let utf16 = printable_runs_utf16le(&data);
    let latin = printable_runs_latin1(&data);
    let pick = if utf16.chars().filter(|c| !c.is_whitespace()).count()
        >= latin.chars().filter(|c| !c.is_whitespace()).count()
    {
        utf16
    } else {
        latin
    };
    Ok(tidy_lines(&pick))
}

/// 印字できる UTF-16LE の文字が4つ以上続く並びを、1行に1つずつ返す。
fn printable_runs_utf16le(data: &[u8]) -> String {
    let mut out = String::new();
    let mut run = String::new();
    let mut i = 0;
    while i + 1 < data.len() {
        let u = u16::from_le_bytes([data[i], data[i + 1]]);
        i += 2;
        match char::from_u32(u as u32) {
            Some(c) if is_readable(c) => run.push(c),
            _ => flush_run(&mut out, &mut run),
        }
    }
    flush_run(&mut out, &mut run);
    out
}

/// 印字できる Latin-1 のバイトが4つ以上続く並びを、1行に1つずつ返す。
fn printable_runs_latin1(data: &[u8]) -> String {
    let mut out = String::new();
    let mut run = String::new();
    for &b in data {
        let c = b as char;
        if is_readable(c) {
            run.push(c);
        } else {
            flush_run(&mut out, &mut run);
        }
    }
    flush_run(&mut out, &mut run);
    out
}

fn is_readable(c: char) -> bool {
    c == ' ' || c == '\t' || (!c.is_control() && !c.is_whitespace() && c as u32 >= 0x20)
}

fn flush_run(out: &mut String, run: &mut String) {
    let trimmed = run.trim();
    if trimmed.chars().count() >= 4 {
        out.push_str(trimmed);
        out.push('\n');
    }
    run.clear();
}

// byte helpers

fn find_sub(hay: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.is_empty() || hay.len() < needle.len() {
        return None;
    }
    hay.windows(needle.len()).position(|w| w == needle)
}

fn window_contains(hay: &[u8], needle: &[u8]) -> bool {
    find_sub(hay, needle).is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn map(local: &str, url: &str) -> SyncMap {
        SyncMap { local: PathBuf::from(local), url: url.to_string() }
    }

    #[test]
    fn a_synced_file_resolves_to_its_address_in_the_library() {
        let maps = vec![
            map("/Users/t/OneDrive - Corp", "https://corp.sharepoint.com/Shared%20Documents"),
            // ライブラリの中に別のライブラリを同期した場合を試す。ファイルが属するのは内側の組のため、最も長い一致を使う。
            map("/Users/t/OneDrive - Corp/Team", "https://corp.sharepoint.com/sites/Team/Docs"),
        ];
        assert_eq!(
            cloud_url(&PathBuf::from("/Users/t/OneDrive - Corp/plan.docx"), &maps).as_deref(),
            Some("https://corp.sharepoint.com/Shared%20Documents/plan.docx"),
        );
        assert_eq!(
            cloud_url(&PathBuf::from("/Users/t/OneDrive - Corp/Team/q3 report.xlsx"), &maps).as_deref(),
            Some("https://corp.sharepoint.com/sites/Team/Docs/q3%20report.xlsx"),
            "the inner library, and the space encoded",
        );
        // 組のフォルダの外のファイルには、アドレスを返さない。
        assert_eq!(cloud_url(&PathBuf::from("/tmp/plan.docx"), &maps), None);
    }

    #[test]
    fn the_uri_names_the_application_and_asks_to_edit() {
        let u = "https://corp.sharepoint.com/Shared%20Documents/plan.docx";
        assert_eq!(app_uri(Doc::Docx, u).as_deref(), Some("ms-word:ofe|u|https://corp.sharepoint.com/Shared%20Documents/plan.docx"));
        assert!(app_uri(Doc::Xlsx, u).unwrap().starts_with("ms-excel:ofe|u|"));
        assert!(app_uri(Doc::LegacyPpt, u).unwrap().starts_with("ms-powerpoint:ofe|u|"));
        // PDF を渡す Office のアプリは無い。
        assert_eq!(app_uri(Doc::Pdf, u), None);
    }

    #[test]
    fn a_url_shortcut_is_an_ini_file() {
        let s = url_shortcut("https://example.invalid/x.docx");
        assert!(s.starts_with("[InternetShortcut]"));
        assert!(s.contains("URL=https://example.invalid/x.docx"));
        assert!(s.ends_with("\r\n"), "CRLF, as Windows writes them");
    }

    use std::io::Write;

    /// 同じ名前のショートカットがある場合に、中身を変えず、番号を付けて新しく作ることを確かめる。
    #[test]
    fn a_shortcut_never_overwrites_a_file_that_is_there() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("plan.url"), "元からある中身").unwrap();
        std::fs::create_dir(d.path().join("plan-1.url")).unwrap();
        let at = create_url_shortcut(d.path(), "plan", "https://example.invalid/a").unwrap();
        assert_eq!(at, d.path().join("plan-2.url"));
        assert_eq!(std::fs::read_to_string(&at).unwrap(), url_shortcut("https://example.invalid/a"));
        assert_eq!(std::fs::read_to_string(d.path().join("plan.url")).unwrap(), "元からある中身");
        let missing = create_url_shortcut(&d.path().join("no-such-dir"), "plan", "x");
        assert!(missing.is_err(), "作成できない場合に、番号を増やし続けずにエラーを返す");
    }

    /// 同時に作っても、互いのショートカットを上書きしないことを確かめる。
    #[test]
    fn shortcuts_made_at_the_same_time_do_not_overwrite_each_other() {
        let d = tempfile::tempdir().unwrap();
        let start = std::sync::Barrier::new(8);
        let mut made: Vec<(String, PathBuf)> = std::thread::scope(|s| {
            let running: Vec<_> = (0..8)
                .map(|i| {
                    let (dir, start) = (d.path(), &start);
                    s.spawn(move || {
                        let url = format!("https://example.invalid/{i}");
                        start.wait();
                        let at = create_url_shortcut(dir, "plan", &url).unwrap();
                        (url, at)
                    })
                })
                .collect();
            running.into_iter().map(|t| t.join().unwrap()).collect()
        });
        for (url, at) in &made {
            assert_eq!(std::fs::read_to_string(at).unwrap(), url_shortcut(url));
        }
        made.sort_by(|a, b| a.1.cmp(&b.1));
        made.dedup_by(|a, b| a.1 == b.1);
        assert_eq!(made.len(), 8, "同じ名前を2回使っている");
    }

    /// 指定した（名前、中身）の項目を持つ、最小の zip を書く。
    fn make_zip(path: &Path, members: &[(&str, &str)]) {
        let f = std::fs::File::create(path).unwrap();
        let mut zw = zip::ZipWriter::new(f);
        let opts: zip::write::FileOptions<'_, ()> =
            zip::write::FileOptions::default().compression_method(zip::CompressionMethod::Deflated);
        for (name, body) in members {
            zw.start_file(*name, opts).unwrap();
            zw.write_all(body.as_bytes()).unwrap();
        }
        zw.finish().unwrap();
    }

    #[test]
    fn docx_paragraphs_and_entities() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("a.docx");
        let doc = r#"<w:document><w:body>
            <w:p><w:r><w:t xml:space="preserve">Hello </w:t></w:r><w:r><w:t>world &amp; more</w:t></w:r></w:p>
            <w:p><w:r><w:t>Second line</w:t></w:r></w:p>
        </w:body></w:document>"#;
        make_zip(&p, &[("word/document.xml", doc)]);
        let (kind, lines) = extract(&p).unwrap();
        assert_eq!(kind, Doc::Docx);
        assert_eq!(lines[0], "Hello world & more");
        assert_eq!(lines[1], "Second line");
    }

    #[test]
    fn xlsx_shared_strings_and_numbers() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("a.xlsx");
        let shared = r#"<sst><si><t>Name</t></si><si><t>Age</t></si><si><t>Ada</t></si></sst>"#;
        let workbook = r#"<workbook><sheets><sheet name="People" sheetId="1"/></sheets></workbook>"#;
        let sheet = r#"<worksheet><sheetData>
            <row r="1"><c r="A1" t="s"><v>0</v></c><c r="B1" t="s"><v>1</v></c></row>
            <row r="2"><c r="A2" t="s"><v>2</v></c><c r="B2"><v>36</v></c></row>
        </sheetData></worksheet>"#;
        make_zip(
            &p,
            &[
                ("xl/sharedStrings.xml", shared),
                ("xl/workbook.xml", workbook),
                ("xl/worksheets/sheet1.xml", sheet),
            ],
        );
        let (kind, lines) = extract(&p).unwrap();
        assert_eq!(kind, Doc::Xlsx);
        assert!(lines.iter().any(|l| l == "── People ──"), "sheet title shown");
        assert!(lines.iter().any(|l| l == "Name │ Age"), "header row: {:?}", lines);
        assert!(lines.iter().any(|l| l == "Ada │ 36"), "data row: {:?}", lines);
    }

    #[test]
    fn pptx_slides_in_order() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("a.pptx");
        let s1 = r#"<p:sld><p:txBody><a:p><a:r><a:t>First</a:t></a:r></a:p></p:txBody></p:sld>"#;
        let s2 = r#"<p:sld><p:txBody><a:p><a:r><a:t>Second</a:t></a:r></a:p></p:txBody></p:sld>"#;
        // ファイル名の順と違う順に足し、数の順に並べることを確かめる。
        make_zip(&p, &[("ppt/slides/slide2.xml", s2), ("ppt/slides/slide1.xml", s1)]);
        let (_, lines) = extract(&p).unwrap();
        let joined = lines.join("\n");
        let first = joined.find("First").unwrap();
        let second = joined.find("Second").unwrap();
        assert!(first < second, "slide 1 before slide 2: {:?}", lines);
        assert!(lines.iter().any(|l| l == "── Slide 1 ──"));
    }

    #[test]
    fn pdf_uncompressed_text() {
        // 圧縮しない内容のストリームを1つ持ち、文字を表示する PDF を手で作る。
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("a.pdf");
        let body = b"%PDF-1.4\n4 0 obj\n<< /Length 44 >>\nstream\nBT /F1 12 Tf (Hello PDF) Tj T* (line two) Tj ET\nendstream\nendobj\n";
        std::fs::write(&p, body).unwrap();
        let (kind, lines) = extract(&p).unwrap();
        assert_eq!(kind, Doc::Pdf);
        let joined = lines.join("\n");
        assert!(joined.contains("Hello PDF"), "got: {:?}", lines);
        assert!(joined.contains("line two"), "got: {:?}", lines);
    }

    #[test]
    fn classify_by_extension() {
        assert_eq!(classify(Path::new("a.docx")), Some(Doc::Docx));
        assert_eq!(classify(Path::new("a.XLSX")), Some(Doc::Xlsx));
        assert_eq!(classify(Path::new("a.doc")), Some(Doc::LegacyWord));
        assert!(Doc::LegacyWord.is_best_effort());
        assert!(!Doc::Docx.is_best_effort());
        assert_eq!(classify(Path::new("a.txt")), None);
    }

    #[test]
    fn column_indices() {
        assert_eq!(col_index("A1"), 0);
        assert_eq!(col_index("B10"), 1);
        assert_eq!(col_index("Z1"), 25);
        assert_eq!(col_index("AA1"), 26);
    }
}
