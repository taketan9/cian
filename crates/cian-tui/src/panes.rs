//! ファイルのペインのタブ、シェルのタブと分割、シェルのパネルの操作を置く。構造体の定義は lib.rs にある。
//! シェルの非同期の起動、分割、フォーカスの移動、背景色、全画面のプログラムの判定を扱う。

use super::*;
use crate::secret_wait::ShellId;

impl PaneTabs {
    pub fn single(p: Pane) -> Self {
        Self { tabs: vec![p], active: 0 }
    }
    pub fn active_ref(&self) -> &Pane { &self.tabs[self.active] }
    pub fn active_mut(&mut self) -> &mut Pane { &mut self.tabs[self.active] }
    /// すべてのタブのペインを返す。隠しファイルの表示のように、全部のタブに反映する設定で使う。
    pub fn all_mut(&mut self) -> impl Iterator<Item = &mut Pane> {
        self.tabs.iter_mut()
    }
    pub fn next_tab(&mut self) {
        if !self.tabs.is_empty() {
            self.active = (self.active + 1) % self.tabs.len();
        }
    }
    pub fn prev_tab(&mut self) {
        if !self.tabs.is_empty() {
            self.active = (self.active + self.tabs.len() - 1) % self.tabs.len();
        }
    }
    pub fn select(&mut self, idx: usize) {
        if idx < self.tabs.len() { self.active = idx; }
    }
    pub fn add_clone(&mut self) -> Result<()> {
        let cwd = self.active_ref().cwd.clone();
        self.tabs.push(Pane::new(cwd)?);
        self.active = self.tabs.len() - 1;
        Ok(())
    }
    pub fn close_active(&mut self) {
        if self.tabs.len() > 1 {
            self.tabs.remove(self.active);
            if self.active >= self.tabs.len() {
                self.active = self.tabs.len() - 1;
            }
        }
    }
}

impl ShellTab {
    pub(crate) fn new(session: PtySession) -> Self {
        Self { nodes: vec![Some(Node::Leaf { session, bg: None })], root: 0, active: 0, name: String::new() }
    }

    pub(crate) fn alloc(&mut self, node: Node) -> usize {
        if let Some(i) = self.nodes.iter().position(|n| n.is_none()) {
            self.nodes[i] = Some(node);
            i
        } else {
            self.nodes.push(Some(node));
            self.nodes.len() - 1
        }
    }

    pub(crate) fn active_pane(&self) -> Option<&PtySession> {
        match self.nodes.get(self.active).and_then(|n| n.as_ref()) {
            Some(Node::Leaf { session, .. }) => Some(session),
            _ => None,
        }
    }
    pub(crate) fn active_pane_mut(&mut self) -> Option<&mut PtySession> {
        match self.nodes.get_mut(self.active).and_then(|n| n.as_mut()) {
            Some(Node::Leaf { session, .. }) => Some(session),
            _ => None,
        }
    }

    pub(crate) fn collect_leaves(&self, i: usize, out: &mut Vec<usize>) {
        match self.nodes.get(i).and_then(|n| n.as_ref()) {
            Some(Node::Leaf { .. }) => out.push(i),
            Some(Node::Split { first, second, .. }) => {
                self.collect_leaves(*first, out);
                self.collect_leaves(*second, out);
            }
            None => {}
        }
    }
    pub(crate) fn leaves(&self) -> Vec<usize> {
        let mut v = Vec::new();
        if self.nodes.get(self.root).map(|n| n.is_some()).unwrap_or(false) {
            self.collect_leaves(self.root, &mut v);
        }
        v
    }

    pub(crate) fn first_leaf(&self, i: usize) -> usize {
        match self.nodes.get(i).and_then(|n| n.as_ref()) {
            Some(Node::Split { first, .. }) => self.first_leaf(*first),
            _ => i,
        }
    }

    pub(crate) fn parent_of(&self, child: usize) -> Option<(usize, bool)> {
        for (i, n) in self.nodes.iter().enumerate() {
            if let Some(Node::Split { first, second, .. }) = n {
                if *first == child {
                    return Some((i, true));
                }
                if *second == child {
                    return Some((i, false));
                }
            }
        }
        None
    }

