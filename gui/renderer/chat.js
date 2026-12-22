'use strict';
// AI との会話の画面と、書体の選択を持つ。

const chat = { on: false, log: [], pending: false, title: '',
               /// Images pasted for the *next* question, as base64 PNG. Sent
               /// with it and cleared then, as cian-tui's `chat_attachments`
               /// is — an image belongs to the question it was pasted for, and
               /// one that rode along with every later turn would be a
               /// screenshot answering questions it was not about.
               images: [] };

/// The one door. Everything that opens or closes the chat comes through here.
///
/// Written as a door because of what happened to the viewer: state set in
/// four places, one of which forgot the element, and a sheet that reported
/// itself open while nothing was drawn. The hint bar reads `chat.on`, so the
/// flag and the element have to move together or the keys it advertises are
/// not the keys that work.
function setChatOn(on) {
    // Put the conversation away before the log is cleared. Not on every turn:
    // a history that grows while you are still talking would show the same
    // exchange at four lengths.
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

/// Write the open conversation into `ai_history.json` — the *same* file the
/// terminal build reads.
///
/// Two stores would be the one place where "two programs wearing one name" is
/// not merely untidy: the reason to open a history is to find something you
/// asked before, and "before" does not know which build you were in.
///
/// Nothing is kept until the model has answered once. A window opened and shut
/// is not a conversation.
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

/// `Ctrl+R` in the chat: the conversations had before, newest first.
///
/// Enter reopens one, `d` forgets it — cian-tui's `AiHistory` popup, key for
/// key. The list is the engine's, which is the same file, which is the point.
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
    // **Out of the way, not closed.** `#report` is z-index 11 and the chat is
    // 12, so a list raised from in here would open *behind* the conversation
    // it was raised from — the exact accident that cost three rounds when
    // `#view` and `#report` shared a number and the sheet opened behind the
    // editor. The chat's state is untouched; only the element steps aside,
    // and `leave` brings it back for an Esc that chose nothing.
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

/// Open a conversation. `seed` is an opening turn already spoken — the log to
/// triage, the diff to explain — or nothing, for `:ai`.
///
/// `sent` is what that turn really was, when the readable version is a label
/// for something much larger. Left out for the doors the *engine* composes
/// (`:ailog`, `:aierror`): the window never sees what they sent, so a
/// follow-up there leans on the answer being in the transcript — which it is,
/// and which is what a follow-up usually refers to anyway.
function openChat(title, seed = null, sent = null) {
    // Put the previous conversation away first, as cian-tui's
    // `start_ai_chat_as` does. Deduped by the engine, so archiving the same
    // exchange twice is one row.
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

/// What the line under the input says, including anything waiting to go with
/// the next question.
///
/// An attachment nobody can see is an attachment nobody knows they made — and
/// the next thing they do is paste it again.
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
        // The same two names the terminal build prints. Not "User" and
        // "Assistant": `parity.py` compares the words, and two builds that
        // name the speakers differently are two programs.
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
    // The newest turn, always. A transcript that keeps its scroll where it
    // was is a transcript whose answer arrives off-screen.
    el.cBody.scrollTop = el.cBody.scrollHeight;
    drawChatHint();
    // …and the bar, because Esc means *stop* while an answer is coming and
    // *close* when none is. A label that says the wrong one of those is the
    // bar telling you which key to press to lose your transcript.
    drawHints();
}

/// Send what is typed, carrying the conversation it belongs to.
///
/// `prior` is the log *before* this question — the engine appends the
/// question itself, and a log that already holds it would send it twice.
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

/// Hand the next AI answer to the open chat.
///
/// The five doors that used to print into a read-only list all end here now.
/// A list you can only read was the whole of the window's AI: "and the bigger
/// one?" meant starting again with the context retyped.
function answerIntoChat() {
    aiWaiting = (answer) => {
        // Stopped waiting. The engine has no idea, so the answer still
        // arrives — pushed in, it would land under a "cancelled" line as if
        // the cancel had not happened.
        if (!chat.pending) return;
        chat.pending = false;
        // Closed while the answer was in flight. The engine has no idea a
        // window shut, so the reply still arrives; pushed onto a cleared log
        // it would be a stray turn waiting in the next conversation.
        if (!chat.on) return;
        chat.log.push({ user: false, text: String(answer) });
        drawChat();
        el.cIn.focus();
    };
}

/// The chat's own keys. Everything not claimed here is left to the textarea,
/// which is what makes typing, selecting and Ctrl+V work without writing any
/// of it out.
function chatKey(e) {
    if (e.key === 'Escape') {
        e.preventDefault();
        // First Esc stops a running answer and leaves the conversation open;
        // a second closes it. cian-tui's rule (`cancel_ai_pending`), and the
        // right way round — an answer that is taking too long is the common
        // reason to reach for Esc, and losing the transcript as well would
        // punish the impatience.
        if (chat.pending) {
            chat.pending = false;
            // What it *cannot* do is stop the python worker: it is a
            // subprocess the engine already handed the question to, and there
            // is nothing to interrupt it with. So this stops waiting, and
            // says that rather than implying the work stopped.
            aiWaiting = null;
            chat.log.push({ user: false, text: tr('⚠ cancelled', '⚠ 中断しました') });
            drawChat();
            el.cIn.focus();
            return;
        }
        setChatOn(false);
        // The viewer may be underneath — the chat can be opened from it. It
        // was never closed, so revealing it is the whole of putting it back.
        if (!viewer.on) refresh();
        return;
    }
    // Enter sends; Shift+Enter is a newline, as in the terminal build. A
    // question is usually one line and a pasted stack trace is not, and the
    // key that ends the sentence must not be the key that ends the paragraph.
    if (e.key === 'Enter' && !e.shiftKey && !e.altKey) {
        e.preventDefault();
        sendChat();
        return;
    }
    // The conversations had before. cian-tui's key, so the finger that knows
    // one build knows the other.
    if (e.key === 'r' && mod(e)) {
        e.preventDefault();
        openChatHistory();
        return;
    }
    // Anything else types. Grown after the key lands, so the box is the size
    // of what is in it rather than the size of what was in it.
    queueMicrotask(growChatInput);
}

/// A screenshot pasted into the conversation.
///
/// The `paste` event rather than a key of its own: in a window Ctrl+V means
/// "put what is on the clipboard here", and what is on it may be a picture.
/// cian-tui needs Alt+V because a terminal has already claimed Ctrl+V for
/// text — that is the terminal's constraint, not a rule worth copying into a
/// place that does not have it.
///
/// Text still pastes natively; only an image is intercepted.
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
            // `data:image/png;base64,XXXX` — the engine wants the payload, and
            // it writes it to a temp PNG because the python helper reads
            // paths. Sending the whole data URI would make it decode a
            // prefix it never asked for.
            const at = String(reader.result).indexOf(',');
            if (at < 0) return;
            chat.images.push(String(reader.result).slice(at + 1));
            drawChatHint();
            say(tr(`image attached (${chat.images.length})`, `画像を添付しました（${chat.images.length} 枚）`));
        };
        reader.readAsDataURL(file);
    }
});

