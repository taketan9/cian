//! 名前の付いた配色を、両前端が共用するデータとして持つ。
//! 端末版は ratatui の色に、ウィンドウ版は CSS の変数に変換して使う。

/// 1つの配色を表す。どの項目も `0xrrggbb` の形で色を持つ。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Spec {
    pub bg: u32,
    pub fg: u32,
    pub dim: u32,
    pub border: u32,
    pub accent: u32,
    pub sel: u32,
    pub visual: u32,
    pub mark: u32,
    /// ダイアログとメニューを描く背景の色である。
    /// 明るい配色では明るく、暗い配色では暗くし、`bg` から少しだけずらす。
    pub popup: u32,
    pub status: u32,
    // ファイルの種類ごとに付ける色を持つ。
    pub blue: u32,
    pub yellow: u32,
    pub cyan: u32,
    pub magenta: u32,
    pub red: u32,
    pub green: u32,
    pub doc: u32,
}

impl Spec {
    /// 配色が明るいかを、名前ではなく背景 `bg` の輝度で判定する。
    /// 名前からは、明るい配色かどうかが分からない場合があるためである。
    pub fn is_light(&self) -> bool {
        let (r, g, b) = ((self.bg >> 16) & 0xff, (self.bg >> 8) & 0xff, self.bg & 0xff);
        // Rec. 601 の重みで輝度を求める。明暗のどちらかを判定するだけなので、Rec. 601 の精度で足りる。
        (299 * r + 587 * g + 114 * b) / 1000 > 128
    }
}

pub const SOLARIZED_LIGHT: Spec = Spec {
        bg: 0xfdf6e3, fg: 0x657b83, dim: 0x93a1a1, border: 0x93a1a1,
        accent: 0x268bd2, sel: 0xdcd5be, visual: 0xf7e4b0, mark: 0xcb4b16,
        popup: 0xf5efdc, status: 0xeee8d5,
        blue: 0x268bd2, yellow: 0xb58900, cyan: 0x2aa198, magenta: 0xd33682,
        red: 0xdc322f, green: 0x859900, doc: 0x586e75,
    };
pub const FINDER: Spec = Spec {
        bg: 0xffffff, fg: 0x1d1d1f, dim: 0x86868b, border: 0xd8d8dc,
        accent: 0x0a84ff, sel: 0x0a84ff, visual: 0xd6e9ff, mark: 0xff9500,
        popup: 0xf7f7f9, status: 0xececee,
        blue: 0x2f7de0, yellow: 0x9a6b00, cyan: 0x0a7f8c, magenta: 0xa63aa6,
        red: 0xc0392b, green: 0x2f8a3e, doc: 0x3a3a3c,
    };
pub const SOLARIZED_DARK: Spec = Spec {
        bg: 0x002b36, fg: 0x839496, dim: 0x586e75, border: 0x586e75,
        accent: 0x268bd2, sel: 0x073642, visual: 0x0a4a5a, mark: 0xcb4b16,
        popup: 0x073642, status: 0x073642,
        blue: 0x268bd2, yellow: 0xb58900, cyan: 0x2aa198, magenta: 0xd33682,
        red: 0xdc322f, green: 0x859900, doc: 0x93a1a1,
    };
pub const DRACULA: Spec = Spec {
        bg: 0x282a36, fg: 0xf8f8f2, dim: 0x6272a4, border: 0x6272a4,
        accent: 0xbd93f9, sel: 0x44475a, visual: 0x424458, mark: 0xffb86c,
        popup: 0x21222c, status: 0x191a21,
        blue: 0xbd93f9, yellow: 0xf1fa8c, cyan: 0x8be9fd, magenta: 0xff79c6,
        red: 0xff5555, green: 0x50fa7b, doc: 0xf8f8f2,
    };
pub const NORD: Spec = Spec {
        bg: 0x2e3440, fg: 0xd8dee9, dim: 0x4c566a, border: 0x4c566a,
        accent: 0x88c0d0, sel: 0x3b4252, visual: 0x434c5e, mark: 0xebcb8b,
        popup: 0x272c36, status: 0x3b4252,
        blue: 0x81a1c1, yellow: 0xebcb8b, cyan: 0x88c0d0, magenta: 0xb48ead,
        red: 0xbf616a, green: 0xa3be8c, doc: 0xe5e9f0,
    };
