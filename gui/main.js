'use strict';
// Electron の main プロセスである。ウィンドウを1つ開き、画面とエンジンをつなぐ。
// 画面には Node を渡さず、preload の1経路だけを渡す。一覧を描く画面がディスクを読めないようにするためである。

const { app, BrowserWindow, Menu, ipcMain, nativeImage, nativeTheme, dialog } = require('electron');

/// ファイルの種類に OS のアイコンが無い場合に、ドラッグ中に表示する絵である。
/// `startDrag` は空のアイコンを受け付けないため、ファイルではなく SVG で持つ。
const DRAG_ICON = nativeImage.createFromDataURL(
    'data:image/svg+xml;base64,' + Buffer.from(
        '<svg xmlns="http://www.w3.org/2000/svg" width="32" height="32">'
        + '<rect x="6" y="3" width="20" height="26" rx="3" fill="#f2f2f4" stroke="#9aa0a6"/>'
        + '<path d="M10 10h12M10 15h12M10 20h8" stroke="#9aa0a6" stroke-width="2"/></svg>',
    ).toString('base64'));
const path = require('node:path');
const fs = require('node:fs');
const os = require('node:os');
const { Engine } = require('./engine');

let engine = null;

/// GPU を使わず CPU で描く。VM・RDP・制限された Windows では Chromium が GPU を使えず、ウィンドウが閉じなくなるためである。
/// GPU を使う場合は CIAN_GPU=1 を設定する。Electron は `ready` の後に読まないため、起動の直後に判定する。
if (process.env.CIAN_GPU !== '1') app.disableHardwareAcceleration();

/// ページを描く前のウィンドウの背景色である。エンジンが 1.5 秒以内に `settings.ground` を返さない場合だけ使う。
/// 保存した配色と違う色で開くと、起動のたびに背景が一瞬違う色で表示されるためである。
const GROUNDS = { hakuji: '#f7f8f8', inei: '#14110f', terminal: '#0c0c0c' };

/// ウィンドウに渡す cian のアイコンを返す。渡さないと、Windows のタスクバーが Electron のアイコンを表示する。
/// ファイルが無い場合は空のオブジェクトを返す。Electron は読めないアイコンを受け付けないためである。
function iconArg() {
    for (const at of besideOrAbove('cian.ico')) {
        if (fs.existsSync(at)) return { icon: at };
    }
    return {};
}

/// 探す場所を返す。配布版では `main.js` の隣、リポジトリでは最上位のフォルダである。
function besideOrAbove(name) {
    return [path.join(__dirname, name), path.join(__dirname, '..', name)];
}

/// macOS の Dock に `cian.png` を設定する。Dock は `.app` から絵を取り、リポジトリから起動すると Electron の絵になる。
/// `nativeImage` は `.ico` を Windows でしか読めないため、`packaging/icon.py` が書く PNG を使う。
function nameTheDock() {
    if (process.platform !== 'darwin' || !app.dock) return;
    for (const at of besideOrAbove('cian.png')) {
        if (!fs.existsSync(at)) continue;
        const img = nativeImage.createFromPath(at);
        if (!img.isEmpty()) app.dock.setIcon(img);
        return;
    }
}

function createWindow(ground) {
    const win = new BrowserWindow({
        width: 1200,
        height: 800,
        backgroundColor: ground,
        // タイトルは cian の名前の由来（README の冒頭）を書く。index.html の <title> と同じ文字にする。
        // ページを読み込んだ後にタイトルバーの文字が変わらないようにするためである。
        title: 'cian — Comfortable Interface for Agile file explorer Navigation',
        ...iconArg(),
        webPreferences: {
            preload: path.join(__dirname, 'preload.js'),
            contextIsolation: true,
            nodeIntegration: false,
            sandbox: false,
        },
    });
    win.loadFile(path.join(__dirname, 'index.html'));

    // 画面のコンソールの出力を、起動した端末に出す。開発者ツールを開かない環境では、画面の例外が端末にしか残らないためである。
    win.webContents.on('console-message', (_e, level, message, line, source) => {
        const where = source ? `${source.split('/').pop()}:${line}` : 'renderer';
        const how = level >= 2 ? console.error : console.log;
        how(`[${where}] ${message}`);
    });
    return win;
}

/// OS にウィンドウの明暗を伝える。Windows のタイトルバーと macOS の信号ボタンの背景は `nativeTheme.themeSource` で決まる。
/// `themeSource` はアプリ全体の値のため、配色を変えるたびに画面から呼ぶ関数にしている。
function setFrameTheme(light) {
    try {
        nativeTheme.themeSource = light ? 'light' : 'dark';
    } catch {
        // 古い Electron は `themeSource` を持たない。ウィンドウは開き、枠は OS の既定の色で描かれる。
    }
}

/// メニューバーを設定する。Electron の既定のメニューは Windows で Ctrl+A・C・X・V・Z・Y・R を先に取り、cian のキーが動作しないためである。
/// macOS 以外ではメニューを置かない。macOS では Edit を残す。Edit が無いと入力欄で Cmd+C・Cmd+V が動作しないためである。
function installMenu() {
    if (process.platform !== 'darwin') {
        Menu.setApplicationMenu(null);
        return;
    }
    Menu.setApplicationMenu(Menu.buildFromTemplate([
        { role: 'appMenu' },
        { role: 'editMenu' },
        { role: 'windowMenu' },
    ]));
}

