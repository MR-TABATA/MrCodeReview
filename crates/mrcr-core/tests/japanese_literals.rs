//! 日本語の直書きを、増やさないための検査（規約は、リポジトリ直下の `CLAUDE.md`）。
//!
//! 利用者に見える文は、`i18n.rs`（Rust）・`locales.ts`/`uitext.ts`（画面）の日英の表に置く。
//! ここは、ソースに残っている「日本語の文字列リテラルを含む行」を、ファイルごとに数え、
//! `ALLOWED` の上限を**超えたら落とす**。新しいファイルは、上限 0（＝日本語を直書きできない）。
//!
//! 数える範囲: `#[cfg(test)] mod` より前のコード（Rust）／テスト以外の `.ts`。
//! 数えない行: コメント、`Lang::Ja` など、日本語と英語を分けている行。
//! 数えないファイル: 下の `SKIP_FILES`（エージェント向けの出力。理由は `CLAUDE.md`）と、文言の表そのもの。
//!
//! 上限を**上げる**ときは、直書きが本当に例外（下の分類）に当たるかを確かめてから、理由を書く。
//! 直書きを減らしたときは、上限も下げる（このテストが、下げるよう促す）。

use regex::Regex;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// 数えないファイル。エージェント向けの出力（`agent_report.rs` が日本語の語を読むため、日本語のまま）。
const SKIP_FILES: &[&str] = &[
    "crates/mrcr/src/handoff_cmd.rs",
    "crates/mrcr/src/mcp_cmd.rs",
    "crates/mrcr-core/src/triage.rs",
    "crates/mrcr-core/src/handoff_api.rs",
    "app/src-tauri/src/handoff.rs",
];

/// 文言の表そのもの（日本語があるのが当然）。
const TABLE_FILES: &[&str] = &["crates/mrcr-core/src/i18n.rs", "app/src/locales.ts", "app/src/uitext.ts"];

/// 残してよい直書きの行数の上限。理由は、ファイルごと。
///
/// 分類:
/// - 開発者向けの診断（`eprintln!` の内部診断・OS の内部 API の失敗・`expect` の文言）
/// - プロンプトの一部（AI へ送る見出し・ラベル）／AI の返答を読む語
/// - モックの返答（試験用の固定の返答）
/// - 記録に保存される名前
/// - 変えると既存の環境が壊れる目印（フックのファイルの目印）
/// - 設定の項目の日本語の原文（英語は `locales.ts` にあり、別のテストが揃いを確かめる）
/// - 画面に出る可能性があり、見直しを待つもの（`snapshot.rs` の基準の件名。除外の理由は表に移した）
const ALLOWED: &[(&str, usize)] = &[
    // 開発者向けの診断（案内の表示に失敗したときの標準エラー）
    ("app/src-tauri/src/applock.rs", 1),
    // 診断（OS の内部 API・起動時の標準エラー）・保存される名前（貼り付けた要件）・プロンプトの見出し
    ("app/src-tauri/src/lib.rs", 15),
    // モックの返答・プロンプトの見出しの照合
    ("app/src-tauri/src/provider.rs", 10),
    // 内部の不変条件の expect（開発者向け）
    ("app/src-tauri/src/repodata.rs", 2),
    // 設定の項目の日本語の原文（英語は locales.ts。every_setting_and_group_has_english_text_in_locales が揃いを確かめる）
    ("app/src-tauri/src/settings.rs", 139),
    // 区切りの記号だけ
    ("app/src/batchresults.ts", 1),
    // エージェントの返答を読む語（対応した／対応しなかった）・プロンプトの雛形の検出
    ("crates/mrcr-core/src/agent_report.rs", 3),
    // 旧版の名前を消す時期の説明（定数）
    ("crates/mrcr-core/src/datadir.rs", 1),
    // 実際には起きない JSON 生成の失敗（開発者向け）
    ("crates/mrcr-core/src/format.rs", 1),
    // フックのファイルに書く目印（変えると、既存のフックを見つけられなくなる）
    ("crates/mrcr-core/src/hooks.rs", 1),
    // プロンプトの見出し
    ("crates/mrcr-core/src/instructions.rs", 2),
    // エージェント向け（handoff）と共有する読み取りの失敗
    ("crates/mrcr-core/src/notes.rs", 1),
    // モックの返答・CLI のモックの説明
    ("crates/mrcr-core/src/provider.rs", 6),
    // すでに日英の対がある行・AI へ送る文
    ("crates/mrcr-core/src/recipe_check.rs", 11),
    // プロンプトの見出し・節の文
    ("crates/mrcr-core/src/related.rs", 11),
    // 除外の理由・基準の件名（画面に出る可能性があり、見直しを待つ）
    ("crates/mrcr-core/src/snapshot.rs", 3),
    // 開発者向けの診断・保存される試験データ
    ("crates/mrcr-core/src/store.rs", 11),
    // CLI の --help の説明（日本語のままと決めた）
    ("crates/mrcr/src/args.rs", 1),
    // 標準エラーから理由を探す照合用の語
    ("crates/mrcr/src/hook_cmd.rs", 1),
    // すでに日英に分けている `recipes show` の見出し・プロンプトの見出し
    ("crates/mrcr/src/main.rs", 2),
];

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").canonicalize().expect("リポジトリの根")
}

