//! 関連コードから除いた名前・一部だけ送った名前が、端末（標準エラー）に出て、結果（標準出力の JSON）を壊さないことの統合試験。
//! LLM は呼ばない（`--mock`）。架空のリポジトリ・架空のデータの置き場。

use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

struct Tmp(PathBuf);
impl Tmp {
    fn new(tag: &str) -> Tmp {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static N: AtomicUsize = AtomicUsize::new(0);
        let d = std::env::temp_dir().join(format!("mrcr-related-cli-{tag}-{}-{}", std::process::id(), N.fetch_add(1, Ordering::SeqCst)));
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

/// `getPrice` の引数を変え、使う側を `callers` 行、たまたま変更行に出る名前 `commonLabel` を 60 行持つリポジトリ。
fn setup(callers: usize) -> (Tmp, Tmp) {
    let (repo, data) = (Tmp::new("repo"), Tmp::new("data"));
    git(&repo.0, &["init", "-q", "-b", "main"]);
    let price = "export function getPrice(sku) {\n  return 1;\n}\nrender(commonLabel);\n";
    std::fs::write(repo.0.join("price.js"), price).unwrap();
    std::fs::write(repo.0.join("labels.js"), "use(commonLabel);\n".repeat(60)).unwrap();
    std::fs::write(repo.0.join("calls.js"), (0..callers).map(|i| format!("total += getPrice(\"sku-number-{i:05}\");\n")).collect::<String>()).unwrap();
    git(&repo.0, &["add", "."]);
    git(&repo.0, &["commit", "-q", "-m", "init"]);
    std::fs::write(repo.0.join("price.js"), price.replace("(sku)", "(sku, tax)").replace("render(commonLabel)", "render(commonLabel, 1)")).unwrap();
    (repo, data)
}

fn review(callers: usize, lang: &str) -> (String, String) {
    let (repo, data) = setup(callers);
    let o = mrcr(&repo, &data, &["review", "-r", "consistency", "--mock", "--stdout", "--format", "json", "--lang", lang]);
    let (out, err) = (String::from_utf8(o.stdout).unwrap(), String::from_utf8(o.stderr).unwrap());
    assert!(matches!(o.status.code(), Some(0 | 1)), "{err}");
    serde_json::from_str::<serde_json::Value>(&out).unwrap_or_else(|e| panic!("標準出力が JSON でない: {e}\n{out}"));
    (out, err)
}

#[test]
fn left_out_and_partly_sent_names_are_told_on_stderr_in_both_languages() {
    let (out, err) = review(3_000, "ja");
    assert!(err.contains("「commonLabel」は使用箇所が 60 か所と多く"), "{err}");
    assert!(err.contains("「getPrice」は使用箇所が 3000 か所あり"), "{err}");
    assert!(!out.contains("関連コード:"), "結果には混ぜない: {out}");
    let (_, err) = review(3_000, "en");
    assert!(err.contains("\"getPrice\" has 3000 usages, but only"), "{err}");
}

#[test]
fn nothing_is_said_about_a_name_whose_usages_were_all_sent() {
    let (_, err) = review(200, "ja");
    assert!(!err.contains("getPrice"), "{err}");
}
