//! 設定画面に並べる項目の表 `FIELDS` を持つ。`FIELDS` と `Options` の項目が1対1であることは試験が確かめる。
//! 項目の名前・説明・分類は、日本語と英語の両方を `FIELDS` に置く。2つのファイルに分けると、片方だけ直したときに内容が食い違うためである。

/// 設定画面の欄の種類である。
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Kind {
    /// 文字列を自由に入力する欄である。
    Text,
    /// ディレクトリやコマンドを入力する欄である。
    Path,
    /// 入か切を選ぶ欄である。
    Bool,
    /// 整数を入力する欄である。
    Int,
    /// いくつかの中から1つを選ぶ欄である。`(init.lua に書く値, 画面に出す名前)` の組で持つ。
    /// 組にするのは、シェルのように、画面の名前（Windows PowerShell）と書く値（`powershell.exe`）が違う項目があるためである。
    Choice(&'static [(&'static str, &'static str)]),
    /// 複数の文字列（`{ "bak", "dmp" }`）を入力する欄である。
    List,
}

/// 項目がどちらの前端に適用されるかを表す。
/// 設定画面はウィンドウ版にあり、片方の前端だけの項目には「端末版だけ」「ウィンドウ版だけ」と表示する。
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Applies {
    /// 端末版とウィンドウ版の両方である。
    Both,
    /// 端末版だけである。ウィンドウ版は書体と枠を自分で描くため、端末の表示に合わせる設定を使わない。
    Tui,
    /// ウィンドウ版だけである。端末版には、表示モードの選択肢が無い。
    Gui,
}

/// 設定画面の1項目。
#[derive(Debug, Clone, Copy)]
pub struct Field {
    /// `cian.set_option("…")` に渡す名前である。
    pub name: &'static str,
    pub kind: Kind,
    /// 既定が1つの値に決まる場合の、既定の値である。選択の欄は、既定の値を選んだ状態で表示する。
    /// 決まらない場合（枠の角は端末ごとに違うなど）は `None` で、欄に `default_ja` の文を表示する。
    pub default_value: Option<&'static str>,
    /// どちらの前端に適用されるか。
    pub applies: Applies,
    /// 設定を書かなかった場合の動作を、利用者が読む文で書く。
    /// `home` の既定（デスクトップ、無ければホーム）のように、1つの値で表せない項目があるためである。
    pub default_en: &'static str,
    pub default_ja: &'static str,
    pub category_en: &'static str,
    pub category_ja: &'static str,
    pub label_en: &'static str,
    pub label_ja: &'static str,
    pub help_en: &'static str,
    pub help_ja: &'static str,
}

/// 設定画面に出す順に項目を返す。項目は分類ごとにまとめて並べてある。
pub fn fields() -> &'static [Field] {
    FIELDS
}

