'use strict';
// 設定画面を表示し、編集した設定を保存する。

/// 設定画面は `init.lua` を直接編集する。別の設定ファイルを増やすと、どちらの設定が適用されるかが分からなくなるためである。
/// 項目はスキーマ（`cian-lua` の `Options`）から作り、編集した項目だけをエンジンへ送る。読めないファイルは保存させない。
const settings = {
    on: false,
    /// 保存を断られた理由を、パネルの中に残す。状態行の理由は次のメッセージで消えるためである。
    failed: null,
    /// エンジンから受け取った、設定の項目の一覧である。
    fields: [],
    /// AI の設定の欄の値である。`endpoint` が空の場合は、AI を未設定（オフ）として扱う。
    ai: {},
    /// 画面で変更した項目だけを入れる。値が `null` の項目は、init.lua から削除する。
    touched: new Map(),
    touchedAi: new Map(),
    /// init.lua を Lua として読めなかった理由である。理由がある間は保存させない。
    error: null,
    path: '',
    /// 設定画面で編集できない設定の一覧と、編集する場所である。表示しないと、利用者が設定できないものと判断するためである。
    elsewhere: [],
    /// SSH ホストの設定である。cian は `ssh.lua` を `init.lua` の直後に読むため、書き込み先は `cian.ssh{}` があるファイルにする。
    /// 書き込み先のファイルの名前は画面に表示する。
    ssh: { path: '', writes: '', hosts: [], worldReadable: false, error: null },
    /// 画面で変更したホストを `名前 → 行` で持つ。行が `null` のホストは削除する。
    touchedHosts: new Map(),
    /// キー割当の設定である。形は `{ path, writes, binds: [{action,label,key}] }` である。
    keys: { path: '', writes: '', binds: [], error: null },
    /// 画面で変更した割当を `動作 → キー` で持つ。キーが `null` の動作は、割当を外す。
    touchedKeys: new Map(),
    /// 割り当てるキーの入力を待っている動作である。待っていない場合は `null` にする。
    capturing: null,
    /// スニペットの設定である。形は `{ path, writes, snips: [{name,cmd,enter,confirm}] }` である。
    snips: { path: '', writes: '', snips: [], error: null },
    touchedSnips: new Map(),
    newSnips: [],
    /// 画面で追加し、まだ名前を入力していないホストの行である。
    newHosts: [],
};

/// init.lua に書いてある値を、入力欄に表示する形に変える。`"nvim"` → `nvim`、`8` → `8`、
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

/// 入力欄に表示する値を返す。画面で変更した場合は変更後の値、していない場合は init.lua の値である。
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

/// 設定画面の表示状態を切り替える唯一の関数である。2か所から変数を書くと、画面と状態がずれるためである（`setViewerOn` と同じ）。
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
    // AI は、`endpoint` を書いた場合にオンとして扱い、オンとオフの設定を別に置かない。状態を2か所に持つと、値が食い違うためである。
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
        + (aiOn ? '' : `<span class="sset">${esc(tr('off until an endpoint is set', 'エンドポイントを入力するまでオフです'))}</span>`)
        + '</summary>'
        + aiRow('endpoint', tr('Endpoint', 'エンドポイント'),
                tr('the gateway cian asks. empty means the AI stays off',
                   'cian が AI に接続する URL です。空の場合、AI はオフです'))
        + aiRow('model', tr('Model', 'モデル'),
                tr('on Azure and broker auth this is the deployment name, and it goes in the URL',
                   'Azure とブローカー認証では、デプロイ名を入力します。URL の一部になります'))
        + aiRow('auth_mode', tr('Auth', '認証'),
                tr('broker (Windows AAD), apikey, or mock (for development)',
                   'broker（Windows の AAD）、apikey、mock（開発者用）'))
        + aiRow('api_version', tr('API version', 'API バージョン'), tr('for example 2025-04-01-preview', '例: 2025-04-01-preview'))
        + aiRow('api_key', tr('API key', 'API キー'),
                tr('only with apikey. written into init.lua in the clear, like every other setting',
                   '認証が apikey の場合だけ使います。ほかの設定と同じく init.lua に平文で保存します'))
        + aiRow('api_base_url', tr('OpenAI-compatible base', 'OpenAI 互換のベース'),
                tr('for a gateway that takes the model in the body rather than the path',
                   'モデル名を URL ではなくリクエストの本文で受け取るゲートウェイに使います'))
        + aiRow('python', tr('Python', 'Python'), tr('the interpreter that runs the client', 'クライアントを動かすインタプリタです'))
        + '</details>';
    return ai;
}