fn collect(dir: &Path, ext: &str, out: &mut Vec<PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else { return };
    for e in rd.flatten() {
        let p = e.path();
        let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if p.is_dir() {
            if matches!(name, "node_modules" | "dist" | "target" | "tests" | ".git") {
                continue;
            }
            collect(&p, ext, out);
        } else if name.ends_with(ext) {
            out.push(p);
        }
    }
}

fn counts() -> BTreeMap<String, usize> {
    let root = root();
    let literal = Regex::new(r#""[^"\n]*[\u{3040}-\u{30ff}\u{4e00}-\u{9fff}][^"\n]*"|`[^`\n]*[\u{3040}-\u{30ff}\u{4e00}-\u{9fff}][^`\n]*`"#).unwrap();
    let paired = Regex::new(r#"Lang::Ja|if ja\b|ja \{|lang == "ja"|is_ja"#).unwrap();
    let mut files = Vec::new();
    for sub in ["crates", "app/src-tauri/src"] {
        collect(&root.join(sub), ".rs", &mut files);
    }
    collect(&root.join("app/src"), ".ts", &mut files);
    let mut out = BTreeMap::new();
    for f in files {
        let rel = f.strip_prefix(&root).unwrap().to_string_lossy().replace('\\', "/");
        if SKIP_FILES.contains(&rel.as_str()) || TABLE_FILES.contains(&rel.as_str()) || rel.ends_with(".test.ts") || rel.contains("/tests/") {
            continue;
        }
        let text = std::fs::read_to_string(&f).unwrap();
        let head = match (rel.ends_with(".rs"), text.find("#[cfg(test)]\nmod ")) {
            (true, Some(i)) => &text[..i],
            _ => &text[..],
        };
        let n = head
            .lines()
            .filter(|l| {
                let t = l.trim_start();
                literal.is_match(l) && !t.starts_with("//") && !t.starts_with('*') && !t.starts_with("/*") && !paired.is_match(l)
            })
            .count();
        if n > 0 {
            out.insert(rel, n);
        }
    }
    out
}

#[test]
fn hard_coded_japanese_literals_do_not_grow() {
    let found = counts();
    let allowed: BTreeMap<&str, usize> = ALLOWED.iter().copied().collect();
    let mut over = Vec::new();
    for (file, n) in &found {
        let max = allowed.get(file.as_str()).copied().unwrap_or(0);
        if *n > max {
            over.push(format!("{file}: {n} 行（上限 {max}）"));
        }
    }
    assert!(
        over.is_empty(),
        "日本語の直書きが増えています。利用者に見える文は、i18n.rs（画面は locales.ts）の日英の表に置いてください（CLAUDE.md）。\n例外に当たるときだけ、このファイルの ALLOWED に理由つきで足します:\n{}",
        over.join("\n")
    );
}

#[test]
fn allowed_limits_are_tight_so_removed_literals_lower_the_limit() {
    let found = counts();
    let mut loose = Vec::new();
    for (file, max) in ALLOWED {
        let n = found.get(*file).copied().unwrap_or(0);
        if n < *max {
            loose.push(format!("{file}: 実際 {n} 行・上限 {max}（上限を {n} に下げてください）"));
        }
    }
    assert!(loose.is_empty(), "直書きを減らしたので、上限も下げてください:\n{}", loose.join("\n"));
}

#[test]
fn the_skip_and_allowed_lists_name_files_that_exist() {
    let root = root();
    for f in SKIP_FILES.iter().chain(TABLE_FILES.iter()).chain(ALLOWED.iter().map(|(f, _)| f)) {
        assert!(root.join(f).exists(), "存在しないファイルが一覧にあります: {f}");
    }
}
