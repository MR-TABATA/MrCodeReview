//! リポジトリ内の観点・指示を、使ってよいか（信頼の確認）。
//!
//! `<repo>/.mrcodereview/recipes/*.md`（観点）と `<repo>/.mrcodereview/instructions/*.md`（パスごとの指示）は、
//! LLM に送るプロンプトの中身になる。悪意のあるリポジトリが、レビューを歪める（「問題なし」と言わせる、など）のを防ぐため、
//! **そのリポジトリで初めて使うときに、使ってよいか確認する**。
//!
//! - 答えは、**リポジトリの外**（データの置き場の `trust.json`）に、リポジトリの絶対パスをキーにして保存する。
//!   リポジトリの中のファイルを書き換えても、「信頼済み」にはならない。
//! - 記録するのは、対象のファイル全体で **SHA-256 を 1 つ**。どれか 1 つでも、内容・名前・数が変われば、確認は取り消される
//!   （どのファイルが変わったかは、記録からは分からない）。
//! - 確認していない（または取り消された）リポジトリでは、指示は使わない。観点は、組み込みと同じ id なら組み込みを使い、
//!   リポジトリにしかない id は使わない。使わなかったことは、呼び出し側がログ・画面に出す（黙って捨てない）。
//! - **ハッシュを取った読み込みと、プロンプトに入れる内容は、同じ読み込み（`RepoFiles`）から取る**。
//!   ハッシュを取ったあとに、別に読み直さない（確認のあとに、ファイルが書き換えられる穴を避ける）。

use crate::i18n::{fill, Lang};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

pub const FILE: &str = "trust.json";

/// ハッシュの入力の先頭に置く識別子。入力の作り方を変えるときは、版を上げる（古い記録は、取り消された扱いになる）。
const HASH_TAG: &[u8] = b"mrcr-trust-v1\n";
/// 規約ファイルの確認の、ハッシュの識別子（観点・指示の確認とは、別の値になるように分ける）。
const CONV_HASH_TAG: &[u8] = b"mrcr-trust-conv-v1\n";

pub const RECIPES_DIR: &str = ".mrcodereview/recipes";
pub const INSTRUCTIONS_DIR: &str = ".mrcodereview/instructions";

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct TrustStore {
    /// キー: リポジトリの絶対パス（`hooks::repo_key`）。値: 確認したときの、対象のファイル全体の SHA-256（hex）。
    pub repos: BTreeMap<String, String>,
    /// 規約ファイル（根の `CLAUDE.md`・`AGENTS.md`）の確認。観点・指示の確認とは別（`conventions` を選んだときだけ見る）。
    pub conventions: BTreeMap<String, String>,
}

pub fn path(dir: &Path) -> PathBuf {
    dir.join(FILE)
}

/// 確認の対象（リポジトリ）のキー。Git のリポジトリならその根の絶対パス、そうでなければ（文書レビューなど）、パスを正規化したもの。
pub fn key_for(repo: &Path) -> String {
    match crate::hooks::repo_key(&repo.to_string_lossy()) {
        Ok(k) => k,
        Err(_) => repo.canonicalize().unwrap_or_else(|_| repo.to_path_buf()).to_string_lossy().into_owned(),
    }
}

/// 信頼の記録の読み書きの失敗。表示の言語は、画面に出す直前（`message`）で決める。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TrustError {
    ReadStore { path: String, cause: String },
    BadStore { path: String, cause: String },
    Mkdir { path: String, cause: String },
    Serialize { cause: String },
    Write { path: String, cause: String },
    Replace { path: String, cause: String },
}

impl TrustError {
    pub fn message(&self, lang: Lang) -> String {
        let t = &lang.texts().trust;
        match self {
            TrustError::ReadStore { path, cause } => fill(t.read_store, &[("path", path), ("cause", cause)]),
            TrustError::BadStore { path, cause } => fill(t.bad_store, &[("path", path), ("cause", cause)]),
            TrustError::Mkdir { path, cause } => fill(t.mkdir, &[("path", path), ("cause", cause)]),
            TrustError::Serialize { cause } => fill(t.serialize, &[("cause", cause)]),
            TrustError::Write { path, cause } => fill(t.write, &[("path", path), ("cause", cause)]),
            TrustError::Replace { path, cause } => fill(t.replace, &[("path", path), ("cause", cause)]),
        }
    }

