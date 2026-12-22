'use strict';
// 設定画面を持つ。

/// The open conversation. `log` is `[{ user, text, sent? }]`, oldest first.
///
/// `text` is what is on screen and `sent` — when they differ — is what went to
/// the model. They differ for the doors that open with something already
/// asked: "summarise this file" reads better than the file, but a follow-up
/// about line 30 needs the file. Showing the payload would make the transcript
/// unreadable; sending the label would make the follow-up meaningless.
/// 設定画面である。**正は `init.lua` ひとつ**。ここで
/// 直すのは、その `init.lua` そのものだ。別の設定ファイルを増やせば「どちらが
/// 勝つか」が生まれ、cian で最頻のバグ（設定を直したのに適用されない）に新しい
/// 発生源を足すことになる。
///
/// 作りは crmaine の設定画面（`~/workspace/crmaine/gui/settings.js`）と同じにする。
/// 守るのは次の8つである:
///
///   * 項目は**スキーマから生成**する（cian では `cian-lua` の `Options`。
///     エンジンが `settings_read` で渡す）。手で並べると、設定を足した日に
///     取り残される
///   * **元のファイルに重ねる。丸ごと書き直さない。** 触った項目だけを
///     エンジンへ送り、ほかの行は読みもしない
///   * **読めなかったら保存させない**（5,399 バイトが 64 バイトになった日が
///     ある）
///   * **カテゴリごとに畳み、最初の1つだけ開く**
///   * **「設定済み」はファイルに実際に書いてあるかで数える。** 読み込んだ
///     あとの値には計算した既定が混じっていて、何も書いていないのに
///     「1件設定済み」と出る
const settings = {
    on: false,
    /// 保存が断られた理由である。**シートの中に残す。** 状態行は次のメッセージで流れ、
    /// 設定の保存は「押したはずなのに適用されていない」がいちばん起きる場所だ。
    failed: null,
    /// エンジンが渡した項目の表。
    fields: [],
    /// AI のブロック。`endpoint` が空なら**未設定＝オフ**。
    ai: {},
    /// 画面で触った項目だけである。`null` は「書いてあるのを消す」。
    touched: new Map(),
    touchedAi: new Map(),
    /// Lua として読めなかった訳。あるあいだは保存させない。
    error: null,
    path: '',
    /// **ここでは直せないものである。** 画面が触らない設定の置き場である。出さないと
    /// 「設定画面に無い＝設定できない」と読まれる。
    elsewhere: [],
    /// SSH ホスト。**`init.lua` とは別のファイルかもしれない。** cian は
    /// `ssh.lua` を init.lua の直後に同じ設定として読むので、書き先は
    /// 「いま `cian.ssh{}` がある方」。どちらに書くかは画面に出す。
    ssh: { path: '', writes: '', hosts: [], worldReadable: false, error: null },
    /// 触ったホスト。`名前 → 行 or null（消す）`。
    touchedHosts: new Map(),
    /// キー割当。`{ path, writes, binds: [{action,label,key}] }`。
    keys: { path: '', writes: '', binds: [], error: null },
    /// 触った割当。`動作 → キー or null（外す）`。
    touchedKeys: new Map(),
    /// いま打鍵を待っている動作。`null` なら待っていない。
    capturing: null,
    /// スニペット。`{ path, writes, snips: [{name,cmd,enter,confirm}] }`。
    snips: { path: '', writes: '', snips: [], error: null },
    touchedSnips: new Map(),
    newSnips: [],
    /// 画面で足した、まだ名前の決まっていない行のぶん。
    newHosts: [],
};

/// 書いてある字面を、欄に入れる形へ直す。`"nvim"` → `nvim`、`8` → `8`、
/// `{ "bak", "dmp" }` → `bak, dmp`。
function seShow(kind, written) {
    if (written === null || written === undefined) { return ''; }
    const s = String(written).trim();
    if (kind === 'list') {
        return [...s.matchAll(/"((?:[^"\\]|\\.)*)"/g)].map((m) => m[1]).join(', ');
    }
    if (s.startsWith('"') && s.endsWith('"')) {
        return s.slice(1, -1).replace(/\\(.)/g, '$1');
    }
    return s;
}

/// いま欄に入っている値（触っていなければ、書いてあるもの）。
function seValue(f) {
    if (settings.touched.has(f.name)) { return settings.touched.get(f.name) ?? ''; }
    return seShow(f.kind, f.written);
}

