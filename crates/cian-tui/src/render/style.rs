//! 色と文字の形を決める（構文の色・コントラスト・選択の背景）。

use super::*;

/// 8種類の構文の色を、描画の始めに現在の背景に合わせて [`hl_style`] で計算した表である。
pub(super) struct HlTable([Style; 8]);

impl HlTable {
    pub(super) fn now() -> Self {
        use cian_core::highlight::Category as C;
        HlTable([C::Plain, C::Keyword, C::Type, C::Str, C::Comment, C::Number, C::Tag, C::Attr].map(hl_style))
    }
    pub(super) fn get(&self, c: cian_core::highlight::Category) -> Style {
        use cian_core::highlight::Category as C;
        self.0[match c { C::Plain => 0, C::Keyword => 1, C::Type => 2, C::Str => 3, C::Comment => 4, C::Number => 5, C::Tag => 6, C::Attr => 7 }]
    }
}

/// 構文の種類ごとの色を返す。VS Code の暗い配色に近い色を使う。
pub(super) fn hl_style(cat: cian_core::highlight::Category) -> Style {
    Style::default().fg(hl_style_for(cat))
}

/// 構文の種類の色を、描く先の背景で読める色にして返す。
pub(crate) fn hl_style_for(cat: cian_core::highlight::Category) -> Color {
    use cian_core::highlight::Category as C;
    // 普通の文字は構文の色を付けず、背景に合わせて読める色にする。
    // 暗い配色用の白に固定すると、明るい配色では背景に紛れて読めないためである。
    if cat == C::Plain {
        return readable_on(surface());
    }
    let c = match cat {
        C::Plain => unreachable!("handled above"),
        C::Keyword => Color::Rgb(197, 134, 192), // 薄紫
        C::Type => Color::Rgb(78, 201, 176),      // 青緑
        C::Str => Color::Rgb(206, 145, 120),      // 薄い橙
        C::Comment => Color::Rgb(106, 153, 85),   // 緑
        C::Number => Color::Rgb(181, 206, 168),   // 薄い緑
        C::Tag => Color::Rgb(86, 156, 214),       // 青
        C::Attr => Color::Rgb(156, 220, 254),     // 水色
    };
    fit_to_surface(c)
}

/// 色を、現在の背景で見分けられる明るさへ寄せる。構文の色は暗い背景に合わせて選んであるためである。
/// 差が足りない場合だけ、明るい背景では暗く、暗い背景では明るくする。配色ごとの表を持たずに済む。
pub(super) fn fit_to_surface(c: Color) -> Color {
    let (Color::Rgb(r, g, b), Color::Rgb(sr, sg, sb)) = (c, surface()) else { return c };
    let lum = |r: u8, g: u8, b: u8| (299 * r as i32 + 587 * g as i32 + 114 * b as i32) / 1000;
    let (cl, sl) = (lum(r, g, b), lum(sr, sg, sb));
    // 端末の文字の太さで読める明るさの差である。
    const WANT: i32 = 90;
    if (cl - sl).abs() >= WANT {
        return c;
    }
    // 明るい背景では黒へ、暗い背景では白へ寄せる。
    let toward_black = sl > 140;
    let need = WANT - (cl - sl).abs();
    let shift = |v: u8| -> u8 {
        if toward_black {
            ((v as i32) - need).clamp(0, 255) as u8
        } else {
            ((v as i32) + need).clamp(0, 255) as u8
        }
    };
    Color::Rgb(shift(r), shift(g), shift(b))
}

/// ダイアログの背景色と、背景の上で読める文字色を組にして返す。
/// 背景だけを指定すると端末の文字色が使われ、配色によっては読めなくなるためである。
pub(crate) fn popup_style() -> Style {
    Style::default().bg(theme().popup_bg).fg(readable_on(theme().popup_bg))
}

/// ダイアログの案内と見出しに使う、強調色で塗ったバーの色を返す。文字は強調色の上で読める太字にする。
pub(crate) fn accent_bar() -> Style {
    Style::default()
        .fg(readable_on(theme().accent))
        .bg(theme().accent)
        .add_modifier(Modifier::BOLD)
}

