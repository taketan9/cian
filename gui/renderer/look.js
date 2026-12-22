'use strict';
// 配色・表示の切り替え・アイコン・下端のキーの案内を持つ。

/// The looks, in the order `T` walks them.
///
/// 白磁 leads because it is the default, and the default is chosen for the
/// person opening this for the first time rather than for the person who
/// built it — the same reasoning that made notepad the default grammar.
/// Taketan's own is solarized-light, one press away.
/// The window's own three, hand-made for this window: 白磁 is the default,
/// 陰翳 its dark counterpart, 端末譲り the one that looks like the terminal
/// build. The eighteen named palettes cian-tui ships arrive beside them at
/// startup, from cian-core's table — one list, one key, and a theme chosen
/// here is the theme the terminal opens with.
const LOOKS = [
    ['', '白磁'],
    ['inei', '陰翳'],
    ['terminal', '端末譲り'],
];

/// The palettes from cian-core, once they have arrived.
const palettes = new Map();

/// A spec becomes CSS custom properties.
///
/// The eleven the window uses are derived from the seventeen a palette
/// publishes — and the arithmetic that had to match the terminal build's
/// (which ink reads on the accent, how far to pull a colour toward the page)
/// is done in the engine, so there is one answer rather than two.
/// `a` blended toward `b` by `t` (0 = all `a`, 1 = all `b`). The window's own
/// small piece of colour arithmetic — everything else comes from the engine,
/// which is where cian-tui's `toward` lives.
function mix(a, b, t) {
    const rgb = (h) => [1, 3, 5].map((i) => parseInt(h.slice(i, i + 2), 16));
    const [ar, ag, ab] = rgb(a);
    const [br, bg, bb] = rgb(b);
    const one = (x, y) => Math.round(x + (y - x) * t).toString(16).padStart(2, '0');
    return `#${one(ar, br)}${one(ag, bg)}${one(ab, bb)}`;
}

/// A palette spec becomes the window's custom properties.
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
        // The file-kind colours, mapped as the terminal build maps its
        // FilePalette from the same Spec (theme.rs from_spec): code=yellow,
        // config=cyan, document=doc, image=magenta, media=cyan, archive=red,
        // executable=green. Without these the 白磁 quiet tones stayed put
        // under every one of the eighteen palettes.
        '--k-code': t.yellow,
        '--k-config': t.cyan,
        '--k-doc': t.doc,
        '--k-image': t.magenta,
        '--k-media': t.cyan,
        '--k-archive': t.red,
        '--k-exec': t.green,
        // Derived rather than sent: `sel` is the terminal build's selection
        // colour and these are two steps of it toward the page, which is the
        // same arithmetic `accent_dim` gets on the engine side.
        '--sel-strong': mix(t.sel, t.bg, 0.35),
        '--row-hover': mix(t.fg, t.bg, 0.94),
    };
}

function paintPalette(t) {
    const r = document.documentElement.style;
    for (const [k, v] of Object.entries(paletteVars(t))) r.setProperty(k, v);
    document.documentElement.dataset.dark = t.light ? '' : '1';
}

/// The variables a palette sets. One list, used to paint the whole window, to
/// paint a single pane, and to wipe either — three copies of it would drift
/// the first time a colour was added.
const PALETTE_VARS = ['--bg', '--pane', '--pane-off', '--line', '--text', '--dim',
    '--dir', '--accent', '--accent-dim', '--on-accent', '--mark',
    '--k-code', '--k-config', '--k-doc', '--k-image', '--k-media',
    '--k-archive', '--k-exec', '--sel-strong', '--row-hover'];

/// What one pane is wearing, over whatever the window is wearing.
///
/// cian-tui has both of these and keeps both for the session only
/// (`App.pane_bg`, `App.pane_theme`): a ground you give the left listing is
/// for the work in front of you, not a preference to be remembered. The point
/// is telling two panes apart when both are showing a directory called `src`.
const paneSkin = { left: { ground: null, theme: null }, right: { ground: null, theme: null } };

/// The fourteen pane grounds, from the engine (cian-core's own table).
let grounds = [];

