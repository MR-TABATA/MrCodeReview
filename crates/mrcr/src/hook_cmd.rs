//! `mrcr hook` — コミットのあとに自動でレビューを走らせる Git フック（post-commit）。
//!
//! - `enable` / `disable` / `status`: 人（と GUI）が使う。設定は、データの置き場の `hooks.json`（`mrcr_core::hooks`）。
//! - `log`: 最近の実行の経過（どのコミットを、どの観点で、何件・何秒で）を見る。
//! - `run post-commit`: Git のフックから呼ばれる。設定が OFF・無ければ、何もしない。ON なら、**観点ごとに**自分自身を
//!   `review --commit <ハッシュ>` で呼んで、結果を通常の履歴に入れ、経過（開始・観点ごと・終了）を `hooks.log` に残す。
//!   観点ごとに分けるので、1 つが失敗しても、残りは続けて走る。コミットは止めないので、常に終了コード 0。

use crate::args::HookAction;
use mrcr_core::hooks;
use mrcr_core::i18n::{fill, HookTexts, Lang, RunTexts};
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::Instant;

/// `lang` は、人が使う操作（enable / disable / status / log）の表示言語（`--lang`）。
/// `run`（Git のフックから呼ばれる）は、言語を渡せないので、データの置き場の設定（`settings.json` の `language`）で決める。
pub fn run(action: HookAction, lang: &str) -> i32 {
    let human = Lang::from_code(lang).unwrap_or_default();
    let dir = crate::resolve_data_dir(human);
    let t = human.texts();
    match action {
        HookAction::Enable { repo, recipe, spec, ext_spec } => {
            let recipes: Vec<String> = recipe.split(',').map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect();
            let r = hooks::set_specs(&dir, &repo.to_string_lossy(), true, &recipes, &spec, &ext_spec, human);
            if r.is_ok() {
                let wants_conv = recipes.iter().any(|r| r == mrcr_core::conventions::RECIPE_ID);
                crate::trust_cmd::offer_after_hook_enable(&dir, &repo, wants_conv, human);
            }
            report(human, r)
        }
        HookAction::Disable { repo } => {
            // 観点と設計書は残す（いまの設定を読んで、そのまま渡す）
            let (recipes, spec, ext_spec) = match hooks::status(&dir, &repo.to_string_lossy(), human) {
                Ok(s) => (s.recipes, s.specs, s.ext_specs),
                Err(e) => {
                    eprintln!("{}", fill(t.run.err_plain, &[("e", &e.message(human))]));
                    return 2;
                }
            };
            report(human, hooks::set_specs(&dir, &repo.to_string_lossy(), false, &recipes, &spec, &ext_spec, human))
        }
        HookAction::Log { repo, count, json } => log_cmd(human, &dir, &repo.to_string_lossy(), count, json),
        HookAction::Status { repo, json } => match hooks::status(&dir, &repo.to_string_lossy(), human) {
            Ok(s) if json => {
                println!("{}", serde_json::to_string_pretty(&s).unwrap_or_default());
                0
            }
            Ok(s) => {
                print_status(&t.hook, &t.run, &s);
                0
            }
            Err(e) => {
                eprintln!("{}", fill(t.run.err_plain, &[("e", &e.message(human))]));
                2
            }
        },
        HookAction::Run { name, verbose, mock } => run_hook(&dir, &name, verbose, mock, Lang::from_settings_dir(&dir)),
    }
}

fn report(lang: Lang, r: Result<hooks::Status, hooks::HookError>) -> i32 {
    let t = lang.texts();
    match r {
        Ok(s) => {
            print_status(&t.hook, &t.run, &s);
            0
        }
        Err(e) => {
            eprintln!("{}", fill(t.run.err_plain, &[("e", &e.message(lang))]));
            2
        }
    }
}

