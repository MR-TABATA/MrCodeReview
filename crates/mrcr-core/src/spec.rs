//! 基準の文書（設計書・仕様書）の読み込み、節抽出、パス検証、照合。
//!
//! 構想 §23（基準の文書との一致）に準拠:
//! - Markdown（.md）とプレーンテキスト（.txt）のみ対応
//! - リポジトリ境界を厳格に遵守（パストラバーサルや外部シンボリックリンクを拒否）
//! - 大きさの上限超過時はサイレント切り捨てを禁止し、明確なエラーで中断
//! - spec_quote の原文完全一致照合によるハルシネーション排除

use crate::i18n::{fill, Lang};
use serde::{Deserialize, Serialize};
use std::path::{Component, Path, PathBuf};

/// 基準文書の最大許容文字数（サイレント切り捨て防止。超過時はエラーで中断）
pub const MAX_SPEC_CHARS: usize = 30_000;

impl SpecError {
    /// 文字数の上限の失敗か（設定で変えられるかを、呼び出し側が文に足す）。
    pub fn is_length_limit(&self) -> bool {
        match self {
            SpecError::TooLong { .. } | SpecError::TotalTooLong { .. } => true,
            SpecError::FolderSpecFailed { cause, .. } => cause.is_length_limit(),
            _ => false,
        }
    }

