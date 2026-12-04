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

/// 規約ファイル（`conventions` 観点が送る）の確認を、端末で聞く。送るファイルの名前と文字数を見せる。
fn ask_conventions(gate: &Gate) -> bool {
    let why = match &gate.conv_state {
        State::Changed => "確認したあとに、内容が変わりました。",
        _ => "まだ確認していません。",
    };
    eprintln!("観点 conventions は、リポジトリの規約ファイルを、全文、LLM に送ります（{why}）:");
    for d in gate.conv.describe() {
        eprintln!("  - {d}");
    }
    eprintln!("内容を信頼できるときだけ、使ってください（信頼しない場合は、この観点は走らせません）。");
    eprint!("送ってよいですか？ [y/N] ");
    let _ = std::io::stderr().flush();
    let mut line = String::new();
    if std::io::stdin().read_line(&mut line).is_err() {
        return false;
    }
    matches!(line.trim().to_lowercase().as_str(), "y" | "yes")
}

/// レビューを始めるときの確認。端末で人が答えられる（`ask_user`）ときだけ聞く。聞かなかった・「いいえ」のときは、使えない状態のまま返す。
/// 呼び出し側は、`gate.notes()` を画面（標準エラー）に出す。
pub fn open_for_review(dir: &Path, repo: &Path, ask_user: bool, wants_conventions: bool) -> Gate {
    let key = key_for(repo);
    let mut gate = Gate::open(dir, &key, repo);
    if matches!(gate.state, State::NeverConfirmed | State::Changed) && ask_user && interactive() && ask(&gate) {
        if let Err(e) = gate.confirm(dir) {
            eprintln!("エラー: 確認を記録できませんでした: {e}");
        }
    }
    // 規約ファイルの確認は、観点 conventions を選んだときだけ（観点・指示の確認とは別）
    if wants_conventions && matches!(gate.conv_state, State::NeverConfirmed | State::Changed) && ask_user && interactive() && ask_conventions(&gate) {
        if let Err(e) = gate.confirm_conventions(dir) {
            eprintln!("エラー: 規約ファイルの確認を記録できませんでした: {e}");
        }
    }
    gate
}

/// フックを ON にしたあとの案内。確認が要るのに済んでいなければ、端末では聞き、聞けなければ、方法を伝える。
pub fn offer_after_hook_enable(dir: &Path, repo: &Path, wants_conventions: bool) {
    let gate = open_for_review(dir, repo, true, wants_conventions);
    for n in gate.notes() {
        eprintln!("注意: {n}");
    }
    if matches!(gate.state, State::NeverConfirmed | State::Changed) {
        eprintln!("フックは背景で動くので、確認が済むまでは、組み込みの観点だけで動きます（使わなかったことは、hooks.log に残ります）。");
    }
    if wants_conventions {
        if let Some(why) = gate.conventions_blocked() {
            eprintln!("注意: {why}（フックでは、確認が済むまで、観点 conventions は走りません。使わなかったことは、hooks.log に残ります）");
        }
    }
}

/// 何を聞くか（観点・指示の確認と、規約ファイルの確認は、別々に聞く）。
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Ask {
    RecipesAndInstructions,
    Conventions,
}

/// `mrcr trust`。
pub fn run(dir: &Path, repo: &Path, revoke: bool, yes: bool, status: bool, json: bool) -> i32 {
    run_with(dir, repo, revoke, yes, status, json, interactive(), &mut |g, which| match which {
        Ask::RecipesAndInstructions => ask(g),
        Ask::Conventions => ask_conventions(g),
    })
}

