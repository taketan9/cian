/*
 * 配布物を組み立てる。Electron 本体とアプリのファイルをコピーして名前を変え、最後に中身を検査する。
 * exe の隣に .lua を置くと全員の設定が `resources/app` へ保存されるため、checkOut が .lua を見つけたら止める。
 */
const fs = require('fs');
const path = require('path');
const os = require('os');
const { execFileSync } = require('child_process');

const ROOT = path.join(__dirname, '..');
const NAME = 'cian';

function arg(name, fallback = null) {
    const i = process.argv.indexOf(`--${name}`);
    if (i < 0) return fallback;
    const v = process.argv[i + 1];
    return (!v || v.startsWith('--')) ? true : v;
}
const has = (name) => process.argv.includes(`--${name}`);

const version = (() => {
    const toml = fs.readFileSync(path.join(ROOT, 'Cargo.toml'), 'utf8');
    const m = toml.match(/^version = "(.*)"$/m);
    return m ? m[1] : '0.0.0';
})();

/// `gui/` からコピーしないものである。`node_modules` で実行に要るものは、`vendor.js` が `gui/vendor/` にコピーしている。
const SKIP_IN_GUI = new Set([
    'node_modules', 'package-lock.json',
    'drive.js', 'pack.js', 'vendor.js',       // ツール（開発のときだけ）
    'run.bat', 'run.sh',                      // 同梱版は cian の実行ファイルから起動する
    'REQUESTS.ja.md', 'ROADMAP.ja.md',        // 開発者向けの文書
]);

/// リポジトリの最上位からコピーするものである。`[コピー元, コピー先]` の形で書く。
function topFiles(platform) {
    const win = platform === 'win32';
    const rows = [
        ['README.md', 'README.md'],
        ['README.ja.md', 'README.ja.md'],
        ['LICENSE', 'LICENSE'],
        ['examples/init.lua', 'examples/init.lua'],
    ];
    if (win) {
        // 同梱版の手順は `START.ja.txt`、Electron を自分で用意する方法は `GUI.txt` に書いてある。
        // 社内で Electron を共用する場合に備え、両方を入れる。
        rows.push(['packaging/windows/START.ja.txt', 'START.ja.txt']);
        rows.push(['packaging/windows/GUI.txt', 'GUI.txt']);
        rows.push(['packaging/windows/CHECK.ja.txt', 'CHECK.ja.txt']);
        rows.push(['packaging/windows/DEPLOY.ja.txt', 'DEPLOY.ja.txt']);
    } else {
        rows.push(['packaging/macos/GUI.ja.txt', 'GUI.ja.txt']);
    }
    return rows.filter(([from]) => fs.existsSync(path.join(ROOT, from)));
}

function copyDir(src, dst, skip = new Set()) {
    fs.mkdirSync(dst, { recursive: true });
    for (const name of fs.readdirSync(src)) {
        if (skip.has(name)) continue;
        const s = path.join(src, name);
        const d = path.join(dst, name);
        const st = fs.lstatSync(s);
        if (st.isSymbolicLink()) {
            // Electron の中の symlink は link のままコピーする。辿ってコピーすると中身が二重になり、大きさが2倍になるためである。
            const to = fs.readlinkSync(s);
            fs.rmSync(d, { force: true, recursive: true });
            fs.symlinkSync(to, d);
        } else if (st.isDirectory()) {
            copyDir(s, d, skip);
        } else {
            fs.copyFileSync(s, d);
        }
    }
}

function dirSize(dir) {
    let n = 0;
    for (const name of fs.readdirSync(dir)) {
        const p = path.join(dir, name);
        const st = fs.lstatSync(p);
        if (st.isSymbolicLink()) continue;
        n += st.isDirectory() ? dirSize(p) : st.size;
    }
    return n;
}
const mb = (n) => `${(n / 1048576).toFixed(0)} MB`;

