//! cian の AI の機能をまとめる。認証と API の呼び出しは、同梱の Python の補助プログラム（[`SCRIPT`]）が行う。
//! 補助プログラムが失敗した場合（Python やパッケージが無い・未サインインなど）は、AI を使えないものとして扱う。

use std::io::Write;
use std::path::PathBuf;
use std::process::Stdio;

use anyhow::{anyhow, Context, Result};
use serde::{Deserialize, Serialize};

/// 同梱の Python の補助プログラムである。使うときにキャッシュのディレクトリへ書き出す。
const SCRIPT: &str = include_str!("../cian_ai.py");

/// モデルへの接続方法を表す。`auth_mode` は `broker`（Windows の AAD）・`apikey`（OpenAI 互換。Ollama を含む）・
/// `cli`（手元の Claude CLI）・`mock`（質問をそのまま返す。試験用）のどれかである。
#[derive(Debug, Clone)]
pub struct AiConfig {
    pub python: String,
    pub endpoint: String,
    pub model: String,
    pub api_version: String,
    pub auth_mode: String,
    pub api_key: String,
    pub api_base_url: String,
}

impl Default for AiConfig {
    fn default() -> Self {
        Self {
            python: "python".into(),
            // 既定の接続先は空にする。利用者は `cian.ai{ endpoint = … }` で設定し、
            // 未設定の場合はエラーの文が設定する項目の名前を表示する。
            endpoint: String::new(),
            model: "gpt-5-mini".into(),
            api_version: "2025-04-01-preview".into(),
            auth_mode: "broker".into(),
            api_key: String::new(),
            api_base_url: String::new(),
        }
    }
}

#[derive(Serialize)]
struct ChatRequest<'a> {
    messages: Vec<Message<'a>>,
    model: &'a str,
    endpoint: &'a str,
    api_version: &'a str,
    auth_mode: &'a str,
    api_key: &'a str,
    api_base_url: &'a str,
    max_tokens: u32,
    /// 利用者の最後の発言に添付する画像ファイルのパスである。無ければ空になる。
    /// 補助プログラムが読み込み、base64 に変換する。
    #[serde(skip_serializing_if = "<[String]>::is_empty")]
    images: &'a [String],
}

#[derive(Serialize)]
struct Message<'a> {
    role: &'a str,
    content: &'a str,
}

/// 会話のうち、既に済んだ発言の1つを表す。
/// 前の発言を送らないと、モデルは毎回の質問をそれまでの会話と関係の無い質問として受け取るためである。
#[derive(Debug, Clone, PartialEq)]
pub struct Turn {
    /// 利用者の発言なら true、モデルの発言なら false である。
    pub user: bool,
    pub text: String,
}

/// 会話の履歴として送る量の上限（UTF-8 のバイト数）である。上限を超えた分は古い発言から、発言単位で除く。
/// 上限が無いと、長い会話で依頼が大きくなり続け、接続先が依頼を受け付けなくなるためである。
const CARRY: usize = 24_000;

/// 実際に送る発言を返す。[`CARRY`] に収まる、新しい側の発言である。
/// 最も新しい発言は大きさに関わらず残す。次の質問は多くの場合、最も新しい発言について尋ねるためである。
fn carried(prior: &[Turn]) -> &[Turn] {
    let Some(from_at_most) = prior.len().checked_sub(1) else { return prior };
    let mut used = prior[from_at_most].text.len();
    let mut from = from_at_most;
    for (i, t) in prior[..from_at_most].iter().enumerate().rev() {
        used += t.text.len();
        if used > CARRY {
            break;
        }
        from = i;
    }
    &prior[from..]
}

#[derive(Deserialize)]
struct Reply {
    ok: bool,
    #[serde(default)]
    content: String,
    #[serde(default)]
    error: String,
}

/// 同梱の補助プログラムをキャッシュのディレクトリへ書き出し、パスを返す。
/// 呼ぶたびに中身を比べ、違う場合は、動いている cian に同梱した中身で書き直す。
fn script_path() -> Result<PathBuf> {
    let dir = cache_dir().join("cian");
    std::fs::create_dir_all(&dir).with_context(|| format!("create {}", dir.display()))?;
    let path = dir.join("cian_ai.py");
    // 中身が違う場合だけ書き直す。実行中の補助プログラムのファイルを上書きしないためである。
    let stale = std::fs::read_to_string(&path).map(|s| s != SCRIPT).unwrap_or(true);
    if stale {
        std::fs::write(&path, SCRIPT).with_context(|| format!("write {}", path.display()))?;
    }
    Ok(path)
}

