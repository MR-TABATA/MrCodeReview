//! リポジトリの規約（根の `CLAUDE.md`・`AGENTS.md`）を、観点 `conventions` の基準の文書として読む。
//!
//! - 読むのは、リポジトリの根の 2 ファイルだけ（あるものだけ）。サブディレクトリ・`SKILL.md`・リポジトリの外は読まない。
//! - シンボリックリンクは読まない（リンク先がリポジトリの外の秘密でも、送らないため）。読まなかった理由は、呼び出し側が出す。
//! - 使うには、信頼の確認が要る（`trust::Gate`。観点・指示の確認とは、別の記録）。
//! - 全文を送る。要約も、切り捨てもしない。上限（件数・文字数）は、設計書参照と同じで、超えたら内訳つきのエラー。

use crate::i18n::{fill, Lang};
use crate::spec::{SpecContext, SpecSource};
use std::path::Path;

/// 観点の id。`--all`・「すべて選ぶ」には含めない（選んだときだけ、規約ファイルを送るため）。
pub const RECIPE_ID: &str = "conventions";

/// 読む規約ファイル（リポジトリの根）。
pub const FILES: [&str; 2] = ["CLAUDE.md", "AGENTS.md"];

/// 根の規約ファイルを読んだ結果。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Found {
    /// `(ファイル名, 内容)`。`FILES` の順。
    pub files: Vec<(String, String)>,
    /// 読まなかったファイルと、その理由（ファイルが無いだけのものは入れない）。
    pub skipped: Vec<(String, Skip)>,
}

/// 規約ファイルを読まなかった理由。文にするのは、画面に出す直前（`Skip::message`）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Skip {
    Stat { cause: String },
    Symlink,
    NotFile,
    Empty,
    Read { cause: String },
}

impl Skip {
    pub fn message(&self, lang: Lang) -> String {
        let t = &lang.texts().conv;
        match self {
            Skip::Stat { cause } => fill(t.skip_stat, &[("cause", cause)]),
            Skip::Symlink => t.skip_symlink.to_string(),
            Skip::NotFile => t.skip_not_file.to_string(),
            Skip::Empty => t.skip_empty.to_string(),
            Skip::Read { cause } => fill(t.skip_read, &[("cause", cause)]),
        }
    }
}

pub fn read(repo: &Path) -> Found {
    let mut out = Found::default();
    for name in FILES {
        let p = repo.join(name);
        match std::fs::symlink_metadata(&p) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => out.skipped.push((name.to_string(), Skip::Stat { cause: e.to_string() })),
            Ok(m) if m.file_type().is_symlink() => {
                out.skipped.push((name.to_string(), Skip::Symlink))
            }
            Ok(m) if !m.is_file() => out.skipped.push((name.to_string(), Skip::NotFile)),
            Ok(_) => match std::fs::read_to_string(&p) {
                Ok(text) if text.trim().is_empty() => out.skipped.push((name.to_string(), Skip::Empty)),
                Ok(text) => out.files.push((name.to_string(), text)),
                Err(e) => out.skipped.push((name.to_string(), Skip::Read { cause: e.to_string() })),
            },
        }
    }
    out
}

impl Found {
    /// 確認の画面・案内に出す、送るファイルの名前と文字数。
    pub fn describe(&self, lang: Lang) -> Vec<String> {
        let tpl = lang.texts().conv.describe;
        self.files.iter().map(|(n, t)| fill(tpl, &[("name", n), ("n", &t.trim().chars().count().to_string())])).collect()
    }

    /// 読まなかった理由の文（なければ空）。
    pub fn skipped_notes(&self, lang: Lang) -> Vec<String> {
        let tpl = lang.texts().conv.note;
        self.skipped.iter().map(|(n, why)| fill(tpl, &[("name", n), ("why", &why.message(lang))])).collect()
    }
}

/// 規約ファイルを、基準の文書にする（`--spec` の分とは、呼び出し側で合わせて `spec::check_spec_set` に掛ける）。
pub fn contexts(found: &Found) -> Result<Vec<SpecContext>, crate::spec::SpecError> {
    contexts_within(found, crate::spec::MAX_SPEC_CHARS)
}

