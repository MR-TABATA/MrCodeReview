//! `--fail-on <重大度>` の、実行での試験。LLM は呼ばない（`--mock` と `MRCR_MOCK_RESPONSE` で、返事を差し替える）。
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

struct Tmp(PathBuf);
static COUNTER: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

impl Tmp {
    fn new(tag: &str) -> Tmp {
        let n = COUNTER.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let d = std::env::temp_dir().join(format!("mrcr-fail-on-{tag}-{}-{n}", std::process::id()));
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

fn git(dir: &Path, args: &[&str]) {
    let o = Command::new("git")
        .args(["-c", "user.name=t", "-c", "user.email=t@example.com", "-c", "commit.gpgsign=false"])
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap();
    assert!(o.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&o.stderr));
}

/// 未コミットの変更が 1 つある、使い捨てのリポジトリ。引用（evidence）に使える行は `hello modified`。
fn setup_repo() -> (Tmp, PathBuf) {
    let parent = Tmp::new("repo");
    let repo = parent.0.join("r");
    std::fs::create_dir_all(&repo).unwrap();
    git(&repo, &["init", "-q", "-b", "main"]);
    std::fs::write(repo.join("a.txt"), "hello\n").unwrap();
    git(&repo, &["add", "."]);
    git(&repo, &["commit", "-q", "-m", "init"]);
    std::fs::write(repo.join("a.txt"), "hello modified\n").unwrap();
    (parent, repo)
}

/// 指摘 1 件の返事。`evidence` が差分にあれば verified、無ければ根拠不一致。
fn one(severity: &str, grounded: bool) -> String {
    let evidence = if grounded { "hello modified" } else { "この行は差分に無い" };
    format!(r#"{{"findings":[{{"file":"a.txt","line":1,"severity":"{severity}","title":"t","detail":"d","evidence":"{evidence}"}}]}}"#)
}

const NONE: &str = r#"{"findings":[]}"#;

/// `responses[n]` を、n+1 回目の LLM 呼び出しの返事にして、`-r` の観点で実行する。
fn run(repo: &Path, recipes: &str, responses: &[String], extra: &[&str]) -> Output {
    let data = Tmp::new("data");
    let mut c = Command::new(env!("CARGO_BIN_EXE_mrcr"));
    c.args(["review", "--since-last", "--mock", "--stdout", "-r", recipes, "-C"])
        .arg(repo)
        .args(extra)
        .env("MRCR_DATA_DIR", &data.0);
    for (i, r) in responses.iter().enumerate() {
        c.env(format!("MRCR_MOCK_RESPONSE_{}", i + 1), r);
    }
    c.output().unwrap()
}

fn code(o: &Output) -> Option<i32> {
    o.status.code()
}

fn err(o: &Output) -> String {
    String::from_utf8_lossy(&o.stderr).into_owned()
}

#[test]
fn without_fail_on_any_finding_still_exits_1_and_none_exits_0() {
    let (_p, repo) = setup_repo();
    let low = run(&repo, "bugs", &[one("low", true)], &[]);
    assert_eq!(code(&low), Some(1), "従来どおり: 指摘があれば 1。{}", err(&low));
    assert!(!err(&low).contains("しきい値"), "--fail-on なしでは、しきい値の表示は出ない");
    let none = run(&repo, "bugs", &[NONE.into()], &[]);
    assert_eq!(code(&none), Some(0), "{}", err(&none));
}

#[test]
fn fail_on_high_exits_1_with_the_count_on_stderr_when_a_verified_high_exists() {
    let (_p, repo) = setup_repo();
    let o = run(&repo, "bugs", &[one("high", true)], &["--fail-on", "high"]);
    assert_eq!(code(&o), Some(1), "{}", err(&o));
    assert!(err(&o).contains("しきい値以上の指摘が 1 件"), "{}", err(&o));
}

#[test]
fn fail_on_high_exits_0_when_only_medium_and_low_exist() {
    let (_p, repo) = setup_repo();
    for sev in ["medium", "low"] {
        let o = run(&repo, "bugs", &[one(sev, true)], &["--fail-on", "high"]);
        assert_eq!(code(&o), Some(0), "{sev}: {}", err(&o));
        assert!(!err(&o).contains("しきい値以上"), "{sev}: {}", err(&o));
    }
}

#[test]
fn fail_on_medium_exits_1_for_medium_or_above_and_0_for_low_only() {
    let (_p, repo) = setup_repo();
    assert_eq!(code(&run(&repo, "bugs", &[one("medium", true)], &["--fail-on", "medium"])), Some(1));
    assert_eq!(code(&run(&repo, "bugs", &[one("high", true)], &["--fail-on", "medium"])), Some(1));
    assert_eq!(code(&run(&repo, "bugs", &[one("low", true)], &["--fail-on", "medium"])), Some(0));
}

#[test]
fn fail_on_low_exits_1_for_any_verified_finding() {
    let (_p, repo) = setup_repo();
    assert_eq!(code(&run(&repo, "bugs", &[one("low", true)], &["--fail-on", "low"])), Some(1));
    assert_eq!(code(&run(&repo, "bugs", &[NONE.into()], &["--fail-on", "low"])), Some(0));
}

#[test]
fn unverified_findings_do_not_block_but_are_still_shown() {
    let (_p, repo) = setup_repo();
    let o = run(&repo, "bugs", &[one("high", false)], &["--fail-on", "high", "-f", "json"]);
    assert_eq!(code(&o), Some(0), "根拠不一致の high では止めない。{}", err(&o));
    let v: serde_json::Value = serde_json::from_slice(&o.stdout).expect("JSON");
    let n = v["results"][0]["findings"].as_array().unwrap().len();
    assert_eq!(n, 1, "表示は、今までどおり全件");
    assert_eq!(v["results"][0]["findings"][0]["verified"], false);
}

#[test]
fn an_empty_severity_counts_as_low_and_does_not_block_at_high() {
    let (_p, repo) = setup_repo();
    let r = r#"{"findings":[{"file":"a.txt","line":1,"severity":"","title":"t","detail":"d","evidence":"hello modified"}]}"#;
    let o = run(&repo, "bugs", &[r.into()], &["--fail-on", "high"]);
    assert_eq!(code(&o), Some(0), "{}", err(&o));
    assert!(!err(&o).contains("警告"), "空は警告しない: {}", err(&o));
    assert_eq!(code(&run(&repo, "bugs", &[r.into()], &["--fail-on", "low"])), Some(1), "low としては数えられる");
}

#[test]
fn a_missing_blank_or_null_severity_is_read_as_low_and_never_blocks_at_high() {
    let (_p, repo) = setup_repo();
    // 欄ごと無い・空白だけ・null。読み込み（parse）を通って low になる。high 扱いに退行すると、--fail-on high が 1 になる
    let variants = [
        r#"{"findings":[{"file":"a.txt","line":1,"title":"t","detail":"d","evidence":"hello modified"}]}"#,
        r#"{"findings":[{"file":"a.txt","line":1,"severity":"   ","title":"t","detail":"d","evidence":"hello modified"}]}"#,
        r#"{"findings":[{"file":"a.txt","line":1,"severity":null,"title":"t","detail":"d","evidence":"hello modified"}]}"#,
    ];
    for r in variants {
        let high = run(&repo, "bugs", &[r.into()], &["--fail-on", "high"]);
        assert_eq!(code(&high), Some(0), "{r}: {}", err(&high));
        assert!(!err(&high).contains("警告"), "low として読むので、警告は出ない: {}", err(&high));
        let low = run(&repo, "bugs", &[r.into()], &["--fail-on", "low"]);
        assert_eq!(code(&low), Some(1), "low のしきい値では数えられる: {r}: {}", err(&low));
    }
}

#[test]
fn an_unverified_unknown_severity_warns_but_exits_0() {
    let (_p, repo) = setup_repo();
    let o = run(&repo, "bugs", &[one("critical", false)], &["--fail-on", "high"]);
    assert_eq!(code(&o), Some(0), "根拠不一致は数えない: {}", err(&o));
    assert!(err(&o).contains("警告") && err(&o).contains("critical"), "値は警告に出る: {}", err(&o));
    assert!(!err(&o).contains("しきい値以上"), "{}", err(&o));
}

#[test]
fn a_warning_and_the_blocked_count_appear_together_when_unknown_and_high_are_mixed() {
    let (_p, repo) = setup_repo();
    let mixed = r#"{"findings":[
        {"file":"a.txt","line":1,"severity":"critical","title":"t1","detail":"d","evidence":"hello modified"},
        {"file":"a.txt","line":1,"severity":"high","title":"t2","detail":"d","evidence":"hello modified"}
    ]}"#;
    let o = run(&repo, "bugs", &[mixed.into()], &["--fail-on", "high"]);
    assert_eq!(code(&o), Some(1), "{}", err(&o));
    let e = err(&o);
    assert!(e.contains("警告") && e.contains("critical"), "警告: {e}");
    assert!(e.contains("しきい値以上の指摘が 1 件"), "critical は low 扱いなので、数えるのは high の 1 件: {e}");
}

