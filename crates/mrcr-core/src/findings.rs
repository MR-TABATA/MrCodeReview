//! 応答から指摘を取り出し、引用が本当に差分にあるかを機械的に確かめる。
//!
//! モデルが引用したと言う 1 行が、送った差分に無ければ「根拠不一致」。幻覚の指摘をその場で炙り出す。
//! 見るのは文字列の一致だけで、指摘が正しいかどうかまでは判断しない。

use crate::snapshot::FileDiff;
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// 引用（evidence）が、差分のどの種類の行に見つかったか。`verified` が true のときだけ付く。
/// 古い記録（この項目を持たない）は None。表示の注記にだけ使う。`--fail-on` の数え方には関わらない（根拠が一致した指摘は、すべて数える）。
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum EvidenceScope {
    /// 引用が、追加行（新しい側にだけある行）にある。
    Added,
    /// 引用が、追加行には無く、削除行か文脈行（変わらない行）にある。「検証を削った」のような指摘は、削除行を引用するのが自然。
    RemovedOrContext,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct Finding {
    pub file: String,
    pub line: Option<u32>,
    pub severity: String,
    pub title: String,
    pub detail: String,
    pub evidence: String,
    /// evidence が、その file の差分に実際にあるか。
    /// 意味は「本文（追加・削除・文脈の行）のどこかにある」。差分のヘッダー行だけにある引用は一致にしない。
    #[serde(default)]
    pub verified: bool,
    /// `verified` が true のとき、引用が見つかった行の種類。古い記録は None。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub evidence_scope: Option<EvidenceScope>,
    /// linter の規則名（ツール実行型の指摘だけ）。LLM の指摘は None。
    #[serde(default)]
    pub rule: Option<String>,
    /// 基準文書（設計書・仕様書）からの引用原文（設計書参照レビューのときだけ）。
    #[serde(default)]
    pub spec_quote: Option<String>,
    /// spec_quote が、参照した基準文書の本文に実際にあるか。
    #[serde(default)]
    pub spec_verified: Option<bool>,
    /// spec_quote が一致した基準文書の表示名。複数の文書を渡したときに、どの文書の原文かを示す。一致しなかったとき・古い記録は None。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spec_source: Option<String>,
}

fn str_field(v: &Value, key: &str) -> String {
    v.get(key).and_then(|x| x.as_str()).unwrap_or("").trim().to_string()
}

/// 応答の文字列から、`findings` を持つ JSON のオブジェクトを探す。コードフェンスや前置きが付いていても拾う。
///
/// 最初の `{` から最後の `}` までを切ると、前後の説明文に `{...}` があるときに壊れる
/// （「{src/main.rs} の結果です … ※ {test} は除外」など）。そこで、各 `{` から順に、
/// JSON として 1 つ読めるかを試し、`findings` を持つ最初のものを採る。
fn find_findings_object(text: &str) -> Result<Value, ParseError> {
    let mut saw_other_object = false;
    let mut first_error: Option<String> = None;
    for (i, _) in text.match_indices('{') {
        let mut de = serde_json::Deserializer::from_str(&text[i..]);
        match Value::deserialize(&mut de) {
            Ok(v) if v.get("findings").is_some() => return Ok(v),
            Ok(_) => saw_other_object = true,
            Err(e) => {
                first_error.get_or_insert_with(|| e.to_string());
            }
        }
    }
    if saw_other_object {
        Err(ParseError::NoFindingsArray)
    } else if let Some(cause) = first_error {
        Err(ParseError::NotJson { cause })
    } else {
        Err(ParseError::NoJson)
    }
}

/// LLM の返事を読めなかった理由。記録（`parse_error`）に保存するので、書く時点で、実行の言語で文にする（`message`）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ParseError {
    /// JSON はあるが、`findings` の配列が無い
    NoFindingsArray,
    /// JSON として読めない（`cause` は、JSON の読み取りの文）
    NotJson { cause: String },
    /// 返事に JSON が無い
    NoJson,
}

impl ParseError {
    pub fn message(&self, lang: crate::i18n::Lang) -> String {
        let t = &lang.texts().findings;
        match self {
            ParseError::NoFindingsArray => t.no_findings_array.to_string(),
            ParseError::NotJson { cause } => crate::i18n::fill(t.not_json, &[("cause", cause)]),
            ParseError::NoJson => t.no_json.to_string(),
        }
    }
}

pub fn parse(text: &str) -> Result<Vec<Finding>, ParseError> {
    let v = find_findings_object(text)?;
    let arr = v
        .get("findings")
        .and_then(|x| x.as_array())
        .ok_or(ParseError::NoFindingsArray)?;
    Ok(arr
        .iter()
        .map(|f| Finding {
            file: str_field(f, "file"),
            line: f
                .get("line")
                .and_then(|x| x.as_u64().or_else(|| x.as_str().and_then(|s| s.trim().parse().ok())))
                .and_then(|n| u32::try_from(n).ok()),
            severity: {
                let s = str_field(f, "severity").to_lowercase();
                if s.is_empty() { "low".into() } else { s }
            },
            title: str_field(f, "title"),
            detail: str_field(f, "detail"),
            evidence: str_field(f, "evidence"),
            verified: false,
            evidence_scope: None,
            rule: Some(str_field(f, "rule")).filter(|r| !r.is_empty()),
            spec_quote: Some(str_field(f, "spec_quote")).filter(|s| !s.is_empty()),
            spec_verified: None,
            spec_source: None,
        })
        .collect())
}

/// 重大度の段階。しきい値の判定（`--fail-on`）に使う。順序は Low < Medium < High。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Severity {
    Low,
    Medium,
    High,
}

impl Severity {
    /// `high` / `medium` / `low`（小文字）だけを読む。それ以外は None。
    pub fn parse(s: &str) -> Option<Severity> {
        match s {
            "high" => Some(Severity::High),
            "medium" => Some(Severity::Medium),
            "low" => Some(Severity::Low),
            _ => None,
        }
    }
}

