//! SQLite の入口。履歴（reviews）と仕分け（triage）を持つ。
//!
//! 呼び出しごとに接続を開く（この規模なら十分速く、状態を持たずに済む）。WAL と busy_timeout で、
//! 画面からの操作と実行中のレビューが同時に書いても待ち合わせる。
//!
//! 以前の版の `reviews.jsonl` と `triage.json` は、初回に一度だけ取り込む。元のファイルは消さない。

use crate::store::ReviewRecord;
use rusqlite::{params, Connection};
use std::collections::HashMap;
use std::path::Path;
use std::time::Duration;

const SCHEMA_VERSION: i64 = 6;
const FILE: &str = "mrcodereview.sqlite3";
const LEGACY_FLAG: &str = "imported_legacy_json";

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS reviews (
  id                 TEXT PRIMARY KEY,
  created_at         INTEGER NOT NULL,
  repo               TEXT NOT NULL,
  recipe_id          TEXT NOT NULL,
  recipe_title       TEXT NOT NULL,
  provider_id        TEXT NOT NULL,
  provider_label     TEXT NOT NULL,
  model              TEXT NOT NULL,
  ok                 INTEGER NOT NULL,
  findings_count     INTEGER NOT NULL,
  verified_count     INTEGER NOT NULL,
  input_tokens       INTEGER,
  output_tokens      INTEGER,
  cache_read_tokens  INTEGER,
  cache_write_tokens INTEGER,
  cost_usd           REAL,
  duration_ms        INTEGER NOT NULL,
  record             TEXT NOT NULL,
  -- 同じリポジトリ・同じ観点の中の連番（「潜在バグ_1」の 1）。履歴を消しても、他の番号は変わらない
  seq                INTEGER,
  -- 採番時に決めた「日」（その時点の端末の時刻帯での日付）。あとから時刻帯が変わっても、保存済みの日は動かさない
  day                TEXT
);
CREATE INDEX IF NOT EXISTS reviews_repo_recipe ON reviews (repo, recipe_id, created_at DESC);
CREATE INDEX IF NOT EXISTS reviews_created ON reviews (created_at DESC);

-- 登録リポジトリ（構想書 §8）。枠は、この表の行数。解除（hidden=1）した行も数える。position が小さいほど上。
CREATE TABLE IF NOT EXISTS repos (
  id           TEXT PRIMARY KEY,
  path         TEXT NOT NULL,
  name         TEXT,
  hidden       INTEGER NOT NULL DEFAULT 0,
  first_commit TEXT,
  position     INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS triage (
  review_id TEXT NOT NULL,
  idx       INTEGER NOT NULL,
  state     TEXT NOT NULL,
  PRIMARY KEY (review_id, idx)
);

-- 仕分けの履歴。仕分けを変えるたびに 1 行足す（古い行は消さない）。いつ・何にしたか・そのときのリポジトリの HEAD。
CREATE TABLE IF NOT EXISTS triage_log (
  id        INTEGER PRIMARY KEY AUTOINCREMENT,
  review_id TEXT NOT NULL,
  idx       INTEGER NOT NULL,
  state     TEXT NOT NULL,
  at        INTEGER NOT NULL,
  head      TEXT,
  source    TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS triage_log_review ON triage_log (review_id, idx, id);

-- エージェントの「対応の報告」（会話の記録から取り込んだ、申告）。指摘ごとに、一番新しい 1 件。
CREATE TABLE IF NOT EXISTS agent_report (
  review_id   TEXT NOT NULL,
  idx         INTEGER NOT NULL,
  verdict     TEXT NOT NULL,
  text        TEXT NOT NULL,
  reported_at INTEGER NOT NULL,
  source      TEXT NOT NULL,
  fetched_at  INTEGER NOT NULL,
  PRIMARY KEY (review_id, idx)
);

-- 指摘ごとの対応メモと、対応済みの印。
CREATE TABLE IF NOT EXISTS finding_note (
  review_id TEXT NOT NULL,
  idx       INTEGER NOT NULL,
  memo      TEXT NOT NULL DEFAULT '',
  memo_at   INTEGER,
  done_at   INTEGER,
  done_head TEXT,
  PRIMARY KEY (review_id, idx)
);

-- 連番の最終値。日ごと（その日の 0:00〜23:59）の採番。履歴の最新を消しても、同じ番号を使い回さないために、記録とは別に持つ。
CREATE TABLE IF NOT EXISTS review_seq (
  repo      TEXT NOT NULL,
  recipe_id TEXT NOT NULL,
  day       TEXT NOT NULL,
  last      INTEGER NOT NULL,
  PRIMARY KEY (repo, recipe_id, day)
);

CREATE TABLE IF NOT EXISTS meta (
  key   TEXT PRIMARY KEY,
  value TEXT NOT NULL
);
";

/// 現在の時刻（UNIX ミリ秒）。
pub fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

/// データベースを開く・移す・取り込む途中の「何をしていたか」。表示の言語は、画面に出す直前（`DbError::message`）で決める。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    CreateDir,
    Open,
    CreateTables,
    MigrateBegin,
    InspectColumns,
    AddSeq,
    AddDay,
    FillDay,
    ReadReviewSeq,
    DropReviewSeq,
    CreateReviewSeq,
    CarryReviewSeq,
    MigrateCommit,
    AssignSeq,
    CommitSeq,
    ImportBegin,
    ImportTriage,
    ImportCommit,
    WriteMeta,
    /// 言語に依らない（SQLite の語そのもの）
    BusyTimeout,
    JournalMode,
    UserVersion,
}

/// `db.rs` の失敗。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DbError {
    /// 何をしていたか＋原因（SQLite・OS の文。翻訳しない）
    Step { step: Step, cause: String },
    /// 新しい版のアプリが作ったデータベース
    NewerSchema { version: i64, supported: i64 },
    /// 履歴（`store.rs`）の失敗（以前のファイルを取り込む途中）
    Store(Box<crate::store::StoreError>),
    /// まだ型にしていないモジュールの失敗（文のまま）
    Other(String),
}

