//! 利用者がコピーか切り取りをしたファイルを持ち、別の場所での貼り付けに使う。切り取りは貼り付けで消費し、コピーは残す。
//! 判断の規則は両方の前端が共用するよう cian-core に置く。2か所に書くと、規則が食い違うためである。

use std::path::{Path, PathBuf};

/// 持っているファイルを、貼り付けのときにコピーするか移動するかを表す。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Op {
    Copy,
    Cut,
}

/// 持っているファイルと操作の種類を表す。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Clipboard {
    pub paths: Vec<PathBuf>,
    pub op: Op,
}

/// 貼り付けで何が起きるかを表す。ファイルに触れる前に決める。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Paste {
    /// cian のクリップボードも OS のクリップボードも、何も持っていない。
    Empty,
    /// ファイルが既に貼り付け先にある。続けると何も変わらないか、コピー元とコピー先が同じファイルになって中身が空になる。
    AlreadyHere,
    Go {
        paths: Vec<PathBuf>,
        op: Op,
        /// ファイルが cian のクリップボードではなく OS のクリップボードから来た場合に true である。
        /// 「貼り付け」だけでは、どちらのクリップボードを使ったかが呼び出し側に分からないためである。
        from_os: bool,
    },
}

/// `dest` に貼り付けた場合に何が起きるかを決める。`os` は、cian のクリップボードが空の場合だけ読む。
/// 利用者が cian で選んだファイルを優先し、エクスプローラーや Finder でコピーしたファイルは次に使うためである。
pub fn plan(own: Option<&Clipboard>, os: impl FnOnce() -> Vec<PathBuf>, dest: &Path) -> Paste {
    let (paths, op, from_os) = match own {
        Some(c) if !c.paths.is_empty() => (c.paths.clone(), c.op, false),
        _ => {
            let paths = os();
            if paths.is_empty() {
                return Paste::Empty;
            }
            (paths, Op::Copy, true)
        }
    };
    if paths.iter().any(|p| p.parent() == Some(dest)) {
        return Paste::AlreadyHere;
    }
    Paste::Go { paths, op, from_os }
}

/// 貼り付けを実行した後も、クリップボードの中身を残すかを返す。切り取りは残さず、コピーは残す。
/// 切り取ったファイルは既に元の場所に無く、コピーしたファイルは何か所にも貼り付けられるためである。
pub fn survives(op: Op) -> bool {
    op == Op::Copy
}

#[cfg(test)]
mod tests {
    use super::*;

    fn c(paths: &[&str], op: Op) -> Clipboard {
        Clipboard { paths: paths.iter().map(PathBuf::from).collect(), op }
    }

    #[test]
    fn own_register_beats_the_system_one() {
        let own = c(&["/a/one.txt"], Op::Cut);
        let got = plan(Some(&own), || vec![PathBuf::from("/b/other.txt")], Path::new("/dest"));
        assert_eq!(got, Paste::Go {
            paths: vec![PathBuf::from("/a/one.txt")],
            op: Op::Cut,
            from_os: false,
        });
    }

    #[test]
    fn falls_back_to_the_system_clipboard_as_a_copy() {
        let got = plan(None, || vec![PathBuf::from("/b/other.txt")], Path::new("/dest"));
        assert_eq!(got, Paste::Go {
            paths: vec![PathBuf::from("/b/other.txt")],
            op: Op::Copy,
            from_os: true,
        });
    }

    #[test]
    fn an_empty_own_register_is_not_treated_as_held() {
        let own = c(&[], Op::Copy);
        assert_eq!(plan(Some(&own), Vec::new, Path::new("/dest")), Paste::Empty);
    }

    #[test]
    fn refuses_a_paste_into_the_directory_the_files_are_in() {
        let own = c(&["/dest/one.txt"], Op::Copy);
        assert_eq!(plan(Some(&own), Vec::new, Path::new("/dest")), Paste::AlreadyHere);
    }

    #[test]
    fn refuses_when_only_one_of_the_set_is_already_there() {
        // 一部だけ貼り付けると、移動できたファイルだけが動き、報告は成功と表示する。
        // そのため、貼り付け先にあるファイルが1つでもあれば全体を断る。
        let own = c(&["/elsewhere/a.txt", "/dest/b.txt"], Op::Copy);
        assert_eq!(plan(Some(&own), Vec::new, Path::new("/dest")), Paste::AlreadyHere);
    }

    #[test]
    fn a_cut_is_spent_and_a_copy_is_not() {
        assert!(!survives(Op::Cut));
        assert!(survives(Op::Copy));
    }
}
