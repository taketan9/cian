//! 書庫（zip・tar）の中をフォルダのように表示し、移動・閲覧・取り出しを行う。zip は中の追加・削除・改名もできる。
//! 行の [`cian_core::Entry`] のパスは書庫のパスと中の名前をつないだもので、ディスク上には無い。

use std::path::{Path, PathBuf};

use cian_core::archive::Member;

use crate::{theme::{trf, Lang}, tr, App, Pane};

// 書庫の一覧を作る関数は cian-core に置く。ウィンドウ版と同じ書庫で違う一覧を出さないためである。
use cian_core::archive::{archive_rows, members_under};

/// 書庫の中の一覧を保持する。tar.gz は一覧を取るだけで全体の展開が要り、キー操作のたびに読むと遅いためである。
/// 書庫の更新日時が変わった場合は、次の移動で読み直す。
pub(crate) struct ArchiveCache {
    pub path: PathBuf,
    mtime: Option<std::time::SystemTime>,
    pub members: Vec<Member>,
}

impl App {
    /// `archive` の中の一覧を返す。保持していない場合と、更新日時が変わった場合は読み直す。
    fn archive_members(&mut self, archive: &Path) -> Result<Vec<Member>, String> {
        let mtime = std::fs::metadata(archive).ok().and_then(|m| m.modified().ok());
        if let Some(c) = &self.archive_cache {
            if c.path == archive && c.mtime == mtime {
                return Ok(c.members.clone());
            }
        }
        let members = cian_core::archive::list(archive).map_err(|e| e.to_string())?;
        self.archive_cache =
            Some(ArchiveCache { path: archive.to_path_buf(), mtime, members: members.clone() });
        Ok(members)
    }

    /// 書庫のファイルで `Enter` を押すと、書庫の中を表示する。`sub` は書庫の中のフォルダで、空は最上位を表す。
    pub(crate) fn enter_archive(&mut self, archive: PathBuf, sub: String) {
        let members = match self.archive_members(&archive) {
            Ok(m) => m,
            Err(e) => {
                self.message = Some(if self.lang == Lang::Ja {
                    format!("書庫として読めません: {e}")
                } else {
                    format!("not a readable archive: {e}")
                });
                return;
            }
        };
        let rows = archive_rows(&archive, &members, &sub);
        if let Some(p) = self.active_pane_mut() {
            p.enter_archive(archive, sub, rows);
        }
    }

    /// 書庫の中で1つ上のフォルダへ移る。最上位にいる場合は書庫を出て、書庫のファイルにカーソルを置く。
    pub(crate) fn archive_go_up(&mut self) {
        let Some((archive, sub)) =
            self.active_pane().and_then(|p| p.archive_view()).map(|(a, s)| (a.to_path_buf(), s.to_string()))
        else {
            return;
        };
        if sub.is_empty() {
            // 書庫を出て、書庫のあるフォルダを表示する。
            let dir = archive.parent().map(|p| p.to_path_buf());
            let name = archive.file_name().map(|s| s.to_string_lossy().into_owned());
            if let (Some(dir), Some(p)) = (dir, self.active_pane_mut()) {
                let _ = p.jump_to(dir);
                if let Some(name) = name {
                    if let Some(i) = p.entries.iter().position(|e| e.name == name) {
                        p.cursor = i;
                    }
                }
            }
            return;
        }
        // "a/b/" は "a/" に、"a/" は "" にする。
        let parent = sub
            .trim_end_matches('/')
            .rsplit_once('/')
            .map(|(head, _)| format!("{head}/"))
            .unwrap_or_default();
        let child = sub.trim_end_matches('/').rsplit('/').next().map(|s| s.to_string());
        self.enter_archive(archive, parent);
        // 通常のフォルダの移動と同じく、出てきたフォルダにカーソルを置く。
        if let (Some(child), Some(p)) = (child, self.active_pane_mut()) {
            if let Some(i) = p.entries.iter().position(|e| e.name == child) {
                p.cursor = i;
            }
        }
    }

