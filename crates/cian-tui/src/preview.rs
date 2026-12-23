//! カーソルの行の中身を、シェルのパネルの場所に表示する（`:preview`）。シェルにフォーカスを移すとシェルの表示に戻る。
//! 読み込みは描画と同じスレッドで行うため、量に上限を設け、パスごとに結果を保持して1ファイル1回にする。

use std::path::{Path, PathBuf};

use crate::{tr, App, FocusedPane};

/// フォルダと書庫の一覧に表示する行数の上限である。全部を見る場合は、フォルダや書庫を開けば足りる。
const LIST_CAP: usize = 500;

/// [`PreviewState::path`] について、プレビューに表示する中身である。
pub(crate) enum PreviewBody {
    /// 文字の行と、1文字ごとの色分けの種類を持つ。色分けをしない場合、`hl` は空である。
    Text { lines: Vec<String>, hl: Vec<Vec<cian_core::highlight::Category>> },
    /// フォルダか書庫の一覧を、表示する行の形で持つ。
    List { rows: Vec<String>, truncated: bool },
    /// 画像である。画素は描画の時に、端末の画像の方式か半角ブロックで描く。
    Image,
    /// 中身の代わりに表示する説明の文である。
    Note(String),
}

/// 重いファイルを読み始めるまでに、カーソルが止まっている時間である。
/// キーを押し続けてフォルダの中を移動する間は、重いファイルを1つも読まない長さにする。
const PREVIEW_SETTLE: std::time::Duration = std::time::Duration::from_millis(140);

/// カーソルが止まるのを待ってから読むファイルかを返す。種類ではなく、読む時間の長さで決める。
/// 1MB 以上のファイルと画像が該当する。画像は、縮小した絵を作る前に全体を展開するためである。
fn heavy(path: &Path) -> bool {
    const BIG: u64 = 1 << 20;
    let big = std::fs::metadata(path).map(|m| m.len() >= BIG).unwrap_or(false);
    big || cian_core::image::is_image(path)
}

pub(crate) struct PreviewState {
    pub path: PathBuf,
    pub body: PreviewBody,
    /// 半角ブロックで描く縮小した絵を、描いた枠の大きさと組で保持する。
    pub thumb: Option<(u16, u16, cian_core::image::Thumb)>,
    /// 展開した画像を保持する。枠の大きさが変わったときに、展開をやり直さず拡大・縮小だけで済ませるためである。
    pub decoded: Option<image::DynamicImage>,
}

impl App {
    /// `path` の画像の展開が終わっていれば返す。始まっていなければ、別のスレッドで始める。
    /// 展開の途中は `None` を返し、画面は待たずに「読み込み中」を描く。
    pub(crate) fn take_decoded(&mut self, path: &Path) -> Option<image::DynamicImage> {
        // カーソルが別のファイルへ移った場合、前のファイルの展開の結果は使わない。
        if self.preview_decode.as_ref().is_some_and(|(p, _)| p != path) {
            self.preview_decode = None;
        }
        if let Some((_, rx)) = self.preview_decode.as_ref() {
            match rx.try_recv() {
                Ok(img) => {
                    self.preview_decode = None;
                    return img;
                }
                // 展開は続いている。スレッドが動いている間は、送信側が閉じないためである。
                Err(std::sync::mpsc::TryRecvError::Empty) => return None,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    self.preview_decode = None;
                    return None;
                }
            }
        }
        // 展開した結果を既に持っている場合は、何もしない。
        if self.preview_gfx.as_ref().is_some_and(|(p, _)| p == path)
            || self.preview.as_ref().is_some_and(|s| s.path == *path && s.decoded.is_some())
        {
            return None;
        }
        let (tx, rx) = std::sync::mpsc::channel();
        let owned = path.to_path_buf();
        std::thread::Builder::new()
            .name("cian-decode".into())
            .spawn(move || {
                let _ = tx.send(image::open(&owned).ok());
            })
            .ok()?;
        self.preview_decode = Some((path.to_path_buf(), rx));
        None
    }

    /// 画像を消すときに画面全体の消去が要る方式かを返す。Kitty と Sixel が該当する。
    /// iTerm2 の画像と半角ブロックはセルの中身として描かれ、セルを描き直せば消える。
    pub(crate) fn needs_clear_after_image(&self) -> bool {
        use ratatui_image::picker::ProtocolType as P;
        self.gfx_picker
            .as_ref()
            .is_some_and(|p| matches!(p.protocol_type(), P::Kitty | P::Sixel))
    }

    /// `:preview` で、カーソルに追従するプレビューの ON と OFF を切り替える。
    pub(crate) fn toggle_preview(&mut self) {
        self.preview_on = !self.preview_on;
        if !self.preview_on {
            if self.preview_gfx.is_some() && self.needs_clear_after_image() {
                self.full_clear = true;
            }
            self.preview = None;
            self.preview_gfx = None;
        }
        self.message = Some(if self.preview_on {
            tr(
                self.lang,
                "preview on. the shell panel follows the cursor (Shift+J for the shell)",
                "プレビュー ON。シェルパネルがカーソルに追従します（シェルは Shift+J）",
            )
            .into()
        } else {
            tr(self.lang, "preview off", "プレビュー OFF").into()
        });
    }

    /// 保持しているプレビューが `path` のものでなければ読み込む。
    /// 描画のたびに呼ばれるため、読み込み済みの場合はパスの比較だけで戻る。
    pub(crate) fn ensure_preview(&mut self, path: &Path) {
        if self.preview.as_ref().map(|p| p.path == *path).unwrap_or(false) {
            self.preview_wanted = None;
            return;
        }
        // 重いファイルは、カーソルが止まってから読む。読み込みは描画の途中で行い、終わるまで画面が止まるためである。
        // 待たずに読むと、写真のフォルダで矢印キーを押し続けたときに、通り過ぎる写真を全部展開する。
        if heavy(path) {
            let now = std::time::Instant::now();
            match &self.preview_wanted {
                Some((p, since)) if p == path => {
                    if now.duration_since(*since) < PREVIEW_SETTLE {
                        return;
                    }
                }
                _ => {
                    self.preview_wanted = Some((path.to_path_buf(), now));
                    return;
                }
            }
        }
        self.preview_wanted = None;
        // 画像が画面に残る方式だけ、画面全体を消去する。残った画像が、次のファイルのプレビューを隠すためである。
        // ほかの方式でも消去すると、画像のフォルダを移動するたびに画面全体を描き直し、黒く点滅する。
        if self.needs_clear_after_image()
            && matches!(self.preview.as_ref().map(|p| &p.body), Some(PreviewBody::Image))
        {
            self.full_clear = true;
        }
        // 端末の画像の方式で描く準備も、別の画像のものであれば破棄する。
        if self.preview_gfx.as_ref().map(|(p, _)| p != path).unwrap_or(false) {
            self.preview_gfx = None;
        }
        let body = load_preview(path, self.lang);
        self.preview =
            Some(PreviewState { path: path.to_path_buf(), body, thumb: None, decoded: None });
    }
}