/// しきい値の判定の結果。
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Blocking {
    /// しきい値以上の、根拠一致（`verified`）の指摘の件数。
    pub count: usize,
    /// 3 段階以外の重大度の値（重複なし・出てきた順）。これらは `low` として数えた。
    pub unknown_severities: Vec<String>,
}

/// しきい値以上の指摘を数える。
///
/// - 数えるのは `verified`（根拠一致）の指摘だけ。根拠不一致（幻覚の疑い）の指摘では止めない。
///   引用が追加行か、削除行・文脈行かは問わない（`evidence_scope` は数え方に関わらない）。
/// - 重大度が 3 段階以外（`critical` など）の指摘は `low` として数え、その値を `unknown_severities` に集める
///   （根拠不一致の指摘の値も集める。重大度の語彙がずれたことに気づけるように）。
///   空の重大度は、`parse` が `low` にしているので、ここには来ない。
pub fn blocking<'a>(findings: impl IntoIterator<Item = &'a Finding>, threshold: Severity) -> Blocking {
    let mut out = Blocking::default();
    for f in findings {
        let sev = Severity::parse(&f.severity).unwrap_or_else(|| {
            let v = f.severity.clone();
            if !out.unknown_severities.contains(&v) {
                out.unknown_severities.push(v);
            }
            Severity::Low
        });
        // 引用が追加行か、削除行・文脈行かは問わない。「検証や認可チェックを消した」指摘は、削除行を引用するのが自然で、
        // それを数えないと、重大な指摘が CI を止めずに素通りする（`evidence_scope` は表示の注記にだけ使う）
        if f.verified && sev >= threshold {
            out.count += 1;
        }
    }
    out
}

pub(crate) fn same_file(finding: &str, path: &str) -> bool {
    let f = finding.trim_start_matches("./").trim_start_matches("a/").trim_start_matches("b/");
    !f.is_empty() && (f == path || path.ends_with(&format!("/{f}")) || f.ends_with(&format!("/{path}")))
}

/// 差分の本文の 1 行。
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Added,
    Removed,
    Context,
}

struct DiffLine<'a> {
    kind: Kind,
    /// 先頭の `+` `-` ` ` を外した本文。
    text: &'a str,
    /// 新しい側の行番号（追加行・文脈行）。削除行と、差分の形でない文字列は None。
    new_no: Option<u32>,
}

/// `@@ -a,b +c,d @@` の `c`（新しい側の先頭行）。
fn hunk_new_start(header: &str) -> u32 {
    header
        .split_whitespace()
        .find_map(|t| t.strip_prefix('+'))
        .and_then(|t| t.split(',').next())
        .and_then(|t| t.parse().ok())
        .unwrap_or(1)
}

/// ファイル 1 つの差分から、本文の行（追加・削除・文脈）だけを取り出す。ヘッダー行（`diff --git`・`index`・`---`・`+++`・`@@`）は含めない。
/// 差分の形でない文字列（`@@` が 1 つも無い）は、全体を追加行として扱う（行番号は付けない）。
fn body_lines(text: &str) -> Vec<DiffLine<'_>> {
    let mut out = Vec::new();
    let mut in_hunk = false;
    let mut saw_hunk = false;
    let mut new_no: u32 = 1;
    for raw in text.lines() {
        if raw.starts_with("@@") {
            in_hunk = true;
            saw_hunk = true;
            new_no = hunk_new_start(raw);
            continue;
        }
        if raw.starts_with("diff --git ") {
            in_hunk = false;
            continue;
        }
        if !in_hunk || raw.starts_with('\\') {
            continue;
        }
        if let Some(t) = raw.strip_prefix('+') {
            out.push(DiffLine { kind: Kind::Added, text: t, new_no: Some(new_no) });
            new_no += 1;
        } else if let Some(t) = raw.strip_prefix('-') {
            out.push(DiffLine { kind: Kind::Removed, text: t, new_no: None });
        } else {
            out.push(DiffLine { kind: Kind::Context, text: raw.strip_prefix(' ').unwrap_or(raw), new_no: Some(new_no) });
            new_no += 1;
        }
    }
    if !saw_hunk {
        return text.lines().map(|t| DiffLine { kind: Kind::Added, text: t, new_no: None }).collect();
    }
    out
}

/// 引用の 1 行（前後の空白を除いたもの）が、差分の 1 行に含まれるか。
/// 引用に差分の記号（`+` `-`）が付いていても通す（先頭の 1 文字を外した形も試す）。
fn line_matches(dl: &DiffLine<'_>, e: &str) -> bool {
    let t = dl.text.trim();
    if t.contains(e) {
        return true;
    }
    match e.strip_prefix(['+', '-']) {
        Some(rest) => {
            let rest = rest.trim();
            !rest.is_empty() && t.contains(rest)
        }
        None => false,
    }
}

/// 引用が見つかった場所。
struct EvidenceHit {
    scope: EvidenceScope,
    /// 新しい側の行番号。追加行と文脈行で求まる。削除行・差分の形でない文字列は None。
    line: Option<u32>,
}

