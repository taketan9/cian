//! 色と文字の形を決める（構文の色・コントラスト・選択の背景）。

use super::*;

/// [`hl_style`] for all eight categories, computed against the
/// surface as it is now.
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

/// Colour for a syntax-highlight category (a VS Code-dark-ish palette).
pub(super) fn hl_style(cat: cian_core::highlight::Category) -> Style {
    Style::default().fg(hl_style_for(cat))
}

/// The colour one syntax category is drawn in, on the page it will land on.
pub(crate) fn hl_style_for(cat: cian_core::highlight::Category) -> Color {
    use cian_core::highlight::Category as C;
    // Plain text is whatever reads on this page — it is not a syntax colour,
    // it is the absence of one, and the near-white chosen for a dark theme
    // vanished on a light one the moment the cursor line was tinted under it.
    if cat == C::Plain {
        return readable_on(surface());
    }
    let c = match cat {
        C::Plain => unreachable!("handled above"),
        C::Keyword => Color::Rgb(197, 134, 192), // mauve
        C::Type => Color::Rgb(78, 201, 176),      // teal
        C::Str => Color::Rgb(206, 145, 120),      // salmon
        C::Comment => Color::Rgb(106, 153, 85),   // green
        C::Number => Color::Rgb(181, 206, 168),   // pale green
        C::Tag => Color::Rgb(86, 156, 214),       // blue
        C::Attr => Color::Rgb(156, 220, 254),     // light blue
    };
    fit_to_surface(c)
}

/// Pull a colour into range for the current surface.
///
/// The palette above was picked against a dark ground, where a pale green
/// number and a light-blue attribute read well. On a light theme they are two
/// shades from the page and disappear — the more so under the cursor line's
/// own tint. Rather than keep a second palette, each colour is moved along its
/// own hue until it has room to be seen: darkened on a light page, lightened
/// on a dark one, and left alone when it already stands clear.
pub(super) fn fit_to_surface(c: Color) -> Color {
    let (Color::Rgb(r, g, b), Color::Rgb(sr, sg, sb)) = (c, surface()) else { return c };
    let lum = |r: u8, g: u8, b: u8| (299 * r as i32 + 587 * g as i32 + 114 * b as i32) / 1000;
    let (cl, sl) = (lum(r, g, b), lum(sr, sg, sb));
    // Enough separation to read comfortably at terminal weights.
    const WANT: i32 = 90;
    if (cl - sl).abs() >= WANT {
        return c;
    }
    // Toward black on a light page, toward white on a dark one.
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

/// A text color that reads clearly on `bg`: near-black on a light background,
/// near-white on a dark one. Keeps popup text legible under any theme — a light
/// theme (e.g. Solarized Light) would otherwise show pale text on a pale ground.
///
/// Which of the two it is, is decided by measuring rather than by a
/// brightness threshold. A mid-tone chip — a theme accent under the READ
/// badge, say — sits near enough to the line that the threshold could call it
/// either way, and calling it wrong puts pale text on a pale blue. Whichever
/// of the two actually contrasts more, wins.
/// The surface a popup is drawn on: its background, and a foreground the
/// theme guarantees is legible against it.
///
/// Written out at every popup — eighteen of them — and a nineteenth that gave
/// only the background is how a dialog ends up with the terminal's own text
/// colour on the theme's paper.
pub(crate) fn popup_style() -> Style {
    Style::default().bg(theme().popup_bg).fg(readable_on(theme().popup_bg))
}

/// The accent bar a popup's footer and title sit on: the accent as paper, and
/// bold text the theme guarantees is legible on it.
pub(crate) fn accent_bar() -> Style {
    Style::default()
        .fg(readable_on(theme().accent))
        .bg(theme().accent)
        .add_modifier(Modifier::BOLD)
}

/// A popup's own border and heading: the accent, toned to stay legible where
/// it is drawn on the popup's paper rather than filling it.
pub(crate) fn accent_on_popup() -> Style {
    Style::default().fg(text_tone(theme().accent, theme().popup_bg)).add_modifier(Modifier::BOLD)
}

pub(crate) fn readable_on(bg: Color) -> Color {
    const DARK: Color = Color::Rgb(30, 32, 40);
    const LIGHT: Color = Color::Rgb(228, 228, 240);
    let bg = as_rgb(bg);
    if !matches!(bg, Color::Rgb(..)) {
        return Color::Rgb(225, 225, 240); // unknown → assume a dark ground
    }
    let soft = if contrast_ratio(DARK, bg) >= contrast_ratio(LIGHT, bg) { DARK } else { LIGHT };
    if contrast_ratio(soft, bg) >= 4.5 {
        return soft;
    }
    // A mid-tone ground — Catppuccin Latte's blue, Dracula's selection — is
    // far enough from both of the soft tones that neither clears the bar.
    // Only then is it worth the harsher pure black or white: the softer pair
    // is what the rest of the interface is drawn in, and the eye notices the
    // difference long before it notices the extra contrast.
    const BLACK: Color = Color::Rgb(0, 0, 0);
    const WHITE: Color = Color::Rgb(255, 255, 255);
    let hard = if contrast_ratio(BLACK, bg) >= contrast_ratio(WHITE, bg) { BLACK } else { WHITE };
    if contrast_ratio(hard, bg) > contrast_ratio(soft, bg) {
        hard
    } else {
        soft
    }
}

/// A named ANSI colour as the RGB a terminal actually paints, so it can be
/// measured like any other. cian's own default theme is built on `Cyan`, and
/// leaving it unmeasurable meant "unknown → assume a dark ground", which put
/// pale text on a bright cyan badge — the one place the default theme has to
/// be right.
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
        // Reset is the terminal's own colour and Indexed is its palette:
        // neither is knowable from here.
        _ => return c,
    };
    Color::Rgb(r, g, b)
}

