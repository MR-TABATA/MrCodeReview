//! レビューの記録。1 回の実行 = reviews の 1 行。失敗した実行も、送った内容ごと残す。
//!
//! 記録の全文は `record` 列に JSON で持つ（形が増えても表を作り直さない）。
//! 検索・集計に使う項目（リポジトリ・観点・トークンなど）は、別の列に出してある。

use crate::carry::{Carry, Fate};
use crate::db;
use crate::findings::Finding;
use crate::provider::{ProviderInfo, Usage};
use crate::recipe::Recipe;
use crate::snapshot::{Excluded, Snapshot};
use rusqlite::{params, Connection};
use serde::{Deserialize, Serialize};
use std::path::Path;

use crate::i18n::{fill, Lang};

/// 履歴（`store.rs`）の失敗。表示の言語は、画面に出す直前（`message`）で決める。原因（SQLite・JSON の文）は、そのまま続ける。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StoreError {
    WriteHistory { cause: String },
    WriteHistoryRange { created_at: u64 },
    WriteHistoryNoDate { created: i64 },
    SeqTooBig,
    ReadHistory { cause: String },
    RecordUnreadable { id: String, cause: String },
    ReviewUnreadable { id: String, cause: String },
    ReadHistoryRecord { cause: String },
    ReadHistoryShort { cause: String },
    CountTriage { cause: String },
    DeleteBegin { cause: String },
    DeleteTable { table: String, cause: String },
    DeleteHandoffMark { cause: String },
    DeleteReview { cause: String },
    DeleteCommit { cause: String },
    /// データベースを開く・移す途中の失敗
    Db(crate::db::DbError),
    /// まだ型にしていないモジュールの失敗（文のまま）
    Other(String),
}

impl StoreError {
    pub fn message(&self, lang: Lang) -> String {
        let t = &lang.texts().store;
        match self {
            StoreError::WriteHistory { cause } => fill(t.write_history, &[("cause", cause)]),
            StoreError::WriteHistoryRange { created_at } => fill(t.write_history_range, &[("created_at", &created_at.to_string())]),
            StoreError::WriteHistoryNoDate { created } => fill(t.write_history_no_date, &[("created", &created.to_string())]),
            StoreError::SeqTooBig => t.seq_too_big.to_string(),
            StoreError::ReadHistory { cause } => fill(t.read_history, &[("cause", cause)]),
            StoreError::RecordUnreadable { id, cause } => fill(t.record_unreadable, &[("id", id), ("cause", cause)]),
            StoreError::ReviewUnreadable { id, cause } => fill(t.review_unreadable, &[("id", id), ("cause", cause)]),
            StoreError::ReadHistoryRecord { cause } => fill(t.read_history_record, &[("cause", cause)]),
            StoreError::ReadHistoryShort { cause } => fill(t.read_history_short, &[("cause", cause)]),
            StoreError::CountTriage { cause } => fill(t.count_triage, &[("cause", cause)]),
            StoreError::DeleteBegin { cause } => fill(t.delete_begin, &[("cause", cause)]),
            StoreError::DeleteTable { table, cause } => fill(t.delete_table, &[("table", table), ("cause", cause)]),
            StoreError::DeleteHandoffMark { cause } => fill(t.delete_handoff_mark, &[("cause", cause)]),
            StoreError::DeleteReview { cause } => fill(t.delete_review, &[("cause", cause)]),
            StoreError::DeleteCommit { cause } => fill(t.delete_commit, &[("cause", cause)]),
            StoreError::Db(e) => e.message(lang),
            StoreError::Other(s) => s.clone(),
        }
    }

    /// 日本語で文にする。エージェントが読む出力（日本語で固定・範囲外）か、呼び出し元をまだ型にしていない所だけで使う（`grep into_ja`）。
    pub fn into_ja(self) -> String {
        self.message(Lang::Ja)
    }
}

impl From<crate::db::DbError> for StoreError {
    fn from(e: crate::db::DbError) -> Self {
        StoreError::Db(e)
    }
}

impl From<String> for StoreError {
    fn from(s: String) -> Self {
        StoreError::Other(s)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SnapshotRecord {
    pub head: String,
    /// レビューしたときのブランチ名。古い記録・detached HEAD・文書レビューには無い。
    /// 古い版のアプリは、この項目を知らなくても、読み捨てて、記録を読める（`deny_unknown_fields` は付けていない）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<String>,
    /// 比較元。古い記録には無い（そのときは、`HEAD` との比較）。
    #[serde(default)]
    pub base: crate::snapshot::Base,
    pub diff_hash: String,
    pub diff_bytes: usize,
    /// 送ったファイル（パスとバイト数。差分本文はプロンプトに全文があるので重ねて持たない）。
    pub files: Vec<FileRef>,
    pub excluded: Vec<Excluded>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FileRef {
    pub path: String,
    pub bytes: usize,
}

impl From<&Snapshot> for SnapshotRecord {
    fn from(s: &Snapshot) -> Self {
        SnapshotRecord {
            head: s.head.clone(),
            branch: s.branch.clone(),
            base: s.base.clone(),
            diff_hash: s.diff_hash.clone(),
            diff_bytes: s.diff_bytes,
            files: s.files.iter().map(|f| FileRef { path: f.path.clone(), bytes: f.bytes }).collect(),
            excluded: s.excluded.clone(),
        }
    }
}

/// 「前回のレビュー」への参照。**「前回」の定義はここ 1 か所**: 同じリポジトリ・同じ観点で、成功した直前のレビュー（`recent_ok` の先頭）。
/// 実行した時点の前回を、記録に残す（あとで新しいレビューが増えても、その時の「前回」が変わらない）。
/// 観点を問わない「リポジトリの直近」（`last_review`）は、比較元（前回の続き）のためのもので、別物。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct PreviousRef {
    pub id: String,
    pub created_at: u64,
    pub findings: usize,
    /// 前回の連番（「潜在バグ_2」の 2）。古い記録には無い
    #[serde(default)]
    pub seq: Option<u32>,
}

impl PreviousRef {
    pub fn of(r: &ReviewRecord) -> Self {
        Self { id: r.id.clone(), created_at: r.created_at, findings: r.findings.len(), seq: r.seq }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReviewRecord {
    pub id: String,
    /// UNIX ミリ秒。
    pub created_at: u64,
    pub repo: String,
    pub recipe: Recipe,
    pub provider: ProviderInfo,
    pub snapshot: SnapshotRecord,
    /// 送ったプロンプトの全文。
    pub prompt: String,
    pub model: String,
    pub response_text: String,
    pub raw: String,
    pub usage: Usage,
    pub cost_usd: Option<f64>,
    pub duration_ms: u64,
    pub findings: Vec<Finding>,
    /// 指摘ごとの引き継ぎ元（`findings` と同じ並び）。無ければ None。古い記録には無いので空でよい。
    #[serde(default)]
    pub carries: Vec<Option<Carry>>,
    /// 前回の「対応」「待ち」の指摘が、今回どうなったか。
    #[serde(default)]
    pub fates: Vec<Fate>,
    /// 実行した時点の「前回」。無ければ初回（古い記録にも無い）。
    #[serde(default)]
    pub previous: Option<PreviousRef>,
    /// 同じリポジトリ・同じ観点の中の連番（「潜在バグ_1」の 1）。実行して記録に残すときに決める（`append_numbered`）。無ければ None（番号を振る前の記録）
    #[serde(default)]
    pub seq: Option<u32>,
    /// 実行メモ（除外した件数など）。画面の指摘タブの上に出す。古い記録には無い。
    #[serde(default)]
    pub notes: Vec<String>,
    /// 送った関連コード（差分に出ていないコード）。関連コードを使う観点のときだけ。
    #[serde(default)]
    pub related: Option<crate::related::Related>,
    /// リポジトリ側の設定（`.mrcodereview/settings.json`）で上書きした項目。`settings` の値のうち、どれがそうか。
    #[serde(default)]
    pub repo_overrides: Vec<String>,
    /// そのレビューを実行したときに有効だった設定（型を持たない JSON。項目が増減しても、古い記録が読める）。
    #[serde(default)]
    pub settings: Option<serde_json::Value>,
    /// 参照した基準文書（設計書・仕様書）の情報。基準文書を参照するレビューのときだけ。
    #[serde(default)]
    pub spec: Option<crate::spec::SpecContext>,
    /// 参照した基準文書の全部（複数のファイルを渡したとき）。空なら、古い記録か、基準文書が 1 件以下（そのときは `spec` が全部）。
    /// 複数あるときも、`spec` には先頭の 1 件を入れる（古い版・1 件だけを見る画面で、設計書の欄が空にならないように）。
    #[serde(default)]
    pub specs: Vec<crate::spec::SpecContext>,
    /// 実行契機（"cli" | "hook" | "gui" 等）。古い記録には無い。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trigger: Option<String>,
    /// 応答から指摘を読めなかった理由。
    pub parse_error: Option<String>,
    /// 実行そのものが失敗した理由。
    pub error: Option<String>,
}

impl ReviewRecord {
    /// 参照した基準文書の全部。`specs` があればそれ、無ければ `spec`（古い記録・1 件だけのもの）。
    pub fn spec_docs(&self) -> Vec<&crate::spec::SpecContext> {
        if !self.specs.is_empty() {
            self.specs.iter().collect()
        } else {
            self.spec.iter().collect()
        }
    }

    /// 実行も、指摘の読み取りも成功した記録か。
    pub fn is_ok(&self) -> bool {
        self.error.is_none() && self.parse_error.is_none()
    }
}

/// 履歴に出す、仕分けの件数。**5 つを足すと、指摘の数になる**（どれにも入らない指摘は、ない）。
/// - `open`（未）: まだ、終わっていないもの。未仕分けと、「対応」にしたが、まだ済んでいないもの（`pending` を除く）
/// - `pending`（判断待ち）: 「対応」にしたが、エージェントが「確認して対応しなかった」と申告していて、あなたの判断が残っているもの
///   （対応済みの印があれば、済み）
/// - `done`（済み）: 「対応」で、対応済みの印がある、またはエージェントが「対応した」と申告したもの
/// - `wait`（待ち）・`dismiss`（無視）
#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
pub struct TriageCounts {
    pub open: usize,
    pub pending: usize,
    pub done: usize,
    pub wait: usize,
    pub dismiss: usize,
}

#[derive(Debug, Clone, Serialize)]
pub struct ReviewSummary {
    pub id: String,
    pub created_at: u64,
    pub repo: String,
    pub recipe_title: String,
    pub provider_label: String,
    pub findings: usize,
    pub verified: usize,
    pub total_tokens: Option<u64>,
    pub failed: bool,
    /// 連番（「潜在バグ_1」の 1）。無ければ None
    pub seq: Option<u32>,
    /// 仕分けの件数。読み取りに失敗したときは None（間違った数を出さない）。履歴の一覧を作るときだけ、入れる
    pub counts: Option<TriageCounts>,
    /// レビューしたときの HEAD のコミット（全文）。記録に無い・読めないときは None
    pub head: Option<String>,
    /// レビューしたときのブランチ名。古い記録・detached HEAD・文書レビューは None
    pub branch: Option<String>,
}

fn total_tokens(input: Option<u64>, output: Option<u64>) -> Option<u64> {
    match (input, output) {
        (None, None) => None,
        (i, o) => Some(i.unwrap_or(0) + o.unwrap_or(0)),
    }
}

impl From<&ReviewRecord> for ReviewSummary {
    fn from(r: &ReviewRecord) -> Self {
        ReviewSummary {
            id: r.id.clone(),
            created_at: r.created_at,
            repo: r.repo.clone(),
            recipe_title: r.recipe.title.clone(),
            provider_label: r.provider.label.clone(),
            findings: r.findings.len(),
            verified: r.findings.iter().filter(|f| f.verified).count(),
            total_tokens: total_tokens(r.usage.input_tokens, r.usage.output_tokens),
            failed: !r.is_ok(),
            seq: r.seq,
            counts: None,
            head: Some(r.snapshot.head.clone()).filter(|h| !h.is_empty()),
            branch: r.snapshot.branch.clone().filter(|b| !b.is_empty()),
        }
    }
}

/// レビューごとの (待ち, 無視, 済み, 判断待ち) の件数。指摘の範囲の外の番号は、数えない（`triage::get` と同じ）。
/// `repo` を渡すと、そのリポジトリのレビューだけを集計する（リポジトリごとに数えるとき、全部を集計し直さない）。
/// 「済み」＝「対応」の指摘のうち、対応済みの印がある、または、エージェントが「対応した」と申告したもの。
/// 「判断待ち」＝「対応」の指摘のうち、エージェントが「対応しなかった」と申告していて、対応済みの印が無いもの。
fn triage_counts(conn: &Connection, repo: Option<&str>) -> Result<std::collections::HashMap<String, (usize, usize, usize, usize)>, rusqlite::Error> {
    let mut stmt = conn.prepare(
        "SELECT t.review_id, \
           SUM(CASE WHEN t.state = 'wait' THEN 1 ELSE 0 END), \
           SUM(CASE WHEN t.state = 'dismiss' THEN 1 ELSE 0 END), \
           SUM(CASE WHEN t.state = 'fix' AND ( \
                 EXISTS (SELECT 1 FROM finding_note n WHERE n.review_id = t.review_id AND n.idx = t.idx AND n.done_at IS NOT NULL) \
              OR EXISTS (SELECT 1 FROM agent_report a WHERE a.review_id = t.review_id AND a.idx = t.idx AND a.verdict = 'did') \
               ) THEN 1 ELSE 0 END), \
           SUM(CASE WHEN t.state = 'fix' \
              AND EXISTS (SELECT 1 FROM agent_report a WHERE a.review_id = t.review_id AND a.idx = t.idx AND a.verdict = 'skipped') \
              AND NOT EXISTS (SELECT 1 FROM finding_note n WHERE n.review_id = t.review_id AND n.idx = t.idx AND n.done_at IS NOT NULL) \
              THEN 1 ELSE 0 END) \
         FROM triage t JOIN reviews r ON r.id = t.review_id AND t.idx >= 0 AND t.idx < r.findings_count \
         WHERE (?1 IS NULL OR r.repo = ?1) \
         GROUP BY t.review_id",
    )?;
    let rows = stmt.query_map([repo], |r| Ok((r.get::<_, String>(0)?, (r.get::<_, i64>(1)? as usize, r.get::<_, i64>(2)? as usize, r.get::<_, i64>(3)? as usize, r.get::<_, i64>(4)? as usize))))?;
    rows.collect()
}

fn opt_i64(v: Option<u64>) -> Option<i64> {
    v.map(|n| n as i64)
}

/// 1 行を書く。`or_ignore` は、取り込みで同じ ID が既にあっても失敗させないためのもの。
pub(crate) fn insert(conn: &Connection, rec: &ReviewRecord, or_ignore: bool) -> Result<(), StoreError> {
    let json = serde_json::to_string(rec).map_err(|e| e.to_string())?;
    let sql = format!(
        "INSERT {} INTO reviews (id, created_at, repo, recipe_id, recipe_title, provider_id, provider_label, model, ok, \
         findings_count, verified_count, input_tokens, output_tokens, cache_read_tokens, cache_write_tokens, cost_usd, \
         duration_ms, record, seq, day) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19,date(?2 / 1000, 'unixepoch', 'localtime'))",
        if or_ignore { "OR IGNORE" } else { "" }
    );
    conn.execute(
        &sql,
        params![
            rec.id,
            rec.created_at as i64,
            rec.repo,
            rec.recipe.id,
            rec.recipe.title,
            rec.provider.id,
            rec.provider.label,
            rec.model,
            rec.is_ok(),
            rec.findings.len() as i64,
            rec.findings.iter().filter(|f| f.verified).count() as i64,
            opt_i64(rec.usage.input_tokens),
            opt_i64(rec.usage.output_tokens),
            opt_i64(rec.usage.cache_read_tokens),
            opt_i64(rec.usage.cache_write_tokens),
            rec.cost_usd,
            rec.duration_ms as i64,
            json,
            rec.seq.map(i64::from),
        ],
    )
    .map(|_| ())
    .map_err(|e| StoreError::WriteHistory { cause: e.to_string() })
}

/// 履歴に足す。**連番もここで決める**（同じリポジトリ・同じ観点・同じ日の、最大 + 1。履歴を消しても、使った番号は使い回さない）。
/// 番号を決めて書くまでを 1 つの書き込みにする（同時に走っても、同じ番号にならない）。決めた番号は、`rec.seq` に入る。
pub fn append_numbered(dir: &Path, rec: &mut ReviewRecord) -> Result<(), StoreError> {
    let mut conn = db::open(dir)?;
    let w = |e: rusqlite::Error| StoreError::WriteHistory { cause: e.to_string() };
    let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate).map_err(w)?;
    let (repo, recipe) = (rec.repo.clone(), rec.recipe.id.clone());
    // 作成時刻が日付にならない（範囲外など）ときは、空の日付で番号を決めず、はっきりエラーにする
    let created = i64::try_from(rec.created_at).map_err(|_| StoreError::WriteHistoryRange { created_at: rec.created_at })?;
    let today: String = tx
        .query_row("SELECT date(?1 / 1000, 'unixepoch', 'localtime')", params![created], |r| r.get::<_, Option<String>>(0))
        .map_err(w)?
        .ok_or_else(|| StoreError::WriteHistoryNoDate { created })?;
    let last: i64 = tx
        .query_row(
            "SELECT COALESCE(MAX(m), 0) FROM (
                SELECT MAX(seq) AS m FROM reviews WHERE repo = ?1 AND recipe_id = ?2 AND COALESCE(day, date(created_at / 1000, 'unixepoch', 'localtime')) = ?3
                UNION ALL
                SELECT last FROM review_seq WHERE repo = ?1 AND recipe_id = ?2 AND day = ?3
            )",
            params![repo, recipe, today],
            |r| r.get(0),
        )
        .map_err(w)?;
    let next = u32::try_from(last + 1).map_err(|_| StoreError::SeqTooBig)?;
    let prev_seq = rec.seq.replace(next);
    let prev_notes = rec.notes.len();
    // 連番の最終値は、消した番号を使い回さないための補助。書けなくても、実行（LLM の呼び出し）まで済んだ結果の保存は巻き込まない。
    // ただし黙らない: 実行メモに残して画面に出し、標準エラーにも出す（次の番号は、履歴の最大値からも決まるので、番号が飛ぶことも、
    // 重なることもない。使い回しだけ、最新を消したあとに起こりうる）
    if let Err(e) = tx.execute(
        "INSERT INTO review_seq (repo, recipe_id, day, last) VALUES (?1, ?2, ?3, ?4) ON CONFLICT (repo, recipe_id, day) DO UPDATE SET last = MAX(last, excluded.last)",
        params![repo, recipe, today, next],
    ) {
        eprintln!("警告: 連番の最終値を書けませんでした（履歴は保存します）: {e}");
        rec.notes.push(format!("連番の最終値を書けませんでした（{e}）。この日の最新のレビューを消すと、同じ番号が再び付くことがあります"));
    }
    if let Err(e) = insert(&tx, rec, false) {
        rec.seq = prev_seq; // 履歴に書けなかったので、番号も使っていない（トランザクションごと捨てる）
        rec.notes.truncate(prev_notes);
        return Err(e);
    }
    tx.commit().map_err(|e| {
        rec.seq = prev_seq;
        rec.notes.truncate(prev_notes);
        w(e)
    })
}

/// 番号を振って履歴に足す（呼んだ側の記録は変えない）。決めた番号を使うときは、`append_numbered`。
pub fn append(dir: &Path, rec: &ReviewRecord) -> Result<(), StoreError> {
    append_numbered(dir, &mut rec.clone())
}

fn records(conn: &Connection, sql: &str, args: &[&dyn rusqlite::ToSql]) -> Vec<ReviewRecord> {
    let Ok(mut stmt) = conn.prepare(sql) else { return Vec::new() };
    let Ok(rows) = stmt.query_map(args, |r| r.get::<_, String>(0)) else { return Vec::new() };
    // 読めない行（壊れた JSON）は飛ばす。履歴全体を読めなくしない。
    rows.flatten().filter_map(|j| serde_json::from_str(&j).ok()).collect()
}

/// 全件（新しい順）。**読めなくても、黙って空で返す**ので、成果物（レポート・集計）には使わない（`try_load_all` を使う）。
#[cfg_attr(not(test), allow(dead_code))]
pub fn load_all(dir: &Path) -> Vec<ReviewRecord> {
    let Ok(conn) = db::open(dir) else { return Vec::new() };
    records(&conn, "SELECT record FROM reviews ORDER BY created_at DESC, rowid DESC", &[])
}

/// 全件（新しい順）と、**読めなかった記録の件数**。成果物（レポート・集計）用。
/// データベースを開けない・読み取りに失敗したときは、空にせず、エラーにする。壊れた記録（JSON が読めない行）は、
/// 全体を止めず、飛ばして、その件数を返す（黙って抜かない。呼ぶ側が、出力に書く）。
pub fn try_load_all(dir: &Path) -> Result<(Vec<ReviewRecord>, usize), StoreError> {
    let conn = db::open(dir)?;
    let mut stmt = conn.prepare("SELECT record FROM reviews ORDER BY created_at DESC, rowid DESC").map_err(|e| StoreError::ReadHistory { cause: e.to_string() })?;
    let rows = stmt.query_map([], |r| r.get::<_, String>(0)).map_err(|e| StoreError::ReadHistory { cause: e.to_string() })?;
    let (mut out, mut unreadable) = (Vec::new(), 0usize);
    for row in rows {
        let json = row.map_err(|e| StoreError::ReadHistory { cause: e.to_string() })?;
        match serde_json::from_str::<ReviewRecord>(&json) {
            Ok(r) => out.push(r),
            Err(_) => unreadable += 1,
        }
    }
    Ok((out, unreadable))
}

/// トークン使用量の集計用。`since_ms` 以降だけを、**列だけ**から読む（記録の JSON 全体は、読まない）。
/// 履歴が増えても、重くならない。失敗した実行と、指摘が読めなかった実行は、列では区別できないので
/// （`ok` 列は、どちらも 0）、その少数の行だけ、記録の JSON を読んで見分ける。JSON が読めない行は、数に入れず、件数を返す。
pub fn usage_rows(dir: &Path, since_ms: Option<u64>) -> Result<(Vec<crate::usage::Slim>, usize), StoreError> {
    use crate::provider::Usage;
    let conn = db::open(dir)?;
    let w = |e: rusqlite::Error| StoreError::ReadHistory { cause: e.to_string() };
    let since = since_ms.map(|s| s.min(i64::MAX as u64) as i64);
    let mut stmt = conn
        .prepare(
            "SELECT id, ok, created_at, repo, recipe_title, provider_id, provider_label, model, \
             input_tokens, output_tokens, cache_read_tokens, cache_write_tokens, cost_usd \
             FROM reviews WHERE (?1 IS NULL OR created_at >= ?1)",
        )
        .map_err(w)?;
    let rows = stmt
        .query_map([since], |r| {
            let tok = |i: usize| -> rusqlite::Result<Option<u64>> { Ok(r.get::<_, Option<i64>>(i)?.map(|n| n.max(0) as u64)) };
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, bool>(1)?,
                crate::usage::Slim {
                    created_at: r.get::<_, i64>(2)?.max(0) as u64,
                    repo: r.get(3)?,
                    recipe_title: r.get(4)?,
                    provider_id: r.get(5)?,
                    provider_label: r.get(6)?,
                    model: r.get(7)?,
                    failed: false,
                    usage: Usage { input_tokens: tok(8)?, output_tokens: tok(9)?, cache_read_tokens: tok(10)?, cache_write_tokens: tok(11)? },
                    cost_usd: r.get(12)?,
                },
            ))
        })
        .map_err(w)?;
    let (mut out, mut unreadable) = (Vec::new(), 0usize);
    for row in rows {
        let (id, ok, mut slim) = row.map_err(w)?;
        if !ok {
            let json: String = conn.query_row("SELECT record FROM reviews WHERE id = ?1", [&id], |r| r.get(0)).map_err(w)?;
            match serde_json::from_str::<ReviewRecord>(&json) {
                Ok(rec) => slim.failed = rec.error.is_some(),
                Err(_) => {
                    unreadable += 1;
                    continue;
                }
            }
        }
        out.push(slim);
    }
    Ok((out, unreadable))
}

