//! 観点ファイル（`<repo>/.mrcodereview/recipes/<id>.md`）の静的な検査。LLM は呼ばない。
//!
//! 観点は AI が直接ファイルに書く使い方を想定するので、実行の前に、読み込み側が黙って無視する不備を知らせる。
//! - **エラー**: その観点が動かない、またはフックで確実に失敗する（id がフックで使えない形・本文が空・読めない）。
//! - **警告**: 動くが、意図と違う結果になりうる（重大度の基準が無い・マーカーの綴りの誤り・タイトルが無い・組み込みの上書き）。

use crate::i18n::Lang;
use crate::recipe::{is_valid_recipe_id, title_of, OPT_IN_MARKER, RECIPE_ID_MAX_LEN, RELATED_MARKER, SPEC_MARKER};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level {
    Error,
    Warning,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IssueKind {
    /// id（ファイル名）が、フックで使えない形。
    InvalidId,
    /// ファイルを読めない（UTF-8 のテキストでない・権限が無い）。読み込み側は、黙って無視する。
    Unreadable,
    /// 本文が空（空白だけを含む）。
    EmptyBody,
    /// 観点ファイルが、シンボリックリンク。リンク先（リポジトリの外の、秘密のファイルかもしれない）を、`--ai` で外部の LLM に送らないため、
    /// AI の確認では読まない。通常のレビューで使われるときの読み込みは、ここでは変えていない。
    Symlink,
    /// 重大度の基準（high / medium / low）の記述が無い。
    NoSeverityCriteria,
    /// マーカー（`<!-- related -->`・`<!-- spec -->`）の綴りの誤り。読み込み側は、完全一致だけを見るので、無視される。
    MarkerTypo { found: String, expected: &'static str },
    /// タイトル（先頭の `# 見出し`）が無い。id が、代わりに表示される。
    NoTitle,
    /// 組み込みの観点と同じ id（上書き）。
    OverridesBuiltin,
    /// `--ai` の指摘（誤字・矛盾・実現できない指示）。`quote` は、観点ファイルにある 1 行（照合済み）。
    AiFinding { severity: String, quote: String, message: String },
    /// `--ai` の返事を、読み取れなかった（その観点は、AI の確認ができていない）。
    AiUnreadable,
}

impl IssueKind {
    pub fn level(&self) -> Level {
        match self {
            IssueKind::InvalidId | IssueKind::Unreadable | IssueKind::EmptyBody => Level::Error,
            _ => Level::Warning,
        }
    }

    /// 機械が読む名前（`--json` などで使う）。
    pub fn code(&self) -> &'static str {
        match self {
            IssueKind::InvalidId => "invalid_id",
            IssueKind::Unreadable => "unreadable",
            IssueKind::EmptyBody => "empty_body",
            IssueKind::Symlink => "symlink",
            IssueKind::NoSeverityCriteria => "no_severity_criteria",
            IssueKind::MarkerTypo { .. } => "marker_typo",
            IssueKind::NoTitle => "no_title",
            IssueKind::OverridesBuiltin => "overrides_builtin",
            IssueKind::AiFinding { .. } => "ai_finding",
            IssueKind::AiUnreadable => "ai_unreadable",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Issue {
    pub kind: IssueKind,
}

impl Issue {
    pub fn level(&self) -> Level {
        self.kind.level()
    }
}

/// 観点ファイル 1 つの検査結果。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecipeCheck {
    /// 読み込み側が使う id（ファイル名の拡張子を除いて、前後の空白を除き、小文字にしたもの）。
    pub id: String,
    /// ファイル名。
    pub file: String,
    pub issues: Vec<Issue>,
}

impl RecipeCheck {
    pub fn errors(&self) -> usize {
        self.issues.iter().filter(|i| i.level() == Level::Error).count()
    }
    pub fn warnings(&self) -> usize {
        self.issues.iter().filter(|i| i.level() == Level::Warning).count()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Report {
    /// 検査した置き場（`<repo>/.mrcodereview/recipes`）。
    pub dir: PathBuf,
    pub items: Vec<RecipeCheck>,
}

impl Report {
    pub fn errors(&self) -> usize {
        self.items.iter().map(RecipeCheck::errors).sum()
    }
    pub fn warnings(&self) -> usize {
        self.items.iter().map(RecipeCheck::warnings).sum()
    }

    /// 終了コード: エラーがあれば 1。警告だけなら 0（`strict` のときは 1）。問題なしは 0。
    /// 「実行できない」（2）は、`check` が `Failure` を返すときで、ここには来ない。
    pub fn exit_code(&self, strict: bool) -> i32 {
        if self.errors() > 0 || (strict && self.warnings() > 0) {
            1
        } else {
            0
        }
    }
}

/// 検査そのものが実行できない理由（終了コード 2）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Failure {
    /// リポジトリのパスが、無い・フォルダでない。
    RepoMissing(PathBuf),
    /// 指定した id の観点が、リポジトリ側に無い。`known` は、リポジトリ側の観点の id。
    UnknownId { id: String, known: Vec<String> },
    /// 指定した id は、組み込みの観点（リポジトリ側に上書きが無い）。検査の対象は、リポジトリ側の観点だけ。
    BuiltinOnly(String),
    /// 観点の置き場（`.mrcodereview/recipes/`）が、あるのに読めない（権限など）。「観点 0 件」と見分けるため、検査できない扱いにする。
    RecipesDirUnreadable(PathBuf, String),
}

/// 組み込みの観点の id（日英で同じ）。
pub fn builtin_ids() -> Vec<&'static str> {
    Lang::Ja.texts().builtin_recipes.iter().map(|(id, _)| *id).collect()
}

/// 本文から、重大度の基準に使う語（`high` / `medium` / `low`）が、3 つとも出てくるか。
/// 英数字以外で区切って、語として見る（`highlight` は `high` ではない）。大文字小文字は区別しない。
fn mentions_all_severity_levels(text: &str) -> bool {
    let lower = text.to_lowercase();
    let words: Vec<&str> = lower.split(|c: char| !c.is_ascii_alphanumeric()).collect();
    ["high", "medium", "low"].iter().all(|w| words.contains(w))
}

fn levenshtein(a: &str, b: &str) -> usize {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.iter().enumerate() {
        let mut cur = vec![i + 1];
        for (j, cb) in b.iter().enumerate() {
            let cost = usize::from(ca != cb);
            cur.push((prev[j] + cost).min(prev[j + 1] + 1).min(cur[j] + 1));
        }
        prev = cur;
    }
    prev[b.len()]
}

/// HTML コメント（`<!-- ... -->`）のうち、マーカーに似ているが、完全一致でないもの。
/// 読み込み側は、`<!-- related -->`・`<!-- spec -->`・`<!-- opt-in -->` の完全一致だけを見る（空白の数・大文字小文字も区別）。
fn marker_typos(text: &str) -> Vec<(String, &'static str)> {
    let mut out: Vec<(String, &'static str)> = Vec::new();
    let mut rest = text;
    while let Some(start) = rest.find("<!--") {
        let after = &rest[start..];
        let Some(end) = after.find("-->") else { break };
        let comment = &after[..end + 3];
        rest = &after[end + 3..];
        if comment == RELATED_MARKER || comment == SPEC_MARKER || comment == OPT_IN_MARKER {
            continue;
        }
        let inner = comment[4..comment.len() - 3].trim().to_lowercase();
        if inner.is_empty() {
            continue;
        }
        let expected = if levenshtein(&inner, "spec") <= 1 {
            Some(SPEC_MARKER)
        } else if levenshtein(&inner, "related") <= 2 {
            Some(RELATED_MARKER)
        } else if levenshtein(&inner, "opt-in") <= 1 {
            Some(OPT_IN_MARKER)
        } else {
            None
        };
        if let Some(expected) = expected {
            let found = comment.to_string();
            if !out.iter().any(|(f, _)| *f == found) {
                out.push((found, expected));
            }
        }
    }
    out
}

/// 観点ファイル 1 つの本文を検査する（ファイルは読まない。試験しやすいように、純粋な関数にしてある）。
/// `text` は、読めたときの本文。読めなかったときは None。
pub fn check_text(file: &str, id: &str, text: Option<&str>, builtin_ids: &[&str]) -> RecipeCheck {
    let mut issues = Vec::new();
    let mut push = |kind: IssueKind| issues.push(Issue { kind });

    if !is_valid_recipe_id(id) {
        push(IssueKind::InvalidId);
    }
    match text {
        None => push(IssueKind::Unreadable),
        Some(t) if t.trim().is_empty() => push(IssueKind::EmptyBody),
        Some(t) => {
            if !mentions_all_severity_levels(t) {
                push(IssueKind::NoSeverityCriteria);
            }
            for (found, expected) in marker_typos(t) {
                push(IssueKind::MarkerTypo { found, expected });
            }
            if title_of(t).is_none() {
                push(IssueKind::NoTitle);
            }
        }
    }
    if builtin_ids.contains(&id) {
        push(IssueKind::OverridesBuiltin);
    }
    RecipeCheck { id: id.to_string(), file: file.to_string(), issues }
}

/// シンボリックリンクか（リンク先は見ない。読めないときは、リンクではないとは言い切れないので、リンクとして扱う）。
fn is_symlink(p: &Path) -> bool {
    std::fs::symlink_metadata(p).map(|m| m.file_type().is_symlink()).unwrap_or(true)
}

/// リポジトリ側の観点（`<repo>/.mrcodereview/recipes/*.md`）を検査する。`only` があれば、その id だけ。
/// 組み込みの観点は、検査しない（リポジトリ側の観点だけが対象）。
pub fn check(repo: &Path, only: Option<&str>) -> Result<Report, Failure> {
    if !repo.is_dir() {
        return Err(Failure::RepoMissing(repo.to_path_buf()));
    }
    let dir = repo.join(".mrcodereview").join("recipes");
    let builtin = builtin_ids();
    let mut items = Vec::new();
    // 置き場が無いのは、観点 0 件（正常）。あるのに読めないのは、検査できない（「問題なし」に見せない）
    let entries = match std::fs::read_dir(&dir) {
        Ok(e) => Some(e),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(Failure::RecipesDirUnreadable(dir, e.to_string())),
    };
    if let Some(entries) = entries {
        for e in entries {
            let e = e.map_err(|e| Failure::RecipesDirUnreadable(dir.clone(), e.to_string()))?;
            let p = e.path();
            if p.extension().and_then(|s| s.to_str()) != Some("md") {
                continue;
            }
            let file = p.file_name().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
            // 読み込み側（`recipe::repo_recipe_files`）と同じ規則で id を作る。ファイル名が UTF-8 でないときは、読み込み側は無視する
            let id = match p.file_stem().and_then(|s| s.to_str()) {
                Some(stem) => stem.trim().to_lowercase(),
                None => p.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default(),
            };
            if id.is_empty() {
                continue;
            }
            // シンボリックリンクは、リンク先を読まない（`--ai` で、リンク先の中身を外部へ送らないため）。警告にして、本文の検査もしない
            if is_symlink(&p) {
                let mut issues = Vec::new();
                if !is_valid_recipe_id(&id) {
                    issues.push(Issue { kind: IssueKind::InvalidId });
                }
                issues.push(Issue { kind: IssueKind::Symlink });
                if builtin.contains(&id.as_str()) {
                    issues.push(Issue { kind: IssueKind::OverridesBuiltin });
                }
                items.push(RecipeCheck { id, file, issues });
                continue;
            }
            let text = std::fs::read_to_string(&p).ok();
            items.push(check_text(&file, &id, text.as_deref(), &builtin));
        }
    }
    items.sort_by(|a, b| a.id.cmp(&b.id).then_with(|| a.file.cmp(&b.file)));

    if let Some(want) = only {
        let known: Vec<String> = items.iter().map(|i| i.id.clone()).collect();
        items.retain(|i| i.id == want);
        if items.is_empty() {
            return Err(if builtin.contains(&want) {
                Failure::BuiltinOnly(want.to_string())
            } else {
                Failure::UnknownId { id: want.to_string(), known }
            });
        }
    }
    Ok(Report { dir, items })
}

/// 問題 1 件の文面。
pub fn issue_message(item: &RecipeCheck, issue: &Issue, lang: Lang) -> String {
    let max = RECIPE_ID_MAX_LEN;
    match (&issue.kind, lang) {
        (IssueKind::InvalidId, Lang::Ja) => format!(
            "id（ファイル名）「{}」は、Git フックで使えない形です（英数字・ハイフン・下線だけ。{max} 文字まで）",
            item.id
        ),
        (IssueKind::InvalidId, Lang::En) => format!(
            "The id (file name) `{}` cannot be used by the Git hook (letters, digits, hyphen and underscore only; up to {max} characters)",
            item.id
        ),
        (IssueKind::Unreadable, Lang::Ja) => "ファイルを読めません（UTF-8 のテキストではない、または権限がありません）。この観点は、無視されます".into(),
        (IssueKind::Unreadable, Lang::En) => "The file cannot be read (not UTF-8 text, or no permission). This recipe is ignored".into(),
        (IssueKind::Symlink, Lang::Ja) => "シンボリックリンクです。リンク先を外部の LLM に送らないため、AI の確認（--ai）では読みません。通常のファイルにしてください".into(),
        (IssueKind::Symlink, Lang::En) => "This is a symbolic link. The AI check (--ai) does not read it, so that the link target is never sent to an external LLM. Replace it with a regular file".into(),
        (IssueKind::EmptyBody, Lang::Ja) => "本文が空です".into(),
        (IssueKind::EmptyBody, Lang::En) => "The body is empty".into(),
        (IssueKind::NoSeverityCriteria, Lang::Ja) => {
            "重大度の基準（high / medium / low）の記述がありません。重大度がばらつき、--fail-on の判定もぶれます".into()
        }
        (IssueKind::NoSeverityCriteria, Lang::En) => {
            "No severity criteria (high / medium / low) are described. Severities will vary, and so will the --fail-on decision".into()
        }
        (IssueKind::MarkerTypo { found, expected }, Lang::Ja) => {
            format!("マーカーの綴りが違うようです: {found}（正しくは {expected}）。このままでは、無視されます")
        }
        (IssueKind::MarkerTypo { found, expected }, Lang::En) => {
            format!("This looks like a misspelled marker: {found} (it should be {expected}). As it is, it is ignored")
        }
        (IssueKind::NoTitle, Lang::Ja) => format!("タイトル（先頭の `# 見出し`）がありません。id「{}」が、代わりに表示されます", item.id),
        (IssueKind::NoTitle, Lang::En) => format!("No title (a first `# heading`). The id `{}` is shown instead", item.id),
        (IssueKind::OverridesBuiltin, Lang::Ja) => format!("組み込みの観点「{}」を上書きしています", item.id),
        (IssueKind::OverridesBuiltin, Lang::En) => format!("This overrides the built-in recipe `{}`", item.id),
        (IssueKind::AiFinding { severity, quote, message }, Lang::Ja) => format!("AI の指摘（{severity}）: {message}（該当: 「{quote}」）"),
        (IssueKind::AiFinding { severity, quote, message }, Lang::En) => format!("AI finding ({severity}): {message} (at: \"{quote}\")"),
        (IssueKind::AiUnreadable, Lang::Ja) => "AI の返事を読み取れませんでした。この観点は、AI の確認ができていません".into(),
        (IssueKind::AiUnreadable, Lang::En) => "The AI's reply could not be read. This recipe was not checked by the AI".into(),
    }
}

/// 検査の結果を、人が読む文面にする。
pub fn render(report: &Report, lang: Lang) -> String {
    let ja = lang == Lang::Ja;
    let (lbl_err, lbl_warn, ok) = if ja { ("エラー", "警告  ", "問題なし") } else { ("error  ", "warning", "OK") };
    let mut out = String::new();
    out.push_str(&if ja {
        format!("観点の検査: {}\n", report.dir.display())
    } else {
        format!("Recipe check: {}\n", report.dir.display())
    });
    if report.items.is_empty() {
        out.push_str(if ja {
            "リポジトリ側の観点がありません（.mrcodereview/recipes/ に .md を置くと、観点を追加できます）\n"
        } else {
            "No repository recipes (put .md files in .mrcodereview/recipes/ to add recipes)\n"
        });
        return out;
    }
    let width = report.items.iter().map(|i| i.id.chars().count()).max().unwrap_or(0).max(2);
    for item in &report.items {
        if item.issues.is_empty() {
            out.push_str(&format!("  {:<width$}  {ok}\n", item.id));
            continue;
        }
        let mut first = true;
        // エラーを先に、警告をあとに
        for level in [Level::Error, Level::Warning] {
            for issue in item.issues.iter().filter(|i| i.level() == level) {
                let label = if level == Level::Error { lbl_err } else { lbl_warn };
                let name = if first { item.id.as_str() } else { "" };
                out.push_str(&format!("  {name:<width$}  {label}  {}\n", issue_message(item, issue, lang)));
                first = false;
            }
        }
    }
    out.push_str(&if ja {
        format!("{} 件を検査: エラー {} 件、警告 {} 件\n", report.items.len(), report.errors(), report.warnings())
    } else {
        format!("Checked {}: {} error(s), {} warning(s)\n", report.items.len(), report.errors(), report.warnings())
    });
    out
}

// ── `--ai`: LLM による確認（誤字・矛盾・実現できない指示）────────────────────────────────
// 点検用の指示は、試験（design.md「`check --ai` の試験の結果」）で使ったものと同じ。英語のときは、メッセージを英語で書く 1 行だけを足す。

const AI_INSTRUCTIONS: &str = "# 観点ファイルの点検

これは、コードレビュー用の「観点ファイル」（レビューの指示書）の本文です。差分ではなく、この文書そのものを点検します。次の 3 種類の不備だけを指摘してください。

1. 誤字・脱字・変換ミス（指示の意味が変わる、または読み取れなくなるもの）
2. 内容の矛盾（同じ文書の中で、両立しない指示）
3. 実現できない指示（差分とリポジトリのファイルだけを見るレビュー担当が、実際には行えないこと。例: 実行して測る、外部のサービスを見る、コードに存在しない性質を判定する）

指摘するときは、文書から 1 行を、そのまま引用してください（言い換えない）。不備がなければ、指摘は空にしてください。文体・好み・もっと良い書き方の提案は、指摘しないでください。

- `high`: 指示がそのままでは動かない、または正反対の結果になりうる（矛盾・実現できない指示）
- `medium`: 意味が読み取りにくくなる誤字・脱字
- `low`: 意味は通じるが、直したほうがよい綴りの揺れ
";

/// 点検の指示に、観点ファイルの本文を添えた、LLM への入力。
pub fn ai_prompt(recipe_text: &str, lang: Lang) -> String {
    let lang_line = if lang == Lang::En { "Write each `message` in English.\n" } else { "" };
    format!(
        "{AI_INSTRUCTIONS}\n\n出力は、次の JSON だけ（前後に文章を付けない）:\n{{\"findings\":[{{\"severity\":\"high|medium|low\",\"quote\":\"文書から、そのまま引用した 1 行\",\"message\":\"何が不備か\"}}]}}\n不備がなければ {{\"findings\":[]}}\n{lang_line}\n--- 点検する文書 ---\n{recipe_text}"
    )
}

/// LLM の返事から、指摘を取り出す。観点ファイルに無い引用の指摘は除く（除いた数を返す）。読み取れなければ None。
pub fn parse_ai_findings(reply: &str, recipe_text: &str) -> Option<(Vec<IssueKind>, usize)> {
    let (a, b) = (reply.find('{')?, reply.rfind('}')?);
    if b < a {
        return None;
    }
    let v: serde_json::Value = serde_json::from_str(&reply[a..=b]).ok()?;
    let list = v.get("findings")?.as_array()?;
    let (mut kept, mut dropped) = (Vec::new(), 0usize);
    for f in list {
        let quote = f.get("quote").and_then(|x| x.as_str()).map(str::trim).unwrap_or("");
        let message = f.get("message").and_then(|x| x.as_str()).map(str::trim).unwrap_or("");
        // 引用が空・観点ファイルに無いものは、根拠が確かめられないので出さない
        if quote.is_empty() || message.is_empty() || !recipe_text.contains(quote) {
            dropped += 1;
            continue;
        }
        let sev = f.get("severity").and_then(|x| x.as_str()).unwrap_or("").trim().to_lowercase();
        let severity = if ["high", "medium", "low"].contains(&sev.as_str()) { sev } else { "low".to_string() };
        kept.push(IssueKind::AiFinding { severity, quote: quote.to_string(), message: message.to_string() });
    }
    Some((kept, dropped))
}

/// `--ai` の実行の要約。
#[derive(Debug, Clone, Default, PartialEq)]
pub struct AiSummary {
    pub model: String,
    /// LLM を呼んだ観点の数
    pub checked: usize,
    /// 静的な検査でエラーがあり、LLM に送らなかった観点の数
    pub skipped: usize,
    /// 引用が観点ファイルに無く、除いた指摘の数
    pub dropped: usize,
    /// 報告された費用の合計（報告のない呼び出しは数えない）
    pub cost_usd: Option<f64>,
}

/// 静的な検査でエラーの無い観点を、LLM に確認させ、指摘を `report` に足す。
/// `concurrency` 本まで、同時に問い合わせる（観点どうしは独立）。1 本終わるたびに、`progress(終わった数, 全体の数, 観点の id)` を呼ぶ。
/// LLM の呼び出しが失敗したら、新しい問い合わせは始めず、観点の並びで最初の失敗を Err で返す（それより前の観点の指摘は、足したまま）。
pub fn apply_ai(
    report: &mut Report,
    provider: &dyn crate::provider::Provider,
    lang: Lang,
    concurrency: usize,
    progress: &(dyn Fn(usize, usize, &str) + Sync),
) -> Result<AiSummary, String> {
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    let mut s = AiSummary::default();
    // 送る観点（エラーのあるものは送らない）。本文は、ここで読む
    let mut jobs: Vec<(usize, String, String)> = Vec::new();
    for (idx, item) in report.items.iter().enumerate() {
        if item.errors() > 0 {
            s.skipped += 1;
            continue;
        }
        let path = report.dir.join(&item.file);
        // 検査のあとで、リンクに差し替えられていても、リンク先は読まない・送らない
        if is_symlink(&path) {
            s.skipped += 1;
            continue;
        }
        let text = std::fs::read_to_string(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        jobs.push((idx, item.id.clone(), text));
    }
    let total = jobs.len();
    let results: std::sync::Mutex<Vec<Option<Result<crate::provider::LlmResponse, String>>>> = std::sync::Mutex::new((0..total).map(|_| None).collect());
    let (next, done, failed) = (AtomicUsize::new(0), AtomicUsize::new(0), AtomicBool::new(false));
    std::thread::scope(|sc| {
        for _ in 0..concurrency.max(1).min(total.max(1)) {
            sc.spawn(|| loop {
                if failed.load(Ordering::SeqCst) {
                    break;
                }
                let j = next.fetch_add(1, Ordering::SeqCst);
                if j >= total {
                    break;
                }
                let (_, id, text) = &jobs[j];
                let r = provider.run(&ai_prompt(text, lang)).map_err(|e| format!("{id}: {e}"));
                if r.is_err() {
                    failed.store(true, Ordering::SeqCst);
                }
                progress(done.fetch_add(1, Ordering::SeqCst) + 1, total, id);
                results.lock().unwrap()[j] = Some(r);
            });
        }
    });
    let mut results = results.into_inner().unwrap();
    for (j, (idx, _, text)) in jobs.iter().enumerate() {
        match results[j].take() {
            None => continue, // 失敗のあと、始めなかった問い合わせ
            Some(Err(e)) => return Err(e),
            Some(Ok(r)) => {
                s.checked += 1;
                s.model = r.model.clone();
                if let Some(c) = r.cost_usd {
                    s.cost_usd = Some(s.cost_usd.unwrap_or(0.0) + c);
                }
                let item = &mut report.items[*idx];
                match parse_ai_findings(&r.text, text) {
                    Some((kinds, dropped)) => {
                        s.dropped += dropped;
                        item.issues.extend(kinds.into_iter().map(|kind| Issue { kind }));
                    }
                    None => item.issues.push(Issue { kind: IssueKind::AiUnreadable }),
                }
            }
        }
    }
    Ok(s)
}

/// `--ai` の要約の 1 行（人が読む）。
pub fn ai_summary_line(s: &AiSummary, lang: Lang) -> String {
    let cost = s.cost_usd.map(|c| format!(" / ${c:.3}")).unwrap_or_default();
    if lang == Lang::Ja {
        format!("AI の確認: {} 件を確認（{}）{cost}。エラーのため送らなかった観点 {} 件。引用が見つからず除いた指摘 {} 件", s.checked, s.model, s.skipped, s.dropped)
    } else {
        format!("AI check: {} recipe(s) checked ({}){cost}. {} skipped because of errors. {} finding(s) dropped (quote not found)", s.checked, s.model, s.skipped, s.dropped)
    }
}

/// 検査の結果を、機械が読む JSON にする（`--json`）。`message` は、`lang` の文面。
/// 問題のない観点も `recipes` に載せる。`found`・`expected` は、`marker_typo` のときだけ付く。
pub fn to_json(report: &Report, lang: Lang) -> serde_json::Value {
    use serde_json::{json, Map, Value};
    let recipes: Vec<Value> = report
        .items
        .iter()
        .map(|item| {
            let issues: Vec<Value> = item
                .issues
                .iter()
                .map(|i| {
                    let mut m = Map::new();
                    m.insert("level".into(), json!(if i.level() == Level::Error { "error" } else { "warning" }));
                    m.insert("code".into(), json!(i.kind.code()));
                    m.insert("message".into(), json!(issue_message(item, i, lang)));
                    if let IssueKind::MarkerTypo { found, expected } = &i.kind {
                        m.insert("found".into(), json!(found));
                        m.insert("expected".into(), json!(expected));
                    }
                    if let IssueKind::AiFinding { severity, quote, .. } = &i.kind {
                        m.insert("severity".into(), json!(severity));
                        m.insert("quote".into(), json!(quote));
                    }
                    Value::Object(m)
                })
                .collect();
            json!({ "id": item.id, "file": item.file, "issues": issues })
        })
        .collect();
    json!({
        "dir": report.dir.to_string_lossy(),
        "checked": report.items.len(),
        "errors": report.errors(),
        "warnings": report.warnings(),
        "recipes": recipes,
    })
}

/// `Failure` の文面（標準エラーに出す）。
pub fn failure_message(f: &Failure, lang: Lang) -> String {
    match (f, lang) {
        (Failure::RepoMissing(p), Lang::Ja) => format!("エラー: リポジトリが見つかりません: {}", p.display()),
        (Failure::RepoMissing(p), Lang::En) => format!("Error: repository not found: {}", p.display()),
        (Failure::UnknownId { id, known }, Lang::Ja) => {
            let list = if known.is_empty() { "（リポジトリ側の観点は、ありません）".to_string() } else { known.join(", ") };
            format!("エラー: リポジトリ側の観点「{id}」が見つかりません。ある観点: {list}")
        }
        (Failure::UnknownId { id, known }, Lang::En) => {
            let list = if known.is_empty() { "(none)".to_string() } else { known.join(", ") };
            format!("Error: no repository recipe `{id}`. Available: {list}")
        }
        (Failure::BuiltinOnly(id), Lang::Ja) => {
            format!("エラー: 「{id}」は組み込みの観点です。検査の対象は、リポジトリ側の観点だけです")
        }
        (Failure::BuiltinOnly(id), Lang::En) => {
            format!("Error: `{id}` is a built-in recipe. Only repository recipes are checked")
        }
        (Failure::RecipesDirUnreadable(p, e), Lang::Ja) => format!("エラー: 観点の置き場を読めません（{}）: {e}", p.display()),
        (Failure::RecipesDirUnreadable(p, e), Lang::En) => format!("Error: cannot read the recipes folder ({}): {e}", p.display()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GOOD: &str = "# 私の観点\n\n本文\n\n- `high`: 重い\n- `medium`: 中\n- `low`: 軽い\n";

    fn kinds(c: &RecipeCheck) -> Vec<&'static str> {
        c.issues.iter().map(|i| i.kind.code()).collect()
    }

    fn check_one(id: &str, text: &str) -> RecipeCheck {
        check_text(&format!("{id}.md"), id, Some(text), &builtin_ids())
    }

    #[test]
    fn a_complete_recipe_has_no_issues() {
        assert_eq!(kinds(&check_one("myangle", GOOD)), Vec::<&str>::new());
    }

    #[test]
    fn every_builtin_recipe_text_passes_the_check_in_both_languages() {
        // 検査が、組み込みの観点（正しい書き方の手本）を誤検知しないこと。id は、上書きにならない名前に替える
        for lang in [Lang::Ja, Lang::En] {
            for (id, text) in lang.texts().builtin_recipes {
                let c = check_one(&format!("copy-of-{id}"), text);
                assert_eq!(kinds(&c), Vec::<&str>::new(), "{lang:?} {id}");
            }
        }
    }

    #[test]
    fn an_id_the_hook_cannot_use_is_an_error() {
        for bad in ["日本語", "a b", "a.b", &"x".repeat(41)] {
            let c = check_one(bad, GOOD);
            assert!(kinds(&c).contains(&"invalid_id"), "{bad:?}");
            assert_eq!(c.errors(), 1, "{bad:?}");
        }
    }

    #[test]
    fn an_empty_or_blank_body_is_an_error_and_not_also_a_warning() {
        for body in ["", "  \n\t \n"] {
            let c = check_one("empty", body);
            assert_eq!(kinds(&c), vec!["empty_body"], "{body:?}");
            assert_eq!(c.errors(), 1);
        }
    }

    #[test]
    fn an_unreadable_file_is_an_error() {
        let c = check_text("x.md", "x", None, &builtin_ids());
        assert_eq!(kinds(&c), vec!["unreadable"]);
        assert_eq!(c.errors(), 1);
    }

    #[test]
    fn missing_severity_criteria_is_a_warning_and_needs_all_three_levels_as_words() {
        let c = check_one("x", "# 題\n\n本文だけ\n");
        assert_eq!(kinds(&c), vec!["no_severity_criteria"]);
        assert_eq!((c.errors(), c.warnings()), (0, 1));
        // 2 つだけ・語の一部（highlight など）は、基準とみなさない
        assert!(kinds(&check_one("x", "# 題\n`high` と `medium` だけ\n")).contains(&"no_severity_criteria"));
        assert!(kinds(&check_one("x", "# 題\nhighlight mediumship lowercase\n")).contains(&"no_severity_criteria"));
        // 大文字・日本語の文の中でも、語として出ていればよい
        assert!(kinds(&check_one("x", "# 題\nHIGH：重い、Medium：中、low:軽い\n")).is_empty());
    }

    #[test]
    fn a_misspelled_marker_is_a_warning_with_what_was_found_and_what_it_should_be() {
        for (text, found, expected) in [
            ("# 題\n<!--spec-->\n`high` `medium` `low`", "<!--spec-->", SPEC_MARKER),
            ("# 題\n<!--  spec  -->\n`high` `medium` `low`", "<!--  spec  -->", SPEC_MARKER),
            ("# 題\n<!-- SPEC -->\n`high` `medium` `low`", "<!-- SPEC -->", SPEC_MARKER),
            ("# 題\n<!-- specs -->\n`high` `medium` `low`", "<!-- specs -->", SPEC_MARKER),
            ("# 題\n<!-- relatd -->\n`high` `medium` `low`", "<!-- relatd -->", RELATED_MARKER),
            ("# 題\n<!--related-->\n`high` `medium` `low`", "<!--related-->", RELATED_MARKER),
            ("# 題\n<!-- optin -->\n`high` `medium` `low`", "<!-- optin -->", OPT_IN_MARKER),
            ("# 題\n<!--opt-in-->\n`high` `medium` `low`", "<!--opt-in-->", OPT_IN_MARKER),
            ("# 題\n<!-- Opt-In -->\n`high` `medium` `low`", "<!-- Opt-In -->", OPT_IN_MARKER),
            ("# 題\n<!-- opt in -->\n`high` `medium` `low`", "<!-- opt in -->", OPT_IN_MARKER),
            // 記号だけが違うもの（アンダースコア・長いダッシュ・ハイフンの二重・全角ハイフン）も、警告する
            ("# 題\n<!-- opt_in -->\n`high` `medium` `low`", "<!-- opt_in -->", OPT_IN_MARKER),
            ("# 題\n<!-- OPT_IN -->\n`high` `medium` `low`", "<!-- OPT_IN -->", OPT_IN_MARKER),
            ("# 題\n<!-- opt\u{2013}in -->\n`high` `medium` `low`", "<!-- opt\u{2013}in -->", OPT_IN_MARKER),
            ("# 題\n<!-- opt--in -->\n`high` `medium` `low`", "<!-- opt--in -->", OPT_IN_MARKER),
            ("# 題\n<!-- opt\u{ff0d}in -->\n`high` `medium` `low`", "<!-- opt\u{ff0d}in -->", OPT_IN_MARKER),
        ] {
            let c = check_one("x", text);
            assert_eq!(c.issues.len(), 1, "{text:?}: {:?}", kinds(&c));
            assert_eq!(c.issues[0].kind, IssueKind::MarkerTypo { found: found.into(), expected }, "{text:?}");
            assert_eq!(c.issues[0].level(), Level::Warning);
        }
    }

    #[test]
    fn the_opt_in_typo_threshold_is_one_edit_so_near_words_are_not_flagged() {
        // 距離 1（1 文字の違い）は、opt-in の誤記として警告する
        for text in ["# 題\n<!-- opt-inn -->\n`high` `medium` `low`", "# 題\n<!-- opt-n -->\n`high` `medium` `low`", "# 題\n<!-- optin -->\n`high` `medium` `low`"] {
            let c = check_one("x", text);
            assert_eq!(kinds(&c), vec!["marker_typo"], "{text:?}");
            assert_eq!(c.issues[0].kind, IssueKind::MarkerTypo { found: text.lines().nth(1).unwrap().into(), expected: OPT_IN_MARKER }, "{text:?}");
        }
        // 距離 2 以上（別の語・普通のコメント）は、警告しない。しきい値を緩めると、ここで落ちる
        for comment in ["<!-- option -->", "<!-- optional -->", "<!-- opt -->", "<!-- optimize -->", "<!-- opt-out -->"] {
            let text = format!("# 題\n{comment}\n`high` `medium` `low`");
            assert_eq!(kinds(&check_one("x", &text)), Vec::<&str>::new(), "{comment}");
        }
    }

    #[test]
    fn exact_markers_and_unrelated_comments_are_not_flagged() {
        let text = "# 題\n<!-- spec -->\n<!-- related -->\n<!-- opt-in -->\n<!-- メモ: あとで直す -->\n<!-- note -->\n<!-- speed -->\n`high` `medium` `low`";
        assert_eq!(kinds(&check_one("x", text)), Vec::<&str>::new());
    }

    #[test]
    fn the_same_misspelled_marker_is_reported_once() {
        let c = check_one("x", "# 題\n<!--spec-->\n<!--spec-->\n`high` `medium` `low`");
        assert_eq!(kinds(&c), vec!["marker_typo"]);
    }

    #[test]
    fn a_missing_or_empty_title_is_a_warning_using_the_same_rule_as_the_loader() {
        assert_eq!(kinds(&check_one("x", "本文\n`high` `medium` `low`")), vec!["no_title"]);
        assert_eq!(kinds(&check_one("x", "# \n本文\n`high` `medium` `low`")), vec!["no_title"]);
        // `#見出し`（スペース無し）や `## 見出し` は、タイトルではない（読み込み側と同じ）
        assert_eq!(kinds(&check_one("x", "#見出し\n`high` `medium` `low`")), vec!["no_title"]);
        assert_eq!(kinds(&check_one("x", "## 見出し\n`high` `medium` `low`")), vec!["no_title"]);
    }

    #[test]
    fn a_builtin_id_is_reported_as_an_override_warning() {
        let c = check_one("security", GOOD);
        assert_eq!(kinds(&c), vec!["overrides_builtin"]);
        assert_eq!((c.errors(), c.warnings()), (0, 1));
    }

    #[test]
    fn exit_code_is_1_for_errors_and_0_for_warnings_only_unless_strict() {
        let rep = |items: Vec<RecipeCheck>| Report { dir: PathBuf::from("d"), items };
        let clean = rep(vec![check_one("a", GOOD)]);
        let warn = rep(vec![check_one("b", "# 題\n本文\n")]);
        let err = rep(vec![check_one("c", ""), check_one("a", GOOD)]);
        let none = rep(vec![]);
        for (r, normal, strict) in [(&clean, 0, 0), (&warn, 0, 1), (&err, 1, 1), (&none, 0, 0)] {
            assert_eq!(r.exit_code(false), normal);
            assert_eq!(r.exit_code(true), strict);
        }
    }

    #[test]
    fn render_lists_errors_before_warnings_and_summarizes() {
        let item = check_text("x.md", "x", Some("# 題\n<!--spec-->\n"), &builtin_ids());
        let mut shuffled = item.clone();
        shuffled.issues.reverse(); // 順番に依らず、エラー → 警告の順に出す
        let rep = Report { dir: PathBuf::from("d"), items: vec![shuffled, check_one("ok", GOOD)] };
        let out = render(&rep, Lang::Ja);
        assert!(out.contains("2 件を検査: エラー 0 件、警告 2 件"), "{out}");
        assert!(out.contains("問題なし"), "{out}");
        let en = render(&rep, Lang::En);
        assert!(en.contains("Checked 2: 0 error(s), 2 warning(s)") && en.contains("OK"), "{en}");
    }

    #[test]
    fn check_reads_the_repo_recipes_directory_with_the_loaders_id_rule() {
        let base = std::env::temp_dir().join(format!("mrcr-rc-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let dir = base.join(".mrcodereview").join("recipes");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("MyAngle.md"), GOOD).unwrap(); // 大文字のファイル名 → id は小文字
        std::fs::write(dir.join("notes.txt"), "対象外").unwrap(); // .md 以外は、読み込み側と同じく無視
        std::fs::write(dir.join("bad.md"), [0xff, 0xfe, 0x00]).unwrap(); // UTF-8 でない
        let rep = check(&base, None).unwrap();
        let ids: Vec<&str> = rep.items.iter().map(|i| i.id.as_str()).collect();
        assert_eq!(ids, vec!["bad", "myangle"]);
        assert!(kinds(&rep.items[0]).contains(&"unreadable"));
        assert_eq!(rep.items[1].file, "MyAngle.md");
        assert_eq!(kinds(&rep.items[1]), Vec::<&str>::new());
        // id を指定
        assert_eq!(check(&base, Some("myangle")).unwrap().items.len(), 1);
        assert_eq!(
            check(&base, Some("nothing")).unwrap_err(),
            Failure::UnknownId { id: "nothing".into(), known: vec!["bad".into(), "myangle".into()] }
        );
        assert_eq!(check(&base, Some("bugs")).unwrap_err(), Failure::BuiltinOnly("bugs".into()));
        // 組み込みを上書きしている観点は、「リポジトリ側にある」ので、id 指定でも検査できる
        std::fs::write(dir.join("security.md"), GOOD).unwrap();
        assert_eq!(kinds(&check(&base, Some("security")).unwrap().items[0]), vec!["overrides_builtin"]);
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn check_without_a_recipes_dir_is_an_empty_report_and_a_missing_repo_is_a_failure() {
        let base = std::env::temp_dir().join(format!("mrcr-rc-empty-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();
        let rep = check(&base, None).unwrap();
        assert!(rep.items.is_empty());
        assert_eq!(rep.exit_code(true), 0);
        assert_eq!(check(&base.join("nonexistent"), None).unwrap_err(), Failure::RepoMissing(base.join("nonexistent")));
        // 指定した id が無いとき、リポジトリ側の観点が 1 つも無くても、失敗（2）
        assert!(matches!(check(&base, Some("x")).unwrap_err(), Failure::UnknownId { .. }));
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn json_has_the_agreed_shape_and_includes_clean_recipes() {
        let rep = Report {
            dir: PathBuf::from("d"),
            items: vec![check_one("ok", GOOD), check_one("t", "# 題\n<!--spec-->\n`high` `medium` `low`"), check_one("e", "")],
        };
        let v = to_json(&rep, Lang::En);
        assert_eq!((v["dir"].as_str(), v["checked"].as_u64(), v["errors"].as_u64(), v["warnings"].as_u64()), (Some("d"), Some(3), Some(1), Some(1)));
        let r = v["recipes"].as_array().unwrap();
        assert_eq!(r[0]["id"], "ok");
        assert_eq!(r[0]["file"], "ok.md");
        assert_eq!(r[0]["issues"].as_array().unwrap().len(), 0);
        let i = &r[1]["issues"][0];
        assert_eq!((i["level"].as_str(), i["code"].as_str()), (Some("warning"), Some("marker_typo")));
        assert_eq!((i["found"].as_str(), i["expected"].as_str()), (Some("<!--spec-->"), Some("<!-- spec -->")));
        assert!(i["message"].as_str().unwrap().contains("misspelled marker"));
        let e = &r[2]["issues"][0];
        assert_eq!((e["level"].as_str(), e["code"].as_str()), (Some("error"), Some("empty_body")));
        assert!(e.get("found").is_none() && e.get("expected").is_none());
        // 言語で message だけが変わる
        let ja = to_json(&rep, Lang::Ja);
        assert_eq!(ja["recipes"][2]["issues"][0]["message"], "本文が空です");
        assert_eq!(ja["recipes"][2]["issues"][0]["code"], "empty_body");
    }

    // ── --ai ──

    struct Fake(std::sync::Mutex<Vec<Result<String, String>>>, std::sync::Mutex<Vec<String>>);
    impl Fake {
        fn new(replies: Vec<Result<&str, &str>>) -> Fake {
            let r = replies.into_iter().rev().map(|x| x.map(String::from).map_err(String::from)).collect();
            Fake(std::sync::Mutex::new(r), std::sync::Mutex::new(Vec::new()))
        }
    }
    impl crate::provider::Provider for Fake {
        fn info(&self) -> crate::provider::ProviderInfo {
            crate::provider::ProviderInfo { id: "fake".into(), label: "Fake".into(), note: String::new() }
        }
        fn run(&self, prompt: &str) -> Result<crate::provider::LlmResponse, String> {
            self.1.lock().unwrap().push(prompt.to_string());
            let next = self.0.lock().unwrap().pop().expect("想定より多く呼ばれた")?;
            Ok(crate::provider::LlmResponse { text: next, model: "fake-model".into(), usage: Default::default(), cost_usd: Some(0.01), raw: String::new() })
        }
    }

    fn repo_with(files: &[(&str, &str)]) -> (PathBuf, Report) {
        static SEQ: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let n = SEQ.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let base = std::env::temp_dir().join(format!("mrcr-rc-ai-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let dir = base.join(".mrcodereview").join("recipes");
        std::fs::create_dir_all(&dir).unwrap();
        for (n, t) in files {
            std::fs::write(dir.join(n), t).unwrap();
        }
        let rep = check(&base, None).unwrap();
        (base, rep)
    }

    #[test]
    fn the_ai_prompt_carries_the_instructions_the_json_format_and_the_recipe_text() {
        let p = ai_prompt("# 題\n本文 XYZ\n", Lang::Ja);
        assert!(p.contains("誤字・脱字・変換ミス") && p.contains("{\"findings\":[") && p.contains("--- 点検する文書 ---\n# 題\n本文 XYZ"), "{p}");
        assert!(!p.contains("Write each `message` in English."));
        assert!(ai_prompt("x", Lang::En).contains("Write each `message` in English."));
    }

    #[test]
    fn findings_with_a_quote_that_is_not_in_the_file_are_dropped_and_counted() {
        let text = "# 題\n差分を指敵してください\n本文\n";
        let reply = r#"```json
{"findings":[
 {"severity":"medium","quote":"差分を指敵してください","message":"「指敵」は「指摘」の誤字"},
 {"severity":"high","quote":"ファイルに無い行","message":"作り話"},
 {"severity":"low","quote":"","message":"引用なし"},
 {"severity":"critical","quote":"本文","message":"重大度が範囲外 → low"}
]}
```"#;
        let (kept, dropped) = parse_ai_findings(reply, text).unwrap();
        assert_eq!(dropped, 2);
        assert_eq!(kept.len(), 2);
        assert_eq!(kept[0], IssueKind::AiFinding { severity: "medium".into(), quote: "差分を指敵してください".into(), message: "「指敵」は「指摘」の誤字".into() });
        assert!(matches!(&kept[1], IssueKind::AiFinding { severity, .. } if severity == "low"));
        // 空の指摘・読み取れない返事
        assert_eq!(parse_ai_findings(r#"{"findings":[]}"#, text), Some((vec![], 0)));
        for bad in ["", "指摘はありません", "{ nope", r#"{"other":1}"#, r#"{"findings":"x"}"#, "} {"] {
            assert!(parse_ai_findings(bad, text).is_none(), "{bad:?}");
        }
    }

    #[test]
    fn apply_ai_sends_only_recipes_without_errors_and_adds_findings_as_warnings() {
        let good = "# 良い\n本文\n`high` `medium` `low`\n";
        let (base, mut rep) = repo_with(&[("a.md", good), ("b.md", ""), ("c.md", "# 題\nあいう\n`high` `medium` `low`\n")]);
        let fake = Fake::new(vec![
            Ok(r#"{"findings":[]}"#),
            Ok(r#"{"findings":[{"severity":"high","quote":"あいう","message":"矛盾"},{"severity":"low","quote":"嘘","message":"x"}]}"#),
        ]);
        let s = apply_ai(&mut rep, &fake, Lang::Ja, 1, &|_, _, _| {}).unwrap();
        assert_eq!((s.checked, s.skipped, s.dropped, s.model.as_str()), (2, 1, 1, "fake-model"));
        assert!((s.cost_usd.unwrap() - 0.02).abs() < 1e-9);
        assert_eq!(fake.1.lock().unwrap().len(), 2, "エラーのある b は送らない");
        let by = |id: &str| rep.items.iter().find(|i| i.id == id).unwrap().clone();
        assert!(by("a").issues.is_empty());
        assert_eq!(kinds(&by("b")), vec!["empty_body"]);
        let c = by("c");
        assert_eq!(kinds(&c), vec!["ai_finding"]);
        assert_eq!((c.errors(), c.warnings()), (0, 1), "AI の指摘は、警告");
        assert!(issue_message(&c, &c.issues[0], Lang::Ja).contains("該当: 「あいう」"));
        assert_eq!(rep.exit_code(false), 1, "b のエラーで 1");
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn an_unreadable_reply_is_a_warning_and_a_failed_call_stops_with_the_reason() {
        let good = "# 良い\n本文\n`high` `medium` `low`\n";
        let (base, mut rep) = repo_with(&[("a.md", good)]);
        apply_ai(&mut rep, &Fake::new(vec![Ok("指摘なし、と言いたい")]), Lang::Ja, 1, &|_, _, _| {}).unwrap();
        assert_eq!(kinds(&rep.items[0]), vec!["ai_unreadable"]);
        assert_eq!(rep.exit_code(false), 0);
        assert_eq!(rep.exit_code(true), 1);
        let (base2, mut rep2) = repo_with(&[("a.md", good), ("b.md", good)]);
        let e = apply_ai(&mut rep2, &Fake::new(vec![Ok(r#"{"findings":[]}"#), Err("status code 401")]), Lang::Ja, 1, &|_, _, _| {}).unwrap_err();
        assert!(e.contains("b") && e.contains("401"), "{e}");
        let _ = (std::fs::remove_dir_all(&base), std::fs::remove_dir_all(&base2));
    }

    #[test]
    fn ai_findings_appear_in_json_with_quote_and_severity_and_the_summary_line_is_readable() {
        let rep = Report {
            dir: PathBuf::from("d"),
            items: vec![RecipeCheck { id: "x".into(), file: "x.md".into(), issues: vec![Issue { kind: IssueKind::AiFinding { severity: "high".into(), quote: "Q".into(), message: "M".into() } }] }],
        };
        let v = to_json(&rep, Lang::Ja);
        let i = &v["recipes"][0]["issues"][0];
        assert_eq!((i["level"].as_str(), i["code"].as_str(), i["severity"].as_str(), i["quote"].as_str()), (Some("warning"), Some("ai_finding"), Some("high"), Some("Q")));
        let line = ai_summary_line(&AiSummary { model: "m".into(), checked: 2, skipped: 1, dropped: 3, cost_usd: Some(0.0123) }, Lang::Ja);
        assert!(line.contains("2 件を確認（m） / $0.012") && line.contains("送らなかった観点 1 件") && line.contains("除いた指摘 3 件"), "{line}");
    }

    #[test]
    fn file_names_at_the_edge_are_either_ignored_like_the_loader_or_checked_under_their_trimmed_id() {
        let base = std::env::temp_dir().join(format!("mrcr-rc-edge-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let dir = base.join(".mrcodereview").join("recipes");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(".md"), GOOD).unwrap(); // 拡張子の無い隠しファイル扱い。読み込み側も、観点にしない
        std::fs::write(dir.join(" a .md"), GOOD).unwrap(); // 前後の空白は取り、id は `a`
        std::fs::write(dir.join("b.MD"), GOOD).unwrap(); // 拡張子の大文字は、読み込み側も `.md` とみなさない
        let rep = check(&base, None).unwrap();
        let ids: Vec<&str> = rep.items.iter().map(|i| i.id.as_str()).collect();
        assert_eq!(ids, vec!["a"], "{ids:?}");
        assert_eq!(rep.items[0].file, " a .md");
        assert_eq!(kinds(&rep.items[0]), Vec::<&str>::new());
        // 読み込み側が見る観点と、同じ id の集合
        let loader: Vec<String> = crate::recipe::repo_recipe_files(&base).into_iter().map(|(id, _)| id).collect();
        assert_eq!(loader, vec!["a".to_string()]);
        let _ = std::fs::remove_dir_all(&base);
    }

    #[cfg(unix)]
    #[test]
    fn an_unreadable_recipes_folder_is_a_failure_not_zero_recipes() {
        use std::os::unix::fs::PermissionsExt;
        let base = std::env::temp_dir().join(format!("mrcr-rc-perm-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let dir = base.join(".mrcodereview").join("recipes");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a.md"), GOOD).unwrap();
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o000)).unwrap();
        let readable_anyway = std::fs::read_dir(&dir).is_ok(); // root などは、権限があっても読める
        let r = check(&base, None);
        std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o755)).unwrap();
        if !readable_anyway {
            match r {
                Err(Failure::RecipesDirUnreadable(p, e)) => {
                    assert_eq!(p, dir);
                    assert!(!e.is_empty());
                    assert!(failure_message(&Failure::RecipesDirUnreadable(p, e), Lang::Ja).contains("観点の置き場を読めません"));
                }
                other => panic!("読めないフォルダが、失敗にならなかった: {other:?}"),
            }
        }
        // 置き場が無いときは、今までどおり 0 件（失敗ではない）
        let none = std::env::temp_dir().join(format!("mrcr-rc-perm-none-{}", std::process::id()));
        std::fs::create_dir_all(&none).unwrap();
        assert!(check(&none, None).unwrap().items.is_empty());
        let _ = (std::fs::remove_dir_all(&base), std::fs::remove_dir_all(&none));
    }

    /// 同時に動いた最大数を数える。返事は、文書の中の `UNIQ-n` の行を引用する（観点ごとに、取り違えが起きないかを見る）。
    struct Gauge {
        now: std::sync::atomic::AtomicUsize,
        max: std::sync::atomic::AtomicUsize,
        fail_on: Option<&'static str>,
    }
    impl crate::provider::Provider for Gauge {
        fn info(&self) -> crate::provider::ProviderInfo {
            crate::provider::ProviderInfo { id: "gauge".into(), label: "Gauge".into(), note: String::new() }
        }
        fn run(&self, prompt: &str) -> Result<crate::provider::LlmResponse, String> {
            use std::sync::atomic::Ordering::SeqCst;
            let n = self.now.fetch_add(1, SeqCst) + 1;
            self.max.fetch_max(n, SeqCst);
            std::thread::sleep(std::time::Duration::from_millis(60));
            self.now.fetch_sub(1, SeqCst);
            let line = prompt.lines().find(|l| l.starts_with("UNIQ-")).unwrap_or("").to_string();
            if self.fail_on == Some(line.as_str()) {
                return Err(format!("boom {line}"));
            }
            let text = format!(r#"{{"findings":[{{"severity":"low","quote":"{line}","message":"m {line}"}}]}}"#);
            Ok(crate::provider::LlmResponse { text, model: "g".into(), usage: Default::default(), cost_usd: None, raw: String::new() })
        }
    }

    fn six_recipes() -> (PathBuf, Report) {
        let owned: Vec<(String, String)> = (0..6).map(|i| (format!("r{i}.md"), format!("# 題 {i}\nUNIQ-{i}\n`high` `medium` `low`\n"))).collect();
        let files: Vec<(&str, &str)> = owned.iter().map(|(n, t)| (n.as_str(), t.as_str())).collect();
        repo_with(&files)
    }

    #[test]
    fn apply_ai_runs_recipes_concurrently_up_to_the_limit_keeps_each_finding_with_its_own_recipe_and_reports_progress() {
        let (base, mut rep) = six_recipes();
        let g = Gauge { now: Default::default(), max: Default::default(), fail_on: None };
        let seen = std::sync::Mutex::new(Vec::new());
        let progress = |n: usize, total: usize, id: &str| seen.lock().unwrap().push((n, total, id.to_string()));
        let s = apply_ai(&mut rep, &g, Lang::Ja, 3, &progress).unwrap();
        let max = g.max.load(std::sync::atomic::Ordering::SeqCst);
        assert!((2..=3).contains(&max), "同時に動いた最大数: {max}");
        assert_eq!((s.checked, s.skipped, s.dropped), (6, 0, 0));
        for (i, item) in rep.items.iter().enumerate() {
            assert_eq!(item.id, format!("r{i}"));
            match &item.issues[..] {
                [Issue { kind: IssueKind::AiFinding { quote, .. } }] => assert_eq!(quote, &format!("UNIQ-{i}"), "指摘が、別の観点に付いた"),
                other => panic!("{other:?}"),
            }
        }
        let mut seen = seen.into_inner().unwrap();
        assert_eq!(seen.len(), 6);
        assert!(seen.iter().all(|(_, t, _)| *t == 6));
        seen.sort();
        assert_eq!(seen.iter().map(|(n, _, _)| *n).collect::<Vec<_>>(), vec![1, 2, 3, 4, 5, 6], "終わった数は、1 から 6 まで 1 つずつ");
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn concurrency_one_is_sequential_and_a_failure_stops_new_calls_and_reports_the_first_failed_recipe_in_order() {
        let (base, mut rep) = six_recipes();
        let g = Gauge { now: Default::default(), max: Default::default(), fail_on: None };
        apply_ai(&mut rep, &g, Lang::Ja, 1, &|_, _, _| {}).unwrap();
        assert_eq!(g.max.load(std::sync::atomic::Ordering::SeqCst), 1);
        let (base2, mut rep2) = six_recipes();
        let g2 = Gauge { now: Default::default(), max: Default::default(), fail_on: Some("UNIQ-1") };
        let e = apply_ai(&mut rep2, &g2, Lang::Ja, 1, &|_, _, _| {}).unwrap_err();
        assert!(e.contains("r1") && e.contains("boom UNIQ-1"), "{e}");
        // 失敗の前の観点（r0）の指摘は、足したまま。失敗のあとの観点は、問い合わせていない
        assert_eq!(kinds(&rep2.items[0]), vec!["ai_finding"]);
        assert!(rep2.items[2].issues.is_empty() && rep2.items[5].issues.is_empty());
        let _ = (std::fs::remove_dir_all(&base), std::fs::remove_dir_all(&base2));
    }

    #[test]
    fn levenshtein_basics() {
        assert_eq!(levenshtein("spec", "spec"), 0);
        assert_eq!(levenshtein("specs", "spec"), 1);
        assert_eq!(levenshtein("", "spec"), 4);
        assert_eq!(levenshtein("relatd", "related"), 1);
    }

    #[cfg(unix)]
    #[test]
    fn a_symlinked_recipe_is_a_warning_and_is_never_read_or_sent_to_the_ai() {
        let dir = std::env::temp_dir().join(format!("mrcr-rc-symlink-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let rdir = dir.join(".mrcodereview").join("recipes");
        std::fs::create_dir_all(&rdir).unwrap();
        let secret = dir.join("secret.txt");
        std::fs::write(&secret, "# 秘密\nSECRET-CONTENT high medium low\n").unwrap();
        std::os::unix::fs::symlink(&secret, rdir.join("leak.md")).unwrap();
        std::fs::write(rdir.join("ok.md"), "# 通常\n本文 high medium low\n").unwrap();

        let mut report = check(&dir, None).unwrap();
        let leak = report.items.iter().find(|i| i.id == "leak").unwrap();
        assert_eq!(leak.issues.iter().map(|i| i.kind.code()).collect::<Vec<_>>(), vec!["symlink"], "リンクは、本文の検査をせず、警告 1 件だけ");
        assert_eq!(leak.errors(), 0, "警告であって、エラーではない");
        assert!(issue_message(leak, &leak.issues[0], Lang::Ja).contains("シンボリックリンク"));

        struct Spy(std::sync::Mutex<Vec<String>>);
        impl crate::provider::Provider for Spy {
            fn info(&self) -> crate::provider::ProviderInfo {
                crate::provider::ProviderInfo { id: "spy".into(), label: "spy".into(), note: String::new() }
            }
            fn run(&self, prompt: &str) -> Result<crate::provider::LlmResponse, String> {
                self.0.lock().unwrap().push(prompt.to_string());
                Ok(crate::provider::LlmResponse { text: "{\"issues\":[]}".into(), model: "spy".into(), usage: Default::default(), cost_usd: None, raw: String::new() })
            }
        }
        let spy = Spy(std::sync::Mutex::new(Vec::new()));
        let _ = apply_ai(&mut report, &spy, Lang::Ja, 1, &|_, _, _| {});
        let sent = spy.0.lock().unwrap().join("\n");
        let _ = std::fs::remove_dir_all(&dir);
        assert!(!sent.contains("SECRET-CONTENT"), "リンク先の中身は、LLM に送らない");
        assert!(sent.contains("本文"), "通常のファイルは、送る");
    }

    #[cfg(unix)]
    #[test]
    fn a_recipe_swapped_for_a_symlink_after_the_check_is_still_not_sent() {
        let dir = std::env::temp_dir().join(format!("mrcr-rc-swap-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let rdir = dir.join(".mrcodereview").join("recipes");
        std::fs::create_dir_all(&rdir).unwrap();
        std::fs::write(rdir.join("x.md"), "# x\n本文 high medium low\n").unwrap();
        let mut report = check(&dir, None).unwrap();
        let secret = dir.join("secret.txt");
        std::fs::write(&secret, "SECRET-CONTENT").unwrap();
        std::fs::remove_file(rdir.join("x.md")).unwrap();
        std::os::unix::fs::symlink(&secret, rdir.join("x.md")).unwrap();
        struct Never;
        impl crate::provider::Provider for Never {
            fn info(&self) -> crate::provider::ProviderInfo {
                crate::provider::ProviderInfo { id: "never".into(), label: "never".into(), note: String::new() }
            }
            fn run(&self, _prompt: &str) -> Result<crate::provider::LlmResponse, String> {
                panic!("リンクに差し替えられた観点を、LLM に送ってはいけない")
            }
        }
        let s = apply_ai(&mut report, &Never, Lang::Ja, 1, &|_, _, _| {}).unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(s.skipped, 1);
    }
}