impl DbError {
    pub fn message(&self, lang: crate::i18n::Lang) -> String {
        let t = &lang.texts().db;
        match self {
            DbError::Step { step, cause } => {
                let what = match step {
                    Step::CreateDir => t.create_dir,
                    Step::Open => t.open,
                    Step::CreateTables => t.create_tables,
                    Step::MigrateBegin => t.migrate_begin,
                    Step::InspectColumns => t.inspect_columns,
                    Step::AddSeq => t.add_seq,
                    Step::AddDay => t.add_day,
                    Step::FillDay => t.fill_day,
                    Step::ReadReviewSeq => t.read_review_seq,
                    Step::DropReviewSeq => t.drop_review_seq,
                    Step::CreateReviewSeq => t.create_review_seq,
                    Step::CarryReviewSeq => t.carry_review_seq,
                    Step::MigrateCommit => t.migrate_commit,
                    Step::AssignSeq => t.assign_seq,
                    Step::CommitSeq => t.commit_seq,
                    Step::ImportBegin => t.import_begin,
                    Step::ImportTriage => t.import_triage,
                    Step::ImportCommit => t.import_commit,
                    Step::WriteMeta => t.write_meta,
                    Step::BusyTimeout => "busy_timeout",
                    Step::JournalMode => "journal_mode",
                    Step::UserVersion => "user_version",
                };
                format!("{what}: {cause}")
            }
            DbError::NewerSchema { version, supported } => crate::i18n::fill(t.newer_schema, &[("version", &version.to_string()), ("supported", &supported.to_string())]),
            DbError::Store(e) => e.message(lang),
            DbError::Other(s) => s.clone(),
        }
    }

    /// 日本語で文にする。次のどちらかのときだけ使う: ① エージェントが読む出力（日本語で固定・範囲外）、② 呼び出し元を、まだ型にしていない所
    /// （②は、その呼び出し元を型にしたときに、外す。`grep into_ja` で数えられる）。
    pub fn into_ja(self) -> String {
        self.message(crate::i18n::Lang::Ja)
    }
}

impl From<String> for DbError {
    fn from(s: String) -> Self {
        DbError::Other(s)
    }
}

fn e<T: std::fmt::Display>(step: Step) -> impl FnOnce(T) -> DbError {
    move |err| DbError::Step { step, cause: err.to_string() }
}