    /// CLI・Git フックに出す文。文字数の上限には「変えられない」を足す。
    pub fn cli_message(&self, lang: Lang) -> String {
        let m = self.message(lang);
        if self.is_length_limit() { format!("{m} {}", lang.texts().spec.hint_cli) } else { m }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SectionMeta {
    pub level: usize,
    pub title: String,
    pub line_start: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub enum SpecSource {
    File {
        path: String,
        section: Option<String>,
    },
    DirectPaste,
    /// 旧バージョン互換用（デシリアライズ専用）
    #[serde(rename = "Paste")]
    #[doc(hidden)]
    _LegacyPaste {
        title: Option<String>,
    },
}

/// 基準の文書の失敗。表示の言語は、画面に出す直前（`message`）で決める。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SpecError {
    Empty,
    TooLong { n: usize, max: usize },
    NotRelative,
    ParentDir,
    ResolveRepo { cause: String },
    FileNotFound { cause: String },
    SymlinkOutside,
    HeadingNotFound { title: String },
    BadExt,
    ReadFailed { path: String, cause: String },
    TooMany { n: usize, max: usize },
    TotalTooLong { total: usize, max: usize, breakdown: Vec<(String, usize)> },
    StdinOnce,
    StdinRead { cause: String },
    /// 設計書フォルダ（リポジトリの外）に対する、`NotRelative`・`ParentDir`・`ResolveRepo`・`SymlinkOutside` に当たるもの。
    FolderNotRelative,
    FolderParentDir,
    ResolveFolder { cause: String },
    FolderSymlinkOutside,
    /// 設計書フォルダの中の、フォルダへのシンボリックリンクを経由するパス（一覧に出ないものを、読めないようにそろえる）。
    FolderLinkedDir,
    /// 指定したファイルが、登録した設計書フォルダのどれの中にもない（ダイアログで選んだもの・`--ext-spec`・フックの設定）。
    FolderPickedOutside { path: String },
    /// 設計書フォルダの設計書は、絶対パスで指定する。
    ExtNotAbsolute { path: String },
    /// 設計書フォルダが、1 つも登録されていない（`--ext-spec`・フック・画面で、設計書フォルダの設計書を使うのに）。
    FolderNotSet,
    /// `--ext-spec` の指定のうち、`n` 番目（1 から。重複も数える）が読めなかった。どの指定かを、元の失敗に添える。
    FolderSpecFailed { n: usize, arg: String, cause: Box<SpecError> },
}

impl SpecError {
    pub fn message(&self, lang: Lang) -> String {
        let t = &lang.texts().spec;
        match self {
            SpecError::Empty => t.empty.to_string(),
            SpecError::TooLong { n, max } => fill(t.too_long, &[("n", &n.to_string()), ("max", &max.to_string())]),
            SpecError::NotRelative => t.not_relative.to_string(),
            SpecError::ParentDir => t.parent_dir.to_string(),
            SpecError::ResolveRepo { cause } => fill(t.resolve_repo, &[("cause", cause)]),
            SpecError::FileNotFound { cause } => fill(t.file_not_found, &[("cause", cause)]),
            SpecError::SymlinkOutside => t.symlink_outside.to_string(),
            SpecError::HeadingNotFound { title } => fill(t.heading_not_found, &[("title", title)]),
            SpecError::BadExt => t.bad_ext.to_string(),
            SpecError::ReadFailed { path, cause } => fill(t.read_failed, &[("path", path), ("cause", cause)]),
            SpecError::TooMany { n, max } => fill(t.too_many, &[("n", &n.to_string()), ("max", &max.to_string())]),
            SpecError::TotalTooLong { total, max, breakdown } => {
                let b = breakdown.iter().map(|(name, n)| fill(t.breakdown_item, &[("name", name), ("n", &n.to_string())])).collect::<Vec<_>>().join(t.breakdown_sep);
                fill(t.total_too_long, &[("total", &total.to_string()), ("max", &max.to_string()), ("breakdown", &b)])
            }
            SpecError::StdinOnce => t.stdin_once.to_string(),
            SpecError::StdinRead { cause } => fill(t.stdin_read, &[("cause", cause)]),
            SpecError::FolderNotRelative => t.folder_not_relative.to_string(),
            SpecError::FolderParentDir => t.folder_parent_dir.to_string(),
            SpecError::ResolveFolder { cause } => fill(t.resolve_folder, &[("cause", cause)]),
            SpecError::FolderSymlinkOutside => t.folder_symlink_outside.to_string(),
            SpecError::FolderLinkedDir => t.folder_linked_dir.to_string(),
            SpecError::FolderPickedOutside { path } => fill(t.folder_picked_outside, &[("path", path)]),
            SpecError::ExtNotAbsolute { path } => fill(t.ext_not_absolute, &[("path", path)]),
            SpecError::FolderNotSet => t.folder_not_set.to_string(),
            SpecError::FolderSpecFailed { n, arg, cause } => fill(t.ext_spec_failed, &[("n", &n.to_string()), ("arg", arg), ("cause", &cause.message(lang))]),
        }
    }

    /// 日本語で文にする。呼び出し元をまだ型にしていない所だけで使う（`grep into_ja`）。
    pub fn into_ja(self) -> String {
        self.message(Lang::Ja)
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct SpecContext {
    pub source: SpecSource,
    pub display_name: String,
    pub content: String,
    pub content_hash: String,
    pub char_count: usize,
}

impl SpecContext {
    pub fn new(source: SpecSource, display_name: String, content: String) -> Result<Self, SpecError> {
        Self::new_within(source, display_name, content, MAX_SPEC_CHARS)
    }

    /// `new` の、文字数の上限を指定する形（アプリは、設定の値を渡す。CLI・Git フックは `new`＝推奨値）。
    pub fn new_within(source: SpecSource, display_name: String, content: String, max_chars: usize) -> Result<Self, SpecError> {
        let trimmed = content.trim().to_string();
        if trimmed.is_empty() {
            return Err(SpecError::Empty);
        }
        let char_count = trimmed.chars().count();
        if char_count > max_chars {
            return Err(SpecError::TooLong { n: char_count, max: max_chars });
        }
        let hash = fnv1a64(&trimmed);
        Ok(Self {
            source,
            display_name,
            content: trimmed,
            content_hash: format!("{hash:016x}"),
            char_count,
        })
    }
}

/// FNV-1a 64bit ハッシュ
pub fn fnv1a64(text: &str) -> u64 {
    let mut hash = 0xcbf29ce484222325u64;
    for b in text.as_bytes() {
        hash ^= *b as u64;
        hash = hash.wrapping_mul(0x100000001b3);
    }
    hash
}

/// リポジトリ内の相対パスを安全に解決する。
/// `..` や絶対パス、シンボリックリンク等によるリポジトリ境界外への脱出を拒絶する。
pub fn safe_repo_relative_path(repo_root: &Path, rel_path: &Path) -> Result<PathBuf, SpecError> {
    if rel_path.is_absolute() {
        return Err(SpecError::NotRelative);
    }
    for c in rel_path.components() {
        if matches!(c, Component::ParentDir) {
            return Err(SpecError::ParentDir);
        }
    }
    let canonical_root = repo_root
        .canonicalize()
        .map_err(|e| SpecError::ResolveRepo { cause: e.to_string() })?;
    let target = repo_root.join(rel_path);
    let canonical_target = target
        .canonicalize()
        .map_err(|e| SpecError::FileNotFound { cause: e.to_string() })?;

    if !canonical_target.starts_with(&canonical_root) {
        return Err(SpecError::SymlinkOutside);
    }
    Ok(canonical_target)
}

/// 設計書フォルダ（リポジトリの外）の中の相対パスを安全に解決する。
/// 検査の本体は `safe_repo_relative_path` と同じ（根になるフォルダを引数で受ける）。違いは 2 つ:
/// - エラーが「設計書フォルダ」のものになる。
/// - 途中のフォルダが、シンボリックリンクなら断る（`FolderLinkedDir`）。一覧（`list_folder_spec_files`）は、リンクのフォルダを辿らないので、
///   読める範囲を、一覧に出るものとそろえる。最後のファイルが、フォルダの中を指すリンクなのは、一覧と同じく許す。
pub fn safe_folder_relative_path(folder_root: &Path, rel_path: &Path) -> Result<PathBuf, SpecError> {
    let resolved = safe_repo_relative_path(folder_root, rel_path).map_err(|e| match e {
        SpecError::NotRelative => SpecError::FolderNotRelative,
        SpecError::ParentDir => SpecError::FolderParentDir,
        SpecError::ResolveRepo { cause } => SpecError::ResolveFolder { cause },
        SpecError::SymlinkOutside => SpecError::FolderSymlinkOutside,
        other => other,
    })?;
    let parts: Vec<Component> = rel_path.components().collect();
    let mut cur = folder_root.to_path_buf();
    for c in parts.iter().take(parts.len().saturating_sub(1)) {
        if let Component::Normal(n) = c {
            cur.push(n);
            if std::fs::symlink_metadata(&cur).map(|m| m.file_type().is_symlink()).unwrap_or(false) {
                return Err(SpecError::FolderLinkedDir);
            }
        }
    }
    Ok(resolved)
}

/// ファイル選択のダイアログで選んだファイル（絶対パス）を、設計書フォルダからの相対パス（`/` 区切り）にする。
/// フォルダの外のファイル・リンクで外へ出るファイルは、断る。中身の検査（拡張子・ファイルか）は、呼び出し側。
pub fn folder_relative_of_picked(folder: &Path, picked: &Path) -> Result<String, SpecError> {
    let root = folder.canonicalize().map_err(|e| SpecError::ResolveFolder { cause: e.to_string() })?;
    let outside = || SpecError::FolderPickedOutside { path: picked.display().to_string() };
    let real = picked.canonicalize().map_err(|_| outside())?;
    let rel = real.strip_prefix(&root).map_err(|_| outside())?;
    let parts: Vec<String> = rel.components().map(|c| c.as_os_str().to_string_lossy().into_owned()).collect();
    if parts.is_empty() {
        return Err(outside());
    }
    let joined = parts.join("/");
    // 一覧と同じ規則（フォルダへのリンクを経由しない・外へ出ない）に通す
    safe_folder_relative_path(folder, Path::new(&joined))?;
    Ok(joined)
}

/// 登録した設計書フォルダ（複数）のうち、絶対パス `abs` のファイルが入っているものと、そのフォルダからの相対パスを返す。
/// - 登録が 1 つも無ければ `FolderNotSet`。絶対パスでなければ `ExtNotAbsolute`。
/// - どのフォルダの中にもなければ `FolderPickedOutside`。リンクで外へ出る・フォルダへのリンクを経由する、も断る。
/// - 読めないフォルダ（消えた、など）があっても、ほかのフォルダの中のファイルなら、そちらで見つける。見つからないときは、読めなかった理由を先に返す。
pub fn locate_in_folders(folders: &[PathBuf], abs: &Path) -> Result<(PathBuf, String), SpecError> {
    if folders.is_empty() {
        return Err(SpecError::FolderNotSet);
    }
    if !abs.is_absolute() {
        return Err(SpecError::ExtNotAbsolute { path: abs.display().to_string() });
    }
    let mut first_other: Option<SpecError> = None;
    for f in folders {
        match folder_relative_of_picked(f, abs) {
            Ok(rel) => return Ok((f.clone(), rel)),
            Err(SpecError::FolderPickedOutside { .. }) => {}
            Err(e) => {
                first_other.get_or_insert(e);
            }
        }
    }
    Err(first_other.unwrap_or_else(|| SpecError::FolderPickedOutside { path: abs.display().to_string() }))
}

/// 設計書フォルダの一覧で辿る、下の階層の深さの上限（根を 0 として）。
pub const FOLDER_LIST_MAX_DEPTH: usize = 5;

/// 設計書フォルダの一覧。`files` は設計書、`skipped` は、読めなくて飛ばした場所（フォルダからの相対パス。権限がない、など）。
/// `skipped` が空でないとき、一覧に出ていない設計書がありうる。呼び出し側は、利用者に知らせる。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FolderSpecList {
    pub files: Vec<String>,
    pub skipped: Vec<String>,
}

/// 設計書フォルダの中の設計書（`.md`・`.markdown`・`.txt`）を、フォルダからの相対パスの、平らな一覧にする（並べ替えあり）。
/// - 下の階層も、根の下 `FOLDER_LIST_MAX_DEPTH`（5）階層のフォルダの中まで辿る（今の画面の一覧と同じ深さ）。`.` で始まる名前と `node_modules`・`target`・`vendor` は飛ばす。
/// - シンボリックリンクは、フォルダの中のファイルを指すものだけ出す。フォルダの外を指すもの、リンクのフォルダは、出さず、辿らない。
/// - UTF-8 でない名前は出さない（あとで読み戻せないため）。
/// - 読めない下の階層は、飛ばして続け、`skipped` に残す（黙って消さない）。
/// - 設計書フォルダ自体が読めないときは、エラー（`ResolveFolder`）。
pub fn list_folder_spec_files(folder: &Path) -> Result<FolderSpecList, SpecError> {
    let root = folder.canonicalize().map_err(|e| SpecError::ResolveFolder { cause: e.to_string() })?;
    std::fs::read_dir(&root).map_err(|e| SpecError::ResolveFolder { cause: e.to_string() })?;
    let mut out = FolderSpecList::default();
    collect_folder_spec_files(&root, &root, 0, &mut out);
    out.files.sort();
    out.skipped.sort();
    Ok(out)
}

fn collect_folder_spec_files(root: &Path, current: &Path, depth: usize, out: &mut FolderSpecList) {
    if depth > FOLDER_LIST_MAX_DEPTH {
        return;
    }
    let rel_of = |p: &Path| p.strip_prefix(root).ok().and_then(|r| r.to_str()).map(str::to_string).unwrap_or_else(|| p.display().to_string());
    let entries = match std::fs::read_dir(current) {
        Ok(e) => e,
        Err(_) => {
            out.skipped.push(rel_of(current));
            return;
        }
    };
    for entry in entries {
        let Ok(entry) = entry else {
            out.skipped.push(rel_of(current));
            continue;
        };
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') || name == "node_modules" || name == "target" || name == "vendor" {
            continue;
        }
        let Ok(ft) = entry.file_type() else {
            out.skipped.push(rel_of(&path));
            continue;
        };
        if ft.is_dir() {
            collect_folder_spec_files(root, &path, depth + 1, out);
            continue;
        }
        if !is_supported_spec_extension(&path) {
            continue;
        }
        if ft.is_symlink() {
            // 中のファイルを指すものだけ。外を指す・リンクのフォルダ・壊れたリンクは出さない
            match path.canonicalize() {
                Ok(real) if real.starts_with(root) && real.is_file() && is_supported_spec_extension(&real) => {}
                _ => continue,
            }
        } else if !ft.is_file() {
            continue;
        }
        if let Some(rel) = path.strip_prefix(root).ok().and_then(|r| r.to_str()) {
            out.files.push(rel.to_string());
        }
    }
}

/// 拡張子が `.md` または `.txt` か判定する。
pub fn is_supported_spec_extension(path: &Path) -> bool {
    matches!(
        path.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase).as_deref(),
        Some("md") | Some("markdown") | Some("txt")
    )
}

/// Markdown から見出し一覧（章・節）を抽出する。
pub fn parse_markdown_sections(text: &str) -> Vec<SectionMeta> {
    let mut sections = Vec::new();
    let mut in_code_block = false;

    for (idx, line) in text.lines().enumerate() {
        let trimmed = line.trim();
        if trimmed.starts_with("```") || trimmed.starts_with("~~~") {
            in_code_block = !in_code_block;
            continue;
        }
        if in_code_block {
            continue;
        }

        if let Some(rest) = trimmed.strip_prefix('#') {
            let mut level = 1;
            let mut valid = false;
            for c in rest.chars() {
                if c == '#' {
                    level += 1;
                } else if c.is_whitespace() {
                    valid = true;
                    break;
                } else {
                    break;
                }
            }
            if valid && level <= 6 {
                let title = rest.trim_start_matches('#').trim().to_string();
                if !title.is_empty() {
                    sections.push(SectionMeta {
                        level,
                        title,
                        line_start: idx + 1,
                    });
                }
            }
        }
    }
    sections
}

/// Markdown の中から特定の見出し（節）の本文を抽出する。
/// 次の同レベルまたは上位の見出しが現れるまでをその節の内容とする。
pub fn extract_section_content(text: &str, heading_title: &str) -> Result<String, SpecError> {
    let lines: Vec<&str> = text.lines().collect();
    let sections = parse_markdown_sections(text);

    let target_idx = sections
        .iter()
        .position(|s| s.title == heading_title)
        .or_else(|| {
            sections
                .iter()
                .position(|s| s.title.starts_with(heading_title))
        })
        .ok_or_else(|| SpecError::HeadingNotFound { title: heading_title.to_string() })?;

    let target = &sections[target_idx];
    let start_line = target.line_start - 1; // 0-indexed

    // 次の「同レベル以下の見出し（level <= target.level）」を探す
    let end_line = sections[target_idx + 1..]
        .iter()
        .find(|s| s.level <= target.level)
        .map(|s| s.line_start - 1)
        .unwrap_or(lines.len());

    let section_text = lines[start_line..end_line].join("\n");
    Ok(section_text.trim().to_string())
}

/// 基準の文書として渡せる件数の上限（複数ファイルの指定。要件・設計・タスクの 3 枚＋余裕）。
pub const MAX_SPEC_FILES: usize = 5;
/// 渡した基準の文書の、合計の文字数の上限（サイレント切り捨て防止。超過時はエラー）。
pub const MAX_SPEC_TOTAL_CHARS: usize = MAX_SPEC_CHARS;

/// `PATH` または `PATH:##節` を、（パス, 節）に分ける。
pub fn split_spec_arg(arg: &str) -> (String, Option<String>) {
    match arg.split_once(':') {
        Some((p, s)) => (p.trim().to_string(), Some(s.trim().trim_start_matches('#').trim().to_string())),
        None => (arg.trim().to_string(), None),
    }
}

/// 設計書フォルダの設計書の指定（`絶対パス` または `絶対パス:##節`）を、（パス, 節）に分ける。
/// 絶対パスは `:` を含むことがある（Windows のドライブ文字 `C:\…`、名前に `:` を持つファイル）ので、`split_spec_arg` のように最初の `:` では分けない。
/// 1. 指定の全体が、そのまま、あるファイルなら、節なしのパス。
/// 2. `:##` があれば、最後の `:##` で分ける。
/// 3. それ以外は、ドライブ文字（`C:` + `\` または `/`）を除いた最初の `:` で分ける（`PATH:節` の書き方）。
pub fn split_ext_spec_arg(arg: &str) -> (String, Option<String>) {
    let arg = arg.trim();
    if Path::new(arg).is_file() {
        return (arg.to_string(), None);
    }
    let section = |s: &str| s.trim().trim_start_matches('#').trim().to_string();
    if let Some(i) = arg.rfind(":##") {
        return (arg[..i].trim().to_string(), Some(section(&arg[i + 1..])));
    }
    let b = arg.as_bytes();
    let skip = if b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && (b[2] == b'\\' || b[2] == b'/') { 2 } else { 0 };
    match arg[skip..].find(':') {
        Some(i) => (arg[..skip + i].trim().to_string(), Some(section(&arg[skip + i + 1..]))),
        None => (arg.to_string(), None),
    }
}

/// リポジトリ内のファイル 1 つ（任意で節）を、基準の文書として読む。
pub fn load_spec_file(repo_root: &Path, arg: &str) -> Result<SpecContext, SpecError> {
    load_file_in(repo_root, arg, safe_repo_relative_path, None)
}

/// 設計書フォルダ（リポジトリの外）の中のファイル 1 つ（任意で節）を、基準の文書として読む。読むだけ。
/// `arg` は、設計書フォルダからの相対パス（`PATH` または `PATH:##節`）。
/// 名前（`display_name`・`SpecSource::File` の `path`）は、リポジトリ内の同じ名前のファイルと区別できるよう、`<フォルダ名>/<相対パス>` にする。
pub fn load_folder_spec_file(folder: &Path, arg: &str) -> Result<SpecContext, SpecError> {
    load_file_in(folder, arg, safe_folder_relative_path, Some(&folder_display_prefix(folder)))
}

/// フォルダ名が取れないとき（`/` など）に使う名前。名前を空にしない（リポジトリ内の同名ファイルと、区別できなくなるため）。
pub const FOLDER_FALLBACK_NAME: &str = "(folder)";

/// 設計書の名前の先頭に付ける、設計書フォルダの名前。`..` や `.` で終わるパスも、実際の名前にそろえるため、`canonicalize` した末尾の名前を使う。
fn folder_display_prefix(folder: &Path) -> String {
    let name_of = |p: &Path| p.file_name().map(|n| n.to_string_lossy().into_owned()).filter(|n| !n.is_empty());
    folder
        .canonicalize()
        .ok()
        .and_then(|c| name_of(&c))
        .or_else(|| name_of(folder))
        .unwrap_or_else(|| FOLDER_FALLBACK_NAME.to_string())
}

/// 設計書フォルダの中のファイル 1 つ（任意で節）を、基準の文書として読む。パスと節を別々に受ける形（画面用。パスに `:` があっても、節と取り違えない）。
pub fn load_folder_spec_part(folder: &Path, rel: &str, section: Option<&str>) -> Result<SpecContext, SpecError> {
    load_folder_spec_part_within(folder, rel, section, MAX_SPEC_CHARS)
}

fn load_folder_spec_part_within(folder: &Path, rel: &str, section: Option<&str>, max_chars: usize) -> Result<SpecContext, SpecError> {
    let section = section.map(str::trim).filter(|s| !s.is_empty()).map(str::to_string);
    load_file_parts(folder, rel.trim().to_string(), section, safe_folder_relative_path, Some(&folder_display_prefix(folder)), max_chars)
}

/// `load_spec_file`・`load_folder_spec_file` の本体。`resolve` が、根（リポジトリか設計書フォルダ）の外へ出ないことを確かめる。
fn load_file_in(
    root: &Path,
    arg: &str,
    resolve: fn(&Path, &Path) -> Result<PathBuf, SpecError>,
    name_prefix: Option<&str>,
) -> Result<SpecContext, SpecError> {
    let (rel, section) = split_spec_arg(arg);
    load_file_parts(root, rel, section, resolve, name_prefix, MAX_SPEC_CHARS)
}

fn load_file_parts(
    root: &Path,
    rel: String,
    section: Option<String>,
    resolve: fn(&Path, &Path) -> Result<PathBuf, SpecError>,
    name_prefix: Option<&str>,
    max_chars: usize,
) -> Result<SpecContext, SpecError> {
    let safe_path = resolve(root, Path::new(&rel))?;
    if !is_supported_spec_extension(&safe_path) {
        return Err(SpecError::BadExt);
    }
    let full_text = std::fs::read_to_string(&safe_path)
        .map_err(|e| SpecError::ReadFailed { path: safe_path.display().to_string(), cause: e.to_string() })?;
    let name = match name_prefix {
        Some(p) => format!("{p}/{rel}"),
        None => rel.clone(),
    };
    let (content, display_name) = match section.as_deref().filter(|s| !s.is_empty()) {
        Some(sec) => (extract_section_content(&full_text, sec)?, format!("{name} # {sec}")),
        None => (full_text, name.clone()),
    };
    SpecContext::new_within(SpecSource::File { path: name, section }, display_name, content, max_chars)
}

/// 登録した設計書フォルダの中のファイル（絶対パス。任意で節）を、基準の文書として読む。パスと節を別々に受ける形（画面用）。
pub fn load_ext_spec_part(folders: &[PathBuf], abs: &Path, section: Option<&str>) -> Result<SpecContext, SpecError> {
    load_ext_spec_part_within(folders, abs, section, MAX_SPEC_CHARS)
}

/// `load_ext_spec_part` の、文字数の上限を指定する形。
pub fn load_ext_spec_part_within(folders: &[PathBuf], abs: &Path, section: Option<&str>, max_chars: usize) -> Result<SpecContext, SpecError> {
    let (folder, rel) = locate_in_folders(folders, abs)?;
    load_folder_spec_part_within(&folder, &rel, section, max_chars)
}

/// `--ext-spec` の指定（複数可。`絶対パス` または `絶対パス:##節`）を、登録した設計書フォルダの中の基準の文書の一覧にする。指定した順のまま。
///
/// - 1 件でも読めなければ、全体を失敗にする（一部だけで続けない）。
/// - 同じファイルの同じ節の重複は、1 件にまとめる。
/// - 件数と合計の文字数は、ここでは確かめない（`--spec` の分と合わせて、呼び出し側が `check_spec_set` で数える）。
pub fn load_ext_spec_set(folders: &[PathBuf], args: &[String]) -> Result<Vec<SpecContext>, SpecError> {
    let mut out: Vec<SpecContext> = Vec::new();
    let mut seen: Vec<(PathBuf, Option<String>)> = Vec::new();
    for (i, arg) in args.iter().enumerate() {
        // どの指定で失敗したかを、元の失敗に添える
        let wrap = |e: SpecError| SpecError::FolderSpecFailed { n: i + 1, arg: arg.trim().to_string(), cause: Box::new(e) };
        let (path, section) = split_ext_spec_arg(arg);
        let (folder, rel) = locate_in_folders(folders, Path::new(&path)).map_err(&wrap)?;
        let key = (safe_folder_relative_path(&folder, Path::new(&rel)).map_err(&wrap)?, section.clone().filter(|s| !s.is_empty()));
        if seen.contains(&key) {
            continue;
        }
        seen.push(key);
        out.push(load_folder_spec_part(&folder, &rel, section.as_deref()).map_err(wrap)?);
    }
    Ok(out)
}

/// 複数の基準の文書の、件数と合計の文字数を確かめる。超えたら、切り捨てずにエラー（内訳つき）。
pub fn check_spec_set(ctxs: &[SpecContext]) -> Result<(), SpecError> {
    check_spec_set_within(ctxs, MAX_SPEC_TOTAL_CHARS)
}

/// `check_spec_set` の、合計の文字数の上限を指定する形。件数の上限は、変えられない。
pub fn check_spec_set_within(ctxs: &[SpecContext], max_total: usize) -> Result<(), SpecError> {
    if ctxs.len() > MAX_SPEC_FILES {
        return Err(SpecError::TooMany { n: ctxs.len(), max: MAX_SPEC_FILES });
    }
    let total: usize = ctxs.iter().map(|c| c.char_count).sum();
    if total > max_total {
        let breakdown = ctxs.iter().map(|c| (c.display_name.clone(), c.char_count)).collect();
        return Err(SpecError::TotalTooLong { total, max: max_total, breakdown });
    }
    Ok(())
}

/// `--spec` の指定（複数可）を、基準の文書の一覧にする。指定した順のまま。
///
/// - 1 件でも読めなければ、全体を失敗にする（一部だけで続けない）。
/// - 同じファイルの同じ節の重複は、1 件にまとめる。
/// - `-` は標準入力（1 回まで）。`read_stdin` が本文を返す。
/// - 件数と合計の文字数は `check_spec_set` で確かめる。
pub fn load_spec_set(
    repo_root: &Path,
    args: &[String],
    read_stdin: &mut dyn FnMut() -> Result<String, String>,
    lang: Lang,
) -> Result<Vec<SpecContext>, SpecError> {
    let mut out: Vec<SpecContext> = Vec::new();
    let mut seen: Vec<(PathBuf, Option<String>)> = Vec::new();
    let mut stdin_used = false;
    for arg in args {
        let arg = arg.trim();
        if arg == "-" {
            if stdin_used {
                return Err(SpecError::StdinOnce);
            }
            stdin_used = true;
            let text = read_stdin().map_err(|cause| SpecError::StdinRead { cause })?;
            let count = text.chars().count();
            out.push(SpecContext::new(SpecSource::DirectPaste, fill(lang.texts().spec.stdin_name, &[("count", &count.to_string())]), text)?);
            continue;
        }
        let (rel, section) = split_spec_arg(arg);
        let key = (safe_repo_relative_path(repo_root, Path::new(&rel))?, section.filter(|s| !s.is_empty()));
        if seen.contains(&key) {
            continue;
        }
        seen.push(key);
        out.push(load_spec_file(repo_root, arg)?);
    }
    check_spec_set(&out)?;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_length_limit_can_be_given_and_only_length_errors_get_the_cli_hint() {
        let long = "a".repeat(MAX_SPEC_CHARS + 1);
        let e = SpecContext::new(SpecSource::DirectPaste, "a".into(), long.clone()).unwrap_err();
        assert!(e.is_length_limit());
        assert!(e.cli_message(Lang::Ja).ends_with(Lang::Ja.texts().spec.hint_cli));
        assert!(e.cli_message(Lang::En).ends_with(Lang::En.texts().spec.hint_cli));
        let ctx = SpecContext::new_within(SpecSource::DirectPaste, "a".into(), long, MAX_SPEC_CHARS + 1).unwrap();
        let two = [ctx.clone(), ctx];
        assert!(check_spec_set_within(&two, 2 * (MAX_SPEC_CHARS + 1)).is_ok());
        let over = check_spec_set_within(&two, 2 * MAX_SPEC_CHARS + 1).unwrap_err();
        assert!(over.is_length_limit());
        assert_eq!(SpecError::Empty.cli_message(Lang::Ja), SpecError::Empty.message(Lang::Ja));
    }
    use std::fs;

    /// 設計書フォルダの試験用の、空の一時フォルダ（タグごとに別）。
    fn fdir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("spec-folder-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn parses_headings_and_skips_code_blocks() {
        let md = r#"# タイトル
はじめに
```rust
# not a heading
let x = 1;
```
## 第1章 認証
認証の仕様です。
### 1.1 トークン
JWTを使用。
## 第2章 決済
決済の仕様です。
"#;
        let secs = parse_markdown_sections(md);
        assert_eq!(secs.len(), 4);
        assert_eq!(secs[0].title, "タイトル");
        assert_eq!(secs[0].level, 1);
        assert_eq!(secs[1].title, "第1章 認証");
        assert_eq!(secs[1].level, 2);
        assert_eq!(secs[2].title, "1.1 トークン");
        assert_eq!(secs[2].level, 3);
        assert_eq!(secs[3].title, "第2章 決済");
        assert_eq!(secs[3].level, 2);
    }

    #[test]
    fn extracts_section_content_up_to_next_same_level() {
        let md = r#"# タイトル
概要

## 認証仕様
セッションは15分で失効する。
延長は不可とする。

### 詳細メモ
内部実装のメモ。

## 決済仕様
決済APIを呼ぶ。
"#;
        let extracted = extract_section_content(md, "認証仕様").unwrap();
        assert!(extracted.contains("## 認証仕様"));
        assert!(extracted.contains("セッションは15分で失効する。"));
        assert!(extracted.contains("### 詳細メモ"));
        assert!(!extracted.contains("## 決済仕様"));
    }

    #[test]
    fn size_limit_prevents_silent_truncation() {
        // 上限ちょうどは Ok
        let exact = "a".repeat(MAX_SPEC_CHARS);
        let ctx = SpecContext::new(SpecSource::DirectPaste, "上限ちょうどの仕様".into(), exact).unwrap();
        assert_eq!(ctx.char_count, MAX_SPEC_CHARS);

        // 1文字オーバーは Err
        let huge = "a".repeat(MAX_SPEC_CHARS + 1);
        let err = SpecContext::new(SpecSource::DirectPaste, "巨大な仕様".into(), huge).unwrap_err().into_ja();
        assert!(err.contains("上限"));
        assert!(err.contains("超えています"));

        // 空白のみは「空です」の Err
        let empty_err = SpecContext::new(SpecSource::DirectPaste, "空の仕様".into(), "   \n\t  ".into()).unwrap_err().into_ja();
        assert!(empty_err.contains("空です"));
    }

    #[test]
    fn safe_repo_relative_path_blocks_parent_escape() {
        let temp = std::env::temp_dir().join(format!("spec-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&temp);
        fs::create_dir_all(&temp).unwrap();

        let repo = temp.join("repo");
        fs::create_dir_all(&repo).unwrap();
        let inside = repo.join("spec.md");
        fs::write(&inside, "inside spec").unwrap();
        let outside = temp.join("outside.txt");
        fs::write(&outside, "outside").unwrap();

        // リポジトリ内の正常ファイルは Ok
        let resolved = safe_repo_relative_path(&repo, Path::new("spec.md")).unwrap();
        assert_eq!(resolved, inside.canonicalize().unwrap());

        // 相対パスの「..」は Err
        let err_parent = safe_repo_relative_path(&repo, Path::new("../outside.txt")).unwrap_err().into_ja();
        assert!(err_parent.contains(".."));

        // 絶対パスは Err
        let err_abs = safe_repo_relative_path(&repo, Path::new("/etc/hosts")).unwrap_err().into_ja();
        assert!(err_abs.contains("相対パス"));

        // 外部へのシンボリックリンクは Err、内部へのシンボリックリンクは Ok
        #[cfg(unix)]
        {
            let link_outside = repo.join("symlink_outside.txt");
            std::os::unix::fs::symlink(&outside, &link_outside).unwrap();
            let err_link = safe_repo_relative_path(&repo, Path::new("symlink_outside.txt")).unwrap_err().into_ja();
            assert!(err_link.contains("シンボリックリンク") || err_link.contains("リポジトリ外"));

            let link_inside = repo.join("symlink_inside.txt");
            std::os::unix::fs::symlink(&inside, &link_inside).unwrap();
            let ok_link = safe_repo_relative_path(&repo, Path::new("symlink_inside.txt")).unwrap();
            assert_eq!(ok_link, inside.canonicalize().unwrap());
        }

        let _ = fs::remove_dir_all(&temp);
    }

    #[test]
    fn extracts_section_prefers_exact_match_over_prefix() {
        let md = r#"# ドキュメント

## 認証仕様の補足
ここは補足情報です。

## 認証仕様
ここは本編の認証仕様です。

## 決済仕様
決済情報です。
"#;
        // 「認証仕様」を指定したとき、「認証仕様の補足」ではなく完全一致の「認証仕様」が選ばれること
        let extracted = extract_section_content(md, "認証仕様").unwrap();
        assert!(extracted.contains("ここは本編の認証仕様です。"));
        assert!(!extracted.contains("ここは補足情報です。"));

        // 末尾の節（次の同レベル見出しが無い）も最後まで取れること
        let last_extracted = extract_section_content(md, "決済仕様").unwrap();
        assert!(last_extracted.contains("決済情報です。"));

        // 存在しない見出しは Err になること
        let not_found = extract_section_content(md, "存在しない節").unwrap_err().into_ja();
        assert!(not_found.contains("見つかりません"));
    }

    #[test]
    fn fnv1a64_deterministic() {
        assert_eq!(fnv1a64("hello world"), fnv1a64("hello world"));
        assert_ne!(fnv1a64("hello"), fnv1a64("world"));
    }

    fn repo_with(files: &[(&str, &str)]) -> (PathBuf, PathBuf) {
        static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let n = N.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let base = std::env::temp_dir().join(format!("spec-set-{}-{n}", std::process::id()));
        let _ = fs::remove_dir_all(&base);
        let repo = base.join("repo");
        fs::create_dir_all(&repo).unwrap();
        for (p, c) in files {
            let f = repo.join(p);
            fs::create_dir_all(f.parent().unwrap()).unwrap();
            fs::write(f, c).unwrap();
        }
        (base, repo)
    }

    fn no_stdin() -> Result<String, String> {
        Err("標準入力は使わない".into())
    }

    fn args(a: &[&str]) -> Vec<String> {
        a.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn loads_several_files_in_the_given_order_with_sections() {
        let (base, repo) = repo_with(&[("docs/a.md", "# A\n本文A"), ("docs/b.md", "# B\n## 認証\nb の認証\n## 決済\nb の決済"), ("c.txt", "テキスト C")]);
        let set = load_spec_set(&repo, &args(&["docs/b.md:##認証", "docs/a.md", "c.txt"]), &mut no_stdin, Lang::Ja).unwrap();
        let names: Vec<&str> = set.iter().map(|c| c.display_name.as_str()).collect();
        assert_eq!(names, ["docs/b.md # 認証", "docs/a.md", "c.txt"], "指定した順");
        assert!(set[0].content.contains("b の認証") && !set[0].content.contains("b の決済"));
        let _ = fs::remove_dir_all(base);
    }

    #[test]
    fn one_bad_file_fails_the_whole_set() {
        let (base, repo) = repo_with(&[("a.md", "A"), ("img.png", "x")]);
        for bad in ["missing.md", "img.png", "../outside.md", "/etc/hosts"] {
            let e = load_spec_set(&repo, &args(&["a.md", bad]), &mut no_stdin, Lang::Ja).unwrap_err().into_ja();
            assert!(!e.is_empty(), "{bad}");
        }
        let _ = fs::remove_dir_all(base);
    }

    #[cfg(unix)]
    #[test]
    fn a_symlink_inside_the_repo_that_points_outside_fails_the_whole_set() {
        let (base, repo) = repo_with(&[("a.md", "A"), ("inside.md", "内側の文書")]);
        let outside = base.join("secret.md");
        fs::write(&outside, "外のファイルの中身").unwrap();
        fs::create_dir_all(repo.join("docs")).unwrap();
        std::os::unix::fs::symlink(&outside, repo.join("docs/link.md")).unwrap();
        // 複数指定の中に混ぜても、1 件でも外へ出るリンクがあれば、全体が失敗する（外の中身は読まない）
        for order in [["a.md", "docs/link.md"], ["docs/link.md", "a.md"]] {
            let e = load_spec_set(&repo, &args(&order), &mut no_stdin, Lang::Ja).unwrap_err().into_ja();
            assert!(e.contains("シンボリックリンク") || e.contains("リポジトリ外"), "{order:?}: {e}");
        }
        // 内側を指すリンクは、今までどおり通る
        std::os::unix::fs::symlink(repo.join("inside.md"), repo.join("docs/ok.md")).unwrap();
        assert_eq!(load_spec_set(&repo, &args(&["a.md", "docs/ok.md"]), &mut no_stdin, Lang::Ja).unwrap().len(), 2);
        let _ = fs::remove_dir_all(base);
    }

    #[test]
    fn duplicates_are_merged_but_other_sections_of_the_same_file_are_kept() {
        let (base, repo) = repo_with(&[("a.md", "# A\n## x\n1\n## y\n2")]);
        let set = load_spec_set(&repo, &args(&["a.md", "./a.md", "a.md"]), &mut no_stdin, Lang::Ja).unwrap();
        assert_eq!(set.len(), 1, "同じファイルは 1 件");
        let set = load_spec_set(&repo, &args(&["a.md:##x", "a.md:x", "a.md:##y"]), &mut no_stdin, Lang::Ja).unwrap();
        assert_eq!(set.len(), 2, "同じ節は 1 件・別の節は別");
        let _ = fs::remove_dir_all(base);
    }

    #[test]
    fn more_than_the_file_limit_is_refused() {
        let files: Vec<(String, String)> = (0..=MAX_SPEC_FILES).map(|i| (format!("f{i}.md"), "x".to_string())).collect();
        let refs: Vec<(&str, &str)> = files.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect();
        let (base, repo) = repo_with(&refs);
        let all: Vec<String> = files.iter().map(|f| f.0.clone()).collect();
        let e = load_spec_set(&repo, &all, &mut no_stdin, Lang::Ja).unwrap_err().into_ja();
        assert!(e.contains("多すぎます") && e.contains(&MAX_SPEC_FILES.to_string()), "{e}");
        assert!(load_spec_set(&repo, &all[..MAX_SPEC_FILES], &mut no_stdin, Lang::Ja).is_ok(), "上限ちょうどは通る");
        let _ = fs::remove_dir_all(base);
    }

    #[test]
    fn total_size_limit_is_exact_and_the_error_shows_the_breakdown() {
        let half = "a".repeat(MAX_SPEC_TOTAL_CHARS / 2);
        let (base, repo) = repo_with(&[("a.md", &half), ("b.md", &half), ("c.md", "z")]);
        assert!(load_spec_set(&repo, &args(&["a.md", "b.md"]), &mut no_stdin, Lang::Ja).is_ok(), "合計がちょうど上限なら通る");
        let e = load_spec_set(&repo, &args(&["a.md", "b.md", "c.md"]), &mut no_stdin, Lang::Ja).unwrap_err().into_ja();
        assert!(e.contains("超えています") && e.contains("a.md: 15000 文字") && e.contains("c.md: 1 文字"), "{e}");
        let _ = fs::remove_dir_all(base);
    }

    #[test]
    fn stdin_counts_as_one_document_and_only_once() {
        let (base, repo) = repo_with(&[("a.md", "A")]);
        let mut calls = 0;
        let mut stdin = || {
            calls += 1;
            Ok("標準入力の本文".to_string())
        };
        let set = load_spec_set(&repo, &args(&["a.md", "-"]), &mut stdin, Lang::Ja).unwrap();
        assert_eq!(set.len(), 2);
        assert!(set[1].display_name.starts_with("標準入力の要件"));
        let e = load_spec_set(&repo, &args(&["-", "-"]), &mut stdin, Lang::Ja).unwrap_err().into_ja();
        assert!(e.contains("1 回まで"), "{e}");
        assert_eq!(calls, 2, "2 回目の `-` では読まない");
        let _ = fs::remove_dir_all(base);
    }

    #[test]
    fn split_ext_spec_arg_keeps_colons_that_belong_to_the_path() {
        let d = fdir("splitext");
        let colon = d.join("a:b.md");
        fs::write(&colon, "x").unwrap();
        let c = colon.display().to_string();
        // 名前に `:` を持つ実在のファイルは、全体がパス
        assert_eq!(split_ext_spec_arg(&c), (c.clone(), None));
        // 節つきは、最後の `:##` で分ける（パスの `:` は、そのまま）
        assert_eq!(split_ext_spec_arg(&format!("{c}:##認証")), (c.clone(), Some("認証".into())));
        // 実在しなくても、`:##` があれば、そこで分ける
        assert_eq!(split_ext_spec_arg("/x/a:b.md:##節"), ("/x/a:b.md".into(), Some("節".into())));
        // Windows のドライブ文字は、節の区切りではない
        assert_eq!(split_ext_spec_arg("C:\\docs\\a.md"), ("C:\\docs\\a.md".into(), None));
        assert_eq!(split_ext_spec_arg("C:/docs/a.md:##節"), ("C:/docs/a.md".into(), Some("節".into())));
        assert_eq!(split_ext_spec_arg("C:\\docs\\a.md:節"), ("C:\\docs\\a.md".into(), Some("節".into())));
        // これまでの書き方（`PATH:節`・空白）も使える
        assert_eq!(split_ext_spec_arg(" /x/a.md : ## 認証 "), ("/x/a.md".into(), Some("認証".into())));
        assert_eq!(split_ext_spec_arg("/x/a.md"), ("/x/a.md".into(), None));
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn split_spec_arg_separates_the_section() {
        assert_eq!(split_spec_arg("docs/a.md"), ("docs/a.md".into(), None));
        assert_eq!(split_spec_arg(" docs/a.md : ## 認証 "), ("docs/a.md".into(), Some("認証".into())));
    }
    #[test]
    fn folder_relative_path_resolves_inside_and_rejects_escapes_with_folder_errors() {
        let d = fdir("safe");
        let root = d.join("specs");
        fs::create_dir_all(root.join("sub")).unwrap();
        fs::write(root.join("sub/a.md"), "x").unwrap();
        assert_eq!(safe_folder_relative_path(&root, Path::new("sub/a.md")).unwrap(), root.join("sub/a.md").canonicalize().unwrap());
        assert_eq!(safe_folder_relative_path(&root, Path::new("/etc/hosts")).unwrap_err(), SpecError::FolderNotRelative);
        assert_eq!(safe_folder_relative_path(&root, Path::new("../x.md")).unwrap_err(), SpecError::FolderParentDir);
        assert_eq!(safe_folder_relative_path(&root, Path::new("sub/../../x.md")).unwrap_err(), SpecError::FolderParentDir);
        assert!(matches!(safe_folder_relative_path(&root, Path::new("nope.md")).unwrap_err(), SpecError::FileNotFound { .. }));
        assert!(matches!(safe_folder_relative_path(&d.join("missing"), Path::new("a.md")).unwrap_err(), SpecError::ResolveFolder { .. }));
        // 文は「設計書フォルダ」のもの（リポジトリのものではない）
        for e in [SpecError::FolderNotRelative, SpecError::FolderParentDir, SpecError::ResolveFolder { cause: "c".into() }, SpecError::FolderSymlinkOutside, SpecError::FolderLinkedDir] {
            assert!(!e.message(Lang::Ja).contains("リポジトリ"), "{e:?}");
            assert!(!e.message(Lang::En).to_lowercase().contains("repository"), "{e:?}");
        }
        // リポジトリ用の検査は、これまでの文のまま
        assert_eq!(safe_repo_relative_path(&root, Path::new("../x.md")).unwrap_err(), SpecError::ParentDir);
        let _ = fs::remove_dir_all(&d);
    }

    #[cfg(unix)]
    #[test]
    fn folder_relative_path_rejects_a_symlink_that_points_outside() {
        let d = fdir("safe-link");
        let (root, outside) = (d.join("specs"), d.join("outside"));
        fs::create_dir_all(&root).unwrap();
        fs::create_dir_all(&outside).unwrap();
        fs::write(outside.join("secret.md"), "secret").unwrap();
        std::os::unix::fs::symlink(outside.join("secret.md"), root.join("link.md")).unwrap();
        std::os::unix::fs::symlink(&outside, root.join("dirlink")).unwrap();
        assert_eq!(safe_folder_relative_path(&root, Path::new("link.md")).unwrap_err(), SpecError::FolderSymlinkOutside);
        assert_eq!(safe_folder_relative_path(&root, Path::new("dirlink/secret.md")).unwrap_err(), SpecError::FolderSymlinkOutside);
        assert_eq!(load_folder_spec_file(&root, "link.md").unwrap_err(), SpecError::FolderSymlinkOutside);
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn load_folder_spec_file_reads_nested_files_with_sections_and_names_them_by_folder() {
        let d = fdir("load");
        let root = d.join("MyProject");
        fs::create_dir_all(root.join("sub")).unwrap();
        fs::write(root.join("sub/design.md"), "# 設計\n本文\n## 認証\nJWT\n## 他\nx\n").unwrap();
        fs::write(root.join("notes.txt"), "メモ").unwrap();
        fs::write(root.join("a.bin"), "x").unwrap();
        fs::write(root.join("empty.md"), "  \n").unwrap();
        let c = load_folder_spec_file(&root, "sub/design.md").unwrap();
        assert_eq!(c.display_name, "MyProject/sub/design.md");
        assert_eq!(c.source, SpecSource::File { path: "MyProject/sub/design.md".into(), section: None });
        assert!(c.content.contains("JWT"));
        let s = load_folder_spec_file(&root, "sub/design.md:##認証").unwrap();
        assert_eq!(s.display_name, "MyProject/sub/design.md # 認証");
        assert_eq!(s.content, "## 認証\nJWT");
        assert!(load_folder_spec_file(&root, "notes.txt").is_ok());
        assert_eq!(load_folder_spec_file(&root, "a.bin").unwrap_err(), SpecError::BadExt);
        assert_eq!(load_folder_spec_file(&root, "empty.md").unwrap_err(), SpecError::Empty);
        assert_eq!(load_folder_spec_file(&root, "../x.md").unwrap_err(), SpecError::FolderParentDir);
        // リポジトリ内の読み込みは、名前に何も足さない（これまでどおり）
        let r = load_spec_file(&root, "sub/design.md").unwrap();
        assert_eq!(r.display_name, "sub/design.md");
        // 読み取り専用: 読んだあとも、中身は変わらない
        assert!(fs::read_to_string(root.join("notes.txt")).unwrap() == "メモ");
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn folder_list_is_flat_sorted_recursive_and_only_markdown_or_text() {
        let d = fdir("list");
        let root = d.join("specs");
        for dir in ["a/b", ".hidden", "node_modules/x", "target", "vendor", "empty"] {
            fs::create_dir_all(root.join(dir)).unwrap();
        }
        for f in ["z.md", "a/one.markdown", "a/b/two.txt", "a/skip.rs", "a/b/img.png", ".hidden/h.md", "node_modules/x/n.md", "target/t.md", "vendor/v.md", ".dot.md", "UP.MD"] {
            fs::write(root.join(f), "x").unwrap();
        }
        let listed = list_folder_spec_files(&root).unwrap();
        assert_eq!(listed.files, vec!["UP.MD", "a/b/two.txt", "a/one.markdown", "z.md"]);
        assert!(listed.skipped.is_empty());
        // 一覧に出たものは、すべて読み込める（一覧と読み込みの検査が、食い違わない）
        for rel in &listed.files {
            assert!(load_folder_spec_file(&root, rel).is_ok(), "{rel}");
        }
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn folder_list_stops_at_the_depth_limit() {
        let d = fdir("depth");
        let root = d.join("specs");
        let mut deep = root.clone();
        let mut ok_rel = String::new();
        for i in 0..=FOLDER_LIST_MAX_DEPTH + 1 {
            deep = deep.join(format!("d{i}"));
            fs::create_dir_all(&deep).unwrap();
            fs::write(deep.join("f.md"), "x").unwrap();
            if i == FOLDER_LIST_MAX_DEPTH - 1 {
                ok_rel = (0..=i).map(|n| format!("d{n}")).collect::<Vec<_>>().join("/") + "/f.md";
            }
        }
        let list = list_folder_spec_files(&root).unwrap().files;
        assert!(list.contains(&ok_rel), "{list:?}");
        // 根の下 5 階層のフォルダ（d0〜d4）の中まで。d5 の中は出さない
        assert_eq!(list.len(), FOLDER_LIST_MAX_DEPTH, "上限より深いものは出さない: {list:?}");
        let _ = fs::remove_dir_all(&d);
    }

    #[cfg(unix)]
    #[test]
    fn folder_list_skips_links_to_outside_and_link_folders_but_keeps_links_to_inside_files() {
        let d = fdir("list-link");
        let (root, outside) = (d.join("specs"), d.join("outside"));
        fs::create_dir_all(root.join("real")).unwrap();
        fs::create_dir_all(&outside).unwrap();
        fs::write(outside.join("secret.md"), "s").unwrap();
        fs::write(root.join("real/in.md"), "x").unwrap();
        fs::write(root.join("real/data.bin"), "x").unwrap();
        use std::os::unix::fs::symlink;
        symlink(outside.join("secret.md"), root.join("out-file.md")).unwrap(); // 外のファイル
        symlink(&outside, root.join("out-dir")).unwrap(); // 外のフォルダ
        symlink(&root, root.join("loop")).unwrap(); // 自分自身へ（辿ると、同じものが何度も出る）
        symlink(root.join("real"), root.join("link-dir.md")).unwrap(); // フォルダなのに、名前が .md
        symlink(root.join("real/data.bin"), root.join("to-bin.md")).unwrap(); // 中身が対象外
        symlink(root.join("gone.md"), root.join("broken.md")).unwrap(); // 壊れたリンク
        symlink(root.join("real/in.md"), root.join("alias.md")).unwrap(); // 中のファイル
        let listed = list_folder_spec_files(&root).unwrap();
        assert_eq!(listed.files, vec!["alias.md", "real/in.md"]);
        // 一覧に出たものは、リンク経由の alias.md も含めて、すべて読み込める
        for rel in &listed.files {
            assert!(load_folder_spec_file(&root, rel).is_ok(), "{rel}");
        }
        let alias = load_folder_spec_file(&root, "alias.md").unwrap();
        assert_eq!(alias.content, load_folder_spec_file(&root, "real/in.md").unwrap().content);
        // 一覧に出ないもの（リンクのフォルダの下）は、読み込めない
        symlink(root.join("real"), root.join("linkdir")).unwrap();
        assert_eq!(load_folder_spec_file(&root, "linkdir/in.md").unwrap_err(), SpecError::FolderLinkedDir);
        assert_eq!(safe_folder_relative_path(&root, Path::new("./real/in.md")).is_ok(), true);
        assert!(!list_folder_spec_files(&root).unwrap().files.iter().any(|f| f.starts_with("linkdir")));
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn folder_list_errors_when_the_folder_itself_cannot_be_read() {
        let d = fdir("list-err");
        assert!(matches!(list_folder_spec_files(&d.join("missing")), Err(SpecError::ResolveFolder { .. })));
        fs::write(d.join("file.md"), "x").unwrap();
        assert!(matches!(list_folder_spec_files(&d.join("file.md")), Err(SpecError::ResolveFolder { .. })));
        let _ = fs::remove_dir_all(&d);
    }
    #[test]
    fn load_folder_spec_part_takes_path_and_section_separately_even_with_a_colon_in_the_name() {
        let d = fdir("part");
        let root = d.join("specs");
        fs::create_dir_all(&root).unwrap();
        fs::write(root.join("a:b.md"), "# 題\n## 認証\nJWT\n## 他\nx\n").unwrap();
        let whole = load_folder_spec_part(&root, "a:b.md", None).unwrap();
        assert_eq!(whole.display_name, "specs/a:b.md");
        let sec = load_folder_spec_part(&root, "a:b.md", Some("認証")).unwrap();
        assert_eq!(sec.display_name, "specs/a:b.md # 認証");
        assert_eq!(sec.content, "## 認証\nJWT");
        // 節が空・空白だけなら、全体
        assert_eq!(load_folder_spec_part(&root, " a:b.md ", Some("  ")).unwrap().display_name, "specs/a:b.md");
        assert_eq!(load_folder_spec_part(&root, "../x.md", None).unwrap_err(), SpecError::FolderParentDir);
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn load_ext_spec_set_keeps_order_dedups_across_spellings_and_fails_as_a_whole() {
        let d = fdir("set");
        let root = d.join("specs");
        fs::create_dir_all(root.join("sub")).unwrap();
        fs::write(root.join("sub/b.md"), "# B\n## x\nX\n## y\nY\n").unwrap();
        fs::write(root.join("a.md"), "A").unwrap();
        let root = root.canonicalize().unwrap();
        let folders = vec![root.clone()];
        let p = |rel: &str| root.join(rel).display().to_string();
        let a = args(&[&format!("{}:##x", p("sub/b.md")), &p("a.md"), &format!("{}/./a.md", root.display()), &format!("{}:x", p("sub/b.md")), &format!("{}:##y", p("sub/b.md"))]);
        let set = load_ext_spec_set(&folders, &a).unwrap();
        let names: Vec<&str> = set.iter().map(|c| c.display_name.as_str()).collect();
        assert_eq!(names, ["specs/sub/b.md # x", "specs/a.md", "specs/sub/b.md # y"]);
        // 節の指定が空（`a.md:`）は、節なしの `a.md` と同じものとして、1 件にまとめる（順序が逆でも）
        assert_eq!(load_ext_spec_set(&folders, &args(&[&p("a.md"), &format!("{}:", p("a.md"))])).unwrap().len(), 1);
        assert_eq!(load_ext_spec_set(&folders, &args(&[&format!("{}:", p("a.md")), &p("a.md")])).unwrap().len(), 1);
        // 失敗には、何番目のどの指定かが添えられる（重複でまとめられたものも、数に入る）
        let e = load_ext_spec_set(&folders, &args(&[&p("a.md"), &p("a.md"), &p("missing.md")])).unwrap_err();
        assert!(matches!(&e, SpecError::FolderSpecFailed { n: 3, arg, .. } if *arg == p("missing.md")), "{e:?}");
        assert!(e.message(Lang::Ja).contains("3 番目（"), "{}", e.message(Lang::Ja));
        assert!(e.message(Lang::En).contains("#3 ("), "{}", e.message(Lang::En));
        // 登録したフォルダの外・相対パス・登録なし
        let outside = d.join("outside.md");
        fs::write(&outside, "x").unwrap();
        let e = load_ext_spec_set(&folders, &args(&[&p("a.md"), &outside.display().to_string()])).unwrap_err();
        assert!(matches!(&e, SpecError::FolderSpecFailed { n: 2, cause, .. } if matches!(**cause, SpecError::FolderPickedOutside { .. })), "{e:?}");
        let e = load_ext_spec_set(&folders, &args(&["a.md"])).unwrap_err();
        assert!(matches!(&e, SpecError::FolderSpecFailed { n: 1, cause, .. } if matches!(**cause, SpecError::ExtNotAbsolute { .. })), "{e:?}");
        let e = load_ext_spec_set(&[], &args(&[&p("a.md")])).unwrap_err();
        assert!(matches!(&e, SpecError::FolderSpecFailed { n: 1, cause, .. } if **cause == SpecError::FolderNotSet), "{e:?}");
        let e = load_ext_spec_set(&folders, &args(&[&format!("{}:##none", p("sub/b.md"))])).unwrap_err();
        assert!(matches!(&e, SpecError::FolderSpecFailed { n: 1, cause, .. } if matches!(**cause, SpecError::HeadingNotFound { .. })), "{e:?}");
        assert!(load_ext_spec_set(&folders, &[]).unwrap().is_empty());
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn locate_in_folders_finds_the_folder_that_holds_the_file_and_skips_unreadable_ones() {
        let d = fdir("locate");
        let (fa, fb) = (d.join("a"), d.join("b"));
        fs::create_dir_all(fa.join("sub")).unwrap();
        fs::create_dir_all(&fb).unwrap();
        fs::write(fa.join("sub/x.md"), "x").unwrap();
        fs::write(fb.join("y.md"), "y").unwrap();
        let (fa, fb) = (fa.canonicalize().unwrap(), fb.canonicalize().unwrap());
        let folders = vec![fa.clone(), fb.clone()];
        assert_eq!(locate_in_folders(&folders, &fa.join("sub/x.md")).unwrap(), (fa.clone(), "sub/x.md".to_string()));
        assert_eq!(locate_in_folders(&folders, &fb.join("y.md")).unwrap(), (fb.clone(), "y.md".to_string()));
        // 1 つ目のフォルダが消えていても、2 つ目の中のファイルは、見つかる
        let gone = d.join("gone");
        assert_eq!(locate_in_folders(&[gone.clone(), fb.clone()], &fb.join("y.md")).unwrap().1, "y.md");
        // どのフォルダにもない: 外のファイル・フォルダそのもの。消えたフォルダだけが登録のとき、読めない理由を返す
        let other = d.join("other.md");
        fs::write(&other, "o").unwrap();
        assert!(matches!(locate_in_folders(&folders, &other), Err(SpecError::FolderPickedOutside { .. })));
        assert!(matches!(locate_in_folders(&folders, &fa), Err(SpecError::FolderPickedOutside { .. })));
        assert!(matches!(locate_in_folders(&[gone], &fb.join("y.md")), Err(SpecError::ResolveFolder { .. })));
        assert_eq!(locate_in_folders(&[], &other).unwrap_err(), SpecError::FolderNotSet);
        assert!(matches!(locate_in_folders(&folders, Path::new("y.md")), Err(SpecError::ExtNotAbsolute { .. })));
        // 存在しないファイルは、どこにも入らない（外と同じ扱い）
        assert!(matches!(locate_in_folders(&folders, &fa.join("none.md")), Err(SpecError::FolderPickedOutside { .. })));
        let _ = fs::remove_dir_all(&d);
    }

    #[test]
    fn folder_prefix_is_never_empty_and_uses_the_real_folder_name() {
        assert_eq!(folder_display_prefix(Path::new("/")), FOLDER_FALLBACK_NAME);
        let d = fdir("prefix");
        let root = d.join("MyDocs");
        fs::create_dir_all(&root).unwrap();
        assert_eq!(folder_display_prefix(&root), "MyDocs");
        // `..` や `.` で終わるパスは、実際の名前にそろえる
        assert_eq!(folder_display_prefix(&root.join("..").join("MyDocs").join(".")), "MyDocs");
        assert_eq!(folder_display_prefix(&root.join("..")), d.canonicalize().unwrap().file_name().unwrap().to_string_lossy());
        // 実在しないパスでも、名前は空にならない
        assert_eq!(folder_display_prefix(&d.join("missing")), "missing");
        assert_eq!(folder_display_prefix(Path::new("")), FOLDER_FALLBACK_NAME);
        // 名前が付くので、リポジトリ内の同名ファイルと区別できる
        fs::write(root.join("design.md"), "x").unwrap();
        assert_eq!(load_folder_spec_file(&root.join(".."), "MyDocs/design.md").unwrap().display_name, format!("{}/MyDocs/design.md", folder_display_prefix(&root.join(".."))));
        let c = load_folder_spec_file(&root, "design.md").unwrap();
        assert_ne!(c.display_name, load_spec_file(&root, "design.md").unwrap().display_name);
        let _ = fs::remove_dir_all(&d);
    }

    #[cfg(unix)]
    #[test]
    fn folder_list_reports_unreadable_subfolders_instead_of_hiding_them() {
        use std::os::unix::fs::PermissionsExt;
        let d = fdir("list-skipped");
        let root = d.join("specs");
        fs::create_dir_all(root.join("ok")).unwrap();
        fs::create_dir_all(root.join("locked/inner")).unwrap();
        fs::write(root.join("ok/a.md"), "x").unwrap();
        fs::write(root.join("locked/hidden.md"), "x").unwrap();
        let locked = root.join("locked");
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o000)).unwrap();
        // 権限を外しても読めてしまう環境（root など）では、この確認はできない
        let readable_anyway = fs::read_dir(&locked).is_ok();
        let listed = list_folder_spec_files(&root).unwrap();
        fs::set_permissions(&locked, fs::Permissions::from_mode(0o755)).unwrap();
        if !readable_anyway {
            assert_eq!(listed.files, vec!["ok/a.md"]);
            assert_eq!(listed.skipped, vec!["locked"]);
        }
        let _ = fs::remove_dir_all(&d);
    }
}