    /// 選択中のペインから上へたどり、`want` の向きの最も近い分割の番号を返す。大きさを変えるキーが動かす境界を選ぶ。
    /// 左右の矢印は左右に並ぶ分割を、上下の矢印は上下に並ぶ分割を対象にする。
    pub(crate) fn nearest_split(&self, want: SplitDir) -> Option<usize> {
        let mut child = self.active;
        while let Some((parent, _)) = self.parent_of(child) {
            if let Some(Node::Split { dir, .. }) = self.nodes.get(parent).and_then(|n| n.as_ref()) {
                if *dir == want {
                    return Some(parent);
                }
            }
            child = parent;
        }
        None
    }

    /// 分割の割合を `delta` だけ動かす。どちらのペインも消えない範囲に収める。
    pub(crate) fn nudge_split(&mut self, node: usize, delta: i16) {
        if let Some(Node::Split { ratio, .. }) =
            self.nodes.get_mut(node).and_then(|n| n.as_mut())
        {
            let next = (*ratio as i16 + delta).clamp(MIN_SPLIT_PCT as i16, 100 - MIN_SPLIT_PCT as i16);
            *ratio = next as u16;
        }
    }

    /// 選択中のペインを `dir` の向きに分け、新しいペインを選択中にする。
    pub(crate) fn split(&mut self, dir: SplitDir, new_session: PtySession) {
        self.split_from(self.active, dir, 50, new_session);
    }

    /// `old` のペインを分け、元のペインに `ratio` パーセントを残す。`old` がペインではない場合は選択中のペインを分ける。
    /// 番号で指定するのは、シェルの起動を待つ間に、選択中のペインが変わる場合があるためである。
    pub(crate) fn split_from(&mut self, old: usize, dir: SplitDir, ratio: u16, new_session: PtySession) {
        let old = if matches!(self.nodes.get(old).and_then(|n| n.as_ref()), Some(Node::Leaf { .. })) {
            old
        } else {
            self.active
        };
        if !matches!(self.nodes.get(old).and_then(|n| n.as_ref()), Some(Node::Leaf { .. })) {
            return;
        }
        let new_leaf = self.alloc(Node::Leaf { session: new_session, bg: None });
        let split_idx = self.alloc(Node::Split { dir, first: old, second: new_leaf, ratio: ratio.clamp(5, 95) });
        if old == self.root {
            self.root = split_idx;
        } else if let Some((p, is_first)) = self.parent_of(old) {
            if let Some(Node::Split { first, second, .. }) = self.nodes[p].as_mut() {
                if is_first {
                    *first = split_idx;
                } else {
                    *second = split_idx;
                }
            }
        }
        self.active = new_leaf;
    }

    pub(crate) fn focus_next(&mut self, forward: bool) {
        let leaves = self.leaves();
        if leaves.is_empty() {
            return;
        }
        let pos = leaves.iter().position(|&l| l == self.active).unwrap_or(0);
        let n = leaves.len();
        let np = if forward { (pos + 1) % n } else { (pos + n - 1) % n };
        self.active = leaves[np];
    }

    /// 選択中のペインを閉じ、隣のペインが分割の場所を引き継ぐ。タブが空になった場合に true を返す。
    pub(crate) fn close_active(&mut self) -> bool {
        let leaf = self.active;
        if !matches!(self.nodes.get(leaf).and_then(|n| n.as_ref()), Some(Node::Leaf { .. })) {
            return self.leaves().is_empty();
        }
        if leaf == self.root {
            self.nodes[leaf] = None;
            return true;
        }
        let (p, leaf_is_first) = match self.parent_of(leaf) {
            Some(x) => x,
            None => {
                self.nodes[leaf] = None;
                return self.leaves().is_empty();
            }
        };
        let sib = match self.nodes[p].as_ref() {
            Some(Node::Split { first, second, .. }) => {
                if leaf_is_first { *second } else { *first }
            }
            _ => return false,
        };
        if p == self.root {
            self.root = sib;
        } else if let Some((gp, p_is_first)) = self.parent_of(p) {
            if let Some(Node::Split { first, second, .. }) = self.nodes[gp].as_mut() {
                if p_is_first {
                    *first = sib;
                } else {
                    *second = sib;
                }
            }
        }
        self.nodes[leaf] = None;
        self.nodes[p] = None;
        self.active = self.first_leaf(sib);
        false
    }

