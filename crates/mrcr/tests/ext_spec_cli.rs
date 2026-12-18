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

/// 保存した設定のキー。CLI が使うリポジトリのパスと同じ形（正規化したパス）にする。
fn repo_key(repo: &Tmp) -> String {
    repo.0.canonicalize().unwrap().to_string_lossy().into_owned()
}

fn folder_name(docs: &Tmp) -> String {
    docs.0.file_name().unwrap().to_string_lossy().into_owned()
}

#[test]
fn ext_spec_with_spec_dir_reads_the_external_document_and_names_it_by_folder() {
    let (repo, data, docs) = setup();
    write(&docs.0, "sub/design.md", "# 設計\n## 認証\n認証の本文EXT1\n## 他\n他の本文EXT2\n");
    let o = review(&repo, &data, &["--spec-dir", docs.0.to_str().unwrap(), "--ext-spec", "sub/design.md:##認証"]);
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
fn ext_spec_uses_the_saved_folder_of_this_repository_without_spec_dir() {
    let (repo, data, docs) = setup();
    write(&docs.0, "req.md", "# 要件\n保存した設定の本文EXT3");
    mrcr_core::spec_folder::set(&data.0, &repo_key(&repo), &docs.0).unwrap();
    let o = review(&repo, &data, &["--ext-spec", "req.md"]);
    assert!(matches!(o.status.code(), Some(0) | Some(1)), "{}", stderr(&o));
    let r = &mrcr_core::store::load_all(&data.0)[0];
    assert!(r.prompt.contains("保存した設定の本文EXT3"));
}

#[test]
fn spec_dir_wins_over_the_saved_folder_and_another_repository_setting_is_not_used() {
    let (repo, data, docs) = setup();
    let saved = Tmp::new("saved");
    write(&saved.0, "req.md", "保存側の本文SAVED");
    write(&docs.0, "req.md", "引数側の本文ARG");
    mrcr_core::spec_folder::set(&data.0, &repo_key(&repo), &saved.0).unwrap();
    let o = review(&repo, &data, &["--spec-dir", docs.0.to_str().unwrap(), "--ext-spec", "req.md"]);
    assert!(matches!(o.status.code(), Some(0) | Some(1)), "{}", stderr(&o));
    let r = &mrcr_core::store::load_all(&data.0)[0];
    assert!(r.prompt.contains("引数側の本文ARG") && !r.prompt.contains("保存側の本文SAVED"));

    // 別のリポジトリの設定は、使わない
    let (repo2, data2, _d) = setup();
    mrcr_core::spec_folder::set(&data2.0, "/some/other/repo", &saved.0).unwrap();
    let o = review(&repo2, &data2, &["--ext-spec", "req.md"]);
    assert_eq!(o.status.code(), Some(2));
    assert!(stderr(&o).contains("設計書フォルダが設定されていません"), "{}", stderr(&o));
}

#[test]
fn no_folder_set_is_refused_with_code_2_in_both_languages_and_leaves_no_record() {
    let (repo, data, _docs) = setup();
    let o = review(&repo, &data, &["--ext-spec", "req.md"]);
    assert_eq!(o.status.code(), Some(2));
    assert!(stderr(&o).contains("設計書フォルダが設定されていません"), "{}", stderr(&o));
    assert!(mrcr_core::store::load_all(&data.0).is_empty());
    let o = review(&repo, &data, &["--lang", "en", "--ext-spec", "req.md"]);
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
    let d = docs.0.to_str().unwrap();
    let o = review(&repo, &data, &["--spec-dir", d, "--spec", "docs/repo.md", "--ext-spec", "ext.md"]);
    assert!(matches!(o.status.code(), Some(0) | Some(1)), "{}", stderr(&o));
    let r = &mrcr_core::store::load_all(&data.0)[0];
    let names: Vec<&str> = r.specs.iter().map(|c| c.display_name.as_str()).collect();
    assert_eq!(names, ["docs/repo.md".to_string(), format!("{}/ext.md", folder_name(&docs))]);
    assert!(r.prompt.contains("REPO本文") && r.prompt.contains("EXT本文"));

    // 合わせて 5 件を超えたら、どちらから数えても、エラー（切り捨てない）
    let (repo, data, docs) = setup();
    let mut args: Vec<String> = vec!["--spec-dir".into(), docs.0.to_string_lossy().into_owned()];
    for i in 0..3 {
        write(&repo.0, &format!("docs/r{i}.md"), "r");
        args.extend(["--spec".into(), format!("docs/r{i}.md")]);
        write(&docs.0, &format!("e{i}.md"), "e");
        args.extend(["--ext-spec".into(), format!("e{i}.md")]);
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
    let o = review(&repo, &data, &["--spec-dir", docs.0.to_str().unwrap(), "--spec", "docs/big1.md", "--ext-spec", "big2.md"]);
    assert_eq!(o.status.code(), Some(2));
    assert!(stderr(&o).contains("超えています"), "{}", stderr(&o));
    assert!(mrcr_core::store::load_all(&data.0).is_empty());
}

#[test]
fn paths_that_escape_the_folder_are_refused_and_never_reach_the_llm() {
    let (repo, data, docs) = setup();
    let folder = docs.0.join("specs");
    write(&folder, "ok.md", "ok");
    write(&docs.0, "secret.md", "秘密SECRET");
    let d = folder.to_str().unwrap();
    write(&folder, "code.rs", "fn main() {}");
    // 入力ごとに、原因を表す文が出ること（別の原因で落ちても、通ってしまわないように）
    for (bad, why) in [
        ("../secret.md", "設計書フォルダの外を指すパス"),
        ("/etc/hosts", "設計書フォルダからの相対パス"),
        ("missing.md", "見つかりません"),
        ("code.rs", ".md または .txt のみ"),
    ] {
        let o = review(&repo, &data, &["--spec-dir", d, "--ext-spec", "ok.md", "--ext-spec", bad]);
        assert_eq!(o.status.code(), Some(2), "{bad}: {}", stderr(&o));
        let err = stderr(&o);
        assert!(err.contains(why), "{bad}: 「{why}」が出るはず: {err}");
        assert!(err.contains(&format!("2 番目（{bad}）")), "{bad}: 何番目のどの指定かが出るはず: {err}");
        assert!(mrcr_core::store::load_all(&data.0).is_empty(), "{bad}: 失敗したら、記録も残さない");
    }
    let o = review(&repo, &data, &["--spec-dir", d, "--ext-spec", "../secret.md"]);
    assert!(stderr(&o).contains("設計書フォルダの外"), "{}", stderr(&o));
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(docs.0.join("secret.md"), folder.join("link.md")).unwrap();
        let o = review(&repo, &data, &["--spec-dir", d, "--ext-spec", "link.md"]);
        assert_eq!(o.status.code(), Some(2));
        assert!(stderr(&o).contains("設計書フォルダの外へのシンボリックリンク"), "{}", stderr(&o));
        assert!(mrcr_core::store::load_all(&data.0).is_empty());
    }
}

#[test]
fn an_unreadable_folder_fails_with_code_2() {
    let (repo, data, docs) = setup();
    let gone = docs.0.join("gone");
    let o = review(&repo, &data, &["--spec-dir", gone.to_str().unwrap(), "--ext-spec", "a.md"]);
    assert_eq!(o.status.code(), Some(2));
    assert!(stderr(&o).contains("設計書フォルダ"), "{}", stderr(&o));
    // 保存した設定のフォルダが、あとで消えたときも、設計書なしで続けず、エラー
    let saved = Tmp::new("vanish");
    write(&saved.0, "a.md", "a");
    mrcr_core::spec_folder::set(&data.0, &repo_key(&repo), &saved.0).unwrap();
    std::fs::remove_dir_all(&saved.0).unwrap();
    let o = review(&repo, &data, &["--ext-spec", "a.md"]);
    assert_eq!(o.status.code(), Some(2));
    assert!(mrcr_core::store::load_all(&data.0).is_empty());
    std::fs::create_dir_all(&saved.0).unwrap();
}

#[test]
fn spec_dir_alone_and_ext_spec_with_spec_text_are_refused() {
    let (repo, data, docs) = setup();
    write(&docs.0, "a.md", "a");
    let d = docs.0.to_str().unwrap();
    let o = review(&repo, &data, &["--spec-dir", d]);
    assert_eq!(o.status.code(), Some(2), "--spec-dir だけでは、何も読まないので、断る: {}", stderr(&o));
    let o = review(&repo, &data, &["--spec-dir", d, "--ext-spec", "a.md", "--spec-text", "貼り付け"]);
    assert_eq!(o.status.code(), Some(2));
    assert!(stderr(&o).contains("同時に指定できません"), "{}", stderr(&o));
    assert!(mrcr_core::store::load_all(&data.0).is_empty());
}

#[test]
fn a_recipe_that_needs_a_spec_is_satisfied_by_ext_spec_alone() {
    let (repo, data, docs) = setup();
    write(&docs.0, "a.md", "# A\n本文");
    let o = review(&repo, &data, &["--spec-dir", docs.0.to_str().unwrap(), "--ext-spec", "a.md"]);
    assert!(!stderr(&o).contains("設計書（基準の文書）が必要です"), "{}", stderr(&o));
    assert!(matches!(o.status.code(), Some(0) | Some(1)));
}

#[test]
fn a_broken_saved_setting_fails_with_code_2_and_a_message_instead_of_running_without_the_spec() {
    let (repo, data, _docs) = setup();
    std::fs::write(data.0.join(mrcr_core::spec_folder::FILE), "{ not json").unwrap();
    let o = review(&repo, &data, &["--ext-spec", "a.md"]);
    assert_eq!(o.status.code(), Some(2), "{}", stderr(&o));
    let err = stderr(&o);
    assert!(err.contains("設計書フォルダの設定") && err.contains("正しくありません"), "{err}");
    assert!(mrcr_core::store::load_all(&data.0).is_empty(), "設計書なしでレビューを進めない");
    // 壊れた設定は、書き換えない
    assert_eq!(std::fs::read_to_string(data.0.join(mrcr_core::spec_folder::FILE)).unwrap(), "{ not json");
    // `--spec-dir` を付ければ、保存した設定は読まないので、続けられる
    let docs2 = Tmp::new("ok");
    write(&docs2.0, "a.md", "# A\n本文");
    let o = review(&repo, &data, &["--spec-dir", docs2.0.to_str().unwrap(), "--ext-spec", "a.md"]);
    assert!(matches!(o.status.code(), Some(0) | Some(1)), "{}", stderr(&o));
}
