//! `:du` で、ディレクトリの容量を別スレッドで集計する。直下の項目を大きい順に、バーと割合を付けて並べる。
//! Enter でフォルダの中へ入り、`-` で親へ戻る。どこが容量を使っているかをたどれるようにするためである。

use std::path::PathBuf;

use super::*;

impl App {
    /// `dir` の容量の集計を別スレッドで始める。集計中に呼ばれた場合は、始めずにメッセージを出す。
    pub(crate) fn start_du(&mut self, dir: PathBuf) {
        if self.du_job.is_some() {
            self.message = Some(tr(self.lang, "already analysing…", "解析中です…").into());
            return;
        }
        let (tx, rx) = std::sync::mpsc::channel();
        let worker_dir = dir.clone();
        std::thread::spawn(move || {
            let cancel = std::sync::atomic::AtomicBool::new(false);
            let mut on_progress = |_n: u64| {};
            let entries = cian_core::du::analyze(&worker_dir, &cancel, &mut on_progress);
            let _ = tx.send((worker_dir, entries));
        });
        self.du_job = Some(rx);
        self.message = Some(tr(self.lang, "analysing disk usage…", "容量を解析中…").into());
    }

    /// カーソル位置のフォルダを集計する。フォルダでない場合は、アクティブなペインのディレクトリを集計する。
    pub(crate) fn start_du_here(&mut self) {
        let dir = self
            .active_pane()
            .map(|p| {
                // カーソルがフォルダにある場合はフォルダを、無い場合はペインのディレクトリ全体を対象にする。
                match p.selected().filter(|e| e.is_dir && !e.is_parent) {
                    Some(e) => e.path.clone(),
                    None => p.cwd.clone(),
                }
            })
            .unwrap_or_else(|| PathBuf::from("."));
        self.start_du(dir);
    }

    /// 終わった集計を受け取り、容量のダイアログを開く。結果か失敗を受け取った場合に true を返す。
    pub(crate) fn poll_du(&mut self) -> bool {
        let Some(rx) = &self.du_job else { return false };
        match rx.try_recv() {
            Ok((dir, entries)) => {
                self.du_job = None;
                let total: u64 = entries.iter().map(|e| e.size).sum();
                self.open_popup(Popup::DiskUsage { dir, entries, total, cursor: 0, scroll: 0 });
                self.message = None;
                true
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => false,
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                self.du_job = None;
                self.message = Some(tr(self.lang, "disk-usage analysis failed", "容量の解析に失敗しました").into());
                true
            }
        }
    }

    /// 選択中の行がディレクトリの場合に、中を集計し直す。ファイルの行では何もしない。
    pub(crate) fn du_enter(&mut self) {
        let Popup::DiskUsage { entries, cursor, .. } = &self.popup else { return };
        let Some(e) = entries.get(*cursor) else { return };
        if e.is_dir {
            let dir = e.path.clone();
            self.popup = Popup::None;
            self.start_du(dir);
        }
    }

    /// 親ディレクトリへ移り、集計し直す。
    pub(crate) fn du_parent(&mut self) {
        let Popup::DiskUsage { dir, .. } = &self.popup else { return };
        let Some(parent) = dir.parent().map(|p| p.to_path_buf()) else { return };
        self.popup = Popup::None;
        self.start_du(parent);
    }
}
