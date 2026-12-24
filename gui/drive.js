// ウィンドウ版を起動して本物のキー入力を送り、画面の変化を読み取って確かめる（`node gui/drive.js [キー…]`）。
// Electron は、デバッグ用のポートを開けて起動する。操作には Node の WebSocket と CDP を使う。

const { spawn } = require('node:child_process');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');

// ポート番号は、実行のたびに pid から決める。固定すると、前の実行で残ったウィンドウに接続する場合がある。
// 接続したウィンドウが今回起動したものかは、`settle()` が作業用ディレクトリの名前で確かめる。
const PORT = 9200 + (process.pid % 300);
const ROOT = path.join(__dirname, '..');

// 手順に書くキーの名前を、CDP に渡す名前に変える表である。
const NAMED = {
    Esc: 'Escape', Enter: 'Enter', Tab: 'Tab', Space: ' ',
    Down: 'ArrowDown', Up: 'ArrowUp', Left: 'ArrowLeft', Right: 'ArrowRight',
    Bksp: 'Backspace', F5: 'F5',
    // ヘルプに書いてあるページ送り・行頭・行末のキーである。
    // 表に無い名前は送れないため、試せないキーになる。
    PgUp: 'PageUp', PgDn: 'PageDown', Home: 'Home', End: 'End',
    Del: 'Delete',
};

function parseKey(spec) {
    // `Mod` は OS ごとの修飾キーで、macOS では Cmd、Windows では Ctrl に変える。
    // Monaco も同じ規則で Ctrl+S を割り当てるため、macOS で Ctrl を送ると保存のキーが動作しない。
    spec = spec.replace(/^Mod\+/, process.platform === 'darwin' ? 'Meta+' : 'Ctrl+');
    // `+` は、キーと修飾キーの区切りの両方に使う。`Ctrl++` を区切りで分けるとキーが空になるため、最後の `+` を先に取り出す。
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

// キーの番号と、キーボード上の位置（code）の表である。CDP は、番号を省くと keyCode 0 を送る。
// Monaco は番号でキーの割り当てを探すため、番号が無いと Ctrl+S などが動作しない。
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
    // 記号のキーの番号である。cian は `e.key` を読むが、Monaco は番号を読むため、`]` や `,` を含む組み合わせに要る。
    const PUNCT = {
        ';': ['Semicolon', 186], '=': ['Equal', 187], ',': ['Comma', 188],
        '-': ['Minus', 189], '.': ['Period', 190], '/': ['Slash', 191],
        '`': ['Backquote', 192], '[': ['BracketLeft', 219], '\\': ['Backslash', 220],
        ']': ['BracketRight', 221], "'": ['Quote', 222],
        // Shift と一緒に入力する記号である。番号が無いと、ページに空の `key` が届く。
        '+': ['Equal', 187, true], ':': ['Semicolon', 186, true], '?': ['Slash', 191, true],
        '<': ['Comma', 188, true], '>': ['Period', 190, true], '~': ['Backquote', 192, true],
        '_': ['Minus', 189, true], '"': ['Quote', 222, true], '|': ['Backslash', 220, true],
    };
    const p = PUNCT[key];
    // 3つ目の要素は、Shift と一緒に入力する記号であることを示す。Shift を付けないと、Chromium が `+` の代わりに `=` を送る。
    if (p) return { code: p[0], windowsVirtualKeyCode: p[1], needsShift: !!p[2] };
    return {};
}

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

const argText = (a) => a.value ?? a.description ?? a.unserializableValue ?? JSON.stringify(a.preview ?? '');

// 文字列を Shift_JIS のバイト列にする。Node には Shift_JIS に変換する機能が無いため、変換表を引く。
function sjis(text) {
    const out = [];
    for (const ch of text) {
        const code = ch.codePointAt(0);
        if (code < 0x80) { out.push(code); continue; }
        const found = SJIS_TABLE.get(ch);
        if (found === undefined) throw new Error(`Shift_JIS で表せない文字です: ${ch}`);
        out.push(found >> 8, found & 0xff);
    }
    return Buffer.from(out);
}

// 2バイトの組み合わせをすべて復号し、文字から Shift_JIS のバイト列を引く表を作る。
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
        } catch { /* まだ起動していない */ }
        await sleep(250);
    }
    throw new Error(`ウィンドウ版が起動しません。15秒待ちましたが、デバッグ用のポート ${PORT} に接続できません`);
}

// 接続したウィンドウが、今回の作業用ディレクトリを表示するまで待つ。約8秒待っても表示しない場合は、エラーで終わる。
// 前の実行で残ったウィンドウに接続したまま、別のフォルダの内容を調べるのを防ぐためである。
async function settle(cdp, sand) {
    for (let i = 0; i < 40; i++) {
        // renderer/core.js を読み込む前は `state` が無く、例外になる。例外は「準備中」とみなして待ち続ける。
        let cwd = null;
        try {
            cwd = await cdp.read('state?.left?.cwd ?? null');
        } catch { /* ページを読み込んでいる途中である */ }
        if (cwd && cwd.endsWith(path.join(path.basename(sand), 'from'))) return;
        await sleep(200);
    }
    throw new Error('接続したウィンドウが、今回の作業用ディレクトリを表示しません。残っている Electron を終了してください');
}

class Cdp {
    constructor(ws) { this.ws = ws; this.id = 0; this.waiting = new Map(); this.said = []; }