pub fn get(dir: &Path, id: &str) -> Option<ReviewRecord> {
    let conn = db::open(dir).ok()?;
    records(&conn, "SELECT record FROM reviews WHERE id = ?1", &[&id]).into_iter().next()
}

/// 1 件のレビュー。`get` と違い、**読めなかったことと、無いことを、区別する**。
/// 無ければ `Ok(None)`。データベースを開けない・読み取りに失敗・記録が壊れている（JSON が読めない）ときは、`Err`（原因つき）。
/// 原因を失わせたくないとき（渡す・報告する、など）は、こちらを使う。
pub fn try_get(dir: &Path, id: &str) -> Result<Option<ReviewRecord>, StoreError> {
    let conn = db::open(dir)?;
    match conn.query_row("SELECT record FROM reviews WHERE id = ?1", [id], |r| r.get::<_, String>(0)) {
        Ok(json) => serde_json::from_str::<ReviewRecord>(&json).map(Some).map_err(|e| StoreError::RecordUnreadable { id: id.to_string(), cause: e.to_string() }),
        Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
        Err(e) => Err(StoreError::ReviewUnreadable { id: id.to_string(), cause: e.to_string() }),
    }
}

/// 同じリポジトリ・同じ観点の、成功したレビュー。新しい順に `limit` 件。引き継ぎの候補。先頭が「前回」（`PreviousRef`）。
pub fn recent_ok(dir: &Path, repo: &str, recipe_id: &str, limit: usize) -> Vec<ReviewRecord> {
    let Ok(conn) = db::open(dir) else { return Vec::new() };
    records(
        &conn,
        "SELECT record FROM reviews WHERE repo = ?1 AND recipe_id = ?2 AND ok = 1 \
         ORDER BY created_at DESC, rowid DESC LIMIT ?3",
        &[&repo, &recipe_id, &(limit as i64)],
    )
}

/// 「前回のレビューの続き」の材料。同じリポジトリの、成功した最新のレビュー 1 件（観点は問わない）の、レビュー時点の HEAD。
/// あわせて、その HEAD で最新のレビューが取られている観点を返す（それ以外の観点は、前回より前の変更を見ていない）。
///
/// - 成功したレビューが無い → `Ok(None)`。
/// - **最新の記録に HEAD が無いときも `Ok(None)`**（その前の別のレビューを、黙って「前回」にしない）。
/// - **履歴を開けない・行や記録を読めない → `Err`（原因つき）。「前回が無い」と「読めない」を区別する。**
///
/// 記録の全文は解析しない（`record` は、送った差分と応答の全文を含む大きな JSON）。まず列だけで「最新の 1 件」と「観点ごとの最新の 1 件」を決め、
/// HEAD は、その行（観点の数だけ）からだけ取り出す。履歴が何件あっても、上限で切らない（古い観点の判定が欠けない）。
pub fn last_review(dir: &Path, repo: &str) -> Result<Option<crate::snapshot::LastReview>, StoreError> {
    last_review_filtered(dir, repo, false)
}

/// フック除外オプションつきの `last_review`。`exclude_hooks = true` の場合、フック実行（`trigger == "hook"`）を除外する。
pub fn last_review_filtered(dir: &Path, repo: &str, exclude_hooks: bool) -> Result<Option<crate::snapshot::LastReview>, StoreError> {
    let conn = db::open(dir)?;
    let w = |e: rusqlite::Error| StoreError::ReadHistoryRecord { cause: e.to_string() };
    let sql = if exclude_hooks {
        "SELECT recipe_id, created_at, json_extract(record, '$.snapshot.head') \
         FROM reviews \
         WHERE repo = ?1 AND ok = 1 AND (json_extract(record, '$.trigger') IS NULL OR json_extract(record, '$.trigger') != 'hook') \
         ORDER BY created_at DESC, rowid DESC"
    } else {
        "SELECT recipe_id, created_at, json_extract(record, '$.snapshot.head') \
         FROM reviews \
         WHERE repo = ?1 AND ok = 1 \
         ORDER BY created_at DESC, rowid DESC"
    };
    let mut stmt = conn.prepare(sql).map_err(w)?;
    let rows = stmt
        .query_map([repo], |r| {
            let recipe_id = r.get::<_, String>(0)?;
            let created_at = r.get::<_, i64>(1)?;
            let head = r.get::<_, Option<String>>(2)?.unwrap_or_default().trim().to_string();
            Ok((recipe_id, created_at, head))
        })
        .map_err(w)?;

    let mut latest: Option<(String, u64)> = None;
    // 観点ごとの、最新の行（新しい順に読むので、最初に出たものが最新）
    let mut per_recipe: Vec<(String, String)> = Vec::new();
    for row in rows {
        let (recipe_id, created_at, head) = row.map_err(w)?;
        if latest.is_none() {
            latest = Some((head.clone(), created_at.max(0) as u64));
        }
        if !per_recipe.iter().any(|(r, _)| *r == recipe_id) {
            per_recipe.push((recipe_id, head));
        }
    }
    let Some((head, created_at)) = latest else { return Ok(None) };
    if head.is_empty() {
        return Ok(None);
    }
    let mut covered = Vec::new();
    for (recipe_id, r_head) in per_recipe {
        if r_head == head {
            covered.push(recipe_id);
        }
    }
    Ok(Some(crate::snapshot::LastReview { head, created_at, covered }))
}