/// 設定画面の項目の表である。値を並べただけで処理が無いため、関数ではなく定数にする。
const FIELDS: &[Field] = &[
    // 表示
    Field {
        name: "view",
        default_value: Some("classic"),
        applies: Applies::Gui,
        kind: Kind::Choice(&[("classic", "classic"), ("details", "details")]),
        default_en: "classic (two panes)",
        default_ja: "classic（2画面）",
        category_en: "Look",
        category_ja: "表示",
        label_en: "Display mode",
        label_ja: "表示モード",
        help_en: "classic is the two-pane file manager with a terminal. details is one pane at a time",
        help_ja: "classic は2つのペインとシェルパネルを並べます。details はペインを1つずつ表示します",
    },
    Field {
        name: "borders",
        default_value: None,
        applies: Applies::Tui,
        kind: Kind::Choice(&[("rounded", "rounded"), ("plain", "plain")]),
        default_en: "chosen per terminal",
        default_ja: "端末ごとに自動",
        category_en: "Look",
        category_ja: "表示",
        label_en: "Frame corners",
        label_ja: "枠の角",
        help_en: "left unset, the legacy Windows console gets plain, as it has no rounded glyphs",
        help_ja: "自動の場合、丸い角の文字を表示できない古い Windows コンソールでは plain になります",
    },
    Field {
        name: "nerd_fonts",
        default_value: Some("false"),
        applies: Applies::Tui,
        kind: Kind::Bool,
        default_en: "off",
        default_ja: "切",
        category_en: "Look",
        category_ja: "表示",
        label_en: "Nerd Font glyphs",
        label_ja: "Nerd Font の記号",
        help_en: "file-type icons and the branch/disk symbols. they show as boxes in a terminal without a Nerd Font",
        help_ja: "ファイル種別のアイコンと、ブランチ・ディスクの記号を表示します。Nerd Font が無い端末では文字化けします",
    },
    Field {
        name: "key_hints",
        default_value: Some("true"),
        applies: Applies::Both,
        kind: Kind::Bool,
        default_en: "on",
        default_ja: "入",
        category_en: "Look",
        category_ja: "表示",
        label_en: "Key hints",
        label_ja: "キーヒントの表示",
        help_en: "the row of keys above the status line",
        help_ja: "状態行の上に、そのとき使えるキーの一覧を1行で表示します",
    },
    Field {
        name: "show_hidden",
        default_value: Some("true"),
        applies: Applies::Both,
        kind: Kind::Bool,
        default_en: "on",
        default_ja: "入",
        category_en: "Look",
        category_ja: "表示",
        label_en: "Dotfiles",
        label_ja: "隠しファイルの表示",
        help_en: "lists files whose name starts with a dot. T and :hidden switch it while cian runs",
        help_ja: "名前が . で始まるファイルを一覧に表示します。起動中は T のメニューか :hidden で切り替えられます",
    },
    Field {
        name: "animation_ms",
        default_value: None,
        applies: Applies::Tui,
        kind: Kind::Int,
        default_en: "on, a short transition",
        default_ja: "入（短い動き）",
        category_en: "Look",
        category_ja: "表示",
        label_en: "Transition length (ms)",
        label_ja: "画面の動きの長さ（ミリ秒）",
        help_en: "split, zoom and close. 0 turns the motion off",
        help_ja: "ペインを分割・最大化したときと、閉じたときの動きの長さです。0 にすると動きを付けません",
    },
    // ファイル
    Field {
        name: "home",
        default_value: None,
        applies: Applies::Both,
        kind: Kind::Path,
        default_en: "the Desktop, then the home directory (the window build: the home directory)",
        default_ja: "デスクトップ、無ければホームディレクトリ（ウィンドウ版はホームディレクトリ）",
        category_en: "Files",
        category_ja: "ファイル",
        label_en: "Directory to open in",
        label_ja: "起動時に開く場所",
        help_en: "the directory both panes open in when cian is started with no path. ~ expands",
        help_ja: "パスを指定せずに起動したときに、左右のペインで開く場所です。~ はホームディレクトリを表します",
    },
    Field {
        name: "shell",
        default_value: None,
        applies: Applies::Both,
        // 自由入力にすると、綴りを間違えたシェルが起動しない。誤りを防ぐため、選択肢にする。値はコマンド名で持つ。
        // 既定は OS ごとに違うため None にする。値を決めると、Mac でも「Windows PowerShell」が選択済みに見えるためである。
        kind: Kind::Choice(&[
            ("powershell.exe", "Windows PowerShell"),
            ("pwsh.exe", "PowerShell 7"),
            ("cmd.exe", "コマンドプロンプト"),
            ("bash", "bash"),
            ("sh", "sh"),
            ("fish", "fish"),
            ("zsh", "zsh"),
        ]),
        default_en: "the system shell",
        default_ja: "OS の既定のシェル",
        category_en: "Files",
        category_ja: "ファイル",
        label_en: "Default shell",
        label_ja: "デフォルトシェル",
        help_en: "the shell the shell panel starts. the name is looked up on PATH",
        help_ja: "シェルパネルで起動するシェルです。PATH にあるコマンドの名前で指定します",
    },
    Field {
        name: "read_cloud_files",
        default_value: Some("false"),
        applies: Applies::Both,
        kind: Kind::Bool,
        default_en: "off",
        default_ja: "切",
        category_en: "Files",
        category_ja: "ファイル",
        label_en: "Include cloud files",
        label_ja: "クラウドファイルを対象とするか",
        help_en: "on: grep, :count and :dupes download cloud-only files to read them. off: they skip those files",
        help_ja: "入にすると、grep・:count・:dupes が、クラウドにだけあるファイルをダウンロードして読みます。切では対象から外します",
    },
    Field {
        name: "preview",
        default_value: Some("true"),
        applies: Applies::Both,
        kind: Kind::Bool,
        default_en: "on",
        default_ja: "入",
        category_en: "Files",
        category_ja: "ファイル",
        label_en: "Cursor-follow preview",
        label_ja: "カーソル追従プレビュー",
        help_en: "the shell panel shows whatever the cursor is on. :preview switches it too",
        help_ja: "シェルパネルに、カーソル位置のファイルの内容を表示します。:preview でも切り替えられます",
    },
    Field {
        name: "preview_skip",
        default_value: None,
        applies: Applies::Both,
        kind: Kind::List,
        default_en: "none added (for example: bak, dmp)",
        default_ja: "追加なし（入力例: bak, dmp）",
        category_en: "Files",
        category_ja: "ファイル",
        label_en: "Extensions the preview leaves alone",
        label_ja: "プレビュー対象外拡張子",
        help_en: "added to the forty-odd kinds cian already leaves alone (vsix, iso, pdf). no dot, case ignored",
        help_ja: "初めから対象外の約40種類（vsix・iso・pdf など）に追加します。先頭の点は不要で、大文字と小文字は区別しません",
    },
    // 編集
    Field {
        name: "edit_style",
        default_value: Some("vim"),
        applies: Applies::Both,
        kind: Kind::Choice(&[("vim", "vim"), ("notepad", "notepad")]),
        default_en: "vim",
        default_ja: "vim",
        category_en: "Editing",
        category_ja: "編集",
        label_en: "Editor keys",
        label_ja: "エディタのキー操作",
        help_en: "choose notepad if you are not used to vim. arrows move, and letter keys type",
        help_ja: "vim の操作に慣れていない場合は notepad を選択します。矢印キーで移動し、文字のキーで入力できます",
    },
    Field {
        name: "editor",
        default_value: None,
        applies: Applies::Both,
        kind: Kind::Path,
        default_en: "$VISUAL, $EDITOR, then nvim / vim / vi",
        default_ja: "$VISUAL・$EDITOR、無ければ nvim / vim / vi",
        category_en: "Editing",
        category_ja: "編集",
        label_en: "External editor",
        label_ja: "外部エディタ",
        help_en: "opened by E in the viewer and by :edit. a command line, for example nvim or code -w",
        help_ja: "ビューアの E と :edit で開くエディタです。nvim や code -w のように、コマンドで指定します",
    },
    Field {
        name: "tab_width",
        default_value: None,
        applies: Applies::Both,
        kind: Kind::Int,
        default_en: "4",
        default_ja: "4",
        category_en: "Editing",
        category_ja: "編集",
        label_en: "Tab width",
        label_ja: "タブの桁数",
        help_en: "how many columns a tab takes. 4 or 8 is the recommendation for tab-separated data",
        help_ja: "タブ文字を何桁の幅で表示するかの設定です。タブ区切りのデータでは4か8を推奨します",
    },
    // 転送
    Field {
        name: "transfer_limit",
        default_value: None,
        applies: Applies::Both,
        kind: Kind::Text,
        default_en: "no limit",
        default_ja: "制限なし",
        category_en: "Transfers",
        category_ja: "転送",
        label_en: "Speed ceiling",
        label_ja: "転送速度の上限",
        help_en: "how fast transfers to and from a server may go. written like 2M, 500k or 1.5MB/s",
        help_ja: "サーバとの転送に使う速さの上限です。2M・500k・1.5MB/s のように入力します",
    },
    Field {
        name: "verify_transfers",
        default_value: Some("false"),
        applies: Applies::Both,
        kind: Kind::Bool,
        default_en: "off",
        default_ja: "切",
        category_en: "Transfers",
        category_ja: "転送",
        label_en: "Verify after transfer",
        label_ja: "転送後にベリファイ",
        help_en: "reads the file back from the server and compares checksums. SFTP only, and it doubles the traffic",
        help_ja: "転送したファイルをサーバから読み直し、チェックサムを照合します。SFTP の転送だけが対象で、通信量は約2倍になります",
    },
    // 通知
    Field {
        name: "notify",
        default_value: Some("true"),
        applies: Applies::Both,
        kind: Kind::Bool,
        default_en: "on",
        default_ja: "入",
        category_en: "Notifications",
        category_ja: "通知",
        label_en: "Tell me when a long job finishes",
        label_ja: "時間のかかる処理が終わったら通知する",
        help_en: "a desktop notification when a copy, archive or transfer ends. the terminal build rings the bell too",
        help_ja: "コピー・圧縮・転送などが終わったときに、デスクトップ通知を表示します。端末版はベルも鳴らします",
    },
    Field {
        name: "notify_min_secs",
        default_value: None,
        applies: Applies::Both,
        kind: Kind::Int,
        default_en: "5",
        default_ja: "5",
        category_en: "Notifications",
        category_ja: "通知",
        label_en: "Notification threshold (seconds)",
        label_ja: "完了通知の閾値",
        help_en: "notifies when a job took at least this many seconds",
        help_ja: "処理にかかった時間が、入力した秒数以上の場合に通知します",
    },
    // 言語
    Field {
        name: "lang",
        default_value: Some("ja"),
        applies: Applies::Both,
        kind: Kind::Choice(&[("ja", "ja（日本語）"), ("en", "en（English）")]),
        default_en: "ja",
        default_ja: "ja（日本語）",
        category_en: "Language",
        category_ja: "言語",
        label_en: "Interface language",
        label_ja: "共通言語設定",
        help_en: "sets the language of the interface",
        help_ja: "画面に表示する言語を変更します",
    },
    Field {
        name: "menu_lang",
        default_value: None,
        applies: Applies::Both,
        kind: Kind::Choice(&[("ja", "ja（日本語）"), ("en", "en（English）")]),
        default_en: "follows the interface language",
        default_ja: "共通言語設定に従う",
        category_en: "Language",
        category_ja: "言語",
        label_en: "Manual / help language",
        label_ja: "マニュアル / ヘルプ言語設定",
        help_en: "changes the language of the key manual (?) and the right-click menu only",
        help_ja: "キーのマニュアル（?）と右クリックメニューの言語だけを変更します",
    },
];

