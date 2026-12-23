-- ============================================================================
--  cian — スクリプトマクロ（ファイルの操作を自動化するマクロ）の見本
-- ============================================================================
--
--  `run = function(cx) ... end` に、ファイルの操作を Lua で書きます。
--  ~/.config/cian/macro/ に置くと、`@`・`:macro`・右クリックメニューで開く
--  マクロの一覧に表示されます。
--
--  書いた処理は、上から順に実行されます。前の処理の結果で、次の処理を変えることも
--  できます。対象のファイルとディレクトリは、マクロを始めた時点のものです。途中で
--  エラーになった場合、エラーの前に実行した操作は元に戻りません。
--
--  使える関数:
--    -- 場所とファイルの取得
--    cx.dir()            アクティブなペインのディレクトリ（作業ディレクトリ）
--    cx.other()          反対のペインのディレクトリ
--    cx.marked()         マークしたファイルのパスの一覧（無ければカーソル位置のファイル）
--    cx.cursor()         カーソル位置のファイルのパス（無ければ nil）
--    cx.list(dir)        dir の中のパスの一覧（dir を省略すると作業ディレクトリ）
--    cx.glob("*.log")    作業ディレクトリの中で、名前がパターンに合うパスの一覧
--    -- ファイルの操作（終わった後に、ペインの表示が更新されます）
--    cx.copy(paths, dest)   dest のフォルダへコピー（同じ名前は上書き）
--    cx.move(paths, dest)   dest のフォルダへ移動（同じ名前は上書き）
--    cx.delete(paths)       ゴミ箱へ移動
--    cx.rename(path, name)  同じフォルダの中で名前を変更
--    cx.mkdir(name)         フォルダを作成（途中の階層も作成）
--    cx.zip(paths, out)     zip にまとめる
--    cx.read(path)          ファイルの内容を文字列で取得
--    cx.write(path, text)   ファイルに文字列を書き込む
--    -- コマンドの実行
--    cx.sh("cmd")        作業ディレクトリでシェルのコマンドを実行し、
--                        { code = 終了コード, out = 出力, err = エラー出力 } を返す
--    -- パスの情報
--    cx.basename(path)   ファイル名             cx.stem(path)    拡張子を除いた名前
--    cx.ext(path)        拡張子（点は含まない） cx.join(a, b)    パスの連結
--    cx.exists(path)     存在するか             cx.isdir(path)   フォルダかどうか
--    cx.size(path)       大きさ（バイト）
--    -- 表示
--    cx.message("...")   マクロが終わった後に表示する文を追加
--
--  注意: マクロに書いたコマンドは、確認なしで実行されます。ほかの人が作ったマクロは、
--  内容を確認してから使ってください。
-- ============================================================================

