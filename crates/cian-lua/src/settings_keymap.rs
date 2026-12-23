//! 設定画面から `cian.set_keymap` のキー割当を追加・変更・削除する。割当は既定のキーより優先される。
//! 書き込む先は割当が既にあるファイル（`keymap.lua` か `init.lua`）で、どちらにも無ければ `keymap.lua` である。

use std::path::PathBuf;

/// キーを割り当てられる動作の1つを表す。既定のキーは持たず、既定のキー一覧は `?` が表示する。
/// 既定のキーを `Bind` にも持つと `keys.rs` の match と二重になり、片方だけ変えるとずれるためである。
#[derive(Debug, Clone, Copy)]
pub struct Bind {
    /// `cian.set_keymap("j", …)` の第二引数である。
    pub action: &'static str,
    pub label_en: &'static str,
    pub label_ja: &'static str,
}

pub fn binds() -> &'static [Bind] {
    &[
        Bind { action: "cursor_down", label_en: "cursor down", label_ja: "カーソルを下へ" },
        Bind { action: "cursor_up", label_en: "cursor up", label_ja: "カーソルを上へ" },
        Bind { action: "cursor_top", label_en: "jump to the top", label_ja: "先頭へジャンプ" },
        Bind { action: "cursor_bottom", label_en: "jump to bottom", label_ja: "末尾へジャンプ" },
        Bind { action: "page_up", label_en: "move 10 lines up", label_ja: "10行上へ" },
        Bind { action: "page_down", label_en: "move 10 lines down", label_ja: "10行下へ" },
        Bind { action: "parent", label_en: "up one level", label_ja: "1階層上へ" },
        Bind { action: "enter", label_en: "enter folder / read the file / go into an archive (Ctrl+Enter launches it)", label_ja: "ディレクトリに入る／ファイルを読む／アーカイブの中へ（Ctrl+Enter でアプリ起動）" },
        Bind { action: "quit", label_en: "quit (confirms)", label_ja: "終了（確認あり）" },
        Bind { action: "search", label_en: "search in this folder", label_ja: "このディレクトリ内を検索" },
        Bind { action: "search_next", label_en: "next match", label_ja: "次のマッチ" },
        Bind { action: "search_prev", label_en: "previous match", label_ja: "前のマッチ" },
        Bind { action: "history", label_en: "history popup", label_ja: "履歴ポップアップ" },
        Bind { action: "shortcuts", label_en: "shortcuts menu", label_ja: "ショートカットメニュー" },
        Bind { action: "copy", label_en: "copy to opposite pane", label_ja: "反対ペインへコピー" },
        Bind { action: "move", label_en: "move to opposite pane", label_ja: "反対ペインへ移動" },
        Bind { action: "paste", label_en: "paste the file clipboard here", label_ja: "ファイルクリップボードをここに貼り付け" },
        Bind { action: "cut", label_en: "cut to the file clipboard", label_ja: "ファイルクリップボードへ切り取り" },
        Bind { action: "delete", label_en: "delete (to trash)", label_ja: "削除（ゴミ箱へ）" },
        Bind { action: "rename", label_en: "rename", label_ja: "リネーム" },
        Bind { action: "new_file", label_en: "new file", label_ja: "新規ファイル" },
        Bind { action: "new_dir", label_en: "new directory", label_ja: "新規ディレクトリ" },
        Bind { action: "open_other", label_en: "a folder → the opposite pane; a file → your own app", label_ja: "ディレクトリは反対ペインで開く／ファイルは既定のアプリで開く" },
        Bind { action: "open_other_tab", label_en: "open in a new tab in the other pane", label_ja: "反対ペインの新しいタブで開く" },
        Bind { action: "sync_from_other", label_en: "this pane → other pane's directory", label_ja: "このペインを反対ペインと同じ場所に" },
        Bind { action: "sync_to_other", label_en: "other pane → this pane's directory", label_ja: "反対ペインをこのペインと同じ場所に" },
        Bind { action: "open_external", label_en: "open with the OS", label_ja: "OS の関連付けで開く" },
        Bind { action: "copy_path", label_en: "copy path text to clipboard", label_ja: "パス文字列をクリップボードにコピー" },
        Bind { action: "copy_file_ref", label_en: "put the selection on the clipboard for Finder/Explorer to paste", label_ja: "選択をクリップボードへ（Finder/エクスプローラで貼り付け）" },
        Bind { action: "mark_down", label_en: "toggle mark, move down", label_ja: "マーク切替して下へ" },
        Bind { action: "mark_up", label_en: "toggle mark, move up", label_ja: "マーク切替して上へ" },
        Bind { action: "invert_marks", label_en: "invert all marks", label_ja: "全マークを反転" },
        Bind { action: "select_all", label_en: "mark every file", label_ja: "すべてマーク" },
        Bind { action: "visual", label_en: "visual select", label_ja: "ビジュアル選択" },
        Bind { action: "command", label_en: "command mode (:q, :shell, :man)", label_ja: "コマンドモード（:q, :shell, :man）" },
        Bind { action: "filter", label_en: "narrow the listing as you type", label_ja: "入力しながら一覧を絞り込む" },
        Bind { action: "find_recursive", label_en: "find files by name, below here", label_ja: "名前でファイルを再帰検索" },
        Bind { action: "grep_recursive", label_en: "grep inside files, below here", label_ja: "ファイルの中を再帰検索（grep）" },
        Bind { action: "sort", label_en: "the sort picker", label_ja: "並べ替えのピッカー" },
        Bind { action: "jump_path", label_en: "jump to a path you type", label_ja: "入力したパスへジャンプ" },
        Bind { action: "view", label_en: "view the file", label_ja: "ファイルを閲覧" },
        Bind { action: "diff", label_en: "compare the two panes' files", label_ja: "左右のペインのファイルを比較" },
        Bind { action: "refresh", label_en: "read the listing again", label_ja: "一覧を読み直す" },
        Bind { action: "menu", label_en: "context menu for the entry (also :menu)", label_ja: "エントリのコンテキストメニュー（:menu でも）" },
        Bind { action: "ssh", label_en: "the SSH host picker", label_ja: "SSH ホストのピッカー" },
        Bind { action: "new_tab", label_en: "new tab", label_ja: "新しいタブ" },
        Bind { action: "close_tab", label_en: "close the tab", label_ja: "タブを閉じる" },
        Bind { action: "manual", label_en: "the key manual", label_ja: "キーのマニュアル" },
        Bind { action: "unbind", label_en: "bind nothing (turn a key off)", label_ja: "何もしない（キーを無効にする）" },
    ]
}

