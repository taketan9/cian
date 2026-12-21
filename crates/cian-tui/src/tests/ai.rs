//! AI の会話・履歴・AI への指示の試験。

use super::*;

    #[test]
    fn ai_context_facts_are_folded_into_prompts() {
        let (_d, mut app) = app_with(&["a.txt"]);
        // No facts configured → no context block.
        assert!(app.ai_context_block().is_empty());

        // Global facts from cian.ai_context appear as bullet points.
        app.config.ai_context = vec!["The panes browse RHEL 8.".into(), "Prefer POSIX sh.".into()];
        let block = app.ai_context_block();
        assert!(block.contains("Context about the user's environment"));
        assert!(block.contains("- The panes browse RHEL 8."));
        assert!(block.contains("- Prefer POSIX sh."));
    }

    /// A long prompt stays readable. The chat's input drew one row per typed
    /// line and let a long one run off the right-hand edge; the AI-command
    /// dialog sized its box from the unwrapped text and cut the rest off the
    /// bottom. A prompt you cannot read back is one you cannot correct.
    #[test]
    fn a_long_prompt_is_visible_in_full() {
        let long: String = (0..24).map(|i| format!("word{i:02} ")).collect();
        assert!(long.len() > 150, "longer than any dialog is wide");

        // The chat.
        let (_d, mut app) = app_with(&["a.txt"]);
        app.start_ai_chat(ChatMode::Ai, vec![], false);
        for c in long.chars() {
            app.handle_key(key(c)).unwrap();
        }
        let screen = render(&mut app, 100, 30).join("\n");
        assert!(screen.contains("word00"), "the start is there:\n{screen}");
        assert!(screen.contains("word23"), "and so is the end — where the caret is");

        // The AI-command dialog.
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

    /// The AI's answer wraps too. `extra_rows` only ever applied to the text
    /// input, so a long command came back, wrapped onto a second row, and the
    /// box had no room for it — the tail was simply gone.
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
        let have_py = std::process::Command::new("python3")
            .arg("--version")
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false);
        if !have_py {
            eprintln!("no python3; skipping");
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().to_path_buf();
        let mut config = en_config();
        config.ai = Some(cian_lua::AiOptions {
            python: "python3".into(),
            auth_mode: "mock".into(),
            ..Default::default()
        });
        let mut app = App::new(p.clone(), p, config).unwrap();
        assert!(app.ai.is_some(), "AI configured");
        app.ai_ready = Some(true); // the probe is async; treat mock as ready

        app.open_ai_chat();
        assert!(matches!(app.popup, Popup::AiChat { .. }), "chat opened (mock is available)");
        if let Popup::AiChat { input, .. } = &mut app.popup {
            *input = "hello".into();
        }
        app.send_ai_message();
        // Wait for the worker's reply.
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
        let mut config = en_config();
        config.ai = Some(cian_lua::AiOptions {
            python: "python3".into(),
            auth_mode: "mock".into(),
            ..Default::default()
        });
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
        let mut config = en_config();
        config.ai = Some(cian_lua::AiOptions {
            python: "python3".into(),
            auth_mode: "mock".into(),
            ..Default::default()
        });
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
                // The window is named for the action that opened it, and says
                // the local model is answering — not crmaine.
                assert_eq!(skin.title, "Triage this log");
                assert!(skin.simple, "the local model answers, so the window wears AI - simple");
            }
            other => panic!("expected the chat, got {:?}", other),
        }
    }

    /// A follow-up carries the conversation it is a follow-up to.
    ///
    /// **It did not.** `cian_ai::chat` sent `[system, user]`, so the exchanges
    /// on screen were unrelated questions to something that had heard none of
    /// them — a transcript, not a conversation, and indistinguishable from one
    /// by looking. Checked at the hand-off (`chat_prior`) because the send
    /// itself needs an endpoint; that the hand-off then reaches the model is
    /// `cian-ai`'s `the_conversation_so_far_reaches_the_helper`.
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

        // And a new conversation does not inherit the old one's turns. It can
        // still be sitting there: the send above found no AI configured and
        // returned before taking it.
        app.start_ai_chat(ChatMode::Ai, vec![], false);
        assert!(app.chat_prior.is_empty(), "a fresh chat starts with no memory");
    }

    /// The window build's history file opens in the terminal build.
    ///
    /// **Two stores would be the one place where "two programs wearing one
    /// name" actually hurts.** The reason to open a history is to find
    /// something you asked before, and "before" does not know which build you
    /// were in. So the bytes here are the bytes the window really wrote
 /// (driven at the real window), not a hand-made sample that
    /// agrees with this build by construction.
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

    /// A seeded chat carries what it really sent, not the label on screen.
    ///
    /// `:ailog` shows `Triage the log: access.log` and sends the log. Once the
    /// conversation started being carried, a follow-up was handing the model a
    /// sentence naming a file it had never been shown — the same bug as before
    /// in a narrower place, and the transcript looked right in both.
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

    /// The retrieval trace is read *about* a conversation, so closing it must
    /// put that conversation back rather than dump the user in the file pane.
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
        // It scrolls like the manual…
        app.handle_key(key('j')).unwrap();
        app.handle_key(key('d')).unwrap();
        let Popup::Report { scroll, .. } = &app.popup else { panic!("expected the report") };
        assert_eq!(*scroll, 11);
        // …and Esc lands back in the conversation it explains.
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
        let mut config = en_config();
        config.ai = Some(cian_lua::AiOptions {
            python: "python3".into(),
            auth_mode: "mock".into(),
            ..Default::default()
        });
        let mut app = App::new(p.clone(), p, config).unwrap();
        app.ai_ready = Some(true);

        // A structured purpose parses its reply and has no attachment UI, so it
        // must leave a pending image alone rather than consuming it.
        app.chat_attachments.push(std::path::PathBuf::from("/tmp/shot.png"));
        app.ai_request(AiPurpose::ShellCommand { description: "usr".into() }, "sys".into(), "usr".into());
        assert_eq!(app.chat_attachments.len(), 1, "a shell-command request keeps the image");

        // A chat turn takes them, so the same image isn't sent twice.
        app.ai_job = None;
        app.ai_request(AiPurpose::Chat, "sys".into(), "usr".into());
        assert!(app.chat_attachments.is_empty(), "the chat turn took the image");

        // Starting a fresh conversation drops anything pasted for the old one.
        app.chat_attachments.push(std::path::PathBuf::from("/tmp/shot.png"));
        app.start_ai_chat(ChatMode::Ai, Vec::new(), false);
        assert!(app.chat_attachments.is_empty(), "a new chat starts empty");
    }

    #[test]
    fn ai_chat_copy_uses_selection_then_last_reply() {
        let (_d, mut app) = app_with(&["a.txt"]);
        app.popup = Popup::AiChat {
            input: String::new(),
            log: vec![
                ChatMsg::you("hi"),
                ChatMsg::ai("the answer\nline two"),
            ],
            scroll: 0,
            pending: false,
            sel: Some((0, 1)),
            mode: ChatMode::Ai,
            skin: ChatSkin::of(ChatMode::Ai),
        };
        // A selection copies those flat lines (as the draw would have populated).
        app.ai_lines = vec!["one".into(), "two".into(), "three".into()];
        app.copy_ai_text();
        assert_eq!(app.message.as_deref(), Some("copied"));
        assert!(matches!(app.popup, Popup::AiChat { sel: None, .. }), "selection cleared");

        // With no selection, it copies the last assistant reply.
        app.copy_ai_text();
        assert_eq!(app.message.as_deref(), Some("copied"));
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
        // A single line longer than the cap is cut on a char boundary.
        let long = "x".repeat(5000);
        let out = truncate_text_for_ai(&long, 100);
        assert!(out.len() < long.len() && out.contains("truncated"));
        // Multibyte: cutting must not split a char.
        let multi = "あ".repeat(2000);
        let out = truncate_text_for_ai(&multi, 100);
        assert!(out.starts_with("あ") && out.contains("truncated"));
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
        // Only whole lines are kept before the marker.
        let before_marker = out.split("\n\n[").next().unwrap();
        assert!(before_marker.split('\n').all(|l| l.is_empty() || big.contains(l)));
    }

    /// The whole commit-message flow with a throwaway repo: draft (mock), edit,
    /// and commit — then the message is in the log and the stage is clean.
    #[test]
    fn ai_commit_message_flow_drafts_edits_and_commits() {
        let have_py = std::process::Command::new("python3")
            .arg("--version")
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false);
        if !have_py {
            eprintln!("no python3; skipping");
            return;
        }
        let d = tempfile::tempdir().unwrap();
        let dir = std::fs::canonicalize(d.path()).unwrap();
        let git_ok = std::process::Command::new("git")
            .arg("-C").arg(&dir).args(["init", "-q"]).status()
            .map(|s| s.success()).unwrap_or(false);
        if !git_ok {
            eprintln!("no git; skipping");
            return;
        }
        for kv in [["user.email", "t@example.com"], ["user.name", "Test"]] {
            let _ = std::process::Command::new("git").arg("-C").arg(&dir).args(["config", kv[0], kv[1]]).status();
        }
        std::fs::write(dir.join("a.txt"), "hello\n").unwrap();
        cian_core::git::stage(&dir, &[dir.join("a.txt")]).unwrap();

        let mut config = en_config();
        config.ai = Some(cian_lua::AiOptions {
            python: "python3".into(),
            auth_mode: "mock".into(),
            ..Default::default()
        });
        let mut app = App::new(dir.clone(), dir.clone(), config).unwrap();
        app.ai_ready = Some(true); // the probe is async; treat mock as ready

        app.start_ai_commit_message();
        let start = Instant::now();
        while app.ai_job.is_some() && start.elapsed() < Duration::from_secs(10) {
            app.poll_ai_job();
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(matches!(app.popup, Popup::CommitMessage { .. }), "draft popup, got {:?}", app.popup);

        // Replace the drafted text with our own: e → edit, clear, type.
        app.handle_key(key('e')).unwrap();
        if let Popup::CommitMessage { buffer, .. } = &mut app.popup {
            buffer.clear();
        }
        for c in "add a.txt".chars() {
            app.handle_key(key(c)).unwrap();
        }
        app.handle_key(code(KeyCode::Esc)).unwrap(); // leave edit mode
        app.handle_key(code(KeyCode::Enter)).unwrap(); // commit

        assert!(matches!(app.popup, Popup::None), "committed, popup closed: {:?}", app.popup);
        assert_eq!(cian_core::git::staged_diff(&dir).as_deref(), Some(""), "stage is clean");
        let log = std::process::Command::new("git").arg("-C").arg(&dir).args(["log", "-1", "--pretty=%s"]).output().unwrap();
        assert_eq!(String::from_utf8_lossy(&log.stdout).trim(), "add a.txt");
    }

    #[test]
    fn ai_shell_command_flow_yields_a_confirm_popup() {
        let have_py = std::process::Command::new("python3")
            .arg("--version")
            .output()
            .map(|o| o.status.success())
            .unwrap_or(false);
        if !have_py {
            eprintln!("no python3; skipping");
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().to_path_buf();
        let mut config = en_config();
        config.ai = Some(cian_lua::AiOptions {
            python: "python3".into(),
            auth_mode: "mock".into(),
            ..Default::default()
        });
        let mut app = App::new(p.clone(), p, config).unwrap();

        app.start_ai_shell_cmd("compress the logs");
        // Wait for the worker; the mock echoes the request as the "command".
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

        // A RAG chat with an answer in it.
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

        // Reopening restores the backend, so a follow-up goes the same way.
        app.load_ai_conversation(0);
        assert!(matches!(app.popup, Popup::AiChat { mode: ChatMode::Ai, .. }), "mode restored");
        app.open_ai_history();
        assert_eq!(app.ai_history.len(), 1, "identical snapshot deduped");

        // A chat with no answer is not worth archiving.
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

        // Reopen, then forget it.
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

        // Unconfigured: nothing AI in the palette, and typing it says why.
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

        // Configured (mock answers offline, so no network and no python call
        // is needed to see which way the verb went).
        let mut config = en_config();
        config.ai = Some(cian_lua::AiOptions {
            python: "python3".into(),
            auth_mode: "mock".into(),
            ..Default::default()
        });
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

        // A question is typed into the chat, not sent.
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

        // `:ai commit` is the old `:aicommit`: it needs staged changes, and
        // says so here rather than opening a chat.
        app.command_buffer = "ai commit".into();
        app.run_command();
        assert!(
            !matches!(app.popup, Popup::AiChat { .. }),
            "`:ai commit` is not a question",
        );
    }
