//! 設計書フォルダ（リポジトリの外にある設計書の置き場）の登録。**全体で最大 `MAX_FOLDERS` 個**（リポジトリごとではない）。
//!
//! - **設定は、アプリのデータ領域の `spec-folders.json`**（`{"folders": ["/絶対パス", ...]}`）。
//! - `hooks.json` には入れない。`hooks.json` は `deny_unknown_fields` で、項目を足すと古い版が全体を読めなくなる。
//!   このファイルは、**未知の項目を許す**（あとで項目を足しても、古い版が読めなくなるのを避ける）。
//! - 値は、保存時に `canonicalize` した絶対パス（フォルダであること）。
//! - 変更（`add`・`remove`）は、読んでから書くまでを、ロックのファイル（`spec-folders.lock`）で囲む。
//!   2 つのプロセスが同時に変えても、片方の変更が消えない。ロックは、プロセスが終わると OS が外す。
//! - 登録したフォルダは、**読める範囲を決める**: 設計書として指定できるのは、登録したフォルダのどれかの中のファイルだけ（`spec.rs`）。
//! - ここは、登録の読み書きだけ。フォルダの中を読む処理は、`spec.rs`。

use crate::i18n::{fill, Lang};
use serde::{Deserialize, Serialize};
use std::fs::{File, OpenOptions};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

