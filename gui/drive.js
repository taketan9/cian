// 本物のウィンドウ版にキーを送り、画面に起きたことを読み返す（`node gui/drive.js [キー…]`）。
// Electron をデバッグ用のポートつきで起動し、パッケージを足さず Node の WebSocket と CDP で操作する。

const { spawn } = require('node:child_process');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');

/// 走行ごとに pid から別のポートを決める。固定すると、前の走行で残ったウィンドウが応答するためである。
/// `whose()` は、接続したウィンドウが自分の走行のものかを確かめる。
const PORT = 9200 + (process.pid % 300);
const ROOT = path.join(__dirname, '..');

/// 人が呼ぶキーの名前を、CDP が受け取る形に変える表である。
const NAMED = {
    Esc: 'Escape', Enter: 'Enter', Tab: 'Tab', Space: ' ',
    Down: 'ArrowDown', Up: 'ArrowUp', Left: 'ArrowLeft', Right: 'ArrowRight',
    Bksp: 'Backspace', F5: 'F5',
    // ページ送りと行頭・行末。ヘルプが名前を挙げているのに、綴りが無いだけで
    // 押せなかった。押していないキーと、押せないキーは別のこと。
    PgUp: 'PageUp', PgDn: 'PageDown', Home: 'Home', End: 'End',
    Del: 'Delete',
};

function parseKey(spec) {
    // `Mod` は OS ごとの修飾キーで、macOS では Cmd、Windows では Ctrl に変える。
    // Monaco も同じ規則で Ctrl+S を割り当てるため、macOS で Ctrl を送ると保存のキーが動作しない。
    spec = spec.replace(/^Mod\+/, process.platform === 'darwin' ? 'Meta+' : 'Ctrl+');
    // `+` はキーでもあり、修飾キーの区切りでもある。そのまま `+` で分けると `"+"` のキーが空になるため、最後の `+` を除けてから分ける。
    let plus = false;
    if (spec.endsWith('+') && spec.length > 1 ? spec[spec.length - 2] === '+' : spec === '+') {
        plus = true;
        spec = spec.slice(0, -1);
    }
    const parts = spec.split('+');
    if (plus) parts.push('+');
    const base = parts.pop();
    const mods = parts.map((m) => m.toLowerCase());
    let bits = 0;
    if (mods.includes('alt')) bits |= 1;
    if (mods.includes('ctrl')) bits |= 2;
    if (mods.includes('meta') || mods.includes('cmd')) bits |= 4;
    if (mods.includes('shift')) bits |= 8;
    const key = NAMED[base] || base;
    const v = virtual(key);
    if (v.needsShift) bits |= 8;
    delete v.needsShift;
    return {
        key,
        modifiers: bits,
        text: key.length === 1 && (bits & ~8) < 2 ? key : undefined,
        ...v,
    };
}

/// キーの番号と物理的な位置（code）の表である。CDP は番号を省くと keyCode 0 を送る。
/// Monaco は番号でキーの割り当てを引くため、番号が無いと Ctrl+S などが通知なしに動作しない。
const VKEY = {
    Escape: 27, Enter: 13, Tab: 9, Backspace: 8, ' ': 32,
    ArrowLeft: 37, ArrowUp: 38, ArrowRight: 39, ArrowDown: 40,
    Home: 36, End: 35, PageUp: 33, PageDown: 34, Delete: 46, Insert: 45,
};
const CODE = {
    Escape: 'Escape', Enter: 'Enter', Tab: 'Tab', Backspace: 'Backspace', ' ': 'Space',
    ArrowLeft: 'ArrowLeft', ArrowUp: 'ArrowUp', ArrowRight: 'ArrowRight', ArrowDown: 'ArrowDown',
    Home: 'Home', End: 'End', PageUp: 'PageUp', PageDown: 'PageDown',
    Delete: 'Delete', Insert: 'Insert',
};

function virtual(key) {
    if (VKEY[key]) return { code: CODE[key], windowsVirtualKeyCode: VKEY[key] };
    if (/^F\d{1,2}$/.test(key)) {
        return { code: key, windowsVirtualKeyCode: 111 + Number(key.slice(1)) };
    }
    if (key.length === 1) {
        const up = key.toUpperCase();
        if (up >= 'A' && up <= 'Z') {
            return { code: `Key${up}`, windowsVirtualKeyCode: up.charCodeAt(0) };
        }
        if (up >= '0' && up <= '9') {
            return { code: `Digit${up}`, windowsVirtualKeyCode: up.charCodeAt(0) };
        }
    }
    // 記号の番号である。cian のハンドラは `e.key` を読むが、Monaco は番号を読むため、`]` や `,` を含む組み合わせの検査に要る。
    const PUNCT = {
        ';': ['Semicolon', 186], '=': ['Equal', 187], ',': ['Comma', 188],
        '-': ['Minus', 189], '.': ['Period', 190], '/': ['Slash', 191],
        '`': ['Backquote', 192], '[': ['BracketLeft', 219], '\\': ['Backslash', 220],
        ']': ['BracketRight', 221], "'": ['Quote', 222],
        // Shift と一緒に打つ記号である。番号が無いと、ページに空の `key` が届く。
        '+': ['Equal', 187, true], ':': ['Semicolon', 186, true], '?': ['Slash', 191, true],
        '<': ['Comma', 188, true], '>': ['Period', 190, true], '~': ['Backquote', 192, true],
        '_': ['Minus', 189, true], '"': ['Quote', 222, true], '|': ['Backslash', 220, true],
    };
    const p = PUNCT[key];
    // 3つ目の要素は、記号が Shift つきの文字であることを示す。修飾キーに Shift を入れないと、Chromium が `+` の代わりに `=` を届けるためである。
    if (p) return { code: p[0], windowsVirtualKeyCode: p[1], needsShift: !!p[2] };
    return {};
}

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

const argText = (a) => a.value ?? a.description ?? a.unserializableValue ?? JSON.stringify(a.preview ?? '');

/// 文字列を Shift_JIS のバイト列にする。Node は Shift_JIS に変換できず、試験のために iconv を足さないため、表を引いて変換する。
function sjis(text) {
    const out = [];
    for (const ch of text) {
        const code = ch.codePointAt(0);
        if (code < 0x80) { out.push(code); continue; }
        const found = SJIS_TABLE.get(ch);
        if (found === undefined) throw new Error(`no Shift_JIS byte pair for ${ch}`);
        out.push(found >> 8, found & 0xff);
    }
    return Buffer.from(out);
}

/// 2バイトの組をすべて復号させて、Shift_JIS の表を作る。エンジンと同じ復号器から作るため、表と読み返しの結果が食い違わない。
const SJIS_TABLE = (() => {
    const dec = new TextDecoder('shift_jis', { fatal: false });
    const map = new Map();
    for (let hi = 0x81; hi <= 0xef; hi++) {
        for (let lo = 0x40; lo <= 0xfc; lo++) {
            if (lo === 0x7f) continue;
            const ch = dec.decode(Buffer.from([hi, lo]));
            if (ch.length === 1 && ch !== '\uFFFD' && !map.has(ch)) map.set(ch, (hi << 8) | lo);
        }
    }
    return map;
})();

async function target() {
    // Electron がポートを開くまで少し待ち、ページの target が現れるのを待つ。
    for (let i = 0; i < 60; i++) {
        try {
            const res = await fetch(`http://127.0.0.1:${PORT}/json`);
            const page = (await res.json()).find((t) => t.type === 'page');
            if (page) return page.webSocketDebuggerUrl;
        } catch { /* not up yet */ }
        await sleep(250);
    }
    throw new Error('the window never appeared on the debugging port');
}

/// ウィンドウが自分の走行の作業用ディレクトリを表示するまで待ち、表示しない場合は報告する。
/// 別のウィンドウに接続すると、報告がすべて別のディレクトリの内容になるためである。
async function settle(cdp, sand) {
    for (let i = 0; i < 40; i++) {
        // renderer/core.js を評価する前は `state` が未定義で、読むと例外になる。例外は「まだ準備中」と扱い、走行を止めずに待ち続ける。
        let cwd = null;
        try {
            cwd = await cdp.read('state?.left?.cwd ?? null');
        } catch { /* the page is still loading */ }
        if (cwd && cwd.endsWith(path.join(path.basename(sand), 'from'))) return;
        await sleep(200);
    }
    throw new Error('the window never opened on this run\'s sandbox');
}

class Cdp {
    constructor(ws) { this.ws = ws; this.id = 0; this.waiting = new Map(); this.said = []; }

    static async open(url) {
        const ws = new WebSocket(url);
        await new Promise((ok, no) => { ws.onopen = ok; ws.onerror = no; });
        const cdp = new Cdp(ws);
        ws.onmessage = (e) => {
            const msg = JSON.parse(e.data);
            // ページが出す警告とエラーをすべて集める。stderr だけを見ると、Monaco の例外のような画面の中の失敗を取りこぼすためである。
            if (msg.method === 'Runtime.consoleAPICalled' && msg.params.type !== 'log') {
                cdp.said.push(`${msg.params.type}: ${msg.params.args.map(argText).join(' ')}`);
            }
            if (msg.method === 'Runtime.exceptionThrown') {
                cdp.said.push(`例外: ${msg.params.exceptionDetails.exception?.description
                    || msg.params.exceptionDetails.text}`);
            }
            if (msg.method === 'Log.entryAdded' && msg.params.entry.level === 'error') {
                // URL も一緒に出す。「failed to load resource」だけでは、どのファイルが読めなかったかが分からないためである。
                const e = msg.params.entry;
                cdp.said.push(`${e.source}: ${e.text}${e.url ? '  ← ' + e.url : ''}`);
            }
            const w = cdp.waiting.get(msg.id);
            if (!w) return;
            cdp.waiting.delete(msg.id);
            msg.error ? w.no(new Error(msg.error.message)) : w.ok(msg.result);
        };
        return cdp;
    }

    /// CDP の呼び出しに時間の上限を付け、超えたら例外を投げる。返事の無い呼び出しで走行全体が止まるためである。
    /// 例外を投げると、走行は失敗した段だけを記録して先へ進む。
    send(method, params = {}, ms = 30000) {
        const id = ++this.id;
        this.ws.send(JSON.stringify({ id, method, params }));
        return new Promise((ok, no) => {
            const bell = setTimeout(() => {
                this.waiting.delete(id);
                no(new Error(`${method} が ${ms}ms 返しません`));
            }, ms);
            this.waiting.set(id, {
                ok: (r) => { clearTimeout(bell); ok(r); },
                no: (e) => { clearTimeout(bell); no(e); },
            });
        });
    }

    async press(spec) {
        // `type:…` は入力欄に文字列を1字ずつ打つ。それ以外の段は1つのキーを押す。
        // `wait:1200` は指定したミリ秒だけ待つ。エディタは初回の読み込みに約1秒かかるためである。
        if (spec.startsWith('wait:')) {
            await sleep(Number(spec.slice(5)));
            return;
        }
        if (spec.startsWith('type:')) {
            for (const ch of spec.slice(5)) await this.press(ch);
            return;
        }
        // `raw:{"key":"(","code":"Key(","vk":40,"text":"("}` は、送るキーの値をそのまま指定する。
        // 録画ツールが `(` を番号 40（↓）で送る場合のように、他のツールが送る形を再現して確かめるために使う。
        if (spec.startsWith('raw:')) {
            const k = JSON.parse(spec.slice(4));
            for (const type of ['keyDown', 'keyUp']) {
                await this.send('Input.dispatchKeyEvent', {
                    type, key: k.key, code: k.code, modifiers: k.mods || 0,
                    windowsVirtualKeyCode: k.vk, nativeVirtualKeyCode: k.vk,
                    text: type === 'keyDown' ? k.text : undefined,
                });
            }
            await sleep(120);
            return;
        }
        // `jis:(` は、JIS キーボードが送る code で記号を打つ。`press` は US 配列の位置で打つため、`e.code` で判定するハンドラの違いが出ない。
        // JIS の表には、US と位置が違う記号だけを置く。
        if (spec.startsWith('jis:')) {
            const JIS = {
                '"': ['Digit2', 50], '&': ['Digit6', 54], "'": ['Digit7', 55],
                '(': ['Digit8', 56], ')': ['Digit9', 57], '=': ['Minus', 189],
                '~': ['Equal', 187], '|': ['IntlYen', 220], '`': ['BracketLeft', 219],
                '{': ['BracketRight', 221], '}': ['Backslash', 220], '+': ['Semicolon', 187],
                '*': ['Quote', 186], '_': ['IntlRo', 226],
            };
            for (const ch of spec.slice(4)) {
                const j = JIS[ch];
                if (!j) { await this.press(ch); continue; }
                for (const type of ['keyDown', 'keyUp']) {
                    await this.send('Input.dispatchKeyEvent', {
                        type, key: ch, code: j[0], windowsVirtualKeyCode: j[1],
                        nativeVirtualKeyCode: j[1], text: type === 'keyDown' ? ch : undefined,
                        modifiers: 8,
                    });
                }
                await sleep(120);
            }
            return;
        }
        const k = parseKey(spec);
        for (const type of ['keyDown', 'keyUp']) {
            await this.send('Input.dispatchKeyEvent', {
                type: type === 'keyDown' && k.text ? 'keyDown' : type,
                key: k.key,
                code: k.code,
                windowsVirtualKeyCode: k.windowsVirtualKeyCode,
                nativeVirtualKeyCode: k.windowsVirtualKeyCode,
                text: type === 'keyDown' ? k.text : undefined,
                modifiers: k.modifiers,
            });
        }
        await sleep(120);
    }

    async read(expr) {
        const r = await this.send('Runtime.evaluate', {
            expression: expr, returnByValue: true, awaitPromise: true,
        });
        if (r.exceptionDetails) {
            // `.text` だけでは「Uncaught」としか出ず、原因が分からないため、例外の中身を取り出して出す。
            const d = r.exceptionDetails;
            throw new Error(d.exception?.description || d.exception?.value || d.text);
        }
        return r.result.value;
    }
}