/// Fit the input to its content, up to the cap the CSS sets.
///
/// Reset first: a textarea's `scrollHeight` never shrinks below the height it
/// already has, so measuring without clearing gives a box that only ever
/// grows — three lines deleted and the room for them stays.
function growChatInput() {
    el.cIn.style.height = 'auto';
    el.cIn.style.height = `${el.cIn.scrollHeight}px`;
}

/// Is this family actually here, in a way that can be believed?
///
/// **`document.fonts.check()` cannot answer this.** It reports whether the
/// *stack* can draw the text, so it says yes to a name no machine has ever
/// heard of — measured: `check('16px "Nonexistent Nerd Font XYZ"')`
/// is `true`. Everything built on it was reporting the first name in the list
/// and calling that the answer, which is the guess it was meant to replace.
///
/// So it is measured. The same string is drawn in `"<name>", <generic>` and in
/// `<generic>` alone; if the family exists it displaces the generic and the
/// width moves. Three generics, because a face that happens to match one of
/// them in metrics would look absent against that one — matching all three is
/// not a thing real faces do. The probe mixes wide Latin, narrow Latin and
/// 日本語 so a Latin-only face still parts from a CJK-capable generic.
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

/// Put the face `cian.font{ face = "…" }` named at the front of the queue.
///
/// **Only the front.** The stacks in index.html stay behind it, bundled face
/// included, because a chosen face is a preference about the letters cian
/// mostly draws and not a promise about every codepoint a listing can contain:
/// a Latin-only Nerd Font asked to draw 日本語 would otherwise fall through to
/// whatever the machine calls its default, which on Japanese Windows is 明朝 —
/// proportional, and this is a program that draws in columns.
///
/// Silence is the failure mode worth guarding: a face that is not installed
/// looks exactly like one that is, because the browser walks past it without a
/// word. So the name asked for is kept, and the opening line below compares it
/// with the one that actually drew.
///
/// **Not said from here.** It was, and it was never seen: the status line is
/// one slot, and the listing's own "9 件 / 9 件" lands after the config does.
/// A message that is written and immediately painted over is worse than no
/// message, because it looks like it was handled.
function applyFace(name) {
    const face = typeof name === 'string' ? name.trim() : '';
    if (!face) return;
    cfg.faceAsked = face;
    document.documentElement.style.setProperty('--user-face', `"${face.replace(/"/g, '')}"`);
}

/// Which face the listing actually got.
///
/// Naming a font is a request, not an instruction: the browser walks the list
/// and takes the first one installed, and if none is, the answer is whatever
/// the machine calls `sans-serif` — or worse, its default, which on Japanese
/// Windows is 明朝. That happened, and it took a person at the machine to
/// notice. A guess about type is not worth having when the answer can be
/// measured — and measuring is [`faceIsHere`], because the API that looks like
/// it answers this does not.
function resolvedFace() {
    const asked = getComputedStyle(document.body).fontFamily.split(',');
    for (const raw of asked) {
        const name = raw.trim().replace(/^["\']|["\']$/g, '');
        if (faceIsHere(name)) return name;
    }
    return tr('(none of them. the browser chose)', '(どれも入っていないので、ブラウザが選びました)');
}
