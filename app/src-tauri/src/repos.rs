//! 登録リポジトリ（構想書 §8）。登録の置き場は SQLite の `repos` 表。画面は、ここが返す一覧を表示するだけ。
//!
//! - **枠 ＝ 行数。** 解除（`hidden`）した行も数える。いまの上限は無制限（`limit()` は `None`）。上限を渡されたときだけ、上限に達していると、新しい行が要る追加を断る（仕組みは残してある）。
//! - 解除は、履歴が 1 件もなければ行ごと消し（枠が戻る）、あれば非表示にするだけ（枠は戻らない）。
//! - 枠を空けるのは「データを削除」だけ（履歴・仕分け・メモ・報告と行を、1 つのトランザクションで消す）。
//! - **同じリポジトリの見分け方:** 根のパス → 最初のコミットのハッシュ。フォルダの移動・ワークツリー（`.git` を共有する）は、同じ行にまとまる。クローン・フォークは、最初のコミットが同じでも、別の行（履歴を混ぜない）。
//! - 超過（上限を超える登録）は、追加だけを止める。すでにある登録は、そのまま使える。
//! - 登録していない（または解除した）リポジトリは、実行の入口（`require_registered`）で断る。

use crate::i18n::{fill, Lang, ReposTexts};
use crate::{db, repodata, snapshot};
use rusqlite::{params, Connection, Transaction, TransactionBehavior};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

/// 登録リポジトリのエラー。文にするのは、画面へ返す直前（`message(lang)`）。
#[derive(Debug, Clone, PartialEq)]
pub enum RepoError {
    FileNotFound { path: String, e: String },
    NeedDocFile,
    FirstCommitInterrupted,
    GitdirStderr { path: String, stderr: String },
    GitdirEmpty { path: String },
    GitdirCanon { path: String, abs: String, e: String },
    GitdirSpawn { path: String, e: String },
    GitdirInterrupted,
    ReadRegistry { e: String },
    UpdateRegistry { e: String },
    SaveRegistry { e: String },
    RegistryNotFound,
    ReadHistoryPaths { e: String },
    PathEmpty,
    NotChanged(Box<RepoError>),
    VerifyRegistry { e: String },
    DuplicatePath { root: String },
    RepointHistory { e: String },
    UpdateRegistryPath { e: String },
    CommitRegistry { e: String },
    SaveName { e: String },
    RestoreFailed { e: String },
    ReadPosition { e: String },
    ReorderFailed { e: String },
    DeleteRegistry { e: String },
    UnlinkFailed { e: String },
    CommitDelete { e: String },
    ReadImportMark { e: String },
    ImportFailed { e: String },
    WriteImportMark { e: String },
    WriteFirstCommit { e: String },
    Unverified(Box<RepoError>),
    Unlinked { repo: String },
    Unregistered { repo: String },
    /// 他のモジュール（`db`・`snapshot` など）が、すでに文にして返したエラー。
    /// 画面のスナップショット（`snapshot.rs`）の失敗。文にするときは、同じ言語で組み立てる
    Snapshot(snapshot::SnapshotError),
    /// 履歴のデータベース（`db.rs`）の失敗
    Db(db::DbError),
    /// 履歴の集計・削除（`repodata.rs`）の失敗
    Data(crate::repodata::RepoDataError),
    Other(String),
}

impl RepoError {
    pub fn message(&self, lang: Lang) -> String {
        let t = rt(lang);
        match self {
            RepoError::FileNotFound { path, e } => fill(t.file_not_found, &[("path", path), ("e", e)]),
            RepoError::NeedDocFile => t.need_doc_file.to_string(),
            RepoError::FirstCommitInterrupted => t.first_commit_interrupted.to_string(),
            RepoError::GitdirStderr { path, stderr } => fill(t.gitdir_stderr, &[("path", path), ("stderr", stderr)]),
            RepoError::GitdirEmpty { path } => fill(t.gitdir_empty, &[("path", path)]),
            RepoError::GitdirCanon { path, abs, e } => fill(t.gitdir_canon, &[("path", path), ("abs", abs), ("e", e)]),
            RepoError::GitdirSpawn { path, e } => fill(t.gitdir_spawn, &[("path", path), ("e", e)]),
            RepoError::GitdirInterrupted => t.gitdir_interrupted.to_string(),
            RepoError::ReadRegistry { e } => fill(t.read_registry, &[("e", e)]),
            RepoError::UpdateRegistry { e } => fill(t.update_registry, &[("e", e)]),
            RepoError::SaveRegistry { e } => fill(t.save_registry, &[("e", e)]),
            RepoError::RegistryNotFound => t.registry_not_found.to_string(),
            RepoError::ReadHistoryPaths { e } => fill(t.read_history_paths, &[("e", e)]),
            RepoError::PathEmpty => t.path_empty.to_string(),
            RepoError::NotChanged(e) => fill(t.not_changed, &[("e", &e.message(lang))]),
            RepoError::VerifyRegistry { e } => fill(t.verify_registry, &[("e", e)]),
            RepoError::DuplicatePath { root } => fill(t.duplicate_path, &[("root", root)]),
            RepoError::RepointHistory { e } => fill(t.repoint_history, &[("e", e)]),
            RepoError::UpdateRegistryPath { e } => fill(t.update_registry_path, &[("e", e)]),
            RepoError::CommitRegistry { e } => fill(t.commit_registry, &[("e", e)]),
            RepoError::SaveName { e } => fill(t.save_name, &[("e", e)]),
            RepoError::RestoreFailed { e } => fill(t.restore_failed, &[("e", e)]),
            RepoError::ReadPosition { e } => fill(t.read_position, &[("e", e)]),
            RepoError::ReorderFailed { e } => fill(t.reorder_failed, &[("e", e)]),
            RepoError::DeleteRegistry { e } => fill(t.delete_registry, &[("e", e)]),
            RepoError::UnlinkFailed { e } => fill(t.unlink_failed, &[("e", e)]),
            RepoError::CommitDelete { e } => fill(t.commit_delete, &[("e", e)]),
            RepoError::ReadImportMark { e } => fill(t.read_import_mark, &[("e", e)]),
            RepoError::ImportFailed { e } => fill(t.import_failed, &[("e", e)]),
            RepoError::WriteImportMark { e } => fill(t.write_import_mark, &[("e", e)]),
            RepoError::WriteFirstCommit { e } => fill(t.write_first_commit, &[("e", e)]),
            RepoError::Unverified(e) => fill(t.unverified, &[("e", &e.message(lang))]),
            RepoError::Unlinked { repo } => fill(t.unlinked, &[("repo", repo)]),
            RepoError::Unregistered { repo } => fill(t.unregistered, &[("repo", repo)]),
            RepoError::Snapshot(e) => e.message(lang),
            RepoError::Db(e) => e.message(lang),
            RepoError::Data(e) => e.message(lang),
            RepoError::Other(s) => s.clone(),
        }
    }

    /// アプリの、いまの表示言語（`applang`）で文にする。画面へ返す境目で使う。
    pub fn localized(&self) -> String {
        self.message(crate::applang::get())
    }
}

impl From<db::DbError> for RepoError {
    fn from(e: db::DbError) -> Self {
        RepoError::Db(e)
    }
}

impl From<crate::repodata::RepoDataError> for RepoError {
    fn from(e: crate::repodata::RepoDataError) -> Self {
        RepoError::Data(e)
    }
}

impl From<snapshot::SnapshotError> for RepoError {
    fn from(e: snapshot::SnapshotError) -> Self {
        RepoError::Snapshot(e)
    }
}

impl From<String> for RepoError {
    fn from(s: String) -> Self {
        RepoError::Other(s)
    }
}

fn rt(lang: Lang) -> &'static ReposTexts {
    &lang.texts().repos
}

/// 登録を変えるたびに進める番号。`require_registered` の「通した」記憶を、登録が変わったら捨てるために使う。
static GENERATION: AtomicU64 = AtomicU64::new(0);

/// 「通した」記憶の有効な長さ。フォルダが別のリポジトリに置き換わったときに、いつまでも通し続けないための上限。
const ALLOWED_TTL: Duration = Duration::from_secs(60);

type AllowedKey = (PathBuf, String);

/// 登録のパスと一致しない入口（サブディレクトリ・クローン・ワークツリー）を通した記憶。`git` を毎回起動しないため。
fn allowed() -> &'static Mutex<HashMap<AllowedKey, (u64, Instant)>> {
    static CACHE: OnceLock<Mutex<HashMap<AllowedKey, (u64, Instant)>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

pub(crate) fn bump_generation() {
    GENERATION.fetch_add(1, Ordering::SeqCst);
}

/// 登録できる件数の上限。`None` は無制限（OSS 化で、枠は無くした）。
pub fn limit() -> Option<usize> {
    None
}

const IMPORTED_FLAG: &str = "imported_repos_localstorage";

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RepoRow {
    pub id: String,
    /// リポジトリの根のパス（履歴は、このパスで結びつく）
    pub path: String,
    pub name: Option<String>,
    pub hidden: bool,
    #[serde(skip)]
    first_commit: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RepoList {
    pub repos: Vec<RepoRow>,
    /// 枠の上限。`None` は無制限
    pub limit: Option<usize>,
    /// 取り込みなどで起きた、止めなかった失敗（最初のコミットを調べられなかった、など）。その呼び出しの結果にだけ付く
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct AddOutcome {
    #[serde(flatten)]
    pub list: RepoList,
    /// 追加（または復元）した行のパス。上限で断ったときは `None`
    pub path: Option<String>,
    /// 上限に達していて、新しい行を作れなかった
    pub limit_reached: bool,
    /// 選んだフォルダとは別の場所に、同じリポジトリが登録済みだった（クローン・ワークツリー）。その登録のパス。
    /// 行は変えず、`path` はその登録のパスを返す（旧パスのフォルダが残っているので、そちらを使える）。
    pub already_at: Option<String>,
    /// 登録のフォルダが見つからず、選んだフォルダが「移動した先」かもしれない。その、見つからない登録のパス。
    /// 外付けドライブが未接続なだけかもしれないので、何も変えていない。移動したと確認できたら、`confirm_move` つきで、もう一度追加する。
    pub move_from: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct UnlinkOutcome {
    #[serde(flatten)]
    pub list: RepoList,
    /// 行ごと消えた（履歴が 0 件だった）。`false` は、非表示にしただけ
    pub removed: bool,
    /// フォルダが無くなっていて、どの登録のものか決められない履歴の件数。数えも消しもしていない
    pub unattributed_reviews: usize,
}

/// 以前の版が `localStorage` に持っていた登録（初回の取り込み用）。
#[derive(Debug, Clone, Deserialize)]
pub struct LegacyRepo {
    pub id: Option<String>,
    pub path: String,
    pub name: Option<String>,
    pub hidden: Option<bool>,
}

// ── 同じリポジトリの見分け ───────────────────────────────────────────────

struct Ident {
    root: String,
    first_commit: Option<String>,
}

/// 根のパスだけ（git を 1 回）。見つからない・git でないときは、渡されたパスのまま。
fn root_of(path: &str) -> String {
    repodata::repo_key(path.trim())
}

/// 調べられなかったとき（git の失敗）は、エラー。「最初のコミットが無い」とは区別する（取り違えて、別の行を作らない）。
/// 根のパスと最初のコミットは、独立に調べられる（`git -C` は、サブディレクトリからでも同じ答え）ので、並行して聞く。
fn identify(path: &str) -> Result<Ident, RepoError> {
    let path = path.trim();
    let p = Path::new(path);
    if p.is_file() {
        let canonical = p.canonicalize().map_err(|e| RepoError::FileNotFound { path: path.to_string(), e: e.to_string() })?;
        let ext = canonical.extension().and_then(|s| s.to_str()).unwrap_or("").to_lowercase();
        if ext != "md" && ext != "markdown" && ext != "txt" {
            return Err(RepoError::NeedDocFile);
        }
        let root = canonical.to_string_lossy().to_string();
        return Ok(Ident { root, first_commit: None });
    }
    let (root, first_commit) = std::thread::scope(|s| {
        let fc = s.spawn(|| snapshot::first_commit(path));
        let root = root_of(path);
        (root, fc.join().map_err(|_| RepoError::FirstCommitInterrupted).and_then(|r| r.map_err(RepoError::from)))
    });
    Ok(Ident { root, first_commit: first_commit? })
}

/// 同時に走らせる git の数の上限（履歴のパスが多くても、プロセスを増やしすぎない）。
const GIT_PARALLEL: usize = 8;

/// 各パスの最初のコミットを、`GIT_PARALLEL` 件ずつ並行して調べる。1 件でも調べられなければ、エラー。
fn first_commits(paths: &[String]) -> Result<Vec<Option<String>>, RepoError> {
    let mut out = Vec::with_capacity(paths.len());
    for chunk in paths.chunks(GIT_PARALLEL) {
        let results: Vec<Result<Option<String>, RepoError>> = std::thread::scope(|s| {
            let handles: Vec<_> = chunk.iter().map(|p| s.spawn(move || snapshot::first_commit(p))).collect();
            handles.into_iter().map(|h| h.join().map_err(|_| RepoError::FirstCommitInterrupted).and_then(|r| r.map_err(RepoError::from))).collect()
        });
        for r in results {
            out.push(r?);
        }
    }
    Ok(out)
}

fn same_dir(a: &str, b: &str) -> bool {
    if a.trim_end_matches('/') == b.trim_end_matches('/') {
        return true;
    }
    matches!((std::fs::canonicalize(a), std::fs::canonicalize(b)), (Ok(x), Ok(y)) if x == y)
}

/// フォルダの `.git`（共有ディレクトリ）の調べ結果。ワークツリーは、本体と同じ `Dir` になる。クローン・フォークは、別の `Dir`。
#[derive(Debug, Clone, PartialEq, Eq)]
enum GitDir {
    /// フォルダが無い（移動した、外付けドライブの未接続など）
    Missing,
    /// フォルダはあるが、git が「リポジトリではない」と言った
    NotRepo,
    /// 共有ディレクトリの、正規のパス
    Dir(std::path::PathBuf),
}

/// `git rev-parse --git-common-dir` の結果を読む。「リポジトリではない」だけを `NotRepo` とし、
/// それ以外の失敗（権限・所有者の警告・壊れたリポジトリ・正規化できない、など）は、「別のリポジトリ」と取り違えず、エラーにする。
fn parse_git_dir(path: &str, success: bool, stdout: &str, stderr: &str) -> Result<GitDir, RepoError> {
    if !success {
        return if stderr.contains("not a git repository") {
            Ok(GitDir::NotRepo)
        } else {
            Err(RepoError::GitdirStderr { path: path.to_string(), stderr: stderr.trim().to_string() })
        };
    }
    let raw = stdout.trim();
    if raw.is_empty() {
        return Err(RepoError::GitdirEmpty { path: path.to_string() });
    }
    let p = Path::new(raw);
    let abs = if p.is_absolute() { p.to_path_buf() } else { Path::new(path).join(p) };
    std::fs::canonicalize(&abs).map(GitDir::Dir).map_err(|e| RepoError::GitdirCanon { path: path.to_string(), abs: abs.display().to_string(), e: e.to_string() })
}

fn git_dir_of(path: &str) -> Result<GitDir, RepoError> {
    if !Path::new(path).is_dir() {
        return Ok(GitDir::Missing);
    }
    // 「リポジトリではない」の文は、ロケールで変わるので、C ロケールで聞く
    let out = std::process::Command::new("git")
        .arg("-C")
        .arg(path)
        .args(["rev-parse", "--git-common-dir"])
        .env("LC_ALL", "C")
        .env("LANGUAGE", "C")
        .output()
        .map_err(|e| RepoError::GitdirSpawn { path: path.to_string(), e: e.to_string() })?;
    parse_git_dir(path, out.status.success(), &String::from_utf8_lossy(&out.stdout), &String::from_utf8_lossy(&out.stderr))
}

/// 調べ済みの `.git`（パス → 結果）。書き込みのロックの中で `git` を待たせないよう、呼び出し側は、先にロックの外で `warm` しておく。
/// ここに無いものは、`get` が、その場で調べる（ロックを取るまでの間に、行が変わったときだけ）。
#[derive(Debug, Default, Clone)]
struct GitDirs(HashMap<String, GitDir>);

impl GitDirs {
    fn get(&mut self, path: &str) -> Result<GitDir, RepoError> {
        if let Some(d) = self.0.get(path) {
            return Ok(d.clone());
        }
        let d = git_dir_of(path)?;
        self.0.insert(path.to_string(), d.clone());
        Ok(d)
    }

    /// まだ調べていないものを、`GIT_PARALLEL` 件ずつ並行して調べる。1 件でも調べられなければ、エラー。
    fn warm(&mut self, paths: &[String]) -> Result<(), RepoError> {
        let mut missing: Vec<&String> = paths.iter().filter(|p| !self.0.contains_key(*p)).collect();
        missing.sort();
        missing.dedup();
        for chunk in missing.chunks(GIT_PARALLEL) {
            let results: Vec<Result<GitDir, RepoError>> = std::thread::scope(|s| {
                let handles: Vec<_> = chunk.iter().map(|p| s.spawn(move || git_dir_of(p))).collect();
                handles.into_iter().map(|h| h.join().unwrap_or_else(|_| Err(RepoError::GitdirInterrupted))).collect()
            });
            for (p, r) in chunk.iter().zip(results) {
                self.0.insert((*p).clone(), r?);
            }
        }
        Ok(())
    }
}

/// 最初のコミットが同じ 2 つのフォルダを、「同じリポジトリ」と見なしてよいか。
/// - 登録のフォルダが無い: 移動したかもしれない（呼び出し側が、確認を取る）ので、見なす。
/// - 登録のフォルダがある: `.git` を共有している（ワークツリー）ときだけ。クローン・フォークは、最初のコミットが同じでも、別のリポジトリ。
///   登録のフォルダが、リポジトリでなくなっていたら、同じとは確かめられないので、見なさない（新しい行になる）。
fn same_repo(registered: &GitDir, other: &GitDir) -> bool {
    match registered {
        GitDir::Missing => true,
        GitDir::NotRepo => false,
        GitDir::Dir(a) => matches!(other, GitDir::Dir(b) if a == b),
    }
}

/// `find` の前に、ロックの外で、「最初のコミットが同じ行」と `root` の `.git` を調べておく。
fn warm_find(conn: &Connection, root: &str, first_commit: Option<&str>, dirs: &mut GitDirs) -> Result<(), RepoError> {
    let Some(fc) = first_commit else { return Ok(()) };
    let mut paths: Vec<String> = rows(conn)?.into_iter().filter(|r| r.first_commit.as_deref() == Some(fc)).map(|r| r.path).collect();
    if !paths.is_empty() {
        paths.push(root.to_string());
        dirs.warm(&paths)?;
    }
    Ok(())
}

/// 同じリポジトリの行を探す。先にパス、次に最初のコミット（ただし、`same_repo` を満たすもの）。
/// `.git` を調べられなければ、エラー（「別のリポジトリ」と取り違えて、行を増やさない）。
fn find<'a>(rows: &'a [RepoRow], root: &str, first_commit: Option<&str>, dirs: &mut GitDirs) -> Result<Option<&'a RepoRow>, RepoError> {
    if let Some(r) = rows.iter().find(|r| same_dir(&r.path, root)) {
        return Ok(Some(r));
    }
    let Some(fc) = first_commit else { return Ok(None) };
    let candidates: Vec<&RepoRow> = rows.iter().filter(|r| r.first_commit.as_deref() == Some(fc)).collect();
    if candidates.is_empty() {
        return Ok(None);
    }
    let other = dirs.get(root)?;
    for r in candidates {
        if same_repo(&dirs.get(&r.path)?, &other) {
            return Ok(Some(r));
        }
    }
    Ok(None)
}

// ── 読み書き ─────────────────────────────────────────────────────────────

fn rows(conn: &Connection) -> Result<Vec<RepoRow>, RepoError> {
    let mut stmt = conn
        .prepare("SELECT id, path, name, hidden, first_commit FROM repos ORDER BY position, rowid")
        .map_err(|e| RepoError::ReadRegistry { e: e.to_string() })?;
    let v = stmt
        .query_map([], |r| {
            Ok(RepoRow { id: r.get(0)?, path: r.get(1)?, name: r.get(2)?, hidden: r.get::<_, i64>(3)? != 0, first_commit: r.get(4)? })
        })
        .map_err(|e| RepoError::ReadRegistry { e: e.to_string() })?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| RepoError::ReadRegistry { e: e.to_string() })?;
    Ok(v)
}

