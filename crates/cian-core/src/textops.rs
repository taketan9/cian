//! バッファ全体の文字を整形する（行の並べ替え・重複の削除・全角と半角の変換・字下げの統一）。各関数は行を受け取り、行を返す。
//! 半角にする変換は英数字だけ、全角にする変換はカナだけを対象にする。日本語の文書では、英数字とカナで直したい向きが逆のためである。

/// `lines` を並べ替える。`descending` なら逆順にする。書かれた文字のまま比べる。
/// 数を数として比べる自然順は別の機能で、既定にすると利用者の予想と違うためである。
pub fn sort(lines: &[String], descending: bool) -> Vec<String> {
    let mut out = lines.to_vec();
    out.sort();
    if descending {
        out.reverse();
    }
    out
}

/// 重複した行を削り、各行の最初の1つを残す。`uniq(1)` と違い、並べ替えた入力を求めない。
/// 文書の重複は散らばっており、先に並べ替えると、利用者が変えたくない順を変えるためである。
pub fn uniq(lines: &[String]) -> Vec<String> {
    let mut seen = std::collections::HashSet::new();
    lines.iter().filter(|l| seen.insert((*l).clone())).cloned().collect()
}

/// 全角の英数字を半角にし、半角のカタカナを全角にする。
/// 英数字とカナの両方を、実際によく使う形にそろえる。
pub fn to_halfwidth(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let chars: Vec<char> = s.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        // 半角のカナの後に濁点か半濁点が続く場合は、1文字にまとめる。
        if let Some(base) = halfwidth_kana_base(c) {
            let next = chars.get(i + 1).copied();
            if let Some(comb) = next.and_then(|n| combine_kana(base, n)) {
                out.push(comb);
                i += 2;
                continue;
            }
            out.push(base);
            i += 1;
            continue;
        }
        out.push(match c {
            // 全角の英数字の範囲は、ASCII のちょうど 0xFEE0 上にある。
            '\u{FF01}'..='\u{FF5E}' => char::from_u32(c as u32 - 0xFEE0).unwrap_or(c),
            '\u{3000}' => ' ', // ideographic space
            other => other,
        });
        i += 1;
    }
    out
}

/// 半角の英数字を全角にする。[`to_halfwidth`] の英数字の部分の逆である。
/// 書式や固定幅の報告で、全角の数字が要る場合に使う。
pub fn to_fullwidth(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            '!'..='~' => char::from_u32(c as u32 + 0xFEE0).unwrap_or(c),
            ' ' => '\u{3000}',
            other => other,
        })
        .collect()
}

/// 半角のカナに当たる全角のカナを返す。濁点と半濁点は見ない。
fn halfwidth_kana_base(c: char) -> Option<char> {
    const TABLE: &[(char, char)] = &[
        ('｡', '。'), ('｢', '「'), ('｣', '」'), ('､', '、'), ('･', '・'),
        ('ｦ', 'ヲ'), ('ｧ', 'ァ'), ('ｨ', 'ィ'), ('ｩ', 'ゥ'), ('ｪ', 'ェ'), ('ｫ', 'ォ'),
        ('ｬ', 'ャ'), ('ｭ', 'ュ'), ('ｮ', 'ョ'), ('ｯ', 'ッ'), ('ｰ', 'ー'),
        ('ｱ', 'ア'), ('ｲ', 'イ'), ('ｳ', 'ウ'), ('ｴ', 'エ'), ('ｵ', 'オ'),
        ('ｶ', 'カ'), ('ｷ', 'キ'), ('ｸ', 'ク'), ('ｹ', 'ケ'), ('ｺ', 'コ'),
        ('ｻ', 'サ'), ('ｼ', 'シ'), ('ｽ', 'ス'), ('ｾ', 'セ'), ('ｿ', 'ソ'),
        ('ﾀ', 'タ'), ('ﾁ', 'チ'), ('ﾂ', 'ツ'), ('ﾃ', 'テ'), ('ﾄ', 'ト'),
        ('ﾅ', 'ナ'), ('ﾆ', 'ニ'), ('ﾇ', 'ヌ'), ('ﾈ', 'ネ'), ('ﾉ', 'ノ'),
        ('ﾊ', 'ハ'), ('ﾋ', 'ヒ'), ('ﾌ', 'フ'), ('ﾍ', 'ヘ'), ('ﾎ', 'ホ'),
        ('ﾏ', 'マ'), ('ﾐ', 'ミ'), ('ﾑ', 'ム'), ('ﾒ', 'メ'), ('ﾓ', 'モ'),
        ('ﾔ', 'ヤ'), ('ﾕ', 'ユ'), ('ﾖ', 'ヨ'),
        ('ﾗ', 'ラ'), ('ﾘ', 'リ'), ('ﾙ', 'ル'), ('ﾚ', 'レ'), ('ﾛ', 'ロ'),
        ('ﾜ', 'ワ'), ('ﾝ', 'ン'),
    ];
    TABLE.iter().find(|(h, _)| *h == c).map(|(_, f)| *f)
}