return {

  -- 1) ファイルを、拡張子ごとのフォルダ（txt/、png/ など）へ移動します
  {
    name = "拡張子ごとに仕分け",
    run = function(cx)
      local moved = 0
      for _, p in ipairs(cx.glob("*")) do
        if not cx.isdir(p) then
          local e = cx.ext(p)
          if e ~= "" then
            cx.mkdir(e)
            cx.move({ p }, e)
            moved = moved + 1
          end
        end
      end
      cx.message(moved .. " 件を拡張子フォルダへ仕分けしました")
    end,
  },

  -- 2) *.log を logs.zip にまとめ、元のファイルをゴミ箱へ移動します
  {
    name = "ログをzip化して掃除",
    run = function(cx)
      local logs = cx.glob("*.log")
      if #logs == 0 then cx.message("*.log はありません") return end
      cx.zip(logs, "logs.zip")
      cx.delete(logs)
      cx.message(#logs .. " 件のログを logs.zip にまとめて削除しました")
    end,
  },

  -- 3) マークしたファイル（無ければカーソル位置）を、反対のペインへコピーします
  {
    name = "選択を反対ペインへコピー",
    run = function(cx)
      local files = cx.marked()
      if #files == 0 then cx.message("対象がありません") return end
      local n = cx.copy(files, cx.other())
      cx.message(n .. " 件を " .. cx.other() .. " へコピーしました")
    end,
  },

  -- 4) マークしたファイルを「YYYYMMDD_backup」フォルダへコピーします
  {
    name = "日付フォルダにバックアップ",
    run = function(cx)
      local files = cx.marked()
      if #files == 0 then cx.message("対象がありません") return end
      local folder = os.date("%Y%m%d") .. "_backup"
      cx.mkdir(folder)
      local n = cx.copy(files, folder)
      cx.message(n .. " 件を " .. folder .. "/ に退避しました")
    end,
  },

  -- 5) マークしたファイルの名前の先頭に、draft_ を付けます
  {
    name = "選択に接頭辞 draft_ を付与",
    run = function(cx)
      local n = 0
      for _, p in ipairs(cx.marked()) do
        if not cx.isdir(p) then
          cx.rename(p, "draft_" .. cx.basename(p))
          n = n + 1
        end
      end
      cx.message(n .. " 件をリネームしました")
    end,
  },

  -- 6) *.txt の改行を、CRLF から LF に変えます
  {
    name = "改行を LF に統一 (*.txt)",
    run = function(cx)
      local n = 0
      for _, p in ipairs(cx.glob("*.txt")) do
        local body = cx.read(p)
        local fixed = body:gsub("\r\n", "\n")
        if fixed ~= body then cx.write(p, fixed); n = n + 1 end
      end
      cx.message(n .. " 件の改行を LF にしました")
    end,
  },

  -- 7) 大きさが 0 バイトのファイルを、ゴミ箱へ移動します
  {
    name = "空ファイル(0byte)を掃除",
    run = function(cx)
      local empties = {}
      for _, p in ipairs(cx.glob("*")) do
        if not cx.isdir(p) and cx.size(p) == 0 then
          empties[#empties + 1] = p
        end
      end
      if #empties == 0 then cx.message("空ファイルはありません") return end
      cx.delete(empties)
      cx.message(#empties .. " 件の空ファイルを削除しました")
    end,
  },

  -- 8) マークしたファイルの SHA-256 を表示します（cx.sh の使用例）
  --    shasum が無い環境では、エラーの文が表示されます。
  {
    name = "選択のSHA-256を一覧",
    run = function(cx)
      for _, p in ipairs(cx.marked()) do
        if not cx.isdir(p) then
          -- macOS のコマンドです。Windows では certutil などに書き換えてください
          local r = cx.sh('shasum -a 256 "' .. p .. '"')
          local line = (r.code == 0) and r.out or ("error: " .. r.err)
          cx.message(cx.basename(p) .. "  " .. (line:gsub("%s+$", "")))
        end
      end
    end,
  },

  -- 9) フォルダの中の一覧を、index.md に書き出します
  {
    name = "目次 index.md を生成",
    run = function(cx)
      local lines = { "# " .. cx.basename(cx.dir()), "" }
      for _, p in ipairs(cx.list()) do
        local mark = cx.isdir(p) and "📁 " or "📄 "
        lines[#lines + 1] = "- " .. mark .. cx.basename(p)
      end
      cx.write("index.md", table.concat(lines, "\n") .. "\n")
      cx.message("index.md を書き出しました（" .. (#lines - 2) .. " 項目）")
    end,
  },

  -- 10) 1つ下のフォルダの中のファイルを、今のフォルダへ移動します
  {
    name = "1段フラット化（サブfolderの中身を上へ）",
    run = function(cx)
      local moved = 0
      for _, d in ipairs(cx.list()) do
        if cx.isdir(d) then
          for _, f in ipairs(cx.list(d)) do
            if not cx.isdir(f) then cx.move({ f }, cx.dir()); moved = moved + 1 end
          end
        end
      end
      cx.message(moved .. " 件を1階層上へ移動しました")
    end,
  },

}
