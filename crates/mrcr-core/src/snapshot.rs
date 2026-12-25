//! レビューに送る差分を、ある時点の状態として固定する。
//!
//! 「直しながら押す」ので、結果が返るころには作業ツリーが変わっている。
//! 結果は HEAD と差分のハッシュに紐づけ、どの状態に対する指摘かを後から言えるようにする。
//! 送らなかったもの（未追跡・大きすぎる・ロックファイル・バイナリ）も記録して見せる。

use serde::{Deserialize, Serialize};
use std::path::Path;
use std::process::Command;

use crate::i18n::{fill, Lang};

/// スナップショットを作る途中の失敗。表示の言語は、画面に出す直前（`message`）で決める。
/// 文を作ったあとの文字列を `starts_with` などで見分けない（種類は、この型で見分ける）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SnapshotError {
    /// `git` を起動できない（`cause` は OS のエラー）。
    GitSpawn { cause: String },
    /// `git` が失敗を返した。引数と、git 自身の出力（`stderr`）をそのまま持つ。
    /// **`stderr` は、git が、利用者のロケールの言語で出した文で、翻訳しない（意図）**。ロケールが日本語なら、英語の画面にも日本語が混ざりうる。
    /// `LC_ALL=C` で呼ぶと混ざらないが、日本語の利用者に、git の英語の文を見せることになるので、していない（決める人は、本人）。
    GitFailed { args: String, stderr: String },
    /// `git` が、指定の終了コードで失敗した（「該当なし」ではない失敗）。
    GitExit { cmd: String, code: i32, stderr: String },
    NotARepo { repo: String },
    FirstCommit { cause: Box<SnapshotError> },
    FirstCommitWithGit { git: String, cause: Box<SnapshotError> },
    BadBaseSpec { spec: String },
    BaseNotFound { spec: String },
    BadRev { rev: String },
    RevNotFound { rev: String },
    NoCommitsYet,
    FileNotFound { path: String, cause: String },
    NotAFile { path: String },
    NeedDocFile { path: String },
    ReadFailed { cause: String },
    FileTooBig { bytes: usize, max: usize },
}

/// `git` の失敗を、「見つからない」「リポジトリではない」などの、利用者向けの種類に置き換える。
/// ただし、**`git` を起動できない失敗は、置き換えずにそのまま返す**（置き換えると、原因が「履歴の指定が悪い」「リポジトリではない」に見えて、追えなくなる）。
fn unless_spawn(e: SnapshotError, otherwise: impl FnOnce() -> SnapshotError) -> SnapshotError {
    match e {
        SnapshotError::GitSpawn { .. } => e,
        _ => otherwise(),
    }
}