fn list_of(conn: &Connection) -> Result<RepoList, RepoError> {
    Ok(RepoList { repos: rows(conn)?, limit: limit(), warnings: Vec::new() })
}

fn tx(conn: &Connection) -> Result<Transaction<'_>, RepoError> {
    Transaction::new_unchecked(conn, TransactionBehavior::Immediate).map_err(|e| RepoError::UpdateRegistry { e: e.to_string() })
}

fn new_id() -> String {
    static N: AtomicU64 = AtomicU64::new(0);
    let ms = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis()).unwrap_or(0);
    format!("repo_{ms}_{}", N.fetch_add(1, Ordering::Relaxed))
}

fn clean_name(name: Option<&str>) -> Option<String> {
    name.map(str::trim).filter(|s| !s.is_empty()).map(str::to_string)
}

fn min_position(conn: &Connection) -> Result<i64, RepoError> {
    conn.query_row("SELECT COALESCE(MIN(position), 0) FROM repos", [], |r| r.get(0)).map_err(|e| RepoError::ReadRegistry { e: e.to_string() })
}

fn insert(conn: &Connection, id: &str, root: &str, name: Option<&str>, hidden: bool, first_commit: Option<&str>, position: i64) -> Result<(), RepoError> {
    conn.execute(
        "INSERT INTO repos (id, path, name, hidden, first_commit, position) VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![id, root, name, hidden as i64, first_commit, position],
    )
    .map_err(|e| RepoError::SaveRegistry { e: e.to_string() })?;
    Ok(())
}

fn find_id<'a>(rows: &'a [RepoRow], id: &str) -> Result<&'a RepoRow, RepoError> {
    rows.iter().find(|r| r.id == id).ok_or_else(|| RepoError::RegistryNotFound)
}

/// この行に結びつく履歴のパス（`reviews.repo`）。
struct History {
    /// 行のパスに加えて、同じ最初のコミットを持つ別のパス（クローン・ワークツリー）で実行した履歴。
    /// 別の行として登録されているパスは、その行のものなので除く。
    keys: Vec<String>,
    /// どの登録のものか、決められない履歴のパス。フォルダが無くなっていて、最初のコミットを調べられない。
    /// このリポジトリのものかもしれないが、分からないので、数えも消しもしない（呼び出し側が、あることを伝える）。
    unattributed: Vec<String>,
}

/// `paths` のうち、まだ調べていないものの最初のコミットを、並行して調べて、`known` に入れる。
fn fill_first_commits(known: &mut Known, paths: &[String]) -> Result<(), RepoError> {
    let missing: Vec<String> = paths.iter().filter(|p| !known.first.contains_key(*p)).cloned().collect();
    for (p, found) in missing.iter().zip(first_commits(&missing)?) {
        known.first.insert(p.clone(), found);
    }
    Ok(())
}

/// 履歴の帰属で、調べ済みのもの: 最初のコミット（パス → 結果）と、`.git`。
#[derive(Debug, Default, Clone)]
struct Known {
    first: HashMap<String, Option<String>>,
    dirs: GitDirs,
}

/// 最初のコミットを調べられない（git の失敗）ときは、エラー。何も変えずに止める。
/// `known` は、調べ済みの最初のコミット（パス → 結果）。ここに無いものだけ、`git` で調べて足す。
/// 書き込みのロックの中で `git` を待たせないよう、呼び出し側は、先にロックの外で一度呼んで、`known` を温めておく。
fn history_of(conn: &Connection, all: &[RepoRow], row: &RepoRow, known: &mut Known) -> Result<History, RepoError> {
    let mut h = History { keys: vec![row.path.clone()], unattributed: Vec::new() };
    let mut stmt = conn.prepare("SELECT DISTINCT repo FROM reviews").map_err(|e| RepoError::ReadHistoryPaths { e: e.to_string() })?;
    let repos = stmt
        .query_map([], |r| r.get::<_, String>(0))
        .map_err(|e| RepoError::ReadHistoryPaths { e: e.to_string() })?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| RepoError::ReadHistoryPaths { e: e.to_string() })?;
    // フォルダが無いものは、git を起動せずに「決められない」とする。残りを、並行して調べる
    let mut candidates: Vec<String> = Vec::new();
    for repo in repos {
        if h.keys.contains(&repo) || all.iter().any(|r| same_dir(&r.path, &repo)) {
            continue; // この行のパス、または別の行のパス
        }
        if Path::new(&repo).is_dir() {
            candidates.push(repo);
        } else {
            h.unattributed.push(repo);
        }
    }
    // この行の最初のコミット。行に無ければ（取り込みのとき調べられなかった、など）、いま調べる。調べられなければ、エラー
    let fc = match &row.first_commit {
        Some(f) => Some(f.clone()),
        None if Path::new(&row.path).is_dir() => {
            fill_first_commits(known, std::slice::from_ref(&row.path))?;
            known.first.get(&row.path).cloned().flatten()
        }
        None => None,
    };
    match fc {
        Some(fc) => {
            fill_first_commits(known, &candidates)?;
            let mut same_first: Vec<String> = Vec::new();
            for repo in &candidates {
                match known.first.get(repo).and_then(|f| f.as_deref()) {
                    Some(x) if x == fc => same_first.push(repo.clone()),
                    Some(_) => {} // 別のリポジトリのもの
                    None => h.unattributed.push(repo.clone()), // フォルダはあるが、リポジトリではなくなった
                }
            }
            // 最初のコミットが同じでも、クローン・フォークは別のリポジトリ（履歴を混ぜない）。
            // この行の `.git` は 1 回だけ、候補の分は並行して調べる。調べられなければ、エラー（「別」とも「同じ」とも決めない）
            if !same_first.is_empty() {
                let mut paths = same_first.clone();
                paths.push(row.path.clone());
                known.dirs.warm(&paths)?;
                let registered = known.dirs.get(&row.path)?;
                for repo in same_first {
                    if same_repo(&registered, &known.dirs.get(&repo)?) {
                        h.keys.push(repo);
                    }
                }
            }
        }
        // この行の最初のコミットが分からないので、フォルダのあるパスも、どの登録のものか決められない。触らず、あることを伝える
        None => h.unattributed.extend(candidates),
    }
    Ok(h)
}

/// 書き込みのロックを取る前に、履歴の帰属に要る `git` の確認を済ませる（結果は `known` に残る）。
fn warm_history(conn: &Connection, id: &str) -> Result<Known, RepoError> {
    let mut known = Known::default();
    let all = rows(conn)?;
    let row = find_id(&all, id)?;
    history_of(conn, &all, row, &mut known)?;
    Ok(known)
}

/// 履歴のパスの一覧の、レビューの件数の合計。
fn review_total(conn: &Connection, keys: &[String]) -> Result<usize, RepoError> {
    let mut n = 0;
    for k in keys {
        n += repodata::review_count(conn, k)?;
    }
    Ok(n)
}

// ── 操作 ─────────────────────────────────────────────────────────────────

#[cfg(test)]
pub fn list(dir: &Path) -> Result<RepoList, RepoError> {
    list_of(&db::open(dir)?)
}

/// 追加する。同じリポジトリが（解除済みを含めて）すでにあれば、新しい行は作らず、復元して先頭に出す。
/// 名前は、渡されたときだけ更新する（渡されなければ、付けておいた名前を残す。消すのは `rename`）。
/// 新しい行が要るとき、上限に達していれば、何も変えずに `limit_reached` を返す。
#[cfg(test)]
pub fn add(dir: &Path, path: &str, name: Option<&str>) -> Result<AddOutcome, RepoError> {
    add_with(dir, path, name, false)
}

/// `confirm_move` が偽のとき、登録のフォルダが無く、選んだフォルダと同じ最初のコミットだったら、何も変えずに `move_from` を返す
/// （登録と履歴の付け替えは、移動したと確認できたときだけ）。真なら、付け替える。
pub fn add_with(dir: &Path, path: &str, name: Option<&str>, confirm_move: bool) -> Result<AddOutcome, RepoError> {
    add_at(dir, path, name, confirm_move, limit())
}

