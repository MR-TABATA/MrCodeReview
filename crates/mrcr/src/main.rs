mod args;
mod handoff_cmd;
mod hook_cmd;
mod mcp_cmd;
mod trust_cmd;

use args::{Cli, Commands, RecipesAction, ReviewArgs};
use clap::{CommandFactory, Parser};
use clap_complete::{generate, Shell};
use mrcr_core::byok;
use mrcr_core::findings;
use mrcr_core::format::{CliReviewReport, RecipeReviewResult};
use mrcr_core::i18n::{fill, Lang};
use mrcr_core::provider::{self, AnthropicApi, Provider, ProviderInfo};
use mrcr_core::recipe::{self, Recipe};
use mrcr_core::related;
use mrcr_core::snapshot;
use mrcr_core::store::{self, ReviewRecord, SnapshotRecord};
use std::path::{Path, PathBuf};
use std::time::{Instant, SystemTime, UNIX_EPOCH};

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// データの置き場。GUI と同じ規則（`mrcr_core::datadir`）。旧の名前の置き場があれば、ロックを取れたときだけ移す。
/// ロックを取れない（GUI が動いている、など）ときは、何も動かさずに、使う置き場だけを決める。
fn resolve_data_dir(lang: Lang) -> PathBuf {
    resolve_data_dir_in(std::env::var("MRCR_DATA_DIR").ok().map(PathBuf::from), mrcr_core::datadir::default_base(), lang)
}

/// 基準のフォルダが取れないときの置き場と、その警告の文。
fn fallback_data_dir(lang: Lang) -> (PathBuf, String) {
    let dir = std::env::temp_dir().join(mrcr_core::datadir::DATA_ID);
    let warning = fill(&lang.texts().datadir.no_base, &[("dir", &dir.display().to_string())]);
    (dir, warning)
}

/// `resolve_data_dir` の本体。環境変数（`explicit`）と基準のフォルダ（`base`）を、引数で受ける（試験できるように）。
/// `explicit` があれば、ロックも移しもせず、そこをそのまま使う（隔離したデータを、本物と混ぜない）。
fn resolve_data_dir_in(explicit: Option<PathBuf>, base: Option<PathBuf>, lang: Lang) -> PathBuf {
    use mrcr_core::applock::{acquire, Acquired};
    use mrcr_core::datadir::{self, Mode};
    if let Some(dir) = explicit {
        return dir;
    }
    let Some(base) = base else {
        // 基準のフォルダが取れない（HOME が無い、など）。止めはしない（--no-save のような、記録を残さない実行もある）が、
        // 履歴・仕分けが、掃除や再起動で消える場所に書かれることを、警告する
        let (dir, warning) = fallback_data_dir(lang);
        eprintln!("{warning}");
        return dir;
    };
    // ロックは、置き場を決めるあいだだけ持つ（関数を出ると外れる）。
    let lock = acquire(&datadir::lock_file(&base, None));
    let mode = match &lock {
        Acquired::Locked(_) => Mode::Migrate,
        // GUI などが、すでに置き場を使っている。移しは、そちらが済ませている。動かさずに、決めるだけ
        Acquired::AlreadyRunning => Mode::ReadOnly,
        // ロックを試せなかった。移さないが、理由は言う（旧の置き場が残っていても、なぜ移らないのか分かるように）
        Acquired::Unsupported(why) => {
            eprintln!("{}", fill(lang.texts().datadir.lock_unsupported, &[("why", &why.to_string())]));
            Mode::ReadOnly
        }
    };
    datadir::resolve_in(&base, mode, lang).dir
}

fn resolve_api_key() -> Result<String, String> {
    if let Ok(key) = std::env::var("ANTHROPIC_API_KEY") {
        let trimmed = key.trim().to_string();
        if !trimmed.is_empty() {
            return Ok(trimmed);
        }
    }
    Err("Anthropic API キーが見つかりません。\n\
         環境変数 `ANTHROPIC_API_KEY` にキーを設定してください。\n\
         例: export ANTHROPIC_API_KEY=\"sk-ant-...\"\n\
         ※Claude.app や月額サブスク（Pro/Team）の認証とは異なり、Anthropic Console で発行した従量課金 API キーが必要です。".to_string())
}

pub fn normalize_recipe_id(id: &str) -> &str {
    match id.trim() {
        "bug" => "bugs",
        "error" | "exception" => "errors",
        "perf" => "performance",
        "test" => "tests",
        other => other,
    }
}

fn main() {
    let cli = Cli::parse();
    if let Some(shell_str) = cli.completions {
        print_completions(&shell_str, Lang::from_code(&cli.review.lang).unwrap_or_default());
        std::process::exit(0);
    }
    let code = match cli.command {
        Some(Commands::Completions { shell }) => {
            print_completions(&shell, Lang::from_code(&cli.review.lang).unwrap_or_default());
            0
        }
        Some(Commands::Recipes(a)) => match a.action {
            None | Some(RecipesAction::List) => run_recipes(&a.repo, &a.lang),
            Some(RecipesAction::Show { id }) => run_recipes_show(&a.repo, &a.lang, &id),
            Some(RecipesAction::Check { id, strict, json, ai, model, timeout, mock }) => {
                let ai = ai.then(|| AiOpts { model: model.unwrap_or_else(|| byok::DEFAULT_MODEL.to_string()), timeout, mock });
                run_recipes_check(&a.repo, &a.lang, id.as_deref(), strict, json, ai)
            }
        },
        Some(Commands::Handoff { action }) => handoff_cmd::run(action),
        Some(Commands::Mcp { action }) => mcp_cmd::run(action),
        Some(Commands::Hook { action }) => hook_cmd::run(action, &cli.review.lang),
        Some(Commands::Trust { repo, revoke, yes, status, json }) => trust_cmd::run(&resolve_data_dir(Lang::from_code(&cli.review.lang).unwrap_or_default()), &repo, revoke, yes, status, json, Lang::from_code(&cli.review.lang).unwrap_or_default()),
        Some(Commands::Review(args)) => run_review(args),
        None => run_review(cli.review),
    };
    std::process::exit(code);
}