function paneEl(which) {
    return el.panes.querySelector(`.pane[data-pane="${which}"]`);
}

/// Put a pane's own ground and palette on the pane element itself.
///
/// A custom property set on the element wins for that subtree, so this is the
/// whole mechanism — no second stylesheet, and the rest of the window keeps
/// the palette it had. `--panes-pct` and `--main-pct` live on `:root`, so
/// clearing the element's inline properties cannot disturb the layout.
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
        // The active pane shows `--pane` and the other `--pane-off`; a chosen
        // ground is the pane's ground either way, a shade quieter when the
        // keys are elsewhere.
        node.style.setProperty('--pane', skin.ground);
        node.style.setProperty('--pane-off', mix(skin.ground, '#000000', 0.3));
    }
}

function clearPalette() {
    const r = document.documentElement.style;
    for (const k of PALETTE_VARS) r.removeProperty(k);
    delete document.documentElement.dataset.dark;
}

/// How the listing is laid out. **ウィンドウ版だけの話である。** 端末版は 
/// `:view` の引数ごと落とした（フラグを立てるだけで誰も読まなかった）。
/// アイコンモードは 入口を閉じ、描く側も 消した。
// モードの順番はここ一つ。`モード ▸` も T トグルの巡回も `表示 ▸` も
// この順に従う（クラシック → 詳細一覧）。**amber モードは 
// 出た。** ノートのアプリは `~/workspace/amber` で、cian は2画面ファイラである。
const VIEWS = ['classic', 'details'];
function viewName(mode) {
    // 「モード」と呼ぶと決めたので、名前にも付ける。メニューが
    // 「モード ▸ クラシック」なら、それは「クラシックモード」のこと。
    return {
        classic: tr("classic mode", 'クラシックモード'),
        details: tr("details mode", '詳細一覧モード'),
    }[mode];
}
/// The one that takes the whole window: the Explorer arrangement, where the
/// listing is the thing you are looking at. Classic keeps the two panes,
/// which is what cian is for.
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
    // `draw` already paints `active` on the focused pane, which is what
    // decides who is at the front here — so the two views need no second
    // notion of focus.
    draw('left');
    draw('right');
    if (remember) ask('remember', { key: 'gui_view', value: mode });
}

/// 「そのパネルはいま無い」を言う3つ。同じ行を6回・4回・4回書いていた。
///
/// **括ったのは文言のためではなく、答えが1つであるため。** 同じ問いに同じ
/// 言葉で答える場所が10か所あると、いつか1か所だけ別の言い方になる。
/// `audit.py` の②が数え続けていたのはこの形である。
///
/// 呼び方は `if (!needViewer()) return;`。真偽を返すのは、`return null` の
/// 側と `return` の側の両方があるから（中で return するとその違いが消える）。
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

/// いまどのシェルタブに居るか。タブを動かす4つが同じ行を書いていた。
///
/// **この関数自身が5つ目になっていた。** 括るときに同じ文字列を一括置換して、
/// 中身まで `sayShellTab()` に置き換わり、呼ぶと自分を呼び続けた。
/// `node --check` は通り、audit は「きれいです」になり、記録ファイルも通った。
/// `node gui/drive.js` の例外欄だけが「Maximum call stack size exceeded」と
/// 言った。**括ったあとは動かす。**
function sayShellTab() {
    say(tr(`shell ${term.tab + 1} / ${term.tabs}`, `シェル ${term.tab + 1} / ${term.tabs}`));
}

/// The lower-cased extension, or ''. Four functions asked this question with
/// the same regex on four lines — the audit's "same line four times" — and
/// four copies of one rule is how one of them starts answering differently.
function extOf(row) {
    return (row.name.match(/\.([a-z0-9]+)$/i) || [, ''])[1].toLowerCase();
}

