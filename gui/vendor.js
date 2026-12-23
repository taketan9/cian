// エディタの実行に要るファイルを、node_modules から gui/vendor/ にコピーする（実行: `node gui/vendor.js`）。
// 言語サービス（7 MB）も入れる。Monaco は `.js` を開くと tsMode を読み込み、無いと開くたびに例外を出すためである。

const fs = require('node:fs');
const path = require('node:path');

const HERE = __dirname;
const MODULES = path.join(HERE, 'node_modules');
const OUT = path.join(HERE, 'vendor');

/// エディタが実行時に読み込むものの一覧である。
const WANTED = [
    ['monaco-editor/min/vs/loader.js', 'monaco/vs/loader.js'],
    ['monaco-editor/min/vs/base', 'monaco/vs/base'],
    ['monaco-editor/min/vs/editor', 'monaco/vs/editor'],
    ['monaco-editor/min/vs/basic-languages', 'monaco/vs/basic-languages'],
    ['monaco-editor/min/vs/language', 'monaco/vs/language'],
    // 日本語の文言だけを入れる。英語は editor.main.js に入っており、他の言語は画面が使わないためである。
    ['monaco-editor/min/vs/nls.messages.ja.js', 'monaco/vs/nls.messages.ja.js'],
    ['monaco-vim/dist/monaco-vim.umd.js', 'monaco-vim.js'],
    // 図を描く mermaid を入れる。端末版は mermaid の図を矢印の一覧で表示するが、ウィンドウ版は図を描く。
    ['mermaid/dist/mermaid.min.js', 'mermaid.js'],
    ['mermaid/LICENSE', 'mermaid.LICENSE'],
    // ライセンスの文書をコードと一緒に配る。どちらも MIT で、minify した JavaScript だけを配ると条件を満たさないためである。
    ['monaco-editor/LICENSE', 'monaco-editor.LICENSE'],
    ['monaco-editor/ThirdPartyNotices.txt', 'monaco-editor.ThirdPartyNotices.txt'],
    ['monaco-vim/LICENSE', 'monaco-vim.LICENSE'],
];

/// ファイルとフォルダをコピーする。source map は大きさが倍になり、実行には使わないためコピーしない。
function copy(from, to) {
    const stat = fs.statSync(from);
    if (stat.isDirectory()) {
        fs.mkdirSync(to, { recursive: true });
        for (const name of fs.readdirSync(from)) copy(path.join(from, name), path.join(to, name));
        return;
    }
    if (from.endsWith('.map')) return;
    fs.mkdirSync(path.dirname(to), { recursive: true });
    fs.copyFileSync(from, to);
}

function bytes(dir) {
    let n = 0;
    for (const name of fs.readdirSync(dir)) {
        const at = path.join(dir, name);
        const s = fs.statSync(at);
        n += s.isDirectory() ? bytes(at) : s.size;
    }
    return n;
}

const missing = WANTED.filter(([from]) => !fs.existsSync(path.join(MODULES, from)));
if (missing.length) {
    console.error('node_modules に無いものがあります:');
    for (const [from] of missing) console.error(`  ${from}`);
    console.error('\ngui/ で npm install を先に実行してください。');
    process.exit(1);
}

fs.rmSync(OUT, { recursive: true, force: true });
for (const [from, to] of WANTED) copy(path.join(MODULES, from), path.join(OUT, to));

// フォント（HackGen Console NF）を vendor/fonts/ にコピーする。OS に無い場合、一覧が等幅にならないためである。
// 探す順は CIAN_FONT・release.yml が置く vendor-font/・OS のフォントで、vendor.js はダウンロードしない。
const FONT_SOURCES = [
    process.env.CIAN_FONT,
    path.join(HERE, '..', 'vendor-font', 'cian.ttf'),
    path.join(require('node:os').homedir(), 'Library/Fonts/HackGenConsoleNF-Regular.ttf'),
    'C:/Windows/Fonts/HackGenConsoleNF-Regular.ttf',
    '/usr/share/fonts/truetype/hackgen/HackGenConsoleNF-Regular.ttf',
].filter(Boolean);
const font = FONT_SOURCES.find((p) => fs.existsSync(p));
if (font) {
    copy(font, path.join(OUT, 'fonts', 'cian.ttf'));
} else {
    console.error('フォントが見つかりません（無くても動きますが、一覧が等幅になりません）。探した場所:');
    for (const p of FONT_SOURCES) console.error(`  ${p}`);
    console.error('release.yml と同じ HackGen_NF の zip から vendor-font/cian.ttf に置いてください。');
}
console.log(`gui/vendor/  ${(bytes(OUT) / 1024 / 1024).toFixed(1)} MB`);
