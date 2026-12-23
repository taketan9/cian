'use strict';
// ビューアとエディタ（Monaco・vim のキー操作・画像・16進）を処理する。

/// エディタの部品（Monaco）を、最初にファイルを開いた時に1回だけ読み込む。読み書きは1つの部品で行う（端末版と同じ）。
/// 部品はリポジトリに含めず、`node gui/vendor.js` が node_modules から必要な部分だけを置く。リリースのビルドは部品を含む。
let monacoLoading = null;

function loadMonaco() {
    if (monacoLoading) return monacoLoading;
    monacoLoading = new Promise((ok, no) => {
        const s = document.createElement('script');
        s.src = 'vendor/monaco/vs/loader.js';
        s.onerror = () => no(new Error(
            tr('gui/vendor is missing. run `node vendor.js` in gui/', 'gui/vendor がありません。gui/ で `node vendor.js` を実行してください')));
        s.onload = () => {
            // パスは絶対パスにする。エディタが起動するワーカーはページの場所を知らず、相対パスではディスクの最上位を探すためである。
            const vs = new URL('vendor/monaco/vs', document.baseURI).href;
            // eslint-disable-next-line no-undef
            require.config({
                paths: { vs },
                'vs/nls': { availableLanguages: { '*': 'ja' } },
            });
            // eslint-disable-next-line no-undef
            require(['vs/editor/editor.main'], () => withVim().then(() => ok(window.monaco), no), no);
        };
        document.head.append(s);
    });
    return monacoLoading;
}

/// monaco-vim を読み込む。読み込みの間だけ `define` を隠し、UMD の部品が AMD ではなくグローバルの `monaco` を使うようにする。
/// AMD として読み込むと、別の Monaco を探して失敗し、vim のキーがファイルを開いたエディタに届かないためである。
function withVim() {
    return new Promise((ok, no) => {
        const saved = window.define;
        window.define = undefined;
        const s = document.createElement('script');
        s.src = 'vendor/monaco-vim.js';
        const restore = () => { window.define = saved; };
        s.onload = () => { restore(); ok(); };
        s.onerror = () => { restore(); no(new Error(tr('vendor/monaco-vim.js is missing', 'vendor/monaco-vim.js がありません'))); };
        document.head.append(s);
    });
}

/// ビューアで開いているファイルの一覧と、表示中のファイルである。
/// 複数のファイルを開いて切り替えるためである。1つを閉じて次を開くと、前のファイルの位置が失われる。
const openFiles = { list: [], at: 0 };

const viewer = {
    on: false, opening: false, ed: null, vim: null,
    name: '', about: '', dirty: false, readOnly: false,
    /// 最後に読み書きした時点の、モデルの版である。未保存かどうかは、現在の版との比較で判定する。
    /// 最初の編集で立てる値では、編集を取り消して元に戻した場合も未保存と判定されるためである。
    base: 0,
};

/// 読むパネルを開閉し、ヒントの行を描き直す唯一の入口である。
/// ファイルを開いてもメッセージは出ないため、入口で描き直さないと、ヒントの行が一覧のキーを表示し続ける。
function setViewerOn(on, dock = null) {
    viewer.on = on;
    // パネルを並べる先は、開いた時点で決める（端末版の Enter と同じ、mouse.rs）。並べる先を2か所に書くと、片方が古くなるためである。
    viewerDock = on ? dock : null;
    // エディタに置いた図は、開いていたファイルのものである。閉じる際に消さないと、次のファイルに前の図が残る。
    if (!on) { clearDiagramZones(); zones.on = false; }
    applyDock();
    drawHints();
}

/// 本文のパネルの置き場所を決める唯一の関数である。並べる場合は `#panes` の子にし、浮かせる場合は元の場所で `position: fixed` にする。
/// 寸法は測らずに親だけを替え、幅と高さは CSS が決める。測ると、境界を動かした際にパネルだけが付いてこないためである。
function applyDock() {
    const parent = viewerDock ? el.panes : viewHome.parent;
    if (el.view.parentElement !== parent) {
        // 戻す場合は、元の隣の要素の前に戻す。`z-index` が同じ要素の重ね順は、文書の順で決まるためである。
        if (viewerDock) el.panes.appendChild(el.view);
        else viewHome.parent.insertBefore(el.view, viewHome.next);
    }
    if (viewerDock) el.work.dataset.dock = viewerDock;
    else delete el.work.dataset.dock;
    markFocus();
    // 親を替えた直後は、`automaticLayout` でも古い寸法で描かれるため、1回だけ `layout()` を呼ぶ。
    if (viewer.ed) viewer.ed.layout();
    if (pair.ed) pair.ed.layout();
    placeGrips();
    measureFoot();
}

/// パネルにフォーカスがあるかを返す。ファイルを開いているか（`viewer.on`）とは別の判定である。
/// 並べたパネルは、並べた側のペインがアクティブな間だけキーを受け取る（端末版の keys.rs と同じ）。
function viewerHasKeys() {
    if (!viewer.on) return false;
    // 浮いているパネルはウィンドウを覆うため、常にキーを受け取る。
    if (!viewerDock) return true;
    if (term.on && term.focused) return false;
    return state.focus === viewerDock;
}

/// 開くファイルのパネルの置き場所を返す。一覧から開いた場合は、一覧の場所に並べる（端末版の Enter と同じ、mouse.rs）。
/// ウィンドウ全体に広げるのは F12 である。
function dockForOpen() {
    // パネルの中で次のファイルを開いた場合（Markdown のリンクの選択・タブの切り替え）は、現在の置き場所のままにする。
    if (viewer.on) return viewerDock;
    // シェルにフォーカスがある場合は浮かせる（端末版の viewer.rs と同じ条件）。一覧から開いていないため、並べる先が無い。
    if (term.on && term.focused) return null;
    return state.focus;
}

/// 浮かせた時の `#view` の置き場所を、起動時の形で記録する。`#work` の外の兄弟で、`#chat` の手前に置く（`z-index` は 10 と 12）。
const viewHome = { parent: el.view.parentElement, next: el.view.nextElementSibling };

/// エディタのキー操作の種類（notepad・vim）の一覧である。
const STYLES = [['notepad'], ['vim']];
/// キー操作の種類の表示名を返す。`STYLES` は設定ファイルに書く識別子で、言語で変えないため、表示名と分ける。
function styleName(i) {
    return STYLES[i][0] === 'vim' ? 'vim' : tr('notepad', 'notepad');
}
/// キー操作の種類の既定値は、端末版（lib.rs の `edit_style`）と同じく vim にする。記録した設定や init.lua の指定があれば、指定を優先する。
let style = 1;

/// エディタの配色を、Monaco の明るい配色か暗い配色のどちらかから選ぶ。背景と違う配色だと、壊れて見えるためである。
function editorTheme() {
    if (palette) return palettes.get(palette).light ? 'vs' : 'vs-dark';
    return LOOKS[look][0] === 'inei' || LOOKS[look][0] === 'terminal' ? 'vs-dark' : 'vs';
}

/// ウィンドウが暗い配色かを返す。mermaid とプレビューが、描く前に図とコードの配色を選ぶために使う。
function isDark() {
    if (palette) return !palettes.get(palette).light;
    return LOOKS[look][0] === 'inei' || LOOKS[look][0] === 'terminal';
}

const MONACO_LANG = {
    Rust: 'rust', TypeScript: 'typescript', JavaScript: 'javascript', Python: 'python',
    Json: 'json', Toml: 'ini', Yaml: 'yaml', Markdown: 'markdown', Html: 'html',
    Css: 'css', Shell: 'shell', C: 'c', Cpp: 'cpp', Go: 'go', Java: 'java',
    Lua: 'lua', Sql: 'sql', Xml: 'xml', Ruby: 'ruby', Php: 'php',
};