pub const GRUVBOX_DARK: Spec = Spec {
        bg: 0x282828, fg: 0xebdbb2, dim: 0x928374, border: 0x504945,
        accent: 0xfe8019, sel: 0x3c3836, visual: 0x504945, mark: 0xfabd2f,
        popup: 0x1d2021, status: 0x3c3836,
        blue: 0x83a598, yellow: 0xfabd2f, cyan: 0x8ec07c, magenta: 0xd3869b,
        red: 0xfb4934, green: 0xb8bb26, doc: 0xebdbb2,
    };
pub const GRUVBOX_LIGHT: Spec = Spec {
        bg: 0xfbf1c7, fg: 0x3c3836, dim: 0x7c6f64, border: 0xd5c4a1,
        accent: 0xaf3a03, sel: 0xebdbb2, visual: 0xd5c4a1, mark: 0xb57614,
        popup: 0xf2e5bc, status: 0xebdbb2,
        blue: 0x076678, yellow: 0xb57614, cyan: 0x427b58, magenta: 0x8f3f71,
        red: 0x9d0006, green: 0x79740e, doc: 0x3c3836,
    };
pub const TOKYO_NIGHT: Spec = Spec {
        bg: 0x1a1b26, fg: 0xc0caf5, dim: 0x565f89, border: 0x292e42,
        accent: 0x7aa2f7, sel: 0x292e42, visual: 0x33467c, mark: 0xe0af68,
        popup: 0x16161e, status: 0x16161e,
        blue: 0x7aa2f7, yellow: 0xe0af68, cyan: 0x7dcfff, magenta: 0xbb9af7,
        red: 0xf7768e, green: 0x9ece6a, doc: 0xc0caf5,
    };
pub const CATPPUCCIN_MOCHA: Spec = Spec {
        bg: 0x1e1e2e, fg: 0xcdd6f4, dim: 0x6c7086, border: 0x313244,
        accent: 0x89b4fa, sel: 0x313244, visual: 0x45475a, mark: 0xf9e2af,
        popup: 0x181825, status: 0x181825,
        blue: 0x89b4fa, yellow: 0xf9e2af, cyan: 0x94e2d5, magenta: 0xf5c2e7,
        red: 0xf38ba8, green: 0xa6e3a1, doc: 0xcdd6f4,
    };
pub const CATPPUCCIN_LATTE: Spec = Spec {
        bg: 0xeff1f5, fg: 0x4c4f69, dim: 0x6c6f85, border: 0xccd0da,
        accent: 0x1e66f5, sel: 0xccd0da, visual: 0xdce0e8, mark: 0xdf8e1d,
        popup: 0xe6e9ef, status: 0xccd0da,
        blue: 0x1e66f5, yellow: 0xdf8e1d, cyan: 0x179299, magenta: 0xea76cb,
        red: 0xd20f39, green: 0x40a02b, doc: 0x4c4f69,
    };
pub const MONOKAI: Spec = Spec {
        bg: 0x272822, fg: 0xf8f8f2, dim: 0x75715e, border: 0x3e3d32,
        accent: 0x66d9ef, sel: 0x3e3d32, visual: 0x49483e, mark: 0xfd971f,
        popup: 0x1e1f1c, status: 0x3e3d32,
        blue: 0x66d9ef, yellow: 0xe6db74, cyan: 0x66d9ef, magenta: 0xae81ff,
        red: 0xf92672, green: 0xa6e22e, doc: 0xf8f8f2,
    };
pub const ONE_DARK: Spec = Spec {
        bg: 0x282c34, fg: 0xabb2bf, dim: 0x5c6370, border: 0x3b4048,
        accent: 0x61afef, sel: 0x3b4048, visual: 0x3e4451, mark: 0xe5c07b,
        popup: 0x21252b, status: 0x21252b,
        blue: 0x61afef, yellow: 0xe5c07b, cyan: 0x56b6c2, magenta: 0xc678dd,
        red: 0xe06c75, green: 0x98c379, doc: 0xabb2bf,
    };
pub const GITHUB_LIGHT: Spec = Spec {
        bg: 0xffffff, fg: 0x24292e, dim: 0x6a737d, border: 0xd1d5da,
        accent: 0x0366d6, sel: 0xeef2f5, visual: 0xdbe9ff, mark: 0xe36209,
        popup: 0xf6f8fa, status: 0xeaeef2,
        blue: 0x0366d6, yellow: 0xb08800, cyan: 0x1b7c83, magenta: 0x6f42c1,
        red: 0xd73a49, green: 0x22863a, doc: 0x24292e,
    };