/// ウィンドウの状態（状態行と、開いているダイアログ）を読む式である。キーが動作したか、何も起きなかったかを見分けるために使う。
const LOOK = `({
    status: document.querySelector('#status')?.textContent?.trim() ?? '',
    sheet: document.querySelector('#find:not([hidden])') ? 'sheet' : null,
    // 確認のダイアログが最前面にあるかを見る。hidden が外れているだけでは、エディタの後ろに隠れていても「開いている」と読むためである。
    asking: (() => {
        const head = document.querySelector('#ask:not([hidden]) .head');
        if (!head) return null;
        const b = head.getBoundingClientRect();
        const at = document.elementFromPoint(b.left + b.width / 2, b.top + b.height / 2);
        return head.contains(at) || at === head ? head.textContent : '(裏に隠れている)';
    })(),
    rows: document.querySelectorAll('#find:not([hidden]) .hit').length,
    at: [...document.querySelectorAll('#find:not([hidden]) .hit')].findIndex((e) => e.classList.contains('on')),
    focused: document.activeElement?.dataset?.answer ?? null,
    frame: (() => {
        const v = document.querySelector('#view:not([hidden])');
        return v ? getComputedStyle(v).boxShadow.replace(/px/g, '') : null;
    })(),
    prompt: (() => {
        const i = document.querySelector('.vfoot input');
        if (!i) return null;
        const b = i.getBoundingClientRect();
        const f = document.querySelector('.vfoot').getBoundingClientRect();
        // LOOK はテンプレートリテラルのため、中ではバッククォートを使わず、文字列を + でつなぐ。
        return '左端から ' + Math.round(b.left - f.left) + 'px  幅 ' + Math.round(b.width) + 'px';
    })(),
    cursor: state?.[state.focus]?.cursor,
    cwd: state?.[state.focus]?.cwd,
    typed: document.querySelector('input:not([hidden])')?.value ?? null,
    shell: document.querySelector('#shell:not([hidden])')
        ? { about: document.getElementById('s-about').textContent,
            panes: [...document.querySelectorAll('#s-panes .sgrid')]
                .map((n) => n.style.left + '+' + n.style.width
                    + (n.classList.contains('on') ? '◀' : '')).join(' '),
            text: [...document.querySelectorAll('#s-panes .sgrid.on > div')]
                // LOOK の中では \\s と二重に書く必要がある。テンプレートリテラルの中の \s は s になるため、空白を [ ] で書く。
                .map((d) => d.textContent.replace(/[ ]+$/, ''))
                .filter(Boolean).slice(-3).join(' ⏎ ') }
        : null,
    report: document.querySelector('#report:not([hidden])')
        ? { name: document.getElementById('r-name').textContent,
            about: document.getElementById('r-about').textContent,
            rows: document.querySelectorAll('#report .hit').length,
            first: document.querySelector('#report .hit')?.textContent }
        : null,
    view: document.querySelector('#view:not([hidden])')
        ? { pic: document.querySelector('#v-pic:not([hidden]) img, #v-pic:not([hidden]) embed')
                ? document.querySelector('#v-pic img, #v-pic embed').src.slice(0, 24) + '…' : null,
            about: document.getElementById('v-about').textContent,
            foot: document.getElementById('v-foot').textContent,
            first: document.querySelector('.view-line')?.textContent,
            lines: document.querySelectorAll('.view-line').length }
        : null,
    // ビューアの状態（開いているか・開く途中か）を、DOM ではなく viewer の値で読む。「F3 で何も起きない」の原因を2つに分けるためである。
    // LOOK はテンプレートリテラルのため、中でバッククォートを使わない。
    vstate: (() => { try { return (viewer.on ? 'on' : 'off') + (viewer.opening ? '+opening' : ''); } catch { return null; } })(),
    marks: state?.[state.focus]?.entries?.filter((x) => x.marked).map((x) => x.name) ?? [],
    scroll: document.querySelector('#find:not([hidden]) .hits')?.scrollTop ?? 0,
    focus: state?.focus,
    left: state?.left ? state.left.entries.length : null,
    marked: state?.[state.focus]?.marked,
})`;

// 画面のソース（index.html が読み込む renderer.js と renderer/*.js）を、読み込みの順につなげて返す。
function screenSource() {
    const html = fs.readFileSync(path.join(__dirname, 'index.html'), 'utf8');
    return [...html.matchAll(/<script src="([^"]+\.js)"><\/script>/g)]
        .map((m) => fs.readFileSync(path.join(__dirname, m[1]), 'utf8')).join('\n');
}

// 画面で `sel` に当たる最初の要素の真ん中の座標を返す。当たる要素が無い場合は null を返す。
async function centreOf(cdp, sel) {
    return cdp.read(`(() => {
        const n = document.querySelector(${JSON.stringify(sel)});
        if (!n) return null;
        const b = n.getBoundingClientRect();
        return { x: Math.round(b.left + b.width / 2), y: Math.round(b.top + b.height / 2) };
    })()`);
}

// 作業用ディレクトリを作り、一周で開くファイル（Shift_JIS・Markdown・差分の組・画像）を置く。作業用ディレクトリのパスを返す。
function makeSandbox() {
    // 走行ごとに作業用ディレクトリを作る。一巡はコピー・移動・削除のキーを押し、ホームで動かすとホームのファイルを変える。
    const sand = fs.mkdtempSync(path.join(os.tmpdir(), 'cian-drive-'));
    // `from` にはファイルだけを置き、`Space` が常にファイルをマークするようにする。フォルダをマークすると貼り付けが断られ、何も起きなかったように見えるためである。
    fs.mkdirSync(path.join(sand, 'from'));
    fs.mkdirSync(path.join(sand, 'to'));
    // mermaid のプレビューで開く図のファイルを作る。
    fs.writeFileSync(path.join(sand, 'from', 'zu.md'),
        '# 図\n\n```mermaid\ngraph LR\n  A[開始] --> B{判定}\n  B -->|yes| C[実行]\n  B -->|no| D[終了]\n```\n\nおわり\n');
    // Brackets, for `%`.
    fs.writeFileSync(path.join(sand, 'from', 'k.rs'),
        'fn main() {\n    let x = (1 + 2);\n    println!("hi");\n}\n');
    // 16進エディタで開くバイナリのファイルを作る。
    fs.writeFileSync(path.join(sand, 'from', 'z.bin'), Buffer.from('HELLO WORLD\u0000\u0001', 'latin1'));
    // 大きな疎ファイルは、`CIAN_DRIVE_BIG=2048`（MB）を指定した場合だけ作る。進捗バーの画像を撮るためのファイルである。
    // 一巡やコマンドの全件検査がチェックサムや容量の計算に何十秒も使わないよう、既定では作らない。
    if (process.env.CIAN_DRIVE_BIG) {
        const fd = fs.openSync(path.join(sand, 'from', 'big.bin'), 'w');
        fs.ftruncateSync(fd, (Number(process.env.CIAN_DRIVE_BIG) || 0) * 1024 * 1024);
        fs.closeSync(fd);
    }
    // 差分送り（F7）で比べる2つのファイルを作り、離れた場所に3か所だけ違いを置く。
    // 全体が違うと差分が1つにまとまり、「次へ」が動いたかを見分けられないためである。
    {
        const base = Array.from({ length: 12 }, (_, i) => `line ${i + 1}`);
        fs.writeFileSync(path.join(sand, 'from', 'd1.txt'), `${base.join('\n')}\n`);
        const other = [...base];
        other[1] = 'line 2 CHANGED';
        other[5] = 'line 6 CHANGED';
        other[9] = 'line 10 CHANGED';
        // `to/` 側の名前は `d2.txt` にする。一巡の前半が `from/` を `to/` へコピーするため、同じ名前では上書きされて同一になる。
        fs.writeFileSync(path.join(sand, 'to', 'd2.txt'), `${other.join('\n')}\n`);
    }
    // F3 でウィンドウ版が描く画像のファイルを作る。
    fs.writeFileSync(path.join(sand, 'from', 'p.png'), Buffer.from(
        'iVBORw0KGgoAAAANSUhEUgAAAAgAAAAICAYAAADED76LAAAAHElEQVQoz2NgGAWjYBSMglEwCkbB'
        + 'KBgFo2AUjAIAB9wAAeEjBaEAAAAASUVORK5CYII=', 'base64'));
    for (const name of ['あ.txt', 'b.md', 'c.rs']) {
        // G と gg で移動できる長さのファイルを作り、1つは Shift_JIS にする。ビューアは Shift_JIS のログを正しく読む必要があるためである。
        // Markdown のファイルには見出しを入れ、`:outline` に読ませる。
        const body = name === 'b.md'
            ? ['# 見出し一', '本文', '## 小見出し A', '本文', '## 小見出し B', '本文',
               '# 見出し二', ...Array.from({ length: 33 }, (_, i) => `${i + 1} 行目`)].join('\n')
            : Array.from({ length: 40 }, (_, i) => `${i + 1} 行目 ${name} テスト`).join('\n');
        if (name === 'あ.txt') {
            fs.writeFileSync(path.join(sand, 'from', name), sjis(body + '\n'));
        } else {
            fs.writeFileSync(path.join(sand, 'from', name), body + '\n');
        }
    }

    return sand;
}

// `--values` は、設定の欄に Lua で壊れやすい値を入れて保存し、読み直して同じかを確かめる。
// 中身が変わる壊れ方は、キーを押す全件検査（`--commands`）では見つからないためである。
const NASTY = [
    ['引用符', 'a"b'],
    ['バックスラッシュ', 'C:\\Users\\you\\x'],
    ['両方', 'a"\\b'],
    ['Lua のコメント', 'echo -- not a comment'],
    ['閉じ括弧', 'echo } , {'],
    ['長い文字列', 'echo [[x]]'],
    ['複数行', 'cd /var/log\ntail -f messages'],
    // 前後の空白は試さない。`to_lua` が trim して `x` にするのは正しい動作で、試すと毎回 ✗ が並ぶためである。
    // ['前後の空白', '  x  '],
    ['日本語と絵文字', '日本語 🙂 と混ぜる'],
    ['とても長い', 'x'.repeat(400)],
    ['タブ', 'a\tb'],
];

// `--commands` は、辞書にあるコマンドを1つずつすべて打ち、`例外 0 件` だけを確かめる。端末版の `scripts/sweep.py` に当たる検査である。
// 動作の良し悪しは端末版の全件検査と `parity.py` が見る。2つのツールで同じことを見ると、片方を直したときに他方が報告しなくなるためである。
const commandRound = () => {
    const src = screenSource();
    const names = new Set();
    for (const m of src.matchAll(/\{\s*name:\s*'([^']+)'([\s\S]*?)\},?\n/g)) {
        names.add(m[1]);
        const al = /alias:\s*\[([^\]]*)\]/.exec(m[2]);
        if (al) for (const a of al[1].matchAll(/'([^']+)'/g)) names.add(a[1]);
    }
    // drive.js では確かめられないコマンドである。危険だからではなく、別のツールで確かめるために外す。
    const skip = new Set([
        'q', 'quit',                                  // ウィンドウを閉じる
        'vi', 'vim', 'nvim', 'e', 'edit',             // 外部エディタ
        'office', 'officelink',                       // OS の関連付け
        'finder', 'revealos', 'showinfinder',         // Finder が開く
        'ssh', 'sftp', 'remote',                      // 相手が要る
    ]);
    const out = [];
    for (const name of [...names].sort()) {
        if (skip.has(name)) continue;
        // 下書き（:new）は、未保存の字を守るため Esc を3回押して閉じる。ほかのコマンドは2回で閉じる。
        const closes = name === 'new' || name === 'scratch' ? 3 : 2;
        out.push([':', ''], [`type:${name}`, ''], ['Enter', `:${name}`], ['wait:350', ''],
                 ...Array.from({ length: closes }, () => ['Escape', '']));
    }
    return out;
};
/// 設定画面の欄に壊れやすい値を1つずつ入れ、保存し、読み直して比べる。
/// 保存が断られた場合も1件と数える。書ける値を断っている場合は誤りのためである。
const valueRound = () => {
    const out = [[':', ''], ['type:settings', ''], ['Enter', ''], ['wait:1200', '']];
    for (const [name, value] of NASTY) {
        const v = JSON.stringify(value);
        out.push(['read:' + `(async () => {
            const one = ${v};
            const r = [];
            // ① スニペットのコマンド（複数行が入る欄）
            if (!settings.snips.snips.some(s => s.name === '検')) {
                settings.newSnips = [{ name: '検', cmd: one, enter: true, confirm: false }];
                settings.touchedSnips.set('__new0', { name: '検', cmd: one, enter: true, confirm: false });
            } else {
                settings.touchedSnips.set('検', { name: '検', cmd: one, enter: true, confirm: false });
            }
            // ② SSH のメモ
            if (!settings.ssh.hosts.some(h => h.name === '検')) {
                settings.newHosts = [{ name: '検', host: '10.0.0.1', port: '', notes: one, users: '' }];
                settings.touchedHosts.set('__new0', { name: '検', host: '10.0.0.1', port: '', notes: one, users: '' });
            } else {
                settings.touchedHosts.set('検', { name: '検', host: '10.0.0.1', port: '', notes: one, users: '' });
            }
            // ③ ふつうの設定（文字列の欄）
            settings.touched.set('editor', one);
            // ④ AI のエンドポイント
            settings.touchedAi.set('endpoint', one);
            let refused = '';
            try { await saveSettings(); } catch (e) { refused = String(e); }
            if (status.bad) { refused = status.msg; }
            await new Promise(r2 => setTimeout(r2, 400));
            await openSettings();
            const snip = (settings.snips.snips.find(s => s.name === '検') || {}).cmd;
            const host = (settings.ssh.hosts.find(h => h.name === '検') || {}).notes;
            const opt = settings.fields.find(f => f.name === 'editor').written;
            const ai = settings.ai.endpoint;
            // 逃がした字を、正規表現を使わず1字ずつ戻す。正規表現はエスケープを間違えやすく、検査自身が失敗するためである。
            const un = (s) => {
                if (s == null) { return null; }
                let v = String(s);
                if (v.startsWith('"') && v.endsWith('"')) { v = v.slice(1, -1); }
                let o = '';
                for (let i = 0; i < v.length; i += 1) {
                    if (v[i] !== String.fromCharCode(92)) { o += v[i]; continue; }
                    i += 1;
                    const c = v[i];
                    o += c === 'n' ? String.fromCharCode(10)
                        : c === 't' ? String.fromCharCode(9)
                        : c === 'r' ? String.fromCharCode(13) : c;
                }
                return o;
            };
            // エンジンが返す値は2つの形がある。スニペットと SSH は解いた値、設定の欄と AI は書いてある字面（引用符つき）である。
            // 同じ扱いにすると、解いた値をもう一度解き、Windows のパスから区切りが消えたように見えるためである。
            const plain = (got) => got == null ? null : String(got);
            const cmp = (label, got, raw) => {
                const v = raw ? un(got) : plain(got);
                if (v !== one) { r.push(label + '=' + JSON.stringify(v)); }
            };
            cmp('スニペット', snip, false);
            cmp('SSH のメモ', host, false);
            cmp('設定の欄', opt, true);
            cmp('AI の欄', ai, true);
            if (refused) r.push('断られた: ' + refused.slice(0, 70));
            return ${JSON.stringify(name)} + ': ' + (r.length ? '✗ ' + r.join(' / ') : 'ok');
        })()`, '']);
    }
    return out;
};