async function lookInside() {
    const which = state.focus;
    const pane = state[which];
    const row = pane && pane.entries[pane.cursor];
    if (!row || row.parent) return;
    if (row.is_dir) { await enter(); return; }
    // 開いている途中は、2回目の開く操作を受け付けない。初回はエディタの読み込みに時間がかかり、2つ目の中身が1つ目のエディタに入るためである。
    if (viewer.opening || viewer.on) return;
    viewer.opening = true;
    try {
        // 書庫の中のファイルはディスクに無いため、先に展開してから読む。
        if (pane.remote) {
            await openRemoteMember(which);
        } else if (pane.archive) {
            await openArchiveMember(which);
        } else {
            await openInEditor(which);
        }
    } finally {
        viewer.opening = false;
    }
}

/// ディスクのファイルと違う行を、行番号の横に表示する。比較はエンジン（`cian_core::diff`）が行い、ウィンドウ版では比較しない。
/// 比較はファイルを読むため、打鍵のたびではなく、入力が止まってから行う。
let diskDiffAt = null;
let diskDiffMarks = [];

function markDiskDiff() {
    clearTimeout(diskDiffAt);
    diskDiffAt = setTimeout(() => { paintDiskDiff().catch(() => {}); }, 350);
}

async function paintDiskDiff() {
    if (!viewer.on || !viewer.ed || !viewer.path) return;
    const lines = viewer.ed.getModel().getLinesContent();
    const r = await ask('diskdiff', { path: viewer.path, lines });
    if (!r || !viewer.ed) return;
    const monaco = window.monaco;
    if (!monaco) return;
    const next = [];
    (r.marks || []).forEach((m, i) => {
        if (m === 'same') return;
        next.push({
            range: new monaco.Range(i + 1, 1, i + 1, 1),
            options: {
                isWholeLine: true,
                // 印は文字の背景ではなく、行番号の横に置く。背景の色は強調の意味になり、変更した行は強調する行ではないためである。
                linesDecorationsClassName: m === 'new' ? 'gut-new' : 'gut-changed',
            },
        });
    });
    diskDiffMarks = viewer.ed.deltaDecorations(diskDiffMarks, next);
}

/// 保存の後は、ファイルとディスクが同じになるため、行番号の横の印を消す。
function clearDiskDiff() {
    clearTimeout(diskDiffAt);
    if (viewer.ed && diskDiffMarks.length) {
        diskDiffMarks = viewer.ed.deltaDecorations(diskDiffMarks, []);
    }
    diskDiffMarks = [];
}

/// 挿入モードで `jj`・`ｊｊ`・`っｊ` を入力した場合に、入力した文字を消して挿入モードを抜ける。
/// 日本語の IME では `j` を2回押下しても確定した文字として届き、キーの割当では受け取れないため、バッファに入った文字を見る。
const JJ = ['jj', 'ｊｊ', 'っｊ'];

function armJJ() {
    if (!viewer.ed) return;
    if (viewer.jj) { viewer.jj.dispose(); viewer.jj = null; }
    viewer.jj = viewer.ed.onDidChangeModelContent((ev) => {
        if (!viewer.vim || !vimTyping()) return;
        if (!ev.changes.length || ev.changes.some((c) => c.text.length > 2)) return;
        const model = viewer.ed.getModel();
        const at = viewer.ed.getPosition();
        if (!model || !at) return;
        const before = model.getLineContent(at.lineNumber).slice(0, at.column - 1);
        const hit = JJ.find((seq) => before.endsWith(seq));
        if (!hit) return;
        viewer.ed.executeEdits('cian-jj', [{
            range: {
                startLineNumber: at.lineNumber, startColumn: at.column - hit.length,
                endLineNumber: at.lineNumber, endColumn: at.column,
            },
            text: '',
        }]);
        leaveVimInsert();
    });
}

/// 挿入モードを抜ける。Esc と同じ経路で抜ける。`viewer.vim` は Monaco のエディタではなく、monaco-vim のラッパーである。
/// Monaco のエディタを渡すと、ライブラリの中で例外が出るためである。
function leaveVimInsert() {
    if (!viewer.vim || !vimTyping()) return;
    // eslint-disable-next-line no-undef
    const V = MonacoVim.VimMode.Vim;
    if (V.exitInsertMode) V.exitInsertMode(viewer.vim);
    else V.handleKey(viewer.vim, '<Esc>');
}

/// F7・Shift+F7 で、次と前の差分の行へ移る。同梱の Monaco には `diffReview.next` が無いため、`getLineChanges()` から計算する。
/// カーソルの行より後の最初の差分へ移り、末尾では先頭へ戻る。差分は2つのエディタの組の情報のため、両方のカーソルを移す。
function hopDiff(step) {
    const changes = (pair.ed.getLineChanges && pair.ed.getLineChanges()) || [];
    if (!changes.length) {
        say(tr('the two are identical', '2つに違いはありません'));
        return;
    }
    const mod = pair.ed.getModifiedEditor();
    const at = (mod.getPosition() || { lineNumber: 1 }).lineNumber;
    // 削除だけの変更は `modifiedEndLineNumber === 0` で、変更後のファイルでは削除した行の直前の行を位置とする。
    const lineOf = (c) => c.modifiedStartLineNumber || c.originalStartLineNumber || 1;
    let next;
    if (step > 0) next = changes.find((c) => lineOf(c) > at) || changes[0];
    else next = [...changes].reverse().find((c) => lineOf(c) < at) || changes[changes.length - 1];
    const line = lineOf(next);
    mod.setPosition({ lineNumber: line, column: 1 });
    mod.revealLineInCenter(line);
    const org = next.originalStartLineNumber || line;
    pair.ed.getOriginalEditor().revealLineInCenter(org);
    const n = changes.indexOf(next) + 1;
    say(tr(`difference ${n} / ${changes.length}   line ${line}`, `相違 ${n} / ${changes.length}   ${line} 行目`));
}

/// 画像を拡大・縮小・移動する。`+`・`-`・ホイールで拡大と縮小、`0` で原寸、`f` でウィンドウに合わせ、ドラッグで移動する。
/// 端末版は画像を半ブロックの文字で描くため拡大できないが、ウィンドウ版は画素を持つため、細部を確かめられる。
const pic = { at: 1, fit: true, node: null, ox: 0, oy: 0 };

function fitPicture(node, r) {
    pic.node = node;
    pic.at = 1;
    pic.fit = true;
    pic.ox = 0;
    pic.oy = 0;
    node.classList.add('zoomable');
    paintPicture(r);
    // ドラッグは常に画像を動かす。画像が枠に収まる場合は動く余地が無いだけで、操作が動かない時があると壊れて見えるためである。
    let from = null;
    node.addEventListener('mousedown', (e) => {
        from = { x: e.clientX - pic.ox, y: e.clientY - pic.oy };
        e.preventDefault();
    });
    window.addEventListener('mousemove', (e) => {
        if (!from || !pic.node) return;
        pic.ox = e.clientX - from.x;
        pic.oy = e.clientY - from.y;
        pic.fit = false;
        paintPicture();
    });
    window.addEventListener('mouseup', () => { from = null; });
    node.addEventListener('wheel', (e) => {
        e.preventDefault();
        zoomPicture(e.deltaY < 0 ? 1.15 : 1 / 1.15);
    }, { passive: false });
}

function paintPicture(r) {
    const n = pic.node;
    if (!n) return;
    if (pic.fit) {
        n.style.cssText = '';
        n.classList.add('fit');
    } else {
        n.classList.remove('fit');
        n.style.transformOrigin = 'center center';
        n.style.transform = `translate(${pic.ox}px, ${pic.oy}px) scale(${pic.at})`;
    }
    const size = n.naturalWidth ? `${n.naturalWidth} × ${n.naturalHeight}` : '';
    el.vAbout.textContent = pic.fit
        ? tr(`${size}   fitted to the window`, `${size}   ウィンドウに合わせています`)
        : `${size}   ${Math.round(pic.at * 100)}%`;
}

