-- ============================================================================
--  cian — ブックマーク（`s` のメニュー）
-- ============================================================================
--
--  ブックマークは、通常は cian の画面で登録します。`s` を押下してメニューを開き、
--  `a` でブックマークの追加、`A` でフォルダの追加、`r` で名前の変更、`d` で削除が
--  できます。変更すると、cian がこのファイルを書き換えます。その際、手で書いた
--  コメントは消えます。
--
--  この見本は、ファイルを直接編集する場合の書き方を示すものです。ファイルが無い
--  場合、メニューには何も登録されていません。
--
--  置き場所（init.lua と同じディレクトリ）:
--    macOS   : ~/.config/cian/shortcuts.lua
--    Windows : %USERPROFILE%\.config\cian\shortcuts.lua
--
--  登録する項目は、次の2種類です。`name` には、メニューに表示する名前を書きます。
--    * ブックマーク : `target` に、開くパス・URL・アプリやコマンドを書きます
--    * フォルダ     : `children` に、中に入れる項目を同じ書き方で並べます
--  フォルダの中に、フォルダを入れることもできます。メニューでは、Enter か → で
--  フォルダを開き、Esc か ← で戻ります。
-- ============================================================================

return {
  -- --- メニューの最初の画面に表示するブックマーク ---------------------------
  { name = "home", target = "~" },
  { name = "Downloads", target = "~/Downloads" },

  -- --- ブックマークをまとめるフォルダ ---------------------------------------
  { name = "Projects", children = {
    { name = "cian", target = "~/workspace/cian" },
    { name = "crmaine", target = "~/workspace/crmaine" },
    { name = "scratch", target = "~/workspace/scratch" },
  } },

  -- --- フォルダの中のフォルダと、URL の例 -----------------------------------
  { name = "Web", children = {
    { name = "GitHub", target = "https://github.com" },
    { name = "Docs", children = {
      { name = "Rust std", target = "https://doc.rust-lang.org/std/" },
      { name = "ratatui", target = "https://docs.rs/ratatui/" },
    } },
  } },
}