    /// 書庫の中の行で `Enter` を押すと、フォルダなら中へ移り、ファイルなら F3 と同じくビューアで開く。
    /// 書庫の中のファイルはディスク上に無く、OS の関連付けでは開けないためである。
    pub(crate) fn archive_activate(&mut self) {
        let Some((archive, sub)) =
            self.active_pane().and_then(|p| p.archive_view()).map(|(a, s)| (a.to_path_buf(), s.to_string()))
        else {
            return;
        };
        let Some(e) = self.active_pane().and_then(|p| p.selected()).cloned() else { return };
        if e.is_parent {
            self.archive_go_up();
            return;
        }
        if e.is_dir {
            self.enter_archive(archive, format!("{}{}/", sub, e.name));
        } else {
            self.archive_view_member(&archive, &format!("{}{}", sub, e.name));
        }
    }

    /// 書庫の中のファイルを一時フォルダに取り出し、通常のビューアで開く。
    pub(crate) fn archive_view_member(&mut self, archive: &Path, member: &str) {
        const MAX_VIEW: u64 = 64 * 1024 * 1024;
        let size = self
            .archive_cache
            .as_ref()
            .and_then(|c| c.members.iter().find(|m| m.name.trim_end_matches('/') == member))
            .map(|m| m.size)
            .unwrap_or(0);
        if size > MAX_VIEW {
            self.message = Some(tr(
                self.lang,
                "member too large to view. copy it out instead",
                "大きすぎて閲覧できません。展開してから開いてください",
            ).into());
            return;
        }
        if cian_core::archive::zip_needs_password(archive) {
            self.message = Some(tr(
                self.lang,
                "encrypted zip. use :unzip to extract with the password",
                "暗号化された zip です。:unzip でパスワードを入力して展開してください",
            ).into());
            return;
        }
        // 一時フォルダの名前にプロセス番号と通し番号を入れ、同じ名前のファイルを続けて開いても重ならないようにする。
        static SEQ: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let seq = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let dest =
            std::env::temp_dir().join(format!("cian-arcview-{}-{}", std::process::id(), seq));
        let cancel = std::sync::atomic::AtomicBool::new(false);
        let mut sink = |_: &cian_core::progress::Progress| {};
        let mut ctl = cian_core::progress::Ctl { cancel: &cancel, on_progress: &mut sink };
        // 書庫の中のフォルダの部分を除き、一時フォルダの直下に置く。
        let strip = member.rsplit_once('/').map(|(h, _)| format!("{h}/")).unwrap_or_default();
        let report = cian_core::archive::extract(
            archive,
            &[member.to_string()],
            &dest,
            None,
            &strip,
            &mut ctl,
        );
        if let Some(err) = report.errors.first() {
            self.message = Some(if self.lang == Lang::Ja {
                format!("書庫の中のファイルを閲覧できません: {err}")
            } else {
                format!("view member: {err}")
            });
            return;
        }
        let base = member.rsplit('/').next().unwrap_or(member);
        let path = dest.join(base);
        let title = format!(
            "{}:{}",
            archive.file_name().map(|s| s.to_string_lossy()).unwrap_or_default(),
            member
        );
        // 取り出し元の書庫と名前を記録する。保存した内容を、一時ファイルではなく書庫に書き戻すためである。
        self.arc_edits
            .insert(path.clone(), (archive.to_path_buf(), member.to_string()));
        self.open_viewer_at(&path, &title, 0);
    }