fn print_completions(shell_str: &str, lang: Lang) {
    let shell = match shell_str.to_lowercase().as_str() {
        "bash" => Shell::Bash,
        "zsh" => Shell::Zsh,
        "fish" => Shell::Fish,
        "powershell" | "pwsh" => Shell::PowerShell,
        "elvish" => Shell::Elvish,
        other => {
            eprintln!("{}", fill(lang.texts().misc.unsupported_shell, &[("other", other)]));
            std::process::exit(1);
        }
    };
    let mut cmd = Cli::command();
    generate(shell, &mut cmd, "mrcr", &mut std::io::stdout());
}

/// `check --ai` の設定。
struct AiOpts {
    model: String,
    timeout: u64,
    mock: bool,
}

/// `mrcr recipes check [id]`。`--ai` を付けなければ、LLM は呼ばない。終了コード: エラーがあれば 1・警告だけなら 0（`strict` で 1）・検査できないとき 2。
/// `--ai` の指摘は警告として数える。LLM の呼び出しが失敗したら、結果は出さず、理由を標準エラーに出して 2。
/// スナップショットの失敗を、`--lang` で、枠の文に入れて文にする（枠も同じ言語）。
fn snap_framed(e: &snapshot::SnapshotError, lang: &str, frame: snapshot::Frame) -> String {
    e.framed(Lang::from_code(lang).unwrap_or_default(), frame)
}

fn run_recipes_check(repo: &Path, lang: &str, only: Option<&str>, strict: bool, json: bool, ai: Option<AiOpts>) -> i32 {
    let lang = Lang::from_code(lang).unwrap_or_default();
    let t = &lang.texts().run;
    let repo = repo.canonicalize().unwrap_or_else(|_| repo.to_path_buf());
    let mut report = match mrcr_core::recipe_check::check(&repo, only) {
        Ok(r) => r,
        Err(f) => {
            eprintln!("{}", mrcr_core::recipe_check::failure_message(&f, lang));
            return 2;
        }
    };
    let mut ai_summary = None;
    if let Some(o) = ai {
        let provider: Box<dyn Provider> = if o.mock {
            Box::new(provider::Mock)
        } else {
            let api_key = match resolve_api_key() {
                Ok(k) => k,
                Err(e) => {
                    eprintln!("{}", fill(t.err_plain, &[("e", &e.to_string())]));
                    return 2;
                }
            };
            Box::new(AnthropicApi::new(
                byok::Config { model: o.model.clone(), max_tokens: byok::DEFAULT_MAX_TOKENS },
                std::time::Duration::from_secs(o.timeout),
                Some(api_key),
            ).with_lang(lang))
        };
        eprintln!("{}", fill(t.ai_check, &[("model", &o.model.to_string())]));
        // 数本ずつ同時に送る（観点どうしは独立）。モックは、返事の順番を固定するため、1 本ずつ
        let concurrency = if o.mock { 1 } else { 4 };
        let progress = |n: usize, total: usize, id: &str| eprintln!("[{n}/{total}] {id}");
        match mrcr_core::recipe_check::apply_ai(&mut report, provider.as_ref(), lang, concurrency, &progress) {
            Ok(s) => ai_summary = Some(s),
            Err(e) => {
                eprintln!("{}: {e}", if lang == Lang::Ja { "エラー: AI の確認に失敗しました" } else { "Error: the AI check failed" });
                return 2;
            }
        }
    }
    if json {
        let mut v = mrcr_core::recipe_check::to_json(&report, lang);
        if let Some(s) = &ai_summary {
            v["ai"] = serde_json::json!({ "model": s.model, "checked": s.checked, "skipped": s.skipped, "dropped": s.dropped, "cost_usd": s.cost_usd });
        }
        match serde_json::to_string_pretty(&v) {
            Ok(s) => println!("{s}"),
            Err(e) => {
                eprintln!("Error: {e}");
                return 2;
            }
        }
    } else {
        print!("{}", mrcr_core::recipe_check::render(&report, lang));
        if let Some(s) = &ai_summary {
            println!("{}", mrcr_core::recipe_check::ai_summary_line(s, lang));
        }
    }
    report.exit_code(strict)
}

