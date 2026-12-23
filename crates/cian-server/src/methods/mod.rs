//! エンジンが受け付ける要求の、名前と処理の対応表である。
//! 要求の処理は機能の領域ごとのファイルに分けてあり、各ファイルの METHODS に、要求の名前と関数の組を並べる。

use crate::{Request, Session};

mod panes;
mod files;
mod view;
mod search;
mod archive;
mod vcs;
mod shell;
mod remote;
mod settings;
mod ai;
mod desktop;

/// 1つの要求を処理する関数の型である。
pub(crate) type Handler = fn(&mut Session, &Request) -> anyhow::Result<serde_json::Value>;

/// 領域ごとの対応表である。要求を足す場合は、処理する領域のファイルの METHODS に1行足す。
const TABLES: &[&[(&str, Handler)]] = &[
    panes::METHODS,
    files::METHODS,
    view::METHODS,
    search::METHODS,
    archive::METHODS,
    vcs::METHODS,
    shell::METHODS,
    remote::METHODS,
    settings::METHODS,
    ai::METHODS,
    desktop::METHODS,
];

/// 要求の名前から処理を引く。知らない名前の場合は None を返す。
pub(crate) fn find(method: &str) -> Option<Handler> {
    TABLES.iter().flat_map(|t| t.iter()).find(|(name, _)| *name == method).map(|(_, h)| *h)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 同じ名前が2つの表に無いことを確かめる。2つあると、先の表の処理だけが呼ばれ、後の処理が使われなくなるためである。
    #[test]
    fn every_method_name_is_in_one_table_only() {
        let mut seen = std::collections::HashSet::new();
        for (name, _) in TABLES.iter().flat_map(|t| t.iter()) {
            assert!(seen.insert(*name), "要求の名前 {name} が2か所にあります");
        }
        assert!(find("state").is_some());
        assert!(find("no_such_method").is_none());
    }
}