/// Electron の展開先を、run.bat・run.sh と同じ順で探す。順がツールごとに違うと、どの Electron で動いたかが分からなくなるためである。
function findElectron(platform) {
    const given = arg('electron');
    const cand = [];
    if (given && given !== true) cand.push(given);
    if (process.env.CIAN_ELECTRON_DIST) cand.push(process.env.CIAN_ELECTRON_DIST);
    for (const d of [path.join(ROOT, '..'), ROOT]) {
        if (!fs.existsSync(d)) continue;
        for (const name of fs.readdirSync(d)) {
            if (name.startsWith('electron-v')) cand.push(path.join(d, name));
        }
    }
    cand.push(path.join(__dirname, 'node_modules', 'electron', 'dist'));
    for (const c of cand) {
        if (platform === 'darwin' && fs.existsSync(path.join(c, 'Electron.app'))) return c;
        if (platform === 'win32' && fs.existsSync(path.join(c, 'electron.exe'))) return c;
        if (platform === 'linux' && fs.existsSync(path.join(c, 'electron'))) return c;
    }
    return null;
}

/// 同梱するエンジンのパスを返す。同梱版はリポジトリの target を探せないため、入れないと起動時に「cian-server not found」になる。
function engineFile(platform) {
    const exe = platform === 'win32' ? 'cian-server.exe' : 'cian-server';
    const given = arg('engine');
    if (given && given !== true) return given;
    for (const profile of ['release', 'debug']) {
        const p = path.join(ROOT, 'target', profile, exe);
        if (fs.existsSync(p)) return p;
    }
    return null;
}

/// 指定されたエンジンがあるかを、出力先を消す前に確かめる。パスを間違えると、前のビルドが消えて新しいものも作られないためである。
/// 無い場合は解決した絶対パスと、よくある原因を表示する。
function checkEngine(platform) {
    const given = arg('engine');
    if (!given || given === true) return;
    const at = path.resolve(given);
    if (fs.existsSync(at)) return;
    console.error(`NG: エンジンが見つかりません: ${at}`);
    // 隣に `.zip` がある場合は、展開していないことを伝える。利用者がパスの誤りだけを疑わないようにするためである。
    if (fs.existsSync(`${at}.zip`)) {
        console.error(`  ${path.basename(at)}.zip があります。まだ展開していません`);
        console.error('  展開してできた .exe を指定してください。');
        process.exit(1);
    }
    console.error('  --engine に指定したパスを確認してください。よくある原因:');
    // 日本語 Windows と OneDrive では、エクスプローラが「デスクトップ」と表示しても実体が `Desktop` の場合がある。
    // アドレスバーからコピーしたパスは表示名のため、エンジンが見つからない。
    console.error('  ・エクスプローラの表示名と実際のフォルダ名が違う（デスクトップ / Desktop）');
    console.error('  ・OneDrive の「オンラインのみ」のファイルで、まだダウンロードされていない');
    console.error('  ・zip の中のパスを指定している（先に展開してください）');
    console.error('  原因が分からない場合は、gui のあるフォルダへコピーし、相対パスで指定してください。');
    process.exit(1);
}

/// アプリ（`resources/app` の中身）を置く。フルの組み立てと `--app-only` の両方が layApp を呼ぶ。
function layApp(appDir, platform) {
    fs.rmSync(appDir, { recursive: true, force: true });
    copyDir(__dirname, appDir, SKIP_IN_GUI);
    const engine = engineFile(platform);
    if (engine) {
        // エンジンを `cian-server[.exe]` の名前でコピーする。`engine.js` は `cian-server[.exe]` だけを探し、
        // リリースの資材は名前が違うためである。
        const want = platform === 'win32' ? 'cian-server.exe' : 'cian-server';
        const to = path.join(appDir, want);
        fs.copyFileSync(engine, to);
        if (platform !== 'win32') fs.chmodSync(to, 0o755);
        const from = path.basename(engine);
        const renamed = from === want ? '' : `  ← ${from}`;
        console.log(`  + ${want}（${mb(fs.statSync(engine).size)}）${renamed}`);
    }
    // ウィンドウのアイコンを入れる。`main.js` は自分の隣を先に探すため、同梱版では `resources/app` に要る。
    for (const n of ['cian.ico', 'cian.png']) {
        const from = path.join(ROOT, n);
        if (fs.existsSync(from)) fs.copyFileSync(from, path.join(appDir, n));
    }
    // 同梱版の package.json から、実行に使わない項目を除く。
    // devDependencies を残すと、中を見た利用者が npm install が必要だと誤解するためである。
    const pkg = JSON.parse(fs.readFileSync(path.join(appDir, 'package.json'), 'utf8'));
    delete pkg.devDependencies;
    delete pkg.dependencies;
    delete pkg.scripts;
    pkg.version = version;
    fs.writeFileSync(path.join(appDir, 'package.json'), JSON.stringify(pkg, null, 2) + '\n');
}

