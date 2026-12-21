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
    // A link from the preview, in the desktop's browser.
    pub(super) fn on_openurl(&mut self, req: &Request) -> anyhow::Result<serde_json::Value> {
        let url = arg(req, "url");
        let lower = url.to_ascii_lowercase();
        // Checked again here, not only where the HTML was built. The
        // window is not the place a scheme should be trusted from.
        if !(lower.starts_with("http://") || lower.starts_with("https://")
            || lower.starts_with("mailto:"))
        {
            anyhow::bail!("開けないリンクです: {url}");
        }
        cian_core::proc::open_with_desktop(&url)?;
        Ok(serde_json::json!({ "opened": url }))
    }

    // Hand the file to Finder / Explorer, with it selected.
    //
    // The way out of cian into the rest of the machine: a file manager
    // that cannot say "show me this where the OS shows things" is a
    // place you have to leave by hand.
    // The three ways of handing a file to the desktop. All of them are
    // `cian_core::os` now, which is the terminal build's implementation
    // — this one used to be written here, and it built Explorer's
    // argument with `Command::arg`, so a path holding a space (a
    // OneDrive-redirected Desktop, say) was mis-quoted and Explorer
    // silently opened Documents. One verb, one implementation.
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