/// 履歴（reviews 表）から、フォルダ名が `name` と一致し、かつローカルに実在する Git リポジトリのパスを検索する。
pub fn find_repos_by_name(dir: &Path, name: &str) -> Result<Vec<String>, StoreError> {
    let conn = db::open(dir)?;
    let w = |e: rusqlite::Error| StoreError::ReadHistoryShort { cause: e.to_string() };
    let mut stmt = conn.prepare("SELECT DISTINCT repo FROM reviews").map_err(w)?;
    let rows = stmt.query_map([], |r| r.get::<_, String>(0)).map_err(w)?;

    let mut matches = Vec::new();
    for row in rows {
        let repo_path_str = row.map_err(w)?;
        let p = Path::new(&repo_path_str);
        if let Some(folder_name) = p.file_name().and_then(|f| f.to_str()) {
            if folder_name == name {
                // ローカルに実在し、Git リポジトリ（.git ディレクトリまたはファイル）が存在することを確認
                if p.is_dir() && (p.join(".git").exists()) {
                    if !matches.contains(&repo_path_str) {
                        matches.push(repo_path_str);
                    }
                }
            }
        }
    }
    matches.sort();
    Ok(matches)
}

/// 履歴の一覧。記録の全文は読まず、列だけで作る。新しい順。
/// 所要時間（ミリ秒）。同じ LLM・同じ観点で、新しい順に `limit` 件まで。
/// 数えるのは、実行が最後まで行った（実行中のエラーが無い）もの。答えが返ったが、中身の JSON が読めなかったものも、時間は実際にかかっているので数える。
pub fn recent_durations(dir: &Path, provider_id: &str, recipe_id: &str, limit: usize) -> Vec<u64> {
    let Ok(conn) = db::open(dir) else { return Vec::new() };
    let Ok(mut stmt) = conn.prepare(
        "SELECT duration_ms FROM reviews WHERE provider_id = ?1 AND recipe_id = ?2 AND json_extract(record, '$.error') IS NULL \
         ORDER BY created_at DESC, rowid DESC LIMIT ?3",
    ) else {
        return Vec::new();
    };
    let Ok(rows) = stmt.query_map(params![provider_id, recipe_id, limit as i64], |r| r.get::<_, i64>(0)) else {
        return Vec::new();
    };
    rows.flatten().map(|n| n.max(0) as u64).collect()
}

#[cfg_attr(not(test), allow(dead_code))]
pub fn summaries(dir: &Path, limit: usize) -> Vec<ReviewSummary> {
    summaries_in(dir, None, limit)
}

/// 一覧に出す、レビューしたときの HEAD のコミットと、ブランチ名（記録の `snapshot.head`・`snapshot.branch`）。
/// 記録の本文（プロンプトや差分を含む大きな JSON）を、一覧のたびに読むと遅い（1000 件・合計 140MB で、約 0.28 秒）ので、
/// 派生の表 `review_meta` に、初めて見たときに 1 回だけ取り出して、控える。記録は書き換わらないので、控えは古くならない。
/// 控えは、派生物で、版は上げない（古い版のアプリは、この表を知らないだけ。足りない分は、次に一覧を作るときに、取り出し直す）。
/// 記録の全文が壊れている・項目が無い・空のときは None（一覧は、そのまま出る）。控えを作れなくても、取り出した値は返す。
type Meta = (Option<String>, Option<String>);

/// 返すのは、値の表と、**失敗の理由**（空なら、すべて成功）。失敗しても、一覧は出す（その行は、コミットとブランチが空）。
/// 理由は、呼ぶ側が、ログに残す（黙って飛ばさない。控えが作れないと、一覧のたびに、記録の本文を読み直すことになる）。
fn meta_for(conn: &Connection, ids: &[&str]) -> (std::collections::HashMap<String, Meta>, Vec<String>) {
    let non_empty = |s: String| Some(s).filter(|v| !v.is_empty());
    let mut out: std::collections::HashMap<String, Meta> = std::collections::HashMap::new();
    let mut failures: Vec<String> = Vec::new();
    if let Err(e) = conn.execute("CREATE TABLE IF NOT EXISTS review_meta (id TEXT PRIMARY KEY, head TEXT NOT NULL, branch TEXT NOT NULL)", []) {
        failures.push(format!("控え表を作れません: {e}"));
    }
    if let Ok(mut stmt) = conn.prepare("SELECT id, head, branch FROM review_meta") {
        if let Ok(rows) = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?))) {
            for (id, head, branch) in rows.flatten() {
                out.insert(id, (non_empty(head), non_empty(branch)));
            }
        }
    }
    let missing: Vec<&str> = ids.iter().copied().filter(|id| !out.contains_key(*id)).collect();
    if missing.is_empty() {
        return (out, failures);
    }
    // 控えの無い記録は、まとめて（400 件ずつ）取り出す。1 件ずつ検索を出さない。
    // 記録が壊れている・項目が無いときは、「無い」として控える。**読み取りに失敗したとき（データベースの混雑など）は、控えない**
    // （空で控えると、あとで読めるようになっても、直らない）。その行は、今回は空で出して、次の一覧で、やり直す。
    let mut found: Vec<(String, String, String)> = Vec::new();
    for chunk in missing.chunks(400) {
        let marks = vec!["?"; chunk.len()].join(",");
        let sql = format!(
            "SELECT id, CASE WHEN json_valid(record) THEN json_extract(record, '$.snapshot.head') END, \
                    CASE WHEN json_valid(record) THEN json_extract(record, '$.snapshot.branch') END \
             FROM reviews WHERE id IN ({marks})"
        );
        let mut stmt = match conn.prepare(&sql) {
            Ok(s) => s,
            Err(e) => {
                failures.push(format!("記録の取り出しを準備できません（{} 件）: {e}", chunk.len()));
                continue;
            }
        };
        let rows = match stmt.query_map(rusqlite::params_from_iter(chunk.iter()), |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, Option<String>>(1)?, r.get::<_, Option<String>>(2)?))
        }) {
            Ok(r) => r,
            Err(e) => {
                failures.push(format!("記録を取り出せません（{} 件）: {e}", chunk.len()));
                continue;
            }
        };
        for row in rows {
            match row {
                Ok((id, head, branch)) => found.push((id, head.unwrap_or_default(), branch.unwrap_or_default())),
                Err(e) => failures.push(format!("記録の 1 行を読めません: {e}")),
            }
        }
    }
    match conn.unchecked_transaction() {
        Ok(tx) => {
            let mut first_error: Option<String> = None;
            let mut failed = 0usize;
            for (id, head, branch) in &found {
                if let Err(e) = tx.execute("INSERT OR IGNORE INTO review_meta (id, head, branch) VALUES (?1, ?2, ?3)", rusqlite::params![id, head, branch]) {
                    failed += 1;
                    first_error.get_or_insert_with(|| e.to_string());
                }
            }
            if let Some(e) = first_error {
                failures.push(format!("控えを書けません（{failed} 件）: {e}"));
            }
            if let Err(e) = tx.commit() {
                failures.push(format!("控えを確定できません: {e}"));
            }
        }
        Err(e) => failures.push(format!("控えの書き込みを始められません: {e}")),
    }
    for (id, head, branch) in found {
        out.insert(id, (non_empty(head), non_empty(branch)));
    }
    (out, failures)
}

/// 指定したレビューだけの、(待ち, 無視, 済み, 判断待ち) の件数（`triage_counts` と、同じ数え方。全レビューを集計し直さない）。
fn triage_counts_for(conn: &Connection, ids: &[String]) -> Result<std::collections::HashMap<String, (usize, usize, usize, usize)>, rusqlite::Error> {
    let mut out = std::collections::HashMap::new();
    for chunk in ids.chunks(400) {
        let marks = vec!["?"; chunk.len()].join(",");
        let mut stmt = conn.prepare(&format!(
            "SELECT t.review_id, \
               SUM(CASE WHEN t.state = 'wait' THEN 1 ELSE 0 END), \
               SUM(CASE WHEN t.state = 'dismiss' THEN 1 ELSE 0 END), \
               SUM(CASE WHEN t.state = 'fix' AND ( \
                     EXISTS (SELECT 1 FROM finding_note n WHERE n.review_id = t.review_id AND n.idx = t.idx AND n.done_at IS NOT NULL) \
                  OR EXISTS (SELECT 1 FROM agent_report a WHERE a.review_id = t.review_id AND a.idx = t.idx AND a.verdict = 'did') \
                   ) THEN 1 ELSE 0 END), \
               SUM(CASE WHEN t.state = 'fix' \
                  AND EXISTS (SELECT 1 FROM agent_report a WHERE a.review_id = t.review_id AND a.idx = t.idx AND a.verdict = 'skipped') \
                  AND NOT EXISTS (SELECT 1 FROM finding_note n WHERE n.review_id = t.review_id AND n.idx = t.idx AND n.done_at IS NOT NULL) \
                  THEN 1 ELSE 0 END) \
             FROM triage t JOIN reviews r ON r.id = t.review_id AND t.idx >= 0 AND t.idx < r.findings_count \
             WHERE t.review_id IN ({marks}) \
             GROUP BY t.review_id"
        ))?;
        let rows = stmt.query_map(rusqlite::params_from_iter(chunk.iter()), |r| {
            Ok((r.get::<_, String>(0)?, (r.get::<_, i64>(1)? as usize, r.get::<_, i64>(2)? as usize, r.get::<_, i64>(3)? as usize, r.get::<_, i64>(4)? as usize)))
        })?;
        for row in rows {
            let (id, v) = row?;
            out.insert(id, v);
        }
    }
    Ok(out)
}

/// 指定したレビューの、指摘の件数と、仕分けの件数だけ（履歴の一覧を、作り直さない軽い版。指定した id だけを集計する）。
/// まとめて実行のあとの帯を、報告・仕分けの進みに合わせて、自動で更新するため。無い id は、返さない（失敗とは、区別する）。
/// **読み取りに失敗したら、`Err`**（空の一覧に見せない）。
pub fn counts_for(dir: &Path, ids: &[String]) -> Result<Vec<(String, usize, TriageCounts)>, StoreError> {
    let conn = db::open(dir)?;
    let by_review = triage_counts_for(&conn, ids).map_err(|e| StoreError::CountTriage { cause: e.to_string() })?;
    // 指摘の件数は、1 回（400 件ずつ）の問い合わせでまとめて取る（レビューごとに、1 件ずつ問い合わせない）
    let mut findings_of: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
    for chunk in ids.chunks(400) {
        let marks = vec!["?"; chunk.len()].join(",");
        let mut stmt = conn.prepare(&format!("SELECT id, findings_count FROM reviews WHERE id IN ({marks})")).map_err(|e| StoreError::ReadHistoryShort { cause: e.to_string() })?;
        let rows = stmt
            .query_map(rusqlite::params_from_iter(chunk.iter()), |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?.max(0) as usize)))
            .map_err(|e| StoreError::ReadHistoryShort { cause: e.to_string() })?;
        for row in rows {
            let (id, n) = row.map_err(|e| StoreError::ReadHistoryShort { cause: e.to_string() })?;
            findings_of.insert(id, n);
        }
    }
    // 渡した順に返す。履歴に無いレビュー（消した）は、返さない（失敗ではない）
    Ok(ids
        .iter()
        .filter_map(|id| {
            let findings = *findings_of.get(id)?;
            let (wait, dismiss, done, pending) = by_review.get(id).copied().unwrap_or((0, 0, 0, 0));
            Some((id.clone(), findings, TriageCounts { open: findings.saturating_sub(wait + dismiss + done + pending), pending, done, wait, dismiss }))
        })
        .collect())
}

/// `repo` を渡すと、そのリポジトリ（記録に残っている根のパスと一致するもの）の履歴だけ。`limit` は、絞ったあとの件数。
pub fn summaries_in(dir: &Path, repo: Option<&str>, limit: usize) -> Vec<ReviewSummary> {
    let Ok(conn) = db::open(dir) else { return Vec::new() };
    let Ok(mut stmt) = conn.prepare(
        "SELECT id, created_at, repo, recipe_title, provider_label, findings_count, verified_count, \
         input_tokens, output_tokens, ok, seq \
         FROM reviews WHERE (?2 IS NULL OR repo = ?2) \
         ORDER BY created_at DESC, rowid DESC LIMIT ?1",
    ) else {
        return Vec::new();
    };
    let Ok(rows) = stmt.query_map(rusqlite::params![limit as i64, repo], |r| {
        let input: Option<i64> = r.get(7)?;
        let output: Option<i64> = r.get(8)?;
        Ok(ReviewSummary {
            id: r.get(0)?,
            created_at: r.get::<_, i64>(1)? as u64,
            repo: r.get(2)?,
            recipe_title: r.get(3)?,
            provider_label: r.get(4)?,
            findings: r.get::<_, i64>(5)?.max(0) as usize, // 壊れた記録の負の値は、0 に丸める（そのまま変換すると、巨大な数になる）
            verified: r.get::<_, i64>(6)?.max(0) as usize,
            total_tokens: total_tokens(input.map(|n| n as u64), output.map(|n| n as u64)),
            failed: !r.get::<_, bool>(9)?,
            seq: r.get::<_, Option<i64>>(10)?.and_then(|n| u32::try_from(n).ok()),
            counts: None,
            head: None, // 下で、控えから入れる
            branch: None,
        })
    }) else {
        return Vec::new();
    };
    let mut out: Vec<ReviewSummary> = rows.flatten().collect();
    let (mut metas, failures) = meta_for(&conn, &out.iter().map(|s| s.id.as_str()).collect::<Vec<_>>());
    if !failures.is_empty() {
        // 一覧は、そのまま出す。理由は、残す（毎回、同じ失敗が続くと、一覧のたびに、記録の本文を読み直すことになる）
        eprintln!("履歴の控え（コミット・ブランチ）に、失敗がありました: {}", failures.join(" / "));
    }
    for s in &mut out {
        if let Some((head, branch)) = metas.remove(&s.id) {
            s.head = head;
            s.branch = branch;
        }
    }
    // 仕分けの件数。読み取りに失敗したら、None のまま（0 件に見せない）
    if let Ok(by_review) = triage_counts(&conn, repo) {
        for s in &mut out {
            let (wait, dismiss, done, pending) = by_review.get(&s.id).copied().unwrap_or((0, 0, 0, 0));
            s.counts = Some(TriageCounts { open: s.findings.saturating_sub(wait + dismiss + done + pending), pending, done, wait, dismiss });
        }
    }
    out
}

/// このリポジトリ（記録に残っている根のパス）の、「未」の指摘の合計。履歴の各行の「未」（`TriageCounts::open`）を足したもの
/// （未仕分け ＋ 対応中。待ち・無視・済みは、入れない）。仕分けの読み取りに失敗したら、エラー（0 件に見せない）。
pub fn open_count(conn: &Connection, repo: &str) -> Result<usize, StoreError> {
    Ok(open_counts(conn, &[repo.to_string()])?.get(repo).copied().unwrap_or(0))
}

