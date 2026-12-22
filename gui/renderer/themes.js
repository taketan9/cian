'use strict';
// テーマの選択と、文字の表示幅の表を持つ。

/// `:theme` — pick a look by name, rather than cycling to it.
///
/// The switches menu walks them, which is right when there are four. Naming
/// one is what you want when you know which.
/// Every palette, the window's own three and cian-tui's eighteen, in one
/// list — because from where a person stands there is one question here.
function themeRows() {
    const rows = LOOKS.map(([, label], i) => ({
        n: !palette && i === look ? '●' : '',
        label,
        look: i,
    }));
    for (const name of palettes.keys()) {
        // No light/dark column: the gallery is live, so which way round a
        // palette goes is on the screen behind the list. A word saying so
        // would be describing what you can see.
        rows.push({ n: palette === name ? '●' : '', label: name, palette: name });
    }
    return rows;
}

/// Wear this one. `keep` is false while the cursor is only passing over it —
/// trying on eighteen palettes should not write eighteen settings.
function pickTheme(row, keep = true) {
    if (row.palette) {
        setPalette(row.palette, keep);
        if (keep) say(tr(`theme: ${row.palette}`, `配色: ${row.palette}`));
    } else {
        palette = null;
        setLook(row.look, keep);
        if (keep) say(tr(`theme: ${LOOKS[row.look][1]}`, `配色: ${LOOKS[row.look][1]}`));
    }
    // Move the ● with the choice. It used to be drawn once, when the list
    // opened, and then sat on whatever had been chosen before — pointing at
    // the wrong row of a list whose whole point is which row is on.
    if (report.on) {
        for (const r of report.rows) {
            r.n = (r.palette ? palette === r.palette : !palette && r.look === look) ? '●' : '';
        }
        drawReport();
    }
}

async function cmdTheme(name) {
    if (name) {
        const want = name.toLowerCase();
        if (palettes.has(want)) { setPalette(want); say(tr(`theme: ${want}`, `配色: ${want}`)); return; }
        const at = LOOKS.findIndex(([v, label]) =>
            v === name || label === name || (v || 'hakuji').startsWith(want));
        if (at >= 0) { setLook(at); say(tr(`theme: ${LOOKS[at][1]}`, `配色: ${LOOKS[at][1]}`)); return; }
        // Named, not "no such theme": what was typed is the one thing the
        // person knows about, so the near misses are worth more than the
        // refusal.
        const near = [...palettes.keys()].filter((k) => k.includes(want)).slice(0, 4);
        say(near.length ? `${name}?. ${near.join('  ')}` : tr(`there is no theme called ${name}`, `${name} という配色はありません`), true);
        return;
    }
    // What was on before the gallery opened, so Esc can put it back. The
    // foot says "Esc 戻す" and a promise on the screen has to be kept.
    const was = palette ? { palette } : { look };
    const rows = themeRows();
    show(tr('Themes', '配色'), tr(`${rows.length}. the top ${LOOKS.length} are this window's, the rest are cian-tui's`, `${rows.length} 種。上の ${LOOKS.length} つはウィンドウ版のもの、あとは cian-tui のもの`),
        rows, {
            filter: true,
            // いま着ているものの上で開く。`●` と同じ行である。
            at: Math.max(0, rows.findIndex((r) => r.n === '●')),
            hint: tr('type to narrow (dracula, light, …)', 'フィルタ（dracula, light, …）'),
            foot: tr('type to narrow   ↑↓ dresses the window as you pass   Enter keep   Esc put it back', 'フィルタ   ↑↓ 選ぶとその場で変わります   Enter 決定   Esc 戻す'),
            // Live, as the terminal build's gallery is: a palette is a thing
            // you look at, and choosing one from a list of names without
            // seeing it is choosing by memory.
            move: (row) => pickTheme(row, false),
            pick: (row) => { closeReport(); pickTheme(row); },
            leave: () => pickTheme(was, false),
        });
}

