use std::env;
use std::path::PathBuf;

use anyhow::Result;

fn main() -> Result<()> {
    let args: Vec<String> = env::args().skip(1).collect();
    if args.iter().any(|a| matches!(a.as_str(), "-v" | "-V" | "--version")) {
        println!("{}", cian_tui::version_text());
        return Ok(());
    }
    if args.iter().any(|a| matches!(a.as_str(), "-h" | "--help")) {
        println!("{}", cian_tui::usage_text());
        return Ok(());
    }
    if args.iter().any(|a| matches!(a.as_str(), "-man" | "--man")) {
        println!("{}", cian_tui::manual_text());
        return Ok(());
    }
    // 起動時に実行するマクロの指定を読む。`.lua` で終わる引数も、`--macro` の指定として扱う。
    // マクロのファイルを cian に関連付けておけば、ダブルクリックで実行できるためである。
    let mut macro_file: Option<PathBuf> = None;
    let mut macro_name: Option<String> = None;
    let mut positional: Vec<String> = Vec::new();
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--macro" | "-m" => {
                i += 1;
                if let Some(v) = args.get(i) {
                    macro_file = Some(PathBuf::from(v));
                }
            }
            "--macro-name" => {
                i += 1;
                if let Some(v) = args.get(i) {
                    macro_name = Some(v.clone());
                }
            }
            a if a.ends_with(".lua") && macro_file.is_none() => macro_file = Some(PathBuf::from(a)),
            a => positional.push(a.to_string()),
        }
        i += 1;
    }

    // パスを省いた場合、cian_tui::run が設定のホームを開く。作業ディレクトリは使わない。
    // ショートカットから起動した場合、作業ディレクトリは exe の置き場所になるためである。
    let left = positional.first().map(PathBuf::from);
    let right = positional.get(1).map(PathBuf::from);
    let startup = match (macro_file, macro_name) {
        (Some(f), _) => cian_tui::StartupMacro::File(f),
        (None, Some(n)) => cian_tui::StartupMacro::Named(n),
        (None, None) => cian_tui::StartupMacro::None,
    };
    let result = cian_tui::run(left, right, startup);
    // 端末の復元とセッションの保存は済んでいるため、デストラクタを走らせずに即座に終了する。
    // 応答しないシェルが残っていると、疑似コンソールの終了を待ち続け、cian が終了しなくなるためである。
    match result {
        Ok(()) => std::process::exit(0),
        Err(e) => {
            eprintln!("cian: {e:#}");
            std::process::exit(1);
        }
    }
}
