//! 日本語の画面に、英語だけの文言が残っていないかの試験。

use super::*;

    /// ソースの文字列と、文字列の中身を空白に置き換えたコードを返す。文字列は（開始, 終了, 中身）で表す。
    fn literals(src: &str) -> (Vec<(usize, usize, String)>, Vec<char>) {
        let s: Vec<char> = src.chars().collect();
        let (mut out, mut code) = (Vec::new(), s.clone());
        let mut i = 0;
        while i < s.len() {
            let ident = i > 0 && (s[i - 1].is_alphanumeric() || s[i - 1] == '_');
            let hashes = s[i + 1..].iter().take_while(|c| **c == '#').count();
            if s[i] == '/' && s.get(i + 1) == Some(&'/') {
                while i < s.len() && s[i] != '\n' {
                    code[i] = ' ';
                    i += 1;
                }
            } else if s[i] == 'r' && !ident && s.get(i + 1 + hashes) == Some(&'"') {
                let from = i + 2 + hashes;
                let end = (from..s.len())
                    .find(|&k| s[k] == '"' && s[k + 1..].iter().take_while(|c| **c == '#').count() >= hashes)
                    .expect("文字列が閉じていない");
                out.push((i, end, s[from..end].iter().collect()));
                code[i..=end].fill(' ');
                i = end + 1 + hashes;
            } else if s[i] == '"' {
                let mut end = i + 1;
                while s[end] != '"' {
                    end += if s[end] == '\\' { 2 } else { 1 };
                }
                out.push((i, end, s[i + 1..end].iter().collect()));
                code[i..=end].fill(' ');
                i = end + 1;
            } else if s[i] == '\'' && s.get(i + 1) == Some(&'\\') {
                i += 3 + s[i + 3..].iter().take_while(|c| **c != '\'').count() + 1;
            } else if s[i] == '\'' && s.get(i + 2) == Some(&'\'') {
                i += 3;
            } else {
                i += 1;
            }
        }
        (out, code)
    }

    fn is_japanese(s: &str) -> bool {
        s.chars().any(|c| matches!(c, 'ぁ'..='ん' | 'ァ'..='ヶ' | '一'..='龥'))
    }

    /// 埋め込みの `{…}` と `\n` などを除いた残りに、英単語が2つ以上あるかを返す。
    /// 1語の場合は、値を埋め込む文だけを対象にする。値の無い1語は、設定やコマンドの名前が多いためである。
    fn is_english_sentence(s: &str) -> bool {
        let mut plain = String::new();
        let mut chars = s.chars();
        while let Some(c) = chars.next() {
            match c {
                '{' => {
                    chars.by_ref().take_while(|c| *c != '}').for_each(drop);
                    plain.push(' ');
                }
                '\\' => {
                    chars.next();
                    plain.push(' ');
                }
                c => plain.push(c),
            }
        }
        let words: Vec<&str> = plain
            .split_whitespace()
            .map(|w| w.trim_matches(|c: char| c.is_ascii_punctuation()))
            .filter(|w| w.len() >= 2 && w.chars().all(|c| c.is_ascii_alphabetic() || c == '\''))
            .collect();
        words.len() >= 2 || (s.contains('{') && words.iter().any(|w| w.len() >= 4 && !w.contains(char::is_uppercase)))
    }

    /// `src` にある、日本語と組になっていない英語の文を返す。
    fn untranslated(src: &str) -> Vec<String> {
        // Windows で取り出したソースは改行が CRLF のため、LF にそろえてから試験の部分を切り離す。
        let src = src.replace("\r\n", "\n");
        let (lits, code) = literals(src.split("\n#[cfg(test)]\nmod ").next().unwrap());
        let code: String = code.into_iter().collect();
        let chars: Vec<char> = code.chars().collect();
        // 画面に出ない文（ログ・パニック）の呼び出しの範囲を求める。
        let mut quiet = Vec::new();
        for call in ["log(", "expect(", "panic!(", "unreachable!("] {
            for (at, _) in code.match_indices(call) {
                let from = code[..at].chars().count() + call.chars().count();
                let mut depth = 1;
                let len = chars[from..].iter().take_while(|c| {
                    depth += match c { '(' => 1, ')' => -1, _ => 0 };
                    depth > 0
                });
                quiet.push(from..from + len.count());
            }
        }
        // 言語で分ける書き方は、2つの引数・`match` の分岐・`if` と `else` の3つである。間のコードで見分ける。
        let paired = |a: usize, b: usize| {
            let gap: String = chars[lits[a].1..lits[b].0].iter().collect();
            gap.chars().count() < 500
                && (gap.trim() == "," || gap.contains("else") || gap.contains("=>"))
        };
        lits.iter()
            .enumerate()
            .filter(|(i, (at, _, s))| {
                is_english_sentence(s)
                    && !is_japanese(s)
                    && !quiet.iter().any(|q| q.contains(at))
                    && !(*i > 0 && is_japanese(&lits[i - 1].2) && paired(i - 1, *i))
                    && !(i + 1 < lits.len() && is_japanese(&lits[i + 1].2) && paired(*i, i + 1))
            })
            .map(|(_, (_, _, s))| s.clone())
            .collect()
    }

    /// 日本語の画面に出る文が、英語だけで書かれていないことを確かめる。
    /// 英語のままにする文は、下の一覧に理由と一緒に書く。
    #[test]
    fn every_sentence_on_screen_has_a_japanese_half() {
        // （ファイルの名前, 文の先頭, 英語のままにする理由）
        const KEPT: &[(&str, &str, &str)] = &[
            ("keys.rs", "key={:?}", "診断のログに書く"),
            ("keys.rs", "grep: {}", "コマンドの名前"),
            ("commands.rs", "touch: {}", "コマンドの名前"),
            ("attrs.rs", "chmod {arg}", "コマンドの名前"),
            ("gitui.rs", "commit {}", "git の用語"),
            ("ime.rs", "exit {}", "切り替えのコマンドの終了コード"),
            ("lib.rs", "shortcuts.{ext}", "ファイルの名前"),
            ("startup.rs", "cian {} ({})", "版の表示"),
            ("pane.rs", " shell {} ", "シェルのタブの名前"),
            ("diffs.rs", "# compare", "保存とコピーに使う差分の形式"),
            ("ai.rs", "You ", "AI に送る指示"),
            ("ai.rs", "The server", "AI に送る指示"),
            ("ai.rs", "Context about", "AI に送る指示"),
            ("ai.rs", "{description}", "AI に送る指示"),
            ("ai.rs", "command not found", "シェルの出力から探すエラーの文"),
            ("ai.rs", "no such file or directory", "シェルの出力から探すエラーの文"),
            ("ai.rs", "permission denied", "シェルの出力から探すエラーの文"),
            ("ai.rs", "traceback", "シェルの出力から探すエラーの文"),
            ("ai.rs", "segmentation fault", "シェルの出力から探すエラーの文"),
            ("ai.rs", "is not recognized as", "シェルの出力から探すエラーの文"),
            ("ai.rs", "syntax error", "シェルの出力から探すエラーの文"),
            ("ai.rs", "connection refused", "シェルの出力から探すエラーの文"),
            ("ai.rs", "no such host", "シェルの出力から探すエラーの文"),
            ("ai.rs", "paste-{}.png", "ファイルの名前"),
            ("ai_parse.rs", "\\n[", "AI に送る文"),
            ("status.rs", "not found", "メッセージの色を決めるために探す語"),
            ("gitui.rs", "git checkout", "実行したコマンドの名前"),
            ("panes.rs", "shell spawn failed", "起動の処理の異常終了だけで出る"),
            ("startup.rs", "(could not", "`cian -h` の使い方。画面を開く前に出す"),
            ("startup.rs", "cian — a", "`cian -h` の使い方。画面を開く前に出す"),
            ("startup.rs", "    cian ", "`cian -h` の使い方。画面を開く前に出す"),
            ("startup.rs", "    LEFT", "`cian -h` の使い方。画面を開く前に出す"),
            ("startup.rs", "    RIGHT", "`cian -h` の使い方。画面を開く前に出す"),
            ("startup.rs", "    -", "`cian -h` の使い方。画面を開く前に出す"),
            ("startup.rs", "    (override", "`cian -h` の使い方。画面を開く前に出す"),
            ("startup.rs", "    a fully", "`cian -h` の使い方。画面を開く前に出す"),
            ("startup.rs", "    CIAN_LOG", "`cian -h` の使い方。画面を開く前に出す"),
            ("commands.rs", "tarring gz", "`tr_op_label` が日本語に直す"),
            ("jobs.rs", "backup mode", "`tr_op_label` が日本語に直す"),
            ("diffs.rs", "comparing folders", "`tr_op_label` が日本語に直す"),
            ("diffs.rs", "(binary files", "保存とコピーに使う差分の形式"),
            ("diffs.rs", "  … {} identical", "保存とコピーに使う差分の形式"),
            ("ssh.rs", "Left pane", "画面には `draw_local_dest` が日本語で出す"),
            ("ssh.rs", "Right pane", "画面には `draw_local_dest` が日本語で出す"),
            ("markdown.rs", " mermaid", "図の種類の名前"),
            ("replacebar.rs", "<script", "書き出す HTML"),
            ("shell.rs", "    cian.set_option", "init.lua に書く例"),
            ("editor.rs", "s/old/new", "入力するコマンドの一覧"),
            ("menu_item.rs", "AI - simple", "機能の名前"),
            ("chat.rs", "AI - simple", "機能の名前"),
        ];
        let mut bad = Vec::new();
        for path in screen_sources() {
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            // キーの一覧は、項目の型が2つの言語の説明を求める。キーの列は、下の試験が調べる。
            if name == "manual.rs" {
                continue;
            }
            for s in untranslated(&std::fs::read_to_string(&path).unwrap()) {
                if !KEPT.iter().any(|(f, head, _)| *f == name && s.starts_with(head)) {
                    bad.push(format!("{name}: {s}"));
                }
            }
        }
        assert!(bad.is_empty(), "英語だけの文があります: {bad:#?}");
    }

    /// キーの一覧の列にも、英語だけの説明が残っていないことを確かめる。
    #[test]
    fn the_key_column_is_japanese_too() {
        let lines = [
            crate::manual::manual_lines(&HashMap::new(), Lang::Ja),
            crate::manual::viewer_manual_lines(Lang::Ja),
        ]
        .concat();
        // 説明の列には英語の名前も入るため、キーの列の幅だけを調べる。
        for line in &lines {
            let keys: String = line.chars().take(26).collect();
            for word in [" in ", " on a ", " an ", "long line", "the ", " then ", " mode", "drag", "click", "wheel", " key ", "patterns"] {
                assert!(!keys.contains(word), "英語の説明が残っています: {line}");
            }
        }
    }

    /// 日本語の画面で、入力欄・終わった操作・取り消しの結果が、日本語で出ることを確かめる。
    #[test]
    fn prompts_and_results_are_in_japanese() {
        let (d, mut app) = app_with_lang(&["a.txt"], "ja");
        app.active_pane_mut().unwrap().cursor = 1;
        let mut screens = Vec::new();
        for open in [App::start_rename, App::start_grep_prompt, App::start_find_prompt] {
            open(&mut app);
            screens.push(render(&mut app, 100, 30).join("\n"));
            app.popup = Popup::None;
        }
        for (screen, want) in screens.iter().zip(["新しい名前:", "ファイルの中の文字", "名前に含まれる文字"]) {
            // 全角の字の後ろには、2桁目の空白が入る。
            let packed: String = screen.chars().filter(|c| *c != ' ').collect();
            assert!(packed.contains(want), "{want}:\n{screen}");
        }
        app.show_op_report(&OpReport { ok: 3, ..Default::default() });
        assert_eq!(app.message.as_deref(), Some("完了しました。成功 3 件 · スキップ 0 件"));
        let (from, to) = (d.path().join("a.txt"), d.path().join("b.txt"));
        std::fs::rename(&from, &to).unwrap();
        app.record_undo(UndoAction::Rename { from, to });
        app.undo_last();
        let said = app.message.clone().unwrap_or_default();
        assert!(said.starts_with("取り消し: 名前を"), "{said}");
    }