fn print_status(h: &HookTexts, r: &RunTexts, s: &hooks::Status) {
    println!("{}", fill(h.st_repo, &[("repo", &s.repo)]));
    println!("{}", fill(h.st_setting, &[("state", if s.enabled { "ON" } else { "OFF" }), ("recipes", &s.recipes.join(", "))]));
    for sp in &s.specs {
        println!("{}", fill(h.st_spec, &[("sp", sp)]));
    }
    for sp in &s.ext_specs {
        println!("{}", fill(h.st_ext_spec, &[("sp", sp)]));
    }
    println!("{}", fill(h.st_hook, &[("state", if s.installed { h.hook_in } else { h.hook_out })]));
    match (&s.hook_cli, &s.cli) {
        (Some(hc), Some(c)) if hc != c => {
            println!("{}", fill(h.st_cli_hook, &[("h", hc)]));
            println!("{}", fill(h.st_cli_found, &[("c", c)]));
        }
        (Some(hc), _) => println!("{}", fill(h.st_cli_hook, &[("h", hc)])),
        (None, Some(c)) => println!("{}", fill(h.st_cli_on, &[("c", c)])),
        (None, None) => println!("{}", h.st_cli_none),
    }
    if let Some(b) = &s.blocked {
        println!("{}", fill(r.notice, &[("n", b)]));
    }
    if s.target_missing {
        println!("{}", h.st_target_missing);
    }
    match &s.last_run {
        Some(l) => println!("{}", fill(h.st_last, &[("message", &l.message), ("code", &l.code.to_string())])),
        None => println!("{}", h.st_last_none),
    }
    if s.log_unreadable > 0 {
        println!("{}", fill(h.st_unreadable, &[("n", &s.log_unreadable.to_string())]));
    }
}

/// ミリ秒の時刻を、手元の時刻の文字列にする（macOS の `date -r`）。できなければ、数字のまま。
fn clock(ms: u64) -> String {
    Command::new("date")
        .args(["-r", &(ms / 1000).to_string(), "+%Y-%m-%d %H:%M:%S"])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .unwrap_or_else(|| ms.to_string())
}

fn secs(h: &HookTexts, ms: u64) -> String {
    fill(h.secs, &[("n", &format!("{:.1}", ms as f64 / 1000.0))])
}

fn state_label(h: &HookTexts, state: &str) -> &'static str {
    match state {
        "running" => h.state_running,
        "done" => h.state_done,
        "failed" => h.state_failed,
        "aborted" => h.state_aborted,
        _ => "?",
    }
}

fn log_cmd(lang: Lang, dir: &Path, repo: &str, count: usize, json: bool) -> i32 {
    let t = lang.texts();
    let h = &t.hook;
    let key = match hooks::repo_key(repo) {
        Ok(k) => k,
        Err(e) => {
            eprintln!("{}", fill(t.run.err_plain, &[("e", &e.message(lang))]));
            return 2;
        }
    };
    let runs = hooks::recent_runs(dir, &key, count.clamp(1, 50));
    // 読めなかった行は、黙って捨てない（実行が、見えないまま消えたように見えるため）
    let unreadable = hooks::log_unreadable(dir);
    if unreadable > 0 {
        eprintln!("{}", fill(h.log_unreadable_warn, &[("n", &unreadable.to_string())]));
    }
    if json {
        println!("{}", serde_json::to_string_pretty(&runs).unwrap_or_default());
        return 0;
    }
    if runs.is_empty() {
        println!("{}", fill(h.log_none, &[("key", &key)]));
        return 0;
    }
    for r in &runs {
        let commit = match (&r.commit, &r.subject) {
            (Some(c), Some(s)) => fill(h.commit_with, &[("c", c), ("s", s)]),
            (Some(c), None) => fill(h.commit_only, &[("c", c)]),
            _ => h.commit_unknown.to_string(),
        };
        let tail = [r.findings.map(|n| fill(h.findings_n, &[("n", &n.to_string())])), r.ms.map(|ms| secs(h, ms))].into_iter().flatten().collect::<Vec<_>>().join(h.item_sep);
        println!("{}  {commit}  [{}]{}", clock(r.started_at_ms), state_label(h, &r.state), if tail.is_empty() { String::new() } else { format!("  {tail}") });
        for st in &r.steps {
            if st.ok {
                println!("  [{}/{}] {:<14} {}  {}", st.index, st.total, st.recipe, fill(h.findings_n, &[("n", &st.findings.to_string())]), secs(h, st.ms));
            } else {
                println!("  [{}/{}] {:<14} {}  {}  {}", st.index, st.total, st.recipe, h.step_failed, secs(h, st.ms), st.error.as_deref().unwrap_or(""));
            }
        }
        if r.state == "running" && r.recipes.len() > r.steps.len() {
            let next = &r.recipes[r.steps.len()];
            println!("  [{}/{}] {:<14} {}", r.steps.len() + 1, r.recipes.len(), next, h.step_running);
        }
        if let Some(m) = &r.message {
            println!("  → {m}");
        }
    }
    0
}