// `--ai` は AI のコマンド生成を、mock の設定（`auth_mode = "mock"`）で答えが返るまで通す。
// 実行は `CIAN_CONFIG_DIR=<mock の設定> node gui/drive.js --ai` である。
const aiRound = () => [
    ['J', 'シェルへ'], ['wait:1200', ''],
    ['read:(()=>{const r=aiRows().find((x)=>x.value===":aicmd");if(!r)return "行が無い";r.run();return "ダイアログ="+(!el.ask.hidden)})()', 'やりたいことを訊くダイアログ'],
    ['want:!el.ask.hidden', 'ダイアログが開いている'],
    ['type:ファイルの一覧を出す', ''], ['Enter', '問い合わせる'], ['wait:5000', ''],
    ['want:!!document.querySelector("#confirm:not([hidden]), #ask:not([hidden])")', '確認のパネルが出る'],
    ['want:/[Mm]ock/.test(document.body.textContent)', 'mock の答えがパネルに表示されている'],
    ['Enter', 'プロンプトに置く'], ['wait:2500', ''],
    ['want:/実行はしていません|nothing has run/.test(document.querySelector("#status").textContent)', '置くだけで実行しないと言う'],
    ['want:/[Mm]ock/.test((document.querySelector("#s-panes .sgrid.on")||document.querySelector("#s-panes .sgrid")).textContent)', '答えがシェルのプロンプトに載った'],
];

// `--ai-real` は本物のモデルに問い合わせる。設定は `~/.cache/cian-cli` か `~/.cache/cian-ollama` を渡す。
// 答えが説明の echo でないことを確かめるため、mock の設定で回すと失敗する（変異テストになる）。
const prompt = () => '(document.querySelector("#s-panes .sgrid.on")'
    + ' || document.querySelector("#s-panes .sgrid")).textContent';
const aiRealRound = () => [
    ['J', 'シェルへ'], ['wait:1200', ''],
    ['read:(()=>{const r=aiRows().find((x)=>x.value===":aicmd");if(!r)return "行が無い";r.run();return "ダイアログ="+(!el.ask.hidden)})()', 'やりたいことを訊くダイアログ'],
    ['want:!el.ask.hidden', 'ダイアログが開いている'],
    ['type:ファイルの一覧を出す', ''], ['Enter', '問い合わせる'], ['wait:90000', ''],
    ['want:!!document.querySelector("#confirm:not([hidden]), #ask:not([hidden])")', '確認のパネルが出る'],
    ['read:(()=>{const c=document.querySelector("#confirm:not([hidden]), #ask:not([hidden])");return "パネルの文字: "+(c?c.textContent.trim().slice(0,160):"無い")})()', ''],
    ['Enter', 'プロンプトに置く'], ['wait:2500', ''],
    ['want:/実行はしていません|nothing has run/.test(document.querySelector("#status").textContent)', '置くだけで実行しないと言う'],
    [`read:'プロンプトの字: ' + ${prompt()}.trim().slice(-140)`, ''],
    [`want:(()=>{const t=${prompt()};return /[A-Za-z]/.test(t) && !/mock/i.test(t) && !t.includes('ファイルの一覧を出す')})()`, '本物の答えが載っている（echo ではない）'],
];

// `--hash` は、チェックサムが `hash` の通知で届き、パネルに本物の桁が表示されるまでを確かめる。
// エンジンは大きなファイルの計算を裏で行う。通知のハンドラが無いと、パネルが空のまま開く。
const sheet = () => '(report.rows[0] || {})';
const hashRound = () => [
    // カーソルが `z.bin` に乗ったことを確かめてから、チェックサムを頼む。乗っていないと、別のファイルを測って通るためである。
    [`read:(()=>{const p=state[state.focus];const i=p.entries.findIndex((e)=>e.name==="z.bin");`
        + `if(i<0)return "z.bin が一覧にありません";jumpTo(i);`
        + `return "カーソル="+p.entries[p.cursor].name;})()`, 'カーソルを実ファイルへ'],
    [`want:(state[state.focus].entries[state[state.focus].cursor] || {}).name === 'z.bin'`,
        'カーソルは測るつもりのファイルにいる'],
    ['read:(()=>{cmdHash("");return "頼みました";})()', ':hash'],
    ['wait:4000', ''],
    ['top:#report', '結果のパネルがいちばん上に見えている'],
    [`read:'先頭の行: ' + JSON.stringify(${sheet()})`, ''],
    [`want:${sheet()}.label === 'z.bin'`, '測ったのは、カーソルが指していたもの'],
    [`want:/^[0-9a-f]{64}$/.test(String(${sheet()}.sub || ''))`,
        '本物の sha256 が載っている（裏の仕事から返っている）'],
    ['want:/チェックサム 1 件|1 checksums/.test(document.querySelector("#status").textContent)',
        '「計算中」のままにならない'],
    ['Esc', '閉じる'],
];


// 既定の一周のうち、並べ替え・トグル・メニュー・サーバのペインの枠を確かめる手の並びを返す。
function roundMenusAndToggles(sand) {
    return [
        [',', 'ソート'], [',', 'ソートもう一度'],
        // トグルの1行目は、両前端とも「隠しファイル」である（端末版の `toggle_rows` の順）。
        ['T', 'トグルを開く'], ['Enter', '隠しファイルを切り替える'], ['Esc', '閉じる'],
        // マウスを8番目の行に止めてからメニューを開き直し、カーソルが1番目にあることを確かめる。
        // 開いた瞬間に `mouseenter` がカーソルを動かすと、Enter が別の行を切り替える（renderer/menus.js の `openMenu`）。
        ['T', ''], ['wait:300', ''], ['hover:#find-hits > :nth-child(8)', 'マウスを8番目の行へ'],
        ['Esc', ''], ['wait:300', ''], ['T', 'マウスの下で開き直す'], ['wait:300', ''],
        ['want:menu.at === 0', '開いたときのカーソルはマウスの下ではなく1番目'],
        ['Esc', ''], ['wait:300', ''],
        // 配色を暗くしたら、ウィンドウの枠も暗くなることを確かめる。タイトルバーは OS が描き、CSS では変えられないためである。
        ['read:\'frame の口: \' + (window.cian && typeof window.cian.frame === \'function\')', ''],
        // init.lua の値が画面に届いているかを、毎回1つ読み返す。「設定を直したのに適用されない」が最も多いバグのためである。
        ['read:\'init.lua の notify_min_secs: \' + (notifyAfterMs / 1000)', ''],
        ['read:(()=>{setLook(1, false);return \'陰翳に\';})()', ''], ['wait:500', ''],
        ['read:\'陰翳の ground=\' + getComputedStyle(document.documentElement).getPropertyValue(\'--bg\').trim()', ''],
        ['read:(async()=>\'OS に伝えた: \' + await tellFrame())()', ''],
        ['read:(()=>{setPalette(\'dracula\', false);return \'dracula に\';})()', ''], ['wait:500', ''],
        ['read:\'dracula の ground=\' + getComputedStyle(document.documentElement).getPropertyValue(\'--bg\').trim()', ''],
        ['read:(()=>{setLook(0, false);return \'白磁に戻す\';})()', ''], ['wait:400', ''],
        ['read:\'戻した ground=\' + getComputedStyle(document.documentElement).getPropertyValue(\'--bg\').trim()', ''],
        ['read:(async()=>\'OS に伝えた: \' + await tellFrame())()', ''],
        // IME が文字を保持していても、移動のキーが動作することを確かめる。ウィンドウ版は物理キーを読み、IME を切り替えない。
        ['ime:j', 'IME 中でも下へ'], ['ime:k', 'IME 中でも上へ'],
        // 一覧のキー表を見る。行が読めているかは絵でしか分からない。
        // インデントが崩れているのを一度そのまま出している（`?` の表）。
        ['?', 'ヘルプを開く'], ['wait:500', ''], ['shot:help-list@#find', '一覧のキー表'],
        ['Esc', '閉じる'],

        // サーバーを表示しているペインの枠は、フォーカスがあってもカーマインで描くことを確かめる。端末版と同じ描き方である。
        ['read:(()=>{document.querySelector(".pane.active").classList.add("remote");return "remote を付けた"})()', ''],
        ['want:getComputedStyle(document.querySelector(".pane.active"),"::after").borderTopColor.replace(/\\s/g,"") === getComputedStyle(document.documentElement).getPropertyValue("--m-remote").replace(/\\s/g,"")', 'サーバの枠はカーマイン'],
        ['read:(()=>{document.querySelector(".pane.active").classList.remove("remote");return "戻した"})()', ''],
        // フォーカスの枠の内側に描く outline が、フォーカスの枠（3px）と重ならないことを、`outline-offset` を測って確かめる。
        // リモートの枠はフォーカスに関わらず 3px で、アクティブはフォーカスの枠、非アクティブは内側の線で描く。
        ['want:(()=>{const band=(n)=>{n.classList.add("remote");const cs=getComputedStyle(n),af=getComputedStyle(n,"::after");const o=cs.outlineStyle==="none"?0:parseFloat(cs.outlineWidth)||0;const f=parseFloat(af.borderTopWidth)||0;n.classList.remove("remote");return Math.max(o,f);};return band(document.querySelector(".pane.active"))===3&&band(document.querySelector(".pane:not(.active)"))===3;})()', 'サーバの枠は焦点にかかわらず 3px'],
        ['want:["remote","dropping"].every((c)=>{const p=document.querySelector(".pane.active");p.classList.add(c);const cs=getComputedStyle(p),af=getComputedStyle(p,"::after");const off=Math.abs(parseFloat(cs.outlineOffset)||0),w=parseFloat(af.borderTopWidth)||0;const ok=cs.outlineStyle==="none"||off>=w;p.classList.remove(c);return ok;})', '内側の outline が焦点枠を避けている'],
        // サーバーを表示しているペインの上部が、`pane.cwd` ではなくサーバーのパスを表示することを確かめる。
        // 壊して確かめるには、renderer/core.js の `where` を `pane.cwd` に戻す。
        ['want:(()=>{const p=state[state.focus];const keep=[p.remote,p.remote_path];p.remote="tak@sakura";p.remote_path="/var/opt/todoke";draw(state.focus);const t=document.querySelector(".pane.active .crumb .path").textContent;p.remote=keep[0];p.remote_path=keep[1];draw(state.focus);return t.includes("tak@sakura:/var/opt/todoke")&&!t.includes(p.cwd);})()', 'サーバのペインの上部はサーバのパス'],

        // 右クリック ▸ AI の「説明からコマンド生成」が入力ダイアログを開くことを確かめ、本物の Esc で閉じる。
        // 壊して確かめるには、renderer/menus.js の該当行を `run: () => cmdAiCmd('')` に戻す。
        ['want:(()=>{const keep=[term.on,term.focused];term.on=true;term.focused=true;const r=aiRows().find((x)=>x.value===":aicmd");term.on=keep[0];term.focused=keep[1];if(!r)return "その行が無い";r.run();const head=el.ask.querySelector(".head").textContent;return !el.ask.hidden&&head.length>0&&!head.includes(":aicmd")})()', 'AI のコマンド生成は、やりたいことを訊く'],
        ['Esc', '訊くウィンドウを閉じる'],
    ];
}

// 既定の一周のうち、シェルの状態・キーの無いパネル・シェルから拾った行・AI の会話パネルを確かめる手の並びを返す。
function roundShellAndPanels(sand) {
    return [

        // シェルの状態（記録中・シンクロ）は自分の border で描き、フォーカスの枠と重ならない。border の太さが 0 でないことを確かめる。
        ['want:(()=>{el.shell.classList.add("logging");const w=parseFloat(getComputedStyle(el.shell).borderTopWidth)||0;el.shell.classList.remove("logging");return w>0;})()', '記録中の上辺が焦点枠の外にある'],

        // キーの無いパネル（一覧とシェル）が、同じ `--off-tone` の値で薄くなることを数で確かめる。
        // 計算後の opacity は打鍵では変わらず、目で見た判断は誤りやすいためである。
        ['want:(()=>{const t=getComputedStyle(document.documentElement).getPropertyValue("--off-tone").trim();const off=parseFloat(t);return off>0 && off<0.7;})()', '退いたパネルの濃さが1か所で決まっている'],
        ['want:(()=>{const off=parseFloat(getComputedStyle(document.documentElement).getPropertyValue("--off-tone"));const rows=(p)=>parseFloat(getComputedStyle(p.querySelector(".rows")).opacity);return rows(document.querySelector(".pane:not(.active)"))===off && rows(document.querySelector(".pane.active"))===1;})()', '非アクティブの一覧だけが退く'],
        // シェルは、開いていてキーが無い状態（起動直後）で測る。
        ['want:(()=>{const off=parseFloat(getComputedStyle(document.documentElement).getPropertyValue("--off-tone"));return !el.shell.classList.contains("on") && parseFloat(getComputedStyle(document.getElementById("s-panes")).opacity)===off;})()', 'キーの無いシェルも同じだけ退く'],
        // カーソル追従の表示パネルは、キーが無くても薄くしないことを確かめる。表示のためのパネルを薄くすると読めなくなるためである。
        ['want:(()=>{const v=document.getElementById("s-preview");const was=v.hidden;v.hidden=false;const o=parseFloat(getComputedStyle(v).opacity);v.hidden=was;return o===1;})()', '追従表示は退かない'],
        ['Shift+J', 'シェルへ'], ['wait:700', ''],
        ['want:parseFloat(getComputedStyle(document.getElementById("s-panes")).opacity) === 1', 'キーが来たシェルは元の大きさに戻る'],
        // 元の大きさに戻るのは、キーのあるパネルだけであることを確かめる。`.active` は2つの一覧のどちらかを示すだけである。
        ['want:(()=>{const off=parseFloat(getComputedStyle(document.documentElement).getPropertyValue("--off-tone"));return [el.left,el.right].every((p)=>parseFloat(getComputedStyle(p.querySelector(".rows")).opacity)===off);})()', 'シェルにキーがあるときは一覧が両方とも退く'],

        // シェルからコピーした 600 字の1行が、画面の桁で改行されずに1行で戻ることを、連なりの長さで確かめる。
        // 字数の合計は分割されても合うため、合計では誤りを検知できない。
        ['type:python3 -c "print(\'A\'*600)"', '長い1行を出す'], ['Enter', ''], ['wait:2500', ''],
        ['read:(async()=>{const g=document.querySelector("#s-panes .sgrid.on")||document.querySelector("#s-panes .sgrid");const sel=window.getSelection();const r=document.createRange();r.selectNodeContents(g);sel.removeAllRanges();sel.addRange(r);shellCopy();await new Promise(x=>setTimeout(x,400));window.__COPIED=await navigator.clipboard.readText();sel.removeAllRanges();return "拾った "+window.__COPIED.length+" 字";})()', ''],
        ['want:Math.max(...(window.__COPIED.match(/A+/g)||[0]).map((s)=>s.length)) === 600', '折り返した1行が1つながりで戻る'],
        ['want:window.__COPIED.split(String.fromCharCode(10)).every((l)=>{const c=l.charCodeAt(l.length-1);return c!==32&&c!==9;})', '行末の空白が付いてこない'],
        ['Esc', 'ファイルへ戻る'], ['wait:500', ''],

        // AI の会話パネルが、AI を設定していなくても開き、最前面にあることを `elementFromPoint` で確かめる。
        // `report.on` だけを見ると、エディタの裏に開いた場合も開いたと読むためである。
        [':', 'コマンド'], ['type:ai', ''], ['Enter', '会話を開く'], ['wait:500', ''],
        ['read:\'会話のパネル: \' + chat.on + \' / 見えている: \' + !document.getElementById(\'chat\').hidden', ''],
        ['top:#chat', '一番手前にあるか'],
        ['shot:ai-chat@#chat', 'AI の会話パネル'],
        ['Escape', '閉じる'], ['wait:300', ''],
        ['read:\'閉じたら一覧に戻る: \' + (!chat.on && (state.left.entries||[]).length > 0)', ''],
    ];
}

