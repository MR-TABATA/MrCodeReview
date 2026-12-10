//! パスごとのレビュー指示（`<repo>/.mrcodereview/instructions/<id>.md`）。
//!
//! 先頭のマーカー `<!-- paths: migrations/**, **/*.sql -->` の glob が、差分のファイルに当たったときだけ、
//! 残りの本文を、走らせる観点のプロンプトに足す。観点の数も、LLM の呼び出し回数も変えない。
//!
//! この層は、ファイルの内容（文字列）を受け取って、解釈・照合・組み立てだけをする。ファイルの読み込みと、
//! 信頼の確認は、呼び出し側が受け持つ（確認のためのハッシュと、プロンプトに入れる内容を、同じ読み込みから取るため）。
//!
//! glob の文法（最小）:
//! - 基準は、リポジトリの根からの相対パス。区切りは `/`。大文字小文字は区別する
//! - `*` は `/` を越えない 0 文字以上、`**` は 0 個以上のディレクトリ、`?` は `/` 以外の 1 文字
//! - 末尾が `/` のものは、`**` を付けたものと同じ
//! - `{a,b}`・`[abc]`・先頭の `!` には対応しない。文字のまま照合し（実質、何にも当たらない）、警告を返す

use crate::i18n::{fill, Lang};
use glob::{MatchOptions, Pattern};
use std::path::Path;

/// 指示のマーカーの書き出し。
pub const PATHS_MARKER_PREFIX: &str = "<!-- paths:";

/// 指示ファイルがシンボリックリンクだったときに、内容の代わりに入れる印（リンク先は読まない）。
/// リンク先は、リポジトリの外の、秘密のファイルかもしれない。プロンプトにも、確認のハッシュにも、リンク先の中身を入れない。
pub const SYMLINK_SENTINEL: &str = "<!-- mrcr: symlink, not read -->";