/// 組み立てた配布物の中身を検査し、欠けたものがあれば止める。`vendor.js` はフォントが無くても続けるため、検査しないとフォントの無い zip が出る。
function checkOut(target, appDir, platform) {
    const bad = [];
    const need = ['main.js', 'renderer.js', 'index.html', 'engine.js', 'startfolder.js', 'preload.js',
                  'vendor/monaco/vs/loader.js', 'vendor/fonts/cian.ttf'];
    // 画面のファイルは index.html が読み込む名前をすべて確かめる。
    // renderer/ のファイルが1つ欠けると、画面は出るが、欠けたファイルが持つ操作だけが動かないためである。
    const html = fs.existsSync(path.join(appDir, 'index.html'))
        ? fs.readFileSync(path.join(appDir, 'index.html'), 'utf8') : '';
    for (const m of html.matchAll(/<script src="([^"]+\.js)"><\/script>/g)) need.push(m[1]);
    for (const n of new Set(need)) {
        if (!fs.existsSync(path.join(appDir, n))) bad.push(`resources/app/${n} が無い`);
    }
    const exe = platform === 'win32' ? 'cian-server.exe' : 'cian-server';
    if (!fs.existsSync(path.join(appDir, exe))) bad.push(`エンジン（${exe}）が無い`);
    const launcher = platform === 'win32' ? path.join(target, `${NAME}.exe`)
                                          : path.join(target, `${NAME}.app`);
    if (!fs.existsSync(launcher)) bad.push(`${path.basename(launcher)} が無い`);
    // Windows では vim/ があるかを検査する。無いと `:vim` が使えない cian が配られる。多くは git の作業ツリーから組み立てた場合である。
    if (platform === 'win32' && !fs.existsSync(path.join(target, 'vim'))) {
        bad.push('vim/ が無い。python3 scripts/fetch-vim.py でダウンロードするか、cian-src-win.zip から組み立てる');
    }
    // vim とエンジンの階層の差を検査する。エンジンは隣から上へ3階層までしか vim を探さない（`editor::beside`）。
    // 数え方を Rust から書き写さず、vim が `cian.exe` の隣、エンジンが vim の2階層下にあることを確かめる。
    if (platform === 'win32' && fs.existsSync(path.join(target, 'vim'))) {
        const rel = path.relative(target, appDir).split(path.sep).length;
        if (rel !== 2) {
            bad.push(`エンジンが cian.exe の ${rel} 階層下にある（正しくは 2）`
                + '。editor::beside は上へ3階層までしか探さないため、:vim が vim を見つけられない');
        }
    }
    if (fs.existsSync(path.join(appDir, '..', 'default_app.asar'))) {
        bad.push('resources/default_app.asar が残っている（Electron の既定画面が開く）');
    }
    // exe の隣の .lua を検査する。.lua があると、しおりの保存先が `resources/app` になるためである。
    for (const n of fs.readdirSync(appDir)) {
        if (n.endsWith('.lua')) bad.push(`resources/app/${n}：設定を exe の隣に置かない`);
    }
    if (bad.length) {
        console.error('\nNG:');
        for (const b of bad) console.error(`  - ${b}`);
        process.exit(1);
    }
}

