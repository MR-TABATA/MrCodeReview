//! `<!-- opt-in -->` の観点が、`--all` では走らず、`-r <id>` で指定したときは走ることの統合試験。LLM は呼ばない（`--mock`）。架空のリポジトリ・架空のデータの置き場。

use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

struct Tmp(PathBuf);
impl Tmp {
    fn new(tag: &str) -> Tmp {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static N: AtomicUsize = AtomicUsize::new(0);
        let d = std::env::temp_dir().join(format!("mrcr-optin-{tag}-{}-{}", std::process::id(), N.fetch_add(1, Ordering::SeqCst)));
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
    std::fs::write(repo.0.join("account.rs"), "pub struct Account { pub balance: i64, pub frozen: bool }\n").unwrap();
    git(&repo.0, &["commit", "-q", "-am", "change"]);
    (repo, data)
}

fn ran_ids(data: &Tmp) -> Vec<String> {
    let mut ids: Vec<String> = mrcr_core::store::load_all(&data.0).into_iter().map(|r| r.recipe.id).collect();
    ids.sort();
    ids
}

const TARGETED: [&str; 5] = ["security-web", "security-auth", "security-oauth", "security-llm", "security-desktop"];

#[test]
fn all_runs_the_common_security_recipe_but_none_of_the_opt_in_ones() {
    let (repo, data) = setup();
    let o = mrcr(&repo, &data, &["review", "--commit", "HEAD", "--mock", "--stdout", "--format", "json", "--all", "--spec-text", "認証は必須"]);
    assert!(o.status.code() == Some(0) || o.status.code() == Some(1), "{}", String::from_utf8_lossy(&o.stderr));
    let ids = ran_ids(&data);
    assert!(ids.contains(&"security".to_string()), "共通の security は走る: {ids:?}");
    assert!(ids.contains(&"bugs".to_string()), "印のない観点は走る: {ids:?}");
    for id in TARGETED {
        assert!(!ids.contains(&id.to_string()), "{id} は --all で走らない: {ids:?}");
    }
    assert!(!ids.contains(&"conventions".to_string()), "conventions も、これまでどおり走らない");
}

#[test]
fn naming_an_opt_in_recipe_runs_it_and_the_marker_is_not_in_the_prompt() {
    let (repo, data) = setup();
    let o = mrcr(&repo, &data, &["review", "--commit", "HEAD", "--mock", "--stdout", "--format", "json", "-r", "security-web,security-auth"]);
    assert!(o.status.code() == Some(0) || o.status.code() == Some(1), "{}", String::from_utf8_lossy(&o.stderr));
    assert_eq!(ran_ids(&data), vec!["security-auth".to_string(), "security-web".to_string()]);
    for r in mrcr_core::store::load_all(&data.0) {
        assert!(r.recipe.opt_in, "{}: 印が記録に残る", r.recipe.id);
        assert!(!r.prompt.contains("opt-in"), "{}: 印は LLM に送らない", r.recipe.id);
        assert!(r.prompt.contains("pub frozen: bool"), "{}: 差分が入る", r.recipe.id);
    }
}

#[test]
fn the_listing_marks_exactly_the_opt_in_recipes() {
    let (repo, data) = setup();
    let o = mrcr(&repo, &data, &["recipes"]);
    let text = String::from_utf8_lossy(&o.stdout).into_owned();
    for line in text.lines().filter(|l| l.starts_with("security") || l.starts_with("bugs")) {
        let id = line.split_whitespace().next().unwrap();
        assert_eq!(line.contains("--all に含まれない"), TARGETED.contains(&id), "{line}");
    }
}
