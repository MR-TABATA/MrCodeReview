//! `--ext-spec`（リポジトリの外の設計書フォルダの設計書）と `--spec-dir` の、CLI としての動き。
//! 架空のリポジトリ・設計書フォルダ・データ置き場を、一時フォルダに作って使う（`--mock` で LLM は呼ばない）。

use std::path::{Path, PathBuf};
use std::process::Command;

struct Tmp(PathBuf);
static COUNTER: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

impl Tmp {
    fn new(tag: &str) -> Tmp {
        let n = COUNTER.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let d = std::env::temp_dir().join(format!("mrcr-ext-spec-{tag}-{}-{n}", std::process::id()));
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

/// 架空のリポジトリ（未コミットの変更あり）・データ置き場・設計書フォルダ（`MyDocs`）。
fn setup() -> (Tmp, Tmp, Tmp) {
    let repo = Tmp::new("repo");
    let data = Tmp::new("data");
    let docs = Tmp::new("docs");
    git(&repo.0, &["init", "-q", "-b", "main"]);
    std::fs::write(repo.0.join("a.txt"), "hello\n").unwrap();
    git(&repo.0, &["add", "."]);
    git(&repo.0, &["commit", "-q", "-m", "init"]);
    std::fs::write(repo.0.join("a.txt"), "hello world\n").unwrap();
    (repo, data, docs)
}

fn write(base: &Path, rel: &str, text: &str) {
    let f = base.join(rel);
    std::fs::create_dir_all(f.parent().unwrap()).unwrap();
    std::fs::write(f, text).unwrap();
}

fn review(repo: &Tmp, data: &Tmp, extra: &[&str]) -> std::process::Output {
    let mut a = vec!["review", "--recipe", "spec", "--mock"];
    a.extend_from_slice(extra);
    Command::new(env!("CARGO_BIN_EXE_mrcr"))
        .args(a)
        .env("MRCR_DATA_DIR", &data.0)
        .env("ANTHROPIC_API_KEY", "sk-ant-test-dummy")
        .current_dir(&repo.0)
        .output()
        .unwrap()
}

fn stderr(o: &std::process::Output) -> String {
    String::from_utf8_lossy(&o.stderr).into_owned()
}

fn folder_name(docs: &Tmp) -> String {
    docs.0.file_name().unwrap().to_string_lossy().into_owned()
}

/// 設計書フォルダを登録して（画面の設定と同じ）、そのフォルダの正規化した絶対パスを返す。
fn register(data: &Tmp, docs: &Tmp) -> PathBuf {
    mrcr_core::spec_folder::add(&data.0, &docs.0).unwrap();
    docs.0.canonicalize().unwrap()
}

fn s(p: &Path) -> String {
    p.display().to_string()
}

#[test]
fn ext_spec_reads_a_document_in_a_registered_folder_and_names_it_by_folder() {
    let (repo, data, docs) = setup();
    write(&docs.0, "sub/design.md", "# 設計\n## 認証\n認証の本文EXT1\n## 他\n他の本文EXT2\n");
    let root = register(&data, &docs);
    let o = review(&repo, &data, &["--ext-spec", &format!("{}:##認証", s(&root.join("sub/design.md")))]);
    assert!(matches!(o.status.code(), Some(0) | Some(1)), "{}", stderr(&o));
    let records = mrcr_core::store::load_all(&data.0);
    assert_eq!(records.len(), 1);
    let r = &records[0];
    assert_eq!(r.specs.len(), 1);
    assert_eq!(r.specs[0].display_name, format!("{}/sub/design.md # 認証", folder_name(&docs)));
    assert!(r.prompt.contains("認証の本文EXT1"), "本文がプロンプトに入る");
    assert!(!r.prompt.contains("他の本文EXT2"), "節の指定は効く");
    // 読み取り専用: 設計書フォルダのファイルは、変わらない
    assert!(std::fs::read_to_string(docs.0.join("sub/design.md")).unwrap().contains("他の本文EXT2"));
}

#[test]
fn up_to_three_folders_are_registered_globally_and_each_one_is_readable_from_any_repository() {
    let (repo, data, docs) = setup();
    let (d2, d3) = (Tmp::new("docs2"), Tmp::new("docs3"));
    write(&docs.0, "a.md", "一つ目の本文F1");
    write(&d2.0, "b.md", "二つ目の本文F2");
    write(&d3.0, "c.md", "三つ目の本文F3");
    let (r1, r2, r3) = (register(&data, &docs), register(&data, &d2), register(&data, &d3));
    let o = review(&repo, &data, &["--ext-spec", &s(&r1.join("a.md")), "--ext-spec", &s(&r2.join("b.md")), "--ext-spec", &s(&r3.join("c.md"))]);
    assert!(matches!(o.status.code(), Some(0) | Some(1)), "{}", stderr(&o));
    let r = &mrcr_core::store::load_all(&data.0)[0];
    assert!(r.prompt.contains("本文F1") && r.prompt.contains("本文F2") && r.prompt.contains("本文F3"));
    // 別のリポジトリでも、同じ登録が使える（リポジトリごとではない）
    let (repo2, _d2, _x) = setup();
    let o = review(&repo2, &data, &["--ext-spec", &s(&r2.join("b.md"))]);
    assert!(matches!(o.status.code(), Some(0) | Some(1)), "{}", stderr(&o));
}

#[test]
fn a_file_name_with_a_colon_is_read_as_a_path_and_a_section_still_splits_at_colon_hash_hash() {
    let (repo, data, docs) = setup();
    write(&docs.0, "a:b.md", "# 題\n## 節\nコロン名の本文COL1\n## 他\n他の本文COL2\n");
    let root = register(&data, &docs);
    let file = s(&root.join("a:b.md"));
    let o = review(&repo, &data, &["--ext-spec", &file]);
    assert!(matches!(o.status.code(), Some(0) | Some(1)), "{}", stderr(&o));
    let r = &mrcr_core::store::load_all(&data.0)[0];
    assert!(r.prompt.contains("コロン名の本文COL1") && r.prompt.contains("他の本文COL2"), "全体が読める");
    let o = review(&repo, &data, &["--ext-spec", &format!("{file}:##節")]);
    assert!(matches!(o.status.code(), Some(0) | Some(1)), "{}", stderr(&o));
    let records = mrcr_core::store::load_all(&data.0);
    let newest = records.iter().max_by_key(|x| x.created_at.clone()).unwrap();
    assert!(newest.prompt.contains("コロン名の本文COL1") && !newest.prompt.contains("他の本文COL2"), "節の指定は効く");
}

#[test]
fn no_folder_registered_is_refused_with_code_2_in_both_languages_and_leaves_no_record() {
    let (repo, data, docs) = setup();
    write(&docs.0, "req.md", "x");
    let path = s(&docs.0.canonicalize().unwrap().join("req.md"));
    let o = review(&repo, &data, &["--ext-spec", &path]);
    assert_eq!(o.status.code(), Some(2));
    assert!(stderr(&o).contains("設計書フォルダが設定されていません"), "{}", stderr(&o));
    assert!(mrcr_core::store::load_all(&data.0).is_empty());
    let o = review(&repo, &data, &["--lang", "en", "--ext-spec", &path]);
    assert_eq!(o.status.code(), Some(2));
    assert!(stderr(&o).contains("No design folder is set"), "{}", stderr(&o));
}

#[test]
fn spec_and_ext_spec_can_be_mixed_in_order_and_are_counted_together() {
    let (repo, data, docs) = setup();
    write(&repo.0, "docs/repo.md", "# リポジトリ内\nREPO本文");
    git(&repo.0, &["add", "docs"]);
    git(&repo.0, &["commit", "-q", "-m", "docs"]);
    write(&docs.0, "ext.md", "# 外\nEXT本文");
    let root = register(&data, &docs);
    let o = review(&repo, &data, &["--spec", "docs/repo.md", "--ext-spec", &s(&root.join("ext.md"))]);
    assert!(matches!(o.status.code(), Some(0) | Some(1)), "{}", stderr(&o));
    let r = &mrcr_core::store::load_all(&data.0)[0];
    let names: Vec<&str> = r.specs.iter().map(|c| c.display_name.as_str()).collect();
    assert_eq!(names, ["docs/repo.md".to_string(), format!("{}/ext.md", folder_name(&docs))]);
    assert!(r.prompt.contains("REPO本文") && r.prompt.contains("EXT本文"));

    // 合わせて 5 件を超えたら、どちらから数えても、エラー（切り捨てない）
    let (repo, data, docs) = setup();
    let root = register(&data, &docs);
    let mut args: Vec<String> = Vec::new();
    for i in 0..3 {
        write(&repo.0, &format!("docs/r{i}.md"), "r");
        args.extend(["--spec".into(), format!("docs/r{i}.md")]);
        write(&docs.0, &format!("e{i}.md"), "e");
        args.extend(["--ext-spec".into(), s(&root.join(format!("e{i}.md")))]);
    }
    let refs: Vec<&str> = args.iter().map(String::as_str).collect();
    let o = review(&repo, &data, &refs);
    assert_eq!(o.status.code(), Some(2));
    assert!(stderr(&o).contains("多すぎます"), "{}", stderr(&o));
    assert!(mrcr_core::store::load_all(&data.0).is_empty());
}

#[test]
fn the_character_limit_counts_ext_specs_together_with_specs() {
    let (repo, data, docs) = setup();
    let half = "a".repeat(15_001);
    write(&repo.0, "docs/big1.md", &half);
    write(&docs.0, "big2.md", &half);
    let root = register(&data, &docs);
    let o = review(&repo, &data, &["--spec", "docs/big1.md", "--ext-spec", &s(&root.join("big2.md"))]);
    assert_eq!(o.status.code(), Some(2));
    assert!(stderr(&o).contains("超えています"), "{}", stderr(&o));
    assert!(mrcr_core::store::load_all(&data.0).is_empty());
}

#[test]
fn paths_outside_the_registered_folders_or_not_absolute_are_refused_and_never_reach_the_llm() {
    let (repo, data, docs) = setup();
    let folder = docs.0.join("specs");
    write(&folder, "ok.md", "ok");
    write(&docs.0, "secret.md", "秘密SECRET");
    write(&folder, "code.rs", "fn main() {}");
    let reg = Tmp(folder.clone());
    mrcr_core::spec_folder::add(&data.0, &reg.0).unwrap();
    std::mem::forget(reg); // 後片付けは、docs（親）が行う
    let root = folder.canonicalize().unwrap();
    let secret = s(&docs.0.canonicalize().unwrap().join("secret.md"));
    let cases: Vec<(String, &str)> = vec![
        (secret.clone(), "登録した設計書フォルダの、どれの中にもない"),
        (format!("{}/../secret.md", s(&root)), "登録した設計書フォルダの、どれの中にもない"),
        ("ok.md".to_string(), "絶対パスで指定してください"),
        (s(&root.join("missing.md")), "登録した設計書フォルダの、どれの中にもない"),
        (s(&root.join("code.rs")), ".md または .txt のみ"),
    ];
    for (bad, why) in &cases {
        let o = review(&repo, &data, &["--ext-spec", &s(&root.join("ok.md")), "--ext-spec", bad]);
        assert_eq!(o.status.code(), Some(2), "{bad}: {}", stderr(&o));
        let err = stderr(&o);
        assert!(err.contains(why), "{bad}: 「{why}」が出るはず: {err}");
        assert!(err.contains("2 番目（"), "{bad}: 何番目の指定かが出るはず: {err}");
        assert!(mrcr_core::store::load_all(&data.0).is_empty(), "{bad}: 失敗したら、記録も残さない");
    }
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(docs.0.join("secret.md"), folder.join("link.md")).unwrap();
        let o = review(&repo, &data, &["--ext-spec", &s(&root.join("link.md"))]);
        assert_eq!(o.status.code(), Some(2));
        assert!(mrcr_core::store::load_all(&data.0).is_empty());
    }
}

#[test]
fn a_registered_folder_that_vanished_fails_with_code_2_instead_of_running_without_the_spec() {
    let (repo, data, docs) = setup();
    write(&docs.0, "a.md", "a");
    let root = register(&data, &docs);
    std::fs::remove_dir_all(&docs.0).unwrap();
    let o = review(&repo, &data, &["--ext-spec", &s(&root.join("a.md"))]);
    assert_eq!(o.status.code(), Some(2), "{}", stderr(&o));
    assert!(mrcr_core::store::load_all(&data.0).is_empty());
    std::fs::create_dir_all(&docs.0).unwrap();
}

#[test]
fn ext_spec_with_spec_text_is_refused() {
    let (repo, data, docs) = setup();
    write(&docs.0, "a.md", "a");
    let root = register(&data, &docs);
    let o = review(&repo, &data, &["--ext-spec", &s(&root.join("a.md")), "--spec-text", "貼り付け"]);
    assert_eq!(o.status.code(), Some(2));
    assert!(stderr(&o).contains("同時に指定できません"), "{}", stderr(&o));
    assert!(mrcr_core::store::load_all(&data.0).is_empty());
}

#[test]
fn a_recipe_that_needs_a_spec_is_satisfied_by_ext_spec_alone() {
    let (repo, data, docs) = setup();
    write(&docs.0, "a.md", "# A\n本文");
    let root = register(&data, &docs);
    let o = review(&repo, &data, &["--ext-spec", &s(&root.join("a.md"))]);
    assert!(!stderr(&o).contains("設計書（基準の文書）が必要です"), "{}", stderr(&o));
    assert!(matches!(o.status.code(), Some(0) | Some(1)));
}

#[test]
fn a_broken_saved_setting_fails_with_code_2_and_a_message_and_is_not_overwritten() {
    let (repo, data, docs) = setup();
    write(&docs.0, "a.md", "a");
    std::fs::write(data.0.join(mrcr_core::spec_folder::FILE), "{ not json").unwrap();
    let o = review(&repo, &data, &["--ext-spec", &s(&docs.0.canonicalize().unwrap().join("a.md"))]);
    assert_eq!(o.status.code(), Some(2), "{}", stderr(&o));
    let err = stderr(&o);
    assert!(err.contains("設計書フォルダの設定") && err.contains("正しくありません"), "{err}");
    assert!(mrcr_core::store::load_all(&data.0).is_empty(), "設計書なしでレビューを進めない");
    assert_eq!(std::fs::read_to_string(data.0.join(mrcr_core::spec_folder::FILE)).unwrap(), "{ not json");
}
