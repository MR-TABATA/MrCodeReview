//! リポジトリごとのデータ（履歴・仕分け・メモ・エージェントの報告）の件数と、まとめての削除。
//!
//! 設定の「リポジトリ」タブが使う。登録の「枠」は、解除してもデータがあるうちは戻らない。枠を空けるには、
//! ここでデータを削除する（構想書 §8）。**削除は、1 つのトランザクション**で行い、途中で止まっても、半端に残らない。
//!
//! データは、レビューの ID に結びつく 5 つの表にある。`reviews.repo` には、リポジトリの**根のパス**が入っている。

use crate::{db, snapshot, store};
use mrcr_core::i18n::{fill, Lang};

/// 登録リポジトリの履歴の集計・削除の失敗。表示の言語は、画面に出す直前（`message`）で決める。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RepoDataError {
    ReadHistory { cause: String },
    Count { cause: String },
    BeginDelete { cause: String },
    CommitDelete { cause: String },
    DeleteTable { table: String, cause: String },
    DeleteHistory { cause: String },
    Db(db::DbError),
    Store(store::StoreError),
}

impl RepoDataError {
    pub fn message(&self, lang: Lang) -> String {
        let t = &lang.texts().repodata;
        match self {
            RepoDataError::ReadHistory { cause } => fill(t.read_history, &[("cause", cause)]),
            RepoDataError::Count { cause } => fill(t.count, &[("cause", cause)]),
            RepoDataError::BeginDelete { cause } => fill(t.begin_delete, &[("cause", cause)]),
            RepoDataError::CommitDelete { cause } => fill(t.commit_delete, &[("cause", cause)]),
            RepoDataError::DeleteTable { table, cause } => fill(t.delete_table, &[("table", table), ("cause", cause)]),
            RepoDataError::DeleteHistory { cause } => fill(t.delete_history, &[("cause", cause)]),
            RepoDataError::Db(e) => e.message(lang),
            RepoDataError::Store(e) => e.message(lang),
        }
    }

    /// 日本語で文にする。呼び出し元をまだ型にしていない所だけで使う（`grep into_ja`）。
    pub fn into_ja(self) -> String {
        self.message(Lang::Ja)
    }
}

impl From<db::DbError> for RepoDataError {
    fn from(e: db::DbError) -> Self {
        RepoDataError::Db(e)
    }
}

impl From<store::StoreError> for RepoDataError {
    fn from(e: store::StoreError) -> Self {
        RepoDataError::Store(e)
    }
}
use rusqlite::{params, Connection};
use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::path::Path;

/// 1 つのリポジトリのデータの量。
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct RepoData {
    pub reviews: usize,
    /// 指摘の合計
    pub findings: usize,
    /// 仕分けした指摘の数
    pub triaged: usize,
    /// メモのある指摘の数
    pub memos: usize,
    /// 「未」の指摘の数（未仕分け ＋ 対応中。履歴の各行の「未」の合計）。左のリポジトリ一覧に出す
    pub open: usize,
    /// いちばん新しいレビューの日時（UNIX ミリ秒）。レビューが無ければ 0。リポジトリの一覧に出す
    pub last_at: u64,
}