function packWindows(target, dist) {
    fs.mkdirSync(target, { recursive: true });
    for (const name of fs.readdirSync(dist)) {
        if (name === 'resources') {
            // 既定の app（default_app.asar）は入れない。入れると cian の resources/app より先に読まれ、Electron の案内画面が開くためである。
            for (const r of fs.readdirSync(path.join(dist, 'resources'))) {
                if (r === 'app' || r === 'default_app.asar') continue;
                const s = path.join(dist, 'resources', r);
                const d = path.join(target, 'resources', r);
                if (fs.statSync(s).isDirectory()) copyDir(s, d);
                else fs.copyFileSync(s, d);
            }
            continue;
        }
        const s = path.join(dist, name);
        const d = path.join(target, name);
        if (fs.statSync(s).isDirectory()) copyDir(s, d);
        else fs.copyFileSync(s, d);
    }
    const from = path.join(target, 'electron.exe');
    if (fs.existsSync(from)) {
        fs.renameSync(from, path.join(target, `${NAME}.exe`));
        console.log(`  + ${NAME}.exe`);
    }
    // 同梱の vim を、利用者が入れ替えられる最上位（`cian.exe` の隣）にコピーする。macOS は `/usr/bin/vim` を使う。
    // 会社の Windows には vim が無く、cian は隣の vim を使える（`editor::beside_exe`）ためである。
    const vim = path.join(ROOT, 'vim');
    if (fs.existsSync(vim)) {
        copyDir(vim, path.join(target, 'vim'));
        console.log(`  + vim/（${mb(dirSize(vim))}）`);
    }
    return path.join(target, 'resources', 'app');
}

/// ディレクトリの中身の合計のバイト数を返す。組み立てたものの大きさを表示するために使う。
function dirSize(dir) {
    let n = 0;
    for (const e of fs.readdirSync(dir, { withFileTypes: true })) {
        const p = path.join(dir, e.name);
        n += e.isDirectory() ? dirSize(p) : fs.statSync(p).size;
    }
    return n;
}

/// `rcedit` で exe のアイコンを差し替える。PE リソースのため、Electron の機能では変えられない。
/// `rcedit` が無い場合も配布はでき、エクスプローラ上の exe の絵だけが Electron のままになる。
function burnIcon(target) {
    const rcedit = arg('rcedit');
    const ico = path.join(ROOT, 'cian.ico');
    const exe = path.join(target, `${NAME}.exe`);
    if (!(rcedit && rcedit !== true) || !fs.existsSync(exe)) {
        console.log('  - exe のアイコンは Electron のまま（--rcedit <rcedit.exe> で変更できる）');
        return;
    }
    if (!fs.existsSync(ico)) { console.log('  - cian.ico が無い'); return; }
    try {
        execFileSync(rcedit, [exe,
            '--set-icon', ico,
            '--set-version-string', 'ProductName', 'cian',
            '--set-version-string', 'FileDescription', 'cian — two-pane file manager',
            '--set-version-string', 'CompanyName', 'cian',
            '--set-file-version', version,
            '--set-product-version', version,
        ], { stdio: 'inherit' });
        console.log('  + exe のアイコンと名前を変更した（rcedit）');
    } catch (e) {
        console.error(`NG: rcedit に失敗: ${e.message}`);
        process.exit(1);
    }
}

function packMac(target, dist) {
    const app = path.join(target, `${NAME}.app`);
    fs.mkdirSync(target, { recursive: true });
    fs.rmSync(app, { recursive: true, force: true });
    copyDir(path.join(dist, 'Electron.app'), app);
    // 元の署名を消す。中身を変えた後に残すと、OS が .app を「壊れている」と表示するためである。
    fs.rmSync(path.join(app, 'Contents', '_CodeSignature'), { recursive: true, force: true });
    const macos = path.join(app, 'Contents', 'MacOS');
    if (fs.existsSync(path.join(macos, 'Electron'))) {
        fs.renameSync(path.join(macos, 'Electron'), path.join(macos, NAME));
    }
    const res = path.join(app, 'Contents', 'Resources');
    fs.rmSync(path.join(res, 'default_app.asar'), { force: true });
    const plist = path.join(app, 'Contents', 'Info.plist');
    const set = (k, v) => {
        try {
            execFileSync('/usr/libexec/PlistBuddy', ['-c', `Set :${k} ${v}`, plist], { stdio: 'ignore' });
        } catch {
            execFileSync('/usr/libexec/PlistBuddy', ['-c', `Add :${k} string ${v}`, plist], { stdio: 'ignore' });
        }
    };
    set('CFBundleName', NAME);
    set('CFBundleDisplayName', NAME);
    set('CFBundleExecutable', NAME);
    // バンドル ID は bundle-gui.sh と同じにする。違う ID では、設定も権限も別のアプリとして扱われるためである。
    set('CFBundleIdentifier', 'com.taketan.cian');
    set('CFBundleShortVersionString', version);
    const icns = path.join(ROOT, 'packaging', 'macos', 'icns.py');
    if (fs.existsSync(icns)) {
        execFileSync('python3', [icns, path.join(res, 'cian.icns')], { stdio: 'inherit' });
        fs.rmSync(path.join(res, 'electron.icns'), { force: true });
        set('CFBundleIconFile', 'cian.icns');
    }
    console.log(`  + ${NAME}.app`);
    return path.join(res, 'app');
}

