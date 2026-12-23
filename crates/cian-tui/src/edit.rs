//! 利用者のエディタ（`editor` の設定 → `$VISUAL`/`$EDITOR` → `PATH` の nvim・vim・vi）を起動する。
//! cian の画面の中断と復帰は [`crate::run_loop`] が行い、`edit.rs` は起動するエディタと編集の予約を決める。

use std::path::{Path, PathBuf};

use crate::{theme::Lang, tr, App, Popup};

/// 編集の予約である。エディタが開くファイルと、終了した後の処理を持つ。
pub(crate) struct PendingEdit {
    pub path: PathBuf,
    pub kind: EditKind,
}

/// 編集の目的を表す。エディタが終了した後の処理を決める。
pub(crate) enum EditKind {
    /// 通常のファイルである。終了後にペインを読み直し、ビューアから始めた編集なら `title` の名前で開き直す。
    File { title: String, reopen_viewer: bool },
    /// 一括リネームである。`path` は1行に1つの名前を書いた一時ファイルである。
    /// 終了後に各行を `names` と順に照合し、変わった行のファイルを `dir` の中で改名する。
    BulkRename { dir: PathBuf, names: Vec<String> },
}

impl App {
    /// ビューアの `E` の処理で、表示中のファイルを編集し、終わるとビューアへ戻る。
    pub(crate) fn edit_viewed_file(&mut self) {
        if let Popup::Viewer { path, title, .. } = &self.popup {
            self.pending_edit = Some(PendingEdit {
                path: path.clone(),
                kind: EditKind::File { title: title.clone(), reopen_viewer: true },
            });
        }
    }

    /// `:edit` と `:e` の処理で、アクティブなペインのカーソルの下にあるファイルを編集する。
    pub(crate) fn edit_selected_file(&mut self) {
        let Some(p) = self.active_pane() else { return };
        match p.selected().filter(|e| !e.is_parent) {
            Some(e) if !e.is_dir => {
                self.pending_edit = Some(PendingEdit {
                    path: e.path.clone(),
                    kind: EditKind::File { title: e.name.clone(), reopen_viewer: false },
                });
            }
            Some(_) => self.message = Some(tr(self.lang, "that is a directory", "ディレクトリです").into()),
            None => self.message = Some(tr(self.lang, "nothing to edit", "編集対象がありません").into()),
        }
    }

    /// `:renamelist` の処理で、マークした項目（無ければ全項目）の名前を一時ファイルに並べ、エディタで開く。
    /// 保存して終了すると、変わった行を改名する。2つの名前の入れ替えもできる。
    pub(crate) fn start_editor_rename(&mut self) {
        if self.active_pane().map(|p| p.is_remote()).unwrap_or(false) {
            self.message = Some(tr(
                self.lang,
                "bulk rename works on local panes only",
                "一括リネームはローカルペインのみ対応",
            ).into());
            return;
        }
        let Some(p) = self.active_pane() else { return };
        let dir = p.cwd.clone();
        // ペインに表示している順に並べる。マークがある場合はマークした項目に絞る。
        let names: Vec<String> = if p.mark_count() > 0 {
            p.entries
                .iter()
                .filter(|e| !e.is_parent && p.marks.contains(&e.path))
                .map(|e| e.name.clone())
                .collect()
        } else {
            p.entries.iter().filter(|e| !e.is_parent).map(|e| e.name.clone()).collect()
        };
        if names.is_empty() {
            self.message = Some(tr(self.lang, "nothing to rename", "リネーム対象がありません").into());
            return;
        }
        // 同じプロセスの2つのペインや2つの試験が一覧のファイルを共用しないように、pid に連番を足す。
        static SEQ: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let seq = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let list = std::env::temp_dir()
            .join(format!("cian-rename-{}-{}.txt", std::process::id(), seq));
        let body = names.join("\n") + "\n";
        if std::fs::write(&list, body).is_err() {
            self.message = Some(tr(self.lang, "cannot write temp file", "一時ファイルを作れません").into());
            return;
        }
        self.pending_edit = Some(PendingEdit {
            path: list,
            kind: EditKind::BulkRename { dir, names },
        });
    }