function zoomPicture(by) {
    if (!pic.node) return;
    // 「合わせる」の状態から拡大する場合は、1倍ではなく画面に見えている大きさから始める。1倍から始めると、最初の押下で原寸に跳ぶためである。
    if (pic.fit) {
        const box = pic.node.getBoundingClientRect();
        pic.at = pic.node.naturalWidth ? box.width / pic.node.naturalWidth : 1;
        pic.fit = false;
    }
    pic.at = Math.max(0.05, Math.min(20, pic.at * by));
    paintPicture();
}

/// ウィンドウが描けても文字として読めないファイル（画像・PDF）を開く。文字として読む前に試す。
/// `read_text` は PNG を「バイナリ」として断るため、画像は画像として表示する。
async function openAsPicture(which) {
    const r = await ask('bytes', { pane: which });
    if (!r || !r.kind) return false;
    setViewerOn(true);
    viewer.name = r.name;
    el.view.hidden = false;
    el.vBody.hidden = true;
    el.vPic.hidden = false;
    const node = document.createElement(r.kind === 'application/pdf' ? 'embed' : 'img');
    node.src = `data:${r.kind};base64,${r.b64}`;
    if (node.tagName === 'EMBED') { node.type = r.kind; node.style.cssText = 'width:100%;height:100%'; }
    node.addEventListener('load', () => {
        el.vAbout.textContent = node.naturalWidth
            ? `${node.naturalWidth} × ${node.naturalHeight}   ${human(r.len)}`
            : human(r.len);
        // 画像の読み込みは最初の描画の後に終わるため、拡大の状態をもう一度書く。書かないと、画像の行が寸法だけの表示に戻る。
        if (node.classList.contains('zoomable')) paintPicture(r);
    });
    el.vPic.replaceChildren(node);
    if (node.tagName === 'IMG') {
        fitPicture(node, r);
        el.vFoot.textContent = tr('+ / − zoom   ·   0 actual size   ·   f fit   ·   drag to move   ·   E editor   ·   Shift+Enter where it is   ·   Esc ×3 closes', '+ / − 拡大・縮小   ·   0 原寸   ·   f ウィンドウに合わせる   ·   ドラッグで移動   ·   E 外部エディタ   ·   Shift+Enter 場所   ·   Esc ×3 閉じる');
    }
    el.vName.textContent = r.name;
    el.vAbout.textContent = human(r.len);
    el.vFoot.textContent = tr('Esc ×3 closes', 'Esc ×3 閉じる');
    return true;
}

/// エディタを1回だけ作り、以降は作ったエディタを使う。ファイルと `:renamelist` の名前の一覧の両方がエディタを開くためである。
function makeEditor(monaco, text, lang) {
    if (!viewer.ed) {
    // タブ幅は開くたびに設定する。ファイルを開くたびにモデルが作り直され、タブ幅が既定の 4 に戻るためである。
    queueMicrotask(applyTabWidth);
    viewer.ed = monaco.editor.create(el.vBody, {
        value: text,
        language: lang,
        theme: editorTheme(),
        automaticLayout: true,
        fontFamily: getComputedStyle(document.body).fontFamily,
        fontSize: parseFloat(getComputedStyle(document.body).fontSize),
        minimap: { enabled: false },
        // ファイルマネージャは、自分が書いていないファイルを開くため、開く際に整形しない。
        renderWhitespace: 'selection',
        scrollBeyondLastLine: false,
    });
    viewer.ed.onDidChangeModelContent(() => {
        // 行番号の横の印は、編集のたびに更新する（内部で遅らせる）。変わった行は打鍵のたびに変わるためである。
        markDiskDiff();
        const now = viewer.ed.getModel().getAlternativeVersionId();
        const dirty = now !== viewer.base;
        if (dirty === viewer.dirty) return;
        viewer.dirty = dirty;
        drawViewFoot();
    });
    viewer.ed.addCommand(monaco.KeyMod.CtrlCmd | monaco.KeyCode.KeyS, () => saveFile());
    // ファイルを開いている間は `:` がエディタのキーになるため、見出しの一覧にはエディタの中で別のキーを割り当てる。
    viewer.ed.addCommand(
        monaco.KeyMod.CtrlCmd | monaco.KeyMod.Shift | monaco.KeyCode.KeyO,
        () => cmdOutline(),
    );
    viewer.ed.addCommand(
        monaco.KeyMod.CtrlCmd | monaco.KeyMod.Shift | monaco.KeyCode.KeyB,
        () => cmdBlame(),
    );
    // 矩形選択の操作（vim の `I`・`A` に当たる操作）を割り当てる。Monaco は矩形を選択でき、編集の操作は cian が加える。
    viewer.ed.addCommand(monaco.KeyMod.Alt | monaco.KeyMod.Shift | monaco.KeyCode.KeyI,
        () => blockEdit('insert'));
    viewer.ed.addCommand(monaco.KeyMod.Alt | monaco.KeyMod.Shift | monaco.KeyCode.KeyA,
        () => blockEdit('append'));
    viewer.ed.addCommand(monaco.KeyMod.Alt | monaco.KeyMod.Shift | monaco.KeyCode.KeyC,
        () => blockEdit('replace'));
    viewer.ed.addCommand(monaco.KeyMod.Alt | monaco.KeyMod.Shift | monaco.KeyCode.KeyD,
        () => blockEdit('delete'));
    // Ctrl+E（整形した文書とソースの切り替え）は、エディタには登録しない。Monaco の Ctrl+E が優先されるためである。
    // Ctrl+E は、togglePreview2 の横にある capture のハンドラが、エディタより先に受け取る。
    viewer.ed.onDidChangeCursorPosition(drawViewFoot);
    } else {
    viewer.ed.updateOptions({ theme: editorTheme() });
    monaco.editor.setModelLanguage(viewer.ed.getModel(), lang);
    viewer.ed.setValue(text);
    }

}

/// マークしたファイルで `F3` を押下すると、全部を開く。`F2`・`Shift+F2` で開いたファイルを切り替える。
async function lookInsideAll() {
    const pane = state[state.focus];
    const marked = pane.entries.filter((x) => x.marked && !x.is_dir);
    if (marked.length < 2) { await lookInside(); return; }
    openFiles.list = marked.map((x) => x.path);
    openFiles.at = 0;
    await openNth(0);
    say(tr(`opened ${marked.length} (F2 / Shift+F2 step between them)`, `${marked.length} 件を開きました（F2 / Shift+F2 で行き来）`));
}

async function openNth(at) {
    const n = openFiles.list.length;
    if (!n) return;
    openFiles.at = ((at % n) + n) % n;
    // 一覧のカーソルも移す。保存・blame・見出しの一覧はエンジンに「選択中のファイル」を尋ね、表示中のファイルと違うと別のファイルに書き込むためである。
    if (!await landOn(openFiles.list[openFiles.at])) return;
    if (viewer.on) await closeView(false);
    await lookInside();
    if (openFiles.list.length > 1) paintOpenFiles();
}

/// 開いているファイルを、押下できるタブの列で表示する（端末版の mouse.rs と同じ）。タブにはファイルの名前を表示し、表示中のタブを強調する。
/// タブの列は、名前が読めないほど縮めずに、横にスクロールさせる。F2 の矢印も残す。
function paintOpenFiles() {
    const n = openFiles.list.length;
    if (n <= 1) { el.vName.textContent = viewer.name; return; }
    const arrow = (glyph, step, what) => {
        const b = document.createElement('span');
        b.className = 'vnavb';
        b.textContent = glyph;
        b.title = what;
        b.addEventListener('mousedown', (e) => {
            e.stopPropagation();
            openNth(openFiles.at + step);
        });
        return b;
    };
    const strip = document.createElement('span');
    strip.className = 'vtabs';
    let here = null;
    openFiles.list.forEach((path, i) => {
        const tab = document.createElement('span');
        tab.className = 'vtab' + (i === openFiles.at ? ' on' : '');
        // タブにはパスではなく名前を表示する。同じ名前のファイルを区別するため、パスはツールチップに表示する。
        tab.textContent = path.split(/[\\/]/).pop();
        tab.title = path;
        if (i === openFiles.at) here = tab;
        tab.addEventListener('mousedown', (e) => {
            e.stopPropagation();
            if (i !== openFiles.at) openNth(i);
        });
        strip.append(tab);
    });
    el.vName.replaceChildren(
        arrow('◂', -1, tr('previous file', '前のファイル')),
        strip,
        arrow('▸', 1, tr('next file', '次のファイル')),
    );
    // 長いタブの列では、表示中のタブが列の外にある場合があるため、見える位置までスクロールする。
    here?.scrollIntoView({ block: 'nearest', inline: 'nearest' });
}


