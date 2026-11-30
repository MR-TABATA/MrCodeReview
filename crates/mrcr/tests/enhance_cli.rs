use std::path::{Path, PathBuf};
use std::process::Command;

struct Tmp(PathBuf);
static COUNTER: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

impl Tmp {
    fn new(tag: &str) -> Tmp {
        let n = COUNTER.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let d = std::env::temp_dir().join(format!("mrcr-enhance-cli-{tag}-{}-{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        Tmp(d)
    }
}

impl Drop for Tmp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn git(dir: &Path, args: &[&str]) {
    let o = Command::new("git")
        .args(["-c", "user.name=t", "-c", "user.email=t@example.com", "-c", "commit.gpgsign=false"])
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap();
    assert!(o.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&o.stderr));
}

fn rev_parse(dir: &Path, rev: &str) -> String {
    let o = Command::new("git")
        .args(["rev-parse", rev])
        .current_dir(dir)
        .output()
        .unwrap();
    assert!(o.status.success());
    String::from_utf8(o.stdout).unwrap().trim().to_string()
}

fn setup_repo(name: &str) -> (Tmp, PathBuf) {
    let parent = Tmp::new("parent");
    let repo = parent.0.join(name);
    std::fs::create_dir_all(&repo).unwrap();
    git(&repo, &["init", "-q", "-b", "main"]);
    std::fs::write(repo.join("a.txt"), "hello\n").unwrap();
    git(&repo, &["add", "."]);
    git(&repo, &["commit", "-q", "-m", "init"]);
    (parent, repo)
}

#[test]
fn since_last_with_no_history_targets_uncommitted() {
    let (_parent, repo) = setup_repo("RepoNoHist");
    let data = Tmp::new("data");

    // 未コミットの変更を作る
    std::fs::write(repo.join("a.txt"), "hello modified\n").unwrap();

    let o = Command::new(env!("CARGO_BIN_EXE_mrcr"))
        .args(["review", "--since-last", "--mock", "-C"])
        .arg(&repo)
        .env("MRCR_DATA_DIR", &data.0)
        .output()
        .unwrap();

    let stderr = String::from_utf8_lossy(&o.stderr);
    // レビュー実行で指摘ありのため終了コードは 1
    assert_eq!(o.status.code(), Some(1), "stderr: {stderr}");
    assert!(stderr.contains("前回レビュー履歴なし → 未コミット差分を対象にします"), "{stderr}");
    assert!(stderr.contains("差分: 1 files changed"), "{stderr}");
}

#[test]
fn since_last_targets_commit_after_previous_review() {
    let (_parent, repo) = setup_repo("RepoWithHist");
    let data = Tmp::new("data");

    // 1. 初回コミット（a.txt の変更）を作り、--commit でレビュー実行（履歴に記録）
    std::fs::write(repo.join("a.txt"), "line 2\nline 3\nline 4\n").unwrap();
    git(&repo, &["commit", "-q", "-am", "commit 1"]);
    let c1 = rev_parse(&repo, "HEAD");
    let c1_short: String = c1.chars().take(7).collect();

    let o1 = Command::new(env!("CARGO_BIN_EXE_mrcr"))
        .args(["review", "--commit", "HEAD", "--mock", "-C"])
        .arg(&repo)
        .env("MRCR_DATA_DIR", &data.0)
        .output()
        .unwrap();
    assert_eq!(o1.status.code(), Some(1));

    // 2. コミット 2 で別ファイル b.txt（2 行）を追加
    std::fs::write(repo.join("b.txt"), "b1\nb2\n").unwrap();
    git(&repo, &["add", "b.txt"]);
    git(&repo, &["commit", "-q", "-m", "commit 2"]);

    // 3. 作業ツリーで未コミットの別ファイル c.txt（3 行）を追加
    std::fs::write(repo.join("c.txt"), "c1\nc2\nc3\n").unwrap();

    // 4. --since-last で実行
    let o2 = Command::new(env!("CARGO_BIN_EXE_mrcr"))
        .args(["review", "--since-last", "--mock", "-C"])
        .arg(&repo)
        .env("MRCR_DATA_DIR", &data.0)
        .output()
        .unwrap();

    let stderr = String::from_utf8_lossy(&o2.stderr);
    assert_eq!(o2.status.code(), Some(1), "stderr: {stderr}");
    // 前回の基準コミット（commit 1）以降が対象になっていること
    assert!(stderr.contains(&format!("前回レビュー ({c1_short}) 以降の差分を対象にします")), "{stderr}");
    // a.txt は含まれず、b.txt (+2) と c.txt (+3) の計 2 files changed, +5, -0 だけが対象になっていること
    assert!(stderr.contains("差分: 2 files changed, +5, -0"), "{stderr}");
}

#[test]
fn since_last_skips_hook_reviews_and_targets_manual_review() {
    let (_parent, repo) = setup_repo("RepoHookSkip");
    let data = Tmp::new("data");

    // 1. 手動レビュー用コミット A（file_a.txt: 2行）を作成し、手動レビュー実行
    std::fs::write(repo.join("file_a.txt"), "a1\na2\n").unwrap();
    git(&repo, &["add", "file_a.txt"]);
    git(&repo, &["commit", "-q", "-m", "commit A"]);
    let c_a = rev_parse(&repo, "HEAD");
    let c_a_short: String = c_a.chars().take(7).collect();

    let o_manual = Command::new(env!("CARGO_BIN_EXE_mrcr"))
        .args(["review", "--commit", "HEAD", "--mock", "-C"])
        .arg(&repo)
        .env("MRCR_DATA_DIR", &data.0)
        .output()
        .unwrap();
    assert_eq!(o_manual.status.code(), Some(1));

    // 2. フック用コミット B（file_b.txt: 1行）を作成し、--trigger hook でフックレビュー実行
    std::fs::write(repo.join("file_b.txt"), "b1\n").unwrap();
    git(&repo, &["add", "file_b.txt"]);
    git(&repo, &["commit", "-q", "-m", "commit B"]);
    let c_b = rev_parse(&repo, "HEAD");
    let c_b_short: String = c_b.chars().take(7).collect();

    let o_hook = Command::new(env!("CARGO_BIN_EXE_mrcr"))
        .args(["review", "--commit", "HEAD", "--trigger", "hook", "--mock", "-C"])
        .arg(&repo)
        .env("MRCR_DATA_DIR", &data.0)
        .output()
        .unwrap();
    assert_eq!(o_hook.status.code(), Some(1));

    // 3. 作業ツリーで未コミット変更（file_c.txt: 3行）を追加
    std::fs::write(repo.join("file_c.txt"), "c1\nc2\nc3\n").unwrap();

    // 4. --since-last を実行
    let o_since = Command::new(env!("CARGO_BIN_EXE_mrcr"))
        .args(["review", "--since-last", "--mock", "-C"])
        .arg(&repo)
        .env("MRCR_DATA_DIR", &data.0)
        .output()
        .unwrap();

    let stderr = String::from_utf8_lossy(&o_since.stderr);
    assert_eq!(o_since.status.code(), Some(1), "stderr: {stderr}");
    // 起点がフック（コミット B）ではなく、手動レビュー（コミット A）になっていること
    assert!(stderr.contains(&format!("前回レビュー ({c_a_short}) 以降の差分を対象にします")), "{stderr}");
    assert!(!stderr.contains(&c_b_short), "フックのコミット B が起点になってはいけない: {stderr}");
    // コミット A 以降の全差分（file_b.txt +1行 と file_c.txt +3行 = 2 files, +4行）が対象になっていること
    // （もしフック B が起点なら file_c.txt のみ 1 file, +3行 になってしまう）
    assert!(stderr.contains("差分: 2 files changed, +4, -0"), "{stderr}");
}

#[test]
fn hook_trigger_is_saved_as_hook_and_excluded_from_since_last() {
    let (_parent, repo) = setup_repo("RepoHookRecord");
    let data = Tmp::new("data");

    // 1. フックでレビューを実行
    std::fs::write(repo.join("hook.txt"), "hook content\n").unwrap();
    git(&repo, &["add", "hook.txt"]);
    git(&repo, &["commit", "-q", "-m", "hook commit"]);

    let o = Command::new(env!("CARGO_BIN_EXE_mrcr"))
        .args(["review", "--commit", "HEAD", "--trigger", "hook", "--mock", "-C"])
        .arg(&repo)
        .env("MRCR_DATA_DIR", &data.0)
        .output()
        .unwrap();
    assert_eq!(o.status.code(), Some(1));

    // 2. store から最新の記録を取り出し、trigger が 'hook' になっていることを確認
    let records = mrcr_core::store::load_all(&data.0);
    assert!(!records.is_empty(), "レビュー記録が保存されていること");
    let last_rec = records.last().unwrap();
    assert_eq!(last_rec.trigger.as_deref(), Some("hook"), "DB に trigger: 'hook' が記録されていること");

    // 3. この状態（フックの履歴のみ）で --since-last を呼ぶと、フックが除外され「前回レビュー履歴なし」として未コミットを対象にする
    std::fs::write(repo.join("work.txt"), "uncommitted work\n").unwrap();
    let o2 = Command::new(env!("CARGO_BIN_EXE_mrcr"))
        .args(["review", "--since-last", "--mock", "-C"])
        .arg(&repo)
        .env("MRCR_DATA_DIR", &data.0)
        .output()
        .unwrap();
    let stderr2 = String::from_utf8_lossy(&o2.stderr);
    assert_eq!(o2.status.code(), Some(1), "stderr: {stderr2}");
    assert!(stderr2.contains("前回レビュー履歴なし → 未コミット差分を対象にします"), "{stderr2}");
    assert!(stderr2.contains("差分: 1 files changed, +1, -0"), "{stderr2}");
}

#[test]
fn since_last_fails_when_base_commit_is_not_ancestor() {
    let (_parent, repo) = setup_repo("RepoRebase");
    let data = Tmp::new("data");

    // コミットしてレビュー実行
    std::fs::write(repo.join("a.txt"), "line 2\n").unwrap();
    git(&repo, &["commit", "-q", "-am", "commit 1"]);

    let o1 = Command::new(env!("CARGO_BIN_EXE_mrcr"))
        .args(["review", "--commit", "HEAD", "--mock", "-C"])
        .arg(&repo)
        .env("MRCR_DATA_DIR", &data.0)
        .output()
        .unwrap();
    assert_eq!(o1.status.code(), Some(1));

    // コミットを取り消して別の履歴を作る（HEAD の祖先から外す）
    git(&repo, &["reset", "--hard", "HEAD~1"]);
    git(&repo, &["checkout", "-q", "-b", "other-branch"]);
    std::fs::write(repo.join("b.txt"), "diverged\n").unwrap();
    git(&repo, &["add", "."]);
    git(&repo, &["commit", "-q", "-m", "other commit"]);

    // --since-last を実行
    let o2 = Command::new(env!("CARGO_BIN_EXE_mrcr"))
        .args(["review", "--since-last", "--mock", "-C"])
        .arg(&repo)
        .env("MRCR_DATA_DIR", &data.0)
        .output()
        .unwrap();

    // 祖先にないためエラー停止（コード 2）
    assert_eq!(o2.status.code(), Some(2));
    let stderr = String::from_utf8_lossy(&o2.stderr);
    assert!(stderr.contains("現在のブランチ履歴に見つかりません"), "{stderr}");
    assert!(stderr.contains("案内: 差分範囲を指定して実行してください"), "{stderr}");
}

#[test]
fn since_last_warns_on_uncovered_recipe() {
    let (_parent, repo) = setup_repo("RepoUncovered");
    let data = Tmp::new("data");

    // 1. bugs 観点のみで初回レビュー
    std::fs::write(repo.join("a.txt"), "change\n").unwrap();
    git(&repo, &["commit", "-q", "-am", "commit 1"]);

    let o1 = Command::new(env!("CARGO_BIN_EXE_mrcr"))
        .args(["review", "--commit", "HEAD", "-r", "bugs", "--mock", "-C"])
        .arg(&repo)
        .env("MRCR_DATA_DIR", &data.0)
        .output()
        .unwrap();
    assert_eq!(o1.status.code(), Some(1));

    // 2. --since-last で bugs と security を指定して実行
    std::fs::write(repo.join("a.txt"), "change 2\n").unwrap();

    let o2 = Command::new(env!("CARGO_BIN_EXE_mrcr"))
        .args(["review", "--since-last", "-r", "bugs,security", "--mock", "-C"])
        .arg(&repo)
        .env("MRCR_DATA_DIR", &data.0)
        .output()
        .unwrap();

    let stderr = String::from_utf8_lossy(&o2.stderr);
    assert_eq!(o2.status.code(), Some(1), "stderr: {stderr}");
    assert!(stderr.contains("警告: 今回の観点のうち [security] は前回未実施のため"), "{stderr}");
}

#[test]
fn resolve_repo_by_folder_name_and_fails_on_duplicate() {
    let (_p1, repo1) = setup_repo("MyEditor");
    let (_p2, repo2) = setup_repo("MyEditor"); // 同名の別ディレクトリ
    let data = Tmp::new("data");

    // repo1 で未コミット変更を作ってレビュー実行
    std::fs::write(repo1.join("a.txt"), "r1\n").unwrap();
    let o1 = Command::new(env!("CARGO_BIN_EXE_mrcr"))
        .args(["review", "--mock", "-C"])
        .arg(&repo1)
        .env("MRCR_DATA_DIR", &data.0)
        .output()
        .unwrap();
    assert_eq!(o1.status.code(), Some(1));

    // 名前 "MyEditor" で指定して実行できる（履歴が 1 件なので解決される）
    std::fs::write(repo1.join("a.txt"), "r1 updated\n").unwrap();
    let o2 = Command::new(env!("CARGO_BIN_EXE_mrcr"))
        .args(["review", "--mock", "-C", "MyEditor"])
        .env("MRCR_DATA_DIR", &data.0)
        .output()
        .unwrap();
    let stderr2 = String::from_utf8_lossy(&o2.stderr);
    assert_eq!(o2.status.code(), Some(1), "stderr: {stderr2}");
    assert!(stderr2.contains("対象リポジトリ: MyEditor"), "{stderr2}");

    // repo2 でもレビューを実行して履歴に同名が 2 件ある状態にする
    std::fs::write(repo2.join("a.txt"), "r2\n").unwrap();
    let o3 = Command::new(env!("CARGO_BIN_EXE_mrcr"))
        .args(["review", "--mock", "-C"])
        .arg(&repo2)
        .env("MRCR_DATA_DIR", &data.0)
        .output()
        .unwrap();
    assert_eq!(o3.status.code(), Some(1));

    // 再度 "MyEditor" で指定すると重複エラーで Exit 2 になる
    let o4 = Command::new(env!("CARGO_BIN_EXE_mrcr"))
        .args(["review", "--mock", "-C", "MyEditor"])
        .env("MRCR_DATA_DIR", &data.0)
        .output()
        .unwrap();
    assert_eq!(o4.status.code(), Some(2));
    let stderr4 = String::from_utf8_lossy(&o4.stderr);
    assert!(stderr4.contains("該当する履歴が複数見つかりました"), "{stderr4}");
    assert!(stderr4.contains("案内: パス（-C <絶対パス>）で明示的に指定してください"), "{stderr4}");
}

#[test]
fn path_with_slashes_fails_without_falling_back_to_name_search() {
    let (_parent, repo) = setup_repo("UniqueEditor");
    let data = Tmp::new("data");

    // 履歴に UniqueEditor を登録
    std::fs::write(repo.join("a.txt"), "init change\n").unwrap();
    let o1 = Command::new(env!("CARGO_BIN_EXE_mrcr"))
        .args(["review", "--mock", "-C"])
        .arg(&repo)
        .env("MRCR_DATA_DIR", &data.0)
        .output()
        .unwrap();
    assert_eq!(o1.status.code(), Some(1));

    // パス形式（区切り文字を含む指定）で存在しないパスを渡す
    let o2 = Command::new(env!("CARGO_BIN_EXE_mrcr"))
        .args(["review", "--mock", "-C", "./typo/UniqueEditor"])
        .env("MRCR_DATA_DIR", &data.0)
        .output()
        .unwrap();

    assert_eq!(o2.status.code(), Some(2));
    let stderr2 = String::from_utf8_lossy(&o2.stderr);
    assert!(stderr2.contains("エラー: 指定されたパス (./typo/UniqueEditor) が見つかりません。"), "{stderr2}");
    // 履歴からの候補一覧や「対象リポジトリ: UniqueEditor」にフォールバックしていないこと
    assert!(!stderr2.contains("対象リポジトリ: UniqueEditor"), "{stderr2}");
}

#[test]
fn huge_diff_warning_boundary_test() {
    let (_parent, repo) = setup_repo("RepoHugeDiff");
    let data = Tmp::new("data");

    // 1. 2,000 行ちょうどの変更: 元の 1 行削除 + 1,999 行追加 = 計 2,000 行。警告は出ない
    let lines_1999 = (0..1999).map(|i| format!("line {i}\n")).collect::<String>();
    std::fs::write(repo.join("a.txt"), &lines_1999).unwrap();

    let o1 = Command::new(env!("CARGO_BIN_EXE_mrcr"))
        .args(["review", "--mock", "-C"])
        .arg(&repo)
        .env("MRCR_DATA_DIR", &data.0)
        .output()
        .unwrap();

    let stderr1 = String::from_utf8_lossy(&o1.stderr);
    assert_eq!(o1.status.code(), Some(1));
    assert!(stderr1.contains("差分: 1 files changed, +1999, -1"), "{stderr1}");
    assert!(!stderr1.contains("警告: 差分が巨大です"), "{stderr1}");

    // 2. 2,001 行の変更: 元の 1 行削除 + 2,000 行追加 = 計 2,001 行。警告が出る
    let lines_2000 = (0..2000).map(|i| format!("line {i}\n")).collect::<String>();
    std::fs::write(repo.join("a.txt"), &lines_2000).unwrap();

    let o2 = Command::new(env!("CARGO_BIN_EXE_mrcr"))
        .args(["review", "--mock", "-C"])
        .arg(&repo)
        .env("MRCR_DATA_DIR", &data.0)
        .output()
        .unwrap();

    let stderr2 = String::from_utf8_lossy(&o2.stderr);
    assert_eq!(o2.status.code(), Some(1));
    assert!(stderr2.contains("差分: 1 files changed, +2000, -1"), "{stderr2}");
    assert!(stderr2.contains("警告: 差分が巨大です（計 2001 行）"), "{stderr2}");
}