/// 設定画面が扱わない設定（キー割当・ブックマーク・マクロ・テーマなど）の置き場を返す。
/// 設定画面の最後に直す場所を表示し、`scripts/settingscover.py` が `:where` の一覧と突き合わせる。
#[derive(Debug, Clone, Copy)]
pub struct Elsewhere {
    /// `:where` に表示されるファイル名である。init.lua に直接書く設定は "init.lua" とする。
    pub file: &'static str,
    pub what_en: &'static str,
    pub what_ja: &'static str,
    /// 設定を変更する方法の説明である。
    pub how_en: &'static str,
    pub how_ja: &'static str,
}

pub fn elsewhere() -> &'static [Elsewhere] {
    &[
        Elsewhere {
            file: "keymap.lua",
            what_en: "Key bindings",
            what_ja: "キー割当",
            how_en: "cian.set_keymap(\"j\", \"cursor_down\") — in keymap.lua or init.lua",
            how_ja: "cian.set_keymap(\"j\", \"cursor_down\") を keymap.lua か init.lua に書きます",
        },
        Elsewhere {
            file: "shortcuts.lua",
            what_en: "Bookmarks",
            what_ja: "ブックマーク",
            how_en: "made from the s menu. cian writes this file itself",
            how_ja: "s のメニューで追加・変更します。ファイルは cian が書き込みます",
        },
        Elsewhere {
            file: "macro.lua",
            what_en: "Macros",
            what_ja: "マクロ",
            how_en: "edit the file itself. :macro or @ runs them",
            how_ja: "ファイルを直接編集します。:macro か @ で実行します",
        },
        Elsewhere {
            file: "count.lua",
            what_en: "What :count counts",
            what_ja: ":count の集計対象",
            how_en: "edit the file itself",
            how_ja: "ファイルを直接編集します",
        },
        Elsewhere {
            file: "state.toml",
            what_en: "What cian remembers",
            what_ja: "cian が保存する状態",
            how_en: "the theme picked with :theme, the window's own look. cian writes it",
            how_ja: ":theme で選んだ配色や、ウィンドウ版の見た目です。ファイルは cian が書き込みます",
        },
        Elsewhere {
            file: "init.lua",
            what_en: "Theme",
            what_ja: "配色",
            how_en: ":theme opens a gallery, and the choice is remembered",
            how_ja: ":theme で一覧から選択します。選んだ配色は、次回の起動でも適用されます",
        },
        Elsewhere {
            file: "init.lua",
            what_en: "Font, input method, SharePoint, open rules",
            what_ja: "書体・IME・SharePoint・開き方",
            how_en: "cian.font{} cian.ime{} cian.sharepoint{} cian.open{} / cian.on_open()",
            how_ja: "cian.font{} cian.ime{} cian.sharepoint{} cian.open{} / cian.on_open()",
        },
    ]
}

