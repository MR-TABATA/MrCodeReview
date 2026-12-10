//! `--lang` が、スナップショットの失敗の文（枠も中身も）に効くこと。
//! 実際に `mrcr` を起動して、標準エラーを見る（言語を無視して既定に落ちる、枠だけ日本語のまま、を検出する）。

use std::path::PathBuf;
use std::process::{Command, Output};

fn has_japanese(s: &str) -> bool {
    s.chars().any(|c| ('\u{3040}'..='\u{30ff}').contains(&c) || ('\u{4e00}'..='\u{9fff}').contains(&c))
}

/// git のリポジトリではないフォルダと、隔離したデータの置き場。
fn scratch(tag: &str) -> (PathBuf, PathBuf) {
    let base = std::env::temp_dir().join(format!("mrcr-lang-cli-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    let plain = base.join("plain");
    let data = base.join("data");
    std::fs::create_dir_all(&plain).unwrap();
    std::fs::create_dir_all(&data).unwrap();
    (plain, data)
}

fn review(plain: &PathBuf, data: &PathBuf, lang: &str) -> Output {
    Command::new(env!("CARGO_BIN_EXE_mrcr"))
        .args(["--lang", lang, "-C"])
        .arg(plain)
        .env("MRCR_DATA_DIR", data)
        .output()
        .unwrap()
}

#[test]
fn a_non_repo_folder_is_reported_in_english_with_no_japanese_when_lang_is_en() {
    let (plain, data) = scratch("en");
    let o = review(&plain, &data, "en");
    let err = String::from_utf8_lossy(&o.stderr);
    assert_eq!(o.status.code(), Some(2), "{err}");
    assert!(err.contains("Error: the given path"), "枠が英語であること: {err}");
    assert!(err.contains("Not a git repository"), "中身が英語であること: {err}");
    assert!(!has_japanese(&err), "標準エラーに日本語が混ざっています: {err}");
    let _ = std::fs::remove_dir_all(plain.parent().unwrap());
}

#[test]
fn the_same_failure_in_japanese_is_unchanged() {
    let (plain, data) = scratch("ja");
    let o = review(&plain, &data, "ja");
    let err = String::from_utf8_lossy(&o.stderr);
    assert_eq!(o.status.code(), Some(2), "{err}");
    assert!(err.contains("エラー: 指定されたパス ("), "{err}");
    assert!(err.contains("は有効な Git リポジトリではありません: git のリポジトリではありません: "), "{err}");
    let _ = std::fs::remove_dir_all(plain.parent().unwrap());
}

fn review_at(path: &str, data: &PathBuf, lang: &str) -> Output {
    Command::new(env!("CARGO_BIN_EXE_mrcr"))
        .args(["--lang", lang, "-C", path])
        .env("MRCR_DATA_DIR", data)
        .output()
        .unwrap()
}

#[test]
fn a_missing_path_is_reported_in_english_with_no_japanese_when_lang_is_en_and_unchanged_in_japanese() {
    let (plain, data) = scratch("missing");
    let missing = plain.join("no").join("such").join("dir");
    let missing = missing.to_str().unwrap();
    let en = review_at(missing, &data, "en");
    let err = String::from_utf8_lossy(&en.stderr);
    assert_eq!(en.status.code(), Some(2), "{err}");
    assert!(err.contains("Error: the given path (") && err.contains("was not found."), "{err}");
    assert!(!has_japanese(&err), "標準エラーに日本語が混ざっています: {err}");
    let ja = review_at(missing, &data, "ja");
    let err = String::from_utf8_lossy(&ja.stderr);
    assert!(err.contains("エラー: 指定されたパス (") && err.contains(") が見つかりません。"), "{err}");
    let _ = std::fs::remove_dir_all(plain.parent().unwrap());
}

#[test]
fn hook_status_and_log_print_no_japanese_with_lang_en_and_the_hook_run_follows_settings_json() {
    let (plain, data) = scratch("hook");
    let repo = plain.join("r");
    std::fs::create_dir_all(&repo).unwrap();
    let git = |args: &[&str]| {
        let o = Command::new("git").arg("-C").arg(&repo).args(["-c", "user.name=t", "-c", "user.email=t@t"]).args(args).output().unwrap();
        assert!(o.status.success(), "{args:?}");
    };
    git(&["init", "-q"]);
    git(&["commit", "-q", "--allow-empty", "-m", "first"]);
    let mrcr = |args: &[&str], cwd: &std::path::Path| {
        let o = Command::new(env!("CARGO_BIN_EXE_mrcr")).args(args).current_dir(cwd).env("MRCR_DATA_DIR", &data).env("MRCR_CLI", env!("CARGO_BIN_EXE_mrcr")).output().unwrap();
        format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr))
    };
    let r = repo.to_str().unwrap();
    for sub in [["hook", "status"], ["hook", "log"]] {
        let en = mrcr(&["--lang", "en", sub[0], sub[1], "-C", r], &plain);
        assert!(!has_japanese(&en), "{sub:?} の出力に日本語が混ざっています: {en}");
        let ja = mrcr(&["--lang", "ja", sub[0], sub[1], "-C", r], &plain);
        assert!(has_japanese(&ja), "{sub:?}: {ja}");
    }
    // Git のフック（引数で言語を渡せない入口）は、データの置き場の settings.json の language に従う
    let _ = mrcr(&["--lang", "ja", "hook", "enable", "-C", r, "-r", "bugs"], &plain);
    std::fs::write(data.join("settings.json"), r#"{"language":"en"}"#).unwrap();
    let out = mrcr(&["hook", "run", "post-commit", "--verbose", "--mock"], &repo);
    assert!(out.contains("Review finished") || out.contains("running"), "{out}");
    assert!(!has_japanese(&out), "フックの出力に日本語が混ざっています: {out}");
    let log = std::fs::read_to_string(data.join("hooks.log")).unwrap_or_default();
    assert!(!has_japanese(&log), "hooks.log に日本語が混ざっています: {log}");
    let _ = std::fs::remove_dir_all(plain.parent().unwrap());
}

#[test]
fn trust_status_and_the_no_terminal_error_print_no_japanese_with_lang_en() {
    let (plain, data) = scratch("trust");
    let repo = plain.join("r");
    std::fs::create_dir_all(repo.join(".mrcodereview/recipes")).unwrap();
    std::fs::write(repo.join(".mrcodereview/recipes/x.md"), "# x\n").unwrap();
    std::fs::write(repo.join("CLAUDE.md"), "rules\n").unwrap();
    let ok = Command::new("git").arg("-C").arg(&repo).args(["init", "-q"]).status().unwrap().success();
    assert!(ok);
    let r = repo.to_str().unwrap();
    let run = |args: &[&str]| {
        let o = Command::new(env!("CARGO_BIN_EXE_mrcr")).args(args).env("MRCR_DATA_DIR", &data).stdin(std::process::Stdio::null()).output().unwrap();
        format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr))
    };
    for extra in [&["--status"][..], &[][..]] {
        let mut en = vec!["--lang", "en", "trust", "-C", r];
        en.extend_from_slice(extra);
        let out = run(&en);
        assert!(!has_japanese(&out), "{extra:?}: 英語の出力に日本語が混ざっています: {out}");
        let mut ja = vec!["--lang", "ja", "trust", "-C", r];
        ja.extend_from_slice(extra);
        assert!(has_japanese(&run(&ja)), "{extra:?}");
    }
    let _ = std::fs::remove_dir_all(plain.parent().unwrap());
}

