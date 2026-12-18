//! リポジトリごとの「設計書フォルダ」（リポジトリの外にある設計書の置き場）の設定。
//!
//! - **設定は、アプリのデータ領域の `spec-folders.json`**（リポジトリごとに、キーはリポジトリの絶対パス）。
//!   キーは、`hooks.json` と同じく、`git rev-parse --show-toplevel` を正規化したものを、呼び出し側が渡す。
//! - `hooks.json` には入れない。`hooks.json` は `deny_unknown_fields` で、項目を足すと古い版が全体を読めなくなる。
//!   このファイルは、**未知の項目を許す**（あとで項目を足しても、古い版が読めなくなるのを避ける）。
//! - 値は、保存時に `canonicalize` した絶対パス（フォルダであること）。
//! - 変更（`set`・`clear`）は、読んでから書くまでを、ロックのファイル（`spec-folders.lock`）で囲む。
//!   2 つのプロセスが同時に設定しても、片方の変更が消えない。ロックは、プロセスが終わると OS が外す。
//! - ここは、設定の読み書きだけ。設計書フォルダの中を読む処理は、`spec.rs`。

use crate::i18n::{fill, Lang};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fs::{File, OpenOptions};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

pub const FILE: &str = "spec-folders.json";
pub const LOCK_FILE: &str = "spec-folders.lock";
/// 一時ファイルの名前を、保存のたびに変えるための番号（同じプロセスの中で、書き合わない）。
static TMP_SEQ: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SpecFolderError {
    ReadStore { path: String, cause: String },
    BadStore { path: String, cause: String },
    MkdirData { path: String, cause: String },
    SerializeStore { cause: String },
    WriteStore { path: String, cause: String },
    ReplaceStore { path: String, cause: String },
    Canon { path: String, cause: String },
    NotDirectory { path: String },
    Lock { path: String, cause: String },
}