pub const MONOKAI_PRO: Spec = Spec {
        bg: 0x2d2a2e, fg: 0xfcfcfa, dim: 0x727072, border: 0x5b595c,
        accent: 0xffd866, sel: 0x423f42, visual: 0x5b595c, mark: 0xfc9867,
        popup: 0x221f22, status: 0x221f22,
        blue: 0x78dce8, yellow: 0xffd866, cyan: 0x78dce8, magenta: 0xab9df2,
        red: 0xff6188, green: 0xa9dc76, doc: 0xc1c0c0,
    };
pub const AYU_DARK: Spec = Spec {
        bg: 0x0d1017, fg: 0xbfbdb6, dim: 0x565b66, border: 0x1d2229,
        accent: 0xe6b450, sel: 0x1d2733, visual: 0x2d3640, mark: 0xff8f40,
        popup: 0x131721, status: 0x11151c,
        blue: 0x59c2ff, yellow: 0xe6b450, cyan: 0x95e6cb, magenta: 0xd2a6ff,
        red: 0xf26d78, green: 0xaad94c, doc: 0xacb6bf,
    };
pub const AYU_LIGHT: Spec = Spec {
        bg: 0xfcfcfc, fg: 0x5c6166, dim: 0x8a9199, border: 0xe7e8e9,
        accent: 0xf2ae49, sel: 0xeaeaeb, visual: 0xffe9b3, mark: 0xfa8d3e,
        popup: 0xf3f3f3, status: 0xf0f0f0,
        blue: 0x399ee6, yellow: 0xf2ae49, cyan: 0x4cbf99, magenta: 0xa37acc,
        red: 0xf07171, green: 0x86b300, doc: 0x787b80,
    };
pub const BLULOCO_LIGHT: Spec = Spec {
        bg: 0xf9f9f9, fg: 0x383a42, dim: 0xa0a1a7, border: 0xd4d4d4,
        accent: 0x275fe4, sel: 0xe5e5e6, visual: 0xd7e0f5, mark: 0xd52753,
        popup: 0xf0f0f0, status: 0xefefef,
        blue: 0x275fe4, yellow: 0xc18401, cyan: 0x0098dd, magenta: 0x823ff1,
        red: 0xd52753, green: 0x23974a, doc: 0x7a82da,
    };
pub const BEARDED: Spec = Spec {
        bg: 0x16161d, fg: 0xebebf0, dim: 0x6c6f93, border: 0x2a2a3c,
        accent: 0xa45fff, sel: 0x2c2c3f, visual: 0x3a2f55, mark: 0xff3e7b,
        popup: 0x1d1d28, status: 0x1d1d28,
        blue: 0x50b0f0, yellow: 0xffb86c, cyan: 0x21c7a8, magenta: 0xff3e7b,
        red: 0xff5f87, green: 0x7ddb8a, doc: 0xb9bacb,
    };

/// すべての既定の配色を、一覧に並べる順に持つ。
/// 端末版の `:theme` の一覧もウィンドウ版の一覧も、同じ順で表示する。
pub const PRESETS: &[(&str, Spec)] = &[
    ("solarized-light", SOLARIZED_LIGHT),
    ("solarized-dark", SOLARIZED_DARK),
    ("dracula", DRACULA),
    ("nord", NORD),
    ("gruvbox-dark", GRUVBOX_DARK),
    ("gruvbox-light", GRUVBOX_LIGHT),
    ("tokyo-night", TOKYO_NIGHT),
    ("catppuccin-mocha", CATPPUCCIN_MOCHA),
    ("catppuccin-latte", CATPPUCCIN_LATTE),
    ("monokai", MONOKAI),
    ("one-dark", ONE_DARK),
    ("github-light", GITHUB_LIGHT),
    ("monokai-pro", MONOKAI_PRO),
    ("ayu-dark", AYU_DARK),
    ("ayu-light", AYU_LIGHT),
    ("bluloco-light", BLULOCO_LIGHT),
    ("bearded", BEARDED),
    ("finder", FINDER),
];

/// 名前から配色を返す。名前が一覧に無い場合は `None` を返す。
pub fn by_name(name: &str) -> Option<Spec> {
    PRESETS.iter().find(|(n, _)| *n == name).map(|(_, s)| *s)
}

/// `0xrrggbb` の相対輝度を、WCAG の定義どおりに求める。
fn luminance(c: u32) -> f32 {
    let chan = |v: u32| {
        let v = v as f32 / 255.0;
        if v <= 0.03928 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
    };
    0.2126 * chan((c >> 16) & 0xff) + 0.7152 * chan((c >> 8) & 0xff) + 0.0722 * chan(c & 0xff)
}