/// 濁点（ﾞ）か半濁点（ﾟ）を、直前のカナにまとめる。
fn combine_kana(base: char, mark: char) -> Option<char> {
    let voiced = "カキクケコサシスセソタチツテトハヒフヘホ";
    let semi = "ハヒフヘホ";
    match mark {
        'ﾞ' | '\u{3099}' | '\u{309B}' => voiced
            .chars()
            .position(|c| c == base)
            .and_then(|_| char::from_u32(base as u32 + 1))
            .or(if base == 'ウ' { Some('ヴ') } else { None }),
        'ﾟ' | '\u{309A}' | '\u{309C}' => {
            semi.chars().position(|c| c == base).and_then(|_| char::from_u32(base as u32 + 2))
        }
        _ => None,
    }
}

/// 行頭のタブを、1つにつき `width` 個の空白にする。行頭の空白だけを変える。
/// 行の中のタブはデータの列の区切りの場合が多く、展開するとファイルの意味が変わるためである。
pub fn expand_tabs(lines: &[String], width: usize) -> Vec<String> {
    lines
        .iter()
        .map(|l| {
            let indent: String = l.chars().take_while(|c| *c == '\t' || *c == ' ').collect();
            let rest = &l[indent.len()..];
            let expanded: String = indent
                .chars()
                .map(|c| if c == '\t' { " ".repeat(width) } else { " ".to_string() })
                .collect();
            format!("{expanded}{rest}")
        })
        .collect()
}

/// 行頭だけでなく行の中のすべてのタブを、次のタブ位置まで展開する。[`expand_tabs`] とは分けて、利用者が指定した場合だけ使う。
/// タブ区切りのファイルでは行の中のタブが列の区切りで、字下げの整形のついでに変えると表が崩れるためである。
pub fn expand_all_tabs(lines: &[String], width: usize) -> Vec<String> {
    let width = width.max(1);
    lines
        .iter()
        .map(|l| {
            let mut out = String::with_capacity(l.len());
            let mut at = 0usize;
            for c in l.chars() {
                if c == '\t' {
                    let n = width - (at % width);
                    out.push_str(&" ".repeat(n));
                    at += n;
                } else {
                    out.push(c);
                    at += unicode_width::UnicodeWidthChar::width(c).unwrap_or(0);
                }
            }
            out
        })
        .collect()
}

/// 行頭の `width` 個の空白の並びをタブにする。[`expand_tabs`] の逆で、同じ理由で行頭だけを変える。
pub fn unexpand_tabs(lines: &[String], width: usize) -> Vec<String> {
    if width == 0 {
        return lines.to_vec();
    }
    lines
        .iter()
        .map(|l| {
            let spaces = l.chars().take_while(|c| *c == ' ').count();
            let rest: String = l.chars().skip(spaces).collect();
            format!("{}{}{}", "\t".repeat(spaces / width), " ".repeat(spaces % width), rest)
        })
        .collect()
}

/// 言語を知らずに、字下げを一定の幅にそろえる。今の字下げに出てくる深さを1段ずつに数え、各段を `width` 個の空白で書き直す。
/// 3と5や2で字下げした文書も、解析せずに直せる。空行は空行のまま残す。
pub fn reindent(lines: &[String], width: usize) -> Vec<String> {
    // 実際に使われている字下げの幅を、小さい順に並べる。
    let mut steps: Vec<usize> = lines
        .iter()
        .filter(|l| !l.trim().is_empty())
        .map(|l| indent_width(l))
        .collect();
    steps.sort_unstable();
    steps.dedup();
    lines
        .iter()
        .map(|l| {
            if l.trim().is_empty() {
                return String::new();
            }
            let depth = steps.iter().position(|w| *w == indent_width(l)).unwrap_or(0);
            format!("{}{}", " ".repeat(depth * width), l.trim_start())
        })
        .collect()
}

