//! vi の文法（`{回数}{操作}{回数}{移動}` と `{操作}{i|a}{対象}`）のうち、本文だけで決まる部分を計算する。
//! 位置は字数の `(行, 桁)` で表す。表示範囲が要る `H`・`M`・`L`・`z` は、ビューアの側に置く。

/// 操作（`d`・`c`・`y`）が移動を待っているときに、移動が覆う範囲の種類である。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Sweep {
    /// 移動先の手前までを覆う（`w`・`0`・`b` など）。
    Exclusive,
    /// 移動先の字も含めて覆う（`e`・`f`・`$`・`%`）。
    Inclusive,
    /// 桁に関係なく、行全体を覆う（`j`・`k`・`G`・`}`）。
    Linewise,
}

/// 移動先と、操作が覆う範囲の種類である。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Motion {
    pub to: (usize, usize),
    pub sweep: Sweep,
}

/// 操作の対象になる本文の範囲である。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Span {
    /// `start` から `end` までの範囲である。`end` の字も含み、どちらも `(行, 桁)` で表す。
    Chars { start: (usize, usize), end: (usize, usize) },
    /// 行全体の範囲である。`last` の行も含む。
    Lines { first: usize, last: usize },
}

fn chars_of(lines: &[String], l: usize) -> Vec<char> {
    lines.get(l).map(|s| s.chars().collect()).unwrap_or_default()
}