// SSH のホストごとのフォームを並べた HTML を返す。
function settingsSshHtml(wasOpen) {
    const esc = seEsc;
    // SSH ホストは、ホスト1台ごとに1つのフォームで編集させる。配列を1行で編集させると、保存で設定が壊れるためである。
    // `users`（鍵やパスワードを含む）は表示だけにし、編集は init.lua で行う。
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
            + esc(gone ? tr('undo', '元に戻す') : tr('remove', '削除')) + '</button></div>'
            + f('name', tr('Name', '名前'), 'web1')
            + f('host', tr('Address', 'アドレス'), '10.0.1.11')
            + f('port', tr('Port', 'ポート'), '22')
            + f('notes', tr('Notes (given to the AI)', 'メモ（AI に渡ります）'), '', true)
            + (h.users
                ? `<div class="shelp">${esc(tr('users: ', 'users: '))}<code>${esc(h.users)}</code>　`
                  + esc(tr('edited in init.lua. keys and passwords keep their shape there',
                           'この画面では編集できません。鍵やパスワードの書き方を保つため、init.lua で編集してください')) + '</div>'
                : '')
            + '</div>';
    };
    const rows2 = settings.ssh.hosts.map((h, i) => hostRow(h, i))
        .concat(settings.newHosts.map((h, i) => hostRow(h, settings.ssh.hosts.length + i)))
        .join('');
    const sshWhere = settings.ssh.writes
        ? `<div class="shelp">${esc(tr('written into ', '書き込み先: '))}<code>${esc(settings.ssh.writes)}</code></div>`
        : '';
    // SSH の設定ファイルを誰でも読める場合は、警告を表示する。平文のパスワードを書いた利用者が、書いた直後に気付けるようにするためである。
    const sshWarn = settings.ssh.worldReadable
        ? `<div class="sbad">${esc(tr('this file is readable by anyone on this machine. chmod 600 it if it holds a password',
              'このファイルは、このパソコンのすべての利用者が読めます。パスワードを書く場合は chmod 600 を実行してください'))}</div>`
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
    // キー割当は、欄を押下した後の打鍵をそのまま割当にする。文字が要るため、`e.code` ではなく `e.key` を読む。
    // 割当は既定のキーへの追加であることを先頭に表示する。表示しないと、一覧に無いキーは使えないと判断されるためである。
    const keyRow = (b) => {
        const cur = settings.touchedKeys.has(b.action)
            ? settings.touchedKeys.get(b.action)
            : b.key;
        const waiting = settings.capturing === b.action;
        const shown = waiting
            ? tr('press a key…', 'キーを押下してください…')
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
        ? `<div class="shelp">${esc(tr('written into ', '書き込み先: '))}<code>${esc(settings.keys.writes)}</code></div>`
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
                'ここで割り当てたキーが優先されます。割り当てていないキーは既定のまま動作します。既定の一覧は ? で表示できます'))}</div>`
          + keysWhere + settings.keys.binds.map(keyRow).join('') + '</details>'
        : '';
    return keys;
}

// スニペットの欄を並べた HTML を返す。
function settingsSnipsHtml(wasOpen) {
    const esc = seEsc;
    // スニペットは、シェルへ送るコマンドに名前を付けたものである。同梱の見本に例が無いため、欄の横に例を表示する。
    const snipRow = (s, i) => {
        const t2 = settings.touchedSnips;
        const key = s.name || `__new${i}`;
        const cur = t2.has(key) ? (t2.get(key) || {}) : s;
        const gone = t2.has(key) && t2.get(key) === null;
        // コマンドの欄は複数行で入力させる。エンジンが文字をそのままシェルへ送るため、`cd` と `tail` のような2行も動く。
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
            + esc(gone ? tr('undo', '元に戻す') : tr('remove', '削除')) + '</button></div>'
            + f('name', tr('Name', '名前'), tr('what the picker shows', '一覧に表示する名前'))
            + f('cmd', tr('Command', 'コマンド'), 'tail -f /var/log/messages', true)
            + `<div class="shelp">${esc(tr('more than one line is fine. each line runs in turn',
                  '複数行を入力できます。上から順に実行します'))}</div>`
            + flag('enter', tr('Run at once', 'すぐ実行する'),
                   tr('no types it into the shell for you to look at first',
                      '「いいえ」を選択すると、シェルに入力するだけで実行しません'))
            + flag('confirm', tr('Ask first', '送る前に確認する'),
                   tr('for the ones you do not want to send by accident',
                      '誤って送ると困るコマンドで「はい」を選択します'))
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
              'シェルへ送るコマンドに名前を付けたものです。Ctrl+Shift+Enter か :snip で選択します'))}</div>`
        + (settings.snips.writes
            ? `<div class="shelp">${esc(tr('written into ', '書き込み先: '))}<code>${esc(settings.snips.writes)}</code></div>`
            : '')
        + snipRows
        + `<div class="srow"><button id="se-addsnip">${esc(tr('add a snippet', 'スニペットを追加'))}</button></div>`
        + '</details>';
    return snips;
}

