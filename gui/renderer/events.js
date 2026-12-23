'use strict';
// エンジンが問い合わせなしに送る通知（進捗・完了・シェルの出力など）を受ける。

/// エンジンが自分から送る通知（進捗・完了・接続・シェルの終了）を受け取り、画面へ反映する。
/// 受け取らない場合、コピーは進捗のまま止まって見え、失敗した処理も何も報告しない。
window.cian.onEvent(async (msg) => {
    switch (msg.event) {
        case 'progress':
            // 転送の処理番号は、最初の通知が届くまで分からないため、届いた通知の番号を記録する。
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
            // 転送の進捗バーは、転送を始めた側が返事を待って消し、一覧を読み直す。
            if (running && running.kind === 'transfer' && msg.op === running.op) return;
            if (!running || msg.op !== running.op) {
                // キューの中で取り消された処理は、まだ動いていないため画面が追っていない。
                // それでも状態行に取り消したことを出す。出さないと、取り消しが動作しなかったように見えるためである。
                if (msg.cancelled) say(tr(`#${msg.op} cancelled`, `#${msg.op} を取り消しました`));
                return;
            }
            const verb = running.verb;
            running = null;
            hideProg();
            // 一覧を読み直し終えてから状態行を書く。一覧の読み直しも状態行に書くため、後から書いた方が画面に残る。
            await reread();
            // 処理が終わったら、フォーカスのあるペインのマークを外す（端末版と同じ）。
            // エンジンの `list` は一覧を作り直さずに更新するため、マークを外すには `unmarkall` を送る必要がある。
            await ask('unmarkall', { pane: state.focus }).then((p) => {
                if (!p) return;
                state[state.focus] = p;
                draw(state.focus);
            });
            if (msg.cancelled) say(tr(`${verb} stopped (${msg.ok} done)`, `${verb}を中止しました（${msg.ok} 件は済み）`), true);
            // Windows で権限が無くて失敗した場合は、管理者として同じ転送をやり直すかを利用者に確認する。
            // 利用者が頼んでいない UAC の確認を勝手に出さないためである。
            else if (msg.elevate) { await offerRetry(msg, verb); }
            // 失敗したファイルはすべて名前を出す。件数だけでは、何が失敗したかが分からないためである。
            else if (msg.errors.length) say(msg.errors.join('  /  '), true);
            else if (msg.skipped) say(tr(`${verb} ${msg.ok}, skipped ${msg.skipped}`, `${verb} ${msg.ok} 件、${msg.skipped} 件は飛ばしました`));
            else say(tr(`${verb} ${msg.ok} (${tookText(msg.ms)})`, `${verb} ${msg.ok} 件（${tookText(msg.ms)}）`));
            // デスクトップにも完了を通知する。長い処理の間に利用者が別の作業へ移っている場合のためである。
            notifyDone(msg.ms ?? 0, status.msg);
            return;
        }

        // チェックサムの結果を表示する。途中で止めた場合も、計算できた分を表示し、見出しに止めたことを書く。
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

        // 接続が終わった通知を、接続を頼んだ側の Promise へ渡す。待っている側がいない番号は、取り消された接続のため何もしない。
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
            // 文だけの返事は文を、行と `what` を持つ返事は通知の全体を、待っている側へ渡す。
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
            // シェルが `exit`・Ctrl+D・異常終了で終わった場合は、終わったシェルのペインだけを閉じる。
            // 利用者が `exit` を入力して終えたため、閉じる前の確認は出さない。
            if (term.on) await closePane(msg.id);
            return;

        case 'finding':
            if (finder.open) el.findFoot.textContent = tr(`${msg.found} so far…`, `${msg.found} 件見つかりました…`);
            return;

        case 'found':
            if (!finder.open) return;
            // 探索が終わったら `finder.walking` を false にする。true のままだと、drawHits() が「（まだ探しています）」を出し続ける。
            finder.walking = false;
            el.findFoot.textContent = msg.capped
                ? tr(`stopped at ${msg.total}. narrow it down`, `${msg.total} 件で打ち切り。絞り込んでください`)
                : tr(`${msg.total}`, `${msg.total} 件`);
            rankNow();
            return;
    }
});