// 既定の一周のうち、コピーの後の一覧とパネルを確かめる手の並びを返す。
function roundAfterCopy(sand) {
    return [

        ['Space', 'マーク'], ['V', '反転'], ['Ctrl+a', '全マーク'],
        ['Tab', 'ペイン切替'], ['Ctrl+l', '右へ'], ['Ctrl+h', '左へ'],
        ['F5', '読み直し'], ['p', 'パスをコピー'],
        ['o', 'ペインを揃える'],
        ['Space', 'ひとつ持つ'], ['Ctrl+c', 'クリップボードへ'],
        ['Tab', '反対ペインへ'],
        ['z', 'パスで移動'], ['wait:600', ''], [`type:${sand}/to`, ''], ['Enter', 'to へ'],
        ['Ctrl+v', '貼り付け'],
        // 左へ戻り、`c.rs` に名前で移ってから、Enter を挟まずに F3 を押す。カーソルの位置が `ask()` でエンジンに届くかを確かめるためである。
        ['Tab', '左へ'],
        // マークを外してから F3 を押す。F3 はマーク中ならマークしたファイルをすべて開き、カーソルと違うものが開いたように見えるためである。
        ['read:(async()=>{const p=await ask(\'unmarkall\',{pane:state.focus});if(p){state[state.focus]=p;draw(state.focus);}return \'マークを外した\';})()', ''],
        ['read:\'マーク: \' + (state[state.focus].marked||0)', ''],
        ['land:d1.txt', 'd1.txt の行へ'],
        ['F3', 'Enter を挟まず開く'], ['wait:2500', ''],
        ['read:\'F3: on=\' + viewer.on + \' name=\' + (viewer.name||\'?\')', ''],
        ['Esc', ''], ['Esc', ''], ['Esc', ''], ['wait:600', ''],
        // ファイルは `Enter` だけで開く。ビューアの中の F3 は1回で閉じるためで、ペインから F3 で開く経路は `land:d1.txt` の段が確かめる。
        ['land:c.rs', 'c.rs の行へ'], ['Enter', 'ファイルを読む'], ['wait:3000', ''],
        ['top:#view', 'エディタが最前面'],
        // `?` のキー一覧が、エディタの上に表示されることを確かめる。
        ['?', 'キー一覧'], ['wait:600', ''], ['top:#report', '一覧が最前面'],
        ['shot:help-editor@#report', 'エディタのキー表'],
        ['Esc', 'ファイルへ戻る'], ['wait:400', ''],
        // 両前端とも vim 流が既定のため、挿入モードに入ってから打つ。ノーマルモードで打つと、ファイルを変えずに保存を確かめることになる。
        ['i', '挿入モードへ'], ['type:XX', '打つ'], ['Esc', 'ノーマルへ'],
        ['Mod+s', '保存'], ['wait:900', ''],
        ['Esc', ''], ['Esc', ''], ['Esc', '3回で閉じる'],
    ];
}

// 既定の一周のうち、嵌まったパネルを確かめる手の並びを返す。
function roundDockedPanels(sand) {
    return [

        // エディタを開いた場所のパネルに収め、キーが一覧とエディタを行き来することを確かめる（端末版の `viewer_dock`）。
        // 表示モードは保存せずに二画面にし、左から開く。前の設定が残ると結果が変わるためである。
        ['read:(() => { setView("classic", false); focusPane("left"); return "二画面・左から開く"; })()', ''],
        ['land:c.rs', 'c.rs の行へ'], ['Enter', '読む'], ['wait:3000', ''],
        ['want:el.view.parentElement.id === "panes"', 'ペインの中に嵌まっている'],
        ['want:el.work.dataset.dock === "left"', '開いたペインに嵌まる'],
        ['want:Math.round(el.view.getBoundingClientRect().left) === Math.round(el.panes.getBoundingClientRect().left)', '嵌まったのは左'],
        ['want:el.right.getBoundingClientRect().left > el.view.getBoundingClientRect().left', '一覧は右に残る'],
        ['want:getComputedStyle(el.shell).display !== "none"', 'シェルも残る'],
        ['top:#view', 'パネルが最前面'],
        ['want:viewerHasKeys() === true', 'キーはパネルにある'],
        ['F12', 'ウィンドウいっぱいに'], ['wait:700', ''],
        ['want:getComputedStyle(el.right).display === "none"', '広げたら一覧は引っ込む'],
        ['want:getComputedStyle(el.shell).display === "none"', 'シェルも引っ込む'],
        ['want:el.view.getBoundingClientRect().width > el.panes.getBoundingClientRect().width - 8', 'パネルが埋める'],
        ['F12', '戻す'], ['wait:700', ''],
        ['want:getComputedStyle(el.shell).display !== "none"', '3つのパネルに戻る'],
        ['Shift+l', '右の一覧へ'], ['wait:500', ''],
        ['want:state.focus === "right" && viewerHasKeys() === false', 'キーは一覧のもの'],
        ['want:!el.view.contains(document.activeElement)', 'エディタは焦点を手放す'],
        ['want:getComputedStyle(el.view).display !== "none"', 'パネルは出たまま'],
        // 右の一覧で、次の行の名前は決めず、一覧が動いたかだけを見る。並びは周回の前半で変わるためである。
        ['land:b.md', '右の一覧で b.md へ'], ['j', '一覧を下へ'],
        ['want:state.right.entries[state.right.cursor].name !== "b.md"', '一覧の j は一覧を動かす'],
        ['Tab', 'パネルへ渡る'], ['wait:500', ''],
        ['want:state.focus === "left" && viewerHasKeys() === true', 'キーはパネルへ'],
        ['want:el.view.contains(document.activeElement)', 'エディタが焦点を取り戻す'],
        ['Shift+j', 'シェルへ'], ['wait:700', ''],
        ['want:term.focused === true && viewerHasKeys() === false', 'シェルへ渡る'],
        ['Esc', 'ファイルへ'], ['wait:500', ''],
        // 挿入の途中でマウスで一覧へ移り、一覧で押した `j` がエディタに入らないことを確かめる。
        // 挿入に入った直後は Monaco が入力欄を持つまで待ってから打つ。待たないと字が入らない場合がある。
        ['i', '挿入へ'], ['wait:400', ''], ['type:AA', '打つ'], ['wait:300', ''],
        ['click:[data-pane="right"] .rows .row', '一覧をクリック'], ['wait:500', ''],
        ['want:state.focus === "right" && viewerHasKeys() === false', 'クリックでキーが移る'],
        ['type:;;', '一覧で打つ'], ['wait:400', ''],
        ['want:viewer.ed.getValue().indexOf(";;") === -1', '一覧で打った字は本文に入らない'],
        ['click:#view .view-line', 'パネルをクリック'], ['wait:500', ''],
        ['want:state.focus === "left" && viewerHasKeys() === true', 'クリックでキーが戻る'],
        ['Esc', 'ノーマルへ'], ['u', '打った分を取り消す'], ['wait:500', ''],
        ['want:viewer.ed.getValue().indexOf("AA") === -1', '打った分は残さない'],
        ['Esc', ''], ['Esc', ''], ['Esc', '3回で閉じる'], ['wait:800', ''],
        ['want:el.view.parentElement.id !== "panes"', '閉じたら元の場所へ戻る'],
        ['want:getComputedStyle(el.left).display !== "none" && getComputedStyle(el.right).display !== "none"', '両方の一覧が戻る'],
    ];
}

// 既定の一周のうち、移動・マーク・見た目・検索のキーを確かめる手の並びを返す。
function roundKeysMoveAndFind(sand) {
    return [

        // 以降の段は、押したことの無いキーを押す一周である（keycover.py の対象）。壊すキーは押さない。
        // `Ctrl+Enter` はファイルの上では外部アプリを起動するため、ディレクトリの上でだけ押す。

        // 移動
        ['Shift+D', '10行下'], ['Shift+U', '10行上'],
        ['PgDn', '1ページ下'], ['PgUp', '1ページ上'], ['Shift+PgUp', 'シェルの巻き戻し'],
        ['y', 'やり直し（別名）'], ['wait:400', ''],
        ['Shift+S', 'SSH ピッカー'], ['wait:900', ''], ['Esc', ''], ['wait:400', ''],
        ['Ctrl+n', '次の行'], ['Ctrl+p', '前の行'],
        // 前半が開いたままのパネルを閉じ、作業用ディレクトリの最上位から始める。
        // 出発点を決めないと、単独では通るのに周回では失敗するためである。
        ['Esc', '前半の残りを閉じる'], ['wait:500', ''],
        ['Bksp', '親へ'], ['wait:900', ''],
        ['read:\'親 → \' + state[state.focus].cwd.split(/[\\\\/]/).pop()', ''],
        ['Alt+Left', '履歴を戻る'], ['wait:900', ''],
        ['read:\'Alt+← → \' + state[state.focus].cwd.split(/[\\\\/]/).pop()', ''],
        ['Alt+Right', '進む'], ['wait:900', ''],
        ['read:\'Alt+→ → \' + state[state.focus].cwd.split(/[\\\\/]/).pop()', ''],
                ['Shift+L', '右ペインへ'], ['Shift+H', '左ペインへ'],
        ['b', 'ブランチ表示'], ['wait:900', ''], ['b', '戻る'], ['wait:600', ''],

        // マークとクリップボード（貼り付けはしない。既存の一周が扱う）
        ['Ctrl+a', '全マーク'], ['Shift+Space', 'マークして上へ'],
        ['Shift+P', 'ファイルをクリップボードへ'], ['wait:400', ''],
        ['Ctrl+x', '切り取り'], ['wait:400', ''],
        ['Ctrl+a', '全マーク'], ['Ctrl+a', '解除'],

        // ウィンドウの見た目
        ['Ctrl+=', '文字を大きく'], ['Ctrl+-', '小さく'], ['Ctrl+0', '戻す'],
        ['F12', 'ズーム'], ['wait:400', ''], ['F12', '戻す'], ['wait:400', ''],
        ['F11', '全画面'], ['wait:800', ''], ['F11', '戻す'], ['wait:800', ''],

        // 名前で探す。`.rs` は作業用ディレクトリにあり、0件ではシートが開かず `top:` の意味が変わるためである。
        ['Shift+F', '名前で探す'], ['wait:600', ''],
        ['type:.rs'], ['Enter', ''], ['wait:4000', ''],
        ['read:\'名前で探す → \' + (report.rows||[]).length + \' 件\'', ''],
        ['top:#report', '結果が最前面'], ['Esc', '閉じる'], ['wait:400', ''],
        ['Ctrl+g', 'grep（別名）'], ['wait:500', ''], ['Esc', ''], ['wait:300', ''],
        // grep の見出しが `:grep` ではなく「何をするか」であることと、入力欄が見切れないことを確かめる。
        ['Ctrl+f', 'grep'], ['wait:500', ''],
        ['read:\'見出し: \' + document.querySelector(\'#ask .head\').textContent', ''],
        ['read:\'欄の幅: \' + Math.round(document.querySelector(\'#ask .field\').getBoundingClientRect().width) + \'px\'', ''],
        ['shot:ask-grep@#ask .sheet', '入力シート'],
        ['type:行目'], ['Enter', ''], ['wait:1800', ''],
        ['top:#report', '結果が最前面'], ['Esc', '閉じる'], ['wait:400', ''],
        // 接続できない相手（ポート 1）でウィンドウが止まらず、断られた理由が状態行に表示され、`connectWaiting` が残らないことを確かめる。
        // 本物のサーバーへの接続は `scripts/remote.py` が確かめる。
        ['read:(async()=>{const r=await connectThrough(state.focus,"x@127.0.0.1",'
            + '{pane:state.focus,user:"x",host:"127.0.0.1",port:1,path:".",password:"x"});'
            + 'return "繋がらない相手 → "+JSON.stringify(r);})()', '繋がらない相手へ'],
        ['want:connectWaiting === null', '待っていた印が残らない'],
        ['want:!state[state.focus].remote', 'ペインはサーバのものにならない'],
        ['want:/127\.0\.0\.1|接続|connect/.test(document.querySelector("#status").textContent)', '理由が状態行に出る'],

        ['C', 'コマンドパレット'], ['wait:600', ''], ['Esc', ''], ['wait:300', ''],
        ['Ctrl+Shift+P', '同じものの別名'], ['wait:600', ''], ['Esc', ''], ['wait:300', ''],
        ['Ctrl+,', '同じものの三つ目'], ['wait:600', ''], ['Esc', ''], ['wait:300', ''],
    ];
}