/// どのファイルに書くか。`settings_ssh::pick_target` と同じ三つの規則である。
pub fn pick_target(keymap_has: bool, init_has: bool) -> &'static str {
    if keymap_has {
        "keymap.lua"
    } else if init_has {
        "init.lua"
    } else {
        "keymap.lua"
    }
}

/// `keymap.lua` を新しく作るときに、先頭に書く見出しを返す。
pub fn keymap_head() -> String {
    format!(
        "-- keymap.lua — キー割当の設定ファイルです。cian は init.lua に続けて読み込みます。\n\
         --\n\
         -- ここに書いたキーは、既定のキーより優先されます。書かなかったキーは既定のまま動作します。\n\
         -- 既定のキーの一覧は、cian で `?` を押下すると表示されます。\n\
         \n\
         {}\n",
        crate::settings_edit::ADDED_HEAD,
    )
}

/// 書いてある `cian.set_keymap("k", "action")` を、書いてある順に返す。
/// コメントアウトされた行は数えない。同梱の見本の行を割当済みと表示しないためである。
pub fn keymaps_in(text: &str) -> Vec<(String, String)> {
    text.lines().filter_map(binding_on).collect()
}

/// 1行が有効な `cian.set_keymap("k", "action")` なら、キーと動作の組を返す。
/// 引用符の中だけを読む。行末のコメントを動作の名前に含めないためである。
fn binding_on(line: &str) -> Option<(String, String)> {
    let t = line.trim_start();
    if t.starts_with("--") {
        return None;
    }
    let rest = t.strip_prefix("cian.set_keymap")?.trim_start().strip_prefix('(')?;
    let mut lits = Vec::new();
    let chars: Vec<char> = rest.chars().collect();
    let mut i = 0;
    while i < chars.len() && lits.len() < 2 {
        match chars[i] {
            '"' | '\'' => {
                let q = chars[i];
                i += 1;
                let mut s = String::new();
                while i < chars.len() && chars[i] != q {
                    if chars[i] == '\\' && i + 1 < chars.len() {
                        i += 1;
                    }
                    s.push(chars[i]);
                    i += 1;
                }
                lits.push(s);
            }
            // 閉じ括弧より後ろはコメントのため、読まない。
            ')' => break,
            _ => {}
        }
        i += 1;
    }
    match lits.as_slice() {
        [k, a] if !k.is_empty() && !a.is_empty() => Some((k.clone(), a.clone())),
        _ => None,
    }
}