/// `add_with` の本体。上限を引数で受ける（試験で、上限ありの動きを確かめるため）。
fn add_at(dir: &Path, path: &str, name: Option<&str>, confirm_move: bool, limit: Option<usize>) -> Result<AddOutcome, RepoError> {
    if path.trim().is_empty() {
        return Err(RepoError::PathEmpty);
    }
    let ident = identify(path).map_err(|e| RepoError::NotChanged(Box::new(RepoError::from(e))))?;
    let name = clean_name(name);
    let conn = db::open(dir)?;
    let not_changed = |e: RepoError| RepoError::NotChanged(Box::new(RepoError::from(e)));
    let is_file = Path::new(&ident.root).is_file();
    // `.git` の確認は、書き込みのロックを取る前に済ませる（ファイル登録時はスキップ）
    let mut dirs = GitDirs::default();
    if !is_file {
        warm_find(&conn, &ident.root, ident.first_commit.as_deref(), &mut dirs).map_err(not_changed)?;
    }
    let t = tx(&conn)?;
    let all = rows(&t)?;
    let front = min_position(&t)? - 1;
    let (result_path, already_at);
    let matched_row = if is_file {
        all.iter().find(|r| same_dir(&r.path, &ident.root))
    } else {
        find(&all, &ident.root, ident.first_commit.as_deref(), &mut dirs).map_err(not_changed)?
    };
    if let Some(row) = matched_row {
        // 旧パスのフォルダ/ファイルが無い（移動した）なら、登録を新しい根へ移す。履歴も、新しいパスへ付け替える（結びつきを切らない）。
        let moved = if is_file {
            !Path::new(&row.path).is_file() && !same_dir(&row.path, &ident.root)
        } else {
            !Path::new(&row.path).is_dir() && !same_dir(&row.path, &ident.root)
        };
        if moved && !confirm_move {
            // 外付けドライブの未接続などで、見えないだけかもしれない。確認が取れるまで、何も変えない（tx は、確定せずに捨てる）
            return Ok(AddOutcome { list: RepoList { repos: all.clone(), limit, warnings: Vec::new() }, path: None, limit_reached: false, already_at: None, move_from: Some(row.path.clone()) });
        }
        if moved {
            // 新しい根のパスを持つ別の行があるときは、付け替えない（同じパスの行が 2 つになる）。通常は、パスの一致が先に選ばれるので、起きない
            let clash: i64 = t
                .query_row("SELECT COUNT(*) FROM repos WHERE path = ?2 AND id <> ?1", params![row.id, ident.root], |r| r.get(0))
                .map_err(|e| RepoError::VerifyRegistry { e: e.to_string() })?;
            if clash > 0 {
                return Err(RepoError::DuplicatePath { root: ident.root.clone() });
            }
            t.execute("UPDATE reviews SET repo = ?2 WHERE repo = ?1", params![row.path, ident.root]).map_err(|e| RepoError::RepointHistory { e: e.to_string() })?;
            t.execute("UPDATE repos SET path = ?2 WHERE id = ?1", params![row.id, ident.root]).map_err(|e| RepoError::UpdateRegistryPath { e: e.to_string() })?;
        }
        t.execute(
            "UPDATE repos SET name = COALESCE(?2, name), hidden = 0, position = ?3, first_commit = COALESCE(first_commit, ?4) WHERE id = ?1",
            params![row.id, name, front, ident.first_commit],
        )
        .map_err(|e| RepoError::UpdateRegistry { e: e.to_string() })?;
        result_path = Some(if moved { ident.root.clone() } else { row.path.clone() });
        already_at = (!moved && !same_dir(&row.path, &ident.root)).then(|| row.path.clone());
    } else if limit.is_some_and(|n| all.len() >= n) {
        return Ok(AddOutcome { list: RepoList { repos: all, limit, warnings: Vec::new() }, path: None, limit_reached: true, already_at: None, move_from: None });
    } else {
        insert(&t, &new_id(), &ident.root, name.as_deref(), false, ident.first_commit.as_deref(), front)?;
        result_path = Some(ident.root.clone());
        already_at = None;
    }
    t.commit().map_err(|e| RepoError::CommitRegistry { e: e.to_string() })?;
    bump_generation();
    Ok(AddOutcome { list: RepoList { repos: rows(&conn)?, limit, warnings: Vec::new() }, path: result_path, limit_reached: false, already_at, move_from: None })
}

pub fn rename(dir: &Path, id: &str, name: Option<&str>) -> Result<RepoList, RepoError> {
    let conn = db::open(dir)?;
    find_id(&rows(&conn)?, id)?;
    conn.execute("UPDATE repos SET name = ?2 WHERE id = ?1", params![id, clean_name(name)]).map_err(|e| RepoError::SaveName { e: e.to_string() })?;
    list_of(&conn)
}

/// 解除済みを、復元する。先頭に出す。行は増えない。
pub fn restore(dir: &Path, id: &str) -> Result<RepoList, RepoError> {
    let conn = db::open(dir)?;
    let t = tx(&conn)?;
    find_id(&rows(&t)?, id)?;
    let front = min_position(&t)? - 1;
    t.execute("UPDATE repos SET hidden = 0, position = ?2 WHERE id = ?1", params![id, front]).map_err(|e| RepoError::RestoreFailed { e: e.to_string() })?;
    t.commit().map_err(|e| RepoError::CommitRegistry { e: e.to_string() })?;
    bump_generation();
    list_of(&conn)
}

/// 一覧の中で、上（-1）か下（+1）へ。見えているものの中で動かす（非表示は飛ばす）。端では動かさない。
pub fn move_row(dir: &Path, id: &str, delta: i32) -> Result<RepoList, RepoError> {
    let conn = db::open(dir)?;
    let t = tx(&conn)?;
    let all = rows(&t)?;
    let visible: Vec<&RepoRow> = all.iter().filter(|r| !r.hidden).collect();
    if let Some(i) = visible.iter().position(|r| r.id == id) {
        let j = i as i64 + if delta < 0 { -1 } else { 1 };
        if j >= 0 && (j as usize) < visible.len() {
            // 入れ替える 2 行の位置だけを交換する（間にある解除済みの行の順序は、変わらない）
            let other = visible[j as usize].id.as_str();
            let position_of = |rid: &str| t.query_row("SELECT position FROM repos WHERE id = ?1", [rid], |r| r.get::<_, i64>(0)).map_err(|e| RepoError::ReadPosition { e: e.to_string() });
            let (pa, pb) = (position_of(id)?, position_of(other)?);
            let set = |rid: &str, pos: i64| t.execute("UPDATE repos SET position = ?2 WHERE id = ?1", params![rid, pos]).map_err(|e| RepoError::ReorderFailed { e: e.to_string() });
            if pa != pb {
                set(id, pb)?;
                set(other, pa)?;
            } else {
                // 位置が重なっているとき（交換しても動かない）だけ、全体を振り直す
                let mut order: Vec<&str> = all.iter().map(|r| r.id.as_str()).collect();
                let a = order.iter().position(|x| *x == id).unwrap_or(0);
                let b = order.iter().position(|x| *x == other).unwrap_or(0);
                order.swap(a, b);
                for (pos, rid) in order.iter().enumerate() {
                    set(rid, pos as i64)?;
                }
            }
        }
    }
    t.commit().map_err(|e| RepoError::CommitRegistry { e: e.to_string() })?;
    list_of(&conn)
}

/// 解除する。履歴が 1 件もなければ行ごと消す（枠が戻る）。あれば非表示にするだけ（枠は使い続ける）。
/// 履歴の件数を数えられないときは、何も変えずにエラー（データがあるかもしれないものを、消さない）。
pub fn unlink(dir: &Path, id: &str) -> Result<UnlinkOutcome, RepoError> {
    let conn = db::open(dir)?;
    let mut known = warm_history(&conn, id)?; // git は、書き込みのロックの外で
    let t = tx(&conn)?;
    let all = rows(&t)?;
    let row = find_id(&all, id)?;
    let history = history_of(&t, &all, row, &mut known)?;
    let removed = review_total(&t, &history.keys)? == 0;
    let unattributed_reviews = review_total(&t, &history.unattributed)?;
    if removed {
        t.execute("DELETE FROM repos WHERE id = ?1", params![id]).map_err(|e| RepoError::DeleteRegistry { e: e.to_string() })?;
    } else {
        t.execute("UPDATE repos SET hidden = 1 WHERE id = ?1", params![id]).map_err(|e| RepoError::UnlinkFailed { e: e.to_string() })?;
    }
    t.commit().map_err(|e| RepoError::CommitRegistry { e: e.to_string() })?;
    bump_generation();
    Ok(UnlinkOutcome { list: list_of(&conn)?, removed, unattributed_reviews })
}

/// 「データを削除して、枠を空ける」: データ（履歴・仕分け・メモ・報告）と行を、1 つのトランザクションで消す。**元に戻せない。**
/// 戻り値の最後は、フォルダが無くなっていて、どの登録のものか決められない履歴の件数（消していない）。
pub fn delete_data(dir: &Path, id: &str) -> Result<(repodata::RepoData, RepoList, usize), RepoError> {
    let conn = db::open(dir)?;
    let mut known = warm_history(&conn, id)?; // git は、書き込みのロックの外で
    let t = tx(&conn)?;
    let all = rows(&t)?;
    let row = find_id(&all, id)?;
    let mut removed = repodata::RepoData::default();
    let history = history_of(&t, &all, row, &mut known)?;
    for key in &history.keys {
        removed.add(&repodata::delete_in(&t, key)?);
    }
    let unattributed_reviews = review_total(&t, &history.unattributed)?;
    t.execute("DELETE FROM repos WHERE id = ?1", params![id]).map_err(|e| RepoError::DeleteRegistry { e: e.to_string() })?;
    t.commit().map_err(|e| RepoError::CommitDelete { e: e.to_string() })?;
    bump_generation();
    Ok((removed, list_of(&conn)?, unattributed_reviews))
}

/// 取り込み済みか。「行が無い」だけを未取り込みとする。DB の不調などは、エラーにする（再取り込みで、解除した行を戻さない）。
fn import_done(conn: &Connection) -> Result<bool, RepoError> {
    match conn.query_row("SELECT 1 FROM meta WHERE key = ?1", [IMPORTED_FLAG], |_| Ok(())) {
        Ok(()) => Ok(true),
        Err(rusqlite::Error::QueryReturnedNoRows) => Ok(false),
        Err(e) => Err(RepoError::ReadImportMark { e: e.to_string() }),
    }
}

/// 以前の版（`localStorage`）の登録を、初回だけ取り込む。**上限は見ない**（すでにある登録は、すべて取り込む。超過は追加だけを止める）。
/// 同じリポジトリが複数の行になっていたら、1 行にまとめる（片方が使用中なら、使用中）。取り込み済みなら、一覧を返すだけ。
pub fn import_legacy(dir: &Path, legacy: &[LegacyRepo]) -> Result<RepoList, RepoError> {
    let conn = db::open(dir)?;
    // git を使う確認は、書き込みのロックを取る前に済ませる（ロック中に、仕分けなどの書き込みを待たせない）
    let mut idents: Vec<Option<Result<Ident, RepoError>>> = if import_done(&conn)? {
        Vec::new()
    } else {
        legacy.iter().map(|l| (!l.path.trim().is_empty()).then(|| identify(&l.path))).collect()
    };
    let t = tx(&conn)?;
    let done = import_done(&t)?;
    let mut warnings: Vec<String> = Vec::new();
    let mut dirs = GitDirs::default();
    if !done {
        let mut all = rows(&t)?;
        for (i, l) in legacy.iter().enumerate() {
            if l.path.trim().is_empty() {
                continue;
            }
            // 取り込みは止めない（1 件の不調で、すべての登録を取り込めなくしない）。最初のコミットを調べられなければ、パスだけで登録し、
            // 失敗を呼び出し側に伝える。最初のコミットは、あとで埋める（`backfill_first_commits`）
            // （ロックを取るまでの間に、取り込み済みでなくなった、というまれな場合は、ここで調べる）
            let found = idents.get_mut(i).and_then(Option::take).unwrap_or_else(|| identify(&l.path));
            let ident = match found {
                Ok(i) => i,
                Err(e) => {
                    warnings.push(format!("{}: {}", l.path.trim(), e.localized()));
                    Ident { root: root_of(&l.path), first_commit: None }
                }
            };
            let hidden = l.hidden.unwrap_or(false);
            // `.git` を調べられなければ、取り込みは止めず、別のリポジトリとして登録して、失敗を伝える（最初のコミットの失敗と同じ）
            let existing = match find(&all, &ident.root, ident.first_commit.as_deref(), &mut dirs) {
                Ok(e) => e,
                Err(e) => {
                    warnings.push(format!("{}: {}", l.path.trim(), e.localized()));
                    None
                }
            };
            if let Some(existing) = existing {
                if existing.hidden && !hidden {
                    t.execute("UPDATE repos SET hidden = 0 WHERE id = ?1", params![existing.id]).map_err(|e| RepoError::ImportFailed { e: e.to_string() })?;
                }
                continue;
            }
            let id = match &l.id {
                Some(id) if !id.is_empty() && !all.iter().any(|r| &r.id == id) => id.clone(),
                _ => new_id(),
            };
            let name = clean_name(l.name.as_deref());
            insert(&t, &id, &ident.root, name.as_deref(), hidden, ident.first_commit.as_deref(), i as i64)?;
            // 全行を読み直さず、いま足した行を手元の一覧に足す（次の重複の判定に使う）
            all.push(RepoRow { id, path: ident.root, name, hidden, first_commit: ident.first_commit });
        }
        t.execute("INSERT OR IGNORE INTO meta (key, value) VALUES (?1, '1')", [IMPORTED_FLAG]).map_err(|e| RepoError::WriteImportMark { e: e.to_string() })?;
    }
    t.commit().map_err(|e| RepoError::CommitRegistry { e: e.to_string() })?;
    backfill_first_commits(&conn)?; // git は、書き込みのロックの外で（1 行ずつ、短い書き込み）
    bump_generation();
    let mut l = list_of(&conn)?;
    l.warnings = warnings;
    Ok(l)
}

/// 最初のコミットが無い行（取り込みのとき調べられなかった・コミットが無かった、など）を、いま調べて埋める。
/// 調べられなかったものは、そのまま（次に開いたとき、また調べる）。失敗は、止めない。
/// 呼び出し側は、書き込みのロックを持っていないこと（`git` を待つので）。書き込みは、1 行ずつ。
fn backfill_first_commits(conn: &Connection) -> Result<(), RepoError> {
    for row in rows(conn)?.iter().filter(|r| r.first_commit.is_none() && Path::new(&r.path).is_dir()) {
        if let Ok(Some(fc)) = snapshot::first_commit(&row.path) {
            conn.execute("UPDATE repos SET first_commit = ?2 WHERE id = ?1 AND first_commit IS NULL", params![row.id, fc]).map_err(|e| RepoError::WriteFirstCommit { e: e.to_string() })?;
        }
    }
    Ok(())
}

/// 実行の入口で呼ぶ。登録していない（または解除した）リポジトリは、断る。
/// 登録は、根のパス → 最初のコミットで見分けるので、サブディレクトリ・シンボリックリンク・ワークツリーでも通る。
pub fn require_registered(dir: &Path, repo: &str) -> Result<(), RepoError> {
    let key: AllowedKey = (dir.to_path_buf(), repo.to_string());
    let generation = GENERATION.load(Ordering::SeqCst);
    // 登録のパスと一致しない入口を、通した記憶（登録が変わるか、一定時間たつまで）。git と DB を、毎回使わない
    if allowed().lock().ok().and_then(|m| m.get(&key).copied()).is_some_and(|(g, at)| g == generation && at.elapsed() < ALLOWED_TTL) {
        return Ok(());
    }
    let result = check_registered(dir, repo);
    if result.is_ok() {
        if let Ok(mut m) = allowed().lock() {
            if m.len() > 256 {
                m.clear();
            }
            m.insert(key, (generation, Instant::now()));
        }
    }
    result
}