    static async open(url) {
        const ws = new WebSocket(url);
        await new Promise((ok, no) => { ws.onopen = ok; ws.onerror = no; });
        const cdp = new Cdp(ws);
        ws.onmessage = (e) => {
            const msg = JSON.parse(e.data);
            // ページが出した警告とエラーを集める。Monaco の例外のような画面の中の失敗は、Electron の stderr に出ないためである。
            if (msg.method === 'Runtime.consoleAPICalled' && msg.params.type !== 'log') {
                cdp.said.push(`${msg.params.type}: ${msg.params.args.map(argText).join(' ')}`);
            }
            if (msg.method === 'Runtime.exceptionThrown') {
                cdp.said.push(`例外: ${msg.params.exceptionDetails.exception?.description
                    || msg.params.exceptionDetails.text}`);
            }
            if (msg.method === 'Log.entryAdded' && msg.params.entry.level === 'error') {
                // URL も表示する。「failed to load resource」だけでは、読めなかったファイルが分からないためである。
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

    // CDP の命令を送り、返事を待つ。ms ミリ秒を過ぎても返事が無い場合は、例外にする。
    // 上限が無いと、返事の無い命令が1つあるだけで、試験の全体が止まる。
    send(method, params = {}, ms = 30000) {
        const id = ++this.id;
        this.ws.send(JSON.stringify({ id, method, params }));
        return new Promise((ok, no) => {
            const bell = setTimeout(() => {
                this.waiting.delete(id);
                no(new Error(`CDP の ${method} の返事が ${ms} ミリ秒以内に来ません`));
            }, ms);
            this.waiting.set(id, {
                ok: (r) => { clearTimeout(bell); ok(r); },
                no: (e) => { clearTimeout(bell); no(e); },
            });
        });
    }

    async press(spec) {
        // `type:…` は文字列を1字ずつ入力し、`wait:1200` は指定したミリ秒だけ待つ。
        // エディタの初回の読み込みに約1秒かかるため、待つ手順が要る。
        if (spec.startsWith('wait:')) {
            await sleep(Number(spec.slice(5)));
            return;
        }
        if (spec.startsWith('type:')) {
            for (const ch of spec.slice(5)) await this.press(ch);
            return;
        }
        // `raw:{"key":"(","code":"Key(","vk":40,"text":"("}` は、送るキーの値をそのまま指定する。
        // 録画ツールが `(` を番号 40（↓）で送る場合のように、ほかのツールが送るキーを再現するために使う。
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
        // `jis:(` は、JIS キーボードの位置（code）で記号を入力する。`press` は US 配列の位置で送る。
        // 位置が違う記号だけを JIS の表に書く。`e.code` で判定する処理が、JIS でも動くかを確かめるために使う。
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
            // `.text` は「Uncaught」だけの場合があるため、例外の説明を優先して表示する。
            const d = r.exceptionDetails;
            throw new Error(d.exception?.description || d.exception?.value || d.text);
        }
        return r.result.value;
    }
}

// 画面の状態（状態行・開いているダイアログなど）を読む式である。キーを送る前後で比べ、画面が変わったかを調べる。
const LOOK = `({
    status: document.querySelector('#status')?.textContent?.trim() ?? '',
    sheet: document.querySelector('#find:not([hidden])') ? 'sheet' : null,
    // 確認のダイアログが最前面にあるかを調べる。hidden の属性だけでは、エディタの後ろに隠れていることが分からない。
    asking: (() => {
        const head = document.querySelector('#ask:not([hidden]) .head');
        if (!head) return null;
        const b = head.getBoundingClientRect();
        const at = document.elementFromPoint(b.left + b.width / 2, b.top + b.height / 2);
        return head.contains(at) || at === head ? head.textContent : '(ほかのパネルに隠れています)';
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
    // ビューアが開いているか、開く途中かを、DOM ではなく viewer の値で読む。F3 で開かない場合の原因を見分けるためである。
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

// 画面で `sel` に一致する最初の要素の、中央の座標を返す。一致する要素が無い場合は null を返す。
async function centreOf(cdp, sel) {
    return cdp.read(`(() => {
        const n = document.querySelector(${JSON.stringify(sel)});
        if (!n) return null;
        const b = n.getBoundingClientRect();
        return { x: Math.round(b.left + b.width / 2), y: Math.round(b.top + b.height / 2) };
    })()`);
}

// 作業用ディレクトリを作り、試験で開くファイルを置いて、パスを返す。
function makeSandbox() {
    // 実行のたびに新しい作業用ディレクトリを作る。試験はコピー・移動・削除のキーを送るため、利用者のフォルダでは実行できない。
    const sand = fs.mkdtempSync(path.join(os.tmpdir(), 'cian-drive-'));
    // `from` にはファイルだけを置く。`Space` でフォルダをマークすると貼り付けが断られ、画面が変わらない場合があるためである。
    fs.mkdirSync(path.join(sand, 'from'));
    fs.mkdirSync(path.join(sand, 'to'));
    // mermaid のプレビューを確かめるファイルを作る。
    fs.writeFileSync(path.join(sand, 'from', 'zu.md'),
        '# 図\n\n```mermaid\ngraph LR\n  A[開始] --> B{判定}\n  B -->|yes| C[実行]\n  B -->|no| D[終了]\n```\n\nおわり\n');
    // 対になる括弧へ移る `%` を確かめるファイルを作る。
    fs.writeFileSync(path.join(sand, 'from', 'k.rs'),
        'fn main() {\n    let x = (1 + 2);\n    println!("hi");\n}\n');
    // 16進エディタで開くファイルを作る。
    fs.writeFileSync(path.join(sand, 'from', 'z.bin'), Buffer.from('HELLO WORLD\u0000\u0001', 'latin1'));
    // `CIAN_DRIVE_BIG=2048`（MB）を指定した場合だけ、進捗バーの画像を撮るための大きなファイルを作る。
    // 初期設定で作ると、チェックサムや容量の計算に何十秒もかかる。
    if (process.env.CIAN_DRIVE_BIG) {
        const fd = fs.openSync(path.join(sand, 'from', 'big.bin'), 'w');
        fs.ftruncateSync(fd, (Number(process.env.CIAN_DRIVE_BIG) || 0) * 1024 * 1024);
        fs.closeSync(fd);
    }
    // 次の差分へ移る F7 を確かめるために、3か所だけ違う2つのファイルを作る。
    // 違いを離して置くのは、続いた違いが1つの差分にまとまり、移動したかを見分けられなくなるためである。
    {
        const base = Array.from({ length: 12 }, (_, i) => `line ${i + 1}`);
        fs.writeFileSync(path.join(sand, 'from', 'd1.txt'), `${base.join('\n')}\n`);
        const other = [...base];
        other[1] = 'line 2 CHANGED';
        other[5] = 'line 6 CHANGED';
        other[9] = 'line 10 CHANGED';
        // `to/` に置く名前は `d2.txt` にする。前半の手順が `from/` のファイルを `to/` へコピーするため、同じ名前では上書きされる。
        fs.writeFileSync(path.join(sand, 'to', 'd2.txt'), `${other.join('\n')}\n`);
    }
    // F3 で表示する画像のファイルを作る。
    fs.writeFileSync(path.join(sand, 'from', 'p.png'), Buffer.from(
        'iVBORw0KGgoAAAANSUhEUgAAAAgAAAAICAYAAADED76LAAAAHElEQVQoz2NgGAWjYBSMglEwCkbB'
        + 'KBgFo2AUjAIAB9wAAeEjBaEAAAAASUVORK5CYII=', 'base64'));
    for (const name of ['あ.txt', 'b.md', 'c.rs']) {
        // G と gg で移動できる長さのファイルを作る。1つは Shift_JIS にして、ビューアが文字コードを判別できるかを確かめる。
        // Markdown のファイルには、`:outline` で表示する見出しを入れる。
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

// `--values` で設定の欄に入れる値である。Lua の文字列に書くときに、エスケープの誤りで壊れやすい値を集めてある。
// 保存して読み直した値が、入力した値と同じかを確かめる。
const NASTY = [
    ['引用符', 'a"b'],
    ['バックスラッシュ', 'C:\\Users\\you\\x'],
    ['両方', 'a"\\b'],
    ['Lua のコメント', 'echo -- not a comment'],
    ['閉じ括弧', 'echo } , {'],
    ['長い文字列', 'echo [[x]]'],
    ['複数行', 'cd /var/log\ntail -f messages'],
    // 前後の空白は試さない。`to_lua` が前後の空白を取り除くのは、仕様のためである。
    // ['前後の空白', '  x  '],
    ['日本語と絵文字', '日本語 🙂 と混ぜる'],
    ['とても長い', 'x'.repeat(400)],
    ['タブ', 'a\tb'],
];

// `--commands` の手順を返す。コマンドの一覧にある名前を1つずつ実行し、例外が起きないことだけを確かめる。
// コマンドの動作は、端末版の `scripts/sweep.py` と、言葉を比べる `parity.py` で確かめる。
const LEAST_COMMANDS = 195;
const commandRound = () => {
    const src = screenSource();
    const names = new Set();
    for (const m of src.matchAll(/\{\s*name:\s*'([^']+)'([\s\S]*?)\},?\n/g)) {
        names.add(m[1]);
        const al = /alias:\s*\[([^\]]*)\]/.exec(m[2]);
        if (al) for (const a of al[1].matchAll(/'([^']+)'/g)) names.add(a[1]);
    }
    // コマンドの書き方が変わって名前を読み取れない場合に、手順が無いまま合格するのを防ぐ。
    if (names.size < LEAST_COMMANDS) {
        throw new Error(`画面のソースからコマンドを ${names.size} 個しか読み取れません（下限 ${LEAST_COMMANDS}）`);
    }
    // 実行しないコマンドである。ウィンドウが閉じるか、別のアプリや接続先のサーバーが要るため、drive.js では確かめられない。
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
        // 下書き（:new）は、未保存の内容を守るため、Esc を3回入力すると閉じる。ほかのコマンドは2回で閉じる。
        const closes = name === 'new' || name === 'scratch' ? 3 : 2;
        out.push([':', ''], [`type:${name}`, ''], ['Enter', `:${name}`], ['wait:350', ''],
                 ...Array.from({ length: closes }, () => ['Escape', '']));
    }
    return out;
};
// `--values` の手順を返す。設定画面の4つの欄に NASTY の値を1つずつ入れて保存し、読み直した値と比べる。
// 値が違う場合と、保存を断られた場合は、失敗に数える。
const valueRound = () => {
    const out = [[':', ''], ['type:settings', ''], ['Enter', ''], ['wait:1200', '']];
    for (const [name, value] of NASTY) {
        const v = JSON.stringify(value);
        out.push(['must:' + `(async () => {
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
            // ③ 文字列の設定の欄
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
            // エスケープされた文字列を、1字ずつ元に戻す。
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
            // エンジンが返す値の形は2種類ある。スニペットと SSH は元の値、設定の欄と AI は、引用符の付いた Lua の書き方のままである。
            // 元の値をもう一度戻すと、Windows のパスの区切りが消えるため、Lua の書き方のものだけを un() で戻す。
            const plain = (got) => got == null ? null : String(got);
            const cmp = (label, got, raw) => {
                const v = raw ? un(got) : plain(got);
                if (v !== one) { r.push(label + '=' + JSON.stringify(v)); }
            };
            cmp('スニペット', snip, false);
            cmp('SSH のメモ', host, false);
            cmp('設定の欄', opt, true);
            cmp('AI の欄', ai, true);
            if (refused) r.push('保存を断られました: ' + refused.slice(0, 70));
            return r.length ? r.join(' / ') : true;
        })()`, `${name}を保存し、読み直した値が同じ`]);
    }
    return out;
};

// `--ai` の手順を返す。mock の設定（`auth_mode = "mock"`）で、AI のコマンド生成を答えの表示まで確かめる。
// 実行は `CIAN_CONFIG_DIR=<mock の設定> node gui/drive.js --ai` である。
const aiRound = () => [
    ['J', 'シェルへ'], ['wait:1200', ''],
    ['read:(()=>{const r=aiRows().find((x)=>x.value===":aicmd");if(!r)return "メニューに行がありません";r.run();return "ダイアログの表示="+(!el.ask.hidden)})()', 'やりたいことを入力するダイアログを開く'],
    ['want:!el.ask.hidden', 'ダイアログが開いている'],
    ['type:ファイルの一覧を出す', ''], ['Enter', 'AI に問い合わせる'], ['wait:5000', ''],
    ['want:!!document.querySelector("#confirm:not([hidden]), #ask:not([hidden])")', '確認のパネルが出る'],
    ['want:/[Mm]ock/.test(document.body.textContent)', 'mock の答えがパネルに表示されている'],
    ['Enter', 'コマンドをプロンプトに入れる'], ['wait:2500', ''],
    ['want:/実行はしていません|nothing has run/.test(document.querySelector("#status").textContent)', '実行していないことを状態行に表示する'],
    ['want:/[Mm]ock/.test((document.querySelector("#s-panes .sgrid.on")||document.querySelector("#s-panes .sgrid")).textContent)', '答えがシェルのプロンプトに入っている'],
];

// `--ai-real` の手順を返す。実際の AI のモデルに質問する。設定は `~/.cache/cian-cli` か `~/.cache/cian-ollama` を渡す。
// 答えが、入力した説明の繰り返しでないことも確かめるため、mock の設定で実行すると失敗する。
const prompt = () => '(document.querySelector("#s-panes .sgrid.on")'
    + ' || document.querySelector("#s-panes .sgrid")).textContent';
const aiRealRound = () => [
    ['J', 'シェルへ'], ['wait:1200', ''],
    ['read:(()=>{const r=aiRows().find((x)=>x.value===":aicmd");if(!r)return "メニューに行がありません";r.run();return "ダイアログの表示="+(!el.ask.hidden)})()', 'やりたいことを入力するダイアログを開く'],
    ['want:!el.ask.hidden', 'ダイアログが開いている'],
    ['type:ファイルの一覧を出す', ''], ['Enter', 'AI に問い合わせる'], ['wait:90000', ''],
    ['want:!!document.querySelector("#confirm:not([hidden]), #ask:not([hidden])")', '確認のパネルが出る'],
    ['read:(()=>{const c=document.querySelector("#confirm:not([hidden]), #ask:not([hidden])");return "パネルの文字: "+(c?c.textContent.trim().slice(0,160):"ありません")})()', ''],
    ['Enter', 'コマンドをプロンプトに入れる'], ['wait:2500', ''],
    ['want:/実行はしていません|nothing has run/.test(document.querySelector("#status").textContent)', '実行していないことを状態行に表示する'],
    [`read:'プロンプトの文字: ' + ${prompt()}.trim().slice(-140)`, ''],
    [`want:(()=>{const t=${prompt()};return /[A-Za-z]/.test(t) && !/mock/i.test(t) && !t.includes('ファイルの一覧を出す')})()`, 'AI の答えが入っている（入力した説明の繰り返しではない）'],
];

// `--hash` の手順を返す。チェックサムの結果が `hash` の通知で届き、パネルに表示されることを確かめる。
// エンジンは計算を裏で行う。画面に通知の処理が無いと、パネルが空のまま開く。
const sheet = () => '(report.rows[0] || {})';
const hashRound = () => [
    // カーソルが `z.bin` にあることを確かめてから計算する。別のファイルのチェックサムを確かめないためである。
    [`read:(()=>{const p=state[state.focus];const i=p.entries.findIndex((e)=>e.name==="z.bin");`
        + `if(i<0)return "z.bin が一覧にありません";jumpTo(i);`
        + `return "カーソル="+p.entries[p.cursor].name;})()`, 'カーソルを z.bin の行へ'],
    [`want:(state[state.focus].entries[state[state.focus].cursor] || {}).name === 'z.bin'`,
        'カーソルが z.bin の行にある'],
    ['read:(()=>{cmdHash("");return "計算を始めました";})()', ':hash'],
    ['wait:4000', ''],
    ['top:#report', '結果のパネルが最前面にある'],
    [`read:'先頭の行: ' + JSON.stringify(${sheet()})`, ''],
    [`want:${sheet()}.label === 'z.bin'`, 'カーソルの行のファイルを計算している'],
    [`want:/^[0-9a-f]{64}$/.test(String(${sheet()}.sub || ''))`,
        '計算した sha256 が表示されている'],
    ['want:/チェックサム 1 件|1 checksums/.test(document.querySelector("#status").textContent)',
        '状態行が「計算中」から結果の件数に変わる'],
    ['Esc', '閉じる'],
];


// 引数の無い試験のうち、並び替え・トグル・メニュー・サーバーのペインの枠を確かめる手順を返す。
function roundMenusAndToggles(sand) {
    return [
        [',', 'ソート'], [',', 'ソートもう一度'],
        // トグルの1行目は、両前端とも「隠しファイル」である（端末版の `toggle_rows` の順）。
        ['T', 'トグルを開く'], ['Enter', '隠しファイルを切り替える'], ['Esc', '閉じる'],
        // マウスが8番目の行の上にある状態でメニューを開き直し、カーソルが1番目にあることを確かめる。
        // 開いた直後に `mouseenter` でカーソルが動くと、Enter で別の行を切り替える（renderer/menus.js の `openMenu`）。
        ['T', ''], ['wait:300', ''], ['hover:#find-hits > :nth-child(8)', 'マウスを8番目の行へ'],
        ['Esc', ''], ['wait:300', ''], ['T', 'マウスを動かさずに開き直す'], ['wait:300', ''],
        ['want:menu.at === 0', '開いた直後のカーソルは1番目の行にある'],
        ['Esc', ''], ['wait:300', ''],
        // 配色を変えると、ウィンドウの枠の色も変わることを確かめる。タイトルバーは OS が描くため、CSS では変えられない。
        ['read:\'枠の色を OS に伝える関数がある: \' + (window.cian && typeof window.cian.frame === \'function\')', ''],
        // init.lua に書いた値が、画面まで届いているかを確かめる。CIAN_CONFIG_DIR を指定した場合は、値を書かないため確かめない。
        ['read:\'init.lua の notify_min_secs: \' + (notifyAfterMs / 1000)', ''],
        ...(process.env.CIAN_CONFIG_DIR ? [] : [['want:notifyAfterMs === 7000', 'init.lua の値が画面に届いている']]),
        ['read:(()=>{setLook(1, false);return \'配色を陰翳にしました\';})()', ''], ['wait:500', ''],
        ['read:\'陰翳の ground=\' + getComputedStyle(document.documentElement).getPropertyValue(\'--bg\').trim()', ''],
        ['read:(async()=>\'OS に伝えた: \' + await tellFrame())()', ''],
        ['read:(()=>{setPalette(\'dracula\', false);return \'配色を dracula にしました\';})()', ''], ['wait:500', ''],
        ['read:\'dracula の ground=\' + getComputedStyle(document.documentElement).getPropertyValue(\'--bg\').trim()', ''],
        ['read:(()=>{setLook(0, false);return \'配色を白磁に戻しました\';})()', ''], ['wait:400', ''],
        ['read:\'戻した ground=\' + getComputedStyle(document.documentElement).getPropertyValue(\'--bg\').trim()', ''],
        ['read:(async()=>\'OS に伝えた: \' + await tellFrame())()', ''],
        // IME が文字を変換している間も、移動のキーが動作することを確かめる。ウィンドウ版は、物理キーの位置で判定する。
        ['ime:j', 'IME の変換中でも下へ移る'], ['ime:k', 'IME の変換中でも上へ移る'],
        // 一覧のキー表を画像に残す。インデントや列のずれは、画像でしか確かめられない。
        ['?', 'ヘルプを開く'], ['wait:500', ''], ['shot:help-list@#find', '一覧のキー表'],
        ['Esc', '閉じる'],

        // サーバーを表示しているペインの枠が、アクティブな場合もカーマインの色であることを確かめる。端末版と同じ表示である。
        ['read:(()=>{document.querySelector(".pane.active").classList.add("remote");return "サーバーのペインの表示にしました"})()', ''],
        ['want:getComputedStyle(document.querySelector(".pane.active"),"::after").borderTopColor.replace(/\\s/g,"") === getComputedStyle(document.documentElement).getPropertyValue("--m-remote").replace(/\\s/g,"")', 'サーバーのペインの枠はカーマインの色'],
        ['read:(()=>{document.querySelector(".pane.active").classList.remove("remote");return "元の表示に戻しました"})()', ''],
        // ペインの内側に描く outline が、アクティブなペインの枠（3px）と重ならないことを、`outline-offset` の値で確かめる。
        // リモートの枠は、アクティブかどうかに関わらず 3px で描く。
        ['want:(()=>{const band=(n)=>{n.classList.add("remote");const cs=getComputedStyle(n),af=getComputedStyle(n,"::after");const o=cs.outlineStyle==="none"?0:parseFloat(cs.outlineWidth)||0;const f=parseFloat(af.borderTopWidth)||0;n.classList.remove("remote");return Math.max(o,f);};return band(document.querySelector(".pane.active"))===3&&band(document.querySelector(".pane:not(.active)"))===3;})()', 'サーバーのペインの枠は、アクティブかどうかに関わらず 3px'],
        ['want:["remote","dropping"].every((c)=>{const p=document.querySelector(".pane.active");p.classList.add(c);const cs=getComputedStyle(p),af=getComputedStyle(p,"::after");const off=Math.abs(parseFloat(cs.outlineOffset)||0),w=parseFloat(af.borderTopWidth)||0;const ok=cs.outlineStyle==="none"||off>=w;p.classList.remove(c);return ok;})', '内側の outline が、アクティブなペインの枠と重ならない'],
        // サーバーを表示しているペインの上部に、`pane.cwd` ではなくサーバーのパスが出ることを確かめる。
        // 失敗を検知できるかは、renderer/core.js の `where` を `pane.cwd` に戻して確かめられる。
        ['want:(()=>{const p=state[state.focus];const keep=[p.remote,p.remote_path];p.remote="tak@sakura";p.remote_path="/var/opt/todoke";draw(state.focus);const t=document.querySelector(".pane.active .crumb .path").textContent;p.remote=keep[0];p.remote_path=keep[1];draw(state.focus);return t.includes("tak@sakura:/var/opt/todoke")&&!t.includes(p.cwd);})()', 'サーバーのペインの上部に、サーバーのパスが出る'],

        // 右クリックのメニューの AI ▸「説明からコマンド生成」で、入力のダイアログが開くことを確かめる。
        // 失敗を検知できるかは、renderer/menus.js の該当する行を `run: () => cmdAiCmd('')` に戻して確かめられる。
        ['want:(()=>{const keep=[term.on,term.focused];term.on=true;term.focused=true;const r=aiRows().find((x)=>x.value===":aicmd");term.on=keep[0];term.focused=keep[1];if(!r)return "メニューに行がありません";r.run();const head=el.ask.querySelector(".head").textContent;return !el.ask.hidden&&head.length>0&&!head.includes(":aicmd")})()', 'AI のコマンド生成で、やりたいことの入力欄が開く'],
        ['Esc', '入力のダイアログを閉じる'],
    ];
}

// 引数の無い試験のうち、シェルの状態の表示・アクティブでないパネルの濃さ・シェルからのコピー・AI の会話パネルを確かめる手順を返す。
function roundShellAndPanels(sand) {
    return [

        // シェルの状態（記録中・シンクロ入力）を示す上の線が、アクティブな枠とは別の border で描かれていることを、太さで確かめる。
        ['want:(()=>{el.shell.classList.add("logging");const w=parseFloat(getComputedStyle(el.shell).borderTopWidth)||0;el.shell.classList.remove("logging");return w>0;})()', '記録中を示す上の線が表示される'],

        // キーの入力先でないパネル（一覧とシェル）が、`--off-tone` の濃さで表示されることを確かめる。
        // 目で見た判断は誤りやすいため、計算後の opacity の値で比べる。
        ['want:(()=>{const t=getComputedStyle(document.documentElement).getPropertyValue("--off-tone").trim();const off=parseFloat(t);return off>0 && off<0.7;})()', 'アクティブでないパネルの濃さが --off-tone に設定されている'],
        ['want:(()=>{const off=parseFloat(getComputedStyle(document.documentElement).getPropertyValue("--off-tone"));const rows=(p)=>parseFloat(getComputedStyle(p.querySelector(".rows")).opacity);return rows(document.querySelector(".pane:not(.active)"))===off && rows(document.querySelector(".pane.active"))===1;})()', 'アクティブでない一覧だけが薄くなる'],
        // 起動した直後の、シェルパネルが開いていて、キーの入力先が一覧にある状態で確かめる。
        ['want:(()=>{const off=parseFloat(getComputedStyle(document.documentElement).getPropertyValue("--off-tone"));return !el.shell.classList.contains("on") && parseFloat(getComputedStyle(document.getElementById("s-panes")).opacity)===off;})()', 'キーの入力先でないシェルも同じ濃さになる'],
        // カーソルの行のファイルを表示するプレビューは、キーの入力先でなくても薄くしないことを確かめる。
        ['want:(()=>{const v=document.getElementById("s-preview");const was=v.hidden;v.hidden=false;const o=parseFloat(getComputedStyle(v).opacity);v.hidden=was;return o===1;})()', 'カーソルの行のプレビューは薄くならない'],
        ['Shift+J', 'シェルへ'], ['wait:700', ''],
        ['want:parseFloat(getComputedStyle(document.getElementById("s-panes")).opacity) === 1', 'キーの入力先になったシェルは、元の濃さに戻る'],
        // シェルにキーを入力している間は、2つの一覧の両方が薄くなることを確かめる。`.active` は、シェルに移っても片方の一覧に残る。
        ['want:(()=>{const off=parseFloat(getComputedStyle(document.documentElement).getPropertyValue("--off-tone"));return [el.left,el.right].every((p)=>parseFloat(getComputedStyle(p.querySelector(".rows")).opacity)===off);})()', 'シェルに入力している間は、2つの一覧が両方とも薄くなる'],

        // シェルに出した 600 字の1行をコピーすると、画面の幅で改行されずに1行のまま取れることを確かめる。
        // 合計の字数は改行で分かれても変わらないため、続いている長さを調べる。
        ['type:python3 -c "print(\'A\'*600)"', '600 字の1行を出力する'], ['Enter', ''], ['wait:2500', ''],
        ['read:(async()=>{const g=document.querySelector("#s-panes .sgrid.on")||document.querySelector("#s-panes .sgrid");const sel=window.getSelection();const r=document.createRange();r.selectNodeContents(g);sel.removeAllRanges();sel.addRange(r);shellCopy();await new Promise(x=>setTimeout(x,400));window.__COPIED=await navigator.clipboard.readText();sel.removeAllRanges();return "コピーした文字数: "+window.__COPIED.length;})()', ''],
        ['want:Math.max(...(window.__COPIED.match(/A+/g)||[0]).map((s)=>s.length)) === 600', '画面で折り返した1行を、1行のままコピーする'],
        ['want:window.__COPIED.split(String.fromCharCode(10)).every((l)=>{const c=l.charCodeAt(l.length-1);return c!==32&&c!==9;})', '行末の空白はコピーしない'],
        ['Esc', 'ファイルへ戻る'], ['wait:500', ''],

        // AI を設定していなくても、AI の会話パネルが最前面に開くことを、`elementFromPoint` で確かめる。
        // `report.on` だけでは、エディタの後ろに隠れていることが分からない。
        [':', 'コマンド'], ['type:ai', ''], ['Enter', '会話を開く'], ['wait:500', ''],
        ['read:\'会話のパネル: \' + chat.on + \' / 見えている: \' + !document.getElementById(\'chat\').hidden', ''],
        ['top:#chat', '最前面にあるか'],
        ['shot:ai-chat@#chat', 'AI の会話パネル'],
        ['Escape', '閉じる'], ['wait:300', ''],
        ['read:\'閉じたら一覧に戻る: \' + (!chat.on && (state.left.entries||[]).length > 0)', ''],
    ];
}

// 引数の無い試験のうち、マークとコピーの操作、エディタを開いて保存する操作を確かめる手順を返す。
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
        // 一覧で動かしたカーソルの位置が、F3 を入力したときにエンジンへ届くことを確かめる。`d1.txt` の行へ移り、続けて F3 を入力する。
        ['Tab', '左へ'],
        // F3 を入力する前に、マークを外す。マークがあると、カーソルの行ではなく、マークしたファイルがすべて開く。
        ['read:(async()=>{const p=await ask(\'unmarkall\',{pane:state.focus});if(p){state[state.focus]=p;draw(state.focus);}return \'マークを外した\';})()', ''],
        ['read:\'マーク: \' + (state[state.focus].marked||0)', ''],
        ['land:d1.txt', 'd1.txt の行へ'],
        ['F3', 'F3 で開く'], ['wait:2500', ''],
        ['read:\'F3: on=\' + viewer.on + \' name=\' + (viewer.name||\'?\')', ''],
        ['Esc', ''], ['Esc', ''], ['Esc', ''], ['wait:600', ''],
        // 次は `Enter` で開く。F3 で開く操作は、上の `land:d1.txt` の手順で確かめてある。
        ['land:c.rs', 'c.rs の行へ'], ['Enter', 'ファイルを読む'], ['wait:3000', ''],
        ['top:#view', 'エディタが最前面'],
        // `?` のキー一覧が、エディタの上に表示されることを確かめる。
        ['?', 'キー一覧'], ['wait:600', ''], ['top:#report', '一覧が最前面'],
        ['shot:help-editor@#report', 'エディタのキー表'],
        ['Esc', 'ファイルへ戻る'], ['wait:400', ''],
        // 初期設定は vim のキー操作のため、挿入モードに入ってから入力する。ノーマルモードでは文字が入らず、保存を確かめられない。
        ['i', '挿入モードへ'], ['type:XX', '打つ'], ['Esc', 'ノーマルへ'],
        ['Mod+s', '保存'], ['wait:900', ''],
        ['Esc', ''], ['Esc', ''], ['Esc', '3回で閉じる'],
    ];
}

// 引数の無い試験のうち、ペインの場所に収めたビューアを確かめる手順を返す。
function roundDockedPanels(sand) {
    return [

        // ビューアが、開いた側のペインの場所に収まり、キーの入力先を一覧と切り替えられることを確かめる（端末版の `viewer_dock`）。
        // 前の手順の設定に左右されないよう、表示を二画面にし、左のペインから開く。
        ['read:(() => { setView("classic", false); focusPane("left"); return "二画面・左から開く"; })()', ''],
        ['land:c.rs', 'c.rs の行へ'], ['Enter', '読む'], ['wait:3000', ''],
        ['want:el.view.parentElement.id === "panes"', 'ビューアがペインの場所に収まる'],
        ['want:el.work.dataset.dock === "left"', '開いた側のペインに収まる'],
        ['want:Math.round(el.view.getBoundingClientRect().left) === Math.round(el.panes.getBoundingClientRect().left)', 'ビューアが左の端にある'],
        ['want:el.right.getBoundingClientRect().left > el.view.getBoundingClientRect().left', '右の一覧は残る'],
        ['want:getComputedStyle(el.shell).display !== "none"', 'シェルパネルも残る'],
        ['top:#view', 'パネルが最前面'],
        ['want:viewerHasKeys() === true', 'キーの入力先はビューア'],
        ['F12', 'ウィンドウいっぱいに'], ['wait:700', ''],
        ['want:getComputedStyle(el.right).display === "none"', '広げると一覧が隠れる'],
        ['want:getComputedStyle(el.shell).display === "none"', 'シェルパネルも隠れる'],
        ['want:el.view.getBoundingClientRect().width > el.panes.getBoundingClientRect().width - 8', 'ビューアがウィンドウの幅いっぱいになる'],
        ['F12', '戻す'], ['wait:700', ''],
        ['want:getComputedStyle(el.shell).display !== "none"', '3つのパネルに戻る'],
        ['Shift+l', '右の一覧へ'], ['wait:500', ''],
        ['want:state.focus === "right" && viewerHasKeys() === false', 'キーの入力先は一覧'],
        ['want:!el.view.contains(document.activeElement)', 'エディタからフォーカスが外れる'],
        ['want:getComputedStyle(el.view).display !== "none"', 'ビューアは表示されたまま'],
        // `j` でカーソルが動いたことだけを確かめる。前の手順で一覧の並びが変わるため、次の行の名前は決めない。
        ['land:b.md', '右の一覧で b.md へ'], ['j', '一覧を下へ'],
        ['want:state.right.entries[state.right.cursor].name !== "b.md"', 'j で一覧のカーソルが動く'],
        ['Tab', 'ビューアへ移る'], ['wait:500', ''],
        ['want:state.focus === "left" && viewerHasKeys() === true', 'キーの入力先がビューアになる'],
        ['want:el.view.contains(document.activeElement)', 'エディタにフォーカスが戻る'],
        ['Shift+j', 'シェルへ'], ['wait:700', ''],
        ['want:term.focused === true && viewerHasKeys() === false', 'キーの入力先がシェルになる'],
        ['Esc', 'ファイルへ'], ['wait:500', ''],
        // 挿入モードのままマウスで一覧へ移り、一覧で入力した文字がエディタに入らないことを確かめる。
        // 挿入モードに入った直後は、Monaco の準備が終わるまで待つ。待たないと、文字が入らない場合がある。
        ['i', '挿入へ'], ['wait:400', ''], ['type:AA', '打つ'], ['wait:300', ''],
        ['click:[data-pane="right"] .rows .row', '一覧をクリック'], ['wait:500', ''],
        ['want:state.focus === "right" && viewerHasKeys() === false', 'クリックした一覧がキーの入力先になる'],
        ['type:;;', '一覧で入力する'], ['wait:400', ''],
        ['want:viewer.ed.getValue().indexOf(";;") === -1', '一覧で入力した文字は、エディタに入らない'],
        ['click:#view .view-line', 'ビューアをクリック'], ['wait:500', ''],
        ['want:state.focus === "left" && viewerHasKeys() === true', 'クリックしたビューアがキーの入力先になる'],
        ['Esc', 'ノーマルへ'], ['u', '入力した文字を取り消す'], ['wait:500', ''],
        ['want:viewer.ed.getValue().indexOf("AA") === -1', '入力した文字が残っていない'],
        ['Esc', ''], ['Esc', ''], ['Esc', '3回で閉じる'], ['wait:800', ''],
        ['want:el.view.parentElement.id !== "panes"', '閉じたら元の場所へ戻る'],
        ['want:getComputedStyle(el.left).display !== "none" && getComputedStyle(el.right).display !== "none"', '両方の一覧が戻る'],
    ];
}

// 引数の無い試験のうち、移動・マーク・表示・検索のキーを確かめる手順を返す。
function roundKeysMoveAndFind(sand) {
    return [

        // 次の手順からは、ヘルプに書いたキーを1つずつ入力する（`keycover.py` が、入力したキーの割合を数える）。
        // `Ctrl+Enter` は、ファイルの行では外部のアプリが起動するため、フォルダの行だけで入力する。

        // 移動のキー
        ['Shift+D', '10行下'], ['Shift+U', '10行上'],
        ['PgDn', '1ページ下'], ['PgUp', '1ページ上'], ['Shift+PgUp', 'シェルの巻き戻し'],
        ['y', 'やり直し（別名）'], ['wait:400', ''],
        ['Shift+S', 'SSH ピッカー'], ['wait:900', ''], ['Esc', ''], ['wait:400', ''],
        ['Ctrl+n', '次の行'], ['Ctrl+p', '前の行'],
        // 前の手順で開いたパネルを閉じ、作業用ディレクトリの最上位へ移る。
        // 始める場所を決めておかないと、前の手順によって結果が変わる。
        ['Esc', '前の手順で開いたパネルを閉じる'], ['wait:500', ''],
        ['Bksp', '親へ'], ['wait:900', ''],
        ['read:\'親 → \' + state[state.focus].cwd.split(/[\\\\/]/).pop()', ''],
        ['Alt+Left', '履歴を戻る'], ['wait:900', ''],
        ['read:\'Alt+← → \' + state[state.focus].cwd.split(/[\\\\/]/).pop()', ''],
        ['Alt+Right', '進む'], ['wait:900', ''],
        ['read:\'Alt+→ → \' + state[state.focus].cwd.split(/[\\\\/]/).pop()', ''],
                ['Shift+L', '右ペインへ'], ['Shift+H', '左ペインへ'],
        ['b', 'ブランチ表示'], ['wait:900', ''], ['b', '戻る'], ['wait:600', ''],

        // マークとクリップボードのキー。貼り付けは、`roundAfterCopy` の手順で確かめる。
        ['Ctrl+a', '全マーク'], ['Shift+Space', 'マークして上へ'],
        ['Shift+P', 'ファイルをクリップボードへ'], ['wait:400', ''],
        ['Ctrl+x', '切り取り'], ['wait:400', ''],
        ['Ctrl+a', '全マーク'], ['Ctrl+a', '解除'],

        // 文字の大きさと、パネルの広さを変えるキー
        ['Ctrl+=', '文字を大きく'], ['Ctrl+-', '小さく'], ['Ctrl+0', '戻す'],
        ['F12', 'ズーム'], ['wait:400', ''], ['F12', '戻す'], ['wait:400', ''],
        ['F11', '全画面'], ['wait:800', ''], ['F11', '戻す'], ['wait:800', ''],

        // 名前で検索する。作業用ディレクトリに `.rs` のファイルがあるため、1件以上見つかり、結果のパネルが開く。
        ['Shift+F', '名前で探す'], ['wait:600', ''],
        ['type:.rs'], ['Enter', ''], ['wait:4000', ''],
        ['read:\'名前で探す → \' + (report.rows||[]).length + \' 件\'', ''],
        ['top:#report', '結果が最前面'], ['Esc', '閉じる'], ['wait:400', ''],
        ['Ctrl+g', 'grep（別名）'], ['wait:500', ''], ['Esc', ''], ['wait:300', ''],
        // grep の入力欄の見出しと、欄の幅を表示する。
        ['Ctrl+f', 'grep'], ['wait:500', ''],
        ['read:\'見出し: \' + document.querySelector(\'#ask .head\').textContent', ''],
        ['read:\'欄の幅: \' + Math.round(document.querySelector(\'#ask .field\').getBoundingClientRect().width) + \'px\'', ''],
        ['shot:ask-grep@#ask .sheet', '入力シート'],
        ['type:行目'], ['Enter', ''], ['wait:1800', ''],
        ['top:#report', '結果が最前面'], ['Esc', '閉じる'], ['wait:400', ''],
        // 接続できない相手（ポート 1）を指定しても、ウィンドウが止まらず、理由が状態行に出ることを確かめる。
        // サーバーに接続できる場合の動作は、`scripts/remote.py` で確かめる。
        ['read:(async()=>{const r=await connectThrough(state.focus,"x@127.0.0.1",'
            + '{pane:state.focus,user:"x",host:"127.0.0.1",port:1,path:".",password:"x"});'
            + 'return "接続できない相手の結果: "+JSON.stringify(r);})()', '接続できない相手を指定する'],
        ['want:connectWaiting === null', '接続を待つ状態が残らない'],
        ['want:!state[state.focus].remote', 'ペインはサーバーの表示に変わらない'],
        ['want:/127\.0\.0\.1|接続|connect/.test(document.querySelector("#status").textContent)', '接続できない理由が状態行に出る'],

        ['C', 'コマンドパレット'], ['wait:600', ''], ['Esc', ''], ['wait:300', ''],
        ['Ctrl+Shift+P', 'コマンドパレット（別のキー）'], ['wait:600', ''], ['Esc', ''], ['wait:300', ''],
        ['Ctrl+,', 'コマンドパレット（3つ目のキー）'], ['wait:600', ''], ['Esc', ''], ['wait:300', ''],
    ];
}

// 引数の無い試験のうち、タブ・シェル・エディタのキーを確かめる手順を返す。
function roundKeysTabsShellEditor(sand) {
    return [

        // タブのキー
        ['F9', '新規タブ'], ['wait:400', ''], ['Enter', '確認'], ['wait:700', ''],
        ['F2', '次のタブ'], ['wait:400', ''], ['F1', '前のタブ'], ['wait:400', ''],
        ['w', 'タブを閉じる'], ['wait:600', ''],

        // フォルダの行で入力する。ファイルの行では、外部のアプリが起動する。
        ['land:from', 'ディレクトリへ'], ['Ctrl+Enter', '反対ペインで開く'], ['wait:800', ''],

        // シェルのキー
        ['Shift+J', 'シェルへ'], ['wait:1200', ''],
        // シェルを分割する前に、パネルの境界が上下左右に動くことを確かめる。分割した後は、分割の境界が動く。
        ['read:(()=>{window.__lay={...layout};return "境界の前: main="+layout.main+" panes="+layout.panes;})()', ''],
        ['Ctrl+Shift+ArrowUp', 'シェルを広げる'], ['wait:500', ''],
        ['Ctrl+Shift+ArrowRight', '左ペインを広げる'], ['wait:500', ''],
        ['read:"境界の後: main="+layout.main+" panes="+layout.panes', ''],
        ['want:layout.main < window.__lay.main && layout.panes > window.__lay.panes', 'シェルと左のペインが広がる'],
        ['Ctrl+Shift+ArrowDown', '戻す'], ['wait:500', ''],
        ['Ctrl+Shift+ArrowLeft', '戻す'], ['wait:500', ''],
        ['want:layout.main === window.__lay.main && layout.panes === window.__lay.panes', '逆向きのキーで、境界が元の位置に戻る'],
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

        // エディタを確かめるために、`from` のフォルダに入る。`l` はアーカイブの中でだけ使えるため、`Enter` で入る。
        ['land:from', 'from へ'], ['Enter', '入る'], ['wait:900', ''],
        // 見出しの多い `b.md` を開く。見出しが1つだけの `zu.md` では、`Mod+]` が動かない場合と、
        // 移る先が無い場合を区別できない。
        ['land:b.md', 'md へ'], ['Enter', '開く'], ['wait:3000', ''],
        ['top:#view', 'エディタが最前面'],
        ['Ctrl+e', 'プレビュー'], ['wait:1200', ''],
        ['Ctrl+e', 'ソースへ'], ['wait:800', ''],
        // 開いているファイルをシェルの `date` で書き換え、cian で保存しようとすると、上書きせずに断ることを確かめる。
        ['read:(async()=>{await window.cian.call("shellinput",{text:"date > "+viewer.path+"\\n"});return "シェルからファイルを書き換えました";})()', ''],
        ['wait:1800', ''],
        ['read:(async()=>{const r=await window.cian.call(\'save\',{lines:[\'こちらの編集\']});window.__save=r;return \'保存 → \'+(r.conflict?\'断られました: \'+r.conflict:\'断られずに上書きしました\');})()', ''],
        ['must:!!window.__save.conflict', '外から書き換えられたファイルへの保存を断る'],
        // 1行を足し、保存前の変更を示す行の左の印の数を表示する。
        ['read:(()=>{const p=viewer.ed.getPosition();viewer.ed.executeEdits(\'t\',[{range:new monaco.Range(1,1,1,1),text:\'GUTTER TEST\\n\'}]);return \'1行を足しました\';})()', ''],
        ['wait:1200', ''],
        ['read:\'変更を示す行の左の印: \' + document.querySelectorAll(\'.gut-new, .gut-changed\').length + \' 個\'', ''],
        ['shot:gutter@#view', '変更を示す行の左の印'],
        ['read:(()=>{viewer.ed.trigger(\'t\',\'undo\');return \'取り消しました\';})()', ''], ['wait:900', ''],
        // 見出しの移動は `Mod+` で送る。Monaco の `KeyMod.CtrlCmd` は、Windows では Ctrl、macOS では Cmd である。
        ['Mod+]', '次の見出し'], ['wait:400', ''],
        ['read:\'次の見出しの行: \' + viewer.ed.getPosition().lineNumber', ''],
        ['Mod+[', '前の見出し'], ['wait:400', ''],
        ['Mod+Shift+o', 'アウトライン'], ['wait:1200', ''],
        ['read:\'アウトライン \' + report.rows.length + \' 行\'', ''],
        ['top:#report', '最前面'], ['Esc', ''], ['wait:400', ''],
        ['Mod+Shift+b', 'blame'], ['wait:1200', ''],
        ['Shift+Enter', 'エディタのメニュー'], ['wait:600', ''], ['Esc', ''], ['wait:400', ''],
        ['u', '変更を取り消す'], ['wait:200', ''],
        ['Esc', ''], ['Esc', ''], ['Esc', '閉じる'], ['wait:600', ''],
    ];
}

// 引数の無い試験のうち、エディタの `:%!cmd` と、タグの中身を選ぶ操作を確かめる手順を返す。
function roundEditorFilter(sand) {
    return [

        // `:%!cmd` で、エディタの内容をコマンドに渡し、出力で置き換えられることを確かめる。
        // 結果はファイルの内容に左右されない `wc -l` で調べ、状態行は、どの言語でも同じコマンド名と `%!` で調べる。
        ['land:d1.txt', 'd1.txt の行へ'], ['Enter', '開く'], ['wait:3000', ''],
        ['read:(()=>{window.__f=viewer.ed.getValue();return "元 "+window.__f.split("\\n").length+" 行の内容を記録しました";})()', ''],
        ['Esc', 'ノーマルへ'],
        ['type::%!wc -l', ':%!wc -l'], ['Enter', '流す'], ['wait:2500', ''],
        ['want:viewer.ed.getValue().trim() === String(window.__f.split("\\n").length)', '% で、ファイル全体をコマンドに渡す'],
        ['type:u', 'u で取り消す'], ['wait:900', ''],
        ['want:viewer.ed.getValue() === window.__f', 'u の1回で、元の内容に戻る'],

        // `.` はカーソル行だけを対象にする。2行目だけが大文字になり、他の行が変わらないことを確かめる。
        ['read:(()=>{viewer.ed.setPosition({lineNumber:2,column:1});return "カーソルを2行目へ";})()', ''],
        ['type::.!tr a-z A-Z', ':.!tr a-z A-Z'], ['Enter', '流す'], ['wait:2500', ''],
        ['want:(()=>{const a=window.__f.split("\\n"),b=viewer.ed.getValue().split("\\n");return a.length===b.length&&b.every((l,i)=>i===1?l===a[1].toUpperCase():l===a[i]);})()', '. で、カーソルの行だけをコマンドに渡す'],
        ['type:u', '取り消す'], ['wait:900', ''],

        // コマンドが失敗した場合に、エディタの内容が変わらず、理由が状態行に出ることを確かめる。
        ['type::%!cian-no-such-command', '存在しないコマンドを実行する'], ['Enter', ''], ['wait:2500', ''],
        ['want:viewer.ed.getValue() === window.__f', '失敗しても、エディタの内容は変わらない'],
        ['want:(document.getElementById("status")||{textContent:""}).textContent.includes("cian-no-such-command")', '失敗の理由が状態行に出る'],

        // 範囲の無い `:!cmd` は、エディタでは断り、正しい書き方を案内することを確かめる。一覧の `:!` は、別の動作をする。
        ['type::!date', '範囲なしの :!'], ['Enter', ''], ['wait:1500', ''],
        ['want:viewer.ed.getValue() === window.__f', '範囲が無い場合は、内容を変えない'],
        ['want:(document.getElementById("status")||{textContent:""}).textContent.includes("%!")', '正しい書き方（%!）を状態行で案内する'],
        ['Esc', ''], ['Esc', ''], ['Esc', '閉じる'], ['wait:600', ''],

        // `cit` が、カーソルを含むタグの中身を置き換えることを、並んだタグの2つ目で確かめる（`tagObject`）。
        // `u` を3回入力し、最後に元の内容に戻ったことを確かめる。
        ['land:d1.txt', 'd1.txt の行へ'], ['Enter', '開く'], ['wait:3000', ''],
        ["read:(()=>{window.__t=viewer.ed.getValue();const m=viewer.ed.getModel();viewer.ed.executeEdits('t',[{range:m.getFullModelRange(),text:'<a><b>x</b><c>yy</c></a>'}]);viewer.ed.pushUndoStop();viewer.ed.setPosition({lineNumber:1,column:16});return '試験用のタグを入れました';})()", ''],
        ['Esc', 'ノーマルへ'],
        ['type:cit', 'cit'], ['type:QQ', '打つ'], ['Esc', ''], ['wait:400', ''],
        ["want:viewer.ed.getValue() === '<a><b>x</b><c>QQ</c></a>'", 'cit で、カーソルを含むタグの中身が置き換わる'],
        ['type:u', ''], ['type:u', ''], ['type:u', ''], ['wait:600', ''],
        ['want:viewer.ed.getValue() === window.__t', 'u で元の内容に戻る'],
    ];
}

// 引数の無い試験のうち、括弧の内側の編集・マクロ・取り消しの単位・ヘルプに書いた vim のキーを確かめる手順を返す。
function roundEditorObjects(sand) {
    return [

        // 括弧の中が複数行の場合に、`ci{` が括弧を元の行に残すことを確かめる（renderer/vimtext.js の `innerBlock`）。
        // 期待する結果は、vim 9.1（autoindent あり）で実行した結果と同じである。
        ["read:(()=>{const m=viewer.ed.getModel();viewer.ed.executeEdits('t',[{range:m.getFullModelRange(),text:'String joined() {\\n    return joinedCache;\\n}'}]);viewer.ed.pushUndoStop();window.__b=viewer.ed.getValue();viewer.ed.setPosition({lineNumber:2,column:8});return '試験用の波括弧を入れました';})()", ''],
        ['Esc', ''], ['type:ci{', 'ci{'], ['type:X', ''], ['Esc', ''], ['wait:400', ''],
        ["want:viewer.ed.getValue() === 'String joined() {\\n    X\\n}'", 'ci{ は、複数行でも括弧を元の行に残す'],
        ['type:u', ''], ['wait:400', ''],
        ['want:viewer.ed.getValue() === window.__b', 'ci{ は、u の1回で戻る'],
        ["read:(()=>{viewer.ed.setPosition({lineNumber:2,column:8});return 'カーソルを2行目に移しました';})()", ''],
        ['type:di{', 'di{'], ['wait:400', ''],
        ["want:viewer.ed.getValue() === 'String joined() {\\n}'", 'di{ は、複数行でも括弧の間の行だけを消す'],
        ['type:u', ''], ['wait:400', ''],
        ["read:(()=>{const m=viewer.ed.getModel();viewer.ed.executeEdits('t',[{range:m.getFullModelRange(),text:'foo(\\n    a,\\n    b\\n);'}]);viewer.ed.pushUndoStop();viewer.ed.setPosition({lineNumber:2,column:6});return '試験用の丸括弧を入れました';})()", ''],
        ['Esc', ''], ['type:ci(', 'ci('], ['type:X', ''], ['Esc', ''], ['wait:400', ''],
        ["want:viewer.ed.getValue() === 'foo(\\n    X\\n);'", 'ci( も、複数行で括弧を元の行に残す'],
        ['type:u', ''], ['type:u', ''], ['type:u', ''], ['wait:500', ''],

        // 矩形の編集をした後に記録したマクロが、入力したキーをすべて再生することを確かめる（`neutraliseIgnoreCount`）。
        ["read:(()=>{const m=viewer.ed.getModel();viewer.ed.executeEdits('t',[{range:m.getFullModelRange(),text:'aa\\nbb\\ncc\\ndd\\nee\\nff'}]);viewer.ed.pushUndoStop();window.__m=viewer.ed.getValue();viewer.ed.setPosition({lineNumber:1,column:1});return '試験用の6行を入れました';})()", ''],
        ['Esc', ''], ['Ctrl+q', '矩形'], ['type:jjjjj', ''], ['type:$', ''],
        ['type:A', '右端に足す'], ['type:,', ''], ['Esc', ''], ['wait:600', ''],
        ["want:viewer.ed.getValue() === 'aa,\\nbb,\\ncc,\\ndd,\\nee,\\nff,'", '矩形の選択で、6行の右端に文字を足す'],
        ["read:(()=>{viewer.ed.setPosition({lineNumber:1,column:1});return 'カーソルを1行目に移しました';})()", ''],
        ['type:qq', 'マクロの記録を始める'], ['type:A', ''], ['type: // NOT NULL', ''], ['Esc', ''],
        ['type:j', ''], ['type:q', 'マクロの記録を終える'], ['wait:500', ''],
        ['type:5@q', 'マクロを5回再生する'], ['wait:1500', ''],
        ["want:viewer.ed.getValue().split('\\n').every((l)=>l.endsWith(', // NOT NULL'))", '再生した5行が、記録した1行目と同じになる'],
        ['type:u', ''], ['type:u', ''], ['type:u', ''], ['type:u', ''], ['type:u', ''],
        ['type:u', ''], ['type:u', ''], ['wait:800', ''],

        // `u` の1回で、挿入の1回分だけが戻ることを、続けて2回挿入して確かめる（renderer/vimtext.js の `vimUndo`）。
        // 戻した後に `x` を入力し、カーソルが行の外に出ていないことも確かめる。
        ["read:(()=>{const m=viewer.ed.getModel();viewer.ed.executeEdits('t',[{range:m.getFullModelRange(),text:'aa bb'}]);viewer.ed.pushUndoStop();window.__u=viewer.ed.getValue();viewer.ed.setPosition({lineNumber:1,column:1});return '試験用の2語を入れました';})()", ''],
        ['Esc', ''], ['type:ciw', ''], ['type:X', ''], ['Esc', ''], ['wait:300', ''],
        ['type:w', ''], ['type:ciw', ''], ['type:Y', ''], ['Esc', ''], ['wait:300', ''],
        ["want:viewer.ed.getValue() === 'X Y'", '2つの単語を続けて変更した'],
        ['type:u', 'u 1回'], ['wait:400', ''],
        ["want:viewer.ed.getValue() === 'X bb'", 'u の1回で、2つ目の変更だけが戻る'],
        ['type:u', 'u 2回'], ['wait:400', ''],
        ['want:viewer.ed.getValue() === window.__u', 'u の2回で、変更する前の内容に戻る'],
        ['Ctrl+r', 'やり直し'], ['wait:400', ''],
        ["want:viewer.ed.getValue() === 'X bb'", 'Ctrl+R の1回で、1つ目の変更をやり直す'],
        ['type:u', ''], ['wait:400', ''], ['type:x', 'u の後に x'], ['wait:300', ''],
        ["want:viewer.ed.getValue() === 'a bb'", 'u の後、カーソルが行の中にある'],
        ['type:u', ''], ['type:u', ''], ['wait:500', ''],

        // ヘルプに書いた Ctrl+Q・Ctrl+A・Ctrl+X が、説明のとおりに動作することを確かめる。
        // Ctrl+X は切り取りで、数を減らさない。数が減るようになった場合は、ヘルプの説明と合わないため失敗にする。
        ["read:(()=>{const m=viewer.ed.getModel();viewer.ed.executeEdits('t',[{range:m.getFullModelRange(),text:'n = 10'}]);viewer.ed.pushUndoStop();viewer.ed.setPosition({lineNumber:1,column:1});return '試験用の数を入れました';})()", ''],
        ['Esc', ''], ['Ctrl+a', '数を増やす'], ['wait:400', ''],
        ["want:viewer.ed.getValue() === 'n = 11'", 'Ctrl+A で、数が1増える'],
        ['Ctrl+x', '切り取り（数は減らさない）'], ['wait:400', ''],
        ["want:viewer.ed.getValue() === 'n = 11'", 'Ctrl+X では、数が減らない（ヘルプの説明と同じ）'],
        ["read:(()=>{viewer.ed.setPosition({lineNumber:1,column:1});return 'カーソルを行頭に移しました';})()", ''],
        ['Ctrl+q', '矩形選択を始める'], ['type:l', ''], ['wait:400', ''],
        ['want:viewer.ed.getSelections().some((s)=>!s.isEmpty())', 'Ctrl+Q で、矩形選択になる'],
        ['Esc', ''], ['type:u', ''], ['type:u', ''], ['wait:600', ''],
        ['want:viewer.ed.getValue() === window.__t', 'u で元の内容に戻る（2回目）'],
        ['Esc', ''], ['Esc', ''], ['Esc', '閉じる'], ['wait:600', ''],
    ];
}

// 差分エディタの右側の、カーソルの行番号を読む式である。
const DIFF_LINE = '(pair.ed.getModifiedEditor().getPosition()||{}).lineNumber';

// 引数の無い試験のうち、grep の結果の移動・差分の移動・2つのファイルを並べた画面を確かめる手順を返す。
function roundGrepAndDiff(sand) {
    return [

        // 次の手順で使うキーは、grep の結果か、差分の画面を先に開かないと動作しない。

        // grep で見つかった箇所を順に移る（Ctrl+N と Ctrl+Shift+N）。
        ['Esc', 'パネルを閉じる'], ['wait:500', ''],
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

        // F7 と Shift+F7 で差分の箇所を移る。移動したことが分かるよう、3か所だけ違う2つのファイルを比べる。
        ['land:d1.txt', '左'], ['Tab', '右へ'], ['wait:400', ''],
        // 右のペインを `to` に移してから、`d2.txt` の行へ移る。右のペインは、前の `Ctrl+Enter` で `from` を表示している。
        ['z', 'パスで移動'], ['wait:600', ''], [`type:${sand}/to`, ''], ['Enter', 'to へ'], ['wait:900', ''],
        ['land:d2.txt', '右'], ['Tab', '左へ'], ['wait:400', ''],
        ['=', '比較'], ['wait:3500', ''],
        ['read:\'比較: pair=\' + pair.on', ''],
        // 差分の移動では状態行が変わらないため、差分エディタのカーソルの行を表示する。
        ['read:\'差分 \' + pair.ed.getLineChanges().length + \' か所\'', ''],
        [`read:(()=>{window.__f7=[${DIFF_LINE}];return '前の行: '+window.__f7[0];})()`, ''],
        ['F7', '次の差分'], ['wait:700', ''],
        ['read:\'F7 → \' + (pair.ed.getModifiedEditor().getPosition()||{}).lineNumber + \' 行目\'', ''],
        [`must:(()=>{window.__f7.push(${DIFF_LINE});return window.__f7[1] > window.__f7[0];})()`, 'F7 で、下の差分へ移る'],
        ['F7', 'さらに次'], ['wait:700', ''],
        ['read:\'F7 → \' + (pair.ed.getModifiedEditor().getPosition()||{}).lineNumber + \' 行目\'', ''],
        [`must:(()=>{window.__f7.push(${DIFF_LINE});return window.__f7[2] > window.__f7[1];})()`, 'F7 をもう一度入力すると、さらに下の差分へ移る'],
        ['Shift+F7', '前の差分'], ['wait:700', ''],
        ['read:\'Shift+F7 → \' + (pair.ed.getModifiedEditor().getPosition()||{}).lineNumber + \' 行目\'', ''],
        [`must:${DIFF_LINE} === window.__f7[1]`, 'Shift+F7 で、1つ前の差分へ戻る'],
        ['Esc', '比較を閉じる'], ['wait:800', ''],

        // 並べた画面で編集と保存ができ、Esc は、挿入モードでは vim の操作になり、それ以外では画面を閉じることを確かめる。
        ['=', '比較をもう一度'], ['wait:3500', ''],
        ['want:pair.on && pair.ed.getModifiedEditor().hasTextFocus()', '開いた直後のフォーカスは、右のエディタにある'],
        ["read:(()=>{const e=pair.ed.getModifiedEditor();window.__p=e.getValue();e.setPosition({lineNumber:1,column:1});return '内容を記録しました';})()", ''],
        ['type:A', ''], ['type:ZZ', ''], ['Esc', '挿入モードを終える'], ['wait:400', ''],
        ['want:pair.on', '挿入モードを終える Esc では、画面を閉じない'],
        ['want:pair.ed.getModifiedEditor().getModel().getLineContent(1).endsWith("ZZ")', '右のエディタで vim が動く'],
        ['Esc', '未保存のまま閉じようとする'], ['wait:700', ''],
        ['want:!el.ask.hidden && pair.on', '保存していない場合は、確認のダイアログを出す'],
        ['Esc', 'いいえ'], ['wait:500', ''],
        ['want:pair.on && pair.ed.getModifiedEditor().hasTextFocus()', '「いいえ」では閉じず、フォーカスも右のエディタに戻る'],
        // 並べた画面の下端の行が表示されていることを確かめる。隠れていると、`:` の入力欄に入力できない（renderer/viewer.js の `setStyle`）。
        ['want:getComputedStyle(el.vFoot).display !== "none"', '並べた画面の下端の行が表示されている'],
        ['type::w', ':w で保存'],
        ['Enter', ''], ['wait:1800', ''],
        ['want:!pairDirty()', ':w で両方のファイルを保存する'],
        ['Esc', '閉じる'], ['wait:800', ''],
        ['want:!pair.on', '保存した後は、Esc の1回で閉じる'],
        // 保存した `to/d2.txt` を開き直し、編集した内容がファイルに書かれたかを確かめる。
        ['Tab', '右のペインへ'], ['wait:400', ''],
        ['land:d2.txt', 'd2.txt へ'], ['Enter', '開く'], ['wait:2500', ''],
        ['want:viewer.ed.getModel().getLineContent(1).endsWith("ZZ")', '編集した内容がファイルに書かれている'],
        ['Esc', ''], ['Esc', ''], ['Esc', ''], ['wait:600', ''],
        ['Tab', '左へ戻す'], ['wait:400', ''],
    ];
}

// アクティブでない側のペインの、一覧の名前を読む式である。
const OTHER_NAMES = "(state[state.focus === 'left' ? 'right' : 'left'].entries||[]).map((e)=>e.name)";

// ホスト鍵の確認の画面で、Enter が「接続しない」になり、`y` だけが鍵を記録しに行くことを確かめる手順を返す。
// 鍵が変わったサーバーへの接続そのものは、`scripts/remote.py` が一時的な sshd で確かめる。
function roundHostKey() {
    const open = 'read:(()=>{window.__hk=undefined;trustHostKey({host:"web1",port:22,key:"読めない鍵",recorded:["ssh-ed25519 SHA256:OLD"],now:"ssh-ed25519 SHA256:NEW"}).then((v)=>{window.__hk=v});return "確認の画面を開きました"})()';
    return [
        [open, ''], ['wait:300', ''],
        ['want:!el.ask.hidden && /web1:22[^]*SHA256:OLD[^]*SHA256:NEW/.test(el.ask.textContent)', '接続先と、2つの鍵の指紋を表示する'],
        ['want:document.activeElement.dataset.answer === "no" && /Enter/.test(document.activeElement.textContent)', '初めに選ばれているのは「接続しない」である'],
        ['Enter', '読まずに Enter を押す'], ['wait:300', ''],
        ['want:el.ask.hidden && window.__hk === false', 'Enter では接続しない'],
        [open, ''], ['wait:300', ''], ['y', '認める'], ['wait:500', ''],
        ['want:el.ask.hidden && /ホスト鍵を読めません/.test(status.msg)', '`y` では、鍵をエンジンに送る'],
        ['want:/実行  \\(Enter\\)/.test(el.ask.textContent) && /キャンセル  \\(Esc\\)/.test(el.ask.textContent)', 'ほかの確認の画面では、ボタンの名前が元に戻る'],
    ];
}

// 引数の無い試験のうち、アーカイブの中の移動・zip への追加・シェルの選択・全角の後のカーソルを確かめる手順を返す。
function roundArchiveAndWidth(sand) {
    return [

        // アーカイブの中で `l` を入力し、フォルダに入れることを確かめる。`l` でフォルダに入れるのは、アーカイブの中だけである。
        ['Bksp', '作業用ディレクトリの最上位へ'], ['wait:800', ''],
        ['land:from', 'ディレクトリを選ぶ'],
        ['read:(async()=>{const r=await ask(\'compress\',{pane:state.focus,kind:\'zip\',name:\'bag\'});return \'zip: \' + (r ? \'作成しました\' : \'作成できません\');})()', ''],
        ['wait:1200', ''], ['F5', '読み直し'], ['wait:800', ''],
        ['land:bag.zip', 'zip へ'], ['Enter', '中へ'], ['wait:1500', ''],
        ['read:\'アーカイブ: \' + (state[state.focus].archive || \'開いていません\').split(/[\\\\/]/).pop()', ''],
        // アーカイブの中のフォルダの行へ移ってから `l` を入力する。アーカイブに入った直後のカーソルは `..` の行にある。
        ['read:\'中身: \' + (state[state.focus].entries||[]).map(e=>e.name).join(\' \')', ''],
        ['land:from', '中のディレクトリへ'],
        ['l', '中へ'], ['wait:900', ''],
        ['read:\'l のあと: \' + (state[state.focus].entries||[]).length + \' 行\'', ''],
        // zip の中へファイルをコピーし、zip の中の一覧を表示する。ペインの `cwd` は、アーカイブに入っても zip のあるフォルダのままである。
        ['Bksp', 'zip の最上位へ'], ['wait:800', ''],
        ['Tab', '反対ペインへ'],
        ['land:k.rs', 'k.rs の行へ'],
        [`want:!${OTHER_NAMES}.includes('k.rs')`, '追加する前の zip の最上位に k.rs は無い'],
        ['c', 'zip へ追加'], ['wait:700', ''], ['Enter', 'はい'], ['wait:2000', ''],
        ['read:\'zip の中: \' + (state[state.focus === \'left\' ? \'right\' : \'left\'].entries||[]).map(e=>e.name).join(\' \')', ''],
        [`want:${OTHER_NAMES}.includes('k.rs')`, 'zip の中に k.rs が追加される'],
        ['read:\'コピー元の件数: \' + (state[state.focus].entries||[]).length + \' 行\'', ''],
        ['Tab', 'zip 側へ戻る'],
        ['Bksp', 'ひとつ戻る'], ['wait:700', ''],
        ['Bksp', 'アーカイブを出る'], ['wait:800', ''],

        // シェルパネルに移り、Shift+← と Shift+→ で選択した文字数を確かめる。
        ['Shift+J', 'シェルへ'], ['wait:1200', ''],
        // シェルに移ったかを表示してから、選択を始める。
        ['read:\'キーの入力先がシェル: \' + term.focused', ''],
        ['Enter', 'プロンプトを1行進める'], ['wait:900', ''],
        ['Shift+ArrowLeft', '1文字選択する'], ['wait:400', ''],
        ['Shift+ArrowLeft', 'もう一文字'], ['wait:400', ''],
        ['Shift+ArrowLeft', 'もう一文字'], ['wait:400', ''],
        ['Shift+ArrowRight', '選択を1文字減らす'], ['wait:400', ''],
        ['must:window.getSelection().toString().length === 2', 'Shift+← の3回と Shift+→ の1回で、2文字が選択される'],
        ['Escape', '選択を解除する（キーの入力先はシェルのまま）'], ['wait:500', ''],
        ['read:\'Esc のあと: \' + (window.getSelection().toString().length) + \' 文字を選択 / キーの入力先がシェル=\' + term.focused', ''],

        // 全角の文字の後のカーソルが、エンジンが返す桁（全角は2桁）の位置に表示されることを確かめる。
        // 色を付けて文字の要素を分け、シェルの `read` で入力待ちにして、カーソルを同じ行に留める。
        ['read:(async()=>{const q=String.fromCharCode(39);const bs=String.fromCharCode(92);'
            + 'await window.cian.call(\'shellinput\',{text:\'printf \'+q+bs+\'033[31mにほんご\'+bs+\'033[0m\'+q'
            + '+\'; read x\'+String.fromCharCode(13)});'
            + 'return \'色の付いた全角の文字を出し、同じ行で入力待ちにしました\';})()', ''],
        ['wait:1500', ''],
        ['must:(()=>{const g=el.sPanes.querySelector(\'.sgrid\');const cur=g&&g.querySelector(\'.cur\');'
            + 'if(!cur)return false;const line=cur.parentElement;let w=0;'
            + 'for(const n of line.childNodes){if(n===cur)break;w+=cellWidth(n.textContent);}'
            + 'return w===term.at.col;})()', '★ 全角の行でもカーソルの桁が合う'],
        ['read:(async()=>{await window.cian.call(\'shellinput\',{text:\'\\r\'});return \'read の入力待ちを終えました\';})()', ''],
        ['wait:600', ''],
    ];
}

// 引数の無い試験のうち、全角と半角の混ざった行・F12 で広げたパネル・上書きの確認を確かめる手順を返す。
function roundWideAndZoom(sand) {
    return [

        // 全角・半角カナ・濁点・絵文字・英数字の混ざった行で、カーソルが、入力した文字の直後にあることを確かめる。
        // `cellWidth` を使わずに調べる。使うと、`cellWidth` 自身の誤りを検知できないためである。
        ['read:(async()=>{const q=String.fromCharCode(39);const bs=String.fromCharCode(92);'
            + 'await window.cian.call("shellinput",{text:"printf "+q+bs+"033[31mｱｲｳ ｶﾞｷﾞ ✅ あaＡ1"+bs+"033[0m"+q'
            + '+"; read x"+String.fromCharCode(13)});'
            + 'return "全角と半角の混ざった行を出し、同じ行で入力待ちにしました";})()', ''],
        ['wait:1500', ''],
        ['must:(()=>{const g=el.sPanes.querySelector(".sgrid");const c=g&&g.querySelector(".cur");'
            + 'if(!c)return false;const line=c.parentElement;let before="";'
            + 'for(const n of line.childNodes){if(n===c)break;before+=n.textContent;}'
            + 'return before==="ｱｲｳ ｶﾞｷﾞ ✅ あaＡ1" && c.textContent===" ";})()',
            '★ 全角と半角が混ざってもカーソルは打った字の後ろ'],
        ['read:(()=>{const g=el.sPanes.querySelector(".sgrid");const c=g&&g.querySelector(".cur");'
            + 'if(!c)return "カーソルの要素がありません";const line=c.parentElement;let before="";'
            + 'for(const n of line.childNodes){if(n===c)break;before+=n.textContent;}'
            + 'return "カーソルの前の文字=" + JSON.stringify(before) + "  カーソルの位置の文字=" + JSON.stringify(c.textContent)'
            + ' + "  エンジンの桁=" + term.at.col + "  ウィンドウ版の桁=" + cellWidth(before);})()', ''],
        ['read:(async()=>{await window.cian.call("shellinput",{text:String.fromCharCode(13)});return "read の入力待ちを終えました";})()', ''],
        ['wait:600', ''],
        // 状態行に表示する `Ctrl+Q`（中断）を入力する。`keycover.py` が、入力したキーとして数える。
        ['Ctrl+q', 'シェルのコマンドを中断する'], ['wait:600', ''],
        ['Escape', 'ファイルへ戻る'], ['wait:600', ''],

        // F12 で広げた状態でキーの入力先を移すと、広げるパネルも移ることを確かめる（端末版の `draw_zoomed` と同じ動作）。
        // 実際に表示されているかは、計算後の `display` の値で調べる。
        ['F12', '一覧を広げる'], ['wait:700', ''],
        ['must:el.work.dataset.zoom === \'files\' && getComputedStyle(el.shell).display === \'none\'', '広げた直後は、一覧だけが表示される'],
        ['Shift+J', '広げたままシェルへ移る'], ['wait:900', ''],
        ['must:el.work.dataset.zoom === \'shell\' && getComputedStyle(el.shell).display !== \'none\' && getComputedStyle(el.panes).display === \'none\'', 'シェルへ移ると、シェルだけが表示される'],
        ['Escape', 'ファイルの一覧へ戻る'], ['wait:900', ''],
        ['must:el.work.dataset.zoom === \'files\' && getComputedStyle(el.panes).display !== \'none\'', '一覧へ戻ると、一覧が表示される'],
        ['F12', 'ズームを解く'], ['wait:700', ''],
        ['must:!el.work.dataset.zoom && getComputedStyle(el.shell).display !== \'none\' && getComputedStyle(el.panes).display !== \'none\'', 'F12 をもう一度入力すると、両方が表示される'],

        // 一覧で選んだ項目がシェルへフォーカスを移しても、選択の Enter をシェルに入力しないことを確かめる。
        // 入力すると、パスワードを待っているシェルに、空のパスワードが送られる。
        ['read:(()=>{const real=ask;window.__SENT=[];window.__UNSPY=()=>{ask=real;};ask=(m,p)=>{if(m==="shellinput")window.__SENT.push(p.text);return real(m,p);};show("t","",[{label:"a"}],{pick:()=>{closeReport();setShellFocus(true);}});return "一覧を開きました";})()', ''],
        ['Enter', '一覧で選び、シェルへ移る'], ['wait:500', ''],
        ['must:term.focused && window.__SENT.length === 0', '選択の Enter をシェルに入力しない'],
        ['Enter', 'シェルに Enter を入力する'], ['wait:500', ''],
        ['must:window.__SENT.length === 1', 'シェルへ移った後の Enter は、シェルに入力する'],
        ['read:(()=>{window.__UNSPY();return "戻しました";})()', ''],
        ['Escape', 'ファイルの一覧へ戻る'], ['wait:600', ''],

        // 上書きの確認に表示する件数と、↑ の付いた行の数が一致することを確かめる。`to/` には `from/` と同じ名前のファイルがある。
        ['Tab', '右へ'],
        ['z', 'パスで移動'], ['wait:600', ''], [`type:${sand}/to`, ''], ['Enter', 'to へ'], ['wait:800', ''],
        ['Tab', '左へ'], ['z', 'パスで移動'], ['wait:600', ''], [`type:${sand}/from`, ''], ['Enter', 'from へ'], ['wait:800', ''],
        ['Ctrl+a', '全部マーク'], ['wait:400', ''],
        ['c', '反対ペインへコピー'], ['wait:700', ''],
        ['must:(() => { const t = document.querySelector(\'#ask .body\').textContent; const n = (t.match(/^うち (\\d+) 件は同じ名前が既に/) || [])[1]; const marks = t.split(\'\\n\').filter(l => l.startsWith(\'↑ \')).length; return Number(n) > 0 && Number(n) === marks; })()', '同じ名前の件数と、↑ の付いた行の数が一致する'],
        ['Esc', 'やめる'], ['wait:500', ''],
        ['Esc', 'マークを外す'], ['wait:400', ''],
        // 左のペインを、作業用ディレクトリの最上位へ戻す。
        // 次の手順が、最上位にある `from` の行を選ぶためである。
        ['z', 'パスで移動'], ['wait:600', ''], [`type:${sand}`, ''], ['Enter', '最上位へ戻る'], ['wait:800', ''],
    ];
}

// 引数の無い試験のうち、コピーの取り消しとやり直しを確かめる手順を返す。
// 空の `to/undo` へ1つだけコピーする。同じ名前のファイルがあると、取り消しの対象にならないためである。
function roundRedoCopy(sand) {
    return [

        ['Tab', '右へ'],
        ['A', 'ディレクトリを作る'], ['type:undo'], ['Enter', ''], ['wait:900', ''],
        ['land:undo', 'そこへ'], ['Enter', '入る'], ['wait:900', ''],
        ['Tab', '左へ'], ['land:from', 'from へ'], ['Enter', '入る'], ['wait:900', ''],
        ['land:k.rs', 'k.rs の行へ'], ['Space', 'マーク'],
        ['c', '反対ペインへコピー'], ['wait:700', ''], ['Enter', 'はい'], ['wait:2000', ''],
        ['read:\'コピーした後の右の件数: \' + (state.right.entries||[]).filter(e=>!e.parent && !e.name.startsWith(String.fromCharCode(46))).length + \' 行\'', ''],
        ['Mod+z', 'コピーを取り消す'], ['wait:2000', ''],
        ['read:\'取り消した後の右の件数: \' + (state.right.entries||[]).filter(e=>!e.parent && !e.name.startsWith(String.fromCharCode(46))).length + \' 行\'', ''],
        // 取り消したコピーを、やり直せることを確かめる。
        ['Mod+Shift+z', 'コピーをやり直す'], ['wait:2000', ''],
        ['must:(state.right.entries||[]).filter(e=>!e.parent && !e.name.startsWith(String.fromCharCode(46))).length === 1', 'やり直すと、コピーしたファイルが戻る'],
        // やり直したコピーを、もう一度取り消せることを確かめる。やり直しがコピーしたファイルを記録しないと、1行が残る。
        ['Mod+z', 'もう一度取り消す'], ['wait:2000', ''],
        ['must:(state.right.entries||[]).filter(e=>!e.parent && !e.name.startsWith(String.fromCharCode(46))).length === 0', 'やり直したコピーを、もう一度取り消せる'],

        // vim のキーの Ctrl+R でも、同じやり直しになることを確かめる。
        ['Mod+Shift+z', 'もう一度やり直す'], ['wait:1500', ''],
        ['Ctrl+r', 'Ctrl+R も同じやり直し'], ['wait:1500', ''],
        ['read:\'Ctrl+R の後の右の件数: \' + (state.right.entries||[]).filter(e=>!e.parent && !e.name.startsWith(String.fromCharCode(46))).length + \' 行\'', ''],
        ['Mod+z', 'コピーを取り消して元に戻す'], ['wait:1500', ''],

        // 件数には、名前が `.` で始まる行を含めない。ゴミ箱へ移すと、Finder がフォルダに `.DS_Store` を作るためである。
    ];
}

// 引数を付けずに実行した場合の、すべての手順を順に並べて返す。
function defaultRound(sand) {
    return [...roundMenusAndToggles(sand), ...roundShellAndPanels(sand), ...roundAfterCopy(sand), ...roundDockedPanels(sand),
        ...roundKeysMoveAndFind(sand), ...roundKeysTabsShellEditor(sand), ...roundEditorFilter(sand), ...roundEditorObjects(sand),
        ...roundGrepAndDiff(sand), ...roundArchiveAndWidth(sand), ...roundWideAndZoom(sand), ...roundRedoCopy(sand),
        ...roundHostKey()];
}

// 引数に合わせて、実行する手順を選ぶ。引数がキーの並びの場合は、書かれたキーだけを順に送る。
function chooseRound(sand) {
    const keys = process.argv.slice(2).filter((a) => !['--commands', '--values', '--ai', '--ai-real', '--hash'].includes(a));
    return process.argv.includes('--hash') ? hashRound()
        : process.argv.includes('--ai-real') ? aiRealRound()
        : process.argv.includes('--ai') ? aiRound()
        : process.argv.includes('--values') ? valueRound()
        : process.argv.includes('--commands') ? commandRound()
        : keys.length ? keys.map((k) => [k, '']) : defaultRound(sand);
}

// 設定のフォルダを用意し、エンジンをビルドして、ウィンドウ版を起動する。画面で起きた例外は crashes に集める。
function launchElectron(sand) {

    // 設定のフォルダは、作業用ディレクトリの中に作る。~/.config/cian を使うと、利用者の設定を書き換えるためである。
    // CIAN_CONFIG_DIR を指定した場合は、指定したフォルダを使う。
    const conf = process.env.CIAN_CONFIG_DIR || path.join(sand, 'config');
    fs.mkdirSync(conf, { recursive: true });

    // init.lua に値を1つ書いておき、起動した画面から同じ値を読めるかを、後の手順で表示する。
    // ほかの手順に影響しない `notify_min_secs` を使う。
    if (!process.env.CIAN_CONFIG_DIR) {
        fs.writeFileSync(path.join(conf, 'init.lua'),
            'cian.set_option("notify_min_secs", 7)\n', 'utf8');
    }

    // エンジンをビルドしてから起動する。`gui/engine.js` は、ビルド済みの実行ファイルのうち最も新しいものを使う。
    const built = require('node:child_process').spawnSync(
        'cargo', ['build', '-q', '-p', 'cian-server'], { cwd: ROOT, stdio: 'inherit' });
    if (built.status !== 0) {
        console.error('エンジンのビルドに失敗しました。`cargo build -p cian-server` を実行して、エラーを確認してください');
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

// 画面の状態を1行の文字列にして返す。手順の結果に付けて表示する。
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

// 入力した文字が、入力欄ではなくメニューのキーとして働いていないかを確かめる。`z` の入力欄は、開くまでに少し時間がかかる。
// 入力の直後にメニューが開いていれば、失敗に数える。`:` の入力欄は `menu.spec` を使わないため、調べる対象に入らない。
async function typedIntoAMenu(ctx, spec) {
    const open = await ctx.cdp.read('menu.spec ? (menuRows()[0]?.label ?? "(名前なし)") : null');
    if (!open) return false;
    // 失敗として `例外` に数える。`動かなかったキー` は正常な場合も数十件あり、混ぜると見落とすためである。
    ctx.crashes.push(`打った字がメニューに入った: ${JSON.stringify(spec.slice(5, 40))} の入力中に、「${open}」のメニューが開いています`);
    return true;
}

// `shot:名前` は、画面を PNG に保存する。メニューが枠に収まっているかなどを、人が画像で確かめるために使う。
async function stepShot(ctx, key, what) {
    const { cdp } = ctx;
        // `shot:名前@<css>` は、指定した要素だけを3倍の大きさで撮る。
        // 画面の全体では、枠線の欠けや重なりを見分けにくいためである。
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
        // 撮影に失敗しても、試験は続ける。画像は合否の判定に使わないためである。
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
        // 画像は、作業用ディレクトリの外に保存する。作業用ディレクトリは、試験の終わりに消える。
        const dir = path.join(os.tmpdir(), 'cian-shots');
        fs.mkdirSync(dir, { recursive: true });
        const at = path.join(dir, `${name}.png`);
        fs.writeFileSync(at, Buffer.from(png.data, 'base64'));
        console.log(`  shot    ${what || name}${sel ? ` (${sel} ×3)` : ''}  → ${at}`);
        return;
}

// `edit:copy`・`edit:paste`・`edit:selectAll` は、CDP の `commands` で、編集の命令をキーと一緒に送る。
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

// `click:<css>` は、最初に一致した要素の中央を、マウスの左ボタンで押して離す。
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

// `hover:<css>` は、マウスを要素の中央へ動かす。ボタンは押さない。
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

// `ime:j` は、IME が文字を変換している間の keydown（`Process`・番号 229・物理キー）を送る。
// 日本語の IME が無い環境でも、変換中のキーの処理を確かめるためである。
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

// `drag:<css>:dx,dy` は、最初に一致した要素を押したまま、指定した画素だけ動かして離す。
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
        // マウスを5回に分けて動かす。1回の移動では、ドラッグと判定されないためである。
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

// `read:<式>` は、ページの中で式を評価し、結果を表示する。合否の判定には使わない。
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

// `must:<式>` は、式の値が true でなければ失敗に数える。式が例外になった場合も、失敗に数えて次の手順へ進む。
// `read:` は、値を表示するだけで失敗にしない。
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
        if (!ok) ctx.crashes.push(`期待した状態になっていません: ${what || expr} → ${JSON.stringify(out)}`);
        return;
}

// `want:<式>` は、式の値が true でなければ失敗に数える。
// 失敗を検知できるかは、`gui/index.html` の `.pane.active.remote::after` の行を消して確かめられる。例外が1件になる。
async function stepWant(ctx, key, what) {
    const { cdp } = ctx;
        const expr = key.slice(5);
        const out = await cdp.read(expr);
        console.log(`  want    ${what || expr.slice(0, 40)} → ${out}`);
        if (String(out) !== 'true') {
            ctx.crashes.push(`期待した状態になっていません: ${what || expr} → ${out}`);
        }
        return;
}

// `top:<css>` は、要素がほかのパネルに隠れず、最前面に表示されているかを `elementFromPoint` で確かめる。
async function stepTop(ctx, key, what) {
    const { cdp } = ctx;
        const sel = key.slice(4);
        const out = await cdp.read(
            `(() => { const n = document.querySelector(${JSON.stringify(sel)});
               if (!n || n.hidden) return '表示されていません';
               const r = n.getBoundingClientRect();
               const at = document.elementFromPoint(r.left + r.width / 2, r.top + 40);
               if (!at) return '画面の外にあります';
               return at.closest(${JSON.stringify(sel)}) ? 'ok'
                   : ('隠れている ← ' + (at.closest('[id]') || at).id); })()`,
        );
        console.log(`  top     ${sel} → ${out}`);
        // 失敗として `例外` に数える。パネルの重なりは、`top:` でしか確かめていない。
        if (out !== 'ok') ctx.crashes.push(`パネルが最前面にありません: ${sel}（${out}）`);
        return;
}

// `land:<名前>` は、名前の一致する行へカーソルを移す。一覧の並びが変わっても、同じファイルを選べる。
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
        // 行が無い場合は、失敗に数える。カーソルが移らないまま続けると、後の手順が別のファイルを操作するためである。
        if (at === 'なし') ctx.crashes.push(`アクティブなペインの一覧に ${want} がありません（land:${want}）`);
        return;
}

// `list` は、開いているメニューか結果のパネルの、すべての行を表示する。
async function stepList(ctx, key, what) {
    const { cdp } = ctx;
        const rows = await cdp.read(`[...document.querySelectorAll('#find:not([hidden]) .hit, #report:not([hidden]) .hit')]
            .map((e) => e.textContent.replace(/\\s+/g, ' ').trim())`);
        console.log(`  list    ${what}`);
        for (const r of rows) console.log(`            ${r}`);
        return;
}

// キーを1つ送り、画面が変わったかを表示する。変わらなかった場合は「動かなかったキー」に数える。
async function stepPress(ctx, key, what) {
    const { cdp } = ctx;
    const before = await cdp.read(LOOK);
    await cdp.press(key);
    // 入力の直後に調べる。次の手順へ進むと、開いたメニューが閉じる場合があるためである。
    if (key.startsWith('type:')) await typedIntoAMenu(ctx, key);
    const after = await cdp.read(LOOK);
    // `wait:` は待つだけのため、「動かなかったキー」に数えない。
    const isWait = key.startsWith('wait:');
    const moved = isWait || JSON.stringify(before) !== JSON.stringify(after);
    const note = what ? `  ${what}` : '';
    // シェルよりビューアを先に表示する。シェルは起動した直後から開いているためである。
    console.log(`${moved ? '  ' : '× '}${key.padEnd(8)}${note.padEnd(16)} ${after.status}${marksOf(after)}`);
    if (!moved) ctx.bad++;
}

// 手順の書き出し（`shot:` など）と、処理する関数の対応表である。
const STEP_KINDS = [
    ['shot:', stepShot], ['edit:', stepEdit], ['click:', stepClick], ['hover:', stepHover], ['ime:', stepIme], ['drag:', stepDrag],
    ['read:', stepRead], ['must:', stepMust], ['want:', stepWant], ['top:', stepTop], ['land:', stepLand],
];

// 手順を1つ、書き出しに合う関数で処理する。一致しないものは、キーの名前として送る。
async function runStep(ctx, key, what) {
    const kind = STEP_KINDS.find(([head]) => key.startsWith(head));
    if (kind) return kind[1](ctx, key, what);
    if (key === 'list') return stepList(ctx, key, what);
    return stepPress(ctx, key, what);
}

// すべての手順の後に、時間のかかった要求と、作業用ディレクトリに残ったファイルを表示する。
async function reportEnd(ctx) {
    // エンジンが記録した、時間のかかった要求（`note_slow`）を読む。
    // 5秒を超えたものは失敗に数え、1秒から5秒のものは表示だけにする。
    const diag = await ctx.cdp.read('(async()=>{const r=await ask("diag",{});return r&&r.slow?r.slow:[]})()');
    if (Array.isArray(diag) && diag.length) {
        const over = diag.filter((x) => x.ms > 5000);
        const near = diag.filter((x) => x.ms <= 5000);
        if (near.length) {
            console.log(`  遅い要求  ${near.map((x) => `${x.method} ${x.ms}ms`).join('  ')}`);
        }
        for (const one of over) {
            ctx.crashes.push(`返事に5秒を超えてかかった要求: ${one.method} ${one.ms}ms`);
        }
    }

    // 最後の手順で始まったコピーが終わるまで待つ。
    await sleep(600);
    console.log(`\n最後の状態行: ${(await ctx.cdp.read(LOOK)).status}`);
    console.log('作業用ディレクトリ:');
    for (const extra of ['from/展開先']) {
        const at = path.join(ctx.sand, ...extra.split('/'));
        if (fs.existsSync(at)) {
            console.log(`  ${extra}/  ${fs.readdirSync(at).sort().join('  ') || '(空)'}`);
        }
    }
    // エディタで開いた Shift_JIS のファイルの、大きさと先頭のバイト列を表示する。文字コードが変わっていないかを見るためである。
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
        // CDP の `setFocusEmulationEnabled` で、ウィンドウが前面に無くても、フォーカスがある状態にする。
        // フォーカスが無いと、`navigator.clipboard.writeText` が失敗する。使えない環境では、設定せずに続ける。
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
        console.log('\n失敗した項目と例外:');
        crashes.forEach((c) => console.log('  ' + c));
    }
    if (said.length) {
        console.log('\nページが出した警告とエラー:');
        said.forEach((c) => console.log('  ' + c));
    }
    // 画面が変わらなかったキーは、件数を表示するだけで失敗にしない。閉じるものが無いときの Esc のように、正常な場合がある。
    console.log(`\n動かなかったキー ${ctx.bad} 件、例外 ${crashes.length} 件`
        + (ctx.unshot ? `、撮影できなかった画面 ${ctx.unshot} 件` : ''));
    process.exit(crashes.length ? 1 : 0);
}

main().catch((e) => { console.error(e.message); process.exit(1); });