/// 組み立てた .app に、その場で作る署名（ad-hoc）を付ける。署名が無いと、macOS が .app を「壊れている」と表示するためである。
/// 中身をすべて置いた後に署名する。Windows の exe には署名しない（`packaging/macos/bundle-gui.sh` と同じ手順）。
function signMac(target) {
    const app = path.join(target, `${NAME}.app`);
    try {
        execFileSync('codesign', ['--force', '--deep', '--sign', '-', app], { stdio: 'ignore' });
        console.log('  + 署名した（ad-hoc）');
    } catch {
        console.log('  - 署名できなかった（動作するが、初回に警告が出る場合がある）');
    }
}

/// 組み立てた .app を `/Applications` に置き、Dock に並べる（`--install`）。
/// 薄い .app は `bundle-gui.sh --dock` が作る。どちらも同じ場所を使うため、後から置いた方が残る。
function installMac(target, to) {
    const app = path.join(target, `${NAME}.app`);
    if (fs.existsSync(to)) {
        console.log(`  - 置き換えます: ${to}`);
        fs.rmSync(to, { recursive: true, force: true });
    }
    fs.mkdirSync(path.dirname(to), { recursive: true });
    execFileSync('/bin/cp', ['-R', app, to]);
    const lsregister = '/System/Library/Frameworks/CoreServices.framework'
        + '/Frameworks/LaunchServices.framework/Support/lsregister';
    if (fs.existsSync(lsregister)) {
        try { execFileSync(lsregister, ['-f', to], { stdio: 'ignore' }); } catch {}
    }
    console.log(`  + ${to}`);
    if (!has('dock')) return;
    // Dock に入ったかを、`killall Dock` の後に読み直して確かめる。
    // `defaults` の書き込みは cfprefsd のキャッシュを経て Dock に届くためである。
    const inDock = () => {
        try {
            const out = execFileSync('/bin/sh', ['-c',
                'defaults export com.apple.dock - 2>/dev/null | plutil -p - 2>/dev/null'],
                { encoding: 'utf8' });
            return out.includes(path.basename(to));
        } catch { return false; }
    };
    if (inDock()) { console.log('  = Dock には既にあります'); return; }
    execFileSync('defaults', ['write', 'com.apple.dock', 'persistent-apps', '-array-add',
        `<dict><key>tile-data</key><dict><key>file-data</key><dict>`
        + `<key>_CFURLString</key><string>${to}</string>`
        + `<key>_CFURLStringType</key><integer>0</integer></dict></dict></dict>`]);
    execFileSync('killall', ['Dock']);
    execFileSync('/bin/sh', ['-c', 'sleep 3']);
    console.log(inDock() ? '  + Dock に追加しました'
                         : '  - Dock に追加できませんでした（Dock の並べ替え中は反映されません。もう一度実行してください）');
}