    pub(crate) fn for_each_leaf_mut(&mut self, f: &mut dyn FnMut(&mut PtySession)) {
        for n in self.nodes.iter_mut() {
            if let Some(Node::Leaf { session: s, .. }) = n {
                f(s);
            }
        }
    }
}

impl ShellPane {
    /// 設定されたシェルの名前かパスを返す。
    pub(crate) fn command(&self) -> &str {
        &self.shell_cmd
    }

    pub(crate) fn new(shell_cmd: String) -> Self {
        Self {
            tabs: Vec::new(),
            active: 0,
            zoom_pane: false,
            rows: 24,
            cols: 80,
            shell_cmd,
            error: None,
            note: None,
            pending: Vec::new(),
            first: None,
            just_split: None,
            pending_tab_cmd: None,
            broadcast: false,
            sync_members: std::collections::BTreeSet::new(),
        }
    }

    /// 入力を、選択中のタブの全部のペインへ同時に送る状態かを返す。
    /// ペインが1つの場合は false を返す。送り先が1つで、同時に送る意味が無いためである。
    pub(crate) fn is_broadcasting(&self) -> bool {
        self.broadcast && self.active_pane_count() > 1
    }

    /// 選択中のタブの同時入力を `on` に合わせ、切り替えた後の状態を返す。
    /// ペインが1つだけの場合は、有効にしない。
    pub(crate) fn set_broadcast(&mut self, on: bool) -> bool {
        self.broadcast = on && self.active_pane_count() > 1;
        if !self.broadcast {
            self.sync_members.clear(); // 次の同時入力を、全部のペインが対象の状態から始める
        }
        self.broadcast
    }

    pub(crate) fn toggle_broadcast(&mut self) -> bool {
        self.set_broadcast(!self.broadcast)
    }

    /// `bytes` を、同時入力の対象のペインに送る。対象を選んでいない場合は、選択中のタブの全部のペインに送る。
    pub(crate) fn write_all_panes(&mut self, bytes: &[u8]) {
        let active = self.active;
        let members = self.sync_members.clone();
        if let Some(t) = self.tabs.get_mut(active) {
            for i in t.leaves() {
                if !members.is_empty() && !members.contains(&i) {
                    continue;
                }
                if let Some(Node::Leaf { session, .. }) = t.nodes.get_mut(i).and_then(|n| n.as_mut()) {
                    session.write_input(bytes);
                }
            }
        }
    }

    /// 選択中のペインを、同時入力の対象に加えるか外し、対象の数を返す。
    /// 対象が1つでもある場合は、対象のペインだけが入力を受け取る。
    pub(crate) fn toggle_sync_member(&mut self) -> usize {
        if let Some(id) = self.active_leaf_id() {
            if !self.sync_members.insert(id) {
                self.sync_members.remove(&id);
            }
        }
        self.sync_members.len()
    }

    pub(crate) fn count(&self) -> usize {
        self.tabs.len()
    }

    /// 表示しているタブの番号を返す。
    pub(crate) fn active_tab_index(&self) -> usize {
        self.active
    }

    /// タブ `i` の名前を返す。
    pub(crate) fn tab_name(&self, i: usize) -> Option<&str> {
        self.tabs.get(i).map(|t| t.name.as_str())
    }

    /// 選択中のタブに名前を付ける。空の名前を渡すと、番号の表示に戻る。
    pub(crate) fn rename_active(&mut self, name: String) {
        let at = self.active;
        if let Some(t) = self.tabs.get_mut(at) {
            t.name = name;
        }
    }

    pub(crate) fn active_tab(&self) -> Option<&ShellTab> {
        self.tabs.get(self.active)
    }

    /// 選択中のタブにあるペインの数を返す。
    pub(crate) fn active_pane_count(&self) -> usize {
        self.active_tab().map(|t| t.leaves().len()).unwrap_or(0)
    }

    /// 選択中のペインの番号を返す。マクロは番号を記録し、[`Self::split_leaf`] で同じペインを分ける。
    /// シェルの起動を待つ間に、選択中のペインが変わっても、分ける対象を保つためである。
    pub(crate) fn active_leaf_id(&self) -> Option<usize> {
        let t = self.active_tab()?;
        matches!(t.nodes.get(t.active), Some(Some(Node::Leaf { .. }))).then_some(t.active)
    }