pub fn open(dir: &Path) -> Result<Connection, DbError> {
    std::fs::create_dir_all(dir).map_err(e(Step::CreateDir))?;
    let conn = Connection::open(dir.join(FILE)).map_err(e(Step::Open))?;
    conn.busy_timeout(Duration::from_secs(5)).map_err(e(Step::BusyTimeout))?;
    conn.query_row("PRAGMA journal_mode=WAL", [], |r| r.get::<_, String>(0))
        .map_err(e(Step::JournalMode))?;

    let version: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0)).map_err(e(Step::UserVersion))?;
    if version > SCHEMA_VERSION {
        return Err(DbError::NewerSchema { version, supported: SCHEMA_VERSION });
    }
    conn.execute_batch(SCHEMA).map_err(e(Step::CreateTables))?;
    if version < SCHEMA_VERSION {
        // 列の追加・日ごと連番の振り直し・版の更新は、1 つのトランザクション。途中で失敗したら、すべて元に戻す
        let tx = conn.unchecked_transaction().map_err(e(Step::MigrateBegin))?;
        let has_seq: bool = tx
            .prepare("SELECT 1 FROM pragma_table_info('reviews') WHERE name = 'seq'")
            .and_then(|mut s| s.exists([]))
            .map_err(e(Step::InspectColumns))?;
        if !has_seq {
            tx.execute("ALTER TABLE reviews ADD COLUMN seq INTEGER", []).map_err(e(Step::AddSeq))?;
        }
        let has_review_day: bool = tx
            .prepare("SELECT 1 FROM pragma_table_info('reviews') WHERE name = 'day'")
            .and_then(|mut s| s.exists([]))
            .map_err(e(Step::InspectColumns))?;
        if !has_review_day {
            tx.execute("ALTER TABLE reviews ADD COLUMN day TEXT", []).map_err(e(Step::AddDay))?;
        }
        tx.execute("UPDATE reviews SET day = date(created_at / 1000, 'unixepoch', 'localtime') WHERE day IS NULL", [])
            .map_err(e(Step::FillDay))?;
        let has_day: bool = tx
            .prepare("SELECT 1 FROM pragma_table_info('review_seq') WHERE name = 'day'")
            .and_then(|mut s| s.exists([]))
            .map_err(e(Step::InspectColumns))?;
        if !has_day {
            // 旧形式（日の無い最終値）は、捨てずに引き継ぐ。消した最新の番号を、また使わないため。
            // 日は分からないので、そのリポジトリ・観点の最新の記録の日（記録が無ければ今日）に置く
            let old: Vec<(String, String, i64)> = {
                let mut st = tx.prepare("SELECT repo, recipe_id, last FROM review_seq").map_err(e(Step::ReadReviewSeq))?;
                let rows = st
                    .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
                    .map_err(e(Step::ReadReviewSeq))?;
                rows.collect::<Result<_, _>>().map_err(e(Step::ReadReviewSeq))?
            };
            tx.execute("DROP TABLE IF EXISTS review_seq", []).map_err(e(Step::DropReviewSeq))?;
            tx.execute(
                "CREATE TABLE review_seq (
                  repo      TEXT NOT NULL,
                  recipe_id TEXT NOT NULL,
                  day       TEXT NOT NULL,
                  last      INTEGER NOT NULL,
                  PRIMARY KEY (repo, recipe_id, day)
                )",
                [],
            )
            .map_err(e(Step::CreateReviewSeq))?;
            for (repo, recipe, last) in old {
                tx.execute(
                    "INSERT INTO review_seq (repo, recipe_id, day, last)
                     VALUES (?1, ?2,
                        COALESCE((SELECT day FROM reviews WHERE repo = ?1 AND recipe_id = ?2 ORDER BY created_at DESC, rowid DESC LIMIT 1),
                                 date('now', 'localtime')),
                        ?3)
                     ON CONFLICT (repo, recipe_id, day) DO UPDATE SET last = MAX(last, excluded.last)",
                    params![repo, recipe, last],
                )
                .map_err(e(Step::CarryReviewSeq))?;
            }
        }
        backfill_seq_daily_in(&tx)?;
        tx.pragma_update(None, "user_version", SCHEMA_VERSION).map_err(e(Step::UserVersion))?;
        tx.commit().map_err(e(Step::MigrateCommit))?;
    }
    import_legacy(&conn, dir)?;
    Ok(conn)
}