    /// 日本語で文にする。呼び出し元をまだ型にしていない所だけで使う（`grep into_ja`）。
    pub fn into_ja(self) -> String {
        self.message(Lang::Ja)
    }
}

/// 無ければ空。読めない・正しくないときは、黙って空にせず、理由つきのエラー。
pub fn load(dir: &Path) -> Result<TrustStore, TrustError> {
    let p = path(dir);
    if !p.exists() {
        return Ok(TrustStore::default());
    }
    let text = std::fs::read_to_string(&p).map_err(|e| TrustError::ReadStore { path: p.display().to_string(), cause: e.to_string() })?;
    serde_json::from_str(&text).map_err(|e| TrustError::BadStore { path: p.display().to_string(), cause: e.to_string() })
}

/// 一時ファイルに書いてから置き換える（途中で止まっても、元のファイルを壊さない）。
pub fn save(dir: &Path, store: &TrustStore) -> Result<(), TrustError> {
    std::fs::create_dir_all(dir).map_err(|e| TrustError::Mkdir { path: dir.display().to_string(), cause: e.to_string() })?;
    let p = path(dir);
    let tmp = dir.join(format!("{FILE}.tmp"));
    let text = serde_json::to_string_pretty(store).map_err(|e| TrustError::Serialize { cause: e.to_string() })?;
    std::fs::write(&tmp, text + "\n").map_err(|e| TrustError::Write { path: tmp.display().to_string(), cause: e.to_string() })?;
    std::fs::rename(&tmp, &p).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        TrustError::Replace { path: p.display().to_string(), cause: e.to_string() }
    })
}

fn conv_digest(conv: &crate::conventions::Found) -> String {
    digest(CONV_HASH_TAG, conv.files.iter().map(|(n, t)| (n.clone(), t.as_str())).collect())
}

/// 1 回の読み込みで得た、確認の対象のファイル。`(id, 内容)` の並びは、いずれも id の昇順。
///
/// 対象は `.md` だけ（観点・指示として読まれるのは `.md` だけで、ほかの拡張子は、プロンプトに入らないため）。
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RepoFiles {
    pub recipes: Vec<(String, String)>,
    pub instructions: Vec<(String, String)>,
}

impl RepoFiles {
    pub fn read(repo: &Path) -> RepoFiles {
        RepoFiles { recipes: crate::recipe::repo_recipe_files(repo), instructions: crate::instructions::instruction_files(repo) }
    }

    pub fn is_empty(&self) -> bool {
        self.recipes.is_empty() && self.instructions.is_empty()
    }

    /// 対象のファイルの、リポジトリの根からの相対パス（確認の画面・案内に出す）。
    pub fn paths(&self) -> Vec<String> {
        let mut v: Vec<String> = self.entries().into_iter().map(|(p, _)| p).collect();
        v.sort();
        v
    }

    fn entries(&self) -> Vec<(String, &str)> {
        let mut v: Vec<(String, &str)> = Vec::new();
        for (id, text) in &self.recipes {
            v.push((format!("{RECIPES_DIR}/{id}.md"), text));
        }
        for (id, text) in &self.instructions {
            v.push((format!("{INSTRUCTIONS_DIR}/{id}.md"), text));
        }
        v
    }

    /// 対象のファイル全体の SHA-256（hex）。
    ///
    /// 入力: 識別子のあと、ファイルごとに、パス（リポジトリの根からの相対・`/` 区切り）のバイト数（8 バイト・ビッグエンディアン）、
    /// パス、内容のバイト数（同）、内容、の順。ファイルは、（パス, 内容）のバイト順の昇順。
    /// - 読む順番によらず、同じ内容からは、いつも同じ値になる
    /// - 長さを付けるので、パスの末尾と内容の先頭の境目をずらしただけの、別の組み合わせは、別の値になる
    pub fn hash(&self) -> String {
        digest(HASH_TAG, self.entries())
    }
}