    /// 編集したファイルを、同じ名前で書庫に書き戻す。`zip_modify` は、新しい書庫を作り終えてから元と入れ替える。
    /// 失敗した場合は、編集した内容が残る一時ファイルの場所を返す。利用者が書庫に保存できたと取り違えないためである。
    pub(crate) fn write_back_to_archive(&mut self, temp: &Path) -> Option<String> {
        let (archive, member) = self.arc_edits.get(temp)?.clone();
        let prefix = member.rsplit_once('/').map(|(h, _)| format!("{h}/")).unwrap_or_default();
        let cancel = std::sync::atomic::AtomicBool::new(false);
        let mut sink = |_: &cian_core::progress::Progress| {};
        let mut ctl = cian_core::progress::Ctl { cancel: &cancel, on_progress: &mut sink };
        let report = cian_core::archive::zip_modify(
            &archive,
            std::slice::from_ref(&member),
            &[],
            std::slice::from_ref(&temp.to_path_buf()),
            &prefix,
            &mut ctl,
        );
        match report.errors.first() {
            Some(e) => Some(trf!(
                self.lang,
                "{}: not written back: {e}. the edit is still in {}",
                "{} に書き戻せません: {e}。編集した内容は {} に残っています",
                archive.file_name().map(|s| s.to_string_lossy()).unwrap_or_default(),
                temp.display(),
            )),
            None => {
                self.archive_cache = None; // 一覧の大きさと日時が変わるため、読み直す
                None
            }
        }
    }

    /// 印を付けた行（無ければカーソルの行）を、表示しているフォルダからの相対パスで `dest` へ取り出す。
    /// ほかの転送と同じく、別のスレッドで実行して進み具合を表示する。
    pub(crate) fn archive_copy_out(&mut self, dest: PathBuf) {
        let Some((archive, sub)) =
            self.active_pane().and_then(|p| p.archive_view()).map(|(a, s)| (a.to_path_buf(), s.to_string()))
        else {
            return;
        };
        let Some(pane) = self.active_pane() else { return };
        // 選んだ行を書庫の中の名前にする。フォルダは、下にある全部の名前に広げる。
        let picked = picked_members(pane, &sub);
        if picked.is_empty() {
            self.message = Some(tr(self.lang, "nothing selected", "選択がありません").into());
            return;
        }
        let members: Vec<String> = match self.archive_members(&archive) {
            Ok(all) => picked
                .iter()
                .flat_map(|(prefix, is_dir)| {
                    if *is_dir {
                        members_under(&all, prefix)
                            .into_iter()
                            .map(|m| m.name.clone())
                            .collect::<Vec<_>>()
                    } else {
                        vec![prefix.clone()]
                    }
                })
                .collect(),
            Err(e) => {
                self.message = Some(e);
                return;
            }
        };
        // 表示しているフォルダを起点にする。`a/b/` で `c/` を取り出した結果を、dest/a/b/c/ ではなく dest/c/ にするためである。
        self.start_extract_stripped(archive, members, dest, sub);
    }
}


impl App {
    /// zip の変更を別のスレッドで実行する。終わった後に、書庫を表示しているペインを更新する
    /// （[`App::refresh_archive_panes`]）。
    pub(crate) fn run_zip_modify(
        &mut self,
        archive: PathBuf,
        drop_members: Vec<String>,
        rename_members: Vec<(String, String)>,
        add_sources: Vec<PathBuf>,
        add_prefix: String,
    ) {
        self.start_op("zip", move |ctl| {
            cian_core::archive::zip_modify(
                &archive,
                &drop_members,
                &rename_members,
                &add_sources,
                &add_prefix,
                ctl,
            )
        });
    }

    /// 反対のペインのファイルを zip に追加する。確認のダイアログで `y` を押した後に呼ばれる。
    pub(crate) fn confirm_zip_add(&mut self) -> anyhow::Result<()> {
        if let crate::Popup::ConfirmZipAdd { archive, sub, sources } = &self.popup {
            let (archive, sub, sources) = (archive.clone(), sub.clone(), sources.clone());
            self.popup = crate::Popup::None;
            self.run_zip_modify(archive, Vec::new(), Vec::new(), sources, sub);
        }
        Ok(())
    }

    pub(crate) fn confirm_zip_delete(&mut self) -> anyhow::Result<()> {
        if let crate::Popup::ConfirmZipDelete { archive, members, .. } = &self.popup {
            let (archive, members) = (archive.clone(), members.clone());
            self.popup = crate::Popup::None;
            self.run_zip_modify(archive, members, Vec::new(), Vec::new(), String::new());
        }
        Ok(())
    }

