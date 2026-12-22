//! コマンドパレットとジャンプ一覧が共用する、あいまい検索の採点である。
//! `score` は `query` が `text` の部分列でなければ `None` を返し、単語の境目・連続・早い一致・短い候補を高く採点する。

/// 単語の始まりになる区切りの文字を判定する。区切りの直後か先頭の一致は高く採点する。
/// 例えば「aio」は `mainaio` より `ai/organize` を上に並べる。
fn is_boundary(c: char) -> bool {
    matches!(c, '/' | '\\' | '_' | '-' | ' ' | '.' | ':' | '@')
}

/// `text` に対する `query` のあいまい検索の点数を返す。一致しない場合は `None` を返す。
pub fn score(query: &str, text: &str) -> Option<i32> {
    if query.is_empty() {
        return Some(0);
    }
    let q: Vec<char> = query.to_lowercase().chars().collect();
    let t: Vec<char> = text.chars().collect();
    let tl: Vec<char> = text.to_lowercase().chars().collect();

    let mut qi = 0usize;
    let mut score = 0i32;
    let mut prev: Option<usize> = None;
    let mut first: Option<usize> = None;

    for (ti, &c) in tl.iter().enumerate() {
        if qi >= q.len() || c != q[qi] {
            continue;
        }
        score += 1;
        // 文字列の先頭か、区切りの直後で一致した場合は加点する。
        if ti == 0 || is_boundary(t[ti - 1]) {
            score += 10;
        }
        // 直前の文字に続けて一致した場合は加点する。
        if let Some(p) = prev {
            if ti == p + 1 {
                score += 6;
            }
        }
        prev = Some(ti);
        if first.is_none() {
            first = Some(ti);
        }
        qi += 1;
    }

    if qi != q.len() {
        return None;
    }
    // 最初の一致が早い候補と、短い候補を上に並べる。
    score -= first.unwrap_or(0) as i32 / 4;
    score -= t.len() as i32 / 16;
    Some(score)
}

/// `items` を `query` との点数の高い順に並べ、一致した項目の元の添字を返す。
/// 安定な並べ替えのため、同点と空の `query` では入力の順を保つ。
pub fn rank<'a, I>(query: &str, items: I) -> Vec<usize>
where
    I: IntoIterator<Item = &'a str>,
{
    let mut scored: Vec<(usize, i32)> = items
        .into_iter()
        .enumerate()
        .filter_map(|(i, s)| score(query, s).map(|sc| (i, sc)))
        .collect();
    if !query.is_empty() {
        scored.sort_by_key(|&(_, sc)| std::cmp::Reverse(sc));
    }
    scored.into_iter().map(|(i, _)| i).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn non_subsequence_does_not_match() {
        assert!(score("xyz", "readme.md").is_none());
        assert!(score("mdd", "readme.md").is_none()); // only two d's? m-d-d needs two d after m
    }

    #[test]
    fn subsequence_matches_case_insensitively() {
        assert!(score("RME", "readme").is_some());
        assert!(score("orga", "ai/organize").is_some());
        assert!(score("", "anything") == Some(0));
    }

    #[test]
    fn boundary_and_consecutive_matches_score_higher() {
        // パスの区切りの直後で一致した「org」は、単語の途中の一致より高く採点される。
        let boundary = score("org", "ai/organize").unwrap();
        let buried = score("org", "storage").unwrap();
        assert!(boundary > buried, "boundary {boundary} should beat buried {buried}");

        // 連続した一致は、境目の無い飛び飛びの一致より高く採点される。
        let run = score("read", "readme").unwrap();
        let gappy = score("read", "rxexaxd").unwrap();
        assert!(run > gappy, "run {run} should beat gappy {gappy}");
    }

    #[test]
    fn rank_orders_best_first_and_drops_non_matches() {
        let items = ["storage", "ai/organize", "notes.txt"];
        let order = rank("org", items.iter().copied());
        assert_eq!(order.len(), 2, "notes.txt has no 'org' subsequence");
        assert_eq!(order[0], 1, "ai/organize (boundary) ranks first");
    }

    #[test]
    fn empty_query_keeps_input_order() {
        let items = ["b", "a", "c"];
        assert_eq!(rank("", items.iter().copied()), vec![0, 1, 2]);
    }
}
