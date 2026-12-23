'use strict';
// AI との会話の画面と、書体の選択を処理する。

const chat = { on: false, log: [], pending: false, title: '',
               /// 次の質問に添える貼り付けた画像を、base64 の PNG で持つ。送信したら空にする（端末版の `chat_attachments` と同じ）。
               /// 画像を後の質問にも添えると、関係の無い画像をもとに AI が答えるためである。
               images: [] };

/// 会話のパネルを開閉する唯一の入口である。ヒントの行は `chat.on` を読むため、変数と要素を同時に切り替える。
/// 2つがずれると、ヒントの行が表示するキーと実際に動くキーが食い違うためである。
function setChatOn(on) {
    // 会話の記録を消す前に、会話を履歴に保存する。発言のたびに保存すると、同じ会話が長さ違いで何件も履歴に並ぶためである。
    if (!on && chat.on) archiveChat();
    chat.on = on;
    el.chat.hidden = !on;
    if (!on) {
        chat.log = [];
        chat.pending = false;
        chat.images = [];
        el.cIn.value = '';
        el.cIn.blur();
    }
    drawHints();
}

/// 開いている会話を `ai_history.json` に書き込む。端末版も同じファイルを読み、どちらの前端の会話も同じ履歴から探せるようにする。
/// AI が1回も答えていない会話は保存しない。
function archiveChat() {
    if (!chat.log.some((m) => !m.user)) return;
    ask('aihistory', {
        do: 'save',
        chat: {
            mode: 'Ai',
            skin: { title: chat.title || tr('Chat', 'チャット'), simple: true },
            log: chat.log.map((m) => (m.sent ? { user: m.user, text: m.text, sent: m.sent }
                                             : { user: m.user, text: m.text })),
        },
    });
}

/// 会話のパネルで `Ctrl+R` を押下すると、過去の会話を新しい順に表示する。Enter で開き直し、`d` で削除する（端末版の `AiHistory` と同じ）。
async function openChatHistory() {
    const r = await ask('aihistory', { do: 'list' });
    if (!r) return;
    if (!r.chats.length) {
        say(tr('no conversations yet', 'まだ会話はありません'));
        return;
    }
    const rows = r.chats.map((c) => ({
        n: `${c.turns}`,
        label: c.title,
        sub: c.skin || '',
        at: c.at,
    }));
    // 会話のパネルを閉じずに隠す。`#report` の z-index は 11、会話のパネルは 12 で、一覧が会話の裏に開くためである。
    // 会話の状態は変えず、何も選ばずに Esc を押下した場合は `leave` で会話のパネルを戻す。
    el.chat.hidden = true;
    show(tr('Past conversations', '過去の会話'), tr('newest first', '新しい順'), rows, {
        foot: tr('Enter reopen   d forget   Esc back', 'Enter 開き直す   d 削除   Esc 戻る'),
        leave: () => { el.chat.hidden = !chat.on; if (chat.on) el.cIn.focus(); },
        pick: async (row) => {
            const one = await ask('aihistory', { do: 'load', at: row.at });
            if (!one) return;
            closeReport();
            el.chat.hidden = !chat.on;
            openChat(one.skin?.title || tr('Chat', 'チャット'));
            chat.log = (one.log || []).map((m) => ({ user: m.user, text: m.text, sent: m.sent }));
            drawChat();
            el.cIn.focus();
        },
        act: {
            d: async () => {
                const row = report.rows[report.at];
                if (!row) return;
                const gone = await ask('aihistory', { do: 'delete', at: row.at });
                if (!gone) return;
                closeReport();
                openChatHistory();
            },
        },
    });
}

/// 会話を開く。`seed` は最初の発言（調べるログや説明する差分）で、`:ai` の場合は無い。`sent` は AI に実際に送る内容である。
/// エンジンが送る内容を作るコマンド（`:ailog`・`:aierror`）では `sent` を渡さない。ウィンドウ版は送った内容を知らないためである。
function openChat(title, seed = null, sent = null) {
    // 前の会話を先に履歴へ保存する（端末版の `start_ai_chat_as` と同じ）。同じ会話を2回保存しても、エンジンが1件にまとめる。
    if (chat.on) archiveChat();
    chat.title = title;
    chat.log = seed ? [{ user: true, text: seed, sent: sent || undefined }] : [];
    chat.pending = !!seed;
    chat.images = [];
    setChatOn(true);
    el.cName.textContent = title;
    el.cAbout.textContent = tr("the AI's answers. check them before you use them",
                               'AI の答え。確かめてから使ってください');
    drawChatHint();
    el.cIn.value = '';
    drawChat();
    el.cIn.focus();
}