    /// 書庫の中の選んだ行を削除する前に、フォルダを中の名前に広げて確認のダイアログを出す。
    /// zip を書き換える操作のため、確認を省かない。
    pub(crate) fn archive_delete(&mut self) {
        let Some((archive, sub)) = self
            .active_pane()
            .and_then(|p| p.archive_view())
            .map(|(a, s)| (a.to_path_buf(), s.to_string()))
        else {
            return;
        };
        if !self.require_zip_writable(&archive) {
            return;
        }
        let Some(pane) = self.active_pane() else { return };
        let picked = picked_members(pane, &sub);
        if picked.is_empty() {
            self.message = Some(tr(self.lang, "nothing selected", "選択がありません").into());
            return;
        }
        let shown: Vec<String> = picked.iter().map(|(n, _)| n.clone()).collect();
        let members: Vec<String> = match self.archive_members(&archive) {
            Ok(all) => picked
                .iter()
                .flat_map(|(prefix, is_dir)| {
                    if *is_dir {
                        members_under(&all, prefix).into_iter().map(|m| m.name.clone()).collect()
                    } else {
                        vec![prefix.clone()]
                    }
                })
                .collect(),
            Err(e) => {
                self.message = Some(e);
                return;
            }
        };
        self.popup = crate::Popup::ConfirmZipDelete { archive, members, shown };
    }

    /// zip 形式の書庫かを確かめ、違う場合は変更できないことを表示する。
    /// tar の変更は全体の作り直しが要るため、参照のみとする。
    pub(crate) fn require_zip_writable(&mut self, archive: &Path) -> bool {
        let name = archive.to_string_lossy().to_lowercase();
        let zip_like = [".zip", ".jar", ".xpi", ".whl", ".epub"].iter().any(|e| name.ends_with(e));
        if !zip_like {
            self.message = Some(tr(
                self.lang,
                "only zip archives can be modified (tar is read-only)",
                "変更できるのは zip のみです（tar は読み取り専用）",
            ).into());
        }
        zip_like
    }

    /// F2 で、カーソルの行の改名を始める。フォルダの場合は、下にある全部の名前を書き換える。
    pub(crate) fn archive_rename_start(&mut self) {
        let Some((archive, sub)) = self
            .active_pane()
            .and_then(|p| p.archive_view())
            .map(|(a, s)| (a.to_path_buf(), s.to_string()))
        else {
            return;
        };
        if !self.require_zip_writable(&archive) {
            return;
        }
        let Some(e) = self.active_pane().and_then(|p| p.selected()).cloned() else { return };
        if e.is_parent {
            return;
        }
        self.popup = crate::text_input(
            tr(self.lang, "rename in zip", "zip の中のリネーム"),
            tr(self.lang, "new name:", "新しい名前:"),
            e.name.clone(),
            crate::InputKind::RenameZipMember {
                archive,
                sub,
                from: e.name.clone(),
                is_dir: e.is_dir,
            },
        );
    }

    /// F2 の入力欄で確定した名前に変える。
    pub(crate) fn finish_zip_rename(
        &mut self,
        archive: PathBuf,
        sub: String,
        from: String,
        is_dir: bool,
        to: String,
    ) {
        if to.is_empty() || to == from || to.contains('/') || to.contains('\\') {
            self.message = Some(tr(self.lang, "invalid name", "無効な名前です").into());
            return;
        }
        let old_prefix = format!("{}{}", sub, from);
        let new_prefix = format!("{}{}", sub, to);
        let pairs: Vec<(String, String)> = if is_dir {
            match self.archive_members(&archive) {
                Ok(all) => members_under(&all, &old_prefix)
                    .into_iter()
                    .map(|m| {
                        let tail = m.name[old_prefix.len()..].to_string();
                        (m.name.clone(), format!("{}{}", new_prefix, tail))
                    })
                    .collect(),
                Err(e) => {
                    self.message = Some(e);
                    return;
                }
            }
        } else {
            vec![(old_prefix, new_prefix)]
        };
        self.run_zip_modify(archive, Vec::new(), pairs, Vec::new(), String::new());
    }