/// 複数のリポジトリの「未」の合計を、まとめて数える（リポジトリごとに問い合わせを出さない）。返す表は、渡したすべての根のパスを持つ
/// （履歴が無ければ 0）。1 つだけのときは、そのリポジトリの仕分けだけを集計し、複数のときは、全体を 1 回で集計する。
/// 仕分けの読み取りに失敗したら、エラー（0 件に見せない）。
pub fn open_counts(conn: &Connection, repos: &[String]) -> Result<std::collections::HashMap<String, usize>, StoreError> {
    let mut out: std::collections::HashMap<String, usize> = repos.iter().map(|r| (r.clone(), 0)).collect();
    if repos.is_empty() {
        return Ok(out);
    }
    let only = (repos.len() == 1).then(|| repos[0].as_str());
    let by_review = triage_counts(conn, only).map_err(|e| StoreError::CountTriage { cause: e.to_string() })?;
    let marks = vec!["?"; repos.len()].join(",");
    let mut stmt = conn
        .prepare(&format!("SELECT id, repo, findings_count FROM reviews WHERE repo IN ({marks})"))
        .map_err(|e| StoreError::ReadHistoryShort { cause: e.to_string() })?;
    let rows = stmt
        .query_map(rusqlite::params_from_iter(repos.iter()), |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, i64>(2)?.max(0) as usize)))
        .map_err(|e| StoreError::ReadHistoryShort { cause: e.to_string() })?;
    for row in rows {
        let (id, repo, findings) = row.map_err(|e| StoreError::ReadHistoryShort { cause: e.to_string() })?;
        // リポジトリの「未」の数字は、「手が付いていない」＋「判断待ち」（どちらも、あなたの手が要る）
        let (wait, dismiss, done, _pending) = by_review.get(&id).copied().unwrap_or((0, 0, 0, 0));
        *out.entry(repo).or_insert(0) += findings.saturating_sub(wait + dismiss + done);
    }
    Ok(out)
}

/// 履歴のレビューを、選んだ分だけ消す。**元に戻せない。** そのレビューに紐づく、仕分け・仕分けの履歴・エージェントの申告・対応メモ・
/// 「CLI に渡した」記録も、同じトランザクションで消す（途中で失敗したら、何も消えない）。消した件数を返す（無い ID は、数えない）。
pub fn delete_reviews(dir: &Path, ids: &[String]) -> Result<usize, StoreError> {
    let conn = db::open(dir)?;
    let tx = conn.unchecked_transaction().map_err(|e| StoreError::DeleteBegin { cause: e.to_string() })?;
    let mut removed = 0;
    for id in ids {
        for table in ["triage", "triage_log", "agent_report", "finding_note"] {
            tx.execute(&format!("DELETE FROM {table} WHERE review_id = ?1"), params![id]).map_err(|e| StoreError::DeleteTable { table: table.to_string(), cause: e.to_string() })?;
        }
        tx.execute("DELETE FROM meta WHERE key = ?1", params![crate::handoff_api::key(id)]).map_err(|e| StoreError::DeleteHandoffMark { cause: e.to_string() })?;
        removed += tx.execute("DELETE FROM reviews WHERE id = ?1", params![id]).map_err(|e| StoreError::DeleteReview { cause: e.to_string() })?;
    }
    tx.commit().map_err(|e| StoreError::DeleteCommit { cause: e.to_string() })?;
    Ok(removed)
}