fn git_out(root: &str, args: &[&str]) -> String {
    Command::new("git")
        .arg("-C")
        .arg(root)
        .args(args)
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .unwrap_or_default()
}

/// レビュー結果（`--format json`）の指摘の件数。読めなければ `None`。
fn count_findings(stdout: &[u8]) -> Option<usize> {
    let v: serde_json::Value = serde_json::from_slice(stdout).ok()?;
    let results = v.get("results")?.as_array()?;
    Some(results.iter().map(|r| r.get("findings").and_then(|f| f.as_array()).map(|a| a.len()).unwrap_or(0)).sum())
}

/// レビューが失敗したとき、標準エラーから、理由を 1 行取り出す。日本語の「エラー」だけに頼らない
/// （clap の `error: unexpected argument …` や、Rust の panic は英語）。
/// 優先: ① 「エラー」を含む最後の行 ② `error`・`panicked` を含む行 ③ 最後の空でない行。何も出ていなければ、終了コードを添えて、そう言う。
fn failure_reason(h: &HookTexts, stderr: &str, code: Option<i32>) -> String {
    let lines: Vec<&str> = stderr.lines().map(|l| l.trim()).filter(|l| !l.is_empty()).collect();
    let pick = lines
        .iter()
        .rev()
        .find(|l| l.contains("エラー") || l.starts_with("Error"))
        .or_else(|| lines.iter().find(|l| l.to_lowercase().contains("error") || l.contains("panicked")))
        .or_else(|| lines.last());
    match (pick, code) {
        // 拾った行が、本当の原因とは限らない。最後の行が別なら、それも添える（標準エラー全体は、長いので、ログには入れない）
        (Some(l), _) => match lines.last() {
            Some(last) if last != l => fill(h.reason_last, &[("l", l), ("last", last)]),
            _ => (*l).to_string(),
        },
        (None, Some(c)) => fill(h.reason_unknown_code, &[("c", &c.to_string())]),
        (None, None) => h.reason_unknown_signal.to_string(),
    }
}

/// レビュー 1 つの実行結果（終了コード・標準出力・標準エラー）から、(成功か, 指摘の件数, 失敗の理由) を決める。
/// 終了コード 0（指摘なし）・1（指摘あり）は成功。ただし、結果の JSON を読めなければ、件数を数えられないので、失敗にする。
fn classify(h: &HookTexts, code: Option<i32>, stdout: &[u8], stderr: &str) -> (bool, usize, Option<String>) {
    match code {
        Some(0) | Some(1) => match count_findings(stdout) {
            Some(n) => (true, n, None),
            None => (false, 0, Some(h.result_unreadable.to_string())),
        },
        other => (false, 0, Some(failure_reason(h, stderr, other))),
    }
}

/// 全観点の結果から、実行全体の（終了コード, メッセージ）を決める。0=指摘なし・1=指摘あり・2=失敗（一部の失敗を含む）。
fn summarize(h: &HookTexts, total: usize, findings: usize, failed: &[String]) -> (i32, String) {
    let first = failed.first().cloned().unwrap_or_default();
    if !failed.is_empty() && failed.len() == total {
        (2, fill(h.sum_all_failed, &[("first", &first)]))
    } else if !failed.is_empty() {
        (2, fill(h.sum_some_failed, &[("failed", &failed.len().to_string()), ("total", &total.to_string()), ("first", &first), ("findings", &findings.to_string())]))
    } else if findings > 0 {
        (1, fill(h.sum_findings, &[("n", &findings.to_string())]))
    } else {
        (0, h.sum_clean.to_string())
    }
}