    /// zip の変更が終わった後に、書庫を表示しているペインの一覧を作り直す。
    /// 表示していたフォルダが無くなった場合は、残っている一番近い上のフォルダを表示する。
    pub(crate) fn refresh_archive_panes(&mut self) {
        use crate::FocusedPane;
        self.archive_cache = None;
        for side in [FocusedPane::Left, FocusedPane::Right] {
            let Some((archive, mut sub)) = self
                .side_pane(side)
                .archive_view()
                .map(|(a, s)| (a.to_path_buf(), s.to_string()))
            else {
                continue;
            };
            let members = match self.archive_members(&archive) {
                Ok(m) => m,
                Err(_) => {
                    // 書庫のファイルが無くなった場合は、書庫のあったフォルダを表示する。
                    if let Some(dir) = archive.parent().map(|p| p.to_path_buf()) {
                        let _ = self.side_pane_mut(side).jump_to(dir);
                    }
                    continue;
                }
            };
            while !sub.is_empty() && !members.iter().any(|m| m.name.starts_with(sub.as_str())) {
                sub = sub
                    .trim_end_matches('/')
                    .rsplit_once('/')
                    .map(|(h, _)| format!("{h}/"))
                    .unwrap_or_default();
            }
            let rows = archive_rows(&archive, &members, &sub);
            self.side_pane_mut(side).enter_archive(archive, sub, rows);
        }
    }
}

/// 書庫の中を表示しているペインで、印を付けた行（無ければカーソルの行）を、書庫の中の名前とフォルダかどうかの組にする。
/// `sub` は表示している書庫の中のフォルダで、名前の頭に付ける。親フォルダの行は含めない。
fn picked_members(pane: &Pane, sub: &str) -> Vec<(String, bool)> {
    if pane.mark_count() > 0 {
        pane.entries
            .iter()
            .filter(|e| !e.is_parent && pane.marks.contains(&e.path))
            .map(|e| (format!("{}{}", sub, e.name), e.is_dir))
            .collect()
    } else {
        match pane.selected().filter(|e| !e.is_parent) {
            Some(e) => vec![(format!("{}{}", sub, e.name), e.is_dir)],
            None => Vec::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

// 書庫の一覧を作る関数は cian-core に置く。ウィンドウ版と同じ書庫で違う一覧を出さないためである。
use cian_core::archive::{archive_rows, members_under};

    fn m(name: &str, is_dir: bool, size: u64) -> Member {
        Member { name: name.to_string(), is_dir, size, compressed: 0 }
    }

    /// 直下の行だけを出し、名前だけから分かるフォルダも出すことを確かめる。順は `..`・フォルダ・ファイルである。
    #[test]
    fn rows_show_direct_children_with_implied_dirs() {
        let members = vec![
            m("top.txt", false, 3),
            m("a/", true, 0),
            m("a/b.txt", false, 1),
            m("a/c/d.txt", false, 2), // `a/c/` の行は書庫の中に無い
            m("z.txt", false, 9),
        ];
        let arc = Path::new("/tmp/x.zip");
        let names: Vec<String> =
            archive_rows(arc, &members, "").iter().map(|e| e.name.clone()).collect();
        assert_eq!(names, vec!["..", "a", "top.txt", "z.txt"]);

        let inside: Vec<(String, bool)> = archive_rows(arc, &members, "a/")
            .iter()
            .map(|e| (e.name.clone(), e.is_dir))
            .collect();
        assert_eq!(
            inside,
            vec![
                ("..".to_string(), true),
                ("c".to_string(), true), // a/c/d.txt の名前から分かるフォルダである
                ("b.txt".to_string(), false),
            ]
        );
    }

    #[test]
    fn members_under_expands_a_directory_prefix() {
        let members =
            vec![m("a/", true, 0), m("a/b.txt", false, 1), m("a/c/d.txt", false, 2), m("ab.txt", false, 1)];
        let names: Vec<&str> = members_under(&members, "a").iter().map(|m| m.name.as_str()).collect();
        assert_eq!(names, vec!["a/", "a/b.txt", "a/c/d.txt"], "ab.txt is not under a/");
    }
}
