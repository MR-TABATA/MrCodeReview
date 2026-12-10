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