/// 番号の無い記録にだけ、同じリポジトリ・同じ観点・同じ日の中で、実行時刻の順に日ごと連番を振る（すでにある番号は、変えない）。
/// 連番の最終値（review_seq）も、ここで揃える。何度呼んでも、振り直さない。
pub(crate) fn backfill_seq(conn: &Connection) -> Result<(), DbError> {
    let tx = conn.unchecked_transaction().map_err(e(Step::AssignSeq))?;
    backfill_seq_daily_in(&tx)?;
    tx.commit().map_err(e(Step::CommitSeq))
}

/// `backfill_seq` の中身。トランザクションは呼んだ側が持つ。
fn backfill_seq_daily_in(tx: &Connection) -> Result<(), DbError> {
    let w = |err: rusqlite::Error| DbError::Step { step: Step::AssignSeq, cause: err.to_string() };
    tx.execute("UPDATE reviews SET day = date(created_at / 1000, 'unixepoch', 'localtime') WHERE day IS NULL", []).map_err(w)?;
    // (リポジトリ, 観点, 日) ごとの、いま使われている最大の番号（履歴の最大値と、記録した最終値の大きいほう）
    let mut max: HashMap<(String, String, String), i64> = HashMap::new();
    {
        let mut st = tx
            .prepare(
                "SELECT repo, recipe_id, day, MAX(m) FROM (
                    SELECT repo, recipe_id, day, MAX(seq) AS m FROM reviews WHERE seq IS NOT NULL GROUP BY repo, recipe_id, day
                    UNION ALL
                    SELECT repo, recipe_id, day, last AS m FROM review_seq
                 ) GROUP BY repo, recipe_id, day",
            )
            .map_err(w)?;
        let rows = st
            .query_map([], |r| Ok(((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?), r.get::<_, i64>(3)?)))
            .map_err(w)?;
        for row in rows {
            let (k, v) = row.map_err(w)?;
            max.insert(k, v);
        }
    }
    let todo: Vec<(i64, String, String, String)> = {
        let mut st = tx
            .prepare("SELECT rowid, repo, recipe_id, day FROM reviews WHERE seq IS NULL ORDER BY repo, recipe_id, day, created_at, rowid")
            .map_err(w)?;
        let rows = st.query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))).map_err(w)?;
        rows.collect::<Result<_, _>>().map_err(w)?
    };
    for (rowid, repo, recipe, day) in todo {
        let n = max.entry((repo, recipe, day)).or_insert(0);
        *n += 1;
        // 記録の JSON にも入れる（壊れた JSON は、触らない）
        tx.execute(
            "UPDATE reviews SET seq = ?1, record = CASE WHEN json_valid(record) THEN json_set(record, '$.seq', ?1) ELSE record END WHERE rowid = ?2",
            params![*n, rowid],
        )
        .map_err(w)?;
    }
    for ((repo, recipe, day), last) in &max {
        tx.execute(
            "INSERT INTO review_seq (repo, recipe_id, day, last) VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT (repo, recipe_id, day) DO UPDATE SET last = MAX(last, excluded.last)",
            params![repo, recipe, day, last],
        )
        .map_err(w)?;
    }
    Ok(())
}

