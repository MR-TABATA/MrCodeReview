pub use mrcr_core::{agent_report, carry, db, findings, format, hooks, i18n, instructions, notes, proc, related, snapshot, spec, spec_folder, store, triage, trust, usage};

mod applang;
mod applock;
mod byok;
mod handoff;
mod keychain;
mod provider;
mod recipe;
mod repodata;
mod repos;
mod report;
mod report_xlsx;
mod settings;

use provider::ProviderInfo;
use recipe::Recipe;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::time::{Instant, SystemTime, UNIX_EPOCH};
use store::{ReviewRecord, ReviewSummary, SnapshotRecord};
use tauri::{Emitter, Manager};

/// 画面へ返す文を、アプリのいまの表示言語（`applang`）で選ぶ。
fn tx() -> &'static i18n::AppTexts {
    &applang::get().texts().app
}

#[derive(Deserialize, Serialize, Debug, Clone)]
pub struct SpecParam {
    /// "file"（リポジトリ内）| "folder"（設計書フォルダ。リポジトリの外）| "paste"
    pub source_type: String,
    pub file_path: Option<String>,
    pub section: Option<String>,
    pub paste_text: Option<String>,
}

#[derive(Serialize, Debug, Clone)]
pub struct SpecPreview {
    pub display_name: String,
    pub content: String,
    pub char_count: usize,
    pub estimated_tokens: usize,
    pub content_hash: String,
    pub sections: Vec<spec::SectionMeta>,
}

struct AppState {
    /// 履歴の保存先。`MRCR_DATA_DIR` があればそちら（試験用）、無ければアプリのデータ領域。
    data_dir: PathBuf,
    /// 置き場の移しで、利用者に伝えたいことがあるとき（`datadir::resolve`）。画面が、起動時に読む。
    data_notice: Option<String>,
    /// 画面・メニュー・報告書・依頼の文面に出す、このアプリの名前（`display_name`）。
    app_name: String,
    /// 同時起動のロック。**持っているあいだ、ロックが続く**ので、使わなくても、プロセスの終わりまで持つ。
    _lock: Option<applock::AppLock>,
}

/// このアプリの名前（画面・メニュー・窓のタイトル・報告書・依頼の文面）。
#[tauri::command]
fn app_name(state: tauri::State<'_, AppState>) -> String {
    state.app_name.clone()
}

/// 置き場について、利用者に伝えること（無ければ `None`）。起動のたびに、同じ条件なら、同じ文が返る。
#[tauri::command]
fn data_dir_notice(state: tauri::State<'_, AppState>) -> Option<String> {
    state.data_notice.clone()
}

fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

#[derive(Serialize)]
struct SnapshotInfo {
    repo: String,
    head: String,
    /// 比較元（差分の元になるコミット）
    base: snapshot::Base,
    diff_hash: String,
    diff_bytes: usize,
    files: Vec<store::FileRef>,
    excluded: Vec<snapshot::Excluded>,
    /// 文字数ではなくバイト数からの粗い推定（4 バイト ≒ 1 トークン）。実測ではない。
    estimated_input_tokens: usize,
}

/// 記録に、仕分けの状態を添えて画面に渡す（記録そのものは書き換えない）。
#[derive(Serialize)]
struct ReviewView {
    #[serde(flatten)]
    record: ReviewRecord,
    /// 指摘ごとの状態: "new" | "fix" | "wait" | "dismiss"
    triage: Vec<String>,
    /// 指摘ごとの、対応メモ・対応済みの印・最後に仕分けた時刻。
    /// （名前は `finding_notes`。記録に、実行メモの `notes` があり、同じ名前だと、平らに重ねたときにぶつかる）
    finding_notes: Vec<notes::Note>,
    /// 指摘ごとの、エージェントの「対応の報告」（会話の記録から取り込んだ申告）。取り込んでいなければ null
    agent_reports: Vec<Option<agent_report::AgentReport>>,
}

fn view(data_dir: &Path, record: ReviewRecord) -> ReviewView {
    let triage = triage::get(data_dir, &record.id, record.findings.len());
    let finding_notes = notes::get_all(data_dir, &record.id, record.findings.len());
    let agent_reports = agent_report::get_all(data_dir, &record.id, record.findings.len());
    ReviewView { record, triage, finding_notes, agent_reports }
}

/// 「対応内容を取り込む」の結果。
#[derive(Serialize, Debug)]
struct AgentFetch {
    /// まだ、ログを読む許可を、もらっていない（読まずに返した）
    needs_consent: bool,
    /// ログから見つかった報告の数（このレビューの指摘に当たるもの）
    found: usize,
    /// 新しく保存した・内容が変わった件数
    updated: usize,
    files_scanned: usize,
    files_with_tag: usize,
    unreadable_lines: usize,
    ignored: usize,
    /// 上限のために調べなかった、古いログの数
    skipped_files: usize,
    agent_reports: Vec<Option<agent_report::AgentReport>>,
}

/// 指定したレビューの、指摘の件数と、仕分けの件数だけ（履歴の一覧を作り直さない軽い版）。まとめて実行のあとの帯を、自動で更新するため。
#[derive(Serialize)]
struct ReviewCountsRow {
    id: String,
    findings: usize,
    counts: store::TriageCounts,
}

#[tauri::command]
fn review_counts(state: tauri::State<'_, AppState>, ids: Vec<String>) -> Result<Vec<ReviewCountsRow>, String> {
    Ok(store::counts_for(&state.data_dir, &ids).map_err(applang::store_error)?.into_iter().map(|(id, findings, counts)| ReviewCountsRow { id, findings, counts }).collect())
}

/// 指摘 `count` 件ぶんの、エージェントの報告だけを読む（レビュー本体〈プロンプト・差分・応答〉を読まない軽い版）。
/// 開いているカードを、履歴の件数と同じ時点のデータに追いつかせるため。読み取りに失敗したら、エラー（画面は、いまの表示を残す）。
#[tauri::command]
fn get_agent_reports(state: tauri::State<'_, AppState>, id: String, count: usize) -> Result<Vec<Option<agent_report::AgentReport>>, String> {
    agent_report::try_get_all(&state.data_dir, &id, count).map_err(applang::agent_report_error)
}

/// 会話の記録（Claude Code のログ）から、このレビューの「対応の報告」を取り込む。
/// 初めては、`consent` が true のときだけ読む（許可は、1 回、覚える）。読むのは、識別子を含む行だけ。
#[tauri::command]
async fn fetch_agent_reports(state: tauri::State<'_, AppState>, id: String, consent: bool) -> Result<AgentFetch, String> {
    let data_dir = state.data_dir.clone();
    tauri::async_runtime::spawn_blocking(move || fetch_agent_reports_in(&data_dir, &agent_report::Sources::from_env(), &id, consent)).await.map_err(|e| e.to_string())?
}

/// 「いまの差分」: レビューしたときの比較元（固定したコミット）から、**いまの作業ツリー**までの差分。
/// エージェントが直したあとを、見るためのもの（読み取りだけ。LLM は使わない）。
#[derive(Serialize, Debug)]
struct CurrentDiff {
    /// いまの差分の本文（送ったときと、同じ作り）
    diff_text: String,
    diff_hash: String,
    /// いまの HEAD
    head: String,
    /// いまの差分に含まれるファイル数と、含めなかったもの
    files: usize,
    excluded: Vec<snapshot::Excluded>,
    /// レビューした時点の差分と、同じか（識別子が同じ）
    same_as_review: bool,
}

#[tauri::command]
async fn current_diff(state: tauri::State<'_, AppState>, id: String) -> Result<CurrentDiff, String> {
    let data_dir = state.data_dir.clone();
    tauri::async_runtime::spawn_blocking(move || current_diff_in(&data_dir, &id)).await.map_err(|e| e.to_string())?
}

fn current_diff_in(data_dir: &Path, id: &str) -> Result<CurrentDiff, String> {
    let rec = find_review(data_dir, id).ok_or_else(|| i18n::fill(tx().review_not_found, &[("id", &id)]))?;
    // 比較元は、レビューのときに解決した**コミットのハッシュ**で固定する（`HEAD` のままだと、あいだにコミットすると、基準が動く）。
    // ハッシュの無い古い記録は、そのときの HEAD で代える（そのころは、いつも HEAD との比較だった）。
    let base = if rec.snapshot.base.hash.is_empty() { rec.snapshot.head.clone() } else { rec.snapshot.base.hash.clone() };
    let top = snapshot::toplevel(&rec.repo).map_err(|e| applang::snapshot_framed(e, snapshot::Frame::OpenRepoAt(&rec.repo)))?;
    let eff = settings::load_effective(data_dir, Some(Path::new(&top)))?;
    let snap = snapshot::take_with_base(&rec.repo, &eff.settings.snapshot_limits().in_lang(applang::get()), Some(&base)).map_err(applang::snapshot_error)?;
    Ok(CurrentDiff {
        same_as_review: snap.diff_hash == rec.snapshot.diff_hash,
        diff_hash: snap.diff_hash,
        head: snap.head,
        files: snap.files.len(),
        excluded: snap.excluded,
        diff_text: snap.diff_text,
    })
}

/// 会話の記録を読む許可が、出ているか。
#[tauri::command]
fn agent_log_consent(state: tauri::State<'_, AppState>) -> Result<bool, String> {
    agent_report::consented(&state.data_dir).map_err(applang::agent_report_error)
}

/// 会話の記録を読む許可を、取り消す（取り込み済みの報告は、残る）。
#[tauri::command]
fn revoke_agent_log_consent(state: tauri::State<'_, AppState>) -> Result<(), String> {
    agent_report::revoke_consent(&state.data_dir).map_err(applang::agent_report_error)
}

fn fetch_agent_reports_in(data_dir: &Path, sources: &agent_report::Sources, id: &str, consent: bool) -> Result<AgentFetch, String> {
    let rec = store::get(data_dir, id).ok_or_else(|| i18n::fill(tx().review_not_found_long, &[("id", &id)]))?;
    let n = rec.findings.len();
    if !agent_report::consented(data_dir).map_err(applang::agent_report_error)? {
        if !consent {
            // 許可がなければ、ログには、触らない
            return Ok(AgentFetch { needs_consent: true, found: 0, updated: 0, files_scanned: 0, files_with_tag: 0, unreadable_lines: 0, ignored: 0, skipped_files: 0, agent_reports: agent_report::try_get_all(data_dir, &rec.id, n).map_err(applang::agent_report_error)? });
        }
        agent_report::set_consent(data_dir).map_err(applang::agent_report_error)?;
    }
    let scan = agent_report::scan(sources, &rec.id, n, rec.created_at).map_err(applang::agent_report_error)?;
    let updated = agent_report::save(data_dir, &rec.id, &scan.reports).map_err(applang::agent_report_error)?;
    Ok(AgentFetch {
        needs_consent: false,
        found: scan.reports.len(),
        updated,
        files_scanned: scan.files_scanned,
        files_with_tag: scan.files_with_tag,
        unreadable_lines: scan.unreadable_lines,
        ignored: scan.ignored,
        skipped_files: scan.skipped_files,
        agent_reports: agent_report::try_get_all(data_dir, &rec.id, n).map_err(applang::agent_report_error)?,
    })
}

/// 仕分けとメモを変えた結果。画面は、これでカードを更新する。
#[derive(Serialize)]
struct Handling {
    triage: Vec<String>,
    notes: Vec<notes::Note>,
}

fn handling(data_dir: &Path, rec: &ReviewRecord) -> Handling {
    Handling { triage: triage::get(data_dir, &rec.id, rec.findings.len()), notes: notes::get_all(data_dir, &rec.id, rec.findings.len()) }
}

/// ボタンにするレシピと、気づいてほしいこと（設定の間違いなど）。
#[derive(Serialize)]
struct RecipeList {
    recipes: Vec<Recipe>,
    warnings: Vec<String>,
}

/// Git フック（post-commit）の状態。登録したリポジトリだけ。
#[tauri::command]
async fn hook_status(state: tauri::State<'_, AppState>, repo: String) -> Result<hooks::Status, String> {
    let data_dir = state.data_dir.clone();
    tauri::async_runtime::spawn_blocking(move || hook_status_checked(&data_dir, &repo)).await.map_err(|e| e.to_string())?
}

/// フックの ON/OFF と観点を設定する（ON なら、フックを入れる）。登録したリポジトリだけ。
#[tauri::command]
async fn hook_set(state: tauri::State<'_, AppState>, repo: String, enabled: bool, recipes: Vec<String>, specs: Option<Vec<String>>, ext_specs: Option<Vec<String>>) -> Result<hooks::Status, String> {
    let data_dir = state.data_dir.clone();
    let specs = specs.unwrap_or_default();
    tauri::async_runtime::spawn_blocking(move || hook_set_with_ext(&data_dir, &repo, enabled, &recipes, &specs, ext_specs.as_deref())).await.map_err(|e| e.to_string())?
}

/// 入口の確認（登録済みか）つき。コマンドは、この 2 つだけを呼ぶ。
fn hook_status_checked(data_dir: &Path, repo: &str) -> Result<hooks::Status, String> {
    repos::require_registered(data_dir, repo).map_err(|e| e.localized())?;
    hooks::status(data_dir, repo, applang::get()).map_err(applang::hook_error)
}

/// 設計書フォルダの指定（`ext_specs`）を、いまの設定のまま残す形（試験と、リポジトリ内の設計書だけを扱う呼び出し用）。
#[cfg(test)]
fn hook_set_checked(data_dir: &Path, repo: &str, enabled: bool, recipes: &[String], specs: &[String]) -> Result<hooks::Status, String> {
    hook_set_with_ext(data_dir, repo, enabled, recipes, specs, None)
}

/// `ext_specs` が `None`（画面が、設計書フォルダの指定を知らないとき）は、いまの設定のものを、そのまま残す。
/// `Some`（空も含む）は、その内容に置き換える。
fn hook_set_with_ext(data_dir: &Path, repo: &str, enabled: bool, recipes: &[String], specs: &[String], ext_specs: Option<&[String]>) -> Result<hooks::Status, String> {
    repos::require_registered(data_dir, repo).map_err(|e| e.localized())?;
    let ext_specs: Vec<String> = match ext_specs {
        Some(e) => e.to_vec(),
        None => hooks::status(data_dir, repo, applang::get()).map_err(applang::hook_error)?.ext_specs,
    };
    hooks::set_specs(data_dir, repo, enabled, recipes, specs, &ext_specs, applang::get()).map_err(applang::hook_error)
}

#[tauri::command]
fn list_recipes(state: tauri::State<'_, AppState>, repo: Option<String>, lang: Option<String>) -> RecipeList {
    let lang_str = lang.as_deref().unwrap_or_else(|| i18n::Lang::default().code());
    recipe_list_with_lang(&state.data_dir, repo.as_deref(), lang_str)
}

fn recipe_list_with_lang(_data_dir: &Path, repo: Option<&str>, lang: &str) -> RecipeList {
    let mut warnings = Vec::new();
    let resolved_lang = match resolve_lang_arg(Some(lang)) {
        Ok(l) => l,
        Err(e) => {
            warnings.push(e);
            "ja"
        }
    };
    let root = repo.filter(|r| !r.is_empty()).and_then(|r| snapshot::toplevel(r).ok());
    let root_path = root.as_deref().map(Path::new);
    let recipes = recipe::list_with_lang(root_path, resolved_lang);
    RecipeList { recipes, warnings }
}

/// リポジトリ側の観点（`.mrcodereview/recipes/*.md`）の検査の結果。CLI の `mrcr recipes check --json` と同じ形。LLM は呼ばない。
/// リポジトリが指定されていない・見つからないときは、観点が 0 件の結果を返す。検査そのものが失敗したときは、理由をエラーで返す。
#[tauri::command]
async fn recipe_check_report(repo: Option<String>, lang: Option<String>) -> Result<Value, String> {
    // git の起動と、観点ファイルの読み込みを、画面を動かす本線で待たない（裏の作業用スレッドで行う）
    tauri::async_runtime::spawn_blocking(move || recipe_check_report_checked(repo, lang)).await.map_err(|e| e.to_string())?
}

fn recipe_check_report_checked(repo: Option<String>, lang: Option<String>) -> Result<Value, String> {
    let l = i18n::Lang::from_code(lang.as_deref().unwrap_or("ja")).unwrap_or_default();
    let Some(root) = repo.filter(|r| !r.is_empty()).and_then(|r| snapshot::toplevel(&r).ok()) else {
        return Ok(serde_json::json!({ "dir": "", "checked": 0, "errors": 0, "warnings": 0, "recipes": [] }));
    };
    match mrcr_core::recipe_check::check(Path::new(&root), None) {
        Ok(report) => Ok(mrcr_core::recipe_check::to_json(&report, l)),
        Err(f) => Err(mrcr_core::recipe_check::failure_message(&f, l)),
    }
}

/// 開いてよい観点ファイルか確かめて、実際のパスを返す。`<repo>/.mrcodereview/recipes/` の直下の `.md` だけ。
/// ファイル名にパスの区切りや `..` があるもの、シンボリックリンクで外を指すものは、断る。
fn recipe_file_path(root: &Path, file: &str) -> Result<PathBuf, String> {
    if file.is_empty() || file.contains(['/', '\\', '\0']) || file == "." || file == ".." || !file.ends_with(".md") {
        return Err(i18n::fill(tx().recipe_file_bad_name, &[("file", &file)]));
    }
    let dir = root.join(".mrcodereview").join("recipes");
    let dir = dir.canonicalize().map_err(|e| i18n::fill(tx().recipe_dir_open, &[("dir", &dir.display().to_string()), ("e", &e.to_string())]))?;
    let p = dir.join(file).canonicalize().map_err(|e| i18n::fill(tx().recipe_file_missing, &[("file", &file), ("e", &e.to_string())]))?;
    if p.parent() != Some(dir.as_path()) || !p.is_file() {
        return Err(i18n::fill(tx().recipe_file_outside, &[("file", &file)]));
    }
    Ok(p)
}

/// `open` に渡す引数。`reveal` なら、Finder でそのファイルを選んだ状態で開く（`-R`）。
#[cfg_attr(not(any(target_os = "macos", test)), allow(dead_code))]
fn opener_args(p: &Path, reveal: bool) -> Vec<std::ffi::OsString> {
    let mut a: Vec<std::ffi::OsString> = Vec::new();
    if reveal {
        a.push("-R".into());
    }
    a.push(p.as_os_str().to_owned());
    a
}

/// 開く道具（macOS の `open`）を実行して、終了コードを結果にする。起動できない・0 以外で終わったときは、理由つきの Err。
#[cfg_attr(not(any(target_os = "macos", test)), allow(dead_code))]
fn run_opener(program: &str, p: &Path, reveal: bool) -> Result<(), String> {
    let st = std::process::Command::new(program).args(opener_args(p, reveal)).status().map_err(|e| i18n::fill(tx().open_failed, &[("e", &e.to_string())]))?;
    if st.success() {
        Ok(())
    } else {
        Err(i18n::fill(tx().open_failed_code, &[("program", &program.to_string()), ("code", &st.code().unwrap_or(-1).to_string())]))
    }
}

/// 観点ファイルを、標準のアプリで開く。`reveal` なら、Finder でそのファイルを選んだ状態で開く。
#[tauri::command]
async fn open_recipe_file(repo: String, file: String, reveal: bool) -> Result<(), String> {
    // `open` の終了を待つので、画面を動かす本線ではなく、裏の作業用スレッドで行う
    tauri::async_runtime::spawn_blocking(move || open_recipe_file_checked(repo, file, reveal)).await.map_err(|e| e.to_string())?
}

fn open_recipe_file_checked(repo: String, file: String, reveal: bool) -> Result<(), String> {
    let root = snapshot::toplevel(&repo).map_err(|e| applang::snapshot_framed(e, snapshot::Frame::OpenRepo))?;
    let p = recipe_file_path(Path::new(&root), &file)?;
    #[cfg(target_os = "macos")]
    {
        run_opener("open", &p, reveal)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (p, reveal);
        Err(tx().os_unsupported.to_string())
    }
}

/// トークン使用量の集計（記録した、測った値だけ）。`since_ms` 以降だけを数える。None なら、すべて。
#[tauri::command]
async fn usage_summary(state: tauri::State<'_, AppState>, since_ms: Option<u64>) -> Result<usage::Summary, String> {
    let data_dir = state.data_dir.clone();
    let lang = applang::get();
    // 期間で絞り、必要な列だけを読む。重い読み取りは、ほかのコマンドを待たせないよう、別のスレッドで行う
    tauri::async_runtime::spawn_blocking(move || {
        // 読み取りに失敗したら、ゼロに見せず、エラーを返す。読めなかった記録は、件数を添える
        let (rows, unreadable) = store::usage_rows(&data_dir, since_ms).map_err(|e| i18n::fill(tx().usage_unreadable, &[("cause", &applang::store_error(e))]))?;
        let mut s = usage::summarize_slim(&rows, since_ms, lang);
        s.unreadable = unreadable;
        Ok(s)
    })
    .await
    .map_err(|e| e.to_string())?
}

/// 過去の実績からの、所要時間の目安。同じ LLM・同じ観点で、新しい順に 10 件まで。モックは、本物の時間ではないので数えない。
#[tauri::command]
fn duration_stats(state: tauri::State<'_, AppState>, provider_id: String, recipe_id: String) -> usage::Durations {
    if provider_id == "mock" {
        return usage::durations(&[]);
    }
    usage::durations(&store::recent_durations(&state.data_dir, &provider_id, &recipe_id, 10))
}

/// レポート（成果物にできるレビューの記録）の、プレビュー。画面に出す HTML と、件数のまとめ。
#[derive(Serialize)]
struct ReportPreview {
    html: String,
    summary: report::Summary,
}

/// 画面から渡された指定を整える。リポジトリは、記録に残っている根のパスに直す。
fn report_options(mut o: report::Options) -> report::Options {
    o.repo = history_repo(o.repo.as_deref());
    o
}

#[tauri::command]
async fn report_preview(state: tauri::State<'_, AppState>, options: report::Options) -> Result<ReportPreview, String> {
    let data_dir = state.data_dir.clone();
    let app_name = state.app_name.clone();
    tauri::async_runtime::spawn_blocking(move || {
        // 読み取りに失敗したら、エラーを返す（画面に理由が出て、出力できなくなる）
        let r = report::build(&data_dir, &report_options(options), &app_name, env!("CARGO_PKG_VERSION"))?;
        Ok(ReportPreview { html: report::html(&r), summary: r.summary.clone() })
    })
    .await
    .map_err(|e| e.to_string())?
}

/// 書き出し先として使えるパスか。絶対パスで、拡張子が形式と合い、置く場所（フォルダ）があること。
fn check_output_path(path: &str, ext: &str) -> Result<std::path::PathBuf, String> {
    let p = std::path::PathBuf::from(path);
    if !p.is_absolute() {
        return Err(i18n::fill(tx().save_path_absolute, &[("path", &path)]));
    }
    if p.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase).as_deref() != Some(ext) {
        return Err(i18n::fill(tx().save_ext, &[("ext", &ext), ("path", &path)]));
    }
    if p.is_dir() {
        return Err(i18n::fill(tx().save_is_dir, &[("path", &path)]));
    }
    match p.parent() {
        Some(dir) if dir.is_dir() => Ok(p),
        _ => Err(i18n::fill(tx().save_dir_missing, &[("path", &path)])),
    }
}

/// レポートを、ファイルに書き出す。`format` は "md" か "xlsx"（PDF は、画面の印刷から）。書いたパスを返す。
#[tauri::command]
async fn report_save(state: tauri::State<'_, AppState>, options: report::Options, format: String, path: String) -> Result<String, String> {
    let ext = match format.as_str() {
        "md" => "md",
        "xlsx" => "xlsx",
        other => return Err(i18n::fill(tx().unknown_format, &[("other", &other)])),
    };
    let out = check_output_path(&path, ext)?;
    let data_dir = state.data_dir.clone();
    let app_name = state.app_name.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let r = report::build(&data_dir, &report_options(options), &app_name, env!("CARGO_PKG_VERSION"))?;
        match ext {
            "md" => std::fs::write(&out, report::markdown(&r)).map_err(|e| i18n::fill(tx().write_failed, &[("path", &out.display().to_string()), ("e", &e.to_string())]))?,
            _ => report_xlsx::write(&r, &out)?,
        }
        Ok(out.to_string_lossy().into_owned())
    })
    .await
    .map_err(|e| e.to_string())?
}

/// この窓の印刷を開く（macOS の印刷画面から、「PDF として保存」できる）。レポートの PDF 出力に使う。
#[tauri::command]
fn print_page(window: tauri::WebviewWindow) -> Result<(), String> {
    window.print().map_err(|e| i18n::fill(tx().print_failed, &[("e", &e.to_string())]))
}

#[tauri::command]
fn list_providers(state: tauri::State<'_, AppState>) -> Vec<ProviderInfo> {
    // 設定ファイルが壊れているときも、一覧は出す（理由は、設定画面の「LLM プロバイダ」に出る）
    let cfg = byok::load(&state.data_dir).unwrap_or_default();
    provider::all(state.data_dir.clone(), cfg, applang::get()).iter().map(|p| p.info()).collect()
}

/// 登録リポジトリの状態（設定の「リポジトリ」タブ）。読み取りだけ（`git rev-parse`）。
#[derive(Serialize, Debug, PartialEq)]
struct RepoStatus {
    path: String,
    /// "ok"（git のリポジトリ）| "missing"（フォルダが無い）| "not_git"（git のリポジトリではない）
    state: &'static str,
    /// 登録したのがサブディレクトリのとき、リポジトリの根（履歴は、根のパスで結びつく）
    root: Option<String>,
}

fn repo_status_of(path: &str) -> RepoStatus {
    let p = Path::new(path);
    if !p.is_dir() {
        return RepoStatus { path: path.into(), state: "missing", root: None };
    }
    match snapshot::toplevel(path) {
        Ok(top) => {
            let same = match (std::fs::canonicalize(&top), std::fs::canonicalize(p)) {
                (Ok(a), Ok(b)) => a == b,
                _ => top == path.trim_end_matches('/'),
            };
            RepoStatus { path: path.into(), state: "ok", root: if same { None } else { Some(top) } }
        }
        Err(_) => RepoStatus { path: path.into(), state: "not_git", root: None },
    }
}

/// 登録したリポジトリが、いまも使えるか（移動・削除・git でなくなった、に気づくため）。
#[tauri::command]
async fn repo_status(paths: Vec<String>) -> Result<Vec<RepoStatus>, String> {
    tauri::async_runtime::spawn_blocking(move || paths.iter().map(|p| repo_status_of(p)).collect()).await.map_err(|e| e.to_string())
}

/// 各リポジトリの、データの量（履歴・指摘・仕分け・メモ）。読み取りだけ。解除の可否の判断と、削除の確認に使う。
#[tauri::command]
async fn repo_data(state: tauri::State<'_, AppState>, paths: Vec<String>) -> Result<Vec<repodata::RepoDataRow>, String> {
    let data_dir = state.data_dir.clone();
    tauri::async_runtime::spawn_blocking(move || repodata::summaries(&data_dir, &paths).map_err(applang::repodata_error)).await.map_err(|e| e.to_string())?
}

/// 登録の一覧と、枠の上限。初回だけ、以前の版（画面の `localStorage`）の登録を取り込む（上限は見ない。取り込み済みなら、読むだけ）。
#[tauri::command]
async fn repos_load(state: tauri::State<'_, AppState>, legacy: Vec<repos::LegacyRepo>) -> Result<repos::RepoList, String> {
    let data_dir = state.data_dir.clone();
    tauri::async_runtime::spawn_blocking(move || repos::import_legacy(&data_dir, &legacy)).await.map_err(|e| e.to_string())?
        .map_err(|e| e.localized())
}

/// リポジトリを登録する。上限に達していて、新しい行が要るときは、何も変えず `limit_reached` を返す。
#[tauri::command]
async fn repo_add(state: tauri::State<'_, AppState>, path: String, name: Option<String>, confirm_move: Option<bool>) -> Result<repos::AddOutcome, String> {
    let data_dir = state.data_dir.clone();
    tauri::async_runtime::spawn_blocking(move || repos::add_with(&data_dir, &path, name.as_deref(), confirm_move.unwrap_or(false)))
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.localized())
}

#[tauri::command]
async fn repo_rename(state: tauri::State<'_, AppState>, id: String, name: Option<String>) -> Result<repos::RepoList, String> {
    let data_dir = state.data_dir.clone();
    tauri::async_runtime::spawn_blocking(move || repos::rename(&data_dir, &id, name.as_deref())).await.map_err(|e| e.to_string())?
        .map_err(|e| e.localized())
}

#[tauri::command]
async fn repo_restore(state: tauri::State<'_, AppState>, id: String) -> Result<repos::RepoList, String> {
    let data_dir = state.data_dir.clone();
    tauri::async_runtime::spawn_blocking(move || repos::restore(&data_dir, &id)).await.map_err(|e| e.to_string())?
        .map_err(|e| e.localized())
}

#[tauri::command]
async fn repo_move(state: tauri::State<'_, AppState>, id: String, delta: i32) -> Result<repos::RepoList, String> {
    let data_dir = state.data_dir.clone();
    tauri::async_runtime::spawn_blocking(move || repos::move_row(&data_dir, &id, delta)).await.map_err(|e| e.to_string())?
        .map_err(|e| e.localized())
}

/// 解除する。履歴が 1 件もなければ登録ごと消え（枠が戻る）、あれば非表示にするだけ（枠は戻らない）。
#[tauri::command]
async fn repo_unlink(state: tauri::State<'_, AppState>, id: String) -> Result<repos::UnlinkOutcome, String> {
    let data_dir = state.data_dir.clone();
    tauri::async_runtime::spawn_blocking(move || repos::unlink(&data_dir, &id)).await.map_err(|e| e.to_string())?
        .map_err(|e| e.localized())
}

#[derive(Serialize)]
struct DeleteOutcome {
    removed: repodata::RepoData,
    #[serde(flatten)]
    list: repos::RepoList,
    /// フォルダが無くなっていて、どの登録のものか決められない履歴の件数（消していない）
    unattributed_reviews: usize,
}

