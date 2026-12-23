'use strict';
// 配色・表示の切り替え・アイコン・下端のキーの案内を処理する。

/// ウィンドウ版の3つの見た目（白磁・陰翳・端末譲り）を、`T` で巡る順に並べる。初期値は白磁である。
/// 端末版の名前つきの配色は起動時に cian-core の表から加わり、選んだ配色は端末版も起動時に使う。
const LOOKS = [
    ['', '白磁'],
    ['inei', '陰翳'],
    ['terminal', '端末譲り'],
];

/// cian-core から届いた配色を、名前で引けるように持つ。
const palettes = new Map();

/// 色 `a` を、色 `b` へ `t` の割合（0 は `a`、1 は `b`）だけ混ぜる。
/// ほかの色の計算はエンジン（端末版の `toward`）が行い、ウィンドウ版には `mix` だけを置く。
function mix(a, b, t) {
    const rgb = (h) => [1, 3, 5].map((i) => parseInt(h.slice(i, i + 2), 16));
    const [ar, ag, ab] = rgb(a);
    const [br, bg, bb] = rgb(b);
    const one = (x, y) => Math.round(x + (y - x) * t).toString(16).padStart(2, '0');
    return `#${one(ar, br)}${one(ag, bg)}${one(ab, bb)}`;
}

/// 配色の定義を、ウィンドウ版の CSS の変数にする。
function paletteVars(t) {
    return {
        '--bg': t.bg,
        '--pane': t.bg,
        '--pane-off': t.popup,
        '--line': t.border,
        '--text': t.fg,
        '--dim': t.dim,
        '--dir': t.blue,
        '--accent': t.accent,
        '--accent-dim': t.accent_dim,
        '--on-accent': t.on_accent,
        '--mark': t.mark,
        // ファイルの種類の色を、端末版の `from_spec`（theme.rs）と同じ対応で配色から取る。
        // 対応を書かないと、どの配色でも種類の色が白磁のまま残るためである。
        '--k-code': t.yellow,
        '--k-config': t.cyan,
        '--k-doc': t.doc,
        '--k-image': t.magenta,
        '--k-media': t.cyan,
        '--k-archive': t.red,
        '--k-exec': t.green,
        // 選択の色（`sel`）を背景の色へ2段階混ぜて作る。エンジンの `accent_dim` と同じ計算である。
        '--sel-strong': mix(t.sel, t.bg, 0.35),
        '--row-hover': mix(t.fg, t.bg, 0.94),
    };
}

function paintPalette(t) {
    const r = document.documentElement.style;
    for (const [k, v] of Object.entries(paletteVars(t))) r.setProperty(k, v);
    document.documentElement.dataset.dark = t.light ? '' : '1';
}

/// 配色が設定する CSS の変数の一覧である。ウィンドウ全体・1つのペイン・消去の3つの処理が同じ一覧を使う。
const PALETTE_VARS = ['--bg', '--pane', '--pane-off', '--line', '--text', '--dim',
    '--dir', '--accent', '--accent-dim', '--on-accent', '--mark',
    '--k-code', '--k-config', '--k-doc', '--k-image', '--k-media',
    '--k-archive', '--k-exec', '--sel-strong', '--row-hover'];

/// ペインごとの背景と配色である（端末版の `App.pane_bg`・`App.pane_theme` と同じ）。起動中だけ有効で、保存しない。
/// 同じ名前のフォルダを左右に開いたときに、ペインを見分けるために使う。
const paneSkin = { left: { ground: null, theme: null }, right: { ground: null, theme: null } };

/// エンジン（cian-core の表）から届いた、ペインの背景の候補である。
let grounds = [];

function paneEl(which) {
    return el.panes.querySelector(`.pane[data-pane="${which}"]`);
}

/// ペインの背景と配色を、ペインの要素の CSS の変数として設定する。要素に設定した変数は、ペインの要素の中だけで `:root` より優先される。
/// `--panes-pct` と `--main-pct` は `:root` にあるため、要素の変数を消しても配置は変わらない。
function paintPane(which) {
    const node = paneEl(which);
    if (!node) return;
    for (const k of PALETTE_VARS) node.style.removeProperty(k);
    const skin = paneSkin[which];
    if (skin.theme) {
        const t = palettes.get(skin.theme);
        if (t) {
            const vars = paletteVars(t);
            for (const [k, v] of Object.entries(vars)) node.style.setProperty(k, v);
        }
    }
    if (skin.ground) {
        // フォーカスのあるペインは `--pane`、ほかは `--pane-off` を使う。背景を選んだペインは、フォーカスが無い間は少し暗くする。
        node.style.setProperty('--pane', skin.ground);
        node.style.setProperty('--pane-off', mix(skin.ground, '#000000', 0.3));
    }
}