async function openSettings() {
    const r = await ask('settings_read', {});
    if (!r) { return; }
    settings.fields = r.fields || [];
    settings.ai = r.ai || {};
    settings.error = r.error || null;
    settings.elsewhere = r.elsewhere || [];
    settings.path = r.writes || r.path || '';
    settings.touched = new Map();
    settings.touchedAi = new Map();
    settings.touchedHosts = new Map();
    settings.newHosts = [];
    settings.touchedKeys = new Map();
    settings.capturing = null;
    const k = await ask('settings_keys_read', {});
    if (k) {
        settings.keys = {
            path: k.path || '', writes: k.writes || '',
            binds: k.binds || [], error: k.error || null,
        };
    }
    settings.touchedSnips = new Map();
    settings.newSnips = [];
    const s2 = await ask('settings_snips_read', {});
    if (s2) {
        settings.snips = {
            path: s2.path || '', writes: s2.writes || '',
            snips: s2.snips || [], error: s2.error || null,
        };
    }
    const h = await ask('settings_hosts_read', {});
    if (h) {
        settings.ssh = {
            path: h.path || '',
            writes: h.writes || '',
            hosts: h.hosts || [],
            worldReadable: !!h.world_readable,
            error: h.error || null,
        };
    }
    setSettingsOn(true);
    drawSettings();
}

/// **一つの経路である。** 状態を持つ変数を二箇所から書くと、片方だけ直したときに
/// 画面と状態がずれる（`setViewerOn` と同じ理由）。
function setSettingsOn(on) {
    settings.on = on;
    el.settings.hidden = !on;
    if (!on) { settings.touched.clear(); settings.touchedAi.clear(); }
}

function closeSettings() {
    setSettingsOn(false);
    drawHints();
}