/// 共有マシンの初回だけ、`default-config\*.lua` を `~/.config/cian` にコピーする。既にあるファイルは上書きしない。
/// exe の隣に置くと隣の設定が優先され、書けない場所に保存されるためである（`packaging/windows/DEPLOY.ja.txt`）。
function seedConfig() {
    const home = app.getPath('home');
    const mine = process.env.CIAN_CONFIG_DIR || path.join(home, '.config', 'cian');
    const seeds = [
        path.join(__dirname, 'default-config'),
        path.join(__dirname, '..', 'default-config'),
        path.join(__dirname, '..', '..', 'default-config'),
    ].filter((d) => fs.existsSync(d));
    if (!seeds.length) return;
    try {
        fs.mkdirSync(mine, { recursive: true });
        for (const name of fs.readdirSync(seeds[0])) {
            if (!name.endsWith('.lua')) continue;
            const to = path.join(mine, name);
            if (fs.existsSync(to)) continue;
            fs.copyFileSync(path.join(seeds[0], name), to);
        }
    } catch (e) {
        // 既定の設定を配置できなくても cian は起動する。起動を中止せず、原因をログに残す。
        console.error(`default-config をコピーできませんでした: ${e.message}`);
    }
}

/// アプリの名前と AppUserModelID を、ウィンドウを作る前に設定する。
/// 設定しないと、Windows のタスクバーが起動元と Electron で2つのボタンを表示するためである。
function nameSelf() {
    app.setName('cian');
    if (process.platform === 'win32') app.setAppUserModelId('jp.cian.cian');
}

app.whenReady().then(async () => {
    nameSelf();
    seedConfig();
    nameTheDock();
    installMenu();
    // 引数のうち `-` で始まらない最初の1つを開始フォルダにする。Chromium のスイッチはどの位置にも来るためである。
    // 引数が無い場合は何も渡さず、エンジンが init.lua の `home`、ホームの順で決める（端末版の `default_home` と同じ）。
    const where = process.argv.slice(2).find((a) => !a.startsWith('-'));
    engine = new Engine(where || null);
    // 画面からの呼び出しを、メソッド名ごとエンジンに渡す。メソッドを足すたびに main.js を直さないためである。
    ipcMain.handle('cian', async (_event, method, params) => {
        try {
            return { ok: await engine.call(method, params) };
        } catch (e) {
            return { error: String(e.message || e) };
        }
    });

    // cian のファイルを、他のアプリへドラッグで渡す。端末版はドラッグを始められないため、クリップボードを使う。
    // `startDrag` はドラッグの開始中に呼ぶ必要があるため、返事を待つ `handle` ではなく `on` で受ける。
    ipcMain.on('cian-drag', async (event, paths) => {
        if (!Array.isArray(paths) || !paths.length) return;
        let icon;
        try {
            icon = await app.getFileIcon(paths[0], { size: 'normal' });
        } catch { /* fall through to the drawn one */ }
        // 種類に絵が無いファイルでは空のアイコンが返り、Electron が受け付けないため、DRAG_ICON に替える。
        if (!icon || icon.isEmpty()) icon = DRAG_ICON;
        try {
            event.sender.startDrag({ files: paths, file: paths[0], icon });
        } catch { /* the gesture ended before we got here */ }
    });

    // ウィンドウを開いている間に配色が変わった場合に、枠の明暗を合わせる。`T` と `:theme` の両方が `cian-frame` を呼ぶ。
    ipcMain.handle('cian-frame', (_event, light) => {
        setFrameTheme(!!light);
        // 設定した結果の値を返す。Windows のタイトルバーは手元で撮影できず、検査が確かめられるのは返した値だけのためである。
        try {
            return nativeTheme.themeSource;
        } catch {
            return 'unknown';
        }
    });

    // 画面（gui/renderer/system.js）が F11 を受けた際に、ウィンドウの全画面を切り替える。
    // ウィンドウを変えられるのはメインのプロセス（main.js）だけのためである。
    ipcMain.handle('cian-fullscreen', (event) => {
        const win = BrowserWindow.fromWebContents(event.sender);
        if (!win) return false;
        win.setFullScreen(!win.isFullScreen());
        return win.isFullScreen();
    });
    // ウィンドウを作る前に、保存した配色の背景色をエンジンに問い合わせる。
    // エンジンが応答しない場合にウィンドウが開かないのを防ぐため、1.5 秒で打ち切る。
    let ground = GROUNDS.hakuji;
    let light = true;
    try {
        const s = await Promise.race([
            engine.call('settings', {}),
            new Promise((_, no) => setTimeout(() => no(new Error('slow')), 1500)),
        ]);
        if (s && s.ground && s.ground.bg) {
            ground = s.ground.bg;
            light = !!s.ground.light;
        } else if (s && GROUNDS[s.look]) {
            ground = GROUNDS[s.look];
            light = s.look === 'hakuji';
        }
    } catch { /* the default ground */ }
    // ウィンドウを作る前にタイトルバーの明暗を設定する。Windows はアプリのテーマでタイトルバーを描き、暗い配色でも白くなるためである。
    setFrameTheme(light);
    const win = createWindow(ground);
    // エンジンが自分から送る通知を、解釈せずにウィンドウへ渡す。進捗の表示は画面が行う。
    engine.onEvent = (msg) => {
        if (!win.isDestroyed()) win.webContents.send('cian-event', msg);
    };

    app.on('activate', () => {
        if (BrowserWindow.getAllWindows().length === 0) createWindow(ground);
    });
});

app.on('window-all-closed', () => {
    if (engine) engine.stop();
    // macOS ではウィンドウが無くてもアプリを残し、Windows ではアプリを終了する。各 OS の慣習に合わせるためである。
    if (process.platform !== 'darwin') app.quit();
});

app.on('before-quit', () => {
    if (engine) engine.stop();
});
