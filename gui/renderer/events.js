'use strict';
// エンジンが問い合わせなしに送る通知（進捗・完了・シェルの出力など）を受ける。

/// What the engine says unasked.
///
/// **Nothing was listening.** The bridge has offered `onEvent` since the spine
/// went in, and the renderer never subscribed — so a copy said "0 / 1" and
/// then sat there for ever, the panes did not reload when it finished, and a
/// job that failed reported nothing at all. The engine had been refusing to
/// copy a directory into itself, correctly and in silence.
window.cian.onEvent(async (msg) => {
    switch (msg.event) {
        case 'progress':
            // A transfer's op is not known until its first event says so.
            if (running && running.op === null) running.op = msg.op;
            if (!running || msg.op !== running.op) return;
            running.done = msg.done;
            running.total = Math.max(msg.total, running.total);
            running.bytes = msg.bytes ?? 0;
            running.bytesTotal = msg.bytes_total ?? 0;
            running.ms = msg.ms ?? 0;
            running.path = msg.path || '';
            prog.stalledAt = performance.now();
            drawProg();
            say(tr(`${running.verb}… ${msg.done} / ${running.total}  ${base(msg.path)}`, `${running.verb}中… ${msg.done} / ${running.total}  ${base(msg.path)}`));
            return;

        case 'done': {
            // A transfer clears its own bar where it was started — it is
            // awaited there, and the reply is what reloads the panes.
            if (running && running.kind === 'transfer' && msg.op === running.op) return;
            if (!running || msg.op !== running.op) {
                // A job cancelled while it was still in the queue: it never
                // ran, so nothing here is tracking it, and it still has to be
                // said — silence would read as "the cancel did not take".
                if (msg.cancelled) say(tr(`#${msg.op} cancelled`, `#${msg.op} を取り消しました`));
                return;
            }
            const verb = running.verb;
            running = null;
            hideProg();
            // Awaited, because the listings speak too — and whichever of the
            // two says its piece last is the one that stays on screen.
            await reread();
            // The marks were the *instruction*, and the instruction has been
            // carried out — cian-tui clears them here too (`actions.rs:3013`,
            // right after its own `reload_both`). The window never said so:
            // it relied on the engine's `list` rebuilding the pane from
            // scratch, which cleared the marks as a side effect and took the
            // history, the sort and the hidden-file setting with them. With
            // `list` fixed to walk rather than rebuild, this has to be asked
            // for out loud, which is where it belonged anyway.
            await ask('unmarkall', { pane: state.focus }).then((p) => {
                if (!p) return;
                state[state.focus] = p;
                draw(state.focus);
            });
            if (msg.cancelled) say(tr(`${verb} stopped (${msg.ok} done)`, `${verb}を中止しました（${msg.ok} 件は済み）`), true);
            // **Permission denied on Windows is a question, not a verdict.**
            // cian-tui raises `ConfirmElevate` here and offers to run the same
            // transfer as administrator; this build printed the error and
            // stopped, which on a managed machine is most of what a copy into
            // Program Files ever says. Asked rather than done: a UAC prompt
            // nobody asked for is worse than the error.
            else if (msg.elevate) { await offerRetry(msg, verb); }
            // Every failure, named. A count of them tells you something went
            // wrong without telling you what, which is the worst of both.
            else if (msg.errors.length) say(msg.errors.join('  /  '), true);
            else if (msg.skipped) say(tr(`${verb} ${msg.ok}, skipped ${msg.skipped}`, `${verb} ${msg.ok} 件、${msg.skipped} 件は飛ばしました`));
            else say(tr(`${verb} ${msg.ok} (${tookText(msg.ms)})`, `${verb} ${msg.ok} 件（${tookText(msg.ms)}）`));
            // The desktop is told too, for the job that outlasted your
            // attention — which is the only kind worth interrupting for.
            notifyDone(msg.ms ?? 0, status.msg);
            return;
        }

        // The checksums, now that they exist. Whatever was computed is shown
        // even when it was called off halfway: three sums out of ten are
        // three sums, and the heading says how it ended.
        case 'hash': {
            if (running && running.op === msg.op) {
                running = null;
                hideProg();
            }
            const rows = msg.rows || [];
            if (msg.cancelled && !rows.length) {
                say(tr('checksum stopped', 'チェックサムを中止しました'), true);
                return;
            }
            say(msg.cancelled
                ? tr(`checksum stopped (${rows.length} done)`, `チェックサムを中止しました（${rows.length} 件は済み）`)
                : tr(`${rows.length} checksums (${tookText(msg.ms)})`, `チェックサム ${rows.length} 件（${tookText(msg.ms)}）`));
            show(tr(`Checksum (${msg.kind})`, `チェックサム（${msg.kind}）`),
                tr(`${rows.length} items`, `${rows.length} 件`),
                rows.map((x) => ({ label: x.name, sub: x.sum })),
                { foot: tr('Esc close', 'Esc 閉じる') });
            return;
        }

        // A connection finished being made. Whoever asked for it is waiting
        // on a promise; a number nobody is waiting on is one that was
        // abandoned, and it is dropped rather than acted on.
        case 'connected': {
            if (!connectWaiting || connectWaiting.op !== msg.op) return;
            const hand = connectWaiting;
            connectWaiting = null;
            hand.resolve(msg);
            return;
        }

        case 'ai': {
            const hand = aiWaiting;
            aiWaiting = null;
            if (msg.error) { say(msg.error, true); return; }
            // A plain answer hands over its text; a structured one (rows and
            // a `what`) hands over the whole payload.
            if (hand) await hand(msg.rows ? msg : msg.answer);
            return;
        }

        case 'shell':
            if (term.on) drawShell(msg);
            return;

        case 'shellnote':
            say(msg.note, true);
            return;

        case 'shellexit':
            // A shell that ended by itself — `exit`, Ctrl+D, a crash. Its
            // pane goes; the others keep running. Nothing is asked, because
            // the person already said so by typing exit.
            if (term.on) await closePane(msg.id);
            return;

        case 'finding':
            if (finder.open) el.findFoot.textContent = tr(`${msg.found} so far…`, `${msg.found} 件を見ています…`);
            return;

        case 'found':
            if (!finder.open) return;
            // The walk is over. Left true, the very next drawHits() painted
            // "（まだ探しています）" over this line forever.
            finder.walking = false;
            el.findFoot.textContent = msg.capped
                ? tr(`stopped at ${msg.total}. narrow it down`, `${msg.total} 件で打ち切り。絞り込んでください`)
                : tr(`${msg.total}`, `${msg.total} 件`);
            rankNow();
            return;
    }
});