/// 「データを削除して、枠を空ける」: データ（履歴・仕分け・メモ・エージェントの報告）と登録を、すべて削除する。**元に戻せない。**
/// 1 つのトランザクションで消す。リポジトリの中身や、リポジトリ内に書き出したファイルには、触れない。
#[tauri::command]
async fn repo_delete_data(state: tauri::State<'_, AppState>, id: String) -> Result<DeleteOutcome, String> {
    let data_dir = state.data_dir.clone();
    tauri::async_runtime::spawn_blocking(move || repos::delete_data(&data_dir, &id).map(|(removed, list, unattributed_reviews)| DeleteOutcome { removed, list, unattributed_reviews }))
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.localized())
}

/// BYOK の状態（キーの有無と末尾 4 文字・モデル名・最大出力トークン）。キーそのものは返さない。
#[tauri::command]
fn byok_status(state: tauri::State<'_, AppState>) -> byok::Status {
    byok::status(&state.data_dir)
}

/// API キーを、macOS キーチェーンに保存する（`settings.json` などには書かない）。
#[tauri::command]
fn byok_save_key(key: String) -> Result<(), String> {
    let key = keychain::validate_key(&key).map_err(applang::keychain_error)?;
    keychain::set(keychain::SERVICE, keychain::ACCOUNT_ANTHROPIC, &key).map_err(applang::keychain_error)
}

/// 保存したキーを、キーチェーンから消す。
#[tauri::command]
fn byok_delete_key() -> Result<(), String> {
    keychain::delete(keychain::SERVICE, keychain::ACCOUNT_ANTHROPIC).map_err(applang::keychain_error)
}

/// モデル名と最大出力トークンを保存する（キーではない設定。`byok.json`）。
#[tauri::command]
fn byok_save_config(state: tauri::State<'_, AppState>, model: String, max_tokens: u64) -> Result<(), String> {
    byok::save(&state.data_dir, &byok::Config { model: model.trim().to_string(), max_tokens }).map_err(applang::byok_error)
}

/// 登録済みのリポジトリごとの、いまのブランチ名（画面のヘッダーとリポジトリの一覧に出す）。
/// detached HEAD・Git のリポジトリではない・登録されていないものは None。登録されていない場所は、読まない。
#[tauri::command]
async fn repo_branches(state: tauri::State<'_, AppState>, paths: Vec<String>) -> Result<std::collections::HashMap<String, Option<String>>, String> {
    let data_dir = state.data_dir.clone();
    tauri::async_runtime::spawn_blocking(move || repo_branches_checked(&data_dir, &paths)).await.map_err(|e| e.to_string())
}

fn repo_branches_checked(data_dir: &Path, paths: &[String]) -> std::collections::HashMap<String, Option<String>> {
    // git を、リポジトリごとに、並行して起動する（数十件でも、順に待たない）
    let branches = repodata::parallel_map(paths, repodata::GIT_PARALLEL, |p| if repos::require_registered(data_dir, p).is_ok() { snapshot::current_branch(p) } else { None });
    paths.iter().cloned().zip(branches).collect()
}

/// 登録済みのリポジトリごとの、Git フックの要約（ON/OFF・入っているか）。リポジトリの一覧に出す。
/// 登録されていない場所は None（読まない＝対象外）。**読み取りに失敗したものは、None にせず、理由つき（`error`）で返す**
/// （設定ファイルが壊れているのか、対象外なのかを、区別できるように）。失敗は、ログにも残す。
#[tauri::command]
async fn repo_hooks(state: tauri::State<'_, AppState>, paths: Vec<String>) -> Result<std::collections::HashMap<String, Option<hooks::Brief>>, String> {
    let data_dir = state.data_dir.clone();
    tauri::async_runtime::spawn_blocking(move || repo_hooks_checked(&data_dir, &paths)).await.map_err(|e| e.to_string())
}

fn repo_hooks_checked(data_dir: &Path, paths: &[String]) -> std::collections::HashMap<String, Option<hooks::Brief>> {
    let briefs = repodata::parallel_map(paths, repodata::GIT_PARALLEL, |p| {
        if repos::require_registered(data_dir, p).is_err() {
            return None;
        }
        Some(hooks::brief(data_dir, p, applang::get()).unwrap_or_else(|e| {
            let e = applang::hook_error(e);
            eprintln!("Git フックの状態を読めません（{p}）: {e}");
            hooks::Brief { enabled: false, installed: None, error: Some(e) }
        }))
    });
    paths.iter().cloned().zip(briefs).collect()
}

/// リポジトリ内の観点（`.mrcodereview/recipes/`）・パスごとの指示（`.mrcodereview/instructions/`）の、確認の状態。
#[derive(Serialize, Debug, Clone, PartialEq)]
struct RepoTrust {
    repo: String,
    /// `no-files`（確認するものが無い）・`trusted`・`never-confirmed`・`changed`（確認したあとに変わった）・`unreadable`
    state: String,
    /// 対象のファイル（リポジトリの根からの相対パス）。
    files: Vec<String>,
    /// 使わなかった理由など（画面に出す文）。
    notes: Vec<String>,
    /// いま読んだ内容のハッシュ。確認するときに、画面に見せた内容と同じか、突き合わせるのに使う。
    hash: String,
    /// 規約ファイル（根の `CLAUDE.md`・`AGENTS.md`）。観点 `conventions` を使うときだけ要る、別の確認。
    conventions: ConventionsTrust,
}

#[derive(Serialize, Debug, Clone, PartialEq)]
struct ConventionsTrust {
    /// `no-files`（読める規約ファイルが無い）・`trusted`・`never-confirmed`・`changed`・`unreadable`
    state: String,
    /// 送るファイルの名前と文字数（例: `CLAUDE.md（120 文字）`）。
    files: Vec<String>,
    /// 読まなかったファイルと理由（シンボリックリンクなど）。
    notes: Vec<String>,
    hash: String,
}

fn state_label(st: &trust::State) -> &'static str {
    match st {
        trust::State::NoFiles => "no-files",
        trust::State::Trusted => "trusted",
        trust::State::NeverConfirmed => "never-confirmed",
        trust::State::Changed => "changed",
        trust::State::Unreadable(_) => "unreadable",
    }
}

fn repo_trust_checked(data_dir: &Path, repo: &str) -> Result<RepoTrust, String> {
    repos::require_registered(data_dir, repo).map_err(|e| e.localized())?;
    let key = trust::key_for(Path::new(repo));
    let gate = trust::Gate::open(data_dir, &key, Path::new(repo));
    let conventions = ConventionsTrust {
        state: state_label(&gate.conv_state).into(),
        files: gate.conv.describe(applang::get()),
        notes: gate.conv.skipped_notes(applang::get()),
        hash: gate.conv_hash().to_string(),
    };
    Ok(RepoTrust { repo: key, state: state_label(&gate.state).into(), files: gate.files.paths(), notes: gate.notes(applang::get()), hash: gate.hash().to_string(), conventions })
}

/// 確認する。`expected_hash` は、画面に見せた内容のハッシュ。いま読み直した内容と違えば、記録せず、エラーにする（見せていない内容を、確認したことにしない）。
fn repo_trust_confirm_checked(data_dir: &Path, repo: &str, expected_hash: &str) -> Result<RepoTrust, String> {
    repos::require_registered(data_dir, repo).map_err(|e| e.localized())?;
    let key = trust::key_for(Path::new(repo));
    let mut gate = trust::Gate::open(data_dir, &key, Path::new(repo));
    if gate.hash() != expected_hash {
        return Err(tx().file_changed.into());
    }
    gate.confirm(data_dir).map_err(applang::trust_error)?;
    repo_trust_checked(data_dir, repo)
}

/// 規約ファイルを送ってよいと確認する（観点・指示の確認とは別）。`expected_hash` は、画面に見せた規約ファイルのハッシュ。
fn repo_trust_confirm_conventions_checked(data_dir: &Path, repo: &str, expected_hash: &str) -> Result<RepoTrust, String> {
    repos::require_registered(data_dir, repo).map_err(|e| e.localized())?;
    let key = trust::key_for(Path::new(repo));
    let mut gate = trust::Gate::open(data_dir, &key, Path::new(repo));
    if gate.conv_hash() != expected_hash {
        return Err(tx().conventions_changed.into());
    }
    gate.confirm_conventions(data_dir).map_err(applang::trust_error)?;
    repo_trust_checked(data_dir, repo)
}

fn repo_trust_revoke_conventions_checked(data_dir: &Path, repo: &str) -> Result<RepoTrust, String> {
    repos::require_registered(data_dir, repo).map_err(|e| e.localized())?;
    trust::Gate::revoke_conventions(data_dir, &trust::key_for(Path::new(repo))).map_err(applang::trust_error)?;
    repo_trust_checked(data_dir, repo)
}

fn repo_trust_revoke_checked(data_dir: &Path, repo: &str) -> Result<RepoTrust, String> {
    repos::require_registered(data_dir, repo).map_err(|e| e.localized())?;
    trust::Gate::revoke(data_dir, &trust::key_for(Path::new(repo))).map_err(applang::trust_error)?;
    repo_trust_checked(data_dir, repo)
}

#[tauri::command]
async fn repo_trust(state: tauri::State<'_, AppState>, repo: String) -> Result<RepoTrust, String> {
    let data_dir = state.data_dir.clone();
    tauri::async_runtime::spawn_blocking(move || repo_trust_checked(&data_dir, &repo)).await.map_err(|e| e.to_string())?
}

#[tauri::command]
async fn repo_trust_confirm(state: tauri::State<'_, AppState>, repo: String, hash: String) -> Result<RepoTrust, String> {
    let data_dir = state.data_dir.clone();
    tauri::async_runtime::spawn_blocking(move || repo_trust_confirm_checked(&data_dir, &repo, &hash)).await.map_err(|e| e.to_string())?
}

#[tauri::command]
async fn repo_trust_confirm_conventions(state: tauri::State<'_, AppState>, repo: String, hash: String) -> Result<RepoTrust, String> {
    let data_dir = state.data_dir.clone();
    tauri::async_runtime::spawn_blocking(move || repo_trust_confirm_conventions_checked(&data_dir, &repo, &hash)).await.map_err(|e| e.to_string())?
}

#[tauri::command]
async fn repo_trust_revoke_conventions(state: tauri::State<'_, AppState>, repo: String) -> Result<RepoTrust, String> {
    let data_dir = state.data_dir.clone();
    tauri::async_runtime::spawn_blocking(move || repo_trust_revoke_conventions_checked(&data_dir, &repo)).await.map_err(|e| e.to_string())?
}

#[tauri::command]
async fn repo_trust_revoke(state: tauri::State<'_, AppState>, repo: String) -> Result<RepoTrust, String> {
    let data_dir = state.data_dir.clone();
    tauri::async_runtime::spawn_blocking(move || repo_trust_revoke_checked(&data_dir, &repo)).await.map_err(|e| e.to_string())?
}

/// 画面の「比較元」に出す選択肢（未コミットの変更・直近のコミット・ブランチの分岐点・最近のコミット）。
#[tauri::command]
async fn list_bases(state: tauri::State<'_, AppState>, repo: String) -> Result<Vec<snapshot::BaseOption>, String> {
    let data_dir = state.data_dir.clone();
    tauri::async_runtime::spawn_blocking(move || list_bases_checked(&data_dir, &repo)).await.map_err(|e| e.to_string())?
}

/// 実行の入口の確認（登録済みか）つき。コマンドは、この関数だけを呼ぶ（配線の抜けを、テストで見つけるため）。
fn list_bases_checked(data_dir: &Path, repo: &str) -> Result<Vec<snapshot::BaseOption>, String> {
    repos::require_registered(data_dir, repo).map_err(|e| e.localized())?;
    // 「前回のレビューの続き」。履歴が読めない・前回が無い・前回の HEAD がいまの履歴に無いときは、出さない（黙って全体を送らない）
    // 「履歴が無い」（None）と「履歴を読めない」（Err）は区別する。後者は、原因を残して、ほかの選択肢だけを出す
    let last = match snapshot::toplevel(repo) {
        Ok(top) => match store::last_review(data_dir, &top) {
            Ok(l) => l,
            Err(e) => {
                eprintln!("前回のレビューを読めません（「前回のレビューの続き」は出しません）: {}", e.into_ja());
                None
            }
        },
        Err(_) => None, // リポジトリを解決できない理由は、この後の一覧の取得が、エラーとして返す
    };
    snapshot::list_bases_with_last(repo, applang::get().code(), last.as_ref()).map_err(applang::snapshot_error)
}

/// 「前回の続きから」の材料。**この観点の**前回（同じリポジトリ・同じ観点で、成功した直前のレビュー）と、そこからの続きの比較元。
#[derive(Serialize, Debug, PartialEq)]
struct ContinueInfo {
    id: String,
    seq: Option<u32>,
    findings: usize,
    created_at: u64,
    /// 比較元の値（前回のレビュー時点の HEAD のハッシュ）。`run_review` の `base` に、そのまま渡せる。
    base: String,
}

/// 前回が無い・前回の HEAD がいまの履歴に無い（rebase など）・別のブランチのときは `Ok(None)`（黙って全体を送らない。ボタンを出さないだけ）。
fn continue_info_checked(data_dir: &Path, repo: &str, recipe_id: &str) -> Result<Option<ContinueInfo>, String> {
    repos::require_registered(data_dir, repo).map_err(|e| e.localized())?;
    let top = snapshot::toplevel(repo).map_err(applang::snapshot_error)?;
    let Some(prev) = store::recent_ok(data_dir, &top, recipe_id, 1).into_iter().next() else { return Ok(None) };
    let last = snapshot::LastReview { head: prev.snapshot.head.clone(), created_at: prev.created_at, covered: vec![recipe_id.to_string()] };
    let Some(opt) = snapshot::last_review_option(Path::new(&top), &last, applang::get().code()).map_err(applang::snapshot_error)? else { return Ok(None) };
    Ok(Some(ContinueInfo { id: prev.id.clone(), seq: prev.seq, findings: prev.findings.len(), created_at: prev.created_at, base: opt.value }))
}

#[tauri::command]
async fn continue_info(state: tauri::State<'_, AppState>, repo: String, recipe_id: String) -> Result<Option<ContinueInfo>, String> {
    let data_dir = state.data_dir.clone();
    tauri::async_runtime::spawn_blocking(move || continue_info_checked(&data_dir, &repo, &recipe_id)).await.map_err(|e| e.to_string())?
}

/// 押す前の確認。何を送り、何を送らないか。
#[tauri::command]
async fn preview_snapshot(state: tauri::State<'_, AppState>, repo: String, base: Option<String>) -> Result<SnapshotInfo, String> {
    let data_dir = state.data_dir.clone();
    let snap = tauri::async_runtime::spawn_blocking(move || preview_checked(&data_dir, &repo, base.as_deref()))
        .await
        .map_err(|e| e.to_string())??;
    Ok(SnapshotInfo {
        estimated_input_tokens: snap.diff_bytes / 4,
        repo: snap.repo,
        head: snap.head,
        base: snap.base,
        diff_hash: snap.diff_hash,
        diff_bytes: snap.diff_bytes,
        files: snap.files.iter().map(|f| store::FileRef { path: f.path.clone(), bytes: f.bytes }).collect(),
        excluded: snap.excluded,
    })
}

/// 実行の入口の確認（登録済みか）つき。
fn preview_checked(data_dir: &Path, repo: &str, base: Option<&str>) -> Result<snapshot::Snapshot, String> {
    repos::require_registered(data_dir, repo).map_err(|e| e.localized())?;
    let p = Path::new(repo);
    if p.is_file() {
        let eff = settings::load_effective(data_dir, None)?;
        return snapshot::take_file(p, &eff.settings.snapshot_limits().in_lang(applang::get())).map_err(applang::snapshot_error);
    }
    // 個人の設定に、このリポジトリ側の設定を重ねたもので、取り込む
    let top = snapshot::toplevel(repo).map_err(applang::snapshot_error)?;
    let eff = settings::load_effective(data_dir, Some(Path::new(&top)))?;
    snapshot::take_with_base(repo, &eff.settings.snapshot_limits().in_lang(applang::get()), base).map_err(applang::snapshot_error)
}

/// リポジトリ内の基準文書（.md / .txt）の一覧を取得する。
#[tauri::command]
async fn list_spec_files(
    state: tauri::State<'_, AppState>,
    repo: String,
) -> Result<Vec<String>, String> {
    let data_dir = state.data_dir.clone();
    tauri::async_runtime::spawn_blocking(move || {
        repos::require_registered(&data_dir, &repo).map_err(|e| e.localized())?;
        let top = snapshot::toplevel(&repo).map_err(applang::snapshot_error)?;
        let mut out = Vec::new();
        collect_spec_files_rec(Path::new(&top), Path::new(&top), 0, &mut out);
        out.sort();
        Ok(out)
    })
    .await
    .map_err(|e| e.to_string())?
}

fn collect_spec_files_rec(root: &Path, current: &Path, depth: usize, out: &mut Vec<String>) {
    if depth > 5 {
        return;
    }
    let entries = match std::fs::read_dir(current) {
        Ok(e) => e,
        Err(_) => return,
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        if name.starts_with('.') || name == "node_modules" || name == "target" || name == "vendor" {
            continue;
        }
        if path.is_dir() {
            collect_spec_files_rec(root, &path, depth + 1, out);
        } else if spec::is_supported_spec_extension(&path) {
            if let Ok(rel) = path.strip_prefix(root) {
                out.push(rel.to_string_lossy().into_owned());
            }
        }
    }
}

/// 指定した Markdown 文書の見出し一覧（節）を抽出する。
#[tauri::command]
async fn list_spec_sections(
    state: tauri::State<'_, AppState>,
    repo: String,
    rel_path: String,
) -> Result<Vec<spec::SectionMeta>, String> {
    let data_dir = state.data_dir.clone();
    tauri::async_runtime::spawn_blocking(move || {
        repos::require_registered(&data_dir, &repo).map_err(|e| e.localized())?;
        let top = snapshot::toplevel(&repo).map_err(applang::snapshot_error)?;
        let safe_path = spec::safe_repo_relative_path(Path::new(&top), Path::new(&rel_path)).map_err(applang::spec_error)?;
        if !spec::is_supported_spec_extension(&safe_path) {
            return Err(tx().spec_ext.into());
        }
        let content = std::fs::read_to_string(&safe_path)
            .map_err(|e| i18n::fill(tx().file_read_failed, &[("path", &safe_path.display().to_string()), ("e", &e.to_string())]))?;
        Ok(spec::parse_markdown_sections(&content))
    })
    .await
    .map_err(|e| e.to_string())?
}

/// 登録した設計書フォルダ 1 つの状態。
#[derive(Serialize, Debug, Clone)]
pub struct SpecFolderInfo {
    /// 登録したフォルダ（絶対パス）
    pub folder: String,
    /// フォルダを読めないときの理由（文）。あれば、ここから設計書は選べない
    pub error: Option<String>,
}

/// 登録した設計書フォルダ（全体で最大 3 個。リポジトリごとではない）の状態を取る（フォルダの中は、読まない）。
#[tauri::command]
async fn list_spec_folders(state: tauri::State<'_, AppState>) -> Result<Vec<SpecFolderInfo>, String> {
    let data_dir = state.data_dir.clone();
    tauri::async_runtime::spawn_blocking(move || spec_folder_infos(&data_dir)).await.map_err(|e| e.to_string())?
}

fn spec_folder_infos(data_dir: &Path) -> Result<Vec<SpecFolderInfo>, String> {
    let folders = spec_folder::list(data_dir).map_err(applang::spec_folder_error)?;
    Ok(folders
        .into_iter()
        .map(|f| {
            // 開けるフォルダか（消えた・権限がない、を、設定の画面で知らせる）
            let error = std::fs::read_dir(&f).err().map(|e| applang::spec_error(spec::SpecError::ResolveFolder { cause: e.to_string() }));
            SpecFolderInfo { folder: f.display().to_string(), error }
        })
        .collect())
}

/// 設計書フォルダを、**Rust 側のダイアログ**で選んで登録し、登録後の状態を返す（やめたら `None`）。
/// 画面から、登録するフォルダのパスを渡す口は作らない（画面で動いた不正なスクリプトが、任意のフォルダを設計書フォルダにして、
/// 中の文書を読み出す・外部の LLM へ送らせることを防ぐ）。選ぶのは、利用者が、ダイアログで操作したときだけ。
#[tauri::command]
async fn add_spec_folder(app: tauri::AppHandle, state: tauri::State<'_, AppState>) -> Result<Option<Vec<SpecFolderInfo>>, String> {
    use tauri_plugin_dialog::DialogExt;
    let data_dir = state.data_dir.clone();
    let title = tx().spec_folder_dialog.to_string();
    tauri::async_runtime::spawn_blocking(move || {
        let Some(picked) = app.dialog().file().set_title(title).blocking_pick_folder() else {
            return Ok(None);
        };
        let path = picked.into_path().map_err(|e| e.to_string())?;
        register_spec_folder(&data_dir, &path).map(Some)
    })
    .await
    .map_err(|e| e.to_string())?
}

/// 設計書フォルダを登録して、登録後の状態を返す（実在するフォルダだけ。最大 3 個。登録済みなら、そのまま）。
fn register_spec_folder(data_dir: &Path, folder: &Path) -> Result<Vec<SpecFolderInfo>, String> {
    spec_folder::add(data_dir, folder).map_err(applang::spec_folder_error)?;
    spec_folder_infos(data_dir)
}

/// 設計書フォルダの登録を外す（フォルダの中身は変えない）。登録後の状態を返す。
#[tauri::command]
async fn remove_spec_folder(state: tauri::State<'_, AppState>, folder: String) -> Result<Vec<SpecFolderInfo>, String> {
    let data_dir = state.data_dir.clone();
    tauri::async_runtime::spawn_blocking(move || {
        spec_folder::remove(&data_dir, Path::new(&folder)).map_err(applang::spec_folder_error)?;
        spec_folder_infos(&data_dir)
    })
    .await
    .map_err(|e| e.to_string())?
}

/// 登録した設計書フォルダ（`folder`）を開いた、**Rust 側のファイル選択のダイアログ**で、設計書を（複数）選び、絶対パスで返す（やめたら `None`）。
/// ダイアログは、ほかの場所へも動ける。選んだファイルは、登録したフォルダのどれかの中にあること。
/// 外のファイル・リンクで外へ出るファイル・.md / .markdown / .txt 以外は、1 件でもあれば全体を断る。
#[tauri::command]
async fn pick_spec_folder_files(app: tauri::AppHandle, state: tauri::State<'_, AppState>, folder: String) -> Result<Option<Vec<String>>, String> {
    use tauri_plugin_dialog::DialogExt;
    let data_dir = state.data_dir.clone();
    let (title, filter) = (tx().spec_folder_files_dialog.to_string(), tx().spec_folder_files_filter.to_string());
    tauri::async_runtime::spawn_blocking(move || {
        let folders = spec_folder::list(&data_dir).map_err(applang::spec_folder_error)?;
        // 開くフォルダは、登録したものだけ
        let open_at = folders.iter().find(|f| f.as_path() == Path::new(&folder)).ok_or_else(|| applang::spec_error(spec::SpecError::FolderNotSet))?;
        let dialog = app.dialog().file().set_title(title).set_directory(open_at).add_filter(filter, &["md", "markdown", "txt"]);
        let Some(picked) = dialog.blocking_pick_files() else {
            return Ok(None);
        };
        let paths = picked.into_iter().map(|p| p.into_path().map_err(|e| e.to_string())).collect::<Result<Vec<PathBuf>, String>>()?;
        picked_spec_paths(&folders, &paths).map(Some)
    })
    .await
    .map_err(|e| e.to_string())?
}

/// ダイアログで選んだファイル（絶対パス）が、登録した設計書フォルダのどれかの中の、設計書であることを確かめて、正規化した絶対パスにする。
/// 重複は 1 件にまとめる（選んだ順）。
fn picked_spec_paths(folders: &[PathBuf], picked: &[PathBuf]) -> Result<Vec<String>, String> {
    let mut out: Vec<String> = Vec::new();
    for p in picked {
        let (folder, rel) = spec::locate_in_folders(folders, p).map_err(applang::spec_error)?;
        if !spec::is_supported_spec_extension(Path::new(&rel)) {
            return Err(tx().spec_ext.into());
        }
        let abs = folder.join(&rel);
        if !abs.is_file() {
            return Err(applang::spec_error(spec::SpecError::ReadFailed { path: abs.display().to_string(), cause: "not a file".into() }));
        }
        let abs = abs.display().to_string();
        if !out.contains(&abs) {
            out.push(abs);
        }
    }
    Ok(out)
}

/// 設計書フォルダの中の 1 ファイル（絶対パス）の、見出し一覧（節）。
#[tauri::command]
async fn list_spec_folder_sections(state: tauri::State<'_, AppState>, path: String) -> Result<Vec<spec::SectionMeta>, String> {
    let data_dir = state.data_dir.clone();
    tauri::async_runtime::spawn_blocking(move || spec_folder_sections(&data_dir, &path)).await.map_err(|e| e.to_string())?
}

fn spec_folder_sections(data_dir: &Path, path: &str) -> Result<Vec<spec::SectionMeta>, String> {
    let folders = spec_folder::list(data_dir).map_err(applang::spec_folder_error)?;
    // 節の一覧は、文字数の上限をかけない（上限を超える文書も、節を選んで絞れるように）
    let ctx = spec::load_ext_spec_part_within(&folders, Path::new(path), None, usize::MAX).map_err(applang::spec_error)?;
    Ok(spec::parse_markdown_sections(&ctx.content))
}

/// 基準文書の内容・文字数・推定トークン数のプレビューを取得する。
#[tauri::command]
async fn preview_spec(
    state: tauri::State<'_, AppState>,
    repo: String,
    param: SpecParam,
) -> Result<SpecPreview, String> {
    let data_dir = state.data_dir.clone();
    tauri::async_runtime::spawn_blocking(move || preview_spec_in(&data_dir, &repo, param)).await.map_err(|e| e.to_string())?
}

/// 画面の貼り付け欄が使う、このリポジトリで実際に効く、基準の文書の文字数の上限。
#[tauri::command]
async fn spec_char_limit(state: tauri::State<'_, AppState>, repo: String) -> Result<usize, String> {
    let data_dir = state.data_dir.clone();
    tauri::async_runtime::spawn_blocking(move || spec_char_limit_of(&data_dir, &repo)).await.map_err(|e| e.to_string())?
}

fn spec_char_limit_of(data_dir: &Path, repo: &str) -> Result<usize, String> {
    repos::require_registered(data_dir, repo).map_err(|e| e.localized())?;
    // 文書を直接指定したときは、個人の設定だけ
    let top = if Path::new(repo).is_file() { None } else { Some(snapshot::toplevel(repo).map_err(applang::snapshot_error)?) };
    Ok(settings::load_effective(data_dir, top.as_deref().map(Path::new))?.settings.max_spec_chars)
}

fn preview_spec_in(data_dir: &Path, repo: &str, param: SpecParam) -> Result<SpecPreview, String> {
    repos::require_registered(data_dir, repo).map_err(|e| e.localized())?;
    let top = snapshot::toplevel(repo).map_err(applang::snapshot_error)?;
    let folders = registered_spec_folders_if_used(data_dir, std::slice::from_ref(&param))?;
    let max_chars = settings::load_effective(data_dir, Some(Path::new(&top)))?.settings.max_spec_chars;
    let ctx = build_spec_context(Path::new(&top), &folders, &param, max_chars)?;
    let sections = if let spec::SpecSource::File { .. } = &ctx.source {
        spec::parse_markdown_sections(&ctx.content)
    } else {
        Vec::new()
    };
    Ok(SpecPreview {
        display_name: ctx.display_name,
        content: ctx.content,
        char_count: ctx.char_count,
        estimated_tokens: ctx.char_count / 3,
        content_hash: ctx.content_hash,
        sections,
    })
}

/// 指定に設計書フォルダのもの（`"folder"`）があるときだけ、登録した設計書フォルダを読む。
/// 使わない実行は、設定のファイルが壊れていても、巻き込まれない。
fn registered_spec_folders_if_used(data_dir: &Path, params: &[SpecParam]) -> Result<Vec<PathBuf>, String> {
    if params.iter().any(|p| p.source_type == "folder") {
        spec_folder::list(data_dir).map_err(applang::spec_folder_error)
    } else {
        Ok(Vec::new())
    }
}

fn build_spec_context(repo_root: &Path, folders: &[PathBuf], param: &SpecParam, max_chars: usize) -> Result<spec::SpecContext, String> {
    match param.source_type.as_str() {
        "folder" => {
            // 設計書フォルダの設計書は、絶対パス（登録したフォルダのどれかの中）
            let path = param.file_path.as_deref().unwrap_or("").trim();
            if path.is_empty() {
                return Err(tx().spec_path_missing.into());
            }
            spec::load_ext_spec_part_within(folders, Path::new(path), param.section.as_deref(), max_chars).map_err(applang::spec_error)
        }
        "file" => {
            let rel = param.file_path.as_deref().unwrap_or("").trim();
            if rel.is_empty() {
                return Err(tx().spec_path_missing.into());
            }
            let safe_path = spec::safe_repo_relative_path(repo_root, Path::new(rel)).map_err(applang::spec_error)?;
            if !spec::is_supported_spec_extension(&safe_path) {
                return Err(tx().spec_ext.into());
            }
            let full_text = std::fs::read_to_string(&safe_path)
                .map_err(|e| i18n::fill(tx().spec_read_failed, &[("path", &safe_path.display().to_string()), ("e", &e.to_string())]))?;
            let (content, display_name) = match param.section.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                Some(sec) => {
                    let sec_text = spec::extract_section_content(&full_text, sec).map_err(applang::spec_error)?;
                    (sec_text, format!("{rel} # {sec}"))
                }
                None => (full_text, rel.to_string()),
            };
            spec::SpecContext::new_within(
                spec::SpecSource::File {
                    path: rel.to_string(),
                    section: param.section.clone(),
                },
                display_name,
                content,
                max_chars,
            )
            .map_err(applang::spec_error)
        }
        "paste" => {
            let text = param.paste_text.as_deref().unwrap_or("").trim().to_string();
            if text.is_empty() {
                return Err(tx().paste_empty.into());
            }
            let count = text.chars().count();
            let display_name = format!("貼り付けた要件（{}文字）", count);
            spec::SpecContext::new_within(
                spec::SpecSource::DirectPaste,
                display_name,
                text,
                max_chars,
            )
            .map_err(applang::spec_error)
        }
        other => Err(i18n::fill(tx().spec_kind_unknown, &[("other", &other)])),
    }
}