function main() {
    if (has('where')) {
        console.log('入れるもの:');
        console.log(`  gui/（${[...SKIP_IN_GUI].join(' と ')} を除く）`);
        for (const [from, to] of topFiles(arg('platform', process.platform))) {
            console.log(`  ${from}  →  ${to}`);
        }
        console.log('  target/{release,debug}/cian-server[.exe]');
        return;
    }
    const out = arg('out');
    if (!out || out === true) {
        console.error('使い方: node gui/pack.js --out <出力先> [--platform win32|darwin]');
        console.error('        [--electron <展開先>] [--engine <cian-server>] [--rcedit <rcedit.exe>]');
        console.error('        [--app-only] [--zip] [--install [先.app]] [--dock]');
        console.error('        --where で中身だけ表示');
        process.exit(2);
    }
    const platform = arg('platform', process.platform);
    const target = path.join(out, NAME);
    const appOnly = has('app-only');

    // 出力先を消す前にエンジンのパスを確かめる。`--app-only` も `resources/app` を消してからコピーするためである。
    checkEngine(platform);

    console.log(`cian ${version} を ${platform} 向けに組み立てます → ${target}`);

    if (appOnly) {
        // 更新用の組み立てでは Electron を変えない。そのため、大きさは数十MB になる。
        const appDir = platform === 'darwin'
            ? path.join(target, `${NAME}.app`, 'Contents', 'Resources', 'app')
            : path.join(target, 'resources', 'app');
        if (!fs.existsSync(path.dirname(appDir))) {
            console.error(`NG: ${path.dirname(appDir)} がありません（先に --app-only を付けずに組み立ててください）`);
            process.exit(1);
        }
        layApp(appDir, platform);
        checkOut(target, appDir, platform);
        console.log(`できました（アプリだけ・${mb(dirSize(appDir))}）`);
        return;
    }

    const dist = findElectron(platform);
    if (!dist) {
        console.error(`NG: ${platform} の Electron が見つかりません。`);
        console.error('  --electron <展開先> で指定するか、gui で npm install を実行してください。');
        process.exit(1);
    }
    console.log(`Electron: ${dist}`);
    // Windows では、前に組み立てた `cian.exe` が動いているとファイルがロックされ、消せない（EBUSY）。
    // 数回待ってから再試行し、失敗した場合は使っていそうなプロセスを表示する。
    try {
        fs.rmSync(target, { recursive: true, force: true, maxRetries: 5, retryDelay: 200 });
    } catch (e) {
        if (e.code !== 'EBUSY' && e.code !== 'EPERM' && e.code !== 'ENOTEMPTY') throw e;
        console.error(`NG: ${target} を消せません（${e.code}）。中のファイルをほかのプログラムが使っています。`);
        console.error('  ・前に組み立てた cian.exe が動いていませんか（cian-server.exe / cian-tui.exe も）');
        console.error('  ・エクスプローラでフォルダを開いていませんか（プレビュー ウィンドウがファイルを開きます）');
        console.error('  ・フォルダの中を作業ディレクトリにしている端末はありませんか');
        process.exit(1);
    }
    const appDir = platform === 'darwin' ? packMac(target, dist) : packWindows(target, dist);
    layApp(appDir, platform);
    if (platform === 'win32') burnIcon(target);
    for (const [from, to] of topFiles(platform)) {
        const d = path.join(target, to);
        fs.mkdirSync(path.dirname(d), { recursive: true });
        fs.copyFileSync(path.join(ROOT, from), d);
    }
    // 共有マシン用のフォルダ `default-config` を空で作る。入れた .lua は、初回だけ各人の ~/.config/cian に main.js がコピーする。
    fs.mkdirSync(path.join(target, 'default-config'), { recursive: true });
    checkOut(target, appDir, platform);
    if (platform === 'darwin') signMac(target);
    console.log(`できました（${mb(dirSize(target))}）`);

    if (platform === 'darwin' && has('install')) {
        const to = arg('install');
        installMac(target, to && to !== true ? to : `/Applications/${NAME}.app`);
    }

    if (has('zip')) {
        const zip = `${target}-${platform === 'win32' ? 'win-x64' : 'macos'}.zip`;
        fs.rmSync(zip, { force: true });
        if (platform === 'darwin' || os.platform() !== 'win32') {
            execFileSync('/usr/bin/ditto', ['-c', '-k', '--sequesterRsrc', '--keepParent', target, zip]);
        } else {
            execFileSync('powershell', ['-c', `Compress-Archive -Path "${target}" -DestinationPath "${zip}" -Force`]);
        }
        console.log(`  + ${path.basename(zip)}（${mb(fs.statSync(zip).size)}）`);
    }
}

main();
