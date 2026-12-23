'use strict';
// 起動の引数の読み方を持つ。Electron を起動せずに試験できるように、main.js から分けてある。

/// 起動の引数から、最初に開くフォルダを選ぶ。`-` で始まらない最初の1つで、無ければ null を返す。
/// 開発用の起動だけは、2つ目の引数がアプリのパスになるため、3つ目から探す。
function startFolder(argv, defaultApp) {
    // Chromium のスイッチはどの位置にも来るため、位置ではなく `-` で見分ける。
    return argv.slice(defaultApp ? 2 : 1).find((a) => !a.startsWith('-')) || null;
}

module.exports = { startFolder };