/// 中を開ける書庫の拡張子。**`cian-core` の `archive::ICON_EXTS` と同じ並びである。**
///
/// 開けない形式（7z・rar・bz2・xz・zst・単体の gz）を書庫の見た目にすると、
/// 利用者には「書庫に見えるのに開かない」になる。`.tar.gz` は最後の拡張子が
/// `gz` なので、`looksLikeArchive()` が名前で判定する。
///
/// ずれたら cian-core の `the_archive_look_matches_what_can_be_opened` が落ちる。
const ARCHIVE_EXTS = ['zip', 'jar', 'xpi', 'whl', 'epub', 'tar', 'tgz'];

/// 中を開ける書庫か。名前で見るのは `.tar.gz` のためである。
function looksLikeArchive(name) {
    const low = String(name || '').toLowerCase();
    if (low.endsWith('.tar.gz')) return true;
    return ARCHIVE_EXTS.includes((low.match(/\.([a-z0-9]+)$/) || [, ''])[1]);
}

/// What kind of thing this is, said in a word. Explorer's "種類" column —
/// which is more useful than the extension it is derived from, because the
/// extension is already right there in the name.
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

/// What kind of file this is, as a row class — the terminal build's
/// `kind_for` (render.rs), extension for extension. The class picks the
/// name's colour from the palette; a dotfile recedes to muted.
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

/// The row's small leading icon — the terminal build's `icon_for`
/// (render.rs), codepoint for codepoint, drawn from the bundled Nerd font.
/// Written as escapes and copied from that table, not from memory: a glyph
/// remembered wrong renders as some other picture, silently. The emoji set
/// below stays for the icon tiles, where a big picture is the point.
/// The one-character git state of a row, from the engine.
///
/// cian-tui draws this column in every listing inside a repository (`●` staged,
/// `✚` changed, `?` untracked, `‼` conflict, `~` a directory with changes under
/// it) and the window drew only the branch chip — so "which of these did I
/// touch" meant running `git status` in the shell beside a file manager that
/// already knew.
///
/// The `~` on a directory is the half that earns the column: it says where to
/// go next without walking in.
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

/// What an icon tile shows for a file. Deliberately coarse: a dozen kinds a
/// glance can tell apart, not a catalogue. Anything unknown is a plain page,
/// which is honest — the name below it is the real information.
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

/// A modified time, the way a listing shows one.
///
/// This year gets `MM-DD HH:MM`; anything older gets the year instead of the
/// clock — `ls -l` and Finder both do this, and for good reason. The year is
/// the same four digits on almost every row, so printing it everywhere spends
/// the width of the widest column saying the least. What the eye wants from
/// this column is "recently, or long ago".
function when(row) {
    if (!row.modified) return '';
    const d = new Date(row.modified * 1000);
    const p = (n) => String(n).padStart(2, '0');
    const md = `${p(d.getMonth() + 1)}-${p(d.getDate())}`;
    return d.getFullYear() === new Date().getFullYear()
        ? `${md} ${p(d.getHours())}:${p(d.getMinutes())}`
        : `${d.getFullYear()}-${md}`;
}

/// Which look is showing, and it *is* written down now.
///
/// The question was open for months because the answer looked expensive:
/// reading `init.lua` needs Lua, which needs a C compiler. It turned out the
/// terminal build already carries one — mlua, vendored, built green on
/// Windows every release — so the property being protected had been spent long
/// ago. The engine reads and writes the terminal build's own state file, so a
/// look chosen here is the look `cian` opens with, and the other way round.
let look = 0;

/// Forget any ground or palette a single pane was wearing.
///
/// A pane's own skin is set as inline custom properties on the pane element,
/// which beat `:root` for that subtree — that is the whole mechanism, and it
/// is also why choosing a *window* theme afterwards appeared to do nothing to
/// that pane. Both are "make this look like X"; the later one is the answer.
/// (Reported after choosing a pane theme and then a whole-window one: the
/// pane kept the first choice.)
function clearPaneSkins() {
    for (const which of ['left', 'right']) {
        paneSkin[which].ground = null;
        paneSkin[which].theme = null;
        paintPane(which);
    }
}