/// 入力欄の下の行に、キーと、次の質問に添える画像の件数を表示する。件数を表示しないと、利用者が同じ画像をもう一度貼り付けるためである。
function drawChatHint() {
    const keys = tr('Enter send   Shift+Enter newline   Ctrl+R history   Esc close',
                    'Enter 送信   Shift+Enter 改行   Ctrl+R 履歴   Esc 閉じる');
    const n = chat.images.length;
    el.cHint.textContent = n
        ? tr(`${n} image(s) attached to the next question   ·   ${keys}`,
             `次の質問に画像 ${n} 枚   ·   ${keys}`)
        : keys;
}

function drawChat() {
    const frag = document.createDocumentFragment();
    for (const m of chat.log) {
        const div = document.createElement('div');
        div.className = 'cturn ' + (m.user ? 'you' : 'ai');
        const who = document.createElement('span');
        who.className = 'cwho';
        // 話者の名前は端末版と同じ2つにする。`parity.py` が両前端の語を照合するためである。
        who.textContent = m.user ? tr('you', 'あなた') : 'AI - simple';
        const body = document.createElement('div');
        body.className = 'ctext';
        body.textContent = m.text;
        div.append(who, body);
        frag.append(div);
    }
    if (chat.pending) {
        const w = document.createElement('div');
        w.className = 'cturn ai cwait';
        w.textContent = tr('thinking…', '考えています…');
        frag.append(w);
    }
    el.cBody.replaceChildren(frag);
    // 最新の発言まで、常にスクロールする。スクロールの位置を保つと、届いた答えが画面の外に表示されるためである。
    el.cBody.scrollTop = el.cBody.scrollHeight;
    drawChatHint();
    // キーの案内の行も描き直す。Esc は、答えの待機中は中断、待機していない場合は会話を閉じる操作のためである。
    drawHints();
}

/// 入力した質問を、会話の記録と一緒に送る。`prior` は質問の前までの記録である。
/// エンジンが質問を記録に足すため、質問を含む記録を送ると、質問が2回送られる。
async function sendChat() {
    const text = el.cIn.value.trim();
    if (!text || chat.pending) return;
    el.cIn.value = '';
    el.cIn.style.height = '';
    await askChat(text);
}

async function askChat(text) {
    const prior = chat.log.map((m) => ({ user: m.user, text: m.sent || m.text }));
    chat.log.push({ user: true, text });
    chat.pending = true;
    drawChat();
    const images = chat.images;
    chat.images = [];
    const r = await ask('ai', {
        pane: state.focus,
        what: 'text',
        system: 'You are a concise assistant embedded in a file manager. '
              + 'Answer briefly in plain text.',
        prior,
        text,
        images,
    });
    if (!r) { chat.pending = false; drawChat(); return; }
    answerIntoChat();
}

/// 次の AI の答えを、開いている会話のパネルに渡す。AI を使う5つのコマンドは、どれも答えを会話のパネルに表示する。
function answerIntoChat() {
    aiWaiting = (answer) => {
        // 待機を中断した場合は、届いた答えを表示しない。エンジンは中断を知らずに答えを送り、答えが「中断しました」の行の下に入るためである。
        if (!chat.pending) return;
        chat.pending = false;
        // 答えの待機中に会話のパネルを閉じた場合も、届いた答えを無視する。空にした記録に入れると、次の会話に関係の無い発言が残るためである。
        if (!chat.on) return;
        chat.log.push({ user: false, text: String(answer) });
        drawChat();
        el.cIn.focus();
    };
}