/// 2つの色のコントラスト比を、1.0 から 21.0 の値で返す。
pub fn contrast(a: u32, b: u32) -> f32 {
    let (x, y) = (luminance(a), luminance(b));
    let (hi, lo) = if x > y { (x, y) } else { (y, x) };
    (hi + 0.05) / (lo + 0.05)
}

/// 背景 `bg` の上で読める文字の色を返す。端末版と同じ規則で、ウィンドウ版も従う。
/// 画面全体で使う柔らかい2色を優先し、どちらも 4.5:1 に届かない中間の色の背景でだけ黒か白を使う。
pub fn readable_on(bg: u32) -> u32 {
    const DARK: u32 = 0x1e2028;
    const LIGHT: u32 = 0xe4e4f0;
    let soft = if contrast(DARK, bg) >= contrast(LIGHT, bg) { DARK } else { LIGHT };
    if contrast(soft, bg) >= 4.5 {
        return soft;
    }
    let hard = if contrast(0x000000, bg) >= contrast(0xffffff, bg) { 0x000000 } else { 0xffffff };
    if contrast(hard, bg) > contrast(soft, bg) { hard } else { soft }
}

/// 色 `c` を `bg` の側へ `amount` の割合だけ寄せた色を返す。
/// 強調の背景や、淡い色のパネルの背景を作るために使う。
pub fn toward(c: u32, bg: u32, amount: f32) -> u32 {
    let mix = |sh: u32| {
        let (a, b) = (((c >> sh) & 0xff) as f32, ((bg >> sh) & 0xff) as f32);
        (a + (b - a) * amount).round().clamp(0.0, 255.0) as u32
    };
    (mix(16) << 16) | (mix(8) << 8) | mix(0)
}

/// ペインごとに設定できる背景の色の一覧である。選んだ色を、配色の `bg` の代わりに使う。
/// 先頭の `None` は、配色どおりの背景を表す。両前端が同じ一覧を表示する。
pub const PANE_BG_PRESETS: [(&str, Option<u32>); 14] = [
    ("default", None),
    ("navy", Some(0x0a288c)),
    ("ocean", Some(0x0f5fa0)),
    ("teal", Some(0x0a6e6e)),
    ("forest", Some(0x197819)),
    ("moss", Some(0x3c6428)),
    ("olive", Some(0x6e5a0a)),
    ("mocha", Some(0x5f3c23)),
    ("rust", Some(0x96320f)),
    ("crimson", Some(0xa0192d)),
    // 同じ作者のアプリ crmaine の名前を付けた色である。顔文字も名前の一部として表示する。
    ("crmaine (^_-)", Some(0x8c0f55)),
    ("plum", Some(0x551496)),
    ("steel", Some(0x283c5a)),
    ("slate", Some(0x465578)),
];

/// ペインの背景の色を名前で探す。先頭の単語で比べるため `"crmaine"` で `"crmaine (^_-)"` が見つかる。
/// 名前が一覧に無い場合と `"default"` の場合は `None` を返す。
pub fn pane_bg(name: &str) -> Option<u32> {
    let key = name.trim().to_lowercase();
    PANE_BG_PRESETS.iter().find_map(|(n, c)| {
        let first = n.split_whitespace().next().unwrap_or(n).to_lowercase();
        (first == key).then_some(*c).flatten()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// どの名前からも、一覧の同じ行の配色が返ることを確かめる。名前が重複すると、後の配色を選べなくなる。
    #[test]
    fn every_name_resolves() {
        for (name, spec) in PRESETS {
            assert_eq!(by_name(name), Some(*spec), "{name}");
        }
    }

    #[test]
    fn every_preset_can_be_written_on() {
        // ファイルの名前などを accent・sel・status の色の背景に表示するため、どの配色でも読めることを確かめる。
        for (name, s) in PRESETS {
            for (what, ground) in [("accent", s.accent), ("sel", s.sel), ("status", s.status)] {
                let ink = readable_on(ground);
                assert!(
                    contrast(ink, ground) >= 4.5,
                    "{name}: {what} #{ground:06x} takes no readable text ({:.1}:1)",
                    contrast(ink, ground)
                );
            }
        }
    }

    #[test]
    fn light_and_dark_are_told_apart_by_the_number() {
        // 名前に light が付く配色は明るいと、暗い配色は暗いと判定することを確かめる。
        // 判定を誤ると、ウィンドウ版が暗い背景に暗い文字を表示するためである。
        assert!(by_name("solarized-light").unwrap().is_light());
        assert!(by_name("github-light").unwrap().is_light());
        assert!(!by_name("dracula").unwrap().is_light());
        assert!(!by_name("tokyo-night").unwrap().is_light());
    }
}