/// Tell the frame which way round we are.
///
/// **The title bar stayed light in every dark palette.** It is drawn by the
/// OS, not by the page, so no amount of CSS reaches it — Windows reads what
/// the *application* says its theme is. The window disagreed with itself
/// along its own top edge.
///
/// Read from the ground that is actually painted rather than from the name of
/// the look: there are eighteen palettes and `is_light` in cian-core judges
/// them by luminance for the same reason — 宵闇 and 墨 are not dark because of
/// how they are spelled. One door, called from both places that can change
/// the ground.
function tellFrame() {
    if (!window.cian || !window.cian.frame) return;
    const raw = getComputedStyle(document.documentElement).getPropertyValue('--bg').trim();
    const m = /^#?([0-9a-f]{2})([0-9a-f]{2})([0-9a-f]{2})$/i.exec(raw);
    if (!m) return;
    const [r, g, b] = [1, 2, 3].map((i) => parseInt(m[i], 16));
    // Rec. 601, the same arithmetic `theme.rs` uses, so the two builds never
    // disagree about which side of the line a palette is on.
    return window.cian.frame((299 * r + 587 * g + 114 * b) / 1000 > 128);
}

function setLook(i, remember = true) {
    look = (i + LOOKS.length) % LOOKS.length;
    // ウィンドウの見た目を選んだら、配色は選んでいないことになる。**変数もここで
    // 落とす。** `:theme 陰翳` は `pickTheme` を通らないので、そちらだけで
    // 落としていると `●` が配色の行に残ったままになる。
    palette = null;
    clearPaneSkins();
    const [value] = LOOKS[look];
    // At the look's own base size, follow the new look's base — 端末譲り is
    // 14px on purpose. An explicit Ctrl+= choice survives the switch.
    const wasBase = FONT.at === baseFont();
    clearPalette();
    if (value) document.documentElement.dataset.look = value;
    else delete document.documentElement.dataset.look;
    if (wasBase) setFont(baseFont(), false);
    if (viewer.ed) viewer.ed.updateOptions({ theme: editorTheme() });
    tellFrame();
    if (remember) {
        ask('remember', { key: 'gui_look', value: LOOKS[look][0] || 'hakuji' });
        // **覚えていた配色を、ここで消す。**
        //
        // `setPalette` は逆向きに `gui_look` を白磁へ戻している。片側しか
        // やっていなかったので、白磁を選んだ人の state.toml は
        // `theme = "nord"` と `gui_look = "hakuji"` が同居し、**起動のたびに
        // 残っていた配色が勝って**暗いまま開く**（これが
        // 「theme を選んでも次の起動で永続しない」の正体がこれ）。
        // 空で覚えさせる。`state_get` は空を「無い」と読む。
        ask('remember', { key: 'theme', value: '' });
    }
}

/// One of the eighteen. Same key, same list, same file the terminal build
/// reads its own choice out of.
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
        // Choosing a palette *is* choosing the window's ground. Left in
        // place, a `gui_look` of 陰翳 from last month silently overrode this
        // palette — and the terminal build's — on every startup after.
        look = 0;
        ask('remember', { key: 'gui_look', value: 'hakuji' });
    }
}

/// Which named palette is on, or null when one of the window's own looks is.
let palette = null;