/// `run` の本体。端末で聞けるか（`tty`）と、聞いたときの答え（`answer`）を、外から渡せる（端末の無い試験で、断る分岐を確かめるため）。
#[allow(clippy::too_many_arguments)]
pub fn run_with(dir: &Path, repo: &Path, revoke: bool, yes: bool, status: bool, json: bool, tty: bool, answer: &mut dyn FnMut(&Gate, Ask) -> bool) -> i32 {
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
    let label_of = |st: &State| match st {
        State::NoFiles => ("no-files", 0),
        State::Trusted => ("trusted", 0),
        State::NeverConfirmed => ("never-confirmed", 1),
        State::Changed => ("changed", 1),
        State::Unreadable(_) => ("unreadable", 2),
    };
    let (label, code) = label_of(&gate.state);
    let (conv_label, conv_code) = label_of(&gate.conv_state);
    if status {
        let code = code.max(conv_code);
        if json {
            let v = serde_json::json!({
                "repo": key, "state": label, "files": gate.files.paths(), "notes": gate.notes(),
                "conventions": { "state": conv_label, "files": gate.conv.describe(), "notes": gate.conv.skipped_notes() },
            });
            println!("{}", serde_json::to_string_pretty(&v).unwrap_or_default());
        } else {
            println!("{key}: {label}");
            print!("{}", describe(&gate));
            for n in gate.notes() {
                println!("{n}");
            }
            println!("規約ファイル（観点 conventions が送る）: {conv_label}");
            for d in gate.conv.describe() {
                println!("  - {d}");
            }
            for n in gate.conv.skipped_notes() {
                println!("{n}");
            }
        }
        return code;
    }
    for st in [&gate.state, &gate.conv_state] {
        if let State::Unreadable(e) = st {
            eprintln!("エラー: {e}");
            return 2;
        }
    }
    let pend_main = matches!(gate.state, State::NeverConfirmed | State::Changed);
    let pend_conv = matches!(gate.conv_state, State::NeverConfirmed | State::Changed);
    if !pend_main && !pend_conv {
        if gate.state == State::NoFiles && gate.conv_state == State::NoFiles {
            println!("確認するファイルはありません（.mrcodereview/recipes/・.mrcodereview/instructions/ に .md が無く、規約ファイル（CLAUDE.md・AGENTS.md）も無い）: {key}");
            for n in gate.conv.skipped_notes() {
                println!("{n}");
            }
        } else {
            println!("確認済みです（内容は、確認したときと同じです）: {key}");
            print!("{}", describe(&gate));
            for d in gate.conv.describe() {
                println!("  - {d}（規約ファイル）");
            }
        }
        return 0;
    }
    if !yes && !tty {
        eprintln!("エラー: 端末ではないため、聞けません。内容を確かめたうえで、`mrcr trust --yes` を実行してください。対象:");
        if pend_main {
            eprint!("{}", describe(&gate));
        }
        if pend_conv {
            for d in gate.conv.describe() {
                eprintln!("  - {d}（規約ファイル）");
            }
        }
        return 2;
    }
    let mut declined = false;
    if pend_main {
        let ok = if yes {
            eprintln!("--yes のため、確認します。対象:");
            eprint!("{}", describe(&gate));
            true
        } else {
            answer(&gate, Ask::RecipesAndInstructions)
        };
        if ok {
            if let Err(e) = gate.confirm(dir) {
                eprintln!("エラー: {e}");
                return 2;
            }
        } else {
            declined = true;
        }
    }
    if pend_conv {
        let ok = if yes {
            eprintln!("--yes のため、規約ファイルを確認します。対象:");
            for d in gate.conv.describe() {
                eprintln!("  - {d}");
            }
            true
        } else {
            answer(&gate, Ask::Conventions)
        };
        if ok {
            if let Err(e) = gate.confirm_conventions(dir) {
                eprintln!("エラー: {e}");
                return 2;
            }
        } else {
            declined = true;
        }
    }
    if declined {
        println!("使わないことにしたものがあります（そのぶんの確認は記録していません）");
        return 1;
    }
    println!("確認しました: {key}");
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Tmp(std::path::PathBuf);
    impl Tmp {
        fn new(tag: &str) -> Tmp {
            use std::sync::atomic::{AtomicUsize, Ordering};
            static N: AtomicUsize = AtomicUsize::new(0);
            let p = std::env::temp_dir().join(format!("mrcr-trustcmd-{tag}-{}-{}", std::process::id(), N.fetch_add(1, Ordering::SeqCst)));
            let _ = std::fs::remove_dir_all(&p);
            std::fs::create_dir_all(&p).unwrap();
            Tmp(p)
        }
    }
    impl Drop for Tmp {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn repo(with_recipes: bool) -> Tmp {
        let r = Tmp::new("repo");
        if with_recipes {
            std::fs::create_dir_all(r.0.join(".mrcodereview/recipes")).unwrap();
            std::fs::write(r.0.join(".mrcodereview/recipes/mine.md"), "# 自分\n").unwrap();
        }
        std::fs::write(r.0.join("CLAUDE.md"), "# 規約\n- 決まり\n").unwrap();
        r
    }

    /// 聞かれた順に、決めた答えを返す。聞かれた内容も控える。
    fn go(data: &Tmp, repo: &Tmp, answers: &[(Ask, bool)]) -> (i32, Vec<Ask>) {
        let mut asked = Vec::new();
        let code = run_with(&data.0, &repo.0, false, false, false, false, true, &mut |_, which| {
            asked.push(which);
            answers.iter().find(|(a, _)| *a == which).map(|(_, y)| *y).unwrap_or(false)
        });
        (code, asked)
    }

    fn states(data: &Tmp, repo: &Tmp) -> (State, State) {
        let g = Gate::open(&data.0, &key_for(&repo.0), &repo.0);
        (g.state, g.conv_state)
    }

    #[test]
    fn answering_yes_to_the_recipes_and_no_to_the_conventions_records_only_the_former_and_exits_1() {
        let (data, r) = (Tmp::new("data"), repo(true));
        let (code, asked) = go(&data, &r, &[(Ask::RecipesAndInstructions, true), (Ask::Conventions, false)]);
        assert_eq!(code, 1);
        assert_eq!(asked, vec![Ask::RecipesAndInstructions, Ask::Conventions], "別々に聞く");
        assert_eq!(states(&data, &r), (State::Trusted, State::NeverConfirmed), "断った規約ファイルは、確認済みにならない");
    }

    #[test]
    fn answering_no_to_the_recipes_and_yes_to_the_conventions_records_only_the_latter_and_exits_1() {
        let (data, r) = (Tmp::new("data"), repo(true));
        let (code, _) = go(&data, &r, &[(Ask::RecipesAndInstructions, false), (Ask::Conventions, true)]);
        assert_eq!(code, 1);
        assert_eq!(states(&data, &r), (State::NeverConfirmed, State::Trusted));
    }

    #[test]
    fn when_only_the_conventions_exist_only_they_are_asked_and_a_no_records_nothing() {
        let (data, r) = (Tmp::new("data"), repo(false));
        let (code, asked) = go(&data, &r, &[(Ask::Conventions, false)]);
        assert_eq!((code, asked), (1, vec![Ask::Conventions]), "観点・指示は、確認するものが無いので聞かない");
        assert_eq!(states(&data, &r), (State::NoFiles, State::NeverConfirmed));
        let (code, _) = go(&data, &r, &[(Ask::Conventions, true)]);
        assert_eq!(code, 0);
        assert_eq!(states(&data, &r), (State::NoFiles, State::Trusted));
    }

    #[test]
    fn yes_to_both_exits_0_and_a_confirmed_repo_asks_nothing() {
        let (data, r) = (Tmp::new("data"), repo(true));
        assert_eq!(go(&data, &r, &[(Ask::RecipesAndInstructions, true), (Ask::Conventions, true)]).0, 0);
        assert_eq!(states(&data, &r), (State::Trusted, State::Trusted));
        let (code, asked) = go(&data, &r, &[]);
        assert_eq!((code, asked.is_empty()), (0, true));
    }

    #[test]
    fn without_a_terminal_and_without_yes_nothing_is_asked_or_recorded() {
        let (data, r) = (Tmp::new("data"), repo(true));
        let mut asked = 0;
        let code = run_with(&data.0, &r.0, false, false, false, false, false, &mut |_, _| {
            asked += 1;
            true
        });
        assert_eq!((code, asked), (2, 0));
        assert_eq!(states(&data, &r), (State::NeverConfirmed, State::NeverConfirmed));
    }
}