    /// 編集した名前の一覧を検査し、変わった項目を改名する。エディタが終了コード 0 で終わった場合だけ呼ばれる。
    /// 誤りが1つでもあれば全体を中止する。一部だけ改名した状態は、元に戻す手間が大きいためである。
    pub(crate) fn finish_editor_rename(&mut self, list: &Path, dir: &Path, old: &[String]) {
        let edited = match std::fs::read_to_string(list) {
            Ok(s) => s,
            Err(e) => {
                self.message = Some(if self.lang == Lang::Ja {
                    format!("一括リネームに失敗しました: {e}")
                } else {
                    format!("bulk rename: {e}")
                });
                return;
            }
        };
        let _ = std::fs::remove_file(list);
        let new: Vec<String> =
            edited.lines().map(|l| l.trim_end_matches('\r').to_string()).collect();
        let pairs = match plan_bulk_rename(old, &new) {
            Ok(p) => p,
            Err(e) => {
                self.message = Some(tr_plan_error(self.lang, &e));
                return;
            }
        };
        if pairs.is_empty() {
            self.message = Some(tr(self.lang, "no names changed", "名前の変更はありません").into());
            return;
        }
        // 改名は、断る条件と巻き戻しも含めて `ops::rename_batch` に任せる。
        // 別の実装を持つと、同じ操作の結果が端末版とウィンドウ版で食い違うためである。
        match cian_core::ops::rename_batch(dir, &pairs) {
            Ok(done) => {
                self.message = Some(if self.lang == crate::Lang::Ja {
                    format!("{} 件リネームしました", done)
                } else {
                    format!("renamed {} file(s)", done)
                });
            }
            Err(why) => self.say_rename_refused(&why),
        }
        if let Some(p) = self.active_pane_mut() {
            p.clear_marks();
        }
        self.reload_both();
    }

    /// 一括リネームが失敗した理由を表示する。元の名前に戻せないファイルがある場合は、今の名前の一覧を開く。
    /// 状態行は1行で、残ったファイルをすべて表示できないためである。
    pub(crate) fn say_rename_refused(&mut self, why: &cian_core::ops::Refused) {
        use cian_core::ops::Refused;
        let said = match why {
            Refused::Exists(name) => format!(
                "{}: {name}",
                tr(self.lang, "a name already exists", "既に存在する名前があります")
            ),
            Refused::Duplicate(name) => format!(
                "{}: {name}",
                tr(self.lang, "two names go to the same one", "同じ名前に変わる項目が2つあります")
            ),
            Refused::Failed { .. } => {
                format!("{}: {why}", tr(self.lang, "every name was put back", "すべて元の名前に戻しました"))
            }
            Refused::Stranded { name, why, left } => {
                let mut lines = vec![
                    tr(self.lang, "bulk rename failed, and these files could not be put back:",
                        "一括リネームに失敗し、次のファイルを元の名前に戻せませんでした").to_string(),
                    String::new(),
                ];
                for (from, now) in left {
                    let here = now.file_name().unwrap_or_default().to_string_lossy();
                    lines.push(format!("{}  →  {here}", from.display()));
                }
                lines.push(String::new());
                lines.push(format!("{}: {name}: {why}", tr(self.lang, "cause", "失敗した理由")));
                self.open_popup(crate::Popup::Notice { lines });
                return;
            }
        };
        self.message = Some(format!(
            "{}. {said}",
            tr(self.lang, "bulk rename cancelled", "一括リネームを中止しました")
        ));
    }