// 既定の一周のうち、タブ・シェル・エディタのキーを確かめる手の並びを返す。
function roundKeysTabsShellEditor(sand) {
    return [

        // タブ
        ['F9', '新規タブ'], ['wait:400', ''], ['Enter', '確認'], ['wait:700', ''],
        ['F2', '次のタブ'], ['wait:400', ''], ['F1', '前のタブ'], ['wait:400', ''],
        ['w', 'タブを閉じる'], ['wait:600', ''],

        // ディレクトリの上でだけである。ファイルの上では外部アプリが起動する
        ['land:from', 'ディレクトリへ'], ['Ctrl+Enter', '反対ペインで開く'], ['wait:800', ''],

        // シェル
        ['Shift+J', 'シェルへ'], ['wait:1200', ''],
 // 分割が無い状態で、境界が四方向とも動くことを確かめる（依頼 152）。分割があると内側の境界が動き、外側の経路を確かめられない。
        ['read:"境界の前: main="+layout.main+" panes="+layout.panes', ''],
        ['Ctrl+Shift+ArrowUp', 'シェルを広げる'], ['wait:500', ''],
        ['Ctrl+Shift+ArrowRight', '左ペインを広げる'], ['wait:500', ''],
        ['read:"境界の後: main="+layout.main+" panes="+layout.panes+"（両方動いていること）"', ''],
        ['Ctrl+Shift+ArrowDown', '戻す'], ['wait:500', ''],
        ['Ctrl+Shift+ArrowLeft', '戻す'], ['wait:500', ''],
        ['Shift+F8', '左右に分割'], ['wait:800', ''],
        ['Shift+F9', '上下に分割'], ['wait:800', ''],
        ['Shift+F1', '前のペイン'], ['wait:400', ''],
        ['Shift+F2', '次のペイン'], ['wait:400', ''],
        ['Shift+F12', 'このペインだけ'], ['wait:500', ''],
        ['Shift+F12', '分割に戻す'], ['wait:500', ''],
        ['Shift+F10', '分割を閉じる'], ['wait:500', ''], ['Enter', '確認'], ['wait:700', ''],
        ['Ctrl+Shift+Enter', 'スニペット'], ['wait:700', ''], ['Esc', ''], ['wait:400', ''],
        ['Shift+Enter', 'シェルのメニュー'], ['wait:600', ''], ['Esc', ''], ['wait:400', ''],
        ['F9', 'シェルの新規タブ'], ['wait:800', ''],
        ['F1', 'タブ1へ'], ['wait:400', ''],
        ['F10', 'シェルタブを閉じる'], ['wait:500', ''], ['Enter', '確認'], ['wait:800', ''],
        ['Esc', 'ファイルへ'], ['Esc', ''], ['wait:500', ''],

        // エディタを確かめるため `from` に入る。素の `l` は普通の一覧では割り当てが無く、`Enter/l` はアーカイブの中だけである。
        ['land:from', 'from へ'], ['Enter', '入る'], ['wait:900', ''],
        // 見出しの多いほうを開く。`zu.md` は見出しが一つで、`Mod+]` が
        // 「動かない」のか「行き先が無い」のか区別がつかない。
        ['land:b.md', 'md へ'], ['Enter', '開く'], ['wait:3000', ''],
        ['top:#view', 'エディタが最前面'],
        ['Ctrl+e', 'プレビュー'], ['wait:1200', ''],
        ['Ctrl+e', 'ソースへ'], ['wait:800', ''],
        // 外から書き換えられたファイルには保存せず、利用者に選ばせることを確かめる。cian 自身の保存では衝突しないため、シェルから `date` で書き換える。
        ['read:(async()=>{await window.cian.call("shellinput",{text:"date > "+viewer.path+"\\n"});return "シェルから書いた";})()', ''],
        ['wait:1800', ''],
        ['read:(async()=>{const r=await window.cian.call(\'save\',{lines:[\'こちらの編集\']});return \'保存 → \'+(r.conflict?\'断られた: \'+r.conflict:\'書けてしまった\');})()', ''],
        // ディスクとの差分のガターを確かめる。1行足して、行の脇に印が表示されるかを見る。
        ['read:(()=>{const p=viewer.ed.getPosition();viewer.ed.executeEdits(\'t\',[{range:new monaco.Range(1,1,1,1),text:\'GUTTER TEST\\n\'}]);return \'1行入れた\';})()', ''],
        ['wait:1200', ''],
        ['read:\'ガターの印: \' + document.querySelectorAll(\'.gut-new, .gut-changed\').length + \' 本\'', ''],
        ['shot:gutter@#view', '差分ガター'],
        ['read:(()=>{viewer.ed.trigger(\'t\',\'undo\');return \'戻した\';})()', ''], ['wait:900', ''],
        // 見出しの移動は `Mod+` で押す。Monaco の `KeyMod.CtrlCmd` は Windows では Ctrl、macOS では Cmd のためである。
        ['Mod+]', '次の見出し'], ['wait:400', ''],
        ['read:\'見出し送り → 行 \' + viewer.ed.getPosition().lineNumber', ''],
        ['Mod+[', '前の見出し'], ['wait:400', ''],
        ['Mod+Shift+o', 'アウトライン'], ['wait:1200', ''],
        ['read:\'アウトライン \' + report.rows.length + \' 行\'', ''],
        ['top:#report', '最前面'], ['Esc', ''], ['wait:400', ''],
        ['Mod+Shift+b', 'blame'], ['wait:1200', ''],
        ['Shift+Enter', 'エディタのメニュー'], ['wait:600', ''], ['Esc', ''], ['wait:400', ''],
        ['u', 'エディタの外へ出す前に'], ['wait:200', ''],
        ['Esc', ''], ['Esc', ''], ['Esc', '閉じる'], ['wait:600', ''],
    ];
}

// 既定の一周のうち、エディタの filter（`:%!cmd`）と、タグの中身を確かめる手の並びを返す。
function roundEditorFilter(sand) {
    return [

        // `:%!cmd`（vi の filter）を確かめる。monaco-vim の ex が範囲を `defineEx('!')` に渡す部分は、打たないと確かめられない。
        // 結果は中身に依らない `wc -l` で見て、状態行は言語に依らないコマンド名と `%!` で見る。
        ['land:d1.txt', 'd1.txt の行へ'], ['Enter', '開く'], ['wait:3000', ''],
        ['read:(()=>{window.__f=viewer.ed.getValue();return "元 "+window.__f.split("\\n").length+" 行を控えた";})()', ''],
        ['Esc', 'ノーマルへ'],
        ['type::%!wc -l', ':%!wc -l'], ['Enter', '流す'], ['wait:2500', ''],
        ['want:viewer.ed.getValue().trim() === String(window.__f.split("\\n").length)', '% はバッファ全体を渡した'],
        ['type:u', '一手で取り消す'], ['wait:900', ''],
        ['want:viewer.ed.getValue() === window.__f', 'u が filter を丸ごと戻した'],

        // `.` はカーソル行だけを対象にする。2行目だけが大文字になり、他の行が変わらないことを確かめる。
        ['read:(()=>{viewer.ed.setPosition({lineNumber:2,column:1});return "カーソルを2行目へ";})()', ''],
        ['type::.!tr a-z A-Z', ':.!tr a-z A-Z'], ['Enter', '流す'], ['wait:2500', ''],
        ['want:(()=>{const a=window.__f.split("\\n"),b=viewer.ed.getValue().split("\\n");return a.length===b.length&&b.every((l,i)=>i===1?l===a[1].toUpperCase():l===a[i]);})()', '. はカーソル行だけを渡した'],
        ['type:u', '取り消す'], ['wait:900', ''],

        // filter が失敗した場合は、バッファを変えずに理由を画面に表示することを確かめる。空の stdout で上書きすると成功と見分けられないためである。
        ['type::%!cian-no-such-command', '無いコマンドに流す'], ['Enter', ''], ['wait:2500', ''],
        ['want:viewer.ed.getValue() === window.__f', '失敗してもバッファは元のまま'],
        ['want:(document.getElementById("status")||{textContent:""}).textContent.includes("cian-no-such-command")', '断った理由が画面に出ている'],

        // 範囲の無い `:!cmd` はエディタでは断り、正しい書き方を表示する。一覧の `:!` が同じ名前で別の動作をするためである。
        ['type::!date', '範囲なしの :!'], ['Enter', ''], ['wait:1500', ''],
        ['want:viewer.ed.getValue() === window.__f', '範囲なしは何も変えない'],
        ['want:(document.getElementById("status")||{textContent:""}).textContent.includes("%!")', '綴りを教えている'],
        ['Esc', ''], ['Esc', ''], ['Esc', '閉じる'], ['wait:600', ''],

        // `cit`・`cat` がカーソルを含むタグの中身を対象にすることを、兄弟の2つ目で確かめる（`tagObject`）。
        // `u` を3回押し、回数ではなく最後に元の中身に戻ったことを見る。
        ['land:d1.txt', 'd1.txt の行へ'], ['Enter', '開く'], ['wait:3000', ''],
        ["read:(()=>{window.__t=viewer.ed.getValue();const m=viewer.ed.getModel();viewer.ed.executeEdits('t',[{range:m.getFullModelRange(),text:'<a><b>x</b><c>yy</c></a>'}]);viewer.ed.pushUndoStop();viewer.ed.setPosition({lineNumber:1,column:16});return 'タグを仕込んだ';})()", ''],
        ['Esc', 'ノーマルへ'],
        ['type:cit', 'cit'], ['type:QQ', '打つ'], ['Esc', ''], ['wait:400', ''],
        ["want:viewer.ed.getValue() === '<a><b>x</b><c>QQ</c></a>'", 'cit がカーソルを含む要素の中身を替えた'],
        ['type:u', ''], ['type:u', ''], ['type:u', ''], ['wait:600', ''],
        ['want:viewer.ed.getValue() === window.__t', 'u で元の中身に戻った'],
    ];
}

// 既定の一周のうち、括弧の内側・矩形のあとのマクロ・取り消しの単位・ヘルプに書いたキーを確かめる手の並びを返す。
function roundEditorObjects(sand) {
    return [

        // 行をまたぐ括弧で `ci{` が括弧を元の行に残すことを確かめる（renderer/vimtext.js の `innerBlock`）。
        // 期待する結果は、vim 9.1（autoindent あり）で実行して取ったものである。
        ["read:(()=>{const m=viewer.ed.getModel();viewer.ed.executeEdits('t',[{range:m.getFullModelRange(),text:'String joined() {\\n    return joinedCache;\\n}'}]);viewer.ed.pushUndoStop();window.__b=viewer.ed.getValue();viewer.ed.setPosition({lineNumber:2,column:8});return '括弧を仕込んだ';})()", ''],
        ['Esc', ''], ['type:ci{', 'ci{'], ['type:X', ''], ['Esc', ''], ['wait:400', ''],
        ["want:viewer.ed.getValue() === 'String joined() {\\n    X\\n}'", '複数行の ci{ は括弧を元の行に残す'],
        ['type:u', ''], ['wait:400', ''],
        ['want:viewer.ed.getValue() === window.__b', 'ci{ も u 1回で戻る'],
        ["read:(()=>{viewer.ed.setPosition({lineNumber:2,column:8});return '中へ';})()", ''],
        ['type:di{', 'di{'], ['wait:400', ''],
        ["want:viewer.ed.getValue() === 'String joined() {\\n}'", '複数行の di{ は間の行だけを消す'],
        ['type:u', ''], ['wait:400', ''],
        ["read:(()=>{const m=viewer.ed.getModel();viewer.ed.executeEdits('t',[{range:m.getFullModelRange(),text:'foo(\\n    a,\\n    b\\n);'}]);viewer.ed.pushUndoStop();viewer.ed.setPosition({lineNumber:2,column:6});return '丸括弧を仕込んだ';})()", ''],
        ['Esc', ''], ['type:ci(', 'ci('], ['type:X', ''], ['Esc', ''], ['wait:400', ''],
        ["want:viewer.ed.getValue() === 'foo(\\n    X\\n);'", '複数行の ci( も同じ規則'],
        ['type:u', ''], ['type:u', ''], ['type:u', ''], ['wait:500', ''],

        // 矩形の編集の後に録ったマクロが、打鍵を取りこぼさないことを確かめる（`neutraliseIgnoreCount`）。
        ["read:(()=>{const m=viewer.ed.getModel();viewer.ed.executeEdits('t',[{range:m.getFullModelRange(),text:'aa\\nbb\\ncc\\ndd\\nee\\nff'}]);viewer.ed.pushUndoStop();window.__m=viewer.ed.getValue();viewer.ed.setPosition({lineNumber:1,column:1});return '6行を仕込んだ';})()", ''],
        ['Esc', ''], ['Ctrl+q', '矩形'], ['type:jjjjj', ''], ['type:$', ''],
        ['type:A', '右端に足す'], ['type:,', ''], ['Esc', ''], ['wait:600', ''],
        ["want:viewer.ed.getValue() === 'aa,\\nbb,\\ncc,\\ndd,\\nee,\\nff,'", '矩形が6行の右端に足した'],
        ["read:(()=>{viewer.ed.setPosition({lineNumber:1,column:1});return '1行目へ';})()", ''],
        ['type:qq', 'マクロを録る'], ['type:A', ''], ['type: // NOT NULL', ''], ['Esc', ''],
        ['type:j', ''], ['type:q', '録り終える'], ['wait:500', ''],
        ['type:5@q', '5回流す'], ['wait:1500', ''],
        ["want:viewer.ed.getValue().split('\\n').every((l)=>l.endsWith(', // NOT NULL'))", '流した5行も、録った1行目と同じ'],
        ['type:u', ''], ['type:u', ''], ['type:u', ''], ['type:u', ''], ['type:u', ''],
        ['type:u', ''], ['type:u', ''], ['wait:800', ''],

        // 挿入1回分が `u` の1回で戻ることを、2回の挿入を重ねて確かめる（renderer/vimtext.js の `vimUndo`）。
        // 戻した後に `x` を押し、カーソルが行末の外に残っていないことも確かめる。
        ["read:(()=>{const m=viewer.ed.getModel();viewer.ed.executeEdits('t',[{range:m.getFullModelRange(),text:'aa bb'}]);viewer.ed.pushUndoStop();window.__u=viewer.ed.getValue();viewer.ed.setPosition({lineNumber:1,column:1});return '仕込んだ';})()", ''],
        ['Esc', ''], ['type:ciw', ''], ['type:X', ''], ['Esc', ''], ['wait:300', ''],
        ['type:w', ''], ['type:ciw', ''], ['type:Y', ''], ['Esc', ''], ['wait:300', ''],
        ["want:viewer.ed.getValue() === 'X Y'", '2つ重ねた'],
        ['type:u', 'u 1回'], ['wait:400', ''],
        ["want:viewer.ed.getValue() === 'X bb'", 'u 1回で2つ目の変更だけが戻った'],
        ['type:u', 'u 2回'], ['wait:400', ''],
        ['want:viewer.ed.getValue() === window.__u', 'u 2回で元に戻った（行き過ぎない）'],
        ['Ctrl+r', 'やり直し'], ['wait:400', ''],
        ["want:viewer.ed.getValue() === 'X bb'", 'Ctrl+R 1回で1つ目の変更が戻ってきた'],
        ['type:u', ''], ['wait:400', ''], ['type:x', 'u の後に x'], ['wait:300', ''],
        ["want:viewer.ed.getValue() === 'a bb'", 'u の後のカーソルは行の中にいる'],
        ['type:u', ''], ['type:u', ''], ['wait:500', ''],

        // ヘルプに書いた Ctrl+Q・Ctrl+A・Ctrl+X が書いたとおりに動くことを確かめる。
        // Ctrl+X が引かないことも確かめ、引くようになったらヘルプの記述と合わなくなるため失敗させる。
        ["read:(()=>{const m=viewer.ed.getModel();viewer.ed.executeEdits('t',[{range:m.getFullModelRange(),text:'n = 10'}]);viewer.ed.pushUndoStop();viewer.ed.setPosition({lineNumber:1,column:1});return '数を仕込んだ';})()", ''],
        ['Esc', ''], ['Ctrl+a', 'vim の足す'], ['wait:400', ''],
        ["want:viewer.ed.getValue() === 'n = 11'", 'Ctrl+A が数に1を足した'],
        ['Ctrl+x', '切り取り（引かない）'], ['wait:400', ''],
        ["want:viewer.ed.getValue() === 'n = 11'", 'Ctrl+X は引かない（ヘルプのとおり）'],
        ["read:(()=>{viewer.ed.setPosition({lineNumber:1,column:1});return '行頭へ';})()", ''],
        ['Ctrl+q', 'vim の矩形'], ['type:l', ''], ['wait:400', ''],
        ['want:viewer.ed.getSelections().some((s)=>!s.isEmpty())', 'Ctrl+Q で矩形選択に入った'],
        ['Esc', ''], ['type:u', ''], ['type:u', ''], ['wait:600', ''],
        ['want:viewer.ed.getValue() === window.__t', 'u で元の中身に戻った（2回目）'],
        ['Esc', ''], ['Esc', ''], ['Esc', '閉じる'], ['wait:600', ''],
    ];
}