/// 設定画面で入力された値を、`init.lua` に書く Lua の形にする。空の値は書かないため `None` を返す。
/// 型は `kind` で決め、文字列の `"true"` を真偽値にしない。
pub fn to_lua(kind: Kind, value: &str) -> Option<String> {
    // 前後の空白を除いてから、空かどうかを判定する。`" "` を値として書かないためである。
    // コマンドやアドレスに前後の空白は不要で、入力の誤りとして扱う。
    let v = value.trim();
    if v.is_empty() {
        return None;
    }
    Some(match kind {
        Kind::Bool => {
            if matches!(v, "true" | "1" | "on") { "true".into() } else { "false".into() }
        }
        Kind::Int => v.parse::<i64>().ok()?.to_string(),
        Kind::List => {
            let items: Vec<String> = v
                .split(['\n', ','])
                .map(|s| s.trim())
                .filter(|s| !s.is_empty())
                .map(crate::settings_list::quote)
                .collect();
            if items.is_empty() {
                return None;
            }
            format!("{{ {} }}", items.join(", "))
        }
        Kind::Text | Kind::Path | Kind::Choice(_) => crate::settings_list::quote(v),
    })
}

/// 設定リファレンス（`docs/config-reference.ja.md`）の中身を、`FIELDS` の表から組み立てる。
/// 文書を直し忘れると、試験 `the_config_reference_is_the_one_the_schema_makes` が失敗する。
pub fn config_reference_markdown() -> String {
    let mut out = String::new();
    out.push_str(HEADER);
    let mut category = "";
    for f in fields() {
        if f.category_ja != category {
            category = f.category_ja;
            out.push_str(&format!("\n### {category}\n\n"));
            out.push_str("| 設定 | 型 | 既定値 | 適用される前端 | 説明 |\n");
            out.push_str("| --- | --- | --- | --- | --- |\n");
        }
        let kind = match f.kind {
            Kind::Text => "文字列".to_string(),
            Kind::Path => "パス".to_string(),
            Kind::Bool => "入／切".to_string(),
            Kind::Int => "数".to_string(),
            Kind::List => "文字列の並び".to_string(),
            Kind::Choice(opts) => {
                let names: Vec<&str> = opts.iter().map(|(v, _)| *v).collect();
                format!("選択（{}）", names.join(" / "))
            }
        };
        let applies = match f.applies {
            Applies::Both => "両方",
            Applies::Tui => "端末版だけ",
            Applies::Gui => "ウィンドウ版だけ",
        };
        out.push_str(&format!(
            "| `{}` | {} | {} | {} | 【{}】{} |\n",
            f.name, kind, f.default_ja, applies, f.label_ja, f.help_ja
        ));
    }
    out.push_str(FOOTER);
    out
}

