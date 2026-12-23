-- シェルパネルを、2列×3行の6つのペインに分割するマクロの見本です。
--
--   ┌──────────┬──────────┐
--   │ pane 1   │ pane 2   │   zoom  = 始めにシェルパネルを最大化する
--   ├──────────┼──────────┤   sync  = false は、ペインごとに入力する
--   │ pane 3   │ pane 4   │   from  = 分割するペインの番号（1から）
--   ├──────────┼──────────┤   ratio = 分割するペインに残す大きさ（%）
--   │ pane 5   │ pane 6   │
--   └──────────┴──────────┘
--
-- 縦に3等分するには、1回目の分割で ratio を 33、2回目で 50 にします。省略すると
-- 半分ずつの分割になるため、大きさが 1/2・1/4・1/4 になります。
--
-- この見本では、各ペインで `bash` だけを起動します。サーバにログインする場合は、
-- examples/macro/Cgrid4.lua のように、cmd と steps を書きます:
--   cmd = "ssh A@ABCserver",
--   steps = { { expect = "assword", timeout = 30 }, { send = "ABCABC" } },
-- ⚠ パスワードを書くと、暗号化されずにこのファイルに残ります。

local function pane(from, dir, ratio, bg)
  return {
    from  = from,       -- ペイン1は nil（今開いているシェル）
    dir   = dir,        -- "right"（右に分割）か "down"（下に分割）
    ratio = ratio,      -- nil なら半分ずつ
    bg    = bg,
    log   = "~/cian-logs",
    steps = { "bash" }, -- ログインする場合は cmd と steps に書き換える
  }
end

return {
  name = "6 panes (2×3 grid)",
  zoom = true,
  sync = false,
  panes = {
    pane(nil, nil,     nil, "navy"),    -- ペイン1: 左上（今開いているシェル）
    pane(1,   "right", 50,  "teal"),    -- ペイン2: ペイン1を左右に2等分する
    pane(1,   "down",  33,  "olive"),   -- ペイン3: 左の列。ペイン1に上の 1/3 を残す
    pane(2,   "down",  33,  "crimson"), -- ペイン4: 右の列。ペイン2に上の 1/3 を残す
    pane(3,   "down",  50,  "crmaine"), -- ペイン5: 左の列の残りを2等分する
    pane(4,   "down",  50,  "plum"),    -- ペイン6: 右の列の残りを2等分する
  },
}