/// 指示 1 件の本文の長さの上限（文字数）。未計測の暫定値。超えた指示は、切り詰めず、使わない。
pub const MAX_BODY_CHARS: usize = 4000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Instruction {
    /// ファイル名（拡張子なし・小文字）。
    pub id: String,
    pub globs: Vec<Glob>,
    /// マーカーより後ろの本文（前後の空白は取り除く）。
    pub body: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Glob {
    /// 書かれたとおりの文字（前後の空白は取り除いてある）。
    pub raw: String,
    kind: GlobKind,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum GlobKind {
    /// 対応する記法。末尾 `/` は `**` を足した形で持つ。
    Pattern(String),
    /// 対応しない記法。文字のまま、パスと等しいときだけ当たる。
    Literal,
}

/// 読み込みの結果。使えた指示と、使わなかった・気になった点（ログに出す文）。
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Loaded {
    pub instructions: Vec<Instruction>,
    pub notes: Vec<String>,
}

/// 当たった指示。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Matched {
    pub id: String,
    pub body: String,
    /// この指示の glob に当たった、差分のファイル（昇順・重複なし）。
    pub files: Vec<String>,
}

/// `<repo>/.mrcodereview/instructions/*.md` を読む。`(id, 内容)` を id の昇順で返す。
pub fn instruction_files(repo: &Path) -> Vec<(String, String)> {
    let dir = repo.join(".mrcodereview").join("instructions");
    let mut out = Vec::new();
    let Ok(entries) = std::fs::read_dir(&dir) else {
        return out;
    };
    for e in entries.flatten() {
        let p = e.path();
        if p.extension().and_then(|s| s.to_str()) != Some("md") {
            continue;
        }
        let Some(stem) = p.file_stem().and_then(|s| s.to_str()) else {
            continue;
        };
        let id = stem.trim().to_lowercase();
        if id.is_empty() {
            continue;
        }
        // シンボリックリンクは、リンク先を読まない。ファイルとしては残し（確認の一覧に出る）、使わない理由を `load` が出す
        if std::fs::symlink_metadata(&p).map(|m| m.file_type().is_symlink()).unwrap_or(true) {
            out.push((id, SYMLINK_SENTINEL.to_string()));
            continue;
        }
        if let Ok(content) = std::fs::read_to_string(&p) {
            out.push((id, content));
        }
    }
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

/// 先頭のマーカーを取り出す。`(glob の並び（マーカー内の文字）, 本文)`。
///
/// 「先頭」は、BOM と先頭の空白・空行を読み飛ばした最初の行。その行が `<!-- paths:` で始まり、同じ行の `-->` で閉じる。
/// マーカーより前に見出しなどがあるものは、マーカー無しとして扱う。
fn split_marker(text: &str) -> Option<(&str, &str)> {
    let t = text.strip_prefix('\u{feff}').unwrap_or(text).trim_start();
    let first_end = t.find('\n').unwrap_or(t.len());
    let line = &t[..first_end];
    let rest = t.get(first_end..).unwrap_or("");
    let inner = line.trim_end().strip_prefix(PATHS_MARKER_PREFIX)?.strip_suffix("-->")?;
    Some((inner, rest))
}

fn classify(raw: &str) -> Option<Glob> {
    let raw = raw.trim();
    if raw.is_empty() {
        return None;
    }
    let unsupported = raw.starts_with('!') || raw.contains('[') || raw.contains('{');
    let kind = if unsupported {
        GlobKind::Literal
    } else {
        let pat = if raw.ends_with('/') { format!("{raw}**") } else { raw.to_string() };
        // `a**b` や `***` のように、`glob` が受け付けない形は、対応しない記法として扱う。
        match Pattern::new(&pat) {
            Ok(_) => GlobKind::Pattern(pat),
            Err(_) => GlobKind::Literal,
        }
    };
    Some(Glob { raw: raw.to_string(), kind })
}

fn is_unsupported(g: &Glob) -> bool {
    g.kind == GlobKind::Literal
}

const MATCH: MatchOptions = MatchOptions { case_sensitive: true, require_literal_separator: true, require_literal_leading_dot: false };

impl Glob {
    pub fn matches(&self, path: &str) -> bool {
        match &self.kind {
            GlobKind::Pattern(p) => Pattern::new(p).map(|p| p.matches_with(path, MATCH)).unwrap_or(false),
            GlobKind::Literal => self.raw == path,
        }
    }
}

/// 指示ファイルの内容の並び（`(id, 内容)`）を解釈する。使わないものは、理由を `notes` に出す（黙って捨てない）。
pub fn load(files: &[(String, String)], lang: Lang) -> Loaded {
    let t = &lang.texts().instr;
    let mut out = Loaded::default();
    for (id, text) in files {
        if text == SYMLINK_SENTINEL {
            out.notes.push(fill(t.symlink, &[("id", id)]));
            continue;
        }
        let Some((inner, body)) = split_marker(text) else {
            out.notes.push(fill(t.no_marker, &[("id", id)]));
            continue;
        };
        let globs: Vec<Glob> = inner.split(',').filter_map(classify).collect();
        if globs.is_empty() {
            out.notes.push(fill(t.no_globs, &[("id", id)]));
            continue;
        }
        let body = body.trim();
        if body.is_empty() {
            out.notes.push(fill(t.empty, &[("id", id)]));
            continue;
        }
        let len = body.chars().count();
        if len > MAX_BODY_CHARS {
            out.notes.push(fill(t.too_long, &[("id", id), ("len", &len.to_string()), ("max", &MAX_BODY_CHARS.to_string())]));
            continue;
        }
        for g in globs.iter().filter(|g| is_unsupported(g)) {
            out.notes.push(fill(t.unsupported_glob, &[("id", id), ("glob", &g.raw), ("syntax", "`{a,b}`")]));
        }
        out.instructions.push(Instruction { id: id.clone(), globs, body: body.to_string() });
    }
    out.instructions.sort_by(|a, b| a.id.cmp(&b.id));
    out
}

/// 差分のファイル（リポジトリの根からの相対パス。名前変更は変更後、削除は削除前）に当たる指示を、id の昇順で返す。
pub fn matching(loaded: &Loaded, changed: &[String]) -> Vec<Matched> {
    let mut out = Vec::new();
    for ins in &loaded.instructions {
        let mut files: Vec<String> = changed.iter().filter(|p| ins.globs.iter().any(|g| g.matches(p))).cloned().collect();
        files.sort();
        files.dedup();
        if !files.is_empty() {
            out.push(Matched { id: ins.id.clone(), body: ins.body.clone(), files });
        }
    }
    out
}

/// レビューのプロンプトに足す、パスごとの指示のブロックと、ログに出す文。
///
/// **確認が済んでいないリポジトリでは、何も足さない**（空文字）。使わなかったことの案内は、`Gate::notes` が出す。
/// 指示の読み込みは、`gate.files`（確認のハッシュを取ったのと同じ読み込み）から行う。
/// `changed` は、差分のファイル（リポジトリの根からの相対パス）。
pub fn block_for(gate: &crate::trust::Gate, changed: &[String], lang: &str) -> (String, Vec<String>) {
    if !gate.allowed() {
        return (String::new(), Vec::new());
    }
    let loaded = load(&gate.files.instructions, Lang::from_code(lang).unwrap_or_default());
    let block = render(&matching(&loaded, changed), lang);
    (block, loaded.notes)
}

/// 見出しに並べるファイル名の上限。超えた分は「ほか N 件」にまとめる。
const MAX_HEADING_FILES: usize = 20;

/// 当たった指示を、プロンプトに足す文字列にする。当たった指示が無ければ空文字。
///
/// 指示ごとに見出しをつけ、見出しに、その指示の glob に当たったファイル名を並べる
/// （差分に別のファイルも含まれるとき、関係ないファイルに指示が効かないようにするため）。
pub fn render(matched: &[Matched], lang: &str) -> String {
    let en = crate::i18n::Lang::from_code(lang).unwrap_or_default() == crate::i18n::Lang::En;
    let mut out = String::new();
    for m in matched {
        let shown: Vec<&str> = m.files.iter().take(MAX_HEADING_FILES).map(|s| s.as_str()).collect();
        let more = m.files.len().saturating_sub(MAX_HEADING_FILES);
        let list = shown.join(", ");
        let heading = if en {
            let tail = if more > 0 { format!(", and {more} more") } else { String::new() };
            format!("## Path-specific instruction `{}` (applies to: {list}{tail})", m.id)
        } else {
            let tail = if more > 0 { format!("、ほか {more} 件") } else { String::new() };
            format!("## パスごとの指示 `{}`（対象: {list}{tail}）", m.id)
        };
        out.push_str(&format!("{heading}\n\n{}\n\n", m.body));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn glob(s: &str) -> Glob {
        classify(s).unwrap()
    }

    #[test]
    fn three_kinds_of_glob_match_and_do_not_match() {
        // ディレクトリ
        assert!(glob("migrations/**").matches("migrations/a.sql"));
        assert!(glob("migrations/**").matches("migrations/x/y/a.sql"));
        assert!(!glob("migrations/**").matches("other/migrations/a.sql"));
        // ファイルの種類
        assert!(glob("**/*.sql").matches("a.sql"));
        assert!(glob("**/*.sql").matches("db/x/a.sql"));
        assert!(!glob("**/*.sql").matches("db/a.rs"));
        // 範囲
        assert!(glob("api/**").matches("api/v1/h.rs"));
        assert!(!glob("api/**").matches("apix/h.rs"));
    }

    #[test]
    fn grammar_star_question_case_and_trailing_slash() {
        assert!(glob("src/*.rs").matches("src/a.rs"));
        assert!(!glob("src/*.rs").matches("src/x/a.rs"), "`*` は `/` を越えない");
        assert!(glob("a/**/b").matches("a/b"), "`**` は 0 個のディレクトリにも当たる");
        assert!(glob("a/**/b").matches("a/x/y/b"));
        assert!(glob("a?c").matches("abc"));
        assert!(!glob("a?c").matches("a/c"), "`?` は `/` に当たらない");
        assert!(!glob("**/*.sql").matches("a.SQL"), "大文字小文字は区別する");
        assert!(glob("migrations/").matches("migrations/a.sql"), "末尾 `/` は `**` と同じ");
        assert!(glob("migrations/").matches("migrations/x/a.sql"));
        assert!(!glob("migrations/").matches("migrations"));
    }

    #[test]
    fn unsupported_syntax_matches_nothing_but_the_literal_text() {
        for raw in ["{a,b}.rs", "[ab].rs", "!src/**", "a**b"] {
            let g = glob(raw);
            assert!(is_unsupported(&g), "{raw}");
            assert!(!g.matches("a.rs"), "{raw}");
            assert!(!g.matches("b.rs"), "{raw}");
            assert!(g.matches(raw), "文字のまま照合: {raw}");
        }
    }

    #[test]
    fn marker_is_read_from_the_head_only() {
        let ok = |t: &str| split_marker(t).is_some();
        assert!(ok("<!-- paths: a/** -->\nbody"));
        assert!(ok("\n\n  <!-- paths: a/** -->\nbody"), "先頭の空行・空白は読み飛ばす");
        assert!(ok("\u{feff}<!-- paths: a/** -->\nbody"), "BOM は読み飛ばす");
        assert!(!ok("# 見出し\n<!-- paths: a/** -->\nbody"), "マーカーより前に見出しがあれば、マーカー無し");
        assert!(!ok("body\n<!-- paths: a/** -->"));
        assert!(!ok("<!-- paths: a/**\nbody -->"), "同じ行で閉じていないものは、マーカーではない");
        assert!(!ok("<!-- spec -->\nbody"));
    }

    fn files(items: &[(&str, &str)]) -> Vec<(String, String)> {
        items.iter().map(|(i, t)| (i.to_string(), t.to_string())).collect()
    }

    #[test]
    fn load_skips_files_without_marker_and_says_so() {
        let l = load(&files(&[("nomark", "ただの文書\n"), ("sql", "<!-- paths: **/*.sql -->\n破壊的な変更を見る\n")]), Lang::Ja);
        assert_eq!(l.instructions.len(), 1);
        assert_eq!(l.instructions[0].id, "sql");
        assert_eq!(l.instructions[0].body, "破壊的な変更を見る");
        assert_eq!(l.notes.len(), 1);
        assert!(l.notes[0].contains("`nomark`") && l.notes[0].contains("マーカー"));
    }

    #[test]
    fn load_reports_empty_globs_empty_body_and_unsupported_syntax() {
        let l = load(&files(&[
            ("noglob", "<!-- paths: , -->\nbody\n"),
            ("nobody", "<!-- paths: a/** -->\n  \n"),
            ("brace", "<!-- paths: {a,b}/** -->\nbody\n"),
        ]), Lang::Ja);
        assert_eq!(l.instructions.iter().map(|i| i.id.as_str()).collect::<Vec<_>>(), vec!["brace"]);
        assert!(l.notes.iter().any(|n| n.contains("`noglob`")));
        assert!(l.notes.iter().any(|n| n.contains("`nobody`")));
        assert!(l.notes.iter().any(|n| n.contains("`brace`") && n.contains("対応しない記法")));
    }

    #[test]
    fn whitespace_around_commas_is_trimmed() {
        let l = load(&files(&[("m", "<!-- paths:  migrations/** ,  **/*.sql  -->\nbody\n")]), Lang::Ja);
        let raws: Vec<_> = l.instructions[0].globs.iter().map(|g| g.raw.as_str()).collect();
        assert_eq!(raws, vec!["migrations/**", "**/*.sql"]);
    }

    #[test]
    fn body_over_the_limit_is_dropped_not_truncated() {
        let long = "あ".repeat(MAX_BODY_CHARS + 1);
        let exact = "い".repeat(MAX_BODY_CHARS);
        let l = load(&files(&[
            ("long", &format!("<!-- paths: a/** -->\n{long}")),
            ("exact", &format!("<!-- paths: a/** -->\n{exact}")),
        ]), Lang::Ja);
        assert_eq!(l.instructions.iter().map(|i| i.id.as_str()).collect::<Vec<_>>(), vec!["exact"]);
        assert!(l.notes.iter().any(|n| n.contains("`long`") && n.contains("上限")));
    }

    #[test]
    fn matching_lists_only_hit_files_sorted_by_id() {
        let l = load(&files(&[
            ("z-api", "<!-- paths: api/** -->\n入力検証\n"),
            ("a-sql", "<!-- paths: migrations/**, **/*.sql -->\n破壊的変更\n"),
            ("none", "<!-- paths: docs/** -->\n文書\n"),
        ]), Lang::Ja);
        let changed: Vec<String> = ["api/v1/h.rs", "migrations/001.sql", "db/x.sql", "api/v1/h.rs", "src/main.rs"].iter().map(|s| s.to_string()).collect();
        let m = matching(&l, &changed);
        assert_eq!(m.iter().map(|x| x.id.as_str()).collect::<Vec<_>>(), vec!["a-sql", "z-api"], "id の昇順・当たらない指示は含まない");
        assert_eq!(m[0].files, vec!["db/x.sql", "migrations/001.sql"]);
        assert_eq!(m[1].files, vec!["api/v1/h.rs"], "重複は 1 つにする");
        assert!(matching(&l, &["README.md".to_string()]).is_empty());
    }

    #[test]
    fn instruction_files_reads_only_md_sorted_and_lowercased() {
        let dir = std::env::temp_dir().join(format!("mrcr-instr-{}-{}", std::process::id(), line!()));
        let d = dir.join(".mrcodereview").join("instructions");
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("B.md"), "b").unwrap();
        std::fs::write(d.join("a.md"), "a").unwrap();
        std::fs::write(d.join("c.txt"), "c").unwrap();
        let got = instruction_files(&dir);
        std::fs::remove_dir_all(&dir).ok();
        assert_eq!(got, vec![("a".to_string(), "a".to_string()), ("b".to_string(), "b".to_string())]);
        assert!(instruction_files(Path::new("/nonexistent-mrcr-path")).is_empty());
    }

    #[test]
    fn render_puts_a_heading_with_the_hit_files_before_each_body() {
        let m = vec![Matched { id: "sql".into(), body: "破壊的変更を見る".into(), files: vec!["a.sql".into(), "b.sql".into()] }];
        let ja = render(&m, "ja");
        assert_eq!(ja, "## パスごとの指示 `sql`（対象: a.sql, b.sql）\n\n破壊的変更を見る\n\n");
        let en = render(&m, "en");
        assert!(en.starts_with("## Path-specific instruction `sql` (applies to: a.sql, b.sql)"));
        assert_eq!(render(&[], "ja"), "");
    }

    #[test]
    fn render_caps_the_files_in_the_heading() {
        let files: Vec<String> = (0..25).map(|i| format!("f{i:02}.sql")).collect();
        let m = vec![Matched { id: "sql".into(), body: "x".into(), files }];
        let ja = render(&m, "ja");
        assert!(ja.contains("f19.sql") && !ja.contains("f20.sql"));
        assert!(ja.contains("ほか 5 件"));
    }

    #[test]
    fn block_for_is_empty_unless_the_gate_allows() {
        use crate::trust::{Gate, RepoFiles, State};
        let mut g = Gate::open(Path::new("/nonexistent-data"), "/r", Path::new("/nonexistent-repo"));
        g.files = RepoFiles { recipes: Vec::new(), instructions: files(&[("sql", "<!-- paths: **/*.sql -->\n破壊的変更\n"), ("nomark", "x")]) };
        let changed = vec!["db/a.sql".to_string()];
        for st in [State::NeverConfirmed, State::Changed, State::Unreadable(crate::trust::TrustError::Serialize { cause: "x".into() })] {
            g.state = st;
            assert_eq!(block_for(&g, &changed, "ja"), (String::new(), Vec::new()));
        }
        g.state = State::Trusted;
        let (block, notes) = block_for(&g, &changed, "ja");
        assert!(block.contains("破壊的変更") && block.contains("db/a.sql"));
        assert_eq!(notes.len(), 1, "マーカーの無い指示を使わなかったことが、ログに出る");
        assert_eq!(block_for(&g, &["README.md".to_string()], "ja").0, "", "当たるファイルが無ければ、足さない");
    }

    #[cfg(unix)]
    #[test]
    fn a_symlinked_instruction_is_never_read_and_is_reported() {
        let dir = std::env::temp_dir().join(format!("mrcr-instr-link-{}", std::process::id()));
        let d = dir.join(".mrcodereview").join("instructions");
        std::fs::create_dir_all(&d).unwrap();
        let secret = dir.join("secret.txt");
        std::fs::write(&secret, "<!-- paths: ** -->\nSECRET-CONTENT\n").unwrap();
        std::os::unix::fs::symlink(&secret, d.join("leak.md")).unwrap();
        std::fs::write(d.join("ok.md"), "<!-- paths: ** -->\n通常の指示\n").unwrap();
        let got = instruction_files(&dir);
        std::fs::remove_dir_all(&dir).ok();
        assert!(got.iter().all(|(_, c)| !c.contains("SECRET-CONTENT")), "リンク先の中身は、読まない");
        let l = load(&got, Lang::Ja);
        assert_eq!(l.instructions.iter().map(|i| i.id.as_str()).collect::<Vec<_>>(), vec!["ok"]);
        assert!(l.notes.iter().any(|n| n.contains("`leak`") && n.contains("シンボリックリンク")), "{:?}", l.notes);
    }

    #[test]
    fn several_hits_come_out_in_id_order_in_the_rendered_block_whatever_the_reading_order() {
        use crate::trust::{Gate, RepoFiles, State};
        let mut g = Gate::open(Path::new("/nonexistent-data"), "/r", Path::new("/nonexistent-repo"));
        // 読み込み順は、逆順（z → m → a）
        g.files = RepoFiles {
            recipes: Vec::new(),
            instructions: files(&[
                ("z-last", "<!-- paths: **/*.sql -->\n本文Z\n"),
                ("m-mid", "<!-- paths: **/*.sql -->\n本文M\n"),
                ("a-first", "<!-- paths: **/*.sql -->\n本文A\n"),
            ]),
        };
        g.state = State::Trusted;
        let (block, _) = block_for(&g, &["db/a.sql".to_string()], "ja");
        let pos = |needle: &str| block.find(needle).unwrap_or_else(|| panic!("{needle} が無い: {block}"));
        assert!(pos("`a-first`") < pos("`m-mid`") && pos("`m-mid`") < pos("`z-last`"), "見出しは id の昇順: {block}");
        assert!(pos("本文A") < pos("本文M") && pos("本文M") < pos("本文Z"));
    }

    #[test]
    fn load_notes_in_english_have_no_japanese_and_are_the_same_notes_as_japanese() {
        let ja_chars = |s: &str| s.chars().any(|c| ('\u{3040}'..='\u{30ff}').contains(&c) || ('\u{4e00}'..='\u{9fff}').contains(&c));
        let long = "x".repeat(MAX_BODY_CHARS + 1);
        let input = files(&[
            ("nomark", "plain\n"),
            ("noglob", "<!-- paths: , -->\nbody\n"),
            ("nobody", "<!-- paths: a/** -->\n  \n"),
            ("brace", "<!-- paths: {a,b}/** -->\nbody\n"),
            ("long", &format!("<!-- paths: a/** -->\n{long}")),
            ("link", SYMLINK_SENTINEL),
        ]);
        let ja = load(&input, Lang::Ja).notes;
        let en = load(&input, Lang::En).notes;
        assert_eq!(ja.len(), 6);
        assert_eq!(ja.len(), en.len());
        for n in &en {
            assert!(!ja_chars(n), "{n}");
        }
        assert!(en.iter().any(|n| n.contains("`brace`") && n.contains("`{a,b}`")));
    }
}
