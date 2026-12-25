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

#[test]
fn refactor_is_opt_in_so_all_skips_it_and_naming_it_runs_it_with_related_code() {
    let (repo, data) = setup();
    std::fs::write(repo.0.join("SPEC.md"), "# 設計\n残高は 0 以上\n").unwrap();
    let o = mrcr(&repo, &data, &["review", "--commit", "HEAD", "--mock", "--stdout", "--format", "json", "--all", "--spec", "SPEC.md"]);
    assert!(o.status.code() == Some(0) || o.status.code() == Some(1), "{}", String::from_utf8_lossy(&o.stderr));
    let ids: Vec<String> = mrcr_core::store::load_all(&data.0).into_iter().map(|r| r.recipe.id).collect();
    // 記録が 1 件も無いと、下の「含まれない」は何も確かめないので、通常の観点の記録があることを先に見る
    assert!(ids.iter().any(|i| i == "bugs"), "--all の記録が残る: {ids:?}");
    assert!(ids.iter().all(|i| i != "refactor"), "--all に refactor は含まれない: {ids:?}");

    for (lang, title) in [("ja", "リファクタリングの提案"), ("en", "Refactoring Suggestions")] {
        let (repo, data) = setup();
        let o = mrcr(&repo, &data, &["review", "--commit", "HEAD", "--mock", "--stdout", "--format", "json", "--lang", lang, "-r", "refactor"]);
        assert!(o.status.code() == Some(0) || o.status.code() == Some(1), "{}", String::from_utf8_lossy(&o.stderr));
        let recs = mrcr_core::store::load_all(&data.0);
        assert_eq!(recs.len(), 1);
        let r = &recs[0];
        assert!(r.recipe.needs_related && !r.recipe.needs_spec, "関連コードを使い、設計書は要らない");
        assert!(r.prompt.contains(title) && r.prompt.contains("pub frozen: bool"), "{lang}: 本文と差分が入る");
        assert!(!r.prompt.contains("opt-in"), "印は LLM に送らない");
    }
}

/// 差分で呼んでいる既存の関数（変えていないファイル）が、関連コードとして送る文に入る。重複・既存の関数の提案に要る。
#[test]
fn refactor_sends_the_unchanged_code_that_the_diff_refers_to() {
    let repo = Tmp::new("rel");
    let data = Tmp::new("reldata");
    git(&repo.0, &["init", "-q", "-b", "main"]);
    std::fs::write(repo.0.join("util.py"), "def format_shipping_label(order):\n    return 'UNCHANGED-HELPER-BODY ' + order\n").unwrap();
    std::fs::write(repo.0.join("app.py"), "def show(order):\n    return order\n").unwrap();
    git(&repo.0, &["add", "."]);
    git(&repo.0, &["commit", "-q", "-m", "init"]);
    std::fs::write(repo.0.join("app.py"), "def show(order):\n    return format_shipping_label(order)\n").unwrap();
    git(&repo.0, &["commit", "-q", "-am", "change"]);

    let o = mrcr(&repo, &data, &["review", "--commit", "HEAD", "--mock", "--stdout", "--format", "json", "-r", "refactor"]);
    assert!(o.status.code() == Some(0) || o.status.code() == Some(1), "{}", String::from_utf8_lossy(&o.stderr));
    let recs = mrcr_core::store::load_all(&data.0);
    assert_eq!(recs.len(), 1);
    assert!(recs[0].prompt.contains("UNCHANGED-HELPER-BODY"), "変えていないファイルの関数が、送る文に入る: {}", recs[0].prompt);
}

const PLAN_DOC: &str = "# 新しい同期機能の構想\n\n- 目的: 端末間で、メモを同期する\n- 方式: 後で決める\n- 対象の端末の数: 未定\n";

fn doc_repo() -> (Tmp, Tmp) {
    let repo = Tmp::new("doc");
    let data = Tmp::new("docdata");
    std::fs::write(repo.0.join("plan.md"), PLAN_DOC).unwrap();
    (repo, data)
}

#[test]
fn builder_check_runs_on_a_document_given_directly_and_the_document_is_what_is_sent() {
    let (repo, data) = doc_repo();
    let o = mrcr(&repo, &data, &["review", "plan.md", "--mock", "--stdout", "--format", "json", "-r", "builder-check"]);
    assert!(o.status.code() == Some(0) || o.status.code() == Some(1), "{}", String::from_utf8_lossy(&o.stderr));
    let recs = mrcr_core::store::load_all(&data.0);
    assert_eq!(recs.len(), 1);
    assert_eq!(recs[0].recipe.id, "builder-check");
    assert!(recs[0].prompt.contains("計画前の未解決の質問") && recs[0].prompt.contains("方式: 後で決める"), "観点の本文と、文書の全文が入る");
    assert!(recs[0].prompt.contains("`title`") && recs[0].prompt.contains("`evidence`"), "質問を指摘の形に当てはめる指示が入る");
}

#[test]
fn builder_check_is_not_in_the_default_for_a_document_but_other_code_recipes_still_refused() {
    let (repo, data) = doc_repo();
    // 観点を指定しない: これまでの 4 観点だけ（既定の LLM 呼び出しは増えない）
    let o = mrcr(&repo, &data, &["review", "plan.md", "--mock", "--stdout", "--format", "json"]);
    assert!(o.status.code() == Some(0) || o.status.code() == Some(1), "{}", String::from_utf8_lossy(&o.stderr));
    let mut ids: Vec<String> = mrcr_core::store::load_all(&data.0).into_iter().map(|r| r.recipe.id).collect();
    ids.sort();
    assert_eq!(ids, vec!["doc-claims", "doc-core", "doc-reality", "doc-steps"]);
    // 文書の直接指定で、コードの観点は、これまでどおり断られる
    let bad = mrcr(&repo, &data, &["review", "plan.md", "--mock", "--stdout", "--format", "json", "-r", "types"]);
    assert_eq!(bad.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&bad.stderr).contains("builder-check"), "断る案内に、指定できる観点として出る: {}", String::from_utf8_lossy(&bad.stderr));
}

#[test]
fn builder_check_english_text_is_used_with_lang_en() {
    let (repo, data) = doc_repo();
    let o = mrcr(&repo, &data, &["review", "plan.md", "--mock", "--stdout", "--format", "json", "--lang", "en", "-r", "builder-check"]);
    assert!(o.status.code() == Some(0) || o.status.code() == Some(1), "{}", String::from_utf8_lossy(&o.stderr));
    let recs = mrcr_core::store::load_all(&data.0);
    assert!(recs[0].prompt.contains("Open Questions Before Planning"));
}
