-- 1つのファイルに、マクロを1つだけ書く場合の見本です。
--
-- ~/.config/cian/macro/ に置くと、マクロの一覧に表示されます（設定ごと持ち運ぶ
-- 場合は、cian の実行ファイルの隣の macro/ に置きます）。一覧は、macro.lua の
-- マクロの後に、ファイル名の順で並びます。先頭に A や B を付けると、順番を
-- 決められます。
--
-- 実行すると、上下2つのペインで同じサーバに接続し、下のペインで配置の状態を
-- 確認するコマンドを実行します。各項目の説明は examples/macro.lua にあります。

return {
  name = "Deploy check",
  panes = {
    { cmd = "ssh deploy@app.example.com", bg = "24,36,28", log = "~/cian-logs" },
    { dir = "down", cmd = "ssh deploy@app.example.com",
      steps = { "cd /srv/app", "git log --oneline -5", "systemctl status app" } },
  },
}