impl RepoData {
    /// 別のパスの分を足す（同じリポジトリの、クローン・ワークツリーの履歴）。
    pub fn add(&mut self, o: &RepoData) {
        self.reviews += o.reviews;
        self.findings += o.findings;
        self.triaged += o.triaged;
        self.memos += o.memos;
        self.open += o.open;
        self.last_at = self.last_at.max(o.last_at);
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RepoDataRow {
    pub path: String,
    #[serde(flatten)]
    pub data: RepoData,
}

/// 履歴に残っている、リポジトリの「根のパス」。サブディレクトリを渡されても、根に直す。
/// フォルダが無くなっていて直せないときは、存在する一番近い上のフォルダを実体のパス（シンボリックリンクを解いたもの）に直して、
/// 残りをつなぐ。上も解けなければ、渡されたパスのまま（末尾の `/` だけ除く）。
pub fn repo_key(path: &str) -> String {
    let trimmed = path.trim_end_matches('/');
    if Path::new(trimmed).is_file() {
        return canonicalize_lenient(path).unwrap_or_else(|| trimmed.to_string());
    }
    snapshot::toplevel(path).unwrap_or_else(|_| canonicalize_lenient(path).unwrap_or_else(|| trimmed.to_string()))
}

/// 存在する一番近い上のフォルダを `canonicalize` して、無い部分をつなぐ（フォルダが消えていても、リンク経由のパスを実体に寄せる）。
fn canonicalize_lenient(path: &str) -> Option<String> {
    let mut cur = Path::new(path.trim_end_matches('/'));
    let mut tail: Vec<std::ffi::OsString> = Vec::new();
    loop {
        if let Ok(mut real) = std::fs::canonicalize(cur) {
            for part in tail.iter().rev() {
                real.push(part);
            }
            return Some(real.to_string_lossy().into_owned());
        }
        tail.push(cur.file_name()?.to_os_string());
        cur = cur.parent()?;
        if cur.as_os_str().is_empty() {
            return None;
        }
    }
}

/// 履歴に残っている根のパスの集まり（`reviews.repo` の索引で引く）。
fn known_repos(conn: &Connection) -> Result<HashSet<String>, RepoDataError> {
    let mut stmt = conn.prepare("SELECT DISTINCT repo FROM reviews").map_err(|e| RepoDataError::ReadHistory { cause: e.to_string() })?;
    let rows = stmt.query_map([], |r| r.get::<_, String>(0)).map_err(|e| RepoDataError::ReadHistory { cause: e.to_string() })?;
    rows.collect::<Result<HashSet<_>, _>>().map_err(|e| RepoDataError::ReadHistory { cause: e.to_string() })
}

/// 根のパス `key` を、履歴にある根に合わせる。そのままあればそれ。無ければ、大文字小文字だけが違うものを探す
/// （macOS の既定のファイルシステムは、区別しない）。それも無ければ `key` のまま。
fn match_known(known: &HashSet<String>, key: String) -> String {
    if known.contains(&key) {
        return key;
    }
    known.iter().find(|k| k.eq_ignore_ascii_case(&key)).cloned().unwrap_or(key)
}

/// 同時に走らせる git の数（根の解決）。
pub const GIT_PARALLEL: usize = 8;

/// `items` の各要素に `f` を、最大 `n` 本のスレッドで並行にかけて、**元の並びのまま**結果を返す。
pub fn parallel_map<T: Sync, R: Send>(items: &[T], n: usize, f: impl Fn(&T) -> R + Sync) -> Vec<R> {
    if items.is_empty() {
        return Vec::new();
    }
    let chunk = items.len().div_ceil(n.clamp(1, items.len()));
    std::thread::scope(|s| {
        let handles: Vec<_> = items.chunks(chunk).map(|c| s.spawn(|| c.iter().map(&f).collect::<Vec<R>>())).collect();
        handles.into_iter().flat_map(|h| h.join().expect("根の解決のスレッドが止まった")).collect()
    })
}

/// 登録のパスの一覧から、それぞれの、履歴の根のパスを決める（`paths` と同じ並び）。
/// 履歴にそのままある根は、git を起動せずに使う。残りは、同じパスを 1 回だけ、並行して `repo_key`（git）で解く。
fn resolve_keys(known: &HashSet<String>, paths: &[String]) -> Vec<String> {
    let mut direct: HashMap<&str, String> = HashMap::new();
    let mut todo: Vec<&String> = Vec::new();
    for p in paths {
        let trimmed = p.trim_end_matches('/');
        if known.contains(trimmed) {
            direct.insert(p.as_str(), trimmed.to_string());
        } else if !todo.contains(&p) {
            todo.push(p);
        }
    }
    let solved: HashMap<&str, String> = todo
        .iter()
        .zip(parallel_map(&todo, GIT_PARALLEL, |p| repo_key(p)))
        .map(|(p, key)| (p.as_str(), match_known(known, key)))
        .collect();
    paths.iter().map(|p| direct.get(p.as_str()).or_else(|| solved.get(p.as_str())).cloned().expect("すべてのパスを解いた")).collect()
}

const IDS: &str = "(SELECT id FROM reviews WHERE repo = ?1)";

fn count(conn: &Connection, key: &str) -> Result<RepoData, RepoDataError> {
    let n = |sql: &str| -> Result<usize, RepoDataError> {
        conn.query_row(sql, params![key], |r| r.get::<_, i64>(0)).map(|v| v.max(0) as usize).map_err(|e| RepoDataError::Count { cause: e.to_string() })
    };
    Ok(RepoData {
        reviews: n("SELECT COUNT(*) FROM reviews WHERE repo = ?1")?,
        findings: n("SELECT COALESCE(SUM(findings_count), 0) FROM reviews WHERE repo = ?1")?,
        triaged: n(&format!("SELECT COUNT(*) FROM triage WHERE review_id IN {IDS}"))?,
        memos: n(&format!("SELECT COUNT(*) FROM finding_note WHERE memo <> '' AND review_id IN {IDS}"))?,
        open: store::open_count(conn, key)?,
        last_at: n("SELECT COALESCE(MAX(created_at), 0) FROM reviews WHERE repo = ?1")? as u64,
    })
}

/// 根のパスの集まりの、データの量。表ごとに GROUP BY で、まとめて集計する（リポジトリごとに何度も引かない）。
fn counts_for(conn: &Connection, keys: &[String]) -> Result<HashMap<String, RepoData>, RepoDataError> {
    let mut out: HashMap<String, RepoData> = HashMap::new();
    if keys.is_empty() {
        return Ok(out);
    }
    let marks = vec!["?"; keys.len()].join(",");
    let grouped = |sql: String, mut each: Box<dyn FnMut(&str, usize, usize) + '_>| -> Result<(), RepoDataError> {
        let mut stmt = conn.prepare(&sql).map_err(|e| RepoDataError::Count { cause: e.to_string() })?;
        let rows = stmt
            .query_map(rusqlite::params_from_iter(keys.iter()), |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?.max(0) as usize, r.get::<_, i64>(2)?.max(0) as usize)))
            .map_err(|e| RepoDataError::Count { cause: e.to_string() })?;
        for row in rows {
            let (k, a, b) = row.map_err(|e| RepoDataError::Count { cause: e.to_string() })?;
            each(&k, a, b);
        }
        Ok(())
    };
    // 履歴の数と、指摘の合計
    let mut by: HashMap<String, (usize, usize, usize, usize)> = HashMap::new();
    grouped(format!("SELECT repo, COUNT(*), COALESCE(SUM(findings_count), 0) FROM reviews WHERE repo IN ({marks}) GROUP BY repo"), Box::new(|k, n, f| {
        let e = by.entry(k.to_string()).or_default();
        e.0 = n;
        e.1 = f;
    }))?;
    // いちばん新しいレビューの日時
    let mut last: HashMap<String, u64> = HashMap::new();
    grouped(format!("SELECT repo, COALESCE(MAX(created_at), 0), 0 FROM reviews WHERE repo IN ({marks}) GROUP BY repo"), Box::new(|k, t, _| {
        last.insert(k.to_string(), t as u64);
    }))?;
    // 仕分けした指摘の数
    grouped(format!("SELECT r.repo, COUNT(*), 0 FROM triage t JOIN reviews r ON r.id = t.review_id WHERE r.repo IN ({marks}) GROUP BY r.repo"), Box::new(|k, n, _| {
        by.entry(k.to_string()).or_default().2 = n;
    }))?;
    // メモのある指摘の数
    grouped(format!("SELECT r.repo, COUNT(*), 0 FROM finding_note f JOIN reviews r ON r.id = f.review_id WHERE f.memo <> '' AND r.repo IN ({marks}) GROUP BY r.repo"), Box::new(|k, n, _| {
        by.entry(k.to_string()).or_default().3 = n;
    }))?;
    // 「未」の数は、履歴のあるリポジトリだけ、まとめて数える（リポジトリごとに問い合わせない）
    let with_history: Vec<String> = by.iter().filter(|(_, v)| v.0 > 0).map(|(k, _)| k.clone()).collect();
    let open_by = store::open_counts(conn, &with_history)?;
    for (k, (reviews, findings, triaged, memos)) in by {
        let open = open_by.get(&k).copied().unwrap_or(0);
        let last_at = last.get(&k).copied().unwrap_or(0);
        out.insert(k, RepoData { reviews, findings, triaged, memos, open, last_at });
    }
    Ok(out)
}