/// 実行ログを書けなかったときは、握りつぶさず、標準エラーに出す
/// （フックの中では見えないが、手で走らせたとき・`--verbose` のときに分かる。画面に何も出ない原因は、たいていこれ）。
/// 書けなかったときは true（呼び出し側が、実行の結果にも反映したいときに使う）。
fn warn_log(lang: Lang, r: Result<(), hooks::HookError>) -> bool {
    if let Err(e) = r {
        eprintln!("{}", fill(lang.texts().hook.warn_log, &[("e", &e.message(lang))]));
        return true;
    }
    false
}

/// フックの本体。失敗は、握りつぶさず `hooks.log` に残す（コミットは止めないので、終了コードは 0）。
fn run_hook(dir: &Path, name: &str, verbose: bool, mock: bool, lang: Lang) -> i32 {
    let h = &lang.texts().hook;
    if name != hooks::HOOK_NAME {
        eprintln!("{}", fill(h.unsupported_hook, &[("name", name), ("list", hooks::HOOK_NAME)]));
        return 2;
    }
    let say = |text: String| {
        if verbose {
            eprintln!("{text}");
        }
    };
    let cwd = std::env::current_dir().map(|p| p.to_string_lossy().into_owned()).unwrap_or_else(|_| ".".into());
    let key = match hooks::repo_key(&cwd) {
        Ok(k) => k,
        Err(e) => {
            warn_log(lang, hooks::append_log(dir, &cwd, 2, &fill(h.no_repo, &[("e", &e.message(lang))])));
            say(fill(h.no_repo, &[("e", &e.message(lang))]));
            return 0;
        }
    };
    let cfg = match hooks::load(dir) {
        Ok(c) => c,
        Err(e) => {
            let e = e.message(lang);
            warn_log(lang, hooks::append_log(dir, &key, 2, &e));
            say(e);
            return 0;
        }
    };
    let Some(entry) = cfg.post_commit.get(&key).filter(|e| e.enabled) else {
        say(h.hook_off.to_string());
        return 0;
    };
    // rebase の途中は、コミットが作り直されるたびに呼ばれる。レビューせず、飛ばしたことを残す。
    if std::env::var(hooks::ENV_REBASING).is_ok_and(|v| v == "1") {
        warn_log(lang, hooks::append_log(dir, &key, 0, h.skipped_rebase));
        say(h.skipped_rebase.to_string());
        return 0;
    }
    let exe = match std::env::current_exe() {
        Ok(e) => e,
        Err(e) => {
            warn_log(lang, hooks::append_log(dir, &key, 2, &fill(h.no_exe, &[("e", &e.to_string())])));
            return 0;
        }
    };

    // コミットを固定する（観点の実行中に次のコミットが入っても、同じコミットを見続ける）。
    // フックのスクリプトが控えた値があれば、それを使う。無ければ（手で実行・古いスクリプト）、いまの HEAD。
    let head = std::env::var(hooks::ENV_COMMIT).ok().filter(|c| !c.is_empty()).unwrap_or_else(|| "HEAD".into());
    let full = git_out(&key, &["rev-parse", "--verify", "--end-of-options", &format!("{head}^{{commit}}")]);
    let short = git_out(&key, &["rev-parse", "--short", &full]);
    let subject = git_out(&key, &["log", "-1", "--format=%s", &full]);
    if full.is_empty() {
        warn_log(lang, hooks::append_log(dir, &key, 2, h.no_head));
        return 0;
    }
    let run = hooks::new_run_id();
    let started = Instant::now();
    let total = entry.recipes.len();
    warn_log(lang, hooks::log_start(dir, &key, &run, &short, &subject, &entry.recipes));
    say(fill(h.start, &[("short", &short), ("subject", &subject), ("total", &total.to_string())]));

    // リポジトリ内の観点・指示を、確認が済んでいないため使わないときは、そのことを、この実行に添えて残す（黙って捨てない）。
    // ここでは聞かない（フックは背景で動く）。レビュー本体（`review`）が、同じ規則で、使うか使わないかを決める。
    let gate = mrcr_core::trust::Gate::open(dir, &key, Path::new(&key));
    let mut notes = gate.notes(lang);
    if entry.recipes.iter().any(|r| r == mrcr_core::conventions::RECIPE_ID) {
        notes.extend(gate.conventions_blocked(lang));
    }
    if gate.allowed() {
        notes.extend(mrcr_core::instructions::load(&gate.files.instructions, lang).notes);
    }
    // 案内を hooks.log に書けなかった件数。フックだけを使う人は、ログでしか理由を追えないので、実行の結果にも添える
    let mut lost_notes = 0usize;
    for n in notes {
        if warn_log(lang, hooks::log_note(dir, &key, &run, &n)) {
            lost_notes += 1;
        }
        say(fill(lang.texts().run.notice, &[("n", &n)]));
    }

    let mut findings_total = 0usize;
    let mut failed: Vec<String> = Vec::new();
    for (i, recipe) in entry.recipes.iter().enumerate() {
        let t = Instant::now();
        say(fill(h.step_start, &[("i", &(i + 1).to_string()), ("t", &total.to_string()), ("recipe", recipe)]));
        let mut cmd = Command::new(&exe);
        cmd.args(["review", "--lang", lang.code(), "--commit", &full, "--format", "json", "--stdout", "-C", &key, "-r", recipe, "--trigger", "hook"]);
        for sp in entry.spec_list() {
            cmd.args(["--spec", &sp]);
        }
        // 設計書フォルダ（リポジトリの外）の設計書。フォルダの場所は、子の `mrcr review` が、保存した設定から読む
        // （読めなければ、子が失敗し、その理由が、ここで hooks.log に残る。コミットは止まらない）
        for sp in &entry.ext_specs {
            cmd.args(["--ext-spec", sp]);
        }
        if mock {
            cmd.arg("--mock");
        }
        let out = cmd.stdout(Stdio::piped()).stderr(Stdio::piped()).output();
        let ms = t.elapsed().as_millis() as u64;
        let (ok, count, error) = match out {
            Ok(o) => classify(h, o.status.code(), &o.stdout, &String::from_utf8_lossy(&o.stderr)),
            Err(e) => (false, 0, Some(fill(h.spawn_failed, &[("e", &e.to_string())]))),
        };
        warn_log(lang, hooks::log_step(dir, &key, &run, recipe, i + 1, total, ok, count, ms, error.as_deref()));
        if ok {
            findings_total += count;
            say(fill(h.step_ok_say, &[("i", &(i + 1).to_string()), ("t", &total.to_string()), ("recipe", recipe), ("count", &count.to_string()), ("secs", &secs(h, ms))]));
        } else {
            let e = error.unwrap_or_default();
            say(fill(h.step_fail_say, &[("i", &(i + 1).to_string()), ("t", &total.to_string()), ("recipe", recipe), ("secs", &secs(h, ms)), ("e", &e)]));
            failed.push(e);
        }
    }

    let ms = started.elapsed().as_millis() as u64;
    let (code, mut message) = summarize(h, total, findings_total, &failed);
    if lost_notes > 0 {
        message.push_str(&fill(h.lost_notes, &[("n", &lost_notes.to_string())]));
    }
    warn_log(lang, hooks::log_end(dir, &key, &run, code, &message, findings_total, ms));
    say(fill(h.end_say, &[("message", &message), ("secs", &secs(h, ms))]));
    0
}