/// 1 ファイルの差分で、引用（複数行なら各行）を探す。各行は、連続していなくてよい。
/// 全行が本文のどこかにあることが前提（1 行でも無ければ None）。そのうえで、
/// 追加行に当たる行が 1 行でもあれば `Added`（引用が新しいコードに触れている）。全行が削除行・文脈行だけなら `RemovedOrContext`。
/// 行番号は、追加行に当たった最初の引用行から求める。同じ文言が複数の追加行にあるときは、`claimed`（モデルの申告）に近いものを選ぶ。
/// `RemovedOrContext` のときは、最初の引用行が文脈行（新しい側の行番号がある）なら、その行。削除行だけなら None。
fn locate_in_file(lines: &[DiffLine<'_>], ev_lines: &[&str], claimed: Option<u32>) -> Option<EvidenceHit> {
    // 引用の行ごとの、追加行の新しい側の行番号（差分の形でない文字列では None が入る）
    let mut added_by_line: Vec<Vec<Option<u32>>> = Vec::new();
    // 最初の引用行が当たった行の種類と行番号（削除行より文脈行を優先する）
    let mut first_any: Option<(Kind, Option<u32>)> = None;
    for (i, e) in ev_lines.iter().enumerate() {
        let mut found_any = false;
        let mut added: Vec<Option<u32>> = Vec::new();
        for dl in lines.iter().filter(|dl| line_matches(dl, e)) {
            found_any = true;
            if i == 0 && (first_any.is_none() || (dl.kind != Kind::Removed && first_any.map(|(k, _)| k) == Some(Kind::Removed))) {
                first_any = Some((dl.kind, dl.new_no));
            }
            if dl.kind == Kind::Added {
                added.push(dl.new_no);
            }
        }
        if !found_any {
            return None;
        }
        added_by_line.push(added);
    }
    if let Some(hits) = added_by_line.iter().find(|h| !h.is_empty()) {
        let line = match claimed {
            Some(c) => hits.iter().copied().flatten().min_by_key(|n| n.abs_diff(c)),
            None => hits.iter().copied().flatten().next(),
        };
        return Some(EvidenceHit { scope: EvidenceScope::Added, line });
    }
    let line = match first_any {
        Some((Kind::Context, n)) => n,
        _ => None,
    };
    Some(EvidenceHit { scope: EvidenceScope::RemovedOrContext, line })
}

/// 引用（evidence）が、その指摘のファイルの差分の本文にあるかを確かめ、`verified`・`evidence_scope`・`line` を埋める。
///
/// - 一致: `verified` = true。引用が追加行にあれば `Added`、削除行・文脈行にだけあれば `RemovedOrContext`。
///   差分のヘッダー行（ファイル名など）だけにある引用は、一致にしない。
/// - 行番号は、モデルの申告ではなく、引用が見つかった行から求める（モデルは差分から行を数え間違える）。
///   削除行にだけあるとき・一致しないときは、行番号を出さない。
pub fn verify(findings: &mut [Finding], files: &[FileDiff]) {
    for f in findings.iter_mut() {
        let ev_lines: Vec<&str> = f.evidence.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
        // `utils.ts` のように、同名のファイルが複数ありうる指摘は、どれか 1 つに引用があれば根拠あり
        // （最初に見つかった 1 つだけと照合すると、別のファイルへの指摘を、根拠不一致と誤判定する）。
        // 追加行で見つかるファイルがあれば、それを優先する。
        let mut best: Option<EvidenceHit> = None;
        if !ev_lines.is_empty() {
            for d in files.iter().filter(|d| same_file(&f.file, &d.path)) {
                let lines = body_lines(&d.text);
                if let Some(hit) = locate_in_file(&lines, &ev_lines, f.line) {
                    let better = match &best {
                        None => true,
                        Some(b) => b.scope == EvidenceScope::RemovedOrContext && hit.scope == EvidenceScope::Added,
                    };
                    if better {
                        best = Some(hit);
                    }
                }
            }
        }
        match best {
            Some(h) => {
                f.verified = true;
                f.evidence_scope = Some(h.scope);
                f.line = h.line;
            }
            None => {
                f.verified = false;
                f.evidence_scope = None;
                f.line = None;
            }
        }
    }
}

/// 設計書からの引用（spec_quote）が、基準文書の本文に実在するかを確かめ、`spec_verified` を埋める。
///
/// 構想 §23: `spec_quote` も基準の文書の本文と文字列で照合し、無ければ「根拠不一致（Some(false)）」とする。
/// 飛び飛びの行の寄せ集めは認めず、本文に連続して実在する部分文字列のみを完全一致とする。
pub fn verify_spec(findings: &mut [Finding], spec_text: &str) {
    let trimmed_spec = spec_text.trim();
    for f in findings.iter_mut() {
        if let Some(quote) = f.spec_quote.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            f.spec_verified = Some(contains_quote(trimmed_spec, quote));
        } else {
            f.spec_verified = Some(false);
        }
    }
}

/// 複数の基準文書に対する、`verify_spec`。`docs` は（表示名, 本文）を、指定した順に並べたもの。
///
/// 引用は、**どれか 1 つの文書の本文**に連続して実在すれば一致（`spec_verified = Some(true)`）で、
/// 一致した文書の表示名を `spec_source` に入れる。同じ原文が複数の文書にあるときは、先に指定した文書を根拠にする。
/// 文書をまたぐ引用（A の末尾と B の先頭をつなげたもの）は、文書ごとに照合するので一致しない。
pub fn verify_specs(findings: &mut [Finding], docs: &[(&str, &str)]) {
    for f in findings.iter_mut() {
        f.spec_source = None;
        let quote = f.spec_quote.as_deref().map(str::trim).filter(|s| !s.is_empty());
        let hit = quote.and_then(|q| docs.iter().find(|(_, text)| contains_quote(text.trim(), q)));
        f.spec_verified = Some(hit.is_some());
        if let Some((name, _)) = hit {
            f.spec_source = Some((*name).to_string());
        }
    }
}