/// 各パスの、データの量（読み取りだけ）。
pub fn summaries(dir: &Path, paths: &[String]) -> Result<Vec<RepoDataRow>, RepoDataError> {
    let conn = db::open(dir)?;
    let known = known_repos(&conn)?;
    let keys = resolve_keys(&known, paths);
    let mut uniq: Vec<String> = keys.clone();
    uniq.sort();
    uniq.dedup();
    let by_key = counts_for(&conn, &uniq)?;
    Ok(paths.iter().zip(&keys).map(|(p, k)| RepoDataRow { path: p.clone(), data: by_key.get(k).cloned().unwrap_or_default() }).collect())
}

/// このリポジトリのデータを、すべて消す（登録は残す）。消した量を返す。**元に戻せない。** 本体の「データを削除」は `repos::delete_data`（登録も同じトランザクションで消す）。
#[cfg(test)]
pub fn delete_all(dir: &Path, path: &str) -> Result<RepoData, RepoDataError> {
    let key = repo_key(path);
    let conn = db::open(dir)?;
    let tx = conn.unchecked_transaction().map_err(|e| RepoDataError::BeginDelete { cause: e.to_string() })?;
    let removed = delete_in(&tx, &key)?;
    tx.commit().map_err(|e| RepoDataError::CommitDelete { cause: e.to_string() })?;
    Ok(removed)
}