/// What the keys do here, right now.
///
/// **Taken from cian-tui's own hint table, translated key for key.** The
/// terminal build carries this bar and the window did not, which is most of
/// why the two felt like different programs: cian tells you what you can
/// press, continuously, and a window that stayed silent made you remember
/// instead. Ordered by how often each is reached for, so a narrow window
/// drops from the end.
function hintsNow() {
    // The chat is in front of the viewer when both are up, so it answers
    // first. A bar naming the editor's keys over a conversation would be
    // naming keys that do not fire.
    if (chat.on) {
        return [['Enter', tr('send', '送信')], ['Shift+Enter', tr('newline', '改行')],
                ['Ctrl+V', tr('paste', '貼り付け')], ['Ctrl+R', tr('history', '履歴')],
                ['Esc', chat.pending ? tr('stop', '中断') : tr('close', '閉じる')]];
    }
    if (viewerHasKeys()) {
        // `STYLES[0]` is notepad and `STYLES[1]` is vim; this asked for 1 and
        // returned the notepad row. It had never been on screen to disagree
        // with — `drawHints()` was not called when a file opened — so an
        // inverted test sat here saying Shift+←→ 選択 under a --NORMAL-- line.
        if (style === 0) {
            // `メニュー。キー操作切替` as cian-tui names it here: from inside
            // notepad style `T` is a character, so this menu is the only way
            // back to the other grammar and the bar should say so.
            return [['Ctrl+S', tr('save', '保存')], ['Shift+←→', tr('select', '選択')], ['Ctrl+C / V', tr('copy / paste', 'コピー / 貼り付け')],
                ['Ctrl+F', tr('search', '検索')], ['Esc ×3', tr('close', '閉じる')], ['Shift+Enter', tr('menu. editor keys', 'メニュー。キー操作切替')]];
        }
        // `Shift+Enter` is on this row now. The menu is where the encoding,
        // blame, the preview and the external editor live, and in vim style
        // it was the one thing the bar never named — so "there is no way to
        // change the encoding in the editor" was a fair reading of the
        // screen, though `:enc` and the menu both had it all along.
        return [['Ctrl+S', tr('save', '保存')], ['Esc', tr('leave the editor', '編集終了')], ['/', tr('search', '検索')], ['i', tr('edit', '編集')],
            ['v', tr('select', '選択')], ['y', tr('copy', 'コピー')], ['d c y', tr('+ motion', '＋モーション')], [':q', tr('close', '閉じる')],
            // **ペインに嵌まっているときだけである。** ウィンドウを覆っているパネルから見ると
            // 渡る先が無く、動かないキーを並べることになる。シェルの行が
            // 「2つめのペインがあるときだけ」を見ているのと同じ作りである。
            // 1つずつ挙げるのも同じ理由である（`keycover.py` は家族にまとめた行を
            // 1件と数え、残り半分が押されていないことを隠す）。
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
        // Dynamic, as the terminal build's shell hints are: ^C only while a
        // drag selection exists (otherwise it names the gesture that makes
        // one), the pane keys only while there is a second pane to go to.
        const sel = window.getSelection();
        const hasSel = sel && !sel.isCollapsed && el.sPanes.contains(sel.anchorNode);
        const split = el.sPanes.querySelectorAll('.sgrid').length > 1;
        return [['Esc', tr('files', 'ファイル')],
            hasSel ? ['Ctrl+C', tr('copy the selection', '選択をコピー')] : [tr('drag', 'ドラッグ選択'), tr('select = copy', '= コピー')],
            // Named as two keys rather than one `Shift+←→` family, so
            // `scripts/keycover.py` counts each and can say which of them has
            // never been pressed — a family reads as one claim and hides half
            // of itself.
            ['Shift+←', tr('select left', '左へ選択')], ['Shift+→', tr('select right', '右へ選択')],
            ['Ctrl+V', tr('paste', '貼り付け')],
            // **走っているものを止める手である。** `Ctrl+C` をコピーに割り当てると
            // 中断がメニューの中にしか無くなるので、状態行にも表示する。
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
        if (filter.mode === 'find') return [[tr('type', '入力'), tr('narrow', 'フィルタ')], ['↑↓', tr('choose', '選ぶ')], ['Enter', tr('go there', 'そこへ')], ['Esc', tr('cancel', '取消')]];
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

/// Tell the layout how tall the two fixed foot bars actually are.
///
/// Measured, not declared: their text is set at a size the person changes
/// with Ctrl+=, so a number in the stylesheet would be right until the first
/// press. A listing whose last row sits under the status bar is a row you
/// cannot see or reach.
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
        // 押す鍵は同じでも、手元のキーボードに書いてある文字は違う。
        b.textContent = keyLabel(k);
        s.append(b, document.createTextNode(what));
        return s;
    }));
    // A narrow window gives up hints from just before the end, so the last
    // one — `? ヘルプ`, the door to all the others — is never the one lost.
    // It used to clip from the right, which dropped exactly that one first.
    while (el.hints.scrollWidth > el.hints.clientWidth && el.hints.children.length > 2) {
        el.hints.children[el.hints.children.length - 2].remove();
    }
    measureFoot();
}