/// `mrcr recipes show <id>`。実際に使われる観点（リポジトリ側の上書き後）のヘッダと本文を、標準出力へ。無い id は、標準エラーに理由を出して 2。
fn run_recipes_show(repo: &Path, lang: &str, id: &str) -> i32 {
    let l = Lang::from_code(lang).unwrap_or_default();
    let t = &l.texts().run;
    let repo = repo.canonicalize().unwrap_or_else(|_| repo.to_path_buf());
    let all = recipe::list_with_lang(Some(&repo), lang);
    let Some(r) = all.iter().find(|r| r.id == id) else {
        let known: Vec<&str> = all.iter().map(|r| r.id.as_str()).collect();
        if l == Lang::Ja {
            eprintln!("{}", fill(t.recipe_unknown, &[("id", &id), ("known", &known.join(", "))]));
        } else {
            eprintln!("Error: no recipe `{id}`. Available: {}", known.join(", "));
        }
        return 2;
    };
    let c = &l.texts().cli;
    let overrides = r.source != "builtin" && mrcr_core::recipe_check::builtin_ids().contains(&r.id.as_str());
    let src = if r.source == "builtin" { c.recipes_src_builtin.to_string() } else { c.recipes_src_repo.to_string() };
    let src = match (overrides, l) {
        (true, Lang::Ja) => format!("{src}（組み込みを上書き）"),
        (true, Lang::En) => format!("{src} (overrides the built-in)"),
        (false, _) => src,
    };
    let mut markers: Vec<&str> = Vec::new();
    if r.needs_related {
        markers.push("related");
    }
    if r.needs_spec {
        markers.push("spec");
    }
    if r.opt_in {
        markers.push("opt-in");
    }
    let markers = if markers.is_empty() { "-".to_string() } else { markers.join(", ") };
    if l == Lang::Ja {
        println!("ID: {}\nタイトル: {}\n提供元: {src}\nマーカー: {markers}", r.id, r.title);
    } else {
        println!("ID: {}\nTitle: {}\nSource: {src}\nMarkers: {markers}", r.id, r.title);
    }
    println!("---");
    println!("{}", r.prompt.trim_end_matches('\n'));
    0
}

/// `mrcr recipes` の一覧の行（見出し・列名・区切り・各観点）。`<!-- opt-in -->` の観点の行にだけ、注記が付く。
fn recipes_listing(recipes: &[Recipe], lang: &str) -> Vec<String> {
    let c = &Lang::from_code(lang).unwrap_or_default().texts().cli;
    let mut out = vec![
        c.recipes_heading.to_string(),
        format!("{:<15} {:<20} {}", "ID", c.recipes_col_title, c.recipes_col_source),
        "-".repeat(50),
    ];
    for r in recipes {
        let src_label = if r.source == "builtin" { c.recipes_src_builtin } else { c.recipes_src_repo };
        if r.opt_in {
            out.push(format!("{:<15} {:<20} {} ({})", r.id, r.title, src_label, c.recipes_note_opt_in));
        } else {
            out.push(format!("{:<15} {:<20} {}", r.id, r.title, src_label));
        }
    }
    out
}

fn run_recipes(repo: &Path, lang: &str) -> i32 {
    let canonical_repo = match repo.canonicalize() {
        Ok(p) => p,
        Err(_) => repo.to_path_buf(),
    };
    let recipes = recipe::list_with_lang(Some(&canonical_repo), lang);
    for line in recipes_listing(&recipes, lang) {
        println!("{line}");
    }
    0
}

/// ファイル直接指定（.md / .txt）で実行できる観点。
const DOC_RECIPES: &[&str] = &["doc-core", "doc-claims", "doc-reality", "doc-steps", "builder-check"];
/// ファイル直接指定で、観点を指定しなかったときの既定。`builder-check`（計画前の質問を挙げる観点）は含めない（指定したときだけ走る。含めると、既定の LLM の呼び出しが 1 回増える）。
const DOC_DEFAULT_RECIPES: &[&str] = &["doc-core", "doc-claims", "doc-reality", "doc-steps"];

/// 対象リポジトリの解決（パス優先 ➔ 履歴からの名前解決 ➔ カレントディレクトリ）
fn resolve_target_repo(data_dir: &Path, raw_repo: &Path, lang: &str) -> Result<PathBuf, (String, i32)> {
    let t = &Lang::from_code(lang).unwrap_or_default().texts().run;
    let raw_str = raw_repo.to_string_lossy();
    if raw_str == "." {
        // カレントディレクトリ
        let top = snapshot::toplevel(".").map_err(|e| (snap_framed(&e, lang, snapshot::Frame::CliCwd), 2))?;
        return Ok(PathBuf::from(top));
    }

    // パスとして実在するか？
    if raw_repo.exists() {
        let top = snapshot::toplevel(&raw_str).map_err(|e| (snap_framed(&e, lang, snapshot::Frame::CliPath(&raw_repo.display().to_string())), 2))?;
        return Ok(PathBuf::from(top));
    }

    // 区切り文字（/ や \）を含む場合はパス指定の誤りとみなし、名前検索を行わずにエラーで止める
    if raw_str.contains('/') || raw_str.contains('\\') {
        return Err((
            fill(t.path_not_found, &[("path", &raw_repo.display().to_string())]),
            2,
        ));
    }

    // パス区切りを含まない単一の名前の場合のみ、履歴からフォルダ名として検索
    let name_str = raw_str.as_ref();
    let matches = store::find_repos_by_name(data_dir, name_str).map_err(|e| (fill(t.history_search_failed, &[("cause", &e.message(Lang::from_code(lang).unwrap_or_default()))]), 2))?;

    if matches.len() > 1 {
        let mut msg = fill(t.multiple_matches, &[("name", &name_str)]);
        for m in &matches {
            msg.push_str(&format!("  - {m}\n"));
        }
        msg.push_str(t.guidance_path);
        return Err((msg, 2));
    } else if matches.len() == 1 {
        let top = snapshot::toplevel(&matches[0]).map_err(|e| (snap_framed(&e, lang, snapshot::Frame::CliHistory(&matches[0])), 2))?;
        return Ok(PathBuf::from(top));
    }

    Err((
        fill(t.repo_not_found, &[("path", &raw_repo.display().to_string())]),
        2,
    ))
}