/// 整形した Markdown のリンクを開く。`http:`・`mailto:` は OS のブラウザで、`#見出し` はプレビューの中で開く。
/// ほかのリンクは開いているファイルからの相対パスとして、F3 と同じ方法で開く。
async function followMarkdownLink(href) {
    if (!href) return;
    if (/^https?:|^mailto:/i.test(href)) { ask('openurl', { url: href }); return; }
    if (href.startsWith('#')) {
        // 日本語の見出しはパーセントで符号化されて届くため、`decodeURIComponent` で文字に戻す。
        let id = href.slice(1);
        try { id = decodeURIComponent(id); } catch { /* leave it as typed */ }
        const to = el.vRead.querySelector(`[id="${CSS.escape(id)}"]`)
            || el.vRead.querySelector(`[id="${CSS.escape(href.slice(1))}"]`);
        if (!to) { say(tr(`no heading called ${id}`, `${id} という見出しはありません`), true); return; }
        to.scrollIntoView({ block: 'start', behavior: 'smooth' });
        return;
    }
    // 相対パスはプレビュー中のファイルの場所から解決する。`docs/x.md#usage` のようなリンクは、ファイルの部分だけを使う。
    const here = openFiles.list[openFiles.at] || '';
    const dir = here.replace(/[\\/][^\\/]*$/, '');
    const sep = here.includes('\\') ? '\\' : '/';
    const clean = decodeURI(href.split('#')[0].split('?')[0]);
    if (!clean) return;
    const target = /^([a-zA-Z]:[\\/]|[\\/])/.test(clean)
        ? clean
        : `${dir}${sep}${clean.replace(/\//g, sep)}`;
    const r = await ask('stat', { path: target });
    if (!r) return;
    if (!r.exists) { say(tr(`${clean} is not there`, `${clean} は見つかりません`), true); return; }
    if (r.is_dir) {
        // フォルダの場合は、読むパネルを閉じてフォルダへ移動する。ほかの場所でフォルダに Enter を押下した場合と同じ動作である。
        await closeView(false);
        await revealPath(target, true);
        return;
    }
    await closeView(false);
    if (!await landOn(target)) return;
    openFiles.list = [target];
    openFiles.at = 0;
    await lookInside();
}

/// 書庫の中のファイルを読む。先に展開してパスにする。ビューアやエディタはパスで処理するためである。
/// Ctrl+S で書庫に戻す。どの書庫のどのファイルかは、エンジンが記録する。
const member = { on: false };

/// サーバーのファイルを、ダウンロードして開き、Ctrl+S でアップロードする。書庫の中のファイルと同じく、パスで処理するためである。
const remoteMember = { on: false };

async function openRemoteMember(which) {
    say(tr('fetching…', 'ダウンロードしています…'));
    const r = await ask('remoteview', { pane: which });
    if (!r) return false;
    remoteMember.on = true;
    const f = await ask('viewpath', { path: r.path });
    if (!f) { remoteMember.on = false; return false; }
    await showFile(f);
    el.vName.textContent = tr(`${r.name} (on the server)`, `${r.name}（サーバ上）`);
    el.vFoot.textContent = tr('Ctrl+S writes it back to the server   ·   Esc ×3 closes', 'Ctrl+S でサーバへ書き戻す   ·   Esc ×3 閉じる');
    return true;
}

async function openArchiveMember(which) {
    const r = await ask('archiveview', { pane: which });
    if (!r) return false;
    member.on = true;
    member.writable = !!r.writable;
    const at = { path: r.path, name: r.name };
    // 一覧は書庫の中にあり、通常の読み込みではファイルを探せないため、一時ファイルのパスで開く。
    const f = await ask('viewpath', { path: at.path });
    if (!f) { member.on = false; return false; }
    await showFile(f);
    el.vName.textContent = tr(`${at.name} (inside the archive)`, `${at.name}（アーカイブの中）`);
    el.vFoot.textContent = member.writable
        ? tr('Ctrl+S writes it back into the archive   ·   Esc ×3 closes', 'Ctrl+S でアーカイブに書き戻す   ·   Esc ×3 閉じる')
        : tr('read-only (writing back into a tar is not built yet)   ·   Esc ×3 closes', '読み取り専用（tar へは書き戻せません）   ·   Esc ×3 閉じる');
    return true;
}

async function openInEditor(which) {
    const pane = state[which];
    const row = pane && pane.entries[pane.cursor];
    if (row && /\.(png|jpe?g|gif|webp|bmp|svg|avif|ico|pdf)$/i.test(row.name)) {
        if (await openAsPicture(which)) return;
    }
    const f = await ask('view', { pane: which });
    if (!f) return;
    await showFile(f);
}

/// エンジンが読んだファイルをエディタに入れる。一覧のファイルと書庫から展開したファイルの両方が使う。
async function showFile(f) {
    let monaco;
    try {
        monaco = await loadMonaco();
    } catch (e) {
        say(e.message, true);
        return;
    }

    const enc = { Utf8: 'UTF-8', ShiftJis: 'Shift_JIS', Utf16Le: 'UTF-16LE', Utf16Be: 'UTF-16BE' };
    // 文字コードを常に表示する。日本語の Windows では、文字コードで保存しても安全かどうかが決まるためである。
    viewer.about = [
        f.binary ? tr('binary (hex)', 'バイナリ（16進）') : (enc[f.encoding] || f.encoding),
        f.bom ? 'BOM' : null,
        f.binary ? null : f.eol.toUpperCase(),
        tr(`${f.lines.length} lines`, `${f.lines.length} 行`),
        human(f.bytes),
        f.truncated ? tr('※ the head only', '※先頭のみ') : null,
    ].filter(Boolean).join('  ·  ');
    // 16進の表示と、上限までしか読んでいないファイルは、読み取り専用で開く（端末版と同じ）。
    // 保存すると、16進の表示や、読んだ部分だけを書き込み、元のファイルが失われるためである。
    viewer.readOnly = !!f.binary || !!f.truncated;
    viewer.name = f.name;
    // ディスクとの比較のために、ファイルのパスを持つ。16進の表示は行ごとに比べられないため、パスを持たない。
    viewer.path = f.binary ? null : (f.path || null);
    viewer.dirty = false;
    clearDiskDiff();
    setViewerOn(true, dockForOpen());
    if (f.path) noteRecent(f.path, f.name);
    el.view.hidden = false;

    const text = f.lines.join('\n');
    const lang = MONACO_LANG[f.lang] || 'plaintext';
    makeEditor(monaco, text, lang);
    viewer.ed.updateOptions({ readOnly: viewer.readOnly });
    // 版の記録は、本文を入れた後に行う。本文を入れる操作もモデルの変更のため、開いただけで未保存と判定されるのを防ぐ。
    viewer.base = viewer.ed.getModel().getAlternativeVersionId();
    viewer.dirty = false;
    // ファイルごとに見出しが違うため、見出しの一覧を消す。
    sections = null;
    setStyle(style);
    el.vName.textContent = f.name;
    el.vAbout.textContent = viewer.about;
    viewer.ed.setPosition({ lineNumber: 1, column: 1 });
    viewer.ed.focus();
    drawViewFoot();
}