function clearPalette() {
    const r = document.documentElement.style;
    for (const k of PALETTE_VARS) r.removeProperty(k);
    delete document.documentElement.dataset.dark;
}

/// 一覧の配置の種類を、`モード ▸`・`T` の巡回・`表示 ▸` が使う順に並べる（クラシック → 詳細一覧）。
/// 配置の種類はウィンドウ版だけが持つ。
const VIEWS = ['classic', 'details'];
function viewName(mode) {
    // メニューの「モード ▸ クラシック」と揃えるため、名前に「モード」を付ける。
    return {
        classic: tr("classic mode", 'クラシックモード'),
        details: tr("details mode", '詳細一覧モード'),
    }[mode];
}
/// ウィンドウ全体を1つの一覧で使う配置である。クラシックは2画面のまま表示する。
const ONE_PANE = ['details'];
let viewMode = 'classic';

function setView(mode, remember = true) {
    if (!VIEWS.includes(mode)) {
        say(tr(`${mode}? use :view classic | details`,
               `${mode} は読めません。:view classic | details の形で指定してください`), true);
        return;
    }
    viewMode = mode;
    el.panes.classList.toggle('one', ONE_PANE.includes(mode));
    // `draw` がフォーカスのあるペインに `active` を付け、前に出すペインを決める。配置ごとにフォーカスを別に持たない。
    draw('left');
    draw('right');
    if (remember) ask('remember', { key: 'gui_view', value: mode });
}

/// ビューアが開いていない場合に、状態行で伝えて false を返す。呼び方は `if (!needViewer()) return;` である。
function needViewer() {
    if (viewer.on && viewer.ed) return true;
    say(tr('open a file first', '先にファイルを開いてください'), true);
    return false;
}

function needShell() {
    if (term.on) return true;
    say(tr('no shell is open', 'シェルが開いていません'), true);
    return false;
}

function needTargets(what) {
    if (what.length) return true;
    say(tr('nothing to work on', '対象がありません'), true);
    return false;
}

/// 今どのシェルのタブにいるかを、状態行に表示する。
function sayShellTab() {
    say(tr(`shell ${term.tab + 1} / ${term.tabs}`, `シェル ${term.tab + 1} / ${term.tabs}`));
}

/// 行の拡張子を小文字で返す。拡張子が無い場合は '' を返す。
function extOf(row) {
    return (row.name.match(/\.([a-z0-9]+)$/i) || [, ''])[1].toLowerCase();
}

/// 中を開ける書庫の拡張子である。cian-core の `archive::ICON_EXTS` と同じ並びにする（cian-core の試験が照合する）。
/// 開けない形式を書庫の見た目にすると、利用者には書庫に見えるのに開かないためである。
const ARCHIVE_EXTS = ['zip', 'jar', 'xpi', 'whl', 'epub', 'tar', 'tgz'];

/// 中を開ける書庫かを、名前の末尾で判定する。`.tar.gz` は最後の拡張子だけでは見分けられないためである。
function looksLikeArchive(name) {
    const low = String(name || '').toLowerCase();
    if (low.endsWith('.tar.gz')) return true;
    return ARCHIVE_EXTS.includes((low.match(/\.([a-z0-9]+)$/) || [, ''])[1]);
}