fn cache_dir() -> PathBuf {
    if let Ok(x) = std::env::var("XDG_CACHE_HOME") {
        if !x.is_empty() {
            return PathBuf::from(x);
        }
    }
    if cfg!(windows) {
        if let Ok(x) = std::env::var("LOCALAPPDATA") {
            if !x.is_empty() {
                return PathBuf::from(x);
            }
        }
    }
    if let Ok(home) = std::env::var("HOME") {
        return PathBuf::from(home).join(".cache");
    }
    std::env::temp_dir()
}

/// AI の補助プログラムが使えるかを返す。Python が動き、認証方式に要るパッケージを読み込めるかを確かめる。
/// 通信もサインインの要求もしない。起動時に1回呼び、結果を保持して使う。
pub fn available(cfg: &AiConfig) -> bool {
    // `mock` はパッケージもネットワークも要らないため、いつでも使える。
    let Ok(script) = script_path() else { return false };
    cian_core::proc::quiet(&cfg.python)
        .arg(&script)
        .arg("--check")
        .arg(&cfg.auth_mode)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

/// 質問を1つ送り、モデルの答えを返す。通信が終わるまで待つため、呼び出し側は別のスレッドで呼ぶ。
pub fn chat(cfg: &AiConfig, system: &str, user: &str, images: &[String]) -> Result<String> {
    chat_with(cfg, system, &[], user, images)
}

/// 補助プログラムに渡す依頼を作る。発言は、システムの指示・会話の履歴・いまの質問の順に並べる。
fn request<'a>(
    cfg: &'a AiConfig,
    system: &'a str,
    prior: &'a [Turn],
    user: &'a str,
    images: &'a [String],
) -> ChatRequest<'a> {
    let mut messages = Vec::new();
    if !system.is_empty() {
        messages.push(Message { role: "system", content: system });
    }
    for t in carried(prior) {
        messages.push(Message {
            role: if t.user { "user" } else { "assistant" },
            content: &t.text,
        });
    }
    messages.push(Message { role: "user", content: user });
    ChatRequest {
        messages,
        model: &cfg.model,
        endpoint: &cfg.endpoint,
        api_version: &cfg.api_version,
        auth_mode: &cfg.auth_mode,
        api_key: &cfg.api_key,
        api_base_url: &cfg.api_base_url,
        max_tokens: 1024,
        images,
    }
}

/// 会話の履歴 `prior`（古い順。いまの質問は含まない）を添えて質問する。
/// 名前の変更や検索のように答えを解析する呼び出し側は、履歴を渡さない。
pub fn chat_with(
    cfg: &AiConfig,
    system: &str,
    prior: &[Turn],
    user: &str,
    images: &[String],
) -> Result<String> {
    let script = script_path()?;
    let body = serde_json::to_vec(&request(cfg, system, prior, user, images))?;

    let mut child = cian_core::proc::quiet(&cfg.python)
        .arg(&script)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .env("PYTHONUTF8", "1")
        .spawn()
        .with_context(|| format!("launch {} (is Python installed?)", cfg.python))?;
    child.stdin.take().context("stdin")?.write_all(&body).context("send request")?;
    let out = child.wait_with_output().context("run AI helper")?;

    let reply: Reply = serde_json::from_slice(&out.stdout)
        .with_context(|| format!("parse AI reply: {}", String::from_utf8_lossy(&out.stdout)))?;
    if reply.ok {
        Ok(reply.content)
    } else {
        Err(anyhow!("AI: {}", reply.error))
    }
}

