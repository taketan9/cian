//! AI を使う操作を `App` に足す。会話・コマンドの提案・コミットメッセージの下書き・エラーや差分の説明である。
//! 重複ファイルの検査と名前の変更も置く。AI の結果と同じく、利用者が一覧を確認してから実行する操作のためである。

use super::*;

/// 保存した会話の型。2つの前端が同じ `ai_history.json` を読み書きするため、定義は `cian-core` だけに置く。
pub(crate) use cian_core::chatlog::Stored as StoredChat;

/// 保存した会話の履歴を新しい順に読み込む。設定と同じ場所（exe の隣を優先）から読む。
pub(crate) fn restore_ai_history() -> Vec<StoredChat> {
    cian_core::chatlog::load(cian_lua::config_read_path("ai_history.json").as_deref())
}

/// 保存した会話のうち、端末版だけが使う情報を取り出す。続きの質問に答える AI とダイアログの題名である。
pub(crate) trait StoredChatExt {
    fn made(mode: ChatMode, skin: ChatSkin, log: Vec<ChatMsg>) -> Self;
    fn mode(&self) -> ChatMode;
    fn log(&self) -> &[ChatMsg];
    fn skin(&self) -> ChatSkin;
}

impl StoredChatExt for StoredChat {
    fn made(mode: ChatMode, skin: ChatSkin, log: Vec<ChatMsg>) -> Self {
        StoredChat { mode: mode.stored().to_string(), skin: Some(skin), log }
    }
    /// 続きの質問に答える AI を返す。使用中のビルドが知らない名前は、ローカルのモデルとして読む。
    /// 読み込みを断ると、過去の会話を読み返せなくなるためである。
    fn mode(&self) -> ChatMode {
        ChatMode::from_stored(&self.mode)
    }
    fn log(&self) -> &[ChatMsg] {
        &self.log
    }
    /// ダイアログの見た目を返す。見た目の記録が無い会話には、AI の種類ごとの既定を使う。
    fn skin(&self) -> ChatSkin {
        self.skin.clone().unwrap_or_else(|| ChatSkin::of(self.mode()))
    }
}

/// ファイルの末尾から最大 `max_bytes` バイトを文字列で読む。ログは末尾に新しい内容があるためである。
/// 途中で切れた最初の行は除く。モデルが行の断片を1件の記録として読むためである。
fn read_tail(path: &std::path::Path, max_bytes: u64) -> String {
    use std::io::{Read, Seek, SeekFrom};
    let Ok(mut f) = std::fs::File::open(path) else { return String::new() };
    let len = f.metadata().map(|m| m.len()).unwrap_or(0);
    let start = len.saturating_sub(max_bytes);
    let _ = f.seek(SeekFrom::Start(start));
    let mut buf = Vec::new();
    let _ = f.read_to_end(&mut buf);
    let s = String::from_utf8_lossy(&buf).into_owned();
    if start > 0 {
        if let Some(nl) = s.find('\n') {
            return s[nl + 1..].to_string();
        }
    }
    s
}

/// 会話の指示文の先頭に付ける、AI の名乗りを返す。名前はメニューと会話の表示に合わせて「AI - simple」とする。
fn persona() -> &'static str {
    "あなたはこの二画面ファイラ／ターミナル「cian」に組み込まれた AI アシスタントです。\
     あなたの名前は「AI - simple」。自分を指すときは常に一人称「私」を使い、\
     名前を尋ねられたら「私は cian の AI - simple です」と名乗ってください。\
     (Your name is \"AI - simple\", the local model built into cian; \
     always refer to yourself as「私」.)"
}

/// ビューアの選択範囲を文字列で返す。選択が無い場合は、コピーのキーと同じくファイル全体を返す。
fn viewer_selection_text(p: &Popup) -> Option<String> {
    let Popup::Viewer { view, line, col, visual, anchor, .. } = p else { return None };
    let lines = &view.lines;
    if lines.is_empty() {
        return None;
    }
    let text = match visual {
        None => lines.join("\n"),
        Some(ViewVisual::Line) => {
            let (a, b) = (anchor.0.min(*line), anchor.0.max(*line).min(lines.len() - 1));
            lines[a..=b].join("\n")
        }
        Some(ViewVisual::Char) => {
            let (s, e) = order_pos((anchor.0, anchor.1), (*line, *col));
            viewer_charwise(lines, s, e)
        }
        Some(ViewVisual::Block) => {
            let b = cian_core::textops::Block::between(lines, *anchor, (*line, *col));
            cian_core::textops::block_text(lines, b).join("\n")
        }
    };
    Some(text).filter(|t| !t.trim().is_empty())
}

impl App {
    /// AI を使えるかを返す。裏で調べた結果（[`Self::spawn_ai_probe`]）を読むだけで、結果が届くまでは `false` を返す。
    /// python の `--check` は数秒かかり、待つと右クリックメニューを開く間に画面が止まるためである。
    pub(crate) fn ai_ready(&mut self) -> bool {
        let Some(cfg) = self.ai.as_ref() else { return false };
        // 接続先が空の場合は未設定として扱う。既定の接続先は無く、呼び出すと原因の分かりにくい接続エラーになる。
        // mock モードは接続せずに答えるため、接続先が無くても通す。
        if cfg.auth_mode != "mock"
            && cfg.endpoint.trim().is_empty()
            && cfg.api_base_url.trim().is_empty()
        {
            return false;
        }
        self.ai_ready.unwrap_or(false)
    }