/// vim のキー操作を付けるか外す。開く時と切り替えの時に呼び、開いているエディタをその場で切り替える。
function setStyle(i, remember = true) {
    style = (i + STYLES.length) % STYLES.length;
    if (remember) ask('remember', { key: 'gui_editor', value: STYLES[style][0] });
    if (!viewer.ed) return;
    if (viewer.vim) { viewer.vim.dispose(); viewer.vim = null; }
    // vim を付ける前に、下端の行を空にする。空にしないと、vim のモードの表示が前の文字の後ろに付くためである。
    el.vFoot.textContent = '';
    // monaco-vim は vim を外す際に、渡された要素を `display:none` にする。
    // 下端の行を隠したままにしないよう、CSS の既定（flex）へ戻す。
    el.vFoot.style.display = '';
    if (STYLES[style][0] === 'vim') {
        // eslint-disable-next-line no-undef
        viewer.vim = MonacoVim.initVimMode(viewer.ed, el.vFoot);
        // IME をモードに合わせ、コマンドの間はオフ、文字の入力の間はオンにする。syncIme は下端の行からモードを読む。
        viewer.vim.on('vim-mode-change', () => queueMicrotask(syncIme));
        // vim を付け直した場合は、取り消しの単位の記録を最初からやり直す（`vimUndo` を参照）。
        vimFrom = null; vimInsert = false;
        viewer.vim.on('vim-mode-change', (e) => noteVimMode(e, viewer.ed));
        // `:w` と `:q` を登録する。登録しないと、vim のキー操作でも Ctrl+S と Esc が必要になる。
        armVimGrammar();
        armJJ();
    }
    // どちらのキー操作でも、`]]` と `[[` で見出しを移動する（`armJJ` は後で定義する）。
    if (viewer.ed) {
        viewer.ed.addCommand(monaco.KeyMod.CtrlCmd | monaco.KeyCode.BracketRight,
            () => hopSection(1));
        viewer.ed.addCommand(monaco.KeyMod.CtrlCmd | monaco.KeyCode.BracketLeft,
            () => hopSection(-1));
    }
    drawViewFoot();
}

/// vim のキー操作に ex（`:w` など）・`]]`・`za`・`cit`・`ci{` を登録する。登録は monaco-vim 全体で1回だけ行う。
/// 通常のエディタと比較の画面のどちらで先に vim を付けても、armVimGrammar() を通す。
let vimGrammarArmed = false;
function armVimGrammar() {
    if (vimGrammarArmed) return;
    vimGrammarArmed = true;
    neutraliseIgnoreCount();
    // eslint-disable-next-line no-undef
    const ex = MonacoVim.VimMode.Vim;
    ex.defineEx('write', 'w', saveFile);
    ex.defineEx('quit', 'q', () => closeView(false));
    ex.defineEx('wq', 'wq', async () => { if (await saveFile()) closeView(false); });
    ex.defineEx('outline', 'outline', () => cmdOutline());
    ex.defineEx('blame', 'blame', () => cmdBlame());
    ex.defineEx('enc', 'enc', (_cm, params) => cmdEncoding((params.args || [])[0]));
    ex.defineEx('ws', 'ws', () => toggleWs());
    ex.defineEx('ruler', 'ruler', () => toggleRuler());
    ex.defineEx('preview', 'preview', () => togglePreview2());
    // 端末版のビューアのコマンド（`:mermaid`・`:summary`）を、vim のコマンド行に登録する。
    // 一覧のコマンドの表はビューアから読めず、登録しないと「Not an editor command」と表示されるためである。
    ex.defineEx('mermaid', 'mermaid', (_cm, p) => ((p.argString || '').trim() === '!' || p.commandName === 'mermaid!' ? cmdMermaidOut() : cmdMermaid()));
    ex.defineEx('summary', 'summary', () => cmdSummary());
    ex.defineEx('edit', 'edit', () => cmdEditExternal());
    ex.defineEx('theme', 'theme', (_cm, p) => cmdTheme((p.args || [])[0]));
    // 引数は `argString` だけを使う。`args` は同じ値を分割したもので、足すと `:combine 3` が "33" になり、既定の2行で動くためである。
    ex.defineEx('combine', 'combine', (_cm, p) => cmdCombine(((p.argString || (p.args || []).join(' ')) || '').trim()));
    // 行の操作を vim のコマンドに登録する。ファイルを開いている間は cian の `:` が一覧に属し、行の操作を呼べないためである。
    for (const op of ['sort', 'rsort', 'uniq', 'han', 'zen', 'expand', 'unexpand', 'reindent']) {
        ex.defineEx(op, op, () => textOp(op));
    }
    // `:s/old/new/g` と vi の filter（`:%!`・`:'<,'>!`）を登録する。置換はエンジンが行い、端末版と意味を揃える。
    // filter の範囲は `p.line`・`p.lineEnd`（0始まり）で受け取り、引数は `argString` だけを使う。
    ex.defineEx('!', '!', (_cm, p) => filterThroughShell(
        ((p.argString || (p.args || []).join(' ')) || '').trim(),
        p.line !== undefined ? p.line + 1 : undefined,
        p.lineEnd !== undefined ? p.lineEnd + 1 : undefined,
    ));
    ex.defineEx('subst', 's', (_cm, p) => cmdSubstitute('s' + (p.argString || '')));
    // `:g/re/d` と `:v/re/d` を、vim と同じ綴りで登録する。
    ex.defineEx('global', 'g', (_cm, p) => runGlobal(p, false));
    ex.defineEx('vglobal', 'v', (_cm, p) => runGlobal(p, true));
    // monaco-vim に無い `]]` と `[[` を登録する。`%` は monaco-vim の `moveToMatchedSymbol` が動くため、登録しない。
    // eslint-disable-next-line no-undef
    const vim = MonacoVim.VimMode.Vim;
    vim.defineAction('cianNextSection', () => hopSection(1));
    vim.defineAction('cianPrevSection', () => hopSection(-1));
    vim.mapCommand(']]', 'action', 'cianNextSection', {}, { isJump: true });
    vim.mapCommand('[[', 'action', 'cianPrevSection', {}, { isJump: true });
    // monaco-vim に無い折りたたみのキーを登録する。折りたたみの処理は Monaco が行う。
    vim.defineAction('cianFold', () => { const ed = vimEditor(); if (ed) ed.trigger('cian', 'editor.toggleFold'); });
    vim.mapCommand('za', 'action', 'cianFold');
    vim.mapCommand('zA', 'action', 'cianFold');
    // `it`・`at` はタグの中身とタグ全体を指す。monaco-vim のタグ探しは Monaco の上で動かないため、`tagObject` で置き換える。
    // eslint-disable-next-line no-undef
    MonacoVim.VimMode.findEnclosingTag = tagObject;
    // eslint-disable-next-line no-undef
    MonacoVim.VimMode.findMatchingTag = () => undefined;
    // `i{`・`i(`・`i[`・`i<` と別名を、ノーマルモードだけに登録する（`innerBlock` を参照）。ビジュアルの `vi{` は monaco-vim が扱う。
    // 割当は表の先頭に積まれるため、vim を付け直すたびには登録しない。
    if (!innerBlockMapped) {
        innerBlockMapped = true;
        vim.defineMotion('cianInnerBlock', innerBlock);
        for (const [keys, o, c] of [['(', '(', ')'], [')', '(', ')'], ['b', '(', ')'],
            ['[', '[', ']'], [']', '[', ']'], ['{', '{', '}'], ['}', '{', '}'], ['B', '{', '}'],
            ['<', '<', '>'], ['>', '<', '>']]) {
            vim.mapCommand('i' + keys, 'motion', 'cianInnerBlock',
                { textObjectInner: true, cianOpen: o, cianClose: c }, { context: 'normal' });
        }
    }
}