// 既定の一周のうち、状態を作らないと届かないキー・grep の結果・差分・並べた画面を確かめる手の並びを返す。
function roundGrepAndDiff(sand) {
    return [

        // grep の結果・差分・アーカイブを開かないと押せない残りの4つのキーを、先に開いてから押す。

        // grep の結果を渡り歩く（Ctrl+N / Ctrl+Shift+N）
        ['Esc', '画パネルを閉じる'], ['wait:500', ''],
        ['Ctrl+f', 'grep'], ['wait:600', ''], ['type:行目'], ['Enter', ''], ['wait:3000', ''],
        ['read:\'grep → \' + (report.rows||[]).length + \' 件\'', ''],
        ['Enter', '最初の一致へ'], ['wait:3000', ''],
        ['top:#view', 'ファイルが開いた'],
        ['read:\'一致 \' + (hits.at + 1) + \' / \' + hits.list.length', ''],
        ['Ctrl+n', '次の一致'], ['wait:1600', ''],
        ['read:\'Ctrl+N → \' + (hits.at + 1) + \' / \' + hits.list.length', ''],
        ['Ctrl+Shift+n', '前の一致'], ['wait:1600', ''],
        ['read:\'Ctrl+Shift+N → \' + (hits.at + 1) + \' / \' + hits.list.length', ''],
        ['Esc', ''], ['Esc', ''], ['Esc', '閉じる'], ['wait:700', ''],

        // 差分の中を F7・Shift+F7 で移動する。3か所だけ違う2つのファイルを比べ、「次の差分」が動いたかを見分ける。
        ['land:d1.txt', '左'], ['Tab', '右へ'], ['wait:400', ''],
        // `to` に移ってから `d2.txt` に乗る。右ペインは前の `Ctrl+Enter` で `from` を表示しており、`d2.txt` は `to` にしか無いためである。
        ['z', 'パスで移動'], ['wait:600', ''], [`type:${sand}/to`, ''], ['Enter', 'to へ'], ['wait:900', ''],
        ['land:d2.txt', '右'], ['Tab', '左へ'], ['wait:400', ''],
        ['=', '比較'], ['wait:3500', ''],
        ['read:\'比較: pair=\' + pair.on', ''],
        // 差分送りはカーソルを動かすだけで、下端の行は変わらない。動いたかは差分エディタに問い合わせて確かめる。
        ['read:\'差分 \' + pair.ed.getLineChanges().length + \' 箇所\'', ''],
        ['F7', '次の差分'], ['wait:700', ''],
        ['read:\'F7 → \' + (pair.ed.getModifiedEditor().getPosition()||{}).lineNumber + \' 行目\'', ''],
        ['F7', 'さらに次'], ['wait:700', ''],
        ['read:\'F7 → \' + (pair.ed.getModifiedEditor().getPosition()||{}).lineNumber + \' 行目\'', ''],
        ['Shift+F7', '前の差分'], ['wait:700', ''],
        ['read:\'Shift+F7 → \' + (pair.ed.getModifiedEditor().getPosition()||{}).lineNumber + \' 行目\'', ''],
        ['Esc', '比較を閉じる'], ['wait:800', ''],

        // 並べた画面で書いて保存できることと、Esc が vim の途中では vim に渡り、それ以外では1回で閉じることを確かめる。
        ['=', '比較をもう一度'], ['wait:3500', ''],
        ['want:pair.on && pair.ed.getModifiedEditor().hasTextFocus()', '開いた直後の焦点は右のエディタ'],
        ["read:(()=>{const e=pair.ed.getModifiedEditor();window.__p=e.getValue();e.setPosition({lineNumber:1,column:1});return '控えた';})()", ''],
        ['type:A', ''], ['type:ZZ', ''], ['Esc', '挿入を抜ける'], ['wait:400', ''],
        ['want:pair.on', '挿入を抜ける Esc では閉じない'],
        ['want:pair.ed.getModifiedEditor().getModel().getLineContent(1).endsWith("ZZ")', '右のエディタで vim が動く'],
        ['Esc', '未保存のまま閉じようとする'], ['wait:700', ''],
        ['want:!el.ask.hidden && pair.on', '未保存なら訊く'],
        ['Esc', 'いいえ'], ['wait:500', ''],
        ['want:pair.on && pair.ed.getModifiedEditor().hasTextFocus()', '断ったら開いたまま、焦点も戻る'],
        // 並べた画面の足元が表示されていることを確かめる。隠れていると `:` の欄にフォーカスが移らない（renderer/viewer.js の `setStyle`）。
        ['want:getComputedStyle(el.vFoot).display !== "none"', '並べた画面の足元が見えている'],
        ['type::w', ':w で保存'],
        ['Enter', ''], ['wait:1800', ''],
        ['want:!pairDirty()', ':w が両方を保存した'],
        ['Esc', '閉じる'], ['wait:800', ''],
        ['want:!pair.on', '保存した後は Esc 1回で閉じる'],
        // 保存した先の右（modified）の `to/d2.txt` を読み直し、保存が届いたかを確かめる。
        ['Tab', '右のペインへ'], ['wait:400', ''],
        ['land:d2.txt', 'd2.txt へ'], ['Enter', '開く'], ['wait:2500', ''],
        ['want:viewer.ed.getModel().getLineContent(1).endsWith("ZZ")', '書いたものがファイルに残っている'],
        ['Esc', ''], ['Esc', ''], ['Esc', ''], ['wait:600', ''],
        ['Tab', '左へ戻す'], ['wait:400', ''],
    ];
}

// 既定の一周のうち、アーカイブの中の `l`・コピーの取り消し・全角のあとのカーソルを確かめる手の並びを返す。
function roundArchiveAndWidth(sand) {
    return [

        // アーカイブの中で `l`（素の `l` が「入る」になる唯一の場所）
        ['Bksp', '作業用ディレクトリの最上位へ'], ['wait:800', ''],
        ['land:from', 'ディレクトリを選ぶ'],
        ['read:(async()=>{const r=await ask(\'compress\',{pane:state.focus,kind:\'zip\',name:\'bag\'});return \'zip: \' + (r ? \'できた\' : \'できず\');})()', ''],
        ['wait:1200', ''], ['F5', '読み直し'], ['wait:800', ''],
        ['land:bag.zip', 'zip へ'], ['Enter', '中へ'], ['wait:1500', ''],
        ['read:\'アーカイブ: \' + (state[state.focus].archive || \'入れていない\').split(/[\\\\/]/).pop()', ''],
        // アーカイブの中のディレクトリの行に乗ってから `l` を押す。入った直後のカーソルは `..` の上で、`l` が「出る」になるためである。
        ['read:\'中身: \' + (state[state.focus].entries||[]).map(e=>e.name).join(\' \')', ''],
        ['land:from', '中のディレクトリへ'],
        ['l', '中へ'], ['wait:900', ''],
        ['read:\'l のあと: \' + (state[state.focus].entries||[]).length + \' 行\'', ''],
        // zip の中へコピーし、zip の隣に落ちていないことを確かめる。ペインの `cwd` は入る前のディレクトリのままのためである。
        ['Bksp', 'zip の最上位へ'], ['wait:800', ''],
        ['Tab', '反対ペインへ'],
        ['land:k.rs', 'k.rs の行へ'],
        ['c', 'zip へ追加'], ['wait:700', ''], ['Enter', 'はい'], ['wait:2000', ''],
        ['read:\'zip の中: \' + (state[state.focus === \'left\' ? \'right\' : \'left\'].entries||[]).map(e=>e.name).join(\' \')', ''],
        ['read:\'コピー元は変わらず: \' + (state[state.focus].entries||[]).length + \' 行\'', ''],
        ['Tab', 'zip 側へ戻る'],
        ['Bksp', 'ひとつ戻る'], ['wait:700', ''],
        ['Bksp', 'アーカイブを出る'], ['wait:800', ''],

        // コピーの取り消しで、コピーしたファイルが消えたことを確かめる。空の `to/undo` を作り、1つだけコピーする。
        // 同じ名前が既にあると `copy_creates` が空になり、取り消しが何もしないためである。
        ['Shift+J', 'シェルへ'], ['wait:1200', ''],
        // 大文字の J でシェルに入り、入ったことを先に確かめてから、シェルの範囲選択（Shift+←）の長さを `Selection` から読む。
        ['read:\'シェルに居る: \' + term.focused', ''],
        ['Enter', 'プロンプトを一行進める'], ['wait:900', ''],
        ['Shift+ArrowLeft', '一文字えらぶ'], ['wait:400', ''],
        ['Shift+ArrowLeft', 'もう一文字'], ['wait:400', ''],
        ['Shift+ArrowLeft', 'もう一文字'], ['wait:400', ''],
        ['Shift+ArrowRight', '一文字戻す。反対向きも同じ経路'], ['wait:400', ''],
        ['must:window.getSelection().toString().length === 2', 'Shift+← ×3 と → ×1 で 2 文字'],
        ['Escape', '解除。シェルには留まる'], ['wait:500', ''],
        ['read:\'Esc のあと: \' + (window.getSelection().toString().length) + \' 文字 / シェルに居る=\' + term.focused', ''],

        // 全角のあとのカーソルが、エンジンの桁（全角は2桁）の位置に置かれることを確かめる。
        // 色で run を分け、`read` で行を止めて測る。ESC は zsh が取るため、`printf` にバックスラッシュを解釈させる。
        ['read:(async()=>{const q=String.fromCharCode(39);const bs=String.fromCharCode(92);'
            + 'await window.cian.call(\'shellinput\',{text:\'printf \'+q+bs+\'033[31mにほんご\'+bs+\'033[0m\'+q'
            + '+\'; read x\'+String.fromCharCode(13)});'
            + 'return \'色つきの全角を出して、その行で止めた\';})()', ''],
        ['wait:1500', ''],
        ['must:(()=>{const g=el.sPanes.querySelector(\'.sgrid\');const cur=g&&g.querySelector(\'.cur\');'
            + 'if(!cur)return false;const line=cur.parentElement;let w=0;'
            + 'for(const n of line.childNodes){if(n===cur)break;w+=cellWidth(n.textContent);}'
            + 'return w===term.at.col;})()', '★ 全角の行でもカーソルの桁が合う'],
        ['read:(async()=>{await window.cian.call(\'shellinput\',{text:\'\\r\'});return \'read を終わらせた\';})()', ''],
        ['wait:600', ''],
    ];
}