fn len_of(lines: &[String], l: usize) -> usize {
    lines.get(l).map(|s| s.chars().count()).unwrap_or(0)
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// `at` から `key` の移動を `count` 回行った先を返す。`arg` は `f`・`t` などに渡す1字である。
/// 移動でないキーには `None` を返す。呼び出し元が、待っている操作を取り消せるようにするためである。
pub(crate) fn motion(
    lines: &[String],
    at: (usize, usize),
    key: char,
    arg: Option<char>,
    count: usize,
) -> Option<Motion> {
    let last_line = lines.len().saturating_sub(1);
    let (mut l, mut c) = at;
    let n = count.max(1);
    let m = |to, sweep| Some(Motion { to, sweep });
    match key {
        'h' => m((l, c.saturating_sub(n)), Sweep::Exclusive),
        'l' => m((l, (c + n).min(len_of(lines, l))), Sweep::Exclusive),
        'j' => m(((l + n).min(last_line), c), Sweep::Linewise),
        'k' => m((l.saturating_sub(n), c), Sweep::Linewise),
        '0' => m((l, 0), Sweep::Exclusive),
        '^' => {
            let cs = chars_of(lines, l);
            let first = cs.iter().position(|ch| !ch.is_whitespace()).unwrap_or(0);
            m((l, first), Sweep::Exclusive)
        }
        // `$` は移動先を含める。`d$` で行末の字も削除するためである。
        '$' => m((l, len_of(lines, l).saturating_sub(1)), Sweep::Inclusive),
        'G' => m((last_line, 0), Sweep::Linewise),
        // 大文字は、空白だけで語を区切る形である。小文字は記号でも語を区切る。
        'w' | 'W' => {
            let big = key == 'W';
            for _ in 0..n {
                let (nl, nc) =
                    crate::util::viewer_word_forward_big(lines, l, c, last_line, big);
                l = nl;
                c = nc;
            }
            m((l, c), Sweep::Exclusive)
        }
        'b' | 'B' => {
            let big = key == 'B';
            for _ in 0..n {
                let (nl, nc) = crate::util::viewer_word_back_big(lines, l, c, big);
                l = nl;
                c = nc;
            }
            m((l, c), Sweep::Exclusive)
        }
        // `e` と `E` は語の末尾へ移る。すでに末尾にある場合は、次の語の末尾へ移る。
        'e' | 'E' => {
            let big = key == 'E';
            for _ in 0..n {
                let (nl, nc) = crate::util::viewer_word_end_big(lines, l, c, big);
                l = nl;
                c = nc;
            }
            m((l, c), Sweep::Inclusive)
        }
        '{' | '}' => {
            let forward = key == '}';
            for _ in 0..n {
                l = paragraph(lines, l, forward);
            }
            m((l, 0), Sweep::Linewise)
        }
        'f' | 'F' | 't' | 'T' => {
            let want = arg?;
            let cs = chars_of(lines, l);
            let forward = key == 'f' || key == 't';
            let till = key == 't' || key == 'T';
            let mut pos = c;
            for _ in 0..n {
                pos = if forward {
                    let from = if till { pos + 2 } else { pos + 1 };
                    (from..cs.len()).find(|i| cs[*i] == want)?
                } else {
                    let upto = if till { pos.checked_sub(1)? } else { pos };
                    (0..upto).rev().find(|i| cs[*i] == want)?
                };
            }
            if till {
                pos = if forward { pos - 1 } else { pos + 1 };
            }
            // 前への移動は移動先を含め（`dfx` は `x` も削除する）、後ろへの移動は含めない。
            m((l, pos), if forward { Sweep::Inclusive } else { Sweep::Exclusive })
        }
        '%' => {
            let (nl, nc) = match_bracket(lines, l, c)?;
            m((nl, nc), Sweep::Inclusive)
        }
        _ => None,
    }
}

/// 段落の移動先の行を返す。次か前の空行を返し、空行が無い場合はファイルの端の行を返す。
pub(crate) fn paragraph(lines: &[String], from: usize, forward: bool) -> usize {
    let blank = |i: usize| lines.get(i).map(|l| l.trim().is_empty()).unwrap_or(true);
    let last = lines.len().saturating_sub(1);
    let mut i = from;
    if forward {
        i = (i + 1).min(last);
        while i < last && blank(i) {
            i += 1;
        }
        while i < last && !blank(i) {
            i += 1;
        }
    } else {
        i = i.saturating_sub(1);
        while i > 0 && blank(i) {
            i -= 1;
        }
        while i > 0 && !blank(i) {
            i -= 1;
        }
    }
    i
}

/// `%` の移動先を返す。カーソル位置から右にある最初の括弧と、対になる括弧の位置である。
fn match_bracket(lines: &[String], line: usize, col: usize) -> Option<(usize, usize)> {
    const PAIRS: [(char, char); 3] = [('(', ')'), ('[', ']'), ('{', '}')];
    let cs = chars_of(lines, line);
    let mut start = col;
    while start < cs.len()
        && !PAIRS.iter().any(|(o, c)| *o == cs[start] || *c == cs[start])
    {
        start += 1;
    }
    let br = *cs.get(start)?;
    if let Some((_, close)) = PAIRS.iter().find(|(o, _)| *o == br) {
        let (mut depth, mut l, mut c) = (0i32, line, start);
        loop {
            let cs = chars_of(lines, l);
            while c < cs.len() {
                if cs[c] == br {
                    depth += 1;
                } else if cs[c] == *close {
                    depth -= 1;
                    if depth == 0 {
                        return Some((l, c));
                    }
                }
                c += 1;
            }
            l += 1;
            c = 0;
            if l >= lines.len() {
                return None;
            }
        }
    }
    let (open, _) = PAIRS.iter().find(|(_, c)| *c == br)?;
    let (mut depth, mut l, mut c) = (0i32, line, start as isize);
    loop {
        let cs = chars_of(lines, l);
        while c >= 0 {
            let ch = cs[c as usize];
            if ch == br {
                depth += 1;
            } else if ch == *open {
                depth -= 1;
                if depth == 0 {
                    return Some((l, c as usize));
                }
            }
            c -= 1;
        }
        l = l.checked_sub(1)?;
        c = chars_of(lines, l).len() as isize - 1;
    }
}

/// `iw`・`a"`・`i(` などが `at` から覆う範囲を返す。
/// `around` は `a` の形で、囲みの記号や語の後ろの空白も含める。
pub(crate) fn text_object(
    lines: &[String],
    at: (usize, usize),
    around: bool,
    obj: char,
) -> Option<Span> {
    let (l, c) = at;
    let cs = chars_of(lines, l);
    match obj {
        // 語の範囲か、カーソルがある空白の連なりを返す。
        'w' | 'W' => word_object(&cs, l, c, around, obj == 'W'),
        // 同じ行の引用符の内側を返す。引用符は入れ子にならないため、先頭から2つずつ組にして探す。
        '"' | '\'' | '`' => {
            let q = obj;
            let mut opens: Vec<usize> = Vec::new();
            for (i, ch) in cs.iter().enumerate() {
                if *ch == q && (i == 0 || cs[i - 1] != '\\') {
                    opens.push(i);
                }
            }
            let pair = opens.chunks(2).find(|p| p.len() == 2 && c <= p[1])?;
            let (a, b) = (pair[0], pair[1]);
            if around {
                Some(Span::Chars { start: (l, a), end: (l, b) })
            } else if b > a + 1 {
                Some(Span::Chars { start: (l, a + 1), end: (l, b - 1) })
            } else {
                None
            }
        }
        // 括弧の範囲を、入れ子を数えて行をまたいで返す。
        '(' | ')' | 'b' | '[' | ']' | '{' | '}' | 'B' | '<' | '>' => bracket_object(lines, at, around, obj),
        _ => None,
    }
}

/// `iw` と `aw` の範囲を返す。`big` は `W` の形で、空白だけで語を区切る。
fn word_object(cs: &[char], l: usize, c: usize, around: bool, big: bool) -> Option<Span> {
    if cs.is_empty() {
        return None;
    }
    let c = c.min(cs.len() - 1);
    let same = |a: char, b: char| {
        if big {
            a.is_whitespace() == b.is_whitespace()
        } else {
            is_word(a) == is_word(b) && a.is_whitespace() == b.is_whitespace()
        }
    };
    let here = cs[c];
    let mut s = c;
    while s > 0 && same(cs[s - 1], here) {
        s -= 1;
    }
    let mut e = c;
    while e + 1 < cs.len() && same(cs[e + 1], here) {
        e += 1;
    }
    if around {
        // `aw` は語の後ろの空白を含め、後ろに空白が無ければ前の空白を含める。vi と同じ規則である。
        let mut e2 = e;
        while e2 + 1 < cs.len() && cs[e2 + 1].is_whitespace() {
            e2 += 1;
        }
        if e2 == e {
            while s > 0 && cs[s - 1].is_whitespace() {
                s -= 1;
            }
        } else {
            e = e2;
        }
    }
    Some(Span::Chars { start: (l, s), end: (l, e) })
}

/// 括弧で囲んだ範囲を、入れ子を数えて行をまたいで返す。`around` の形は括弧も含める。
fn bracket_object(lines: &[String], at: (usize, usize), around: bool, obj: char) -> Option<Span> {
    let (open, close) = match obj {
        '(' | ')' | 'b' => ('(', ')'),
        '[' | ']' => ('[', ']'),
        '<' | '>' => ('<', '>'),
        _ => ('{', '}'),
    };
    let (sl, sc) = enclosing(lines, at, open, close, false)?;
    let (el, ec) = enclosing(lines, at, open, close, true)?;
    if around {
        return Some(Span::Chars { start: (sl, sc), end: (el, ec) });
    }
    // 内側は括弧の1字内側から始め、括弧の間に何も無ければ範囲を返さない。
    let start = if sc + 1 < len_of(lines, sl) {
        (sl, sc + 1)
    } else {
        (sl + 1, 0)
    };
    let end = if ec > 0 {
        (el, ec - 1)
    } else {
        (el.checked_sub(1)?, len_of(lines, el.saturating_sub(1)).saturating_sub(1))
    };
    // 括弧が行の端に単独である場合は、vi と同じく行単位の範囲にする。`di{` で空の行を残さないためである。
    if start.0 > sl && end.0 < el && start.0 <= end.0 {
        return Some(Span::Lines { first: start.0, last: end.0 });
    }
    (start.0 < end.0 || (start.0 == end.0 && start.1 <= end.1))
        .then_some(Span::Chars { start, end })
}

/// カーソルを囲む括弧を探す。入れ子の外側にある `open` を前方で、`forward` なら `close` を後方で探す。
fn enclosing(
    lines: &[String],
    at: (usize, usize),
    open: char,
    close: char,
    forward: bool,
) -> Option<(usize, usize)> {
    let (mut l, mut c) = (at.0 as isize, at.1 as isize);
    let mut depth = 0i32;
    loop {
        let cs = chars_of(lines, l as usize);
        while c >= 0 && (c as usize) < cs.len() {
            let ch = cs[c as usize];
            if forward {
                if ch == open && (l, c) != (at.0 as isize, at.1 as isize) {
                    depth += 1;
                } else if ch == close {
                    if depth == 0 {
                        return Some((l as usize, c as usize));
                    }
                    depth -= 1;
                }
                c += 1;
            } else {
                if ch == close && (l, c) != (at.0 as isize, at.1 as isize) {
                    depth += 1;
                } else if ch == open {
                    if depth == 0 {
                        return Some((l as usize, c as usize));
                    }
                    depth -= 1;
                }
                c -= 1;
            }
        }
        if forward {
            l += 1;
            if l as usize >= lines.len() {
                return None;
            }
            c = 0;
        } else {
            l -= 1;
            if l < 0 {
                return None;
            }
            c = chars_of(lines, l as usize).len() as isize - 1;
        }
    }
}

/// カーソル位置と移動先から、操作が覆う範囲を返す。
pub(crate) fn span_of(at: (usize, usize), mo: Motion) -> Span {
    match mo.sweep {
        Sweep::Linewise => Span::Lines {
            first: at.0.min(mo.to.0),
            last: at.0.max(mo.to.0),
        },
        Sweep::Inclusive | Sweep::Exclusive => {
            let (mut s, mut e) = (at, mo.to);
            let backwards = e.0 < s.0 || (e.0 == s.0 && e.1 < s.1);
            if backwards {
                std::mem::swap(&mut s, &mut e);
            }
            // 移動先を含めない移動は、移動先の1字手前で止める。
            // 後ろへの移動では、移動先ではなくカーソル位置の字を除く。
            if mo.sweep == Sweep::Exclusive {
                if backwards {
                    if e.1 > 0 {
                        e.1 -= 1;
                    } else {
                        return Span::Chars { start: s, end: e };
                    }
                } else if e.1 > 0 {
                    e.1 -= 1;
                } else if e.0 > s.0 {
                    // 移動先が後の行の先頭の場合は、1つ前の行の末尾で止める。
                    e = (e.0 - 1, usize::MAX);
                }
            }
            Span::Chars { start: s, end: e }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn buf(s: &str) -> Vec<String> {
        s.lines().map(str::to_string).collect()
    }

    #[test]
    fn motions_land_where_vi_lands() {
        let b = buf("alpha beta gamma\nsecond line\n");
        // `w` は移動先を含めず、`e` は含める。取り違えると `dw` と `de` の削除する範囲が変わる。
        assert_eq!(motion(&b, (0, 0), 'w', None, 1).unwrap().to, (0, 6));
        assert_eq!(motion(&b, (0, 0), 'w', None, 1).unwrap().sweep, Sweep::Exclusive);
        assert_eq!(motion(&b, (0, 0), 'e', None, 1).unwrap().to, (0, 4));
        assert_eq!(motion(&b, (0, 0), 'e', None, 1).unwrap().sweep, Sweep::Inclusive);
        // 回数を付けると、回数の分だけ移動する。
        assert_eq!(motion(&b, (0, 0), 'w', None, 2).unwrap().to, (0, 11));
        // `$` は末尾の字を含め、`0` はカーソル位置の字を含めない。
        assert_eq!(motion(&b, (0, 3), '$', None, 1).unwrap().to, (0, 15));
        assert_eq!(motion(&b, (0, 3), '0', None, 1).unwrap().to, (0, 0));
        // `f` は指定した字へ、`t` は1字手前へ移る。
        assert_eq!(motion(&b, (0, 0), 'f', Some('g'), 1).unwrap().to, (0, 11));
        assert_eq!(motion(&b, (0, 0), 't', Some('g'), 1).unwrap().to, (0, 10));
        assert_eq!(motion(&b, (0, 8), 'F', Some('a'), 1).unwrap().to, (0, 4));
        // 指定した字が行に無い場合は、移動として扱わない。
        assert!(motion(&b, (0, 0), 'f', Some('Z'), 1).is_none());
        // `j` と `k` は、カーソルの桁に関係なく行全体を覆う。
        assert_eq!(motion(&b, (0, 4), 'j', None, 1).unwrap().sweep, Sweep::Linewise);
        // 移動でないキーには `None` を返す。
        assert!(motion(&b, (0, 0), 'Z', None, 1).is_none());
    }

    #[test]
    fn a_word_object_is_the_word_and_a_around_takes_the_space() {
        let b = buf("alpha beta gamma\n");
        assert_eq!(
            text_object(&b, (0, 7), false, 'w'),
            Some(Span::Chars { start: (0, 6), end: (0, 9) }),
            "iw from inside `beta`",
        );
        assert_eq!(
            text_object(&b, (0, 7), true, 'w'),
            Some(Span::Chars { start: (0, 6), end: (0, 10) }),
            "aw takes the space after it",
        );
    }

    #[test]
    fn quotes_and_brackets_are_found_around_the_cursor() {
        let b = buf("value = \"some text\";\n");
        assert_eq!(
            text_object(&b, (0, 12), false, '"'),
            Some(Span::Chars { start: (0, 9), end: (0, 17) }),
            "i\" is what is between them",
        );
        assert_eq!(
            text_object(&b, (0, 12), true, '"'),
            Some(Span::Chars { start: (0, 8), end: (0, 18) }),
            "a\" takes the quotes",
        );

        let b = buf("call(one, two)\n");
        assert_eq!(
            text_object(&b, (0, 6), false, '(',),
            Some(Span::Chars { start: (0, 5), end: (0, 12) }),
        );
        assert_eq!(
            text_object(&b, (0, 6), true, ')'),
            Some(Span::Chars { start: (0, 4), end: (0, 13) }),
        );

        // 入れ子の括弧を、行をまたいで数える。
        let b = buf("fn f() {\n    if x {\n        y();\n    }\n}\n");
        assert_eq!(
            text_object(&b, (2, 8), true, '{'),
            Some(Span::Chars { start: (1, 9), end: (3, 4) }),
            "the inner block, not the outer one",
        );
    }

    #[test]
    fn a_span_is_what_the_operator_takes() {
        // `dw` は `w` の移動先の手前までを削除するため、"alpha beta" では "beta" が残る。
        let b = buf("alpha beta\n");
        let mo = motion(&b, (0, 0), 'w', None, 1).unwrap();
        assert_eq!(span_of((0, 0), mo), Span::Chars { start: (0, 0), end: (0, 5) });
        // `de` は語だけを削除する。
        let mo = motion(&b, (0, 0), 'e', None, 1).unwrap();
        assert_eq!(span_of((0, 0), mo), Span::Chars { start: (0, 0), end: (0, 4) });
        // `dj` は2行を行ごと削除する。
        let b = buf("one\ntwo\nthree\n");
        let mo = motion(&b, (0, 1), 'j', None, 1).unwrap();
        assert_eq!(span_of((0, 1), mo), Span::Lines { first: 0, last: 1 });
        // 後ろへの移動は、移動先からカーソルの手前までを覆う。
        let mo = motion(&b, (1, 2), 'b', None, 1).unwrap();
        assert_eq!(span_of((1, 2), mo), Span::Chars { start: (1, 0), end: (1, 1) });
    }
}