    /// AI を使えるかの検査を別スレッドで始める。起動時と `:reload` の後に呼ぶ。
    /// 結果は [`Self::poll_ai_probe`] が受け取る。
    pub(crate) fn spawn_ai_probe(&mut self) {
        self.ai_ready = None;
        self.ai_probe = None;
        let Some(cfg) = self.ai.clone() else { return };
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _ = tx.send(cian_ai::available(&cfg));
        });
        self.ai_probe = Some(rx);
    }

    /// AI の検査の結果が届いていれば記録する。状態が変わった場合は true を返す。
    pub(crate) fn poll_ai_probe(&mut self) -> bool {
        let Some(rx) = &self.ai_probe else { return false };
        match rx.try_recv() {
            Ok(ready) => {
                self.ai_ready = Some(ready);
                self.ai_probe = None;
                true
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => false,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                self.ai_ready = Some(false);
                self.ai_probe = None;
                true
            }
        }
    }

    /// 起動中の表示を出す間は true を返す。起動から1.2秒間と、AI の検査が終わるまでである。
    /// 検査が返らなくても表示が残り続けないように、6秒で打ち切る。
    pub(crate) fn is_starting_up(&self) -> bool {
        let e = self.startup_at.elapsed();
        e < std::time::Duration::from_secs(6)
            && (self.ai_probe.is_some() || e < std::time::Duration::from_millis(1200))
    }

    /// AI の設定があるかを返す。無い場合は、init.lua に足す内容を画面に出す。
    fn ai_configured(&mut self) -> bool {
        if self.ai.is_some() {
            return true;
        }
        self.message = Some(tr(
            self.lang,
            "AI not configured. add cian.ai{ endpoint = \"…\" } to init.lua",
            "AI が未設定です。init.lua に cian.ai{ endpoint = \"…\" } を追加してください",
        )
        .into());
        false
    }

    /// AI の設定があり、応答もできるかを返す。できない場合は理由を画面に出す。
    fn ai_available(&mut self) -> bool {
        if !self.ai_configured() {
            return false;
        }
        if !self.ai_ready() {
            self.message = Some(tr(self.lang, "AI unavailable (python, packages, or sign-in)", "AI を利用できません（python・パッケージ・サインインのいずれかに問題があります）").into());
            return false;
        }
        true
    }

    pub(crate) fn open_ai_chat(&mut self) {
        if self.ai_ready_for_chat() {
            self.new_ai_chat();
        }
    }

    /// AI の会話を始められるかを返す。始められない場合は理由を画面に出す。
    /// `:ai` と `:ai <質問>` の両方が使い、質問を入力した後で未設定と分かる動きを防ぐ。
    pub(crate) fn ai_ready_for_chat(&mut self) -> bool {
        if !self.ai_configured() {
            return false;
        }
        if !self.ai_ready() {
            self.message = Some(
                tr(
                    self.lang,
                    "AI unavailable (python, packages, or sign-in). the feature is hidden",
                    "AI を利用できません（python・パッケージ・サインインのいずれかに問題があります）。機能は表示されません",
                )
                .into(),
            );
            return false;
        }
        true
    }

    /// AI - simple の空の会話を開く。メニューの「チャット」と、会話の中の `Ctrl+N` が呼ぶ。
    pub(crate) fn new_ai_chat(&mut self) {
        let skin = ChatSkin::simple(tr(self.lang, "Chat", "チャット"));
        self.start_ai_chat_as(ChatMode::Ai, skin, Vec::new(), false);
    }

    /// `:ai` の後に書いた質問を入力欄に入れて、会話を開く。
    /// 質問は送信しない。端末の外へ出る内容を、利用者が Enter の前に読み返せるようにするためである。
    pub(crate) fn new_ai_chat_with(&mut self, question: &str) {
        self.new_ai_chat();
        if let Popup::AiChat { input, .. } = &mut self.popup {
            input.push_str(question);
        }
    }

    /// F3 ビューアで開いているファイルを要約し、返事を会話に出す。
    /// ファイルの本文を外部へ送るため、ビューアで専用のキーを押した場合だけ実行する。
    pub(crate) fn summarize_viewer(&mut self) {
        if !self.ai_configured() {
            return;
        }
        // ビューアから、ファイル名と復号した本文を取り出す。
        let (name, content) = if let Popup::Viewer { title, view, .. } = &self.popup {
            (title.clone(), view.lines.join("\n"))
        } else {
            return;
        };
        if content.trim().is_empty() {
            self.message = Some(tr(self.lang, "nothing to summarise", "要約する対象がありません").into());
            return;
        }
        if !self.ai_ready() {
            self.message = Some(tr(self.lang, "AI unavailable (python, packages, or sign-in)", "AI を利用できません（python・パッケージ・サインインのいずれかに問題があります）").into());
            return;
        }
        // 送る量に上限を置く。大きなファイルの全文を送ると、モデルのトークンの上限を超えるためである。
        let body = truncate_text_for_ai(&content, 24_000);
        let system = "You summarise a file's contents for a developer. Give a \
             short, plain-text summary: what it is, its purpose, and the key \
             points or structure. Be concise; no preamble, no markdown headings."
            .to_string();
        // 依頼を載せた会話を先に開く。返事をスクロール・選択・コピーでき、続けて質問できるようにするためである。
        self.start_ai_chat_as(
            ChatMode::Ai,
            ChatSkin::simple(tr(self.lang, "Summarize this file", "このファイルを要約")),
            vec![ChatMsg::you_sending(trf!(self.lang, "Summarise {}", "{} を要約", name), body.clone())],
            true,
        );
        self.ai_request(AiPurpose::Chat, system, body);
    }

    /// アクティブなシェルに見えているエラーを説明し、返事を会話に出す。
    /// 端末の表示内容を外部へ送るため、コマンドかメニューで選んだ場合だけ実行する。
    pub(crate) fn explain_shell_error(&mut self) {
        if !self.ai_configured() {
            return;
        }
        // アクティブなシェルの、画面に見えている文字を取り出す。
        let screen = self.shell.active_session().and_then(|s| {
            s.parser().lock().ok().map(|p| p.screen().contents())
        });
        let Some(screen) = screen else {
            self.message = Some(tr(self.lang, "no shell here", "ここにシェルがありません").into());
            return;
        };
        // 端末の画面の下を埋めている空行を除く。
        let text = screen.trim_end().to_string();
        if text.is_empty() {
            self.message = Some(tr(self.lang, "nothing on the shell to explain", "シェルに説明する内容がありません").into());
            return;
        }
        if !self.ai_ready() {
            self.message = Some(tr(self.lang, "AI unavailable (python, packages, or sign-in)", "AI を利用できません（python・パッケージ・サインインのいずれかに問題があります）").into());
            return;
        }
        let body = truncate_text_for_ai(&text, 8_000);
        let system = cian_core::aiprompt::shell_error(cian_core::aiprompt::os_name());
        self.start_ai_chat_as(
            ChatMode::Ai,
            ChatSkin::simple(tr(self.lang, "Explain the last error", "直近のエラーを説明")),
            vec![ChatMsg::you_sending(tr(self.lang, "Explain the last error", "直近のエラーを説明"), body.clone())],
            true,
        );
        self.ai_request(AiPurpose::Chat, system, body);
    }

    /// 表示中の差分（2つのファイルまたはフォルダの比較）を AI に説明させる。変更の内容と意図をまとめて答えさせる。
    /// 差分の文は、コピーと保存に使うものと同じである。
    pub(crate) fn explain_diff(&mut self) {
        if !self.ai_configured() {
            return;
        }
        let Some(text) = self.diff_as_text() else {
            self.message = Some(tr(self.lang, "no diff to explain", "説明する差分がありません").into());
            return;
        };
        if !self.ai_ready() {
            self.message = Some(tr(self.lang, "AI unavailable (python, packages, or sign-in)", "AI を利用できません（python・パッケージ・サインインのいずれかに問題があります）").into());
            return;
        }
        let body = truncate_diff_for_ai(&text, 8_000);
        let system = "You explain a diff between two files (or two folders) for a \
             developer. Summarize WHAT changed and, where you can tell, the \
             likely intent — grouped by theme, not line by line. Call out \
             anything risky: a removed check, a changed default, a probable \
             typo. Be concise; plain text, no markdown headings."
            .to_string();
        self.start_ai_chat_as(
            ChatMode::Ai,
            ChatSkin::simple(tr(self.lang, "Explain this diff", "この差分を説明")),
            vec![ChatMsg::you_sending(tr(self.lang, "Explain this diff", "この差分を説明"), body.clone())],
            true,
        );
        self.ai_request(AiPurpose::Chat, system, body);
    }

    /// 選んだファイルをログとして AI に調べさせる。末尾を送り、主なエラー・時系列・原因の候補・次の確認を答えさせる。
    pub(crate) fn triage_log(&mut self) {
        if !self.ai_configured() {
            return;
        }
        let picked = self
            .active_pane()
            .and_then(|p| p.selected())
            .filter(|e| !e.is_dir && !e.is_parent)
            .map(|e| (e.path.clone(), e.name.clone()));
        let Some((path, name)) = picked else {
            self.message = Some(tr(self.lang, "select a log file to triage", "調査するログファイルを選択してください").into());
            return;
        };
        if !self.ai_ready() {
            self.message = Some(tr(self.lang, "AI unavailable (python, packages, or sign-in)", "AI を利用できません（python・パッケージ・サインインのいずれかに問題があります）").into());
            return;
        }
        // ログは新しい記録が末尾にあるため、先頭ではなく末尾を読む。
        let tail = read_tail(&path, 16_000);
        if tail.trim().is_empty() {
            self.message = Some(tr(self.lang, "that file is empty", "そのファイルは空です").into());
            return;
        }
        let system = cian_core::aiprompt::LOG.to_string();
        self.start_ai_chat_as(
            ChatMode::Ai,
            ChatSkin::simple(tr(self.lang, "Triage this log", "このログを診断")),
            vec![ChatMsg::you_sending(trf!(self.lang, "Triage the log: {}", "ログを診断: {}", name), tail.clone())],
            true,
        );
        self.ai_request(AiPurpose::Chat, system, tail);
    }

    /// ビューアの選択範囲を AI に質問する。選択が無い場合はファイル全体を送る。質問は文章・コマンド・コードの3種類である。
    /// ビューアは閉じずに退避し、会話の後に戻す。未保存の編集が残っている場合があるためである。
    pub(crate) fn ai_over_viewer(&mut self, kind: AiOverText) {
        let Some(text) = self.viewer_return.as_deref().and_then(viewer_selection_text) else {
            self.message = Some(tr(self.lang, "nothing to ask about", "対象がありません").into());
            self.restore_viewer();
            return;
        };
        if !self.ai_ready() {
            self.message = Some(tr(self.lang, "AI unavailable (python, packages, or sign-in)", "AI を利用できません（python・パッケージ・サインインのいずれかに問題があります）").into());
            self.restore_viewer();
            return;
        }
        // モデルの入力の上限を超えないように、先頭だけを送る。先頭には何のファイルかが書かれている場合が多い。
        let text: String = text.chars().take(16_000).collect();
        let (system, title) = match kind {
            AiOverText::Writing => (
                "You are an editor. Improve the passage below: fix grammar and \
                 typos, tighten wording, and keep the author's voice and \
                 language (answer in the language it is written in). Give the \
                 rewritten text first, then a short list of what you changed \
                 and why. Do not invent facts.",
                tr(self.lang, "Improve this writing", "この文章を推敲"),
            ),
            AiOverText::Command => (
                "You help an operator on RHEL/AIX. If the text below is a shell \
                 command, explain what it does, flag anything destructive, and \
                 suggest a safer or shorter form. If it is a description of a \
                 task, write the command that does it and explain each part. \
                 Plain text, no markdown headings.",
                tr(self.lang, "Explain / write this command", "コマンドを説明・作成"),
            ),
            AiOverText::Code => (
                "You review code. For the excerpt below: point out bugs, \
                 error handling that is missing, and anything that will not do \
                 what it looks like it does — most important first. Then give \
                 the corrected code. Say so plainly if you find nothing wrong.",
                tr(self.lang, "Review and fix this code", "このコードを点検・修正"),
            ),
        };
        self.start_ai_chat_as(
            ChatMode::Ai,
            ChatSkin::simple(title),
            vec![ChatMsg::you_sending(title.to_string(), text.clone())],
            true,
        );
        self.ai_request(AiPurpose::Chat, system.to_string(), text);
    }

    /// シェルの表示が、エラーで終わったように見えるかを返す。終了コードを読めないため、末尾の6行をエラーの決まった文と比べる。
    /// 判定は説明を勧める表示にだけ使う。AI が未設定の場合は false を返す。
    pub(crate) fn shell_error_detected(&self) -> bool {
        if self.ai.is_none() {
            return false;
        }
        let Some(screen) = self
            .shell
            .active_session()
            .and_then(|s| s.parser().lock().ok().map(|p| p.screen().contents()))
        else {
            return false;
        };
        let tail: String = screen
            .lines()
            .rev()
            .filter(|l| !l.trim().is_empty())
            .take(6)
            .collect::<Vec<_>>()
            .join("\n")
            .to_lowercase();
        const SIGNS: [&str; 12] = [
            "command not found",
            "no such file or directory",
            "permission denied",
            "traceback (most recent call last)",
            "segmentation fault",
            "fatal:",
            "ora-0",
            "ora-1",
            "is not recognized as",
            "syntax error",
            "connection refused",
            "no such host",
        ];
        SIGNS.iter().any(|s| tail.contains(s))
    }

    /// モデルに渡す環境の情報を返す。init.lua の `cian.ai_context{...}` と、接続中の SSH サーバーの `notes` である。
    /// どちらも無い場合は空の文字列を返す。
    pub(crate) fn ai_context_block(&self) -> String {
        let mut facts: Vec<String> = self.config.ai_context.clone();
        // アクティブなシェルの接続先を設定のホストと照合し、記録してある OS・ミドルウェア・版を渡す。
        if let Some(host) = self.shell.active_title().and_then(|t| host_from_title(&t)) {
            for h in &self.config.ssh_hosts {
                if h.host == host || h.name == host {
                    if let Some(notes) = &h.notes {
                        facts.push(format!("The server '{}' ({}): {}", h.name, h.host, notes));
                    }
                }
            }
        }
        if facts.is_empty() {
            return String::new();
        }
        let mut s = String::from("Context about the user's environment you can rely on:\n");
        for f in &facts {
            s.push_str("- ");
            s.push_str(f);
            s.push('\n');
        }
        s
    }

    /// AI への依頼を別スレッドで送り、返事の使い道を記録する。同時に送る依頼は1つだけである。
    pub(crate) fn ai_request(&mut self, purpose: AiPurpose, system: String, user: String) {
        let Some(cfg) = self.ai.clone() else { return };
        // 環境の情報を先頭に付け、どの使い道の依頼にも渡す。
        let context = self.ai_context_block();
        let system = if context.is_empty() {
            system
        } else {
            format!("{}\n{}", context, system)
        };
        // 名乗りは会話にだけ付ける。ほかの使い道は返事をプログラムが読み取るため、名乗りの指示が入ると形式が崩れる。
        let system = if matches!(purpose, AiPurpose::Chat) {
            format!("{}\n{}", persona(), system)
        } else {
            system
        };
        if self.ai_job.is_some() {
            self.message = Some(tr(self.lang, "AI is busy", "AI は処理中です").into());
            return;
        }
        // 貼り付けた画像は会話にだけ付ける。ほかの使い道には、画像を添付する画面が無い。
        let images: Vec<String> = if matches!(purpose, AiPurpose::Chat) {
            std::mem::take(&mut self.chat_attachments)
                .iter()
                .map(|p| p.to_string_lossy().into_owned())
                .collect()
        } else {
            Vec::new()
        };
        // 会話の場合だけ過去のやり取りを付ける。ほかの使い道に付けると、返事が過去の答えの形式に引きずられる。
        let prior = if matches!(purpose, AiPurpose::Chat) {
            std::mem::take(&mut self.chat_prior)
        } else {
            self.chat_prior.clear();
            Vec::new()
        };
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let r = cian_ai::chat_with(&cfg, &system, &prior, &user, &images)
                .map_err(|e| e.to_string());
            let _ = tx.send(r);
        });
        self.ai_job = Some(AiJob { rx, purpose });
    }

    /// AI の種類ごとの既定の見た目で会話を開く。試験だけが使う。
    /// 本体は題名を付けて [`start_ai_chat_as`](Self::start_ai_chat_as) で開く。
    #[cfg(test)]
    pub(crate) fn start_ai_chat(&mut self, mode: ChatMode, log: Vec<ChatMsg>, pending: bool) {
        self.start_ai_chat_as(mode, ChatSkin::of(mode), log, pending);
    }

    /// 会話を開く。開く前に、答えのある今の会話を履歴へ移し、切り替えで失われないようにする。
    /// `skin` はダイアログの題名と、答える AI の表示を決める（[`ChatSkin`]）。
    pub(crate) fn start_ai_chat_as(
        &mut self,
        mode: ChatMode,
        skin: ChatSkin,
        log: Vec<ChatMsg>,
        pending: bool,
    ) {
        self.archive_current_ai_chat();
        // 前の会話の画像とやり取りを消し、新しい会話の依頼に混ざらないようにする。
        // AI が未設定か処理中で送れなかった場合は、`chat_prior` に前の会話が残っている。
        self.chat_attachments.clear();
        self.chat_prior.clear();
        self.open_popup(Popup::AiChat {
            input: String::new(),
            log,
            scroll: usize::MAX,
            pending,
            sel: None,
            mode,
            skin,
        });
    }

    /// 答えが1つ以上ある会話を、`ai_history` の先頭に保存する。最新の履歴と同じ内容の場合は保存しない。
    pub(crate) fn archive_current_ai_chat(&mut self) {
        if let Popup::AiChat { log, mode, skin, .. } = &self.popup {
            if log.iter().any(|m| !m.user) {
                let snap = StoredChat::made(*mode, skin.clone(), log.clone());
                if self.ai_history.first() != Some(&snap) {
                    cian_core::chatlog::remember(&mut self.ai_history, snap);
                    self.save_ai_history();
                }
            }
        }
    }

    /// 会話の履歴を `ai_history.json` に保存する。場所は設定と同じ（`init.lua` の隣か exe の隣）である。
    /// 会話の全文を平文で書き、書き込みに失敗しても通知しない。
    pub(crate) fn save_ai_history(&self) {
        cian_core::chatlog::save(
            cian_lua::config_write_path("ai_history.json").as_deref(),
            &self.ai_history,
        );
    }

    /// 保存した会話の1行の題名を返す。最初の質問を使う。
    pub(crate) fn ai_history_title(log: &[ChatMsg]) -> String {
        cian_core::chatlog::title_of(log)
    }

    /// 会話で `Ctrl+R` を押下したときに、今の会話を保存してから履歴の一覧を開く。
    /// 履歴が無い場合は、空の一覧を開かずに通知を出す。
    pub(crate) fn open_ai_history(&mut self) {
        self.archive_current_ai_chat();
        if self.ai_history.is_empty() {
            self.message =
                Some(tr(self.lang, "no past conversations yet", "過去の会話はまだありません").into());
            return;
        }
        self.open_popup(Popup::AiHistory { cursor: 0 });
    }

    /// 履歴の `i` 番目の会話を開き直す。
    pub(crate) fn load_ai_conversation(&mut self, i: usize) {
        let Some(c) = self.ai_history.get(i) else { return };
        // 答える AI・題名・色も、保存したときと同じ状態に戻す。
        self.open_popup(Popup::AiChat {
            input: String::new(),
            log: c.log().to_vec(),
            scroll: usize::MAX,
            pending: false,
            sel: None,
            mode: c.mode(),
            skin: c.skin(),
        });
    }

    /// 履歴の `i` 番目の会話を削除する。
    pub(crate) fn delete_ai_conversation(&mut self, i: usize) {
        if i < self.ai_history.len() {
            self.ai_history.remove(i);
            self.save_ai_history();
        }
        if self.ai_history.is_empty() {
            self.popup = Popup::None;
        }
    }

    /// 書きかけの答えに文字を足す。答えがまだ無い場合は新しく始める。
    pub(crate) fn append_ai_answer(&mut self, text: &str) {
        if let Popup::AiChat { log, scroll, .. } = &mut self.popup {
            match log.last_mut() {
                Some(m) if !m.user => m.text.push_str(text),
                _ => log.push(ChatMsg::ai(text.to_string())),
            }
            *scroll = usize::MAX;
        }
    }

    /// 会話での1回目の Esc は、答えの待ち受けだけを止めて会話を残す。
    /// 止めた場合は true を返す。待っている答えが無ければ false を返し、呼び出し元が会話を閉じる。
    pub(crate) fn cancel_ai_pending(&mut self) -> bool {
        if self.ai_job.is_some() {
            // python の処理は続く場合があるが、答えは受け取らない。
            self.ai_job = None;
            self.append_ai_answer(&format!("\n⚠ {}", tr(self.lang, "cancelled", "中断しました")));
            if let Popup::AiChat { pending, scroll, .. } = &mut self.popup {
                *pending = false;
                *scroll = usize::MAX;
            }
            return true;
        }
        false
    }

    /// 入力した質問をモデルに送る。
    pub(crate) fn send_ai_message(&mut self) {
        let (question, mode, prior) =
            if let Popup::AiChat { input, log, pending, scroll, mode, .. } = &mut self.popup {
                let q = input.trim().to_string();
                if q.is_empty() || *pending {
                    return;
                }
                input.clear();
                // 新しい質問を足す前に取り出す。過去のやり取りに同じ質問が二重に入るのを防ぐ（[`App::chat_prior`]）。
                let prior: Vec<cian_ai::Turn> = log
                    .iter()
                    .map(|m| cian_ai::Turn { user: m.user, text: m.for_model().to_string() })
                    .collect();
                log.push(ChatMsg::you(q.clone()));
                *pending = true;
                *scroll = usize::MAX;
                (q, *mode, prior)
            } else {
                return;
            };
        self.chat_prior = prior;
        match mode {
            ChatMode::Ai => {
                let system = "You are a concise assistant embedded in a terminal file \
                              manager. Answer briefly in plain text."
                    .to_string();
                self.ai_request(AiPurpose::Chat, system, question);
            }
        }
    }

    /// AI を使える場合に、コマンドの説明を入力する欄を開く。
    pub(crate) fn start_ai_shell_prompt(&mut self) {
        if !self.ai_available() {
            return;
        }
        self.open_popup(text_input(
            tr(self.lang, " Command from description ", " 説明からコマンド生成 "),
            tr(self.lang, "describe what you want to do:", "やりたいことを説明してください:"),
            String::new(),
            InputKind::AiShellCmd,
        ));
    }

    /// `description` の作業をするコマンドをモデルに提案させる。シェルに入れる前に確認のダイアログを出す。
    pub(crate) fn start_ai_shell_cmd(&mut self, description: &str) {
        let description = description.trim().to_string();
        if description.is_empty() {
            return;
        }
        // コマンドを実行する環境を調べる。シェルが SSH の先にいる場合は、接続先の OS に合うコマンドが要る。
        // 判定と指示文は `cian_core::shellwhere` にあり、ウィンドウ版と共用する。
        let screen = self
            .shell
            .active_session()
            .and_then(|s| s.parser().lock().ok().map(|p| p.screen().contents()));
        let title = self.shell.active_title();
        let target =
            cian_lua::describe_shell(&self.config.ssh_hosts, title.as_deref(), screen.as_deref(), &self.shell_cmd_name());
        // `ai_context_block()` は `ai_request` が付ける。両方で付けると、同じ文を2回送ることになる。
        let system = cian_core::aiprompt::cmd(&target);
        self.message = Some(tr(self.lang, "asking AI for a command…", "AI にコマンドを問い合わせ中…").into());
        self.ai_request(AiPurpose::ShellCommand { description: description.clone() }, system, description);
    }

    /// 提案されたコマンドに対し、直したい点を入力する欄を開く。
    pub(crate) fn start_ai_shell_refine_prompt(&mut self) {
        let Popup::AiShellConfirm { command, description } = &self.popup else { return };
        self.open_popup(text_input(
            tr(self.lang, " Adjust the command ", " コマンドを修正 "),
            tr(
                self.lang,
                "what should be different about it?",
                "どこをどう変えてほしいですか？",
            ),
            String::new(),
            InputKind::AiShellRefine {
                description: description.clone(),
                rejected: command.clone(),
            },
        ));
    }

    /// 前の提案と直したい点を添えて、もう一度提案させる。直したい点だけを送ると、モデルは何を直すのか分からない。
    /// 結果は同じ確認のダイアログに出る。何度でも繰り返せ、前の回の内容も残る。
    pub(crate) fn start_ai_shell_refine(&mut self, description: &str, rejected: &str, note: &str) {
        let note = note.trim();
        if note.is_empty() {
            // 直したい点が空の場合は、モデルに送らず元のコマンドの確認に戻す。
            self.open_popup(Popup::AiShellConfirm {
                command: rejected.to_string(),
                description: description.to_string(),
            });
            return;
        }
        let combined = format!(
            "{description}\n\n\
             You already proposed this command, and it was not right:\n\
             {rejected}\n\n\
             Change it so that: {note}",
        );
        self.start_ai_shell_cmd(&combined);
    }

    /// ステージ済みの差分からコミットメッセージの下書きを作り、コミットの前に編集できる形で出す。
    /// 何もステージされていない場合は、`git add` が要ることを通知する。
    pub(crate) fn start_ai_commit_message(&mut self) {
        if !self.ai_configured() {
            return;
        }
        let Some(dir) = self.cwd() else { return };
        // git のリポジトリの外では、差分を取得できない。
        let Some(diff) = cian_core::git::staged_diff(&dir) else {
            self.message = Some(tr(self.lang, "not a git repository", "git リポジトリではありません").into());
            return;
        };
        if diff.trim().is_empty() {
            self.message = Some(tr(self.lang, "nothing staged. `git add` first (or stage from the pane)", "ステージされていません。先に `git add`（ペインからでも可）").into());
            return;
        }
        if !self.ai_ready() {
            self.message = Some(tr(self.lang, "AI unavailable (python, packages, or sign-in)", "AI を利用できません（python・パッケージ・サインインのいずれかに問題があります）").into());
            return;
        }
        let stat = cian_core::git::staged_stat(&dir).unwrap_or_default();
        // 送る量に上限を置き、モデルのトークンの上限を超えないようにする。全部のファイル名は stat の行に残る。
        let diff = truncate_diff_for_ai(&diff, 12_000);
        let system = cian_core::aiprompt::COMMIT.to_string();
        self.message = Some(tr(self.lang, "asking AI to draft a commit message…", "AI にコミットメッセージを作成させています…").into());
        self.ai_request(AiPurpose::CommitMessage { dir, stat }, system, diff);
    }

    /// チェックした名前の変更を実行し、一覧を読み直して結果を出す。1件でも失敗した場合は、全件を元の名前に戻す。
    /// 同じ名前のファイルが既にある項目と、ほかの項目と同じ名前になる項目は、上書きせずに飛ばす。
    pub(crate) fn apply_rename_plan(&mut self) {
        let renames: Vec<(PathBuf, PathBuf)> = if let Popup::RenameReview { items, .. } = &self.popup {
            items.iter().filter(|it| it.selected).map(|it| (it.path.clone(), it.path.with_file_name(&it.new))).collect()
        } else {
            return;
        };
        if renames.is_empty() {
            self.message = Some(tr(self.lang, "nothing checked", "チェックされていません").into());
            return;
        }
        self.popup = Popup::None;
        let mut report = OpReport::default();
        let mut taken = std::collections::HashSet::new();
        let (go, skip): (Vec<_>, Vec<_>) =
            renames.into_iter().partition(|(_, to)| !to.exists() && taken.insert(to.clone()));
        report.skipped = skip.len();
        match cian_core::ops::rename_batch_paths(&go) {
            Ok(n) => {
                report.ok = n;
                self.reload_active();
                self.flash(self.focused);
                self.show_op_report(&report);
            }
            Err(why) => {
                self.reload_active();
                self.say_rename_refused(&why);
            }
        }
    }

    /// ペインのフォルダより下で、内容が同じファイルを別スレッドで探す。
    pub(crate) fn start_dupes(&mut self) {
        if self.dupes_job.is_some() {
            self.message = Some(tr(self.lang, "a duplicate scan is already running", "重複スキャンは既に実行中です").into());
            return;
        }
        let Some(root) = self.cwd() else { return };
        // 下の階層までファイルを集める。フォルダが大きすぎても終わるように、件数に上限を置く。
        const CAP: usize = 20_000;
        let cancel = std::sync::Arc::new(AtomicBool::new(false));
        let mut files: Vec<PathBuf> = Vec::new();
        let q = cian_core::search::Query::new("");
        {
            let cancel = &cancel;
            let files = &mut files;
            cian_core::search::search(&root, &q, cancel, &mut |h| {
                if !h.is_dir {
                    files.push(h.path);
                    if files.len() >= CAP {
                        cancel.store(true, Ordering::Relaxed);
                    }
                }
            });
        }
        if files.len() < 2 {
            self.message = Some(tr(self.lang, "nothing to compare", "比較する対象がありません").into());
            return;
        }
        self.message = Some(if self.lang == crate::theme::Lang::Ja {
            format!("{} 件のファイルを重複検査中…", files.len())
        } else {
            format!("scanning {} files for duplicates…", files.len())
        });
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let cancel = AtomicBool::new(false);
            let groups = cian_core::dedup::find_duplicates(&files, &cancel);
            let _ = tx.send(groups);
        });
        self.dupes_job = Some(rx);
    }

    /// 重複の検査の結果を受け取り、終わっていれば確認の一覧を開く。
    pub(crate) fn poll_dupes_job(&mut self) -> bool {
        let Some(rx) = &self.dupes_job else { return false };
        let groups = match rx.try_recv() {
            Ok(g) => g,
            Err(std::sync::mpsc::TryRecvError::Empty) => return false,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                self.dupes_job = None;
                return false;
            }
        };
        self.dupes_job = None;
        if groups.is_empty() {
            self.message = Some(tr(self.lang, "no duplicate files found", "重複ファイルは見つかりませんでした").into());
            return true;
        }
        // 一覧の行にする。組の最初のファイルは残すためチェックを外し、ほかのファイルは削除のためチェックを付ける。
        let mut items = Vec::new();
        for (g, group) in groups.iter().enumerate() {
            for (i, path) in group.iter().enumerate() {
                let keeper = i == 0;
                items.push(DupeItem { path: path.clone(), group: g, keeper, selected: !keeper });
            }
        }
        let dupes = groups.len();
        self.message = Some(if self.lang == Lang::Ja {
            format!("重複の候補が {} 組あります。確認して削除してください", dupes)
        } else {
            format!("{} duplicate group(s). review and delete", dupes)
        });
        self.open_popup(Popup::DupeReview { items, cursor: 0, scroll: 0 });
        true
    }

    /// 一覧でチェックした重複ファイルを、通常の削除の確認に渡す。直接は削除しない。
    /// ゴミ箱と完全削除の選択と、実行前の確認を、ほかの削除と同じにするためである。
    pub(crate) fn confirm_review_deletion(&mut self) {
        let targets = match &self.popup {
            Popup::DupeReview { items, .. } => checked_paths(items),
            _ => return,
        };
        if targets.is_empty() {
            self.message = Some(tr(self.lang, "nothing checked", "チェックされていません").into());
            return;
        }
        self.open_popup(Popup::ConfirmDelete { targets });
    }

    /// ステージ済みの変更を、下書きのメッセージ（編集した場合は編集後）でコミットする。
    pub(crate) fn commit_with_drafted_message(&mut self) {
        let (dir, message) = if let Popup::CommitMessage { dir, buffer, .. } = &self.popup {
            (dir.clone(), buffer.trim().to_string())
        } else {
            return;
        };
        if message.is_empty() {
            self.message = Some(tr(self.lang, "empty message. nothing committed", "メッセージが空です。コミットしていません").into());
            return;
        }
        self.popup = Popup::None;
        match cian_core::git::commit(&dir, &message) {
            Ok(()) => {
                let subject = message.lines().next().unwrap_or("").to_string();
                self.message = Some(trf!(self.lang, "✔ committed: {}", "✔ コミットしました: {}", truncate(&subject, 60)));
                // ステージが空になったため、git の印を取り直す。
                self.invalidate_git();
            }
            Err(e) => {
                self.open_popup(Popup::Notice {
                    lines: vec![
                        tr(self.lang, "commit failed:", "コミットに失敗しました:").into(),
                        String::new(),
                        e.to_string(),
                    ],
                });
            }
        }
    }

    /// コマンドの提案の指示文に使う、シェルの実行ファイル名を返す。
    pub(crate) fn shell_cmd_name(&self) -> String {
        std::path::Path::new(self.shell.command())
            .file_name()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_else(|| "sh".into())
    }

    /// 会話をコピーする。選択がある場合は選択した行、無い場合は最後の答えの全文を使う。
    pub(crate) fn copy_ai_text(&mut self) {
        let text = if let Popup::AiChat { log, sel, .. } = &self.popup {
            match sel {
                Some((a, b)) => {
                    let lo = (*a).min(*b);
                    let hi = (*a).max(*b).min(self.ai_lines.len().saturating_sub(1));
                    if self.ai_lines.is_empty() {
                        String::new()
                    } else {
                        self.ai_lines[lo..=hi].join("\n")
                    }
                }
                None => log.iter().rev().find(|m| !m.user).map(|m| m.text.clone()).unwrap_or_default(),
            }
        } else {
            return;
        };
        if text.trim().is_empty() {
            self.message = Some(tr(self.lang, "nothing to copy", "コピーする対象がありません").into());
            return;
        }
        if let Some(cb) = self.clipboard.as_mut() {
            let _ = cb.set_text(text);
        }
        self.message = Some(tr(self.lang, "copied", "コピーしました").into());
        if let Popup::AiChat { sel, .. } = &mut self.popup {
            *sel = None;
        }
    }

    /// クリップボードの内容を会話に貼り付ける。画像は添付し、ほかは文字として入れる。
    /// 1つのキーで両方を扱い、利用者が中身の種類を確かめなくても貼り付けられるようにする。
    pub(crate) fn paste_into_chat(&mut self) {
        let has_image = self.clipboard.as_mut().map(|cb| cb.get_image().is_ok()).unwrap_or(false);
        if has_image {
            self.attach_clipboard_image();
            return;
        }
        let text = self.clipboard_text();
        if let (Some(t), Popup::AiChat { input, .. }) = (text, &mut self.popup) {
            input.push_str(t.trim_end_matches(['\r', '\n']));
        }
    }

    /// クリップボードの画像を会話に添付する（Alt+V）。補助プログラムがパスで受け取るため、一時フォルダに PNG で書き出す。
    /// Ctrl+V と Cmd+V は、端末が文字の貼り付けに使うため割り当てない。
    pub(crate) fn attach_clipboard_image(&mut self) {
        let Some(cb) = self.clipboard.as_mut() else {
            self.message = Some(tr(self.lang, "no clipboard", "クリップボードを利用できません").into());
            return;
        };
        let img = match cb.get_image() {
            Ok(i) => i,
            Err(_) => {
                self.message =
                    Some(tr(self.lang, "clipboard has no image", "クリップボードに画像がありません").into());
                return;
            }
        };
        let (w, h) = (img.width as u32, img.height as u32);
        let Some(buf) = image::RgbaImage::from_raw(w, h, img.bytes.into_owned()) else {
            self.message = Some(tr(self.lang, "unreadable image", "画像を読めません").into());
            return;
        };
        let dir = std::env::temp_dir().join("cian-paste");
        if std::fs::create_dir_all(&dir).is_err() {
            self.message = Some(tr(self.lang, "cannot write temp file", "一時ファイルを作れません").into());
            return;
        }
        // 名前には起動からの経過時間を使う。番号は送信のたびに 1 へ戻り、補助プログラムが読んでいる画像を上書きするためである。
        let path = dir.join(format!("paste-{}.png", self.startup_at.elapsed().as_nanos()));
        if buf.save(&path).is_err() {
            self.message = Some(tr(self.lang, "cannot write temp file", "一時ファイルを作れません").into());
            return;
        }
        self.chat_attachments.push(path);
        self.message = Some(if self.lang == Lang::Ja {
            format!("▣ 画像を添付しました（{w}×{h}）")
        } else {
            format!("▣ image attached ({w}×{h})")
        });
    }

    /// AI の返事を受け取り、使い道ごとの処理に渡す。
    pub(crate) fn poll_ai_job(&mut self) -> bool {
        let Some(job) = &self.ai_job else { return false };
        let result = match job.rx.try_recv() {
            Ok(r) => r,
            Err(std::sync::mpsc::TryRecvError::Empty) => return false,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => Err(tr(self.lang, "the AI worker stopped without an answer", "AI の処理が、答えを返さずに終わりました").to_string()),
        };
        let purpose = self.ai_job.take().map(|j| j.purpose).unwrap_or(AiPurpose::Chat);
        match purpose {
            AiPurpose::Chat => {
                if let Popup::AiChat { log, pending, scroll, .. } = &mut self.popup {
                    *pending = false;
                    *scroll = usize::MAX;
                    match result {
                        Ok(text) => log.push(ChatMsg::ai(text)),
                        Err(e) => log.push(ChatMsg::ai(trf!(self.lang, "[error] {}", "[エラー] {}", e))),
                    }
                }
            }
            AiPurpose::ShellCommand { description } => match result {
                Ok(text) => {
                    let command = clean_ai_command(&text);
                    if command.is_empty() {
                        self.message = Some(tr(self.lang, "AI returned no command", "AI からコマンドが返りませんでした").into());
                    } else {
                        self.open_popup(Popup::AiShellConfirm { command, description });
                    }
                }
                Err(e) => self.message = Some(format!("AI: {}", e)),
            },
            AiPurpose::CommitMessage { dir, stat } => match result {
                Ok(text) => {
                    let msg = clean_ai_commit_message(&text);
                    if msg.is_empty() {
                        self.message = Some(tr(self.lang, "AI returned no message", "AI からメッセージが返りませんでした").into());
                    } else {
                        self.open_popup(Popup::CommitMessage { buffer: msg, stat, dir, editing: false, drafted: true });
                    }
                }
                Err(e) => self.message = Some(format!("AI: {}", e)),
            },
        }
        true
    }
}