/// 行の種類を一語で返す（エクスプローラーの「種類」の列と同じ）。
function kindOf(row) {
    if (row.parent) return '';
    if (row.is_dir) return tr('Folder', 'ディレクトリ');
    const ext = extOf(row);
    if (!ext) return tr('File', 'ファイル');
    const known = {
        md: 'Markdown', txt: tr('Text', 'テキスト'), log: tr('Log', 'ログ'), json: 'JSON', toml: 'TOML',
        yml: 'YAML', yaml: 'YAML', csv: 'CSV', tsv: 'TSV', xml: 'XML', html: 'HTML',
        css: 'CSS', js: 'JavaScript', ts: 'TypeScript', rs: 'Rust', py: 'Python',
        go: 'Go', c: 'C', h: tr('C header', 'C ヘッダ'), cpp: 'C++', java: 'Java', lua: 'Lua',
        sh: tr('shell', 'シェル'), bat: tr('Batch', 'バッチ'), ps1: 'PowerShell', sql: 'SQL',
        pdf: 'PDF', zip: 'ZIP', tar: 'TAR', gz: 'GZIP', '7z': '7-Zip', rar: 'RAR',
        png: tr('PNG image', 'PNG 画像'), jpg: tr('JPEG image', 'JPEG 画像'), jpeg: tr('JPEG image', 'JPEG 画像'), gif: tr('GIF image', 'GIF 画像'),
        webp: tr('WebP image', 'WebP 画像'), svg: tr('SVG image', 'SVG 画像'), bmp: tr('BMP image', 'BMP 画像'), ico: tr("icons", 'アイコン'),
        mp3: tr('Audio', '音声'), wav: tr('Audio', '音声'), flac: tr('Audio', '音声'), mp4: tr('Video', '動画'), mov: tr('Video', '動画'), mkv: tr('Video', '動画'),
        xlsx: 'Excel', xls: 'Excel', docx: 'Word', doc: 'Word', pptx: 'PowerPoint',
        ttf: tr('Font', 'フォント'), otf: tr('Font', 'フォント'), woff2: tr('Font', 'フォント'),
        exe: tr('Application', 'アプリケーション'), dll: tr('Library', 'ライブラリ'), so: tr('Library', 'ライブラリ'), dylib: tr('Library', 'ライブラリ'),
    };
    return known[ext] || tr(`${ext.toUpperCase()} file`, `${ext.toUpperCase()} ファイル`);
}

/// 行のファイルの種類を、行の class として返す（端末版の `kind_for` と同じ対応）。class で名前の色を決め、ドットファイルは薄くする。
function kindClassOf(row) {
    if (row.parent || row.is_dir) return '';
    if (row.name.startsWith('.')) return ' k-muted';
    const ext = extOf(row);
    if (/^(rs|py|js|mjs|cjs|ts|tsx|jsx|go|c|h|cpp|cc|cxx|hpp|java|rb|php|lua|swift|kt|kts|vue|svelte|html|htm|css|scss|sass|less)$/.test(ext)) return ' k-code';
    if (/^(toml|ini|conf|cfg|yaml|yml|json|jsonc|xml|env)$/.test(ext)) return ' k-config';
    if (/^(md|markdown|txt|log|pdf|docx?|xlsx?|pptx?|rtf|csv|tsv)$/.test(ext)) return ' k-doc';
    if (/^(png|jpe?g|gif|bmp|svg|webp|ico|tiff?)$/.test(ext)) return ' k-image';
    if (/^(mp3|wav|flac|ogg|m4a|aac|mp4|mov|mkv|avi|webm|wmv)$/.test(ext)) return ' k-media';
    if (looksLikeArchive(row.name)) return ' k-archive';
    if (/^(exe|msi|bat|cmd|ps1|sh|bash|zsh|fish|app|dll|so|dylib)$/.test(ext)) return ' k-exec';
    return '';
}

/// 行の git の状態を1字で返す（`●` ステージ済み・`✚` 変更・`?` 追跡外・`‼` 衝突・`~` 下に変更のあるフォルダ）。
/// 端末版と同じ列で、利用者が `git status` を実行せずに変更したファイルを見分けるためである。
function gitBadge(which, row) {
    const b = document.createElement('span');
    b.className = 'git';
    const m = repo[which]?.v?.marks?.[row.path];
    if (m && !row.parent) {
        b.textContent = m.badge;
        b.dataset.git = m.kind;
        b.title = {
            staged: tr('staged', 'ステージ済み'), modified: tr('changed', '変更あり'), untracked: tr('untracked', '未追跡'),
            conflict: tr('conflict', '衝突'), dirdirty: tr('something below here has changed', 'この下に変更があります'),
        }[m.kind] || m.kind;
    }
    return b;
}