/// `背景色` — one pane's ground, from the fourteen cian-core publishes.
///
/// A menu rather than the report, because the report is the whole window and a
/// colour you cannot see while choosing it is a colour chosen by name. The
/// sheet leaves the panes visible, so `↑↓` really does dress the pane.
function cmdPaneGround() {
    const which = state.focus;
    const was = paneSkin[which].ground;
    const wear = (row) => { paneSkin[which].ground = row.color; paintPane(which); };
    const rows = grounds.map((g) => ({
        label: g.name,
        value: (g.color || null) === was ? '●' : '',
        color: g.color || null,
        run: () => { closeMenuChosen(); say(tr(`ground: ${g.name}`, `背景色: ${g.name}`)); },
    }));
    const at = Math.max(0, rows.findIndex((r) => r.color === was));
    openMenu({
        key: '',
        foot: tr(`the ${which === 'left' ? 'left' : 'right'} pane   ↑↓ dresses it as you pass   Enter keep   Esc put it back`, `${which === 'left' ? '左' : '右'}のペイン   ↑↓ 選ぶとその場で変わります   Enter 決定   Esc 戻す`),
        stay: false,
        rows: () => rows,
        at: () => at,
        move: wear,
        leave: () => { paneSkin[which].ground = was; paintPane(which); },
    });
    // The cursor starts on the current colour, so nothing changes until it moves.
}

/// `テーマ（このペイン）` — a palette for one listing only.
///
/// cian-tui's `ThemePickPane`, including the way out: the first row clears the
/// override rather than being another palette, so the way back is in the same
/// list as the way in.
function cmdPaneTheme() {
    const which = state.focus;
    const was = paneSkin[which].theme;
    const wear = (row) => { paneSkin[which].theme = row.palette || null; paintPane(which); };
    const rows = [{
        label: tr('clear (back to the window’s theme)', '解除（アプリ全体の配色に戻す）'),
        value: was ? '' : '●',
        palette: null,
        run: () => { closeMenuChosen(); say(tr('this pane’s theme cleared', 'このペインの配色を解除しました')); },
    }];
    for (const name of palettes.keys()) {
        rows.push({
            label: name,
            value: was === name ? '●' : '',
            palette: name,
            run: () => { closeMenuChosen(); say(tr(`this pane’s theme: ${name}`, `このペインの配色: ${name}`)); },
        });
    }
    const at = Math.max(0, rows.findIndex((r) => r.palette === (was || null)));
    openMenu({
        key: '',
        foot: tr(`the ${which === 'left' ? 'left' : 'right'} pane only   ↑↓ dresses it as you pass   Enter keep   Esc put it back`, `${which === 'left' ? '左' : '右'}のペインだけ   ↑↓ 選ぶとその場で変わります   Enter 決定   Esc 戻す`),
        stay: false,
        rows: () => rows,
        at: () => at,
        move: wear,
        leave: () => { paneSkin[which].theme = was; paintPane(which); },
    });
}

/// `:blame` — who last changed each line, in the gutter.
///
/// In the gutter rather than as a list, because the question is always about a
/// *particular* line: "when did this become like this". A separate window with