pub const FILE: &str = "spec-folders.json";
pub const LOCK_FILE: &str = "spec-folders.lock";
/// 登録できる設計書フォルダの数（全体で）。
pub const MAX_FOLDERS: usize = 3;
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
    /// 登録できる数（`MAX_FOLDERS`）を超える。
    TooMany { max: usize },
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
            SpecFolderError::TooMany { max } => fill(t.too_many, &[("max", &max.to_string())]),
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SpecFolders {
    /// 登録した設計書フォルダの絶対パス（`canonicalize` 済み。登録した順）
    pub folders: Vec<PathBuf>,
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
/// 一時ファイルの名前は、プロセスと保存ごとに変える。**読んでから書く変更には、`add`・`remove` を使う**（ロックを取る）。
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

/// 設定を変えるあいだ持つロック。持っているあいだだけ、ほかのプロセスの `add`・`remove` を待たせる。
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

/// 登録した設計書フォルダ（登録した順）。フォルダが今も在るかは見ない（読めないときの扱いは、読む側）。
pub fn list(dir: &Path) -> Result<Vec<PathBuf>, SpecFolderError> {
    Ok(load(dir)?.folders)
}

/// 設計書フォルダを登録する。実在するフォルダだけ。`canonicalize` した絶対パスを保存する。
/// すでに登録してあれば、何も変えない。`MAX_FOLDERS` 個を超えるときは、断る（何も変えない）。登録後の一覧を返す。
pub fn add(dir: &Path, folder: &Path) -> Result<Vec<PathBuf>, SpecFolderError> {
    let canon = folder
        .canonicalize()
        .map_err(|e| SpecFolderError::Canon { path: folder.display().to_string(), cause: e.to_string() })?;
    if !canon.is_dir() {
        return Err(SpecFolderError::NotDirectory { path: canon.display().to_string() });
    }
    let _lock = lock_store(dir)?;
    let mut cfg = load(dir)?;
    if cfg.folders.contains(&canon) {
        return Ok(cfg.folders);
    }
    if cfg.folders.len() >= MAX_FOLDERS {
        return Err(SpecFolderError::TooMany { max: MAX_FOLDERS });
    }
    cfg.folders.push(canon);
    save(dir, &cfg)?;
    Ok(cfg.folders)
}

/// 設計書フォルダの登録を外す（フォルダの中身は変えない）。登録していなければ、何もしない（`false`）。
/// フォルダが消えていても外せるように、渡されたパスそのものと、正規化したパス（消えていれば、親を正規化したもの）の、両方で探す。
pub fn remove(dir: &Path, folder: &Path) -> Result<bool, SpecFolderError> {
    let _lock = lock_store(dir)?;
    let mut cfg = load(dir)?;
    // 消えたフォルダは、正規化できない。その場合は、親を正規化して、名前をつなぐ（`/var` と `/private/var` のような別の書き方でも、探せるように）
    let canon = folder.canonicalize().ok().or_else(|| Some(folder.parent()?.canonicalize().ok()?.join(folder.file_name()?)));
    let before = cfg.folders.len();
    cfg.folders.retain(|f| f != folder && Some(f) != canon.as_ref());
    let had = cfg.folders.len() != before;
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

    fn mk(d: &Path, name: &str) -> PathBuf {
        let f = d.join(name);
        std::fs::create_dir_all(&f).unwrap();
        f
    }

    #[test]
    fn empty_when_no_file() {
        let d = tmp("empty");
        assert_eq!(load(&d).unwrap(), SpecFolders::default());
        assert!(list(&d).unwrap().is_empty());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn folders_are_kept_in_order_survive_reload_and_are_stored_canonical() {
        let d = tmp("order");
        let (fa, fb) = (mk(&d, "specs-a"), mk(&d, "specs-b"));
        let ca = add(&d, &fa.join("..").join("specs-a")).unwrap();
        assert_eq!(ca, vec![fa.canonicalize().unwrap()]);
        let both = add(&d, &fb).unwrap();
        assert_eq!(both, vec![fa.canonicalize().unwrap(), fb.canonicalize().unwrap()]);
        assert_eq!(list(&d).unwrap(), both, "開き直しても、同じ順");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn adding_the_same_folder_again_changes_nothing_and_does_not_count_twice() {
        let d = tmp("dup");
        let f = mk(&d, "specs");
        add(&d, &f).unwrap();
        let before = std::fs::read_to_string(path(&d)).unwrap();
        // 別の書き方（末尾の `/.`・`..` 経由）でも、同じフォルダ
        assert_eq!(add(&d, &f.join(".")).unwrap().len(), 1);
        assert_eq!(add(&d, &d.join("specs").join("..").join("specs")).unwrap().len(), 1);
        assert_eq!(std::fs::read_to_string(path(&d)).unwrap(), before, "変わらないときは、書き換えない");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn the_fourth_folder_is_refused_and_nothing_changes() {
        let d = tmp("limit");
        for n in ["a", "b", "c"] {
            add(&d, &mk(&d, n)).unwrap();
        }
        let before = std::fs::read_to_string(path(&d)).unwrap();
        let e = add(&d, &mk(&d, "d")).unwrap_err();
        assert_eq!(e, SpecFolderError::TooMany { max: MAX_FOLDERS });
        assert_eq!(std::fs::read_to_string(path(&d)).unwrap(), before);
        // すでに登録したものを、満杯のときに足しても、断らない
        assert_eq!(add(&d, &d.join("a")).unwrap().len(), 3);
        // 1 個外せば、足せる
        assert!(remove(&d, &d.join("b")).unwrap());
        assert_eq!(add(&d, &d.join("d")).unwrap().len(), 3);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn add_rejects_missing_folder_and_plain_file_without_writing() {
        let d = tmp("reject");
        assert!(matches!(add(&d, &d.join("nope")).unwrap_err(), SpecFolderError::Canon { .. }));
        let file = d.join("file.md");
        std::fs::write(&file, "x").unwrap();
        assert!(matches!(add(&d, &file).unwrap_err(), SpecFolderError::NotDirectory { .. }));
        assert!(!path(&d).exists(), "失敗したとき、設定のファイルを作らない");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn remove_takes_out_only_that_folder_persists_and_works_even_when_the_folder_is_gone() {
        let d = tmp("remove");
        let (fa, fb) = (mk(&d, "a"), mk(&d, "b"));
        add(&d, &fa).unwrap();
        add(&d, &fb).unwrap();
        // フォルダが消えていても、外せる
        std::fs::remove_dir_all(&fa).unwrap();
        assert!(remove(&d, &fa).unwrap(), "渡したパスそのままでも探す");
        assert_eq!(list(&d).unwrap(), vec![fb.canonicalize().unwrap()]);
        // 未登録を外しても、ファイルを書き換えない
        let before = std::fs::read_to_string(path(&d)).unwrap();
        assert!(!remove(&d, &fa).unwrap());
        assert_eq!(std::fs::read_to_string(path(&d)).unwrap(), before);
        // ファイルが無いときは、作らない
        let d2 = tmp("remove-nofile");
        assert!(!remove(&d2, Path::new("/nope")).unwrap());
        assert!(!path(&d2).exists());
        let _ = std::fs::remove_dir_all(&d);
        let _ = std::fs::remove_dir_all(&d2);
    }

    #[cfg(unix)]
    #[test]
    fn a_vanished_folder_can_be_removed_through_another_spelling_of_its_parent() {
        let d = tmp("remove-alias");
        let real_parent = d.join("real");
        std::fs::create_dir_all(&real_parent).unwrap();
        let folder = real_parent.join("docs");
        std::fs::create_dir_all(&folder).unwrap();
        add(&d, &folder).unwrap();
        // 親に、別名（シンボリックリンク）を付ける。フォルダが消えたあと、別名のほうの書き方で外す
        let alias = d.join("alias");
        std::os::unix::fs::symlink(&real_parent, &alias).unwrap();
        std::fs::remove_dir_all(&folder).unwrap();
        assert!(remove(&d, &alias.join("docs")).unwrap(), "親を正規化して探す");
        assert!(list(&d).unwrap().is_empty());
        // 別名の親も消えたら、探せない（未登録として、何も書き換えない）
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn broken_file_is_an_error_not_silently_empty_and_is_never_overwritten() {
        let d = tmp("broken");
        std::fs::write(path(&d), "{ not json").unwrap();
        assert!(matches!(load(&d), Err(SpecFolderError::BadStore { .. })));
        assert!(matches!(list(&d), Err(SpecFolderError::BadStore { .. })));
        let f = mk(&d, "specs");
        assert!(matches!(add(&d, &f), Err(SpecFolderError::BadStore { .. })));
        assert!(matches!(remove(&d, &f), Err(SpecFolderError::BadStore { .. })));
        assert_eq!(std::fs::read_to_string(path(&d)).unwrap(), "{ not json");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn unknown_fields_are_tolerated_so_later_versions_can_add_some() {
        let d = tmp("unknown");
        std::fs::write(path(&d), r#"{"folders":["/x"],"future":1}"#).unwrap();
        assert_eq!(list(&d).unwrap(), vec![PathBuf::from("/x")]);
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
    fn a_read_failure_other_than_not_found_is_an_error_not_an_empty_setting() {
        let d = tmp("read-fail");
        // 設定のファイルの場所が、読めないもの（フォルダ）だと、「見つからない」ではなく、読めないエラー
        let target = path(&d);
        std::fs::create_dir_all(&target).unwrap();
        assert!(matches!(load(&d), Err(SpecFolderError::ReadStore { .. })));
        assert!(matches!(list(&d), Err(SpecFolderError::ReadStore { .. })));
        let f = mk(&d, "specs");
        assert!(matches!(add(&d, &f), Err(SpecFolderError::ReadStore { .. })));
        assert!(matches!(remove(&d, &f), Err(SpecFolderError::ReadStore { .. })));
        assert!(target.is_dir(), "元のものを書き換えない");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn concurrent_adds_from_many_threads_lose_nothing_up_to_the_limit_and_leave_no_tmp() {
        let d = tmp("concurrent");
        let folders: Vec<PathBuf> = (0..8).map(|i| mk(&d, &format!("f{i}"))).collect();
        let handles: Vec<_> = folders
            .iter()
            .cloned()
            .map(|f| {
                let d = d.clone();
                std::thread::spawn(move || add(&d, &f))
            })
            .collect();
        let results: Vec<_> = handles.into_iter().map(|h| h.join().unwrap()).collect();
        let ok = results.iter().filter(|r| r.is_ok()).count();
        let too_many = results.iter().filter(|r| matches!(r, Err(SpecFolderError::TooMany { .. }))).count();
        assert_eq!((ok, too_many), (MAX_FOLDERS, 8 - MAX_FOLDERS), "ちょうど上限まで入り、残りは断られる: {results:?}");
        assert_eq!(list(&d).unwrap().len(), MAX_FOLDERS);
        assert!(tmp_leftovers(&d).is_empty());
        let _ = std::fs::remove_dir_all(&d);
    }
}