// 既定の一周のうち、全角と半角が混ざった行・F12 で広げたパネル・上書きの確認を確かめる手の並びを返す。
function roundWideAndZoom(sand) {
    return [

        // 全角・半角カナ・濁点・絵文字・英数を混ぜた行で、カーソルが打った字の直後にあることを確かめる。
        // 上の `must` は `cellWidth` で測り直し、`cellWidth` 自身の誤りを検知できないため、`cellWidth` を使わずに測る。
        ['read:(async()=>{const q=String.fromCharCode(39);const bs=String.fromCharCode(92);'
            + 'await window.cian.call("shellinput",{text:"printf "+q+bs+"033[31mｱｲｳ ｶﾞｷﾞ ✅ あaＡ1"+bs+"033[0m"+q'
            + '+"; read x"+String.fromCharCode(13)});'
            + 'return "全角と半角を混ぜた行を出して、その行で止めた";})()', ''],
        ['wait:1500', ''],
        ['must:(()=>{const g=el.sPanes.querySelector(".sgrid");const c=g&&g.querySelector(".cur");'
            + 'if(!c)return false;const line=c.parentElement;let before="";'
            + 'for(const n of line.childNodes){if(n===c)break;before+=n.textContent;}'
            + 'return before==="ｱｲｳ ｶﾞｷﾞ ✅ あaＡ1" && c.textContent===" ";})()',
            '★ 全角と半角が混ざってもカーソルは打った字の後ろ'],
        ['read:(()=>{const g=el.sPanes.querySelector(".sgrid");const c=g&&g.querySelector(".cur");'
            + 'if(!c)return "cur が無い";const line=c.parentElement;let before="";'
            + 'for(const n of line.childNodes){if(n===c)break;before+=n.textContent;}'
            + 'return "手前=" + JSON.stringify(before) + "  カーソルの字=" + JSON.stringify(c.textContent)'
            + ' + "  エンジンの桁=" + term.at.col + "  ウィンドウ版の桁=" + cellWidth(before);})()', ''],
        ['read:(async()=>{await window.cian.call("shellinput",{text:String.fromCharCode(13)});return "read を終わらせた";})()', ''],
        ['wait:600', ''],
        // 状態行に表示した `Ctrl+Q`（中断）も一度押す。`keycover.py` は押していないキーを「動く証拠が無いキー」と数えるためである。
        ['Ctrl+q', '中断を送る'], ['wait:600', ''],
        ['Escape', 'ファイルへ戻る'], ['wait:600', ''],

        // F12 で広げたパネルが、キーと一緒に移ることを計算後の `display` で確かめる（端末版の `draw_zoomed` と同じ規則）。
        // `display` で隠すため、状態の値を読むだけでは表示されていると誤って判定する。
        ['F12', '一覧を広げる'], ['wait:700', ''],
        ['must:el.work.dataset.zoom === \'files\' && getComputedStyle(el.shell).display === \'none\'', '広げた直後は一覧だけ'],
        ['Shift+J', '★ 広げたままシェルへ'], ['wait:900', ''],
        ['must:el.work.dataset.zoom === \'shell\' && getComputedStyle(el.shell).display !== \'none\' && getComputedStyle(el.panes).display === \'none\'', '★ キーを移したらシェルが見える'],
        ['Escape', 'ファイルへ戻す。逆向きも追う'], ['wait:900', ''],
        ['must:el.work.dataset.zoom === \'files\' && getComputedStyle(el.panes).display !== \'none\'', '戻したら一覧が見える'],
        ['F12', 'ズームを解く'], ['wait:700', ''],
        ['must:!el.work.dataset.zoom && getComputedStyle(el.shell).display !== \'none\' && getComputedStyle(el.panes).display !== \'none\'', 'F12 で解けば両方戻る'],

        // 上書き確認が、既にある件数と ↑ 印の両方を表示することを確かめる。`to/` には `from/` と同じ名前を置いてあり、コピーすると衝突する。
        ['Tab', '右へ'],
        ['z', 'パスで移動'], ['wait:600', ''], [`type:${sand}/to`, ''], ['Enter', 'to へ'], ['wait:800', ''],
        ['Tab', '左へ'], ['z', 'パスで移動'], ['wait:600', ''], [`type:${sand}/from`, ''], ['Enter', 'from へ'], ['wait:800', ''],
        ['Ctrl+a', '全部マーク'], ['wait:400', ''],
        ['c', '反対ペインへコピー'], ['wait:700', ''],
        ['must:(() => { const t = document.querySelector(\'#ask .body\').textContent; const n = (t.match(/^うち (\\d+) 件は既に/) || [])[1]; const marks = t.split(\'\\n\').filter(l => l.startsWith(\'↑ \')).length; return Number(n) > 0 && Number(n) === marks; })()', '衝突の件数と ↑ 印の行数が一致'],
        ['Esc', 'やめる'], ['wait:500', ''],
        ['Esc', 'マークを外す'], ['wait:400', ''],
        // 左ペインを作業用ディレクトリの最上位に戻してから次の段へ移る。
        // 次の段は `land:from` で from の行を選ぶため、from の中にいると別のものを開き、0 行を数える。
        ['z', 'パスで移動'], ['wait:600', ''], [`type:${sand}`, ''], ['Enter', '最上位へ戻る'], ['wait:800', ''],
    ];
}

// 既定の一周のうち、コピーのやり直しを確かめる手の並びを返す。
function roundRedoCopy(sand) {
    return [

        ['Tab', '右へ'],
        ['A', 'ディレクトリを作る'], ['type:undo'], ['Enter', ''], ['wait:900', ''],
        ['land:undo', 'そこへ'], ['Enter', '入る'], ['wait:900', ''],
        ['Tab', '左へ'], ['land:from', 'from へ'], ['Enter', '入る'], ['wait:900', ''],
        ['land:k.rs', 'k.rs の行へ'], ['Space', 'マーク'],
        ['c', '反対ペインへコピー'], ['wait:700', ''], ['Enter', 'はい'], ['wait:2000', ''],
        ['read:\'コピー後の行き先 → \' + (state.right.entries||[]).filter(e=>!e.parent && !e.name.startsWith(String.fromCharCode(46))).length + \' 行\'', ''],
        ['Mod+z', 'コピーを取り消す'], ['wait:2000', ''],
        ['read:\'Ctrl+z のあと → \' + (state.right.entries||[]).filter(e=>!e.parent && !e.name.startsWith(String.fromCharCode(46))).length + \' 行\'', ''],
        // コピーはやり直せることを確かめる。元のファイルは動いていないため、もう一度コピーするだけである。
        ['Mod+Shift+z', 'コピーをやり直す'], ['wait:2000', ''],
        ['must:(state.right.entries||[]).filter(e=>!e.parent && !e.name.startsWith(String.fromCharCode(46))).length === 1', 'やり直しでコピーが戻る'],
        // やり直した後に、もう一度取り消せることを確かめる。やり直しが作ったものの一覧を置き直さないと、1 行のまま残る。
        ['Mod+z', 'もう一度取り消す'], ['wait:2000', ''],
        ['must:(state.right.entries||[]).filter(e=>!e.parent && !e.name.startsWith(String.fromCharCode(46))).length === 0', 'やり直した分もまた取り消せる'],

        // やり直しを vi の Ctrl+R でも押し、同じ処理に着くことを確かめる（keycover.py の対象）。
        ['Mod+Shift+z', 'もう一度やり直す'], ['wait:1500', ''],
        ['Ctrl+r', 'Ctrl+R も同じやり直し'], ['wait:1500', ''],
        ['read:\'Ctrl+R のあと → \' + (state.right.entries||[]).filter(e=>!e.parent && !e.name.startsWith(String.fromCharCode(46))).length + \' 行\'', ''],
        ['Mod+z', '片付け'], ['wait:1500', ''],

        // 点で始まる行は数えない。ゴミ箱へ送ると Finder がディレクトリに `.DS_Store` を作り、cian は隠しファイルも表示するためである。
    ];
}

// 引数を付けずに走らせる、既定の一周の手の並びを返す。
function defaultRound(sand) {
    return [...roundMenusAndToggles(sand), ...roundShellAndPanels(sand), ...roundAfterCopy(sand), ...roundDockedPanels(sand),
        ...roundKeysMoveAndFind(sand), ...roundKeysTabsShellEditor(sand), ...roundEditorFilter(sand), ...roundEditorObjects(sand),
        ...roundGrepAndDiff(sand), ...roundArchiveAndWidth(sand), ...roundWideAndZoom(sand), ...roundRedoCopy(sand)];
}

// 引数（--hash・--ai-real・--ai・--values・--commands・キーの並び）に合わせて、走らせる手の並びを選ぶ。
function chooseRound(sand) {
    const keys = process.argv.slice(2).filter((a) => !['--commands', '--values', '--ai', '--ai-real', '--hash'].includes(a));
    return process.argv.includes('--hash') ? hashRound()
        : process.argv.includes('--ai-real') ? aiRealRound()
        : process.argv.includes('--ai') ? aiRound()
        : process.argv.includes('--values') ? valueRound()
        : process.argv.includes('--commands') ? commandRound()
        : keys.length ? keys.map((k) => [k, '']) : defaultRound(sand);
}

// 設定のディレクトリを用意し、エンジンを建て、ウィンドウ版を起動する。ウィンドウ版が出した例外は crashes に集める。
function launchElectron(sand) {

    // 設定のディレクトリを作業用ディレクトリの中に作る。本物の ~/.config/cian で走らせると、検査が利用者の設定を書き換えるためである。
    // CIAN_CONFIG_DIR を指定した場合は、指定を優先する（keymap.lua を渡すため）。
    const conf = process.env.CIAN_CONFIG_DIR || path.join(sand, 'config');
    fs.mkdirSync(conf, { recursive: true });

    // 本物の init.lua を書き、走行中のウィンドウから値を読み返す。「設定が適用されない」を検知するためである。
    // 書く設定は、一巡の他の段に影響しない `notify_min_secs` にする。
    if (!process.env.CIAN_CONFIG_DIR) {
        fs.writeFileSync(path.join(conf, 'init.lua'),
            'cian.set_option("notify_min_secs", 7)\n', 'utf8');
    }

    // エンジンをビルドしてから起動する。`gui/engine.js` は最も新しい実行ファイルを選ぶため、ビルドしないと前のビルドを測る。
    const built = require('node:child_process').spawnSync(
        'cargo', ['build', '-q', '-p', 'cian-server'], { cwd: ROOT, stdio: 'inherit' });
    if (built.status !== 0) {
        console.error('エンジンを建てられませんでした: cargo build -p cian-server');
        process.exit(1);
    }

    const el = spawn(process.env.CIAN_ELECTRON
        || path.join(__dirname, 'node_modules/electron/dist/Electron.app/Contents/MacOS/Electron'),
        [__dirname, path.join(sand, 'from'), `--remote-debugging-port=${PORT}`],
        { cwd: ROOT, stdio: ['ignore', 'pipe', 'pipe'],
          env: { ...process.env, CIAN_CONFIG_DIR: conf } });

    const crashes = [];
    for (const s of [el.stdout, el.stderr]) {
        s.on('data', (b) => {
            const t = String(b);
            if (/Uncaught|ReferenceError|TypeError|is not a function/.test(t)) crashes.push(t.trim());
        });
    }

    return { el, crashes };
}

// 状態を1行で表す式である。`click:` と `ime:` の段も、状態行と開いているメニューを報告する。
function marksOf(after) {
    const asking = after.prompt ? `  ｜: ${after.prompt}  枠 ${after.frame}`
        : (after.asking ? `  ⟨${after.asking}⟩ 焦点=${after.focused}` : null);
    const menu = after.sheet && after.rows
        ? `  ▣ ${after.rows}項目（${after.at + 1}番目）`
        : null;
    const sh = after.shell
        ? `  ▸ ${after.shell.about}  [${after.shell.panes}]  «${after.shell.text}»`
        : null;
    const rep = after.report
        ? `  ▤ ${after.report.name} ｜${after.report.about}｜ ${after.report.rows}行  «${after.report.first}»`
        : null;
    const vst = after.vstate && after.vstate !== 'off' ? `  ◈${after.vstate}` : '';
    const view = after.view
        ? (after.view.pic
            ? `  ▦ ${after.view.about}  ${after.view.pic}`
            : `  ｜${after.view.foot}  ${after.view.about}  «${after.view.first}»`)
        : null;
    return vst + (asking ?? rep ?? menu ?? view ?? sh
        ?? (after.marks.length ? `  [${after.marks.join(' ')}]` : ''));
}

// 打った字が、開くはずの入力欄に入ったかを確かめる。`z` の入力欄は非同期に開き、先に打つと字がウィンドウへのキーになるためである。
// 打ち終えた時点でメニューが開いていれば失敗とする。`:` の入力欄は `menu.spec` を使わないため対象外である。
async function typedIntoAMenu(ctx, spec) {
    const open = await ctx.cdp.read('menu.spec ? (menuRows()[0]?.label ?? "(名前なし)") : null');
    if (!open) return false;
    // `例外` に数える。`bad`（動かなかったキー）は普段から数十件あり、混ぜると見えないためである。
    ctx.crashes.push(`打った字がメニューに入った: ${JSON.stringify(spec.slice(5, 40))} → 「${open}」が開いている`);
    return true;
}

// `list` は、開いているシートのすべての行を右の列と一緒に読む。メニューの文言を端末版と読み比べるためである。
// `shot:name` は作業用ディレクトリの隣に PNG を書く。メニューが枠に収まっているかは画像で確かめる。
async function stepShot(ctx, key, what) {
    const { cdp } = ctx;
        // `shot:name@<css>` は、指定した要素だけを3倍で撮る。位置は要素から取る。
        // 全景では、枠の消失や線の重なりが1画素の違いになり、見分けられないためである。
        const [name, sel] = key.slice(5).split('@');
        let clip = null;
        if (sel) {
            const box = await cdp.read(`(() => {
                const n = document.querySelector(${JSON.stringify(sel)});
                if (!n || n.hidden) return null;
                const b = n.getBoundingClientRect();
                if (!b.width || !b.height) return null;
                return { x: b.left, y: b.top, width: b.width, height: b.height };
            })()`);
            if (!box) {
                console.log(`  shot    ${sel} が見つかりません`);
                ctx.bad++;
                return;
            }
            clip = { ...box, scale: 3 };
        }
        // 撮影に失敗しても走行は続ける。画像は記録であり、検査ではないためである。
        let png;
        try {
            png = await cdp.send('Page.captureScreenshot',
                clip ? { format: 'png', clip, captureBeyondViewport: true } : { format: 'png' },
                20000);
        } catch (e) {
            console.log(`  shot    ${what || name} を撮れません（${e.message}）`);
            ctx.unshot++;
            return;
        }
        // 画像は作業用ディレクトリの外に書く。作業用ディレクトリは走行の終わりに消えるためである。
        const dir = path.join(os.tmpdir(), 'cian-shots');
        fs.mkdirSync(dir, { recursive: true });
        const at = path.join(dir, `${name}.png`);
        fs.writeFileSync(at, Buffer.from(png.data, 'base64'));
        console.log(`  shot    ${what || name}${sel ? ` (${sel} ×3)` : ''}  → ${at}`);
        return;
}

// `click:<css>` は、最初に一致した要素をマウスで押す。矢印・パンくず・区切りはマウスでしか操作できないためである。
// `edit:copy`・`edit:paste`・`edit:selectAll` は、CDP の `commands` で本物の編集命令を送る。
async function stepEdit(ctx, key, what) {
    const { cdp } = ctx;
        const cmd = key.slice(5);
        const before = await cdp.read(LOOK);
        for (const type of ['rawKeyDown', 'keyUp']) {
            await cdp.send('Input.dispatchKeyEvent', {
                type,
                key: cmd === 'paste' ? 'v' : cmd === 'copy' ? 'c' : 'a',
                code: cmd === 'paste' ? 'KeyV' : cmd === 'copy' ? 'KeyC' : 'KeyA',
                windowsVirtualKeyCode: cmd === 'paste' ? 86 : cmd === 'copy' ? 67 : 65,
                modifiers: 4,
                commands: type === 'rawKeyDown' ? [cmd] : undefined,
            });
        }
        await sleep(400);
        const after = await cdp.read(LOOK);
        const moved = JSON.stringify(before) !== JSON.stringify(after);
        console.log(`${moved ? '  ' : '× '}${key.padEnd(8)}${(what || '').padEnd(16)} ${after.status}`);
        if (!moved) ctx.bad++;
        return;
}

