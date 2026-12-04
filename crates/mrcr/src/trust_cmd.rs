//! `mrcr trust` — リポジトリ内の観点（`.mrcodereview/recipes/`）とパスごとの指示（`.mrcodereview/instructions/`）を、使ってよいか確認する。
//!
//! 答えは、リポジトリの外（データの置き場の `trust.json`）に、リポジトリの絶対パスをキーにして保存する（`mrcr_core::trust`）。
//! 確認の入口は、ここ（CLI）・フックを ON にするとき・Mac アプリ。フックは背景で動くので、その場では聞かない。

use mrcr_core::trust::{Gate, State};
use std::io::{IsTerminal, Write};
use std::path::Path;

pub use mrcr_core::trust::key_for;

/// 端末で、人が答えられるか（標準入力と標準エラーが、どちらも端末）。
pub fn interactive() -> bool {
    std::io::stdin().is_terminal() && std::io::stderr().is_terminal()
}

fn describe(gate: &Gate) -> String {
    let mut s = String::new();
    for p in gate.files.paths() {
        s.push_str(&format!("  - {p}\n"));
    }
    s
}

/// 「使ってよいか」を、端末で聞く。y / yes のときだけ true（Enter だけは、いいえ）。
fn ask(gate: &Gate) -> bool {
    let why = match &gate.state {
        State::Changed => "確認したあとに、内容が変わりました。",
        _ => "まだ確認していません。",
    };
    eprintln!("このリポジトリには、レビューの指示になるファイルがあります（{why}）:");
    eprint!("{}", describe(gate));
    eprintln!("これらの内容は、LLM に送るプロンプトに入ります。内容を信頼できるときだけ、使ってください（信頼しない場合は、組み込みの観点だけで、レビューします）。");
    eprint!("使ってよいですか？ [y/N] ");
    let _ = std::io::stderr().flush();
    let mut line = String::new();
    if std::io::stdin().read_line(&mut line).is_err() {
        return false;
    }
    matches!(line.trim().to_lowercase().as_str(), "y" | "yes")
}

/// レビューを始めるときの確認。端末で人が答えられる（`ask_user`）ときだけ聞く。聞かなかった・「いいえ」のときは、使えない状態のまま返す。
/// 呼び出し側は、`gate.notes()` を画面（標準エラー）に出す。
pub fn open_for_review(dir: &Path, repo: &Path, ask_user: bool) -> Gate {
    let key = key_for(repo);
    let mut gate = Gate::open(dir, &key, repo);
    if matches!(gate.state, State::NeverConfirmed | State::Changed) && ask_user && interactive() && ask(&gate) {
        if let Err(e) = gate.confirm(dir) {
            eprintln!("エラー: 確認を記録できませんでした: {e}");
        }
    }
    gate
}

/// フックを ON にしたあとの案内。確認が要るのに済んでいなければ、端末では聞き、聞けなければ、方法を伝える。
pub fn offer_after_hook_enable(dir: &Path, repo: &Path) {
    let gate = open_for_review(dir, repo, true);
    for n in gate.notes() {
        eprintln!("注意: {n}");
    }
    if matches!(gate.state, State::NeverConfirmed | State::Changed) {
        eprintln!("フックは背景で動くので、確認が済むまでは、組み込みの観点だけで動きます（使わなかったことは、hooks.log に残ります）。");
    }
}

/// `mrcr trust`。
pub fn run(dir: &Path, repo: &Path, revoke: bool, yes: bool, status: bool, json: bool) -> i32 {
    let key = key_for(repo);
    if revoke {
        return match Gate::revoke(dir, &key) {
            Ok(true) => {
                println!("確認を取り消しました: {key}");
                0
            }
            Ok(false) => {
                println!("確認の記録はありません: {key}");
                0
            }
            Err(e) => {
                eprintln!("エラー: {e}");
                2
            }
        };
    }
    let mut gate = Gate::open(dir, &key, repo);
    if status {
        let (label, code) = match &gate.state {
            State::NoFiles => ("no-files", 0),
            State::Trusted => ("trusted", 0),
            State::NeverConfirmed => ("never-confirmed", 1),
            State::Changed => ("changed", 1),
            State::Unreadable(_) => ("unreadable", 2),
        };
        if json {
            let v = serde_json::json!({ "repo": key, "state": label, "files": gate.files.paths(), "notes": gate.notes() });
            println!("{}", serde_json::to_string_pretty(&v).unwrap_or_default());
        } else {
            println!("{key}: {label}");
            print!("{}", describe(&gate));
            for n in gate.notes() {
                println!("{n}");
            }
        }
        return code;
    }
    match &gate.state {
        State::NoFiles => {
            println!("確認するファイルはありません（.mrcodereview/recipes/・.mrcodereview/instructions/ に .md が無い）: {key}");
            return 0;
        }
        State::Trusted => {
            println!("確認済みです（内容は、確認したときと同じです）: {key}");
            print!("{}", describe(&gate));
            return 0;
        }
        State::Unreadable(e) => {
            eprintln!("エラー: {e}");
            return 2;
        }
        State::NeverConfirmed | State::Changed => {}
    }
    let ok = if yes {
        eprintln!("--yes のため、確認します。対象:");
        eprint!("{}", describe(&gate));
        true
    } else if interactive() {
        ask(&gate)
    } else {
        eprintln!("エラー: 端末ではないため、聞けません。内容を確かめたうえで、`mrcr trust --yes` を実行してください。対象:");
        eprint!("{}", describe(&gate));
        return 2;
    };
    if !ok {
        println!("使わないことにしました（確認は記録していません）");
        return 1;
    }
    match gate.confirm(dir) {
        Ok(()) => {
            println!("確認しました: {key}");
            0
        }
        Err(e) => {
            eprintln!("エラー: {e}");
            2
        }
    }
}