/// `contexts` の、1 件の文字数の上限を指定する形。
pub fn contexts_within(found: &Found, max_chars: usize) -> Result<Vec<SpecContext>, crate::spec::SpecError> {
    found
        .files
        .iter()
        .map(|(name, text)| SpecContext::new_within(SpecSource::File { path: name.clone(), section: None }, name.clone(), text.clone(), max_chars))
        .collect()
}

/// 観点 `conventions` を、規約ファイルが無い・使えないときに飛ばす理由。
pub fn unavailable_reason(found: &Found, lang: Lang) -> String {
    let c = &lang.texts().conv;
    let skipped = found.skipped_notes(lang);
    let base = fill(c.unavailable, &[("files", &FILES.join(c.names_sep))]);
    if skipped.is_empty() {
        base
    } else {
        fill(c.unavailable_with, &[("base", &base), ("skipped", &skipped.join(c.unavailable_sep))])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn repo(files: &[(&str, &str)]) -> std::path::PathBuf {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static N: AtomicUsize = AtomicUsize::new(0);
        let d = std::env::temp_dir().join(format!("mrcr-conv-{}-{}", std::process::id(), N.fetch_add(1, Ordering::SeqCst)));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        for (n, t) in files {
            let p = d.join(n);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, t).unwrap();
        }
        d
    }

    #[test]
    fn reads_only_the_two_root_files_in_a_fixed_order() {
        let d = repo(&[("AGENTS.md", "# a\n"), ("CLAUDE.md", "# c\n"), ("sub/CLAUDE.md", "# s\n"), ("SKILL.md", "# k\n")]);
        let f = read(&d);
        assert_eq!(f.files.iter().map(|(n, _)| n.as_str()).collect::<Vec<_>>(), vec!["CLAUDE.md", "AGENTS.md"]);
        assert!(f.skipped.is_empty());
        assert_eq!(f.describe(Lang::Ja), vec!["CLAUDE.md（3 文字）".to_string(), "AGENTS.md（3 文字）".to_string()]);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn no_files_and_empty_files_are_unavailable_with_a_reason() {
        let d = repo(&[("AGENTS.md", "  \n")]);
        let f = read(&d);
        assert!(f.files.is_empty());
        let why = unavailable_reason(&f, Lang::Ja);
        assert!(why.contains("AGENTS.md") && why.contains("空"), "{why}");
        let none = read(&repo(&[]));
        assert!(unavailable_reason(&none, Lang::Ja).contains("ありません"));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[cfg(unix)]
    #[test]
    fn a_symlink_is_not_read_and_says_why_while_the_real_file_is_read() {
        let d = repo(&[("CLAUDE.md", "# 本物\n")]);
        std::os::unix::fs::symlink(d.join("CLAUDE.md"), d.join("AGENTS.md")).unwrap();
        let out = repo(&[("outside.md", "SECRET\n")]);
        let f = read(&d);
        assert_eq!(f.files.len(), 1);
        assert_eq!(f.files[0].0, "CLAUDE.md");
        assert!(f.skipped_notes(Lang::Ja)[0].contains("AGENTS.md") && f.skipped_notes(Lang::Ja)[0].contains("シンボリックリンク"));
        // リポジトリの外を指すリンクも、同じ
        let d2 = repo(&[]);
        std::os::unix::fs::symlink(out.join("outside.md"), d2.join("CLAUDE.md")).unwrap();
        let f2 = read(&d2);
        assert!(f2.files.is_empty() && f2.skipped.len() == 1);
        for x in [d, out, d2] {
            let _ = std::fs::remove_dir_all(&x);
        }
    }

    #[test]
    fn contexts_carry_the_file_name_as_the_source() {
        let d = repo(&[("CLAUDE.md", "# c\nrule\n")]);
        let c = contexts(&read(&d)).unwrap();
        assert_eq!(c[0].display_name, "CLAUDE.md");
        assert_eq!(c[0].source, SpecSource::File { path: "CLAUDE.md".into(), section: None });
        let _ = std::fs::remove_dir_all(&d);
    }
}