#[test]
fn a_bad_spec_argument_is_reported_in_english_with_no_japanese_when_lang_is_en() {
    let (plain, data) = scratch("spec");
    let repo = plain.join("r");
    std::fs::create_dir_all(&repo).unwrap();
    let git = |args: &[&str]| {
        let o = Command::new("git").arg("-C").arg(&repo).args(["-c", "user.name=t", "-c", "user.email=t@t"]).args(args).output().unwrap();
        assert!(o.status.success(), "{args:?}");
    };
    git(&["init", "-q"]);
    git(&["commit", "-q", "--allow-empty", "-m", "a"]);
    std::fs::write(repo.join("a.txt"), "x\n").unwrap();
    git(&["add", "."]);
    git(&["commit", "-q", "-m", "b"]);
    let r = repo.to_str().unwrap();
    let run = |lang: &str, spec: &str| {
        let o = Command::new(env!("CARGO_BIN_EXE_mrcr"))
            .args(["--lang", lang, "-C", r, "-b", "HEAD~1", "--mock", "-r", "bugs", "--stdout", "--spec", spec])
            .env("MRCR_DATA_DIR", &data)
            .output()
            .unwrap();
        (o.status.code(), String::from_utf8_lossy(&o.stderr).replace(r, "<repo>"))
    };
    for spec in ["nothere.md", "../x.md", "/abs.md"] {
        let (code, en) = run("en", spec);
        assert_eq!(code, Some(2), "{spec}: {en}");
        assert!(!has_japanese(&en), "{spec}: 英語の出力に日本語が混ざっています: {en}");
        assert!(run("ja", spec).1.contains("エラー"), "{spec}");
    }
    let _ = std::fs::remove_dir_all(plain.parent().unwrap());
}