/// 試験用の、最小の記録。
pub fn sample_record(id: &str, at: u64) -> ReviewRecord {
    ReviewRecord {
        id: id.into(),
        created_at: at,
        repo: "/r".into(),
        recipe: Recipe { id: "security".into(), title: "セキュリティ".into(), source: "builtin".into(), prompt: "p".into(), kind: crate::recipe::Kind::Llm, needs_related: false, needs_spec: false, opt_in: false },
        provider: ProviderInfo { id: "mock".into(), label: "m".into(), note: "n".into() },
        snapshot: SnapshotRecord { head: "h".into(), branch: None, base: Default::default(), diff_hash: "d".into(), diff_bytes: 1, files: vec![], excluded: vec![] },
        prompt: "p".into(),
        model: "mock".into(),
        response_text: "".into(),
        raw: "".into(),
        usage: Usage { input_tokens: Some(5), output_tokens: Some(7), cache_read_tokens: None, cache_write_tokens: None },
        cost_usd: None,
        duration_ms: 1,
        findings: vec![],
        carries: vec![],
        fates: vec![],
        previous: None,
        seq: None,
        notes: vec![],
        related: None,
        repo_overrides: vec![],
        settings: None,
        spec: None,
        specs: Vec::new(),
        trigger: None,
        parse_error: None,
        error: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rec(id: &str, at: u64) -> ReviewRecord {
        sample_record(id, at)
    }

    fn scratch(tag: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("mrcr-store-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        d
    }

    #[test]
    fn recent_durations_count_runs_that_got_an_answer_for_the_same_llm_and_recipe_only() {
        let dir = scratch("durations");
        let mk = |id: &str, at: u64, provider: &str, recipe: &str, ms: u64| {
            let mut r = rec(id, at);
            r.provider.id = provider.into();
            r.recipe.id = recipe.into();
            r.duration_ms = ms;
            r
        };
        let mut parse_failed = mk("p", 40, "agy-cli", "bugs", 45_000);
        parse_failed.parse_error = Some("応答に JSON が見つからない".into()); // 答えは返った＝時間は実際にかかった
        let mut failed = mk("f", 50, "agy-cli", "bugs", 999);
        failed.error = Some("タイムアウト".into()); // 実行が最後まで行っていない
        for r in [
            mk("a", 10, "agy-cli", "bugs", 25_000),
            mk("b", 20, "agy-cli", "bugs", 31_000),
            mk("o1", 25, "agy-cli", "security", 1), // 別の観点
            mk("o2", 26, "claude-cli", "bugs", 2),   // 別の LLM
            parse_failed,
            failed,
        ] {
            append(&dir, &r).unwrap();
        }
        assert_eq!(recent_durations(&dir, "agy-cli", "bugs", 10), [45_000, 31_000, 25_000], "新しい順。実行中のエラーは除く");
        assert_eq!(recent_durations(&dir, "agy-cli", "bugs", 2), [45_000, 31_000], "件数の上限");
        assert!(recent_durations(&dir, "agy-cli", "tests", 10).is_empty());
        assert!(recent_durations(&scratch("durations-empty"), "agy-cli", "bugs", 10).is_empty(), "履歴が無ければ、空");
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn mk_last(id: &str, at: u64, recipe: &str, head: &str, repo: &str) -> ReviewRecord {
        let mut r = rec(id, at);
        r.repo = repo.into();
        r.recipe.id = recipe.into();
        r.snapshot.head = head.into();
        r
    }

    #[test]
    fn last_review_is_the_latest_ok_review_of_the_repo_and_lists_the_recipes_run_at_that_head() {
        let d = scratch("last-review");
        let mut failed = mk_last("f", 90, "bugs", "H9", "/r");
        failed.error = Some("タイムアウト".into()); // 失敗は「前回」に数えない
        for r in [
            mk_last("a", 10, "tests", "H1", "/r"),
            mk_last("b", 20, "bugs", "H2", "/r"),
            mk_last("c", 30, "security", "H2", "/r"),
            mk_last("o", 40, "bugs", "HX", "/other"), // 別のリポジトリ
            failed,
        ] {
            append(&d, &r).unwrap();
        }
        let l = last_review(&d, "/r").unwrap().unwrap();
        assert_eq!((l.head.as_str(), l.created_at), ("H2", 30), "成功した最新の 1 件");
        assert_eq!(l.covered, ["security", "bugs"], "H2 で最新のレビューが取られている観点（新しい順）。tests は前回より前（H1）にしか走っていない");
        assert!(last_review(&d, "/nothing").unwrap().is_none(), "履歴が無いリポジトリは、前回なし（エラーではない）");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn last_review_breaks_a_tie_on_the_same_time_by_insertion_order() {
        let d = scratch("last-review-tie");
        for r in [mk_last("t1", 50, "security", "HA", "/r"), mk_last("t2", 50, "bugs", "HB", "/r")] {
            append(&d, &r).unwrap();
        }
        let l = last_review(&d, "/r").unwrap().unwrap();
        assert_eq!(l.head, "HB", "同じ時刻なら、あとから入れた方が前回");
        assert_eq!(l.covered, ["bugs"]);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn last_review_does_not_cut_old_recipes_off_even_with_many_reviews() {
        let d = scratch("last-review-many");
        // いちばん古い 1 件（観点 tests）だけが、600 件より古い位置にある。同じ HEAD なので、前回に含まれるのが正しい
        append(&d, &mk_last("old", 1, "tests", "H2", "/r")).unwrap();
        for i in 0..600u64 {
            append(&d, &mk_last(&format!("n{i}"), 100 + i, "bugs", "H2", "/r")).unwrap();
        }
        let l = last_review(&d, "/r").unwrap().unwrap();
        assert_eq!(l.head, "H2");
        assert!(l.covered.contains(&"tests".to_string()), "件数の上限で、古い観点が欠けない: {:?}", l.covered);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn last_review_does_not_fall_back_to_an_older_review_when_the_newest_has_no_head() {
        let d = scratch("last-review-nohead");
        append(&d, &mk_last("older", 10, "bugs", "H1", "/r")).unwrap();
        append(&d, &mk_last("newest", 20, "bugs", "", "/r")).unwrap(); // HEAD が記録されていない最新
        assert!(last_review(&d, "/r").unwrap().is_none(), "最新が HEAD 不明なら、その前の別のレビューを、黙って「前回」にしない");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn last_review_returns_an_error_when_a_record_cannot_be_read() {
        let d = scratch("last-review-broken");
        append(&d, &mk_last("good", 10, "bugs", "H1", "/r")).unwrap();
        db::open(&d)
            .unwrap()
            .execute(
                "INSERT INTO reviews (id, created_at, repo, recipe_id, recipe_title, provider_id, provider_label, model, ok, findings_count, verified_count, duration_ms, record) \
                 VALUES ('BAD', 20, '/r', 'x', 'x', 'p', 'p', 'm', 1, 0, 0, 1, 'broken')",
                [],
            )
            .unwrap();
        // 最新の記録が壊れている: 古い良い記録を「前回」にせず、読めなかったことを返す
        let e = last_review(&d, "/r").unwrap_err();
        assert!(e.message(Lang::Ja).contains("履歴の記録を読めません"), "{e:?}");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn last_review_filtered_excludes_hook_triggers() {
        let d = scratch("last-review-hook-filter");
        // 1. 手動レビュー（H1）
        let mut manual = mk_last("m1", 10, "bugs", "H1", "/r");
        manual.trigger = Some("cli".into());
        append(&d, &manual).unwrap();

        // 2. 自動フックレビュー（H2）
        let mut hook = mk_last("h1", 20, "bugs", "H2", "/r");
        hook.trigger = Some("hook".into());
        append(&d, &hook).unwrap();

        // 通常（exclude_hooks = false）では最新のフック実行（H2）が取れる
        let all = last_review_filtered(&d, "/r", false).unwrap().unwrap();
        assert_eq!(all.head, "H2");

        // フック除外（exclude_hooks = true）では手動実行（H1）が取れる
        let filtered = last_review_filtered(&d, "/r", true).unwrap().unwrap();
        assert_eq!(filtered.head, "H1");
        assert_eq!(filtered.created_at, 10);

        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn find_repos_by_name_matches_existing_repos_only() {
        let d = scratch("find-repos-name");
        let parent = scratch("fake-parent");
        let fake_git_dir = parent.join("MrEditor");
        std::fs::create_dir_all(fake_git_dir.join(".git")).unwrap();
        let fake_path = fake_git_dir.to_str().unwrap().to_string();

        let non_existing_path = "/non/existing/path/MrEditor";

        let mut r1 = sample_record("r1", 10);
        r1.repo = fake_path.clone();
        append(&d, &r1).unwrap();

        let mut r2 = sample_record("r2", 20);
        r2.repo = non_existing_path.to_string();
        append(&d, &r2).unwrap();

        // フォルダ名 "MrEditor" で検索
        let found = find_repos_by_name(&d, "MrEditor").unwrap();
        assert_eq!(found, vec![fake_path]);

        // 存在しない名前
        assert!(find_repos_by_name(&d, "NoSuchRepo").unwrap().is_empty());

        let _ = std::fs::remove_dir_all(&parent);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn usage_rows_gives_the_same_totals_as_summing_the_full_records_and_filters_by_period_in_sql() {
        let d = scratch("usage-rows");
        let mut all = Vec::new();
        for (i, kind) in ["ok", "ok-no-tokens", "failed", "parse-error", "ok", "tool"].iter().enumerate() {
            let mut r = rec(&format!("u{i}"), 100 + i as u64 * 10);
            r.recipe.title = if i % 2 == 0 { "潜在バグ".into() } else { "セキュリティ".into() };
            r.repo = if i < 3 { "/a".into() } else { "/b".into() };
            r.model = if *kind == "tool" { String::new() } else { format!("m{}", i % 2) };
            if *kind == "tool" {
                r.provider.id = "tool".into();
            }
            r.usage = crate::provider::Usage { input_tokens: Some(10 + i as u64), output_tokens: Some(5), cache_read_tokens: Some(1), cache_write_tokens: None };
            r.cost_usd = Some(0.25);
            match *kind {
                "ok-no-tokens" => r.usage = Default::default(),
                "failed" => r.error = Some("タイムアウト".into()),
                // 指摘だけが読めなかった実行: トークンは使っているので、集計では、失敗に数えない
                "parse-error" => r.parse_error = Some("JSON ではない".into()),
                _ => {}
            }
            append(&d, &r).unwrap();
            all.push(r);
        }
        let json = |s: &crate::usage::Summary| serde_json::to_value(s).unwrap();
        for since in [None, Some(0), Some(125), Some(1_000)] {
            let (rows, unreadable) = usage_rows(&d, since).unwrap();
            assert_eq!(unreadable, 0);
            let fast = crate::usage::summarize_slim(&rows, since, crate::i18n::Lang::Ja);
            let full = crate::usage::summarize(&all, since, crate::i18n::Lang::Ja);
            assert_eq!(json(&fast), json(&full), "since={since:?}");
        }
        // 期間の絞りは、SQL で行う（絞った外の記録は、そもそも、行として来ない）
        assert_eq!(usage_rows(&d, Some(125)).unwrap().0.len(), 3);
        assert_eq!(usage_rows(&d, Some(1_000)).unwrap().0.len(), 0);
        // 指摘の読み取りに失敗した実行は、失敗ではない（トークンを足す）／実行に失敗した実行は、失敗
        let (rows, _) = usage_rows(&d, None).unwrap();
        assert_eq!(rows.iter().filter(|r| r.failed).count(), 1);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn usage_rows_does_not_need_the_json_for_successful_runs_and_counts_unreadable_failures() {
        let d = scratch("usage-rows-broken");
        append(&d, &rec("good", 10)).unwrap();
        let mut bad = rec("bad", 20);
        bad.error = Some("失敗".into());
        append(&d, &bad).unwrap();
        // 成功した実行の JSON が壊れても、列から集計できる／失敗した実行の JSON が壊れたら、見分けられないので、件数に出す
        let c = db::open(&d).unwrap();
        c.execute("UPDATE reviews SET record = '{broken'", []).unwrap();
        drop(c);
        let (rows, unreadable) = usage_rows(&d, None).unwrap();
        assert_eq!((rows.len(), unreadable), (1, 1));
        assert_eq!(rows[0].created_at, 10);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn history_rows_carry_triage_counts_that_add_up_to_the_findings() {
        let d = scratch("triage-counts");
        let f = |t: &str| Finding { file: "a.rs".into(), line: Some(1), severity: "high".into(), title: t.into(), detail: "d".into(), evidence: "e".into(), verified: true, rule: None, ..Default::default() };
        let mut r = rec("r1", 10);
        r.findings = (0..6).map(|i| f(&format!("f{i}"))).collect();
        append(&d, &r).unwrap();
        append(&d, &rec("r2", 20)).unwrap(); // 指摘 0 件
        let counts = |id: &str| summaries_in(&d, None, 10).into_iter().find(|s| s.id == id).unwrap().counts;

        // 何も仕分けていない: 全部、未
        assert_eq!(counts("r1"), Some(TriageCounts { open: 6, pending: 0, done: 0, wait: 0, dismiss: 0 }));
        assert_eq!(counts("r2"), Some(TriageCounts { open: 0, pending: 0, done: 0, wait: 0, dismiss: 0 }), "指摘が 0 件なら、全部 0");

        // 0: 対応（まだ済んでいない）→ 未／1: 対応＋対応済みの印 → 済み／2: 対応＋エージェントが「対応した」→ 済み
        // 3: 待ち／4: 無視／5: 仕分けなし → 未
        for (i, st) in [(0, "fix"), (1, "fix"), (2, "fix"), (3, "wait"), (4, "dismiss")] {
            crate::triage::set_with(&d, "r1", i, st, 6, 100, None).unwrap();
        }
        crate::notes::set_done(&d, "r1", 1, 6, true, 200, None).unwrap();
        crate::agent_report::save(&d, "r1", &[(2, crate::agent_report::AgentReport { verdict: "did".into(), text: "x".into(), reported_at: 1, source: "s".into() })]).unwrap();
        let c = counts("r1").unwrap();
        assert_eq!(c, TriageCounts { open: 2, pending: 0, done: 2, wait: 1, dismiss: 1 });
        assert_eq!(c.open + c.pending + c.done + c.wait + c.dismiss, 6, "4 つを足すと、指摘の数になる");

        // 「対応しなかった」の申告は、済みにしない。仕分けを「待ち」に変えたら、済みの印があっても、済みに数えない
        crate::agent_report::save(&d, "r1", &[(0, crate::agent_report::AgentReport { verdict: "skipped".into(), text: "x".into(), reported_at: 1, source: "s".into() })]).unwrap();
        crate::triage::set_with(&d, "r1", 1, "wait", 6, 300, None).unwrap();
        // 0 は「対応」のまま「対応しなかった」の申告 → 判断待ち（未から外れる）。1 を「待ち」に変えたので、済みは 1
        assert_eq!(counts("r1"), Some(TriageCounts { open: 1, pending: 1, done: 1, wait: 2, dismiss: 1 }));
        // 判断待ちでも、あなたが対応済みの印を付ければ、済み
        crate::notes::set_done(&d, "r1", 0, 6, true, 400, None).unwrap();
        let c = counts("r1").unwrap();
        assert_eq!((c.pending, c.done), (0, 2));
        assert_eq!(c.open + c.pending + c.done + c.wait + c.dismiss, 6, "5 つを足すと、指摘の数になる");

        // 指摘の範囲の外の番号（古い仕分けの残り）は、数えない
        db::open(&d).unwrap().execute("INSERT INTO triage (review_id, idx, state) VALUES ('r1', 99, 'dismiss')", []).unwrap();
        assert_eq!(counts("r1").unwrap().dismiss, 1);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn history_counts_are_none_not_zero_when_triage_cannot_be_read() {
        let d = scratch("triage-counts-broken");
        let mut r = rec("r1", 10);
        r.findings = vec![Finding { file: "a.rs".into(), line: None, severity: "low".into(), title: "t".into(), detail: "d".into(), evidence: "e".into(), verified: true, rule: None, ..Default::default() }];
        append(&d, &r).unwrap();
        let c = db::open(&d).unwrap();
        c.execute_batch("DROP TABLE triage; CREATE TABLE triage (x INTEGER);").unwrap();
        drop(c);
        let s = summaries_in(&d, None, 10);
        assert_eq!(s.len(), 1, "履歴の行は、出す");
        assert_eq!(s[0].counts, None, "読めなければ、0 件に見せず、None");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn try_load_all_errors_on_an_unreadable_database_and_counts_unparsable_records() {
        let bad = scratch("try-bad");
        std::fs::create_dir_all(&bad).unwrap();
        std::fs::write(bad.join("mrcodereview.sqlite3"), b"not a database").unwrap();
        assert!(try_load_all(&bad).is_err(), "開けないときは、空にせず、エラー");
        assert!(load_all(&bad).is_empty(), "従来の load_all は、空で返す（成果物には使わない）");

        let d = scratch("try-ok");
        append(&d, &rec("a", 1)).unwrap();
        append(&d, &rec("b", 2)).unwrap();
        let (all, unreadable) = try_load_all(&d).unwrap();
        assert_eq!((all.iter().map(|r| r.id.as_str()).collect::<Vec<_>>(), unreadable), (vec!["b", "a"], 0));
        db::open(&d)
            .unwrap()
            .execute(
                "INSERT INTO reviews (id, created_at, repo, recipe_id, recipe_title, provider_id, provider_label, model, ok, findings_count, verified_count, duration_ms, record) \
                 VALUES ('BAD', 3, '/r', 'x', 'x', 'p', 'p', 'm', 1, 0, 0, 1, 'broken')",
                [],
            )
            .unwrap();
        let (all, unreadable) = try_load_all(&d).unwrap();
        assert_eq!((all.len(), unreadable), (2, 1), "読めた記録は返し、読めなかった件数を返す");
        let _ = std::fs::remove_dir_all(&bad);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_record_saved_before_bases_existed_still_loads_as_compared_with_head() {
        let old = serde_json::json!({ "head": "abc", "diff_hash": "d", "diff_bytes": 1, "files": [], "excluded": [] });
        let s: SnapshotRecord = serde_json::from_value(old).unwrap();
        assert_eq!(s.base, crate::snapshot::Base::default(), "古い記録には、比較元が無い");
        assert!(s.base.hash.is_empty() && s.base.spec.is_empty());
    }

    #[test]
    fn try_get_tells_a_missing_review_from_an_unreadable_one() {
        let dir = scratch("try-get");
        append(&dir, &rec("ok", 1)).unwrap();
        assert_eq!(try_get(&dir, "ok").unwrap().map(|r| r.id), Some("ok".to_string()));
        assert_eq!(try_get(&dir, "nope").unwrap().map(|r| r.id), None, "無いのは、エラーではない");

        db::open(&dir).unwrap().execute("UPDATE reviews SET record = 'これは壊れたJSON' WHERE id = 'ok'", []).unwrap();
        let e = try_get(&dir, "ok").unwrap_err();
        assert!(e.message(Lang::Ja).contains("読めません") && e.message(Lang::Ja).contains("ok"), "壊れていれば、エラー（無いことにしない）: {e:?}");
        assert_eq!(get(&dir, "ok").map(|r| r.id), None, "従来の get は、同じ状態を『無い』と見せる（だから、try_get がある）");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn summaries_can_be_limited_to_one_repo() {
        let dir = scratch("by-repo");
        let mut a = rec("a", 1);
        a.repo = "/r/one".into();
        let mut b = rec("b", 2);
        b.repo = "/r/two".into();
        let mut c = rec("c", 3);
        c.repo = "/r/one".into();
        for r in [&a, &b, &c] {
            append(&dir, r).unwrap();
        }
        let ids = |repo: Option<&str>, n: usize| summaries_in(&dir, repo, n).into_iter().map(|s| s.id).collect::<Vec<_>>();
        assert_eq!(ids(Some("/r/one"), 10), ["c", "a"], "そのリポジトリだけ、新しい順");
        assert_eq!(ids(Some("/r/two"), 10), ["b"]);
        assert!(ids(Some("/r/none"), 10).is_empty());
        assert_eq!(ids(None, 10), ["c", "b", "a"], "指定しなければ、全部");
        assert_eq!(ids(Some("/r/one"), 1), ["c"], "件数の上限は、絞ったあとに効く");
        assert!(ids(Some("/r/one/"), 10).is_empty(), "パスは、完全に一致したものだけ");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn append_then_load_newest_first() {
        let dir = scratch("order");
        append(&dir, &rec("a", 1)).unwrap();
        append(&dir, &rec("b", 2)).unwrap();
        append(&dir, &rec("c", 2)).unwrap(); // 同じ時刻なら、後に入れたほうが新しい
        let ids: Vec<String> = load_all(&dir).into_iter().map(|r| r.id).collect();
        assert_eq!(ids, vec!["c", "b", "a"]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn duplicate_id_is_an_error_not_a_silent_overwrite() {
        let dir = scratch("dup");
        append(&dir, &rec("a", 1)).unwrap();
        assert!(append(&dir, &rec("a", 2)).is_err());
        assert_eq!(load_all(&dir).len(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn get_and_recent_ok_filter_by_repo_recipe_and_success() {
        let dir = scratch("recent");
        let mut other_repo = rec("o", 5);
        other_repo.repo = "/other".into();
        let mut other_recipe = rec("p", 6);
        other_recipe.recipe.id = "perf".into();
        let mut failed = rec("f", 7);
        failed.error = Some("boom".into());
        let mut unparsed = rec("u", 8);
        unparsed.parse_error = Some("bad json".into());
        for r in [rec("a", 1), rec("b", 2), rec("c", 3), other_repo, other_recipe, failed, unparsed] {
            append(&dir, &r).unwrap();
        }
        let ids: Vec<String> = recent_ok(&dir, "/r", "security", 2).into_iter().map(|r| r.id).collect();
        assert_eq!(ids, vec!["c", "b"], "新しい順に limit 件。別リポジトリ・別観点・失敗は含めない");
        assert_eq!(get(&dir, "f").unwrap().error.as_deref(), Some("boom"));
        assert!(get(&dir, "nope").is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn summaries_come_from_columns_and_match_the_record_view() {
        let dir = scratch("summ");
        let mut r = rec("a", 1);
        r.findings = vec![crate::findings::Finding {
            file: "a".into(), line: None, severity: "low".into(), title: "t".into(), detail: "".into(), evidence: "e".into(), verified: true, rule: None, ..Default::default()
        }];
        let mut failed = rec("f", 2);
        failed.usage = Usage::default();
        failed.error = Some("x".into());
        append(&dir, &r).unwrap();
        append(&dir, &failed).unwrap();
        let s = summaries(&dir, 10);
        assert_eq!(s.len(), 2);
        assert_eq!(s[0].id, "f");
        assert!(s[0].failed && s[0].total_tokens.is_none());
        assert_eq!((s[1].findings, s[1].verified, s[1].total_tokens, s[1].failed), (1, 1, Some(12), false));
        let via_record = ReviewSummary::from(&r);
        assert_eq!((via_record.findings, via_record.verified, via_record.total_tokens), (1, 1, Some(12)));
        assert_eq!(summaries(&dir, 1).len(), 1, "limit が効く");
        // コミット（レビューしたときの HEAD）。列には無いので、記録から取り出す。記録から作った要約と、同じ値
        assert_eq!(s[1].head, via_record.head);
        assert_eq!(s[1].head.as_deref(), Some(r.snapshot.head.as_str()).filter(|h| !h.is_empty()));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_commit_in_the_summary_is_empty_not_fatal_when_the_record_is_broken() {
        let dir = scratch("summ-head-broken");
        let mut a = rec("a", 1);
        a.snapshot.head = "abc1234def5678".into();
        append(&dir, &a).unwrap();
        append(&dir, &rec("b", 2)).unwrap();
        let conn = db::open(&dir).unwrap();
        conn.execute("UPDATE reviews SET record = '{broken' WHERE id = 'b'", []).unwrap();
        let s = summaries(&dir, 10);
        assert_eq!(s.len(), 2, "壊れた記録が 1 件あっても、一覧は出る");
        let by = |id: &str| s.iter().find(|x| x.id == id).unwrap().head.clone();
        assert_eq!(by("a").as_deref(), Some("abc1234def5678"));
        assert_eq!(by("b"), None, "壊れた記録の分は、コミットだけ空");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_commit_in_the_summary_is_none_when_it_is_empty_or_missing_in_a_valid_record() {
        let dir = scratch("summ-head-empty");
        let mut empty = rec("empty", 1);
        empty.snapshot.head = String::new();
        append(&dir, &empty).unwrap();
        append(&dir, &rec("missing", 2)).unwrap();
        append(&dir, &rec("normal", 3)).unwrap();
        let conn = db::open(&dir).unwrap();
        // 記録は、正しい JSON のまま、snapshot から head を取り除く（古い記録・知らない形）
        conn.execute("UPDATE reviews SET record = json_remove(record, '$.snapshot.head') WHERE id = 'missing'", []).unwrap();
        assert!(conn.query_row("SELECT json_valid(record) FROM reviews WHERE id = 'missing'", [], |r| r.get::<_, bool>(0)).unwrap());
        let s = summaries(&dir, 10);
        let by = |id: &str| s.iter().find(|x| x.id == id).unwrap().head.clone();
        assert_eq!(by("empty"), None, "空文字は、「あり」にしない");
        assert_eq!(by("missing"), None, "head が無い記録は、None");
        assert_eq!(by("normal").as_deref(), Some(rec("normal", 3).snapshot.head.as_str()).filter(|h| !h.is_empty()));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_commit_is_read_from_the_record_once_then_kept_in_a_derived_table_without_changing_the_schema_version() {
        let dir = scratch("summ-head-cache");
        let mut a = rec("a", 1);
        a.snapshot.head = "aaaa111".into();
        append(&dir, &a).unwrap();
        let version = |dir: &Path| db::open(dir).unwrap().query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0)).unwrap();
        let v0 = version(&dir);
        assert_eq!(summaries(&dir, 10)[0].head.as_deref(), Some("aaaa111"));
        assert_eq!(version(&dir), v0, "古い版のアプリが、同じデータを開けなくならない（版は上げない）");
        // 控えがあるので、記録の本文を読まなくても、同じ値が出る（本文を壊しても、変わらない）
        db::open(&dir).unwrap().execute("UPDATE reviews SET record = '{broken' WHERE id = 'a'", []).unwrap();
        assert_eq!(summaries(&dir, 10)[0].head.as_deref(), Some("aaaa111"), "控えから出る");
        // あとから増えた記録は、次の一覧で、取り出されて、控えられる
        let mut b = rec("b", 2);
        b.snapshot.head = "bbbb222".into();
        append(&dir, &b).unwrap();
        let s = summaries(&dir, 10);
        assert_eq!(s.iter().find(|x| x.id == "b").unwrap().head.as_deref(), Some("bbbb222"));
        db::open(&dir).unwrap().execute("UPDATE reviews SET record = '{broken' WHERE id = 'b'", []).unwrap();
        assert_eq!(summaries(&dir, 10).iter().find(|x| x.id == "b").unwrap().head.as_deref(), Some("bbbb222"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_branch_is_in_the_record_and_the_summary_and_old_records_without_it_still_load() {
        let dir = scratch("summ-branch");
        let mut a = rec("a", 1);
        a.snapshot.branch = Some("feature/x".into());
        let mut empty = rec("empty", 2);
        empty.snapshot.branch = Some(String::new());
        append(&dir, &a).unwrap();
        append(&dir, &empty).unwrap();
        append(&dir, &rec("none", 3)).unwrap();
        let s = summaries(&dir, 10);
        let by = |id: &str| s.iter().find(|x| x.id == id).unwrap().branch.clone();
        assert_eq!(by("a").as_deref(), Some("feature/x"));
        assert_eq!(by("empty"), None, "空文字は、「あり」にしない");
        assert_eq!(by("none"), None);
        assert_eq!(ReviewSummary::from(&a).branch.as_deref(), Some("feature/x"), "記録から作った要約と、同じ値");
        // ブランチが無いときは、JSON にも、書かない（古い版のアプリが読む形と、同じ）。あるときは、書く
        assert!(!serde_json::to_string(&rec("none", 3)).unwrap().contains("\"branch\""));
        assert!(serde_json::to_string(&a).unwrap().contains("\"branch\":\"feature/x\""));
        // 古い記録（branch の項目が無い JSON）も、読める
        let mut v: serde_json::Value = serde_json::to_value(&a).unwrap();
        v["snapshot"].as_object_mut().unwrap().remove("branch");
        let old: ReviewRecord = serde_json::from_value(v).unwrap();
        assert_eq!(old.snapshot.branch, None);
        // 控えから出る（本文を壊しても、同じ値）
        db::open(&dir).unwrap().execute("UPDATE reviews SET record = '{broken' WHERE id = 'a'", []).unwrap();
        assert_eq!(summaries(&dir, 10).iter().find(|x| x.id == "a").unwrap().branch.as_deref(), Some("feature/x"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_read_failure_is_not_cached_as_empty_and_the_next_listing_retries() {
        // `record` 列が読めない状態（読み取りの失敗）を、列の無い表で作る
        let conn = Connection::open_in_memory().unwrap();
        conn.execute("CREATE TABLE reviews (id TEXT PRIMARY KEY)", []).unwrap();
        conn.execute("INSERT INTO reviews (id) VALUES ('a')", []).unwrap();
        let (first, failures) = meta_for(&conn, &["a"]);
        assert!(!first.contains_key("a"), "読めなかった行は、値を返さない（空として扱う）");
        assert!(failures.iter().any(|f| f.contains("取り出し")), "失敗の理由を返す（黙って飛ばさない）: {failures:?}");
        let cached: i64 = conn.query_row("SELECT COUNT(*) FROM review_meta", [], |r| r.get(0)).unwrap();
        assert_eq!(cached, 0, "読み取りの失敗を、「無い」として控えない");
        // 読めるようになったら、次の一覧で、取り出して、控える
        conn.execute("ALTER TABLE reviews ADD COLUMN record TEXT", []).unwrap();
        conn.execute("UPDATE reviews SET record = '{\"snapshot\":{\"head\":\"abc1234\",\"branch\":\"main\"}}' WHERE id = 'a'", []).unwrap();
        let (second, failures) = meta_for(&conn, &["a"]);
        assert!(failures.is_empty(), "{failures:?}");
        assert_eq!(second["a"], (Some("abc1234".into()), Some("main".into())));
        let cached: i64 = conn.query_row("SELECT COUNT(*) FROM review_meta", [], |r| r.get(0)).unwrap();
        assert_eq!(cached, 1);
    }

    #[test]
    fn a_failure_to_write_the_cache_is_reported_but_the_values_are_still_returned() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute("CREATE TABLE reviews (id TEXT PRIMARY KEY, record TEXT)", []).unwrap();
        conn.execute("INSERT INTO reviews VALUES ('a', '{\"snapshot\":{\"head\":\"abc1234\",\"branch\":\"main\"}}')", []).unwrap();
        // 控え表を作れない・書けない状態（同じ名前の VIEW が、先にある）
        conn.execute("CREATE VIEW review_meta AS SELECT id, id AS head, id AS branch FROM reviews WHERE 0", []).unwrap();
        let (got, failures) = meta_for(&conn, &["a"]);
        assert_eq!(got["a"], (Some("abc1234".into()), Some("main".into())), "控えを書けなくても、取り出した値は、返す");
        assert!(failures.iter().any(|f| f.contains("控え")), "書けなかったことを、理由つきで返す: {failures:?}");
    }

    #[test]
    fn a_broken_or_empty_record_is_cached_as_having_none_so_it_is_not_read_again() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute("CREATE TABLE reviews (id TEXT PRIMARY KEY, record TEXT)", []).unwrap();
        conn.execute("INSERT INTO reviews VALUES ('broken', '{broken'), ('nohead', '{\"snapshot\":{}}')", []).unwrap();
        let (got, failures) = meta_for(&conn, &["broken", "nohead"]);
        assert!(failures.is_empty(), "壊れた記録は、失敗ではなく、「無い」: {failures:?}");
        assert_eq!(got["broken"], (None, None));
        assert_eq!(got["nohead"], (None, None));
        let cached: i64 = conn.query_row("SELECT COUNT(*) FROM review_meta", [], |r| r.get(0)).unwrap();
        assert_eq!(cached, 2, "本当に無い記録は、控える（毎回、読み直さない）");
    }

    #[test]
    fn many_missing_records_are_fetched_in_chunks_not_one_query_each() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute("CREATE TABLE reviews (id TEXT PRIMARY KEY, record TEXT)", []).unwrap();
        let tx = conn.unchecked_transaction().unwrap();
        for i in 0..1000 {
            tx.execute("INSERT INTO reviews VALUES (?1, ?2)", rusqlite::params![format!("r{i}"), format!("{{\"snapshot\":{{\"head\":\"h{i}\",\"branch\":\"b{i}\"}}}}")]).unwrap();
        }
        tx.commit().unwrap();
        let ids: Vec<String> = (0..1000).map(|i| format!("r{i}")).collect();
        let refs: Vec<&str> = ids.iter().map(String::as_str).collect();
        let (got, failures) = meta_for(&conn, &refs);
        assert!(failures.is_empty(), "{failures:?}");
        assert_eq!(got.len(), 1000);
        assert_eq!(got["r0"], (Some("h0".into()), Some("b0".into())));
        assert_eq!(got["r999"], (Some("h999".into()), Some("b999".into())));
        let cached: i64 = conn.query_row("SELECT COUNT(*) FROM review_meta", [], |r| r.get(0)).unwrap();
        assert_eq!(cached, 1000);
    }

    #[test]
    fn missing_or_unwritable_dir_loads_empty() {
        assert!(load_all(Path::new("/nonexistent-mrcr-dir/x")).is_empty());
        assert!(get(Path::new("/nonexistent-mrcr-dir/x"), "a").is_none());
    }

    #[test]
    fn broken_record_json_is_skipped_not_fatal() {
        let dir = scratch("broken");
        append(&dir, &rec("a", 1)).unwrap();
        let conn = db::open(&dir).unwrap();
        conn.execute("UPDATE reviews SET record = '{broken' WHERE id = 'a'", []).unwrap();
        append(&dir, &rec("b", 2)).unwrap();
        let ids: Vec<String> = load_all(&dir).into_iter().map(|r| r.id).collect();
        assert_eq!(ids, vec!["b"]);
        assert_eq!(summaries(&dir, 10).len(), 2, "一覧は列から作るので、全文が壊れていても出る");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn summary_total_tokens_none_when_nothing_reported() {
        let mut r = rec("a", 1);
        assert_eq!(ReviewSummary::from(&r).total_tokens, Some(12));
        r.usage = Usage::default();
        assert_eq!(ReviewSummary::from(&r).total_tokens, None);
    }

    #[test]
    fn old_records_without_carry_fields_still_deserialize() {
        let mut v = serde_json::to_value(rec("old", 1)).unwrap();
        let obj = v.as_object_mut().unwrap();
        obj.remove("carries");
        obj.remove("fates");
        let r: ReviewRecord = serde_json::from_value(v).unwrap();
        assert!(r.carries.is_empty() && r.fates.is_empty());
    }

    #[test]
    fn legacy_jsonl_and_triage_json_are_imported_once_and_kept() {
        let dir = scratch("legacy");
        std::fs::create_dir_all(&dir).unwrap();
        let line = |r: &ReviewRecord| serde_json::to_string(r).unwrap();
        std::fs::write(
            dir.join("reviews.jsonl"),
            format!("{}\n{{broken\n{}\n", line(&rec("a", 1)), line(&rec("b", 2))),
        )
        .unwrap();
        std::fs::write(dir.join("triage.json"), r#"{"a":["fix","???","wait"],"zzz":["dismiss"]}"#).unwrap();

        let ids: Vec<String> = load_all(&dir).into_iter().map(|r| r.id).collect();
        assert_eq!(ids, vec!["b", "a"], "壊れた行は飛ばして取り込む");
        assert_eq!(crate::triage::get(&dir, "a", 3), vec!["fix", "new", "wait"], "未知の状態は未仕分けにする");

        // 取り込みは一度だけ。元のファイルを書き換えても、取り込み済みの内容は増減しない
        std::fs::write(dir.join("reviews.jsonl"), format!("{}\n", line(&rec("c", 3)))).unwrap();
        assert_eq!(load_all(&dir).len(), 2);
        assert!(dir.join("reviews.jsonl").exists() && dir.join("triage.json").exists(), "元のファイルは消さない");
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 指定したレビューの件数だけを返す（履歴の一覧と、同じ数え方）。無い id は、返さない。
    #[test]
    fn counts_for_returns_the_same_counts_as_the_history_rows_and_skips_unknown_ids() {
        let d = scratch("counts-for");
        let f = |t: &str| Finding { file: "a.rs".into(), line: Some(1), severity: "high".into(), title: t.into(), detail: "d".into(), evidence: "e".into(), verified: true, rule: None, ..Default::default() };
        let mut r = rec("r1", 10);
        r.findings = (0..3).map(|i| f(&format!("f{i}"))).collect();
        append(&d, &r).unwrap();
        append(&d, &rec("r2", 20)).unwrap();
        crate::triage::set_with(&d, "r1", 0, "fix", 3, 100, None).unwrap();
        crate::triage::set_with(&d, "r1", 1, "dismiss", 3, 100, None).unwrap();
        crate::agent_report::save(&d, "r1", &[(0, crate::agent_report::AgentReport { verdict: "skipped".into(), text: "x".into(), reported_at: 1, source: "s".into() })]).unwrap();
        let got = counts_for(&d, &["r1".into(), "r2".into(), "nothing".into()]).unwrap();
        assert_eq!(got.iter().map(|g| g.0.as_str()).collect::<Vec<_>>(), vec!["r1", "r2"], "無い id は、返さない");
        let hist = summaries_in(&d, None, 10);
        for (id, findings, counts) in &got {
            let h = hist.iter().find(|s| &s.id == id).unwrap();
            assert_eq!((*findings, Some(*counts)), (h.findings, h.counts), "{id}");
        }
        assert_eq!(got[0].2, TriageCounts { open: 1, pending: 1, done: 0, wait: 0, dismiss: 1 });
        // 指定した id だけを集計する（ほかのレビューの仕分けは、混ざらない）
        let only_r2 = counts_for(&d, &["r2".into()]).unwrap();
        assert_eq!(only_r2.len(), 1);
        assert_eq!(only_r2[0].2.open + only_r2[0].2.pending + only_r2[0].2.done + only_r2[0].2.wait + only_r2[0].2.dismiss, 0, "r2 は、指摘 0 件");
        let _ = std::fs::remove_dir_all(&d);
    }

    /// 400 件を超える id を渡したときは、問い合わせが複数回に分かれる。2 回目以降の分でも、件数が落ちない。
    #[test]
    fn counts_for_handles_more_than_one_chunk_of_ids() {
        let d = scratch("counts-for-chunks");
        let f = |t: &str| Finding { file: "a.rs".into(), line: Some(1), severity: "high".into(), title: t.into(), detail: "d".into(), evidence: "e".into(), verified: true, rule: None, ..Default::default() };
        let mut ids = Vec::new();
        for i in 0..405 {
            let id = format!("r{i:04}");
            let mut r = rec(&id, 10 + i as u64);
            r.findings = vec![f("a"), f("b")];
            append(&d, &r).unwrap();
            ids.push(id);
        }
        // 401 件目（2 回目の問い合わせの先頭）と、最後（405 件目）に、仕分けを付ける
        crate::triage::set_with(&d, &ids[400], 0, "dismiss", 2, 100, None).unwrap();
        crate::triage::set_with(&d, &ids[404], 0, "wait", 2, 100, None).unwrap();
        crate::triage::set_with(&d, &ids[404], 1, "wait", 2, 100, None).unwrap();
        let got = counts_for(&d, &ids).unwrap();
        assert_eq!(got.len(), 405);
        assert_eq!(got.iter().map(|g| g.0.as_str()).collect::<Vec<_>>(), ids.iter().map(String::as_str).collect::<Vec<_>>(), "渡した順");
        assert_eq!((got[400].1, got[400].2), (2, TriageCounts { open: 1, pending: 0, done: 0, wait: 0, dismiss: 1 }), "401 件目");
        assert_eq!(got[404].2, TriageCounts { open: 0, pending: 0, done: 0, wait: 2, dismiss: 0 }, "405 件目");
        assert_eq!(got[0].2.open, 2);
        let _ = std::fs::remove_dir_all(&d);
    }

    /// 「済み」になる条件は 2 通り（あなたが付けた対応済みの印／エージェントの「did」）。どちらか片方でも、済み。
    /// 印が付いていれば、「対応しなかった」の申告があっても、済み（判断待ちには、数えない）。
    #[test]
    fn counts_for_counts_done_by_the_note_by_the_agent_or_both_with_skipped() {
        let d = scratch("counts-for-done");
        let f = |t: &str| Finding { file: "a.rs".into(), line: Some(1), severity: "high".into(), title: t.into(), detail: "d".into(), evidence: "e".into(), verified: true, rule: None, ..Default::default() };
        let mut r = rec("r1", 10);
        r.findings = (0..4).map(|i| f(&format!("f{i}"))).collect();
        append(&d, &r).unwrap();
        for i in 0..4 {
            crate::triage::set_with(&d, "r1", i, "fix", 4, 100, None).unwrap();
        }
        let rep = |v: &str| crate::agent_report::AgentReport { verdict: v.into(), text: "x".into(), reported_at: 1, source: "s".into() };
        // 0: 完了の印だけ／1: 「did」の報告だけ／2: 完了の印 ＋ 「skipped」／3: 「skipped」だけ
        crate::notes::set_done(&d, "r1", 0, 4, true, 200, None).unwrap();
        crate::agent_report::save(&d, "r1", &[(1, rep("did")), (2, rep("skipped")), (3, rep("skipped"))]).unwrap();
        crate::notes::set_done(&d, "r1", 2, 4, true, 200, None).unwrap();
        let got = counts_for(&d, &["r1".into()]).unwrap();
        assert_eq!(got[0].2, TriageCounts { open: 0, pending: 1, done: 3, wait: 0, dismiss: 0 });
        let hist = summaries_in(&d, None, 10);
        assert_eq!(hist[0].counts, Some(got[0].2), "履歴の行と、同じ数え方");
        let _ = std::fs::remove_dir_all(&d);
    }

    /// 読み取りに失敗したときは、空の一覧ではなく、Err（「該当なし」と「失敗」を、見分けられる）。無い id は、失敗ではない。
    #[test]
    fn counts_for_reports_read_failures_as_errors_not_as_empty() {
        let d = scratch("counts-for-err");
        append(&d, &rec("r1", 10)).unwrap();
        assert_eq!(counts_for(&d, &["nothing".into()]).unwrap().len(), 0, "無い id は、失敗ではない");
        // 仕分けの表を、列の足りない表に置き換える（開くときに、表が作り直されないよう、表は残す）→ 仕分けを数えられない → Err（件数を 0 に見せない）
        let conn = db::open(&d).unwrap();
        conn.execute("DROP TABLE triage", []).unwrap();
        conn.execute("CREATE TABLE triage (review_id TEXT NOT NULL)", []).unwrap();
        drop(conn);
        let err = counts_for(&d, &["r1".into()]).unwrap_err();
        assert!(err.message(Lang::Ja).contains("仕分けを数えられません"), "{err:?}");
        let _ = std::fs::remove_dir_all(&d);
    }

    /// リポジトリの「未」の数字は、「未」＋「判断待ち」（エージェントが対応しなかったと申告した、「対応」の指摘）。判断待ちが外れて、少なく出ない。
    /// 判断待ちの境界: 「対応」だけ。「無視」「待ち」に、対応しなかった申告があっても、判断待ちに入れない。合計は、いつも、指摘の数と一致する。
    #[test]
    fn open_count_includes_pending_and_pending_only_counts_findings_still_marked_fix() {
        let d = scratch("pending-bounds");
        let f = |t: &str| Finding { file: "a.rs".into(), line: Some(1), severity: "high".into(), title: t.into(), detail: "d".into(), evidence: "e".into(), verified: true, rule: None, ..Default::default() };
        let mut r = rec("r1", 10);
        r.findings = (0..5).map(|i| f(&format!("f{i}"))).collect();
        append(&d, &r).unwrap();
        let skipped = || crate::agent_report::AgentReport { verdict: "skipped".into(), text: "x".into(), reported_at: 1, source: "s".into() };
        // 0: 対応＋対応しなかった → 判断待ち／1: 無視＋対応しなかった → 無視（判断待ちに入れない）／2: 待ち＋対応しなかった → 待ち
        // 3: 対応＋対応しなかった＋対応済みの印 → 済み／4: 仕分けなし → 未
        for (i, st) in [(0, "fix"), (1, "dismiss"), (2, "wait"), (3, "fix")] {
            crate::triage::set_with(&d, "r1", i, st, 5, 100, None).unwrap();
        }
        for i in 0..4 {
            crate::agent_report::save(&d, "r1", &[(i, skipped())]).unwrap();
        }
        crate::notes::set_done(&d, "r1", 3, 5, true, 200, None).unwrap();
        let c = summaries_in(&d, None, 10).into_iter().find(|s| s.id == "r1").unwrap().counts.unwrap();
        assert_eq!(c, TriageCounts { open: 1, pending: 1, done: 1, wait: 1, dismiss: 1 });
        assert_eq!(c.open + c.pending + c.done + c.wait + c.dismiss, 5, "合計は、指摘の数");
        // リポジトリの「未」＝ 未（1）＋ 判断待ち（1）
        let conn = db::open(&d).unwrap();
        assert_eq!(open_count(&conn, "/r").unwrap(), 2);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn deleting_reviews_removes_their_related_rows_only_and_the_open_count_follows() {
        let d = scratch("delete-reviews");
        let f = |t: &str| Finding { file: "a.rs".into(), line: Some(1), severity: "high".into(), title: t.into(), detail: "d".into(), evidence: "e".into(), verified: true, rule: None, ..Default::default() };
        for id in ["a", "b", "c"] {
            let mut r = rec(id, 10);
            r.findings = (0..3).map(|i| f(&format!("f{i}"))).collect();
            append(&d, &r).unwrap();
            crate::triage::set_with(&d, id, 0, "dismiss", 3, 100, None).unwrap();
            crate::notes::set_memo(&d, id, 1, 3, "メモ", 100).unwrap();
        }
        let conn = db::open(&d).unwrap();
        conn.execute("INSERT INTO meta (key, value) VALUES (?1, 'x')", [crate::handoff_api::key("a")]).unwrap();
        conn.execute("INSERT INTO meta (key, value) VALUES (?1, 'x')", [crate::handoff_api::key("c")]).unwrap();
        // 3 件 × 2（未仕分け 2 ＋ 無視 1）＝ 未は 6
        assert_eq!(open_count(&conn, "/r").unwrap(), 6);
        assert_eq!(open_count(&conn, "/other").unwrap(), 0);
        drop(conn);

        // 無い ID は、数えず、失敗もしない
        assert_eq!(delete_reviews(&d, &["a".into(), "b".into(), "nope".into()]).unwrap(), 2);

        let conn = db::open(&d).unwrap();
        let n = |sql: &str| conn.query_row(sql, [], |r| r.get::<_, i64>(0)).unwrap();
        assert_eq!(n("SELECT COUNT(*) FROM reviews"), 1);
        for t in ["triage", "triage_log", "finding_note"] {
            assert_eq!(n(&format!("SELECT COUNT(*) FROM {t} WHERE review_id <> 'c'")), 0, "{t}: 消したレビューの行が残っている");
            assert!(n(&format!("SELECT COUNT(*) FROM {t} WHERE review_id = 'c'")) > 0, "{t}: 残すレビューの行まで消えた");
        }
        assert_eq!(n("SELECT COUNT(*) FROM meta WHERE key LIKE 'handoff_release:%'"), 1, "渡した記録は、残すレビューの分だけ");
        assert_eq!(open_count(&conn, "/r").unwrap(), 2);
        drop(conn);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_negative_findings_count_in_a_broken_record_is_read_as_zero() {
        let d = scratch("negative-count");
        // 壊れた記録 3 種（指摘だけ負・検証済みだけ負・両方負）と、ふつうの記録 1 件を、同じリポジトリに入れる
        for (id, at) in [("neg-f", 10), ("neg-v", 20), ("both", 30), ("ok", 40)] {
            append(&d, &rec(id, at)).unwrap();
        }
        let conn = db::open(&d).unwrap();
        for (id, findings, verified) in [("neg-f", -1, 2), ("neg-v", 4, -3), ("both", -1, -3), ("ok", 3, 3)] {
            conn.execute("UPDATE reviews SET findings_count = ?2, verified_count = ?3 WHERE id = ?1", params![id, findings, verified]).unwrap();
        }
        // そのまま usize にすると、約 1800 京になる。壊れた記録は 0 に丸め、ほかの記録の分（4 + 3）は、そのまま足す
        assert_eq!(open_count(&conn, "/r").unwrap(), 4 + 3);
        drop(conn);
        let s = summaries_in(&d, None, 10);
        let by = |id: &str| s.iter().find(|x| x.id == id).map(|x| (x.findings, x.verified, x.counts.map(|c| c.open))).unwrap();
        assert_eq!(by("neg-f"), (0, 2, Some(0)), "指摘だけ負");
        assert_eq!(by("neg-v"), (4, 0, Some(4)), "検証済みだけ負");
        assert_eq!(by("both"), (0, 0, Some(0)), "両方負");
        assert_eq!(by("ok"), (3, 3, Some(3)), "ふつうの記録は、そのまま");
        let _ = std::fs::remove_dir_all(&d);
    }

    fn review_with_findings(d: &Path, id: &str, at: u64, n: usize) {
        let f = |t: &str| Finding { file: "a.rs".into(), line: Some(1), severity: "high".into(), title: t.into(), detail: "d".into(), evidence: "e".into(), verified: true, rule: None, ..Default::default() };
        let mut r = rec(id, at);
        r.findings = (0..n).map(|i| f(&format!("f{i}"))).collect();
        append(d, &r).unwrap();
    }

    #[test]
    fn a_failure_in_the_middle_of_a_deletion_leaves_everything_as_it_was() {
        let d = scratch("delete-rollback");
        for (id, at) in [("a", 10), ("b", 20)] {
            review_with_findings(&d, id, at, 2);
            crate::triage::set_with(&d, id, 0, "wait", 2, 100, None).unwrap();
            crate::notes::set_memo(&d, id, 1, 2, "メモ", 100).unwrap();
        }
        // b の行を消そうとすると、失敗するようにする（a は、その前に消し終わっている）
        db::open(&d).unwrap().execute_batch("CREATE TRIGGER stop_b BEFORE DELETE ON reviews WHEN OLD.id = 'b' BEGIN SELECT RAISE(ABORT, 'stop'); END;").unwrap();
        let before = |c: &Connection| ["reviews", "triage", "triage_log", "finding_note"].map(|t| c.query_row(&format!("SELECT COUNT(*) FROM {t}"), [], |r| r.get::<_, i64>(0)).unwrap());
        let snapshot = before(&db::open(&d).unwrap());
        assert!(delete_reviews(&d, &["a".into(), "b".into()]).is_err());
        assert_eq!(before(&db::open(&d).unwrap()), snapshot, "途中で失敗したら、a の分も含めて、何も消えない");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn deleting_nothing_or_the_same_id_twice_counts_each_review_once() {
        let d = scratch("delete-edge");
        review_with_findings(&d, "a", 10, 1);
        review_with_findings(&d, "b", 20, 1);
        assert_eq!(delete_reviews(&d, &[]).unwrap(), 0, "空の一覧は、0 件で、何も消さない");
        assert_eq!(db::open(&d).unwrap().query_row("SELECT COUNT(*) FROM reviews", [], |r| r.get::<_, i64>(0)).unwrap(), 2);
        assert_eq!(delete_reviews(&d, &["a".into(), "a".into()]).unwrap(), 1, "同じ ID を 2 回渡しても、1 件");
        assert_eq!(delete_reviews(&d, &["a".into()]).unwrap(), 0, "もう無いものは、数えない");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn open_count_fails_instead_of_showing_zero_when_the_triage_cannot_be_read() {
        let d = scratch("open-count-broken");
        review_with_findings(&d, "a", 10, 3);
        let conn = db::open(&d).unwrap();
        assert_eq!(open_count(&conn, "/r").unwrap(), 3);
        conn.execute_batch("DROP TABLE triage; CREATE TABLE triage (x INTEGER);").unwrap();
        let err = open_count(&conn, "/r").unwrap_err();
        assert!(err.message(Lang::Ja).contains("仕分けを数えられません"), "0 件に見せず、理由つきのエラーにする: {err:?}");
        drop(conn);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn open_count_subtracts_wait_done_and_dismiss_and_never_goes_below_zero() {
        let d = scratch("open-count-mix");
        review_with_findings(&d, "a", 10, 3);
        // 0: 待ち／1: 無視／2: 対応＋対応済みの印 → 3 件とも、「未」ではない
        for (i, st) in [(0, "wait"), (1, "dismiss"), (2, "fix")] {
            crate::triage::set_with(&d, "a", i, st, 3, 100, None).unwrap();
        }
        crate::notes::set_done(&d, "a", 2, 3, true, 200, None).unwrap();
        // 別のレビュー（未仕分けが 2 件）と、別のリポジトリのレビューは、混ざらない
        review_with_findings(&d, "b", 20, 2);
        let conn = db::open(&d).unwrap();
        conn.execute("UPDATE reviews SET repo = '/other' WHERE id = 'b'", []).unwrap();
        assert_eq!(open_count(&conn, "/r").unwrap(), 0, "3 − (待ち 1 ＋ 無視 1 ＋ 済み 1) ＝ 0。別のリポジトリの分は入らない");
        assert_eq!(open_count(&conn, "/other").unwrap(), 2);
        // 指摘の件数を、仕分けより少なく書き換えても（範囲の外の仕分けは、数えない）、負にならず、0 で止まる
        conn.execute("UPDATE reviews SET findings_count = 1 WHERE id = 'a'", []).unwrap();
        assert_eq!(open_count(&conn, "/r").unwrap(), 0);
        drop(conn);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn open_counts_for_many_repos_match_the_one_by_one_counts() {
        let d = scratch("open-counts-many");
        review_with_findings(&d, "a", 10, 4);
        review_with_findings(&d, "b", 20, 3);
        review_with_findings(&d, "c", 30, 5);
        crate::triage::set_with(&d, "a", 0, "wait", 4, 100, None).unwrap();
        crate::triage::set_with(&d, "a", 1, "dismiss", 4, 101, None).unwrap();
        crate::triage::set_with(&d, "c", 2, "fix", 5, 102, None).unwrap();
        crate::notes::set_done(&d, "c", 2, 5, true, 200, None).unwrap();
        let conn = db::open(&d).unwrap();
        conn.execute("UPDATE reviews SET repo = '/other' WHERE id = 'b'", []).unwrap();
        conn.execute("UPDATE reviews SET repo = '/third' WHERE id = 'c'", []).unwrap();
        let repos: Vec<String> = ["/r", "/other", "/third", "/none"].iter().map(|s| s.to_string()).collect();
        let many = open_counts(&conn, &repos).unwrap();
        for r in &repos {
            assert_eq!(many[r], open_count(&conn, r).unwrap(), "{r}: まとめて数えても、1 つずつ数えたものと同じ");
        }
        assert_eq!((many["/r"], many["/other"], many["/third"], many["/none"]), (2, 3, 4, 0));
        assert!(open_counts(&conn, &[]).unwrap().is_empty());
        drop(conn);
        let _ = std::fs::remove_dir_all(&d);
    }

    fn numbered(id: &str, at: u64, repo: &str, recipe: &str) -> ReviewRecord {
        let mut r = sample_record(id, at);
        r.repo = repo.into();
        r.recipe.id = recipe.into();
        r
    }

    fn seq_of(d: &Path, id: &str) -> Option<u32> {
        summaries_in(d, None, 100).into_iter().find(|s| s.id == id).and_then(|s| s.seq)
    }

    #[test]
    fn review_numbers_count_per_repo_and_recipe_and_are_never_reused_after_deleting() {
        let d = scratch("seq");
        for (id, at, repo, recipe) in [("a1", 1, "/r", "bugs"), ("a2", 2, "/r", "bugs"), ("e1", 3, "/r", "errors"), ("o1", 4, "/other", "bugs"), ("a3", 5, "/r", "bugs")] {
            let mut r = numbered(id, at, repo, recipe);
            append_numbered(&d, &mut r).unwrap();
            assert_eq!(get(&d, id).unwrap().seq, r.seq, "記録に残った番号と、呼んだ側の番号が同じ");
        }
        assert_eq!([("a1", 1), ("a2", 2), ("a3", 3), ("e1", 1), ("o1", 1)].map(|(id, n)| seq_of(&d, id) == Some(n)), [true; 5], "リポジトリ × 観点ごとに数える");
        // 最新を消して、次を足す: 3 を使い回さず、4
        delete_reviews(&d, &["a3".to_string()]).unwrap();
        let mut r = numbered("a4", 6, "/r", "bugs");
        append_numbered(&d, &mut r).unwrap();
        assert_eq!(r.seq, Some(4), "消した番号は、使い回さない");
        // 途中を消しても、他の番号は変わらない
        delete_reviews(&d, &["a1".to_string()]).unwrap();
        assert_eq!((seq_of(&d, "a2"), seq_of(&d, "a4")), (Some(2), Some(4)));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn databases_without_numbers_get_them_once_in_run_order_and_keep_going_after() {
        let d = scratch("seq-migrate");
        // 古い版の状態を作る: 番号が無く、user_version が 3
        for (id, at) in [("late", 30), ("early", 10), ("mid", 20)] {
            append(&d, &numbered(id, at, "/r", "bugs")).unwrap();
        }
        let other = numbered("other", 5, "/r", "errors");
        append(&d, &other).unwrap();
        {
            let conn = db::open(&d).unwrap();
            conn.execute("UPDATE reviews SET seq = NULL, record = json_remove(record, '$.seq')", []).unwrap();
            conn.execute("DELETE FROM review_seq", []).unwrap();
            conn.pragma_update(None, "user_version", 3).unwrap();
        }
        assert_eq!(seq_of(&d, "early"), Some(1), "実行時刻の順に振る");
        assert_eq!((seq_of(&d, "mid"), seq_of(&d, "late"), seq_of(&d, "other")), (Some(2), Some(3), Some(1)));
        assert_eq!(get(&d, "mid").unwrap().seq, Some(2), "記録の JSON にも入る");
        // 2 回目に開いても、振り直さない。続きの番号は 4
        let mut r = numbered("new", 40, "/r", "bugs");
        append_numbered(&d, &mut r).unwrap();
        assert_eq!((r.seq, seq_of(&d, "early")), (Some(4), Some(1)));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn day_is_fixed_at_insert_and_old_numbers_and_last_values_survive_migration() {
        let d = scratch("seq-v5-migrate");
        // 版 4 の状態: 日をまたぐ番号 1〜3、最新（4）は消した。review_seq は日の無い旧形式
        for (id, at, seq) in [("a", 1700000000000u64, 1u32), ("b", 1700100000000, 2), ("c", 1700200000000, 3)] {
            append(&d, &numbered(id, at, "/r", "bugs")).unwrap();
            db::open(&d).unwrap().execute("UPDATE reviews SET seq = ?1 WHERE id = ?2", params![seq, id]).unwrap();
        }
        {
            let conn = db::open(&d).unwrap();
            conn.execute_batch("DROP TABLE review_seq; CREATE TABLE review_seq (repo TEXT NOT NULL, recipe_id TEXT NOT NULL, last INTEGER NOT NULL, PRIMARY KEY (repo, recipe_id)); INSERT INTO review_seq VALUES ('/r','bugs',4);").unwrap();
            conn.pragma_update(None, "user_version", 4).unwrap();
        }
        let conn = db::open(&d).unwrap();
        let seqs: Vec<(String, Option<i64>)> = conn.prepare("SELECT id, seq FROM reviews ORDER BY created_at").unwrap().query_map([], |r| Ok((r.get(0)?, r.get(1)?))).unwrap().flatten().collect();
        assert_eq!(seqs.iter().map(|x| x.1).collect::<Vec<_>>(), vec![Some(1), Some(2), Some(3)], "既存の番号は、振り直さない");
        drop(conn);
        // 最新の記録の日に、旧い最終値 4 を引き継ぐ: その日の次の番号は 5（消した 4 を使い回さない）
        let mut r = numbered("n", 1700200001000, "/r", "bugs");
        append_numbered(&d, &mut r).unwrap();
        assert_eq!(r.seq, Some(5));
        // 保存済みの日は、時刻帯が変わっても動かない（day 列）
        let conn = db::open(&d).unwrap();
        let day: String = conn.query_row("SELECT day FROM reviews WHERE id = 'n'", [], |r| r.get(0)).unwrap();
        assert_eq!(day.len(), 10);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn daily_sequence_resets_on_new_day() {
        let d = scratch("seq-daily-reset");
        // 1日目: 1700000000000 ms
        let day1_1 = numbered("d1_1", 1700000000000, "/r", "bugs");
        append(&d, &day1_1).unwrap();
        let day1_2 = numbered("d1_2", 1700000010000, "/r", "bugs");
        append(&d, &day1_2).unwrap();
        // 2日目: 1700100000000 ms（約27時間後）
        let day2_1 = numbered("d2_1", 1700100000000, "/r", "bugs");
        append(&d, &day2_1).unwrap();

        assert_eq!(seq_of(&d, "d1_1"), Some(1));
        assert_eq!(seq_of(&d, "d1_2"), Some(2));
        assert_eq!(seq_of(&d, "d2_1"), Some(1), "日が変わると 1 から始まる");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_failed_append_neither_burns_a_number_nor_keeps_the_new_one_on_the_record() {
        let d = scratch("seq-dup");
        let mut first = numbered("same", 1, "/r", "bugs");
        append_numbered(&d, &mut first).unwrap();
        assert_eq!(first.seq, Some(1));
        // 同じ id をもう一度: 履歴に書けない
        let mut dup = numbered("same", 2, "/r", "bugs");
        assert!(append_numbered(&d, &mut dup).is_err());
        assert_eq!(dup.seq, None, "呼んだ側の記録は、元の値（番号なし）に戻る");
        // 続きは 2（失敗した分の番号を、飛ばさない）
        let mut next = numbered("next", 3, "/r", "bugs");
        append_numbered(&d, &mut next).unwrap();
        assert_eq!(next.seq, Some(2));
        assert_eq!(summaries_in(&d, None, 10).len(), 2, "履歴は、増えていない");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_failure_to_write_the_last_number_does_not_lose_the_review() {
        let d = scratch("seq-last-fails");
        db::open(&d).unwrap().execute_batch("CREATE TRIGGER fail_seq BEFORE INSERT ON review_seq BEGIN SELECT RAISE(FAIL, 'boom'); END;").unwrap();
        let mut a = numbered("a", 1, "/r", "bugs");
        append_numbered(&d, &mut a).expect("連番の最終値を書けなくても、結果は履歴に残す");
        assert_eq!(get(&d, "a").map(|r| r.seq), Some(Some(1)));
        let mut b = numbered("b", 2, "/r", "bugs");
        append_numbered(&d, &mut b).unwrap();
        assert_eq!(b.seq, Some(2), "次の番号は、履歴の最大値から決まる。飛ばない・重ならない");
        assert!(a.notes.iter().any(|n| n.contains("連番の最終値を書けませんでした")), "黙らず、実行メモに残す: {:?}", a.notes);
        assert!(get(&d, "a").unwrap().notes.iter().any(|n| n.contains("連番の最終値")), "保存された記録にも残る");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_created_time_that_has_no_date_is_an_error_not_an_empty_day() {
        let d = scratch("seq-bad-time");
        let mut r = numbered("x", 1, "/r", "bugs");
        r.created_at = u64::MAX;
        let err = append_numbered(&d, &mut r).unwrap_err();
        assert!(err.message(Lang::Ja).contains("作成時刻"), "{err:?}");
        assert_eq!(r.seq, None);
        let mut r2 = numbered("y", 1, "/r", "bugs");
        r2.created_at = i64::MAX as u64; // SQLite の date() が NULL を返す範囲
        let err = append_numbered(&d, &mut r2).unwrap_err();
        assert!(err.message(Lang::Ja).contains("日付を決められません"), "{err:?}");
        assert_eq!(summaries_in(&d, None, 10).len(), 0, "何も保存しない");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn concurrent_appends_never_get_the_same_number() {
        let d = scratch("seq-threads");
        db::open(&d).unwrap(); // 表を先に作る
        let threads: Vec<_> = (0..2)
            .map(|t| {
                let d = d.clone();
                std::thread::spawn(move || {
                    (0..5)
                        .map(|i| {
                            let mut r = numbered(&format!("t{t}-{i}"), (t * 10 + i) as u64, "/r", "bugs");
                            append_numbered(&d, &mut r).unwrap();
                            r.seq.unwrap()
                        })
                        .collect::<Vec<_>>()
                })
            })
            .collect();
        let mut all: Vec<u32> = threads.into_iter().flat_map(|t| t.join().unwrap()).collect();
        all.sort_unstable();
        assert_eq!(all, (1..=10).collect::<Vec<u32>>(), "10 件が、1〜10 で、重ならない");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn trigger_field_is_backward_compatible_and_persisted() {
        let mut r = sample_record("test-trigger", 100);
        assert_eq!(r.trigger, None);

        // trigger が無い古い JSON を読んでも None になる
        let json = serde_json::to_string(&r).unwrap();
        assert!(!json.contains("\"trigger\""));
        let parsed: ReviewRecord = serde_json::from_str(&json).unwrap();
        assert_eq!(parsed.trigger, None);

        // trigger が指定されていればシリアライズ・デシリアライズされる
        r.trigger = Some("hook".into());
        let json_hook = serde_json::to_string(&r).unwrap();
        assert!(json_hook.contains("\"trigger\":\"hook\""));
        let parsed_hook: ReviewRecord = serde_json::from_str(&json_hook).unwrap();
        assert_eq!(parsed_hook.trigger.as_deref(), Some("hook"));
    }

    // ── StoreError: 言語の検査 ──

    fn every_store_error() -> Vec<StoreError> {
        vec![
            StoreError::WriteHistory { cause: "x-cause".into() },
            StoreError::WriteHistoryRange { created_at: 7 },
            StoreError::WriteHistoryNoDate { created: 7 },
            StoreError::SeqTooBig,
            StoreError::ReadHistory { cause: "x-cause".into() },
            StoreError::RecordUnreadable { id: "x-id".into(), cause: "x-cause".into() },
            StoreError::ReviewUnreadable { id: "x-id".into(), cause: "x-cause".into() },
            StoreError::ReadHistoryRecord { cause: "x-cause".into() },
            StoreError::ReadHistoryShort { cause: "x-cause".into() },
            StoreError::CountTriage { cause: "x-cause".into() },
            StoreError::DeleteBegin { cause: "x-cause".into() },
            StoreError::DeleteTable { table: "x-table".into(), cause: "x-cause".into() },
            StoreError::DeleteHandoffMark { cause: "x-cause".into() },
            StoreError::DeleteReview { cause: "x-cause".into() },
            StoreError::DeleteCommit { cause: "x-cause".into() },
        ]
    }

    /// 種類ごとの番号。**ワイルドカードを置かない**ので、種類を足すと、ここがコンパイルできなくなる（`Db`・`Other` は一覧に入れない）。
    fn store_kind(e: &StoreError) -> usize {
        match e {
            StoreError::WriteHistory { .. } => 0,
            StoreError::WriteHistoryRange { .. } => 1,
            StoreError::WriteHistoryNoDate { .. } => 2,
            StoreError::SeqTooBig => 3,
            StoreError::ReadHistory { .. } => 4,
            StoreError::RecordUnreadable { .. } => 5,
            StoreError::ReviewUnreadable { .. } => 6,
            StoreError::ReadHistoryRecord { .. } => 7,
            StoreError::ReadHistoryShort { .. } => 8,
            StoreError::CountTriage { .. } => 9,
            StoreError::DeleteBegin { .. } => 10,
            StoreError::DeleteTable { .. } => 11,
            StoreError::DeleteHandoffMark { .. } => 12,
            StoreError::DeleteReview { .. } => 13,
            StoreError::DeleteCommit { .. } => 14,
            StoreError::Db(_) => 15,
            StoreError::Other(_) => 16,
        }
    }

    fn has_japanese(s: &str) -> bool {
        s.chars().any(|c| ('\u{3040}'..='\u{30ff}').contains(&c) || ('\u{4e00}'..='\u{9fff}').contains(&c))
    }

    #[test]
    fn the_list_of_every_store_error_covers_every_kind() {
        let mut ids: Vec<usize> = every_store_error().iter().map(store_kind).collect();
        ids.sort_unstable();
        assert_eq!(ids, (0..15).collect::<Vec<_>>(), "`every_store_error()` に、足し忘れ・重複があります");
    }

    #[test]
    fn every_store_error_in_english_has_no_japanese_and_no_leftover_placeholder() {
        for e in every_store_error() {
            let en = e.message(Lang::En);
            assert!(!has_japanese(&en), "{e:?} => {en}");
            assert!(!en.contains('{') && !en.contains('}'), "{e:?} => {en}");
            assert!(!en.trim().is_empty(), "{e:?}");
        }
    }

    #[test]
    fn every_store_error_in_japanese_has_japanese_and_no_leftover_placeholder() {
        for e in every_store_error() {
            let ja = e.message(Lang::Ja);
            assert!(has_japanese(&ja), "{e:?} => {ja}");
            assert!(!ja.contains('{') && !ja.contains('}'), "{e:?} => {ja}");
        }
    }

    #[test]
    fn japanese_messages_are_unchanged_from_before_the_conversion() {
        let ja = |e: StoreError| e.message(Lang::Ja);
        assert_eq!(ja(StoreError::WriteHistory { cause: "c".into() }), "履歴に書けない: c");
        assert_eq!(ja(StoreError::WriteHistoryRange { created_at: 7 }), "履歴に書けない: 作成時刻が範囲外です（7）");
        assert_eq!(ja(StoreError::WriteHistoryNoDate { created: 7 }), "履歴に書けない: 作成時刻（7）から日付を決められません");
        assert_eq!(ja(StoreError::SeqTooBig), "連番が大きすぎます");
        assert_eq!(ja(StoreError::ReadHistory { cause: "c".into() }), "履歴を読み取れません: c");
        assert_eq!(ja(StoreError::ReadHistoryShort { cause: "c".into() }), "履歴を読めません: c");
        assert_eq!(ja(StoreError::ReadHistoryRecord { cause: "c".into() }), "履歴の記録を読めません: c");
        assert_eq!(ja(StoreError::RecordUnreadable { id: "i".into(), cause: "c".into() }), "レビューの記録を読めません（i）: c");
        assert_eq!(ja(StoreError::ReviewUnreadable { id: "i".into(), cause: "c".into() }), "レビューを読み取れません（i）: c");
        assert_eq!(ja(StoreError::CountTriage { cause: "c".into() }), "仕分けを数えられません: c");
        assert_eq!(ja(StoreError::DeleteTable { table: "triage".into(), cause: "c".into() }), "triage を消せません: c");
        assert_eq!(ja(StoreError::DeleteCommit { cause: "c".into() }), "削除を確定できません: c");
    }

    #[test]
    fn a_db_failure_inside_a_store_error_follows_the_language() {
        let e = StoreError::Db(crate::db::DbError::NewerSchema { version: 9, supported: 4 });
        assert!(!has_japanese(&e.message(Lang::En)));
        assert!(has_japanese(&e.message(Lang::Ja)));
    }
}
