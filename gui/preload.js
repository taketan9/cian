'use strict';
// 画面（renderer）が呼べる関数を、エンジンへの問い合わせと画面の操作に限る。
// ファイルシステム・子プロセス・`require` を画面に渡さないためである。

const { contextBridge, ipcRenderer, webUtils } = require('electron');

contextBridge.exposeInMainWorld('cian', {
    /// エンジンのメソッドを呼ぶ。失敗した場合はエンジンの文言で reject し、画面がダイアログにそのまま表示する。
    call: async (method, params) => {
        const reply = await ipcRenderer.invoke('cian', method, params);
        if (reply.error) throw new Error(reply.error);
        return reply.ok;
    },
    /// ドロップされたファイルの実際のパスを返す。Electron の `File` は `.path` を持たないため、
    /// `webUtils.getPathForFile` を使う。画面に `webUtils` を渡さないため、preload の中で呼ぶ。
    pathOf: (file) => {
        try {
            return webUtils.getPathForFile(file);
        } catch {
            return null;
        }
    },
    /// 全画面に切り替え、切り替えた後の状態を返す。キーは他のキーと同じく画面で読む。
    /// main の `before-input-event` で読むと、drive.js が送るキーを受け取れず検査できないためである。
    fullscreen: () => ipcRenderer.invoke('cian-fullscreen'),

    /// 配色が明るいか暗いかを main に伝え、OS がタイトルバーを同じ明るさで描くようにする。
    /// Windows はタイトルバーを、アプリが宣言したテーマで描くためである。
    frame: (light) => ipcRenderer.invoke('cian-frame', !!light),

    /// 指定したファイルを OS のドラッグに渡す。操作の途中でドラッグを始める必要があるため、返事を待たない。
    startDrag: (paths) => ipcRenderer.send('cian-drag', paths),

    /// エンジンが自分から送る通知を受け取る。callback には通知の本文だけを渡す。
    /// event オブジェクトには送り手が入っており、画面に持たせないためである。
    onEvent: (fn) => {
        ipcRenderer.on('cian-event', (_e, msg) => fn(msg));
    },
});