/// 画面から渡された基準の文書（複数）を、一覧にする。指定した順のまま。
///
/// CLI（`spec::load_spec_set`）と同じ規則: 1 件でも読めなければ全体を失敗にする／同じファイル・同じ節は 1 件にまとめる／
/// 貼り付けは 1 件まで／件数と合計の文字数は `spec::check_spec_set` で確かめる（超えたら切り捨てずにエラー）。
fn build_spec_set(repo_root: &Path, folders: &[PathBuf], params: &[SpecParam], max_chars: usize) -> Result<Vec<spec::SpecContext>, String> {
    let mut out: Vec<spec::SpecContext> = Vec::new();
    let mut seen: Vec<(PathBuf, Option<String>)> = Vec::new();
    let mut seen_folder: Vec<(PathBuf, Option<String>)> = Vec::new();
    let mut pasted = false;
    for p in params {
        match p.source_type.as_str() {
            "folder" => {
                let path = p.file_path.as_deref().unwrap_or("").trim();
                // パスが空なら、読み込み（`build_spec_context`）が「パスが無い」と断る。パスがあるのに、フォルダが未登録・外・相対なら、ここで断る
                if !path.is_empty() {
                    let (f, rel) = spec::locate_in_folders(folders, Path::new(path)).map_err(applang::spec_error)?;
                    let section = p.section.as_deref().map(str::trim).filter(|s| !s.is_empty()).map(str::to_string);
                    let key = (spec::safe_folder_relative_path(&f, Path::new(&rel)).map_err(applang::spec_error)?, section);
                    if seen_folder.contains(&key) {
                        continue;
                    }
                    seen_folder.push(key);
                }
            }
            "file" => {
                let rel = p.file_path.as_deref().unwrap_or("").trim();
                if !rel.is_empty() {
                    let section = p.section.as_deref().map(str::trim).filter(|s| !s.is_empty()).map(str::to_string);
                    let key = (spec::safe_repo_relative_path(repo_root, Path::new(rel)).map_err(applang::spec_error)?, section);
                    if seen.contains(&key) {
                        continue;
                    }
                    seen.push(key);
                }
            }
            "paste" => {
                if pasted {
                    return Err(tx().paste_one_only.into());
                }
                pasted = true;
            }
            _ => {}
        }
        out.push(build_spec_context(repo_root, folders, p, max_chars)?);
    }
    spec::check_spec_set_within(&out, max_chars).map_err(applang::spec_error)?;
    Ok(out)
}

/// 実行の入口の確認（登録済みか）つき。
#[allow(dead_code)]
fn run_review_checked(
    data_dir: &Path,
    repo: &str,
    recipe_id: &str,
    provider_id: &str,
    base: Option<&str>,
) -> Result<ReviewRecord, String> {
    run_review_checked_with_lang(data_dir, repo, recipe_id, provider_id, base, None, None)
}

fn run_review_checked_with_lang(
    data_dir: &Path,
    repo: &str,
    recipe_id: &str,
    provider_id: &str,
    base: Option<&str>,
    lang: Option<&str>,
    spec: Option<&SpecParam>,
) -> Result<ReviewRecord, String> {
    run_review_checked_with_specs(data_dir, repo, recipe_id, provider_id, base, lang, spec.map(std::slice::from_ref).unwrap_or(&[]))
}

/// 基準の文書を複数渡せる形。
fn run_review_checked_with_specs(
    data_dir: &Path,
    repo: &str,
    recipe_id: &str,
    provider_id: &str,
    base: Option<&str>,
    lang: Option<&str>,
    specs: &[SpecParam],
) -> Result<ReviewRecord, String> {
    repos::require_registered(data_dir, repo).map_err(|e| e.localized())?;
    run_review_with_specs(data_dir, repo, recipe_id, provider_id, base, lang, specs)
}

#[tauri::command]
async fn run_review(
    state: tauri::State<'_, AppState>,
    repo: String,
    recipe_id: String,
    provider_id: String,
    base: Option<String>,
    lang: Option<String>,
    specs: Option<Vec<SpecParam>>,
) -> Result<ReviewView, String> {
    let data_dir = state.data_dir.clone();
    let specs = specs.unwrap_or_default();
    let rec = tauri::async_runtime::spawn_blocking({
        let data_dir = data_dir.clone();
        move || run_review_checked_with_specs(&data_dir, &repo, &recipe_id, &provider_id, base.as_deref(), lang.as_deref(), &specs)
    })
    .await
    .map_err(|e| e.to_string())??;
    Ok(view(&data_dir, rec))
}

/// 同じリポジトリ・同じ観点・成功した過去のレビューから、仕分けを引き継ぐ。
/// 戻り値: 指摘ごとの引き継ぎ元、前回の指摘の行方、新しいレビューの仕分けの初期値。
fn carry_over(
    data_dir: &Path,
    repo: &str,
    recipe_id: &str,
    new_findings: &[findings::Finding],
    settings: &settings::Settings,
) -> (Vec<Option<carry::Carry>>, Vec<carry::Fate>, Vec<String>, Option<store::PreviousRef>) {
    // 新しい順
    let prevs: Vec<ReviewRecord> = store::recent_ok(data_dir, repo, recipe_id, settings.carry_window);
    let states: Vec<Vec<String>> =
        prevs.iter().map(|r| triage::get(data_dir, &r.id, r.findings.len())).collect();

    let mut known = Vec::new();
    for (r, t) in prevs.iter().zip(&states) {
        for (i, f) in r.findings.iter().enumerate() {
            known.push(carry::Known {
                review_id: r.id.clone(),
                index: i,
                file: f.file.clone(),
                evidence: f.evidence.clone(),
                state: t[i].clone(),
                rule: f.rule.clone(),
            });
        }
    }
    let carries = carry::match_known_with(new_findings, &known, settings.fuzzy_min, settings.fuzzy_min_tokens);

    let fates = match (prevs.first(), states.first()) {
        (Some(p), Some(t)) => {
            let carried: std::collections::HashSet<usize> = carries
                .iter()
                .flatten()
                .filter(|c| c.from_review == p.id)
                .map(|c| c.from_index)
                .collect();
            carry::fates(&p.id, &p.findings, t, &carried, Path::new(repo))
        }
        _ => Vec::new(),
    };
    let inherited = carries
        .iter()
        .map(|c| c.as_ref().map(|c| c.state.clone()).unwrap_or_else(|| triage::NEW.to_string()))
        .collect();
    let previous = prevs.first().map(store::PreviousRef::of);
    (carries, fates, inherited, previous)
}

/// ツール実行型（LLM を使わない観点）は、実行器が、いまは無い。黙って LLM に回さず（意図しない送信とトークン消費になる）、理由を言って止める。
/// 実行できるものを足すときは、ここを、実行器の有無で分ける。
fn refuse_tool_recipe(recipe: &Recipe) -> Result<(), String> {
    if recipe.kind == recipe::Kind::Tool {
        return Err(i18n::fill(tx().tool_recipe_unrunnable, &[("title", &recipe.title)]));
    }
    Ok(())
}

#[cfg_attr(not(test), allow(dead_code))]
fn run_review_blocking(
    data_dir: &Path,
    repo: &str,
    recipe_id: &str,
    provider_id: &str,
) -> Result<ReviewRecord, String> {
    run_review_with_base(data_dir, repo, recipe_id, provider_id, None)
}

/// `base` は、比較元（差分の元になるコミット）。None なら `HEAD`（未コミットの変更だけ）。
fn run_review_with_base(
    data_dir: &Path,
    repo: &str,
    recipe_id: &str,
    provider_id: &str,
    base: Option<&str>,
) -> Result<ReviewRecord, String> {
    run_review_with_base_and_lang(data_dir, repo, recipe_id, provider_id, base, None, None)
}

fn run_review_with_base_and_lang(
    data_dir: &Path,
    repo: &str,
    recipe_id: &str,
    provider_id: &str,
    base: Option<&str>,
    lang: Option<&str>,
    spec_param: Option<&SpecParam>,
) -> Result<ReviewRecord, String> {
    run_review_with_specs(data_dir, repo, recipe_id, provider_id, base, lang, spec_param.map(std::slice::from_ref).unwrap_or(&[]))
}

/// レビューを 1 回実行して記録する。基準の文書は複数渡せる（`specs`。空なら、基準の文書なし）。
fn run_review_with_specs(
    data_dir: &Path,
    repo: &str,
    recipe_id: &str,
    provider_id: &str,
    base: Option<&str>,
    lang: Option<&str>,
    spec_params: &[SpecParam],
) -> Result<ReviewRecord, String> {
    let is_file = Path::new(repo).is_file();
    let snap = if is_file {
        const DOC_RECIPES: &[&str] = &["doc-core", "doc-claims", "doc-reality", "doc-steps", "builder-check"];
        if !DOC_RECIPES.contains(&recipe_id) {
            return Err(i18n::fill(tx().file_mode_recipes, &[("list", &DOC_RECIPES.join(", ")), ("id", &recipe_id)]));
        }
        let eff = settings::load_effective(data_dir, None)?;
        snapshot::take_file(Path::new(repo), &eff.settings.snapshot_limits().in_lang(applang::get())).map_err(applang::snapshot_error)?
    } else {
        let top = snapshot::toplevel(repo).map_err(applang::snapshot_error)?;
        let effective = settings::load_effective(data_dir, Some(Path::new(&top)))?;
        snapshot::take_with_base(repo, &effective.settings.snapshot_limits().in_lang(applang::get()), base).map_err(applang::snapshot_error)?
    };
    let top = if is_file {
        Path::new(repo).parent().unwrap_or(Path::new(".")).to_string_lossy().to_string()
    } else {
        snapshot::toplevel(repo).map_err(applang::snapshot_error)?
    };
    let effective = settings::load_effective(data_dir, Some(Path::new(&top)))?;
    let settings = effective.settings;
    let caller_lang = resolve_lang_arg(lang)?;
    let resolved_lang = match settings.language.as_str() {
        "auto" => if lang.is_some() { caller_lang } else { system_lang().code() },
        code => i18n::Lang::from_code(code)
            .ok_or_else(|| i18n::fill(tx().bad_language, &[("code", &code), ("list", &i18n::Lang::valid_arg_list())]))?
            .code(),
    };
    // リポジトリ内の観点・指示は、確認が済んでいるときだけ使う（確認のハッシュを取った読み込みから、観点も指示も作る）
    let gate = trust::Gate::open(data_dir, &trust::key_for(Path::new(&top)), Path::new(&top));
    let (gated_recipes, skipped_recipes) = recipe::list_gated(&gate, resolved_lang);
    let recipe = match gated_recipes.into_iter().find(|r| r.id == recipe_id) {
        Some(r) => r,
        None if skipped_recipes.iter().any(|s| s == recipe_id) => {
            return Err(i18n::fill(tx().recipe_untrusted, &[("id", &recipe_id)]));
        }
        None => return Err(i18n::fill(tx().recipe_not_found, &[("id", &recipe_id)])),
    };
    if snap.files.is_empty() {
        return Err(tx().no_diff.into());
    }

    // 基準文書（設計書・仕様書）のコンテキスト構築
    let folders = registered_spec_folders_if_used(data_dir, spec_params)?;
    let mut spec_ctxs = build_spec_set(Path::new(&top), &folders, spec_params, settings.max_spec_chars)?;
    // 観点 `conventions`: 規約ファイル（根の CLAUDE.md・AGENTS.md）を基準にする。確認が済んでいなければ、送らず、理由つきで止める。
    // 指定された設計書は、規約ファイルに足す（件数・文字数は合わせて数える）。規約ファイルは、ほかの観点には渡さない
    let is_conventions = recipe.id == mrcr_core::conventions::RECIPE_ID;
    if is_conventions {
        if is_file {
            return Err(tx().conventions_in_file_mode.into());
        }
        if let Some(why) = gate.conventions_blocked(applang::get()) {
            return Err(i18n::fill(tx().recipe_cannot_run, &[("id", &recipe_id), ("why", &why)]));
        }
        let mut all = mrcr_core::conventions::contexts_within(&gate.conv, settings.max_spec_chars).map_err(applang::spec_error)?;
        all.extend(spec_ctxs);
        mrcr_core::spec::check_spec_set_within(&all, settings.max_spec_chars).map_err(applang::spec_error)?;
        spec_ctxs = all;
    }
    if spec_ctxs.is_empty() && recipe.needs_spec {
        return Err(tx().need_spec.into());
    }

    // ツール実行型（LLM を使わない観点）の型と画面の枠は残してあるが、実行器は、いまは無い（リンターは外した）。
    // 実行できるものを足すときは、ここに実行器を入れる。それまでは、黙って LLM に回さず、理由を言って止める。
    refuse_tool_recipe(&recipe)?;
    let provider_info: ProviderInfo;
    let mut related: Option<related::Related> = None;
    let started = Instant::now();
    let (prompt, result, notes) = {
        let byok_cfg = byok::load(&data_dir).map_err(applang::byok_error)?;
        let provider = provider::get_with(provider_id, data_dir.to_path_buf(), settings.llm_timeout(), byok_cfg, i18n::Lang::from_code(resolved_lang).unwrap_or_default())
            .ok_or_else(|| i18n::fill(tx().provider_missing, &[("id", &provider_id)]))?;
        provider_info = provider.info();
        // 差分に出ていない関連コードも見る観点（`<!-- related -->`）は、使用箇所を集めて、差分の前に添える
        if recipe.needs_related {
            let r = related::collect(Path::new(&snap.repo), &snap, &settings.related_limits(), i18n::Lang::from_code(resolved_lang).unwrap_or_default());
            related = Some(r);
        }
        let block = related.as_ref().map(related::render).unwrap_or_default();
        let spec_block = spec_ctxs
            .iter()
            .map(|s| format!("# 基準の文書（{}）\n\n{}\n", s.display_name, s.content))
            .collect::<Vec<_>>()
            .join("\n");
        let changed: Vec<String> = if is_file { Vec::new() } else { snap.files.iter().map(|f| f.path.clone()).collect() };
        let (instructions_block, instruction_notes) = if is_file { (String::new(), Vec::new()) } else { instructions::block_for(&gate, &changed, resolved_lang) };
        let prompt = recipe::compose_checked(&recipe, &block, &spec_block, &instructions_block, &snap.diff_text, resolved_lang)?;
        let result = provider.run(&prompt);
        let mut notes = related.as_ref().map(|r| r.notes.clone()).unwrap_or_default();
        notes.extend(gate.notes(i18n::Lang::from_code(resolved_lang).unwrap_or_default()));
        notes.extend(instruction_notes);
        (prompt, result, notes)
    };
    let duration_ms = started.elapsed().as_millis() as u64;

    // リポジトリ側の設定で上書きした項目は、画面にも見せる（結果が、いつもと違う設定で出たと分かるように）
    let mut notes = notes;
    let run_lang = i18n::Lang::from_code(resolved_lang).unwrap_or_default(); // 実行メモは記録に保存されるので、実行の言語で作る
    let run_tx = &run_lang.texts().app;
    if let Some(file) = &effective.repo_file {
        if !effective.repo_keys.is_empty() {
            notes.insert(0, i18n::fill(run_tx.note_repo_override, &[("file", &file.display().to_string()), ("keys", &effective.repo_keys.join(if run_lang == i18n::Lang::Ja { "、" } else { ", " }))]));
        }
    }
    for s in &spec_ctxs {
        notes.push(i18n::fill(run_tx.note_spec, &[("name", &s.display_name), ("chars", &s.char_count.to_string()), ("hash", &s.content_hash)]));
    }

    let mut rec = ReviewRecord {
        id: format!("{}-{}", now_ms(), &snap.diff_hash[..8]),
        created_at: now_ms(),
        repo: snap.repo.clone(),
        recipe: recipe.clone(),
        provider: provider_info,
        snapshot: SnapshotRecord::from(&snap),
        prompt,
        model: String::new(),
        response_text: String::new(),
        raw: String::new(),
        usage: Default::default(),
        cost_usd: None,
        duration_ms,
        findings: Vec::new(),
        carries: Vec::new(),
        fates: Vec::new(),
        previous: None,
        seq: None,
        notes,
        related,
        repo_overrides: effective.repo_keys,
        spec: spec_ctxs.first().cloned(),
        specs: spec_ctxs.clone(),
        trigger: Some("gui".into()),
        settings: Some(settings.to_record()),
        parse_error: None,
        error: None,
    };
    let mut inherited: Vec<String> = Vec::new();
    let mut triage_sources: Vec<&str> = Vec::new();
    match result {
        Ok(resp) => {
            rec.model = resp.model;
            rec.usage = resp.usage;
            rec.cost_usd = resp.cost_usd;
            rec.raw = resp.raw;
            match findings::parse(&resp.text) {
                Ok(mut f) => {
                    findings::verify(&mut f, &snap.files);
                    if recipe.needs_spec && !spec_ctxs.is_empty() {
                        let docs: Vec<(&str, &str)> = spec_ctxs.iter().map(|s| (s.display_name.as_str(), s.content.as_str())).collect();
                        findings::verify_specs(&mut f, &docs);
                    }
                    (rec.carries, rec.fates, inherited, rec.previous) = carry_over(data_dir, &rec.repo, &rec.recipe.id, &f, &settings);
                    triage_sources = vec![triage::SRC_CARRY; f.len()];
                    for (i, finding) in f.iter().enumerate() {
                        // 過去の指摘からの引き継ぎが無い（完全な新規指摘）場合のみ、初期仕分けを適用する
                        if rec.carries.get(i).and_then(|c| c.as_ref()).is_none() {
                            let initial = settings.initial_triage(&finding.severity);
                            if initial != triage::NEW {
                                inherited[i] = initial.to_string();
                                triage_sources[i] = triage::SRC_INITIAL;
                            }
                        }
                    }
                    rec.findings = f;
                }
                Err(e) => rec.parse_error = Some(e.message(i18n::Lang::from_code(resolved_lang).unwrap_or_default())),
            }
            rec.response_text = resp.text;
        }
        Err(e) => rec.error = Some(e),
    }
    // 失敗した実行も、送った内容ごと残す。
    store::append_numbered(data_dir, &mut rec).map_err(applang::store_error)?;
    // 引き継いだ仕分け、および初期仕分けを、このレビューの初期値にする
    let states_with_source: Vec<(String, &str)> = inherited.iter().cloned().zip(triage_sources).collect();
    triage::put_with_sources(data_dir, &rec.id, &states_with_source)?;
    Ok(rec)
}

#[tauri::command]
fn list_reviews(state: tauri::State<'_, AppState>, repo: Option<String>) -> Vec<ReviewSummary> {
    // 設定が壊れていても、履歴は見られるようにする（実行するときに、理由つきで止まる）
    let limit = settings::load(&state.data_dir).map(|s| s.history_limit).unwrap_or(settings::Settings::default().history_limit);
    store::summaries_in(&state.data_dir, history_repo(repo.as_deref()).as_deref(), limit)
}

/// 履歴を絞るリポジトリ。記録には、リポジトリの根（`git rev-parse --show-toplevel`）を残しているので、選んだパスを根に直す。
/// git のリポジトリでなければ、選んだパスのまま（何も一致せず、空になる）。リポジトリを選んでいなければ None（すべて）。
fn history_repo(repo: Option<&str>) -> Option<String> {
    let r = repo.map(str::trim).filter(|r| !r.is_empty())?;
    Some(snapshot::toplevel(r).unwrap_or_else(|_| r.to_string()))
}

/// 画面の設定に渡すもの。設定ファイルが正しくなくても、画面は開けるよう、エラーと推奨値を返す。
#[derive(Serialize)]
struct SettingsView {
    /// いま有効な値（ファイルが正しくないときは推奨値）
    values: Value,
    meta: Vec<settings::Meta>,
    /// 設定ファイルの場所
    path: String,
    exists: bool,
    /// ファイルが正しくないときの理由
    error: Option<String>,
    /// 選んでいるリポジトリ側の設定（あれば）
    repo: RepoSettings,
}

/// 選んでいるリポジトリの、`.mrcodereview/settings.json` の状態。
#[derive(Serialize, Default)]
struct RepoSettings {
    /// ファイルの場所（ファイルがあるときだけ）
    path: Option<String>,
    /// 上書きしている項目
    keys: Vec<String>,
    /// ファイルが正しくないときの理由
    error: Option<String>,
}

fn repo_settings_view(dir: &Path, repo: Option<&str>) -> RepoSettings {
    let Some(repo) = repo.filter(|r| !r.is_empty()) else { return RepoSettings::default() };
    let Ok(top) = snapshot::toplevel(repo) else { return RepoSettings::default() };
    let file = settings::repo_path(Path::new(&top));
    if !file.exists() || settings::load(dir).is_err() {
        // 個人の設定が正しくないときは、そちらの理由を先に直してもらう
        return RepoSettings::default();
    }
    match settings::load_effective(dir, Some(Path::new(&top))) {
        Ok(e) => RepoSettings { path: Some(file.to_string_lossy().into_owned()), keys: e.repo_keys, error: None },
        Err(e) => RepoSettings { path: Some(file.to_string_lossy().into_owned()), keys: Vec::new(), error: Some(e) },
    }
}

fn settings_view(dir: &Path, repo: Option<&str>) -> SettingsView {
    let (values, error) = match settings::load(dir) {
        Ok(s) => (s.to_record(), None),
        Err(e) => (settings::Settings::default().to_record(), Some(e)),
    };
    SettingsView {
        values,
        meta: settings::meta(),
        path: settings::path(dir).to_string_lossy().into_owned(),
        exists: settings::path(dir).exists(),
        error,
        repo: repo_settings_view(dir, repo),
    }
}

#[tauri::command]
fn get_settings(state: tauri::State<'_, AppState>, repo: Option<String>) -> SettingsView {
    settings_view(&state.data_dir, repo.as_deref())
}

/// 画面の設定を検証して保存する。検証に通らなければ、何も書かず、理由を返す。
#[tauri::command]
fn save_settings(state: tauri::State<'_, AppState>, values: Value, repo: Option<String>) -> Result<SettingsView, String> {
    settings::save(&state.data_dir, &values)?;
    Ok(settings_view(&state.data_dir, repo.as_deref()))
}

fn find_review(data_dir: &Path, id: &str) -> Option<ReviewRecord> {
    store::get(data_dir, id)
}

#[tauri::command]
fn get_review(state: tauri::State<'_, AppState>, id: String) -> Option<ReviewView> {
    find_review(&state.data_dir, &id).map(|r| view(&state.data_dir, r))
}

/// 指摘 1 件の仕分けを変える。履歴に、時刻と、そのときのリポジトリの HEAD を残す。
#[tauri::command]
fn set_triage(state: tauri::State<'_, AppState>, id: String, index: usize, status: String) -> Result<Handling, String> {
    let rec = find_review(&state.data_dir, &id).ok_or_else(|| i18n::fill(tx().review_not_found, &[("id", &id)]))?;
    triage::set_with(&state.data_dir, &id, index, &status, rec.findings.len(), db::now_ms(), snapshot::head_of(&rec.repo).as_deref())?;
    Ok(handling(&state.data_dir, &rec))
}

/// 履歴のレビューを、選んだ分だけ消す（同じ試験を何度も走らせたときなど）。**元に戻せない。** 仕分け・申告・メモ・「渡した」記録も、一緒に消える。
/// 確認は、画面で取る。消した件数を返す。
#[tauri::command]
async fn delete_reviews(state: tauri::State<'_, AppState>, ids: Vec<String>) -> Result<usize, String> {
    let data_dir = state.data_dir.clone();
    tauri::async_runtime::spawn_blocking(move || store::delete_reviews(&data_dir, &ids).map_err(applang::store_error)).await.map_err(|e| e.to_string())?
}

/// 指摘 1 件の、対応メモを書く（空にすると、メモだけを消す）。
#[tauri::command]
fn set_memo(state: tauri::State<'_, AppState>, id: String, index: usize, memo: String) -> Result<Handling, String> {
    let rec = find_review(&state.data_dir, &id).ok_or_else(|| i18n::fill(tx().review_not_found, &[("id", &id)]))?;
    notes::set_memo(&state.data_dir, &id, index, rec.findings.len(), &memo, db::now_ms()).map_err(applang::notes_error)?;
    Ok(handling(&state.data_dir, &rec))
}

/// 指摘 1 件を、対応済みにする／戻す。「対応」にした指摘だけが、済みにできる。
#[tauri::command]
fn set_done(state: tauri::State<'_, AppState>, id: String, index: usize, done: bool) -> Result<Handling, String> {
    let rec = find_review(&state.data_dir, &id).ok_or_else(|| i18n::fill(tx().review_not_found, &[("id", &id)]))?;
    notes::set_done(&state.data_dir, &id, index, rec.findings.len(), done, db::now_ms(), snapshot::head_of(&rec.repo).as_deref()).map_err(applang::notes_error)?;
    Ok(handling(&state.data_dir, &rec))
}

/// 「対応」の指摘を、リポジトリの中の `.mrcodereview/out/handoff-<観点の id>.md` に書き出す（CLI に読ませるため）。
/// CLI に渡す対象の仕分け。エージェントが「対応した」と申告した「対応」の指摘と、あなたが「対応済み」にした指摘は、渡し済み・直し済みなので、
/// "done" にして外す（また渡さない。「今回は直さない」の欄にも、入れない）。
/// 規則は、コア（`handoff_api::handoff_states`）にある（CLI の `mrcr handoff` と共有）。ここは、読み取りだけ（画面を開けるよう、失敗しても、寛容に読む）。
fn handoff_triage(data_dir: &Path, id: &str, n: usize) -> Vec<String> {
    let t = triage::get(data_dir, id, n);
    let reports = agent_report::get_all(data_dir, id, n);
    let notes = notes::get_all(data_dir, id, n);
    mrcr_core::handoff_api::handoff_states(&t, &reports, &notes)
}

/// `index` を渡すと、その 1 件だけ。CLI に貼る 1 行と、書いた文面も返す。「対応」が無ければ、エラー。
fn write_handoff_internal(data_dir: &Path, id: &str, index: Option<usize>, app_name: &str) -> Result<handoff::HandoffFile, String> {
    let rec = find_review(data_dir, id).ok_or_else(|| i18n::fill(tx().review_not_found, &[("id", &id)]))?;
    let t = handoff_triage(data_dir, id, rec.findings.len());
    handoff::write(&rec, &t, index, app_name)
}