#[test]
fn an_unknown_severity_counts_as_low_and_warns_on_stderr() {
    let (_p, repo) = setup_repo();
    let o = run(&repo, "bugs", &[one("critical", true)], &["--fail-on", "high"]);
    assert_eq!(code(&o), Some(0), "critical は low 扱い: {}", err(&o));
    assert!(err(&o).contains("警告") && err(&o).contains("critical"), "{}", err(&o));
}

#[test]
fn an_invalid_threshold_is_a_usage_error_with_exit_2() {
    let (_p, repo) = setup_repo();
    for bad in ["critical", "HIGH", ""] {
        let o = run(&repo, "bugs", &[one("high", true)], &["--fail-on", bad]);
        assert_eq!(code(&o), Some(2), "{bad:?}: {}", err(&o));
    }
}

#[test]
fn findings_from_all_recipes_are_summed_and_the_json_shape_is_unchanged() {
    let (_p, repo) = setup_repo();
    // 観点 2 つ、それぞれ high 1 件
    let two = [one("high", true), one("high", true)];
    let with = run(&repo, "bugs,security", &two, &["--fail-on", "high", "-f", "json"]);
    assert_eq!(code(&with), Some(1), "{}", err(&with));
    assert!(err(&with).contains("しきい値以上の指摘が 2 件"), "合算: {}", err(&with));
    let without = run(&repo, "bugs,security", &two, &["-f", "json"]);
    assert_eq!(code(&without), Some(1));
    let (a, b): (serde_json::Value, serde_json::Value) =
        (serde_json::from_slice(&with.stdout).unwrap(), serde_json::from_slice(&without.stdout).unwrap());
    assert_eq!(a["results"].as_array().unwrap().len(), 2);
    assert_eq!(keys(&a), keys(&b), "JSON の形は、--fail-on の有無で変わらない");
    assert_eq!(keys(&a["results"][0]), keys(&b["results"][0]));
    assert_eq!(a["results"][0]["findings"], b["results"][0]["findings"]);
}

fn keys(v: &serde_json::Value) -> Vec<String> {
    let mut k: Vec<String> = v.as_object().unwrap().keys().cloned().collect();
    k.sort();
    k
}

#[test]
fn a_failed_review_keeps_exit_2_even_with_fail_on() {
    let (_p, repo) = setup_repo();
    // 返事が JSON として読めない → レビュー自体の失敗（終了コード 2）
    let o = run(&repo, "bugs", &["これは JSON ではない".into()], &["--fail-on", "high"]);
    assert_eq!(code(&o), Some(2), "{}", err(&o));
}