/// 表示の桁で切って詰める。**字数ではなく桁数である。**
///
/// `padEnd` は UTF-16 の単位で数えるので、全角の名前は詰まりが足りない。
/// `:blame` の欄は1行ごとに幅が決まるので、日本語のコミッタ名の行だけ
/// コードが右へずれて、欄がぎざぎざになる。
///
/// **表は手で書かない。** ここは長いこと East Asian Width の主な範囲を手で
/// 並べていて、**端末版の `unicode-width` と 11350 個の符号点で食い違って
/// いた**（全符号点を突き合わせて数えた）。目に見えたのは2つ:
///
///   ・`ｶﾞ`：半角カナの濁点 `U+FF9E` を1桁と数えていた。エンジンは0桁
///     （前の字にくっつく印）なので、シェルのカーソルが**打った字の途中**
///     に落ちた（`ｶﾞｷﾞｸﾞ` で3字ぶん手前）
///   ・`✅`：`U+2705` を1桁と数えていた。エンジンは2桁なので、カーソルが
///     1桁**右**へ流れた。絵文字の範囲は手書きの表が半分しか覆っていない
///
/// どちらも「全角と半角が混ざった行」でしか出ない。**桁の話は、桁のある
/// 場所でしか出ない**（`scripts/widths.py` の見出しと同じ）。
///
/// so the table below is generated from the same crate the engine uses —
/// `unicode-width` 0.2.2. `cell_width_matches_unicode_width`
/// (`crates/cian-core/src/textops.rs`) reads this file back and compares every
/// code point, so a table that drifts fails `cargo test`.
///
/// 詰め方は `始まりの間隔.長さ` を 16 進で並べたものである。前の範囲の終わりから
/// 何個あけて始まるか、そこから何個続くか。521 個の範囲が 2.4KB で入る。
const W_ZERO = unpackWidths(
    '0.1f 5f.20 d.0 252.6f 113.6 107.2c 1.0 1.1 1.1 1.0 3d.0 a.a 1.0 2e.14 10.0 65.6 2.5 2.1 1.3 21.0 '
    + '1.0 1e.1a 5b.a 3a.8 9.0 18.3 1.8 1.2 1.4 2b.2 34.1 5.8 2a.38 37.0 1.0 4.7 4.0 3.6 a.1 1d.0 3a.0 '
    + '1.0 2.3 8.0 9.0 a.1 1a.0 2.1 39.0 4.1 4.1 2.2 3.0 1e.1 3.0 b.1 39.0 4.4 1.1 4.0 14.1 16.5 1.0 '
    + '3a.0 1.1 1.3 8.0 7.2 a.1 1e.0 3b.0 1.0 c.0 9.0 28.0 3.0 37.0 1.2 5.2 1.3 7.1 b.1 1d.0 3a.0 2.1 '
    + '1.0 3.2 1.3 7.1 b.1 1c.1 39.1 1.0 2.3 8.1 8.0 a.1 1d.0 48.0 4.0 2.2 1.0 8.0 51.0 2.6 c.7 62.0 '
    + '2.8 b.6 49.1 1b.0 1.0 1.0 37.d 1.4 1.1 5.a 1.23 9.0 66.3 1.5 1.1 2.1 19.1 4.2 10.3 d.0 2.1 6.0 '
    + 'f.0 c2.9f 15d.2 3b2.3 1c.2 1d.1 1e.1 40.1 1.6 8.0 2.a 9.0 2d.4 75.1 22.0 76.2 4.1 9.0 6.2 db.1 '
    + '2.0 3a.0 1.6 1.0 1.0 2.7 6.9 2.0 30.2d 2.b 14.3 30.9 4.2 26.8 c.1 20.3 2.5 38.0 1.1 3.0 1.4 38.7 '
    + '2.1 98.2 1.c 1.6 4.0 6.0 3.1 c6.3f 20b.4 1a.4 31.f 60.20 bfe.2 ee.1f 22a.5 69.1 c9.0 750a.3 1.9 '
    + '20.1 50.1 110.0 3.0 4.0 19.1 5.0 97.1 1a.11 8.0 4.0 26.7 19.a 1.0 2c.2 30.0 2.3 2.1 2.0 24.0 '
    + '43.5 2.1 2.1 c.0 8.0 2f.0 33.0 1.2 2.1 5.1 1.0 2a.1 8.0 ee.0 2.0 4.0 2bc2.16 4.30 2322.0 2e1.f '
    + '10.f cf.0 9e.2 4f.8 204.0 e2.0 95.4 686.2 1.1 5.3 28.2 4.0 a5.1 23d.3 41.4 13d.1 4d.5 46.a 31.3 '
    + '7b.0 36.e 29.0 2.1 a.2 31.3 2.1 7.0 3d.2 24.4 1.7 3e.0 c.1 34.8 1.0 1.1 5.3 2.0 5f.2 2.3 6.0 2.0 '
    + '9d.0 3.7 15.1 39.1 1.0 1.0 c.0 9.0 e.6 3.4 43.0 2.5 1.0 2.0 1.2 4.4 e.1 55.7 2.2 1.0 17.0 51.0 '
    + '2.5 1.0 2.0 1.1 1.1 eb.0 2.3 6.1 1.1 1b.1 55.7 2.0 1.1 6a.0 1.0 2.7 65.0 1.0 2.3 1.4 103.8 1.1 '
    + 'f5.0 a.4 1.0 1.0 90.3 2.1 4.0 20.9 28.5 2.3 8.0 9.5 2.2 28.12 1.1 c6.0 1.2 1.0 c9.6 1.5 1.0 '
    + '52.15 2.6 1.1 1.1 7a.5 3.0 1.1 1.8 48.1 3.0 1.0 15b.1 b.2 33.4 5.2 17.0 14e5.0 6.e 2cc8.b 3.2 '
    + '9c0.4 3b.6 418.0 3f.3 51.0 b.1 4cab.1 1.3 125c.2d 2.16 21e.4 3.15 2.6 1e.3 94.2 7bb.36 4.31 8.0 '
    + 'e.0 16.4 1.e 550.6 1.10 2.6 1.1 1.4 64.0 a0.6 177.0 3d.3 1fc.3 fe.1 f3.0 2.0 7.1 5.0 1da.6 6d.6 '
    + 'c16b5.fff');