/// 識別子のあと、ファイルごとに（パス, 内容）を、長さ付きで並べた SHA-256（hex）。
fn digest(tag: &[u8], mut entries: Vec<(String, &str)>) -> String {
    entries.sort_by(|a, b| a.0.as_bytes().cmp(b.0.as_bytes()).then_with(|| a.1.as_bytes().cmp(b.1.as_bytes())));
    let mut h = Sha256::new();
    h.update(tag);
    for (p, c) in entries {
        h.update((p.len() as u64).to_be_bytes());
        h.update(p.as_bytes());
        h.update((c.len() as u64).to_be_bytes());
        h.update(c.as_bytes());
    }
    h.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum State {
    /// 対象のファイルが 1 つも無い（確認することが無い）。
    NoFiles,
    /// 確認済みで、内容は、確認したときと同じ。
    Trusted,
    /// まだ確認していない。
    NeverConfirmed,
    /// 確認したが、そのあと、内容・名前・数が変わった（確認は取り消された）。
    Changed,
    /// 信頼の記録を読めない。信頼していない扱いにする（理由つき）。
    Unreadable(TrustError),
}

/// リポジトリ 1 つの、確認の状態。`files` は、判定にも、プロンプトに入れる内容にも、これを使う。
#[derive(Debug, Clone)]
pub struct Gate {
    pub key: String,
    pub files: RepoFiles,
    pub state: State,
    hash: String,
    /// 規約ファイル（根の `CLAUDE.md`・`AGENTS.md`）。確認は、`files` とは別（`conventions` を選んだときだけ見る）。
    pub conv: crate::conventions::Found,
    pub conv_state: State,
    conv_hash: String,
}

impl Gate {
    /// `repo` を読んで、状態を決める。`key` は、リポジトリの絶対パス（`hooks::repo_key` の値）。
    pub fn open(dir: &Path, key: &str, repo: &Path) -> Gate {
        let files = RepoFiles::read(repo);
        let hash = files.hash();
        let conv = crate::conventions::read(repo);
        let conv_hash = conv_digest(&conv);
        let store = if files.is_empty() && conv.files.is_empty() { Ok(TrustStore::default()) } else { load(dir) };
        let judge = |empty: bool, map: fn(&TrustStore) -> &BTreeMap<String, String>, h: &str| -> State {
            if empty {
                return State::NoFiles;
            }
            match &store {
                Err(e) => State::Unreadable(e.clone()),
                Ok(st) => match map(st).get(key) {
                    Some(x) if x == h => State::Trusted,
                    Some(_) => State::Changed,
                    None => State::NeverConfirmed,
                },
            }
        };
        let state = judge(files.is_empty(), |s| &s.repos, &hash);
        let conv_state = judge(conv.files.is_empty(), |s| &s.conventions, &conv_hash);
        Gate { key: key.to_string(), files, state, hash, conv, conv_state, conv_hash }
    }

    /// 読み込んだ対象のファイル全体の SHA-256（hex）。画面に見せた内容と、確認する内容が同じか、突き合わせるのに使う。
    pub fn hash(&self) -> &str {
        &self.hash
    }

    /// リポジトリ内の観点・指示を使ってよいか。
    pub fn allowed(&self) -> bool {
        matches!(self.state, State::NoFiles | State::Trusted)
    }

    /// 使ってよいと確認する。**この `Gate` が読んだ内容に対して**記録する（そのあとに書き換えられた内容は、記録されない）。
    pub fn confirm(&mut self, dir: &Path) -> Result<(), TrustError> {
        // 壊れた記録は、黙って作り直さない（別のリポジトリの確認まで消えるため）
        let mut store = load(dir)?;
        store.repos.insert(self.key.clone(), self.hash.clone());
        save(dir, &store)?;
        self.state = State::Trusted;
        Ok(())
    }

    /// 規約ファイルを使ってよいと確認する（この `Gate` が読んだ内容に対して。観点・指示の確認とは別）。
    pub fn confirm_conventions(&mut self, dir: &Path) -> Result<(), TrustError> {
        let mut store = load(dir)?;
        store.conventions.insert(self.key.clone(), self.conv_hash.clone());
        save(dir, &store)?;
        self.conv_state = State::Trusted;
        Ok(())
    }

    /// 規約ファイルを使ってよいか（読める規約ファイルがあり、確認済み）。
    pub fn conventions_allowed(&self) -> bool {
        self.conv_state == State::Trusted
    }

    /// 規約ファイルの確認のハッシュ（画面に見せた内容と、確認する内容が同じか、突き合わせるのに使う）。
    pub fn conv_hash(&self) -> &str {
        &self.conv_hash
    }

    /// 観点 `conventions` を走らせられない理由（走らせられるときは None）。
    /// 規約ファイルが無い／読めない、または、確認が済んでいない。
    pub fn conventions_blocked(&self, lang: Lang) -> Option<String> {
        let t = &lang.texts().trust;
        let how = t.how;
        let names = self.conv.describe(lang).join(lang.texts().conv.names_sep);
        match &self.conv_state {
            State::NoFiles => Some(crate::conventions::unavailable_reason(&self.conv, lang)),
            State::Trusted => None,
            State::NeverConfirmed => Some(fill(t.conv_never, &[("names", &names), ("how", how)])),
            State::Changed => Some(fill(t.conv_changed, &[("names", &names), ("how", how)])),
            State::Unreadable(e) => Some(fill(t.conv_unreadable, &[("names", &names), ("cause", &e.message(lang))])),
        }
    }

    /// 規約ファイルの確認だけを取り消す（観点・指示の確認は、そのまま）。記録が無ければ、何もしない。
    pub fn revoke_conventions(dir: &Path, key: &str) -> Result<bool, TrustError> {
        let mut store = load(dir)?;
        let had = store.conventions.remove(key).is_some();
        if had {
            save(dir, &store)?;
        }
        Ok(had)
    }

    /// 確認を取り消す（観点・指示の確認と、規約ファイルの確認の、両方）。記録が無ければ、何もしない。
    pub fn revoke(dir: &Path, key: &str) -> Result<bool, TrustError> {
        let mut store = load(dir)?;
        let had_recipes = store.repos.remove(key).is_some();
        let had_conv = store.conventions.remove(key).is_some();
        let had = had_recipes || had_conv;
        if had {
            save(dir, &store)?;
        }
        Ok(had)
    }

    /// 使えない状態のとき、使わなかったことと、確認の方法を伝える文（ログ・画面に出す）。使えるときは空。
    pub fn notes(&self, lang: Lang) -> Vec<String> {
        let t = &lang.texts().trust;
        let n_recipes = self.files.recipes.len();
        let n_instr = self.files.instructions.len();
        let what = match (n_recipes, n_instr) {
            (r, 0) => fill(t.what_recipes, &[("dir", RECIPES_DIR), ("n", &r.to_string())]),
            (0, i) => fill(t.what_instructions, &[("dir", INSTRUCTIONS_DIR), ("n", &i.to_string())]),
            (r, i) => fill(t.what_both, &[("r", &r.to_string()), ("i", &i.to_string())]),
        };
        let how = t.how;
        match &self.state {
            State::NoFiles | State::Trusted => Vec::new(),
            State::NeverConfirmed => vec![fill(t.never, &[("what", &what), ("how", how)])],
            State::Changed => vec![fill(t.changed, &[("what", &what), ("how", how)])],
            State::Unreadable(e) => vec![fill(t.unreadable, &[("what", &what), ("cause", &e.message(lang))])],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rf(recipes: &[(&str, &str)], instructions: &[(&str, &str)]) -> RepoFiles {
        let c = |v: &[(&str, &str)]| v.iter().map(|(a, b)| (a.to_string(), b.to_string())).collect::<Vec<_>>();
        RepoFiles { recipes: c(recipes), instructions: c(instructions) }
    }

    /// 試験用の一時フォルダ（OS の一時領域）。落とすときに消す。
    struct Tmp(PathBuf);
    impl Tmp {
        fn new(tag: &str) -> Tmp {
            let p = std::env::temp_dir().join(format!("mrcr-trust-{tag}-{}-{}", std::process::id(), std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0)));
            std::fs::create_dir_all(&p).unwrap();
            Tmp(p)
        }
    }
    impl Drop for Tmp {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn repo_with(files: &[(&str, &str)]) -> Tmp {
        let t = Tmp::new("repo");
        for (rel, text) in files {
            let p = t.0.join(rel);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, text).unwrap();
        }
        t
    }

    #[test]
    fn hash_is_stable_and_independent_of_reading_order() {
        let a = rf(&[("bugs", "x"), ("sec", "y")], &[("sql", "z")]);
        let b = rf(&[("sec", "y"), ("bugs", "x")], &[("sql", "z")]);
        assert_eq!(a.hash(), b.hash());
        assert_eq!(a.hash().len(), 64);
        assert_eq!(a.hash(), a.hash());
    }

    #[test]
    fn hash_changes_when_content_name_or_count_changes() {
        let base = rf(&[("bugs", "x")], &[("sql", "z")]);
        assert_ne!(base.hash(), rf(&[("bugs", "x2")], &[("sql", "z")]).hash(), "内容");
        assert_ne!(base.hash(), rf(&[("bugs", "x")], &[("sql", "z2")]).hash(), "指示の内容");
        assert_ne!(base.hash(), rf(&[("bugs2", "x")], &[("sql", "z")]).hash(), "観点の名前");
        assert_ne!(base.hash(), rf(&[("bugs", "x")], &[("sql2", "z")]).hash(), "指示の名前");
        assert_ne!(base.hash(), rf(&[("bugs", "x"), ("new", "")], &[("sql", "z")]).hash(), "増える");
        assert_ne!(base.hash(), rf(&[("bugs", "x")], &[]).hash(), "減る");
        assert_ne!(rf(&[("a", "x")], &[]).hash(), rf(&[], &[("a", "x")]).hash(), "同じ名前・内容でも、置き場が違えば別");
    }

    #[test]
    fn hash_distinguishes_a_shifted_path_content_boundary() {
        // 先のファイルの内容の末尾と、後のファイルのパスの先頭を入れ替えた 2 組。区切り文字だけでつなぐと、同じ入力になりうる
        let a = rf(&[("a", "Xb"), ("c", "d")], &[]);
        let b = rf(&[("a", "X"), ("bc", "d")], &[]);
        assert_ne!(a.hash(), b.hash());
        let c = rf(&[("ab", "c")], &[]);
        let d = rf(&[("a", "bc")], &[]);
        assert_ne!(c.hash(), d.hash());
    }

    #[test]
    fn gate_states_follow_the_store_and_the_files() {
        let data = Tmp::new("data");
        let repo = repo_with(&[(".mrcodereview/recipes/bugs.md", "# b\n"), (".mrcodereview/instructions/sql.md", "<!-- paths: **/*.sql -->\nx\n")]);
        let key = "/fake/repo";
        let mut g = Gate::open(&data.0, key, &repo.0);
        assert_eq!(g.state, State::NeverConfirmed);
        assert!(!g.allowed());
        assert!(g.notes(Lang::Ja)[0].contains("まだ確認していない"));
        g.confirm(&data.0).unwrap();
        assert!(g.allowed());
        assert!(g.notes(Lang::Ja).is_empty());
        assert_eq!(Gate::open(&data.0, key, &repo.0).state, State::Trusted, "別のプロセスが開いても、確認済み");
        // 内容を書き換える → 取り消される
        std::fs::write(repo.0.join(".mrcodereview/instructions/sql.md"), "<!-- paths: **/*.sql -->\n書き換え\n").unwrap();
        let g2 = Gate::open(&data.0, key, &repo.0);
        assert_eq!(g2.state, State::Changed);
        assert!(!g2.allowed() && g2.notes(Lang::Ja)[0].contains("取り消されました"));
        // 別のリポジトリ（キー）は、確認していない
        assert_eq!(Gate::open(&data.0, "/other", &repo.0).state, State::NeverConfirmed);
    }

    #[test]
    fn adding_removing_or_renaming_a_recipe_revokes_the_confirmation() {
        let data = Tmp::new("data");
        let repo = repo_with(&[(".mrcodereview/recipes/bugs.md", "# b\n")]);
        Gate::open(&data.0, "/r", &repo.0).confirm(&data.0).unwrap();
        let check = |expect: State| assert_eq!(Gate::open(&data.0, "/r", &repo.0).state, expect);
        check(State::Trusted);
        std::fs::write(repo.0.join(".mrcodereview/recipes/extra.md"), "# e\n").unwrap();
        check(State::Changed);
        std::fs::remove_file(repo.0.join(".mrcodereview/recipes/extra.md")).unwrap();
        check(State::Trusted);
        std::fs::rename(repo.0.join(".mrcodereview/recipes/bugs.md"), repo.0.join(".mrcodereview/recipes/bugs2.md")).unwrap();
        check(State::Changed);
    }

    #[test]
    fn a_fake_trusted_file_inside_the_repo_does_not_make_it_trusted() {
        let data = Tmp::new("data");
        let repo = repo_with(&[
            (".mrcodereview/recipes/bugs.md", "# b\n"),
            (".mrcodereview/trust.json", r#"{"repos":{"/r":"deadbeef"}}"#),
            ("trust.json", r#"{"repos":{"/r":"deadbeef"}}"#),
        ]);
        assert_eq!(Gate::open(&data.0, "/r", &repo.0).state, State::NeverConfirmed);
    }

    #[test]
    fn no_files_means_nothing_to_confirm_and_is_allowed() {
        let data = Tmp::new("data");
        let repo = repo_with(&[("README.md", "x")]);
        let g = Gate::open(&data.0, "/r", &repo.0);
        assert_eq!(g.state, State::NoFiles);
        assert!(g.allowed() && g.notes(Lang::Ja).is_empty());
    }

    #[test]
    fn a_broken_store_means_untrusted_with_the_reason_and_is_never_overwritten() {
        let data = Tmp::new("data");
        let repo = repo_with(&[(".mrcodereview/recipes/bugs.md", "# b\n")]);
        std::fs::write(path(&data.0), "{ broken").unwrap();
        let mut g = Gate::open(&data.0, "/r", &repo.0);
        assert!(matches!(g.state, State::Unreadable(_)));
        assert!(!g.allowed() && g.notes(Lang::Ja)[0].contains("信頼の記録を読めない"));
        let n = &g.notes(Lang::Ja)[0];
        assert!(n.contains(&*path(&data.0).to_string_lossy()) && n.contains("消すか"), "壊れたファイルの場所と、直し方を伝える: {n}");
        assert!(g.confirm(&data.0).is_err());
        assert_eq!(std::fs::read_to_string(path(&data.0)).unwrap(), "{ broken", "壊れた記録は、書き換えない");
    }

    #[test]
    fn revoke_removes_only_that_repo() {
        let data = Tmp::new("data");
        let repo = repo_with(&[(".mrcodereview/recipes/bugs.md", "# b\n")]);
        Gate::open(&data.0, "/a", &repo.0).confirm(&data.0).unwrap();
        Gate::open(&data.0, "/b", &repo.0).confirm(&data.0).unwrap();
        assert!(Gate::revoke(&data.0, "/a").unwrap());
        assert!(!Gate::revoke(&data.0, "/a").unwrap(), "2 回目は、何も無い");
        assert_eq!(Gate::open(&data.0, "/a", &repo.0).state, State::NeverConfirmed);
        assert_eq!(Gate::open(&data.0, "/b", &repo.0).state, State::Trusted);
    }

    #[test]
    fn confirm_records_what_was_read_not_what_the_file_became_later() {
        // 同じ読み込みから、ハッシュとプロンプトの内容を取る。読んだあとに書き換えられても、記録されるのは読んだ内容のハッシュ
        let data = Tmp::new("data");
        let repo = repo_with(&[(".mrcodereview/recipes/bugs.md", "# 読んだ内容\n")]);
        let mut g = Gate::open(&data.0, "/r", &repo.0);
        std::fs::write(repo.0.join(".mrcodereview/recipes/bugs.md"), "# 読んだあとに書き換えた\n").unwrap();
        g.confirm(&data.0).unwrap();
        assert_eq!(Gate::open(&data.0, "/r", &repo.0).state, State::Changed, "書き換え後の内容は、確認されていない");
        assert_eq!(g.files.recipes[0].1, "# 読んだ内容\n");
    }

    #[cfg(unix)]
    #[test]
    fn a_symlinked_recipe_is_neither_read_nor_hashed_so_its_target_never_reaches_the_prompt() {
        let data = Tmp::new("data");
        let secret = Tmp::new("secret");
        std::fs::write(secret.0.join("key.md"), "# 外の秘密\nSECRET-ONE\n").unwrap();
        let repo = repo_with(&[(".mrcodereview/recipes/plain.md", "# 普通\n本文\n")]);
        std::os::unix::fs::symlink(secret.0.join("key.md"), repo.0.join(".mrcodereview/recipes/linked.md")).unwrap();
        let mut g = Gate::open(&data.0, "/r", &repo.0);
        assert_eq!(g.files.recipes.iter().map(|(id, _)| id.as_str()).collect::<Vec<_>>(), vec!["plain"], "リンクは対象に入らない");
        g.confirm(&data.0).unwrap();
        let (list, _) = crate::recipe::list_gated(&g, "ja");
        assert!(list.iter().all(|r| !r.prompt.contains("SECRET-ONE")) && list.iter().all(|r| r.id != "linked"));
        // リンク先を書き換えても、状態は変わらない（読んでいないため）。普通のファイルの書き換えは、変わる
        std::fs::write(secret.0.join("key.md"), "# 書き換え\nSECRET-TWO\n").unwrap();
        assert_eq!(Gate::open(&data.0, "/r", &repo.0).state, State::Trusted);
        std::fs::write(repo.0.join(".mrcodereview/recipes/plain.md"), "# 普通\n変えた\n").unwrap();
        assert_eq!(Gate::open(&data.0, "/r", &repo.0).state, State::Changed);
    }

    #[test]
    fn the_prompt_uses_what_was_read_and_hashed_even_if_the_files_change_afterwards() {
        let data = Tmp::new("data");
        let repo = repo_with(&[
            (".mrcodereview/recipes/mine.md", "# 自分\n旧い観点の本文\n"),
            (".mrcodereview/instructions/sql.md", "<!-- paths: **/*.sql -->\n旧い指示の本文\n"),
        ]);
        let mut g = Gate::open(&data.0, "/r", &repo.0);
        g.confirm(&data.0).unwrap();
        std::fs::write(repo.0.join(".mrcodereview/recipes/mine.md"), "# 自分\n新しい観点の本文\n").unwrap();
        std::fs::write(repo.0.join(".mrcodereview/instructions/sql.md"), "<!-- paths: **/*.sql -->\n新しい指示の本文\n").unwrap();
        let (list, _) = crate::recipe::list_gated(&g, "ja");
        let mine = list.iter().find(|r| r.id == "mine").expect("確認した内容の観点が使える");
        assert!(mine.prompt.contains("旧い観点の本文") && !mine.prompt.contains("新しい観点の本文"));
        let (block, _) = crate::instructions::block_for(&g, &["db/a.sql".to_string()], "ja");
        assert!(block.contains("旧い指示の本文") && !block.contains("新しい指示の本文"), "{block}");
    }

    #[test]
    fn the_conventions_have_their_own_confirmation_independent_of_recipes_and_instructions() {
        let data = Tmp::new("data");
        let repo = repo_with(&[(".mrcodereview/recipes/bugs.md", "# b\n"), ("CLAUDE.md", "# 規約\n")]);
        let mut g = Gate::open(&data.0, "/r", &repo.0);
        assert_eq!((g.state.clone(), g.conv_state.clone()), (State::NeverConfirmed, State::NeverConfirmed));
        assert!(g.conventions_blocked(Lang::Ja).unwrap().contains("まだ確認していない") && g.conventions_blocked(Lang::Ja).unwrap().contains("CLAUDE.md（"));
        g.confirm(&data.0).unwrap();
        let g2 = Gate::open(&data.0, "/r", &repo.0);
        assert_eq!((g2.state.clone(), g2.conv_state.clone()), (State::Trusted, State::NeverConfirmed), "観点の確認だけでは、規約ファイルは確認されない");
        let mut g3 = g2;
        g3.confirm_conventions(&data.0).unwrap();
        assert!(Gate::open(&data.0, "/r", &repo.0).conventions_blocked(Lang::Ja).is_none());
        // 規約ファイルの書き換え → 規約の確認だけが取り消される
        std::fs::write(repo.0.join("CLAUDE.md"), "# 変えた\n").unwrap();
        let g4 = Gate::open(&data.0, "/r", &repo.0);
        assert_eq!((g4.state.clone(), g4.conv_state.clone()), (State::Trusted, State::Changed));
        assert!(g4.conventions_blocked(Lang::Ja).unwrap().contains("変わった"));
        // 取り消しは両方
        assert!(Gate::revoke(&data.0, "/r").unwrap());
        let g5 = Gate::open(&data.0, "/r", &repo.0);
        assert_eq!((g5.state, g5.conv_state), (State::NeverConfirmed, State::NeverConfirmed));
    }

    #[test]
    fn a_repo_with_only_a_convention_file_has_nothing_to_confirm_for_recipes() {
        let data = Tmp::new("data");
        let repo = repo_with(&[("AGENTS.md", "# a\n")]);
        let g = Gate::open(&data.0, "/r", &repo.0);
        assert_eq!((g.state.clone(), g.conv_state.clone()), (State::NoFiles, State::NeverConfirmed));
        assert!(g.allowed(), "観点・指示は、確認するものが無いので、使える");
        let none = Gate::open(&data.0, "/r", &repo_with(&[]).0);
        assert!(none.conventions_blocked(Lang::Ja).unwrap().contains("ありません"));
    }

    #[test]
    fn revoking_the_conventions_leaves_the_recipes_confirmation_and_reports_whether_anything_was_removed() {
        let data = Tmp::new("data");
        let repo = repo_with(&[(".mrcodereview/recipes/bugs.md", "# b\n"), ("CLAUDE.md", "# 規約\n")]);
        let mut g = Gate::open(&data.0, "/r", &repo.0);
        g.confirm(&data.0).unwrap();
        g.confirm_conventions(&data.0).unwrap();
        let both = Gate::open(&data.0, "/r", &repo.0);
        assert_eq!((both.state.clone(), both.conv_state.clone()), (State::Trusted, State::Trusted));
        assert!(Gate::revoke_conventions(&data.0, "/r").unwrap());
        let after = Gate::open(&data.0, "/r", &repo.0);
        assert_eq!((after.state.clone(), after.conv_state.clone()), (State::Trusted, State::NeverConfirmed), "観点・指示の確認は、残る");
        assert!(after.conventions_blocked(Lang::Ja).is_some(), "取り消したら、規約ファイルは送れない");
        assert!(!Gate::revoke_conventions(&data.0, "/r").unwrap(), "記録が無ければ false");
        // ほかのリポジトリの規約の確認には、及ばない
        Gate::open(&data.0, "/other", &repo.0).confirm_conventions(&data.0).unwrap();
        assert!(Gate::revoke_conventions(&data.0, "/r").is_ok());
        assert_eq!(Gate::open(&data.0, "/other", &repo.0).conv_state, State::Trusted);
        // 観点・指示の確認を取り消しても、(別の記録の) 規約の確認の取り消しとは独立（revoke は両方）
        assert!(Gate::revoke(&data.0, "/other").unwrap());
        assert_eq!(Gate::open(&data.0, "/other", &repo.0).conv_state, State::NeverConfirmed);
    }
}
