//! 検索欄に入れた語を、照合する条件に読み替える。端末版の `/` とウィンドウ版の絞り込みが同じ読み方をするよう、1か所に置く。
//! 照合そのものは、一覧を持つ側（`lib.rs` のペインの絞り込みなど）が行う。

/// 検索語を「AND の組を OR でつないだもの」として読む。`仕事 週報 OR 家` は (仕事 AND 週報) OR (家) になる。
/// `OR`・`or`・`|`・`｜` は同じ意味である。全角の縦棒は、日本語キーボードで入力を切り替えずに打てるためである。
pub fn terms(query: &str) -> Vec<Vec<String>> {
    let mut out: Vec<Vec<String>> = Vec::new();
    let mut group: Vec<String> = Vec::new();
    for word in query.split_whitespace() {
        if matches!(word, "OR" | "or" | "|" | "｜") {
            // 先頭の `OR` や連続した `OR` は入力の途中とみなし、空の組を作らない。
            // 空の組を作ると、すべての行に一致してしまうためである。
            if !group.is_empty() {
                out.push(std::mem::take(&mut group));
            }
            continue;
        }
        group.push(word.to_lowercase());
    }
    if !group.is_empty() {
        out.push(group);
    }
    out
}

/// `hay` が検索語に一致するかを返す。検索語が空の場合は、すべてに一致する。
pub fn hits(hay: &str, query: &str) -> bool {
    let groups = terms(query);
    if groups.is_empty() {
        return true;
    }
    let hay = hay.to_lowercase();
    groups.iter().any(|g| g.iter().all(|w| hay.contains(w)))
}

/// [`terms`] で読んだ検索語を、小文字にした `hay` に照合する。一覧の絞り込みは、項目ごとに `hits_lower` を呼ぶ。
/// 行ごとに検索語を読み直して名前を小文字にすると、1回のキー入力が10万行で遅くなるためである。
pub fn hits_lower(hay_lower: &str, groups: &[Vec<String>]) -> bool {
    groups.is_empty() || groups.iter().any(|g| g.iter().all(|w| hay_lower.contains(w.as_str())))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_search_box_is_an_or_of_ands() {
        assert_eq!(terms("仕事 週報"), vec![vec!["仕事".to_string(), "週報".to_string()]]);
        assert_eq!(
            terms("仕事 OR 家"),
            vec![vec!["仕事".to_string()], vec!["家".to_string()]]
        );
        // OR のほうが弱い綴じである。(仕事 AND 週報) OR (家)。
        assert_eq!(
            terms("仕事 週報 or 家"),
            vec![vec!["仕事".to_string(), "週報".to_string()], vec!["家".to_string()]]
        );
        // 打ちかけの OR は、何にでも当たる空の組にしない。
        assert_eq!(terms("OR"), Vec::<Vec<String>>::new());
        assert_eq!(terms("仕事 OR OR 家").len(), 2);
        // 全角の縦棒も同じである。日本語キーボードで切り替えずに打てるのは全角の縦棒である。
        assert_eq!(terms("あ ｜ い").len(), 2);

        assert!(hits("週報 仕事 定型", "仕事 週報"));
        assert!(!hits("週報 仕事", "仕事 買い物"));
        assert!(hits("買うもの 家", "仕事 OR 家"));
        assert!(hits("なんでも", ""), "空の検索語は、すべてに一致する");
        // 大文字と小文字は区別しない。
        assert!(hits("Weekly Report", "weekly"));
    }
}