    /// カーソルの下のファイルを新しいシェルのタブで編集する。`forced` は `:vim` などが指定するエディタである。
    /// `None` では設定から選ぶ。エディタが見つからない場合は、理由を表示して何もしない。
    pub(crate) fn edit_in_new_tab(&mut self, forced: Option<&str>) {
        let path = match self.active_pane().and_then(|p| p.selected()) {
            Some(e) if e.is_parent => None,
            Some(e) if e.is_dir => {
                self.message = Some(tr(self.lang, "that is a directory", "ディレクトリです").into());
                return;
            }
            Some(e) => Some(e.path.clone()),
            None => None,
        };
        let Some(path) = path else {
            self.message = Some(tr(self.lang, "nothing to edit", "編集対象がありません").into());
            return;
        };
        let words = match forced {
            // PATH に無いエディタも、cian の隣に置いてあれば使う。vim をインストールできない環境でも `:vim` を使うためである。
            // 判断は `cian_core::editor::named` が持ち、ウィンドウ版の `whichedit` と共用する。
            Some(name) => match cian_core::editor::named(name) {
                Some(cmd) => vec![cmd],
                None if matches!(name, "vi" | "vim") => {
                    self.message = Some(tr(
                        self.lang,
                        "vim is not on PATH. put one in a vim folder next to cian, or install it",
                        "vim が PATH にありません。cian の隣の vim フォルダに置くか、インストールしてください",
                    ).into());
                    return;
                }
                None => {
                    self.message = Some(if self.lang == crate::theme::Lang::Ja {
                        format!("{name} が PATH にありません")
                    } else {
                        format!("{name} is not on PATH")
                    });
                    return;
                }
            },
            None => match crate::edit::resolve_editor(&self.config) {
                Some(w) => w,
                None => {
                    self.message = Some(tr(
                        self.lang,
                        "no editor found. put one in a vim folder next to cian, or set cian.set_option(\"editor\", …)",
                        "エディタが見つかりません。cian の隣の vim フォルダに置くか、cian.set_option(\"editor\", …) を設定してください",
                    ).into());
                    return;
                }
            },
        };
        let cmd = editor_command_line(&words, &path);
        let cwd = self.shell_cwd();
        self.shell.new_tab_running(&cwd, cmd);
        self.focus(crate::FocusedPane::Shell);
        self.message = Some(if self.lang == crate::theme::Lang::Ja {
            format!("{} を新しいタブで編集します", path.display())
        } else {
            format!("editing {} in a new tab", path.display())
        });
    }
}

/// 編集した名前の一覧を受け付けない理由である。表示の言葉を後で選べるように、文ではなく値で返す。
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum PlanError {
    /// 行数が変わり、行とファイルの対応が取れない。
    CountMismatch { was: usize, now: usize },
    /// 行が空か、`.` または `..` である。
    BadName(String),
    /// 名前にパスの区切りを含む。改名の機能であり、移動はしない。
    HasSeparator(String),
    /// 2つの行が同じ名前になる。
    Duplicate(String),
}

/// 編集した行を元の名前と順に照合し、変わった組か、受け付けない理由を返す。
/// ファイルに触れないため、ファイルを用意せずに試験できる。
pub(crate) fn plan_bulk_rename(
    old: &[String],
    new: &[String],
) -> Result<Vec<(String, String)>, PlanError> {
    if old.len() != new.len() {
        return Err(PlanError::CountMismatch { was: old.len(), now: new.len() });
    }
    let mut seen = std::collections::HashSet::new();
    for n in new {
        if n.is_empty() || n == "." || n == ".." {
            return Err(PlanError::BadName(n.clone()));
        }
        if n.contains('/') || n.contains('\\') {
            return Err(PlanError::HasSeparator(n.clone()));
        }
        if !seen.insert(n.as_str()) {
            return Err(PlanError::Duplicate(n.clone()));
        }
    }
    Ok(old
        .iter()
        .zip(new)
        .filter(|(o, n)| o != n)
        .map(|(o, n)| (o.clone(), n.clone()))
        .collect())
}