/// 呼び出し側のトランザクションの中で、このリポジトリ（根のパス）のデータを消す。確定は呼び出し側。
pub fn delete_in(tx: &Connection, key: &str) -> Result<RepoData, RepoDataError> {
    let removed = count(tx, key)?;
    for table in ["triage", "triage_log", "agent_report", "finding_note"] {
        tx.execute(&format!("DELETE FROM {table} WHERE review_id IN {IDS}"), params![key]).map_err(|e| RepoDataError::DeleteTable { table: table.to_string(), cause: e.to_string() })?;
    }
    tx.execute("DELETE FROM reviews WHERE repo = ?1", params![key]).map_err(|e| RepoDataError::DeleteHistory { cause: e.to_string() })?;
    Ok(removed)
}

/// 履歴の数（根のパスで数える）。
pub fn review_count(conn: &Connection, key: &str) -> Result<usize, RepoDataError> {
    Ok(count(conn, key)?.reviews)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(tag: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("mrcr-repodata-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    fn add_review(conn: &Connection, id: &str, repo: &str, findings: i64) {
        conn.execute(
            "INSERT INTO reviews (id, created_at, repo, recipe_id, recipe_title, provider_id, provider_label, model, ok, findings_count, verified_count, duration_ms, record) \
             VALUES (?1, 1, ?2, 'bugs', '潜在バグ', 'mock', 'モック', 'mock', 1, ?3, 0, 1, '{}')",
            params![id, repo, findings],
        )
        .unwrap();
        for i in 0..findings {
            conn.execute("INSERT INTO triage (review_id, idx, state) VALUES (?1, ?2, 'fix')", params![id, i]).unwrap();
        }
        conn.execute("INSERT INTO triage_log (review_id, idx, state, at, source) VALUES (?1, 0, 'fix', 1, 'ui')", params![id]).unwrap();
        conn.execute("INSERT INTO agent_report (review_id, idx, verdict, text, reported_at, source, fetched_at) VALUES (?1, 0, 'did', 't', 1, 's', 1)", params![id]).unwrap();
        conn.execute("INSERT INTO finding_note (review_id, idx, memo) VALUES (?1, 0, 'メモ')", params![id]).unwrap();
        conn.execute("INSERT INTO finding_note (review_id, idx, memo) VALUES (?1, 1, '')", params![id]).unwrap();
    }

    fn rows(conn: &Connection, table: &str) -> i64 {
        conn.query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r.get(0)).unwrap()
    }

    #[test]
    fn last_at_is_the_newest_review_time_per_repo_and_zero_without_reviews() {
        let d = scratch("last-at");
        let conn = db::open(&d).unwrap();
        add_review(&conn, "a1", "/gone/a", 1);
        add_review(&conn, "a2", "/gone/a", 1);
        add_review(&conn, "b1", "/gone/b", 1);
        conn.execute("UPDATE reviews SET created_at = 1000 WHERE id = 'a1'", []).unwrap();
        conn.execute("UPDATE reviews SET created_at = 5000 WHERE id = 'a2'", []).unwrap();
        conn.execute("UPDATE reviews SET created_at = 300 WHERE id = 'b1'", []).unwrap();
        drop(conn);
        let paths = vec!["/gone/a".to_string(), "/gone/b".to_string(), "/gone/none".to_string()];
        let s = summaries(&d, &paths).unwrap();
        assert_eq!((s[0].data.last_at, s[1].data.last_at, s[2].data.last_at), (5000, 300, 0));
        // 同じリポジトリの別のパスを足すと、新しいほう
        let mut sum = s[1].data.clone();
        sum.add(&s[0].data);
        assert_eq!(sum.last_at, 5000);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn counts_only_this_repo_and_deletes_every_related_table_leaving_others_intact() {
        let d = scratch("delete");
        let conn = db::open(&d).unwrap();
        add_review(&conn, "a1", "/gone/a", 2);
        add_review(&conn, "a2", "/gone/a", 1);
        add_review(&conn, "b1", "/gone/b", 3);
        drop(conn);

        let paths = vec!["/gone/a/".to_string(), "/gone/b".to_string(), "/gone/none".to_string()];
        let s = summaries(&d, &paths).unwrap();
        assert_eq!(s[0].data, RepoData { reviews: 2, findings: 3, triaged: 3, memos: 2, open: 1, last_at: 1 }, "末尾の / があっても、同じ");
        assert_eq!(s[1].data.reviews, 1);
        assert_eq!(s[2].data, RepoData::default(), "履歴が無ければ、すべて 0");

        let removed = delete_all(&d, "/gone/a").unwrap();
        assert_eq!(removed, RepoData { reviews: 2, findings: 3, triaged: 3, memos: 2, open: 1, last_at: 1 });
        let conn = db::open(&d).unwrap();
        // a のものは、5 つの表のすべてから消え、b のものだけが残る
        assert_eq!(rows(&conn, "reviews"), 1);
        for table in ["triage", "triage_log", "agent_report", "finding_note"] {
            let left_of_a: i64 = conn.query_row(&format!("SELECT COUNT(*) FROM {table} WHERE review_id IN ('a1','a2')"), [], |r| r.get(0)).unwrap();
            assert_eq!(left_of_a, 0, "{table}");
            let left_of_b: i64 = conn.query_row(&format!("SELECT COUNT(*) FROM {table} WHERE review_id = 'b1'"), [], |r| r.get(0)).unwrap();
            assert!(left_of_b > 0, "{table}: 別のリポジトリのものは、残す");
        }
        assert_eq!(summaries(&d, &["/gone/a".to_string()]).unwrap()[0].data, RepoData::default());
        // もう一度消しても、エラーにならず、0 件
        assert_eq!(delete_all(&d, "/gone/a").unwrap(), RepoData::default());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_failure_in_the_middle_leaves_nothing_half_deleted() {
        let d = scratch("rollback");
        let conn = db::open(&d).unwrap();
        add_review(&conn, "a1", "/gone/a", 1);
        // 途中の表を壊して、削除を失敗させる
        conn.execute_batch("DROP TABLE agent_report; CREATE TABLE agent_report (x INTEGER);").unwrap();
        drop(conn);
        assert!(delete_all(&d, "/gone/a").is_err());
        let conn = db::open(&d).unwrap();
        assert_eq!(rows(&conn, "reviews"), 1, "失敗したら、先に消した分も、元に戻る");
        assert_eq!(rows(&conn, "triage"), 1);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn the_counting_queries_use_indexes_not_full_scans() {
        let d = scratch("plan");
        let conn = db::open(&d).unwrap();
        add_review(&conn, "a1", "/gone/a", 2);
        let plan = |sql: &str| -> String {
            let mut stmt = conn.prepare(&format!("EXPLAIN QUERY PLAN {sql}")).unwrap();
            let rows = stmt.query_map(params!["/gone/a"], |r| r.get::<_, String>(3)).unwrap();
            rows.map(|r| r.unwrap()).collect::<Vec<_>>().join(" | ")
        };
        for sql in [
            "SELECT COUNT(*) FROM reviews WHERE repo = ?1",
            "SELECT COUNT(*) FROM triage WHERE review_id IN (SELECT id FROM reviews WHERE repo = ?1)",
            "SELECT COUNT(*) FROM finding_note WHERE memo <> '' AND review_id IN (SELECT id FROM reviews WHERE repo = ?1)",
            "SELECT COUNT(*) FROM agent_report WHERE review_id IN (SELECT id FROM reviews WHERE repo = ?1)",
            "SELECT COUNT(*) FROM triage_log WHERE review_id IN (SELECT id FROM reviews WHERE repo = ?1)",
        ] {
            let p = plan(sql);
            assert!(p.contains("USING"), "索引を使う: {sql} => {p}");
            for table in ["reviews", "triage", "finding_note", "agent_report", "triage_log"] {
                assert!(!p.contains(&format!("SCAN {table}")), "{table} を全件走査しない: {sql} => {p}");
            }
        }
        drop(conn);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn many_repos_are_counted_together_and_match_the_one_by_one_counts() {
        let d = scratch("grouped");
        let conn = db::open(&d).unwrap();
        for (i, repo) in ["/gone/a", "/gone/b", "/gone/c"].iter().enumerate() {
            add_review(&conn, &format!("r{i}x"), repo, 1 + i as i64);
            add_review(&conn, &format!("r{i}y"), repo, 2);
        }
        let paths: Vec<String> = ["/gone/a/", "/gone/b", "/gone/c", "/gone/none", "/gone/a"].iter().map(|s| s.to_string()).collect();
        let s = summaries(&d, &paths).unwrap();
        for row in &s {
            assert_eq!(row.data, count(&conn, &repo_key(&row.path)).unwrap(), "{}: まとめて数えても、1 つずつ数えたものと同じ", row.path);
        }
        assert_eq!(s[0].data, s[4].data, "同じ根は、同じ結果");
        assert_eq!(s[3].data, RepoData::default());
        drop(conn);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[cfg(unix)]
    #[test]
    fn a_gone_folder_reached_through_a_symlink_or_with_different_case_still_finds_its_history() {
        let d = scratch("pathforms");
        let base = std::fs::canonicalize({
            std::fs::create_dir_all(&d).unwrap();
            &d
        })
        .unwrap();
        let real = base.join("real");
        std::fs::create_dir_all(&real).unwrap();
        std::os::unix::fs::symlink(&real, base.join("link")).unwrap();
        let conn = db::open(&d).unwrap();
        // 履歴には、実体のパスで入っている。フォルダ（proj）は、もう無い
        let stored = real.join("proj").to_string_lossy().into_owned();
        add_review(&conn, "p1", &stored, 2);
        add_review(&conn, "c1", "/gone/CaseRepo", 1);
        drop(conn);
        let via_link = base.join("link").join("proj").to_string_lossy().into_owned();
        let s = summaries(&d, &[via_link.clone(), "/gone/caserepo".to_string()]).unwrap();
        assert_eq!(s[0].data.reviews, 1, "リンク経由のパスでも、履歴が見える");
        assert_eq!(s[1].data.reviews, 1, "大文字小文字だけ違うパスでも、履歴が見える");
        assert_eq!(repo_key(&via_link), stored, "削除などに使う根のパスも、実体に寄る");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn parallel_map_keeps_the_order_and_handles_edge_sizes() {
        let items: Vec<usize> = (0..50).collect();
        assert_eq!(parallel_map(&items, 8, |x| x * 2), (0..50).map(|x| x * 2).collect::<Vec<_>>(), "元の並びのまま");
        assert_eq!(parallel_map(&items, 1, |x| *x), items, "1 本でも同じ");
        assert_eq!(parallel_map(&items, 1000, |x| *x), items, "要素より多くのスレッドを求めても、同じ");
        assert!(parallel_map(&[] as &[usize], 8, |x| *x).is_empty());
        assert_eq!(parallel_map(&[7usize], 8, |x| *x + 1), vec![8]);
    }

    #[test]
    fn many_paths_without_history_resolve_in_order_and_the_same_as_one_by_one() {
        let d = scratch("many-unknown");
        let conn = db::open(&d).unwrap();
        add_review(&conn, "k1", "/gone/known", 2);
        drop(conn);
        // 履歴の無いパスを、多数（重複・末尾の / を含む）。履歴のあるパスと混ぜる
        let mut paths: Vec<String> = (0..40).map(|i| format!("/gone/unknown{i}")).collect();
        paths.push("/gone/known/".into());
        paths.push("/gone/unknown3/".into());
        paths.push("/gone/unknown3".into());
        let s = summaries(&d, &paths).unwrap();
        assert_eq!(s.len(), paths.len());
        for (row, p) in s.iter().zip(&paths) {
            assert_eq!(&row.path, p, "並びは、渡した順");
            let expect = if p.trim_end_matches('/') == "/gone/known" { 1 } else { 0 };
            assert_eq!(row.data.reviews, expect, "{p}");
        }
        let known: HashSet<String> = ["/gone/known".to_string()].into();
        let one_by_one: Vec<String> = paths.iter().map(|p| match_known(&known, if known.contains(p.trim_end_matches('/')) { p.trim_end_matches('/').to_string() } else { repo_key(p) })).collect();
        assert_eq!(resolve_keys(&known, &paths), one_by_one, "並行に解いても、1 つずつ解いたものと同じ");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn match_known_prefers_the_exact_root_then_a_case_only_difference_and_otherwise_keeps_the_key() {
        let known: HashSet<String> = ["/Gone/Known".to_string(), "/gone/other".to_string()].into();
        assert_eq!(match_known(&known, "/Gone/Known".into()), "/Gone/Known", "そのままあれば、それ");
        assert_eq!(match_known(&known, "/gone/known".into()), "/Gone/Known", "大文字小文字だけ違うなら、履歴にある根に寄せる");
        assert_eq!(match_known(&known, "/GONE/KNOWN".into()), "/Gone/Known");
        assert_eq!(match_known(&known, "/gone/unknown".into()), "/gone/unknown", "履歴に無ければ、そのまま");
        // 完全に一致するものが、大文字小文字だけ違うものより、優先される（別のリポジトリを取り違えない）
        let both: HashSet<String> = ["/a/Repo".to_string(), "/a/repo".to_string()].into();
        assert_eq!(match_known(&both, "/a/repo".into()), "/a/repo");
        assert_eq!(match_known(&both, "/a/Repo".into()), "/a/Repo");
        assert_eq!(match_known(&HashSet::new(), "/x".into()), "/x");
    }

    #[test]
    fn a_path_that_differs_only_in_case_from_the_history_shows_that_history_in_the_summary() {
        // 履歴に /Gone/Known があるとき、/gone/known を渡しても、同じ根として履歴の件数が出る（0 件に見えない）
        let d = scratch("case-known");
        let conn = db::open(&d).unwrap();
        add_review(&conn, "k1", "/Gone/Known", 2);
        drop(conn);
        let s = summaries(&d, &["/gone/known".to_string(), "/Gone/Known".to_string(), "/gone/none".to_string()]).unwrap();
        assert_eq!((s[0].data.reviews, s[1].data.reviews, s[2].data.reviews), (1, 1, 0));
        assert_eq!(s[0].data, s[1].data, "大文字小文字だけ違うパスも、同じ結果");
        let _ = std::fs::remove_dir_all(&d);
    }
}