#[tauri::command]
fn write_handoff(state: tauri::State<'_, AppState>, id: String, index: Option<usize>) -> Result<handoff::HandoffFile, String> {
    write_handoff_internal(&state.data_dir, &id, index, &state.app_name)
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct AgentDef {
    pub id: String,
    pub name: String,
    pub command: String,
    pub args: String,
}

/// シェル引数として安全に渡すため、シングルクォートで囲む（' は '\'' に置換）
pub fn shell_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

/// AppleScript の文字列リテラル（ダブルクォート内）用に `\` と `"` をエスケープ
pub fn applescript_escape(s: &str) -> String {
    s.replace('\\', "\\\\").replace('"', "\\\"")
}

/// 設定の 1 行からエージェント定義を取り出す
pub fn parse_agent_def(entry: &str) -> Result<AgentDef, String> {
    let trimmed = entry.trim();
    if trimmed.is_empty() {
        return Err(tx().agent_empty.into());
    }
    let def = match trimmed {
        "claude" => AgentDef {
            id: "claude".into(),
            name: "Claude Code".into(),
            command: "claude".into(),
            args: "".into(),
        },
        "agy" => AgentDef {
            id: "agy".into(),
            name: "Antigravity".into(),
            command: "agy".into(),
            args: "-i".into(),
        },
        "copilot" => AgentDef {
            id: "copilot".into(),
            name: "GitHub Copilot".into(),
            command: "copilot".into(),
            args: "".into(),
        },
        other => {
            let parts: Vec<&str> = other.split(':').map(|s| s.trim()).collect();
            match parts.len() {
                1 => AgentDef {
                    id: parts[0].to_string(),
                    name: parts[0].to_string(),
                    command: parts[0].to_string(),
                    args: "".into(),
                },
                2 => AgentDef {
                    id: parts[0].to_string(),
                    name: parts[0].to_string(),
                    command: parts[1].to_string(),
                    args: "".into(),
                },
                3 => AgentDef {
                    id: parts[0].to_string(),
                    name: parts[1].to_string(),
                    command: parts[2].to_string(),
                    args: "".into(),
                },
                _ => AgentDef {
                    id: parts[0].to_string(),
                    name: parts[1].to_string(),
                    command: parts[2].to_string(),
                    args: parts[3..].join(":"),
                },
            }
        }
    };

    let is_safe = |s: &str| !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.');
    if !is_safe(&def.id) {
        return Err(i18n::fill(tx().agent_bad_id, &[("id", &def.id)]));
    }
    if !is_safe(&def.command) {
        return Err(i18n::fill(tx().agent_bad_command, &[("command", &def.command)]));
    }

    Ok(def)
}

fn command_exists(cmd: &str) -> bool {
    if let Ok(path) = std::env::var("PATH") {
        for dir in std::env::split_paths(&path) {
            let bin = dir.join(cmd);
            if bin.is_file() {
                return true;
            }
        }
    }
    false
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct LaunchAgentResult {
    pub message: String,
    pub file: handoff::HandoffFile,
}

#[tauri::command]
fn list_agents(state: tauri::State<'_, AppState>) -> Result<Vec<AgentDef>, String> {
    let settings = settings::load(&state.data_dir)
        .map_err(|e| i18n::fill(tx().agent_load_failed, &[("e", &e.to_string())]))?;
    let mut agents = Vec::new();
    for entry in &settings.agents {
        match parse_agent_def(entry) {
            Ok(def) => agents.push(def),
            Err(e) => eprintln!("エージェント定義 `{entry}` の解釈をスキップしました: {e}"),
        }
    }
    Ok(agents)
}

#[tauri::command]
async fn launch_agent(
    state: tauri::State<'_, AppState>,
    agent_id: String,
    id: String,
    index: Option<usize>,
) -> Result<LaunchAgentResult, String> {
    let settings = settings::load(&state.data_dir)
        .map_err(|e| i18n::fill(tx().agent_load_failed, &[("e", &e.to_string())]))?;

    let mut target_def: Option<AgentDef> = None;
    for entry in &settings.agents {
        match parse_agent_def(entry) {
            Ok(def) if def.id == agent_id => {
                target_def = Some(def);
                break;
            }
            _ => continue,
        }
    }
    let agent = target_def.ok_or_else(|| i18n::fill(tx().agent_not_registered, &[("id", &agent_id)]))?;

    if !command_exists(&agent.command) {
        return Err(i18n::fill(tx().agent_command_missing, &[("command", &agent.command)]));
    }

    let rec = find_review(&state.data_dir, &id).ok_or_else(|| i18n::fill(tx().review_not_found, &[("id", &id)]))?;
    // 二重書き出しを解消: launch_agent 内で 1 回だけファイルを書き出し、結果を返す
    let file = write_handoff_internal(&state.data_dir, &id, index, &state.app_name)?;

    let cmd = if agent.args.is_empty() {
        format!("{} {}", agent.command, shell_quote(&file.prompt))
    } else {
        format!("{} {} {}", agent.command, agent.args, shell_quote(&file.prompt))
    };

    let repo_quoted = shell_quote(&rec.repo);
    let shell_cmd = format!("cd {} && {}", repo_quoted, cmd);

    #[cfg(target_os = "macos")]
    {
        let script = format!(
            "tell application \"Terminal\"\n  activate\n  do script \"{}\"\nend tell",
            applescript_escape(&shell_cmd)
        );
        let output = std::process::Command::new("osascript")
            .arg("-e")
            .arg(&script)
            .output()
            .map_err(|e| i18n::fill(tx().osascript_failed, &[("e", &e.to_string())]))?;
        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            return Err(i18n::fill(tx().terminal_failed, &[("stderr", stderr.trim())]));
        }
    }

    #[cfg(not(target_os = "macos"))]
    {
        return Err(tx().agent_launch_macos_only.into());
    }

    Ok(LaunchAgentResult {
        message: i18n::fill(tx().agent_started, &[("name", &agent.name)]),
        file,
    })
}

/// CUI に貼る文面。「対応」が無ければ空文字。
#[tauri::command]
fn build_handoff(state: tauri::State<'_, AppState>, id: String) -> Result<String, String> {
    let rec = find_review(&state.data_dir, &id).ok_or_else(|| i18n::fill(tx().review_not_found, &[("id", &id)]))?;
    let t = handoff_triage(&state.data_dir, &id, rec.findings.len());
    Ok(triage::handoff_text(&rec, &t, &state.app_name))
}

fn to_base64(bytes: &[u8]) -> String {
    const CHARSET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity((bytes.len() + 2) / 3 * 4);
    for chunk in bytes.chunks(3) {
        let b0 = chunk[0] as usize;
        let b1 = chunk.get(1).copied().unwrap_or(0) as usize;
        let b2 = chunk.get(2).copied().unwrap_or(0) as usize;
        out.push(CHARSET[(b0 >> 2) & 0x3F] as char);
        out.push(CHARSET[((b0 << 4) | (b1 >> 4)) & 0x3F] as char);
        if chunk.len() > 1 {
            out.push(CHARSET[((b1 << 2) | (b2 >> 6)) & 0x3F] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(CHARSET[b2 & 0x3F] as char);
        } else {
            out.push('=');
        }
    }
    out
}

/// リポジトリ内のアプリアイコン（Tauriアイコン、favicon、icon.png等）を探索し、base64 Data URL を返す。
#[tauri::command]
fn find_repo_icon(repo: String) -> Option<String> {
    let base = Path::new(&repo);
    // 判定は最後のフォルダ名だけ（/Users/x/dev/MyApp や /Users/x/Developer/… の途中の dev では、開発用にしない）
    let is_dev = base.file_name().and_then(|n| n.to_str()).map(|n| n.to_lowercase().contains("dev")).unwrap_or(false);

    let dev_candidates = [
        "app/src-tauri/icons/dev/icon.png",
        "app/src-tauri/icons/dev/32x32.png",
        "src-tauri/icons/dev/icon.png",
        "src-tauri/icons/dev/32x32.png",
        "art/icon-dev.png",
        "art/icon-dev.svg",
        "icon-dev.svg",
    ];

    if is_dev {
        for rel in dev_candidates {
            let p = base.join(rel);
            if p.is_file() {
                if let Ok(bytes) = std::fs::read(&p) {
                    if !bytes.is_empty() && bytes.len() <= 1_500_000 {
                        let mime = if rel.ends_with(".svg") { "image/svg+xml" } else { "image/png" };
                        return Some(format!("data:{};base64,{}", mime, to_base64(&bytes)));
                    }
                }
            }
        }
    }

    let candidates = [
        "app/src-tauri/icons/32x32.png",
        "app/src-tauri/icons/128x128.png",
        "app/src-tauri/icons/icon.png",
        "src-tauri/icons/32x32.png",
        "src-tauri/icons/128x128.png",
        "src-tauri/icons/icon.png",
        "art/icon.png",
        "icon.png",
        "app/icon.png",
        "public/icon.png",
        "public/favicon.ico",
        "public/favicon.png",
        "assets/icon.png",
        "assets/logo.png",
        // Swift など、Tauri 以外のアプリは、SVG で置くことが多い（.icns は、画面で表示できないので、対象外）。PNG のあとに探す
        "art/icon.svg",
        "icon.svg",
        "assets/icon.svg",
        "public/icon.svg",
    ];
    for rel in candidates {
        let p = base.join(rel);
        if p.is_file() {
            if let Ok(bytes) = std::fs::read(&p) {
                if !bytes.is_empty() && bytes.len() <= 1_500_000 {
                    let mime = if rel.ends_with(".ico") {
                        "image/x-icon"
                    } else if rel.ends_with(".svg") {
                        "image/svg+xml"
                    } else {
                        "image/png"
                    };
                    return Some(format!("data:{};base64,{}", mime, to_base64(&bytes)));
                }
            }
        }
    }
    None
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
#[derive(Serialize)]
struct UpdateInfo {
    version: String,
    current: String,
    notes: Option<String>,
}

/// 新しい版があるか、確かめる。**通信するのは、メニューの「アップデートを確認…」を押したときだけ**（起動時には、問い合わせない）。
#[tauri::command]
async fn update_check(app: tauri::AppHandle) -> Result<Option<UpdateInfo>, String> {
    use tauri_plugin_updater::UpdaterExt;
    let updater = app.updater().map_err(|e| i18n::fill(tx().updater_unavailable, &[("e", &e.to_string())]))?;
    let found = updater.check().await.map_err(|e| i18n::fill(tx().update_check_failed, &[("e", &e.to_string())]))?;
    Ok(found.map(|u| UpdateInfo { version: u.version, current: u.current_version, notes: u.body }))
}

/// 新しい版を、ダウンロードして（署名を検証して）入れ替え、再起動する。
#[tauri::command]
async fn update_install(app: tauri::AppHandle) -> Result<(), String> {
    use tauri_plugin_updater::UpdaterExt;
    let updater = app.updater().map_err(|e| i18n::fill(tx().updater_unavailable, &[("e", &e.to_string())]))?;
    let Some(update) = updater.check().await.map_err(|e| i18n::fill(tx().update_check_failed, &[("e", &e.to_string())]))? else {
        return Err(tx().no_update.into());
    };
    update.download_and_install(|_, _| {}, || {}).await.map_err(|e| i18n::fill(tx().update_install_failed, &[("e", &e.to_string())]))?;
    app.restart()
}

/// 画面・メニューに出す、アプリの名前（`productName`）。
fn display_name(app: &tauri::AppHandle) -> String {
    app.package_info().name.clone()
}

/// メニューバー。言語に応じて構築する。
/// 「設定…」（⌘,）を押すと、画面に `menu-settings` を送る（画面が、設定を開く）。
fn build_menu(app: &tauri::AppHandle) -> tauri::Result<tauri::menu::Menu<tauri::Wry>> {
    build_menu_with_lang(app, system_lang().code())
}

fn build_menu_with_lang(app: &tauri::AppHandle, lang: &str) -> tauri::Result<tauri::menu::Menu<tauri::Wry>> {
    use tauri::menu::{MenuBuilder, MenuItemBuilder, SubmenuBuilder};
    let t = i18n::Lang::from_code(lang).unwrap_or_default().texts();
    let settings = MenuItemBuilder::with_id("settings", t.menu_settings).accelerator("CmdOrCtrl+,").build(app)?;
    let update = MenuItemBuilder::with_id("update", t.menu_update).build(app)?;
    let app_name = display_name(app);
    let app_menu = SubmenuBuilder::new(app, &app_name)
        .about_with_text(t.menu_about(&app_name), None)
        .item(&update)
        .separator()
        .item(&settings)
        .separator()
        .services_with_text(t.menu_services)
        .separator()
        .hide_with_text(t.menu_hide(&app_name))
        .hide_others_with_text(t.menu_hide_others)
        .show_all_with_text(t.menu_show_all)
        .separator()
        .quit_with_text(t.menu_quit(&app_name))
        .build()?;
    let edit = SubmenuBuilder::new(app, t.menu_edit)
        .undo_with_text(t.menu_undo)
        .redo_with_text(t.menu_redo)
        .separator()
        .cut_with_text(t.menu_cut)
        .copy_with_text(t.menu_copy)
        .paste_with_text(t.menu_paste)
        .select_all_with_text(t.menu_select_all)
        .build()?;
    let view = SubmenuBuilder::new(app, t.menu_view)
        .fullscreen_with_text(t.menu_fullscreen)
        .build()?;
    let window = SubmenuBuilder::new(app, t.menu_window)
        .minimize_with_text(t.menu_minimize)
        .maximize_with_text(t.menu_zoom)
        .separator()
        .close_window_with_text(t.menu_close_window)
        .build()?;
    MenuBuilder::new(app).item(&app_menu).item(&edit).item(&view).item(&window).build()
}

#[cfg(all(target_os = "macos", not(test)))]
pub(crate) fn system_lang() -> i18n::Lang {
    use objc2::runtime::{AnyClass, AnyObject};
    use objc2::msg_send;
    unsafe {
        if let Some(cls) = AnyClass::get(c"NSLocale") {
            let langs: *mut AnyObject = msg_send![cls, preferredLanguages];
            if !langs.is_null() {
                let count: usize = msg_send![langs, count];
                for i in 0..count {
                    let elem: *mut AnyObject = msg_send![langs, objectAtIndex: i];
                    if !elem.is_null() {
                        let utf8: *const std::ffi::c_char = msg_send![elem, UTF8String];
                        if !utf8.is_null() {
                            if let Ok(s) = std::ffi::CStr::from_ptr(utf8).to_str() {
                                if let Some(l) = i18n::Lang::from_locale_prefix(s) {
                                    return l;
                                }
                            }
                        }
                    }
                }
            }
        }
    }
    i18n::Lang::default()
}

/// 試験では、実行する Mac の言語に依存させない。試験は、日本語の環境で書かれている（GitHub の実行環境は、英語で、そのままだと 12 件が落ちる）。
#[cfg(test)]
pub(crate) fn system_lang() -> i18n::Lang {
    i18n::Lang::Ja
}

#[cfg(all(not(target_os = "macos"), not(test)))]
pub(crate) fn system_lang() -> i18n::Lang {
    std::env::var("LANG")
        .ok()
        .and_then(|l| i18n::Lang::from_locale_prefix(&l))
        .unwrap_or_default()
}

pub(crate) fn resolve_lang_arg(lang: Option<&str>) -> Result<&'static str, String> {
    i18n::Lang::resolve_arg(lang, system_lang()).map(i18n::Lang::code)
}

#[cfg(target_os = "macos")]
fn clear_apple_languages_override() -> Result<(), String> {
    use objc2::runtime::{AnyClass, AnyObject};
    use objc2::msg_send;
    unsafe {
        let cls = AnyClass::get(c"NSUserDefaults")
            .ok_or_else(|| "NSUserDefaults クラスを取得できませんでした".to_string())?;
        let defaults: *mut AnyObject = msg_send![cls, standardUserDefaults];
        if defaults.is_null() {
            return Err("standardUserDefaults が null を返しました".to_string());
        }
        let str_cls = AnyClass::get(c"NSString")
            .ok_or_else(|| "NSString クラスを取得できませんでした".to_string())?;
        let key_str: *mut AnyObject = msg_send![str_cls, stringWithUTF8String: c"AppleLanguages".as_ptr()];
        if key_str.is_null() {
            return Err("AppleLanguages キー文字列を生成できませんでした".to_string());
        }
        let _: () = msg_send![defaults, removeObjectForKey: key_str];
    }
    Ok(())
}

#[cfg(target_os = "macos")]
fn localize_system_menus_on_main_thread(app: &tauri::AppHandle, lang: &str) -> Result<(), String> {
    let target_lang = i18n::Lang::from_code(lang).unwrap_or_default();
    app.run_on_main_thread(move || {
        use objc2::runtime::{AnyClass, AnyObject};
        use objc2::msg_send;
        unsafe {
            let Some(app_cls) = AnyClass::get(c"NSApplication") else {
                eprintln!("NSApplication クラスを取得できませんでした");
                return;
            };
            let ns_app: *mut AnyObject = msg_send![app_cls, sharedApplication];
            if ns_app.is_null() {
                eprintln!("sharedApplication が null を返しました");
                return;
            }
            let main_menu: *mut AnyObject = msg_send![ns_app, mainMenu];
            if main_menu.is_null() { return; }
            localize_menu_items_recursive(main_menu, target_lang);
        }
    })
    .map_err(|e| format!("メインスレッドでのメニュー翻訳の委譲に失敗しました: {e}"))
}

#[cfg(target_os = "macos")]
unsafe fn localize_menu_items_recursive(menu: *mut objc2::runtime::AnyObject, lang: i18n::Lang) {
    use objc2::runtime::{AnyClass, AnyObject};
    use objc2::msg_send;
    if menu.is_null() { return; }
    let items: *mut AnyObject = msg_send![menu, itemArray];
    if items.is_null() { return; }
    let count: usize = msg_send![items, count];
    let str_cls = match AnyClass::get(c"NSString") {
        Some(c) => c,
        None => return,
    };
    let map = lang.texts().macos_sys_menu_map;
    for i in 0..count {
        let item: *mut AnyObject = msg_send![items, objectAtIndex: i];
        if item.is_null() { continue; }
        let title: *mut AnyObject = msg_send![item, title];
        if !title.is_null() {
            let utf8: *const std::ffi::c_char = msg_send![title, UTF8String];
            if !utf8.is_null() {
                if let Ok(s) = std::ffi::CStr::from_ptr(utf8).to_str() {
                    if let Some((_, rep)) = map.iter().find(|(from, _)| *from == s) {
                        if let Ok(c_rep) = std::ffi::CString::new(*rep) {
                            let new_title: *mut AnyObject = msg_send![str_cls, stringWithUTF8String: c_rep.as_ptr()];
                            let _: () = msg_send![item, setTitle: new_title];
                        }
                    }
                }
            }
        }
        let submenu: *mut AnyObject = msg_send![item, submenu];
        if !submenu.is_null() {
            localize_menu_items_recursive(submenu, lang);
        }
    }
}

#[cfg(target_os = "macos")]
fn schedule_localize_system_menus(app: &tauri::AppHandle, resolved: &str) -> Result<(), String> {
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
    use std::sync::Mutex;
    static SEQ: AtomicU64 = AtomicU64::new(0);
    static TARGET_LANG: Mutex<&'static str> = Mutex::new("ja");
    static RUNNING: AtomicBool = AtomicBool::new(false);

    let code = i18n::Lang::from_code(resolved).unwrap_or_default().code();
    if let Ok(mut g) = TARGET_LANG.lock() {
        *g = code;
    }
    let seq = SEQ.fetch_add(1, Ordering::SeqCst) + 1;
    localize_system_menus_on_main_thread(app, code)?;

    // 既に待機スレッドが動いていれば、新しいスレッドは起こさず最新の世代番号（SEQ）の反映を任せる
    if RUNNING
        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
        .is_err()
    {
        return Ok(());
    }

    let app_clone = app.clone();
    std::thread::spawn(move || {
        let mut cur_seq = seq;
        loop {
            let mut interrupted = false;
            for delay_ms in [50_u64, 250, 600] {
                std::thread::sleep(std::time::Duration::from_millis(delay_ms));
                let latest = SEQ.load(Ordering::SeqCst);
                if latest != cur_seq {
                    cur_seq = latest;
                    interrupted = true;
                    break;
                }
                let lang = TARGET_LANG.lock().map(|g| *g).unwrap_or("ja");
                if let Err(e) = localize_system_menus_on_main_thread(&app_clone, lang) {
                    eprintln!("{e}");
                    break;
                }
            }
            if !interrupted {
                RUNNING.store(false, Ordering::SeqCst);
                let latest = SEQ.load(Ordering::SeqCst);
                if latest != cur_seq
                    && RUNNING
                        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
                        .is_ok()
                {
                    cur_seq = latest;
                    continue;
                }
                break;
            }
        }
    });
    Ok(())
}

#[tauri::command]
async fn set_menu_language(app: tauri::AppHandle, lang: String) -> Result<(), String> {
    let resolved = resolve_lang_arg(Some(lang.as_str()))?;
    applang::set(i18n::Lang::from_code(resolved).unwrap_or_default());
    let menu = build_menu_with_lang(&app, resolved).map_err(|e| e.to_string())?;
    app.set_menu(menu).map_err(|e| e.to_string())?;
    #[cfg(target_os = "macos")]
    {
        clear_apple_languages_override()?;
        schedule_localize_system_menus(&app, resolved)?;
    }
    Ok(())
}

pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .menu(build_menu)
        .on_menu_event(|app, event| {
            match event.id().as_ref() {
                "settings" => {
                    let _ = app.emit("menu-settings", ());
                }
                "update" => {
                    let _ = app.emit("menu-update", ());
                }
                _ => {}
            }
        })
        .setup(|app| {
            let explicit = std::env::var_os("MRCR_DATA_DIR").map(PathBuf::from);
            let app_data_dir = app.path().app_data_dir()?;
            // 同時起動を防ぐ。**置き場を触る前**（移しも含む）に取る。取れなければ、案内を出して終了する。
            let base = app_data_dir.parent().unwrap_or(&app_data_dir).to_path_buf();
            // CLI は、置き場を決めるあいだ、一瞬だけ同じロックを持つ。その一瞬に起動しても断らないよう、短い間隔で数回取り直す（最長およそ 1 秒）
            let lock_path = mrcr_core::datadir::lock_file(&base, explicit.as_deref());
            let (lock, lock_notice) = match applock::acquire_retry(&lock_path, 10, std::time::Duration::from_millis(100)) {
                applock::Acquired::Locked(l) => (Some(l), None),
                applock::Acquired::AlreadyRunning => applock::tell_already_running_and_exit(system_lang()),
                applock::Acquired::Unsupported(why) => {
                    let notice = applock::unsupported_notice(&why, system_lang());
                    eprintln!("{notice}");
                    (None, Some(notice))
                }
            };
            let (data_dir, mut data_notice) = match explicit {
                Some(p) => (p, lock_notice),
                None => {
                    let r = mrcr_core::datadir::resolve_in(&base, mrcr_core::datadir::Mode::Migrate, system_lang()); // 設定（language）は置き場の中にあり、まだ読めない。OS の言語で出す
                    (r.dir, [r.notice, lock_notice].into_iter().flatten().reduce(|a, b| format!("{a} ／ {b}")))
                }
            };
            std::fs::create_dir_all(&data_dir)?;
            // 上限の旗は、通信せずに、記録だけから決める（再確認は、画面が `license_status` を呼ぶときに行う）。
            // 窓のタイトルは、殻の設定ではなく、実行時の名前で付ける（殻ごとに、窓の設定を持たなくて済む）
            let app_name = display_name(app.handle());
            if let Some(w) = app.get_webview_window("main") {
                if let Err(e) = w.set_title(&app_name) {
                    eprintln!("窓のタイトルを付けられませんでした: {e}");
                }
            }
            let initial_lang = match settings::load(&data_dir) {
                Ok(s) => s.language,
                Err(e) => {
                    eprintln!("設定を読み込めませんでした（{e}）");
                    data_notice = [data_notice, Some(e)].into_iter().flatten().reduce(|a, b| format!("{a} ／ {b}"));
                    "auto".to_string()
                }
            };
            #[cfg(target_os = "macos")]
            if let Err(e) = clear_apple_languages_override() {
                eprintln!("AppleLanguages の初期化に失敗しました（{e}）");
            }
            let resolved_initial_lang = resolve_lang_arg(Some(initial_lang.as_str())).unwrap_or_else(|e| {
                eprintln!("{e}");
                system_lang().code()
            });
            applang::set(i18n::Lang::from_code(resolved_initial_lang).unwrap_or_default());
            if let Err(e) = build_menu_with_lang(app.handle(), resolved_initial_lang)
                .and_then(|m| app.set_menu(m).map(|_| ()))
            {
                let msg = i18n::fill(i18n::Lang::from_code(resolved_initial_lang).unwrap_or_default().texts().app.menu_lang_failed, &[("e", &e.to_string())]);
                eprintln!("{msg}");
                data_notice = [data_notice, Some(msg)].into_iter().flatten().reduce(|a, b| format!("{a} ／ {b}"));
            }
            #[cfg(target_os = "macos")]
            if let Err(e) = localize_system_menus_on_main_thread(app.handle(), resolved_initial_lang) {
                eprintln!("{e}");
            }
            app.manage(AppState { data_dir, data_notice, app_name, _lock: lock });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            find_repo_icon,
            hook_status,
            hook_set,
            list_recipes,
            recipe_check_report,
            open_recipe_file,
            usage_summary,
            fetch_agent_reports,
            get_agent_reports,
            review_counts,
            agent_log_consent,
            current_diff,
            revoke_agent_log_consent,
            report_preview,
            report_save,
            print_page,
            list_bases,
        repo_branches,
        repo_hooks,
        repo_trust,
        repo_trust_confirm,
        repo_trust_confirm_conventions,
        repo_trust_revoke_conventions,
        repo_trust_revoke,
            continue_info,
            list_spec_files,
            list_spec_sections,
            spec_char_limit,
            list_spec_folders,
            add_spec_folder,
            remove_spec_folder,
            pick_spec_folder_files,
            list_spec_folder_sections,
            preview_spec,
            duration_stats,
            list_providers,
            repo_status,
            repo_data,
            repos_load,
            repo_add,
            repo_rename,
            repo_restore,
            repo_move,
            repo_unlink,
            repo_delete_data,
            data_dir_notice,
            app_name,
            update_check,
            update_install,
            byok_status,
            byok_save_key,
            byok_delete_key,
            byok_save_config,
            preview_snapshot,
            run_review,
            list_reviews,
            get_settings,
            save_settings,
            get_review,
            set_triage,
            delete_reviews,
            set_memo,
            set_done,
            build_handoff,
            write_handoff,
            list_agents,
            launch_agent,
            set_menu_language
        ])
        .build(tauri::generate_context!())
        .expect("error while building MrCodeReview")
        .run(|_app, _event| {});
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::process::Command;

    fn git(dir: &Path, args: &[&str]) {
        let ok = Command::new("git")
            .arg("-C").arg(dir)
            .args(["-c", "user.name=t", "-c", "user.email=t@example.com", "-c", "commit.gpgsign=false"])
            .args(args)
            .status().unwrap().success();
        assert!(ok, "git {args:?}");
    }

    /// 架空のリポジトリ（テスト用の一時ディレクトリ）を作る。
    #[test]
    fn the_entry_points_refuse_an_unregistered_repo_and_pass_a_registered_one() {
        let repo = demo_repo("gate");
        let repo_s = repo.to_str().unwrap();
        let data = std::env::temp_dir().join(format!("mrcr-gate-data-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&data);
        let refused = |e: String| assert!(e.contains("登録されていません"), "{e}");
        // 未登録: 3 つの入口が、断る（何も実行せず、履歴にも残さない）
        refused(list_bases_checked(&data, repo_s).unwrap_err());
        refused(preview_checked(&data, repo_s, None).err().expect("断る"));
        refused(run_review_checked(&data, repo_s, "security", "mock", None).unwrap_err());
        assert!(store::load_all(&data).is_empty(), "断ったとき、履歴は増えない");
        // 登録済み: 通る
        repos::add(&data, repo_s, None).unwrap();
        assert!(list_bases_checked(&data, repo_s).is_ok());
        assert!(preview_checked(&data, repo_s, None).is_ok());
        let rec = run_review_checked(&data, repo_s, "security", "mock", None).unwrap();
        assert!(rec.error.is_none());
        // 解除すると、また断る（履歴があるので、非表示で残る）
        let id = repos::list(&data).unwrap().repos[0].id.clone();
        repos::unlink(&data, &id).unwrap();
        assert!(run_review_checked(&data, repo_s, "security", "mock", None).unwrap_err().contains("解除されています"));
        let _ = std::fs::remove_dir_all(&repo);
        let _ = std::fs::remove_dir_all(&data);
    }

    #[test]
    fn the_hook_screen_keeps_the_design_folder_specs_unless_it_sends_them_and_counts_them_with_the_repo_ones() {
        let repo = demo_repo("hook-ext");
        let repo_s = repo.to_str().unwrap();
        let data = std::env::temp_dir().join(format!("mrcr-hook-ext-data-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&data);
        repos::add(&data, repo_s, None).unwrap();
        let bugs = vec!["bugs".to_string()];
        let s = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<String>>();
        // 画面が、設計書フォルダの設計書を送ると、その内容になる（OFF では、形と件数だけを確かめる）
        let st = hook_set_with_ext(&data, repo_s, false, &bugs, &[], Some(&s(&["design.md", "./sub/req.md"]))).unwrap();
        assert_eq!(st.ext_specs, s(&["design.md", "sub/req.md"]));
        // 送らない（None）なら、いまの設定を残す（リポジトリ内の設計書だけを扱う呼び出しが、消してしまわない）
        let st = hook_set_checked(&data, repo_s, false, &bugs, &s(&["docs/a.md"])).unwrap();
        assert_eq!((st.specs, st.ext_specs), (s(&["docs/a.md"]), s(&["design.md", "sub/req.md"])));
        // 空を送ると、消える
        assert!(hook_set_with_ext(&data, repo_s, false, &bugs, &[], Some(&[])).unwrap().ext_specs.is_empty());
        // 合わせて 5 件まで。断ったときは、設定を変えない
        hook_set_with_ext(&data, repo_s, false, &bugs, &s(&["a.md", "b.md", "c.md"]), Some(&s(&["x.md", "y.md"]))).unwrap();
        let e = hook_set_with_ext(&data, repo_s, false, &bugs, &s(&["a.md", "b.md", "c.md"]), Some(&s(&["x.md", "y.md", "z.md"]))).unwrap_err();
        assert!(e.contains("設計書が多すぎます（6 件）"), "{e}");
        assert_eq!(hooks::status(&data, repo_s, i18n::Lang::Ja).unwrap().ext_specs, s(&["x.md", "y.md"]));
        // 節の区切り（`:##`）は断る。パスの中の `:`（Windows のドライブ文字・名前の `:`）は、形としては断らない
        assert!(hook_set_with_ext(&data, repo_s, false, &bugs, &[], Some(&s(&["a.md:##節"]))).unwrap_err().contains("`:` は使えません"));
        assert_eq!(hook_set_with_ext(&data, repo_s, false, &bugs, &[], Some(&s(&["a:b.md"]))).unwrap().ext_specs, s(&["a:b.md"]));
        let _ = std::fs::remove_dir_all(&data);
        let _ = std::fs::remove_dir_all(&repo);
    }

    #[test]
    fn the_hook_entry_points_refuse_an_unregistered_repo_and_pass_a_registered_one() {
        let repo = demo_repo("hook-gate");
        let repo_s = repo.to_str().unwrap();
        let data = std::env::temp_dir().join(format!("mrcr-hook-gate-data-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&data);
        let refused = |e: String| assert!(e.contains("登録されていません"), "{e}");
        refused(hook_status_checked(&data, repo_s).unwrap_err());
        refused(hook_set_checked(&data, repo_s, false, &["bugs".to_string()], &[]).unwrap_err());
        assert!(!data.join("hooks.json").exists(), "断ったとき、設定は作らない");
        repos::add(&data, repo_s, None).unwrap();
        let s = hook_status_checked(&data, repo_s).unwrap();
        assert!(!s.enabled && !s.installed);
        let off = hook_set_checked(&data, repo_s, false, &["bugs".to_string(), "errors".to_string()], &[]).unwrap();
        assert_eq!(off.recipes, vec!["bugs", "errors"]);

        let _ = std::fs::remove_dir_all(&repo);
        let _ = std::fs::remove_dir_all(&data);
    }

    #[test]
    fn the_screen_sets_and_clears_several_hook_specs_as_a_whole() {
        let repo = demo_repo("hook-specs");
        let repo_s = repo.to_str().unwrap();
        let data = std::env::temp_dir().join(format!("mrcr-hook-specs-data-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&data);
        repos::add(&data, repo_s, None).unwrap();
        std::fs::create_dir_all(repo.join("docs")).unwrap();
        for n in ["a", "b", "c"] {
            std::fs::write(repo.join(format!("docs/{n}.md")), n).unwrap();
        }
        let bugs = vec!["bugs".to_string()];
        let s = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>();

        // 画面が送った一覧が、そのまま設定になる（順番も）
        let two = hook_set_checked(&data, repo_s, false, &bugs, &s(&["docs/b.md", "docs/a.md"])).unwrap();
        assert_eq!(two.specs, s(&["docs/b.md", "docs/a.md"]));
        assert_eq!(two.spec.as_deref(), Some("docs/b.md"), "spec は先頭の 1 件");
        // 1 件に減らせる・増やせる・空にできる
        assert_eq!(hook_set_checked(&data, repo_s, false, &bugs, &s(&["docs/c.md"])).unwrap().specs, s(&["docs/c.md"]));
        assert_eq!(hook_set_checked(&data, repo_s, false, &bugs, &s(&["docs/a.md", "docs/b.md", "docs/c.md"])).unwrap().specs.len(), 3);
        let cleared = hook_set_checked(&data, repo_s, false, &bugs, &[]).unwrap();
        assert!(cleared.specs.is_empty() && cleared.spec.is_none(), "{cleared:?}");
        // 同じ指定は 1 件にまとまり、6 件（別々）は断られて、設定は変わらない
        assert_eq!(hook_set_checked(&data, repo_s, false, &bugs, &s(&["docs/a.md", "./docs/a.md", " docs/a.md "])).unwrap().specs, s(&["docs/a.md"]));
        let six = s(&["docs/a.md", "docs/b.md", "docs/c.md", "docs/d.md", "docs/e.md", "docs/f.md"]);
        assert!(hook_set_checked(&data, repo_s, false, &bugs, &six).unwrap_err().contains("多すぎます"));
        assert_eq!(hooks::status(&data, repo_s, i18n::Lang::Ja).unwrap().specs, s(&["docs/a.md"]), "断られたとき、設定は変わらない");

        // ON にする経路でも、複数が通る（試験用の mrcr を見せる）
        static ENV: std::sync::Mutex<()> = std::sync::Mutex::new(());
        let _lock = ENV.lock().unwrap_or_else(|e| e.into_inner());
        std::fs::create_dir_all(&data).unwrap();
        let fake_cli = data.join("mrcr");
        std::fs::write(&fake_cli, "#!/bin/sh\n").unwrap();
        std::env::set_var("MRCR_CLI", &fake_cli);
        let on = hook_set_checked(&data, repo_s, true, &bugs, &s(&["docs/a.md", "docs/b.md"]));
        std::env::remove_var("MRCR_CLI");
        let on = on.unwrap();
        assert!(on.enabled && on.installed, "{on:?}");
        assert_eq!(on.specs, s(&["docs/a.md", "docs/b.md"]));
        let _ = std::fs::remove_dir_all(&repo);
        let _ = std::fs::remove_dir_all(&data);
    }

    #[test]
    fn continue_info_is_per_recipe_and_points_at_that_recipes_previous_review() {
        let repo = demo_repo("continue-info");
        let repo_s = repo.to_str().unwrap();
        let data = std::env::temp_dir().join(format!("mrcr-continue-data-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&data);
        repos::add(&data, repo_s, None).unwrap();
        assert!(continue_info_checked(&data, repo_s, "security").unwrap().is_none(), "レビューをする前は、出さない");

        let r1 = run_review_checked(&data, repo_s, "security", "mock", None).unwrap();
        let c = continue_info_checked(&data, repo_s, "security").unwrap().expect("レビューのあとに出る");
        assert_eq!((c.id.as_str(), c.seq, c.findings, c.base.as_str()), (r1.id.as_str(), Some(1), r1.findings.len(), r1.snapshot.head.as_str()));
        assert!(continue_info_checked(&data, repo_s, "bugs").unwrap().is_none(), "別の観点のレビューは、この観点の「前回」ではない");

        // 同じ観点で 2 回目を走らせると、前回は 2 回目になる
        let r2 = run_review_checked(&data, repo_s, "security", "mock", None).unwrap();
        let c = continue_info_checked(&data, repo_s, "security").unwrap().unwrap();
        assert_eq!((c.id.as_str(), c.seq), (r2.id.as_str(), Some(2)));

        let _ = std::fs::remove_dir_all(&repo);
        let _ = std::fs::remove_dir_all(&data);
    }

    #[test]
    fn continue_info_base_is_that_recipes_own_head_even_after_other_recipes_ran_in_between() {
        let repo = demo_repo("continue-between");
        let repo_s = repo.to_str().unwrap();
        let data = std::env::temp_dir().join(format!("mrcr-continue-between-data-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&data);
        repos::add(&data, repo_s, None).unwrap();
        let s1 = run_review_checked(&data, repo_s, "security", "mock", None).unwrap();
        // コミットを進めて、別の観点を走らせる
        git(&repo, &["add", "."]);
        git(&repo, &["commit", "-q", "-m", "wip"]);
        std::fs::write(repo.join("later.txt"), "x\n").unwrap(); // 次のレビューに、送る差分が要る
        let b1 = run_review_checked(&data, repo_s, "bugs", "mock", None).unwrap();
        assert_ne!(s1.snapshot.head, b1.snapshot.head, "コミットを進めたので、HEAD が違う");
        // 続きの比較元は、その観点自身の前回の HEAD。別の観点の実行で、動かない
        let sec = continue_info_checked(&data, repo_s, "security").unwrap().unwrap();
        let bug = continue_info_checked(&data, repo_s, "bugs").unwrap().unwrap();
        assert_eq!((sec.base.as_str(), sec.id.as_str()), (s1.snapshot.head.as_str(), s1.id.as_str()));
        assert_eq!((bug.base.as_str(), bug.id.as_str()), (b1.snapshot.head.as_str(), b1.id.as_str()));

        let _ = std::fs::remove_dir_all(&repo);
        let _ = std::fs::remove_dir_all(&data);
    }

    #[test]
    fn continue_info_is_absent_when_the_previous_head_left_the_history_or_the_previous_run_failed() {
        let repo = demo_repo("continue-none");
        let repo_s = repo.to_str().unwrap();
        let data = std::env::temp_dir().join(format!("mrcr-continue-none-data-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&data);
        repos::add(&data, repo_s, None).unwrap();
        run_review_checked(&data, repo_s, "security", "mock", None).unwrap();
        git(&repo, &["add", "."]);
        git(&repo, &["commit", "-q", "-m", "wip"]);
        std::fs::write(repo.join("later.txt"), "x\n").unwrap(); // 次のレビューに、送る差分が要る
        run_review_checked(&data, repo_s, "bugs", "mock", None).unwrap();
        assert!(continue_info_checked(&data, repo_s, "bugs").unwrap().is_some());

        // 前回（bugs）の HEAD を、履歴から外す（amend）。security の前回の HEAD は、祖先のまま
        git(&repo, &["commit", "-q", "--amend", "--allow-empty", "-m", "rewritten"]);
        assert!(continue_info_checked(&data, repo_s, "bugs").unwrap().is_none(), "前回の HEAD がいまの履歴に無いときは、出さない（全体を送らない）");
        assert!(continue_info_checked(&data, repo_s, "security").unwrap().is_some(), "ほかの観点は、影響を受けない");

        // 失敗したレビューしか無い観点には、前回が無い
        let top = snapshot::toplevel(repo_s).unwrap();
        let mut failed = store::sample_record("failed-only", 9_000_000_000_000);
        failed.repo = top;
        failed.recipe.id = "tests".into();
        failed.error = Some("失敗".into());
        store::append(&data, &failed).unwrap();
        assert!(continue_info_checked(&data, repo_s, "tests").unwrap().is_none(), "失敗した実行は、前回にならない");

        let _ = std::fs::remove_dir_all(&repo);
        let _ = std::fs::remove_dir_all(&data);
    }

    #[test]
    fn repo_hooks_reports_the_switch_and_whether_the_hook_is_installed_only_for_registered_repos() {
        let repo = demo_repo("hooks-brief");
        let repo_s = repo.to_str().unwrap();
        let data = std::env::temp_dir().join(format!("mrcr-hooks-brief-data-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&data);
        repos::add(&data, repo_s, None).unwrap();
        let other = demo_repo("hooks-brief-unregistered");
        let other_s = other.to_str().unwrap().to_string();
        let out = repo_hooks_checked(&data, &[repo_s.to_string(), other_s.clone(), "/nonexistent-mrcr-dir/x".to_string()]);
        assert_eq!(out[repo_s], Some(hooks::Brief { enabled: false, installed: Some(false), error: None }), "何も設定していない");
        assert_eq!(out[&other_s], None, "登録されていない場所は、読まない");
        assert_eq!(out["/nonexistent-mrcr-dir/x"], None);
        let _ = std::fs::remove_dir_all(&data);
    }

    #[test]
    fn repo_trust_confirms_only_what_was_shown_and_revokes_only_registered_repos() {
        let repo = demo_repo("trust-cmds");
        let repo_s = repo.to_str().unwrap();
        let data = std::env::temp_dir().join(format!("mrcr-trust-cmds-data-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&data);
        repos::add(&data, repo_s, None).unwrap();
        let other = demo_repo("trust-cmds-unregistered");
        std::fs::create_dir_all(other.join(".mrcodereview/recipes")).unwrap();
        std::fs::write(other.join(".mrcodereview/recipes/x.md"), "# x\n").unwrap();
        assert!(repo_trust_checked(&data, other.to_str().unwrap()).is_err(), "登録されていない場所は、読まない");

        assert_eq!(repo_trust_checked(&data, repo_s).unwrap().state, "no-files");
        std::fs::create_dir_all(repo.join(".mrcodereview/instructions")).unwrap();
        std::fs::write(repo.join(".mrcodereview/instructions/sql.md"), "<!-- paths: **/*.sql -->\nx\n").unwrap();
        let shown = repo_trust_checked(&data, repo_s).unwrap();
        assert_eq!(shown.state, "never-confirmed");
        assert_eq!(shown.files, vec![".mrcodereview/instructions/sql.md".to_string()]);
        assert!(!shown.notes.is_empty());

        // 画面に見せたあとで、ファイルが書き換えられた → 記録しない
        std::fs::write(repo.join(".mrcodereview/instructions/sql.md"), "<!-- paths: **/*.sql -->\n書き換え\n").unwrap();
        assert!(repo_trust_confirm_checked(&data, repo_s, &shown.hash).is_err());
        assert_eq!(repo_trust_checked(&data, repo_s).unwrap().state, "never-confirmed", "何も記録されていない");

        let shown2 = repo_trust_checked(&data, repo_s).unwrap();
        assert_eq!(repo_trust_confirm_checked(&data, repo_s, &shown2.hash).unwrap().state, "trusted");
        std::fs::write(repo.join(".mrcodereview/instructions/sql.md"), "<!-- paths: **/*.sql -->\nまた書き換え\n").unwrap();
        assert_eq!(repo_trust_checked(&data, repo_s).unwrap().state, "changed");
        assert_eq!(repo_trust_revoke_checked(&data, repo_s).unwrap().state, "never-confirmed");
        let _ = std::fs::remove_dir_all(&data);
    }

    #[test]
    fn an_unconfirmed_repo_only_recipe_is_refused_and_instructions_are_used_only_after_confirming() {
        let repo = demo_repo("trust-run");
        let repo_s = repo.to_str().unwrap();
        let data = std::env::temp_dir().join(format!("mrcr-trust-run-data-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&data);
        repos::add(&data, repo_s, None).unwrap();
        let mc = repo.join(".mrcodereview");
        std::fs::create_dir_all(mc.join("recipes")).unwrap();
        std::fs::create_dir_all(mc.join("instructions")).unwrap();
        std::fs::write(mc.join("recipes/mine.md"), "# 自分の観点\n【リポジトリの観点の本文】 high medium low\n").unwrap();
        std::fs::write(mc.join("instructions/sql.md"), "<!-- paths: **/*.js -->\n【試験用の指示】\n").unwrap();
        std::fs::write(mc.join("instructions/all.md"), "<!-- paths: ** -->\n【全ファイルの指示】\n").unwrap();
        // .mrcodereview は、差分に出さない
        let exclude = repo.join(".git/info/exclude");
        let old = std::fs::read_to_string(&exclude).unwrap_or_default();
        std::fs::write(&exclude, format!("{old}\n.mrcodereview/\n")).unwrap();

        // 未確認: リポジトリにしかない観点は、断る（履歴に残さない）。理由に、確認の場所が出る
        let e = run_review_checked(&data, repo_s, "mine", "mock", None).unwrap_err();
        assert!(e.contains("確認していない") && e.contains("Git フック"), "{e}");
        assert!(store::load_all(&data).is_empty(), "断ったとき、履歴は増えない");
        // 未確認: 組み込みの観点は走るが、指示は入らず、使わなかったことが、記録の案内に残る
        let rec = run_review_checked(&data, repo_s, "security", "mock", None).unwrap();
        assert!(!rec.prompt.contains("試験用の指示") && !rec.prompt.contains("全ファイルの指示"));
        assert!(rec.notes.iter().any(|n| n.contains("まだ確認していない")), "{:?}", rec.notes);

        // 確認すると、観点も、当たる指示も使える
        let shown = repo_trust_checked(&data, repo_s).unwrap();
        assert_eq!(repo_trust_confirm_checked(&data, repo_s, &shown.hash).unwrap().state, "trusted");
        let rec = run_review_checked(&data, repo_s, "mine", "mock", None).unwrap();
        assert!(rec.prompt.contains("リポジトリの観点の本文"));
        assert!(rec.prompt.contains("試験用の指示") && rec.prompt.contains("全ファイルの指示"), "db.js に当たる指示が入る");
        assert!(!rec.notes.iter().any(|n| n.contains("まだ確認していない")));

        // 文書の直接指定（.md / .txt）では、確認済みでも、指示は足さない
        let doc = repo.join("notes.md");
        std::fs::write(&doc, "# 文書\n本文\n").unwrap();
        let rec = run_review_with_specs(&data, doc.to_str().unwrap(), "doc-core", "mock", None, None, &[]).unwrap();
        assert!(!rec.prompt.contains("全ファイルの指示") && !rec.prompt.contains("試験用の指示"), "文書の直接指定には、指示を足さない");
        let _ = std::fs::remove_dir_all(&repo);
        let _ = std::fs::remove_dir_all(&data);
    }

    /// 設定の上限が、文書の直接指定（プレビューとレビュー実行）にも効く。上げれば通り、既定のままなら弾き、設定ファイルが壊れていれば、既定値に戻さずエラーにする。
    #[test]
    fn a_folder_design_document_follows_the_limit_given_by_the_setting() {
        let fx = FolderFx::new("spec-limit", true);
        std::fs::write(fx.docs.join("big.md"), "a".repeat(spec::MAX_SPEC_CHARS + 1)).unwrap();
        let folders = [fx.docs.clone()];
        let params = [fx.sp("big.md", None)];
        let e = build_spec_set(&fx.repo, &folders, &params, spec::MAX_SPEC_CHARS).unwrap_err();
        assert!(e.ends_with(i18n::Lang::Ja.texts().spec.hint_app), "{e}");
        assert_eq!(build_spec_set(&fx.repo, &folders, &params, spec::MAX_SPEC_CHARS + 1).unwrap().len(), 1);
    }

    #[test]
    fn the_spec_limit_setting_reaches_both_the_preview_and_the_review() {
        let fx = FolderFx::new("spec-setting", true);
        std::fs::write(fx.docs.join("big.md"), "a".repeat(35_000)).unwrap();
        let repo = fx.repo.to_str().unwrap();
        let preview = || preview_spec_in(&fx.data, repo, fx.sp("big.md", None));
        // 推奨値（30,000）: どちらも失敗
        assert!(preview().is_err());
        assert!(fx.run(&[fx.sp("big.md", None)]).is_err());
        std::fs::write(settings::path(&fx.data), r#"{"max_spec_chars": 40000}"#).unwrap();
        assert_eq!(preview().unwrap().char_count, 35_000);
        assert!(fx.run(&[fx.sp("big.md", None)]).unwrap().error.is_none());
    }

    #[test]
    fn repo_files_and_pasted_text_follow_the_spec_limit_setting() {
        let fx = FolderFx::new("spec-repo-paste", true);
        std::fs::write(fx.repo.join("docs/big.md"), "a".repeat(35_000)).unwrap();
        std::fs::write(fx.repo.join("docs/small.md"), "a".repeat(1_001)).unwrap();
        let file = spec_file("docs/big.md", None);
        let paste = spec_paste(&"a".repeat(35_000));
        for p in [&file, &paste] {
            assert!(fx.run(std::slice::from_ref(p)).is_err(), "推奨値では失敗");
        }
        std::fs::write(settings::path(&fx.data), r#"{"max_spec_chars": 40000}"#).unwrap();
        for p in [&file, &paste] {
            assert!(fx.run(std::slice::from_ref(p)).unwrap().error.is_none());
        }
        std::fs::write(settings::path(&fx.data), r#"{"max_spec_chars": 1000}"#).unwrap();
        for p in [spec_file("docs/small.md", None), spec_paste(&"a".repeat(1_001))] {
            assert!(fx.run(&[p]).is_err(), "下げた上限にも従う");
        }
    }

    /// 画面に渡す上限は、個人の設定に、リポジトリ側の設定を重ねた値
    #[test]
    fn the_limit_given_to_the_screen_is_the_effective_one() {
        let fx = FolderFx::new("spec-screen-limit", false);
        let repo = fx.repo.to_str().unwrap();
        assert_eq!(spec_char_limit_of(&fx.data, repo).unwrap(), spec::MAX_SPEC_CHARS);
        std::fs::write(settings::path(&fx.data), r#"{"max_spec_chars": 40000}"#).unwrap();
        assert_eq!(spec_char_limit_of(&fx.data, repo).unwrap(), 40_000);
        std::fs::create_dir_all(fx.repo.join(".mrcodereview")).unwrap();
        std::fs::write(fx.repo.join(".mrcodereview/settings.json"), r#"{"max_spec_chars": 50000}"#).unwrap();
        assert_eq!(spec_char_limit_of(&fx.data, repo).unwrap(), 50_000);
    }

    #[test]
    fn the_total_of_conventions_and_specs_follows_the_spec_limit_setting() {
        let repo = demo_repo("conventions-total");
        let repo_s = repo.to_str().unwrap();
        let data = std::env::temp_dir().join(format!("mrcr-conv-total-data-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&data);
        repos::add(&data, repo_s, None).unwrap();
        std::fs::write(settings::path(&data), r#"{"max_spec_chars": 40000}"#).unwrap();
        let run = |conv: usize, spec_chars: usize| {
            std::fs::write(repo.join("CLAUDE.md"), "a".repeat(conv)).unwrap();
            let shown = repo_trust_checked(&data, repo_s).unwrap();
            repo_trust_confirm_conventions_checked(&data, repo_s, &shown.conventions.hash).unwrap();
            run_review_with_specs(&data, repo_s, "conventions", "mock", None, Some("ja"), &[spec_paste(&"b".repeat(spec_chars))])
        };
        assert!(run(20_000, 15_000).unwrap().error.is_none());
        assert!(run(25_000, 20_000).is_err());
        let _ = std::fs::remove_dir_all(&repo);
        let _ = std::fs::remove_dir_all(&data);
    }

    #[test]
    fn the_conventions_recipe_follows_the_spec_limit_setting() {
        let repo = demo_repo("conventions-limit");
        let repo_s = repo.to_str().unwrap();
        let data = std::env::temp_dir().join(format!("mrcr-conv-limit-data-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&data);
        repos::add(&data, repo_s, None).unwrap();
        let run_with = |chars: usize, limit: Option<usize>| {
            std::fs::write(repo.join("CLAUDE.md"), "a".repeat(chars)).unwrap();
            let shown = repo_trust_checked(&data, repo_s).unwrap();
            repo_trust_confirm_conventions_checked(&data, repo_s, &shown.conventions.hash).unwrap();
            match limit {
                Some(n) => std::fs::write(settings::path(&data), format!(r#"{{"max_spec_chars": {n}}}"#)).unwrap(),
                None => {
                    let _ = std::fs::remove_file(settings::path(&data));
                }
            }
            run_review_checked(&data, repo_s, "conventions", "mock", None)
        };
        assert!(run_with(35_000, None).is_err(), "推奨値では失敗");
        assert!(run_with(35_000, Some(40_000)).is_ok(), "上げた設定に従う");
        assert!(run_with(1_001, Some(1_000)).is_err(), "下げた設定にも従う");
        let _ = std::fs::remove_dir_all(&repo);
        let _ = std::fs::remove_dir_all(&data);
    }

    #[test]
    fn a_design_document_over_the_limit_still_lists_its_sections() {
        let fx = FolderFx::new("big-sections", true);
        std::fs::write(fx.docs.join("big.md"), format!("# 一\n{}\n## 二\n本文\n", "a".repeat(spec::MAX_SPEC_CHARS))).unwrap();
        let sections = spec_folder_sections(&fx.data, &fx.abs("big.md")).unwrap();
        assert_eq!(sections.iter().map(|s| s.title.as_str()).collect::<Vec<_>>(), ["一", "二"]);
    }

    #[test]
    fn a_document_given_directly_follows_the_max_file_bytes_setting_in_preview_and_review() {
        let dir = std::env::temp_dir().join(format!("mrcr-doc-limit-{}", std::process::id()));
        let data = dir.join("data");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&data).unwrap();
        let doc = dir.join("big.md");
        std::fs::write(&doc, "あ".repeat(21_000)).unwrap(); // 63,000 バイト（推奨の 60,000 を超える）
        let doc_s = doc.to_str().unwrap();
        repos::add(&data, doc_s, None).unwrap();
        let too_big = |e: String| assert!(e.contains("上限（60000 バイト）"), "{e}");

        // 設定なし（推奨値 60,000）: どちらも、上限で弾く
        too_big(preview_checked(&data, doc_s, None).err().expect("弾く"));
        too_big(run_review_with_specs(&data, doc_s, "doc-core", "mock", None, None, &[]).unwrap_err());

        // 設定で上限を上げると、どちらも通る
        std::fs::write(settings::path(&data), r#"{"max_file_bytes": 70000}"#).unwrap();
        assert!(preview_checked(&data, doc_s, None).is_ok(), "プレビュー: 設定の上限に従う");
        let rec = run_review_with_specs(&data, doc_s, "doc-core", "mock", None, None, &[]).unwrap();
        assert!(rec.error.is_none());

        // 設定で上限を下げると、小さい文書も弾く（設定の値が、メッセージに出る）
        std::fs::write(settings::path(&data), r#"{"max_file_bytes": 1000, "max_total_bytes": 1000}"#).unwrap();
        let low = |e: String| assert!(e.contains("上限（1000 バイト）"), "{e}");
        low(preview_checked(&data, doc_s, None).err().expect("弾く"));
        low(run_review_with_specs(&data, doc_s, "doc-core", "mock", None, None, &[]).unwrap_err());

        // 設定ファイルが壊れているときは、推奨値に黙って戻らず、エラーにする（どちらも）
        std::fs::write(settings::path(&data), "{壊れている").unwrap();
        let broken_preview = preview_checked(&data, doc_s, None).err().expect("エラー");
        let broken_review = run_review_with_specs(&data, doc_s, "doc-core", "mock", None, None, &[]).unwrap_err();
        for e in [broken_preview, broken_review] {
            assert!(!e.contains("上限（60000 バイト）"), "推奨値で動いてはいけない: {e}");
            assert!(e.contains("settings.json") || e.contains("設定"), "{e}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn builder_check_runs_on_a_document_given_directly_in_the_app() {
        let repo = demo_repo("builder-check");
        let data = std::env::temp_dir().join(format!("mrcr-builder-check-data-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&data);
        let doc = repo.join("plan.md");
        std::fs::write(&doc, "# 構想\n\n- 方式: 後で決める\n").unwrap();
        let rec = run_review_with_specs(&data, doc.to_str().unwrap(), "builder-check", "mock", None, None, &[]).unwrap();
        assert_eq!(rec.recipe.id, "builder-check");
        assert!(rec.prompt.contains("方式: 後で決める"));
        // 文書の直接指定で、コードの観点は、これまでどおり断られる
        let e = run_review_with_specs(&data, doc.to_str().unwrap(), "types", "mock", None, None, &[]).unwrap_err();
        assert!(e.contains("文書レビュー観点"), "{e}");
        let _ = std::fs::remove_dir_all(&repo);
        let _ = std::fs::remove_dir_all(&data);
    }

    #[test]
    fn the_conventions_recipe_runs_only_after_its_own_confirmation_and_only_it_receives_them() {
        let repo = demo_repo("conventions-run");
        let repo_s = repo.to_str().unwrap();
        let data = std::env::temp_dir().join(format!("mrcr-conv-run-data-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&data);
        repos::add(&data, repo_s, None).unwrap();
        // 規約ファイルが無い: 走らせず、理由を返す
        let e = run_review_checked(&data, repo_s, "conventions", "mock", None).unwrap_err();
        assert!(e.contains("規約ファイル") && e.contains("ありません"), "{e}");
        std::fs::write(repo.join("CLAUDE.md"), "# 規約\n- 【規約の本文】守ること\n").unwrap();
        // 規約ファイルを、差分（未追跡のファイル）に出さない
        let exclude = repo.join(".git/info/exclude");
        let old = std::fs::read_to_string(&exclude).unwrap_or_default();
        std::fs::write(&exclude, format!("{old}\nCLAUDE.md\n")).unwrap();
        let shown = repo_trust_checked(&data, repo_s).unwrap();
        assert_eq!(shown.conventions.state, "never-confirmed");
        assert_eq!(shown.conventions.files, vec!["CLAUDE.md（".to_string() + &"# 規約\n- 【規約の本文】守ること".chars().count().to_string() + " 文字）"]);
        // 未確認: 走らせない。履歴も増えない
        let e = run_review_checked(&data, repo_s, "conventions", "mock", None).unwrap_err();
        assert!(e.contains("まだ確認していない") && e.contains("CLAUDE.md"), "{e}");
        assert!(store::load_all(&data).is_empty());
        // 規約の確認は、観点・指示の確認とは別。ほかの観点には、規約ファイルを送らない
        let rec = run_review_checked(&data, repo_s, "security", "mock", None).unwrap();
        assert!(!rec.prompt.contains("規約の本文"));
        // 画面に見せたものと違えば、確認しない
        assert!(repo_trust_confirm_conventions_checked(&data, repo_s, "deadbeef").is_err());
        let after = repo_trust_confirm_conventions_checked(&data, repo_s, &shown.conventions.hash).unwrap();
        assert_eq!(after.conventions.state, "trusted");
        let rec = run_review_checked(&data, repo_s, "conventions", "mock", None).unwrap();
        assert!(rec.prompt.contains("規約の本文"));
        assert_eq!(rec.specs.iter().map(|s| s.display_name.as_str()).collect::<Vec<_>>(), vec!["CLAUDE.md"], "引用元のファイル名");
        let rec2 = run_review_checked(&data, repo_s, "security", "mock", None).unwrap();
        assert!(!rec2.prompt.contains("規約の本文"), "確認済みでも、選んでいない観点には送らない");
        // 書き換えると、規約の確認だけが取り消される
        std::fs::write(repo.join("CLAUDE.md"), "# 変えた\n").unwrap();
        assert_eq!(repo_trust_checked(&data, repo_s).unwrap().conventions.state, "changed");
        assert!(run_review_checked(&data, repo_s, "conventions", "mock", None).unwrap_err().contains("変わった"));
        let _ = std::fs::remove_dir_all(&repo);
        let _ = std::fs::remove_dir_all(&data);
    }

    #[test]
    fn revoking_the_conventions_in_the_app_leaves_the_recipes_confirmation_and_refuses_unregistered_repos() {
        let repo = demo_repo("conventions-revoke");
        let repo_s = repo.to_str().unwrap();
        let data = std::env::temp_dir().join(format!("mrcr-conv-revoke-data-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&data);
        repos::add(&data, repo_s, None).unwrap();
        std::fs::create_dir_all(repo.join(".mrcodereview/recipes")).unwrap();
        std::fs::write(repo.join(".mrcodereview/recipes/mine.md"), "# 自分の観点\n本文 high medium low\n").unwrap();
        std::fs::write(repo.join("CLAUDE.md"), "# 規約\n- 決まり\n").unwrap();
        let shown = repo_trust_checked(&data, repo_s).unwrap();
        repo_trust_confirm_checked(&data, repo_s, &shown.hash).unwrap();
        let both = repo_trust_confirm_conventions_checked(&data, repo_s, &shown.conventions.hash).unwrap();
        assert_eq!((both.state.as_str(), both.conventions.state.as_str()), ("trusted", "trusted"));
        // 規約だけを取り消す: 観点・指示の確認は、残る
        let after = repo_trust_revoke_conventions_checked(&data, repo_s).unwrap();
        assert_eq!((after.state.as_str(), after.conventions.state.as_str()), ("trusted", "never-confirmed"));
        // もう一度取り消しても、エラーにならず、状態は同じ
        let again = repo_trust_revoke_conventions_checked(&data, repo_s).unwrap();
        assert_eq!((again.state.as_str(), again.conventions.state.as_str()), ("trusted", "never-confirmed"));
        // 取り消したあとは、規約ファイルを送る観点が走らない
        assert!(run_review_checked(&data, repo_s, "conventions", "mock", None).unwrap_err().contains("まだ確認していない"));
        // 登録していないリポジトリは、確認の記録にも触れさせない
        let other = demo_repo("conventions-revoke-unregistered");
        let other_s = other.to_str().unwrap();
        assert!(repo_trust_revoke_conventions_checked(&data, other_s).is_err());
        assert!(repo_trust_confirm_conventions_checked(&data, other_s, "x").is_err());
        let _ = std::fs::remove_dir_all(&repo);
        let _ = std::fs::remove_dir_all(&other);
        let _ = std::fs::remove_dir_all(&data);
    }

    #[test]
    fn repo_branches_returns_the_current_branch_only_for_registered_repos() {
        let repo = demo_repo("branches");
        let repo_s = repo.to_str().unwrap();
        let data = std::env::temp_dir().join(format!("mrcr-branches-data-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&data);
        repos::add(&data, repo_s, None).unwrap();
        let other = demo_repo("branches-unregistered");
        let other_s = other.to_str().unwrap().to_string();
        let out = repo_branches_checked(&data, &[repo_s.to_string(), other_s.clone(), "/nonexistent-mrcr-dir/x".to_string()]);
        assert!(out[repo_s].is_some(), "登録済みは、いまのブランチ名が出る");
        assert_eq!(out[&other_s], None, "登録されていない場所は、読まない");
        assert_eq!(out["/nonexistent-mrcr-dir/x"], None);
        let _ = std::fs::remove_dir_all(&data);
    }

    #[test]
    fn list_bases_offers_the_last_review_only_after_a_review() {
        let repo = demo_repo("last-review");
        let repo_s = repo.to_str().unwrap();
        let data = std::env::temp_dir().join(format!("mrcr-last-data-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&data);
        repos::add(&data, repo_s, None).unwrap();
        let last_of = |o: Vec<snapshot::BaseOption>| o.into_iter().find(|b| b.last.is_some());
        assert!(last_of(list_bases_checked(&data, repo_s).unwrap()).is_none(), "レビューをする前は、出さない");

        let rec = run_review_checked(&data, repo_s, "security", "mock", None).unwrap();
        assert!(rec.error.is_none());
        let first = last_of(list_bases_checked(&data, repo_s).unwrap()).expect("レビューのあとに出る");
        assert_eq!(first.value, rec.snapshot.head, "値は、前回のレビュー時点の HEAD のハッシュ");
        assert_eq!(first.last.as_ref().unwrap().covered, ["security"]);

        // コミットを 1 つ進めても、続きの起点は、前回の HEAD のまま
        std::fs::write(repo.join("later.txt"), "x\n").unwrap();
        git(&repo, &["add", "."]);
        git(&repo, &["commit", "-q", "-m", "later"]);
        let later = last_of(list_bases_checked(&data, repo_s).unwrap()).expect("コミットを進めても出る");
        assert_eq!(later.value, rec.snapshot.head);
        let _ = std::fs::remove_dir_all(&repo);
        let _ = std::fs::remove_dir_all(&data);
    }

    #[test]
    fn repo_status_tells_missing_not_git_ok_and_a_subdirectory_apart() {
        let base = std::env::temp_dir().join(format!("mrcr-repostatus-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();
        let missing = base.join("gone");
        assert_eq!(repo_status_of(missing.to_str().unwrap()).state, "missing");
        let plain = base.join("plain");
        std::fs::create_dir_all(&plain).unwrap();
        assert_eq!(repo_status_of(plain.to_str().unwrap()).state, "not_git");
        let repo = base.join("repo");
        std::fs::create_dir_all(repo.join("sub")).unwrap();
        git(&repo, &["init", "-q", "-b", "main"]);
        let ok = repo_status_of(repo.to_str().unwrap());
        assert_eq!((ok.state, ok.root), ("ok", None));
        // 末尾の `/` があっても、同じリポジトリ
        assert_eq!(repo_status_of(&format!("{}/", repo.display())).root, None);
        // サブディレクトリを登録したときは、根を知らせる
        let sub = repo_status_of(repo.join("sub").to_str().unwrap());
        assert_eq!(sub.state, "ok");
        assert!(sub.root.is_some_and(|r| std::fs::canonicalize(r).unwrap() == std::fs::canonicalize(&repo).unwrap()));
        let _ = std::fs::remove_dir_all(&base);
    }

    fn demo_repo(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("mrcr-e2e-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        git(&dir, &["init", "-q", "-b", "main"]);
        std::fs::write(dir.join("db.js"), "export function find(id) {\n  return null;\n}\n").unwrap();
        git(&dir, &["add", "."]);
        git(&dir, &["commit", "-q", "-m", "init"]);
        std::fs::write(dir.join("db.js"), "export function find(id) {\n  return db.query(\"SELECT * FROM u WHERE id=\" + id);\n}\n").unwrap();
        std::fs::write(dir.join("new.js"), "untracked\n").unwrap();
        dir
    }

    #[test]
    fn a_tool_recipe_is_refused_with_the_reason_and_never_falls_through_to_an_llm() {
        // リンターを外したので、tool 型の観点を作る経路は無い。ガードの関数に、tool 型の観点を直接渡して確かめる
        let tool = Recipe { id: "t".into(), title: "外部の検査".into(), source: "builtin".into(), prompt: String::new(), kind: recipe::Kind::Tool, needs_related: false, needs_spec: false, opt_in: false };
        let e = refuse_tool_recipe(&tool).unwrap_err();
        assert!(e.contains("外部の検査") && e.contains("LLM を使わない観点ですが、この版には実行できるものがありません"), "{e}");
        let llm = Recipe { kind: recipe::Kind::Llm, ..tool.clone() };
        assert!(refuse_tool_recipe(&llm).is_ok(), "LLM の観点は、止めない");
        // 組み込みの観点は、すべて LLM 型（止められる観点が、紛れ込んでいない）
        assert!(recipe::list_with_lang(None, "ja").iter().all(|r| r.kind == recipe::Kind::Llm));
    }

    #[test]
    fn the_recipe_list_comes_back_with_the_right_recipes_and_warnings_for_every_input() {
        let data = std::env::temp_dir().join(format!("mrcr-e2e-recipelist-data-{}", std::process::id()));
        let builtin = recipe::list_with_lang(None, "ja");
        assert!(!builtin.is_empty());

        // 1. リポジトリ未選択
        let none = recipe_list_with_lang(&data, None, "ja");
        assert_eq!(none.recipes.len(), builtin.len(), "組み込みの観点だけ");
        assert!(none.warnings.is_empty(), "{:?}", none.warnings);

        // 2. リポジトリあり
        let repo = demo_repo("recipelist");
        let with_repo = recipe_list_with_lang(&data, repo.to_str(), "ja");
        assert!(with_repo.recipes.len() >= builtin.len());
        assert!(with_repo.recipes.iter().all(|r| r.kind == recipe::Kind::Llm), "LLM を使わない観点は、一覧に出ない");
        assert!(with_repo.warnings.is_empty(), "{:?}", with_repo.warnings);

        // 3. 言語の指定が不正: 警告を 1 件出して、日本語の一覧に戻る
        let bad = recipe_list_with_lang(&data, None, "zz");
        assert_eq!(bad.warnings.len(), 1, "{:?}", bad.warnings);
        assert_eq!(bad.recipes.len(), builtin.len());

        // 4. 画面へ返す JSON に、linter の欄は無い（リンターを外した）
        let json = serde_json::to_value(&none).unwrap();
        assert!(json.get("lint").is_none(), "{json}");
        let _ = std::fs::remove_dir_all(&repo);
    }

    #[test]
    fn end_to_end_with_mock_records_snapshot_exclusions_and_verification() {
        let repo = demo_repo("mock");
        let data = std::env::temp_dir().join(format!("mrcr-e2e-data-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&data);

        let rec = run_review_blocking(&data, repo.to_str().unwrap(), "security", "mock").unwrap();
        // 追跡済みの変更と、未追跡の新規ファイルの両方が対象になる
        let paths: Vec<&str> = rec.snapshot.files.iter().map(|f| f.path.as_str()).collect();
        assert_eq!(paths, vec!["db.js", "new.js"]);
        assert!(rec.snapshot.excluded.is_empty());
        assert!(rec.prompt.contains("SELECT * FROM u WHERE id="));
        assert!(rec.prompt.contains("+untracked"), "未追跡ファイルの内容が追加行として入っている");
        assert!(rec.prompt.contains("## 出力形式"));
        assert_eq!(rec.findings.len(), 2);
        assert!(rec.findings[0].verified);
        assert!(!rec.findings[1].verified);
        assert!(rec.error.is_none() && rec.parse_error.is_none());

        // 履歴に残り、読み戻せる
        let all = store::load_all(&data);
        assert_eq!(all.len(), 1);
        assert_eq!(all[0].id, rec.id);
        assert_eq!(ReviewSummary::from(&all[0]).verified, 1);

        // 同じ作業ツリーなら、固定した差分のハッシュは同じ
        let again = run_review_blocking(&data, repo.to_str().unwrap(), "security", "mock").unwrap();
        assert_eq!(again.snapshot.diff_hash, rec.snapshot.diff_hash);
        assert_eq!(store::load_all(&data).len(), 2);

        let _ = std::fs::remove_dir_all(&repo);
        let _ = std::fs::remove_dir_all(&data);
    }

    #[test]
    fn triage_flows_into_the_handoff_text_and_survives_reload() {
        let repo = demo_repo("triage");
        let data = std::env::temp_dir().join(format!("mrcr-e2e-triage-data-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&data);
        let rec = run_review_blocking(&data, repo.to_str().unwrap(), "security", "mock").unwrap();
        assert_eq!(rec.findings.len(), 2);

        // 初期仕分け設定（デフォルト）により、medium と high は最初から「対応」になる
        assert_eq!(view(&data, rec.clone()).triage, vec!["fix", "fix"]);
        let t = triage::get(&data, &rec.id, 2);
        assert!(!triage::handoff_text(&rec, &t, "MrCodeReview").is_empty(), "初期仕分けで対応になっているため、handoff_text に入る");

        // 2 つ目（根拠不一致）を「待ち」に変更
        triage::set(&data, &rec.id, 1, "wait", 2).unwrap();

        // 読み戻しても残る（別の呼び出しで取り直す）
        let reloaded = find_review(&data, &rec.id).unwrap();
        let t = triage::get(&data, &reloaded.id, reloaded.findings.len());
        assert_eq!(t, vec!["fix", "wait"]);
        let text = triage::handoff_text(&reloaded, &t, "MrCodeReview");
        assert!(text.contains("## 直す"));
        // 行番号は、モデルの申告（モックは 1）ではなく、引用が見つかった行から求める
        let line = reloaded.findings[0].line.expect("追加行で一致した指摘は、行番号を持つ");
        assert!(text.contains(&format!("場所: {}:{}", reloaded.findings[0].file, line)));
        assert!(text.contains("## 今回は直さない"));
        assert!(text.contains("根拠不一致の見本"), "待ちの見出しが入る");
        assert!(!text.contains("引用: eval(request.body.code)"), "待ちの中身は依頼に入れない");

        let _ = std::fs::remove_dir_all(&repo);
        let _ = std::fs::remove_dir_all(&data);
    }

    fn recipes_dir_with(files: &[&str]) -> std::path::PathBuf {
        let n = SEQ.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let root = std::env::temp_dir().join(format!("mrcr-gui-recipes-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let dir = root.join(".mrcodereview").join("recipes");
        std::fs::create_dir_all(&dir).unwrap();
        for f in files {
            std::fs::write(dir.join(f), "# t\n").unwrap();
        }
        root
    }
    static SEQ: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

    #[test]
    fn recipe_file_path_accepts_only_md_files_directly_inside_the_recipes_dir() {
        let root = recipes_dir_with(&["mine.md", "notes.txt"]);
        std::fs::write(root.join("outside.md"), "x").unwrap();
        assert!(recipe_file_path(&root, "mine.md").unwrap().ends_with("mine.md"));
        for bad in ["", ".", "..", "../outside.md", "a/b.md", "a\\b.md", "notes.txt", "nothing.md", "mine.MD", "mine.md\0"] {
            assert!(recipe_file_path(&root, bad).is_err(), "{bad:?}");
        }
        // 置き場の外を指すシンボリックリンクは断る
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(root.join("outside.md"), root.join(".mrcodereview/recipes/link.md")).unwrap();
            assert!(recipe_file_path(&root, "link.md").is_err());
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn opener_args_put_dash_r_first_only_when_revealing() {
        let p = Path::new("/r/.mrcodereview/recipes/a.md");
        assert_eq!(opener_args(p, false), vec![std::ffi::OsString::from("/r/.mrcodereview/recipes/a.md")]);
        assert_eq!(opener_args(p, true), vec![std::ffi::OsString::from("-R"), std::ffi::OsString::from("/r/.mrcodereview/recipes/a.md")]);
    }

    #[cfg(unix)]
    #[test]
    fn run_opener_maps_the_exit_status_and_a_missing_program_to_a_reason() {
        let p = Path::new("/x/a.md");
        assert_eq!(run_opener("true", p, true), Ok(()));
        assert_eq!(run_opener("true", p, false), Ok(()));
        let e = run_opener("false", p, false).unwrap_err();
        assert!(e.contains("開けませんでした") && e.contains("false") && e.contains("終了コード 1"), "{e}");
        let e = run_opener("mrcr-no-such-opener-xyz", p, true).unwrap_err();
        assert!(e.contains("開けませんでした"), "{e}");
    }

    #[test]
    fn open_recipe_file_refuses_a_bad_file_name_before_running_anything() {
        let root = recipes_dir_with(&["a.md"]);
        let r = root.to_string_lossy().into_owned();
        // git のリポジトリでないフォルダは、リポジトリとして開けない
        let e = open_recipe_file_checked(r.clone(), "a.md".into(), false).unwrap_err();
        assert!(e.contains("リポジトリを開けません"), "{e}");
        let _ = std::fs::remove_dir_all(&root);
    }

    fn git_init(dir: &Path) {
        let ok = std::process::Command::new("git").args(["init", "-q"]).arg(dir).status().unwrap().success();
        assert!(ok);
    }

    #[test]
    fn recipe_check_report_has_the_cli_json_shape_and_is_empty_without_a_repo() {
        let none = recipe_check_report_checked(None, None).unwrap();
        assert_eq!((none["checked"].as_u64(), none["recipes"].as_array().map(|a| a.len())), (Some(0), Some(0)));
        let nonrepo = recipe_check_report_checked(Some("/definitely/not/a/repo/mrcr-xyz".into()), None).unwrap();
        assert_eq!(nonrepo["checked"].as_u64(), Some(0));
    }

    #[test]
    fn recipe_check_report_for_a_real_repo_lists_the_recipes_with_their_problems() {
        let root = recipes_dir_with(&["good.md"]);
        std::fs::write(root.join(".mrcodereview/recipes/good.md"), "# 良い\n本文\n`high` `medium` `low`\n").unwrap();
        std::fs::write(root.join(".mrcodereview/recipes/empty.md"), "").unwrap();
        git_init(&root);
        let v = recipe_check_report_checked(Some(root.to_string_lossy().into_owned()), Some("en".into())).unwrap();
        assert_eq!((v["checked"].as_u64(), v["errors"].as_u64(), v["warnings"].as_u64()), (Some(2), Some(1), Some(0)));
        let r = v["recipes"].as_array().unwrap();
        assert_eq!((r[0]["id"].as_str(), r[0]["file"].as_str()), (Some("empty"), Some("empty.md")));
        assert_eq!((r[0]["issues"][0]["level"].as_str(), r[0]["issues"][0]["code"].as_str()), (Some("error"), Some("empty_body")));
        assert_eq!(r[0]["issues"][0]["message"], "The body is empty", "言語は、引数のとおり");
        assert_eq!(r[1]["id"], "good");
        assert_eq!(r[1]["issues"].as_array().unwrap().len(), 0);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[cfg(unix)]
    #[test]
    fn recipe_check_report_returns_the_reason_as_an_error_when_the_folder_cannot_be_read() {
        use std::os::unix::fs::PermissionsExt;
        let root = recipes_dir_with(&["a.md"]);
        git_init(&root);
        let dir = root.join(".mrcodereview/recipes");
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o000)).unwrap();
        let readable_anyway = std::fs::read_dir(&dir).is_ok();
        let r = recipe_check_report_checked(Some(root.to_string_lossy().into_owned()), None);
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
        if !readable_anyway {
            let e = r.unwrap_err();
            assert!(e.contains("観点の置き場を読めません"), "{e}");
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn recipe_list_with_lang_returns_english_recipes_when_en() {
        let data = std::env::temp_dir().join(format!("mrcr-recipe-lang-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&data);
        let list = recipe_list_with_lang(&data, None, "en");
        assert_eq!(list.recipes[0].title, "Latent Bugs");
        assert_eq!(list.recipes[1].title, "Error Handling");
        assert_eq!(list.recipes[2].title, "Security");
        assert_eq!(list.recipes[3].title, "Performance");
        assert_eq!(list.recipes[4].title, "Missing Tests");
        assert_eq!(list.recipes[5].title, "Cross-file Inconsistencies");
        assert!(list.warnings.is_empty());

        let invalid = recipe_list_with_lang(&data, None, "fr");
        assert!(invalid.warnings.iter().any(|w| w.contains("不正な言語指定: fr")));
        let _ = std::fs::remove_dir_all(&data);
    }

    #[test]
    fn run_review_uses_english_prompt_and_recipe_when_language_is_en() {
        let repo = demo_repo("lang-en");
        let data = std::env::temp_dir().join(format!("mrcr-e2e-lang-en-data-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&data);
        std::fs::create_dir_all(&data).unwrap();
        std::fs::write(settings::path(&data), r#"{"language": "en"}"#).unwrap();

        let rec = run_review_blocking(&data, repo.to_str().unwrap(), "security", "mock").unwrap();
        assert_eq!(rec.recipe.title, "Security");
        assert!(rec.prompt.contains("## Output Format"), "英語の出力形式セクションが入る:\n{}", rec.prompt);
        assert!(rec.prompt.contains("## Diff"), "英語の差分セクションが入る:\n{}", rec.prompt);
        assert!(!rec.prompt.contains("## 出力形式"), "日本語の出力形式セクションは入らない:\n{}", rec.prompt);

        // language="auto" のとき、フロントエンドから渡された lang ("en" / "ja") に従う
        std::fs::write(settings::path(&data), r#"{"language": "auto"}"#).unwrap();
        let rec_auto_en = run_review_with_base_and_lang(&data, repo.to_str().unwrap(), "security", "mock", None, Some("en"), None).unwrap();
        assert_eq!(rec_auto_en.recipe.title, "Security");
        assert!(rec_auto_en.prompt.contains("## Output Format"));
        let rec_auto_ja = run_review_with_base_and_lang(&data, repo.to_str().unwrap(), "security", "mock", None, Some("ja"), None).unwrap();
        assert_eq!(rec_auto_ja.recipe.title, "セキュリティ");
        assert!(rec_auto_ja.prompt.contains("## 出力形式"));

        // 未知の言語値（"fr"）は黙って "ja" に落とさずエラーを返す
        let bad_lang = run_review_with_base_and_lang(&data, repo.to_str().unwrap(), "security", "mock", None, Some("fr"), None);
        assert!(bad_lang.is_err());
        assert!(bad_lang.unwrap_err().contains("不正な言語指定: fr"));

        let _ = std::fs::remove_dir_all(&repo);
        let _ = std::fs::remove_dir_all(&data);
    }

    #[test]
    fn rerun_inherits_wait_and_dismiss_and_reports_the_finding_as_persisting() {
        let repo = demo_repo("carry1");
        let data = std::env::temp_dir().join(format!("mrcr-e2e-carry1-data-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&data);
        let r1 = run_review_blocking(&data, repo.to_str().unwrap(), "security", "mock").unwrap();
        assert!(r1.carries.iter().all(Option::is_none) && r1.fates.is_empty(), "初回は引き継ぐものが無い");
        triage::set(&data, &r1.id, 0, "wait", 2).unwrap();
        triage::set(&data, &r1.id, 1, "dismiss", 2).unwrap();

        // 何も変えずに押し直す
        let r2 = run_review_blocking(&data, repo.to_str().unwrap(), "security", "mock").unwrap();
        assert_ne!(r1.id, r2.id);
        assert_eq!(view(&data, r2.clone()).triage, vec!["wait", "dismiss"]);
        assert!(r2.carries.iter().all(|c| c.as_ref().is_some_and(|c| c.exact && c.from_review == r1.id)));
        // 前回の指摘は、仕分けを問わず全件が対象。どちらも今回も指摘された
        assert!(r1.previous.is_none(), "初回は前回が無い");
        assert_eq!(r2.previous, Some(store::PreviousRef { id: r1.id.clone(), created_at: r1.created_at, findings: 2, seq: Some(1) }));
        assert_eq!(r2.fates.len(), 2);
        assert_eq!((r2.fates[0].from_index, r2.fates[0].fate.as_str(), r2.fates[0].state_before.as_str()), (0, "persists", "wait"));
        assert_eq!((r2.fates[1].from_index, r2.fates[1].fate.as_str(), r2.fates[1].state_before.as_str()), (1, "persists", "dismiss"));

        // 3 回目は、2 回目から引き継ぐ（仕分けが途切れない）
        let r3 = run_review_blocking(&data, repo.to_str().unwrap(), "security", "mock").unwrap();
        assert_eq!(view(&data, r3).triage, vec!["wait", "dismiss"]);

        // 別のリポジトリのレビューには引き継がない（初期仕分けで fix になる）
        let other = demo_repo("carry1-other");
        let r4 = run_review_blocking(&data, other.to_str().unwrap(), "security", "mock").unwrap();
        assert_eq!(view(&data, r4).triage, vec!["fix", "fix"]);

        let _ = std::fs::remove_dir_all(&repo);
        let _ = std::fs::remove_dir_all(&other);
        let _ = std::fs::remove_dir_all(&data);
    }

    #[test]
    fn fixing_the_code_makes_the_finding_gone_and_leaves_it_unclassified() {
        let repo = demo_repo("carry2");
        let data = std::env::temp_dir().join(format!("mrcr-e2e-carry2-data-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&data);
        let r1 = run_review_blocking(&data, repo.to_str().unwrap(), "security", "mock").unwrap();
        triage::set(&data, &r1.id, 0, "fix", 2).unwrap();
        triage::set(&data, &r1.id, 1, "dismiss", 2).unwrap();

        // 指摘された行を直す（パラメータ化）
        std::fs::write(
            repo.join("db.js"),
            "export function find(id) {\n  return db.query(\"SELECT * FROM u WHERE id=?\", [id]);\n}\n",
        )
        .unwrap();
        let r2 = run_review_blocking(&data, repo.to_str().unwrap(), "security", "mock").unwrap();

        // 直した行は、別の指摘（初期仕分けで対応）として出る。「対応」はほぼ一致では引き継がない。
        // 無視にした架空の指摘は、そのまま引き継ぐ
        assert_eq!(view(&data, r2.clone()).triage, vec!["fix", "dismiss"]);
        // 前回「対応」にした指摘は、引用の行がファイルから消えた＝解消
        assert_eq!(r2.fates.len(), 2);
        assert_eq!((r2.fates[0].from_index, r2.fates[0].fate.as_str()), (0, "gone"));
        assert_eq!((r2.fates[1].from_index, r2.fates[1].fate.as_str(), r2.fates[1].state_before.as_str()), (1, "persists", "dismiss"));

        let _ = std::fs::remove_dir_all(&repo);
        let _ = std::fs::remove_dir_all(&data);
    }

    #[test]
    fn committing_unfixed_code_is_not_mistaken_for_a_fix() {
        let repo = demo_repo("carry3");
        let data = std::env::temp_dir().join(format!("mrcr-e2e-carry3-data-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&data);
        let r1 = run_review_blocking(&data, repo.to_str().unwrap(), "security", "mock").unwrap();
        assert!(r1.snapshot.files.iter().any(|f| f.path == "db.js"));
        triage::set(&data, &r1.id, 0, "fix", 2).unwrap();

        // 直さずにコミットする → db.js は差分から消える。別のファイルだけ変更が残る。
        git(&repo, &["add", "."]);
        git(&repo, &["commit", "-q", "-m", "wip"]);
        std::fs::write(repo.join("new.js"), "untracked\nmore\n").unwrap();
        let r2 = run_review_blocking(&data, repo.to_str().unwrap(), "security", "mock").unwrap();
        assert!(r2.snapshot.files.iter().all(|f| f.path != "db.js"), "db.js はもう差分に出ない");

        // 差分から消えただけで「解消」とは言わない。ファイルには引用の行がまだある。
        assert_eq!(r2.fates.len(), 2, "前回の指摘は、仕分けを問わず全件が対象");
        assert_eq!(r2.fates[0].fate, "not_reraised");
        // 初期仕分けで対応だった架空の指摘は、引用が差分に無かった（根拠不一致の見本）。引用の行が、もともと無いので、「消えた」とは言わない（不明）
        assert_eq!((r2.fates[1].from_index, r2.fates[1].fate.as_str(), r2.fates[1].state_before.as_str()), (1, "unknown", "fix"));

        let _ = std::fs::remove_dir_all(&repo);
        let _ = std::fs::remove_dir_all(&data);
    }

    #[test]
    fn a_clean_repo_can_be_reviewed_from_an_earlier_commit_and_the_record_says_which() {
        let dir = std::env::temp_dir().join(format!("mrcr-e2e-base-clean-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        git(&dir, &["init", "-q", "-b", "main"]);
        std::fs::write(dir.join("a.js"), "export const A = 1;\n").unwrap();
        git(&dir, &["add", "."]);
        git(&dir, &["commit", "-q", "-m", "最初"]);
        std::fs::write(dir.join("a.js"), "export const A = 1;\nexport function f(x) { return x / 0; }\n").unwrap();
        git(&dir, &["commit", "-q", "-am", "f を足す"]);
        let data = std::env::temp_dir().join(format!("mrcr-e2e-base-clean-data-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&data);
        let root = dir.to_str().unwrap();

        // 未コミットの変更が無い（これまでは、ここで行き止まり）
        let none = run_review_with_base(&data, root, "bugs", "mock", None).unwrap_err();
        assert!(none.contains("送る差分がありません"), "{none}");
        // 直近のコミットを比較元にすれば、そのコミットを見られる
        let rec = run_review_with_base(&data, root, "bugs", "mock", Some("HEAD~1")).unwrap();
        assert!(rec.error.is_none() && rec.parse_error.is_none(), "{:?} {:?}", rec.error, rec.parse_error);
        assert_eq!(rec.snapshot.files.iter().map(|f| f.path.as_str()).collect::<Vec<_>>(), ["a.js"]);
        assert_eq!((rec.snapshot.base.spec.as_str(), rec.snapshot.base.subject.as_str()), ("HEAD~1", "最初"), "比較元を記録に残す");
        assert_eq!(rec.snapshot.base.hash.len(), 40);
        assert!(rec.prompt.contains("+export function f(x)"), "送った差分は、そのコミットの変更");
        assert!(rec.findings.iter().any(|f| f.verified), "引用は、差分の行そのもの");
        // 取り出し直しても、比較元が残っている
        let back = store::get(&data, &rec.id).unwrap();
        assert_eq!(back.snapshot.base, rec.snapshot.base);
        // 使えない比較元は、レビューを始める前に、理由つきで断る（記録は残らない）
        let n = store::load_all(&data).len();
        let bad = run_review_with_base(&data, root, "bugs", "mock", Some("--output=/tmp/x")).unwrap_err();
        assert!(bad.contains("比較元"), "{bad}");
        assert_eq!(store::load_all(&data).len(), n);
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_dir_all(&data);
    }

    #[test]
    fn report_output_paths_must_be_absolute_with_the_right_extension_in_an_existing_folder() {
        let dir = std::env::temp_dir().join(format!("mrcr-e2e-outpath-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let ok = dir.join("記録.md");
        assert_eq!(check_output_path(ok.to_str().unwrap(), "md").unwrap(), ok);
        assert_eq!(check_output_path(dir.join("a.XLSX").to_str().unwrap(), "xlsx").unwrap(), dir.join("a.XLSX"), "拡張子は、大文字小文字を問わない");
        for (path, ext, why) in [
            ("relative/out.md", "md", "絶対パス"),
            ("out.md", "md", "絶対パス"),
            (dir.join("out.txt").to_str().unwrap(), "md", "拡張子"),
            (dir.join("out").to_str().unwrap(), "md", "拡張子"),
            (dir.join("no-such-dir/out.md").to_str().unwrap(), "md", "フォルダが見つかりません"),
        ] {
            let e = check_output_path(path, ext).unwrap_err();
            assert!(e.contains(why), "{path}: {e}");
        }
        std::fs::create_dir_all(dir.join("folder.md")).unwrap();
        assert!(check_output_path(dir.join("folder.md").to_str().unwrap(), "md").unwrap_err().contains("フォルダです"));
        let o = report_options(report::Options { repo: Some("  ".into()), ..report::Options::default() });
        assert!(o.repo.is_none(), "空のリポジトリは、すべて");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn current_diff_shows_what_changed_since_the_review_against_the_same_fixed_base() {
        let repo = demo_repo("current-diff");
        let data = std::env::temp_dir().join(format!("mrcr-e2e-current-diff-data-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&data);
        let rec = run_review_blocking(&data, repo.to_str().unwrap(), "security", "mock").unwrap();

        // 何も変えていなければ、レビューした時点と同じ
        let same = current_diff_in(&data, &rec.id).unwrap();
        assert!(same.same_as_review, "変えていない: 識別子が同じ");
        assert_eq!(same.diff_hash, rec.snapshot.diff_hash);
        assert!(same.diff_text.contains("db.query"));

        // エージェントが直したように、ファイルを変える
        std::fs::write(repo.join("db.js"), "export function find(id) {\n  return db.query(\"SELECT * FROM u WHERE id=?\", [id]);\n}\n").unwrap();
        let after = current_diff_in(&data, &rec.id).unwrap();
        assert!(!after.same_as_review);
        assert_ne!(after.diff_hash, rec.snapshot.diff_hash);
        assert!(after.diff_text.contains("WHERE id=?") && !after.diff_text.contains("\"SELECT * FROM u WHERE id=\" + id"), "直したあとの行が出て、直す前の行は出ない");

        // あいだにコミットしても、比較元は、レビューのときのコミットに固定されている（基準が動かない）
        git(&repo, &["add", "-A"]);
        git(&repo, &["commit", "-q", "-m", "fix"]);
        let committed = current_diff_in(&data, &rec.id).unwrap();
        assert!(committed.diff_text.contains("WHERE id=?"), "コミットしたあとも、レビュー時点からの変更が見える");
        assert_ne!(committed.head, rec.snapshot.head, "HEAD は進んだ");
        assert!(current_diff_in(&data, "nope").unwrap_err().contains("見つからない"));
        let _ = std::fs::remove_dir_all(&data);
    }

    #[test]
    fn findings_the_agent_reported_as_done_are_left_out_of_what_is_handed_over_again() {
        let repo = demo_repo("handoff-done");
        let data = std::env::temp_dir().join(format!("mrcr-e2e-handoff-done-data-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&data);
        let rec = run_review_blocking(&data, repo.to_str().unwrap(), "security", "mock").unwrap();
        let n = rec.findings.len();
        assert!(n >= 1);
        triage::set_with(&data, &rec.id, 0, "fix", n, 1000, None).unwrap();
        let before = triage::handoff_text(&rec, &handoff_triage(&data, &rec.id, n), "MrCodeReview");
        assert!(before.contains(&triage::finding_tag(&rec.id, 0)), "申告の前は、渡す対象");

        let rep = |verdict: &str| agent_report::AgentReport { verdict: verdict.into(), text: "x".into(), reported_at: 5, source: "s".into() };
        // 「対応しなかった」の申告は、まだ判断が残っているので、渡す対象のまま
        agent_report::save(&data, &rec.id, &[(0, rep(agent_report::SKIPPED))]).unwrap();
        assert_eq!(handoff_triage(&data, &rec.id, n)[0], "fix");
        // 「対応した」の申告が付いたら、外す（文面にも、「今回は直さない」にも、出ない）
        agent_report::save(&data, &rec.id, &[(0, rep(agent_report::DID))]).unwrap();
        let t = handoff_triage(&data, &rec.id, n);
        assert_eq!(t[0], "done");
        assert!(!triage::handoff_text(&rec, &t, "MrCodeReview").contains(&triage::finding_tag(&rec.id, 0)));
        assert!(handoff::write(&rec, &t, Some(0), "MrCodeReview").unwrap_err().contains("「対応」にした指摘だけ"), "渡し済みの指摘は、1 件だけでも、渡せない");
        // 使う人の仕分けは、書き換えない
        assert_eq!(triage::get(&data, &rec.id, n)[0], "fix");
        let _ = std::fs::remove_dir_all(&data);
    }

    #[test]
    fn findings_marked_done_by_hand_are_left_out_of_what_is_handed_over_again() {
        let repo = demo_repo("handoff-marked");
        let data = std::env::temp_dir().join(format!("mrcr-e2e-handoff-marked-data-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&data);
        let rec = run_review_blocking(&data, repo.to_str().unwrap(), "security", "mock").unwrap();
        let n = rec.findings.len();
        assert!(n >= 1);
        triage::set_with(&data, &rec.id, 0, "fix", n, 1000, None).unwrap();
        assert_eq!(handoff_triage(&data, &rec.id, n)[0], "fix", "対応済みにする前は、渡す対象");
        notes::set_done(&data, &rec.id, 0, n, true, 2000, Some("abc")).unwrap();
        let t = handoff_triage(&data, &rec.id, n);
        assert_eq!(t[0], "done", "手で対応済みにしたものは、また渡さない（エージェントの申告と同じ）");
        assert!(!triage::handoff_text(&rec, &t, "MrCodeReview").contains(&triage::finding_tag(&rec.id, 0)));
        // 使う人の仕分けは、書き換えない
        assert_eq!(triage::get(&data, &rec.id, n)[0], "fix");
        // 対応済みを戻すと、また渡す対象
        notes::set_done(&data, &rec.id, 0, n, false, 3000, None).unwrap();
        assert_eq!(handoff_triage(&data, &rec.id, n)[0], "fix");
        let _ = std::fs::remove_dir_all(&data);
    }

    #[test]
    fn the_report_lines_in_the_handoff_text_name_the_review_and_an_agent_copying_them_back_is_read() {
        let repo = demo_repo("report-roundtrip");
        let data = std::env::temp_dir().join(format!("mrcr-e2e-roundtrip-data-{}", std::process::id()));
        let projects = std::env::temp_dir().join(format!("mrcr-e2e-roundtrip-logs-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&data);
        let _ = std::fs::remove_dir_all(&projects);
        let rec = run_review_blocking(&data, repo.to_str().unwrap(), "security", "mock").unwrap();
        let n = rec.findings.len();
        assert!(n >= 1);
        for i in 0..n {
            triage::set_with(&data, &rec.id, i, "fix", n, 1000, None).unwrap();
        }
        let text = triage::handoff_text(&rec, &handoff_triage(&data, &rec.id, n), "MrCodeReview");
        // 依頼の末尾の、報告の行: 識別子のあとに、観点の名前
        let label = triage::review_label(&rec.recipe.title);
        assert!(!label.is_empty());
        let lines: Vec<&str> = text.lines().filter(|l| l.starts_with("mrcr:") && l.contains("<何をしたか>")).collect();
        assert_eq!(lines.len(), n);
        assert!(lines.iter().all(|l| l.contains(&label)), "{lines:?}");
        // エージェントが、行を写して、「対応した: <何をしたか>」のところだけを埋める（ひな形の後半は、消す）
        let reply: String = lines
            .iter()
            .enumerate()
            .map(|(i, l)| format!("{}\n", l.replace("<何をしたか> ／ 対応しなかった: <理由>", &format!("{} 番を直した", i + 1))))
            .collect();
        let log = serde_json::json!({
            "type": "assistant", "timestamp": "2099-01-01T00:00:00.000Z",
            "message": { "role": "assistant", "content": [{ "type": "text", "text": format!("直しました。\n{reply}") }] }
        });
        std::fs::create_dir_all(projects.join("-proj")).unwrap();
        std::fs::write(projects.join("-proj").join("sess.jsonl"), format!("{log}\n")).unwrap();
        let here = agent_report::Sources { claude: projects.clone(), agy: projects.join("no-agy"), copilot: projects.join("no-copilot") };
        let got = fetch_agent_reports_in(&data, &here, &rec.id, true).unwrap();
        assert_eq!((got.found, got.updated), (n, n), "観点の名前つきの行を、全部読める");
        let v = serde_json::to_value(view(&data, find_review(&data, &rec.id).unwrap())).unwrap();
        for i in 0..n {
            assert_eq!(v["agent_reports"][i]["verdict"], "did");
            assert_eq!(v["agent_reports"][i]["text"], format!("{} 番を直した", i + 1), "観点の名前は、本文に混ざらない");
        }
        let _ = std::fs::remove_dir_all(&data);
        let _ = std::fs::remove_dir_all(&projects);
    }

    #[test]
    fn fetching_agent_reports_needs_consent_first_then_imports_only_matching_replies_and_shows_them_in_the_view() {
        let repo = demo_repo("agent-fetch");
        let data = std::env::temp_dir().join(format!("mrcr-e2e-agent-fetch-data-{}", std::process::id()));
        let projects = std::env::temp_dir().join(format!("mrcr-e2e-agent-fetch-logs-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&data);
        let _ = std::fs::remove_dir_all(&projects);
        let rec = run_review_blocking(&data, repo.to_str().unwrap(), "security", "mock").unwrap();
        let n = rec.findings.len();
        assert!(n >= 1);
        let reply = serde_json::json!({
            "type": "assistant", "timestamp": "2099-01-01T00:00:00.000Z",
            "message": { "role": "assistant", "content": [{ "type": "text", "text": format!("直しました。\n{} 対応した: 境界を直した\n", triage::finding_tag(&rec.id, 0)) }] }
        });
        let here = agent_report::Sources { claude: projects.clone(), agy: projects.join("no-agy"), copilot: projects.join("no-copilot") };
        let nowhere = agent_report::Sources { claude: projects.join("no-such"), agy: projects.join("no-agy"), copilot: projects.join("no-copilot") };
        std::fs::create_dir_all(projects.join("-proj")).unwrap();
        std::fs::write(projects.join("-proj").join("sess.jsonl"), format!("{reply}\n")).unwrap();

        // 許可がないうちは、ログに触らない（ログの置き場所が、存在しなくても、エラーにならない）
        let none = fetch_agent_reports_in(&data, &nowhere, &rec.id, false).unwrap();
        assert!(none.needs_consent && none.found == 0 && none.files_scanned == 0 && none.agent_reports.iter().all(Option::is_none));
        assert!(view(&data, find_review(&data, &rec.id).unwrap()).agent_reports.iter().all(Option::is_none));

        // 許可して読む。許可は、覚える（2 回目は、許可なしで読める）
        let got = fetch_agent_reports_in(&data, &here, &rec.id, true).unwrap();
        assert!(!got.needs_consent);
        assert_eq!((got.found, got.updated, got.files_with_tag), (1, 1, 1));
        let again = fetch_agent_reports_in(&data, &here, &rec.id, false).unwrap();
        assert!(!again.needs_consent);
        assert_eq!((again.found, again.updated), (1, 0), "同じ内容なら、保存し直さない");

        let v = serde_json::to_value(view(&data, find_review(&data, &rec.id).unwrap())).unwrap();
        assert_eq!(v["agent_reports"][0]["verdict"], "did");
        assert_eq!(v["agent_reports"][0]["text"], "境界を直した");
        assert_eq!(v["agent_reports"][0]["source"], "sess");
        if n > 1 {
            assert!(v["agent_reports"][1].is_null(), "報告の無い指摘は、null（記録なし）");
        }

        // 見つからないレビュー、ログの置き場所が無いときは、エラー（黙って空にしない）
        assert!(fetch_agent_reports_in(&data, &here, "nope", true).unwrap_err().contains("見つかりません"));
        assert!(fetch_agent_reports_in(&data, &nowhere, &rec.id, false).unwrap_err().contains("会話の記録の置き場所を開けません"));
        let _ = std::fs::remove_dir_all(&data);
        let _ = std::fs::remove_dir_all(&projects);
    }

    #[test]
    fn the_review_view_keeps_run_notes_and_per_finding_records_apart() {
        let repo = demo_repo("view-shape");
        let data = std::env::temp_dir().join(format!("mrcr-e2e-view-shape-data-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&data);
        let rec = run_review_blocking(&data, repo.to_str().unwrap(), "security", "mock").unwrap();
        let n = rec.findings.len();
        assert!(n >= 1);
        triage::set_with(&data, &rec.id, 0, "fix", n, 1000, Some("abc1234")).unwrap();
        notes::set_memo(&data, &rec.id, 0, n, "境界を直した", 2000).unwrap();
        notes::set_done(&data, &rec.id, 0, n, true, 3000, Some("def5678")).unwrap();
        let v = serde_json::to_value(view(&data, find_review(&data, &rec.id).unwrap())).unwrap();
        assert!(v["notes"].as_array().is_some_and(|a| a.iter().all(|x| x.is_string())), "notes は、実行メモ（文字列の配列）のまま: {}", v["notes"]);
        let fnotes = v["finding_notes"].as_array().expect("finding_notes");
        assert_eq!(fnotes.len(), n, "指摘と同じ数");
        assert_eq!(
            (fnotes[0]["memo"].as_str(), fnotes[0]["done_at"].as_u64(), fnotes[0]["done_head"].as_str(), fnotes[0]["triage_at"].as_u64(), fnotes[0]["triage_source"].as_str()),
            (Some("境界を直した"), Some(3000), Some("def5678"), Some(1000), Some("user"))
        );
        assert_eq!(v["triage"][0], "fix");
        assert!(fnotes.get(1).is_none_or(|x| x["triage_source"] == "initial" && x["memo"] == ""), "初期仕分けされた指摘は、メモが空で source が initial");
        let _ = std::fs::remove_dir_all(&repo);
        let _ = std::fs::remove_dir_all(&data);
    }

    #[test]
    fn history_is_limited_to_the_selected_repo_even_when_a_subdirectory_is_given() {
        let (a, b) = (demo_repo("hist-a"), demo_repo("hist-b"));
        let data = std::env::temp_dir().join(format!("mrcr-e2e-hist-data-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&data);
        run_review_blocking(&data, a.to_str().unwrap(), "security", "mock").unwrap();
        run_review_blocking(&data, a.to_str().unwrap(), "bugs", "mock").unwrap();
        run_review_blocking(&data, b.to_str().unwrap(), "security", "mock").unwrap();
        let titles = |repo: Option<&str>| store::summaries_in(&data, history_repo(repo).as_deref(), 50).into_iter().map(|s| s.recipe_title).collect::<Vec<_>>();
        assert_eq!(titles(a.to_str()).len(), 2, "A の履歴は 2 件");
        assert_eq!(titles(b.to_str()).len(), 1, "B の履歴は 1 件");
        // サブディレクトリを選んでも、リポジトリの根の履歴になる
        std::fs::create_dir_all(a.join("sub")).unwrap();
        assert_eq!(titles(a.join("sub").to_str()).len(), 2);
        assert_eq!(history_repo(a.join("sub").to_str()).unwrap(), snapshot::toplevel(a.to_str().unwrap()).unwrap());
        // 選んでいないときは、すべて。git のリポジトリでないパスは、何も一致しない
        assert_eq!(titles(None).len(), 3);
        assert_eq!(titles(Some("  ")).len(), 3);
        assert!(titles(Some("/definitely/not/a/repo")).is_empty());
        let _ = std::fs::remove_dir_all(&a);
        let _ = std::fs::remove_dir_all(&b);
        let _ = std::fs::remove_dir_all(&data);
    }

    #[test]
    fn settings_change_what_is_sent_and_each_review_records_the_settings_it_used() {
        let repo = demo_repo("settings");
        let data = std::env::temp_dir().join(format!("mrcr-e2e-settings-data-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&data);
        let root = repo.to_str().unwrap();

        // 設定ファイルが無ければ、推奨値で動き、その推奨値が記録に残る
        let r1 = run_review_blocking(&data, root, "security", "mock").unwrap();
        assert_eq!(r1.settings.as_ref().unwrap()["max_file_bytes"], 60_000);
        assert_eq!(r1.settings.as_ref().unwrap()["carry_window"], 30);
        assert_eq!(r1.snapshot.files.len(), 2);

        // 「送らないファイル名」を変えると、その差分が送られなくなり、設定の値も記録に残る
        std::fs::write(settings::path(&data), r#"{"ignored_lockfiles": ["db.js"], "history_limit": 20}"#).unwrap();
        let r2 = run_review_blocking(&data, root, "security", "mock").unwrap();
        let sent: Vec<&str> = r2.snapshot.files.iter().map(|f| f.path.as_str()).collect();
        assert_eq!(sent, vec!["new.js"]);
        assert!(r2.snapshot.excluded.iter().any(|e| e.path == "db.js"));
        assert_eq!(r2.settings.as_ref().unwrap()["ignored_lockfiles"], serde_json::json!(["db.js"]));
        assert_eq!(r2.settings.as_ref().unwrap()["max_file_bytes"], 60_000, "書かなかった項目は推奨値");

        // 上限を下げると、大きな差分が送られなくなる
        std::fs::write(settings::path(&data), r#"{"max_file_bytes": 1000, "max_total_bytes": 1000}"#).unwrap();
        std::fs::write(repo.join("new.js"), "x\n".repeat(2000)).unwrap();
        let r3 = run_review_blocking(&data, root, "security", "mock").unwrap();
        assert!(r3.snapshot.excluded.iter().any(|e| e.path == "new.js" && e.reason.contains("1 ファイルの上限を超えた（")), "{:?}", r3.snapshot.excluded);
        assert_eq!(r3.snapshot.files.len(), 1, "db.js だけが残る");

        // 履歴の一覧の件数も、設定に従う（20 件。ここでは 3 件なので全部）
        assert_eq!(store::summaries(&data, settings::load(&data).unwrap().history_limit).len(), 3);

        let _ = std::fs::remove_dir_all(&repo);
        let _ = std::fs::remove_dir_all(&data);
    }

    #[test]
    fn repo_settings_override_user_settings_and_are_recorded() {
        let repo = demo_repo("repo-settings");
        let data = std::env::temp_dir().join(format!("mrcr-e2e-repo-settings-data-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&data);
        std::fs::create_dir_all(&data).unwrap();
        let root = repo.to_str().unwrap();
        // 個人の設定: db.js を送らない。リポジトリ側: それを、new.js に変える
        std::fs::write(settings::path(&data), r#"{"ignored_lockfiles": ["db.js"], "history_limit": 40}"#).unwrap();
        std::fs::create_dir_all(repo.join(".mrcodereview")).unwrap();
        std::fs::write(settings::repo_path(&repo), r#"{"ignored_lockfiles": ["new.js"], "carry_window": 7}"#).unwrap();

        let rec = run_review_blocking(&data, root, "security", "mock").unwrap();
        let sent: Vec<&str> = rec.snapshot.files.iter().map(|f| f.path.as_str()).collect();
        assert!(sent.contains(&"db.js") && !sent.contains(&"new.js"), "リポジトリ側の設定が優先: {sent:?}");
        let s = rec.settings.as_ref().unwrap();
        assert_eq!((s["carry_window"].as_u64(), s["history_limit"].as_u64()), (Some(7), Some(40)), "個人の設定は、リポジトリに無い項目で生きる");
        assert_eq!(rec.repo_overrides, vec!["ignored_lockfiles", "carry_window"], "どれがリポジトリ側かを記録する");
        assert!(rec.notes[0].contains(".mrcodereview/settings.json") && rec.notes[0].contains("ignored_lockfiles、carry_window"), "{:?}", rec.notes);

        // リポジトリ側の設定が無ければ、個人の設定のまま
        std::fs::remove_file(settings::repo_path(&repo)).unwrap();
        let rec2 = run_review_blocking(&data, root, "security", "mock").unwrap();
        assert!(rec2.repo_overrides.is_empty() && !rec2.snapshot.files.iter().any(|f| f.path == "db.js"));
        assert!(rec2.notes.iter().all(|n| !n.contains("このリポジトリの設定")), "{:?}", rec2.notes);

        // 設定画面に出す、リポジトリ側の状態
        std::fs::write(settings::repo_path(&repo), r#"{"carry_window": 7}"#).unwrap();
        let v = repo_settings_view(&data, Some(root));
        assert_eq!(v.keys, vec!["carry_window"]);
        assert!(v.path.as_deref().unwrap().ends_with(".mrcodereview/settings.json") && v.error.is_none());
        std::fs::write(settings::repo_path(&repo), r#"{"llm_timeout_secs": 60}"#).unwrap();
        assert!(repo_settings_view(&data, Some(root)).error.unwrap().contains("変えられません"));
        assert!(repo_settings_view(&data, None).path.is_none());
        let _ = std::fs::remove_dir_all(&repo);
        let _ = std::fs::remove_dir_all(&data);
    }

    #[test]
    fn a_repo_setting_that_only_the_user_may_change_stops_the_review_with_the_reason() {
        let repo = demo_repo("repo-settings-bad");
        let data = std::env::temp_dir().join(format!("mrcr-e2e-repo-settings-bad-data-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&data);
        std::fs::create_dir_all(repo.join(".mrcodereview")).unwrap();
        std::fs::write(settings::repo_path(&repo), r#"{"llm_timeout_secs": 5000}"#).unwrap();
        let err = run_review_blocking(&data, repo.to_str().unwrap(), "security", "mock").unwrap_err();
        assert!(err.contains("llm_timeout_secs") && err.contains("変えられません"), "{err}");
        assert!(store::load_all(&data).is_empty(), "止めたレビューは履歴に残さない");
        let _ = std::fs::remove_dir_all(&repo);
        let _ = std::fs::remove_dir_all(&data);
    }

    #[test]
    fn a_broken_settings_file_stops_the_review_with_the_reason_instead_of_falling_back() {
        let repo = demo_repo("settings-bad");
        let data = std::env::temp_dir().join(format!("mrcr-e2e-settings-bad-data-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&data);
        std::fs::create_dir_all(&data).unwrap();
        for (text, key) in [(r#"{"carry_window": 0}"#, "carry_window"), (r#"{"max_file_byts": 5}"#, "max_file_byts"), ("{broken", "settings.json")] {
            std::fs::write(settings::path(&data), text).unwrap();
            let err = run_review_blocking(&data, repo.to_str().unwrap(), "security", "mock").unwrap_err();
            assert!(err.contains(key), "{err}");
        }
        assert!(store::load_all(&data).is_empty(), "止めたレビューは履歴に残さない");
        let _ = std::fs::remove_dir_all(&repo);
        let _ = std::fs::remove_dir_all(&data);
    }

    /// 実際に claude -p を呼んで、レシピが、仕込んだ問題を指摘できるかを見る（サブスクを消費する）。
    /// 架空のコードを、一時ディレクトリの git リポジトリに作って送る。通常は走らせない。

    /// `files` は、（ファイル名, コミット済みの内容, 変更後の内容）。

    /// 実物の agy（自分のサブスクを使う）。架空のコードだけを送る。`cargo test live_agy_bugs -- --ignored --nocapture`

    /// `cargo test live_claude_bugs -- --ignored --nocapture`

    /// `cargo test live_claude_errors -- --ignored --nocapture`

    /// `cargo test live_claude_performance -- --ignored --nocapture`

    /// `cargo test live_claude_tests -- --ignored --nocapture`

    /// 関数の引数を変えたが、呼び出し元（差分に出ない）は古いまま、というリポジトリ。
    fn mismatch_repo(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("mrcr-e2e-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        git(&dir, &["init", "-q", "-b", "main"]);
        std::fs::write(dir.join("lib.js"), "export function computeArea(width, height) {\n  return width * height;\n}\n").unwrap();
        std::fs::write(dir.join("main.js"), "import { computeArea } from './lib.js';\n\nconst a = computeArea(2, 3);\nconsole.log(a);\n").unwrap();
        git(&dir, &["add", "."]);
        git(&dir, &["commit", "-q", "-m", "init"]);
        std::fs::write(dir.join("lib.js"), "export function computeArea(size) {\n  return size * size;\n}\n").unwrap();
        dir
    }

    #[test]
    fn the_consistency_recipe_sends_callers_outside_the_diff_and_records_them() {
        let repo = mismatch_repo("consistency");
        let data = std::env::temp_dir().join(format!("mrcr-e2e-consistency-data-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&data);
        let root = repo.to_str().unwrap();

        let rec = run_review_blocking(&data, root, "consistency", "mock").unwrap();
        // 関連コード（呼び出し元）が、差分の前に入っている
        let related_at = rec.prompt.find("## 関連するコード").expect("関連コードの節がある");
        let diff_at = rec.prompt.rfind("\n## 差分\n\n```diff\n").unwrap();
        assert!(related_at < diff_at, "差分は最後");
        assert!(rec.prompt.contains("const a = computeArea(2, 3);") && rec.prompt.contains("`main.js`"), "{}", rec.prompt);
        assert!(rec.prompt.ends_with("```\n") && rec.prompt.contains("+  return size * size;"));
        // 記録に、何を送ったかが残る
        let r = rec.related.as_ref().expect("記録に関連コードが残る");
        assert!(r.snippets.iter().any(|s| s.file == "main.js" && s.name == "computeArea"));
        assert_eq!(r.names.iter().find(|n| n.name == "computeArea").unwrap().status, "sent");
        // 差分タブが読む差分は、これまでどおり取り出せる
        assert_eq!(rec.snapshot.files.len(), 1);

        // 関連コードを使わない観点には、添えない
        let plain = run_review_blocking(&data, root, "bugs", "mock").unwrap();
        assert!(plain.related.is_none() && !plain.prompt.contains("## 関連するコード"));

        // 設定で、前後の行数を 0 にすると、使用箇所の 1 行だけになる
        std::fs::write(settings::path(&data), r#"{"related_context_lines": 0}"#).unwrap();
        let tight = run_review_blocking(&data, root, "consistency", "mock").unwrap();
        let s = tight.related.as_ref().unwrap().snippets.iter().find(|s| s.file == "main.js" && s.start == 3).expect("3 行目だけ");
        assert_eq!((s.start, s.end), (3, 3));
        assert_eq!(tight.settings.as_ref().unwrap()["related_context_lines"], 0, "使った設定が記録に残る");
        let _ = std::fs::remove_dir_all(&repo);
        let _ = std::fs::remove_dir_all(&data);
    }

    #[test]
    fn no_changes_is_an_error_not_an_empty_review() {
        let repo = demo_repo("clean");
        git(&repo, &["checkout", "-q", "--", "."]);
        std::fs::remove_file(repo.join("new.js")).unwrap(); // 未追跡も対象なので、これも消して「変更なし」にする
        let data = std::env::temp_dir().join(format!("mrcr-e2e-data2-{}", std::process::id()));
        let err = run_review_blocking(&data, repo.to_str().unwrap(), "security", "mock").unwrap_err();
        assert!(err.contains("送る差分がありません"));
        assert!(store::load_all(&data).is_empty(), "送っていない実行は履歴に残さない");
        let _ = std::fs::remove_dir_all(&repo);
        let _ = std::fs::remove_dir_all(&data);
    }

    #[test]
    fn not_a_git_repo_is_reported() {
        let dir = std::env::temp_dir().join(format!("mrcr-e2e-nogit-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let err = snapshot::take(dir.to_str().unwrap()).err().unwrap();
        assert!(err.message(i18n::Lang::Ja).contains("git のリポジトリではありません"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_find_repo_icon_returns_data_url_when_file_exists() {
        let dir = std::env::temp_dir().join(format!("mrcr-test-icon-{}", std::process::id()));
        let icon_dir = dir.join("src-tauri").join("icons");
        std::fs::create_dir_all(&icon_dir).unwrap();
        std::fs::write(icon_dir.join("32x32.png"), b"fakepngdata").unwrap();

        let res = find_repo_icon(dir.to_str().unwrap().to_string());
        assert!(res.is_some());
        let url = res.unwrap();
        assert!(url.starts_with("data:image/png;base64,"));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_find_repo_icon_finds_svg_in_art_and_prefers_png() {
        let dir = std::env::temp_dir().join(format!("mrcr-test-icon-svg-{}", std::process::id()));
        let art = dir.join("art");
        std::fs::create_dir_all(&art).unwrap();
        std::fs::write(art.join("icon.svg"), b"<svg xmlns=\"http://www.w3.org/2000/svg\"/>").unwrap();
        let url = find_repo_icon(dir.to_str().unwrap().to_string()).unwrap();
        assert!(url.starts_with("data:image/svg+xml;base64,"));

        // PNG があれば、PNG を先に使う
        std::fs::write(art.join("icon.png"), b"fakepngdata").unwrap();
        let url = find_repo_icon(dir.to_str().unwrap().to_string()).unwrap();
        assert!(url.starts_with("data:image/png;base64,"));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn test_find_repo_icon_prefers_dev_icon_for_dev_repo() {
        let root = std::env::temp_dir().join(format!("mrcr-test-icon-root-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let normal = b"<svg id=\"normal\"/>";
        let dev = b"<svg id=\"dev\"/>";
        let expect = |b: &[u8]| format!("data:image/svg+xml;base64,{}", to_base64(b));
        let make = |parent: &str, name: &str| {
            let d = root.join(parent).join(name);
            let art = d.join("art");
            std::fs::create_dir_all(&art).unwrap();
            std::fs::write(art.join("icon.svg"), normal).unwrap();
            std::fs::write(art.join("icon-dev.svg"), dev).unwrap();
            d
        };

        // 最後のフォルダ名に dev が含まれる場合は、icon-dev.svg を優先（中身まで比べる）
        let d = make("plain", "MyApp-dev");
        assert_eq!(find_repo_icon(d.to_str().unwrap().to_string()).unwrap(), expect(dev));

        // パスのどこにも dev が無い場合は、icon-dev.svg があっても通常のアイコン
        let d = make("plain", "MyApp");
        assert_eq!(find_repo_icon(d.to_str().unwrap().to_string()).unwrap(), expect(normal));

        // 途中のフォルダにだけ dev が含まれる場合は、通常のアイコン
        let d = make("dev", "MyApp");
        assert_eq!(find_repo_icon(d.to_str().unwrap().to_string()).unwrap(), expect(normal));

        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn spec_requires_spec_param_and_existing_recipe_works_without_spec() {
        let repo = demo_repo("spec_req");
        let data = std::env::temp_dir().join(format!("mrcr-e2e-spec-req-data-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&data);
        repos::add(&data, repo.to_str().unwrap(), None).unwrap();

        // 1. spec観点を設計書なしで実行するとErrになる
        let err = run_review_with_base_and_lang(&data, repo.to_str().unwrap(), "spec", "mock", None, Some("ja"), None).unwrap_err();
        assert!(err.contains("基準の文書（設計書・仕様書）が必要です"), "{err}");

        // 2. 既存観点（security）は設計書なしでOkになり、プロンプトに <!-- spec --> の残骸がない
        let rec = run_review_with_base_and_lang(&data, repo.to_str().unwrap(), "security", "mock", None, Some("ja"), None).unwrap();
        assert_eq!(rec.recipe.id, "security");
        assert!(!rec.prompt.contains("<!-- spec -->"));
        assert!(rec.spec.is_none());

        let _ = std::fs::remove_dir_all(&repo);
        let _ = std::fs::remove_dir_all(&data);
    }

    #[test]
    fn spec_review_supports_both_import_and_paste_with_exact_quote_verification() {
        let repo = std::env::temp_dir().join(format!("mrcr-e2e-spec-app-{}", std::process::id()));
        let data = std::env::temp_dir().join(format!("mrcr-e2e-spec-app-data-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&repo);
        let _ = std::fs::remove_dir_all(&data);
        std::fs::create_dir_all(&repo).unwrap();
        git(&repo, &["init", "-q", "-b", "main"]);
        git(&repo, &["config", "user.name", "Test"]);
        git(&repo, &["config", "user.email", "test@example.com"]);
        repos::add(&data, repo.to_str().unwrap(), None).unwrap();

        let docs = repo.join("docs");
        std::fs::create_dir_all(&docs).unwrap();
        let spec_file = docs.join("auth_spec.md");
        std::fs::write(
            &spec_file,
            "# 認証システム仕様書\n\n## 認証トークン\nセッション有効期限は15分とする。\n自動延長は不可。\n\n## 権限管理\n管理者のみアクセス可能。\n",
        )
        .unwrap();

        let src = repo.join("src");
        std::fs::create_dir_all(&src).unwrap();
        let code = src.join("main.rs");
        std::fs::write(&code, "fn main() {}\n").unwrap();
        git(&repo, &["add", "."]);
        git(&repo, &["commit", "-m", "init"]);
        std::fs::write(&code, "fn main() {\n    let timeout_hours = 24;\n}\n").unwrap();

        // 1. ファイル指定
        let param_file = SpecParam {
            source_type: "file".into(),
            file_path: Some("docs/auth_spec.md".into()),
            section: Some("認証トークン".into()),
            paste_text: None,
        };
        let rec = run_review_with_base_and_lang(
            &data,
            repo.to_str().unwrap(),
            "spec",
            "mock",
            None,
            Some("ja"),
            Some(&param_file),
        )
        .unwrap();
        assert_eq!(rec.recipe.id, "spec");
        assert!(rec.prompt.contains("docs/auth_spec.md # 認証トークン"));
        assert!(rec.prompt.contains("セッション有効期限は15分とする。"));
        assert!(!rec.prompt.contains("## 権限管理"));
        assert!(rec.spec.is_some());

        // 2. 貼り付け指定
        let param_paste = SpecParam {
            source_type: "paste".into(),
            file_path: None,
            section: None,
            paste_text: Some("要件メモ: ログイン試行回数は5回まで。".into()),
        };
        let rec_paste = run_review_with_base_and_lang(
            &data,
            repo.to_str().unwrap(),
            "spec",
            "mock",
            None,
            Some("ja"),
            Some(&param_paste),
        )
        .unwrap();
        assert!(rec_paste.prompt.contains("ログイン試行回数は5回まで。"));
        assert!(rec_paste.spec.is_some());

        let _ = std::fs::remove_dir_all(&repo);
        let _ = std::fs::remove_dir_all(&data);
    }

    fn spec_file(path: &str, section: Option<&str>) -> SpecParam {
        SpecParam { source_type: "file".into(), file_path: Some(path.into()), section: section.map(Into::into), paste_text: None }
    }

    fn spec_paste(text: &str) -> SpecParam {
        SpecParam { source_type: "paste".into(), file_path: None, section: None, paste_text: Some(text.into()) }
    }

    /// 設計書を置いたリポジトリ（設計書はコミット済み。未コミットだと、新規ファイルとして差分に入り、プロンプトに全文が出る）
    fn repo_with_specs(tag: &str) -> (PathBuf, PathBuf) {
        let repo = demo_repo(tag);
        let data = std::env::temp_dir().join(format!("mrcr-{tag}-data-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&data);
        repos::add(&data, repo.to_str().unwrap(), None).unwrap();
        std::fs::create_dir_all(repo.join("docs")).unwrap();
        std::fs::write(repo.join("docs/req.md"), "# 要件\n要件の本文GG1\n").unwrap();
        std::fs::write(repo.join("docs/design.md"), "# 設計\n## 認証\n認証の本文GG2\n## 決済\n決済の本文GG3\n").unwrap();
        git(&repo, &["add", "docs"]);
        git(&repo, &["commit", "-q", "-m", "docs"]);
        (repo, data)
    }

    #[test]
    fn several_specs_from_the_screen_all_reach_the_prompt_the_record_and_the_notes() {
        let (repo, data) = repo_with_specs("gui-multi-spec");
        let repo_s = repo.to_str().unwrap();
        let specs = [spec_file("docs/design.md", Some("認証")), spec_file("docs/req.md", None), spec_paste("貼り付けのメモGG4")];
        let rec = run_review_with_specs(&data, repo_s, "spec", "mock", None, Some("ja"), &specs).unwrap();
        let names: Vec<&str> = rec.specs.iter().map(|c| c.display_name.as_str()).collect();
        assert_eq!(names.len(), 3);
        assert_eq!(&names[..2], ["docs/design.md # 認証", "docs/req.md"], "指定した順");
        assert!(names[2].starts_with("貼り付けた要件"), "{names:?}");
        assert_eq!(rec.spec.as_ref().map(|c| c.display_name.as_str()), Some("docs/design.md # 認証"), "spec には先頭の 1 件も入る");
        assert!(rec.prompt.contains("認証の本文GG2") && rec.prompt.contains("要件の本文GG1") && rec.prompt.contains("貼り付けのメモGG4"));
        assert!(!rec.prompt.contains("決済の本文GG3"), "節の指定は、ファイルごとに効く");
        assert_eq!(rec.notes.iter().filter(|n| n.starts_with("基準の文書:")).count(), 3, "実行メモにも、3 件とも出る");
        // 引用の照合は、全部の文書に対して行われ、一致した文書が出典になる（模擬は、各文書の最初の行と、どの文書にも無い引用を返す）
        let quoted: Vec<(Option<&str>, Option<bool>)> = rec.findings.iter().filter(|f| f.spec_quote.is_some()).map(|f| (f.spec_source.as_deref(), f.spec_verified)).collect();
        assert_eq!(quoted.len(), 4, "設計書 3 件の引用 ＋ どの設計書にも無い引用 1 件: {quoted:?}");
        assert_eq!(quoted[0], (Some("docs/design.md # 認証"), Some(true)));
        assert_eq!(quoted[1], (Some("docs/req.md"), Some(true)), "2 件目の文書も、照合から漏れない");
        assert_eq!(quoted[2].1, Some(true));
        assert!(quoted[2].0.is_some_and(|n| n.starts_with("貼り付けた要件")), "3 件目（貼り付け）も出典になる: {quoted:?}");
        assert_eq!(quoted[3], (None, Some(false)), "どの文書にも無い引用は、不一致で、出典なし");
        let _ = std::fs::remove_dir_all(&repo);
        let _ = std::fs::remove_dir_all(&data);
    }

    fn spec_folder_param(path: &str, section: Option<&str>) -> SpecParam {
        SpecParam { source_type: "folder".into(), file_path: Some(path.into()), section: section.map(Into::into), paste_text: None }
    }

    /// 設計書フォルダの試験用の道具立て: 架空のリポジトリ・データ置き場・設計書フォルダ（`MyDocs`）。終わると、全部消す。
    struct FolderFx {
        repo: PathBuf,
        data: PathBuf,
        /// 登録する設計書フォルダ（正規化した絶対パス）
        docs: PathBuf,
    }

    impl FolderFx {
        /// `registered` なら、設計書フォルダを登録した状態にする。
        fn new(tag: &str, registered: bool) -> FolderFx {
            let (repo, data) = repo_with_specs(&format!("gui-folder-{tag}"));
            let docs = std::env::temp_dir().join(format!("mrcr-gui-folder-docs-{tag}-{}", std::process::id())).join("MyDocs");
            let _ = std::fs::remove_dir_all(docs.parent().unwrap());
            std::fs::create_dir_all(docs.join("sub")).unwrap();
            std::fs::write(docs.join("sub/ext.md"), "# 外\n外の本文GF1\n## 節\n節の本文GF2\n").unwrap();
            std::fs::write(docs.join("other.md"), "別の本文GF3").unwrap();
            let docs = docs.canonicalize().unwrap();
            if registered {
                spec_folder::add(&data, &docs).unwrap();
            }
            FolderFx { repo, data, docs }
        }

        /// 設計書フォルダの中のファイルの絶対パス
        fn abs(&self, rel: &str) -> String {
            self.docs.join(rel).display().to_string()
        }

        /// 設計書フォルダの設計書の指定（絶対パス）
        fn sp(&self, rel: &str, section: Option<&str>) -> SpecParam {
            spec_folder_param(&self.abs(rel), section)
        }

        fn run(&self, specs: &[SpecParam]) -> Result<ReviewRecord, String> {
            run_review_with_specs(&self.data, self.repo.to_str().unwrap(), "spec", "mock", None, Some("ja"), specs)
        }

        fn records(&self) -> usize {
            store::load_all(&self.data).len()
        }
    }

    impl Drop for FolderFx {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(self.docs.parent().unwrap());
            let _ = std::fs::remove_dir_all(&self.repo);
            let _ = std::fs::remove_dir_all(&self.data);
        }
    }

    #[test]
    fn a_spec_from_the_design_folder_reaches_the_prompt_and_the_record_named_by_its_folder() {
        let fx = FolderFx::new("reach", true);
        let infos = spec_folder_infos(&fx.data).unwrap();
        assert_eq!(infos.len(), 1);
        assert!(infos[0].error.is_none());
        assert_eq!(infos[0].folder, fx.docs.display().to_string());
        // リポジトリ内の設計書と、フォルダの設計書を混ぜて送れる（指定した順。節も効く）
        let rec = fx.run(&[spec_file("docs/req.md", None), fx.sp("sub/ext.md", Some("節"))]).unwrap();
        let names: Vec<&str> = rec.specs.iter().map(|c| c.display_name.as_str()).collect();
        assert_eq!(names, ["docs/req.md", "MyDocs/sub/ext.md # 節"]);
        assert!(rec.prompt.contains("節の本文GF2") && rec.prompt.contains("要件の本文GG1"));
        assert!(!rec.prompt.contains("外の本文GF1"), "節の指定は効く");
        // プレビューも、フォルダの設計書を読める
        let ctx = build_spec_context(&fx.repo, &[fx.docs.clone()], &fx.sp("other.md", None), spec::MAX_SPEC_CHARS).unwrap();
        assert_eq!(ctx.display_name, "MyDocs/other.md");
    }

    #[test]
    fn up_to_three_folders_can_be_registered_and_a_spec_in_any_of_them_is_readable() {
        let fx = FolderFx::new("three", true);
        let mk = |n: &str| {
            let d = fx.docs.parent().unwrap().join(n);
            std::fs::create_dir_all(&d).unwrap();
            std::fs::write(d.join("x.md"), format!("本文{n}")).unwrap();
            d
        };
        let (d2, d3, d4) = (mk("two"), mk("three"), mk("four"));
        assert_eq!(register_spec_folder(&fx.data, &d2).unwrap().len(), 2);
        assert_eq!(register_spec_folder(&fx.data, &d3).unwrap().len(), 3);
        let e = register_spec_folder(&fx.data, &d4).unwrap_err();
        assert!(e.contains("3 個まで登録できます"), "{e}");
        assert_eq!(spec_folder_infos(&fx.data).unwrap().len(), 3, "断ったときは、変わらない");
        let p2 = spec_folder_param(&d2.canonicalize().unwrap().join("x.md").display().to_string(), None);
        let p3 = spec_folder_param(&d3.canonicalize().unwrap().join("x.md").display().to_string(), None);
        let rec = fx.run(&[p2, p3, fx.sp("other.md", None)]).unwrap();
        assert!(rec.prompt.contains("本文two") && rec.prompt.contains("本文three") && rec.prompt.contains("別の本文GF3"));
        // 外すと、そのフォルダの設計書は、使えなくなる（登録は、リポジトリごとではないので、どのリポジトリでも同じ）
        let after = remove_spec_folder_for_test(&fx.data, &d2);
        assert_eq!(after.len(), 2);
        let e = fx.run(&[spec_folder_param(&d2.canonicalize().unwrap().join("x.md").display().to_string(), None)]).unwrap_err();
        assert!(e.contains("登録した設計書フォルダの、どれの中にもない"), "{e}");
    }

    fn remove_spec_folder_for_test(data: &Path, folder: &Path) -> Vec<SpecFolderInfo> {
        spec_folder::remove(data, folder).unwrap();
        spec_folder_infos(data).unwrap()
    }

    #[test]
    fn without_a_registered_folder_a_folder_spec_is_refused_with_the_reason_and_leaves_no_record() {
        let fx = FolderFx::new("unset", false);
        assert!(spec_folder_infos(&fx.data).unwrap().is_empty());
        let not_set = "設計書フォルダが設定されていません";
        assert!(fx.run(&[fx.sp("sub/ext.md", None)]).unwrap_err().contains(not_set));
        assert!(spec_folder_sections(&fx.data, &fx.abs("sub/ext.md")).unwrap_err().contains(not_set), "節の一覧も、未設定を理由つきで断る");
        // 同じ指定を重ねても、重複の判定に頼らず、未設定で断る
        assert!(fx.run(&[fx.sp("a.md", None), fx.sp("a.md", None)]).unwrap_err().contains(not_set));
        // リポジトリ内だけの指定は、フォルダ未登録でも、これまでどおり動く
        assert!(fx.run(&[spec_file("docs/req.md", None)]).is_ok());
        assert_eq!(fx.records(), 1, "断った分は、記録を増やさない");
    }

    #[test]
    fn a_folder_spec_with_an_empty_path_is_refused_before_the_llm_whether_or_not_a_folder_is_registered() {
        for registered in [false, true] {
            let fx = FolderFx::new(if registered { "empty-reg" } else { "empty-unreg" }, registered);
            let missing = tx().spec_path_missing;
            let none = SpecParam { source_type: "folder".into(), file_path: None, section: None, paste_text: None };
            for p in [none, spec_folder_param("", None), spec_folder_param("   ", None)] {
                let e = fx.run(&[spec_file("docs/req.md", None), p]).unwrap_err();
                assert_eq!(e, missing, "registered={registered}");
            }
            assert_eq!(fx.records(), 0, "registered={registered}: 断ったときは、記録を増やさない");
        }
    }

    #[test]
    fn registering_a_file_or_a_missing_path_fails_with_a_sentence_and_registers_nothing() {
        let fx = FolderFx::new("register-bad", false);
        let e = register_spec_folder(&fx.data, &fx.docs.join("other.md")).unwrap_err();
        assert!(e.contains("設計書フォルダがフォルダではありません"), "{e}");
        let e = register_spec_folder(&fx.data, &fx.docs.join("nope")).unwrap_err();
        assert!(e.contains("設計書フォルダを確かめられません"), "{e}");
        assert!(spec_folder_infos(&fx.data).unwrap().is_empty(), "断ったときは、登録しない");
        assert_eq!(register_spec_folder(&fx.data, &fx.docs).unwrap().len(), 1);
        // 同じフォルダをもう一度登録しても、増えない。ファイルを選び直そうとして失敗しても、前の登録は残る
        assert_eq!(register_spec_folder(&fx.data, &fx.docs).unwrap().len(), 1);
        assert!(register_spec_folder(&fx.data, &fx.docs.join("other.md")).is_err());
        assert_eq!(spec_folder_infos(&fx.data).unwrap().len(), 1);
    }

    #[test]
    fn the_same_folder_spec_written_differently_is_used_once_but_another_section_or_origin_is_kept() {
        let fx = FolderFx::new("dedupe", true);
        let n = |specs: &[SpecParam]| fx.run(specs).unwrap().specs.len();
        assert_eq!(n(&[fx.sp("other.md", None), spec_folder_param(&format!("{}/./other.md", fx.docs.display()), None)]), 1);
        // 節の有無が違えば、別。節が空白だけなら、節なしと同じ
        assert_eq!(n(&[fx.sp("sub/ext.md", None), fx.sp("sub/ext.md", Some("節"))]), 2);
        assert_eq!(n(&[fx.sp("sub/ext.md", None), fx.sp("sub/ext.md", Some("   "))]), 1);
        assert_eq!(n(&[fx.sp("sub/ext.md", Some("節")), fx.sp("sub/ext.md", Some(" 節 "))]), 1);
        // リポジトリ内の同じ名前の設計書とは、別のものとして残る
        std::fs::write(fx.docs.join("req.md"), "x").unwrap();
        assert_eq!(n(&[spec_file("docs/req.md", None), fx.sp("req.md", None)]), 2);
        // 別名（シンボリックリンク）で書いても、同じファイルは 1 件
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(fx.docs.join("other.md"), fx.docs.join("alias.md")).unwrap();
            assert_eq!(n(&[fx.sp("other.md", None), fx.sp("alias.md", None)]), 1);
        }
    }

    #[test]
    fn folder_specs_count_together_with_repo_specs_against_the_limit_and_a_refusal_adds_no_record() {
        let fx = FolderFx::new("limit", true);
        std::fs::write(fx.repo.join("docs/d1.md"), "d1").unwrap();
        std::fs::write(fx.docs.join("third.md"), "t").unwrap();
        let five = [spec_file("docs/req.md", None), spec_file("docs/design.md", None), spec_file("docs/d1.md", None), fx.sp("other.md", None), fx.sp("sub/ext.md", None)];
        assert_eq!(fx.run(&five).unwrap().specs.len(), 5, "ちょうど 5 件は通る");
        let before = fx.records();
        let six: Vec<SpecParam> = five.iter().cloned().chain([fx.sp("third.md", None)]).collect();
        let e = fx.run(&six).unwrap_err();
        assert!(e.contains("多すぎます"), "{e}");
        assert_eq!(fx.records(), before, "断ったときは、記録を増やさない");
    }

    #[test]
    fn a_bad_folder_spec_fails_the_whole_set_with_its_own_reason() {
        let fx = FolderFx::new("bad", true);
        std::fs::write(fx.docs.join("x.rs"), "x").unwrap();
        let outside = fx.docs.parent().unwrap().join("outside.md");
        std::fs::write(&outside, "外のファイル").unwrap();
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(&outside, fx.docs.join("link.md")).unwrap();
        }
        let outside_s = outside.display().to_string();
        let mut cases: Vec<(String, &str)> = vec![
            (outside_s, "登録した設計書フォルダの、どれの中にもないファイルです"),
            (format!("{}/../outside.md", fx.docs.display()), "登録した設計書フォルダの、どれの中にもないファイルです"),
            ("sub/ext.md".into(), "設計書フォルダの設計書は、絶対パスで指定してください"),
            (fx.abs("missing.md"), "登録した設計書フォルダの、どれの中にもないファイルです"),
            (fx.abs("x.rs"), "基準の文書は .md または .txt のみ対応しています"),
        ];
        #[cfg(unix)]
        {
            // 実パスに直してから調べるので、リンクで外へ出るファイルは、「登録したフォルダの中にない」で断られる
            cases.push((fx.abs("link.md"), "登録した設計書フォルダの、どれの中にもないファイルです"));
        }
        let before = fx.records();
        for (bad, sentence) in &cases {
            let e = fx.run(&[spec_file("docs/req.md", None), spec_folder_param(bad, None)]).unwrap_err();
            assert!(e == *sentence || e.starts_with(&format!("{sentence}:")), "{bad}: {e}");
        }
        assert_eq!(fx.records(), before, "1 件でも失敗したら、全体を失敗にし、記録を増やさない");
    }

    #[test]
    fn when_the_folder_disappears_the_state_reports_it_and_a_run_is_refused_without_the_spec() {
        let fx = FolderFx::new("gone", true);
        let spec_abs = fx.abs("other.md");
        std::fs::remove_dir_all(&fx.docs).unwrap();
        let gone = spec_folder_infos(&fx.data).unwrap();
        assert_eq!(gone.len(), 1, "登録は残る（外せるように、場所を見せる）: {gone:?}");
        assert!(gone[0].error.as_deref().is_some_and(|e| e.contains("設計書フォルダを読めません")), "{gone:?}");
        let e = fx.run(&[spec_folder_param(&spec_abs, None)]).unwrap_err();
        assert!(e.starts_with("設計書フォルダを読めません: "), "{e}");
        assert!(!e.contains("どれの中にもない"), "別の理由に変わっていない: {e}");
        assert_eq!(fx.records(), 0);
        // 登録は、フォルダが消えていても、外せる
        assert!(remove_spec_folder_for_test(&fx.data, &fx.docs).is_empty());
    }

    #[test]
    fn the_section_list_refuses_paths_outside_the_registered_folders_and_relative_paths() {
        let fx = FolderFx::new("sections-refuse", true);
        let outside = fx.docs.parent().unwrap().join("outside.md");
        std::fs::write(&outside, "# 外\n外の本文\n").unwrap();
        let e = spec_folder_sections(&fx.data, &outside.display().to_string()).unwrap_err();
        assert!(e.contains("登録した設計書フォルダの、どれの中にもないファイルです"), "{e}");
        let e = spec_folder_sections(&fx.data, "sub/ext.md").unwrap_err();
        assert!(e.contains("設計書フォルダの設計書は、絶対パスで指定してください"), "{e}");
        let e = spec_folder_sections(&fx.data, &format!("{}/../outside.md", fx.docs.display())).unwrap_err();
        assert!(e.contains("登録した設計書フォルダの、どれの中にもないファイルです"), "{e}");
        // 登録の中のファイルは、読める
        assert!(!spec_folder_sections(&fx.data, &fx.abs("sub/ext.md")).unwrap().is_empty());
    }

    #[test]
    fn a_folder_whose_name_only_starts_like_a_registered_one_is_not_inside_it() {
        let fx = FolderFx::new("prefix", true);
        let sibling = fx.docs.parent().unwrap().join("MyDocs-secret");
        std::fs::create_dir_all(&sibling).unwrap();
        std::fs::write(sibling.join("x.md"), "秘密").unwrap();
        let e = picked_spec_paths(&[fx.docs.clone()], &[sibling.join("x.md")]).unwrap_err();
        assert!(e.contains("登録した設計書フォルダの、どれの中にもない"), "{e}");
        let e = fx.run(&[spec_folder_param(&sibling.join("x.md").display().to_string(), None)]).unwrap_err();
        assert!(e.contains("登録した設計書フォルダの、どれの中にもない"), "{e}");
        assert_eq!(fx.records(), 0);
    }

    #[test]
    fn files_picked_in_the_dialog_must_be_inside_a_registered_folder_and_become_absolute_paths() {
        let fx = FolderFx::new("picked", true);
        // 複数・重複・下の階層。選んだ順の、絶対パス
        let got = picked_spec_paths(&[fx.docs.clone()], &[fx.docs.join("sub/ext.md"), fx.docs.join("other.md"), fx.docs.join("./sub/ext.md")]).unwrap();
        assert_eq!(got, vec![fx.abs("sub/ext.md"), fx.abs("other.md")]);
        // 選んだ結果は、そのまま、設計書として使える
        let rec = fx.run(&got.iter().map(|p| spec_folder_param(p, None)).collect::<Vec<_>>()).unwrap();
        assert_eq!(rec.specs.len(), 2);
        // 登録したフォルダの外のファイルは、1 件でもあれば、全体を断る
        let outside = fx.docs.parent().unwrap().join("outside.md");
        std::fs::write(&outside, "外").unwrap();
        let e = picked_spec_paths(&[fx.docs.clone()], &[fx.docs.join("other.md"), outside.clone()]).unwrap_err();
        assert!(e.contains("登録した設計書フォルダの、どれの中にもない"), "{e}");
        // 無いファイル・フォルダそのもの・.rs は断る
        assert!(picked_spec_paths(&[fx.docs.clone()], &[fx.docs.join("nope.md")]).is_err());
        assert!(picked_spec_paths(&[fx.docs.clone()], &[fx.docs.clone()]).is_err());
        std::fs::write(fx.docs.join("x.rs"), "x").unwrap();
        assert_eq!(picked_spec_paths(&[fx.docs.clone()], &[fx.docs.join("x.rs")]).unwrap_err(), "基準の文書は .md または .txt のみ対応しています");
        // 登録が 1 つも無いとき
        assert!(picked_spec_paths(&[], &[fx.docs.join("other.md")]).unwrap_err().contains("設計書フォルダが設定されていません"));
        // リンクで外へ出るファイルは断る
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(&outside, fx.docs.join("link.md")).unwrap();
            assert!(picked_spec_paths(&[fx.docs.clone()], &[fx.docs.join("link.md")]).is_err());
        }
    }

    #[test]
    fn a_broken_folder_setting_stops_only_runs_that_use_the_folder_and_names_the_file() {
        let fx = FolderFx::new("broken", false);
        std::fs::write(fx.data.join(spec_folder::FILE), "{ not json").unwrap();
        // 設計書フォルダを使わない実行は、巻き込まれない
        assert!(fx.run(&[spec_file("docs/req.md", None)]).is_ok());
        // 使う実行は、どの設定ファイルが原因かを含めて、断る
        let e = fx.run(&[fx.sp("other.md", None)]).unwrap_err();
        assert!(e.contains("設計書フォルダの設定") && e.contains(spec_folder::FILE) && e.contains("正しくありません"), "{e}");
        // プレビューも、同じ
        let p = fx.sp("other.md", None);
        assert!(registered_spec_folders_if_used(&fx.data, std::slice::from_ref(&p)).is_err());
        assert!(registered_spec_folders_if_used(&fx.data, &[spec_file("docs/req.md", None)]).unwrap().is_empty());
        // 画面の一覧は、未登録にせず、理由を返す
        assert!(spec_folder_infos(&fx.data).unwrap_err().contains(spec_folder::FILE));
    }

    #[test]
    fn the_screen_refuses_bad_spec_sets_before_calling_the_llm_and_merges_duplicates() {
        let (repo, data) = repo_with_specs("gui-bad-spec");
        let repo_s = repo.to_str().unwrap();
        let run = |specs: &[SpecParam]| run_review_with_specs(&data, repo_s, "spec", "mock", None, Some("ja"), specs);
        // 同じファイル・同じ節は 1 件。節が違えば別
        assert_eq!(run(&[spec_file("docs/req.md", None), spec_file("./docs/req.md", None)]).unwrap().specs.len(), 1);
        assert_eq!(run(&[spec_file("docs/design.md", Some("認証")), spec_file("docs/design.md", Some("決済"))]).unwrap().specs.len(), 2);
        let before = store::load_all(&data).len();
        // 1 件でも外を指す・存在しない・拡張子違いなら、全体が失敗（記録は増えない＝LLM を呼ばない）
        for (bad, why) in [("../outside.md", "リポジトリの外を指すパス"), ("docs/missing.md", "見つかりません"), ("db.js", ".md または .txt のみ対応")] {
            let e = run(&[spec_file("docs/req.md", None), spec_file(bad, None)]).unwrap_err();
            assert!(e.contains(why), "{bad}: 期待する理由「{why}」が無い: {e}");
        }
        // 貼り付けは 1 件まで
        assert!(run(&[spec_paste("a"), spec_paste("b")]).unwrap_err().contains("1 件まで"));
        // 6 件（別々）は断る。合計が上限を超えても断る（内訳つき）
        for i in 0..6 {
            std::fs::write(repo.join(format!("docs/f{i}.md")), "x").unwrap();
        }
        let six: Vec<SpecParam> = (0..6).map(|i| spec_file(&format!("docs/f{i}.md"), None)).collect();
        assert!(run(&six).unwrap_err().contains("多すぎます"));
        // 合計の上限の境界: ちょうど 30,000 文字は通り、30,001 文字は断られる（内訳つき）
        let half = "あ".repeat(15_000);
        std::fs::write(repo.join("docs/half.md"), &half).unwrap();
        assert!(run(&[spec_file("docs/half.md", None), spec_paste(&half)]).is_ok(), "合計がちょうど 30,000 文字なら通る");
        let e = run(&[spec_file("docs/half.md", None), spec_paste(&format!("{half}あ"))]).unwrap_err();
        assert!(e.contains("超えています") && e.contains("30001") && e.contains("docs/half.md"), "30,001 文字は断られ、合計と内訳が出る: {e}");
        assert_eq!(store::load_all(&data).len(), before + 1, "失敗したものは、記録に残らない（境界の成功の 1 件だけ増えた）");
        // 設計書の要る観点を、設計書なしで実行すると断る（今までどおり）
        assert!(run(&[]).unwrap_err().contains("基準の文書（設計書・仕様書）が必要です"));
        let _ = std::fs::remove_dir_all(&repo);
        let _ = std::fs::remove_dir_all(&data);
    }

    #[test]
    fn shell_quote_and_applescript_escape_test() {
        assert_eq!(shell_quote("normal"), "'normal'");
        assert_eq!(shell_quote("it's"), "'it'\\''s'");
        assert_eq!(shell_quote("a\\b"), "'a\\b'");
        assert_eq!(shell_quote("$(whoami)"), "'$(whoami)'");
        assert_eq!(shell_quote("`id`"), "'`id`'");

        assert_eq!(applescript_escape("normal"), "normal");
        assert_eq!(applescript_escape("hello \"world\""), "hello \\\"world\\\"");
        assert_eq!(applescript_escape("back\\slash"), "back\\\\slash");
        assert_eq!(applescript_escape("mixed \"and\" \\"), "mixed \\\"and\\\" \\\\");
    }

    #[test]
    fn parse_agent_def_test() {
        // 既定の短縮名
        let claude = parse_agent_def("claude").unwrap();
        assert_eq!(claude.id, "claude");
        assert_eq!(claude.name, "Claude Code");
        assert_eq!(claude.command, "claude");
        assert_eq!(claude.args, "");

        let agy = parse_agent_def("agy").unwrap();
        assert_eq!(agy.id, "agy");
        assert_eq!(agy.name, "Antigravity");
        assert_eq!(agy.command, "agy");
        assert_eq!(agy.args, "-i");

        let copilot = parse_agent_def("copilot").unwrap();
        assert_eq!(copilot.id, "copilot");
        assert_eq!(copilot.name, "GitHub Copilot");

        // カスタム記法: id:name:command:args
        let custom = parse_agent_def("my-agent : マイエージェント : custom-cli : --flag").unwrap();
        assert_eq!(custom.id, "my-agent");
        assert_eq!(custom.name, "マイエージェント");
        assert_eq!(custom.command, "custom-cli");
        assert_eq!(custom.args, "--flag");

        // 空文字や不正なコマンド名の拒否
        assert!(parse_agent_def("").is_err());
        assert!(parse_agent_def("   ").is_err());
        assert!(parse_agent_def("bad:cmd;rm -rf /").is_err(), "セミコロンを含むコマンド名は拒否");
        assert!(parse_agent_def("bad:$(whoami)").is_err(), "コマンド置換構文は拒否");
        assert!(parse_agent_def("bad:cmd&").is_err(), "アンパサンドは拒否");
    }

    #[test]
    fn carried_triage_is_not_overwritten_by_initial_triage_and_source_is_recorded() {
        let repo = demo_repo("carry-initial-triage");
        let data = std::env::temp_dir().join(format!("mrcr-e2e-carry-init-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&data);

        // 1回目のレビュー実行（security: 2件 medium, high）
        let rec1 = run_review_blocking(&data, repo.to_str().unwrap(), "security", "mock").unwrap();
        assert_eq!(rec1.findings.len(), 2);

        // 1件目を "wait" に変更する
        triage::set(&data, &rec1.id, 0, "wait", 2).unwrap();

        // 2回目のレビュー実行（同じ差分で再レビュー）
        let rec2 = run_review_blocking(&data, repo.to_str().unwrap(), "security", "mock").unwrap();
        assert_eq!(rec2.findings.len(), 2);

        // 1件目は carry で "wait" を引き継ぎ、初期仕分け (fix) で上書きされないこと！
        let t2 = triage::get(&data, &rec2.id, 2);
        assert_eq!(t2[0], "wait", "carry された wait は、初期仕分け (fix) に上書きされない");
        assert_eq!(t2[1], "fix", "carry された fix も維持される");

        // triage_log の出所を確認: rec2 は carry から記録されていること
        let conn = db::open(&data).unwrap();
        let mut stmt = conn.prepare("SELECT idx, state, source FROM triage_log WHERE review_id = ?1 ORDER BY id").unwrap();
        let logs: Vec<(i64, String, String)> = stmt.query_map([&rec2.id], |row| {
            Ok((row.get(0)?, row.get(1)?, row.get(2)?))
        }).unwrap().map(|r| r.unwrap()).collect();

        assert_eq!(logs[0], (0, "wait".into(), "carry".into()));
        assert_eq!(logs[1], (1, "fix".into(), "carry".into()));

        let _ = std::fs::remove_dir_all(&repo);
        let _ = std::fs::remove_dir_all(&data);
    }

    #[test]
    fn run_review_file_mode_rejects_non_doc_recipes() {
        let repo = demo_repo("doc-review-reject");
        let data = std::env::temp_dir().join(format!("mrcr-doc-reject-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&data);
        let md = repo.join("spec.md");
        std::fs::write(&md, "# Title\nDoc content\n").unwrap();

        // 1. bugs は Err でメッセージに bugs を含む
        let err_bugs = run_review_blocking(&data, md.to_str().unwrap(), "bugs", "mock").unwrap_err();
        assert!(err_bugs.contains("bugs"), "エラーに 'bugs' を含む: {err_bugs}");
        assert!(err_bugs.contains("ファイル直接指定"), "エラーに文書レビュー観点の説明を含む: {err_bugs}");

        // 2. doc-claims は差分取得まで進める（mock プロバイダで成功）
        let res_claims = run_review_blocking(&data, md.to_str().unwrap(), "doc-claims", "mock");
        assert!(res_claims.is_ok(), "doc-claims は成功する");

        let _ = std::fs::remove_dir_all(&repo);
        let _ = std::fs::remove_dir_all(&data);
    }
}