/// `]]`・`[[` で、次か前の見出しへ移る。見出しは `:outline` と同じ一覧から取る。
let sections = null;

async function hopSection(step) {
    if (!viewer.on || !viewer.ed) return;
    if (!sections) {
        const r = await ask('outline', {});
        sections = r ? r.items.map((i) => i.line) : [];
    }
    if (!sections.length) { say(tr('no headings here', '見出しがありません')); return; }
    const now = viewer.ed.getPosition().lineNumber - 1;
    const to = step > 0
        ? sections.find((n) => n > now)
        : [...sections].reverse().find((n) => n < now);
    if (to === undefined) { say(step > 0 ? tr('that is the last heading', '最後の見出しです') : tr('that is the first heading', '最初の見出しです')); return; }
    viewer.ed.setPosition({ lineNumber: to + 1, column: 1 });
    viewer.ed.revealLineInCenter(to + 1);
}

/// vim のコマンド行の `:g/re/d` を処理する。動作は `d` だけを受け付ける。
function runGlobal(params, keep) {
    const raw = (params.argString || (params.args || []).join(' ') || '').trim();
    const m = raw.match(/^\/(.*)\/\s*d\s*$/);
    if (!m) { say(tr('write it as :g/regex/d', ':g/正規表現/d の形で書いてください'), true); return; }
    cmdLineFilter(m[1], keep);
}

function drawViewFoot() {
    // 名前の一覧では、下端の行に「保存」を表示しない。名前の一覧はファイルではなく、保存ではなく名前の変更を実行するためである。
    if (renameList.on) {
        el.vFoot.textContent = tr(`${renameList.paths.length} names   one per line, and keep the order`, `${renameList.paths.length} 件   1行に1つ、順番は変えないこと`)
            + tr('   ·   Ctrl+S applies   Esc ×3 cancels', '   ·   Ctrl+S 適用   Esc ×3 取消');
        return;
    }
    if (viewer.readOnly) {
        el.vFoot.textContent = hex.editing
            ? tr(`hex edit. 0-9 a-f overwrite   ·   offset ${hex.at.toString(16).padStart(8, '0')}`, `16進編集。0-9 a-f で上書き   ·   ${hex.at.toString(16).padStart(8, '0')} 番地`)
              + tr(`${hex.half ? ' (waiting for the low digit)' : ''}   ·   Ctrl+S saves (keeping a .bak)   Esc back`, `${hex.half ? '（あと1桁）' : ''}   ·   Ctrl+S 保存（.bak を残します）   Esc 戻る`)
            : tr('hex. i edits   ·   Esc ×3 closes', '16進表示。i で編集   ·   Esc ×3 閉じる');
        return;
    }
    // vim のキー操作では、下端の行は vim のモードと `:` の入力に使うため、上書きしない。
    if (viewer.vim) return;
    const at = viewer.ed && viewer.ed.getPosition();
    const where = at ? `${at.lineNumber} : ${at.column}` : '';
    el.vFoot.textContent = [
        where,
        viewer.dirty ? tr('unsaved', '未保存') : null,
        styleName(style),
        tr('Ctrl+S saves   Esc ×3 closes', 'Ctrl+S 保存   Esc ×3 閉じる'),
    ].filter(Boolean).join('   ·   ');
}

async function saveFile() {
    // 比較の画面を先に確かめる。比較の画面は `viewer.ed` を破棄して作るため、先に `viewer.ed` を見ると「開いていない」で保存せずに終わる。
    if (pair.on) return savePair();
    if (!viewer.ed) return false;
    if (scratch.on) { return saveScratch(); }
    if (remoteMember.on) {
        say(tr('sending to the server…', 'サーバへ送っています…'));
        const r = await ask('remotesave', { lines: viewer.ed.getValue().split(/\r?\n/) });
        if (!r) return false;
        viewer.base = viewer.ed.getModel().getAlternativeVersionId();
        viewer.dirty = false;
        // 保存の後はファイルとディスクが同じになるため、行番号の横の印を消す。
        clearDiskDiff();
        drawViewFoot();
        say(tr(`${r.saved} written back to the server`, `${r.saved} をサーバへ書き戻しました`));
        return true;
    }
    if (member.on) {
        if (!member.writable) { say(tr('writing back into a tar is not built yet', 'tar へは書き戻せません'), true); return false; }
        const r = await ask('archivesave', { lines: viewer.ed.getValue().split(/\r?\n/) });
        if (!r) return false;
        viewer.base = viewer.ed.getModel().getAlternativeVersionId();
        viewer.dirty = false;
        // 保存の後はファイルとディスクが同じになるため、行番号の横の印を消す。
        clearDiskDiff();
        drawViewFoot();
        say(tr(`${r.saved} written back into ${r.archive}`, `${r.saved} を ${r.archive} に書き戻しました`));
        return true;
    }
    if (viewer.readOnly) { say(tr('the hex view cannot be saved', '16進表示は保存できません'), true); return false; }
    // エディタがファイルの中身ではなく、名前の一覧を表示している場合の処理である。
    if (renameList.on) {
        const ok = await applyRenameList();
        if (ok) { renameList.on = false; await closeView(false); }
        return ok;
    }
    const lines = viewer.ed.getValue().split(/\r?\n/);
    let r = await ask('save', { lines });
    if (!r) return false;
    // 開いている間にほかの人がファイルを書き換えた場合は、エンジンが書き込みを断り、利用者に対処を尋ねる。
    // 内容のマージはしない。他人の変更の上に推測で書くと、他人の変更が失われるためである。
    if (r.conflict) {
        const pick = await confirm(tr('It changed while you had it open', '開いている間に、ファイルが変わりました'),
            `${r.conflict}\n\n` + tr('Overwriting loses what they wrote.', '上書きすると、ほかで書き換えられた内容が失われます。'),
            {
                yes: tr('look at the difference', '差分を見る'),
                extras: [
                    { key: 'o', label: tr('overwrite anyway', 'それでも上書き') },
                    { key: 'a', label: tr('save as…', '別名で保存…') },
                ],
            });
        if (!pick) { say(tr('stopped. nothing was written', 'やめました。何も書いていません')); return false; }
        if (pick === 'a') return saveAsPrompt();
        if (pick !== 'o') { await showDiskDiff(); return false; }
        r = await ask('save', { lines, force: true });
        if (!r) return false;
    }
    viewer.base = viewer.ed.getModel().getAlternativeVersionId();
    viewer.dirty = false;
    clearDiskDiff();
    drawViewFoot();
    say(tr(`saved ${r.saved} (${r.lines} lines)`, `${r.saved} を保存しました（${r.lines} 行）`));
    // 一覧のサイズと日時が変わったため、一覧を読み直す。
    await reread();
    return true;
}

/// ディスクの現在の中身を、エディタの中身と並べて表示する。比較の画面をそのまま使い、別の差分の処理を作らない。
async function showDiskDiff() {
    const fresh = await ask('viewpath', { path: viewer.path });
    if (!fresh) return;
    show(tr('What is on disk now', 'いまディスクにあるもの'),
        tr('yours is still in the editor. nothing has been written', 'あなたの編集はエディタに残っています。まだ何も書いていません'),
        (fresh.lines || []).map((t, i) => ({ n: String(i + 1), label: t })),
        { foot: tr('Esc back to your copy', 'Esc 自分の編集に戻る') });
}

/// ディスクのファイルを残し、別の名前で保存する。
async function saveAsPrompt() {
    const here = (viewer.path || '').replace(/[\\/][^\\/]*$/, '');
    const name = await askFor(tr('save as', '別名で保存'), `${viewer.name}`, {
        wide: true,
        hint: tr('a name beside the original', '元と同じフォルダに、別の名前で'),
    });
    if (!name) { say(tr('stopped', 'やめました')); return false; }
    const sep = here.includes('\\') ? '\\' : '/';
    const r = await ask('saveas', { path: `${here}${sep}${name}`, lines: viewer.ed.getValue().split(/\r?\n/) });
    if (!r) return false;
    viewer.base = viewer.ed.getModel().getAlternativeVersionId();
    viewer.dirty = false;
    clearDiskDiff();
    drawViewFoot();
    say(tr(`saved as ${r.saved}`, `${r.saved} として保存しました`));
    await reread();
    return true;
}