/// 以前の JSONL / JSON を、初回だけ取り込む。壊れた行は飛ばす。取り込み済みの印は meta に残す。
fn import_legacy(conn: &Connection, dir: &Path) -> Result<(), DbError> {
    let done: Option<String> = conn
        .query_row("SELECT value FROM meta WHERE key = ?1", [LEGACY_FLAG], |r| r.get(0))
        .ok();
    if done.is_some() {
        return Ok(());
    }
    let jsonl = dir.join("reviews.jsonl");
    let triage_json = dir.join("triage.json");
    if jsonl.exists() || triage_json.exists() {
        let tx = conn.unchecked_transaction().map_err(e(Step::ImportBegin))?;
        if let Ok(text) = std::fs::read_to_string(&jsonl) {
            for rec in text.lines().filter_map(|l| serde_json::from_str::<ReviewRecord>(l).ok()) {
                crate::store::insert(&tx, &rec, true).map_err(|e| DbError::Store(Box::new(e)))?;
            }
        }
        if let Ok(text) = std::fs::read_to_string(&triage_json) {
            if let Ok(map) = serde_json::from_str::<HashMap<String, Vec<String>>>(&text) {
                for (id, states) in map {
                    for (i, s) in states.iter().enumerate() {
                        if crate::triage::is_stored_state(s) {
                            tx.execute(
                                "INSERT OR IGNORE INTO triage (review_id, idx, state) VALUES (?1, ?2, ?3)",
                                params![id, i as i64, s],
                            )
                            .map_err(e(Step::ImportTriage))?;
                        }
                    }
                }
            }
        }
        tx.commit().map_err(e(Step::ImportCommit))?;
        backfill_seq(conn)?;
    }
    conn.execute("INSERT OR IGNORE INTO meta (key, value) VALUES (?1, '1')", [LEGACY_FLAG])
        .map_err(e(Step::WriteMeta))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(tag: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("mrcr-db-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    #[test]
    fn creates_schema_and_sets_version() {
        let d = scratch("schema");
        let conn = open(&d).unwrap();
        let v: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0)).unwrap();
        assert_eq!(v, SCHEMA_VERSION);
        let tables: Vec<String> = conn
            .prepare("SELECT name FROM sqlite_master WHERE type='table' ORDER BY name")
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .flatten()
            .collect();
        for t in ["meta", "reviews", "triage"] {
            assert!(tables.iter().any(|x| x == t), "{t}");
        }
        // 2 回目に開いても壊れない
        drop(open(&d).unwrap());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn refuses_a_database_from_a_newer_app() {
        let d = scratch("newer");
        let conn = open(&d).unwrap();
        conn.pragma_update(None, "user_version", SCHEMA_VERSION + 1).unwrap();
        drop(conn);
        let err = open(&d).unwrap_err();
        assert!(matches!(err, DbError::NewerSchema { .. }), "{err:?}");
        assert!(err.message(crate::i18n::Lang::Ja).contains("新しい版"), "{err:?}");
        let _ = std::fs::remove_dir_all(&d);
    }

    fn raw_insert(conn: &Connection, id: &str, at: i64, repo: &str, recipe: &str, record: &str) {
        conn.execute(
            "INSERT INTO reviews (id, created_at, repo, recipe_id, recipe_title, provider_id, provider_label, model, ok, findings_count, verified_count, duration_ms, record) \
             VALUES (?1, ?2, ?3, ?4, 't', 'p', 'p', 'm', 1, 0, 0, 0, ?5)",
            params![id, at, repo, recipe, record],
        )
        .unwrap();
    }

    fn seq_col(conn: &Connection, id: &str) -> Option<i64> {
        conn.query_row("SELECT seq FROM reviews WHERE id = ?1", [id], |r| r.get(0)).unwrap()
    }

    #[test]
    fn migration_survives_a_broken_record_and_a_column_that_already_exists() {
        let d = scratch("seq-broken");
        {
            // seq 列が、すでにある（新しい表の形）まま、版だけ古い・番号が無い・壊れた JSON の行が 1 件混ざる
            let conn = open(&d).unwrap();
            let rec = |id: &str, at: u64| {
                let mut r = crate::store::sample_record(id, at);
                r.repo = "/r".into();
                r.recipe.id = "bugs".into();
                serde_json::to_string(&r).unwrap()
            };
            raw_insert(&conn, "a", 10, "/r", "bugs", &rec("a", 10));
            raw_insert(&conn, "broken", 20, "/r", "bugs", "これは JSON ではない");
            raw_insert(&conn, "c", 30, "/r", "bugs", &rec("c", 30));
            conn.pragma_update(None, "user_version", 3).unwrap();
        }
        let conn = open(&d).expect("壊れた記録が 1 件あっても、列がすでにあっても、開ける");
        assert_eq!((seq_col(&conn, "a"), seq_col(&conn, "broken"), seq_col(&conn, "c")), (Some(1), Some(2), Some(3)), "壊れた行も数に入れ、他の行の番号は実行時刻の順で正しい");
        let json: String = conn.query_row("SELECT record FROM reviews WHERE id = 'broken'", [], |r| r.get(0)).unwrap();
        assert_eq!(json, "これは JSON ではない", "壊れた JSON は、触らない");
        let ok: String = conn.query_row("SELECT json_extract(record, '$.seq') FROM reviews WHERE id = 'c'", [], |r| r.get::<_, i64>(0).map(|n| n.to_string())).unwrap();
        assert_eq!(ok, "3", "読める記録の JSON には、番号が入る");
        let last: i64 = conn.query_row("SELECT last FROM review_seq WHERE repo = '/r' AND recipe_id = 'bugs'", [], |r| r.get(0)).unwrap();
        assert_eq!(last, 3);
        let v: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0)).unwrap();
        assert_eq!(v, SCHEMA_VERSION);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_failed_migration_rolls_back_everything_and_is_retried_cleanly() {
        let d = scratch("seq-rollback");
        {
            let conn = open(&d).unwrap();
            raw_insert(&conn, "a", 10, "/r", "bugs", "{}");
            // 古い形に戻す: 列が無く、版が 3
            conn.execute("ALTER TABLE reviews DROP COLUMN seq", []).unwrap();
            conn.pragma_update(None, "user_version", 3).unwrap();
            // 連番を振る UPDATE を失敗させる
            conn.execute_batch("CREATE TRIGGER fail_update BEFORE UPDATE ON reviews BEGIN SELECT RAISE(FAIL, 'boom'); END;").unwrap();
        }
        assert!(open(&d).is_err(), "移行に失敗したら、エラー（半端な状態で開かない）");
        {
            let raw = Connection::open(d.join(FILE)).unwrap();
            let v: i64 = raw.query_row("PRAGMA user_version", [], |r| r.get(0)).unwrap();
            let has_seq: bool = raw.prepare("SELECT 1 FROM pragma_table_info('reviews') WHERE name = 'seq'").unwrap().exists([]).unwrap();
            assert_eq!((v, has_seq), (3, false), "列の追加も、版の更新も、元に戻っている");
            raw.execute_batch("DROP TRIGGER fail_update").unwrap();
        }
        let conn = open(&d).expect("原因を取り除けば、そのまま、やり直せる");
        assert_eq!(seq_col(&conn, "a"), Some(1));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn migration_from_schema_v5_adds_day_column_to_reviews_and_fills_dates() {
        let d = scratch("migrate-v5-to-v6");
        {
            let conn = open(&d).unwrap();
            // スキーマ 5 の状態を作る: reviews に day 列がない、user_version = 5
            raw_insert(&conn, "r1", 1700000000000, "/r", "bugs", "{}");
            conn.execute("ALTER TABLE reviews DROP COLUMN day", []).unwrap();
            conn.pragma_update(None, "user_version", 5).unwrap();
        }
        // 開き直すとスキーマ 6 へ移行する
        let conn = open(&d).expect("スキーマ 5 から 6 への移行が成功する");
        let v: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0)).unwrap();
        assert_eq!(v, 6, "user_version が 6 に更新される");
        let has_day: bool = conn
            .prepare("SELECT 1 FROM pragma_table_info('reviews') WHERE name = 'day'")
            .unwrap()
            .exists([])
            .unwrap();
        assert!(has_day, "reviews テーブルに day 列が存在する");
        let day: String = conn.query_row("SELECT day FROM reviews WHERE id = 'r1'", [], |r| r.get(0)).unwrap();
        assert_eq!(day.len(), 10, "day 列に YYYY-MM-DD 形式の日付が補填されている");

        // 二重移行（版 6 の DB を再度開く）しても何も壊れない
        drop(conn);
        let conn2 = open(&d).expect("版 6 の DB を再オープンできる");
        let v2: i64 = conn2.query_row("PRAGMA user_version", [], |r| r.get(0)).unwrap();
        assert_eq!(v2, 6);
        let day2: String = conn2.query_row("SELECT day FROM reviews WHERE id = 'r1'", [], |r| r.get(0)).unwrap();
        assert_eq!(day2, day);

        let _ = std::fs::remove_dir_all(&d);
    }

    // ── DbError: 言語の検査 ──

    fn every_step() -> Vec<Step> {
        vec![
            Step::CreateDir,
            Step::Open,
            Step::CreateTables,
            Step::MigrateBegin,
            Step::InspectColumns,
            Step::AddSeq,
            Step::AddDay,
            Step::FillDay,
            Step::ReadReviewSeq,
            Step::DropReviewSeq,
            Step::CreateReviewSeq,
            Step::CarryReviewSeq,
            Step::MigrateCommit,
            Step::AssignSeq,
            Step::CommitSeq,
            Step::ImportBegin,
            Step::ImportTriage,
            Step::ImportCommit,
            Step::WriteMeta,
            Step::BusyTimeout,
            Step::JournalMode,
            Step::UserVersion,
        ]
    }

    /// 種類ごとの番号。**ワイルドカードを置かない**ので、`Step` に種類を足すと、ここがコンパイルできなくなる。
    fn kind(s: &Step) -> usize {
        match s {
            Step::CreateDir => 0,
            Step::Open => 1,
            Step::CreateTables => 2,
            Step::MigrateBegin => 3,
            Step::InspectColumns => 4,
            Step::AddSeq => 5,
            Step::AddDay => 6,
            Step::FillDay => 7,
            Step::ReadReviewSeq => 8,
            Step::DropReviewSeq => 9,
            Step::CreateReviewSeq => 10,
            Step::CarryReviewSeq => 11,
            Step::MigrateCommit => 12,
            Step::AssignSeq => 13,
            Step::CommitSeq => 14,
            Step::ImportBegin => 15,
            Step::ImportTriage => 16,
            Step::ImportCommit => 17,
            Step::WriteMeta => 18,
            Step::BusyTimeout => 19,
            Step::JournalMode => 20,
            Step::UserVersion => 21,
        }
    }

    fn has_japanese(s: &str) -> bool {
        s.chars().any(|c| ('\u{3040}'..='\u{30ff}').contains(&c) || ('\u{4e00}'..='\u{9fff}').contains(&c))
    }

    #[test]
    fn the_list_of_every_step_covers_every_kind() {
        let mut ids: Vec<usize> = every_step().iter().map(kind).collect();
        ids.sort_unstable();
        assert_eq!(ids, (0..22).collect::<Vec<_>>(), "`every_step()` に、足し忘れ・重複があります");
    }

    #[test]
    fn every_step_in_english_has_no_japanese_and_keeps_the_cause_as_is() {
        for step in every_step() {
            let e = DbError::Step { step, cause: "x-cause".into() };
            let en = e.message(crate::i18n::Lang::En);
            assert!(!has_japanese(&en), "{step:?} => {en}");
            assert!(en.ends_with(": x-cause"), "原因が、そのまま続くこと: {en}");
            assert!(!en.contains('{') && !en.contains('}'), "{en}");
        }
        let en = DbError::NewerSchema { version: 9, supported: 4 }.message(crate::i18n::Lang::En);
        assert!(!has_japanese(&en) && en.contains("9 > 4"), "{en}");
    }

    #[test]
    fn japanese_messages_are_unchanged_from_before_the_conversion() {
        let ja = |step, cause: &str| DbError::Step { step, cause: cause.into() }.into_ja();
        assert_eq!(ja(Step::CreateDir, "c"), "保存先を作れない: c");
        assert_eq!(ja(Step::Open, "c"), "データベースを開けない: c");
        assert_eq!(ja(Step::AssignSeq, "c"), "連番を振れない: c");
        assert_eq!(ja(Step::CommitSeq, "c"), "連番を確定できない: c");
        assert_eq!(ja(Step::ReadReviewSeq, "c"), "review_seq を読めない: c");
        assert_eq!(ja(Step::BusyTimeout, "c"), "busy_timeout: c");
        assert_eq!(ja(Step::UserVersion, "c"), "user_version: c");
        assert_eq!(
            DbError::NewerSchema { version: 9, supported: 4 }.into_ja(),
            "新しい版のアプリが作ったデータベースです（スキーマ 9 > 4）。このアプリを更新してください"
        );
    }

    #[test]
    fn a_real_failure_to_create_the_folder_has_the_right_kind_and_is_english_when_asked() {
        let d = scratch("notdir");
        std::fs::create_dir_all(d.parent().unwrap()).unwrap();
        std::fs::write(&d, "a file, not a folder").unwrap();
        let e = open(&d.join("sub")).unwrap_err();
        assert!(matches!(e, DbError::Step { step: Step::CreateDir, .. }), "{e:?}");
        let en = e.message(crate::i18n::Lang::En);
        assert!(en.starts_with("Cannot create the data folder: "), "{en}");
        assert!(!has_japanese(&en), "{en}");
        let _ = std::fs::remove_file(&d);
    }
}