fn contains_quote(spec_text: &str, quote: &str) -> bool {
    let q = quote.trim();
    if q.is_empty() {
        return false;
    }
    if spec_text.contains(q) {
        return true;
    }
    // CRLF と LF の改行コード差分を吸収した連続一致
    let norm_spec = spec_text.replace("\r\n", "\n");
    let norm_quote = q.replace("\r\n", "\n");
    norm_spec.contains(&norm_quote)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(path: &str, text: &str) -> FileDiff {
        FileDiff { path: path.into(), bytes: text.len(), text: text.into() }
    }

    #[test]
    fn parses_plain_json() {
        let v = parse(r#"{"findings":[{"file":"a.js","line":3,"severity":"HIGH","title":"t","detail":"d","evidence":"e"}]}"#).unwrap();
        assert_eq!(v.len(), 1);
        assert_eq!(v[0].line, Some(3));
        assert_eq!(v[0].severity, "high");
    }

    #[test]
    fn braces_in_the_surrounding_prose_do_not_break_the_parse() {
        // 前後の説明文に { } がある（最初の { から最後の } までを切ると壊れる）
        let text = "{src/main.rs} のレビュー結果です:\n```json\n{\"findings\":[{\"file\":\"a\",\"title\":\"x}y{\"}]}\n```\n※ {test} は除外";
        let v = parse(text).unwrap();
        assert_eq!(v.len(), 1);
        assert_eq!(v[0].title, "x}y{", "文字列の中の波括弧も、壊さない");
        // 別のオブジェクトが先にあっても、findings を持つものを採る
        let v = parse(r#"メモ {"note": 1} 本体: {"findings":[{"file":"b"}]}"#).unwrap();
        assert_eq!(v[0].file, "b");
    }

    #[test]
    fn error_messages_tell_the_cases_apart() {
        let ja = |t: &str| parse(t).unwrap_err().message(crate::i18n::Lang::Ja);
        assert!(ja("JSON なし").contains("見つからない"));
        assert!(ja("{bad").contains("JSON として読めない"));
        assert!(ja(r#"{"other":1}"#).contains("`findings` の配列が無い"));
        assert!(ja(r#"{"findings": 5}"#).contains("`findings` の配列が無い"));
    }

    #[test]
    fn parse_errors_have_the_right_kind_and_are_english_when_asked() {
        use crate::i18n::Lang;
        let has_japanese = |s: &str| s.chars().any(|c| ('\u{3040}'..='\u{30ff}').contains(&c) || ('\u{4e00}'..='\u{9fff}').contains(&c));
        assert_eq!(parse("JSON なし").unwrap_err(), ParseError::NoJson);
        assert!(matches!(parse("{bad").unwrap_err(), ParseError::NotJson { .. }));
        assert_eq!(parse(r#"{"other":1}"#).unwrap_err(), ParseError::NoFindingsArray);
        assert_eq!(parse(r#"{"findings": 5}"#).unwrap_err(), ParseError::NoFindingsArray);
        for t in ["JSON なし", "{bad", r#"{"other":1}"#] {
            let en = parse(t).unwrap_err().message(Lang::En);
            assert!(!has_japanese(&en), "{en}");
        }
        assert_eq!(ParseError::NoJson.message(Lang::En), "No JSON was found in the response");
        assert_eq!(ParseError::NoFindingsArray.message(Lang::Ja), "`findings` の配列が無い");
        assert_eq!(ParseError::NotJson { cause: "c".into() }.message(Lang::Ja), "JSON として読めない: c");
        assert_eq!(ParseError::NotJson { cause: "c".into() }.message(Lang::En), "Cannot read it as JSON: c");
    }

    #[test]
    fn same_named_files_are_not_mixed_up_when_verifying() {
        // pkg_a/utils.ts と pkg_b/utils.ts。モデルが file: "utils.ts" とだけ返し、引用は pkg_b にある
        let files = vec![file("pkg_a/utils.ts", "+const a = 1;\n"), file("pkg_b/utils.ts", "+danger(x);\n")];
        let mut v = vec![Finding { file: "utils.ts".into(), line: None, severity: "low".into(), title: "".into(), detail: "".into(), evidence: "danger(x);".into(), verified: false, rule: None, ..Default::default() }];
        verify(&mut v, &files);
        assert!(v[0].verified, "最初に見つかった pkg_a だけと照合して、根拠不一致にしない");
        // どちらにも無い引用は、これまでどおり根拠不一致
        let mut w = vec![Finding { file: "utils.ts".into(), line: None, severity: "low".into(), title: "".into(), detail: "".into(), evidence: "nowhere();".into(), verified: false, rule: None, ..Default::default() }];
        verify(&mut w, &files);
        assert!(!w[0].verified);
    }

    #[test]
    fn parses_rule_when_given_and_leaves_it_none_otherwise() {
        let v = parse(r#"{"findings":[{"file":"a","rule":"no-var"},{"file":"b","rule":""},{"file":"c"}]}"#).unwrap();
        assert_eq!(v[0].rule.as_deref(), Some("no-var"));
        assert_eq!(v[1].rule, None);
        assert_eq!(v[2].rule, None);
    }

    #[test]
    fn parses_through_code_fence_and_preamble() {
        let v = parse("結果です\n```json\n{\"findings\":[]}\n```\n").unwrap();
        assert!(v.is_empty());
    }

    #[test]
    fn line_may_be_string_or_null_or_garbage() {
        let v = parse(r#"{"findings":[{"file":"a","line":"12"},{"file":"b","line":null},{"file":"c","line":-5},{"file":"d"}]}"#).unwrap();
        assert_eq!(v[0].line, Some(12));
        assert_eq!(v[1].line, None);
        assert_eq!(v[2].line, None);
        assert_eq!(v[3].line, None);
        assert_eq!(v[3].severity, "low");
    }

    #[test]
    fn errors_are_reported_not_swallowed() {
        assert!(parse("JSON なし").is_err());
        assert!(parse("{bad").is_err());
        assert!(parse(r#"{"other":1}"#).is_err());
    }

    #[test]
    fn verify_accepts_real_quote_and_rejects_invented() {
        let files = vec![file("src/db.js", "+  db.query(\"SELECT * FROM u WHERE id=\" + id);\n")];
        let mut v = vec![
            Finding { file: "src/db.js".into(), line: Some(1), severity: "high".into(), title: "".into(), detail: "".into(), evidence: "db.query(\"SELECT * FROM u WHERE id=\" + id);".into(), verified: false, rule: None, ..Default::default() },
            Finding { file: "src/db.js".into(), line: Some(1), severity: "high".into(), title: "".into(), detail: "".into(), evidence: "eval(userInput)".into(), verified: false, rule: None, ..Default::default() },
            Finding { file: "src/db.js".into(), line: Some(1), severity: "high".into(), title: "".into(), detail: "".into(), evidence: "".into(), verified: false, rule: None, ..Default::default() },
            Finding { file: "other.js".into(), line: Some(1), severity: "high".into(), title: "".into(), detail: "".into(), evidence: "db.query".into(), verified: false, rule: None, ..Default::default() },
        ];
        verify(&mut v, &files);
        assert!(v[0].verified);
        assert!(!v[1].verified, "差分に無い引用は根拠不一致");
        assert!(!v[2].verified, "引用が空なら根拠不一致");
        assert!(!v[3].verified, "別ファイルの差分にしか無い引用は根拠不一致");
    }

    #[test]
    fn verify_matches_path_variants() {
        let files = vec![file("src/a.js", "+x = 1\n")];
        let mut v = vec![
            Finding { file: "b/src/a.js".into(), line: None, severity: "low".into(), title: "".into(), detail: "".into(), evidence: "x = 1".into(), verified: false, rule: None, ..Default::default() },
            Finding { file: "a.js".into(), line: None, severity: "low".into(), title: "".into(), detail: "".into(), evidence: "x = 1".into(), verified: false, rule: None, ..Default::default() },
        ];
        verify(&mut v, &files);
        assert!(v[0].verified && v[1].verified);
    }

    #[test]
    fn verify_spec_checks_exact_quotes() {
        let spec = "行A: 認証仕様\n行B: 中間の処理\n行C: 自動延長は行わない。";
        let mut v = vec![
            Finding {
                file: "src/auth.rs".into(),
                spec_quote: Some("行A: 認証仕様".into()),
                ..Default::default()
            },
            Finding {
                file: "src/auth.rs".into(),
                spec_quote: Some("存在しない仕様の引用".into()),
                ..Default::default()
            },
            Finding {
                file: "src/auth.rs".into(),
                spec_quote: None,
                ..Default::default()
            },
            Finding {
                file: "src/auth.rs".into(),
                spec_quote: Some("   ".into()),
                ..Default::default()
            },
            // 離れた行を並べた偽の引用（行A と 行C）は不一致（false）になること
            Finding {
                file: "src/auth.rs".into(),
                spec_quote: Some("行A: 認証仕様\n行C: 自動延長は行わない。".into()),
                ..Default::default()
            },
        ];
        verify_spec(&mut v, spec);
        assert_eq!(v[0].spec_verified, Some(true), "完全一致する引用は照合成功");
        assert_eq!(v[1].spec_verified, Some(false), "設計書に無い引用は不一致");
        assert_eq!(v[2].spec_verified, Some(false), "引用がないものは不一致");
        assert_eq!(v[3].spec_verified, Some(false), "空白のみの引用は不一致");
        assert_eq!(v[4].spec_verified, Some(false), "飛び飛びの行を合成した引用は不一致");
    }

    #[test]
    fn parse_and_verify_spec_quotes_end_to_end() {
        let json_text = r#"```json
{
  "findings": [
    {
      "file": "src/auth.rs",
      "line": 10,
      "severity": "high",
      "title": "セッション延長の仕様違反",
      "detail": "仕様では自動延長不可と規定されています",
      "evidence": "session.extend()",
      "spec_quote": "自動延長は不可とする。"
    },
    {
      "file": "src/auth.rs",
      "line": 20,
      "severity": "medium",
      "title": "でっち上げの引用",
      "detail": "架空のルール",
      "evidence": "let x = 1;",
      "spec_quote": "設計書に存在しない架空の文言"
    },
    {
      "file": "src/auth.rs",
      "line": 30,
      "severity": "low",
      "title": "空の引用",
      "detail": "引用なし",
      "evidence": "let y = 2;",
      "spec_quote": ""
    },
    {
      "file": "src/auth.rs",
      "line": 40,
      "severity": "low",
      "title": "引用欄なし",
      "detail": "spec_quote フィールド自体がない",
      "evidence": "let z = 3;"
    }
  ]
}
```"#;
        let mut findings = parse(json_text).unwrap();
        assert_eq!(findings.len(), 4);
        assert_eq!(findings[0].spec_quote.as_deref(), Some("自動延長は不可とする。"));
        assert_eq!(findings[1].spec_quote.as_deref(), Some("設計書に存在しない架空の文言"));
        assert_eq!(findings[2].spec_quote, None, "空文字は None に正規化される");
        assert_eq!(findings[3].spec_quote, None, "欄なしは None になる");

        let spec_content = "# 認証仕様\nセッションは発行後15分で破棄し、自動延長は不可とする。\n";
        verify_spec(&mut findings, spec_content);

        assert_eq!(findings[0].spec_verified, Some(true), "実在する原文引用は true");
        assert_eq!(findings[1].spec_verified, Some(false), "でっち上げ引用は false");
        assert_eq!(findings[2].spec_verified, Some(false), "空引用は false");
        assert_eq!(findings[3].spec_verified, Some(false), "引用欄なしは false");
    }

    fn quoting(q: Option<&str>) -> Finding {
        Finding { spec_quote: q.map(String::from), ..Default::default() }
    }

    #[test]
    fn verify_specs_matches_any_document_and_names_the_source() {
        let a = "# 要件\n自動延長は行わない。";
        let b = "# 設計\nセッションは 15 分で失効する。";
        let mut v = vec![
            quoting(Some("自動延長は行わない。")),
            quoting(Some("セッションは 15 分で失効する。")),
            quoting(Some("どこにも無い引用")),
            quoting(None),
        ];
        verify_specs(&mut v, &[("req.md", a), ("design.md", b)]);
        assert_eq!((v[0].spec_verified, v[0].spec_source.as_deref()), (Some(true), Some("req.md")));
        assert_eq!((v[1].spec_verified, v[1].spec_source.as_deref()), (Some(true), Some("design.md")), "2 件目の文書の原文でも成功し、その文書名が付く");
        assert_eq!((v[2].spec_verified, v[2].spec_source.as_deref()), (Some(false), None));
        assert_eq!((v[3].spec_verified, v[3].spec_source.as_deref()), (Some(false), None));
    }

    #[test]
    fn verify_specs_rejects_a_quote_that_spans_two_documents() {
        let a = "前の文書の末尾の行";
        let b = "後ろの文書の先頭の行";
        let mut v = vec![quoting(Some("前の文書の末尾の行\n後ろの文書の先頭の行")), quoting(Some("前の文書の末尾の行後ろの文書の先頭の行"))];
        verify_specs(&mut v, &[("a.md", a), ("b.md", b)]);
        assert_eq!(v[0].spec_verified, Some(false), "文書をまたぐ引用は不一致");
        assert_eq!(v[1].spec_verified, Some(false), "つなげた引用も不一致");
    }

    #[test]
    fn verify_specs_prefers_the_first_document_when_both_contain_the_quote() {
        let mut v = vec![quoting(Some("同じ原文"))];
        verify_specs(&mut v, &[("first.md", "x 同じ原文 x"), ("second.md", "y 同じ原文 y")]);
        assert_eq!(v[0].spec_source.as_deref(), Some("first.md"));
    }

    #[test]
    fn verify_specs_with_one_document_agrees_with_verify_spec() {
        let text = "行A: 認証仕様\n行B: 中間\n行C: 延長は行わない。";
        for q in [Some("行A: 認証仕様"), Some("存在しない"), Some("  "), None, Some("行A: 認証仕様\n行C: 延長は行わない。")] {
            let mut one = vec![quoting(q)];
            let mut many = vec![quoting(q)];
            verify_spec(&mut one, text);
            verify_specs(&mut many, &[("s.md", text)]);
            assert_eq!(one[0].spec_verified, many[0].spec_verified, "{q:?}");
        }
    }

    fn sev(severity: &str, verified: bool) -> Finding {
        Finding { severity: severity.into(), verified, ..Default::default() }
    }

    #[test]
    fn blocking_counts_only_verified_findings_at_or_above_the_threshold() {
        let v = vec![sev("high", true), sev("medium", true), sev("low", true), sev("high", false)];
        assert_eq!(blocking(&v, Severity::High).count, 1, "verified の high だけ");
        assert_eq!(blocking(&v, Severity::Medium).count, 2, "medium 以上");
        assert_eq!(blocking(&v, Severity::Low).count, 3, "verified の全部。根拠不一致は数えない");
    }

    #[test]
    fn blocking_does_not_count_unverified_findings_even_when_high() {
        let v = vec![sev("high", false), sev("high", false)];
        assert_eq!(blocking(&v, Severity::High), Blocking::default());
    }

    #[test]
    fn blocking_counts_unknown_severities_as_low_and_reports_each_value_once() {
        let v = vec![sev("critical", true), sev("critical", true), sev("blocker", false), sev("high", true)];
        let b = blocking(&v, Severity::High);
        assert_eq!(b.count, 1, "critical は low 扱い。high だけが数えられる");
        assert_eq!(b.unknown_severities, vec!["critical", "blocker"], "重複なし・出てきた順。根拠不一致の値も拾う");
        assert_eq!(blocking(&v, Severity::Low).count, 3, "low のしきい値では、critical も数えられる（verified の 3 件）");
    }

    #[test]
    fn an_empty_severity_is_low_after_parse_and_never_blocks_at_high() {
        let text = r#"{"findings":[{"file":"a","severity":"","title":"t","evidence":"e"},{"file":"a","title":"t","evidence":"e"}]}"#;
        let mut v = parse(text).unwrap();
        assert!(v.iter().all(|f| f.severity == "low"));
        for f in v.iter_mut() {
            f.verified = true;
        }
        let b = blocking(&v, Severity::High);
        assert_eq!(b, Blocking::default(), "空は low。警告も出ない");
        assert_eq!(blocking(&v, Severity::Low).count, 2);
    }

    #[test]
    fn severity_parse_accepts_only_the_three_lowercase_values() {
        assert_eq!(Severity::parse("high"), Some(Severity::High));
        assert_eq!(Severity::parse("medium"), Some(Severity::Medium));
        assert_eq!(Severity::parse("low"), Some(Severity::Low));
        for bad in ["", "HIGH", "critical", " high"] {
            assert_eq!(Severity::parse(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn spec_source_is_absent_in_old_json_and_not_written_when_none() {
        let old = r#"{"file":"a","line":null,"severity":"low","title":"t","detail":"d","evidence":"e"}"#;
        let f: Finding = serde_json::from_str(old).unwrap();
        assert_eq!(f.spec_source, None);
        assert!(!serde_json::to_string(&f).unwrap().contains("spec_source"));
    }
}

#[cfg(test)]
mod evidence_scope_tests {
    use super::*;

    /// デモのリポジトリと同じ形の差分（`git diff` の出力）。新しい側の行: 6 = `def list_users`、8 = `return db.query`、11 = `def delete_user`（文脈）、12 = `DELETE`。
    const DEMO: &str = "diff --git a/app/users.py b/app/users.py
index 1111111..2222222 100644
--- a/app/users.py
+++ b/app/users.py
@@ -3,9 +3,10 @@
 log = logging.getLogger(\"users\")
 
 
-def list_users(db, page=1):
+def list_users(db):
+    # simpler: return everyone
+    return db.query(\"SELECT id, name FROM users WHERE deleted_at IS NULL\")
 
 
 def delete_user(db, user_id):
-    db.execute(\"UPDATE users SET deleted_at = now() WHERE id = ?\", user_id)
+    db.execute(\"DELETE FROM users WHERE id = ?\", user_id)
";

    fn demo() -> Vec<FileDiff> {
        vec![FileDiff { path: "app/users.py".into(), bytes: DEMO.len(), text: DEMO.into() }]
    }

    fn check(evidence: &str, claimed: Option<u32>) -> Finding {
        let mut v = vec![Finding { file: "app/users.py".into(), line: claimed, severity: "high".into(), evidence: evidence.into(), ..Default::default() }];
        verify(&mut v, &demo());
        v.remove(0)
    }

    #[test]
    fn quote_on_an_added_line_is_added_and_the_line_comes_from_its_position() {
        // モデルの申告（7）は、1 行ずれている。実際は 8 行目
        let f = check("return db.query(\"SELECT id, name FROM users WHERE deleted_at IS NULL\")", Some(7));
        assert!(f.verified);
        assert_eq!(f.evidence_scope, Some(EvidenceScope::Added));
        assert_eq!(f.line, Some(8));
        let f = check("db.execute(\"DELETE FROM users WHERE id = ?\", user_id)", Some(11));
        assert_eq!((f.verified, f.evidence_scope, f.line), (true, Some(EvidenceScope::Added), Some(12)));
    }

    #[test]
    fn quote_on_a_removed_line_is_matched_but_not_added_and_has_no_line() {
        let f = check("db.execute(\"UPDATE users SET deleted_at = now() WHERE id = ?\", user_id)", Some(12));
        assert!(f.verified, "削除行の引用は、根拠不一致（幻覚）にはしない");
        assert_eq!(f.evidence_scope, Some(EvidenceScope::RemovedOrContext));
        assert_eq!(f.line, None, "削除行は、新しい側の行番号を持たない");
    }

    #[test]
    fn quote_on_a_context_line_is_not_added_and_keeps_its_new_side_line() {
        let f = check("def delete_user(db, user_id):", None);
        assert_eq!((f.verified, f.evidence_scope, f.line), (true, Some(EvidenceScope::RemovedOrContext), Some(11)));
    }

    #[test]
    fn header_lines_are_not_evidence() {
        for ev in ["+++ b/app/users.py", "--- a/app/users.py", "diff --git a/app/users.py b/app/users.py", "index 1111111..2222222 100644"] {
            let f = check(ev, Some(1));
            assert!(!f.verified, "ヘッダー行だけにある引用は一致にしない: {ev}");
            assert_eq!((f.evidence_scope, f.line), (None, None));
        }
    }

    #[test]
    fn a_quote_that_is_not_in_the_diff_is_unverified_and_the_claimed_line_is_dropped() {
        let f = check("eval(request.body.code)", Some(5));
        assert_eq!((f.verified, f.evidence_scope, f.line), (false, None, None));
        let f = check("", Some(5));
        assert_eq!((f.verified, f.line), (false, None));
    }

    #[test]
    fn a_quote_with_the_diff_marker_still_matches_the_added_line() {
        let f = check("+    db.execute(\"DELETE FROM users WHERE id = ?\", user_id)", None);
        assert_eq!((f.verified, f.evidence_scope, f.line), (true, Some(EvidenceScope::Added), Some(12)));
    }

    #[test]
    fn multi_line_quote_is_added_when_any_line_is_on_an_added_line() {
        // 2 行とも追加行（連続していなくてもよい）
        let f = check("def list_users(db):\n    return db.query(\"SELECT id, name FROM users WHERE deleted_at IS NULL\")", None);
        assert_eq!((f.verified, f.evidence_scope, f.line), (true, Some(EvidenceScope::Added), Some(6)));
        // 追加行を 1 行でも含めば、追加行の一致（文脈行を含むだけで、追加行の指摘が「追加行ではない」扱いにならない）
        let f = check("def list_users(db):\ndef delete_user(db, user_id):", None);
        assert_eq!((f.verified, f.evidence_scope, f.line), (true, Some(EvidenceScope::Added), Some(6)));
        // 文脈行が先で、追加行が後でも、追加行の一致。行番号は、追加行に当たった引用行から求める
        let f = check("def delete_user(db, user_id):\n    db.execute(\"DELETE FROM users WHERE id = ?\", user_id)", None);
        assert_eq!((f.verified, f.evidence_scope, f.line), (true, Some(EvidenceScope::Added), Some(12)));
        // 削除行と文脈行だけなら、追加行の一致ではない
        let f = check("def delete_user(db, user_id):\n    db.execute(\"UPDATE users SET deleted_at = now() WHERE id = ?\", user_id)", None);
        assert_eq!((f.verified, f.evidence_scope), (true, Some(EvidenceScope::RemovedOrContext)));
        // 1 行でも、本文に無ければ不一致
        let f = check("def list_users(db):\neval(x)", None);
        assert!(!f.verified);
    }

    #[test]
    fn same_text_on_several_added_lines_picks_the_one_nearest_to_the_claim() {
        let text = "diff --git a/a.rs b/a.rs\n--- a/a.rs\n+++ b/a.rs\n@@ -1,0 +1,30 @@\n+foo();\n+x\n+x\n+x\n+x\n+x\n+x\n+x\n+x\n+x\n+x\n+x\n+x\n+x\n+x\n+x\n+x\n+x\n+x\n+x\n+x\n+x\n+x\n+x\n+x\n+x\n+x\n+x\n+x\n+foo();\n";
        let files = vec![FileDiff { path: "a.rs".into(), bytes: text.len(), text: text.into() }];
        let at = |claimed: Option<u32>| {
            let mut v = vec![Finding { file: "a.rs".into(), line: claimed, evidence: "foo();".into(), ..Default::default() }];
            verify(&mut v, &files);
            v[0].line
        };
        assert_eq!(at(Some(28)), Some(30), "申告に近い方");
        assert_eq!(at(Some(2)), Some(1));
        assert_eq!(at(None), Some(1), "申告が無ければ最初の 1 件");
    }

    #[test]
    fn a_new_file_diff_has_every_line_added_with_line_numbers() {
        let text = crate::snapshot::new_file_diff("n.rs", b"fn a() {}\nfn b() {}\n", false);
        let files = vec![FileDiff { path: "n.rs".into(), bytes: text.len(), text }];
        let mut v = vec![Finding { file: "n.rs".into(), line: Some(1), evidence: "fn b() {}".into(), ..Default::default() }];
        verify(&mut v, &files);
        assert_eq!((v[0].verified, v[0].evidence_scope, v[0].line), (true, Some(EvidenceScope::Added), Some(2)));
    }

    #[test]
    fn a_deleted_file_only_has_removed_lines() {
        let text = "diff --git a/d.rs b/d.rs\ndeleted file mode 100644\n--- a/d.rs\n+++ /dev/null\n@@ -1,2 +0,0 @@\n-fn a() {}\n-fn b() {}\n".to_string();
        let files = vec![FileDiff { path: "d.rs".into(), bytes: text.len(), text }];
        let mut v = vec![Finding { file: "d.rs".into(), line: Some(1), evidence: "fn b() {}".into(), ..Default::default() }];
        verify(&mut v, &files);
        assert_eq!((v[0].verified, v[0].evidence_scope, v[0].line), (true, Some(EvidenceScope::RemovedOrContext), None));
    }

    #[test]
    fn text_that_is_not_a_diff_is_treated_as_added_without_line_numbers() {
        let files = vec![FileDiff { path: "a.md".into(), bytes: 10, text: "just text\nmore text\n".into() }];
        let mut v = vec![Finding { file: "a.md".into(), line: Some(9), evidence: "more text".into(), ..Default::default() }];
        verify(&mut v, &files);
        assert_eq!((v[0].verified, v[0].evidence_scope, v[0].line), (true, Some(EvidenceScope::Added), None));
    }

    #[test]
    fn an_old_record_without_the_field_still_loads_and_none_is_not_written() {
        let old = r#"{"file":"a","line":3,"severity":"high","title":"t","detail":"d","evidence":"e","verified":true}"#;
        let f: Finding = serde_json::from_str(old).unwrap();
        assert_eq!((f.verified, f.evidence_scope), (true, None));
        assert!(!serde_json::to_string(&f).unwrap().contains("evidence_scope"));
        let mut g = f.clone();
        g.evidence_scope = Some(EvidenceScope::RemovedOrContext);
        let j = serde_json::to_string(&g).unwrap();
        assert!(j.contains("\"evidence_scope\":\"removed_or_context\""));
        assert_eq!(serde_json::from_str::<Finding>(&j).unwrap().evidence_scope, Some(EvidenceScope::RemovedOrContext));
    }

    #[test]
    fn fail_on_counts_every_verified_finding_whatever_line_the_quote_is_on() {
        let mk = |verified: bool, scope: Option<EvidenceScope>| Finding { severity: "high".into(), verified, evidence_scope: scope, ..Default::default() };
        let v = vec![
            mk(true, Some(EvidenceScope::Added)),
            mk(true, None), // 古い記録・ツール実行型の指摘
            mk(true, Some(EvidenceScope::RemovedOrContext)), // 「検証を消した」指摘。削除行の引用でも止める
            mk(false, None),                                 // 根拠不一致は数えない
        ];
        assert_eq!(blocking(&v, Severity::High).count, 3);
    }

    fn one_file(path: &str, text: &str) -> FileDiff {
        FileDiff { path: path.into(), bytes: text.len(), text: text.into() }
    }

    fn line_of(files: &[FileDiff], file: &str, claimed: Option<u32>, ev: &str) -> (bool, Option<EvidenceScope>, Option<u32>) {
        let mut v = vec![Finding { file: file.into(), line: claimed, evidence: ev.into(), ..Default::default() }];
        verify(&mut v, files);
        (v[0].verified, v[0].evidence_scope, v[0].line)
    }

    #[test]
    fn a_context_line_is_preferred_over_a_removed_line_for_the_line_number() {
        // 同じ文言が、削除行（先）と文脈行（後）にある。行番号は、文脈行の新しい側のもの
        let removed_first = "diff --git a/a.rs b/a.rs\n--- a/a.rs\n+++ b/a.rs\n@@ -1,3 +1,2 @@\n-foo();\n foo();\n bar();\n";
        let files = vec![one_file("a.rs", removed_first)];
        assert_eq!(line_of(&files, "a.rs", None, "foo();"), (true, Some(EvidenceScope::RemovedOrContext), Some(1)));
        // 文脈行が先、削除行が後でも同じ
        let context_first = "diff --git a/a.rs b/a.rs\n--- a/a.rs\n+++ b/a.rs\n@@ -1,3 +1,2 @@\n foo();\n-foo();\n bar();\n";
        let files = vec![one_file("a.rs", context_first)];
        assert_eq!(line_of(&files, "a.rs", None, "foo();"), (true, Some(EvidenceScope::RemovedOrContext), Some(1)));
        // 削除行しか無ければ、行番号は出さない
        let only_removed = "diff --git a/a.rs b/a.rs\n--- a/a.rs\n+++ b/a.rs\n@@ -1,2 +1,1 @@\n-foo();\n bar();\n";
        let files = vec![one_file("a.rs", only_removed)];
        assert_eq!(line_of(&files, "a.rs", Some(1), "foo();"), (true, Some(EvidenceScope::RemovedOrContext), None));
    }

    #[test]
    fn with_same_named_files_the_one_with_an_added_match_wins_in_either_order() {
        // `x.rs` は、dir1 では削除行、dir2 では追加行にだけ引用がある
        let removed = "diff --git a/dir1/x.rs b/dir1/x.rs\n--- a/dir1/x.rs\n+++ b/dir1/x.rs\n@@ -1,2 +1,1 @@\n-foo();\n bar();\n";
        let added = "diff --git a/dir2/x.rs b/dir2/x.rs\n--- a/dir2/x.rs\n+++ b/dir2/x.rs\n@@ -1,1 +1,2 @@\n bar();\n+foo();\n";
        let a_then_r = vec![one_file("dir2/x.rs", added), one_file("dir1/x.rs", removed)];
        let r_then_a = vec![one_file("dir1/x.rs", removed), one_file("dir2/x.rs", added)];
        for files in [&a_then_r, &r_then_a] {
            assert_eq!(line_of(files, "x.rs", None, "foo();"), (true, Some(EvidenceScope::Added), Some(2)), "追加行の一致を選び、行番号がつく");
        }
    }
}