/// `action` の割当を追加・変更・削除する。`key` が `None` なら、有効な行をコメントに戻す。
/// 行を消さないのは、行末に利用者の説明が付いていることがあるためである。
pub fn set_keymap_in(text: &str, action: &str, key: Option<&str>) -> String {
    let (nl, mut lines) = crate::settings_edit::split_lines(text);
    let trailing = lines.last().map(|l| l.is_empty()).unwrap_or(false);
    if trailing {
        lines.pop();
    }

    let hit = |l: &str| binding_on(l).map(|(_, a)| a == action).unwrap_or(false);
    let found: Vec<usize> = (0..lines.len()).filter(|&i| hit(&lines[i])).collect();

    match key {
        Some(k) => {
            let line = format!("cian.set_keymap({:?}, {:?})", k, action);
            match found.last() {
                // Lua は最後の有効な行を使うため、最後の有効な行を書き換える。
                Some(&at) => {
                    let indent =
                        lines[at][..lines[at].len() - lines[at].trim_start().len()].to_string();
                    lines[at] = format!("{indent}{line}");
                }
                None => {
                    if !lines.iter().any(|l| l.trim() == crate::settings_edit::ADDED_HEAD) {
                        if lines.last().map(|l| !l.trim().is_empty()).unwrap_or(false) {
                            lines.push(String::new());
                        }
                        lines.push(crate::settings_edit::ADDED_HEAD.to_string());
                    }
                    lines.push(line);
                }
            }
        }
        None => {
            for &at in &found {
                let t = lines[at].trim_start();
                let indent = lines[at][..lines[at].len() - t.len()].to_string();
                lines[at] = format!("{indent}-- {t}");
            }
        }
    }

    let mut out = lines.join(nl);
    if trailing {
        out.push_str(nl);
    }
    out
}

/// キー割当を読む場所と書く場所を返す。
pub fn keymap_files() -> (Option<PathBuf>, Option<PathBuf>) {
    let has = |name: &str| {
        crate::config_read_path(name)
            .and_then(|p| std::fs::read_to_string(&p).ok().map(|t| (p, t)))
            .map(|(p, t)| (p, !keymaps_in(&t).is_empty()))
    };
    for name in [pick_target(true, false), "init.lua"] {
        if let Some((p, true)) = has(name) {
            return (Some(p.clone()), Some(p));
        }
    }
    (None, crate::config_write_path(pick_target(false, false)))
}

#[cfg(test)]
mod tests {
    use super::*;