/// `path` の種類を判定して読み込む。判定の順は F3（`look_inside`）と同じである。
fn load_preview(path: &Path, lang: crate::Lang) -> PreviewBody {
    if path.is_dir() {
        return match std::fs::read_dir(path) {
            Ok(rd) => {
                let mut dirs: Vec<String> = Vec::new();
                let mut files: Vec<String> = Vec::new();
                for e in rd.flatten() {
                    let name = e.file_name().to_string_lossy().into_owned();
                    let is_dir = e.file_type().map(|t| t.is_dir()).unwrap_or(false);
                    if is_dir {
                        dirs.push(format!("{}/", name));
                    } else {
                        files.push(name);
                    }
                    if dirs.len() + files.len() > LIST_CAP {
                        break;
                    }
                }
                dirs.sort();
                files.sort();
                let truncated = dirs.len() + files.len() > LIST_CAP;
                dirs.extend(files);
                dirs.truncate(LIST_CAP);
                PreviewBody::List { rows: dirs, truncated }
            }
            Err(e) => PreviewBody::Note(e.to_string()),
        };
    }
    if cian_core::archive::is_archive(path) {
        return match cian_core::archive::list(path) {
            Ok(members) => {
                let truncated = members.len() > LIST_CAP;
                let rows = members
                    .into_iter()
                    .take(LIST_CAP)
                    .map(|m| {
                        if m.is_dir {
                            m.name
                        } else {
                            format!("{}  ({})", m.name, cian_core::human_size(m.size))
                        }
                    })
                    .collect();
                PreviewBody::List { rows, truncated }
            }
            Err(e) => PreviewBody::Note(e.to_string()),
        };
    }
    if cian_core::image::is_image(path) {
        return PreviewBody::Image;
    }
    if cian_core::office::classify(path).is_some() {
        return match cian_core::office::extract(path) {
            Ok((_, lines)) => PreviewBody::Text { lines, hl: Vec::new() },
            Err(e) => PreviewBody::Note(e.to_string()),
        };
    }
    match cian_core::viewer::view_file(path) {
        Ok(mut view) => {
            // 描ける文字に直してから色分けする。逆の順にすると、1文字ごとの色が描く文字とずれるためである。
            for l in &mut view.lines {
                *l = crate::util::plain(l);
            }
            let hl = if view.kind == cian_core::viewer::ViewKind::Text {
                cian_core::highlight::detect(path)
                    .map(|lang| cian_core::highlight::highlight(&view.lines, lang))
                    .unwrap_or_default()
            } else {
                Vec::new()
            };
            PreviewBody::Text { lines: view.lines, hl }
        }
        Err(_) => PreviewBody::Note(
            tr(lang, "no preview for this file", "このファイルはプレビューできません").into(),
        ),
    }
}