    /// シェルやプログラムが設定した、選択中のペインの題名を返す。`user@host: cwd` の形が多い。空の場合は None を返す。
    pub(crate) fn active_title(&self) -> Option<String> {
        let t = self.active_tab()?;
        let s = match t.nodes.get(t.active).and_then(|n| n.as_ref()) {
            Some(Node::Leaf { session, .. }) => session,
            _ => return None,
        };
        let title = s.window_title().trim().to_string();
        if title.is_empty() { None } else { Some(title) }
    }

    /// 選択中のペインの順番と総数を返す。順番は1から数える。最大化している間の「1 / 3」の表示に使う。
    pub(crate) fn active_pane_position(&self) -> (usize, usize) {
        match self.active_tab() {
            Some(t) => {
                let leaves = t.leaves();
                let pos = leaves.iter().position(|&l| l == t.active).map(|i| i + 1).unwrap_or(1);
                (pos, leaves.len())
            }
            None => (1, 1),
        }
    }

    /// 選択中のペインの背景色を設定する。分割したペインを見分けるための色なので、ペインごとに持つ。
    pub(crate) fn set_active_pane_bg(&mut self, color: Option<Color>) {
        let active = self.active;
        if let Some(t) = self.tabs.get_mut(active) {
            let leaf = t.active;
            if let Some(Node::Leaf { bg, .. }) = t.nodes.get_mut(leaf).and_then(|n| n.as_mut()) {
                *bg = color;
            }
        }
    }

    /// 選択中のペインの背景色を返す。色の一覧で、今の色を選んだ状態にするために使う。
    pub(crate) fn active_pane_bg(&self) -> Option<Color> {
        let t = self.active_tab()?;
        match t.nodes.get(t.active).and_then(|n| n.as_ref()) {
            Some(Node::Leaf { bg, .. }) => *bg,
            _ => None,
        }
    }

    pub(crate) fn active_session(&self) -> Option<&PtySession> {
        self.active_tab().and_then(|t| t.active_pane())
    }

    pub(crate) fn active_session_mut(&mut self) -> Option<&mut PtySession> {
        self.tabs.get_mut(self.active).and_then(|t| t.active_pane_mut())
    }

    /// 選択中のシェルを見分ける値を返す。
    pub(crate) fn active_id(&self) -> Option<ShellId> {
        self.active_session().map(|s| Arc::downgrade(s.parser()))
    }

    /// `id` のシェルを、選択中かどうかに関係なく、すべてのタブのペインから探して返す。閉じている場合は None を返す。
    pub(crate) fn session_by_id(&mut self, id: &ShellId) -> Option<&mut PtySession> {
        self.tabs.iter_mut().flat_map(|t| t.nodes.iter_mut().flatten()).find_map(|n| match n {
            Node::Leaf { session, .. } if Arc::as_ptr(session.parser()) == id.as_ptr() => Some(session),
            _ => None,
        })
    }

    /// すべてのタブのシェルを、終わりを待たずに終了させる。cian を閉じるときに呼ぶ。
    /// 破棄の処理に任せると、Windows では終わらないシェルを待ち続けるためである（[`cian_pty::PtySession::kill_now`]）。
    pub(crate) fn kill_all(&mut self) {
        for tab in &mut self.tabs {
            for i in tab.leaves() {
                if let Some(Node::Leaf { session, .. }) =
                    tab.nodes.get_mut(i).and_then(|n| n.as_mut())
                {
                    session.kill_now();
                }
            }
        }
    }