/// 行の先頭の小さなアイコンを返す（端末版の `icon_for` と同じ符号点を、同梱の Nerd Font で描く）。
function iconFor(row) {
    if (row.parent) return '\u{f062}';
    if (row.is_dir) {
        return {
            '.git': '\u{e702}', '.github': '\u{f408}', node_modules: '\u{e5fa}',
            src: '\u{f121}', tests: '\u{f0c3}', test: '\u{f0c3}',
            docs: '\u{f02d}', doc: '\u{f02d}',
            target: '\u{f1c6}', build: '\u{f1c6}', dist: '\u{f1c6}', out: '\u{f1c6}',
            '.vscode': '\u{e7c5}', '.idea': '\u{e7c5}',
        }[row.name] ?? '\u{f07b}';
    }
    const whole = {
        'cargo.toml': '\u{e7a8}', 'cargo.lock': '\u{e7a8}',
        dockerfile: '\u{f308}', '.dockerignore': '\u{f308}',
        makefile: '\u{e779}', 'readme.md': '\u{f48a}', readme: '\u{f48a}',
        license: '\u{f02d}', 'license.md': '\u{f02d}',
        '.gitignore': '\u{f1d3}', '.gitattributes': '\u{f1d3}', '.gitmodules': '\u{f1d3}',
        '.env': '\u{f462}', '.env.local': '\u{f462}',
        'package.json': '\u{e60b}', 'package-lock.json': '\u{e60b}', 'yarn.lock': '\u{e60b}',
    }[row.name.toLowerCase()];
    if (whole) return whole;
    const ext = extOf(row);
    const map = {
        rs: '\u{e7a8}', py: '\u{e73c}',
        js: '\u{f2ee}', mjs: '\u{f2ee}', cjs: '\u{f2ee}',
        ts: '\u{e628}', tsx: '\u{e628}', jsx: '\u{e628}', go: '\u{e627}',
        c: '\u{e61e}', h: '\u{e61e}',
        cpp: '\u{e61d}', cc: '\u{e61d}', cxx: '\u{e61d}', hpp: '\u{e61d}',
        java: '\u{e738}', rb: '\u{e21e}', php: '\u{e608}', lua: '\u{e620}',
        swift: '\u{e755}', kt: '\u{e634}', kts: '\u{e634}',
        md: '\u{f48a}', markdown: '\u{f48a}',
        json: '\u{e60b}', jsonc: '\u{e60b}', yaml: '\u{f481}', yml: '\u{f481}',
        toml: '\u{f013}', ini: '\u{f013}', conf: '\u{f013}', cfg: '\u{f013}',
        xml: '\u{f72d}', html: '\u{f13b}', htm: '\u{f13b}',
        css: '\u{f13c}', scss: '\u{f13c}', sass: '\u{f13c}', less: '\u{f13c}',
        vue: '\u{fd42}', svelte: '\u{e697}',
        sh: '\u{f489}', bash: '\u{f489}', zsh: '\u{f489}', fish: '\u{f489}',
        png: '\u{f1c5}', jpg: '\u{f1c5}', jpeg: '\u{f1c5}', gif: '\u{f1c5}',
        bmp: '\u{f1c5}', svg: '\u{f1c5}', webp: '\u{f1c5}', ico: '\u{f1c5}',
        tif: '\u{f1c5}', tiff: '\u{f1c5}',
        mp3: '\u{f001}', wav: '\u{f001}', flac: '\u{f001}', ogg: '\u{f001}',
        m4a: '\u{f001}', aac: '\u{f001}',
        mp4: '\u{f03d}', mov: '\u{f03d}', mkv: '\u{f03d}', avi: '\u{f03d}',
        webm: '\u{f03d}', wmv: '\u{f03d}',
        pdf: '\u{f1c1}',
        txt: '\u{f0f6}', log: '\u{f0f6}',
        exe: '\u{f013}', dll: '\u{f013}', so: '\u{f013}', dylib: '\u{f013}',
    };
    return map[ext] ?? '\u{f15c}';
}

/// アイコンの枠に出す絵を返す。種類は見分けられる十数種に絞り、分からないものは白紙の絵にする。
function glyphFor(row) {
    if (row.parent) return '↩';
    if (row.is_dir) return '📁';
    const ext = extOf(row);
    if (/^(png|jpe?g|gif|webp|bmp|svg|avif|ico)$/.test(ext)) return '🖼️';
    if (looksLikeArchive(row.name)) return '📦';
    if (/^(pdf)$/.test(ext)) return '📕';
    if (/^(md|txt|log)$/.test(ext)) return '📝';
    if (/^(rs|js|ts|py|lua|c|h|cpp|go|java|sh|bat|ps1|toml|ya?ml|json|html|css)$/.test(ext)) return '📜';
    if (/^(xlsx?|csv)$/.test(ext)) return '📊';
    if (/^(docx?|pptx?)$/.test(ext)) return '📄';
    if (/^(mp[34]|wav|mov|mkv|flac|m4a)$/.test(ext)) return '🎞️';
    return '📄';
}

