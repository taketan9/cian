//! F3 のプレビューのために、画像を読み込んで端末の文字の格子に縮める。
//! 画像は半角の上半分ブロック（`▀`）で1文字に2画素を描くため、24ビット色だけで多くの端末に表示できる。

use std::path::Path;

use anyhow::{Context, Result};

/// One 24-bit colour.
pub type Rgb = (u8, u8, u8);

/// 端末の文字の格子に縮めた画像である。1文字が `▀` で描く上下2つの画素を持つ。
/// 上の画素は前景色、下の画素は背景色で描く。
#[derive(Debug, Clone)]
pub struct Thumb {
    pub cols: u16,
    pub rows: u16,
    /// Row-major, `rows * cols` cells of `(top, bottom)` pixels.
    pub cells: Vec<(Rgb, Rgb)>,
    /// 元の画像の画素数である。見出しに表示する。
    pub src_w: u32,
    pub src_h: u32,
}

/// cian が画像としてプレビューする拡張子かを返す。
pub fn is_image(path: &Path) -> bool {
    matches!(
        path.extension().and_then(|e| e.to_str()).map(|e| e.to_lowercase()).as_deref(),
        Some("png" | "jpg" | "jpeg" | "gif" | "bmp" | "webp")
    )
}

/// `path` を読み込み、縦横比を保って `max_cols` × `max_rows` 文字の枠に収める。
/// 1文字は画素2つ分の高さのため、画素の枠は `max_cols` × `2*max_rows` である。
pub fn thumbnail(path: &Path, max_cols: u16, max_rows: u16) -> Result<Thumb> {
    let img = image::open(path).with_context(|| format!("decode {}", path.display()))?;
    thumbnail_of(&img, max_cols, max_rows)
}

/// 読み込み済みの画像から [`thumbnail`] と同じ結果を作る。処理時間の大半は画像の読み込みである。
/// 呼び出し側が1度読み込めば、大きさを変えるたびに読み込み直さずに済む。
pub fn thumbnail_of(img: &image::DynamicImage, max_cols: u16, max_rows: u16) -> Result<Thumb> {
    let rgb = img.to_rgb8();
    let (sw, sh) = rgb.dimensions();
    if sw == 0 || sh == 0 {
        anyhow::bail!("画像が空です");
    }

    let box_w = (max_cols.max(1)) as f64;
    let box_h = (max_rows.max(1) as f64) * 2.0;
    // 枠の中に収める。小さい画像は、見えるように拡大する。
    let scale = (box_w / sw as f64).min(box_h / sh as f64);
    let tw = ((sw as f64 * scale).round() as u32).max(1);
    // 画素の高さを偶数にする。2画素ずつ1文字に詰めるためである。
    let mut th = ((sh as f64 * scale).round() as u32).max(2);
    if th % 2 == 1 {
        th += 1;
    }

    let resized = image::imageops::resize(&rgb, tw, th, image::imageops::FilterType::Triangle);
    let cols = tw as u16;
    let rows = (th / 2) as u16;
    let mut cells = Vec::with_capacity(cols as usize * rows as usize);
    for ry in 0..rows as u32 {
        for cx in 0..cols as u32 {
            let top = resized.get_pixel(cx, ry * 2);
            let bot = resized.get_pixel(cx, ry * 2 + 1);
            cells.push(((top[0], top[1], top[2]), (bot[0], bot[1], bot[2])));
        }
    }
    Ok(Thumb { cols, rows, cells, src_w: sw, src_h: sh })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognises_image_extensions() {
        assert!(is_image(Path::new("a.PNG")));
        assert!(is_image(Path::new("a.jpg")));
        assert!(is_image(Path::new("a.webp")));
        assert!(!is_image(Path::new("a.txt")));
        assert!(!is_image(Path::new("a")));
    }

    #[test]
    fn fits_within_the_box_preserving_aspect() {
        // 40×20 の赤い PNG を、8×8 文字（高さ16画素）の枠でプレビューする。
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("red.png");
        let mut img = image::RgbImage::new(40, 20);
        for px in img.pixels_mut() {
            *px = image::Rgb([200, 20, 20]);
        }
        img.save(&p).unwrap();

        let t = thumbnail(&p, 8, 8).unwrap();
        assert_eq!((t.src_w, t.src_h), (40, 20));
        // Landscape 2:1 → width-limited: scale 0.2 → 8×4 px → 8 cols, 2 rows.
        assert_eq!(t.cols, 8);
        assert_eq!(t.rows, 2);
        assert_eq!(t.cells.len(), 16);
        // 単色の画像は、同じ色の単色で返る。
        assert_eq!(t.cells[0], ((200, 20, 20), (200, 20, 20)));
    }

    #[test]
    fn a_non_image_is_an_error() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("notimg.png");
        std::fs::write(&p, b"not really a png").unwrap();
        assert!(thumbnail(&p, 8, 8).is_err());
    }
}