/// 生成する文書の前半である。文書のファイルに直接書いた説明は、生成し直すと消えるため、ソースに置く。
const HEADER: &str = r#"# 設定リファレンス（自動生成）

**このファイルは `CIAN_UPDATE_DOCS=1 cargo test -p cian-lua config_reference` で
生成します。直接編集しないでください。** 項目を変更する場合は、
`crates/cian-lua/src/settings_schema.rs` の `fields()` を編集します。設定画面も
同じ `fields()` を表示します。

## 置き場所

cian は、①があれば①を使います。①が無い場合は、②か③を使います。

```
① exe の隣の init.lua            （読み込みと書き込みの両方で優先されます）
② CIAN_CONFIG_DIR/init.lua      （環境変数で場所を指定した場合）
③ ~/.config/cian/init.lua       （②の指定が無い場合。Windows も同じ場所です）
```

- **exe の隣の `init.lua` は、`~/.config/cian` の `init.lua` より優先されます。**
  設定ごと USB メモリなどで持ち運べるようにするためです。設定を変更しても適用
  されない場合は、exe の隣に別の `init.lua` が無いかを確認してください
- **読み込んでいるファイルは `:where` で確認できます。** 読み込むファイルと、
  書き込む先の両方が表示されます
- 設定画面（ウィンドウ版の右クリックメニューの「設定…」か `:settings`）で保存すると、
  **変更した項目の行だけが書き換わります。** ほかの項目や、手で書き足した行は残ります