// 設定画面では編集できない設定と、編集する場所を並べた HTML を返す。
function settingsElsewhereHtml(L, wasOpen) {
    const esc = seEsc;
    // 設定画面で編集できない設定も、編集する場所を表示する。表示しないと、設定が無いものと判断されるためである。
    // `scripts/settingscover.py` が、表示する設定と実装の設定の数を照合する。
    const others = settings.elsewhere.map((e) => `<div class="srow">`
        + `<div class="slabel">${esc(e.what[L])}<span class="sname">${esc(e.file)}`
        + (e.exists ? '' : `<span class="sonly">${esc(tr('not there yet', 'まだありません'))}</span>`)
        + '</span></div>'
        + `<div class="sin"><span class="sdef">${esc(e.how[L])}</span></div></div>`
        + (e.path ? `<div class="shelp"><code>${esc(e.path)}</code></div>` : '')).join('');
    const elsewhere = settings.elsewhere.length
        ? `<details class="sgrp" data-g="elsewhere"${wasOpen.has('elsewhere') ? ' open' : ''}>`
          + `<summary>${esc(tr('Edited elsewhere', 'この画面では編集できない設定'))}`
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

// 設定 f が init.lua に書いてあるかを返す。画面で変更した設定は、変更後の値で判断する。
// 読み込んだ値には計算した既定が混じるため、値の有無では数えない。
function seIsSet(f) {
    return (settings.touched.has(f.name)
        ? settings.touched.get(f.name) !== null && settings.touched.get(f.name) !== ''
        : f.written !== null && f.written !== undefined);
}

// 設定 f の1行（名前・入力欄・削除のボタン・説明）の HTML を返す。
// 既定値がある設定は、既定値を選択した状態で表示する。既定値が無い設定だけ、先頭に未設定の場合の動作を書いた選択肢を置く。
function settingsRowHtml(f, L) {
    const esc = seEsc;
    const isSet = seIsSet;
        const v = seValue(f);
        // init.lua に書いていない場合は、既定値を表示する。
        const shown = v !== '' ? v : (f.default_value ?? '');
        let input;
        const pick = (opts) => `<select data-k="${esc(f.name)}">`
            + (f.default_value ? ''
                : `<option value=""${shown === '' ? ' selected' : ''}>${esc(f.default[L])}</option>`)
            + opts.map(([val, label]) =>
                `<option value="${esc(val)}"${shown === val ? ' selected' : ''}>${esc(label)}</option>`).join('')
            + '</select>';
        if (f.kind === 'bool') {
            input = pick([['true', tr('on', 'オン')], ['false', tr('off', 'オフ')]]);
        } else if (f.kind === 'choice') {
            // 選択肢は `{ value, label }` で持つ。シェルだけは2つが違う（値は `powershell.exe`、表示は「Windows PowerShell」）。
            input = pick(f.choices.map((c) => [c.value, c.label]));
        } else {
            input = `<input type="text" data-k="${esc(f.name)}" value="${esc(v)}" `
                + `placeholder="${esc(f.default[L])}" autocomplete="off" spellcheck="false">`;
        }
        // init.lua に書いてある設定には、行を削除するボタンを付ける。既定の動作に戻せるようにするためである。
        const drop = isSet(f)
            ? `<button class="sdrop" data-drop="${esc(f.name)}" `
              + `title="${esc(tr('remove this line from init.lua', 'この行を init.lua から削除します'))}">`
              + esc(tr('remove', '削除')) + '</button>'
            : '';
        // 片方の前端にしか適用されない設定は、適用される前端を表示する。適用されない設定を、適用されるように見せないためである。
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
              'init.lua を Lua として読めません。修正するまで保存できません'))}\n${esc(settings.error)}</div>`
        : '';
    el.seBody.innerHTML = bad + cats.map((g, i) => {
        const n = g.items.filter(isSet).length;
        const open = wasOpen.has(g.name) || (first && i === 0);
        return `<details class="sgrp" data-g="${esc(g.name)}"${open ? ' open' : ''}>`
            + `<summary>${esc(g.name)}<span class="snum">${g.items.length}</span>`
            // 件数には「設定済み」を付ける。隣の項目数と並び、数だけでは何の件数か分からないためである。
            + (n ? `<span class="sset">${esc(tr(`${n} set`, `${n} 件設定済み`))}</span>` : '')
            + '</summary>' + g.items.map(rowHtml).join('') + '</details>';
    }).join('') + keys + ai + ssh + snips + elsewhere;

    bindSettingsBody();
    drawSettingsFoot();
}

// パネルの下のボタンは、キーでも操作できる処理を押下でも行えるようにする。設定画面を使う利用者は、Esc や Ctrl+S を知らない場合があるためである。
el.seSave.addEventListener('click', () => saveSettings());
el.seCancel.addEventListener('click', () => closeSettings());

function drawSettingsFoot() {
    const n = settings.touched.size + settings.touchedAi.size + settings.touchedHosts.size
        + settings.touchedKeys.size + settings.touchedSnips.size;
    // 書き込むファイルの名前を表示する。ホストは `ssh.lua` に書く場合があり、「init.lua に書きます」と表示すると実態と合わないためである。
    const where = [];
    if (settings.touched.size || settings.touchedAi.size) { where.push('init.lua'); }
    for (const [n2, w] of [[settings.touchedHosts.size, settings.ssh.writes],
                           [settings.touchedKeys.size, settings.keys.writes],
                           [settings.touchedSnips.size, settings.snips.writes]]) {
        if (!n2) { continue; }
        const f = (w || '').split(/[\\/]/).pop() || 'init.lua';
        if (!where.includes(f)) { where.push(f); }
    }
    // 保存を断られた場合は、理由をパネルの中に残す。状態行は次のメッセージで消えるためである。
    // 変更は残っているため、原因を直してもう一度保存できる。
    el.seFoot.textContent = settings.failed
        ? tr(`could not save: ${settings.failed}`, `保存できませんでした: ${settings.failed}`)
        : settings.error
            ? tr('read the file first', '先に init.lua を修正してください')
            : n
                ? tr(`${n} change(s). saved into ${where.join(' / ')}`,
                     `${n} 件の変更を ${where.join(' / ')} に書きます`)
                : tr('nothing changed yet', '変更はありません');
    el.seFoot.dataset.bad = settings.failed ? '1' : '';
    el.seSave.textContent = tr('Save', '保存');
    el.seCancel.textContent = tr('Close', '閉じる');
    el.seSave.disabled = !!settings.error || n === 0;
}

/// 打鍵を `cian.set_keymap` が受け取る綴りにする。利用者が入力した文字（`-` や `"` も含む）が要るため、`e.code` ではなく `e.key` を読む。
/// Shift は綴りに入れない（大文字が Shift を表す）。1文字にならないキー（F5・矢印・Enter）は受け付けず、理由を表示する。
function captureKey(e) {
    e.preventDefault();
    e.stopPropagation();
    const action = settings.capturing;
    if (e.key === 'Escape') {
        settings.capturing = null;
        drawSettings();
        return;
    }
    // 修飾キーだけの打鍵は無視する。組み合わせの入力の途中のためである。
    if (['Shift', 'Control', 'Alt', 'Meta'].includes(e.key)) { return; }
    // IME が入力を処理している間は、文字がウィンドウ版に届かないため、IME をオフにするよう表示する。
    if (e.key === 'Process' || e.isComposing) {
        say(tr('the input method has this key. turn it off and press again',
               'IME がこのキーを使っています。IME をオフにして、もう一度押下してください'), true);
        return;
    }
    if ([...e.key].length !== 1) {
        say(tr(`${e.key} cannot be bound. cian takes one character, with ctrl or alt in front`,
               `${e.key} は割り当てられません。1文字か、ctrl / alt と1文字の組み合わせを使えます`), true);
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
    // `ask` は断られると null を返し、理由を状態行に表示する。理由をパネルにも残すため、直前のメッセージを取得する。
    const refused = () => {
        settings.failed = status.msg || tr('refused', '拒否されました');
        drawSettingsFoot();
    };
    if (snips.length) {
        const s2 = await ask('settings_snips_write', { snips });
        if (!s2) { refused(); return; }
    }
    // キー割当も別の要求で書き込む。書き込み先が `keymap.lua` の場合があるためである。
    if (keys.length) {
        const k = await ask('settings_keys_write', { keys });
        if (!k) { refused(); return; }
    }
    // ホストは別の要求で書き込む。書き込み先が `init.lua` ではなく `ssh.lua` の場合があるためである。
    if (hosts.length) {
        const h = await ask('settings_hosts_write', { hosts });
        if (!h) { refused(); return; }
    }
    let r = { path: settings.ssh.writes, backup: '' };
    if (set.length || ai.length) {
        r = await ask('settings_write', { set, ai });
        if (!r) { refused(); return; }
    }
    // 保存の後は設定を読み直す。読み直さないと、画面が保存前の値を表示し続けるためである。
    await openSettings();
    say(tr(`saved into ${r.path}. the previous file is ${r.backup}`,
           `${r.path} に保存しました。直前の中身は ${r.backup} にあります`));
}