#[cfg(test)]
mod tests {
    use super::{classify, count_findings, failure_reason, summarize};
    use mrcr_core::i18n::{HookTexts, Lang};

    fn h() -> &'static HookTexts {
        &Lang::Ja.texts().hook
    }

    #[test]
    fn a_japanese_error_line_wins_and_the_latest_one_is_used() {
        let e = "レビュー開始: 1 ファイル\nエラー: 古い\n[1/1] レビュー中\nエラー (観点: bugs): LLM の呼び出しに失敗しました: 接続できません\n";
        assert_eq!(failure_reason(h(), e, Some(2)), "エラー (観点: bugs): LLM の呼び出しに失敗しました: 接続できません");
    }

    #[test]
    fn an_english_clap_error_is_used_and_the_last_line_is_added_when_it_differs() {
        let e = "error: unexpected argument '--provider' found\n\nUsage: mrcr review --commit [<REV>]\n\nFor more information, try '--help'.\n";
        assert_eq!(failure_reason(h(), e, Some(2)), "error: unexpected argument '--provider' found ／ 最後の行: For more information, try '--help'.");
        assert!(failure_reason(h(), "thread 'main' panicked at src/x.rs:1:1:\nboom", Some(101)).contains("panicked"));
    }

    #[test]
    fn without_any_error_word_the_last_line_is_used_and_nothing_at_all_says_so_with_the_code() {
        assert_eq!(failure_reason(h(), "start\nsomething odd happened\n", Some(3)), "something odd happened");
        assert!(failure_reason(h(), "", Some(3)).contains("終了コード 3"));
        assert!(failure_reason(h(), "  \n\n", None).contains("シグナル"));
    }

    #[test]
    fn the_japanese_error_that_is_also_the_last_line_is_not_repeated() {
        assert_eq!(failure_reason(h(), "開始\nエラー: 失敗しました\n", Some(2)), "エラー: 失敗しました");
    }

    const ONE_FINDING: &[u8] = br#"{"results":[{"recipe_id":"bugs","findings":[{"title":"x"},{"title":"y"}]},{"recipe_id":"errors","findings":[{"title":"z"}]}]}"#;

    #[test]
    fn findings_are_counted_across_recipes_and_unreadable_output_is_none() {
        assert_eq!(count_findings(ONE_FINDING), Some(3));
        assert_eq!(count_findings(br#"{"results":[]}"#), Some(0));
        assert_eq!(count_findings(b""), None);
        assert_eq!(count_findings(b"not json"), None);
        assert_eq!(count_findings(br#"{"other":1}"#), None);
    }

    #[test]
    fn exit_codes_0_and_1_with_readable_output_succeed_with_the_count() {
        assert_eq!(classify(h(), Some(1), ONE_FINDING, ""), (true, 3, None));
        assert_eq!(classify(h(), Some(0), br#"{"results":[]}"#, ""), (true, 0, None));
    }

    #[test]
    fn exit_code_0_or_1_with_broken_output_is_a_failure_not_zero_findings() {
        for code in [0, 1] {
            let (ok, n, err) = classify(h(), Some(code), b"{ broken", "");
            assert!(!ok && n == 0, "code={code}");
            assert!(err.unwrap().contains("結果を読めませんでした"));
        }
        assert!(!classify(h(), Some(0), b"", "").0, "出力が空でも、成功にしない");
    }

    #[test]
    fn other_exit_codes_and_signals_are_failures_with_a_reason() {
        let (ok, _, err) = classify(h(), Some(2), b"", "エラー: LLM の呼び出しに失敗しました\n");
        assert!(!ok);
        assert_eq!(err.as_deref(), Some("エラー: LLM の呼び出しに失敗しました"));
        let (ok, _, err) = classify(h(), None, b"", "");
        assert!(!ok && err.unwrap().contains("シグナル"));
        assert!(!classify(h(), Some(101), ONE_FINDING, "thread 'main' panicked").0, "終了コードが 0/1 以外なら、出力が読めても、失敗");
    }

    #[test]
    fn summarize_covers_none_found_all_failed_and_partial_failure() {
        assert_eq!(summarize(h(), 2, 0, &[]), (0, "レビュー完了（指摘なし）".to_string()));
        assert_eq!(summarize(h(), 2, 4, &[]), (1, "レビュー完了（指摘あり 4 件）".to_string()));
        let all = summarize(h(), 2, 0, &["a".to_string(), "b".to_string()]);
        assert_eq!(all.0, 2);
        assert!(all.1.starts_with("レビューに失敗しました: a"), "{}", all.1);
        let partial = summarize(h(), 2, 3, &["理由".to_string()]);
        assert_eq!(partial.0, 2, "一部の失敗でも、終了コードは 2");
        assert!(partial.1.contains("一部の観点が失敗しました（1/2）") && partial.1.contains("理由") && partial.1.contains("指摘は 3 件"), "{}", partial.1);
    }
}