    const KM: &str = "\
-- 見本のつもり
-- cian.set_keymap(\"j\", \"cursor_down\")
cian.set_keymap(\"l\", \"enter\")   -- 入る
";

    #[test]
    fn a_commented_binding_is_not_a_binding() {
        let got = keymaps_in(KM);
        assert_eq!(got, vec![("l".to_string(), "enter".to_string())], "{got:?}");
    }

    #[test]
    fn binding_an_action_that_has_none_adds_a_line() {
        let out = set_keymap_in(KM, "cursor_down", Some("j"));
        assert!(out.contains(crate::settings_edit::ADDED_HEAD), "{out}");
        assert!(out.contains("cian.set_keymap(\"j\", \"cursor_down\")"), "{out}");
        // 見本のコメントは残る。
        assert!(out.contains("-- cian.set_keymap(\"j\", \"cursor_down\")"), "{out}");
        assert_eq!(keymaps_in(&out).len(), 2);
    }

    #[test]
    fn rebinding_replaces_the_live_line() {
        let out = set_keymap_in(KM, "enter", Some("Ctrl+m"));
        assert!(out.contains("cian.set_keymap(\"Ctrl+m\", \"enter\")"), "{out}");
        assert!(!out.contains("\"l\", \"enter\""), "{out}");
        assert_eq!(keymaps_in(&out), vec![("Ctrl+m".to_string(), "enter".to_string())]);
    }

    /// 割当の削除は行をコメントに戻すだけで、行末の説明は残る。
    #[test]
    fn unbinding_comments_the_line_out() {
        let out = set_keymap_in(KM, "enter", None);
        assert!(out.contains("-- cian.set_keymap(\"l\", \"enter\")   -- 入る"), "{out}");
        assert!(keymaps_in(&out).is_empty(), "{out}");
        assert_eq!(KM.lines().count(), out.lines().count());
    }

    /// 設定画面でキーを押下して決めた指定を、書き込んで読み直せる。
    #[test]
    fn what_the_key_capture_produces_round_trips() {
        let mut out = String::new();
        let written = [("j", "cursor_down"), ("alt+g", "jump_path"), ("\"", "search")];
        for (key, action) in written {
            out = set_keymap_in(&out, action, Some(key));
            assert_eq!(crate::settings_edit::syntax_error(&out), None, "{out}");
        }
        let got = keymaps_in(&out);
        let got: Vec<(&str, &str)> = got.iter().map(|(k, a)| (k.as_str(), a.as_str())).collect();
        assert_eq!(got, written, "{out}");
    }

    /// 書き込む先のファイルを、`ssh.lua` と同じ3つの規則で選ぶ。
    #[test]
    fn new_bindings_go_to_the_file_that_is_for_them() {
        assert_eq!(pick_target(false, false), "keymap.lua");
        assert_eq!(pick_target(true, false), "keymap.lua");
        assert_eq!(pick_target(false, true), "init.lua");
    }

    #[test]
    fn a_fresh_keymap_lua_explains_itself() {
        let head = keymap_head();
        assert!(head.contains("keymap.lua"), "{head}");
        // 新しい keymap.lua の見出しは、書かなかったキーが既定のまま動くことを説明する。
        assert!(head.contains("既定のまま"), "{head}");
        assert!(head.contains(crate::settings_edit::ADDED_HEAD), "{head}");
        let out = set_keymap_in(&head, "cursor_down", Some("j"));
        assert_eq!(out.matches(crate::settings_edit::ADDED_HEAD).count(), 1, "{out}");
        assert_eq!(crate::settings_edit::syntax_error(&out), None, "{out}");
    }

    #[test]
    fn crlf_stays_crlf() {
        let text = KM.replace('\n', "\r\n");
        let out = set_keymap_in(&text, "enter", Some("x"));
        assert!(!out.contains("\n\n"), "{out:?}");
        assert_eq!(out.matches("\r\n").count(), text.matches("\r\n").count());
    }
}
