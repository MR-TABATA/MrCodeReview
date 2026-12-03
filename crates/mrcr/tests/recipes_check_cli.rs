//! `mrcr recipes check [id]` の、実行での試験。LLM は呼ばない（API キーを環境から外しても動く）。
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

struct Tmp(PathBuf);
static COUNTER: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

impl Tmp {
    fn new(tag: &str) -> Tmp {
        let n = COUNTER.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let d = std::env::temp_dir().join(format!("mrcr-check-cli-{tag}-{}-{n}", std::process::id()));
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

const GOOD: &str = "# 私の観点\n\n本文\n\n- `high`: 重い\n- `medium`: 中\n- `low`: 軽い\n";
const CRITERIA: &str = "`high` `medium` `low`";

/// リポジトリ（フォルダ）に、観点ファイルを置く。`files` は（ファイル名, 中身のバイト列）。
fn repo_with(files: &[(&str, &[u8])]) -> (Tmp, PathBuf) {
    let t = Tmp::new("repo");
    let repo = t.0.join("r");
    let dir = repo.join(".mrcodereview").join("recipes");
    std::fs::create_dir_all(&dir).unwrap();
    for (name, body) in files {
        std::fs::write(dir.join(name), body).unwrap();
    }
    (t, repo)
}

fn run(cwd: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_mrcr"))
        .args(args)
        .current_dir(cwd)
        // LLM を呼ばないことの確認: API キーが無くても動く
        .env_remove("ANTHROPIC_API_KEY")
        .env("MRCR_DATA_DIR", cwd.join("no-data-dir-needed"))
        .output()
        .unwrap()
}

fn out(o: &Output) -> String {
    String::from_utf8_lossy(&o.stdout).into_owned()
}
fn err(o: &Output) -> String {
    String::from_utf8_lossy(&o.stderr).into_owned()
}

/// 不備を 1 つずつ入れた観点（エラー 3 件・警告 4 件）。
fn faulty() -> Vec<(&'static str, Vec<u8>)> {
    vec![
        ("ok.md", GOOD.as_bytes().to_vec()),
        ("日本語.md", GOOD.as_bytes().to_vec()),                                          // エラー: id
        ("empty.md", b"  \n".to_vec()),                                                    // エラー: 本文が空
        ("bad.md", vec![0xff, 0xfe, 0x00]),                                                // エラー: 読めない
        ("nosev.md", "# 題\n\n本文だけ\n".as_bytes().to_vec()),                            // 警告: 基準なし
        ("typo.md", format!("# 題\n<!--spec-->\n{CRITERIA}\n").into_bytes()),              // 警告: マーカー
        ("notitle.md", format!("本文\n{CRITERIA}\n").into_bytes()),                        // 警告: タイトル
        ("security.md", GOOD.as_bytes().to_vec()),                                         // 警告: 組み込みの上書き
    ]
}

fn faulty_repo() -> (Tmp, PathBuf) {
    let owned = faulty();
    let files: Vec<(&str, &[u8])> = owned.iter().map(|(n, b)| (*n, b.as_slice())).collect();
    repo_with(&files)
}

#[test]
fn every_kind_of_fault_is_reported_and_errors_make_the_exit_code_1() {
    let (_t, repo) = faulty_repo();
    let o = run(&repo, &["recipes", "check"]);
    assert_eq!(o.status.code(), Some(1), "{}\n{}", out(&o), err(&o));
    let s = out(&o);
    for want in [
        "日本語",              // id
        "Git フックで使えない形",
        "本文が空です",
        "ファイルを読めません",
        "重大度の基準（high / medium / low）の記述がありません",
        "マーカーの綴りが違うようです: <!--spec-->",
        "タイトル（先頭の `# 見出し`）がありません",
        "組み込みの観点「security」を上書きしています",
    ] {
        assert!(s.contains(want), "{want}\n{s}");
    }
    assert!(s.contains("8 件を検査: エラー 3 件、警告 4 件"), "{s}");
    let ok_line = s.lines().find(|l| l.trim_start().starts_with("ok ")).expect("ok の行");
    assert!(ok_line.contains("問題なし"), "{ok_line}");
}

#[test]
fn builtin_recipes_are_not_listed_when_the_id_is_omitted() {
    let (_t, repo) = repo_with(&[("ok.md", GOOD.as_bytes())]);
    let o = run(&repo, &["recipes", "check"]);
    assert_eq!(o.status.code(), Some(0), "{}", err(&o));
    let s = out(&o);
    assert!(s.contains("ok") && !s.contains("bugs") && !s.contains("tf-state"), "{s}");
    assert!(s.contains("1 件") || s.contains("問題なし"), "{s}");
}

#[test]
fn warnings_only_exit_0_and_strict_makes_them_exit_1() {
    let (_t, repo) = repo_with(&[("nosev.md", "# 題\n本文\n".as_bytes()), ("ok.md", GOOD.as_bytes())]);
    let normal = run(&repo, &["recipes", "check"]);
    assert_eq!(normal.status.code(), Some(0), "{}", out(&normal));
    assert!(out(&normal).contains("警告 1 件"), "{}", out(&normal));
    let strict = run(&repo, &["recipes", "check", "--strict"]);
    assert_eq!(strict.status.code(), Some(1), "{}", out(&strict));
    assert_eq!(out(&strict), out(&normal), "--strict は、終了コードだけを変える（出力は同じ）");
}

#[test]
fn a_clean_repo_exits_0_even_with_strict() {
    let (_t, repo) = repo_with(&[("ok.md", GOOD.as_bytes())]);
    for args in [vec!["recipes", "check"], vec!["recipes", "check", "--strict"]] {
        let o = run(&repo, &args);
        assert_eq!(o.status.code(), Some(0), "{args:?}: {}", out(&o));
        assert!(out(&o).contains("問題なし"));
    }
}

#[test]
fn errors_exit_1_with_or_without_strict_and_an_override_is_only_a_warning_until_strict() {
    let (_t, repo) = repo_with(&[("security.md", GOOD.as_bytes())]);
    let n = run(&repo, &["recipes", "check"]);
    assert_eq!(n.status.code(), Some(0), "上書きは警告: {}", out(&n));
    assert!(out(&n).contains("組み込みの観点「security」を上書きしています"));
    assert_eq!(run(&repo, &["recipes", "check", "--strict"]).status.code(), Some(1));
    let (_t2, repo2) = repo_with(&[("empty.md", b"")]);
    assert_eq!(run(&repo2, &["recipes", "check"]).status.code(), Some(1));
    assert_eq!(run(&repo2, &["recipes", "check", "--strict"]).status.code(), Some(1));
}

#[test]
fn checking_one_id_checks_only_that_recipe() {
    let (_t, repo) = faulty_repo();
    let o = run(&repo, &["recipes", "check", "typo"]);
    assert_eq!(o.status.code(), Some(0), "警告だけ: {}", out(&o));
    let s = out(&o);
    assert!(s.contains("typo") && s.contains("<!--spec-->") && !s.contains("empty") && !s.contains("nosev"), "{s}");
    assert!(s.contains("1 件を検査: エラー 0 件、警告 1 件"), "{s}");
}

#[test]
fn an_unknown_id_a_builtin_id_and_a_missing_repo_are_exit_2_with_a_reason_on_stderr() {
    let (t, repo) = repo_with(&[("ok.md", GOOD.as_bytes())]);
    let unknown = run(&repo, &["recipes", "check", "nothing"]);
    assert_eq!(unknown.status.code(), Some(2));
    assert!(err(&unknown).contains("「nothing」が見つかりません") && err(&unknown).contains("ok"), "{}", err(&unknown));
    assert!(out(&unknown).is_empty(), "結果は標準出力に出さない");

    let builtin = run(&repo, &["recipes", "check", "bugs"]);
    assert_eq!(builtin.status.code(), Some(2));
    assert!(err(&builtin).contains("組み込みの観点です"), "{}", err(&builtin));

    let missing = run(&t.0, &["recipes", "check", "-C", t.0.join("nonexistent").to_str().unwrap()]);
    assert_eq!(missing.status.code(), Some(2));
    assert!(err(&missing).contains("リポジトリが見つかりません"), "{}", err(&missing));
}

#[test]
fn no_recipes_dir_is_exit_0_and_says_so() {
    let t = Tmp::new("empty");
    let o = run(&t.0, &["recipes", "check"]);
    assert_eq!(o.status.code(), Some(0), "{}", err(&o));
    assert!(out(&o).contains("リポジトリ側の観点がありません"), "{}", out(&o));
    // id を指定したのに、リポジトリ側の観点が 1 つも無いときは、検査できない（2）
    assert_eq!(run(&t.0, &["recipes", "check", "x"]).status.code(), Some(2));
}

#[test]
fn repo_and_lang_options_work_before_or_after_the_subcommand_and_en_is_english() {
    let (_t, repo) = faulty_repo();
    let r = repo.to_str().unwrap();
    let base = run(&repo, &["recipes", "check"]);
    let parent = repo.parent().unwrap();
    for args in [
        vec!["recipes", "check", "-C", r],
        vec!["recipes", "-C", r, "check"],
        vec!["recipes", "check", "--repo", r],
    ] {
        let o = run(parent, &args);
        assert_eq!(o.status.code(), Some(1), "{args:?}");
        // 先頭の「観点の検査: <パス>」の行は、パスの表記が同じ（canonicalize 済み）
        assert_eq!(out(&o), out(&base), "{args:?}");
    }
    let en = run(&repo, &["recipes", "check", "-l", "en"]);
    assert_eq!(en.status.code(), Some(1));
    let s = out(&en);
    assert!(s.contains("Recipe check:") && s.contains("Checked 8: 3 error(s), 4 warning(s)"), "{s}");
    assert!(s.contains("This overrides the built-in recipe `security`"), "{s}");
    let en2 = run(&repo, &["recipes", "-l", "en", "check"]);
    assert_eq!(out(&en2), s);
}

#[test]
fn check_never_modifies_the_recipe_files() {
    let (_t, repo) = faulty_repo();
    let dir = repo.join(".mrcodereview").join("recipes");
    let snapshot = || {
        let mut v: Vec<(String, Vec<u8>)> = std::fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .map(|e| (e.file_name().to_string_lossy().into_owned(), std::fs::read(e.path()).unwrap()))
            .collect();
        v.sort();
        v
    };
    let before = snapshot();
    for args in [vec!["recipes", "check"], vec!["recipes", "check", "--strict"], vec!["recipes", "check", "typo"]] {
        run(&repo, &args);
    }
    assert_eq!(snapshot(), before);
}

#[test]
fn json_output_has_the_same_exit_codes_and_a_parseable_body() {
    let (_t, repo) = faulty_repo();
    let o = run(&repo, &["recipes", "check", "--json"]);
    assert_eq!(o.status.code(), Some(1), "{}", err(&o));
    let v: serde_json::Value = serde_json::from_str(&out(&o)).expect("標準出力は JSON だけ");
    assert_eq!((v["checked"].as_u64(), v["errors"].as_u64(), v["warnings"].as_u64()), (Some(8), Some(3), Some(4)));
    let recipes = v["recipes"].as_array().unwrap();
    assert_eq!(recipes.len(), 8);
    let ok = recipes.iter().find(|r| r["id"] == "ok").unwrap();
    assert_eq!(ok["issues"].as_array().unwrap().len(), 0, "問題のない観点も載る");
    let typo = recipes.iter().find(|r| r["id"] == "typo").unwrap();
    assert_eq!(typo["issues"][0]["code"], "marker_typo");
    assert_eq!(typo["issues"][0]["found"], "<!--spec-->");
    assert!(typo["issues"][0]["message"].as_str().unwrap().contains("マーカー"));
    let en = run(&repo, &["recipes", "check", "--json", "-l", "en"]);
    let ve: serde_json::Value = serde_json::from_str(&out(&en)).unwrap();
    let t = ve["recipes"].as_array().unwrap().iter().find(|r| r["id"] == "typo").unwrap();
    assert!(t["issues"][0]["message"].as_str().unwrap().contains("misspelled marker"));
    assert_eq!(t["issues"][0]["code"], "marker_typo", "code は言語で変わらない");
}

#[test]
fn json_with_warnings_only_follows_strict_and_a_failure_prints_nothing_on_stdout() {
    let (_t, repo) = repo_with(&[("nosev.md", "# 題\n本文\n".as_bytes())]);
    assert_eq!(run(&repo, &["recipes", "check", "--json"]).status.code(), Some(0));
    assert_eq!(run(&repo, &["recipes", "check", "--json", "--strict"]).status.code(), Some(1));
    let f = run(&repo, &["recipes", "check", "nothing", "--json"]);
    assert_eq!(f.status.code(), Some(2));
    assert!(out(&f).is_empty(), "標準出力は空: {}", out(&f));
    assert!(err(&f).contains("見つかりません"), "{}", err(&f));
}

#[test]
fn json_for_a_repo_without_recipes_is_an_empty_list() {
    let t = Tmp::new("emptyjson");
    let o = run(&t.0, &["recipes", "check", "--json"]);
    assert_eq!(o.status.code(), Some(0));
    let v: serde_json::Value = serde_json::from_str(&out(&o)).unwrap();
    assert_eq!((v["checked"].as_u64(), v["recipes"].as_array().map(|a| a.len())), (Some(0), Some(0)));
}

// ── --ai（モック。外部 API は呼ばない）──

fn run_env(cwd: &Path, args: &[&str], envs: &[(&str, &str)]) -> Output {
    let mut c = Command::new(env!("CARGO_BIN_EXE_mrcr"));
    c.args(args).current_dir(cwd).env_remove("ANTHROPIC_API_KEY").env("MRCR_DATA_DIR", cwd.join("no-data-dir-needed"));
    for (k, v) in envs {
        c.env(k, v);
    }
    c.output().unwrap()
}

const TYPO_LINE: &str = "差分を指敵してください";

fn ai_repo() -> (Tmp, PathBuf) {
    let a = format!("# 観点 A\n{TYPO_LINE}\n{CRITERIA}\n");
    repo_with(&[("a.md", a.as_bytes()), ("c.md", GOOD.as_bytes())])
}

fn reply_a() -> String {
    format!(
        r#"{{"findings":[{{"severity":"medium","quote":"{TYPO_LINE}","message":"「指敵」は「指摘」の誤字"}},{{"severity":"high","quote":"ファイルに無い行","message":"作り話"}}]}}"#
    )
}

#[test]
fn without_ai_the_llm_is_never_called_even_if_a_mock_reply_is_set() {
    let (_t, repo) = ai_repo();
    let r = reply_a();
    let o = run_env(&repo, &["recipes", "check"], &[("MRCR_MOCK_RESPONSE", &r)]);
    assert_eq!(o.status.code(), Some(0), "{}", err(&o));
    assert!(!out(&o).contains("AI の") && !err(&o).contains("AI で確認"), "{}\n{}", out(&o), err(&o));
}

#[test]
fn ai_findings_are_warnings_with_the_quote_and_the_fabricated_quote_is_dropped_and_counted() {
    let (_t, repo) = ai_repo();
    let (r1, r2) = (reply_a(), r#"{"findings":[]}"#.to_string());
    let envs = [("MRCR_MOCK_RESPONSE_1", r1.as_str()), ("MRCR_MOCK_RESPONSE_2", r2.as_str())];
    let o = run_env(&repo, &["recipes", "check", "--ai", "--mock"], &envs);
    assert_eq!(o.status.code(), Some(0), "AI の指摘は警告なので 0: {}\n{}", out(&o), err(&o));
    let s = out(&o);
    assert!(s.contains("AI の指摘（medium）: 「指敵」は「指摘」の誤字（該当: 「差分を指敵してください」）"), "{s}");
    assert!(!s.contains("作り話"), "引用が無い指摘は出さない: {s}");
    assert!(s.contains("2 件を確認") && s.contains("引用が見つからず除いた指摘 1 件"), "{s}");
    assert!(err(&o).contains("料金がかかります") && err(&o).contains("観点ファイルの本文"), "{}", err(&o));
    let strict = run_env(&repo, &["recipes", "check", "--ai", "--mock", "--strict"], &envs);
    assert_eq!(strict.status.code(), Some(1), "--strict で警告は 1");
}

#[test]
fn ai_json_has_the_ai_issue_and_the_ai_summary_and_plain_json_has_no_ai_key() {
    let (_t, repo) = ai_repo();
    let (r1, r2) = (reply_a(), r#"{"findings":[]}"#.to_string());
    let o = run_env(&repo, &["recipes", "check", "--ai", "--mock", "--json"], &[("MRCR_MOCK_RESPONSE_1", &r1), ("MRCR_MOCK_RESPONSE_2", &r2)]);
    assert_eq!(o.status.code(), Some(0));
    let v: serde_json::Value = serde_json::from_str(&out(&o)).expect("標準出力は JSON だけ（通知は標準エラー）");
    let a = v["recipes"].as_array().unwrap().iter().find(|r| r["id"] == "a").unwrap();
    assert_eq!((a["issues"][0]["code"].as_str(), a["issues"][0]["level"].as_str(), a["issues"][0]["quote"].as_str(), a["issues"][0]["severity"].as_str()), (Some("ai_finding"), Some("warning"), Some(TYPO_LINE), Some("medium")));
    assert_eq!((v["ai"]["checked"].as_u64(), v["ai"]["skipped"].as_u64(), v["ai"]["dropped"].as_u64()), (Some(2), Some(0), Some(1)));
    assert_eq!(v["warnings"].as_u64(), Some(1));
    let plain: serde_json::Value = serde_json::from_str(&out(&run_env(&repo, &["recipes", "check", "--json"], &[]))).unwrap();
    assert!(plain.get("ai").is_none(), "--ai なしの JSON の形は変えない");
}

#[test]
fn a_recipe_with_errors_is_not_sent_and_an_unreadable_reply_is_a_warning() {
    let (_t, repo) = repo_with(&[("a.md", GOOD.as_bytes()), ("b.md", b"")]);
    let o = run_env(&repo, &["recipes", "check", "--ai", "--mock", "--json"], &[("MRCR_MOCK_RESPONSE", "指摘はありません")]);
    assert_eq!(o.status.code(), Some(1), "b の空のエラーで 1");
    let v: serde_json::Value = serde_json::from_str(&out(&o)).unwrap();
    assert_eq!((v["ai"]["checked"].as_u64(), v["ai"]["skipped"].as_u64()), (Some(1), Some(1)));
    let codes = |id: &str| -> Vec<String> { v["recipes"].as_array().unwrap().iter().find(|r| r["id"] == id).unwrap()["issues"].as_array().unwrap().iter().map(|i| i["code"].as_str().unwrap().to_string()).collect() };
    assert_eq!(codes("a"), vec!["ai_unreadable"]);
    assert_eq!(codes("b"), vec!["empty_body"]);
}

#[test]
fn ai_without_an_api_key_is_exit_2_with_the_key_message_and_empty_stdout() {
    let (_t, repo) = ai_repo();
    let o = run_env(&repo, &["recipes", "check", "--ai"], &[]);
    assert_eq!(o.status.code(), Some(2));
    assert!(out(&o).is_empty(), "{}", out(&o));
    assert!(err(&o).contains("ANTHROPIC_API_KEY"), "{}", err(&o));
}

#[test]
fn ai_options_need_ai_and_the_timeout_has_a_range() {
    let (_t, repo) = ai_repo();
    for args in [vec!["recipes", "check", "--model", "x"], vec!["recipes", "check", "--timeout", "30"], vec!["recipes", "check", "--mock"]] {
        assert_eq!(run_env(&repo, &args, &[]).status.code(), Some(2), "{args:?}");
    }
    assert_eq!(run_env(&repo, &["recipes", "check", "--ai", "--mock", "--timeout", "5"], &[]).status.code(), Some(2));
    assert_eq!(run_env(&repo, &["recipes", "check", "--ai", "--mock", "--timeout", "30", "-m", "x"], &[("MRCR_MOCK_RESPONSE", r#"{"findings":[]}"#)]).status.code(), Some(0));
}

#[test]
fn ai_with_a_repo_that_has_no_recipes_calls_nothing_and_succeeds() {
    let t = Tmp::new("ai-empty");
    let o = run_env(&t.0, &["recipes", "check", "--ai", "--mock"], &[]);
    assert_eq!(o.status.code(), Some(0), "{}", err(&o));
    assert!(out(&o).contains("0 件を確認"), "{}", out(&o));
}

#[test]
fn a_failed_ai_call_is_exit_2_with_empty_stdout_and_the_reason_on_stderr_in_both_formats() {
    let (_t, repo) = ai_repo();
    for args in [vec!["recipes", "check", "--ai", "--mock"], vec!["recipes", "check", "--ai", "--mock", "--json"], vec!["recipes", "check", "--ai", "--mock", "--strict"]] {
        let o = run_env(&repo, &args, &[("MRCR_MOCK_ERROR", "status code 529")]);
        assert_eq!(o.status.code(), Some(2), "{args:?}: {}", err(&o));
        assert!(out(&o).is_empty(), "結果を出さない: {}", out(&o));
        assert!(err(&o).contains("AI の確認に失敗しました") && err(&o).contains("status code 529"), "{}", err(&o));
    }
    // 2 本目だけが失敗しても、途中までの結果は出さない
    let r1 = reply_a();
    let o = run_env(&repo, &["recipes", "check", "--ai", "--mock"], &[("MRCR_MOCK_RESPONSE_1", &r1), ("MRCR_MOCK_ERROR_2", "timeout")]);
    assert_eq!(o.status.code(), Some(2));
    assert!(out(&o).is_empty() && err(&o).contains("c: timeout"), "{}\n{}", out(&o), err(&o));
}

#[test]
fn ai_progress_goes_to_stderr_one_line_per_recipe_and_stdout_stays_clean() {
    let (_t, repo) = ai_repo();
    let r2 = r#"{"findings":[]}"#;
    let o = run_env(&repo, &["recipes", "check", "--ai", "--mock", "--json"], &[("MRCR_MOCK_RESPONSE", r2)]);
    assert_eq!(o.status.code(), Some(0));
    assert!(err(&o).contains("[1/2] a") && err(&o).contains("[2/2] c"), "{}", err(&o));
    serde_json::from_str::<serde_json::Value>(&out(&o)).expect("標準出力は JSON だけ");
}

#[cfg(unix)]
#[test]
fn an_unreadable_recipes_folder_is_exit_2_not_a_clean_zero_recipes_report() {
    use std::os::unix::fs::PermissionsExt;
    let (_t, repo) = ai_repo();
    let dir = repo.join(".mrcodereview").join("recipes");
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o000)).unwrap();
    let readable_anyway = std::fs::read_dir(&dir).is_ok();
    let o = run(&repo, &["recipes", "check"]);
    let oj = run(&repo, &["recipes", "check", "--json"]);
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
    if !readable_anyway {
        for o in [&o, &oj] {
            assert_eq!(o.status.code(), Some(2), "{}", out(o));
            assert!(out(o).is_empty() && err(o).contains("観点の置き場を読めません"), "{}\n{}", out(o), err(o));
        }
    }
}