/// 行頭の空白の表示上の幅を返す。タブは8桁として数える。
/// 混ざった字下げのファイルは、端末やプリンタが長く使ってきた8桁で並べてあるためである。
fn indent_width(line: &str) -> usize {
    let mut w = 0;
    for c in line.chars() {
        match c {
            ' ' => w += 1,
            '\t' => w = (w / 8 + 1) * 8,
            _ => break,
        }
    }
    w
}

#[cfg(test)]
mod tests {
    use super::*;

    /// ウィンドウ版の `cellWidth` が、エンジン（`unicode-width`）と同じ桁を返すかを確かめる。
    /// `gui/renderer/themes.js` の表を復号して比べる。`unicode-width` の版を上げたら、`W_ZERO` の上に書いた作り方で表を作り直す。
    #[test]
    fn cell_width_matches_unicode_width() {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../gui/renderer/themes.js");
        // ファイルが無い場合は失敗させる。飛ばすと、ファイルを移したときに比べる相手を失ったまま通るためである。
        let src = std::fs::read_to_string(&path)
            .unwrap_or_else(|e| panic!("{} が読めない: {e}", path.display()));

        /// `const NAME = unpackWidths(  '…' + '…' );` の中の文字列をつなぐ。
        fn table(src: &str, name: &str) -> Vec<(u32, u32)> {
            let head = format!("const {name} = unpackWidths(");
            let at = src.find(&head).unwrap_or_else(|| panic!("{name} が無い"));
            let rest = &src[at + head.len()..];
            let end = rest.find(");").expect("閉じ括弧が無い");
            let mut packed = String::new();
            let mut chars = rest[..end].chars();
            while let Some(c) = chars.next() {
                if c != '\'' {
                    continue;
                }
                for c in chars.by_ref() {
                    if c == '\'' {
                        break;
                    }
                    packed.push(c);
                }
            }
            let mut out = Vec::new();
            let mut at: i64 = -1;
            for part in packed.split_whitespace() {
                let (d, n) = part.split_once('.').expect("始まり.長さ の形");
                let a = at + i64::from_str_radix(d, 16).unwrap() + 1;
                let b = a + i64::from_str_radix(n, 16).unwrap();
                out.push((a as u32, b as u32));
                at = b;
            }
            assert!(!out.is_empty(), "{name} が空");
            out
        }

        let zero = table(&src, "W_ZERO");
        let wide = table(&src, "W_WIDE");
        // 表の範囲の数が、下限より少なくないことを確かめる。
        // 表を途中までしか読めなかった場合を、幅の食い違いと区別するためである。
        assert!(zero.len() >= 390, "幅0の表の範囲が少なすぎる: {} 件", zero.len());
        assert!(wide.len() >= 120, "幅2の表の範囲が少なすぎる: {} 件", wide.len());

        let has = |t: &[(u32, u32)], c: u32| t.binary_search_by(|&(a, b)| {
            if c < a { std::cmp::Ordering::Greater }
            else if c > b { std::cmp::Ordering::Less }
            else { std::cmp::Ordering::Equal }
        }).is_ok();

        let mut bad = Vec::new();
        for c in 0u32..=0x10FFFF {
            let Some(ch) = char::from_u32(c) else { continue };
            let want = unicode_width::UnicodeWidthChar::width(ch).unwrap_or(0);
            // `gui/renderer/themes.js` の `cellWidth` と同じ順で決める。
            let got = if (0x20..0x7f).contains(&c) {
                1
            } else if c == 0x17d8 {
                3
            } else if has(&zero, c) {
                0
            } else if has(&wide, c) {
                2
            } else {
                1
            };
            if got != want {
                bad.push((c, got, want));
            }
        }
        assert!(
            bad.is_empty(),
            "ウィンドウ版の cellWidth がエンジンと食い違う符号点が {} 個: {:x?}",
            bad.len(),
            &bad[..bad.len().min(8)],
        );
    }