/// 読むパネルを閉じる。未保存のファイルは、閉じる前に確認する。
async function closeView(ask_first = true) {
    if (ask_first && (viewer.dirty || pairDirty())) {
        if (!await confirm(tr(`${viewer.name} has unsaved edits`, `${viewer.name} は未保存です`), tr('closing loses them', '閉じると編集は失われます'))) {
            // 閉じないと答えた場合は、エディタにフォーカスを戻す。戻さないと、次の打鍵がどこにも入らないためである。
            const ed = vimEditor();
            if (ed) ed.focus();
            return;
        }
    }
    setViewerOn(false);
    viewer.dirty = false;
    renameList.on = false;
    stopHex();
    reading = false;
    el.vRead.hidden = true;
    el.vRead.replaceChildren();
    member.on = false;
    remoteMember.on = false;
    scratch.on = false;
    if (pair.vims) { for (const v of pair.vims) v.dispose(); pair.vims = null; }
    if (pair.ed) { pair.ed.dispose(); pair.ed = null; }
    // ダウンロードしたコピーは、大きさに関係なく閉じる際に消す。単体で開いたリモートのファイルも同じである。
    if (pair.base || remoteMember.on || comparing) ask('dropfetched', {}).catch(() => {});
    comparing = false;
    pair.base = null;
    pair.on = false;
    // 開いたファイルの一覧は、閉じる操作の時だけ空にし、ファイルの切り替えでは空にしない。
    if (ask_first) openFiles.list = [];
    if (viewer.vim) { viewer.vim.dispose(); viewer.vim = null; }
    el.vPic.replaceChildren();
    pic.node = null;
    el.vPic.hidden = true;
    el.vBody.hidden = false;
    el.view.hidden = true;
    el.status.focus?.();
}

/// バイナリを1バイトずつ編集する。上書きだけを行い、ファイルの大きさを変えない。バイトを挿入すると、後ろのオフセットがずれるためである。
/// 16進の数字は2桁で1バイトのため、1桁目は書き込まずに保留として表示する。
const hex = { editing: false, at: 0, half: null };

function startHex() {
    if (!viewer.readOnly) return;
    hex.editing = true;
    hex.at = 0;
    hex.half = null;
    viewer.ed.updateOptions({ readOnly: true });
    markHexByte();
    drawViewFoot();
    say(tr('hex edit. 0-9 a-f overwrite, Ctrl+S saves', '16進編集。0-9 a-f で上書き、Ctrl+S で保存'));
}

function stopHex() {
    hex.editing = false;
    hex.half = null;
    if (viewer.ed) viewer.ed.deltaDecorations(hexMark, []);
    hexMark = [];
    drawViewFoot();
}

let hexMark = [];

/// 次の数字を書き込むバイトを強調して表示する。カーソルが無いと、誤ったバイトを上書きするためである。
function markHexByte() {
    if (!viewer.ed) return;
    const line = Math.floor(hex.at / 16) + 1;
    // 16進の表示は `oooooooo  xx xx …` の形で、1バイトは2桁と空白で、8バイト目の後に空白が1つ多い。
    const col = 11 + (hex.at % 16) * 3 + (hex.at % 16 >= 8 ? 1 : 0);
    hexMark = viewer.ed.deltaDecorations(hexMark, [{
        range: new (window.monaco.Range)(line, col, line, col + 2),
        options: { inlineClassName: 'hexcur' },
    }]);
    viewer.ed.revealLineInCenterIfOutsideViewport(line);
}

async function hexDigit(ch) {
    const v = parseInt(ch, 16);
    if (Number.isNaN(v)) return;
    if (hex.half === null) {
        hex.half = v;
        drawViewFoot();
        return;
    }
    const byte = (hex.half << 4) | v;
    hex.half = null;
    const r = await ask('hexset', { at: hex.at, byte });
    if (!r) return;
    // 変わった1行だけを書き直し、モデルを通して書き込む。読み取り専用のエディタでは `executeEdits` が何もしないためである。
    // エディタは読み取り専用のままにする。編集可能にすると、数字が16進の表示に文字として入るためである。
    const model = viewer.ed.getModel();
    const line = r.line + 1;
    model.applyEdits([{
        range: new (window.monaco.Range)(line, 1, line, model.getLineMaxColumn(line)),
        text: r.text,
    }]);
    viewer.dirty = true;
    hex.at += 1;
    markHexByte();
    drawViewFoot();
}

async function saveHex() {
    const r = await ask('hexsave', {});
    if (!r) return;
    viewer.dirty = false;
    await reread();
    say(tr(`saved ${r.saved} (the original is in ${r.backup})`, `${r.saved} を保存しました（元は ${r.backup} に残しました）`));
}

/// 同じキーを3回続けて押下すると、ファイルを閉じる（端末版と同じ）。Esc は無意識に押下されるため、1回で閉じると未保存の作業を失う。
/// 押下の回数は画面に表示しない。閉じ方は `?` で表示する。
const wayOut = { key: null, times: 0 };

/// vim の挿入モードかを、下端のモードの行から読む。capture で読むため、挿入を抜ける Esc の時点では INSERT と読める。
/// pairVimBusy() は、比較の画面の vim が挿入・ビジュアル・入力の途中・`:` の入力のいずれかの途中かを返す。
function pairVimBusy(e) {
    if (e && e.target && e.target.closest && e.target.closest('.pair-vim')) return true;
    const a = activeVim();
    const st = a && a.vim.state && a.vim.state.vim;
    if (!st) return false;
    const is = st.inputState;
    return Boolean(st.insertMode || st.visualMode || (is && (is.operator
        || is.keyBuffer.length || is.prefixRepeat.length || is.motionRepeat.length)));
}

function vimTyping() {
    return !!viewer.vim && /INSERT|REPLACE/.test(el.vFoot.textContent || '');
}

