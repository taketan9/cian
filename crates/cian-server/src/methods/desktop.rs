//! エンジンが受け付ける要求のうち、OS との連携（URL・ファイルマネージャー・関連付け・プロパティ）を処理する。
//! 要求の名前と処理の対応は METHODS にあり、`methods::find` が名前から処理を引く。

use crate::*;

pub(super) const METHODS: &[(&str, super::Handler)] = &[
    ("openurl", Session::on_openurl),
    ("revealos", Session::on_revealos),
    ("openwith", Session::on_openwith),
    ("properties", Session::on_properties),
];

impl Session {
    // プレビューのリンクを、OS の既定のブラウザで開く。
    pub(super) fn on_openurl(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let url = arg(req, "url");
        let lower = url.to_ascii_lowercase();
        // URL の種類は、ウィンドウ版に加えてエンジンでも確かめる。確認に漏れがあっても、想定外の URL を開かないためである。
        if !(lower.starts_with("http://") || lower.starts_with("https://")
            || lower.starts_with("mailto:"))
        {
            anyhow::bail!("開けないリンクです: {url}");
        }
        cian_core::proc::open_with_desktop(&url)?;
        Ok(serde_json::json!({ "opened": url }))
    }

    // 選択した状態のファイルを Finder や Explorer に渡す。処理は端末版と同じ `cian_core::os` を使う。
    // 実装を分けると、空白を含むパスの扱いが片方だけ誤り、違うフォルダを開くことがあるためである。
    pub(super) fn on_revealos(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let which = req.params["pane"].as_str().unwrap_or("left").to_string();
        let (path, name, _) = self.selected(&which)?;
        cian_core::os::reveal(&path)
            .map_err(|e| anyhow::anyhow!("開けませんでした: {e}"))?;
        Ok(serde_json::json!({ "revealed": name }))
    }

    pub(super) fn on_openwith(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let which = req.params["pane"].as_str().unwrap_or("left").to_string();
        let (path, name, _) = self.selected(&which)?;
        cian_core::os::open_with(&path)
            .map_err(|e| anyhow::anyhow!("開けませんでした: {e}"))?;
        Ok(serde_json::json!({ "opened": name }))
    }

    pub(super) fn on_properties(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let which = req.params["pane"].as_str().unwrap_or("left").to_string();
        let (path, name, _) = self.selected(&which)?;
        cian_core::os::properties(&path)
            .map_err(|e| anyhow::anyhow!("開けませんでした: {e}"))?;
        Ok(serde_json::json!({ "shown": name }))
    }
}