/// 更新日時を一覧の形で返す。今年は `MM-DD HH:MM`、去年より前は時刻の代わりに年を出す（`ls -l` と同じ）。
function when(row) {
    if (!row.modified) return '';
    const d = new Date(row.modified * 1000);
    const p = (n) => String(n).padStart(2, '0');
    const md = `${p(d.getMonth() + 1)}-${p(d.getDate())}`;
    return d.getFullYear() === new Date().getFullYear()
        ? `${md} ${p(d.getHours())}:${p(d.getMinutes())}`
        : `${d.getFullYear()}-${md}`;
}

/// 表示中の見た目の番号である。エンジンが端末版と同じ状態のファイルへ記録し、端末版と同じ見た目で起動する。
let look = 0;

/// ペインごとの背景と配色を消す。ウィンドウの配色を選んだ後も、ペインの変数が `:root` より優先されて残るためである。
function clearPaneSkins() {
    for (const which of ['left', 'right']) {
        paneSkin[which].ground = null;
        paneSkin[which].theme = null;
        paintPane(which);
    }
}

/// 背景が明るいかを OS に伝え、タイトルバーの色を合わせる。タイトルバーは OS が描き、CSS が届かないためである。
/// 見た目の名前ではなく、描いた背景の輝度で判定する（cian-core の `is_light` と同じ）。
function tellFrame() {
    if (!window.cian || !window.cian.frame) return;
    const raw = getComputedStyle(document.documentElement).getPropertyValue('--bg').trim();
    const m = /^#?([0-9a-f]{2})([0-9a-f]{2})([0-9a-f]{2})$/i.exec(raw);
    if (!m) return;
    const [r, g, b] = [1, 2, 3].map((i) => parseInt(m[i], 16));
    // 輝度は Rec. 601 で求める（`theme.rs` と同じ計算）。両前端で明暗の判定を揃えるためである。
    return window.cian.frame((299 * r + 587 * g + 114 * b) / 1000 > 128);
}

function setLook(i, remember = true) {
    look = (i + LOOKS.length) % LOOKS.length;
    // ウィンドウの見た目を選んだら、配色の選択と変数を消す。
    // `:theme 陰翳` は `pickTheme` を通らないため、`setLook` で消さないと配色の行に `●` が残る。
    palette = null;
    clearPaneSkins();
    const [value] = LOOKS[look];
    // 文字の大きさが見た目の基準のままなら、新しい見た目の基準に合わせる（端末譲りは 14px）。Ctrl+= で変えた大きさは保つ。
    const wasBase = FONT.at === baseFont();
    clearPalette();
    if (value) document.documentElement.dataset.look = value;
    else delete document.documentElement.dataset.look;
    if (wasBase) setFont(baseFont(), false);
    if (viewer.ed) viewer.ed.updateOptions({ theme: editorTheme() });
    tellFrame();
    if (remember) {
        ask('remember', { key: 'gui_look', value: LOOKS[look][0] || 'hakuji' });
        // 記録した配色を空にする。消さないと state.toml に配色と `gui_look` が両方残り、起動のたびに配色が優先されるためである。
        // `state_get` は空の値を「無い」と読む。
        ask('remember', { key: 'theme', value: '' });
    }
}

/// 名前つきの配色を設定する。端末版と同じキーで、同じ状態のファイルへ記録する。
function setPalette(name, remember = true) {
    const t = palettes.get(name);
    if (!t) { say(tr(`${name}?. :theme lists them`, `${name}?. :theme で一覧`), true); return; }
    clearPaneSkins();
    delete document.documentElement.dataset.look;
    paintPalette(t);
    palette = name;
    if (viewer.ed) viewer.ed.updateOptions({ theme: editorTheme() });
    tellFrame();
    if (remember) {
        ask('remember', { key: 'theme', value: name });
        // 配色を選んだら、ウィンドウの見た目を白磁に戻して記録する。残すと、起動のたびに `gui_look` が配色より優先されるためである。
        look = 0;
        ask('remember', { key: 'gui_look', value: 'hakuji' });
    }
}