// 設定画面の HTML に入れる文字の &・<・>・" を、文字参照に置き換える。
const seEsc = (s) => String(s ?? '').replace(/&/g, '&amp;').replace(/</g, '&lt;')
        .replace(/>/g, '&gt;').replace(/"/g, '&quot;');

// AI の接続先の欄を並べた HTML を返す。
function settingsAiHtml(wasOpen) {
    const esc = seEsc;
    // AI は既定オフ。**endpoint が書いてあるかどうかが「オン」**で、
    // 別のスイッチを足さない。状態を持つものが二つあると、必ず食い違う。
    const aiRow = (key, label, help) => {
        const v = settings.touchedAi.has(key)
            ? (settings.touchedAi.get(key) ?? '')
            : seShow('text', settings.ai[key]);
        return `<div class="srow${v ? ' set' : ''}">`
            + `<div class="slabel">${esc(label)}<span class="sname">${esc(key)}</span></div>`
            + `<div class="sin"><input type="text" data-ai="${esc(key)}" value="${esc(v)}" `
            + 'autocomplete="off" spellcheck="false"></div></div>'
            + `<div class="shelp">${esc(help)}</div>`;
    };
    const aiOn = Object.values(settings.ai).some((v) => v) || settings.touchedAi.size > 0;
    const ai = `<details class="sgrp" data-g="ai"${aiOn || wasOpen.has('ai') ? ' open' : ''}><summary>${esc(tr('AI', 'AI'))}`
        + `<span class="snum">7</span>`
        + (aiOn ? '' : `<span class="sset">${esc(tr('off until an endpoint is set', 'エンドポイントを入れるまでオフです'))}</span>`)
        + '</summary>'
        + aiRow('endpoint', tr('Endpoint', 'エンドポイント'),
                tr('the gateway cian asks. empty means the AI stays off',
                   'cian が訊きに行く先です。空のままなら AI はオフです'))
        + aiRow('model', tr('Model', 'モデル'),
                tr('on Azure and broker auth this is the deployment name, and it goes in the URL',
                   'Azure とブローカー認証では、これはデプロイ名で、URL に入ります'))
        + aiRow('auth_mode', tr('Auth', '認証'),
                tr('broker (Windows AAD), apikey, or mock (for development)',
                   'broker（Windows の AAD）、apikey、mock（開発者用）'))
        + aiRow('api_version', tr('API version', 'API バージョン'), tr('for example 2025-04-01-preview', 'たとえば 2025-04-01-preview です'))
        + aiRow('api_key', tr('API key', 'API キー'),
                tr('only with apikey. written into init.lua in the clear, like every other setting',
                   'apikey のときだけです。ほかの設定と同じく init.lua に平文で書かれます'))
        + aiRow('api_base_url', tr('OpenAI-compatible base', 'OpenAI 互換のベース'),
                tr('for a gateway that takes the model in the body rather than the path',
                   'モデルをパスではなく本文で受けるゲートウェイ向けです'))
        + aiRow('python', tr('Python', 'Python'), tr('the interpreter that runs the client', 'クライアントを動かすインタプリタです'))
        + '</details>';
    return ai;
}

// SSH のホストごとのフォームを並べた HTML を返す。
function settingsSshHtml(wasOpen) {
    const esc = seEsc;
    // SSH ホスト
    //
    // **1行に1つで編集させない。** object の配列を1行に1つで編集させると
    // 保存で設定が壊れるため、ホスト1台に1つのフォームを
    // 出す。`users`（鍵やパスワードが入る）は**読めるように出すだけ**で、
    // 直すのは init.lua である。畳んで書き直すとその形が失われる。
    const hostRow = (h, i) => {
        const t2 = settings.touchedHosts;
        const cur = t2.has(h.name) ? (t2.get(h.name) || {}) : h;
        const gone = t2.has(h.name) && t2.get(h.name) === null;
        const f = (k, label, ph, many) => `<div class="srow"><div class="slabel">${esc(label)}</div>`
            + '<div class="sin">'
            + (many
                ? `<textarea rows="${Math.min(6, Math.max(2, String(cur[k] ?? '').split('\n').length + 1))}" `
                  + `data-host="${esc(h.name || '')}" data-hk="${esc(k)}" data-hi="${i}" `
                  + `placeholder="${esc(ph || '')}" spellcheck="false">${esc(cur[k] ?? '')}</textarea>`
                : `<input type="text" data-host="${esc(h.name || '')}" data-hk="${esc(k)}" `
                  + `data-hi="${i}" value="${esc(cur[k] ?? '')}" placeholder="${esc(ph || '')}" `
                  + 'autocomplete="off" spellcheck="false">')
            + '</div></div>';
        return `<div class="shost${gone ? ' gone' : ''}">`
            + `<div class="shhead">${esc(h.name || tr('(new)', '（新規）'))}`
            + `<button class="sdrop" data-hdrop="${esc(h.name || '')}" data-hi="${i}">`
            + esc(gone ? tr('undo', 'やめる') : tr('remove', '消す')) + '</button></div>'
            + f('name', tr('Name', '名前'), 'web1')
            + f('host', tr('Address', 'アドレス'), '10.0.1.11')
            + f('port', tr('Port', 'ポート'), '22')
            + f('notes', tr('Notes (given to the AI)', 'メモ（AI に渡ります）'), '', true)
            + (h.users
                ? `<div class="shelp">${esc(tr('users: ', 'users: '))}<code>${esc(h.users)}</code>　`
                  + esc(tr('edited in init.lua. keys and passwords keep their shape there',
                           'ここでは直せません。鍵やパスワードの形を保つため init.lua で直します')) + '</div>'
                : '')
            + '</div>';
    };
    const rows2 = settings.ssh.hosts.map((h, i) => hostRow(h, i))
        .concat(settings.newHosts.map((h, i) => hostRow(h, settings.ssh.hosts.length + i)))
        .join('');
    const sshWhere = settings.ssh.writes
        ? `<div class="shelp">${esc(tr('written into ', '書き先: '))}<code>${esc(settings.ssh.writes)}</code></div>`
        : '';
    // **平文のパスワードを置いた人が、置いた直後に知れる。**
    const sshWarn = settings.ssh.worldReadable
        ? `<div class="sbad">${esc(tr('this file is readable by anyone on this machine. chmod 600 it if it holds a password',
              'このファイルはこのパソコンの誰からでも読めます。パスワードを書くなら chmod 600 してください'))}</div>`
        : '';
    const open2 = settings.ssh.hosts.length || settings.newHosts.length || wasOpen.has('ssh');
    const ssh = `<details class="sgrp" data-g="ssh"${open2 ? ' open' : ''}>`
        + `<summary>SSH<span class="snum">${settings.ssh.hosts.length + settings.newHosts.length}</span></summary>`
        + sshWhere + sshWarn + rows2
        + `<div class="srow"><button id="se-addhost">${esc(tr('add a host', 'ホストを追加'))}</button></div>`
        + '</details>';
    return ssh;
}

// キー割当の欄を並べた HTML を返す。
function settingsKeysHtml(L, wasOpen) {
    const esc = seEsc;
    // キー割当
    //
    // **綴りを打たせない。押させる。** 利用者が求めているのは「よくあるアプリケーションのように、
    // アプリの中でキーマップの設定を見直せること」である。できる。
    // ウィンドウ版は物理キーを読めるので（`e.code` ではなく、ここは文字が要るので
    // `e.key`）、欄を押したあとの打鍵をそのまま割当にする。
    //
    // **足すのであって、置き換えるのではない。** 縛らなかったキーは既定のまま
    // 動く。それを一言目に書く。でないと「ここに無い＝使えない」と読まれる。
    const keyRow = (b) => {
        const cur = settings.touchedKeys.has(b.action)
            ? settings.touchedKeys.get(b.action)
            : b.key;
        const waiting = settings.capturing === b.action;
        const shown = waiting
            ? tr('press a key…', 'キーを押してください…')
            : (cur || tr('(default)', '（既定のまま）'));
        return `<div class="srow${cur ? ' set' : ''}">`
            + `<div class="slabel">${esc(b.label[L])}<span class="sname">${esc(b.action)}</span></div>`
            + `<div class="sin"><button class="skey${waiting ? ' on' : ''}" `
            + `data-cap="${esc(b.action)}">${esc(shown)}</button></div>`
            + (cur
                ? `<button class="sdrop" data-kdrop="${esc(b.action)}">`
                  + esc(tr('unbind', '外す')) + '</button>'
                : '')
            + '</div>';
    };
    const keysOpen = settings.keys.binds.some((b) => b.key)
        || settings.touchedKeys.size > 0 || wasOpen.has('keys');
    const keysWhere = settings.keys.writes
        ? `<div class="shelp">${esc(tr('written into ', '書き先: '))}<code>${esc(settings.keys.writes)}</code></div>`
        : '';
    const keys = settings.keys.binds.length
        ? `<details class="sgrp" data-g="keys"${keysOpen ? ' open' : ''}>`
          + `<summary>${esc(tr('Keys', 'キー割当'))}`
          + `<span class="snum">${settings.keys.binds.length}</span>`
          + (settings.keys.binds.filter((b) => b.key).length
              ? `<span class="sset">${settings.keys.binds.filter((b) => b.key).length} ${esc(tr('bound', '件割当済み'))}</span>`
              : '')
          + '</summary>'
          + `<div class="shelp">${esc(tr('what you bind here is looked at first. every key you do not bind keeps working as it does now, and ? lists those',
                'ここで割り当てたキーが先に適用されます。割り当てていないキーは今までどおり動きます。既定の一覧は ? にあります'))}</div>`
          + keysWhere + settings.keys.binds.map(keyRow).join('') + '</details>'
        : '';
    return keys;
}

// スニペットの欄を並べた HTML を返す。
function settingsSnipsHtml(wasOpen) {
    const esc = seEsc;
    // スニペット
    //
    // シェルへ送る一行に名前を付けたものである。**同梱の見本に一行も無い**ので、
    // 書き方を知る手段がここになる。だから欄の脇に例を置く。
    const snipRow = (s, i) => {
        const t2 = settings.touchedSnips;
        const key = s.name || `__new${i}`;
        const cur = t2.has(key) ? (t2.get(key) || {}) : s;
        const gone = t2.has(key) && t2.get(key) === null;
        // **コマンドは複数行である。** エンジンは受け取った字をそのままシェルへ
        // 書くので、`cd` してから `tail` のような二行がそのまま動く。
        // 一行の欄しか出していなかったので、書ける形になっていなかった。
        const f = (k, label, ph, many) => `<div class="srow"><div class="slabel">${esc(label)}</div>`
            + '<div class="sin">'
            + (many
                ? `<textarea rows="${Math.min(8, Math.max(2, String(cur[k] ?? '').split('\n').length + 1))}" `
                  + `data-snip="${esc(key)}" data-sk="${esc(k)}" data-si="${i}" `
                  + `placeholder="${esc(ph || '')}" spellcheck="false">${esc(cur[k] ?? '')}</textarea>`
                : `<input type="text" data-snip="${esc(key)}" data-sk="${esc(k)}" `
                  + `data-si="${i}" value="${esc(cur[k] ?? '')}" placeholder="${esc(ph || '')}" `
                  + 'autocomplete="off" spellcheck="false">')
            + '</div></div>';
        const flag = (k, label, help) => `<div class="srow"><div class="slabel">${esc(label)}</div>`
            + `<div class="sin"><select data-snip="${esc(key)}" data-sk="${esc(k)}" data-si="${i}">`
            + `<option value="true"${cur[k] ? ' selected' : ''}>${esc(tr('yes', 'はい'))}</option>`
            + `<option value="false"${cur[k] ? '' : ' selected'}>${esc(tr('no', 'いいえ'))}</option>`
            + `</select></div></div><div class="shelp">${esc(help)}</div>`;
        return `<div class="shost${gone ? ' gone' : ''}">`
            + `<div class="shhead">${esc(s.name || tr('(new)', '（新規）'))}`
            + `<button class="sdrop" data-sdrop="${esc(key)}">`
            + esc(gone ? tr('undo', 'やめる') : tr('remove', '消す')) + '</button></div>'
            + f('name', tr('Name', '名前'), tr('what the picker shows', 'ピッカーに出る名前'))
            + f('cmd', tr('Command', 'コマンド'), 'tail -f /var/log/messages', true)
            + `<div class="shelp">${esc(tr('more than one line is fine. each line runs in turn',
                  '複数行でも構いません。上から順に実行します'))}</div>`
            + flag('enter', tr('Run at once', 'すぐ実行する'),
                   tr('no types it into the shell for you to look at first',
                      'いいえを選ぶと、シェルに入力するだけで実行しません'))
            + flag('confirm', tr('Ask first', '送る前に訊く'),
                   tr('for the ones you do not want to send by accident',
                      '間違って送りたくないものに'))
            + '</div>';
    };
    const snipRows = settings.snips.snips.map((s, i) => snipRow(s, i))
        .concat(settings.newSnips.map((s, i) => snipRow(s, settings.snips.snips.length + i)))
        .join('');
    const snipsOpen = settings.snips.snips.length || settings.newSnips.length || wasOpen.has('snips');
    const snips = `<details class="sgrp" data-g="snips"${snipsOpen ? ' open' : ''}>`
        + `<summary>${esc(tr('Snippets', 'スニペット'))}`
        + `<span class="snum">${settings.snips.snips.length + settings.newSnips.length}</span></summary>`
        + `<div class="shelp">${esc(tr('a line of shell with a name on it. Ctrl+Shift+Enter or :snip picks one',
              'シェルへ送る一行に名前を付けたものです。Ctrl+Shift+Enter か :snip で選びます'))}</div>`
        + (settings.snips.writes
            ? `<div class="shelp">${esc(tr('written into ', '書き先: '))}<code>${esc(settings.snips.writes)}</code></div>`
            : '')
        + snipRows
        + `<div class="srow"><button id="se-addsnip">${esc(tr('add a snippet', 'スニペットを追加'))}</button></div>`
        + '</details>';
    return snips;
}

// 設定画面では直せない設定と、直す場所を並べた HTML を返す。
function settingsElsewhereHtml(L, wasOpen) {
    const esc = seEsc;
    // ここでは直せないもの
    //
    // **画面に出ないものは、無いことにされる。** cian が読む設定はこの画面の
    // 20 個と AI と SSH だけではない。触らないものは、せめて**どこで直すか**を
    // 言う。実装とずれないよう `scripts/settingscover.py` が数えている。
    const others = settings.elsewhere.map((e) => `<div class="srow">`
        + `<div class="slabel">${esc(e.what[L])}<span class="sname">${esc(e.file)}`
        + (e.exists ? '' : `<span class="sonly">${esc(tr('not there yet', 'まだありません'))}</span>`)
        + '</span></div>'
        + `<div class="sin"><span class="sdef">${esc(e.how[L])}</span></div></div>`
        + (e.path ? `<div class="shelp"><code>${esc(e.path)}</code></div>` : '')).join('');
    const elsewhere = settings.elsewhere.length
        ? `<details class="sgrp" data-g="elsewhere"${wasOpen.has('elsewhere') ? ' open' : ''}>`
          + `<summary>${esc(tr('Edited elsewhere', 'ここでは直せないもの'))}`
          + `<span class="snum">${settings.elsewhere.length}</span></summary>${others}</details>`
        : '';
    return elsewhere;
}

// 設定画面の欄・ボタンに、入力と押下の処理を付ける。
function bindSettingsBody() {
    for (const node of el.seBody.querySelectorAll('[data-k]')) {
        node.addEventListener('input', () => {
            settings.touched.set(node.dataset.k, node.value === '' ? null : node.value);
            drawSettingsFoot();
            node.closest('.srow').classList.toggle('set', node.value !== '');
        });
        node.addEventListener('change', () => node.dispatchEvent(new Event('input')));
    }
    for (const node of el.seBody.querySelectorAll('[data-drop]')) {
        node.addEventListener('click', () => {
            settings.touched.set(node.dataset.drop, null);
            drawSettings();
        });
    }
    for (const node of el.seBody.querySelectorAll('[data-cap]')) {
        node.addEventListener('click', () => {
            settings.capturing = settings.capturing === node.dataset.cap
                ? null : node.dataset.cap;
            drawSettings();
        });
    }
    for (const node of el.seBody.querySelectorAll('[data-kdrop]')) {
        node.addEventListener('click', () => {
            settings.touchedKeys.set(node.dataset.kdrop, null);
            drawSettings();
        });
    }
    for (const node of el.seBody.querySelectorAll('[data-snip]')) {
        const push = () => {
            const i = Number(node.dataset.si);
            const base = settings.snips.snips[i]
                || settings.newSnips[i - settings.snips.snips.length] || {};
            const key = node.dataset.snip;
            const row = { ...(settings.touchedSnips.get(key) || base) };
            const k = node.dataset.sk;
            row[k] = node.tagName === 'SELECT' ? node.value === 'true' : node.value;
            settings.touchedSnips.set(key, row);
            drawSettingsFoot();
        };
        node.addEventListener('input', push);
        node.addEventListener('change', push);
    }
    for (const node of el.seBody.querySelectorAll('[data-sdrop]')) {
        node.addEventListener('click', () => {
            const key = node.dataset.sdrop;
            if (settings.touchedSnips.get(key) === null) {
                settings.touchedSnips.delete(key);
            } else {
                settings.touchedSnips.set(key, null);
            }
            drawSettings();
        });
    }
    const addSnip = el.seBody.querySelector('#se-addsnip');
    if (addSnip) {
        addSnip.addEventListener('click', () => {
            settings.newSnips.push({ name: '', cmd: '', enter: true, confirm: false });
            drawSettings();
        });
    }
    for (const node of el.seBody.querySelectorAll('[data-host]')) {
        node.addEventListener('input', () => {
            const i = Number(node.dataset.hi);
            const base = settings.ssh.hosts[i] || settings.newHosts[i - settings.ssh.hosts.length] || {};
            const key = node.dataset.host;
            const row = { ...(settings.touchedHosts.get(key) || base) };
            row[node.dataset.hk] = node.value;
            settings.touchedHosts.set(key, row);
            drawSettingsFoot();
        });
    }
    for (const node of el.seBody.querySelectorAll('[data-hdrop]')) {
        node.addEventListener('click', () => {
            const key = node.dataset.hdrop;
            if (settings.touchedHosts.get(key) === null) {
                settings.touchedHosts.delete(key);
            } else {
                settings.touchedHosts.set(key, null);
            }
            drawSettings();
        });
    }
    const addBtn = el.seBody.querySelector('#se-addhost');
    if (addBtn) {
        addBtn.addEventListener('click', () => {
            settings.newHosts.push({ name: '', host: '', port: '', notes: '', users: '' });
            drawSettings();
        });
    }
    for (const node of el.seBody.querySelectorAll('[data-ai]')) {
        node.addEventListener('input', () => {
            settings.touchedAi.set(node.dataset.ai, node.value === '' ? null : node.value);
            drawSettingsFoot();
        });
    }
}

// 設定 f が init.lua に書いてあるかを返す。画面で触った設定は、触った値で判断する。
// 読み込んだ値には計算した既定が混じるため、値の有無では数えない。
function seIsSet(f) {
    return (settings.touched.has(f.name)
        ? settings.touched.get(f.name) !== null && settings.touched.get(f.name) !== ''
        : f.written !== null && f.written !== undefined);
}

// 設定 f の1行（名前・入力欄・消すボタン・説明）の HTML を返す。
// 既定が決まっている設定は、既定の値を選んだ形で出す。決まっていない設定だけ、先頭に事情を書いた選択肢を置く。
function settingsRowHtml(f, L) {
    const esc = seEsc;
    const isSet = seIsSet;
        const v = seValue(f);
        // 何も書いていないときに選ばれているものである。
        const shown = v !== '' ? v : (f.default_value ?? '');
        let input;
        const pick = (opts) => `<select data-k="${esc(f.name)}">`
            + (f.default_value ? ''
                : `<option value=""${shown === '' ? ' selected' : ''}>${esc(f.default[L])}</option>`)
            + opts.map(([val, label]) =>
                `<option value="${esc(val)}"${shown === val ? ' selected' : ''}>${esc(label)}</option>`).join('')
            + '</select>';
        if (f.kind === 'bool') {
            input = pick([['true', tr('on', '入')], ['false', tr('off', '切')]]);
        } else if (f.kind === 'choice') {
            // `{ value, label }` のうち、シェルだけは二つが違う（書くのは
            // `powershell.exe`、出すのは「Windows PowerShell」）。
            input = pick(f.choices.map((c) => [c.value, c.label]));
        } else {
            input = `<input type="text" data-k="${esc(f.name)}" value="${esc(v)}" `
                + `placeholder="${esc(f.default[L])}" autocomplete="off" spellcheck="false">`;
        }
        // init.lua に書いてある設定には、行を消すボタンを付ける。依頼は「更新・登録・削除」で、削除も要るためである。
        const drop = isSet(f)
            ? `<button class="sdrop" data-drop="${esc(f.name)}" `
              + `title="${esc(tr('remove this line from init.lua', 'この行を init.lua から消します'))}">`
              + esc(tr('remove', '消す')) + '</button>'
            : '';
        // 片方にしか適用されない設定は、そう言う。**適用されない設定を、適用されるふりで
        // 並べない。** cian で最頻のバグは「設定を直したのに適用されない」。
        const only = f.applies === 'tui'
            ? `<span class="sonly">${esc(tr('terminal build only', '端末版だけ'))}</span>`
            : f.applies === 'gui'
                ? `<span class="sonly">${esc(tr('window build only', 'ウィンドウ版だけ'))}</span>`
                : '';
        return `<div class="srow${isSet(f) ? ' set' : ''}" data-row="${esc(f.name)}">`
            + `<div class="slabel">${esc(f.label[L])}<span class="sname">${esc(f.name)}${only}</span></div>`
            + `<div class="sin">${input}</div>${drop}</div>`
            + `<div class="shelp">${esc(f.help[L])}</div>`;
}

function drawSettings() {
    const L = lang === 'en' ? 'en' : 'ja';
    // 開いていたセクションを記録し、描き直した後も開いたままにする。innerHTML で描き直すと <details> の開閉が失われるためである。
    const wasOpen = new Set(
        [...el.seBody.querySelectorAll('details[data-g]')]
            .filter((d) => d.open)
            .map((d) => d.dataset.g),
    );
    const first = el.seBody.children.length === 0;
    el.seName.textContent = tr('Settings', '設定');
    el.seAbout.textContent = settings.path;
    const cats = [];
    for (const f of settings.fields) {
        const name = f.category[L];
        let g = cats.find((c) => c.name === name);
        if (!g) { g = { name, items: [] }; cats.push(g); }
        g.items.push(f);
    }
    const esc = seEsc;
    const isSet = seIsSet;
    const rowHtml = (f) => settingsRowHtml(f, L);

    const ai = settingsAiHtml(wasOpen);

    const ssh = settingsSshHtml(wasOpen);

    const keys = settingsKeysHtml(L, wasOpen);

    const snips = settingsSnipsHtml(wasOpen);

    const elsewhere = settingsElsewhereHtml(L, wasOpen);

    const bad = settings.error
        ? `<div class="sbad">${esc(tr('init.lua does not read as Lua. nothing is saved until it does',
              'init.lua が Lua として読めません。直すまで保存できません'))}\n${esc(settings.error)}</div>`
        : '';
    el.seBody.innerHTML = bad + cats.map((g, i) => {
        const n = g.items.filter(isSet).length;
        const open = wasOpen.has(g.name) || (first && i === 0);
        return `<details class="sgrp" data-g="${esc(g.name)}"${open ? ' open' : ''}>`
            + `<summary>${esc(g.name)}<span class="snum">${g.items.length}</span>`
            // 「通知 2 1 件」と読めてしまったので、何の数か言う。
            + (n ? `<span class="sset">${esc(tr(`${n} set`, `${n} 件設定済み`))}</span>` : '')
            + '</summary>' + g.items.map(rowHtml).join('') + '</details>';
    }).join('') + keys + ai + ssh + snips + elsewhere;

    bindSettingsBody();
    drawSettingsFoot();
}

// パネルの下のボタン。**キーでも押せるものに、押せる形を添える。** 設定画面を
// 必要とする人は、Esc も Ctrl+S も覚えていない。
el.seSave.addEventListener('click', () => saveSettings());
el.seCancel.addEventListener('click', () => closeSettings());

function drawSettingsFoot() {
    const n = settings.touched.size + settings.touchedAi.size + settings.touchedHosts.size
        + settings.touchedKeys.size + settings.touchedSnips.size;
    // **どのファイルに書くかを言う。** ホストは `ssh.lua` に行くことがあるので、
    // 「init.lua に書きます」と言い切ると実態と合わない場合がある。
    const where = [];
    if (settings.touched.size || settings.touchedAi.size) { where.push('init.lua'); }
    for (const [n2, w] of [[settings.touchedHosts.size, settings.ssh.writes],
                           [settings.touchedKeys.size, settings.keys.writes],
                           [settings.touchedSnips.size, settings.snips.writes]]) {
        if (!n2) { continue; }
        const f = (w || '').split(/[\\/]/).pop() || 'init.lua';
        if (!where.includes(f)) { where.push(f); }
    }
    // **保存が断られたら、シートの中に残す。** 状態行は次のメッセージで流れるし、
    // 設定の保存は「押したはずなのに適用されていない」がいちばん起きる場所である。
    // 書けないディレクトリに保存したとき、画面の下は「書きます」と
 // 未来形のままだった。変更は消えずに残っているので、
    // 直してもう一度押せば書ける。
    el.seFoot.textContent = settings.failed
        ? tr(`could not save: ${settings.failed}`, `保存できませんでした: ${settings.failed}`)
        : settings.error
            ? tr('read the file first', 'まず init.lua を直してください')
            : n
                ? tr(`${n} change(s). saved into ${where.join(' / ')}`,
                     `${n} 件の変更を ${where.join(' / ')} に書きます`)
                : tr('nothing changed yet', 'まだ何も変えていません');
    el.seFoot.dataset.bad = settings.failed ? '1' : '';
    el.seSave.textContent = tr('Save', '保存');
    el.seCancel.textContent = tr('Close', '閉じる');
    el.seSave.disabled = !!settings.error || n === 0;
}

/// 保存。**触った項目だけを送る。** 元のファイルに重ねるのはエンジンの仕事で、
/// ここが知らない行は送りようがない。だから消えない。
/// 打鍵を、`cian.set_keymap` が受け取る綴りにする。
///
/// **`e.key` を見る。** ふだんウィンドウ版が物理キーを `e.code` で当てているのは、
/// IME が握っているあいだも `j` を `j` として読むためである。ここで欲しいのは
/// 逆で、**その人が打った文字**そのものである（`-` も `"` も割り当てられる）。
///
/// Shift は綴りに入れない。`keys.rs` の引き方が「大文字がすでに Shift を
/// 運んでいる」からで、`shift+s` と `S` を別のものとして持つと、端末が
/// どちらを送るかで結果が変わる。
///
/// 1文字にならないキー（F5、矢印、Enter）は `cian.set_keymap` が受け取らない。
/// **警告を出さずに無視せず、そう言う。** 押したのに何も起きない欄は、壊れて見える。
function captureKey(e) {
    e.preventDefault();
    e.stopPropagation();
    const action = settings.capturing;
    if (e.key === 'Escape') {
        settings.capturing = null;
        drawSettings();
        return;
    }
    // 修飾キーそのものは、押している途中。
    if (['Shift', 'Control', 'Alt', 'Meta'].includes(e.key)) { return; }
    // IME が握っているあいだは、文字がこちらに来ない。
    if (e.key === 'Process' || e.isComposing) {
        say(tr('the input method has this key. turn it off and press again',
               '入力方式（IME）がこのキーを使っています。オフにしてもう一度押してください'), true);
        return;
    }
    if ([...e.key].length !== 1) {
        say(tr(`${e.key} cannot be bound. cian takes one character, with ctrl or alt in front`,
               `${e.key} は割り当てられません。1文字か、ctrl / alt ＋1文字です`), true);
        return;
    }
    const mods = [];
    if (e.ctrlKey) { mods.push('ctrl'); }
    if (e.altKey) { mods.push('alt'); }
    const spec = mods.length ? `${mods.join('+')}+${e.key.toLowerCase()}` : e.key;
    settings.touchedKeys.set(action, spec);
    settings.capturing = null;
    drawSettings();
}

async function saveSettings() {
    if (settings.error) { return; }
    settings.failed = null;
    const set = [...settings.touched].map(([name, value]) => ({ name, value }));
    const ai = [...settings.touchedAi].map(([key, value]) => ({ key, value }));
    const hosts = [...settings.touchedHosts].map(([name, row]) => ({ name, row }));
    const keys = [...settings.touchedKeys].map(([action, key]) => ({ action, key }));
    const snips = [...settings.touchedSnips].map(([name, row]) => ({ name, row }));
    if (!set.length && !ai.length && !hosts.length && !keys.length && !snips.length) { return; }
    // `ask` は断られると null を返し、理由を状態行に出す。その理由をシートにも
    // 残すため、直前のメッセージを拾う。
    const refused = () => {
        settings.failed = status.msg || tr('refused', '断られました');
        drawSettingsFoot();
    };
    if (snips.length) {
        const s2 = await ask('settings_snips_write', { snips });
        if (!s2) { refused(); return; }
    }
    // キーも別の呼び出しである。書く先が `keymap.lua` のことがある。
    if (keys.length) {
        const k = await ask('settings_keys_write', { keys });
        if (!k) { refused(); return; }
    }
    // **ホストは別の呼び出し。** 書く先が `init.lua` とは限らない
    // （`ssh.lua` があればそちら）ので、どちらに何を書くかを混ぜない。
    if (hosts.length) {
        const h = await ask('settings_hosts_write', { hosts });
        if (!h) { refused(); return; }
    }
    let r = { path: settings.ssh.writes, backup: '' };
    if (set.length || ai.length) {
        r = await ask('settings_write', { set, ai });
        if (!r) { refused(); return; }
    }
    // **設定を直したら、読み直す。** cian で最頻のバグは「設定を直したのに
    // 適用されない」で、書いたあと画面が古い値を出し続けるのもその一種である。
    await openSettings();
    say(tr(`saved into ${r.path}. the previous file is ${r.backup}`,
           `${r.path} に保存しました。直前の中身は ${r.backup} にあります`));
}