impl SpecFolderError {
    pub fn message(&self, lang: Lang) -> String {
        let t = &lang.texts().spec_folder;
        match self {
            SpecFolderError::ReadStore { path, cause } => fill(t.read_store, &[("path", path), ("cause", cause)]),
            SpecFolderError::BadStore { path, cause } => fill(t.bad_store, &[("path", path), ("cause", cause)]),
            SpecFolderError::MkdirData { path, cause } => fill(t.mkdir_data, &[("path", path), ("cause", cause)]),
            SpecFolderError::SerializeStore { cause } => fill(t.serialize_store, &[("cause", cause)]),
            SpecFolderError::WriteStore { path, cause } => fill(t.write_store, &[("path", path), ("cause", cause)]),
            SpecFolderError::ReplaceStore { path, cause } => fill(t.replace_store, &[("path", path), ("cause", cause)]),
            SpecFolderError::Canon { path, cause } => fill(t.canon, &[("path", path), ("cause", cause)]),
            SpecFolderError::NotDirectory { path } => fill(t.not_directory, &[("path", path)]),
            SpecFolderError::Lock { path, cause } => fill(t.lock, &[("path", path), ("cause", cause)]),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SpecFolders {
    /// キー: リポジトリの絶対パス。値: 設計書フォルダの絶対パス（`canonicalize` 済み）
    pub folders: BTreeMap<String, PathBuf>,
}

pub fn path(dir: &Path) -> PathBuf {
    dir.join(FILE)
}

/// 無ければ空の設定。読めない・正しくないときは、黙って空にせず、理由つきのエラー。
/// 「無い」と見なすのは、読もうとして「見つからない」と返ったときだけ（権限がない・フォルダだった、などは、エラー）。
pub fn load(dir: &Path) -> Result<SpecFolders, SpecFolderError> {
    let p = path(dir);
    let text = match std::fs::read_to_string(&p) {
        Ok(t) => t,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(SpecFolders::default()),
        Err(e) => return Err(SpecFolderError::ReadStore { path: p.display().to_string(), cause: e.to_string() }),
    };
    serde_json::from_str(&text).map_err(|e| SpecFolderError::BadStore { path: p.display().to_string(), cause: e.to_string() })
}

/// 一時ファイルに書いてから置き換える（途中で止まっても、元のファイルを壊さない。失敗したら、一時ファイルを消す）。
/// 一時ファイルの名前は、プロセスと保存ごとに変える。**読んでから書く変更には、`set`・`clear` を使う**（ロックを取る）。
pub fn save(dir: &Path, cfg: &SpecFolders) -> Result<(), SpecFolderError> {
    std::fs::create_dir_all(dir).map_err(|e| SpecFolderError::MkdirData { path: dir.display().to_string(), cause: e.to_string() })?;
    let p = path(dir);
    let tmp = dir.join(format!("{FILE}.{}-{}.tmp", std::process::id(), TMP_SEQ.fetch_add(1, Ordering::Relaxed)));
    let text = serde_json::to_string_pretty(cfg).map_err(|e| SpecFolderError::SerializeStore { cause: e.to_string() })?;
    if let Err(e) = std::fs::write(&tmp, text + "\n") {
        let _ = std::fs::remove_file(&tmp);
        return Err(SpecFolderError::WriteStore { path: tmp.display().to_string(), cause: e.to_string() });
    }
    std::fs::rename(&tmp, &p).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        SpecFolderError::ReplaceStore { path: p.display().to_string(), cause: e.to_string() }
    })
}

/// 設定を変えるあいだ持つロック。持っているあいだだけ、ほかのプロセスの `set`・`clear` を待たせる。
/// ロックに対応していない場所（`Unsupported`）では、ロックなしで続ける（設定を変えられなくなるよりよい）。
fn lock_store(dir: &Path) -> Result<Option<File>, SpecFolderError> {
    std::fs::create_dir_all(dir).map_err(|e| SpecFolderError::MkdirData { path: dir.display().to_string(), cause: e.to_string() })?;
    let p = dir.join(LOCK_FILE);
    // 中身は使わない。切り詰めない（他のプロセスが開いているものを、壊さない）。
    let f = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(&p)
        .map_err(|e| SpecFolderError::Lock { path: p.display().to_string(), cause: e.to_string() })?;
    match f.lock() {
        Ok(()) => Ok(Some(f)),
        Err(e) if e.kind() == ErrorKind::Unsupported => Ok(None),
        Err(e) => Err(SpecFolderError::Lock { path: p.display().to_string(), cause: e.to_string() }),
    }
}

/// そのリポジトリの設計書フォルダ。未設定なら `None`。
/// フォルダが今も在るかは見ない（読めないときの扱いは、読む側）。
pub fn get(dir: &Path, repo: &str) -> Result<Option<PathBuf>, SpecFolderError> {
    Ok(load(dir)?.folders.get(repo).cloned())
}

/// そのリポジトリの設計書フォルダを設定する。実在するフォルダだけ。`canonicalize` した絶対パスを保存して返す。
pub fn set(dir: &Path, repo: &str, folder: &Path) -> Result<PathBuf, SpecFolderError> {
    let canon = folder
        .canonicalize()
        .map_err(|e| SpecFolderError::Canon { path: folder.display().to_string(), cause: e.to_string() })?;
    if !canon.is_dir() {
        return Err(SpecFolderError::NotDirectory { path: canon.display().to_string() });
    }
    let _lock = lock_store(dir)?;
    let mut cfg = load(dir)?;
    cfg.folders.insert(repo.to_string(), canon.clone());
    save(dir, &cfg)?;
    Ok(canon)
}

/// そのリポジトリの設定を消す。未設定なら、何もしない（`false`）。
pub fn clear(dir: &Path, repo: &str) -> Result<bool, SpecFolderError> {
    let _lock = lock_store(dir)?;
    let mut cfg = load(dir)?;
    let had = cfg.folders.remove(repo).is_some();
    if had {
        save(dir, &cfg)?;
    }
    Ok(had)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("mrcr-spec-folder-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn empty_when_no_file_and_get_is_none() {
        let d = tmp("empty");
        assert_eq!(load(&d).unwrap(), SpecFolders::default());
        assert_eq!(get(&d, "/repo/a").unwrap(), None);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn two_repos_keep_separate_folders_and_survive_reload() {
        let d = tmp("two");
        let (fa, fb) = (d.join("specs-a"), d.join("specs-b"));
        std::fs::create_dir_all(&fa).unwrap();
        std::fs::create_dir_all(&fb).unwrap();
        let ca = set(&d, "/repo/a", &fa).unwrap();
        let cb = set(&d, "/repo/b", &fb).unwrap();
        assert_ne!(ca, cb);
        // 開き直し（ファイルから読み直す）
        assert_eq!(get(&d, "/repo/a").unwrap(), Some(ca.clone()));
        assert_eq!(get(&d, "/repo/b").unwrap(), Some(cb));
        // 片方を変えても、もう片方は変わらない
        set(&d, "/repo/b", &fa).unwrap();
        assert_eq!(get(&d, "/repo/a").unwrap(), Some(ca.clone()));
        assert_eq!(get(&d, "/repo/b").unwrap(), Some(ca));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn stored_path_is_canonical() {
        let d = tmp("canon");
        let f = d.join("specs");
        std::fs::create_dir_all(&f).unwrap();
        let dotted = f.join("..").join("specs");
        let saved = set(&d, "/repo/a", &dotted).unwrap();
        assert_eq!(saved, f.canonicalize().unwrap());
        assert_eq!(get(&d, "/repo/a").unwrap(), Some(saved));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn set_rejects_missing_folder_and_plain_file_without_writing() {
        let d = tmp("reject");
        let missing = set(&d, "/repo/a", &d.join("nope")).unwrap_err();
        assert!(matches!(missing, SpecFolderError::Canon { .. }));
        let file = d.join("file.md");
        std::fs::write(&file, "x").unwrap();
        let notdir = set(&d, "/repo/a", &file).unwrap_err();
        assert!(matches!(notdir, SpecFolderError::NotDirectory { .. }));
        assert!(!path(&d).exists(), "失敗したとき、設定のファイルを作らない");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn clear_removes_only_that_repo() {
        let d = tmp("clear");
        let f = d.join("specs");
        std::fs::create_dir_all(&f).unwrap();
        set(&d, "/repo/a", &f).unwrap();
        set(&d, "/repo/b", &f).unwrap();
        assert!(clear(&d, "/repo/a").unwrap());
        assert!(!clear(&d, "/repo/a").unwrap());
        assert_eq!(get(&d, "/repo/a").unwrap(), None);
        assert!(get(&d, "/repo/b").unwrap().is_some());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn broken_file_is_an_error_not_silently_empty() {
        let d = tmp("broken");
        std::fs::write(path(&d), "{ not json").unwrap();
        assert!(matches!(load(&d), Err(SpecFolderError::BadStore { .. })));
        assert!(matches!(get(&d, "/repo/a"), Err(SpecFolderError::BadStore { .. })));
        let f = d.join("specs");
        std::fs::create_dir_all(&f).unwrap();
        // 壊れたファイルを、設定の保存で上書きしない
        assert!(set(&d, "/repo/a", &f).is_err());
        assert_eq!(std::fs::read_to_string(path(&d)).unwrap(), "{ not json");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn unknown_fields_are_tolerated_so_later_versions_can_add_some() {
        let d = tmp("unknown");
        std::fs::write(path(&d), r#"{"folders":{"/repo/a":"/x"},"future":1}"#).unwrap();
        assert_eq!(get(&d, "/repo/a").unwrap(), Some(PathBuf::from("/x")));
        let _ = std::fs::remove_dir_all(&d);
    }

    fn tmp_leftovers(d: &Path) -> Vec<String> {
        std::fs::read_dir(d)
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|n| n.ends_with(".tmp"))
            .collect()
    }

    #[test]
    fn a_failed_replace_returns_replace_store_leaves_no_tmp_and_keeps_the_original() {
        let d = tmp("replace-fail");
        // 置き換え先が、中身のあるフォルダだと、名前の付け替えが失敗する
        let target = path(&d);
        std::fs::create_dir_all(&target).unwrap();
        std::fs::write(target.join("keep.txt"), "original").unwrap();
        let err = save(&d, &SpecFolders::default()).unwrap_err();
        assert!(matches!(err, SpecFolderError::ReplaceStore { .. }), "{err:?}");
        assert!(tmp_leftovers(&d).is_empty(), "一時ファイルが残っています: {:?}", tmp_leftovers(&d));
        assert_eq!(std::fs::read_to_string(target.join("keep.txt")).unwrap(), "original");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn clear_persists_across_reload_and_does_not_write_when_unset() {
        let d = tmp("clear-persist");
        let f = d.join("specs");
        std::fs::create_dir_all(&f).unwrap();
        let cb = set(&d, "/repo/b", &f).unwrap();
        set(&d, "/repo/a", &f).unwrap();
        assert!(clear(&d, "/repo/a").unwrap());
        // 開き直し: 消した方は復活せず、もう一方だけが残る
        let reloaded = load(&d).unwrap();
        assert_eq!(reloaded.folders.keys().collect::<Vec<_>>(), vec!["/repo/b"]);
        assert_eq!(reloaded.folders.get("/repo/b"), Some(&cb));
        // 未設定のリポジトリを消しても、ファイルを書き換えない
        let before = std::fs::read_to_string(path(&d)).unwrap();
        assert!(!clear(&d, "/repo/none").unwrap());
        assert_eq!(std::fs::read_to_string(path(&d)).unwrap(), before);
        // ファイルが無いときは、作らない
        let d2 = tmp("clear-nofile");
        assert!(!clear(&d2, "/repo/a").unwrap());
        assert!(!path(&d2).exists());
        let _ = std::fs::remove_dir_all(&d);
        let _ = std::fs::remove_dir_all(&d2);
    }

    #[test]
    fn clear_on_a_broken_file_is_bad_store_and_does_not_overwrite_it() {
        let d = tmp("clear-broken");
        std::fs::write(path(&d), "{ not json").unwrap();
        assert!(matches!(clear(&d, "/repo/a"), Err(SpecFolderError::BadStore { .. })));
        assert_eq!(std::fs::read_to_string(path(&d)).unwrap(), "{ not json");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_read_failure_other_than_not_found_is_an_error_not_an_empty_setting() {
        let d = tmp("read-fail");
        // 設定のファイルの場所が、読めないもの（フォルダ）だと、「見つからない」ではなく、読めないエラー
        let target = path(&d);
        std::fs::create_dir_all(&target).unwrap();
        assert!(matches!(load(&d), Err(SpecFolderError::ReadStore { .. })));
        assert!(matches!(get(&d, "/repo/a"), Err(SpecFolderError::ReadStore { .. })));
        let f = d.join("specs");
        std::fs::create_dir_all(&f).unwrap();
        assert!(matches!(set(&d, "/repo/a", &f), Err(SpecFolderError::ReadStore { .. })));
        assert!(matches!(clear(&d, "/repo/a"), Err(SpecFolderError::ReadStore { .. })));
        assert!(target.is_dir(), "元のものを書き換えない");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn concurrent_sets_from_many_threads_lose_nothing_and_leave_no_tmp() {
        let d = tmp("concurrent");
        let f = d.join("specs");
        std::fs::create_dir_all(&f).unwrap();
        let handles: Vec<_> = (0..8)
            .map(|i| {
                let (d, f) = (d.clone(), f.clone());
                std::thread::spawn(move || set(&d, &format!("/repo/{i}"), &f).unwrap())
            })
            .collect();
        for h in handles {
            h.join().unwrap();
        }
        let cfg = load(&d).unwrap();
        assert_eq!(cfg.folders.len(), 8, "同時の保存で、変更が消えました: {:?}", cfg.folders.keys().collect::<Vec<_>>());
        assert!(tmp_leftovers(&d).is_empty());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn error_messages_exist_in_both_languages() {
        let e = SpecFolderError::NotDirectory { path: "/p".into() };
        assert!(e.message(Lang::Ja).contains("/p"));
        assert!(e.message(Lang::En).contains("/p"));
        assert_ne!(e.message(Lang::Ja), e.message(Lang::En));
    }
}
