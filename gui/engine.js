'use strict';
// 子プロセス `cian-server` を起動し、パイプでの呼び出し1回ごとに Promise を1つ返す。
// 行ごとに JSON を1つ送受信し、返事は呼び出しの `id` で引き当てるため、返る順番が前後してもよい。

const { spawn } = require('node:child_process');
const readline = require('node:readline');
const path = require('node:path');
const fs = require('node:fs');

/// エンジンの実行ファイルのパスを返す。配布版ではアプリの隣、リポジトリでは `target/` の下を探す。
/// `target/` に release と debug の両方がある場合は新しい方を使う。古いエンジンは、後から足したメソッドを「無い」と返すためである。
function enginePath() {
    const exe = process.platform === 'win32' ? 'cian-server.exe' : 'cian-server';
    const beside = path.join(__dirname, exe);
    if (fs.existsSync(beside)) return beside;
    const built = ['release', 'debug']
        .map((profile) => path.join(__dirname, '..', 'target', profile, exe))
        .filter((p) => fs.existsSync(p))
        .sort((a, b) => fs.statSync(b).mtimeMs - fs.statSync(a).mtimeMs);
    if (built.length) return built[0];
    throw new Error(`cian-server not found — cargo build -p cian-server`);
}

class Engine {
    constructor(cwd) {
        this.next = 1;
        this.pending = new Map();
        /// エンジンが自分から送る通知を受け取る関数を、呼び出し側が設定する。
        this.onEvent = null;
        // `cwd` が null の場合は引数を渡さず、エンジンが init.lua の `home` から開始フォルダを決める。
        // 空文字を渡すと、エンジンは空のパスとして扱う。
        this.child = spawn(enginePath(), cwd ? [cwd] : [], {
            stdio: ['pipe', 'pipe', 'pipe'],
            windowsHide: true,
        });
        readline.createInterface({ input: this.child.stdout }).on('line', (line) => {
            let msg;
            try {
                msg = JSON.parse(line);
            } catch {
                // JSON でない行はエンジンの返事ではない。エンジンが出した内容を失わないため、ログに出す。
                console.error('engine said:', line);
                return;
            }
            // `event` を持つ行は、エンジンが自分から送る通知（進捗・操作の完了）である。どの呼び出しの返事でもない。
            if (msg.event) {
                if (this.onEvent) this.onEvent(msg);
                return;
            }
            const waiting = this.pending.get(msg.id);
            if (!waiting) return;
            this.pending.delete(msg.id);
            if (msg.error) waiting.reject(new Error(msg.error));
            else waiting.resolve(msg.ok);
        });
        // エンジンの stderr は、行を切らずにそのままログに出す。
        this.child.stderr.on('data', (b) => console.error('engine:', String(b).trimEnd()));
        // エンジンが終了した場合、待っている呼び出しをすべて reject する。呼び出し側が永久に待たないためである。
        this.child.on('exit', (code) => {
            this.gone = true;
            const dead = new Error(`the engine stopped (exit ${code})`);
            for (const { reject } of this.pending.values()) reject(dead);
            this.pending.clear();
        });
        // エンジンが終わった後の書き込みで、Electron が「write EOF」の例外ダイアログを出さないようにする。
        // stdin の `error` は書き込み中に閉じたパイプを受け、`gone` は終わったと分かっているエンジンへの書き込みを止める。
        const quiet = () => { this.gone = true; };
        this.child.stdin.on('error', quiet);
        this.child.on('error', quiet);
    }

    call(method, params = {}) {
        const id = this.next++;
        const line = JSON.stringify({ id, method, params });
        return new Promise((resolve, reject) => {
            if (this.gone || !this.child.stdin.writable) {
                reject(new Error('the engine is not running'));
                return;
            }
            this.pending.set(id, { resolve, reject });
            // callback つきで書き込む。確認の後でパイプが閉じた場合も、例外ではなく reject で返すためである。
            this.child.stdin.write(line + '\n', (e) => {
                if (!e) return;
                this.pending.delete(id);
                reject(e);
            });
        });
    }

    stop() {
        this.gone = true;
        this.child.kill();
    }
}

module.exports = { Engine };