    fn blk(top: usize, bottom: usize, left: usize, right: usize) -> Block {
        Block { top, bottom, left, right }
    }

    /// 矩形を、矩形にかかる各行から削ることを確かめる。矩形まで届かない短い行は変えない。
    #[test]
    fn block_delete_cuts_a_column_and_spares_short_lines() {
        let src = v(&["abcdef", "abcdef", "ab", "abcdef"]);
        assert_eq!(
            block_delete(&src, blk(0, 3, 2, 4)),
            v(&["abef", "abef", "ab", "abef"]),
        );
        assert_eq!(block_text(&src, blk(0, 2, 2, 4)), v(&["cd", "cd", ""]));
    }

    /// 列への挿入で、短い行を空白で埋めることを確かめる。挿入した列を、後でそろえるためである。
    #[test]
    fn block_insert_pads_short_lines_so_the_column_aligns() {
        let src = v(&["abcdef", "ab", ""]);
        assert_eq!(block_insert(&src, blk(0, 2, 3, 4), "# "), v(&["abc# def", "ab # ", "   # "]));
        // 右端への追加も、同じく空白で埋めて動く。
        assert_eq!(block_append(&v(&["ab", "abcd"]), blk(0, 1, 0, 3), "|"), v(&["ab |", "abc|d"]));
    }

    /// 置換が、削除と挿入を1回で行うことを確かめる。列の値を、2回の操作なしで書き換えるためである。
    #[test]
    fn block_replace_swaps_the_rectangle() {
        let src = v(&["id=001 x", "id=002 y", "id=0"]);
        assert_eq!(
            block_replace(&src, blk(0, 2, 3, 6), "999"),
            v(&["id=999 x", "id=999 y", "id=999"]),
        );
    }

    /// 矩形を、2つのカーソル位置からどちらの順でも作れることと、起点の文字を含むことを確かめる。
    #[test]
    fn a_block_spans_both_cursors_inclusively() {
        let ascii = v(&["abcdefgh", "abcdefgh", "abcdefgh", "abcdefgh"]);
        assert_eq!(Block::between(&ascii, (3, 5), (1, 2)), blk(1, 3, 2, 6));
        assert_eq!(Block::between(&ascii, (1, 2), (3, 5)), blk(1, 3, 2, 6));
        assert_eq!(
            block_text(&v(&["abcdef"]), Block::between(&v(&["abcdef"]), (0, 1), (0, 3))),
            v(&["bcd"]),
        );
    }

    /// 行の選択では、左端は0桁で、右端は各行の終わりになることを確かめる。行の終わりをそろえない。
    #[test]
    fn a_line_selection_takes_text_at_either_end() {
        let src = v(&["one", "", "three", "four"]);
        assert_eq!(line_affix(&src, 0, 2, "# ", false), v(&["# one", "# ", "# three", "four"]));
        assert_eq!(line_affix(&src, 0, 2, ",", true), v(&["one,", ",", "three,", "four"]));
        // 終わりを超えた行の範囲でも、パニックしない。
        assert_eq!(line_affix(&src, 2, 99, "x", true), v(&["one", "", "threex", "fourx"]));
    }