/// 失敗を、呼び出し元の枠の文に入れて見せるときの、枠の種類。枠も、中身と同じ言語で組み立てる
/// （日本語の枠に英語の中身が入る、を避けるため）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Frame<'a> {
    /// GUI: 「リポジトリを開けません（{パス}）: …」
    OpenRepoAt(&'a str),
    /// GUI: 「リポジトリを開けません: …」
    OpenRepo,
    /// CLI: 「エラー: …」
    CliError,
    CliCwd,
    CliPath(&'a str),
    CliHistory(&'a str),
    CliLastReview,
    CliDiff,
}

impl SnapshotError {
    pub fn message(&self, lang: Lang) -> String {
        let t = &lang.texts().snapshot;
        match self {
            SnapshotError::GitSpawn { cause } => fill(t.git_spawn, &[("cause", cause)]),
            SnapshotError::GitFailed { args, stderr } => format!("git {args}: {stderr}"),
            SnapshotError::GitExit { cmd, code, stderr } => fill(t.git_exit, &[("cmd", cmd), ("code", &code.to_string()), ("stderr", stderr)]),
            SnapshotError::NotARepo { repo } => fill(t.not_a_repo, &[("repo", repo)]),
            SnapshotError::FirstCommit { cause } => fill(t.first_commit, &[("cause", &cause.message(lang))]),
            SnapshotError::FirstCommitWithGit { git, cause } => fill(t.first_commit_git, &[("git", git), ("cause", &cause.message(lang))]),
            SnapshotError::BadBaseSpec { spec } => fill(t.bad_base_spec, &[("spec", spec)]),
            SnapshotError::BaseNotFound { spec } => fill(t.base_not_found, &[("spec", spec)]),
            SnapshotError::BadRev { rev } => fill(t.bad_rev, &[("rev", rev)]),
            SnapshotError::RevNotFound { rev } => fill(t.rev_not_found, &[("rev", rev)]),
            SnapshotError::NoCommitsYet => t.no_commits_yet.to_string(),
            SnapshotError::FileNotFound { path, cause } => fill(t.file_not_found, &[("path", path), ("cause", cause)]),
            SnapshotError::NotAFile { path } => fill(t.not_a_file, &[("path", path)]),
            SnapshotError::NeedDocFile { path } => fill(t.need_doc_file, &[("path", path)]),
            SnapshotError::ReadFailed { cause } => fill(t.read_failed, &[("cause", cause)]),
            SnapshotError::FileTooBig { bytes, max } => fill(t.file_too_big, &[("bytes", &bytes.to_string()), ("max", &max.to_string())]),
        }
    }

    /// 枠の文に入れて、文にする。
    pub fn framed(&self, lang: Lang, frame: Frame) -> String {
        let t = &lang.texts().snapshot;
        let cause = self.message(lang);
        match frame {
            Frame::OpenRepoAt(path) => fill(t.frame_open_repo_at, &[("path", path), ("cause", &cause)]),
            Frame::OpenRepo => fill(t.frame_open_repo, &[("cause", &cause)]),
            Frame::CliError => fill(t.frame_cli_error, &[("cause", &cause)]),
            Frame::CliCwd => fill(t.frame_cli_cwd, &[("cause", &cause)]),
            Frame::CliPath(path) => fill(t.frame_cli_path, &[("path", path), ("cause", &cause)]),
            Frame::CliHistory(path) => fill(t.frame_cli_history, &[("path", path), ("cause", &cause)]),
            Frame::CliLastReview => fill(t.frame_cli_last_review, &[("cause", &cause)]),
            Frame::CliDiff => fill(t.frame_cli_diff, &[("cause", &cause)]),
        }
    }
}

/// 1 ファイルあたりの上限。これを超えるファイルは送らない。
pub const MAX_FILE_BYTES: usize = 60_000;
/// 送る差分の合計の上限。
pub const MAX_TOTAL_BYTES: usize = 200_000;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct FileDiff {
    pub path: String,
    pub bytes: usize,
    /// この版では保存と表示のために持つ。ファイルごとの差分本文。
    pub text: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Excluded {
    pub path: String,
    pub reason: String,
}

/// 比較元（差分の元になるコミット）。差分は、これからいまの作業ツリーまで。
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Base {
    /// 選んだ値（`HEAD`・`HEAD~1`・コミットのハッシュ・ブランチ名など）。
    pub spec: String,
    /// 解決したコミットのハッシュ（40 桁）。差分は、このハッシュで取る。
    pub hash: String,
    /// そのコミットの 1 行説明
    pub subject: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Snapshot {
    pub repo: String,
    pub head: String,
    /// レビューしたときのブランチ名。detached HEAD・文書レビュー（ファイル指定）・読めないときは None。
    pub branch: Option<String>,
    /// 比較元。選ばなければ `HEAD`（未コミットの変更だけ）。
    pub base: Base,
    /// 送る差分全体の FNV-1a 64（hex）。結果をこの状態に紐づけるためのもの。
    pub diff_hash: String,
    pub files: Vec<FileDiff>,
    pub excluded: Vec<Excluded>,
    pub diff_bytes: usize,
    /// 実際に送る差分（files の text をつないだもの）。
    pub diff_text: String,
}

/// 未追跡ファイルを差分として取り込む上限の件数。超えた分は 1 行にまとめて「送らない」に出す。
pub const MAX_UNTRACKED: usize = 200;
/// 送らないロックファイル（ファイル名）。
pub const DEFAULT_LOCKFILES: [&str; 8] = [
    "package-lock.json",
    "yarn.lock",
    "pnpm-lock.yaml",
    "Cargo.lock",
    "Gemfile.lock",
    "poetry.lock",
    "composer.lock",
    "go.sum",
];

/// 差分の取り込みの上限と除外。設定（`settings.rs`）から作る。`Default` は推奨値。
#[derive(Debug, Clone)]
pub struct Limits {
    pub max_file_bytes: usize,
    pub max_total_bytes: usize,
    pub max_untracked: usize,
    pub lockfiles: Vec<String>,
    /// アプリの設定で上限を変えられる実行か。true のとき、大きさの上限の理由に、変え方を足す（CLI は false）
    pub in_app: bool,
    /// 「送らない」理由の文の言語（スナップショットに保存される）。
    pub lang: Lang,
}

impl Limits {
    pub fn in_lang(mut self, lang: Lang) -> Self {
        self.lang = lang;
        self
    }
}

impl Default for Limits {
    fn default() -> Self {
        Limits {
            max_file_bytes: MAX_FILE_BYTES,
            max_total_bytes: MAX_TOTAL_BYTES,
            max_untracked: MAX_UNTRACKED,
            lockfiles: DEFAULT_LOCKFILES.map(String::from).to_vec(),
            in_app: false,
            lang: Lang::default(),
        }
    }
}

fn git(repo: &Path, args: &[&str]) -> Result<String, SnapshotError> {
    let out = Command::new("git")
        .arg("-C")
        .arg(repo)
        // 日本語などのパスを八進数のエスケープにしない
        .args(["-c", "core.quotepath=false"])
        .args(args)
        .output()
        .map_err(|e| SnapshotError::GitSpawn { cause: e.to_string() })?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
        return Err(SnapshotError::GitFailed { args: args.join(" "), stderr: err });
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// `git` を実行して、終了コードと出力を返す。**終了コードが 0 でなくても、エラーにしない**（コードで「該当なし」と「失敗」を分けるため）。
/// `git` を起動できないときだけ `Err`。
fn git_code(repo: &Path, args: &[&str]) -> Result<(i32, String, String), SnapshotError> {
    let out = Command::new("git")
        .arg("-C")
        .arg(repo)
        .args(["-c", "core.quotepath=false"])
        .args(args)
        .output()
        .map_err(|e| SnapshotError::GitSpawn { cause: e.to_string() })?;
    Ok((
        out.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).trim().to_string(),
    ))
}

/// FNV-1a 64。標準ライブラリの Hasher は版をまたいで値が変わりうるので使わない。
pub fn fnv1a64(data: &[u8]) -> String {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in data {
        h ^= *b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    format!("{h:016x}")
}

/// `git diff` の出力を、ファイルごとの塊に分ける。
pub fn split_diff(diff: &str) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    let mut cur: Option<(String, String)> = None;
    for line in diff.split_inclusive('\n') {
        if line.starts_with("diff --git ") {
            if let Some(c) = cur.take() {
                out.push(c);
            }
            // `diff --git a/X b/X`。パスに空白があっても、最後の " b/" で切れば足りる。
            let path = line
                .trim_end()
                .rsplit_once(" b/")
                .map(|(_, p)| p.to_string())
                .unwrap_or_else(|| line.trim_end().to_string());
            cur = Some((path, String::new()));
        }
        if let Some((_, text)) = cur.as_mut() {
            text.push_str(line);
        }
    }
    if let Some(c) = cur.take() {
        out.push(c);
    }
    out
}

/// 新しいファイルの塊（`new file mode` で始まる）から、`index <旧>..<新>` の行を外す。
/// 変更・削除・名前の変更の塊は、そのまま（過去の記録の識別子を、変えないため）。
fn without_new_file_index_line(chunk: &str) -> String {
    let mut lines = chunk.split_inclusive('\n');
    let (Some(first), Some(second)) = (lines.next(), lines.next()) else { return chunk.to_string() };
    if !first.starts_with("diff --git ") || !second.starts_with("new file mode ") {
        return chunk.to_string();
    }
    let mut out = String::with_capacity(chunk.len());
    out.push_str(first);
    out.push_str(second);
    if let Some(third) = lines.next() {
        if !third.starts_with("index ") {
            out.push_str(third);
        }
    }
    out.extend(lines);
    out
}

fn is_lockfile(path: &str, lockfiles: &[String]) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path);
    lockfiles.iter().any(|l| l == name)
}

/// 新規ファイルの内容を、全体が追加された行の差分（`git diff` と同じ形式）にする。
/// `git` を起動しない（未追跡ファイルが多いと、1 件ごとの起動が積み重なって遅い）。
/// `index` の行（blob のハッシュ）は付けない。この差分を読む側（`split_diff`・画面・`changed_lines`）は使わない。
pub fn new_file_diff(rel: &str, bytes: &[u8], executable: bool) -> String {
    let mode = if executable { "100755" } else { "100644" };
    let head = format!("diff --git a/{rel} b/{rel}\nnew file mode {mode}\n");
    // git と同じく、先頭 8000 バイトに NUL があればバイナリ
    if bytes.iter().take(8000).any(|b| *b == 0) {
        return format!("{head}Binary files /dev/null and b/{rel} differ\n");
    }
    let text = String::from_utf8_lossy(bytes);
    let ends_with_newline = text.ends_with('\n');
    let mut lines: Vec<&str> = text.split('\n').collect();
    if ends_with_newline {
        lines.pop(); // 末尾の改行の後ろの、空の要素
    }
    let range = if lines.len() == 1 { "1".to_string() } else { format!("1,{}", lines.len()) };
    let mut out = format!("{head}--- /dev/null\n+++ b/{rel}\n@@ -0,0 +{range} @@\n");
    for l in &lines {
        out.push('+');
        out.push_str(l);
        out.push('\n');
    }
    if !ends_with_newline {
        out.push_str("\\ No newline at end of file\n");
    }
    out
}

/// 1 ファイルの上限を超えたときの「送らない」理由。画面では、設定で変えられる案内を足す。
fn file_too_big_reason(bytes: u64, limits: &Limits) -> String {
    let tx = &limits.lang.texts().exclude;
    let reason = fill(tx.file_too_big, &[("bytes", &bytes.to_string()), ("max", &limits.max_file_bytes.to_string())]);
    reason + if limits.in_app { tx.hint_file_app } else { "" }
}

/// 未追跡ファイル 1 つを、全体が追加された行の差分にする。
/// 読む前にサイズで弾くので、巨大なファイルをメモリに載せない。symlink は辿らない。
fn untracked_chunk(root: &Path, rel: &str, limits: &Limits) -> Result<Option<(String, String)>, Excluded> {
    use std::os::unix::fs::PermissionsExt;
    let (tx, max_file_bytes) = (&limits.lang.texts().exclude, limits.max_file_bytes);
    let skip = |reason: String| Excluded { path: rel.to_string(), reason };
    if rel.contains('\n') {
        // `diff --git` の 1 行に収められない。差分の形式を壊さないよう、取り込まない
        return Err(skip(tx.newline_name.into()));
    }
    let full = root.join(rel);
    let meta = std::fs::symlink_metadata(&full).map_err(|e| skip(fill(tx.unreadable, &[("cause", &e.to_string())])))?;
    if meta.file_type().is_symlink() {
        return Err(skip(tx.symlink.into()));
    }
    if meta.is_dir() {
        return Ok(None); // 入れ子の git リポジトリなど。中身は追わない
    }
    if meta.len() == 0 {
        // git は空ファイルでも「新規ファイル」の差分（中身なし）を返す。送ってもノイズなので弾く。
        return Err(skip(tx.empty.into()));
    }
    if meta.len() as usize > max_file_bytes {
        return Err(skip(file_too_big_reason(meta.len(), limits)));
    }
    let bytes = std::fs::read(&full).map_err(|e| skip(fill(tx.unreadable, &[("cause", &e.to_string())])))?;
    Ok(Some((rel.to_string(), new_file_diff(rel, &bytes, meta.permissions().mode() & 0o111 != 0))))
}

/// 未追跡ファイルの一覧から、差分の塊と、取り込めなかったものを作る。
#[cfg_attr(not(test), allow(dead_code))]
pub fn untracked_chunks(root: &Path, paths: &[String]) -> (Vec<(String, String)>, Vec<Excluded>) {
    untracked_chunks_with(root, paths, &Limits::default())
}

pub fn untracked_chunks_with(root: &Path, paths: &[String], limits: &Limits) -> (Vec<(String, String)>, Vec<Excluded>) {
    let mut chunks = Vec::new();
    let mut excluded = Vec::new();
    for rel in paths.iter().take(limits.max_untracked) {
        match untracked_chunk(root, rel, limits) {
            Ok(Some(c)) => chunks.push(c),
            Ok(None) => {}
            Err(e) => excluded.push(e),
        }
    }
    if paths.len() > limits.max_untracked {
        excluded.push(Excluded {
            path: fill(limits.lang.texts().exclude.untracked_more_path, &[("n", &(paths.len() - limits.max_untracked).to_string())]),
            reason: fill(limits.lang.texts().exclude.untracked_more_reason, &[("n", &limits.max_untracked.to_string())]),
        });
    }
    (chunks, excluded)
}

/// 分けた差分から、送るもの・送らないものを決める（git を呼ばない純粋な部分）。
#[cfg_attr(not(test), allow(dead_code))]
pub fn select(chunks: Vec<(String, String)>) -> (Vec<FileDiff>, Vec<Excluded>) {
    select_with(chunks, &Limits::default())
}

pub fn select_with(chunks: Vec<(String, String)>, limits: &Limits) -> (Vec<FileDiff>, Vec<Excluded>) {
    let tx = &limits.lang.texts().exclude;
    let mut files = Vec::new();
    let mut excluded = Vec::new();
    let mut total = 0usize;
    for (path, text) in chunks {
        let bytes = text.len();
        if is_lockfile(&path, &limits.lockfiles) {
            excluded.push(Excluded { path, reason: tx.lockfile.into() });
        } else if text.contains("\nBinary files ") || text.contains("\nGIT binary patch") {
            excluded.push(Excluded { path, reason: tx.binary.into() });
        } else if bytes > limits.max_file_bytes {
            excluded.push(Excluded {
                path,
                reason: file_too_big_reason(bytes as u64, limits),
            });
        } else if total + bytes > limits.max_total_bytes {
            excluded.push(Excluded {
                path,
                reason: fill(tx.total_too_big, &[("max", &limits.max_total_bytes.to_string())]) + if limits.in_app { tx.hint_total_app } else { "" },
            });
        } else {
            total += bytes;
            files.push(FileDiff { path, bytes, text });
        }
    }
    (files, excluded)
}

/// 作業ツリーを HEAD と比べた差分（ステージ済みと未ステージの両方）を固定する。
#[cfg_attr(not(test), allow(dead_code))]
pub fn take(repo: &str) -> Result<Snapshot, SnapshotError> {
    take_with(repo, &Limits::default())
}

/// リポジトリの、いまの HEAD のハッシュ。取れなければ None（リポジトリが消えた、コミットが無い、など）。
pub fn head_of(repo: &str) -> Option<String> {
    git(Path::new(repo), &["rev-parse", "HEAD"]).ok().map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
}

/// リポジトリの根（`git rev-parse --show-toplevel`）。サブディレクトリを渡されても、根を返す。
pub fn toplevel(repo: &str) -> Result<String, SnapshotError> {
    let top = git(Path::new(repo), &["rev-parse", "--show-toplevel"]).map_err(|e| unless_spawn(e, || SnapshotError::NotARepo { repo: repo.to_string() }))?;
    Ok(top.trim().to_string())
}

/// 最初のコミットのハッシュ（ルートコミットが複数あれば、並べて先頭）。
/// フォルダを移した・クローンした・ワークツリーを作った、を同じリポジトリと見分けるのに使う（構想書 §8.3）。
/// 出ているブランチ（`HEAD`）だけでなく、すべての参照（`--all`）から数える。ルートコミットが複数あるリポジトリで、
/// ブランチ違いのワークツリーやクローンが、別のリポジトリに見えないようにするため。
/// （片方が一部のブランチしか持たないクローン（`--single-branch` など）では、ルートの集まりが違い、同じとは見分けられないことがある）
///
/// - `Ok(None)`: 最初のコミットが「無い」。コミットの無いリポジトリ、git が「リポジトリではない」と言うフォルダ、フォルダが無い。
/// - `Err`: 調べられなかった（git を起動できない、リポジトリなのに `rev-list` が失敗した、権限・I/O のエラーなど理由の分からない失敗）。「無い」と取り違えない。
pub fn first_commit(repo: &str) -> Result<Option<String>, SnapshotError> {
    match git(Path::new(repo), &["rev-list", "--max-parents=0", "--all"]) {
        Ok(out) => {
            let mut roots: Vec<&str> = out.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
            roots.sort_unstable();
            Ok(roots.first().map(|h| h.to_string()))
        }
        Err(e) => {
            // 「無い」と言ってよいのは、リポジトリではないと git 自身が言ったとき（フォルダが無い場合も含む）だけ。
            // 権限・I/O のエラーなど、理由の分からない失敗は、「無い」にせず、失敗として返す
            if !matches!(e, SnapshotError::GitFailed { .. }) {
                // 推測に進んでよいのは、git が失敗を返したときだけ。ほかの種類（起動できない・今後足す種類）は、すべて失敗として返す
                return Err(SnapshotError::FirstCommit { cause: Box::new(e) });
            }
            if !Path::new(repo).is_dir() {
                return Ok(None);
            }
            // 理由は、ロケールで変わる文なので、C ロケールで聞く
            let probe = Command::new("git").arg("-C").arg(repo).args(["rev-parse", "--git-dir"]).env("LC_ALL", "C").env("LANGUAGE", "C").output();
            match probe {
                Ok(o) if o.status.success() => Err(SnapshotError::FirstCommit { cause: Box::new(e) }),
                Ok(o) if String::from_utf8_lossy(&o.stderr).contains("not a git repository") => Ok(None),
                Ok(o) => Err(SnapshotError::FirstCommitWithGit { git: String::from_utf8_lossy(&o.stderr).trim().to_string(), cause: Box::new(e) }),
                Err(pe) => Err(SnapshotError::FirstCommit { cause: Box::new(SnapshotError::GitSpawn { cause: pe.to_string() }) }),
            }
        }
    }
}

/// 「最初から（リポジトリ全体）」を表す、特別な値。`:` は、ブランチ名・タグ名に使えない文字なので、本物の名前とぶつからない。
pub const ROOT_SPEC: &str = ":root";

/// 比較元に使える書き方か。`git` に、オプションとして読まれる値（`-` で始まる）や、空白・制御文字を含む値は、渡さない。
fn check_spec(spec: &str) -> Result<(), SnapshotError> {
    if spec.starts_with('-') || spec.chars().any(|c| c.is_whitespace() || c.is_control()) || spec.len() > 200 {
        return Err(SnapshotError::BadBaseSpec { spec: spec.chars().take(60).collect::<String>() });
    }
    Ok(())
}

/// 比較元を、コミットのハッシュに解決する。空なら `HEAD`。見つからなければ、理由つきのエラー。
pub fn resolve_base(root: &Path, spec: &str) -> Result<Base, SnapshotError> {
    let s = spec.trim();
    let s = if s.is_empty() { "HEAD" } else { s };
    if s == ROOT_SPEC {
        // 何も無い状態（git の空のツリー。SHA-1 でも SHA-256 のリポジトリでも、git に聞く）。最初のコミットの内容も、追加として出る
        let tree = git(root, &["hash-object", "-t", "tree", "/dev/null"])?.trim().to_string();
        return Ok(Base { spec: ROOT_SPEC.into(), hash: tree, subject: "（何も無い状態）".into() });
    }
    check_spec(s)?;
    let hash = git(root, &["rev-parse", "--verify", "--quiet", &format!("{s}^{{commit}}")])
        .map_err(|e| unless_spawn(e, || SnapshotError::BaseNotFound { spec: s.to_string() }))?
        .trim()
        .to_string();
    let subject = git(root, &["log", "-1", "--format=%s", &hash]).unwrap_or_default().trim().to_string();
    Ok(Base { spec: s.to_string(), hash, subject })
}

pub fn take_with(repo: &str, limits: &Limits) -> Result<Snapshot, SnapshotError> {
    take_with_base(repo, limits, None)
}

/// 単一の文書ファイル（.md / .txt）からスナップショットを作成する。
/// Git リポジトリや差分（diff）に依存せず、ファイル全体を新規ファイル diff として取り込む。
pub fn take_file(path: &Path, limits: &Limits) -> Result<Snapshot, SnapshotError> {
    let canonical = path.canonicalize().map_err(|e| SnapshotError::FileNotFound { path: path.display().to_string(), cause: e.to_string() })?;
    if !canonical.is_file() {
        return Err(SnapshotError::NotAFile { path: path.display().to_string() });
    }
    let ext = canonical.extension().and_then(|s| s.to_str()).unwrap_or("").to_lowercase();
    if ext != "md" && ext != "markdown" && ext != "txt" {
        return Err(SnapshotError::NeedDocFile { path: path.display().to_string() });
    }
    let bytes = std::fs::read(&canonical).map_err(|e| SnapshotError::ReadFailed { cause: e.to_string() })?;
    if bytes.len() > limits.max_file_bytes {
        return Err(SnapshotError::FileTooBig { bytes: bytes.len(), max: limits.max_file_bytes });
    }
    let file_name = canonical.file_name().and_then(|s| s.to_str()).unwrap_or("document.md");
    let diff_text = new_file_diff(file_name, &bytes, false);
    let diff_hash = fnv1a64(diff_text.as_bytes());
    let file_full_path = canonical.to_string_lossy().to_string();

    Ok(Snapshot {
        repo: file_full_path,
        head: String::new(),
        branch: None,
        base: Base {
            spec: "FILE".to_string(),
            hash: String::new(),
            subject: format!("ファイル直接指定: {file_name}"),
        },
        diff_hash,
        files: vec![FileDiff {
            path: file_name.to_string(),
            bytes: bytes.len(),
            text: diff_text.clone(),
        }],
        excluded: Vec::new(),
        diff_bytes: diff_text.len(),
        diff_text,
    })
}

/// `base` から、いまの作業ツリー（ステージ済み・未ステージ・未追跡）までの差分を固定する。`None` なら `HEAD`（未コミットの変更だけ）。
pub fn take_with_base(repo: &str, limits: &Limits, base: Option<&str>) -> Result<Snapshot, SnapshotError> {
    if Path::new(repo).is_file() {
        return take_file(Path::new(repo), limits);
    }
    take_inner(repo, limits, base.unwrap_or("HEAD"), None)
}

/// 直近のコミット（`HEAD~1..HEAD`）だけの差分を固定する。
pub fn take_last_commit(repo: &str, limits: &Limits) -> Result<Snapshot, SnapshotError> {
    take_commit(repo, limits, "HEAD")
}

/// 指定したコミット（`<rev>~1..<rev>`）だけの差分を固定する。最初のコミットは、何も無い状態との差分。
/// 作業ツリーの未コミットの変更と、未追跡のファイルは、**含めない**（post-commit のフックが、そのコミットだけを見るため）。
/// フックは、実行の開始時のコミットのハッシュを渡す（観点の実行中に、次のコミットが入っても、同じコミットを見続けるため）。
pub fn take_commit(repo: &str, limits: &Limits, rev: &str) -> Result<Snapshot, SnapshotError> {
    let rev = rev.trim();
    if rev.is_empty() || rev.starts_with('-') || rev.contains(char::is_whitespace) {
        return Err(SnapshotError::BadRev { rev: rev.chars().take(60).collect::<String>() });
    }
    let top = toplevel(repo)?;
    let root = Path::new(&top);
    let hash = git(root, &["rev-parse", "--verify", "--quiet", &format!("{rev}^{{commit}}")])
        .map_err(|e| unless_spawn(e, || SnapshotError::RevNotFound { rev: rev.to_string() }))?
        .trim()
        .to_string();
    let spec = if git(root, &["rev-parse", "--verify", "--quiet", &format!("{hash}~1^{{commit}}")]).is_ok() { format!("{hash}~1") } else { ROOT_SPEC.to_string() };
    take_inner(repo, limits, &spec, Some(&hash))
}

fn take_inner(repo: &str, limits: &Limits, base_spec: &str, committed_to: Option<&str>) -> Result<Snapshot, SnapshotError> {
    let top = toplevel(repo)?;
    let root = Path::new(&top);
    let committed_only = committed_to.is_some();
    let head = match committed_to {
        Some(h) => h.to_string(),
        None => git(root, &["rev-parse", "HEAD"])
            .map_err(|e| unless_spawn(e, || SnapshotError::NoCommitsYet))?
            .trim()
            .to_string(),
    };
    let base = resolve_base(root, base_spec)?;
    let diff = if committed_only {
        git(root, &["diff", &base.hash, &head, "--no-color", "--no-ext-diff", "--"])?
    } else {
        git(root, &["diff", &base.hash, "--no-color", "--no-ext-diff", "--"])?
    };
    // -z: 名前に改行を含むファイルがあっても、行で分けて壊さない
    let untracked_raw = if committed_only {
        String::new()
    } else {
        git(root, &["ls-files", "-z", "--others", "--exclude-standard"])?
    };
    let untracked: Vec<String> = untracked_raw
        .split('\0')
        .filter(|l| !l.is_empty())
        .map(|l| l.to_string())
        .collect();

    let mut chunks = split_diff(&diff);
    // 登録した（`git add` / `git add -N`）新しいファイルは、`git diff` が `index` の行を付ける。未登録のものには付かない。
    // 登録の有無で、差分の識別子が変わらないよう、新しいファイルの塊からは、この行を外す。
    for (_, text) in &mut chunks {
        *text = without_new_file_index_line(text);
    }
    let (new_chunks, mut untracked_excluded) = untracked_chunks_with(root, &untracked, limits);
    chunks.extend(new_chunks);
    let (files, mut excluded) = select_with(chunks, limits);
    excluded.append(&mut untracked_excluded);
    let diff_text: String = files.iter().map(|f| f.text.as_str()).collect();
    let branch = current_branch(&top);
    Ok(Snapshot {
        repo: top,
        head,
        branch,
        base,
        diff_hash: fnv1a64(diff_text.as_bytes()),
        diff_bytes: diff_text.len(),
        files,
        excluded,
        diff_text,
    })
}

/// いま、チェックアウトしているブランチ名。detached HEAD・Git のリポジトリではない・読めないときは None。
pub fn current_branch(repo: &str) -> Option<String> {
    git(Path::new(repo), &["branch", "--show-current"]).ok().map(|s| s.trim().to_string()).filter(|s| !s.is_empty())
}

/// 比較元の選択肢 1 つ。
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct BaseOption {
    /// `take_with_base` に渡す値
    pub value: String,
    pub label: String,
    pub hint: String,
    /// 「前回のレビューの続き」のときだけ。画面が、日付と、選んだ観点との突き合わせに使う。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last: Option<LastInfo>,
}

/// 「前回のレビューの続き」の材料。履歴（`store::last_review`）が作る。DB には触れない（このモジュールは、履歴を知らない）。
#[derive(Debug, Clone, PartialEq)]
pub struct LastReview {
    /// 前回（成功した最新の 1 件）の、レビュー時点の HEAD。
    pub head: String,
    /// 前回の実行時刻（UNIX ミリ秒）。
    pub created_at: u64,
    /// 前回と同じ HEAD で、そのリポジトリの最新のレビューが取られている観点。ここに無い観点は、前回より前の変更を見ていない。
    pub covered: Vec<String>,
}

/// 画面に渡す、前回の情報。
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct LastInfo {
    pub created_at: u64,
    pub head_short: String,
    pub covered: Vec<String>,
}

/// 「前回のレビューの続き」の選択肢。
///
/// - **使えないとき（該当なし）は `Ok(None)`**（黙って全体を送らない。選択肢を出さないだけ）: 前回の HEAD がいまの履歴に無い（rebase・amend・gc）／いまの HEAD の祖先でない（別のブランチ）。
/// - **git 自体の失敗は `Err`（原因つき）。** 「該当なし」と同じ「出さない」にして、理由を失わせない（呼ぶ側が、原因を残す）。
///
/// 値は、解決したコミットのハッシュ（`fork_point` と同じ型）。差分は、これまでどおり、そのハッシュからいまの作業ツリーまで。
pub fn last_review_option(root: &Path, last: &LastReview, lang: &str) -> Result<Option<BaseOption>, SnapshotError> {
    let head = last.head.trim();
    if head.is_empty() || check_spec(head).is_err() {
        return Ok(None);
    }
    // `--verify --quiet` は、無いとき、何も出さずに終了コード 1。それ以外の失敗（リポジトリを開けない、など）は、無いのではなく、エラー
    let (code, out, err) = git_code(root, &["rev-parse", "--verify", "--quiet", &format!("{head}^{{commit}}")])?;
    match code {
        0 => {}
        1 => return Ok(None),
        c => return Err(SnapshotError::GitExit { cmd: "rev-parse".into(), code: c, stderr: err }),
    }
    let hash = out.trim().to_string();
    if hash.is_empty() {
        return Ok(None);
    }
    // 終了コード 1 = 祖先でない（別のブランチ）。それ以外の失敗は、エラー
    let (code, _, err) = git_code(root, &["merge-base", "--is-ancestor", &hash, "HEAD"])?;
    match code {
        0 => {}
        1 => return Ok(None),
        c => return Err(SnapshotError::GitExit { cmd: "merge-base".into(), code: c, stderr: err }),
    }
    let short: String = hash.chars().take(7).collect();
    let t = crate::i18n::Lang::from_code(lang).unwrap_or_default().texts();
    Ok(Some(BaseOption {
        value: hash,
        label: t.base_last_review.into(),
        hint: t.base_last_review_hint(&short),
        last: Some(LastInfo { created_at: last.created_at, head_short: short, covered: last.covered.clone() }),
    }))
}

fn default_branch(root: &Path) -> Option<String> {
    if let Ok(s) = git(root, &["symbolic-ref", "--short", "refs/remotes/origin/HEAD"]) {
        let s = s.trim();
        if !s.is_empty() {
            return Some(s.to_string());
        }
    }
    ["main", "master"]
        .into_iter()
        .find(|n| git(root, &["rev-parse", "--verify", "--quiet", &format!("refs/heads/{n}")]).is_ok())
        .map(str::to_string)
}

/// ブランチの上にいるとき、既定のブランチ（main など）と分かれた場所。既定のブランチの上にいる、または、分かれていなければ None。
fn fork_point(root: &Path) -> Option<(String, String, String)> {
    let cur = git(root, &["branch", "--show-current"]).ok()?.trim().to_string();
    if cur.is_empty() {
        return None; // detached HEAD
    }
    let def = default_branch(root)?;
    if def == cur || def == format!("origin/{cur}") {
        return None;
    }
    let mb = git(root, &["merge-base", "HEAD", &def]).ok()?.trim().to_string();
    let head = git(root, &["rev-parse", "HEAD"]).ok()?.trim().to_string();
    if mb.is_empty() || mb == head {
        return None;
    }
    Some((def, mb.clone(), git(root, &["log", "-1", "--format=%h %s", &mb]).unwrap_or_default().trim().to_string()))
}

/// 画面の「比較元」に出す選択肢。未コミットの変更・直近のコミット・（ブランチなら）既定のブランチとの分岐点・最近のコミット。
#[allow(dead_code)]
pub fn list_bases(repo: &str) -> Result<Vec<BaseOption>, SnapshotError> {
    list_bases_with_lang(repo, crate::i18n::Lang::default().code())
}

pub fn list_bases_with_lang(repo: &str, lang: &str) -> Result<Vec<BaseOption>, SnapshotError> {
    list_bases_with_last(repo, lang, None)
}

/// `list_bases_with_lang` に、「前回のレビューの続き」（`last`）を差し込む版。`last` が使えないときは、差し込まない。
pub fn list_bases_with_last(repo: &str, lang: &str, last: Option<&LastReview>) -> Result<Vec<BaseOption>, SnapshotError> {
    let top = toplevel(repo)?;
    let root = Path::new(&top);
    let t = crate::i18n::Lang::from_code(lang).unwrap_or_default().texts();
    let mut out = vec![BaseOption {
        value: "HEAD".into(),
        label: t.base_uncommitted.into(),
        hint: t.base_uncommitted_hint.into(),
        last: None,
    }];
    // %x1f: 区切り文字（件名に何が入っても、壊れない）
    let log = git(root, &["log", "-n", "11", "--format=%H%x1f%h%x1f%P%x1f%s"]).unwrap_or_default();
    let commits: Vec<(String, String, bool, String)> = log
        .lines()
        .filter_map(|l| {
            let f: Vec<&str> = l.split('\u{1f}').collect();
            (f.len() == 4).then(|| (f[0].to_string(), f[1].to_string(), !f[2].trim().is_empty(), f[3].to_string()))
        })
        .collect();
    if let Some((_, short, has_parent, subject)) = commits.first() {
        if *has_parent {
            out.push(BaseOption {
                value: "HEAD~1".into(),
                label: t.base_latest.into(),
                hint: t.base_latest_hint(short, subject),
                last: None,
            });
        }
    }
    if let Some(l) = last {
        match last_review_option(root, l, lang) {
            Ok(Some(o)) => out.push(o),
            Ok(None) => {}
            // git の失敗は、「該当なし」と同じ「出さない」にしつつ、原因を残す（ほかの選択肢は出す）
            Err(e) => eprintln!("前回のレビューの続きを出せません（ほかの選択肢だけを出します）: {}", e.message(crate::i18n::Lang::from_code(lang).unwrap_or_default())),
        }
    }
    if let Some((name, hash, what)) = fork_point(root) {
        out.push(BaseOption {
            value: hash,
            label: t.base_fork_label(&name),
            hint: t.base_fork_hint(&what, &name),
            last: None,
        });
    }
    // 最初のコミットの内容も含めて、全部。コミットが 1 つだけのリポジトリでも、使える
    if !commits.is_empty() {
        out.push(BaseOption {
            value: ROOT_SPEC.into(),
            label: t.base_root.into(),
            hint: t.base_root_hint.into(),
            last: None,
        });
    }
    for (hash, short, has_parent, subject) in commits.iter().skip(1) {
        if *has_parent {
            out.push(BaseOption {
                value: format!("{hash}^"),
                label: format!("{short} {subject}"),
                hint: t.base_commit_hint.into(),
                last: None,
            });
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "diff --git a/src/a.js b/src/a.js\nindex 1..2 100644\n--- a/src/a.js\n+++ b/src/a.js\n@@ -1 +1,2 @@\n x\n+y\ndiff --git a/dir with space/b.js b/dir with space/b.js\n--- a/dir with space/b.js\n+++ b/dir with space/b.js\n@@ -1 +1 @@\n-a\n+b\n";

    fn run_git(dir: &Path, args: &[&str]) -> String {
        let out = Command::new("git")
            .arg("-C")
            .arg(dir)
            .args(["-c", "user.name=t", "-c", "user.email=t@example.com", "-c", "commit.gpgsign=false"])
            .args(args)
            .output()
            .unwrap();
        assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    }

    /// 3 つのコミット（a.txt の追加 → a.txt に 2 行目 → b.txt の追加）と、未コミットの変更（a.txt に 3 行目・未追跡の c.txt）。
    fn base_repo(tag: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("mrcr-base-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        run_git(&dir, &["init", "-q", "-b", "main"]);
        std::fs::write(dir.join("a.txt"), "one\n").unwrap();
        run_git(&dir, &["add", "."]);
        run_git(&dir, &["commit", "-q", "-m", "最初"]);
        std::fs::write(dir.join("a.txt"), "one\ntwo\n").unwrap();
        run_git(&dir, &["commit", "-q", "-am", "2 行目"]);
        std::fs::write(dir.join("b.txt"), "b\n").unwrap();
        run_git(&dir, &["add", "."]);
        run_git(&dir, &["commit", "-q", "-m", "b を足す"]);
        std::fs::write(dir.join("a.txt"), "one\ntwo\nthree\n").unwrap();
        std::fs::write(dir.join("c.txt"), "c\n").unwrap();
        dir
    }

    /// 大きさの上限の理由には、アプリ（`in_app`）のときだけ、どの設定で変えるかを足す。差分・未追跡の 1 ファイル超過と、合計超過。
    #[test]
    fn size_limit_reasons_name_the_setting_only_in_the_app() {
        let dir = base_repo("limit-hint");
        let tx = &Lang::Ja.texts().exclude;
        for in_app in [true, false] {
            let per_file = take_with(dir.to_str().unwrap(), &Limits { max_file_bytes: 1, in_app, ..Limits::default() }).unwrap();
            let total = take_with(dir.to_str().unwrap(), &Limits { max_total_bytes: 1, in_app, ..Limits::default() }).unwrap();
            for (snap, own, other) in [(&per_file, tx.hint_file_app, tx.hint_total_app), (&total, tx.hint_total_app, tx.hint_file_app)] {
                // a.txt（追跡）と c.txt（未追跡）の両方
                for path in ["a.txt", "c.txt"] {
                    let r = &snap.excluded.iter().find(|e| e.path == path).unwrap().reason;
                    assert_eq!(r.ends_with(own), in_app, "{path}: {r}");
                    assert!(!r.contains(other), "{path}: {r}");
                }
            }
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn paths(s: &Snapshot) -> Vec<&str> {
        let mut v: Vec<&str> = s.files.iter().map(|f| f.path.as_str()).collect();
        v.sort_unstable();
        v
    }

    /// 新しいファイルを `git add -N`（や `git add`）で登録しても、差分の識別子は変わらない。
    /// 登録の前後で変わるのは、Git が付ける `index` の行（blob のハッシュ）だけで、内容は同じ。
    /// これが変わると、「レビューのあとに、コードが変わった」と誤って判定される。
    #[test]
    fn registering_a_new_file_with_git_does_not_change_the_diff_hash() {
        let dir = base_repo("register");
        let d = dir.to_str().unwrap();
        let lim = Limits::default();
        let untracked = take_with(d, &lim).unwrap();
        let chunk = |s: &Snapshot, p: &str| s.files.iter().find(|f| f.path == p).unwrap().text.clone();
        assert!(!chunk(&untracked, "c.txt").contains("\nindex "), "未登録の新しいファイルには、index の行が無い");

        run_git(&dir, &["add", "-N", "c.txt"]);
        let intent = take_with(d, &lim).unwrap();
        assert_eq!(intent.diff_hash, untracked.diff_hash, "git add -N しても、識別子は同じ");
        assert_eq!(chunk(&intent, "c.txt"), chunk(&untracked, "c.txt"), "差分の文面も、同じ");

        run_git(&dir, &["add", "c.txt"]);
        let staged = take_with(d, &lim).unwrap();
        assert_eq!(staged.diff_hash, untracked.diff_hash, "git add しても、識別子は同じ");

        // 変更されたファイル（追跡中）の差分は、いじらない。index の行は、そのまま残る（過去の記録の識別子を変えないため）
        assert!(chunk(&staged, "a.txt").contains("\nindex "), "変更されたファイルの index の行は、残す");
        // 内容が変われば、ちゃんと変わる
        std::fs::write(dir.join("c.txt"), "c changed\n").unwrap();
        assert_ne!(take_with(d, &lim).unwrap().diff_hash, untracked.diff_hash, "内容が変われば、識別子も変わる");
    }

    #[test]
    fn the_index_line_is_dropped_only_from_new_file_chunks() {
        let new = "diff --git a/x b/x\nnew file mode 100644\nindex 0000000..e69de29\n--- /dev/null\n+++ b/x\n@@ -0,0 +1 @@\n+index 1\n";
        let want = "diff --git a/x b/x\nnew file mode 100644\n--- /dev/null\n+++ b/x\n@@ -0,0 +1 @@\n+index 1\n";
        assert_eq!(without_new_file_index_line(new), want, "内容の行（+index 1）は、触らない");
        assert_eq!(without_new_file_index_line(want), want, "もう無ければ、そのまま");
        let modified = "diff --git a/x b/x\nindex 1..2 100644\n--- a/x\n+++ b/x\n@@ -1 +1 @@\n-a\n+b\n";
        assert_eq!(without_new_file_index_line(modified), modified, "変更されたファイルは、そのまま");
        let deleted = "diff --git a/x b/x\ndeleted file mode 100644\nindex e69de29..0000000\n--- a/x\n+++ /dev/null\n";
        assert_eq!(without_new_file_index_line(deleted), deleted, "削除されたファイルは、そのまま");
        for short in ["", "diff --git a/x b/x\n", "diff --git a/x b/x\nnew file mode 100644\n"] {
            assert_eq!(without_new_file_index_line(short), short, "短い塊も、壊さない: {short:?}");
        }
    }

    #[test]
    fn the_snapshot_records_the_branch_it_was_taken_on_and_none_when_detached() {
        let dir = base_repo("branch");
        let d = dir.to_str().unwrap();
        let lim = Limits::default();
        let on = run_git(&dir, &["branch", "--show-current"]);
        assert!(!on.is_empty(), "前提: ブランチの上にいる");
        assert_eq!(take_with(d, &lim).unwrap().branch.as_deref(), Some(on.as_str()));
        assert_eq!(current_branch(d).as_deref(), Some(on.as_str()));
        // 別のブランチへ移ると、その名前（スラッシュを含む名前も、そのまま）
        run_git(&dir, &["switch", "-c", "feature/x-y"]);
        assert_eq!(take_with(d, &lim).unwrap().branch.as_deref(), Some("feature/x-y"));
        // detached HEAD は、ブランチ名が無い
        run_git(&dir, &["checkout", "--detach"]);
        assert_eq!(take_with(d, &lim).unwrap().branch, None);
        assert_eq!(current_branch(d), None);
        // Git のリポジトリではない所は、None（落ちない）
        assert_eq!(current_branch("/nonexistent-mrcr-dir/x"), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_base_decides_the_range_and_the_default_is_unchanged() {
        let dir = base_repo("range");
        let d = dir.to_str().unwrap();
        let lim = Limits::default();
        // 既定（HEAD）: 従来どおり。未コミットの変更と、未追跡だけ
        let head = take_with(d, &lim).unwrap();
        let none = take_with_base(d, &lim, None).unwrap();
        let explicit = take_with_base(d, &lim, Some("HEAD")).unwrap();
        assert_eq!(paths(&head), ["a.txt", "c.txt"]);
        assert_eq!((head.diff_hash.as_str(), head.base.hash.as_str()), (none.diff_hash.as_str(), head.head.as_str()), "指定しなければ、HEAD");
        assert_eq!(explicit.diff_hash, head.diff_hash);
        assert_eq!((head.base.spec.as_str(), head.base.subject.as_str()), ("HEAD", "b を足す"));
        // 直近のコミット: 1 つ前から。b.txt の追加（直近のコミット）も入る。a.txt は 3 行目だけ
        let last = take_with_base(d, &lim, Some("HEAD~1")).unwrap();
        assert_eq!(paths(&last), ["a.txt", "b.txt", "c.txt"]);
        let a = last.files.iter().find(|f| f.path == "a.txt").unwrap();
        assert!(a.text.contains("+three") && !a.text.contains("+two"), "{}", a.text);
        assert_eq!(last.base.subject, "2 行目");
        assert_ne!(last.diff_hash, head.diff_hash);
        // 最初のコミットから: a.txt は 2 行目と 3 行目の両方
        let first = run_git(&dir, &["rev-list", "--max-parents=0", "HEAD"]);
        let all = take_with_base(d, &lim, Some(&first)).unwrap();
        let a = all.files.iter().find(|f| f.path == "a.txt").unwrap();
        assert!(a.text.contains("+two") && a.text.contains("+three"), "{}", a.text);
        assert_eq!(all.base.hash, first);
        // ブランチ名・タグ名・`ハッシュ^` も使える
        run_git(&dir, &["tag", "v0"]);
        let by_tag = take_with_base(d, &lim, Some("v0")).unwrap();
        assert_eq!(by_tag.diff_hash, head.diff_hash, "タグが HEAD を指していれば、HEAD と同じ");
        let by_caret = take_with_base(d, &lim, Some(&format!("{}^", head.head))).unwrap();
        assert_eq!(by_caret.diff_hash, last.diff_hash);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn from_the_beginning_shows_the_whole_repo_including_the_first_commit() {
        let dir = base_repo("root");
        let d = dir.to_str().unwrap();
        let all = take_with_base(d, &Limits::default(), Some(ROOT_SPEC)).unwrap();
        assert_eq!(paths(&all), ["a.txt", "b.txt", "c.txt"], "追跡中のファイルが、全部。未追跡の c.txt も");
        let a = all.files.iter().find(|f| f.path == "a.txt").unwrap();
        assert!(a.text.contains("+one") && a.text.contains("+two") && a.text.contains("+three"), "最初のコミットの内容（one）も、追加として出る: {}", a.text);
        assert!(a.text.contains("new file mode"), "ファイルが、新しく作られたものとして出る");
        assert_eq!((all.base.spec.as_str(), all.base.subject.as_str()), (":root", "（何も無い状態）"));
        assert_eq!(all.base.hash.len(), 40, "空のツリーのハッシュ");
        // 「最初のコミットから」とは違う（そちらは、最初のコミットの内容が出ない）
        let first = run_git(&dir, &["rev-list", "--max-parents=0", "HEAD"]);
        let after_first = take_with_base(d, &Limits::default(), Some(&first)).unwrap();
        let a2 = after_first.files.iter().find(|f| f.path == "a.txt").unwrap();
        assert!(!a2.text.contains("+one"), "最初のコミットを比較元にすると、最初の内容は出ない");
        // 見つからないときの案内に、この選択肢が出る
        let e = take_with_base(d, &Limits::default(), Some("最初から")).err().unwrap();
        assert!(e.message(Lang::Ja).contains("最初から（リポジトリ全体）"), "{e:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn unusable_bases_are_refused_before_git_diff_runs() {
        let dir = base_repo("bad");
        let d = dir.to_str().unwrap();
        let marker = std::env::temp_dir().join(format!("mrcr-base-marker-{}", std::process::id()));
        let _ = std::fs::remove_file(&marker);
        let lim = Limits::default();
        // オプションとして読まれる値（git diff --output=<file> は、ファイルを書く）、空白・改行・制御文字、存在しないもの
        let output_opt = format!("--output={}", marker.display());
        for bad in [output_opt.as_str(), "-x", "--help", "a b", "a\nb", "tab\tx", "no-such-ref-xyz", "HEAD~99", "v9.9.9"] {
            let e = take_with_base(d, &lim, Some(bad)).err().unwrap_or_else(|| panic!("`{bad}` が通った"));
            assert!(e.message(Lang::Ja).contains("比較元"), "{bad}: {e:?}");
        }
        assert!(!marker.exists(), "--output が git に渡って、ファイルができた");
        // 長すぎる値
        assert!(take_with_base(d, &lim, Some(&"a".repeat(201))).is_err());
        // 空白だけは、HEAD として扱う（未選択と同じ）
        assert_eq!(take_with_base(d, &lim, Some("  ")).unwrap().base.spec, "HEAD");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_repo_with_one_commit_has_no_previous_commit_and_says_so() {
        let dir = std::env::temp_dir().join(format!("mrcr-base-one-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        run_git(&dir, &["init", "-q", "-b", "main"]);
        std::fs::write(dir.join("a.txt"), "x\n").unwrap();
        run_git(&dir, &["add", "."]);
        run_git(&dir, &["commit", "-q", "-m", "only"]);
        let d = dir.to_str().unwrap();
        let e = take_with_base(d, &Limits::default(), Some("HEAD~1")).err().unwrap();
        assert!(e.message(Lang::Ja).contains("1 つ前はありません"), "{e:?}");
        let opts = list_bases(d).unwrap();
        assert_eq!(opts.iter().map(|o| o.value.as_str()).collect::<Vec<_>>(), ["HEAD", ":root"], "1 つ前は無いが、最初から（全体）は選べる");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn base_options_list_head_last_commit_the_fork_point_and_recent_commits() {
        let dir = base_repo("options");
        let d = dir.to_str().unwrap();
        let o = list_bases(d).unwrap();
        let values: Vec<&str> = o.iter().map(|x| x.value.as_str()).collect();
        let (h1, h2) = (run_git(&dir, &["rev-parse", "HEAD~1"]), run_git(&dir, &["rev-parse", "HEAD~2"]));
        // main の上にいるときは、分岐点は出ない。最初のコミットには、1 つ前が無いので出ない
        assert_eq!(values, ["HEAD", "HEAD~1", ":root", &format!("{h1}^")], "{values:?}");
        assert_eq!(o[0].label, "未コミットの変更");
        assert!(o[1].label == "直近のコミット" && o[1].hint.contains("b を足す"), "{:?}", o[1]);
        assert_eq!(o[2].label, "最初から（リポジトリ全体）");
        assert!(o[3].label.contains("2 行目") && o[3].hint.contains("このコミット以降すべて"), "{:?}", o[3]);
        // どの値も、実際に使える
        for v in &values {
            assert!(take_with_base(d, &Limits::default(), Some(v)).is_ok(), "{v}");
        }
        // ブランチに切ると、main との分岐点が、直近のコミットの次に入る
        run_git(&dir, &["stash", "-u", "-q"]);
        run_git(&dir, &["switch", "-q", "-c", "feature"]);
        std::fs::write(dir.join("f.txt"), "f\n").unwrap();
        run_git(&dir, &["add", "."]);
        run_git(&dir, &["commit", "-q", "-m", "feature の仕事"]);
        let o = list_bases(d).unwrap();
        assert_eq!(o[2].label, "main との分岐点から", "{o:?}");
        assert_eq!(o[3].value, ":root", "分岐点の次に、最初から");
        assert_eq!(o[2].value, run_git(&dir, &["rev-parse", "main"]), "分岐点は、main の先頭");
        assert!(o[2].hint.contains("b を足す"));
        let fork = take_with_base(d, &Limits::default(), Some(&o[2].value)).unwrap();
        assert_eq!(paths(&fork), ["f.txt"], "ブランチで行った変更だけ");
        // detached HEAD: 分岐点は出ない
        run_git(&dir, &["checkout", "-q", "--detach"]);
        assert!(list_bases(d).unwrap().iter().all(|x| !x.label.contains("分岐点")));
        let _ = h2;
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn last_review_option_comes_after_the_latest_commit_and_diffs_from_the_previous_head() {
        let dir = base_repo("last-ok");
        let d = dir.to_str().unwrap();
        let prev_head = run_git(&dir, &["rev-parse", "HEAD"]);
        // 前回のレビューのあとに、1 つコミットする
        std::fs::write(dir.join("d.txt"), "d\n").unwrap();
        run_git(&dir, &["add", "d.txt"]);
        run_git(&dir, &["commit", "-q", "-m", "d を足す"]);
        let last = LastReview { head: prev_head.clone(), created_at: 1_700_000_000_000, covered: vec!["security".into()] };

        let o = list_bases_with_last(d, "ja", Some(&last)).unwrap();
        assert_eq!(o[1].value, "HEAD~1");
        assert_eq!(o[2].value, prev_head, "直近のコミットの次。値は、解決したコミットのハッシュ");
        assert_eq!(o[2].label, "前回のレビューの続き");
        assert!(o[2].hint.contains(&prev_head[..7]), "{:?}", o[2]);
        let info = o[2].last.as_ref().unwrap();
        assert_eq!((info.created_at, info.head_short.as_str(), info.covered.as_slice()), (1_700_000_000_000, &prev_head[..7], &["security".to_string()][..]));
        assert!(o.iter().filter(|b| b.last.is_some()).count() == 1, "他の選択肢には、前回の情報を付けない");

        // 英語
        let en = list_bases_with_last(d, "en", Some(&last)).unwrap();
        assert_eq!(en[2].label, "Since the last review");

        // 差分は、前回の HEAD から作業ツリーまで: 前回より前のコミット（b.txt）は入らず、前回のあとの変更（d.txt）は入る。
        // 前回のレビュー時に未コミットだった変更（a.txt・c.txt）は、また出る（見落とす側ではなく、重複する側）
        let snap = take_with_base(d, &Limits::default(), Some(&o[2].value)).unwrap();
        let names: Vec<&str> = snap.files.iter().map(|f| f.path.as_str()).collect();
        assert!(names.contains(&"d.txt"), "{names:?}");
        assert!(!names.contains(&"b.txt"), "{names:?}");
        assert!(names.contains(&"a.txt") && names.contains(&"c.txt"), "{names:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn last_review_option_is_not_offered_when_it_cannot_be_used() {
        let dir = base_repo("last-unusable");
        let d = dir.to_str().unwrap();
        let root = Path::new(d);
        let mk = |head: &str| LastReview { head: head.into(), created_at: 1, covered: vec![] };
        // 履歴に無い（rebase・amend・gc で消えた）
        assert!(last_review_option(root, &mk("0123456789abcdef0123456789abcdef01234567"), "ja").unwrap().is_none());
        // 空・オプションに読まれる値
        assert!(last_review_option(root, &mk(""), "ja").unwrap().is_none());
        assert!(last_review_option(root, &mk("-x"), "ja").unwrap().is_none());
        // 祖先でない（別のブランチ）
        run_git(&dir, &["stash", "-u", "-q"]);
        let first = run_git(&dir, &["rev-list", "--max-parents=0", "HEAD"]);
        run_git(&dir, &["switch", "-q", "-c", "side", &first]);
        std::fs::write(dir.join("side.txt"), "s\n").unwrap();
        run_git(&dir, &["add", "."]);
        run_git(&dir, &["commit", "-q", "-m", "side"]);
        let side = run_git(&dir, &["rev-parse", "HEAD"]);
        run_git(&dir, &["switch", "-q", "main"]);
        assert!(last_review_option(root, &mk(&side), "ja").unwrap().is_none(), "別のブランチの HEAD は、続きにならない");
        // 祖先なら出る（同じ地点でも）
        assert!(last_review_option(root, &mk(&first), "ja").unwrap().is_some());
        let here = run_git(&dir, &["rev-parse", "HEAD"]);
        assert!(last_review_option(root, &mk(&here), "ja").unwrap().is_some(), "前回と同じ地点（未コミットの変更だけが続き）");
        // 前回が無いとき、選択肢は従来と同じ
        assert_eq!(list_bases_with_last(d, "ja", None).unwrap(), list_bases_with_lang(d, "ja").unwrap());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn last_review_option_tells_a_git_failure_apart_from_not_applicable() {
        let mk = |head: &str| LastReview { head: head.into(), created_at: 1, covered: vec![] };
        // 該当なし（履歴に無い）は Ok(None)。リポジトリを開けない（git の失敗）は Err で、原因が残る
        let dir = base_repo("last-git-fail");
        assert!(last_review_option(Path::new(dir.to_str().unwrap()), &mk("0123456789abcdef0123456789abcdef01234567"), "ja").unwrap().is_none());
        let _ = std::fs::remove_dir_all(&dir);
        let gone = std::env::temp_dir().join(format!("mrcr-no-such-dir-{}", std::process::id()));
        let e = last_review_option(&gone, &mk("0123456789abcdef0123456789abcdef01234567"), "ja").unwrap_err();
        assert!(e.message(Lang::Ja).contains("git rev-parse が失敗しました"), "{e:?}");
    }

    #[test]
    fn list_bases_with_lang_returns_english_labels_and_hints_when_en() {
        let dir = base_repo("options-en");
        let d = dir.to_str().unwrap();
        let o = list_bases_with_lang(d, "en").unwrap();
        assert_eq!(o[0].value, "HEAD");
        assert_eq!(o[0].label, "Uncommitted changes");
        assert_eq!(o[0].hint, "Only uncommitted changes");
        assert_eq!(o[1].value, "HEAD~1");
        assert_eq!(o[1].label, "Latest commit");
        assert!(o[1].hint.contains("(Last commit and uncommitted changes)"), "{:?}", o[1]);
        assert_eq!(o[2].value, ROOT_SPEC);
        assert_eq!(o[2].label, "Entire repository (from start)");
        assert!(o[3].hint.contains("All changes from this commit forward"), "{:?}", o[3]);

        run_git(&dir, &["stash", "-u", "-q"]);
        run_git(&dir, &["switch", "-q", "-c", "feature"]);
        std::fs::write(dir.join("f.txt"), "f\n").unwrap();
        run_git(&dir, &["add", "."]);
        run_git(&dir, &["commit", "-q", "-m", "feature work"]);
        let o_branch = list_bases_with_lang(d, "en").unwrap();
        assert_eq!(o_branch[2].label, "Fork point with main");
        assert!(o_branch[2].hint.contains("(All changes since branching from main)"), "{:?}", o_branch[2]);
        assert_eq!(o_branch[3].value, ROOT_SPEC);
        assert_eq!(o_branch[3].label, "Entire repository (from start)");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn splits_per_file_and_keeps_paths_with_spaces() {
        let v = split_diff(SAMPLE);
        assert_eq!(v.len(), 2);
        assert_eq!(v[0].0, "src/a.js");
        assert_eq!(v[1].0, "dir with space/b.js");
        assert!(v[0].1.contains("+y"));
        assert!(!v[0].1.contains("+b"));
        // つなぎ直すと元に戻る
        let joined: String = v.iter().map(|(_, t)| t.as_str()).collect();
        assert_eq!(joined, SAMPLE);
    }

    #[test]
    fn empty_diff_has_no_files() {
        assert!(split_diff("").is_empty());
    }

    #[test]
    fn excludes_lockfile_binary_and_oversize_with_reasons() {
        let big = format!("diff --git a/big.txt b/big.txt\n{}", "+x\n".repeat(MAX_FILE_BYTES));
        let chunks = vec![
            ("package-lock.json".to_string(), "diff --git a/package-lock.json b/package-lock.json\n+x\n".to_string()),
            ("img.png".to_string(), "diff --git a/img.png b/img.png\nindex 1..2\nBinary files a/img.png and b/img.png differ\n".to_string()),
            ("big.txt".to_string(), big),
            ("ok.js".to_string(), "diff --git a/ok.js b/ok.js\n+1\n".to_string()),
        ];
        let (files, excluded) = select(chunks);
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].path, "ok.js");
        let reason = |p: &str| excluded.iter().find(|e| e.path == p).unwrap().reason.clone();
        assert_eq!(reason("package-lock.json"), "ロックファイル");
        assert_eq!(reason("img.png"), "バイナリ");
        assert!(reason("big.txt").contains("1 ファイルの上限"));
    }

    fn scratch(tag: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("mrcr-snap-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn untracked_file_becomes_an_all_added_diff() {
        let dir = scratch("untracked");
        std::fs::write(dir.join("new.js"), "a\nb\n").unwrap();
        std::fs::create_dir_all(dir.join("日本語")).unwrap();
        std::fs::write(dir.join("日本語/メモ.md"), "x\n").unwrap();
        let (chunks, excluded) = untracked_chunks(&dir, &["new.js".into(), "日本語/メモ.md".into()]);
        assert!(excluded.is_empty(), "{excluded:?}");
        assert_eq!(chunks.len(), 2);
        // split_diff が読むのと同じパスで取れる（引用符・エスケープされない）
        let split = split_diff(&chunks[1].1);
        assert_eq!(split[0].0, "日本語/メモ.md");
        assert_eq!(chunks[0].0, "new.js");
        assert!(chunks[0].1.contains("new file mode"));
        assert!(chunks[0].1.contains("+a\n+b\n"));
        assert!(!chunks[0].1.contains("-a"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// 「送らない」理由は、取り込むときの言語で作る（画面に出る。日本語の文が英語の画面に混ざらない）。
    #[test]
    fn excluded_reasons_follow_the_language_in_limits() {
        let lim = Limits { max_file_bytes: 50, max_total_bytes: 200, ..Limits::default() };
        let chunk = |name: &str, body: &str| (name.to_string(), format!("diff --git a/{name} b/{name}\n{body}"));
        let chunks = vec![
            chunk("package-lock.json", "+x\n"),
            chunk("img.png", "Binary files a/img.png and b/img.png differ\n\nBinary files "),
            chunk("big.txt", &"+x\n".repeat(40)),
        ];
        let (_, ja) = select_with(chunks.clone(), &lim);
        let (_, en) = select_with(chunks, &lim.clone().in_lang(Lang::En));
        let reasons = |v: &[Excluded]| v.iter().map(|e| e.reason.clone()).collect::<Vec<_>>();
        assert_eq!(reasons(&ja)[0], "ロックファイル");
        assert_eq!(reasons(&en)[0], "Lockfile");
        assert_eq!(reasons(&en)[1], "Binary file");
        assert!(reasons(&en)[2].starts_with("Over the per-file limit ("), "{:?}", reasons(&en));
        assert!(reasons(&en).iter().all(|r| !r.chars().any(|c| ('\u{3040}'..='\u{9fff}').contains(&c))), "{:?}", reasons(&en));
    }

    #[test]
    fn untracked_empty_oversize_binary_and_vanished_files_are_excluded_with_reasons() {
        let dir = scratch("untracked-ex");
        std::fs::write(dir.join("empty.txt"), "").unwrap();
        std::fs::write(dir.join("big.txt"), vec![b'x'; MAX_FILE_BYTES + 1]).unwrap();
        std::fs::write(dir.join("bin.dat"), [0u8, 159, 146, 150, 0, 1, 2]).unwrap();
        let names: Vec<String> = ["empty.txt", "big.txt", "bin.dat", "gone.txt"].map(String::from).to_vec();
        let (chunks, excluded) = untracked_chunks(&dir, &names);
        let reason = |p: &str| excluded.iter().find(|e| e.path == p).map(|e| e.reason.clone());
        assert_eq!(reason("empty.txt").as_deref(), Some("空のファイル"));
        assert!(reason("big.txt").unwrap().contains("1 ファイルの上限"));
        assert!(reason("gone.txt").unwrap().contains("読めない"));
        // バイナリは差分としては取れるが、select で「バイナリ」として弾かれる
        let (files, ex2) = select(chunks);
        assert!(files.is_empty());
        assert_eq!(ex2.len(), 1);
        assert_eq!(ex2[0].reason, "バイナリ");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn too_many_untracked_files_are_capped_and_the_rest_is_reported() {
        let dir = scratch("untracked-cap");
        let names: Vec<String> = (0..MAX_UNTRACKED + 5).map(|i| format!("f{i}.txt")).collect();
        for n in &names {
            std::fs::write(dir.join(n), "x\n").unwrap();
        }
        let (chunks, excluded) = untracked_chunks(&dir, &names);
        assert_eq!(chunks.len(), MAX_UNTRACKED);
        assert_eq!(excluded.len(), 1);
        assert!(excluded[0].path.contains("他の未追跡 5 件"));
        assert!(excluded[0].reason.contains("未追跡が多すぎる"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn total_limit_drops_later_files() {
        let chunk = |name: &str| {
            (
                name.to_string(),
                format!("diff --git a/{name} b/{name}\n{}", "+x\n".repeat(15_000)),
            )
        };
        let (files, excluded) = select(vec![chunk("a"), chunk("b"), chunk("c"), chunk("d"), chunk("e")]);
        assert_eq!(files.len(), 4); // 1 つ約 45,000 バイト。4 つ（約 180,000）までは上限内
        assert_eq!(excluded.len(), 1);
        assert!(excluded[0].reason.contains("合計の上限"));
    }

    #[test]
    fn new_file_diff_has_the_shape_the_readers_expect() {
        assert_eq!(
            new_file_diff("a.js", b"x\ny\n", false),
            "diff --git a/a.js b/a.js\nnew file mode 100644\n--- /dev/null\n+++ b/a.js\n@@ -0,0 +1,2 @@\n+x\n+y\n"
        );
        assert!(new_file_diff("a.js", b"x\n", false).contains("@@ -0,0 +1 @@\n+x\n"), "1 行のときは、行数を書かない");
        assert!(new_file_diff("a.js", b"x\ny", false).ends_with("+y\n\\ No newline at end of file\n"));
        assert!(new_file_diff("run.sh", b"x\n", true).contains("new file mode 100755"));
        assert!(new_file_diff("a.bin", &[1, 0, 2], false).contains("\nBinary files /dev/null and b/a.bin differ\n"));
        // 読む側が、同じように読める
        let chunks = split_diff(&new_file_diff("dir/a b.js", b"p\nq\n", false));
        assert_eq!(chunks.len(), 1);
        assert_eq!(chunks[0].0, "dir/a b.js");
    }

    /// 本物の `git diff --no-index` の出力と、同じ行を持つこと（`index` の行だけが違う）。
    #[test]
    fn new_file_diff_matches_real_git_output() {
        let dir = scratch("gitcmp");
        for (name, content) in [
            ("plain.txt", &b"alpha\nbeta\ngamma\n"[..]),
            ("single.txt", b"only\n"),
            ("no-newline.txt", b"a\nb"),
            ("crlf.txt", b"a\r\nb\r\n"),
            ("日本語.txt", "こんにちは\n世界\n".as_bytes()),
            ("tab\there.txt", b"\tindented\n  spaced\n"),
        ] {
            std::fs::write(dir.join(name), content).unwrap();
            let real = Command::new("git")
                .current_dir(&dir)
                .args(["-c", "core.quotepath=false", "diff", "--no-index", "--no-color", "--", "/dev/null", name])
                .output()
                .unwrap();
            // `lines()` は `\r` を落とすので使わない（CRLF のファイルでも、行末の `\r` を比べる）
            let real: String = String::from_utf8_lossy(&real.stdout)
                .split_inclusive('\n')
                .filter(|l| !l.starts_with("index "))
                .collect();
            // git は、引用符で包むパス（タブなど）を `"a/…"` と書く。ここでは、読む側が見る形（素のパス）だけを比べる
            if name.contains('\t') {
                continue;
            }
            assert_eq!(new_file_diff(name, content, false), real, "{name}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn untracked_symlinks_and_names_with_newlines_are_excluded_not_followed() {
        use std::os::unix::fs::symlink;
        let dir = scratch("symlink");
        let outside = scratch("symlink-outside");
        std::fs::write(outside.join("secret.txt"), "TOP SECRET\n").unwrap();
        symlink(outside.join("secret.txt"), dir.join("link.txt")).unwrap();
        std::fs::write(dir.join("ok.txt"), "fine\n").unwrap();
        std::fs::write(dir.join("a\nb.txt"), "weird\n").unwrap();
        let names: Vec<String> = ["link.txt", "ok.txt", "a\nb.txt"].map(String::from).to_vec();
        let (chunks, excluded) = untracked_chunks(&dir, &names);
        assert_eq!(chunks.iter().map(|c| c.0.as_str()).collect::<Vec<_>>(), vec!["ok.txt"]);
        assert!(chunks.iter().all(|c| !c.1.contains("TOP SECRET")), "リンク先の中身を読まない");
        let reason = |p: &str| excluded.iter().find(|e| e.path == p).map(|e| e.reason.clone());
        assert!(reason("link.txt").unwrap().contains("シンボリックリンク"));
        assert!(reason("a\nb.txt").unwrap().contains("改行"));
        let _ = std::fs::remove_dir_all(&dir);
        let _ = std::fs::remove_dir_all(&outside);
    }

    #[test]
    fn fnv_is_stable() {
        // 値が版をまたいで変わらないことの固定（結果の紐づけに使うため）
        assert_eq!(fnv1a64(b""), "cbf29ce484222325");
        assert_eq!(fnv1a64(b"a"), "af63dc4c8601ec8c");
    }

    #[test]
    fn take_file_reads_md_and_txt_and_rejects_others() {
        let dir = scratch("take_file_test");
        let md = dir.join("test.md");
        let txt = dir.join("test.txt");
        let rs = dir.join("test.rs");

        std::fs::write(&md, "# Hello\nThis is markdown.\n").unwrap();
        std::fs::write(&txt, "Plain text line 1\nLine 2\n").unwrap();
        std::fs::write(&rs, "fn main() {}\n").unwrap();

        // 正常系: .md
        let snap_md = take_file(&md, &Limits::default()).expect("take_file(.md) should succeed");
        assert_eq!(snap_md.files.len(), 1);
        assert_eq!(snap_md.files[0].path, "test.md");
        assert!(snap_md.diff_text.contains("+This is markdown."));
        assert_eq!(snap_md.base.spec, "FILE");

        // 正常系: .txt
        let snap_txt = take_file(&txt, &Limits::default()).expect("take_file(.txt) should succeed");
        assert_eq!(snap_txt.files.len(), 1);
        assert_eq!(snap_txt.files[0].path, "test.txt");
        assert!(snap_txt.diff_text.contains("+Plain text line 1"));

        // 異常系: .rs（文書以外）
        let err_rs = take_file(&rs, &Limits::default()).unwrap_err();
        assert!(err_rs.message(Lang::Ja).contains(".md または .txt"));

        // 異常系: ディレクトリ
        let err_dir = take_file(&dir, &Limits::default()).unwrap_err();
        assert!(err_dir.message(Lang::Ja).contains("ファイルではありません"));

        // 異常系: 存在しないファイル
        let err_notfound = take_file(&dir.join("nonexistent.md"), &Limits::default()).unwrap_err();
        assert!(err_notfound.message(Lang::Ja).contains("見つかりません"));

        // 正常系: 大文字拡張子 .MD と .markdown
        let md_upper = dir.join("TEST.MD");
        let markdown = dir.join("test.markdown");
        std::fs::write(&md_upper, "# Upper\n").unwrap();
        std::fs::write(&markdown, "# Markdown\n").unwrap();
        assert!(take_file(&md_upper, &Limits::default()).is_ok());
        assert!(take_file(&markdown, &Limits::default()).is_ok());

        // 正常系: 空ファイル
        let empty = dir.join("empty.md");
        std::fs::write(&empty, "").unwrap();
        let snap_empty = take_file(&empty, &Limits::default()).expect("空ファイルも成功する");
        assert_eq!(snap_empty.files[0].bytes, 0);

        // 異常系: 上限サイズ超過
        let huge = dir.join("huge.md");
        let huge_bytes = vec![b'a'; MAX_FILE_BYTES + 1];
        std::fs::write(&huge, huge_bytes).unwrap();
        let err_huge = take_file(&huge, &Limits::default()).unwrap_err();
        assert!(err_huge.message(Lang::Ja).contains("上限"));

        // 設定の上限を上げれば、同じファイルが通る。下げれば、推奨値より小さいファイルも弾く（文書モードも設定に従う）
        let raised = Limits { max_file_bytes: MAX_FILE_BYTES + 10, ..Limits::default() };
        assert!(take_file(&huge, &raised).is_ok(), "設定の上限を上げたら通る");
        let lowered = Limits { max_file_bytes: 5, ..Limits::default() };
        let err_low = take_file(&huge, &lowered).unwrap_err();
        assert!(matches!(err_low, SnapshotError::FileTooBig { max: 5, .. }), "{err_low:?}");

        // take_with_base がファイルパスで take_file に回るか
        let snap_via_base = take_with_base(md.to_str().unwrap(), &Limits::default(), None).expect("take_with_base should handle file");
        assert_eq!(snap_via_base.base.spec, "FILE");

        let _ = std::fs::remove_dir_all(&dir);
    }

    // ── SnapshotError: 言語の検査 ──

    fn sample_inner() -> SnapshotError {
        SnapshotError::GitSpawn { cause: "x-cause".into() }
    }

    /// 種類の一覧。`SnapshotError` に種類を足したら、ここにも足す（下の `kind` が、足し忘れをコンパイルで止める）。
    fn every_error() -> Vec<SnapshotError> {
        vec![
            sample_inner(),
            SnapshotError::GitFailed { args: "a b".into(), stderr: "x-stderr".into() },
            SnapshotError::GitExit { cmd: "rev-parse".into(), code: 128, stderr: "x-stderr".into() },
            SnapshotError::NotARepo { repo: "x-repo".into() },
            SnapshotError::FirstCommit { cause: Box::new(sample_inner()) },
            SnapshotError::FirstCommitWithGit { git: "x-git".into(), cause: Box::new(sample_inner()) },
            SnapshotError::BadBaseSpec { spec: "x-spec".into() },
            SnapshotError::BaseNotFound { spec: "x-spec".into() },
            SnapshotError::BadRev { rev: "x-rev".into() },
            SnapshotError::RevNotFound { rev: "x-rev".into() },
            SnapshotError::NoCommitsYet,
            SnapshotError::FileNotFound { path: "x-path".into(), cause: "x-cause".into() },
            SnapshotError::NotAFile { path: "x-path".into() },
            SnapshotError::NeedDocFile { path: "x-path".into() },
            SnapshotError::ReadFailed { cause: "x-cause".into() },
            SnapshotError::FileTooBig { bytes: 7, max: 9 },
        ]
    }

    /// 種類ごとの番号。**ワイルドカードを置かない**ので、種類を足すと、ここがコンパイルできなくなる。
    fn kind(e: &SnapshotError) -> usize {
        match e {
            SnapshotError::GitSpawn { .. } => 0,
            SnapshotError::GitFailed { .. } => 1,
            SnapshotError::GitExit { .. } => 2,
            SnapshotError::NotARepo { .. } => 3,
            SnapshotError::FirstCommit { .. } => 4,
            SnapshotError::FirstCommitWithGit { .. } => 5,
            SnapshotError::BadBaseSpec { .. } => 6,
            SnapshotError::BaseNotFound { .. } => 7,
            SnapshotError::BadRev { .. } => 8,
            SnapshotError::RevNotFound { .. } => 9,
            SnapshotError::NoCommitsYet => 10,
            SnapshotError::FileNotFound { .. } => 11,
            SnapshotError::NotAFile { .. } => 12,
            SnapshotError::NeedDocFile { .. } => 13,
            SnapshotError::ReadFailed { .. } => 14,
            SnapshotError::FileTooBig { .. } => 15,
        }
    }

    fn has_japanese(s: &str) -> bool {
        s.chars().any(|c| ('\u{3040}'..='\u{30ff}').contains(&c) || ('\u{4e00}'..='\u{9fff}').contains(&c))
    }

    #[test]
    fn the_list_of_every_snapshot_error_covers_every_kind() {
        let mut ids: Vec<usize> = every_error().iter().map(kind).collect();
        ids.sort_unstable();
        assert_eq!(ids, (0..16).collect::<Vec<_>>(), "`every_error()` に、足し忘れ・重複があります");
    }

    #[test]
    fn every_snapshot_error_in_english_has_no_japanese_and_no_leftover_placeholder() {
        for e in every_error() {
            let en = e.message(Lang::En);
            assert!(!has_japanese(&en), "英語に日本語が混ざっています: {e:?} => {en}");
            assert!(!en.contains('{') && !en.contains('}'), "プレースホルダが残っています: {e:?} => {en}");
            assert!(!en.trim().is_empty(), "空です: {e:?}");
        }
    }

    #[test]
    fn every_snapshot_error_in_japanese_has_no_leftover_placeholder() {
        for e in every_error() {
            let ja = e.message(Lang::Ja);
            assert!(!ja.contains('{') && !ja.contains('}'), "プレースホルダが残っています: {e:?} => {ja}");
            if !matches!(e, SnapshotError::GitFailed { .. }) {
                assert!(has_japanese(&ja), "日本語の文がありません: {e:?} => {ja}");
            }
        }
    }

    #[test]
    fn japanese_messages_are_unchanged_from_before_the_conversion() {
        // 直す前の文言と、一字一句同じ（期待値は変えない）
        let ja = |e: SnapshotError| e.message(Lang::Ja);
        assert_eq!(ja(SnapshotError::NotARepo { repo: "/r".into() }), "git のリポジトリではありません: /r");
        assert_eq!(ja(SnapshotError::GitSpawn { cause: "c".into() }), "git を起動できません: c");
        assert_eq!(ja(SnapshotError::GitFailed { args: "rev-parse HEAD".into(), stderr: "boom".into() }), "git rev-parse HEAD: boom");
        assert_eq!(ja(SnapshotError::GitExit { cmd: "merge-base".into(), code: 3, stderr: "s".into() }), "git merge-base が失敗しました（終了コード 3）: s");
        assert_eq!(ja(SnapshotError::FirstCommit { cause: Box::new(SnapshotError::GitSpawn { cause: "c".into() }) }), "最初のコミットを調べられません: git を起動できません: c");
        assert_eq!(ja(SnapshotError::FirstCommitWithGit { git: "g".into(), cause: Box::new(SnapshotError::GitFailed { args: "a".into(), stderr: "s".into() }) }), "最初のコミットを調べられません（git: g）: git a: s");
        assert_eq!(ja(SnapshotError::NoCommitsYet), "コミットがまだありません（HEAD が無い）");
        assert_eq!(ja(SnapshotError::RevNotFound { rev: "abc".into() }), "コミット `abc` が見つかりません");
        assert_eq!(ja(SnapshotError::FileTooBig { bytes: 7, max: 9 }), "ファイルサイズ（7 バイト）が上限（9 バイト）を超えています");
        assert_eq!(ja(SnapshotError::FileNotFound { path: "p".into(), cause: "c".into() }), "ファイルが見つかりません (p): c");
    }

    #[test]
    fn nested_snapshot_errors_are_composed_in_the_language_asked_for() {
        let e = SnapshotError::FirstCommit { cause: Box::new(SnapshotError::GitSpawn { cause: "c".into() }) };
        assert_eq!(e.message(Lang::En), "Cannot determine the first commit: Cannot start git: c");
    }

    #[test]
    fn real_failures_come_back_as_english_when_asked_in_english() {
        let dir = std::env::temp_dir().join(format!("mrcr-snap-en-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let d = dir.to_str().unwrap();
        // リポジトリではないフォルダ
        let e = toplevel(d).unwrap_err();
        assert!(matches!(e, SnapshotError::NotARepo { .. }), "{e:?}");
        let en = e.message(Lang::En);
        assert!(!has_japanese(&en), "{en}");
        // 文書ファイルではない拡張子
        let f = dir.join("a.rs");
        std::fs::write(&f, "x").unwrap();
        let e = take_file(&f, &Limits::default()).unwrap_err();
        assert!(matches!(e, SnapshotError::NeedDocFile { .. }), "{e:?}");
        assert!(!has_japanese(&e.message(Lang::En)));
        // 無いファイル
        let e = take_file(&dir.join("none.md"), &Limits::default()).unwrap_err();
        assert!(matches!(e, SnapshotError::FileNotFound { .. }), "{e:?}");
        assert!(!has_japanese(&e.message(Lang::En)));
        // 使えない比較元・コミット
        assert!(matches!(check_spec("-x").unwrap_err(), SnapshotError::BadBaseSpec { .. }));
        let _ = std::fs::remove_dir_all(&dir);
    }

    // ── 枠の文 ──

    fn every_frame() -> Vec<Frame<'static>> {
        vec![
            Frame::OpenRepoAt("/p"),
            Frame::OpenRepo,
            Frame::CliError,
            Frame::CliCwd,
            Frame::CliPath("/p"),
            Frame::CliHistory("/p"),
            Frame::CliLastReview,
            Frame::CliDiff,
        ]
    }

    #[test]
    fn every_frame_in_english_has_no_japanese_and_no_leftover_placeholder() {
        let inner = SnapshotError::NotARepo { repo: "/r".into() };
        for f in every_frame() {
            let en = inner.framed(Lang::En, f);
            assert!(!has_japanese(&en), "英語の枠に日本語が混ざっています: {f:?} => {en}");
            assert!(!en.contains('{') && !en.contains('}'), "{f:?} => {en}");
            assert!(en.contains("Not a git repository: /r"), "中身が入っていません: {en}");
        }
    }

    #[test]
    fn frames_in_japanese_are_unchanged_from_before_the_conversion() {
        let inner = SnapshotError::NotARepo { repo: "/r".into() };
        let c = "git のリポジトリではありません: /r";
        let ja = |f| inner.framed(Lang::Ja, f);
        assert_eq!(ja(Frame::OpenRepoAt("/p")), format!("リポジトリを開けません（/p）: {c}"));
        assert_eq!(ja(Frame::OpenRepo), format!("リポジトリを開けません: {c}"));
        assert_eq!(ja(Frame::CliError), format!("エラー: {c}"));
        assert_eq!(ja(Frame::CliCwd), format!("エラー: カレントディレクトリは Git リポジトリではありません: {c}"));
        assert_eq!(ja(Frame::CliPath("/p")), format!("エラー: 指定されたパス (/p) は有効な Git リポジトリではありません: {c}"));
        assert_eq!(ja(Frame::CliHistory("/p")), format!("エラー: 履歴のリポジトリ (/p) を開けません: {c}"));
        assert_eq!(ja(Frame::CliLastReview), format!("エラー: 前回レビューの検証に失敗しました: {c}"));
        assert_eq!(ja(Frame::CliDiff), format!("エラー: 差分の取得に失敗しました: {c}"));
    }

    // ── 実際の失敗が、期待の種類で返り、英語にも日本語が混ざらないこと ──

    fn english_is_clean(e: &SnapshotError) {
        let en = e.message(Lang::En);
        assert!(!has_japanese(&en), "{e:?} => {en}");
        assert!(!en.contains('{') && !en.contains('}'), "{e:?} => {en}");
    }

    #[test]
    fn real_failures_for_a_missing_base_a_missing_commit_and_no_head_have_the_right_kind() {
        let dir = scratch("kinds");
        run_git(&dir, &["init", "-q", "-b", "main"]);
        let d = dir.to_str().unwrap();
        // コミットが 1 つも無い（HEAD が無い）
        let e = take_with_base(d, &Limits::default(), None).unwrap_err();
        assert_eq!(e, SnapshotError::NoCommitsYet);
        english_is_clean(&e);
        std::fs::write(dir.join("a.txt"), "x\n").unwrap();
        run_git(&dir, &["add", "."]);
        run_git(&dir, &["commit", "-q", "-m", "one"]);
        // 存在しない比較元
        let e = take_with_base(d, &Limits::default(), Some("no-such-ref")).unwrap_err();
        assert!(matches!(&e, SnapshotError::BaseNotFound { spec } if spec == "no-such-ref"), "{e:?}");
        english_is_clean(&e);
        // 使えない書き方のコミット・存在しないコミット
        let e = take_commit(d, &Limits::default(), "-x").unwrap_err();
        assert!(matches!(e, SnapshotError::BadRev { .. }), "{e:?}");
        english_is_clean(&e);
        let e = take_commit(d, &Limits::default(), "deadbeef0000").unwrap_err();
        assert!(matches!(&e, SnapshotError::RevNotFound { rev } if rev == "deadbeef0000"), "{e:?}");
        english_is_clean(&e);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn first_commit_tells_not_found_from_failed_by_kind() {
        let dir = scratch("firstkind");
        // 「無い」: git でないフォルダ・フォルダが無い・コミットの無いリポジトリ → Ok(None)
        let plain = dir.join("plain");
        std::fs::create_dir_all(&plain).unwrap();
        assert_eq!(first_commit(plain.to_str().unwrap()), Ok(None));
        assert_eq!(first_commit(dir.join("gone").to_str().unwrap()), Ok(None));
        let empty = dir.join("empty");
        std::fs::create_dir_all(&empty).unwrap();
        run_git(&empty, &["init", "-q", "-b", "main"]);
        assert_eq!(first_commit(empty.to_str().unwrap()), Ok(None));
        // 失敗: リポジトリなのに、最初のコミットのオブジェクトが壊れている → 「無い」ではなく FirstCommit 系
        let broken = dir.join("broken");
        std::fs::create_dir_all(&broken).unwrap();
        run_git(&broken, &["init", "-q", "-b", "main"]);
        std::fs::write(broken.join("a.txt"), "x\n").unwrap();
        run_git(&broken, &["add", "."]);
        run_git(&broken, &["commit", "-q", "-m", "one"]);
        let head = run_git(&broken, &["rev-parse", "HEAD"]);
        let head = head.trim();
        std::fs::remove_file(broken.join(".git/objects").join(&head[..2]).join(&head[2..])).unwrap();
        let e = first_commit(broken.to_str().unwrap()).unwrap_err();
        assert!(matches!(e, SnapshotError::FirstCommit { .. } | SnapshotError::FirstCommitWithGit { .. }), "{e:?}");
        english_is_clean(&e);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_spawn_failure_is_never_replaced_by_a_user_facing_kind() {
        let spawn = || SnapshotError::GitSpawn { cause: "x".into() };
        let failed = || SnapshotError::GitFailed { args: "a".into(), stderr: "s".into() };
        let other = || SnapshotError::NoCommitsYet;
        // 起動できない失敗は、そのまま（「見つからない」「リポジトリではない」に見せない）
        assert_eq!(unless_spawn(spawn(), other), spawn());
        // git が失敗を返したときだけ、利用者向けの種類に置き換える
        assert_eq!(unless_spawn(failed(), other), other());
    }
}