- 端末版には設定画面が無いため、`init.lua` を直接編集します

## 書き方の原則

**変更する項目だけを書いてください。** 既定値と同じ値を書くと、cian の更新で
既定値が変わっても、古い値のままになります。

```lua
cian.set_option("tab_width", 8)
cian.set_option("editor", "nvim")
```

同梱の見本（`examples/init.lua`）は、**すべての設定がコメントになっています。**
使う設定の行頭の `-- ` を削除し、値を書き換えると有効になります。

## 一覧
"#;

/// 生成した文書の後半である。
const FOOTER: &str = r#"
## この一覧に無い設定

**キー割り当て・SSH の接続先・スニペット・配色は、上の一覧にありません。**
`cian.set_option` ではなく、専用の書き方（`cian.set_keymap(…)`・`cian.ssh{…}`・
`cian.snippets{…}`・`cian.set_theme{…}`）で設定するためです。
キー割り当て・SSH の接続先・スニペットは、設定画面でも変更できます。読み書きの処理は
`settings_keymap.rs`・`settings_ssh.rs`・`settings_snips.rs` にあります。

**AI の接続先も、上の一覧にありません。** `cian.ai{…}` で設定します。書き方は
[README.ja.md](../README.ja.md) を参照してください。
"#;

// 文字列のエスケープは `settings_list::quote` だけを使う。別の関数を作ると、
// 片方だけ直したときに、複数行の値を保存した設定ファイルが壊れるためである。

#[cfg(test)]
mod tests {
    use super::*;

    /// `FIELDS` の表と `Options` の項目が1対1であることを確かめる。
    /// Rust では構造体の項目の名前を実行時に取得できないため、`lib.rs` のソースの文字を読む。
    #[test]
    fn every_option_has_a_row_and_no_row_is_invented() {
        let src = include_str!("lib.rs");
        let start = src.find("pub struct Options {").expect("the Options struct");
        let body = &src[start..start + src[start..].find("\n}").expect("its end")];
        let mut in_struct: Vec<&str> = Vec::new();
        // `pub 名前: 型,` の形で、名前が英小文字と `_` だけの行を項目とする。
        // 構造体の先頭の行（`pub struct Options {`）も `pub ` で始まり、項目と区別する必要があるためである。
        for line in body.lines() {
            let t = line.trim();
            let Some(rest) = t.strip_prefix("pub ") else { continue };
            let Some((name, _)) = rest.split_once(':') else { continue };
            if !name.is_empty() && name.chars().all(|c| c.is_ascii_lowercase() || c == '_') {
                in_struct.push(name);
            }
        }
        in_struct.sort_unstable();
        assert!(in_struct.len() >= 15, "Options の項目を読み取れていません: {in_struct:?}");

        let mut in_table: Vec<&str> = fields().iter().map(|f| f.name).collect();
        in_table.sort_unstable();

        let missing: Vec<_> = in_struct.iter().filter(|n| !in_table.contains(n)).collect();
        let invented: Vec<_> = in_table.iter().filter(|n| !in_struct.contains(n)).collect();
        assert!(missing.is_empty(), "設定画面に出ない設定があります: {missing:?}");
        assert!(invented.is_empty(), "Options に無いものが表にあります: {invented:?}");
    }