fn check_registered(dir: &Path, repo: &str) -> Result<(), RepoError> {
    let conn = db::open(dir)?;
    let all = rows(&conn)?;
    // 同じリポジトリの行が、解除済みと使用中の 2 つになることがある（最初のコミットが未取得のまま別の行になった、など）。
    // 使用中の行が 1 つでもあれば、通す。解除済みの行しか無いときだけ、「解除されています」
    let mut matches: Vec<&RepoRow> = all.iter().filter(|r| r.path == repo).collect(); // 画面が渡すのは、登録のパス。git を起動しない
    let root = if matches.iter().any(|r| !r.hidden) { None } else { Some(root_of(repo)) };
    if let Some(root) = &root {
        for r in all.iter().filter(|r| same_dir(&r.path, root)) {
            if !matches.iter().any(|m| m.id == r.id) {
                matches.push(r);
            }
        }
        if !matches.iter().any(|r| !r.hidden) {
            let fc = snapshot::first_commit(root)
                .map_err(|e| RepoError::Unverified(Box::new(RepoError::from(e))))?;
            if let Some(fc) = fc {
                // 最初のコミットが同じでも、クローン・フォークは別のリポジトリ。`.git` を調べられなければ、「未登録」にせず、エラー
                let candidates: Vec<&RepoRow> = all.iter().filter(|r| r.first_commit.as_deref() == Some(fc.as_str())).collect();
                if !candidates.is_empty() {
                    let unverified = |e: RepoError| RepoError::Unverified(Box::new(RepoError::from(e)));
                    let mut dirs = GitDirs::default();
                    let mut paths: Vec<String> = candidates.iter().map(|r| r.path.clone()).collect();
                    paths.push(root.clone());
                    dirs.warm(&paths).map_err(unverified)?;
                    let other = dirs.get(root).map_err(unverified)?;
                    for r in candidates {
                        if same_repo(&dirs.get(&r.path).map_err(unverified)?, &other) && !matches.iter().any(|m| m.id == r.id) {
                            matches.push(r);
                        }
                    }
                }
            }
        }
    }
    if matches.iter().any(|r| !r.hidden) {
        Ok(())
    } else if !matches.is_empty() {
        Err(RepoError::Unlinked { repo: repo.to_string() })
    } else {
        Err(RepoError::Unregistered { repo: repo.to_string() })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use std::process::Command;

    fn scratch(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("mrcr-repos-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn git(dir: &Path, args: &[&str]) {
        let ok = Command::new("git")
            .arg("-C")
            .arg(dir)
            .args(["-c", "user.name=t", "-c", "user.email=t@example.com", "-c", "commit.gpgsign=false"])
            .args(args)
            .status()
            .unwrap()
            .success();
        assert!(ok, "git {args:?}");
    }

    /// 架空のリポジトリ（コミット 1 つ）。`seed` を変えると、最初のコミットが変わる（別のリポジトリになる）。
    fn repo(base: &Path, name: &str, seed: &str) -> String {
        let d = base.join(name);
        std::fs::create_dir_all(&d).unwrap();
        git(&d, &["init", "-q", "-b", "main"]);
        std::fs::write(d.join("a.txt"), seed).unwrap();
        git(&d, &["add", "."]);
        git(&d, &["commit", "-q", "-m", seed]);
        d.to_str().unwrap().to_string()
    }

    fn add_review(dir: &Path, repo: &str) {
        let conn = db::open(dir).unwrap();
        conn.execute(
            "INSERT INTO reviews (id, created_at, repo, recipe_id, recipe_title, provider_id, provider_label, model, ok, findings_count, verified_count, duration_ms, record) \
             VALUES (?1, 1, ?2, 'bugs', 'b', 'mock', 'm', 'mock', 1, 0, 0, 1, '{}')",
            params![format!("r-{repo}"), repodata::repo_key(repo)],
        )
        .unwrap();
    }

    fn paths(l: &RepoList) -> Vec<String> {
        l.repos.iter().map(|r| r.path.clone()).collect()
    }

    #[test]
    fn re_adding_a_hidden_repo_restores_it_without_a_new_row_and_the_same_path_never_grows_the_count() {
        let d = scratch("readd");
        let base = scratch("readd-repos");
        let p = repo(&base, "r", "s");
        add(&d, &p, Some("A")).unwrap();
        let id = list(&d).unwrap().repos[0].id.clone();
        add_review(&d, &p);
        unlink(&d, &id).unwrap();
        let o = add(&d, &format!("{p}/"), Some("B")).unwrap(); // 末尾の / があっても同じ
        assert_eq!(o.list.repos.len(), 1);
        let r = &o.list.repos[0];
        assert!(!r.hidden && r.name.as_deref() == Some("B") && r.id == id, "復元され、名前が更新される");
        add(&d, &p, None).unwrap();
        assert_eq!(list(&d).unwrap().repos.len(), 1);
        let _ = std::fs::remove_dir_all(&d);
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn symlink_subdirectory_and_worktree_count_as_the_same_repo() {
        let d = scratch("same");
        let base = scratch("same-repos");
        let p = repo(&base, "orig", "s");
        add(&d, &p, None).unwrap();
        // シンボリックリンク
        let link = base.join("link");
        std::os::unix::fs::symlink(&p, &link).unwrap();
        // サブディレクトリ
        std::fs::create_dir_all(Path::new(&p).join("sub")).unwrap();
        // ワークツリー（`.git` を共有する）
        let wt = base.join("wt");
        git(Path::new(&p), &["worktree", "add", "-q", wt.to_str().unwrap(), "-b", "wt"]);
        for same in [link.to_str().unwrap().to_string(), format!("{p}/sub"), wt.to_str().unwrap().to_string()] {
            let o = add(&d, &same, None).unwrap();
            assert!(!o.limit_reached);
            assert_eq!(o.list.repos.len(), 1, "{same} は、同じリポジトリ");
            assert!(require_registered(&d, &same).is_ok(), "{same}");
        }
        let _ = std::fs::remove_dir_all(&d);
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn a_moved_folder_updates_the_registration_and_keeps_its_history_while_a_worktree_keeps_the_original_row() {
        let d = scratch("moved");
        let base = scratch("moved-repos");
        let old = repo(&base, "old", "s");
        add(&d, &old, Some("名前")).unwrap();
        add_review(&d, &old);
        let old_root = root_of(&old); // 登録されるのは、git が返す正規のパス（/var は /private/var になる）
        let moved = base.join("moved");
        std::fs::rename(&old, &moved).unwrap();
        let new_root = root_of(moved.to_str().unwrap());
        // 確認が取れるまでは、何も変えない（外付けドライブの未接続かもしれない）
        let ask = add(&d, moved.to_str().unwrap(), None).unwrap();
        assert_eq!((ask.path.as_deref(), ask.move_from.as_deref()), (None, Some(old_root.as_str())));
        assert_eq!(ask.list.repos[0].path, old_root, "登録は、そのまま");
        let conn = db::open(&d).unwrap();
        let still: i64 = conn.query_row("SELECT COUNT(*) FROM reviews WHERE repo = ?1", [&old_root], |r| r.get(0)).unwrap();
        assert_eq!(still, 1, "履歴も、そのまま");
        drop(conn);
        assert!(require_registered(&d, &old_root).is_ok(), "確認前は、登録のパスのまま使える");
        // 移動したと確認できたら、付け替える
        let o = add_with(&d, moved.to_str().unwrap(), None, true).unwrap();
        assert_eq!(o.list.repos.len(), 1, "行は増えない");
        assert_eq!((o.path.as_deref(), o.already_at.as_deref()), (Some(new_root.as_str()), None), "新しい場所を選べる");
        assert_eq!(o.list.repos[0].path, new_root, "登録のパスが、新しい根になる");
        assert!(Path::new(&o.list.repos[0].path).is_dir());
        let conn = db::open(&d).unwrap();
        let kept: i64 = conn.query_row("SELECT COUNT(*) FROM reviews WHERE repo = ?1", [&new_root], |r| r.get(0)).unwrap();
        assert_eq!(kept, 1, "履歴も、新しいパスへ付け替わる");
        drop(conn);
        assert!(require_registered(&d, &new_root).is_ok());
        assert!(!unlink(&d, &o.list.repos[0].id).unwrap().removed, "付け替えた履歴が数えられる");

        // ワークツリー: 元のフォルダが残っていて `.git` を共有するので、行は変えず、登録済みの場所を伝える
        let wt = base.join("wt");
        git(Path::new(&new_root), &["worktree", "add", "-q", wt.to_str().unwrap(), "-b", "wt"]);
        let o = add(&d, wt.to_str().unwrap(), None).unwrap();
        assert_eq!((o.path.as_deref(), o.already_at.as_deref()), (Some(new_root.as_str()), Some(new_root.as_str())));
        assert_eq!(o.list.repos.len(), 1);
        assert_eq!(o.list.repos[0].path, new_root);
        let _ = std::fs::remove_dir_all(&d);
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn moving_swaps_only_two_rows_and_still_works_when_positions_overlap() {
        let d = scratch("swap");
        let base = scratch("swap-repos");
        let ps: Vec<String> = ["a", "b", "c"].iter().map(|n| repo(&base, n, n)).collect();
        for p in &ps {
            add(&d, p, None).unwrap();
        }
        // 新しいものが先頭: c, b, a。間に解除済みの行があっても、見えている順で動く
        let l = list(&d).unwrap();
        let (id_c, id_b, id_a) = (l.repos[0].id.clone(), l.repos[1].id.clone(), l.repos[2].id.clone());
        add_review(&d, &ps[1]);
        unlink(&d, &id_b).unwrap(); // b を解除（履歴があるので、非表示で残る）
        let l = move_row(&d, &id_c, 1).unwrap();
        let order: Vec<&str> = l.repos.iter().map(|r| r.id.as_str()).collect();
        assert_eq!(order, [id_a.as_str(), id_b.as_str(), id_c.as_str()], "c が a の下へ。解除済みの b は、2 つの間に、元の位置のまま");
        let shown: Vec<&str> = l.repos.iter().filter(|r| !r.hidden).map(|r| r.id.as_str()).collect();
        assert_eq!(shown, [id_a.as_str(), id_c.as_str()]);
        let conn = db::open(&d).unwrap();
        // 位置がすべて重なっていても、入れ替わる
        conn.execute("UPDATE repos SET position = 0", []).unwrap();
        drop(conn);
        let before: Vec<String> = list(&d).unwrap().repos.iter().filter(|r| !r.hidden).map(|r| r.id.clone()).collect();
        let l = move_row(&d, &before[0], 1).unwrap();
        let after: Vec<String> = l.repos.iter().filter(|r| !r.hidden).map(|r| r.id.clone()).collect();
        assert_eq!(after, [before[1].clone(), before[0].clone()]);
        let _ = std::fs::remove_dir_all(&d);
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn history_made_in_a_worktree_counts_for_unlinking_and_is_deleted_with_the_row() {
        let d = scratch("clonehist");
        let base = scratch("clonehist-repos");
        let p = repo(&base, "orig", "s");
        let other = repo(&base, "other", "so");
        add(&d, &p, None).unwrap();
        add(&d, &other, None).unwrap();
        let clone = base.join("wt");
        git(Path::new(&p), &["worktree", "add", "-q", clone.to_str().unwrap(), "-b", "wt"]);
        add_review(&d, clone.to_str().unwrap()); // 履歴は、ワークツリーのパスにだけある
        add_review(&d, &other);
        let ids = |l: &RepoList, path: &str| l.repos.iter().find(|r| same_dir(&r.path, path)).unwrap().id.clone();
        let l = list(&d).unwrap();
        let (id_p, id_other) = (ids(&l, &p), ids(&l, &other));

        let u = unlink(&d, &id_p).unwrap();
        assert!(!u.removed, "ワークツリーの履歴があるので、行ごとは消えず、枠も戻らない");
        assert!(u.list.repos.iter().find(|r| r.id == id_p).unwrap().hidden);

        let (removed, l, _) = delete_data(&d, &id_p).unwrap();
        assert_eq!(removed.reviews, 1, "ワークツリーの履歴も、消す対象");
        assert_eq!(l.repos.len(), 1);
        let conn = db::open(&d).unwrap();
        let left: Vec<String> = conn.prepare("SELECT repo FROM reviews").unwrap().query_map([], |r| r.get(0)).unwrap().flatten().collect();
        assert_eq!(left, [repodata::repo_key(&other)], "孤児が残らない。別の行の履歴は、そのまま");
        assert!(l.repos.iter().any(|r| r.id == id_other));
        let _ = std::fs::remove_dir_all(&d);
        let _ = std::fs::remove_dir_all(&base);
    }

    /// `src` と `.git` を共有する別のフォルダ（ワークツリー）。同じリポジトリの、別の場所。
    fn linked(src: &str, dest: &Path) {
        let branch = format!("wt-{}", dest.file_name().unwrap().to_string_lossy());
        git(Path::new(src), &["worktree", "add", "-q", dest.to_str().unwrap(), "-b", &branch]);
    }

    /// 最初のコミットが同じ別のリポジトリ（フォーク）。履歴を引き継いだ別フォルダにする（`git clone` のあと、別の履歴を足す）。
    fn fork_of(base: &Path, src: &str, name: &str) -> String {
        let d = base.join(name);
        assert!(Command::new("git").args(["clone", "-q", src, d.to_str().unwrap()]).status().unwrap().success());
        std::fs::write(d.join("pro.txt"), name).unwrap();
        git(&d, &["add", "."]);
        git(&d, &["commit", "-q", "-m", name]);
        d.to_str().unwrap().to_string()
    }

    #[test]
    fn a_fork_with_the_same_first_commit_is_a_separate_repo_with_its_own_row_and_history() {
        let d = scratch("fork");
        let base = scratch("fork-repos");
        let up = repo(&base, "up", "s");
        let fork = fork_of(&base, &up, "fork");
        assert_eq!(snapshot::first_commit(&up).unwrap(), snapshot::first_commit(&fork).unwrap(), "前提: 最初のコミットは同じ");
        add(&d, &up, None).unwrap();
        // 追加: 別の行になる（「すでに登録されています」にならない）
        let o = add(&d, &fork, None).unwrap();
        assert!(!o.limit_reached);
        assert_eq!((o.path.as_deref(), o.already_at.as_deref()), (Some(root_of(&fork).as_str()), None));
        assert_eq!(o.list.repos.len(), 2, "フォークは、別の行");
        assert!(require_registered(&d, &fork).is_ok());
        // 履歴: 混ざらない
        add_review(&d, &fork);
        let l = list(&d).unwrap();
        let up_row = l.repos.iter().find(|r| same_dir(&r.path, &up)).unwrap();
        let fork_row = l.repos.iter().find(|r| same_dir(&r.path, &fork)).unwrap();
        assert!(unlink(&d, &up_row.id).unwrap().removed, "フォークの履歴は、元の行に数えない（履歴が無いので、行ごと消える）");
        assert!(!unlink(&d, &fork_row.id).unwrap().removed, "フォークの履歴は、フォークの行に付く");
        let _ = std::fs::remove_dir_all(&d);
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn when_the_registered_folder_is_gone_a_fork_is_asked_about_as_a_possible_move_and_a_full_list_still_refuses_a_fork() {
        // 登録のフォルダが無い間は、最初のコミットが同じなら移動の疑い（従来どおり確認）
        let d = scratch("forkmove");
        let base = scratch("forkmove-repos");
        let up = repo(&base, "up", "s");
        let fork = fork_of(&base, &up, "fork");
        add(&d, &up, None).unwrap();
        std::fs::rename(&up, base.join("up-gone")).unwrap();
        let ask = add(&d, &fork, None).unwrap();
        assert!(ask.move_from.is_some(), "元のフォルダが無いので、移動の確認になる");
        assert_eq!(ask.list.repos.len(), 1, "確認が取れるまで、何も変えない");
        let _ = std::fs::remove_dir_all(&d);
        // フォークは別の行なので、枠（上限を渡したときの仕組み）を使う
        let d = scratch("forklimit");
        let up = repo(&base, "up2", "s2");
        let fork = fork_of(&base, &up, "fork2");
        add_at(&d, &up, None, false, Some(1)).unwrap();
        let o = add_at(&d, &fork, None, false, Some(1)).unwrap();
        assert!(o.limit_reached, "枠が満杯なら、フォークの追加は断る");
        let _ = std::fs::remove_dir_all(&d);
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn git_dir_of_tells_missing_not_a_repo_subdirectory_worktree_and_clone_apart() {
        let base = scratch("gitdir");
        let p = repo(&base, "orig", "s");
        std::fs::create_dir_all(Path::new(&p).join("sub")).unwrap();
        let wt = base.join("wt");
        linked(&p, &wt);
        let clone = base.join("clone");
        assert!(Command::new("git").args(["clone", "-q", &p, clone.to_str().unwrap()]).status().unwrap().success());
        let plain = base.join("plain");
        std::fs::create_dir_all(&plain).unwrap();
        let dir = |x: &str| git_dir_of(x).unwrap();
        let main = dir(&p);
        assert!(matches!(main, GitDir::Dir(_)));
        assert_eq!(dir(&format!("{p}/sub")), main, "サブディレクトリ（相対パスが返る）でも、本体と同じパス");
        assert_eq!(dir(wt.to_str().unwrap()), main, "ワークツリーは、本体と同じ");
        assert_ne!(dir(clone.to_str().unwrap()), main, "クローンは、別");
        assert_eq!(dir(plain.to_str().unwrap()), GitDir::NotRepo, "git 管理でないフォルダ");
        assert_eq!(dir(base.join("nothing").to_str().unwrap()), GitDir::Missing, "存在しないパス");
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn a_git_failure_other_than_not_a_repo_is_an_error_not_a_different_repo() {
        let nr = "fatal: not a git repository (or any of the parent directories): .git";
        assert_eq!(parse_git_dir("/x", false, "", nr), Ok(GitDir::NotRepo));
        for stderr in ["fatal: detected dubious ownership in repository at '/x'", "fatal: unable to read /x/.git/config: Permission denied", ""] {
            let e = parse_git_dir("/x", false, "", stderr).unwrap_err();
            assert!(e.message(Lang::Ja).contains("/x の .git を調べられません"), "{e:?}");
        }
        assert!(parse_git_dir("/x", true, "  \n", "").unwrap_err().message(Lang::Ja).contains("空の答え"), "成功でも、答えが空ならエラー");
        assert!(parse_git_dir("/nonexistent-root", true, "../.git\n", "").is_err(), "正規化できないパスは、エラー");
        // 登録のフォルダが無い／リポジトリでない／別の .git
        let d = GitDir::Dir("/a/.git".into());
        assert!(same_repo(&GitDir::Missing, &d), "登録のフォルダが無ければ、移動の疑い");
        assert!(!same_repo(&GitDir::NotRepo, &d), "リポジトリでなくなっていたら、同じとは見なさない");
        assert!(same_repo(&d, &GitDir::Dir("/a/.git".into())));
        assert!(!same_repo(&d, &GitDir::Dir("/b/.git".into())));
        assert!(!same_repo(&d, &GitDir::NotRepo));
    }

    #[test]
    fn a_registered_folder_that_stopped_being_a_repo_makes_a_fork_a_new_row_not_a_move() {
        let d = scratch("brokenreg");
        let base = scratch("brokenreg-repos");
        let up = repo(&base, "up", "s");
        let fork = fork_of(&base, &up, "fork");
        add(&d, &up, None).unwrap();
        std::fs::remove_dir_all(Path::new(&up).join(".git")).unwrap(); // フォルダは残るが、リポジトリではなくなった
        let o = add(&d, &fork, None).unwrap();
        assert!(o.move_from.is_none(), "フォルダがあるので、移動の確認にはならない");
        assert_eq!(o.already_at, None);
        assert_eq!(o.list.repos.len(), 2, "同じとは確かめられないので、新しい行（枠を使う）");
        let _ = std::fs::remove_dir_all(&d);
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn deleting_the_original_rows_data_never_deletes_a_forks_history() {
        let d = scratch("forkdel");
        let base = scratch("forkdel-repos");
        let up = repo(&base, "up", "s");
        let fork = fork_of(&base, &up, "fork");
        add(&d, &up, None).unwrap();
        add(&d, &fork, None).unwrap();
        add_review(&d, &fork); // 履歴は、フォークのパスにだけある
        let l = list(&d).unwrap();
        let up_id = l.repos.iter().find(|r| same_dir(&r.path, &up)).unwrap().id.clone();
        let (removed, l, _) = delete_data(&d, &up_id).unwrap();
        assert_eq!(removed.reviews, 0, "フォークの履歴は、元の行の削除に含めない");
        assert_eq!(l.repos.len(), 1);
        let conn = db::open(&d).unwrap();
        let left: Vec<String> = conn.prepare("SELECT repo FROM reviews").unwrap().query_map([], |r| r.get(0)).unwrap().flatten().collect();
        assert_eq!(left, [repodata::repo_key(&fork)], "フォークの履歴が残る");
        let _ = std::fs::remove_dir_all(&d);
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn with_only_the_fork_registered_the_original_folder_is_not_reported_as_registered() {
        let d = scratch("forkonly");
        let base = scratch("forkonly-repos");
        let up = repo(&base, "up", "s");
        let fork = fork_of(&base, &up, "fork");
        add(&d, &fork, None).unwrap();
        assert!(require_registered(&d, &fork).is_ok());
        let e = require_registered(&d, &up).unwrap_err();
        assert!(e.message(Lang::Ja).contains("登録されていません"), "元のフォルダは、フォークの行では通らない: {e:?}");
        let _ = std::fs::remove_dir_all(&d);
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn a_failure_reading_the_import_flag_is_an_error_not_a_reimport() {
        let d = scratch("flagerr");
        let conn = db::open(&d).unwrap();
        assert_eq!(import_done(&conn), Ok(false), "行が無ければ、未取り込み");
        conn.execute("INSERT INTO meta (key, value) VALUES (?1, '1')", [IMPORTED_FLAG]).unwrap();
        assert_eq!(import_done(&conn), Ok(true));
        // 印の表を読めない状態（列が無い）: 「未取り込み」にせず、エラー
        let broken = Connection::open_in_memory().unwrap();
        broken.execute_batch("CREATE TABLE meta (x INTEGER);").unwrap();
        assert!(import_done(&broken).unwrap_err().message(Lang::Ja).contains("取り込みの印を読めません"));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn delete_data_frees_the_slot_and_removes_the_data_and_the_row_together() {
        let d = scratch("del");
        let base = scratch("del-repos");
        let p = repo(&base, "r", "s");
        add(&d, &p, None).unwrap();
        let id = list(&d).unwrap().repos[0].id.clone();
        add_review(&d, &p);
        let (removed, l, _) = delete_data(&d, &id).unwrap();
        assert_eq!(removed.reviews, 1);
        assert!(l.repos.is_empty());
        let conn = db::open(&d).unwrap();
        assert_eq!(conn.query_row("SELECT COUNT(*) FROM reviews", [], |r| r.get::<_, i64>(0)).unwrap(), 0);
        assert!(delete_data(&d, &id).unwrap_err().message(Lang::Ja).contains("見つかりません"));
        let _ = std::fs::remove_dir_all(&d);
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn there_is_no_limit_on_how_many_repositories_can_be_registered() {
        // OSS 版は、登録できる数に上限がない（`limit()` は None）。上限を渡したときだけ、仕組みが働く
        assert_eq!(limit(), None);
        let d = scratch("no-limit");
        let base = scratch("no-limit-repos");
        for i in 0..12 {
            let o = add(&d, &repo(&base, &format!("r{i}"), &format!("s{i}")), None).unwrap();
            assert!(!o.limit_reached && o.path.is_some(), "{} 件目も、登録できる", i + 1);
            assert_eq!(o.list.limit, None, "一覧の上限は、無し");
        }
        assert_eq!(list(&d).unwrap().repos.len(), 12);
        assert_eq!(list(&d).unwrap().limit, None);
        let _ = std::fs::remove_dir_all(&d);
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn import_takes_everything_even_over_the_limit_merges_duplicates_and_runs_only_once() {
        let d = scratch("import");
        let base = scratch("import-repos");
        let ps: Vec<String> = (0..5).map(|i| repo(&base, &format!("r{i}"), &format!("s{i}"))).collect();
        let mut legacy: Vec<LegacyRepo> = ps.iter().enumerate().map(|(i, p)| LegacyRepo { id: Some(format!("repo_{i}")), path: p.clone(), name: None, hidden: Some(i == 4) }).collect();
        legacy.push(LegacyRepo { id: Some("dup".into()), path: format!("{}/", ps[0]), name: Some("重複".into()), hidden: None }); // 末尾 / の重複
        let l = import_legacy(&d, &legacy).unwrap();
        assert_eq!(l.repos.len(), 5, "すべて取り込む。重複は 1 行にまとめる");
        assert_eq!(l.repos.iter().filter(|r| r.hidden).count(), 1);
        assert_eq!(l.repos[0].id, "repo_0", "並びは、元のまま");
        assert!(require_registered(&d, &ps[0]).is_ok(), "超過でも、既存の登録は使える");
        // 2 回目は、何もしない
        let again = import_legacy(&d, &[]).unwrap();
        assert_eq!(again.repos.len(), 5);
        let _ = std::fs::remove_dir_all(&d);
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn unregistered_and_hidden_repos_are_refused_with_a_reason() {
        let d = scratch("req");
        let base = scratch("req-repos");
        let p = repo(&base, "r", "s");
        let other = repo(&base, "o", "so");
        add(&d, &p, None).unwrap();
        assert!(require_registered(&d, &p).is_ok());
        assert!(require_registered(&d, &other).unwrap_err().message(Lang::Ja).contains("登録されていません"));
        assert!(require_registered(&d, "/no/such/dir").unwrap_err().message(Lang::Ja).contains("登録されていません"));
        let id = list(&d).unwrap().repos[0].id.clone();
        add_review(&d, &p);
        unlink(&d, &id).unwrap();
        assert!(require_registered(&d, &p).unwrap_err().message(Lang::Ja).contains("解除されています"), "非表示の行は、登録済みとして扱わない");
        let _ = std::fs::remove_dir_all(&d);
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn rename_move_and_restore_keep_the_order_the_user_sees() {
        let d = scratch("order");
        let base = scratch("order-repos");
        let a = repo(&base, "a", "sa");
        let b = repo(&base, "b", "sb");
        let c = repo(&base, "c", "sc");
        for p in [&a, &b, &c] {
            add(&d, p, None).unwrap();
        }
        // 新しいものが先頭: c, b, a
        let l = list(&d).unwrap();
        assert_eq!(paths(&l), [root_of(&c), root_of(&b), root_of(&a)]);
        let id_c = l.repos[0].id.clone();
        let l = move_row(&d, &id_c, 1).unwrap();
        assert_eq!(paths(&l), [root_of(&b), root_of(&c), root_of(&a)], "下へ");
        let l = move_row(&d, &id_c, -1).unwrap();
        let l = move_row(&d, &l.repos[0].id.clone(), -1).unwrap();
        assert_eq!(l.repos[0].id, id_c, "端では動かさない");
        let l = rename(&d, &id_c, Some("  名前  ")).unwrap();
        assert_eq!(l.repos[0].name.as_deref(), Some("名前"));
        assert_eq!(rename(&d, &id_c, Some("  ")).unwrap().repos[0].name, None, "空にすると、フォルダ名に戻る");
        assert!(rename(&d, "nope", None).is_err());
        let _ = std::fs::remove_dir_all(&d);
        let _ = std::fs::remove_dir_all(&base);
    }
    /// レビュー 1 件と、それに結びつく 4 つの表の行（仕分け・仕分けの履歴・報告・メモ）を入れる。
    fn add_full_review(dir: &Path, id: &str, repo: &str) {
        add_review_with_id(dir, id, repo);
        let conn = db::open(dir).unwrap();
        conn.execute("INSERT INTO triage (review_id, idx, state) VALUES (?1, 0, 'fix')", [id]).unwrap();
        conn.execute("INSERT INTO triage_log (review_id, idx, state, at, source) VALUES (?1, 0, 'fix', 1, 'ui')", [id]).unwrap();
        conn.execute("INSERT INTO agent_report (review_id, idx, verdict, text, reported_at, source, fetched_at) VALUES (?1, 0, 'did', 't', 1, 's', 1)", [id]).unwrap();
        conn.execute("INSERT INTO finding_note (review_id, idx, memo) VALUES (?1, 0, 'メモ')", [id]).unwrap();
    }

    fn add_review_with_id(dir: &Path, id: &str, repo: &str) {
        let conn = db::open(dir).unwrap();
        conn.execute(
            "INSERT INTO reviews (id, created_at, repo, recipe_id, recipe_title, provider_id, provider_label, model, ok, findings_count, verified_count, duration_ms, record) \
             VALUES (?1, 1, ?2, 'bugs', 'b', 'mock', 'm', 'mock', 1, 1, 0, 1, '{}')",
            params![id, repodata::repo_key(repo)],
        )
        .unwrap();
    }

    fn table_rows(dir: &Path, table: &str) -> i64 {
        db::open(dir).unwrap().query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r.get(0)).unwrap()
    }

    fn id_of(l: &RepoList, path: &str) -> String {
        l.repos.iter().find(|r| same_dir(&r.path, path)).unwrap().id.clone()
    }

    // ── #1: 履歴の件数を数えられないとき、解除は何も変えずにエラー ──
    #[test]
    fn unlink_fails_without_changing_anything_when_the_history_cannot_be_counted() {
        let d = scratch("uncountable");
        let base = scratch("uncountable-repos");
        let p = repo(&base, "r", "s");
        add(&d, &p, None).unwrap();
        let id = list(&d).unwrap().repos[0].id.clone();
        // reviews から findings_count を無くす（db::open は通るが、件数の集計は失敗する）
        db::open(&d)
            .unwrap()
            .execute_batch("DROP TABLE reviews; CREATE TABLE reviews (id TEXT, repo TEXT, recipe_id TEXT, created_at INTEGER);")
            .unwrap();
        let e = unlink(&d, &id).unwrap_err();
        // 失敗の起点が、履歴の件数の集計（欠かした列 findings_count）であること。履歴のパスの読み取り（repo 列は残してある）など、別の失敗ではない
        assert!(e.message(Lang::Ja).contains("件数を数えられません") && e.message(Lang::Ja).contains("findings_count"), "{e:?}");
        assert!(!e.message(Lang::Ja).contains("履歴のパスを読めません"), "{e:?}");
        let l = list(&d).unwrap();
        assert_eq!(l.repos.len(), 1, "行は消えない");
        assert!(!l.repos[0].hidden, "非表示にもならない（履歴があるかもしれないものを、勝手に扱わない）");
        let _ = std::fs::remove_dir_all(&d);
        let _ = std::fs::remove_dir_all(&base);
    }

    // ── #2: データの削除は、途中で失敗したら、すべて元に戻る ──
    #[test]
    fn delete_data_rolls_back_the_data_and_the_row_when_it_fails_midway() {
        let d = scratch("delrollback");
        let base = scratch("delrollback-repos");
        let p = repo(&base, "r", "s");
        add(&d, &p, None).unwrap();
        let id = list(&d).unwrap().repos[0].id.clone();
        add_full_review(&d, "r1", &p);
        // 途中の表（agent_report）を壊して、削除を失敗させる
        db::open(&d).unwrap().execute_batch("DROP TABLE agent_report; CREATE TABLE agent_report (x INTEGER);").unwrap();
        assert!(delete_data(&d, &id).is_err());
        assert_eq!(table_rows(&d, "reviews"), 1, "履歴は残る");
        assert_eq!(table_rows(&d, "triage"), 1, "先に消した仕分けも、元に戻る");
        assert_eq!(table_rows(&d, "finding_note"), 1);
        assert_eq!(list(&d).unwrap().repos.len(), 1, "登録の行も残る（データだけ消えて、枠が空かない、にならない）");
        let _ = std::fs::remove_dir_all(&d);
        let _ = std::fs::remove_dir_all(&base);
    }

    // ── #3: データの削除は、5 つの表をすべて消し、別のリポジトリには触れない ──
    #[test]
    fn delete_data_clears_all_five_tables_and_leaves_another_repo_alone() {
        let d = scratch("delall");
        let base = scratch("delall-repos");
        let a = repo(&base, "a", "sa");
        let b = repo(&base, "b", "sb");
        add(&d, &a, None).unwrap();
        add(&d, &b, None).unwrap();
        let l = list(&d).unwrap();
        let (id_a, id_b) = (id_of(&l, &a), id_of(&l, &b));
        add_full_review(&d, "ra", &a);
        add_full_review(&d, "rb", &b);
        let (removed, left, _) = delete_data(&d, &id_a).unwrap();
        assert_eq!((removed.reviews, removed.triaged, removed.memos), (1, 1, 1));
        for table in ["reviews", "triage", "triage_log", "agent_report", "finding_note"] {
            assert_eq!(table_rows(&d, table), 1, "{table}: a の分だけ消え、b の分は残る");
        }
        let conn = db::open(&d).unwrap();
        let rest: String = conn.query_row("SELECT review_id FROM triage", [], |r| r.get(0)).unwrap();
        assert_eq!(rest, "rb");
        assert_eq!(left.repos.len(), 1);
        assert_eq!(left.repos[0].id, id_b);
        let _ = std::fs::remove_dir_all(&d);
        let _ = std::fs::remove_dir_all(&base);
    }

    // ── #4: 並べ替えの境界 ──
    #[test]
    fn move_row_edges_hidden_rows_and_unknown_ids_leave_the_order_unchanged() {
        let d = scratch("moveedge");
        let base = scratch("moveedge-repos");
        let (a, b, c) = (repo(&base, "a", "sa"), repo(&base, "b", "sb"), repo(&base, "c", "sc"));
        // 追加順に、新しいものが先頭になる。a, b, c の順に並べたいので、c, b, a の順に追加する
        for p in [&c, &b, &a] {
            add(&d, p, None).unwrap();
        }
        let l = list(&d).unwrap();
        let (id_a, id_b, id_c) = (id_of(&l, &a), id_of(&l, &b), id_of(&l, &c));
        let order = |l: &RepoList| l.repos.iter().map(|r| r.id.clone()).collect::<Vec<_>>();
        assert_eq!(order(&l), [id_a.clone(), id_b.clone(), id_c.clone()]);
        // b を解除（履歴があるので、非表示で残る）→ 並びは [a, (b), c]
        add_review(&d, &b);
        unlink(&d, &id_b).unwrap();
        let before = order(&list(&d).unwrap());

        // c を上へ: 解除済みの b を飛ばして a と入れ替わる
        let l = move_row(&d, &id_c, -1).unwrap();
        let shown: Vec<String> = l.repos.iter().filter(|r| !r.hidden).map(|r| r.id.clone()).collect();
        assert_eq!(shown, [id_c.clone(), id_a.clone()], "解除済みを飛ばして入れ替わる");
        // 戻す
        move_row(&d, &id_c, 1).unwrap();
        assert_eq!(order(&list(&d).unwrap()), before, "往復で、元の並びに戻る（解除済みの位置も変わらない）");

        // 変わらないもの: 先頭の上・末尾の下・解除済み自身・存在しない id
        for (id, delta) in [(&id_a, -1), (&id_c, 1), (&id_b, -1), (&id_b, 1), (&"nope".to_string(), 1)] {
            assert_eq!(order(&move_row(&d, id, delta).unwrap()), before, "{id} {delta}");
        }
        // delta が 0 や大きな値でも、1 つ分として扱われ、壊れない
        let l = move_row(&d, &id_a, 0).unwrap(); // 0 は下として扱う
        assert_eq!(l.repos.iter().filter(|r| !r.hidden).count(), 2);
        move_row(&d, &id_a, i32::MIN).unwrap();
        move_row(&d, &id_a, i32::MAX).unwrap();
        assert_eq!(list(&d).unwrap().repos.len(), 3, "行は増減しない");
        let _ = std::fs::remove_dir_all(&d);
        let _ = std::fs::remove_dir_all(&base);
    }

    // ── #5: 復元 ──
    #[test]
    fn restore_brings_a_hidden_row_back_to_the_top_without_adding_a_row() {
        let d = scratch("restore");
        let base = scratch("restore-repos");
        let (a, b) = (repo(&base, "a", "sa"), repo(&base, "b", "sb"));
        add(&d, &a, None).unwrap();
        add(&d, &b, None).unwrap(); // 並びは [b, a]
        let l = list(&d).unwrap();
        let (id_a, id_b) = (id_of(&l, &a), id_of(&l, &b));
        add_review(&d, &a);
        unlink(&d, &id_a).unwrap(); // a は履歴があるので、非表示で残る
        assert!(list(&d).unwrap().repos.iter().find(|r| r.id == id_a).unwrap().hidden);
        let l = restore(&d, &id_a).unwrap();
        assert_eq!(l.repos.len(), 2, "行は増えない");
        assert_eq!(l.repos[0].id, id_a, "先頭に出る");
        assert!(!l.repos[0].hidden);
        assert_eq!(l.repos[1].id, id_b);
        // 使用中のものを復元しても、壊れず、先頭に出る
        assert_eq!(restore(&d, &id_b).unwrap().repos[0].id, id_b);
        assert!(restore(&d, "nope").unwrap_err().message(Lang::Ja).contains("見つかりません"));
        assert_eq!(list(&d).unwrap().repos.len(), 2, "失敗したとき、何も変わらない");
        let _ = std::fs::remove_dir_all(&d);
        let _ = std::fs::remove_dir_all(&base);
    }

    // ── #6: 取り込みの統合と id 衝突 ──
    #[test]
    fn import_merges_hidden_with_visible_resolves_id_clashes_and_ignores_empty_paths() {
        let d = scratch("import2");
        let base = scratch("import2-repos");
        let (a, b) = (repo(&base, "a", "sa"), repo(&base, "b", "sb"));
        let legacy = vec![
            LegacyRepo { id: Some("same".into()), path: a.clone(), name: None, hidden: Some(true) },
            LegacyRepo { id: Some("same".into()), path: b.clone(), name: None, hidden: None }, // 別のパスで、同じ id
            LegacyRepo { id: Some("dup".into()), path: format!("{a}/"), name: Some("後の名前".into()), hidden: Some(false) }, // a の重複（使用中）
            LegacyRepo { id: None, path: "".into(), name: None, hidden: None },
            LegacyRepo { id: None, path: "   ".into(), name: None, hidden: None },
        ];
        let l = import_legacy(&d, &legacy).unwrap();
        assert_eq!(l.repos.len(), 2, "空のパスは無視。a の重複は 1 行にまとまる");
        let ra = l.repos.iter().find(|r| same_dir(&r.path, &a)).unwrap();
        let rb = l.repos.iter().find(|r| same_dir(&r.path, &b)).unwrap();
        assert!(!ra.hidden, "片方が使用中なら、使用中になる（解除済みが先でも）");
        assert_ne!(ra.id, rb.id, "同じ id を持つ別のパスの 2 件は、どちらも入る（片方は新しい id）");
        assert_eq!(ra.id, "same", "先に入った行の id は、そのまま");
        // 逆の順（使用中が先、解除済みが後）では、使用中のまま
        let d2 = scratch("import3");
        let l = import_legacy(
            &d2,
            &[
                LegacyRepo { id: None, path: a.clone(), name: None, hidden: Some(false) },
                LegacyRepo { id: None, path: a.clone(), name: None, hidden: Some(true) },
            ],
        )
        .unwrap();
        assert_eq!((l.repos.len(), l.repos[0].hidden), (1, false));
        let _ = std::fs::remove_dir_all(&d);
        let _ = std::fs::remove_dir_all(&d2);
        let _ = std::fs::remove_dir_all(&base);
    }

    // ── #7: 空のパス・git でないフォルダ・コミットの無いリポジトリ ──
    #[test]
    fn add_rejects_an_empty_path_and_handles_non_git_and_commitless_repos() {
        let d = scratch("addedge");
        let base = scratch("addedge-repos");
        assert!(add(&d, "  ", None).unwrap_err().message(Lang::Ja).contains("空"));
        assert!(add(&d, "", None).is_err());
        assert!(list(&d).unwrap().repos.is_empty(), "断ったとき、何も書かない");

        // git でないフォルダ: 渡されたパスのまま、最初のコミット無しで登録。2 回登録しても、行は 1 つ
        let plain = base.join("plain");
        std::fs::create_dir_all(&plain).unwrap();
        let o1 = add(&d, plain.to_str().unwrap(), None).unwrap();
        assert!(!o1.limit_reached);
        assert_eq!(o1.list.repos[0].first_commit, None);
        assert_eq!(add(&d, plain.to_str().unwrap(), Some("名前")).unwrap().list.repos.len(), 1);
        assert_eq!(add(&d, &format!("{}/", plain.to_str().unwrap()), None).unwrap().list.repos.len(), 1, "末尾の / でも、同じ");

        // コミットの無い空のリポジトリ 2 つは、別のもの（最初のコミットが無いので、パスだけで見分ける）
        let e1 = base.join("empty1");
        let e2 = base.join("empty2");
        for e in [&e1, &e2] {
            std::fs::create_dir_all(e).unwrap();
            git(e, &["init", "-q", "-b", "main"]);
        }
        add(&d, e1.to_str().unwrap(), None).unwrap();
        let l = add(&d, e2.to_str().unwrap(), None).unwrap().list;
        assert_eq!(l.repos.len(), 3, "空のリポジトリ同士を、同じものと誤って数えない");
        assert!(l.repos.iter().filter(|r| r.first_commit.is_none()).count() >= 3);
        let _ = std::fs::remove_dir_all(&d);
        let _ = std::fs::remove_dir_all(&base);
    }

    // ── 再登録で、付けておいた表示名が消えない ──
    #[test]
    fn re_adding_without_a_name_keeps_the_custom_name_and_a_given_name_replaces_it() {
        let d = scratch("keepname");
        let base = scratch("keepname-repos");
        let p = repo(&base, "r", "s");
        add(&d, &p, Some("カスタム名")).unwrap();
        let id = list(&d).unwrap().repos[0].id.clone();
        // 名前なしで再登録（設定の「+ リポジトリを追加…」）: 名前は残る
        assert_eq!(add(&d, &p, None).unwrap().list.repos[0].name.as_deref(), Some("カスタム名"));
        // 解除してから、名前なしで再登録: 復元され、名前は残る
        add_review(&d, &p);
        unlink(&d, &id).unwrap();
        let r = &add(&d, &p, None).unwrap().list.repos[0];
        assert!(!r.hidden);
        assert_eq!(r.name.as_deref(), Some("カスタム名"));
        // 同じリポジトリのクローンを、名前なしで選んでも、残る
        let clone = base.join("clone");
        linked(&p, &clone);
        assert_eq!(add(&d, clone.to_str().unwrap(), None).unwrap().list.repos[0].name.as_deref(), Some("カスタム名"));
        // 空白だけの名前は「渡されていない」と同じ。名前を渡せば、更新される。消すのは rename
        assert_eq!(add(&d, &p, Some("   ")).unwrap().list.repos[0].name.as_deref(), Some("カスタム名"));
        assert_eq!(add(&d, &p, Some("新しい名前")).unwrap().list.repos[0].name.as_deref(), Some("新しい名前"));
        assert_eq!(rename(&d, &id, None).unwrap().repos[0].name, None);
        let _ = std::fs::remove_dir_all(&d);
        let _ = std::fs::remove_dir_all(&base);
    }

    // ── ルートコミットが複数あっても、ブランチ違いで別のリポジトリに見えない ──
    #[test]
    fn a_repo_with_several_root_commits_is_the_same_repo_from_any_branch() {
        let d = scratch("roots");
        let base = scratch("roots-repos");
        let p = repo(&base, "orig", "s"); // main のルート A
        let orig = Path::new(&p);
        git(orig, &["checkout", "-q", "--orphan", "other"]); // 別のルート B を持つブランチ
        git(orig, &["commit", "-q", "--allow-empty", "-m", "other root"]);
        git(orig, &["checkout", "-q", "main"]);
        let wt = base.join("wt");
        git(orig, &["worktree", "add", "-q", wt.to_str().unwrap(), "other"]); // ブランチ違いのワークツリー
        let (fc_main, fc_other) = (snapshot::first_commit(&p).unwrap(), snapshot::first_commit(wt.to_str().unwrap()).unwrap());
        assert!(fc_main.is_some());
        assert_eq!(fc_main, fc_other, "出ているブランチが違っても、同じ最初のコミット");
        add(&d, &p, None).unwrap();
        let o = add(&d, wt.to_str().unwrap(), None).unwrap();
        assert_eq!(o.list.repos.len(), 1, "枠を余計に使わない");
        assert!(require_registered(&d, wt.to_str().unwrap()).is_ok());
        // 別のパスの履歴も、同じ行のものとして数える
        add_review(&d, wt.to_str().unwrap());
        assert!(!unlink(&d, &o.list.repos[0].id).unwrap().removed);
        let _ = std::fs::remove_dir_all(&d);
        let _ = std::fs::remove_dir_all(&base);
    }

    // ── 最初のコミットを調べられなかったとき（git の失敗）は、「無い」と区別する ──
    #[test]
    fn first_commit_tells_no_commit_apart_from_a_failure_to_look() {
        let base = scratch("fc-kinds");
        let p = repo(&base, "r", "s");
        assert!(snapshot::first_commit(&p).unwrap().is_some());
        // 「無い」: git でないフォルダ、フォルダが無い、コミットの無いリポジトリ
        let plain = base.join("plain");
        std::fs::create_dir_all(&plain).unwrap();
        assert_eq!(snapshot::first_commit(plain.to_str().unwrap()), Ok(None));
        assert_eq!(snapshot::first_commit(base.join("gone").to_str().unwrap()), Ok(None));
        let empty = base.join("empty");
        std::fs::create_dir_all(&empty).unwrap();
        git(&empty, &["init", "-q", "-b", "main"]);
        assert_eq!(snapshot::first_commit(empty.to_str().unwrap()), Ok(None));
        // 失敗: リポジトリなのに、履歴を辿れない（最初のコミットのオブジェクトが壊れている）
        let broken = repo(&base, "broken", "b");
        let head = String::from_utf8(Command::new("git").arg("-C").arg(&broken).args(["rev-parse", "HEAD"]).output().unwrap().stdout).unwrap();
        let head = head.trim();
        std::fs::remove_file(Path::new(&broken).join(".git/objects").join(&head[..2]).join(&head[2..])).unwrap();
        let e = snapshot::first_commit(&broken).unwrap_err();
        assert!(e.message(Lang::Ja).contains("最初のコミットを調べられません"), "{e:?}");
        // 型のまま RepoError に包まれ、英語で組み立てると、英語になる（文字列に直されて日本語が混ざらない）
        let en = RepoError::from(e).message(Lang::En);
        assert!(en.contains("Cannot determine the first commit"), "{en}");
        assert!(!has_japanese(&en), "{en}");
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn a_failure_to_look_stops_add_and_require_registered_without_changing_anything() {
        let d = scratch("fc-fail");
        let base = scratch("fc-fail-repos");
        let ok = repo(&base, "ok", "s");
        add(&d, &ok, None).unwrap();
        let broken = repo(&base, "broken", "b");
        let head = String::from_utf8(Command::new("git").arg("-C").arg(&broken).args(["rev-parse", "HEAD"]).output().unwrap().stdout).unwrap();
        let head = head.trim().to_string();
        std::fs::remove_file(Path::new(&broken).join(".git/objects").join(&head[..2]).join(&head[2..])).unwrap();
        let e = add(&d, &broken, None).unwrap_err();
        assert!(e.message(Lang::Ja).contains("最初のコミットを調べられません") && e.message(Lang::Ja).contains("何も変えていません"), "{e:?}");
        assert_eq!(list(&d).unwrap().repos.len(), 1, "別の行を作らず、枠も使わない");
        // 登録のパスと違う書き方で、調べられないときは、「登録されていません」ではなく、調べられなかった理由
        let e = require_registered(&d, &broken).unwrap_err();
        assert!(e.message(Lang::Ja).contains("確かめられませんでした") && !e.message(Lang::Ja).contains("登録されていません。先に"), "{e:?}");
        let _ = std::fs::remove_dir_all(&d);
        let _ = std::fs::remove_dir_all(&base);
    }

    // ── フォルダが無くなったクローンの履歴は、数えも消しもせず、あることを伝える ──
    #[test]
    fn history_of_a_vanished_clone_is_neither_counted_nor_deleted_but_reported() {
        let d = scratch("vanished");
        let base = scratch("vanished-repos");
        let p = repo(&base, "orig", "s");
        add(&d, &p, None).unwrap();
        let id = list(&d).unwrap().repos[0].id.clone();
        let clone = base.join("wt");
        git(Path::new(&p), &["worktree", "add", "-q", clone.to_str().unwrap(), "-b", "wt"]);
        add_review(&d, clone.to_str().unwrap()); // 履歴は、ワークツリーのパスにだけある
        std::fs::remove_dir_all(&clone).unwrap(); // そのクローンが、消えた

        let u = unlink(&d, &id).unwrap();
        assert!(u.removed, "決められない履歴は、このリポジトリのものと数えない");
        assert_eq!(u.unattributed_reviews, 1, "あることを、呼び出し側に伝える");
        assert_eq!(table_rows(&d, "reviews"), 1, "消していない");

        add(&d, &p, None).unwrap();
        let id = list(&d).unwrap().repos[0].id.clone();
        let (removed, l, unattributed) = delete_data(&d, &id).unwrap();
        assert_eq!((removed.reviews, unattributed, l.repos.len()), (0, 1, 0));
        assert_eq!(table_rows(&d, "reviews"), 1, "データの削除でも、決められない履歴は消さない");

        // 別の登録のパスの履歴は、決められない履歴ではない
        let other = repo(&base, "other", "so");
        add(&d, &other, None).unwrap();
        add_review(&d, &other);
        let id_o = list(&d).unwrap().repos[0].id.clone();
        assert_eq!(unlink(&d, &id_o).unwrap().unattributed_reviews, 1, "消えたクローンの 1 件だけ（other の履歴は含まない）");
        let _ = std::fs::remove_dir_all(&d);
        let _ = std::fs::remove_dir_all(&base);
    }

    // ── 履歴のパスが多くても、並行して調べて、同じ結果になる ──
    #[test]
    fn many_history_paths_are_attributed_correctly_in_parallel_chunks() {
        let d = scratch("many");
        let base = scratch("many-repos");
        let p = repo(&base, "orig", "s");
        let other = repo(&base, "other", "so"); // 別のリポジトリのクローンも混ぜる
        add(&d, &p, None).unwrap();
        let id = list(&d).unwrap().repos[0].id.clone();
        let mut mine = 0;
        for i in 0..(GIT_PARALLEL * 2 + 3) {
            let (src, mark) = if i % 4 == 3 { (&other, false) } else { (&p, true) };
            let c = base.join(format!("c{i}"));
            linked(src, &c);
            add_review_with_id(&d, &format!("r{i}"), c.to_str().unwrap());
            if mark {
                mine += 1;
            }
        }
        // フォルダが消えたもの 2 件と、リポジトリではなくなったもの 1 件
        for (i, kind) in ["gone1", "gone2", "plain"].iter().enumerate() {
            let c = base.join(kind);
            if *kind == "plain" {
                std::fs::create_dir_all(&c).unwrap();
            }
            add_review_with_id(&d, &format!("x{i}"), c.to_str().unwrap());
        }
        let u = unlink(&d, &id).unwrap();
        assert!(!u.removed, "自分のクローンの履歴がある");
        assert_eq!(u.unattributed_reviews, 3, "消えた 2 件と、リポジトリでなくなった 1 件");
        let (removed, _, un) = delete_data(&d, &id).unwrap();
        assert_eq!(removed.reviews, mine, "自分のクローンの分だけ（別のリポジトリの分は含まない）");
        assert_eq!(un, 3);
        assert_eq!(table_rows(&d, "reviews") as usize, (GIT_PARALLEL * 2 + 3) - mine + 3, "別のリポジトリと決められない分は、残る");
        let _ = std::fs::remove_dir_all(&d);
        let _ = std::fs::remove_dir_all(&base);
    }

    // ── #2: 上限を超えた状態でも、既存の行の再追加・復元は通り、新しい行だけが断られる ──
    // ── #3: 解除済みの行は、サブディレクトリ・クローン・ワークツリー経由でも「解除されています」 ──
    #[test]
    fn a_hidden_repo_is_reported_as_unlinked_through_a_subdirectory_clone_and_worktree() {
        let d = scratch("hiddenvia");
        let base = scratch("hiddenvia-repos");
        let p = repo(&base, "orig", "s");
        add(&d, &p, None).unwrap();
        let id = list(&d).unwrap().repos[0].id.clone();
        add_review(&d, &p);
        assert!(!unlink(&d, &id).unwrap().removed, "履歴があるので、非表示で残る");

        std::fs::create_dir_all(Path::new(&p).join("sub")).unwrap();
        let clone = base.join("clone");
        linked(&p, &clone);
        let wt = base.join("wt");
        git(Path::new(&p), &["worktree", "add", "-q", wt.to_str().unwrap(), "-b", "wt"]);
        for via in [p.clone(), format!("{p}/sub"), clone.to_str().unwrap().to_string(), wt.to_str().unwrap().to_string()] {
            let e = require_registered(&d, &via).unwrap_err();
            assert!(e.message(Lang::Ja).contains("解除されています") && !e.message(Lang::Ja).contains("登録されていません"), "{via}: {e:?}");
        }
        // 復元すれば、同じ経路で通る
        restore(&d, &id).unwrap();
        for via in [format!("{p}/sub"), clone.to_str().unwrap().to_string(), wt.to_str().unwrap().to_string()] {
            assert!(require_registered(&d, &via).is_ok(), "{via}");
        }
        let _ = std::fs::remove_dir_all(&d);
        let _ = std::fs::remove_dir_all(&base);
    }

    // ── 同じパスの行が増えない／同じリポジトリの行が解除済みと使用中の 2 つでも、使用中を見る ──
    #[test]
    fn a_path_match_wins_over_a_first_commit_match_so_no_duplicate_path_is_made() {
        let d = scratch("pathwins");
        let base = scratch("pathwins-repos");
        let p = repo(&base, "r", "s");
        let root = root_of(&p);
        let fc = snapshot::first_commit(&p).unwrap().unwrap();
        let conn = db::open(&d).unwrap();
        insert(&conn, "gone", "/gone/old-place", None, false, Some(&fc), 0).unwrap(); // 最初のコミットは同じで、フォルダが無い行
        insert(&conn, "same", &root, None, false, None, 1).unwrap(); // パスが同じで、最初のコミットが未取得の古い行
        drop(conn);
        let o = add_with(&d, &p, None, true).unwrap();
        assert_eq!(o.list.repos.len(), 2, "行は増えない");
        assert!(o.move_from.is_none(), "パスが同じ行が先に選ばれるので、付け替えの確認にならない");
        let same = o.list.repos.iter().find(|r| r.id == "same").unwrap();
        assert_eq!((same.path.as_str(), same.first_commit.as_deref()), (root.as_str(), Some(fc.as_str())), "同じパスの行が更新され、最初のコミットが埋まる");
        assert_eq!(o.list.repos.iter().find(|r| r.id == "gone").unwrap().path, "/gone/old-place", "もう一方は、そのまま");
        let paths: Vec<&str> = o.list.repos.iter().map(|r| r.path.as_str()).collect();
        assert_eq!(paths.len(), paths.iter().collect::<std::collections::HashSet<_>>().len(), "同じパスの行は、できない");
        let _ = std::fs::remove_dir_all(&d);
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn require_registered_passes_when_any_row_of_the_same_repo_is_in_use() {
        let d = scratch("tworows");
        let base = scratch("tworows-repos");
        let p = repo(&base, "orig", "s");
        let clone = base.join("clone");
        linked(&p, &clone);
        let (root, croot) = (root_of(&p), root_of(clone.to_str().unwrap()));
        let fc = snapshot::first_commit(&p).unwrap().unwrap();
        let conn = db::open(&d).unwrap();
        // 同じリポジトリの行が 2 つ: 元のパスは解除済み（最初のコミット未取得）、クローンのパスは使用中
        insert(&conn, "hid", &root, None, true, None, 0).unwrap();
        insert(&conn, "use", &croot, None, false, Some(&fc), 1).unwrap();
        drop(conn);
        assert!(require_registered(&d, &p).is_ok(), "解除済みの行が先に当たっても、使用中の行を見る");
        assert!(require_registered(&d, &croot).is_ok());
        // 逆: 元のパスが使用中で、クローンが解除済み
        let d2 = scratch("tworows2");
        let conn = db::open(&d2).unwrap();
        insert(&conn, "use", &root, None, false, Some(&fc), 0).unwrap();
        insert(&conn, "hid", &croot, None, true, Some(&fc), 1).unwrap();
        drop(conn);
        assert!(require_registered(&d2, &croot).is_ok(), "解除済みのクローンのパスでも、同じリポジトリの使用中の行があれば通る");
        // どちらも解除済みなら、「解除されています」
        let d3 = scratch("tworows3");
        let conn = db::open(&d3).unwrap();
        insert(&conn, "h1", &root, None, true, Some(&fc), 0).unwrap();
        insert(&conn, "h2", &croot, None, true, Some(&fc), 1).unwrap();
        drop(conn);
        assert!(require_registered(&d3, &p).unwrap_err().message(Lang::Ja).contains("解除されています"));
        assert!(require_registered(&d3, &croot).unwrap_err().message(Lang::Ja).contains("解除されています"));
        for x in [d, d2, d3] {
            let _ = std::fs::remove_dir_all(&x);
        }
        let _ = std::fs::remove_dir_all(&base);
    }

    // ── 権限などの理由の分からない失敗は、「最初のコミットが無い」にしない ──
    #[test]
    fn an_unreadable_repository_is_a_failure_not_no_commit() {
        use std::os::unix::fs::PermissionsExt;
        if std::process::Command::new("id").arg("-u").output().map(|o| String::from_utf8_lossy(&o.stdout).trim() == "0").unwrap_or(false) {
            return; // root は、権限に関係なく読めてしまう
        }
        let base = scratch("noperm");
        let p = repo(&base, "r", "s");
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o000)).unwrap();
        let r = snapshot::first_commit(&p);
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
        let e = r.unwrap_err();
        assert!(e.message(Lang::Ja).contains("最初のコミットを調べられません"), "{e:?}");
        // 元に戻せば、読める。git でないフォルダと、無いフォルダは、いままでどおり「無い」
        assert!(snapshot::first_commit(&p).unwrap().is_some());
        let plain = base.join("plain");
        std::fs::create_dir_all(&plain).unwrap();
        assert_eq!(snapshot::first_commit(plain.to_str().unwrap()), Ok(None));
        assert_eq!(snapshot::first_commit(base.join("gone").to_str().unwrap()), Ok(None));
        let _ = std::fs::remove_dir_all(&base);
    }

    // ── 取り込みで最初のコミットを調べられなかった行は、あとで埋める。失敗は伝える ──
    #[test]
    fn import_reports_a_failed_lookup_keeps_the_row_and_fills_the_first_commit_later() {
        let d = scratch("impwarn");
        let base = scratch("impwarn-repos");
        let ok = repo(&base, "ok", "s");
        let broken = repo(&base, "broken", "b");
        let head = String::from_utf8(Command::new("git").arg("-C").arg(&broken).args(["rev-parse", "HEAD"]).output().unwrap().stdout).unwrap();
        let head = head.trim().to_string();
        let obj = Path::new(&broken).join(".git/objects").join(&head[..2]).join(&head[2..]);
        let saved = std::fs::read(&obj).unwrap();
        std::fs::remove_file(&obj).unwrap(); // 最初のコミットを辿れない（git の失敗）
        let legacy = [
            LegacyRepo { id: None, path: ok.clone(), name: None, hidden: None },
            LegacyRepo { id: None, path: broken.clone(), name: None, hidden: None },
        ];
        let l = import_legacy(&d, &legacy).unwrap();
        assert_eq!(l.repos.len(), 2, "1 件の不調で、ほかの登録を取り込めなくしない");
        assert_eq!(l.warnings.len(), 1, "{:?}", l.warnings);
        assert!(l.warnings[0].contains("最初のコミットを調べられません"), "{:?}", l.warnings);
        let rb = l.repos.iter().find(|r| same_dir(&r.path, &broken)).unwrap();
        assert_eq!(rb.first_commit, None, "調べられなかった行は、最初のコミット無し");
        assert!(l.repos.iter().find(|r| same_dir(&r.path, &ok)).unwrap().first_commit.is_some());
        // 直ったあと（次に開いたとき）、埋まる。警告も出ない
        std::fs::create_dir_all(obj.parent().unwrap()).unwrap();
        std::fs::write(&obj, saved).unwrap();
        let again = import_legacy(&d, &[]).unwrap();
        assert!(again.warnings.is_empty());
        assert!(again.repos.iter().find(|r| same_dir(&r.path, &broken)).unwrap().first_commit.is_some(), "あとで埋まる");
        let _ = std::fs::remove_dir_all(&d);
        let _ = std::fs::remove_dir_all(&base);
    }

    // ── 最初のコミットが無い行でも、別パスの履歴を、黙って見落とさない ──
    #[test]
    fn a_row_without_a_first_commit_still_accounts_for_other_path_history() {
        let d = scratch("nofc");
        let base = scratch("nofc-repos");
        let p = repo(&base, "orig", "s");
        let clone = base.join("wt");
        git(Path::new(&p), &["worktree", "add", "-q", clone.to_str().unwrap(), "-b", "wt"]);
        add_review(&d, clone.to_str().unwrap()); // 履歴は、ワークツリーのパスにだけある

        // フォルダのある行（最初のコミット無し）: いま調べて、クローンの履歴を、この行のものと数える
        let conn = db::open(&d).unwrap();
        insert(&conn, "withdir", &root_of(&p), None, false, None, 0).unwrap();
        drop(conn);
        let u = unlink(&d, "withdir").unwrap();
        assert!(!u.removed, "クローンの履歴があるので、行ごとは消えない");

        // フォルダの無い行（最初のコミット無し）: 見分けようがない。行ごと消えても、フォルダのある履歴を、決められない履歴として伝える
        let d2 = scratch("nofc2");
        add_review(&d2, clone.to_str().unwrap());
        let conn = db::open(&d2).unwrap();
        insert(&conn, "nodir", "/gone/nowhere", None, false, None, 0).unwrap();
        drop(conn);
        let u = unlink(&d2, "nodir").unwrap();
        assert!(u.removed);
        assert_eq!(u.unattributed_reviews, 1, "黙って見落とさず、あることを伝える");
        assert_eq!(table_rows(&d2, "reviews"), 1, "消していない");
        let _ = std::fs::remove_dir_all(&d);
        let _ = std::fs::remove_dir_all(&d2);
        let _ = std::fs::remove_dir_all(&base);
    }

    // ── 通した記憶は、登録が変わったら捨てる（解除したのに、通し続けない） ──
    #[test]
    fn a_remembered_pass_is_dropped_as_soon_as_the_registration_changes() {
        let d = scratch("remember");
        let base = scratch("remember-repos");
        let p = repo(&base, "orig", "s");
        std::fs::create_dir_all(Path::new(&p).join("sub")).unwrap();
        let clone = base.join("clone");
        linked(&p, &clone);
        add(&d, &p, None).unwrap();
        let id = list(&d).unwrap().repos[0].id.clone();
        let via = [format!("{p}/sub"), clone.to_str().unwrap().to_string()];
        for v in &via {
            assert!(require_registered(&d, v).is_ok());
            assert!(require_registered(&d, v).is_ok(), "2 回目は、記憶から（結果は同じ）");
        }
        add_review(&d, &p);
        unlink(&d, &id).unwrap(); // 解除
        for v in &via {
            assert!(require_registered(&d, v).unwrap_err().message(Lang::Ja).contains("解除されています"), "記憶が残って、解除したのに通っている: {v}");
        }
        restore(&d, &id).unwrap();
        for v in &via {
            assert!(require_registered(&d, v).is_ok(), "{v}");
        }
        delete_data(&d, &id).unwrap(); // 削除
        for v in &via {
            assert!(require_registered(&d, v).unwrap_err().message(Lang::Ja).contains("登録されていません"), "{v}");
        }
        // 別のデータ領域には、影響しない
        let d2 = scratch("remember2");
        assert!(require_registered(&d2, &via[0]).unwrap_err().message(Lang::Ja).contains("登録されていません"));
        let _ = std::fs::remove_dir_all(&d);
        let _ = std::fs::remove_dir_all(&d2);
        let _ = std::fs::remove_dir_all(&base);
    }

    // ── 解除・削除の git は、書き込みのロックを取る前に済ませる ──
    #[test]
    fn history_git_checks_are_done_before_the_write_lock_is_taken() {
        let d = scratch("warm");
        let base = scratch("warm-repos");
        let p = repo(&base, "orig", "s");
        add(&d, &p, None).unwrap();
        let id = list(&d).unwrap().repos[0].id.clone();
        let mut clones = Vec::new();
        for i in 0..3 {
            let c = base.join(format!("c{i}"));
            linked(&p, &c);
            add_review_with_id(&d, &format!("r{i}"), c.to_str().unwrap());
            clones.push(repodata::repo_key(c.to_str().unwrap()));
        }
        let conn = db::open(&d).unwrap();
        let known = warm_history(&conn, &id).unwrap();
        for c in &clones {
            assert!(known.first.get(c).is_some_and(|f| f.is_some()), "{c} の最初のコミットを、ロックの前に調べてある");
            assert!(known.dirs.0.contains_key(c), "{c} の .git も、ロックの前に調べてある");
        }
        // ロックの中の判定は、調べ済みの結果を使うだけ（結果は、ロックの外でやったときと同じ）
        let mut known2 = known.clone();
        let all = rows(&conn).unwrap();
        let h = history_of(&conn, &all, &all[0], &mut known2).unwrap();
        assert_eq!(h.keys.len(), 1 + clones.len());
        assert_eq!((known2.first.len(), known2.dirs.0.len()), (known.first.len(), known.dirs.0.len()), "新しく git で調べたものは、無い");
        // 実際の操作も、同じ結果
        let (removed, _, _) = delete_data(&d, &id).unwrap();
        assert_eq!(removed.reviews, 3);
        let _ = std::fs::remove_dir_all(&d);
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn file_registration_extension_check_and_dedup() {
        let d = scratch("file_reg");
        let base = scratch("file_base");
        let md = base.join("spec.md");
        let md_upper = base.join("README.MD");
        let rs = base.join("code.rs");

        std::fs::write(&md, "# Spec\n").unwrap();
        std::fs::write(&md_upper, "# Upper\n").unwrap();
        std::fs::write(&rs, "fn main() {}\n").unwrap();

        // 1. .rs はエラー
        let err_rs = add(&d, rs.to_str().unwrap(), None).unwrap_err();
        assert!(err_rs.message(Lang::Ja).contains("文書ファイル"));

        // 2. .MD (大文字) は通る（canonicalize されたパスで登録される）
        let res_upper = add(&d, md_upper.to_str().unwrap(), None).unwrap();
        let canon_upper = md_upper.canonicalize().unwrap().to_string_lossy().to_string();
        assert!(res_upper.list.repos.iter().any(|r| r.path == canon_upper));

        // 3. 同じファイルを二度追加しても行は 1 つのまま
        let res_md1 = add(&d, md.to_str().unwrap(), None).unwrap();
        let count1 = res_md1.list.repos.len();
        let res_md2 = add(&d, md.to_str().unwrap(), None).unwrap();
        assert_eq!(res_md2.list.repos.len(), count1, "重複して行が増えない");

        let _ = std::fs::remove_dir_all(&d);
        let _ = std::fs::remove_dir_all(&base);
    }

    /// 種類の一覧。`RepoError` に種類を足したら、ここにも足す（足し忘れは、下のテストの件数で気づく）。
    fn every_error() -> Vec<RepoError> {
        vec![
            RepoError::FileNotFound { path: "x-path".into(), e: "x-e".into() },
            RepoError::NeedDocFile,
            RepoError::FirstCommitInterrupted,
            RepoError::GitdirStderr { path: "x-path".into(), stderr: "x-stderr".into() },
            RepoError::GitdirEmpty { path: "x-path".into() },
            RepoError::GitdirCanon { path: "x-path".into(), abs: "x-abs".into(), e: "x-e".into() },
            RepoError::GitdirSpawn { path: "x-path".into(), e: "x-e".into() },
            RepoError::GitdirInterrupted,
            RepoError::ReadRegistry { e: "x-e".into() },
            RepoError::UpdateRegistry { e: "x-e".into() },
            RepoError::SaveRegistry { e: "x-e".into() },
            RepoError::RegistryNotFound,
            RepoError::ReadHistoryPaths { e: "x-e".into() },
            RepoError::PathEmpty,
            RepoError::NotChanged(Box::new(RepoError::Other("inner".into()))),
            RepoError::VerifyRegistry { e: "x-e".into() },
            RepoError::DuplicatePath { root: "x-root".into() },
            RepoError::RepointHistory { e: "x-e".into() },
            RepoError::UpdateRegistryPath { e: "x-e".into() },
            RepoError::CommitRegistry { e: "x-e".into() },
            RepoError::SaveName { e: "x-e".into() },
            RepoError::RestoreFailed { e: "x-e".into() },
            RepoError::ReadPosition { e: "x-e".into() },
            RepoError::ReorderFailed { e: "x-e".into() },
            RepoError::DeleteRegistry { e: "x-e".into() },
            RepoError::UnlinkFailed { e: "x-e".into() },
            RepoError::CommitDelete { e: "x-e".into() },
            RepoError::ReadImportMark { e: "x-e".into() },
            RepoError::ImportFailed { e: "x-e".into() },
            RepoError::WriteImportMark { e: "x-e".into() },
            RepoError::WriteFirstCommit { e: "x-e".into() },
            RepoError::Unverified(Box::new(RepoError::Other("inner".into()))),
            RepoError::Unlinked { repo: "x-repo".into() },
            RepoError::Unregistered { repo: "x-repo".into() },
        ]
    }

    fn has_japanese(s: &str) -> bool {
        s.chars().any(|c| ('\u{3040}'..='\u{30ff}').contains(&c) || ('\u{4e00}'..='\u{9fff}').contains(&c))
    }

    #[test]
    fn every_error_has_english_text_with_no_japanese_and_no_leftover_placeholder() {
        for e in every_error() {
            let en = e.message(Lang::En);
            assert!(!has_japanese(&en), "英語に日本語が混ざっています: {e:?} => {en}");
            assert!(!en.contains('{') && !en.contains('}'), "プレースホルダが残っています: {e:?} => {en}");
            assert!(!en.trim().is_empty(), "空です: {e:?}");
        }
    }

    #[test]
    fn every_error_has_japanese_text_with_no_leftover_placeholder() {
        for e in every_error() {
            let ja = e.message(Lang::Ja);
            assert!(has_japanese(&ja), "日本語の文がありません: {e:?} => {ja}");
            assert!(!ja.contains('{') && !ja.contains('}'), "プレースホルダが残っています: {e:?} => {ja}");
        }
    }

    /// 種類ごとの番号。**ワイルドカードを置かない**ので、`RepoError` に種類を足すと、ここがコンパイルできなくなる。
    fn kind(e: &RepoError) -> usize {
        match e {
            RepoError::FileNotFound { .. } => 0,
            RepoError::NeedDocFile => 1,
            RepoError::FirstCommitInterrupted => 2,
            RepoError::GitdirStderr { .. } => 3,
            RepoError::GitdirEmpty { .. } => 4,
            RepoError::GitdirCanon { .. } => 5,
            RepoError::GitdirSpawn { .. } => 6,
            RepoError::GitdirInterrupted => 7,
            RepoError::ReadRegistry { .. } => 8,
            RepoError::UpdateRegistry { .. } => 9,
            RepoError::SaveRegistry { .. } => 10,
            RepoError::RegistryNotFound => 11,
            RepoError::ReadHistoryPaths { .. } => 12,
            RepoError::PathEmpty => 13,
            RepoError::NotChanged(_) => 14,
            RepoError::VerifyRegistry { .. } => 15,
            RepoError::DuplicatePath { .. } => 16,
            RepoError::RepointHistory { .. } => 17,
            RepoError::UpdateRegistryPath { .. } => 18,
            RepoError::CommitRegistry { .. } => 19,
            RepoError::SaveName { .. } => 20,
            RepoError::RestoreFailed { .. } => 21,
            RepoError::ReadPosition { .. } => 22,
            RepoError::ReorderFailed { .. } => 23,
            RepoError::DeleteRegistry { .. } => 24,
            RepoError::UnlinkFailed { .. } => 25,
            RepoError::CommitDelete { .. } => 26,
            RepoError::ReadImportMark { .. } => 27,
            RepoError::ImportFailed { .. } => 28,
            RepoError::WriteImportMark { .. } => 29,
            RepoError::WriteFirstCommit { .. } => 30,
            RepoError::Unverified(_) => 31,
            RepoError::Unlinked { .. } => 32,
            RepoError::Unregistered { .. } => 33,
            RepoError::Snapshot(_) => 35,
            RepoError::Db(_) => 36,
            RepoError::Data(_) => 37,
            RepoError::Other(_) => 34,
        }
    }

    #[test]
    fn the_list_of_every_error_covers_every_kind_except_other() {
        let mut ids: Vec<usize> = every_error().iter().map(kind).collect();
        ids.sort_unstable();
        let want: Vec<usize> = (0..34).collect();
        assert_eq!(ids, want, "`every_error()` に、足し忘れ・重複があります（`Other`・`Snapshot`・`Db` は入れない）");
    }

    #[test]
    fn nested_errors_are_composed_in_the_language_asked_for() {
        let e = RepoError::NotChanged(Box::new(RepoError::PathEmpty));
        assert_eq!(e.message(Lang::Ja), "パスが空です（何も変えていません。もう一度試してください）");
        assert_eq!(e.message(Lang::En), "The path is empty (nothing was changed; please try again)");
    }
}