impl AiConfig {
    /// `cian.ai{…}` の設定から、依頼に使う設定を作る。
    /// 2つの前端が `init.lua` の設定を同じ意味で読むよう、変換を `cian-ai` に置く。
    pub fn from_lua(config: &cian_lua::Config) -> Option<AiConfig> {
        config.ai.as_ref().map(|a| AiConfig {
            python: a.python.clone(),
            endpoint: a.endpoint.clone(),
            model: a.model.clone(),
            api_version: a.api_version.clone(),
            auth_mode: a.auth_mode.clone(),
            api_key: a.api_key.clone(),
            api_base_url: a.api_base_url.clone(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Python 3 で補助プログラムを動かし、質問をそのまま返す設定を返す。Python 3 が無い場合は `None` を返す。
    /// Windows には `python3` という名前が無い場合があるため、`python` も試す。CI では、無い場合に失敗させる。
    fn mock_config() -> Option<AiConfig> {
        let runs = |name: &str| {
            cian_core::proc::quiet(name)
                .arg("--version")
                .output()
                .is_ok_and(|o| o.status.success() && o.stdout.starts_with(b"Python 3"))
        };
        let Some(python) = ["python3", "python"].into_iter().find(|n| runs(n)) else {
            assert!(std::env::var_os("CI").is_none(), "Python 3 が無いため、試験を実行できない");
            eprintln!("Python 3 が無いため、試験を飛ばす");
            return None;
        };
        Some(AiConfig { python: python.into(), auth_mode: "mock".into(), ..Default::default() })
    }

    #[test]
    fn mock_chat_round_trips_through_python() {
        let Some(cfg) = mock_config() else { return };
        assert!(available(&cfg), "mock check passes");
        let reply = chat(&cfg, "you are terse", "hello there", &[]).unwrap();
        assert_eq!(reply, "[mock] hello there", "the helper echoed the last message");
    }

    /// 会話の履歴が補助プログラムまで届き、補助プログラムが数えた数と一致することを確かめる。
    /// 送る途中で履歴が欠けても、Rust の側だけを見る試験では検知できないためである。
    #[test]
    fn the_conversation_so_far_reaches_the_helper() {
        let Some(cfg) = mock_config() else { return };
        let prior = vec![
            Turn { user: true, text: "what is in this folder".into() },
            Turn { user: false, text: "three text files".into() },
        ];
        let reply = chat_with(&cfg, "you are terse", &prior, "and the biggest?", &[]).unwrap();
        assert_eq!(
            reply, "[mock +2] and the biggest?",
            "both earlier turns went with the question",
        );
    }

    /// [`CARRY`] より長い会話は、古い発言から発言単位で除かれる。
    #[test]
    fn a_long_conversation_is_trimmed_from_the_front() {
        // 1つの発言を CARRY のおよそ 1/4 にする。6つの発言で上限を超える。
        let big = "あ".repeat(CARRY / 12);
        let prior: Vec<Turn> = (0..6)
            .map(|i| Turn { user: i % 2 == 0, text: format!("{i}{big}") })
            .collect();
        let kept = carried(&prior);
        assert!(kept.len() < prior.len(), "something was dropped, got {}", kept.len());
        assert!(
            kept.iter().map(|t| t.text.len()).sum::<usize>() <= CARRY,
            "what is kept fits",
        );
        assert_eq!(kept.last(), prior.last(), "the newest turn is always one of them");
        assert!(
            kept.first().unwrap().text.starts_with(|c: char| c.is_ascii_digit()),
            "turns are kept whole — half a turn is a sentence with no speaker",
        );
    }

    /// 上限より大きい発言でも、最も新しい発言なら送る。
    /// 除くと、次の質問がモデルに見せていない発言を指すことになり、誤った答えが返るためである。
    #[test]
    fn the_newest_turn_survives_even_when_it_alone_is_too_big() {
        let prior = vec![
            Turn { user: true, text: "old".into() },
            Turn { user: false, text: "x".repeat(CARRY * 2) },
        ];
        let kept = carried(&prior);
        assert_eq!(kept.len(), 1, "the older turn went");
        assert_eq!(kept[0], prior[1], "the newest stayed");
    }

    /// 履歴が無い場合は、答えを解析する呼び出し側が使う1回だけの質問になる。
    #[test]
    fn no_prior_turns_is_the_request_it_always_was() {
        let cfg = AiConfig::default();
        let sent = serde_json::to_value(request(&cfg, "you are terse", &[], "hello", &[])).unwrap();
        assert_eq!(
            sent["messages"],
            serde_json::json!([
                { "role": "system", "content": "you are terse" },
                { "role": "user", "content": "hello" },
            ])
        );
        assert!(sent.get("images").is_none(), "画像が無い依頼に images を書いている");
    }
}