/// ダイアログの枠線と見出しの色を返す。強調色を、ダイアログの背景の上で読める明るさに直して使う。
pub(crate) fn accent_on_popup() -> Style {
    Style::default().fg(text_tone(theme().accent, theme().popup_bg)).add_modifier(Modifier::BOLD)
}

/// `bg` の上で読める文字色を返す。明るい背景では黒に近い色、暗い背景では白に近い色にする。
/// 明るさの境目ではなくコントラスト比で選ぶ。中間の明るさの背景で、読みにくい側を選ばないためである。
pub(crate) fn readable_on(bg: Color) -> Color {
    const DARK: Color = Color::Rgb(30, 32, 40);
    const LIGHT: Color = Color::Rgb(228, 228, 240);
    let bg = as_rgb(bg);
    if !matches!(bg, Color::Rgb(..)) {
        return Color::Rgb(225, 225, 240); // 色の値が分からない場合は、暗い背景とみなす。
    }
    let soft = if contrast_ratio(DARK, bg) >= contrast_ratio(LIGHT, bg) { DARK } else { LIGHT };
    if contrast_ratio(soft, bg) >= 4.5 {
        return soft;
    }
    // 中間の明るさの背景では、柔らかい2色のどちらも基準に届かない。届かない場合だけ純粋な黒か白を使う。
    // 常に使うと、柔らかい色で描いた画面のほかの文字から浮くためである。
    const BLACK: Color = Color::Rgb(0, 0, 0);
    const WHITE: Color = Color::Rgb(255, 255, 255);
    let hard = if contrast_ratio(BLACK, bg) >= contrast_ratio(WHITE, bg) { BLACK } else { WHITE };
    if contrast_ratio(hard, bg) > contrast_ratio(soft, bg) {
        hard
    } else {
        soft
    }
}

/// 名前で指定した ANSI の色を、端末が描く RGB に直す。コントラストを測れるようにするためである。
/// 直さないと背景が暗いとみなされ、既定の配色の明るいシアンの上に白い文字が載って読めなくなる。
pub(crate) fn as_rgb(c: Color) -> Color {
    let (r, g, b) = match c {
        Color::Rgb(..) => return c,
        Color::Black => (0, 0, 0),
        Color::Red => (205, 0, 0),
        Color::Green => (0, 205, 0),
        Color::Yellow => (205, 205, 0),
        Color::Blue => (0, 0, 238),
        Color::Magenta => (205, 0, 205),
        Color::Cyan => (0, 205, 205),
        Color::Gray => (229, 229, 229),
        Color::DarkGray => (127, 127, 127),
        Color::LightRed => (255, 0, 0),
        Color::LightGreen => (0, 255, 0),
        Color::LightYellow => (255, 255, 0),
        Color::LightBlue => (92, 92, 255),
        Color::LightMagenta => (255, 0, 255),
        Color::LightCyan => (0, 255, 255),
        Color::White => (255, 255, 255),
        // `Reset` は端末の色で、`Indexed` は端末の色の表で決まるため、RGB に直せない。
        _ => return c,
    };
    Color::Rgb(r, g, b)
}

/// WCAG の相対輝度を返す。sRGB の補正を戻してから、目の感度で重み付けする。
/// 0.299・0.587・0.114 の簡易式は背景の明暗の判定用で、2色を見分けられるかの判定には使えない。
pub(crate) fn rel_luminance(c: Color) -> f32 {
    let Color::Rgb(r, g, b) = as_rgb(c) else { return 0.0 };
    let lin = |v: u8| {
        let v = v as f32 / 255.0;
        if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
    };
    0.2126 * lin(r) + 0.7152 * lin(g) + 0.0722 * lin(b)
}

/// 2色のコントラスト比を WCAG の式で返す。1.0 は同じ色、21.0 は黒と白である。
/// 本文は 4.5 以上あれば読みやすい。
pub(crate) fn contrast_ratio(a: Color, b: Color) -> f32 {
    let (x, y) = (rel_luminance(a), rel_luminance(b));
    let (hi, lo) = if x > y { (x, y) } else { (y, x) };
    (hi + 0.05) / (lo + 0.05)
}