    /// `docs/config-reference.ja.md` が、`FIELDS` の表から作った文書と1字も違わないことを確かめる。
    /// `CIAN_UPDATE_DOCS=1` を付けて実行すると、試験が文書を書き直す。
    #[test]
    fn the_config_reference_is_the_one_the_schema_makes() {
        let doc = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../docs/config-reference.ja.md");
        let want = config_reference_markdown();
        if std::env::var_os("CIAN_UPDATE_DOCS").is_some() {
            std::fs::write(&doc, &want).expect("書けません");
            return;
        }
        // 改行の違いは比べない。Windows の checkout は `core.autocrlf` で
        // 改行を CRLF にするため、CRLF を LF に直してから比べる。
        let got = std::fs::read_to_string(&doc).unwrap_or_default().replace("\r\n", "\n");
        assert_eq!(
            got, want,
            "docs/config-reference.ja.md が古いです。\
             `CIAN_UPDATE_DOCS=1 cargo test -p cian-lua config_reference` で作り直してください"
        );
    }

    /// 欄の種類に合った Lua の値になる。文字列の `"true"` を真偽値にしない。
    #[test]
    fn values_become_the_lua_they_should() {
        assert_eq!(to_lua(Kind::Bool, "true").as_deref(), Some("true"));
        assert_eq!(to_lua(Kind::Bool, "いいえ").as_deref(), Some("false"));
        assert_eq!(to_lua(Kind::Int, "8").as_deref(), Some("8"));
        assert_eq!(to_lua(Kind::Text, "true").as_deref(), Some("\"true\""));
        assert_eq!(to_lua(Kind::List, "bak, dmp").as_deref(), Some("{ \"bak\", \"dmp\" }"));
        assert_eq!(to_lua(Kind::List, "bak\ndmp").as_deref(), Some("{ \"bak\", \"dmp\" }"));
        // 空の値は書かない。
        assert_eq!(to_lua(Kind::Text, "   "), None);
        assert_eq!(to_lua(Kind::Int, "yes"), None);
    }

    /// 改行を含む値も1行の Lua の文字列になり、保存した設定ファイルが壊れない。
    #[test]
    fn a_value_with_a_newline_stays_one_lua_line() {
        let lua = to_lua(Kind::Text, "cd /var/log\ntail -f x").expect("a value");
        assert!(!lua.contains('\n'), "{lua}");
        assert_eq!(lua, "\"cd /var/log\\ntail -f x\"");
        // 書き出した設定は Lua として読める。
        let out = crate::settings_edit::set_option_in("", "editor", Some(&lua));
        assert_eq!(crate::settings_edit::syntax_error(&out), None, "{out}");
    }

    /// Windows のパスの `\` をエスケープする。
    #[test]
    fn a_windows_path_survives_the_quoting() {
        let lua = to_lua(Kind::Path, r"C:\Users\you\Desktop").expect("a value");
        assert_eq!(lua, r#""C:\\Users\\you\\Desktop""#);
        // 引用符もエスケープする。
        assert_eq!(to_lua(Kind::Text, "a\"b").as_deref(), Some(r#""a\"b""#));
    }

    /// 同じ分類の項目が、表の中で離れずに並んでいることを確かめる。
    #[test]
    fn categories_are_not_scattered() {
        let mut seen: Vec<&str> = Vec::new();
        for f in fields() {
            if seen.last() != Some(&f.category_ja) {
                assert!(!seen.contains(&f.category_ja), "同じ分類の項目が離れて並んでいます: {}", f.category_ja);
                seen.push(f.category_ja);
            }
        }
        assert!(seen.len() >= 4, "{seen:?}");
    }
}