/// 設定に関わらず、プレビューが自動では開かない拡張子である。中を表示するには展開か全体の走査が要り、画面が止まる。
/// `F3` では開ける。`.zip`・`.tar`・`.7z` は、中の一覧を見る目的で開く書庫のため含めない。
pub(crate) const PREVIEW_SKIP_DEFAULT: &[&str] = &[
    // zip 形式のパッケージで、書庫として中を見る使い方をしないものである。
    "vsix", "jar", "war", "ear", "aar", "whl", "egg", "apk", "aab", "ipa", "nupkg", "crx", "xpi",
    "appx", "msix", "docm", "xlsm", // マクロ付きの Office 文書で、一覧ではなく文書として開く
    // 光学ディスクと仮想ディスクのイメージである。
    "iso", "dmg", "vmdk", "vdi", "vhd", "vhdx", "wim", "img", "qcow2",
    // インストーラーとパッケージである。
    "msi", "pkg", "deb", "rpm", "cab",
    // PDF は本文を取り出すのにファイル全体の走査が要り、結果もページの見た目と違う。`F3` では開ける。
    "pdf",
    // データベースと記録ファイルである。大きく、文字として読んでも意味が取れない。
    "mdf", "ldf", "ndf", "sqlite", "db3", "pdb", "ost", "pst",
];

/// プレビューを自動で開かない拡張子かを返す。
/// 設定の `preview_skip` は [`PREVIEW_SKIP_DEFAULT`] に追加する指定で、置き換えない。
pub(crate) fn skip_preview(app: &App, path: &std::path::Path) -> bool {
    let Some(ext) = path.extension().map(|e| e.to_string_lossy().to_lowercase()) else {
        return false;
    };
    if PREVIEW_SKIP_DEFAULT.contains(&ext.as_str()) {
        return true;
    }
    // 比べる直前に、空白・先頭の点・大文字と小文字の違いを無くす。`vsix`・`.vsix`・`VSIX` を同じ指定にするためである。
    app.config
        .options
        .preview_skip
        .iter()
        .any(|s| s.trim().trim_start_matches('.').eq_ignore_ascii_case(&ext))
}

/// プレビューに表示するパスとして、フォーカスのあるファイルペインのカーソルの行を返す。
/// 読まない場合（書庫の中・リモート・空のフォルダなど）は、表示する説明を `Err` で返す。
pub(crate) fn preview_target(app: &App) -> Result<PathBuf, String> {
    let pane = match app.focused {
        FocusedPane::Left => app.left.active_ref(),
        FocusedPane::Right => app.right.active_ref(),
        FocusedPane::Shell => return Err(String::new()), // 呼び出し側は、シェルにフォーカスがある間は呼ばない
    };
    if pane.archive_view().is_some() {
        return Err(tr(
            app.lang,
            "inside an archive. F3 views a member",
            "アーカイブの中です。ファイルは F3 で閲覧できます",
        )
        .into());
    }
    if pane.is_remote() {
        return Err(tr(
            app.lang,
            "remote pane. no preview (it would download every file)",
            "リモートペインではプレビューしません（毎回ダウンロードになるため）",
        )
        .into());
    }
    match pane.selected() {
        Some(e) if e.is_parent => Ok(e.path.clone()), // `..` の行では親フォルダを表示する
        // クラウド上にだけあるファイルは読まない。カーソルを置くだけでダウンロードが始まるためである。
        Some(e) if e.cloud && !cian_core::cloud::include() => Err(tr(
            app.lang,
            "☁ This file has not been downloaded yet.\n\n             Showing it here would fetch it over the network, and holding a\n             cursor down a folder would fetch every file in it.\n\n             F3 opens this one (and downloads it).\n             T → \"Read ☁ cloud-only files\" previews them from now on",
            "☁ このファイルはまだダウンロードされていません。\n\n             ここに表示すると、ネットワーク越しに取得します。\n             カーソルを動かし続けると、ディレクトリ内のファイルをすべて取得します。\n\n             F3 で、このファイルだけをダウンロードして開けます。\n             T →「クラウド上（☁）のファイルも読む」で以後プレビューします",
        )
        .into()),
        // 自動では開かない拡張子である。`.vsix` のような zip は展開に時間がかかり、画面が止まるためである。
        Some(e) if skip_preview(app, &e.path) => Err(tr(
            app.lang,
            "preview off for this kind (preview_skip). F3 opens it",
            "この拡張子はプレビュー対象外です（preview_skip）。F3 で開けます",
        )
        .into()),
        Some(e) => Ok(e.path.clone()),
        None => Err(tr(app.lang, "empty folder", "空のディレクトリ").into()),
    }
}