const W_WIDE = unpackWidths(
    '1100.5f 644.0 b75.1 d.1 be.3 3.0 2.0 209.1 15.1 1a.7 10.b 2b.0 a.5 3.0 d.0 8.1 11.1 5.1 8.0 5.0 '
    + '15.0 7.1 1.0 4.0 2.0 7.0 4.1 1c.0 23.0 1.0 4.2 1.0 3d.2 18.0 e.0 35b.1 33.0 4.0 32a.19 1.58 c.d5 '
    + '1a.39 6.e 2.55 4.64 5.2a 1.32 1.29 1.55 9.2f 1.27 8.723c 3.36 499.1c 283.2ba3 215c.1ff 310.9 '
    + '16.22 1.12 1.3 95.5f 7f.6 6ff9.3 e.4 9.1cd5 29.1f 61.72 21fd.3 1.6 1.1 1.122 f.0 1d.2 2.0 e.3 '
    + '8.18b 2004.56 9.16 1c8d.0 ca.0 be.0 2.9 65.2 d.2b 4.8 7.1 e.5 9a.20 c.8 1.45 1.15 c.2a 4.4 c.10 '
    + '3.0 3.46 1.0 1.ba 2.3e d.3 1.17 12.0 1a.1 d.0 56.54 30.45 6.0 3.2 2.3 3.3 b.1 7.8 e3.b 4.0 '
    + '11b.2e 1.9 1.b8 70.c 3.a 3.38 1.0 4.f 2.b 4.9 507.fffd 2.fffd');

/// `始まりの間隔.長さ` の並びを、`[始まり, 終わり, …]` の平らな配列に戻す。
function unpackWidths(s) {
    const out = [];
    let at = -1;
    for (const part of s.split(' ')) {
        const dot = part.indexOf('.');
        const a = at + parseInt(part.slice(0, dot), 16) + 1;
        const b = a + parseInt(part.slice(dot + 1), 16);
        out.push(a, b);
        at = b;
    }
    return Int32Array.from(out);
}

/// `c` がその表の範囲に入っているか。範囲は昇順なので二分で探す。
function inWidthTable(t, c) {
    let lo = 0;
    let hi = (t.length >> 1) - 1;
    while (lo <= hi) {
        const mid = (lo + hi) >> 1;
        if (c < t[mid * 2]) hi = mid - 1;
        else if (c > t[mid * 2 + 1]) lo = mid + 1;
        else return true;
    }
    return false;
}

function cellWidth(s) {
    let n = 0;
    for (const ch of s) {
        const c = ch.codePointAt(0);
        // 英数字が大半なので、表を引く前に通す。`0x20` より下は制御文字で、
        // そこは表（幅0）に任せる。
        if (c >= 0x20 && c < 0x7f) { n += 1; continue; }
        // クメール語の `៘`。**3桁ある字はこれ1つだけ**で、表に入れると
        // 範囲の形が崩れるので、ここに書く（`unicode-width` も特別扱い）。
        if (c === 0x17d8) { n += 3; continue; }
        n += inWidthTable(W_ZERO, c) ? 0 : inWidthTable(W_WIDE, c) ? 2 : 1;
    }
    return n;
}


/// `cellWidth` で `cells` 桁ちょうどにする。
///
/// **切るのも桁で。** 全角の途中で切ると1桁足りない枠になるので、入らない
/// ときは1桁ぶんの空白で埋めて幅を合わせる。
function padCells(s, cells) {
    let out = '';
    let w = 0;
    for (const ch of s) {
        const cw = cellWidth(ch);
        if (w + cw > cells) break;
        out += ch;
        w += cw;
    }
    return out + ' '.repeat(cells - w);
}
