-- シェルパネルを 2×2 に分割し、4台のサーバに SSH でログインするマクロの見本です。
--
--   ┌──────────────┬──────────────┐
--   │ A@ABCserver  │ B@DEFserver  │   zoom = 始めにシェルパネルを最大化する
--   ├──────────────┼──────────────┤   sync = false は、ペインごとに入力する
--   │ C@GHIserver  │ D@JKLserver  │   from = 分割するペインの番号（1から）
--   └──────────────┴──────────────┘
--
-- 各ペインで `ssh <ユーザー>@<ホスト>` を実行し、パスワードの入力を求められたら、
-- パスワードを送ります。ユーザー・ホスト・パスワードは例のため、実際の値に
-- 書き換えてください。
--
-- ⚠ パスワードは、暗号化されずにこのファイルに残ります。ファイルを読める人は、
-- パスワードも読めます。できるだけ、鍵でログインするように設定してください。

local function login(from, dir, bg, user, host, password)
  return {
    from = from,                          -- ペイン1は nil（今開いているシェル）
    dir  = dir,                           -- "right"（右に分割）か "down"（下に分割）
    cmd  = "ssh " .. user .. "@" .. host, -- 実行するコマンド
    bg   = bg,
    log  = "~/cian-logs",
    steps = {
      { expect = "assword", timeout = 30 },  -- "Password:" と "password:" のどちらも待てる
      { send   = password },                 -- パスワードを入力して Enter を押下する
    },
  }
end

return {
  name = "4 servers (2×2, SSH login)",
  zoom = true,
  sync = false,
  panes = {
    login(nil, nil,     "navy",    "A", "ABCserver", "ABCABC"), -- ペイン1: 左上
    login(1,   "right", "teal",    "B", "DEFserver", "ABCABC"), -- ペイン2: 右上
    login(1,   "down",  "olive",   "C", "GHIserver", "ABCABC"), -- ペイン3: 左下
    login(2,   "down",  "crmaine", "D", "JKLserver", "ABCABC"), -- ペイン4: 右下
  },
}