/// `--ext-spec` を読む。設計書フォルダは、`--spec-dir`（その実行だけ）、なければ、そのリポジトリの保存した設定。
/// 失敗は、文にして返す（呼び出し側が、終了コード 2 で出す）。
fn load_ext_specs(
    data_dir: &Path,
    repo_key: &str,
    spec_dir: Option<&Path>,
    args: &[String],
    lang: Lang,
) -> Result<Vec<mrcr_core::spec::SpecContext>, String> {
    let folder: PathBuf = match spec_dir {
        Some(d) => d.to_path_buf(),
        None => mrcr_core::spec_folder::get(data_dir, repo_key)
            .map_err(|e| e.message(lang))?
            .ok_or_else(|| mrcr_core::spec::SpecError::FolderNotSet.message(lang))?,
    };
    mrcr_core::spec::load_folder_spec_set(&folder, args).map_err(|e| e.message(lang))
}

fn run_review(args: ReviewArgs) -> i32 {
    let t = &Lang::from_code(&args.lang).unwrap_or_default().texts().run;
    let data_dir = resolve_data_dir(Lang::from_code(&args.lang).unwrap_or_default());
    let is_file_mode = args.file.is_some();

    let (repo_path, snap, base_label, last_review_info) = if let Some(file_path) = &args.file {
        let snap = match snapshot::take_file(file_path) {
            Ok(s) => s,
            Err(e) => {
                eprintln!("{}", snap_framed(&e, &args.lang, snapshot::Frame::CliError));
                return 2;
            }
        };
        let repo_dir = PathBuf::from(&snap.repo);
        (repo_dir, snap, t.base_file.to_string(), None)
    } else {
        let repo_path = match resolve_target_repo(&data_dir, &args.repo, &args.lang) {
            Ok(p) => p,
            Err((msg, code)) => {
                eprintln!("{msg}");
                return code;
            }
        };

        let repo_str = match repo_path.to_str() {
            Some(s) => s.to_string(),
            None => {
                eprintln!("{}", t.utf8);
                return 2;
            }
        };

        let repo_name = repo_path.file_name().and_then(|f| f.to_str()).unwrap_or(&repo_str);
        eprintln!("{}", fill(t.target_repo, &[("name", &repo_name), ("path", &repo_str)]));

        let (base_label, base_ref, last_info) = if args.since_last {
            match store::last_review_filtered(&data_dir, &repo_str, true) {
                Ok(None) => {
                    eprintln!("{}", t.no_prev);
                    (t.label_no_prev.to_string(), "HEAD".to_string(), None)
                }
                Ok(Some(last)) => {
                    match snapshot::last_review_option(&repo_path, &last, &args.lang) {
                        Ok(Some(base_opt)) => {
                            let short: String = base_opt.value.chars().take(7).collect();
                            eprintln!("{}", fill(t.since_last, &[("short", &short)]));
                            (fill(t.label_since_last, &[("short", &short)]), base_opt.value, Some(last))
                        }
                        Ok(None) => {
                            let short: String = last.head.chars().take(7).collect();
                            eprintln!("{}", fill(t.last_base_missing, &[("short", &short)]));
                            eprintln!("{}", t.guidance_range);
                            return 2;
                        }
                        Err(e) => {
                            eprintln!("{}", snap_framed(&e, &args.lang, snapshot::Frame::CliLastReview));
                            return 2;
                        }
                    }
                }
                Err(e) => {
                    eprintln!("{}", fill(t.history_read_failed, &[("cause", &e.message(Lang::from_code(&args.lang).unwrap_or_default()))]));
                    return 2;
                }
            }
        } else if let Some(rev) = args.commit.as_deref() {
            let label = if rev == "HEAD" {
                t.label_last_commit.to_string()
            } else {
                fill(t.label_commit, &[("rev", &rev.chars().take(12).collect::<String>())])
            };
            (label, rev.to_string(), None)
        } else {
            (args.base.clone(), args.base.clone(), None)
        };

        let taken = if !args.since_last && args.commit.is_some() {
            snapshot::take_commit(&repo_str, &snapshot::Limits::default().in_lang(Lang::from_code(&args.lang).unwrap_or_default()), &base_ref)
        } else {
            snapshot::take_with_base(&repo_str, &snapshot::Limits::default().in_lang(Lang::from_code(&args.lang).unwrap_or_default()), Some(&base_ref))
        };
        let snap = match taken {
            Ok(s) => s,
            Err(e) => {
                eprintln!("{}", snap_framed(&e, &args.lang, snapshot::Frame::CliDiff));
                return 2;
            }
        };
        (repo_path, snap, base_label, last_info)
    };

    let repo_str = repo_path.to_string_lossy().to_string();

    if snap.files.is_empty() {
        if args.stdout {
            println!("{}", fill(t.no_diff_println, &[("label", &base_label)]));
        } else {
            eprintln!("{}", t.no_files);
        }
        return 0;
    }

    if !is_file_mode {
        let mut added_lines = 0usize;
        let mut removed_lines = 0usize;
        for line in snap.diff_text.lines() {
            if line.starts_with('+') && !line.starts_with("+++") {
                added_lines += 1;
            } else if line.starts_with('-') && !line.starts_with("---") {
                removed_lines += 1;
            }
        }
        let total_diff_lines = added_lines + removed_lines;
        eprintln!(
            "{}",
            fill(
                t.diff_summary,
                &[("files", &snap.files.len().to_string()), ("added", &added_lines.to_string()), ("removed", &removed_lines.to_string()), ("label", &base_label)]
            )
        );
        if total_diff_lines > 2000 {
            eprintln!("{}", fill(t.huge_diff, &[("lines", &total_diff_lines.to_string())]));
        }
    }

    let recipe_str = if is_file_mode {
        args.recipe.unwrap_or_else(|| DOC_DEFAULT_RECIPES.join(","))
    } else {
        args.recipe.unwrap_or_else(|| "bugs".to_string())
    };

    // リポジトリ内の観点・指示は、確認が済んでいるときだけ使う（確認のハッシュを取った読み込みから、観点も指示も作る）。
    // フック（--trigger hook）は背景で動くので、その場では聞かない（確認は、フックを ON にするときに聞く）。
    // 規約ファイルの確認は、`conventions` を選んだときだけ聞く（選んでいなければ、規約ファイルには触れない）
    let wants_conventions = !is_file_mode && !args.all && recipe_str.split(',').any(|s| normalize_recipe_id(s) == mrcr_core::conventions::RECIPE_ID);
    let gate = trust_cmd::open_for_review(&data_dir, &repo_path, args.trigger.as_deref() != Some("hook"), wants_conventions, Lang::from_code(&args.lang).unwrap_or_default());
    for n in gate.notes(Lang::from_code(&args.lang).unwrap_or_default()) {
        eprintln!("{}", fill(t.notice, &[("n", &n.to_string())]));
    }
    let (all_recipes, skipped_recipes) = recipe::list_gated(&gate, &args.lang);
    // パスごとの指示。文書の直接指定（.md / .txt）では使わない。確認が済んでいなければ、空（使わなかったことは、上の注意に出ている）
    let instructions_block = if is_file_mode {
        String::new()
    } else {
        let changed: Vec<String> = snap.files.iter().map(|f| f.path.clone()).collect();
        let (block, notes) = mrcr_core::instructions::block_for(&gate, &changed, &args.lang);
        for n in notes {
            eprintln!("{}", fill(t.notice, &[("n", &n.to_string())]));
        }
        block
    };
    let target_recipes: Vec<Recipe> = if args.all {
        if is_file_mode {
            eprintln!("{}", fill(t.file_all, &[("list", &DOC_RECIPES.join(", "))]));
            return 2;
        }
        // `conventions` は、選んだときだけ規約ファイルを送る観点なので、全観点には含めない。
        // `<!-- opt-in -->` の印のある観点も、`-r <id>` で名前を指定したときだけ走る。
        recipe::for_all_run(all_recipes)
    } else {
        let mut list = Vec::new();
        for raw_id in recipe_str.split(',').map(|s| s.trim()).filter(|s| !s.is_empty()) {
            let id = normalize_recipe_id(raw_id);
            if is_file_mode && !DOC_RECIPES.contains(&id.as_ref()) {
                eprintln!("{}", fill(t.file_recipes, &[("list", &DOC_RECIPES.join(", ")), ("id", &raw_id)]));
                return 2;
            }
            match all_recipes.iter().find(|r| r.id == id).cloned() {
                Some(r) => list.push(r),
                None if skipped_recipes.iter().any(|s| s.as_str() == &*id) => {
                    eprintln!("{}", fill(t.untrusted_skip, &[("id", &raw_id)]));
                }
                None => {
                    eprintln!("{}", fill(t.recipe_not_found, &[("id", &raw_id)]));
                    return 2;
                }
            }
        }
        list
    };

    // `conventions`: 規約ファイルが無い・読めない・未確認のときは、走らせず、理由を出して飛ばす（黙って空のレビューにしない）
    let mut target_recipes = target_recipes;
    let conv_ctxs: Vec<mrcr_core::spec::SpecContext> = if target_recipes.iter().any(|r| r.id == mrcr_core::conventions::RECIPE_ID) {
        match gate.conventions_blocked(Lang::from_code(&args.lang).unwrap_or_default()) {
            Some(why) => {
                eprintln!("{}", fill(t.conventions_skipped, &[("id", mrcr_core::conventions::RECIPE_ID), ("why", &why.to_string())]));
                target_recipes.retain(|r| r.id != mrcr_core::conventions::RECIPE_ID);
                Vec::new()
            }
            None => {
                for n in gate.conv.skipped_notes(Lang::from_code(&args.lang).unwrap_or_default()) {
                    eprintln!("{}", fill(t.notice, &[("n", &n.to_string())]));
                }
                match mrcr_core::conventions::contexts(&gate.conv) {
                    Ok(v) => v,
                    Err(e) => {
                        eprintln!("{}", fill(t.err_recipe, &[("id", mrcr_core::conventions::RECIPE_ID), ("e", &e.message(Lang::from_code(&args.lang).unwrap_or_default()))]));
                        return 2;
                    }
                }
            }
        }
    } else {
        Vec::new()
    };
    if target_recipes.is_empty() {
        eprintln!("{}", t.no_recipes);
        return 2;
    }

    if let Some(last) = &last_review_info {
        let uncovered: Vec<_> = target_recipes.iter().filter(|r| !last.covered.contains(&r.id)).map(|r| r.id.as_str()).collect();
        if !uncovered.is_empty() {
            eprintln!("{}", fill(t.uncovered, &[("list", &uncovered.join(", "))]));
        }
    }

    let model_name = args.model.unwrap_or_else(|| byok::DEFAULT_MODEL.to_string());

    let (provider_box, provider_id, provider_label): (Box<dyn Provider>, String, String) = if args.mock {
        (Box::new(provider::Mock), "mock".into(), "Mock Provider (CLI Test)".into())
    } else {
        let api_key = match resolve_api_key() {
            Ok(k) => k,
            Err(e) => {
                eprintln!("{}", fill(t.err_plain, &[("e", &e.to_string())]));
                return 2;
            }
        };
        let api = AnthropicApi::new(
            byok::Config {
                model: model_name.clone(),
                max_tokens: byok::DEFAULT_MAX_TOKENS,
            },
            std::time::Duration::from_secs(args.timeout),
            Some(api_key),
        )
        .with_lang(Lang::from_code(&args.lang).unwrap_or_default());
        (Box::new(api), "anthropic-api".into(), "Anthropic API (CLI)".into())
    };

    let mut results: Vec<RecipeReviewResult> = Vec::new();

    // 設計書コンテキストの事前構築（標準入力の2重読み込み防止・ループ外で1度だけ解決）
    if (!args.spec.is_empty() || !args.ext_spec.is_empty()) && args.spec_text.is_some() {
        eprintln!("{}", t.spec_both);
        return 2;
    }
    let mut shared_spec_ctxs: Vec<mrcr_core::spec::SpecContext> = if !args.spec.is_empty() {
        let mut read_stdin = || {
            use std::io::Read;
            let mut buf = String::new();
            std::io::stdin().read_to_string(&mut buf).map(|_| buf).map_err(|e| e.to_string())
        };
        match mrcr_core::spec::load_spec_set(&repo_path, &args.spec, &mut read_stdin, Lang::from_code(&args.lang).unwrap_or_default()) {
            Ok(v) => v,
            Err(e) => {
                eprintln!("{}", fill(t.err_plain, &[("e", &e.message(Lang::from_code(&args.lang).unwrap_or_default()))]));
                return 2;
            }
        }
    } else if let Some(text) = &args.spec_text {
        let count = text.chars().count();
        match mrcr_core::spec::SpecContext::new(
            mrcr_core::spec::SpecSource::DirectPaste,
            fill(t.pasted, &[("count", &count.to_string())]),
            text.clone(),
        ) {
            Ok(ctx) => vec![ctx],
            Err(e) => {
                eprintln!("{}", fill(t.err_plain, &[("e", &e.message(Lang::from_code(&args.lang).unwrap_or_default()))]));
                return 2;
            }
        }
    } else {
        Vec::new()
    };
    // 設計書フォルダ（リポジトリの外）の設計書。`--spec` の分と合わせて、件数と文字数を数える
    if !args.ext_spec.is_empty() {
        let lang = Lang::from_code(&args.lang).unwrap_or_default();
        let ext = load_ext_specs(&data_dir, &repo_str, args.spec_dir.as_deref(), &args.ext_spec, lang)
            .and_then(|ext| {
                shared_spec_ctxs.extend(ext);
                mrcr_core::spec::check_spec_set(&shared_spec_ctxs).map_err(|e| e.message(lang))
            });
        if let Err(msg) = ext {
            eprintln!("{}", fill(t.err_plain, &[("e", &msg)]));
            return 2;
        }
    }

    let cli_texts = &Lang::from_code(&args.lang).unwrap_or_default().texts().cli;
    eprintln!(
        "{}",
        fill(cli_texts.review_start, &[("n", &snap.files.len().to_string()), ("base", &base_label)])
    );

    for (i, r) in target_recipes.iter().enumerate() {
        eprintln!(
            "{}",
            fill(
                cli_texts.review_running,
                &[
                    ("i", &(i + 1).to_string()),
                    ("n", &target_recipes.len().to_string()),
                    ("title", &r.title),
                    ("id", &r.id),
                ],
            )
        );

        let started = Instant::now();

        // `conventions` は、規約ファイルに、指定された設計書（--spec）を足したものを基準にする（件数・文字数は合わせて数える）。
        // 規約ファイルは、ほかの観点には渡さない
        let spec_ctxs: Vec<mrcr_core::spec::SpecContext> = if r.id == mrcr_core::conventions::RECIPE_ID {
            let mut all = conv_ctxs.clone();
            all.extend(shared_spec_ctxs.iter().cloned());
            if let Err(e) = mrcr_core::spec::check_spec_set(&all) {
                eprintln!("{}", fill(t.err_recipe, &[("id", &r.id), ("e", &e.message(Lang::from_code(&args.lang).unwrap_or_default()))]));
                return 2;
            }
            all
        } else if shared_spec_ctxs.is_empty() && r.needs_spec {
            eprintln!("{}", fill(t.need_spec, &[("id", &r.id)]));
            return 2;
        } else {
            shared_spec_ctxs.clone()
        };

        let related_block = if r.needs_related {
            related::render(&related::collect(&repo_path, &snap, &related::Limits::default(), Lang::from_code(&args.lang).unwrap_or_default()))
        } else {
            String::new()
        };

        let spec_block = spec_ctxs
            .iter()
            .map(|s| format!("# 基準の文書（{}）\n\n{}\n", s.display_name, s.content))
            .collect::<Vec<_>>()
            .join("\n");

        let prompt = match recipe::compose_checked(r, &related_block, &spec_block, &instructions_block, &snap.diff_text, &args.lang) {
            Ok(p) => p,
            Err(e) => {
                eprintln!("{}", fill(t.err_recipe, &[("id", &r.id), ("e", &e.to_string())]));
                return 2;
            }
        };

        let llm_res = match provider_box.run(&prompt) {
            Ok(res) => res,
            Err(e) => {
                eprintln!("{}", fill(t.llm_failed, &[("id", &r.id), ("e", &e.to_string())]));
                return 2;
            }
        };

        let duration_ms = started.elapsed().as_millis() as u64;

        let (mut findings, parse_err) = match findings::parse(&llm_res.text) {
            Ok(f) => (f, None),
            Err(e) => (Vec::new(), Some(e.message(Lang::from_code(&args.lang).unwrap_or_default()))),
        };
        // 返事を読めなかったことを「指摘 0 件（終了コード 0）」にしない。フックが、レビューされないままコミットを通してしまう
        let parse_failure = parse_err.clone();

        findings::verify(&mut findings, &snap.files);
        if r.needs_spec && !spec_ctxs.is_empty() {
            let docs: Vec<(&str, &str)> = spec_ctxs.iter().map(|s| (s.display_name.as_str(), s.content.as_str())).collect();
            findings::verify_specs(&mut findings, &docs);
        }

        if !args.no_save {
            let rec = ReviewRecord {
                id: format!("{}-{}", now_ms(), &snap.diff_hash[..8.min(snap.diff_hash.len())]),
                created_at: now_ms(),
                repo: repo_str.clone(),
                recipe: r.clone(),
                provider: ProviderInfo {
                    id: provider_id.clone(),
                    label: provider_label.clone(),
                    note: fill(t.model_note, &[("model", &model_name)]),
                },
                snapshot: SnapshotRecord::from(&snap),
                prompt,
                model: model_name.clone(),
                response_text: llm_res.text.clone(),
                raw: llm_res.raw.clone(),
                usage: llm_res.usage.clone(),
                cost_usd: llm_res.cost_usd,
                duration_ms,
                findings: findings.clone(),
                carries: Vec::new(),
                fates: Vec::new(),
                previous: None,
                seq: None,
                notes: Vec::new(),
                related: None,
                repo_overrides: Vec::new(),
                spec: spec_ctxs.first().cloned(),
                specs: spec_ctxs.clone(),
                trigger: Some(args.trigger.clone().unwrap_or_else(|| "cli".into())),
                settings: None,
                parse_error: parse_err,
                error: None,
            };

            if let Err(e) = store::append(&data_dir, &rec) {
                eprintln!("{}", fill(t.save_failed, &[("cause", &e.message(Lang::from_code(&args.lang).unwrap_or_default()))]));
            }
        }

        if let Some(e) = parse_failure {
            eprintln!("{}", fill(t.parse_failed, &[("id", &r.id), ("e", &e.to_string())]));
            return 2;
        }

        results.push(RecipeReviewResult {
            recipe_id: r.id.clone(),
            recipe_title: r.title.clone(),
            findings,
            usage: llm_res.usage,
            model: model_name.clone(),
        });
    }

    let report = CliReviewReport::new(&snap, results);
    let total_findings = report.total_findings();
    let verified = report.verified_findings();
    let unverified = report.unverified_findings();

    let output_content = if args.format == "json" {
        match report.to_json() {
            Ok(j) => j,
            Err(e) => {
                eprintln!("{}", fill(t.err_plain, &[("e", &e.to_string())]));
                return 2;
            }
        }
    } else {
        report.to_markdown_lang(Lang::from_code(&args.lang).unwrap_or_default())
    };

    if args.stdout {
        println!("{output_content}");
    } else {
        let out_path = match args.output {
            Some(p) => p,
            None => repo_path
                .join(".mrcodereview/out")
                .join(format!("review.{}", args.format)),
        };

        if let Some(parent) = out_path.parent() {
            if let Err(e) = std::fs::create_dir_all(parent) {
                eprintln!("{}", fill(t.mkdir_failed, &[("e", &e.to_string())]));
                return 2;
            }
            let gitignore_path = parent.join(".gitignore");
            if parent.ends_with(".mrcodereview/out") && !gitignore_path.exists() {
                let _ = std::fs::write(&gitignore_path, t.gitignore_comment);
            }
        }

        if let Err(e) = std::fs::write(&out_path, &output_content) {
            eprintln!("{}", fill(t.report_failed, &[("path", &out_path.display().to_string()), ("e", &e.to_string())]));
            return 2;
        }

        eprintln!("\n{}", fill(cli_texts.review_done, &[("path", &out_path.display().to_string())]));
        eprintln!(
            "{}",
            fill(
                cli_texts.review_total,
                &[
                    ("total", &total_findings.to_string()),
                    ("verified", &verified.to_string()),
                    ("unverified", &unverified.to_string()),
                ],
            )
        );
        if !args.no_save {
            eprintln!("{}", fill(cli_texts.review_history, &[("path", &data_dir.display().to_string())]));
        }
    }

    // `--fail-on`: しきい値以上の、根拠一致の指摘があるときだけ 1。付けなければ、指摘が 1 件でもあれば 1（従来どおり）。
    // 全観点の指摘を合算して判定する。出力（md / json）は、`--fail-on` の有無で変わらない。
    if let Some(level) = args.fail_on.as_deref().and_then(findings::Severity::parse) {
        let b = findings::blocking(report.results.iter().flat_map(|r| &r.findings), level);
        if !b.unknown_severities.is_empty() {
            eprintln!("{}", fill(cli_texts.fail_on_unknown_severity, &[("values", &b.unknown_severities.join(", "))]));
        }
        if b.count > 0 {
            eprintln!(
                "{}",
                fill(
                    cli_texts.fail_on_blocked,
                    &[("n", &b.count.to_string()), ("level", args.fail_on.as_deref().unwrap_or_default())]
                )
            );
            return 1;
        }
        return 0;
    }

    if total_findings > 0 {
        1
    } else {
        0
    }
}