/// 受け付けなかった一覧について、利用者に表示する文を返す。
pub(crate) fn tr_plan_error(lang: crate::Lang, e: &PlanError) -> String {
    let ja = lang == crate::Lang::Ja;
    match e {
        PlanError::CountMismatch { was, now } => {
            if ja {
                format!("一括リネームを中止しました。行数が変わっています（{was} → {now}）。行の追加・削除はできません")
            } else {
                format!("bulk rename cancelled. line count changed ({was} → {now}). add or remove no lines")
            }
        }
        PlanError::BadName(n) => {
            if ja {
                format!("一括リネームを中止しました。無効な名前です: {n:?}")
            } else {
                format!("bulk rename cancelled. invalid name: {n:?}")
            }
        }
        PlanError::HasSeparator(n) => {
            if ja {
                format!("一括リネームを中止しました。名前にパスの区切りは使えません: {n}")
            } else {
                format!("bulk rename cancelled. path separators not allowed: {n}")
            }
        }
        PlanError::Duplicate(n) => {
            if ja {
                format!("一括リネームを中止しました。名前が重複しています: {n}")
            } else {
                format!("bulk rename cancelled. duplicate name: {n}")
            }
        }
    }
}

/// 使うエディタのコマンドを、ファイルの引数を付けずに返す。
pub(crate) fn resolve_editor(config: &cian_lua::Config) -> Option<Vec<String>> {
    // 判断は `cian_core::editor` に任せる。端末版だけで決めると、`editor` の設定がウィンドウ版に適用されなくなる。
    cian_core::editor::resolve(config.options.editor.as_deref())
}

/// エディタのコマンドの語とファイルから、シェルに渡す1行を作る。引用符は語ごとに付ける。
/// 全体に付けると `code -w` が1つの実行ファイル名になり、付けないと空白を含むパスが2語に割れるためである。
pub(crate) fn editor_command_line(words: &[String], path: &std::path::Path) -> String {
    let quoted: Vec<String> =
        words.iter().map(|w| cian_core::editor::shell_word(w)).collect();
    format!("{} \"{}\"", quoted.join(" "), path.display())
}

#[cfg(test)]
mod tests {
    use super::*;

    // エディタの選び方の試験は、判断を持つ `cian-core/src/editor.rs` に置く。

    fn v(names: &[&str]) -> Vec<String> {
        names.iter().map(|s| s.to_string()).collect()
    }

    /// 変わらない行は飛ばし、変わった行だけを改名の組にし、対応が取れない一覧は全体を断ることを確かめる。
    /// 失敗すると、一部だけ改名された状態が残るか、別のファイルが改名される。
    #[test]
    fn rename_plan_pairs_changes_and_rejects_broken_lists() {
        let old = v(&["a.txt", "b.txt", "c.txt"]);
        assert_eq!(
            plan_bulk_rename(&old, &v(&["a.txt", "b2.txt", "c.txt"])),
            Ok(vec![("b.txt".into(), "b2.txt".into())]),
        );
        // 2つの名前の入れ替えは受け付ける。改名の順序は、実行する側が決める。
        assert_eq!(
            plan_bulk_rename(&old, &v(&["b.txt", "a.txt", "c.txt"])),
            Ok(vec![("a.txt".into(), "b.txt".into()), ("b.txt".into(), "a.txt".into())]),
        );
        assert_eq!(plan_bulk_rename(&old, &old), Ok(vec![]), "nothing changed");

        assert_eq!(
            plan_bulk_rename(&old, &v(&["a.txt", "b.txt"])),
            Err(PlanError::CountMismatch { was: 3, now: 2 }),
            "a deleted line is not a delete command"
        );
        assert_eq!(
            plan_bulk_rename(&old, &v(&["a.txt", "", "c.txt"])),
            Err(PlanError::BadName(String::new())),
        );
        assert_eq!(
            plan_bulk_rename(&old, &v(&["a.txt", "sub/b.txt", "c.txt"])),
            Err(PlanError::HasSeparator("sub/b.txt".into())),
            "rename, not move"
        );
        assert_eq!(
            plan_bulk_rename(&old, &v(&["same", "same", "c.txt"])),
            Err(PlanError::Duplicate("same".into())),
        );
    }
}
