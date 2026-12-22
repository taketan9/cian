'use strict';
// テーマの選択と、文字の表示幅の表を持つ。

/// `:theme` で、配色を名前で選ぶ。一覧には、ウィンドウ版の配色と端末版の配色をまとめて表示する。
/// T のメニューは配色を順に切り替えるため、配色の名前が分かっている場合は `:theme` の方が速い。
function themeRows() {
    const rows = LOOKS.map(([, label], i) => ({
        n: !palette && i === look ? '●' : '',
        label,
        look: i,
    }));
    for (const name of palettes.keys()) {
        // 明暗の列は置かない。一覧の裏の画面に配色をその場で反映し、明暗は画面で分かるためである。
        rows.push({ n: palette === name ? '●' : '', label: name, palette: name });
    }
    return rows;
}

/// 選択した配色を適用する。カーソルが通過しただけの間は `keep` を false にし、設定を書き込まない。
function pickTheme(row, keep = true) {
    if (row.palette) {
        setPalette(row.palette, keep);
        if (keep) say(tr(`theme: ${row.palette}`, `配色: ${row.palette}`));
    } else {
        palette = null;
        setLook(row.look, keep);
        if (keep) say(tr(`theme: ${LOOKS[row.look][1]}`, `配色: ${LOOKS[row.look][1]}`));
    }
    // 選択に合わせて ● の位置を移す。一覧を開いた時点の位置のままだと、● が現在の配色と違う行を指すためである。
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
        // 該当しない名前は、入力した名前と近い候補を表示する。利用者が知っているのは入力した名前だけのためである。
        const near = [...palettes.keys()].filter((k) => k.includes(want)).slice(0, 4);
        say(near.length ? `${name}?. ${near.join('  ')}` : tr(`there is no theme called ${name}`, `${name} という配色はありません`), true);
        return;
    }
    // 一覧を開く前の配色を記録する。Esc で元の配色に戻すためである（一覧の下端に「Esc 戻す」と表示している）。
    const was = palette ? { palette } : { look };
    const rows = themeRows();
    show(tr('Themes', '配色'), tr(`${rows.length}. the top ${LOOKS.length} are this window's, the rest are cian-tui's`, `${rows.length} 種。上の ${LOOKS.length} つはウィンドウ版のもの、あとは cian-tui のもの`),
        rows, {
            filter: true,
            // いま着ているものの上で開く。`●` と同じ行である。
            at: Math.max(0, rows.findIndex((r) => r.n === '●')),
            hint: tr('type to narrow (dracula, light, …)', 'フィルタ（dracula, light, …）'),
            foot: tr('type to narrow   ↑↓ dresses the window as you pass   Enter keep   Esc put it back', 'フィルタ   ↑↓ 選ぶとその場で変わります   Enter 決定   Esc 戻す'),
            // 端末版と同じく、カーソルの位置の配色をその場で適用する。配色を見ずに名前だけで選ばせないためである。
            move: (row) => pickTheme(row, false),
            pick: (row) => { closeReport(); pickTheme(row); },
            leave: () => pickTheme(was, false),
        });
}

/// `背景色` で、現在のペインの背景色を cian-core の色から選ぶ。
/// 画面全体を覆う一覧ではなくメニューで表示する。ペインが見えたまま、↑↓ で背景色を確かめられるようにするためである。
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
    // カーソルは現在の色の行から始める。カーソルを動かすまで、背景色は変わらない。
}

/// メニューの「テーマ（このペイン）」で、現在のペインだけに配色を設定する（端末版の `ThemePickPane` と同じ）。
/// 一覧の先頭の行はペインごとの設定を解除する。設定する手段と解除する手段を同じ一覧に置くためである。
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

/// `:blame` は、各行の最終変更者を行番号の欄に表示する。処理は editorcommands.js の cmdBlame にある。

/// 文字の表示の桁を引く表である。エンジンと同じ `unicode-width` から作り、`cell_width_matches_unicode_width` が全符号点を照合する。
/// 表は `間隔.長さ` を 16 進で並べたもので、前の範囲の終わりから何個あけて始まり、何個続くかを表す。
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

/// 符号点 `c` が表 `t` の範囲に入っているかを返す。範囲は昇順のため、二分探索で探す。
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
        // 英数字が大半のため、表を引く前に1桁として数える。`0x20` より下の制御文字は、表（幅0）で数える。
        if (c >= 0x20 && c < 0x7f) { n += 1; continue; }
        // クメール語の `៘` は3桁ある唯一の字のため、表に入れずに個別に数える（`unicode-width` も個別に扱う）。
        if (c === 0x17d8) { n += 3; continue; }
        n += inWidthTable(W_ZERO, c) ? 0 : inWidthTable(W_WIDE, c) ? 2 : 1;
    }
    return n;
}


/// 文字列 `s` を `cellWidth` で数え、`cells` 桁ちょうどにする。
/// 全角の字が入らない場合は、1桁の空白で埋めて幅を合わせる。全角の途中で切ると、枠が1桁足りなくなるためである。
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