document.addEventListener('keydown', (e) => {
    if (!el.ask.hidden) return;
    if (!viewerHasKeys()) return;
    // 画像のキーを処理する。ウィンドウ版は画素を持つため、画像を拡大できる。
    if (pic.node && !e.ctrlKey && !e.metaKey && !e.altKey) {
        if (e.key === '+' || e.key === '=') {
            e.stopPropagation(); e.preventDefault(); zoomPicture(1.25); return;
        }
        if (e.key === '-') { e.stopPropagation(); e.preventDefault(); zoomPicture(1 / 1.25); return; }
        if (e.key === '0') {
            e.stopPropagation(); e.preventDefault();
            pic.fit = false; pic.at = 1; pic.ox = 0; pic.oy = 0; paintPicture(); return;
        }
        if (e.key === 'f') {
            e.stopPropagation(); e.preventDefault();
            pic.fit = true; pic.ox = 0; pic.oy = 0; paintPicture(); return;
        }
    }
    // vim のキー操作で読んでいる間は、`Shift+H`・`Shift+L`・`Shift+J` で左右の一覧と下のシェルへ移る（端末版と同じ）。
    // `Tab` で反対側へ移る。notepad のキー操作と編集中は、`Shift+H` は文字のため移らない。
    if (viewerDock && viewer.vim && !vimTyping() && !hex.editing && !viewer.zPending
        && !el.vFoot.querySelector('input')
        && !e.ctrlKey && !e.metaKey && !e.altKey) {
        // `?`・`ZZ` と同じく、キーの物理位置で判定する。`key` の値は、配列と IME で変わるためである。
        const to = e.shiftKey
            ? ({ KeyH: 'left', KeyL: 'right', KeyJ: 'shell' })[e.code]
            : (e.key === 'Tab' ? (viewerDock === 'left' ? 'right' : 'left') : null);
        if (to) {
            e.stopPropagation();
            e.preventDefault();
            if (to === 'shell') {
                if (term.on) { setShellFocus(true); say(tr('shell', 'シェル')); } else openShell();
            } else {
                focusPane(to);
            }
            return;
        }
    }
    // 並べたパネルでは、F12 でパネルをウィンドウ全体に広げ、もう1回で戻す（端末版の viewer.rs と同じ）。
    // 浮いたパネルでは広げない。画面が変わらないのに「広げました」と表示するためである。
    if (viewerDock && e.key === 'F12' && !e.shiftKey && !e.ctrlKey && !e.metaKey && !e.altKey) {
        e.stopPropagation();
        e.preventDefault();
        zoomFocused();
        return;
    }
    // `ZZ` で保存して閉じ、`ZQ` で保存せずに閉じる。monaco-vim の `mapCommand('ZZ', …)` は動かないため、`Z` を自分で数える。
    if (viewer.vim && !vimTyping() && !hex.editing
        && !e.ctrlKey && !e.metaKey && !e.altKey) {
        // `?` と同じく、キーの物理位置で判定する。`key` の値は、配列と IME で変わるためである。
        if (e.code === 'KeyZ' && e.shiftKey) {
            e.stopPropagation();
            e.preventDefault();
            if (viewer.zPending) {
                viewer.zPending = false;
                saveFile().then((ok) => { if (ok) closeView(false); });
            } else {
                viewer.zPending = true;
            }
            return;
        }
        if (viewer.zPending && e.code === 'KeyQ' && e.shiftKey) {
            viewer.zPending = false;
            e.stopPropagation();
            e.preventDefault();
            // `ZQ` は確認せずに閉じる操作のため、確認しない `closeView(false)` を呼ぶ。
            closeView(false);
            return;
        }
        viewer.zPending = false;
    }
    // vim のキー操作でコマンドを受ける間は、`?` でエディタのキーの一覧を表示する（端末版と同じ）。
    // `?` は JIS と US のどちらでも `Slash` の位置で、`e.code` でも受ける。IME の処理中は `e.key` が `Process` になるためである。
    if ((e.key === '?' || (e.code === 'Slash' && e.shiftKey))
        && viewer.vim && !vimTyping() && !hex.editing
        && !e.ctrlKey && !e.metaKey && !e.altKey) {
        e.stopPropagation();
        e.preventDefault();
        viewerHelp();
        return;
    }
    // Shift+Enter でファイルのメニューを開く（端末版と同じ）。エディタより先に受け取る。notepad のキー操作では Enter が改行のためである。
    if (e.key === 'Enter' && e.shiftKey && !hex.editing) {
        e.stopPropagation();
        e.preventDefault();
        openMenu(VIEWER_MENU);
        return;
    }
    // 16進の編集中は、16進の編集がキーを処理する。
    if (hex.editing) {
        if (e.key === 'Escape') { e.stopPropagation(); e.preventDefault(); stopHex(); return; }
        if (e.key === 's' && mod(e)) {
            e.stopPropagation();
            e.preventDefault();
            saveHex();
            return;
        }
        if (/^[0-9a-fA-F]$/.test(e.key) && !e.ctrlKey && !e.metaKey) {
            e.stopPropagation();
            e.preventDefault();
            hexDigit(e.key);
            return;
        }
        // 矢印キーでバイトを移動し、誤りを先頭からではなく途中から直せるようにする。
        const step = { ArrowRight: 1, ArrowLeft: -1, ArrowDown: 16, ArrowUp: -16 }[e.key];
        if (step) {
            e.stopPropagation();
            e.preventDefault();
            hex.at = Math.max(0, hex.at + step);
            hex.half = null;
            markHexByte();
            drawViewFoot();
            return;
        }
    }
    if (viewer.readOnly && !hex.editing && e.key === 'i') {
        e.stopPropagation();
        e.preventDefault();
        startHex();
        return;
    }
    // 確認の表示中は、Esc の回数を数えない。確認を断る Esc を数えると、3回断った後にもう一度確認されるためである。
    if (!el.ask.hidden) { wayOut.key = null; wayOut.times = 0; return; }

    // 比較の画面では、F7 で次の差分へ移る。
    if (e.key === 'F7' && pair.ed) {
        e.stopPropagation();
        e.preventDefault();
        hopDiff(e.shiftKey ? -1 : 1);
        return;
    }
    // 比較の画面で `L` を押下すると、同じ比較を一覧で表示する。一覧では差分をコピーや保存（`c`・`w`）し、AI に尋ねる（`x`）。
    if (e.key === 'L' && pair.on && !e.ctrlKey && !e.metaKey) {
        e.stopPropagation();
        e.preventDefault();
        compareAsList = true;
        closeView(false).then(() => cmdCompare());
        return;
    }
    // 整形した文書の表示中は、Esc でソースに戻る（Ctrl+E は editorcommands.js の capture のハンドラが受ける）。
    if (reading && e.key === 'Escape') {
        e.stopPropagation();
        e.preventDefault();
        togglePreview2();
        return;
    }
    if (e.key === 'F3') {
        e.stopPropagation();
        e.preventDefault();
        wayOut.key = null;
        wayOut.times = 0;
        closeView();
        return;
    }
    // 開いたファイルが複数ある場合は切り替える。grep の結果から開いた場合は、grep の次の結果へ移る。
    if (e.key === 'n' && mod(e)) {
        e.stopPropagation();
        e.preventDefault();
        hopHit(e.shiftKey ? -1 : 1);
        return;
    }
    if ((e.key === 'F2') && openFiles.list.length > 1) {
        e.stopPropagation();
        e.preventDefault();
        openNth(openFiles.at + (e.shiftKey ? -1 : 1));
        return;
    }

    // 比較の画面は Esc を1回押下すると閉じる。未保存の編集がある場合は、`closeView` が確認する。
    // vim が挿入・ビジュアル・入力の途中・`:` の入力の途中の場合は、Esc を vim に渡し、比較の画面を閉じない。
    if (e.key === 'Escape' && pair.on && !pairVimBusy(e)) {
        e.stopPropagation();
        e.preventDefault();
        wayOut.key = null;
        wayOut.times = 0;
        closeView();
        return;
    }
    // notepad のキー操作では Backspace は削除のため、閉じる操作に含めない。vim のキー操作でも、挿入モードの間は含めない。
    const doors = viewer.vim
        ? (vimTyping() ? [] : ['Escape', 'Backspace'])
        : ['Escape'];
    if (!doors.includes(e.key)) {
        wayOut.key = null;
        wayOut.times = 0;
        return;
    }
    // 同じキーを3回続けた場合だけ数える。Esc・Backspace・Esc のような押下は、閉じる意図とみなさない。
    if (wayOut.key !== e.key) {
        wayOut.key = e.key;
        wayOut.times = 0;
    }
    wayOut.times += 1;
    if (wayOut.times < 3) return;
    wayOut.key = null;
    wayOut.times = 0;
    // Esc はエディタにも渡し、vim の途中の操作を抜けられるようにする。3回目は、失う作業がある場合だけ確認する。
    closeView();
}, true);

/// Ctrl+Enter で、フォルダなら反対ペインで、ファイルなら OS の関連付けで開く（端末版と同じ）。
async function openOut() {
    const r = await ask('open', { pane: state.focus });
    if (!r) return;
    if (r.view) {
        state[r.pane] = r.view;
        draw(r.pane);
        say(tr(`opened ${r.name} on the ${r.pane === 'left' ? 'left' : 'right'}`, `${r.name} を${r.pane === 'left' ? '左' : '右'}で開きました`));
    } else {
        say(tr(`opened ${r.opened} in its default app`, `${r.opened} を既定のアプリで開きました`));
    }
}
