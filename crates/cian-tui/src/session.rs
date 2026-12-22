//! 終了時に、左右のペインのフォルダとフォーカスのある側を `session.json` に保存し、次の起動で復元する。
//! 引数にパスが無い起動だけで復元する。保存先は `init.lua` と同じ場所で、フォルダのパス以外は書かない。

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::{App, FocusedPane};

#[derive(Debug, Default, Serialize, Deserialize)]
pub(crate) struct Session {
    /// 左のペインで開いていたフォルダである。
    left: String,
    /// 右のペインで開いていたフォルダである。
    right: String,
    /// 右のペインにフォーカスがあったかを表す。false は左を表す。
    #[serde(default)]
    focused_right: bool,
}

impl Session {
    fn dir(s: &str) -> Option<PathBuf> {
        let p = PathBuf::from(s);
        p.is_dir().then_some(p)
    }
    /// 左のフォルダを返す。フォルダが既に無い場合は `None` を返す。
    pub(crate) fn left_dir(&self) -> Option<PathBuf> {
        Self::dir(&self.left)
    }
    /// 右のフォルダを返す。フォルダが既に無い場合は `None` を返す。
    pub(crate) fn right_dir(&self) -> Option<PathBuf> {
        Self::dir(&self.right)
    }
    pub(crate) fn focused_right(&self) -> bool {
        self.focused_right
    }
}

/// 保存してある `session.json` を読む。ファイルが無い場合と、読めない場合は `None` を返す。
pub(crate) fn restore() -> Option<Session> {
    let path = cian_lua::config_read_path("session.json").filter(|p| p.exists())?;
    let text = std::fs::read_to_string(path).ok()?;
    serde_json::from_str(&text).ok()
}

impl App {
    /// 左右のペインのフォルダとフォーカスの側を、終了時に `session.json` へ書く。
    /// 書けなくても通知しない。次の起動が初期のフォルダで始まるだけのためである。
    pub(crate) fn save_session(&self) {
        let Some(path) = cian_lua::config_write_path("session.json") else { return };
        let s = Session {
            left: self.left.active_ref().cwd.display().to_string(),
            right: self.right.active_ref().cwd.display().to_string(),
            focused_right: matches!(self.last_file_pane, FocusedPane::Right),
        };
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if let Ok(json) = serde_json::to_string_pretty(&s) {
            let _ = std::fs::write(path, json);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_and_resolves_existing_dirs_only() {
        let d = tempfile::tempdir().unwrap();
        let s = Session {
            left: d.path().display().to_string(),
            right: "/no/such/dir/xyzzy".into(),
            focused_right: true,
        };
        let json = serde_json::to_string(&s).unwrap();
        let back: Session = serde_json::from_str(&json).unwrap();
        assert_eq!(back.left_dir(), Some(d.path().to_path_buf()), "existing dir restored");
        assert_eq!(back.right_dir(), None, "a gone directory is dropped");
        assert!(back.focused_right());
    }

    #[test]
    fn a_missing_focus_field_defaults_to_left() {
        // `focused_right` の無いファイル（古い版や手書き）も読め、左にフォーカスを置くことを確かめる。
        let s: Session = serde_json::from_str(r#"{"left":"/a","right":"/b"}"#).unwrap();
        assert!(!s.focused_right());
    }
}