// `click` の手を処理する。
async function stepClick(ctx, key, what) {
    const { cdp } = ctx;
        const sel = key.slice(6);
        const box = await centreOf(cdp, sel);
        if (!box) {
            console.log(`× ${key.padEnd(8)}${(what || '').padEnd(16)} 見つかりません`);
            ctx.bad++;
            return;
        }
        const before = await cdp.read(LOOK);
        for (const type of ['mousePressed', 'mouseReleased']) {
            await cdp.send('Input.dispatchMouseEvent', {
                type, x: box.x, y: box.y, button: 'left', clickCount: 1,
            });
        }
        await sleep(250);
        const after = await cdp.read(LOOK);
        const moved = JSON.stringify(before) !== JSON.stringify(after);
        console.log(`${moved ? '  ' : '× '}${key.padEnd(8)}${(what || '').padEnd(16)} ${after.status}${marksOf(after)}`);
        if (!moved) ctx.bad++;
        return;
}

// `hover:<css>` は、マウスを要素の中央へ動かし、押さない。止まったマウスの下にメニューの行が現れる場合を作るためである。
async function stepHover(ctx, key, what) {
    const { cdp } = ctx;
        const sel = key.slice(6);
        const box = await centreOf(cdp, sel);
        if (!box) {
            console.log(`× ${key.padEnd(8)}${(what || '').padEnd(16)} 見つかりません`);
            ctx.bad++;
            return;
        }
        await cdp.send('Input.dispatchMouseEvent', { type: 'mouseMoved', x: box.x, y: box.y });
        await sleep(200);
        console.log(`  ${key.padEnd(8)}${(what || '').padEnd(16)} (${box.x}, ${box.y})`);
        return;
}

// `ime:j` は、IME が文字を保持しているときの keydown（`Process`・番号 229・物理キー）を送る。
// 日本語の IME が無い環境で、IME 中のキーの処理を確かめるためである。
async function stepIme(ctx, key, what) {
    const { cdp } = ctx;
        const ch = key.slice(4);
        const before = await cdp.read(LOOK);
        for (const type of ['rawKeyDown', 'keyUp']) {
            await cdp.send('Input.dispatchKeyEvent', {
                type,
                key: 'Process',
                code: `Key${ch.toUpperCase()}`,
                windowsVirtualKeyCode: 229,
                nativeVirtualKeyCode: 229,
                modifiers: ch === ch.toUpperCase() && /[A-Z]/.test(ch) ? 8 : 0,
            });
        }
        await sleep(200);
        const after = await cdp.read(LOOK);
        const moved = JSON.stringify(before) !== JSON.stringify(after);
        console.log(`${moved ? '  ' : '× '}${key.padEnd(8)}${(what || '').padEnd(16)} ${after.status}${marksOf(after)}`);
        if (!moved) ctx.bad++;
        return;
}

// `drag:<css>:dx,dy` は、最初に一致した要素を押し、指定した画素だけ動かして離す。区切りとファイルの行を確かめるためである。
async function stepDrag(ctx, key, what) {
    const { cdp } = ctx;
        const cut = key.lastIndexOf(':');
        const sel = key.slice(5, cut);
        const [dx, dy] = key.slice(cut + 1).split(',').map(Number);
        const box = await centreOf(cdp, sel);
        if (!box) {
            console.log(`× ${key.padEnd(8)}${(what || '').padEnd(16)} 見つかりません`);
            ctx.bad++;
            return;
        }
        const before = await cdp.read(LOOK);
        const at = { x: box.x, y: box.y };
        await cdp.send('Input.dispatchMouseEvent', { type: 'mousePressed', ...at, button: 'left', clickCount: 1 });
        // マウスを少しずつ動かす。ポインタを追うハンドラは、1回の移動ではドラッグと判定しないためである。
        for (let i = 1; i <= 5; i++) {
            await cdp.send('Input.dispatchMouseEvent', {
                type: 'mouseMoved',
                x: box.x + Math.round((dx * i) / 5),
                y: box.y + Math.round((dy * i) / 5),
                button: 'left', buttons: 1,
            });
            await sleep(40);
        }
        await cdp.send('Input.dispatchMouseEvent', {
            type: 'mouseReleased', x: box.x + dx, y: box.y + dy, button: 'left', clickCount: 1,
        });
        await sleep(300);
        const after = await cdp.read(LOOK);
        const moved = JSON.stringify(before) !== JSON.stringify(after);
        console.log(`${moved ? '  ' : '× '}${key.padEnd(8)}${(what || '').padEnd(16)} ${after.status}${marksOf(after)}`);
        if (!moved) ctx.bad++;
        return;
}

// `read:<expr>` は、ページで式を評価して結果を表示する。状態を推論せずに読むためである。
async function stepRead(ctx, key, what) {
    const { cdp } = ctx;
        let out;
        try {
            out = await cdp.read(key.slice(5));
        } catch (err) {
            out = `例外: ${err.message}`;
        }
        console.log(`  read    ${what || key.slice(5)} = ${JSON.stringify(out)}`);
        return;
}

// `must:<式>` は、式が真でなければ `crashes` に入れて失敗させる。
// `read:` は値を表示するだけで、誤った値でも `例外 0 件` のまま通るためである。
async function stepMust(ctx, key, what) {
    const { cdp } = ctx;
        const expr = key.slice(5);
        let ok, out;
        try {
            out = await cdp.read(expr);
            ok = out === true;
        } catch (err) {
            out = `例外: ${err.message}`;
            ok = false;
        }
        console.log(`  must    ${what || expr} → ${ok ? 'ok' : JSON.stringify(out)}`);
        if (!ok) ctx.crashes.push(`満たされなかった: ${what || expr} → ${JSON.stringify(out)}`);
        return;
}

// `top:<css>` はパネルが最前面に見えているかを画素で、`want:<式>` は式が `true` を返すかを確かめる。
// 壊して確かめるには `gui/index.html` の `.pane.active.remote::after` の行を消し、例外が1件になることを見る。
async function stepWant(ctx, key, what) {
    const { cdp } = ctx;
        const expr = key.slice(5);
        const out = await cdp.read(expr);
        console.log(`  want    ${what || expr.slice(0, 40)} → ${out}`);
        if (String(out) !== 'true') {
            ctx.crashes.push(`約束が守られていません: ${what || expr} → ${out}`);
        }
        return;
}

// `top` の手を処理する。
async function stepTop(ctx, key, what) {
    const { cdp } = ctx;
        const sel = key.slice(4);
        const out = await cdp.read(
            `(() => { const n = document.querySelector(${JSON.stringify(sel)});
               if (!n || n.hidden) return 'ない';
               const r = n.getBoundingClientRect();
               const at = document.elementFromPoint(r.left + r.width / 2, r.top + 40);
               if (!at) return '取れない';
               return at.closest(${JSON.stringify(sel)}) ? 'ok'
                   : ('隠れている ← ' + (at.closest('[id]') || at).id); })()`,
        );
        console.log(`  top     ${sel} → ${out}`);
        // `例外` に数える。パネルの重なりを確かめるのは `top:` だけで、`bad` に混ぜると数十件に埋もれるためである。
        // 壊して確かめる手順: `node gui/drive.js land:c.rs Enter wait:2500 ? wait:800 'read:(()=>{el.report.style.zIndex="0";return "裏へ"})()' top:#report`（例外 1 件・終了コード 1）
        if (out !== 'ok') ctx.crashes.push(`パネルの重なり: ${sel} が最前面にない（${out}）`);
        return;
}

// `land:<name>` は、名前で指定した行にカーソルを置く。どのファイルの上かに依る段は、Down の回数ではなく名前で指定する。
async function stepLand(ctx, key, what) {
    const { cdp } = ctx;
        const want = key.slice(5);
        const at = await cdp.read(
            `(() => { const p = state[state.focus];
               const i = p.entries.findIndex((e) => e.name === ${JSON.stringify(want)});
               if (i < 0) return 'なし';
               p.cursor = i; draw(state.focus); return String(i); })()`,
        );
        console.log(`  land    ${want} → 行 ${at}`);
        // 指定した行が無い場合も例外に数える。行に乗らないまま次の段が走ると、以降の段がすべて別のファイルを対象にするためである。
        if (at === 'なし') ctx.crashes.push(`${want} がその一覧にない（land が空振り）`);
        return;
}

// `list` の手を処理する。
async function stepList(ctx, key, what) {
    const { cdp } = ctx;
        const rows = await cdp.read(`[...document.querySelectorAll('#find:not([hidden]) .hit, #report:not([hidden]) .hit')]
            .map((e) => e.textContent.replace(/\\s+/g, ' ').trim())`);
        console.log(`  list    ${what}`);
        for (const r of rows) console.log(`            ${r}`);
        return;
}

// キーを1つ押し、画面が変わったかを表示する。変わらなかった手は「動かなかったキー」に数える。
async function stepPress(ctx, key, what) {
    const { cdp } = ctx;
    const before = await cdp.read(LOOK);
    await cdp.press(key);
    // 打ち終わった直後に見る。あとで見ると、次の手が閉じてしまう。
    if (key.startsWith('type:')) await typedIntoAMenu(ctx, key);
    const after = await cdp.read(LOOK);
    // `wait:` はキーとして数えない。「何も起きなかったキー」の件数に、待つだけの段を混ぜないためである。
    const isWait = key.startsWith('wait:');
    const moved = isWait || JSON.stringify(before) !== JSON.stringify(after);
    const note = what ? `  ${what}` : '';
    // 報告ではビューアをシェルより先に見る。シェルは起動時から開いており、先に見るとビューアを報告できないためである。
    console.log(`${moved ? '  ' : '× '}${key.padEnd(8)}${note.padEnd(16)} ${after.status}${marksOf(after)}`);
    if (!moved) ctx.bad++;
}

// 手の頭（`shot:` など）と、手を処理する関数の対応である。
const STEP_KINDS = [
    ['shot:', stepShot], ['edit:', stepEdit], ['click:', stepClick], ['hover:', stepHover], ['ime:', stepIme], ['drag:', stepDrag],
    ['read:', stepRead], ['must:', stepMust], ['want:', stepWant], ['top:', stepTop], ['land:', stepLand],
];

// 1手を、頭に合う関数で処理する。`list` は開いている一覧を読み、ほかはキーとして押す。
async function runStep(ctx, key, what) {
    const kind = STEP_KINDS.find(([head]) => key.startsWith(head));
    if (kind) return kind[1](ctx, key, what);
    if (key === 'list') return stepList(ctx, key, what);
    return stepPress(ctx, key, what);
}

// 一周の後に、遅かった要求と、作業用ディレクトリに残ったファイルを表示する。5秒を超えた要求は例外に数える。
async function reportEnd(ctx) {
    // 5秒の上限を、エンジン自身の記録（`note_slow`）で確かめる。`window.cian.call` は読み取り専用で、包んで測れないためである。
    // 5秒を超えたものは例外に数え、1秒から5秒のものは情報として表示する。
    const diag = await ctx.cdp.read('(async()=>{const r=await ask("diag",{});return r&&r.slow?r.slow:[]})()');
    if (Array.isArray(diag) && diag.length) {
        const over = diag.filter((x) => x.ms > 5000);
        const near = diag.filter((x) => x.ms <= 5000);
        if (near.length) {
            console.log(`  遅い要求  ${near.map((x) => `${x.method} ${x.ms}ms`).join('  ')}`);
        }
        for (const one of over) {
            ctx.crashes.push(`5秒の締切を超えた要求: ${one.method} ${one.ms}ms`);
        }
    }

    // 最後のキーで始まったコピーが終わるまで待ってから確かめる。
    await sleep(600);
    console.log(`\n最後の状態: ${(await ctx.cdp.read(LOOK)).status}`);
    console.log('作業用ディレクトリ:');
    for (const extra of ['from/展開先']) {
        const at = path.join(ctx.sand, ...extra.split('/'));
        if (fs.existsSync(at)) {
            console.log(`  ${extra}/  ${fs.readdirSync(at).sort().join('  ') || '(空)'}`);
        }
    }
    // 名前だけでなくバイト列を比べる。エディタは、開いたファイルを同じバイト列で書き戻す必要があるためである。
    const edited = path.join(ctx.sand, 'from', 'あ.txt');
    const raw = fs.readFileSync(edited);
    const head = [...raw.subarray(0, 12)].map((b) => b.toString(16).padStart(2, '0')).join(' ');
    console.log(`  あ.txt  ${raw.length} バイト  先頭: ${head}`);
    for (const dir of ['from', 'to']) {
        const at = path.join(ctx.sand, dir);
        const names = fs.readdirSync(at).sort().join('  ');
        console.log(`  ${dir}/  ${names || '(空)'}`);
    }
}

async function main() {
    const sand = makeSandbox();
    const round = chooseRound(sand);
    const { el, crashes } = launchElectron(sand);
    const ctx = { cdp: null, sand, crashes, bad: 0, unshot: 0 };
    let said = [];
    try {
        const cdp = await Cdp.open(await target());
        ctx.cdp = cdp;
        said = cdp.said;
        await cdp.send('Runtime.enable');
        await cdp.send('Log.enable');
        // CDP の `setFocusEmulationEnabled` で、ページにフォーカスがある状態にする。drive.js が起動するウィンドウは後ろにあるためである。
        // フォーカスが無いと `navigator.clipboard.writeText` が失敗する。設定できない CDP では報告せずに続ける。
        await cdp.send('Emulation.setFocusEmulationEnabled', { enabled: true }).catch(() => {});
        await cdp.send('Page.bringToFront').catch(() => {});
        await settle(cdp, sand);

        for (const [key, what] of round) await runStep(ctx, key, what);
        await reportEnd(ctx);
    } finally {
        el.kill();
        fs.rmSync(sand, { recursive: true, force: true });
    }

    if (crashes.length) {
        console.log('\n落ちた:');
        crashes.forEach((c) => console.log('  ' + c));
    }
    if (said.length) {
        console.log('\nページが言ったこと:');
        said.forEach((c) => console.log('  ' + c));
    }
    // 何も変えなかったキーは報告だけで、失敗にはしない。`,` を2回押すと元に戻るように、正しい動作の場合があるためである。
    console.log(`\n動かなかったキー ${ctx.bad} 件、例外 ${crashes.length} 件`
        + (ctx.unshot ? `、撮れなかった写真 ${ctx.unshot} 件` : ''));
    process.exit(crashes.length ? 1 : 0);
}

main().catch((e) => { console.error(e.message); process.exit(1); });