    /// 矩形は画面上で矩形であり、幅の混ざった文字でも各行から同じ桁を取ることを確かめる。
    #[test]
    fn a_block_is_rectangular_on_screen_not_in_characters() {
        // "あい" is four columns wide; "abcd" is four columns of one each.
        let src = v(&["あいうえ", "abcdefgh", "あbcう"]);
        // 2〜6桁は、1行目の2つ目の全角の文字と、他の行で同じ桁にある文字である。
        let b = Block { top: 0, bottom: 2, left: 2, right: 6 };
        assert_eq!(block_text(&src, b), v(&["いう", "cdef", "bcう"]));
        assert_eq!(block_delete(&src, b), v(&["あえ", "abgh", "あ"]));

        // 全角の文字のある行から下の ASCII の行へドラッグしても、矩形は列の全体を覆う。
        let b2 = Block::between(&src, (0, 1), (1, 4));
        assert_eq!((b2.left, b2.right), (2, 5), "columns, not character indices");

        // 端が切る文字は、全体を取らずに外す。矩形が、画面に描いた矩形より右に届かないためである。
        let heads = v(&["## 事前準備", "- ふたつめ"]);
        let four = Block { top: 0, bottom: 1, left: 0, right: 4 };
        assert_eq!(block_text(&heads, four), v(&["## ", "- ふ"]), "事 is only half inside");
        // 両方の端が1つの文字を切る場合は、切られた文字の行から何も取らない。
        let one = v(&["あい"]);
        let cut = Block { top: 0, bottom: 0, left: 1, right: 3 };
        assert_eq!(block_text(&one, cut), v(&[""]), "neither is wholly inside");

        // 列まで埋める処理は桁で埋める。挿入した印が、各行で同じ位置の下にそろうためである。
        let ragged = v(&["あい", "ab", ""]);
        let at6 = Block { top: 0, bottom: 2, left: 6, right: 6 };
        assert_eq!(block_insert(&ragged, at6, "|"), v(&["あい  |", "ab    |", "      |"]));
    }

    fn v(s: &[&str]) -> Vec<String> {
        s.iter().map(|x| x.to_string()).collect()
    }

    #[test]
    fn sort_and_uniq_do_the_obvious_thing() {
        assert_eq!(sort(&v(&["c", "a", "b"]), false), v(&["a", "b", "c"]));
        assert_eq!(sort(&v(&["c", "a", "b"]), true), v(&["c", "b", "a"]));
        // 重複は隣り合わなくてもよく、各行の最初の1つが元の位置に残る。
        // 文書の重複は散らばっており、先に並べ替えると、利用者が変えたくない順を変えるためである。
        assert_eq!(uniq(&v(&["b", "a", "b", "c", "a"])), v(&["b", "a", "c"]));
    }

    /// 「半角にする」は英数字を、「全角にする」はカナを対象にすることを確かめる。
    #[test]
    fn width_conversion_goes_the_way_people_mean() {
        assert_eq!(to_halfwidth("ＡＢＣ１２３（ｘ）"), "ABC123(x)");
        assert_eq!(to_halfwidth("全角\u{3000}空白"), "全角 空白");
        assert_eq!(to_fullwidth("ABC123"), "ＡＢＣ１２３");
        // カナは半角から全角にする。半角で別の文字の濁点と半濁点も、全角の1文字にまとめる。
        assert_eq!(to_halfwidth("ｱｲｳ"), "アイウ");
        assert_eq!(to_halfwidth("ｶﾞｷﾞﾊﾟﾋﾟ"), "ガギパピ");
        assert_eq!(to_halfwidth("ｳﾞ"), "ヴ");
        // 既に正しい形の文字は変えない。
        assert_eq!(to_halfwidth("すでに正しい text"), "すでに正しい text");
    }

    /// すべてのタブの展開は、行頭だけの展開が残す区切りのタブも展開し、各タブを決まった長さではなく次のタブ位置まで伸ばす。
    #[test]
    fn expand_all_converts_the_separators_too() {
        let src = v(&["col1\tcol2\tcol3", "あ\tい\tう"]);
        assert_eq!(
            expand_all_tabs(&src, 8),
            v(&["col1    col2    col3", "あ      い      う"]),
            "each field starts on a stop, whatever came before it",
        );
        // 行頭だけの展開は、区切りのタブを変えない。2つの関数を分けて持つのは、区切りのタブを守るためである。
        assert_eq!(expand_tabs(&src, 8), src);
    }

    #[test]
    fn tab_conversion_touches_only_the_indent() {
        // 行の中のタブはデータの列の区切りで、展開するとファイルの意味が変わる。
        assert_eq!(expand_tabs(&v(&["\ta\tb"]), 4), v(&["    a\tb"]));
        assert_eq!(unexpand_tabs(&v(&["    a b"]), 4), v(&["\ta b"]));
        // 1段に足りない空白は、丸めずに空白のまま残す。
        assert_eq!(unexpand_tabs(&v(&["      x"]), 4), v(&["\t  x"]));
    }

