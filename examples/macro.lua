-- ============================================================================
--  cian — マクロ（`@` メニュー）
-- ============================================================================
--
--  マクロを使うと、シェルパネルを複数のペインに分割し、各ペインでコマンドを実行する
--  操作を、1回で行えます。`@` を押下するか `:macro` を実行すると、マクロの一覧が
--  開きます。
--
--  ファイルの操作を自動化する「スクリプトマクロ」もあります。端末版の一覧では、
--  名前の前に § が付きます。書き方は examples/macro/Escript.lua を参照してください。
--
--  置き場所（init.lua と同じディレクトリ）:
--    macOS   : ~/.config/cian/macro.lua
--    Windows : %USERPROFILE%\.config\cian\macro.lua
--  cian の実行ファイルの隣にも macro.lua がある場合は、隣の macro.lua が優先されます。
--
--  マクロを1つずつ別のファイルに書くこともできます。init.lua と同じディレクトリに
--  `macro/` ディレクトリを作り、macro/Adeploy.lua のように置いてください。macro.lua の
--  マクロの後に、ファイル名の順で一覧に並びます。書き方は examples/macro/Adeploy.lua を
--  参照してください。
--
--  端末版では、cian の起動と同時にマクロを実行できます:
--    cian --macro path/to/thing.lua         ファイルを指定する（`--macro` は省略可）
--    cian --macro-name "Two local shells"   マクロの名前を指定する
--
--  マクロに書く項目:
--    name  = 一覧に表示する名前です。省略できません。
--    panes = 作るペインの一覧です。1つ目は、今開いているシェルのペインです。
--            2つ目からは、分割して新しく作るペインです。
--    zoom  = true にすると、始めにシェルパネルを最大化します。既定値は false です。
--    sync  = true にすると、ペインを作り終えた後に、入力した内容が全ペインに
--            同時に送られます（シンクロ入力）。既定値は false です。
--
--  panes の各ペインに書く項目（すべて省略できます）:
--    dir   = 分割する向きです。"right" は右、"down" は下です。既定値は "right" です。
--    from  = 分割するペインの番号です（1つ目のペインが 1）。省略すると、直前に
--            作ったペインを分割します。使い方は macro/Cgrid4.lua を参照してください。
--    ratio = 分割するペインに残す大きさの割合（5〜95 の %）です。省略すると、
--            半分ずつに分割します。
--    cmd   = ペインで実行するコマンドです。
--    steps = cmd の後に、順に行う操作です。
--              "text"                       -- 1行を入力して Enter を押下する
--              { send = "text" }            -- 上と同じ
--              { wait = 2 }                 -- 2秒待つ
--              { expect = "SQL>" }          -- 文字が表示されるまで待つ（最大30秒）
--              { expect = "pw:", timeout=20 } -- 最大20秒待ち、次の操作へ進む
--            DB にログインする例は examples/macro/Bmacro.lua です。
--    bg    = 背景色です（"#rrggbb"・色の名前・"r,g,b"）。省略すると配色のままです。
--    log   = ペインの出力を記録するファイルを保存するディレクトリです。省略すると
--            記録しません。
-- ============================================================================

return {
  -- サーバ2台への接続と、ログの表示を、3つのペインに並べます。
  { name = "Prod: db + app + logs", panes = {
    { cmd = "ssh admin@db.example.com",  bg = "40,24,24", log = "~/cian-logs" },
    { dir = "right", cmd = "ssh admin@app.example.com", bg = "24,40,24" },
    { dir = "down",  cmd = "ssh admin@app.example.com", steps = { "tail -f /var/log/app/app.log" } },
  }},

  -- bash と sqlplus を起動し、データベースに接続します。
  { name = "Oracle sqlplus login", panes = {
    { cmd = "bash", steps = {
        "sqlplus /nolog",
        "connect scott/tiger@orclpdb",
        "select sysdate from dual;",
      } },
  }},

  -- ローカルのシェルを、左右に2つ並べます。
  { name = "Two local shells", panes = {
    { bg = "20,28,40" },
    { dir = "right", bg = "40,28,20" },
  }},
}