/// 選択中の、名前つきの配色の名前である。ウィンドウ版の見た目を使っている間は null である。
let palette = null;

/// 今使えるキーを、状態行の案内として返す（端末版のキーの案内の表と同じ）。使う頻度の順に並べ、狭いウィンドウでは末尾から省く。
function hintsNow() {
    // 会話とビューアが両方開いている場合は、前にある会話のキーを先に返す。
    if (chat.on) {
        return [['Enter', tr('send', '送信')], ['Shift+Enter', tr('newline', '改行')],
                ['Ctrl+V', tr('paste', '貼り付け')], ['Ctrl+R', tr('history', '履歴')],
                ['Esc', chat.pending ? tr('stop', '中断') : tr('close', '閉じる')]];
    }
    if (viewerHasKeys()) {
        // `style` が 0 ならメモ帳の操作、1 なら vim の操作の案内を返す。
        if (style === 0) {
            // メモ帳の操作では `T` が文字のため、操作の切り替えはメニューからしかできない。案内に「メニュー。キー操作切替」と出す（端末版と同じ）。
            return [['Ctrl+S', tr('save', '保存')], ['Shift+←→', tr('select', '選択')], ['Ctrl+C / V', tr('copy / paste', 'コピー / 貼り付け')],
                ['Ctrl+F', tr('search', '検索')], ['Esc ×3', tr('close', '閉じる')], ['Shift+Enter', tr('menu. editor keys', 'メニュー。キー操作切替')]];
        }
        // vim の操作の案内にも `Shift+Enter` のメニューを出す。文字コード・blame・プレビュー・外部エディタはメニューから選ぶためである。
        return [['Ctrl+S', tr('save', '保存')], ['Esc', tr('leave the editor', '編集終了')], ['/', tr('search', '検索')], ['i', tr('edit', '編集')],
            ['v', tr('select', '選択')], ['y', tr('copy', 'コピー')], ['d c y', tr('+ motion', '＋モーション')], [':q', tr('close', '閉じる')],
            // ペインに並べたビューアの場合だけ、一覧へ移るキーを出す。ウィンドウを覆うパネルでは移る先が無いためである。
            // キーを1つずつ挙げるのは、`keycover.py` が1行を1件と数えるためである。
            ...(viewerDock ? [
                ['Shift+H', tr('left listing', '左の一覧へ')],
                ['Shift+L', tr('right listing', '右の一覧へ')],
                ['Shift+J', tr('shell', 'シェルへ')],
                ['F12', tr('zoom', 'ズーム')],
            ] : []),
            ['Shift+Enter', tr('menu. encoding, blame, preview', 'メニュー。文字コード・blame・プレビュー')],
            ['?', tr('keys', 'キー一覧')]];
    }
    if (term.on && term.focused) {
        // シェルの案内は状況で変える（端末版と同じ）。^C は選択がある場合だけ、ペインのキーは2つ目のペインがある場合だけ出す。
        const sel = window.getSelection();
        const hasSel = sel && !sel.isCollapsed && el.sPanes.contains(sel.anchorNode);
        const split = el.sPanes.querySelectorAll('.sgrid').length > 1;
        return [['Esc', tr('files', 'ファイル')],
            hasSel ? ['Ctrl+C', tr('copy the selection', '選択をコピー')] : [tr('drag', 'ドラッグ選択'), tr('select = copy', '= コピー')],
            // `Shift+←→` にまとめず2つに分けて書く。`scripts/keycover.py` が、押下していないキーを1つずつ数えるためである。
            ['Shift+←', tr('select left', '左へ選択')], ['Shift+→', tr('select right', '右へ選択')],
            ['Ctrl+V', tr('paste', '貼り付け')],
            // 中断の `Ctrl+Q` も状態行に出す。`Ctrl+C` はコピーに割り当てており、出さないと中断がメニューの中にしか無い。
            ['Ctrl+Q', tr('interrupt', '中断')],
            ...(split ? [['Shift+F1/F2', tr('prev/next pane', '前/次のペイン')]] : []),
            ['F9', tr('new tab', '新規タブ')], ['F10', tr('close tab', 'タブを閉じる')], ['Shift+F8', tr('v-split', '左右分割')],
            ['Shift+F9', tr('h-split', '上下分割')],
            ...(split ? [['Shift+F10', tr('close split', '分割を閉じる')]] : []),
            ['F12', tr('zoom', 'ズーム')], ['Shift+Enter', tr('menu', 'メニュー')]];
    }
    if (visual.on) {
        return [['j/k', tr('extend', '伸ばす')], ['a', tr('all', '全選択')], ['gg/G', tr('top/bottom', '先頭/末尾')],
            ['Enter', tr('confirm', '確定')], ['Esc', tr('cancel', '取消')]];
    }
    if (filter.on) {
        if (filter.mode === 'cmd') return [[tr('type', '入力'), tr('command', 'コマンド')], ['Enter', tr('run', '実行')], ['Esc', tr('cancel', '取消')], ['C', tr('from a list', '一覧から選ぶ')]];
        if (filter.mode === 'find') return [[tr('type', '入力'), tr('narrow', 'フィルタ')], ['↑↓', tr('choose', '選ぶ')], ['Enter', tr('go there', '移動')], ['Esc', tr('cancel', '取消')]];
        return [[tr('type', '入力'), tr('narrow', 'フィルタ')], ['↑↓', tr('cursor', 'カーソル')], ['Enter', tr('keep', '適用')], ['Esc', tr('clear', '解除')], ['/', tr('search below', 'この下を探す')]];
    }
    const pane = state[state.focus];
    if (pane && pane.archive) {
        return [['Enter/l', tr('in', '入る')], ['Bksp', tr('out', '戻る')], ['F3', tr('view member', 'メンバー閲覧')],
            ['Space', tr('mark', 'マーク')], ['c', tr('extract →', '展開 →')], ['?', tr('help', 'ヘルプ')]];
    }
    if (pane && pane.remote) {
        return [['Esc', tr('disconnect', '切断')], ['Space', tr('mark', 'マーク')], ['c', tr('transfer', '転送')], ['r', tr('rename', 'リネーム')],
            ['d', tr('delete', '削除')], ['Enter', tr('open', '開く')], ['?', tr('help', 'ヘルプ')]];
    }
    if (pane && pane.flat) {
        return [['b/Esc', tr('out', '戻る')], ['Space', tr('mark', 'マーク')], ['/', tr('narrow', 'フィルタ')],
            ['Enter', tr('open', '開く')], ['F3', tr('view', '閲覧')], ['?', tr('help', 'ヘルプ')]];
    }
    return [['←→', tr('panes', 'ペイン')], ['Shift+J', tr('shell', 'シェル')], ['Space', tr('mark', 'マーク')], ['/', tr('narrow', 'フィルタ')],
        [',', tr('sort', '並替')], ['Shift+F', tr('search', '検索')], ['Ctrl+F', 'grep'], ['b', tr('branch', 'ブランチ')],
        ['F3', tr('view', '閲覧')], ['M', tr('menu', 'メニュー')], ['F1/F2', tr('prev/next tab', '前/次タブ')],
        ['F9', tr('new tab', '新規タブ')], ['F10', tr('close tab', 'タブを閉じる')], ['=', tr('diff', '差分')], ['?', tr('help', 'ヘルプ')]];
}

let hintsOn = true;

/// 下端の2つの行の高さを測り、配置に伝える。文字の大きさは Ctrl+= で変わり、最後の行が状態行に隠れるためである。
function measureFoot() {
    const r = document.documentElement.style;
    r.setProperty('--status-h', `${el.status.offsetHeight}px`);
    r.setProperty('--hints-h', `${hintsOn ? el.hints.offsetHeight : 0}px`);
}

function drawHints() {
    el.hints.hidden = !hintsOn;
    if (!hintsOn) return;
    el.hints.replaceChildren(...hintsNow().map(([k, what]) => {
        const s = document.createElement('span');
        const b = document.createElement('b');
        // キーの名前を、利用者のキーボードの表記に合わせる（`keyLabel` を参照）。
        b.textContent = keyLabel(k);
        s.append(b, document.createTextNode(what));
        return s;
    }));
    // ウィンドウが狭い場合は、末尾の1つ手前から案内を省く。最後の `? ヘルプ` は残す。
    while (el.hints.scrollWidth > el.hints.clientWidth && el.hints.children.length > 2) {
        el.hints.children[el.hints.children.length - 2].remove();
    }
    measureFoot();
}