#[cfg(test)]
mod recipes_listing_tests {
    use super::*;

    fn rec(id: &str, text: &str) -> Recipe {
        recipe::list_with_files(&[(id.to_string(), text.to_string())], "ja").into_iter().find(|r| r.id == id).unwrap()
    }

    #[test]
    fn only_the_opt_in_recipe_row_carries_the_note_in_both_languages() {
        let recipes = vec![rec("plain", "# 普通\n本文"), rec("web", "# Web\n本文\n<!-- opt-in -->")];
        for lang in ["ja", "en"] {
            let note = Lang::from_code(lang).unwrap().texts().cli.recipes_note_opt_in;
            assert!(!note.is_empty());
            let lines = recipes_listing(&recipes, lang);
            let row = |id: &str| lines.iter().find(|l| l.starts_with(id)).unwrap_or_else(|| panic!("{lang}: {id} の行が無い"));
            assert!(row("web").contains(note), "{lang}: {}", row("web"));
            assert!(!row("plain").contains(note), "{lang}: {}", row("plain"));
            assert_eq!(lines.iter().filter(|l| l.contains(note)).count(), 1, "{lang}");
        }
    }

    #[test]
    fn the_note_is_the_agreed_wording() {
        assert!(Lang::from_code("ja").unwrap().texts().cli.recipes_note_opt_in.contains("--all に含まれない"));
        assert!(Lang::from_code("en").unwrap().texts().cli.recipes_note_opt_in.contains("not in --all"));
    }
}

