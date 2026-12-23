//! AI の会話・履歴・AI への指示の試験。

use super::*;

    #[test]
    fn ai_context_facts_are_folded_into_prompts() {
        let (_d, mut app) = app_with(&["a.txt"]);
        // 設定が無い場合は、環境の情報も空になる。
        assert!(app.ai_context_block().is_empty());

        // `cian.ai_context` の情報は、箇条書きで入る。
        app.config.ai_context = vec!["The panes browse RHEL 8.".into(), "Prefer POSIX sh.".into()];
        let block = app.ai_context_block();
        assert!(block.contains("Context about the user's environment"));
        assert!(block.contains("- The panes browse RHEL 8."));
        assert!(block.contains("- Prefer POSIX sh."));
    }

    /// 長い依頼文の全体が、AI の会話とコマンドの説明の入力欄に見えることを確かめる。
    /// 失敗すると、入力した文の後ろが枠の外に出て、利用者が読み返して直せない。
    #[test]
    fn a_long_prompt_is_visible_in_full() {
        let long: String = (0..24).map(|i| format!("word{i:02} ")).collect();
        assert!(long.len() > 150, "longer than any dialog is wide");

        // AI の会話の入力欄
        let (_d, mut app) = app_with(&["a.txt"]);
        app.start_ai_chat(ChatMode::Ai, vec![], false);
        for c in long.chars() {
            app.handle_key(key(c)).unwrap();
        }
        let screen = render(&mut app, 100, 30).join("\n");
        assert!(screen.contains("word00"), "the start is there:\n{screen}");
        assert!(screen.contains("word23"), "and so is the end — where the caret is");

        // AI のコマンドの説明の入力欄
        let (_d, mut app) = app_with(&["a.txt"]);
        app.popup = Popup::TextInput {
            title: " command from a description ".into(),
            prompt: "what should it do?".into(),
            buffer: long.clone(),
            kind: InputKind::AiShellCmd,
            cursor: long.chars().count(),
            select_all: false,
        };
        let screen = render(&mut app, 100, 30).join("\n");
        assert!(screen.contains("word00"), "the start is there:\n{screen}");
        assert!(screen.contains("word23"), "and the end:\n{screen}");
    }

    /// AI が提案した長いコマンドの全体が、確認のダイアログに見えることを確かめる。
    /// 失敗すると、利用者はコマンドの末尾を読めないまま実行することになる。
    #[test]
    fn a_long_ai_command_is_visible_in_full() {
        let (_d, mut app) = app_with(&["a.txt"]);
        let tail = "--exclude=NOTICEABLE_END";
        let command = format!(
            "find . -type f -name '*.log' -mtime +30 -print0 | xargs -0 tar czf logs.tar.gz {tail}"
        );
        app.popup = Popup::AiShellConfirm {
            command: command.clone(),
            description: "compress old logs".into(),
        };
        let screen = render(&mut app, 100, 30).join("\n");
        assert!(screen.contains("find . -type f"), "the start is there:\n{screen}");
        assert!(screen.contains(tail), "and the end, which used to be cut off:\n{screen}");
    }

    #[test]
    fn ai_chat_round_trips_a_mock_reply() {
        if !have_python() {
            eprintln!("no python3; skipping");
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().to_path_buf();
        let config = mock_ai_config();
        let mut app = App::new(p.clone(), p, config).unwrap();
        assert!(app.ai.is_some(), "AI configured");
        app.ai_ready = Some(true); // AI の接続の検査は別のスレッドで動くため、模擬の AI を使える状態にしておく

        app.open_ai_chat();
        assert!(matches!(app.popup, Popup::AiChat { .. }), "chat opened (mock is available)");
        if let Popup::AiChat { input, .. } = &mut app.popup {
            *input = "hello".into();
        }
        app.send_ai_message();
        // 別スレッドの返事を待つ。
        let start = Instant::now();
        while app.ai_job.is_some() && start.elapsed() < Duration::from_secs(10) {
            app.poll_ai_job();
            std::thread::sleep(Duration::from_millis(5));
        }
        match &app.popup {
            Popup::AiChat { log, .. } => {
                assert!(log.iter().any(|m| m.user && m.text == "hello"), "user turn recorded");
                assert!(
                    log.iter().any(|m| !m.user && m.text.contains("[mock] hello")),
                    "assistant echoed via the mock helper: {:?}",
                    log
                );
            }
            other => panic!("expected the chat, got {:?}", other),
        }
    }

    #[test]
    fn explain_diff_opens_the_chat_with_the_diff() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().to_path_buf();
        let config = mock_ai_config();
        let mut app = App::new(p.clone(), p, config).unwrap();
        app.ai_ready = Some(true);

        let result = cian_core::diff::diff_lines(
            &["let x = 1;".to_string()],
            &["let x = 2;".to_string()],
        );
        let folded = cian_core::diff::fold(&result.rows, cian_core::diff::CONTEXT);
        app.popup = Popup::Diff {
            left: "a".into(),
            right: "b".into(),
            left_path: "a".into(),
            right_path: "b".into(),
            encoding: cian_core::viewer::TextEncoding::Utf8,
            result,
            folded,
            fold: true,
            scroll: 0,
            find: None,
            find_input: None,
        };
        app.explain_diff();
        match &app.popup {
            Popup::AiChat { log, pending, .. } => {
                assert!(*pending, "the request is in flight");
                assert!(log.iter().any(|m| m.user && m.text == "Explain this diff"));
            }
            other => panic!("expected the chat, got {:?}", other),
        }
        assert!(app.ai_job.is_some(), "a request was fired");
    }

    #[test]
    fn triage_log_reads_the_selected_file_and_opens_chat() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("app.log"), "INFO ok\nERROR boom\n").unwrap();
        let p = dir.path().to_path_buf();
        let config = mock_ai_config();
        let mut app = App::new(p.clone(), p, config).unwrap();
        app.ai_ready = Some(true);
        if let Some(t) = app.active_file_tabs_mut() {
            let pane = t.active_mut();
            let i = pane.entries.iter().position(|e| e.name == "app.log").unwrap();
            pane.cursor = i;
        }
        app.triage_log();
        match &app.popup {
            Popup::AiChat { log, pending, skin, .. } => {
                assert!(*pending);
                assert!(log.iter().any(|m| m.user && m.text.contains("app.log")), "names the log: {:?}", log);
                // 会話の題名は開いた操作の名前になる。`simple` は、ローカルのモデルが答えることを表す。
                assert_eq!(skin.title, "Triage this log");
                assert!(skin.simple, "the local model answers, so the window wears AI - simple");
            }
            other => panic!("expected the chat, got {:?}", other),
        }
    }

    /// 続けて質問したときに、過去のやり取りも送られることを確かめる。失敗すると、AI は前の話を知らずに答える。
    /// 送信には接続先が要るため、渡す直前の `chat_prior` を調べる。モデルに届くことは `cian-ai` の試験が確かめる。
    #[test]
    fn a_follow_up_takes_the_conversation_with_it() {
        let (_d, mut app) = app_with(&["a.txt"]);
        app.start_ai_chat(
            ChatMode::Ai,
            vec![
                ChatMsg::you("what is in this folder"),
                ChatMsg::ai("one text file"),
            ],
            false,
        );
        for c in "and the size?".chars() {
            app.handle_key(key(c)).unwrap();
        }
        app.handle_key(code(KeyCode::Enter)).unwrap();
        let carried: Vec<&str> = app.chat_prior.iter().map(|t| t.text.as_str()).collect();
        assert_eq!(
            carried,
            ["what is in this folder", "one text file"],
            "both earlier turns went along",
        );
        assert!(
            app.chat_prior.iter().all(|t| t.text != "and the size?"),
            "and the question itself did not go twice",
        );
        assert!(app.chat_prior[0].user, "who said what came too");
        assert!(!app.chat_prior[1].user);

        // 新しい会話は、前の会話のやり取りを引き継がない。AI が未設定で送れない場合は、`chat_prior` に残っている。
        app.start_ai_chat(ChatMode::Ai, vec![], false);
        assert!(app.chat_prior.is_empty(), "a fresh chat starts with no memory");
    }

    /// ウィンドウ版が保存した会話の履歴を、端末版で読めることを確かめる。失敗すると、前に訊いた内容を探せない。
    /// 試験の文字列は、ウィンドウ版が実際に書き出す形式と同じものを使う。
    #[test]
    fn a_conversation_the_window_wrote_reads_here() {
        let written = r#"[{"mode":"Ai","skin":{"title":"チャット","simple":true},"log":[{"user":true,"text":"一手目"},{"user":false,"text":"[mock] 一手目"}]}]"#;
        let all: Vec<crate::ai::StoredChat> = serde_json::from_str(written).unwrap();
        assert_eq!(all.len(), 1);
        assert_eq!(all[0].mode(), ChatMode::Ai, "the backend came across");
        assert_eq!(all[0].skin().title, "チャット", "and the window's title");
        assert_eq!(all[0].log().len(), 2);
        assert_eq!(App::ai_history_title(all[0].log()), "一手目", "the picker names it");
    }

    /// 題名だけを表示した依頼でも、実際に送った本文が次の質問に付くことを確かめる。
    /// 失敗すると、AI にはファイル名だけが届き、ログの中身を知らずに答える。
    #[test]
    fn a_seeded_chat_carries_the_payload_and_not_its_label() {
        let (_d, mut app) = app_with(&["a.txt"]);
        app.start_ai_chat(
            ChatMode::Ai,
            vec![ChatMsg::you_sending("Triage the log: access.log", "ERROR 500\nERROR 500\n")],
            false,
        );
        for c in "why twice?".chars() {
            app.handle_key(key(c)).unwrap();
        }
        app.handle_key(code(KeyCode::Enter)).unwrap();
        assert_eq!(
            app.chat_prior.iter().map(|t| t.text.as_str()).collect::<Vec<_>>(),
            ["ERROR 500\nERROR 500\n"],
            "the log went, not its name",
        );
    }

    /// 会話の上に開いた報告を閉じると、会話に戻ることを確かめる。失敗すると、会話が閉じてファイルのペインに戻る。
    #[test]
    fn a_report_raised_over_the_chat_gives_the_chat_back() {
        let (_d, mut app) = app_with(&["a.txt"]);
        app.start_ai_chat(ChatMode::Ai, vec![ChatMsg::you("a question")], false);
        let chat = std::mem::replace(&mut app.popup, Popup::None);
        app.popup = Popup::Report {
            title: " what RAG retrieved ".into(),
            lines: (0..40).map(|i| format!("line {i}")).collect(),
            scroll: 0,
            back: Box::new(chat),
        };
        // 報告はマニュアルと同じキーでスクロールする。
        app.handle_key(key('j')).unwrap();
        app.handle_key(key('d')).unwrap();
        let Popup::Report { scroll, .. } = &app.popup else { panic!("expected the report") };
        assert_eq!(*scroll, 11);
        // Esc で元の会話に戻る。
        app.handle_key(code(KeyCode::Esc)).unwrap();
        match &app.popup {
            Popup::AiChat { log, .. } => assert!(log[0].text.contains("a question")),
            other => panic!("expected the chat back, got {:?}", other),
        }
    }

    #[test]
    fn pasted_images_ride_along_with_a_chat_turn_only() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().to_path_buf();
        let config = mock_ai_config();
        let mut app = App::new(p.clone(), p, config).unwrap();
        app.ai_ready = Some(true);

        // コマンドの依頼には画像を付ける画面が無いため、貼り付けた画像を使わずに残す。
        app.chat_attachments.push(std::path::PathBuf::from("/tmp/shot.png"));
        app.ai_request(AiPurpose::ShellCommand { description: "usr".into() }, "sys".into(), "usr".into());
        assert_eq!(app.chat_attachments.len(), 1, "a shell-command request keeps the image");

        // 会話の依頼は画像を取り出す。同じ画像を2回送らないためである。
        app.ai_job = None;
        app.ai_request(AiPurpose::Chat, "sys".into(), "usr".into());
        assert!(app.chat_attachments.is_empty(), "the chat turn took the image");

        // 新しい会話を始めると、前の会話に貼り付けた画像を消す。
        app.chat_attachments.push(std::path::PathBuf::from("/tmp/shot.png"));
        app.start_ai_chat(ChatMode::Ai, Vec::new(), false);
        assert!(app.chat_attachments.is_empty(), "a new chat starts empty");
    }

    /// 会話のコピーが、選択した行を使い、選択が無ければ最後の答えを使うことを確かめる。
    /// コピーした文字列は OS のクリップボードにしか入らないため、空の側だけが断られることで見分ける。
    #[test]
    fn ai_chat_copy_uses_selection_then_last_reply() {
        let (_d, mut app) = app_with(&["a.txt"]);
        app.clipboard = None; // 開発者のクリップボードを書き換えない。
        // 行の一覧は、描画が作るものと同じ形で入れる。1行目だけを空にする。
        app.ai_lines = vec!["one".into(), "".into(), "three".into()];
        let chat = |sel: Option<(usize, usize)>, replies: [&str; 2]| Popup::AiChat {
            input: String::new(),
            log: vec![ChatMsg::ai(replies[0]), ChatMsg::you("hi"), ChatMsg::ai(replies[1])],
            scroll: 0,
            pending: false,
            sel,
            mode: ChatMode::Ai,
            skin: ChatSkin::of(ChatMode::Ai),
        };
        for (sel, replies, said, why) in [
            (Some((1, 1)), ["first", "last"], "nothing to copy", "the selected line is empty"),
            (Some((0, 1)), ["", ""], "copied", "the selected lines have text"),
            (Some((2, 1)), ["", ""], "copied", "selected upwards"),
            (None, ["first", ""], "nothing to copy", "the last reply is empty"),
            (None, ["", "the answer\nline two"], "copied", "the last reply has text"),
        ] {
            app.popup = chat(sel, replies);
            app.copy_ai_text();
            assert_eq!(app.message.as_deref(), Some(said), "{why}");
            if said == "copied" {
                assert!(matches!(app.popup, Popup::AiChat { sel: None, .. }), "selection cleared");
            }
        }
    }

    #[test]
    fn clean_ai_command_strips_fences_and_prose() {
        assert_eq!(clean_ai_command("ls -la"), "ls -la");
        assert_eq!(clean_ai_command("```sh\nls -la\n```"), "ls -la");
        assert_eq!(clean_ai_command("`git status`"), "git status");
        assert_eq!(clean_ai_command("\n\n  find . -name '*.log'  \n"), "find . -name '*.log'");
    }

    #[test]
    fn truncate_text_for_ai_caps_and_handles_one_long_line() {
        let short = "a\nb\nc\n";
        assert_eq!(truncate_text_for_ai(short, 1000), short, "short text is unchanged");
        // 上限より長い1行は、文字の境目で切る。
        let long = "x".repeat(5000);
        let out = truncate_text_for_ai(&long, 100);
        assert!(out.contains("truncated"), "marks the cut: {out:?}");
        let kept = |out: &str| out.split("\n[").next().unwrap().to_string();
        assert_eq!(kept(&out), "x".repeat(100), "cut at the limit");
        // 日本語でも、1文字の途中では切らない。
        let multi = "あ".repeat(2000);
        let out = truncate_text_for_ai(&multi, 100);
        assert!(out.contains("truncated"), "marks the cut: {out:?}");
        assert_eq!(kept(&out), "あ".repeat(33), "3 bytes each, so 99 of the 100");
    }

    #[test]
    fn clean_ai_commit_message_strips_a_wrapping_fence() {
        assert_eq!(clean_ai_commit_message("feat: add x\n\n- why"), "feat: add x\n\n- why");
        assert_eq!(clean_ai_commit_message("```\nfix: bug\n```"), "fix: bug");
        assert_eq!(clean_ai_commit_message("\n\n  chore: tidy  \n\n"), "chore: tidy");
    }

    #[test]
    fn truncate_diff_for_ai_caps_on_a_line_boundary() {
        let big = "line one\nline two\nline three\n".repeat(100);
        let out = truncate_diff_for_ai(&big, 40);
        assert!(out.len() < big.len());
        assert!(out.contains("truncated"), "marks the cut: {out:?}");
        // 切った印の前には、途中で切れた行を残さない。
        let kept = out.split("\n[").next().unwrap();
        assert!(kept.starts_with("line one\n") && kept.len() <= 40, "within the limit: {kept:?}");
        assert!(kept.lines().all(|l| big.lines().any(|b| b == l)), "whole lines only: {kept:?}");
    }

    /// コミットメッセージの流れを、使い捨てのリポジトリで確かめる。下書き・編集・コミットの順に行う。
    /// 失敗すると、編集した文がコミットに入らないか、ステージが残る。
    #[test]
    fn ai_commit_message_flow_drafts_edits_and_commits() {
        if !have_python() {
            eprintln!("no python3; skipping");
            return;
        }
        let Some((_d, dir)) = git_repo(&[]) else {
            eprintln!("no git; skipping");
            return;
        };
        std::fs::write(dir.join("a.txt"), "hello\n").unwrap();
        cian_core::git::stage(&dir, &[dir.join("a.txt")]).unwrap();

        let config = mock_ai_config();
        let mut app = App::new(dir.clone(), dir.clone(), config).unwrap();
        app.ai_ready = Some(true); // AI の接続の検査は別のスレッドで動くため、模擬の AI を使える状態にしておく

        app.start_ai_commit_message();
        let start = Instant::now();
        while app.ai_job.is_some() && start.elapsed() < Duration::from_secs(10) {
            app.poll_ai_job();
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(matches!(app.popup, Popup::CommitMessage { .. }), "draft popup, got {:?}", app.popup);

        // `e` で編集に入り、下書きを消して別の文を入力する。
        app.handle_key(key('e')).unwrap();
        if let Popup::CommitMessage { buffer, .. } = &mut app.popup {
            buffer.clear();
        }
        for c in "add a.txt".chars() {
            app.handle_key(key(c)).unwrap();
        }
        app.handle_key(code(KeyCode::Esc)).unwrap(); // 編集を終える
        app.handle_key(code(KeyCode::Enter)).unwrap(); // コミットする

        assert!(matches!(app.popup, Popup::None), "committed, popup closed: {:?}", app.popup);
        assert_eq!(cian_core::git::staged_diff(&dir).as_deref(), Some(""), "stage is clean");
        let log = std::process::Command::new("git").arg("-C").arg(&dir).args(["log", "-1", "--pretty=%s"]).output().unwrap();
        assert_eq!(String::from_utf8_lossy(&log.stdout).trim(), "add a.txt");
    }

    #[test]
    fn ai_shell_command_flow_yields_a_confirm_popup() {
        if !have_python() {
            eprintln!("no python3; skipping");
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().to_path_buf();
        let config = mock_ai_config();
        let mut app = App::new(p.clone(), p, config).unwrap();

        app.start_ai_shell_cmd("compress the logs");
        // 別スレッドの返事を待つ。模擬の AI は、依頼の文をコマンドとして返す。
        let start = Instant::now();
        while app.ai_job.is_some() && start.elapsed() < Duration::from_secs(10) {
            app.poll_ai_job();
            std::thread::sleep(Duration::from_millis(5));
        }
        match &app.popup {
            Popup::AiShellConfirm { command, .. } => {
                assert!(command.contains("compress the logs"), "got {command:?}");
            }
            other => panic!("expected the command-confirm popup, got {:?}", other),
        }
    }

    #[test]
    fn ai_chat_is_silent_without_config() {
        let (_d, mut app) = app_with(&["a.txt"]);
        assert!(app.ai.is_none());
        app.open_ai_chat();
        assert!(matches!(app.popup, Popup::None), "no chat without cian.ai config");
        assert!(app.message.as_deref().unwrap_or("").contains("not configured"));
    }

    #[test]
    fn ai_history_archives_reopens_and_forgets() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().to_path_buf();
        let mut app = App::new(p.clone(), p, en_config()).unwrap();

        // 答えのある会話を開いた状態にする。
        app.popup = Popup::AiChat {
            input: String::new(),
            log: vec![
                ChatMsg::you("first question"),
                ChatMsg::ai("an answer"),
            ],
            scroll: 0,
            pending: false,
            sel: None,
            mode: ChatMode::Ai,
            skin: ChatSkin::of(ChatMode::Ai),
        };
        app.open_ai_history();
        assert!(matches!(app.popup, Popup::AiHistory { .. }), "history picker opens");
        assert_eq!(app.ai_history.len(), 1, "current conversation archived");
        assert_eq!(app.ai_history[0].mode(), ChatMode::Ai, "backend remembered");
        assert_eq!(App::ai_history_title(app.ai_history[0].log()), "first question");

        // 開き直すと答える AI の種類も戻り、続きの質問も同じ AI に送られる。
        app.load_ai_conversation(0);
        assert!(matches!(app.popup, Popup::AiChat { mode: ChatMode::Ai, .. }), "mode restored");
        app.open_ai_history();
        assert_eq!(app.ai_history.len(), 1, "identical snapshot deduped");

        // 答えの無い会話は、履歴に保存しない。
        app.popup = Popup::AiChat {
            input: String::new(),
            log: vec![ChatMsg::you("unanswered")],
            scroll: 0,
            pending: true,
            sel: None,
            mode: ChatMode::Ai,
            skin: ChatSkin::of(ChatMode::Ai),
        };
        app.archive_current_ai_chat();
        assert_eq!(app.ai_history.len(), 1, "answerless chat not archived");

        // 開き直してから、履歴から削除する。
        app.load_ai_conversation(0);
        assert!(matches!(app.popup, Popup::AiChat { .. }), "conversation reopened");
        app.popup = Popup::AiHistory { cursor: 0 };
        app.delete_ai_conversation(0);
        assert!(app.ai_history.is_empty(), "conversation forgotten");
    }

    #[test]
    fn ai_is_one_word_with_arguments_and_is_absent_when_unconfigured() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().to_path_buf();

        // AI が未設定の場合は、パレットに AI の項目を出さず、入力すると理由を表示する。
        let mut app = App::new(p.clone(), p.clone(), en_config()).unwrap();
        app.start_command_palette();
        match &app.popup {
            Popup::Palette { items, .. } => {
                assert!(
                    !items.iter().any(|i| i.label.starts_with(":ai")),
                    "no AI rows without cian.ai: {:?}",
                    items.iter().map(|i| i.label.clone()).collect::<Vec<_>>(),
                );
                assert!(items.len() > 20, "the rest of the palette is still there");
            }
            other => panic!("no palette: {other:?}"),
        }
        app.popup = Popup::None;
        app.command_buffer = "ai".into();
        app.run_command();
        let said = app.message.clone().unwrap_or_default();
        assert!(said.contains("not configured"), "says why: {said:?}");

        // AI を設定した場合を調べる。模擬の AI は接続せずに答えるため、ネットワークも python も要らない。
        let config = mock_ai_config();
        let mut app = App::new(p.clone(), p, config).unwrap();
        app.ai_ready = Some(true);

        app.start_command_palette();
        match &app.popup {
            Popup::Palette { items, .. } => {
                let ai: Vec<String> = items
                    .iter()
                    .map(|i| i.label.clone())
                    .filter(|l| l.starts_with(":ai"))
                    .collect();
                assert_eq!(ai, vec![":ai".to_string(), ":aicmd".to_string()], "two ways in, not six");
            }
            other => panic!("no palette: {other:?}"),
        }
        app.popup = Popup::None;

        // 質問は会話の入力欄に入るだけで、送信はしない。
        app.command_buffer = "ai なぜ動かない".into();
        app.run_command();
        match &app.popup {
            Popup::AiChat { input, log, .. } => {
                assert_eq!(input, "なぜ動かない", "the question is waiting on Enter");
                assert!(log.is_empty(), "and nothing has been sent yet");
            }
            other => panic!("`:ai <question>` did not open the chat: {other:?}"),
        }
        app.popup = Popup::None;

        // `:ai commit` はステージ済みの変更を使う操作のため、会話を開かずに理由を表示する。
        app.command_buffer = "ai commit".into();
        app.run_command();
        assert!(
            !matches!(app.popup, Popup::AiChat { .. }),
            "`:ai commit` is not a question",
        );
    }
