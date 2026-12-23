//! エンジンから前端へ、返事と通知を1行ずつ送る。返事には `id` があり、通知には `event` があって `id` が無い。
//! 長い処理は呼び出しにすぐ `op` を返し、その後の進捗と完了を通知で送る。返事だけを読む前端は、`id` の無い行を無視すればよい。

use std::io::Write;
use std::sync::mpsc::{channel, Receiver, Sender};

/// 送信する1行である。返事と通知は別のスレッドで作るため、書き込みは1つのスレッドがまとめて行う。
/// 各スレッドが `println!` を呼ぶと、2つの行が混ざって読めない1行になるためである。
pub type Line = String;

/// プロセス全体が、前端への送信に使う出力先である。
#[derive(Clone)]
pub struct Out(Sender<Line>);

impl Out {
    /// 書き込み用のスレッドを開始する。返した `Out` は、複製してワーカーに渡せる。
    pub fn start() -> Out {
        let (tx, rx): (Sender<Line>, Receiver<Line>) = channel();
        std::thread::spawn(move || {
            let mut out = std::io::stdout();
            for line in rx {
                // パイプが閉じた場合は、前端が終了している。送る相手がいないため、書き込みのスレッドを終える。
                if writeln!(out, "{line}").is_err() || out.flush().is_err() {
                    break;
                }
            }
        });
        Out(tx)
    }

    pub fn send(&self, value: serde_json::Value) {
        let _ = self.0.send(value.to_string());
    }

    /// 呼び出しに答えを返す。
    pub fn reply(&self, id: u64, ok: serde_json::Value) {
        self.send(serde_json::json!({ "id": id, "ok": ok }));
    }

    /// 実行できなかった呼び出しに、失敗を返す。メッセージはダイアログで人が読むため、コードではなく文で書く。
    pub fn fail(&self, id: u64, message: impl std::fmt::Display) {
        self.send(serde_json::json!({ "id": id, "error": message.to_string() }));
    }

    /// 前端が頼んでいない通知（進捗・完了）を送る。
    pub fn event(&self, name: &str, body: serde_json::Value) {
        let mut m = body;
        m["event"] = serde_json::Value::String(name.to_string());
        self.send(m);
    }

    /// 読み返せる `Out` を試験用に作る。長い処理の結果は通知で届くため、試験が通知を受け取れるようにする。
    #[cfg(test)]
    pub fn piped() -> (Out, Receiver<Line>) {
        let (tx, rx) = channel();
        (Out(tx), rx)
    }
}