#[cfg(test)]
mod data_dir_tests {
    use super::*;
    use mrcr_core::applock::{acquire, Acquired};
    use mrcr_core::datadir::{lock_file, DATA_ID, LEGACY_ID};
    use std::fs;

    fn base(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("mrcr-cli-datadir-{tag}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    fn with_legacy(b: &Path) {
        fs::create_dir_all(b.join(LEGACY_ID)).unwrap();
        fs::write(b.join(LEGACY_ID).join("marker"), "history").unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn without_the_lock_held_the_legacy_dir_is_moved_and_a_link_is_left() {
        let b = base("moves");
        with_legacy(&b);
        let got = resolve_data_dir_in(None, Some(b.clone()), Lang::Ja);
        assert_eq!(got, b.join(DATA_ID));
        assert_eq!(fs::read_to_string(got.join("marker")).unwrap(), "history");
        assert!(fs::symlink_metadata(b.join(LEGACY_ID)).unwrap().file_type().is_symlink(), "旧の名前に、リンクが残る");
        let _ = fs::remove_dir_all(&b);
    }

    #[test]
    fn while_another_process_holds_the_lock_nothing_is_moved() {
        let b = base("held");
        with_legacy(&b);
        // GUI が動いているつもり: ロックを先に取っておく
        let held = acquire(&lock_file(&b, None));
        assert!(matches!(held, Acquired::Locked(_)));
        let got = resolve_data_dir_in(None, Some(b.clone()), Lang::Ja);
        assert_eq!(got, b.join(LEGACY_ID), "移さず、いまある旧の置き場を使う");
        assert!(!b.join(DATA_ID).exists(), "新を作らない");
        assert_eq!(fs::read_to_string(b.join(LEGACY_ID).join("marker")).unwrap(), "history");
        drop(held);
        let _ = fs::remove_dir_all(&b);
    }

    #[test]
    fn when_the_lock_cannot_even_be_tried_nothing_is_moved_either() {
        let b = base("unsupported");
        with_legacy(&b);
        // ロックのファイルの場所が「フォルダ」だと、ファイルとして開けない（ロックを試せない）
        fs::create_dir_all(lock_file(&b, None)).unwrap();
        let got = resolve_data_dir_in(None, Some(b.clone()), Lang::Ja);
        assert_eq!(got, b.join(LEGACY_ID));
        assert!(!b.join(DATA_ID).exists());
        let _ = fs::remove_dir_all(&b);
    }

    #[test]
    fn an_explicit_data_dir_is_used_as_is_with_no_lock_and_no_move() {
        let b = base("explicit");
        with_legacy(&b);
        let custom = b.join("isolated").join("data");
        let got = resolve_data_dir_in(Some(custom.clone()), Some(b.clone()), Lang::Ja);
        assert_eq!(got, custom, "指定どおり");
        assert_eq!(fs::read_to_string(b.join(LEGACY_ID).join("marker")).unwrap(), "history", "本物の置き場は、無傷");
        assert!(!b.join(DATA_ID).exists(), "新を作らない");
        assert!(!lock_file(&b, None).exists(), "ロックのファイルも作らない");
        let _ = fs::remove_dir_all(&b);
    }

    #[test]
    fn without_a_base_directory_the_fallback_is_a_temp_dir_and_says_what_that_means() {
        let (dir, warning) = fallback_data_dir(Lang::Ja);
        assert_eq!(dir, std::env::temp_dir().join(DATA_ID));
        assert!(warning.contains("一時フォルダ") && warning.contains("消えます") && warning.contains("MRCR_DATA_DIR"), "{warning}");
        assert!(warning.contains(&dir.display().to_string()), "どこを使うかを、書く");
        // 基準が無くても、決定そのものは止まらずに、その置き場を返す（--no-save のような実行を、止めない）
        assert_eq!(resolve_data_dir_in(None, None, Lang::Ja), dir);
    }
}