    /// シェルを別のスレッドで起動する。結果は [`ShellPane::poll_pending`] が受け取る。
    /// 画面のスレッドで起動すると、設定の読み込みやネットワークで起動が遅い間、すべての入力が止まる。
    pub(crate) fn spawn_async(&mut self, cwd: &Path, kind: PendingKind) {
        let cwd = cwd.to_path_buf();
        let shell_cmd = self.shell_cmd.clone();
        let rows = self.rows.max(1);
        let cols = self.cols.max(1);
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            if cian_core::log::enabled() {
                cian_core::log::log(&format!("spawning shell {:?} in {}", shell_cmd, cwd.display()));
            }
            let result = PtySession::start(&cwd, &shell_cmd, rows, cols).map_err(|e| e.to_string());
            if cian_core::log::enabled() {
                match &result {
                    Ok((_, None)) => cian_core::log::log("shell spawned"),
                    Ok((_, Some(note))) => cian_core::log::log(&format!("shell: {note}")),
                    Err(e) => cian_core::log::log(&format!("shell spawn failed: {}", e)),
                }
            }
            let _ = tx.send(result);
        });
        self.pending.push(PendingSpawn { rx, kind });
        self.error = None;
    }

    /// 同じ種類の起動を待っているかを返す。
    pub(crate) fn is_pending(&self, kind: PendingKind) -> bool {
        self.pending.iter().any(|p| p.kind == kind)
    }

    /// シェルの起動を1つでも待っているかを返す。マクロは、前のペインができるのを待ってから次の分割を始める。
    pub(crate) fn busy(&self) -> bool {
        !self.pending.is_empty()
    }

    /// ペインがまだ無く、最初のシェルの起動を待っているかを返す。
    pub(crate) fn is_starting(&self) -> bool {
        self.tabs.is_empty() && !self.pending.is_empty()
    }

    /// タブが1つも無い場合に、最初のシェルの起動を始める。シェルに初めてフォーカスが移ったときに呼ぶ。
    pub(crate) fn ensure(&mut self, cwd: &Path) {
        if self.tabs.is_empty() && !self.is_pending(PendingKind::FirstTab) {
            self.first = None;
            self.spawn_async(cwd, PendingKind::FirstTab);
        }
    }

    /// 起動が終わったシェルをパネルに入れる。状態が変わり、描き直しが要る場合に true を返す。
    pub(crate) fn poll_pending(&mut self) -> bool {
        if self.pending.is_empty() {
            return false;
        }
        let mut changed = false;
        let mut still_pending = Vec::with_capacity(self.pending.len());
        for p in std::mem::take(&mut self.pending) {
            match p.rx.try_recv() {
                Ok(Ok((session, note))) => {
                    // 設定と違うシェルが起動した場合は、理由を表示する。表示が無いと、利用者は違うシェルが出た原因を確かめられない。
                    if let Some(note) = note {
                        self.note = Some(note);
                    }
                    self.install(session, p.kind);
                    changed = true;
                }
                Ok(Err(e)) => {
                    self.error = Some(e);
                    changed = true;
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => still_pending.push(p),
                // 起動のスレッドが、結果を送らずに異常終了した場合である。待ち続けないように、待ちの一覧から外す。
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    self.error = Some("shell spawn failed unexpectedly".to_string());
                    changed = true;
                }
            }
        }
        self.pending = still_pending;
        changed
    }

    /// 起動したシェルを、起動を頼んだ操作に合わせてタブか分割に入れる。
    pub(crate) fn install(&mut self, session: PtySession, kind: PendingKind) {
        match kind {
            PendingKind::FirstTab => {
                self.first = Some(Arc::downgrade(session.parser()));
                self.tabs.push(ShellTab::new(session));
                self.active = self.tabs.len() - 1;
            }
            PendingKind::NewTab => {
                self.tabs.push(ShellTab::new(session));
                self.active = self.tabs.len() - 1;
                self.zoom_pane = false;
                // エディタの起動など、実行するコマンドを指定して開いたタブでは、シェルができた時点で送る。
                if let Some(cmd) = self.pending_tab_cmd.take() {
                    if let Some(s) = self.active_session_mut() {
                        s.write_input(cmd.as_bytes());
                    }
                }
            }
            PendingKind::Split { tab, dir, leaf, ratio } => match self.tabs.get_mut(tab) {
                Some(t) => {
                    match leaf {
                        Some(l) => t.split_from(l, dir, ratio, session),
                        None => t.split(dir, session),
                    }
                    // `split` は新しいペインを選択中にするため、選択中のペインの親が、作ったばかりの分割である。
                    self.just_split = t.parent_of(t.active).map(|(p, _)| (tab, p));
                    // 分けたペインが見えるように、1つのペインの最大化をやめる。
                    self.zoom_pane = false;
                }
                // 起動を待つ間に、対象のタブが閉じられた場合である。
                // シェルは受け取り手が無いため終了する。
                None => return,
            },
        }
        self.error = None;
    }

    /// シェルのタブを追加する。
    pub(crate) fn new_tab(&mut self, cwd: &Path) {
        self.spawn_async(cwd, PendingKind::NewTab);
    }

    /// 新しいタブを開き、シェルができた時点で `cmd` を実行する。ファイルをエディタで開くときに使う。
    /// コマンドを実行させるため、末尾に改行が無ければ足す。
    pub(crate) fn new_tab_running(&mut self, cwd: &Path, mut cmd: String) {
        if !cmd.ends_with('\n') {
            cmd.push('\n');
        }
        self.pending_tab_cmd = Some(cmd);
        self.spawn_async(cwd, PendingKind::NewTab);
    }

    /// 選択中のペインを `dir` の向きに分け、新しいシェルを起動する。
    pub(crate) fn split_active(&mut self, cwd: &Path, dir: SplitDir) {
        if self.tabs.get(self.active).is_none() {
            return;
        }
        let kind = PendingKind::Split { tab: self.active, dir, leaf: None, ratio: 50 };
        self.spawn_async(cwd, kind);
    }

    /// 番号で指定したペイン `leaf` を分け、元のペインに `ratio` パーセントを残す。
    /// 配置のマクロの `from = N` が、シェルの起動を待つ間も指定どおりのペインを分けるために使う。
    pub(crate) fn split_leaf(&mut self, cwd: &Path, leaf: usize, dir: SplitDir, ratio: u16) {
        if self.tabs.get(self.active).is_none() {
            return;
        }
        let kind = PendingKind::Split { tab: self.active, dir, leaf: Some(leaf), ratio };
        self.spawn_async(cwd, kind);
    }

    pub(crate) fn next_pane(&mut self) {
        if let Some(t) = self.tabs.get_mut(self.active) {
            t.focus_next(true);
        }
        self.zoom_pane = false;
    }

    pub(crate) fn prev_pane(&mut self) {
        if let Some(t) = self.tabs.get_mut(self.active) {
            t.focus_next(false);
        }
        self.zoom_pane = false;
    }

    /// 選択中のペインを閉じ、空になったタブを消す。
    /// タブが1つも残らない場合に true を返し、呼び出し元はフォーカスをシェルから移す。
    pub(crate) fn close_active_pane(&mut self) -> bool {
        if let Some(tab) = self.tabs.get_mut(self.active) {
            if tab.close_active() {
                self.tabs.remove(self.active);
                if self.active >= self.tabs.len() && self.active > 0 {
                    self.active -= 1;
                }
            }
        }
        self.zoom_pane = false;
        self.tabs.is_empty()
    }

    /// シェルのタブ `i` に切り替える。番号が範囲の外の場合は何もしない。
    pub(crate) fn select(&mut self, i: usize) {
        if i < self.tabs.len() {
            self.active = i;
            self.zoom_pane = false;
        }
    }

    /// 選択中のタブを閉じる。タブが1つも残らない場合に true を返す。
    pub(crate) fn close_active(&mut self) -> bool {
        if self.active < self.tabs.len() {
            self.tabs.remove(self.active);
            if self.active >= self.tabs.len() && self.active > 0 {
                self.active -= 1;
            }
        }
        self.zoom_pane = false;
        self.tabs.is_empty()
    }

    /// 選択中のタブのどれかのペインに新しい出力があったかを返し、記録を消す。
    pub(crate) fn take_active_tab_dirty(&mut self) -> bool {
        let mut dirty = false;
        if let Some(t) = self.tabs.get_mut(self.active) {
            t.for_each_leaf_mut(&mut |p| {
                if p.take_dirty() {
                    dirty = true;
                }
            });
        }
        dirty
    }

    /// 選択中のペインの、全画面の表示の状態と、矢印キーの送り方の状態を返す。
    pub(crate) fn active_modes(&self) -> (bool, bool) {
        if let Some(s) = self.active_session() {
            if let Ok(p) = s.parser().lock() {
                let scr = p.screen();
                return (scr.alternate_screen(), scr.application_cursor());
            }
        }
        (false, false)
    }
}