/// 会話のパネルのキーを処理する。会話のパネルが扱わないキーは入力欄に任せ、入力・選択・Ctrl+V を入力欄の標準の動作で行う。
function chatKey(e) {
    if (e.key === 'Escape') {
        e.preventDefault();
        // 1回目の Esc は答えの待機を中断し、会話は開いたままにする。2回目の Esc で閉じる（端末版の `cancel_ai_pending` と同じ）。
        // 答えが遅い場合に Esc を押下して、会話まで消さないためである。
        if (chat.pending) {
            chat.pending = false;
            // 待機だけを止め、Python のワーカーは止めない。エンジンが質問を渡した後の子プロセスを中断する手段が無いためである。
            aiWaiting = null;
            chat.log.push({ user: false, text: tr('⚠ cancelled', '⚠ 中断しました') });
            drawChat();
            el.cIn.focus();
            return;
        }
        setChatOn(false);
        // 会話のパネルはビューアから開く場合がある。ビューアは閉じていないため、会話のパネルを隠せばビューアが表示される。
        if (!viewer.on) refresh();
        return;
    }
    // Enter で送信し、Shift+Enter で改行する（端末版と同じ）。貼り付けたスタックトレースのような複数行の質問を入力できるようにするためである。
    if (e.key === 'Enter' && !e.shiftKey && !e.altKey) {
        e.preventDefault();
        sendChat();
        return;
    }
    // Ctrl+R で過去の会話を開く。キーは端末版と同じにする。
    if (e.key === 'r' && mod(e)) {
        e.preventDefault();
        openChatHistory();
        return;
    }
    // ほかのキーは入力欄に入力する。入力の後に、入力欄の高さを中身に合わせる。
    queueMicrotask(growChatInput);
}

/// 会話のパネルにスクリーンショットを貼り付ける。端末版の Alt+V ではなく `paste` のイベントで受け取る。
/// ウィンドウでは Ctrl+V でクリップボードの画像も貼り付けるためである。文字の貼り付けは標準の動作のままにする。
el.cIn.addEventListener('paste', (e) => {
    const items = [...(e.clipboardData?.items || [])];
    const pics = items.filter((i) => i.type.startsWith('image/'));
    if (!pics.length) return;
    e.preventDefault();
    for (const item of pics) {
        const file = item.getAsFile();
        if (!file) continue;
        const reader = new FileReader();
        reader.onload = () => {
            // `data:image/png;base64,` の後の部分だけをエンジンに送る。エンジンは中身を一時の PNG に書き込み、Python の処理はパスで読む。
            const at = String(reader.result).indexOf(',');
            if (at < 0) return;
            chat.images.push(String(reader.result).slice(at + 1));
            drawChatHint();
            say(tr(`image attached (${chat.images.length})`, `画像を添付しました（${chat.images.length} 枚）`));
        };
        reader.readAsDataURL(file);
    }
});

/// 入力欄の高さを中身に合わせる。上限は CSS が決める。
/// 先に高さを `auto` に戻す。`scrollHeight` は現在の高さより小さくならず、行を消しても入力欄が縮まないためである。
function growChatInput() {
    el.cIn.style.height = 'auto';
    el.cIn.style.height = `${el.cIn.scrollHeight}px`;
}

/// 書体 `name` が実際に入っているかを、文字の幅を測って判定する。`document.fonts.check()` は無い名前にも true を返すためである。
/// 3つの総称の書体と比べ、どれとも幅が違う場合に、書体があると判定する。試験の文字列には欧文と日本語を混ぜる。
function faceIsHere(name) {
    if (!name || /^(monospace|serif|sans-serif|ui-monospace|system-ui)$/i.test(name)) return false;
    const c = faceIsHere.ctx || (faceIsHere.ctx = document.createElement('canvas').getContext('2d'));
    const probe = 'MMMMMWWWWWiiiii日本語0123';
    const quoted = `"${name.replace(/"/g, '')}"`;
    return ['monospace', 'serif', 'sans-serif'].some((generic) => {
        c.font = `72px ${generic}`;
        const alone = c.measureText(probe).width;
        c.font = `72px ${quoted}, ${generic}`;
        return c.measureText(probe).width !== alone;
    });
}

/// `cian.font{ face = "…" }` で指定した書体を、書体の候補の先頭に置く。index.html の候補は後ろに残し、欧文だけの書体でも日本語を描けるようにする。
/// 書体が無い場合もブラウザは警告を出さないため、指定した名前を記録し、起動時に実際の書体と比べる。比べた結果は別の処理が表示する。
function applyFace(name) {
    const face = typeof name === 'string' ? name.trim() : '';
    if (!face) return;
    cfg.faceAsked = face;
    document.documentElement.style.setProperty('--user-face', `"${face.replace(/"/g, '')}"`);
}

/// 一覧に実際に使われた書体の名前を返す。ブラウザは候補のうち最初に入っている書体を使うため、指定どおりとは限らない。
/// 書体があるかは、`faceIsHere` で幅を測って判定する。
function resolvedFace() {
    const asked = getComputedStyle(document.body).fontFamily.split(',');
    for (const raw of asked) {
        const name = raw.trim().replace(/^["\']|["\']$/g, '');
        if (faceIsHere(name)) return name;
    }
    return tr('(none of them. the browser chose)', '(どれも入っていないため、ブラウザが選びました)');
}