    /// 字下げの統一は今の字下げから深さを読むため、3人が別々に字下げしたファイルも1つの段の幅にそろうことを確かめる。
    #[test]
    fn reindent_rebuilds_a_consistent_ladder() {
        let src = v(&["top", "   three", "        eight", "   three again", "", "top again"]);
        assert_eq!(
            reindent(&src, 2),
            v(&["top", "  three", "    eight", "  three again", "", "top again"]),
        );
        // タブは8桁として数える。混ざった字下げのファイルは、8桁で並べてあるためである。
        assert_eq!(reindent(&v(&["a", "\tb"]), 4), v(&["a", "    b"]));
    }
}

/// 表示上の桁で数える矩形の選択である。行は `top..=bottom`、列は `left..right`（終わりを含まない）である。
/// 全角の文字は2桁を使い、端が切る文字は含めない。矩形が、画面に描いた矩形より右に届かないためである。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Block {
    pub top: usize,
    pub bottom: usize,
    /// 矩形の中の最初の表示上の桁である。
    pub left: usize,
    /// 矩形の中の最後の表示上の桁の、次の桁である。
    pub right: usize,
}

/// 文字を描く幅を返す。タブは `at` から次のタブ位置までの幅で、幅0の記号は0である。
/// 描画・マウス・矩形の選択が同じ幅で数えるよう、公開する。数え方が違うと、全角の文字の後のタブの位置がずれるためである。
pub fn char_cols(c: char, at: usize) -> usize {
    if c == '\t' {
        let w = crate::viewer::tab_width();
        return w - (at % w);
    }
    unicode_width::UnicodeWidthChar::width(c).unwrap_or(0)
}

/// `at` 番目の文字が始まる画面の桁と、行全体の幅を返す。どちらも描いた桁で数える。
/// タブは1文字で最大8桁、日本語は1文字で2桁のためである。
pub fn col_span(line: &str, at: usize) -> (usize, usize) {
    let mut col = 0usize;
    let mut start = None;
    for (i, ch) in line.chars().enumerate() {
        if i == at {
            start = Some(col);
        }
        col += char_cols(ch, col);
    }
    (start.unwrap_or(col), col)
}

/// `line` の各文字の始まりの桁と幅、そして行全体の幅を返す。
/// タブの幅は始まりの位置で決まるため、左から1回で走査する。
fn columns(line: &str) -> (Vec<(usize, usize)>, usize) {
    let mut out = Vec::new();
    let mut at = 0usize;
    for c in line.chars() {
        let w = char_cols(c, at);
        out.push((at, w));
        at += w;
    }
    (out, at)
}

impl Block {
    /// 2つのカーソル位置の間の矩形を返す。位置は `(行, 文字)` で受け取り、桁に変える。
    /// 文字の幅は文字列を見ないと分からないため、桁への変換は `between` で行う。
    pub fn between(lines: &[String], a: (usize, usize), b: (usize, usize)) -> Block {
        // `past` は文字の次の桁を求める。カーソルのある文字を、矩形の外ではなく中に含めるためである。
        let col_of = |(l, c): (usize, usize), past: bool| -> usize {
            let Some(text) = lines.get(l) else { return 0 };
            let (cols, total) = columns(text);
            match cols.get(c) {
                Some((start, w)) => start + if past { *w } else { 0 },
                None => total + usize::from(past),
            }
        };
        Block {
            top: a.0.min(b.0),
            bottom: a.0.max(b.0),
            left: col_of(a, false).min(col_of(b, false)),
            right: col_of(a, true).max(col_of(b, true)),
        }
    }

    /// `line` の中で矩形が始まり終わる位置を、文字の位置で返す。矩形の列の中に全体が入る文字だけを含める。
    pub fn char_range(&self, line: &str) -> (usize, usize) {
        let (cols, _) = columns(line);
        // 左端以降で始まる最初の文字と、右端を超える最初の文字を探す。
        let from = cols.iter().position(|(s, _)| *s >= self.left).unwrap_or(cols.len());
        let to = cols.iter().position(|(s, w)| s + w > self.right).unwrap_or(cols.len());
        (from, to.max(from))
    }
}

/// `chars` を、表示上の幅が `col` 桁になるまで空白で伸ばす。
fn pad_to(chars: &mut Vec<char>, col: usize) {
    let mut at = chars.iter().fold(0usize, |a, c| a + char_cols(*c, a));
    while at < col {
        chars.push(' ');
        at += 1;
    }
}