/// A colour's relative luminance (WCAG): sRGB undone, then weighted for the
/// eye. Not the quick `0.299r + 0.587g + 0.114b` used elsewhere for "is this
/// page light or dark" — that one is fine for picking a direction, but it
/// cannot say whether two colours are far enough apart to read.
pub(crate) fn rel_luminance(c: Color) -> f32 {
    let Color::Rgb(r, g, b) = as_rgb(c) else { return 0.0 };
    let lin = |v: u8| {
        let v = v as f32 / 255.0;
        if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
    };
    0.2126 * lin(r) + 0.7152 * lin(g) + 0.0722 * lin(b)
}

/// How far apart two colours read, as WCAG's contrast ratio: 1.0 is the same
/// colour, 21.0 is black on white. Around 4.5 is comfortable for body text.
pub(crate) fn contrast_ratio(a: Color, b: Color) -> f32 {
    let (x, y) = (rel_luminance(a), rel_luminance(b));
    let (hi, lo) = if x > y { (x, y) } else { (y, x) };
    (hi + 0.05) / (lo + 0.05)
}

/// `c`, kept as itself but moved until it reads as text on `bg`.
///
/// For a colour that carries meaning — a mode's colour, a theme's accent —
/// used as text rather than as a chip. It keeps its hue and only gives up as
/// much lightness as it must: a theme accent chosen to look right *as* an
/// accent is often too close to that theme's own page to read a number in.
/// The selection band, lifted off a dark page until it can be seen.
///
/// Measured across the presets, every one of them — light and dark alike —
/// puts its selection between 1.1 and 1.4 times the contrast of its page. On a
/// light page that is enough: a slightly darker band under a row reads at a
/// glance. On a dark one it does not, and that is the report: "the light theme
/// shows me where I am and the dark one does not", with the *same* numbers
/// behind both.
///
/// So the rule is one-sided on purpose. A dark page has its selection pushed
/// away until it is unmistakable; a light page is left exactly as its author
/// drew it.
pub(crate) fn selection_on(page: Color, sel: Color) -> Color {
    /// Enough for a band to read as a band. Below this it is a shade.
    const WANT: f32 = 2.0;
    let (Color::Rgb(mut r, mut g, mut b), Color::Rgb(..)) = (sel, page) else { return sel };
    if rel_luminance(page) > 0.18 {
        return sel; // a light page: already legible, and its own author's choice
    }
    for _ in 0..48 {
        if contrast_ratio(Color::Rgb(r, g, b), page) >= WANT {
            break;
        }
        // Lifted, not tinted: the hue is the theme's and stays the theme's.
        r = (r as u16 + 6).min(255) as u8;
        g = (g as u16 + 6).min(255) as u8;
        b = (b as u16 + 6).min(255) as u8;
    }
    Color::Rgb(r, g, b)
}

pub(crate) fn text_tone(c: Color, bg: Color) -> Color {
    const WANT: f32 = 4.5;
    let (Color::Rgb(mut r, mut g, mut b), Color::Rgb(..)) = (c, bg) else { return c };
    // Away from the page: darker on a light one, lighter on a dark one.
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
            break; // saturated — this is as far as it goes
        }
        (r, g, b) = (nr, ng, nb);
    }
    Color::Rgb(r, g, b)
}

/// What a dialog row is drawn on: the dialog itself, or — for the row under
/// the cursor — the selection colour. Text on a row has to be measured
/// against whichever it actually lands on, and the two can be far apart: on
/// Solarized Light a grey that reads on the dialog is 3.6:1 on the selection.
pub(crate) fn row_bg(selected: bool) -> Color {
    if selected {
        theme().selected_bg
    } else {
        theme().popup_bg
    }
}

/// The theme's own dim colour, kept readable where it is used as *text*.
///
/// The presets choose `dim` for borders as much as for words, and a light
/// theme's border grey is nearly the page itself — which is right for a rule
/// and wrong for a column heading. Borders keep the colour as chosen; text
/// asks for this.
pub(crate) fn dim_text(bg: Color) -> Color {
    text_tone(theme().dim, bg)
}

/// Text one step quieter than body text, and still readable on `bg`.
///
/// For the things that are deliberately secondary — the tabs that are not
/// being read, a hint's description beside its key. A fixed grey cannot do
/// this job: the one picked against a dark page sat two shades from a light
/// one. Mixing the page's own readable colour back toward the page keeps the
/// *relationship* (quieter than the text beside it) on any theme.
pub(crate) fn muted_on(bg: Color) -> Color {
    let (Color::Rgb(tr_, tg, tb), Color::Rgb(br, bg_, bb)) = (readable_on(bg), bg) else {
        return readable_on(bg);
    };
    // Seven parts text to three parts page, backed off toward the text if
    // that lands too close to the page to read — on a mid-tone ground like
    // Dracula's selection there is not three parts of room to give away.
    for parts in [7u16, 8, 9] {
        let mix = |t: u8, b: u8| ((t as u16 * parts + b as u16 * (10 - parts)) / 10) as u8;
        let c = Color::Rgb(mix(tr_, br), mix(tg, bg_), mix(tb, bb));
        if contrast_ratio(c, bg) >= 4.5 {
            return c;
        }
    }
    readable_on(bg)
}
