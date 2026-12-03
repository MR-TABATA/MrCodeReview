//! `mrcr recipes`（観点の一覧）の、実行での試験。サブコマンドの形にしても、今までの使い方と出力が変わらないこと。
//! LLM は呼ばない。
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

struct Tmp(PathBuf);
static COUNTER: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

impl Tmp {
    fn new(tag: &str) -> Tmp {
        let n = COUNTER.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let d = std::env::temp_dir().join(format!("mrcr-recipes-cli-{tag}-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        Tmp(d)
    }
}

impl Drop for Tmp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// 独自観点（`myangle`）と、組み込みを上書きする観点（`security`）を置いた、使い捨てのリポジトリ。
fn repo_with_custom_recipes() -> (Tmp, PathBuf) {
    let t = Tmp::new("repo");
    let repo = t.0.join("r");
    let dir = repo.join(".mrcodereview").join("recipes");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("myangle.md"), "# 私の観点\n\n本文\n").unwrap();
    std::fs::write(dir.join("security.md"), "# 上書き\n\n本文\n").unwrap();
    (t, repo)
}

fn run(cwd: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_mrcr")).args(args).current_dir(cwd).output().unwrap()
}

fn stdout(o: &Output) -> String {
    String::from_utf8_lossy(&o.stdout).into_owned()
}

#[test]
fn recipes_lists_builtin_and_repo_recipes_with_their_source() {
    let (_t, repo) = repo_with_custom_recipes();
    let o = run(&repo, &["recipes"]);
    assert_eq!(o.status.code(), Some(0), "{}", String::from_utf8_lossy(&o.stderr));
    let out = stdout(&o);
    assert!(out.contains("bugs") && out.contains("組み込み"), "{out}");
    assert!(out.contains("myangle") && out.contains("私の観点") && out.contains("リポジトリ自作"), "{out}");
    let sec = out.lines().find(|l| l.starts_with("security")).expect("security の行");
    assert!(sec.contains("上書き") && sec.contains("リポジトリ自作"), "組み込みの上書きは、リポジトリ自作として出る: {sec}");
}

#[test]
fn recipes_list_and_every_option_position_give_the_same_output_as_plain_recipes() {
    let (_t, repo) = repo_with_custom_recipes();
    let r = repo.to_str().unwrap();
    let base = stdout(&run(&repo, &["recipes"]));
    assert!(!base.is_empty());
    for args in [
        vec!["recipes", "list"],
        vec!["recipes", "-C", r],
        vec!["recipes", "--repo", r],
        vec!["recipes", "list", "-C", r],
        vec!["recipes", "-C", r, "list"],
    ] {
        // -C なしは、リポジトリの中で実行する（既定は「いまのフォルダ」）。-C ありは、リポジトリの外（親）で実行して、-C が効いていることを確かめる
        let has_c = args.iter().any(|a| *a == "-C" || *a == "--repo");
        let cwd = if has_c { repo.parent().unwrap() } else { repo.as_path() };
        let o = run(cwd, &args);
        assert_eq!(o.status.code(), Some(0), "{args:?}");
        assert_eq!(stdout(&o), base, "{args:?}");
    }
}

#[test]
fn recipes_lang_switches_the_language_before_or_after_the_subcommand() {
    let (_t, repo) = repo_with_custom_recipes();
    let ja = stdout(&run(&repo, &["recipes"]));
    let en = stdout(&run(&repo, &["recipes", "-l", "en"]));
    assert_ne!(ja, en, "言語で出力が変わる");
    assert!(en.contains("built-in") || en.contains("repository"), "{en}");
    assert_eq!(stdout(&run(&repo, &["recipes", "list", "-l", "en"])), en);
    assert_eq!(stdout(&run(&repo, &["recipes", "--lang", "en", "list"])), en);
}

#[test]
fn recipes_with_a_missing_repo_still_lists_the_builtin_recipes() {
    // 従来の挙動: 存在しないリポジトリでも、組み込みの一覧を出して終了コード 0
    let (_t, repo) = repo_with_custom_recipes();
    let o = run(&repo, &["recipes", "-C", "/nonexistent/mrcr-test-xyz"]);
    assert_eq!(o.status.code(), Some(0));
    let out = stdout(&o);
    assert!(out.contains("bugs") && !out.contains("myangle"), "{out}");
}

#[test]
fn an_unknown_recipes_subcommand_is_a_usage_error_with_exit_2() {
    let (_t, repo) = repo_with_custom_recipes();
    let o = run(&repo, &["recipes", "nonexistent"]);
    assert_eq!(o.status.code(), Some(2), "{}", String::from_utf8_lossy(&o.stderr));
}

#[test]
fn completions_are_still_generated_for_every_shell_and_know_the_recipes_subcommand() {
    let (_t, repo) = repo_with_custom_recipes();
    for sh in ["bash", "zsh", "fish", "powershell", "elvish"] {
        let o = run(&repo, &["--completions", sh]);
        assert_eq!(o.status.code(), Some(0), "{sh}");
        assert!(stdout(&o).contains("recipes"), "{sh}");
    }
}

#[test]
fn show_prints_the_effective_recipe_with_its_source_and_marks_an_override() {
    let (_t, repo) = repo_with_custom_recipes();
    let own = run(&repo, &["recipes", "show", "myangle"]);
    assert_eq!(own.status.code(), Some(0));
    let s = stdout(&own);
    assert!(s.contains("ID: myangle") && s.contains("タイトル: 私の観点") && s.contains("提供元: リポジトリ自作\n"), "{s}");
    assert!(s.contains("マーカー: -") && s.trim_end().ends_with("本文"), "{s}");

    // 組み込みを上書きしている観点は、上書き後の本文を出し、上書きと分かる
    let ov = stdout(&run(&repo, &["recipes", "show", "security"]));
    assert!(ov.contains("提供元: リポジトリ自作（組み込みを上書き）") && ov.contains("# 上書き"), "{ov}");

    // 上書きの無い組み込み
    let b = stdout(&run(&repo, &["recipes", "show", "bugs"]));
    assert!(b.contains("提供元: 組み込み\n") && b.contains("---\n"), "{b}");
}

#[test]
fn show_works_with_repo_and_lang_options_in_either_position_and_reports_markers() {
    let (t, repo) = repo_with_custom_recipes();
    std::fs::write(repo.join(".mrcodereview/recipes/withmark.md"), "# M\n<!-- spec -->\n<!-- related -->\n").unwrap();
    let r = repo.to_str().unwrap();
    let base = stdout(&run(&repo, &["recipes", "show", "withmark"]));
    assert!(base.contains("マーカー: related, spec"), "{base}");
    assert_eq!(stdout(&run(&t.0, &["recipes", "show", "withmark", "-C", r])), base);
    assert_eq!(stdout(&run(&t.0, &["recipes", "-C", r, "show", "withmark"])), base);
    let en = stdout(&run(&repo, &["recipes", "-l", "en", "show", "myangle"]));
    assert!(en.contains("Title: 私の観点") && en.contains("Source: repository"), "{en}");
}

#[test]
fn show_of_an_unknown_id_is_exit_2_with_the_known_ids_on_stderr_and_empty_stdout() {
    let (_t, repo) = repo_with_custom_recipes();
    let o = run(&repo, &["recipes", "show", "nothing"]);
    assert_eq!(o.status.code(), Some(2));
    assert!(stdout(&o).is_empty());
    let e = String::from_utf8_lossy(&o.stderr);
    assert!(e.contains("「nothing」が見つかりません") && e.contains("bugs") && e.contains("myangle"), "{e}");
    // 引数なしは使い方のエラー
    assert_eq!(run(&repo, &["recipes", "show"]).status.code(), Some(2));
}