/// 各行から矩形を削る。短い行は今の文字を残す。
pub fn block_delete(lines: &[String], b: Block) -> Vec<String> {
    edit_block(lines, b, |chars, from, to| {
        if from >= chars.len() {
            return; // 矩形まで届かない短い行のため、変えない
        }
        chars.drain(from..to.min(chars.len()));
    })
}

/// 各行の矩形の左端に `text` を挿入する。挿入した列がそろうよう、短い行は空白で埋める。
pub fn block_insert(lines: &[String], b: Block, text: &str) -> Vec<String> {
    edit_block_at(lines, b, b.left, |chars, from, _| {
        for (i, c) in text.chars().enumerate() {
            chars.insert(from + i, c);
        }
    })
}

/// 各行の矩形の右端に `text` を追加する。届かない行は空白で埋める。末尾に列を足す、vim の `A` に当たる操作である。
pub fn block_append(lines: &[String], b: Block, text: &str) -> Vec<String> {
    edit_block_at(lines, b, b.right, |chars, _, to| {
        for (i, c) in text.chars().enumerate() {
            chars.insert(to + i, c);
        }
    })
}

/// 各行の矩形の中身を `text` に置き換える。削除と挿入を1回で行い、列の値を書き換える。
pub fn block_replace(lines: &[String], b: Block, text: &str) -> Vec<String> {
    edit_block_at(lines, b, b.left, |chars, from, to| {
        if from < chars.len() {
            chars.drain(from..to.min(chars.len()));
        }
        for (i, c) in text.chars().enumerate() {
            chars.insert(from + i, c);
        }
    })
}

/// `top..=bottom` の各行の先頭か、各行の終わりに `text` を置く。[`block_insert`] と [`block_append`] の、行の選択版である。
/// 矩形と違い、行の終わりをそろえずに各行の終わりに足す。「各行の末尾にカンマを付ける」ための操作である。
pub fn line_affix(lines: &[String], top: usize, bottom: usize, text: &str, at_end: bool) -> Vec<String> {
    let mut out = lines.to_vec();
    for i in top..=bottom.min(out.len().saturating_sub(1)) {
        if at_end {
            out[i].push_str(text);
        } else {
            out[i].insert_str(0, text);
        }
    }
    out
}

/// 矩形の中身を、1行に1つの文字列でクリップボード用に返す。
pub fn block_text(lines: &[String], b: Block) -> Vec<String> {
    (b.top..=b.bottom)
        .filter_map(|i| lines.get(i))
        .map(|l| {
            let (from, to) = b.char_range(l);
            let chars: Vec<char> = l.chars().collect();
            if from >= chars.len() {
                String::new()
            } else {
                chars[from..to.min(chars.len())].iter().collect()
            }
        })
        .collect()
}

/// 矩形がかかる各行に `f` を文字の並びとして適用し、行を作り直す。
fn edit_block(lines: &[String], b: Block, f: impl Fn(&mut Vec<char>, usize, usize)) -> Vec<String> {
    let mut out = lines.to_vec();
    for i in b.top..=b.bottom.min(out.len().saturating_sub(1)) {
        let (from, to) = b.char_range(&out[i]);
        let mut chars: Vec<char> = out[i].chars().collect();
        f(&mut chars, from, to);
        out[i] = chars.into_iter().collect();
    }
    out
}

/// [`edit_block`] と同じ処理を、先に各行を `col` 桁まで空白で埋めてから行う。
/// 列の位置に文字を置く編集では、短い行を埋めないと列がそろわないためである。
fn edit_block_at(
    lines: &[String],
    b: Block,
    col: usize,
    f: impl Fn(&mut Vec<char>, usize, usize),
) -> Vec<String> {
    let mut out = lines.to_vec();
    for i in b.top..=b.bottom.min(out.len().saturating_sub(1)) {
        let mut chars: Vec<char> = out[i].chars().collect();
        pad_to(&mut chars, col);
        let padded: String = chars.iter().collect();
        let (from, to) = b.char_range(&padded);
        f(&mut chars, from, to);
        out[i] = chars.into_iter().collect();
    }
    out
}
