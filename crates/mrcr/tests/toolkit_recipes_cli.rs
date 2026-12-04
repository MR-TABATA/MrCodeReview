//! 組み込みの観点 `types`・`comments`・`simplify` の統合試験。LLM は呼ばない（`--mock`）。架空のリポジトリ・架空のデータの置き場。

use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

struct Tmp(PathBuf);
impl Tmp {
    fn new(tag: &str) -> Tmp {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static N: AtomicUsize = AtomicUsize::new(0);
        let d = std::env::temp_dir().join(format!("mrcr-toolkit-{tag}-{}-{}", std::process::id(), N.fetch_add(1, Ordering::SeqCst)));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        Tmp(d.canonicalize().unwrap())
    }
}
impl Drop for Tmp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn git(dir: &Path, args: &[&str]) {
    let o = Command::new("git")
        .args(["-c", "user.name=t", "-c", "user.email=t@example.com", "-c", "commit.gpgsign=false"])
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap();
    assert!(o.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&o.stderr));
}

fn mrcr(repo: &Tmp, data: &Tmp, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_mrcr"))
        .args(args)
        .env("MRCR_DATA_DIR", &data.0)
        .env_remove("ANTHROPIC_API_KEY")
        .env_remove("MRCR_MOCK_RESPONSE")
        .stdin(Stdio::null())
        .current_dir(&repo.0)
        .output()
        .unwrap()
}

fn setup() -> (Tmp, Tmp) {
    let repo = Tmp::new("repo");
    let data = Tmp::new("data");
    git(&repo.0, &["init", "-q", "-b", "main"]);
    std::fs::write(repo.0.join("account.rs"), "pub struct Account { pub balance: i64 }\n").unwrap();
    git(&repo.0, &["add", "."]);
    git(&repo.0, &["commit", "-q", "-m", "init"]);
    std::fs::write(repo.0.join("account.rs"), "/// 残高は、いつも 0 以上\npub struct Account { pub balance: i64, pub frozen: bool }\n").unwrap();
    git(&repo.0, &["commit", "-q", "-am", "change"]);
    (repo, data)
}

#[test]
fn the_three_code_recipes_are_listed_and_run_with_their_own_text_and_the_diff() {
    let (repo, data) = setup();
    let list = mrcr(&repo, &data, &["recipes"]);
    let text = String::from_utf8_lossy(&list.stdout).into_owned();
    for id in ["types", "comments", "simplify"] {
        assert!(text.lines().any(|l| l.starts_with(id) && l.contains("組み込み")), "{id} が一覧に出る: {text}");
    }
    let o = mrcr(&repo, &data, &["review", "--commit", "HEAD", "--mock", "--stdout", "--format", "json", "-r", "types,comments,simplify"]);
    assert!(o.status.code() == Some(0) || o.status.code() == Some(1), "{}", String::from_utf8_lossy(&o.stderr));
    let recs = mrcr_core::store::load_all(&data.0);
    assert_eq!(recs.len(), 3, "観点ごとに 1 回");
    for (id, marker) in [("types", "型の不変条件・カプセル化"), ("comments", "コメントの正確さ"), ("simplify", "読みにくさ・重複の整理")] {
        let r = recs.iter().find(|r| r.recipe.id == id).unwrap_or_else(|| panic!("{id} が走る"));
        assert!(r.prompt.contains(marker), "{id}: 観点の本文が入る");
        assert!(r.prompt.contains("pub frozen: bool"), "{id}: 差分が入る");
        assert!(!r.recipe.needs_spec && !r.recipe.needs_related, "{id}: 設計書も関連コードも要らない");
    }
}

#[test]
fn the_english_texts_are_used_with_lang_en_and_ask_for_a_verbatim_evidence_line() {
    let (repo, data) = setup();
    let o = mrcr(&repo, &data, &["review", "--commit", "HEAD", "--mock", "--stdout", "--format", "json", "--lang", "en", "-r", "types,comments,simplify"]);
    assert!(o.status.code() == Some(0) || o.status.code() == Some(1), "{}", String::from_utf8_lossy(&o.stderr));
    let recs = mrcr_core::store::load_all(&data.0);
    for (id, marker) in [("types", "Type Invariants & Encapsulation"), ("comments", "Comment Accuracy"), ("simplify", "Readability & Duplication")] {
        let r = recs.iter().find(|r| r.recipe.id == id).unwrap();
        assert!(r.prompt.contains(marker) && r.prompt.contains("`evidence`"), "{id}");
    }
}

#[test]
fn all_includes_the_new_recipes() {
    let (repo, data) = setup();
    // --all は、設計書が要る観点（spec）も走らせるので、設計書を 1 つ渡す
    std::fs::write(repo.0.join("SPEC.md"), "# 設計\n残高は 0 以上\n").unwrap();
    let o = mrcr(&repo, &data, &["review", "--commit", "HEAD", "--mock", "--stdout", "--format", "json", "--all", "--spec", "SPEC.md"]);
    assert!(o.status.code() == Some(0) || o.status.code() == Some(1), "{}", String::from_utf8_lossy(&o.stderr));
    let ids: Vec<String> = mrcr_core::store::load_all(&data.0).into_iter().map(|r| r.recipe.id).collect();
    for id in ["types", "comments", "simplify"] {
        assert!(ids.iter().any(|i| i == id), "--all に {id} が含まれる: {ids:?}");
    }
}