/// 選択の背景色を、暗い配色の場合だけ、ページの背景と見分けられるまで明るくする。
/// 同じコントラスト比でも、暗い背景では選択の行を見分けにくい。明るい配色の色は変えない。
pub(crate) fn selection_on(page: Color, sel: Color) -> Color {
    /// 選択の行を見分けられるコントラスト比の下限である。
    const WANT: f32 = 2.0;
    let (Color::Rgb(mut r, mut g, mut b), Color::Rgb(..)) = (sel, page) else { return sel };
    if rel_luminance(page) > 0.18 {
        return sel; // 明るい配色では選択の行を見分けられるため、配色の作者が選んだ色を使う。
    }
    for _ in 0..48 {
        if contrast_ratio(Color::Rgb(r, g, b), page) >= WANT {
            break;
        }
        // RGB を同じ量だけ明るくし、配色の色味を残す。
        r = (r as u16 + 6).min(255) as u8;
        g = (g as u16 + 6).min(255) as u8;
        b = (b as u16 + 6).min(255) as u8;
    }
    Color::Rgb(r, g, b)
}

/// `c` を、`bg` の上で文字として読めるまで明るくするか暗くする。モードの色や強調色を文字に使うためである。
/// 強調色は、同じ配色の背景に近すぎて文字が読めない場合がある。変える量は必要な分だけにし、色味を残す。
pub(crate) fn text_tone(c: Color, bg: Color) -> Color {
    const WANT: f32 = 4.5;
    let (Color::Rgb(mut r, mut g, mut b), Color::Rgb(..)) = (c, bg) else { return c };
    // 明るい背景では暗く、暗い背景では明るくする。
    let darken = rel_luminance(bg) > 0.18;
    for _ in 0..24 {
        if contrast_ratio(Color::Rgb(r, g, b), bg) >= WANT {
            break;
        }
        let step = |v: u8| -> u8 {
            if darken {
                (v as i16 - 10).clamp(0, 255) as u8
            } else {
                (v as i16 + 10).clamp(0, 255) as u8
            }
        };
        let (nr, ng, nb) = (step(r), step(g), step(b));
        if (nr, ng, nb) == (r, g, b) {
            break; // 上限か下限に達し、色がもう変わらない場合に終える。
        }
        (r, g, b) = (nr, ng, nb);
    }
    Color::Rgb(r, g, b)
}

/// ダイアログの行の背景色を返す。選択中の行は選択の色、ほかの行はダイアログの背景色とする。
/// 2色の差は大きいため、文字の読みやすさは実際に載る背景で測る必要がある。
pub(crate) fn row_bg(selected: bool) -> Color {
    if selected {
        theme().selected_bg
    } else {
        theme().popup_bg
    }
}

/// 配色の `dim` を、`bg` の上で文字として読める明るさに直して返す。
/// `dim` は枠線にも使う色で、明るい配色では背景に近い。枠線には直さない色を使う。
pub(crate) fn dim_text(bg: Color) -> Color {
    text_tone(theme().dim, bg)
}

/// 本文より控えめで、`bg` の上で読める文字色を返す。選んでいないタブや、キーの説明に使う。
/// 固定の灰色は明るい背景で読めないため、読める文字色に背景の色を混ぜて作る。
pub(crate) fn muted_on(bg: Color) -> Color {
    let (Color::Rgb(tr_, tg, tb), Color::Rgb(br, bg_, bb)) = (readable_on(bg), bg) else {
        return readable_on(bg);
    };
    // 文字色7に対して背景色3の割合で混ぜる。コントラスト比が足りない場合は文字色の割合を増やす。
    // 中間の明るさの背景では、3割を混ぜると読めなくなるためである。
    for parts in [7u16, 8, 9] {
        let mix = |t: u8, b: u8| ((t as u16 * parts + b as u16 * (10 - parts)) / 10) as u8;
        let c = Color::Rgb(mix(tr_, br), mix(tg, bg_), mix(tb, bb));
        if contrast_ratio(c, bg) >= 4.5 {
            return c;
        }
    }
    readable_on(bg)
}