#[cfg(test)]
mod ai_history_tests {
    use super::*;

    #[test]
    fn stored_chats_round_trip_mode_skin_and_log() {
        let stored = vec![
            StoredChat::made(
                ChatMode::Ai,
                ChatSkin::of(ChatMode::Ai),
                vec![
                    ChatMsg::you("q1"),
                    ChatMsg::ai("a1\nline"),
                ],
            ),
            // 種類ごとの既定と違う題名を持つ会話
            StoredChat::made(
                ChatMode::Ai,
                ChatSkin { title: "AI - Rename".into(), simple: true },
                vec![ChatMsg::you("q2")],
            ),
        ];
        // `save_ai_history` と同じ形で書き出し、読み込みと同じ形で読み戻す。
        let json = serde_json::to_string(&stored).unwrap();
        let back: Vec<StoredChat> = serde_json::from_str(&json).unwrap();
        assert_eq!(back, stored, "mode and transcript survive a round trip");
        assert_eq!(back[0].skin().title, "Chat");
        assert_eq!(back[1].skin().title, "AI - Rename");
    }

    /// 見た目の記録が無い履歴も読め、AI の種類ごとの既定の見た目になることを確かめる。
    /// 失敗すると、利用者は古い履歴を開けない。
    #[test]
    fn a_skinless_stored_chat_falls_back_to_its_mode() {
        let json = r#"[{"mode":"Ai","log":[{"user":true,"text":"q"}]}]"#;
        let back: Vec<StoredChat> = serde_json::from_str(json).unwrap();
        assert_eq!(back[0].skin().title, "Chat");
        assert!(back[0].skin().simple);
    }
}
