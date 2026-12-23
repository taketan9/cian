-- サーバにログインし、データベースに接続するマクロの見本です。
--
-- `steps` に書いた操作を、上から順に1つずつ実行します。
--   "text"                          -- 1行を入力して Enter を押下する
--   { send = "text" }               -- 上と同じ
--   { wait = 2 }                    -- 2秒待つ
--   { expect = "text" }             -- "text" が表示されるまで待つ（最大30秒）
--   { expect = "text", timeout = 20 } -- 待つ時間の上限を20秒にする
-- expect は、大文字と小文字を区別しません。時間の上限を過ぎると、文字が表示されて
-- いなくても次の操作へ進みます。
--
-- パスワードの入力の要求やプロンプトを expect で待ってから入力するため、応答の
-- 遅いサーバでも、順番どおりに入力できます。

return {
  name = "DB login (scripted)",
  panes = {
    {
      cmd = "ssh admin@db.example.com",
      bg = "36,24,28",
      log = "~/cian-logs",
      steps = {
        { expect = "password:", timeout = 20 },  -- パスワードの入力の要求を待つ
        { send = "hunter2" },                     -- パスワード（鍵でのログインを推奨）
        { expect = "$", timeout = 15 },           -- シェルのプロンプトを待つ
        { send = "sqlplus /nolog" },
        { expect = "SQL>" },
        { send = "connect app/secret@orclpdb" },
        { expect = "Connected" },
        { wait = 1 },
        { send = "select sysdate from dual;" },
      },
    },
  },
}
