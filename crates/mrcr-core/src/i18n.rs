//! 多言語（i18n）の定義と文言テーブル。
//!
//! 新しい言語（独 `de`・仏 `fr`・西 `es`・葡 `pt` など）を足すときは、
//! `Lang` 列挙型と `SUPPORTED`・`texts(lang)` のテーブルに 1 つずつ定義を足せばよく、
//! 呼び出し側（`lib.rs`・`recipe.rs`・`snapshot.rs`・`report.rs`・`report_xlsx.rs`・`settings.rs`）に
//! `if is_en` のような分岐を足す必要はない。

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Lang {
    #[default]
    Ja,
    En,
}

pub const SUPPORTED: &[(&str, Lang)] = &[("ja", Lang::Ja), ("en", Lang::En)];

impl Lang {
    pub const fn code(self) -> &'static str {
        match self {
            Lang::Ja => "ja",
            Lang::En => "en",
        }
    }

    pub fn from_code(code: &str) -> Option<Lang> {
        SUPPORTED.iter().find(|(c, _)| *c == code).map(|(_, l)| *l)
    }

    /// OS のロケール文字列（`ja-JP`・`en_US.UTF-8` など）の先頭一致から解決する。
    pub fn from_locale_prefix(locale: &str) -> Option<Lang> {
        let lower = locale.to_ascii_lowercase();
        SUPPORTED
            .iter()
            .find(|(c, _)| lower == *c || lower.starts_with(&format!("{c}-")) || lower.starts_with(&format!("{c}_")) || lower.starts_with(&format!("{c}.")))
            .map(|(_, l)| *l)
    }

    pub fn is_valid_setting(val: &str) -> bool {
        val == "auto" || Self::from_code(val).is_some()
    }

    pub fn valid_setting_list() -> String {
        let mut codes = vec!["\"auto\"".to_string()];
        codes.extend(SUPPORTED.iter().map(|(c, _)| format!("\"{c}\"")));
        codes.join("、")
    }

    pub fn valid_arg_list() -> String {
        let mut codes = vec!["auto"];
        codes.extend(SUPPORTED.iter().map(|(c, _)| *c));
        codes.join(", ")
    }

    pub fn resolve_arg(arg: Option<&str>, sys_lang: Lang) -> Result<Lang, String> {
        match arg {
            None | Some("auto") => Ok(sys_lang),
            Some(c) => Self::from_code(c).ok_or_else(|| format!("不正な言語指定: {c}（{} のいずれか）", Self::valid_arg_list())),
        }
    }

    /// データの置き場の `settings.json` の `language` から、表示の言語を決める（フックのように、言語の指定を渡せない入口が使う）。
    /// `auto`・無い・読めない・知らない値のときは、環境変数 `LANG`、それも決まらなければ既定（日本語）。読むのは `language` の 1 項目だけ。
    pub fn from_settings_dir(dir: &std::path::Path) -> Lang {
        let from_file = std::fs::read_to_string(dir.join("settings.json"))
            .ok()
            .and_then(|t| serde_json::from_str::<serde_json::Value>(&t).ok())
            .and_then(|v| v.get("language").and_then(|l| l.as_str()).and_then(Lang::from_code));
        from_file
            .or_else(|| std::env::var("LANG").ok().and_then(|l| Lang::from_locale_prefix(&l)))
            .unwrap_or_default()
    }

    pub const fn texts(self) -> &'static Texts {
        match self {
            Lang::Ja => &TEXTS_JA,
            Lang::En => &TEXTS_EN,
        }
    }
}

/// 組み込み観点のテーブル（言語ごと）。
const BUILTIN_JA: &[(&str, &str)] = &[
    ("bugs", include_str!("../../../recipes/bugs.md")),
    ("errors", include_str!("../../../recipes/errors.md")),
    ("security", include_str!("../../../recipes/security.md")),
    ("performance", include_str!("../../../recipes/performance.md")),
    ("tests", include_str!("../../../recipes/tests.md")),
    ("consistency", include_str!("../../../recipes/consistency.md")),
    ("types", include_str!("../../../recipes/types.md")),
    ("comments", include_str!("../../../recipes/comments.md")),
    ("simplify", include_str!("../../../recipes/simplify.md")),
    ("refactor", include_str!("../../../recipes/refactor.md")),
    ("security-web", include_str!("../../../recipes/security-web.md")),
    ("security-auth", include_str!("../../../recipes/security-auth.md")),
    ("security-oauth", include_str!("../../../recipes/security-oauth.md")),
    ("security-llm", include_str!("../../../recipes/security-llm.md")),
    ("security-desktop", include_str!("../../../recipes/security-desktop.md")),
    ("tf-state", include_str!("../../../recipes/tf-state.md")),
    ("tf-replace", include_str!("../../../recipes/tf-replace.md")),
    ("tf-repro", include_str!("../../../recipes/tf-repro.md")),
    ("tf-security", include_str!("../../../recipes/tf-security.md")),
    ("tf-refs", include_str!("../../../recipes/tf-refs.md")),
    ("doc-core", include_str!("../../../recipes/doc-core.md")),
    ("doc-claims", include_str!("../../../recipes/doc-claims.md")),
    ("doc-reality", include_str!("../../../recipes/doc-reality.md")),
    ("doc-steps", include_str!("../../../recipes/doc-steps.md")),
    ("builder-check", include_str!("../../../recipes/builder-check.md")),
    ("spec", include_str!("../../../recipes/spec.md")),
    ("conventions", include_str!("../../../recipes/conventions.md")),
];

const BUILTIN_EN: &[(&str, &str)] = &[
    ("bugs", include_str!("../../../recipes/en/bugs.md")),
    ("errors", include_str!("../../../recipes/en/errors.md")),
    ("security", include_str!("../../../recipes/en/security.md")),
    ("performance", include_str!("../../../recipes/en/performance.md")),
    ("tests", include_str!("../../../recipes/en/tests.md")),
    ("consistency", include_str!("../../../recipes/en/consistency.md")),
    ("types", include_str!("../../../recipes/en/types.md")),
    ("comments", include_str!("../../../recipes/en/comments.md")),
    ("simplify", include_str!("../../../recipes/en/simplify.md")),
    ("refactor", include_str!("../../../recipes/en/refactor.md")),
    ("security-web", include_str!("../../../recipes/en/security-web.md")),
    ("security-auth", include_str!("../../../recipes/en/security-auth.md")),
    ("security-oauth", include_str!("../../../recipes/en/security-oauth.md")),
    ("security-llm", include_str!("../../../recipes/en/security-llm.md")),
    ("security-desktop", include_str!("../../../recipes/en/security-desktop.md")),
    ("tf-state", include_str!("../../../recipes/en/tf-state.md")),
    ("tf-replace", include_str!("../../../recipes/en/tf-replace.md")),
    ("tf-repro", include_str!("../../../recipes/en/tf-repro.md")),
    ("tf-security", include_str!("../../../recipes/en/tf-security.md")),
    ("tf-refs", include_str!("../../../recipes/en/tf-refs.md")),
    ("doc-core", include_str!("../../../recipes/en/doc-core.md")),
    ("doc-claims", include_str!("../../../recipes/en/doc-claims.md")),
    ("doc-reality", include_str!("../../../recipes/en/doc-reality.md")),
    ("doc-steps", include_str!("../../../recipes/en/doc-steps.md")),
    ("builder-check", include_str!("../../../recipes/en/builder-check.md")),
    ("spec", include_str!("../../../recipes/en/spec.md")),
    ("conventions", include_str!("../../../recipes/en/conventions.md")),
];

/// macOS が自動挿入するメニュー項目の既知タイトルと、言語ごとの翻訳先。
const MACOS_SYS_MENU_JA: &[(&str, &str)] = &[
    ("Writing Tools", "作文ツール"),
    ("AutoFill", "自動入力"),
    ("Start Dictation…", "音声入力を開始…"),
    ("Start Dictation...", "音声入力を開始…"),
    ("Emoji & Symbols", "絵文字と記号"),
    ("Spelling and Grammar", "スペルと文法"),
    ("Substitutions", "自動置換"),
    ("Transformations", "変換"),
    ("Speech", "スピーチ"),
];

const MACOS_SYS_MENU_EN: &[(&str, &str)] = &[
    ("作文ツール", "Writing Tools"),
    ("自動入力", "AutoFill"),
    ("音声入力を開始…", "Start Dictation…"),
    ("音声入力を開始...", "Start Dictation…"),
    ("絵文字と記号", "Emoji & Symbols"),
    ("スペルと文法", "Spelling and Grammar"),
    ("自動置換", "Substitutions"),
    ("変換", "Transformations"),
    ("スピーチ", "Speech"),
];

/// 組み込み観点のあらゆる言語でのタイトルから、標準 ID を逆引きする表。
/// 過去の履歴にどの言語でタイトルが記録されていても、現在の出力言語に変換できるようにする。
const BUILTIN_TITLE_ALIASES: &[(&str, &str)] = &[
    ("潜在バグ", "bugs"),
    ("潜在的な不具合", "bugs"),
    ("Latent Bugs", "bugs"),
    ("例外処理", "errors"),
    ("Error Handling", "errors"),
    ("セキュリティ", "security"),
    ("Security", "security"),
    ("セキュリティ（Web）", "security-web"),
    ("Security (Web)", "security-web"),
    ("セキュリティ（デスクトップ）", "security-desktop"),
    ("Security (Desktop)", "security-desktop"),
    ("セキュリティ（LLM アプリ）", "security-llm"),
    ("Security (LLM Apps)", "security-llm"),
    ("セキュリティ（OAuth・OIDC）", "security-oauth"),
    ("Security (OAuth/OIDC)", "security-oauth"),
    ("セキュリティ（パスワード認証への攻撃）", "security-auth"),
    ("Security (Password Attacks)", "security-auth"),
    ("パフォーマンス", "performance"),
    ("Performance", "performance"),
    ("テストの抜け", "tests"),
    ("Missing Tests", "tests"),
    ("他ファイルとの不整合", "consistency"),
    ("Cross-file Inconsistencies", "consistency"),
    ("型の不変条件・カプセル化", "types"),
    ("Type Invariants & Encapsulation", "types"),
    ("コメントの正確さ", "comments"),
    ("Comment Accuracy", "comments"),
    ("読みにくさ・重複の整理", "simplify"),
    ("Readability & Duplication", "simplify"),
    ("リファクタリングの提案", "refactor"),
    ("Refactoring Suggestions", "refactor"),
    ("状態・アドレス", "tf-state"),
    ("State & Addresses", "tf-state"),
    ("置換・破壊的変更", "tf-replace"),
    ("Replacement & Destruction", "tf-replace"),
    ("再現性・バージョン", "tf-repro"),
    ("Reproducibility & Versions", "tf-repro"),
    ("権限・公開・秘密", "tf-security"),
    ("Access, Exposure & Secrets", "tf-security"),
    ("参照の整合", "tf-refs"),
    ("Reference Consistency", "tf-refs"),
    ("文書の核", "doc-core"),
    ("Core & Necessity", "doc-core"),
    ("根拠のない主張・数字", "doc-claims"),
    ("Unsupported Claims & Numbers", "doc-claims"),
    ("実在性・最新性の要確認", "doc-reality"),
    ("Reality & Currency Check", "doc-reality"),
    ("手順・前提・決定の抜け", "doc-steps"),
    ("Gaps in Steps, Assumptions & Decisions", "doc-steps"),
    ("計画前の未解決の質問", "builder-check"),
    ("Open Questions Before Planning", "builder-check"),
    ("設計書・仕様書との一致", "spec"),
    ("基準の文書との一致", "spec"),
    ("Specification Compliance", "spec"),
    ("規約への適合", "conventions"),
    ("Conventions Compliance", "conventions"),
    ("リンター", "lint"),
    ("Linters", "lint"),
];

/// 比較元の定型ラベルから標準キーを逆引きする表。
const BASE_LABEL_ALIASES: &[(&str, &str)] = &[
    ("未コミットの変更", "HEAD"),
    ("Uncommitted changes", "HEAD"),
    ("直前のコミット", "HEAD~1"),
    ("直近のコミット", "HEAD~1"),
    ("Latest commit", "HEAD~1"),
    ("最初から（リポジトリ全体）", ":root"),
    ("Entire repository (from start)", ":root"),
];

/// CLI（`mrcr`）のレポートと進捗表示の文言。`{n}` などはプレースホルダ（`fill` で埋める）。
pub struct CliTexts {
    pub report_title: &'static str,
    pub report_repo: &'static str,
    pub report_base: &'static str,
    pub report_changed_files: &'static str,
    pub report_files: &'static str,
    pub report_timestamp: &'static str,
    pub report_summary: &'static str,
    pub report_no_findings: &'static str,
    pub report_total: &'static str,
    pub report_recipe_ok: &'static str,
    pub report_verified: &'static str,
    /// 引用が、追加行ではなく、削除行・文脈行にあった指摘の注記。
    pub report_verified_removed: &'static str,
    pub report_unverified: &'static str,
    pub report_location: &'static str,
    pub report_quote: &'static str,
    pub report_detail: &'static str,
    pub recipes_heading: &'static str,
    pub recipes_col_title: &'static str,
    pub recipes_col_source: &'static str,
    pub recipes_src_builtin: &'static str,
    /// `<!-- opt-in -->` の印のある観点。`--all` に含まれないことを示す。
    pub recipes_note_opt_in: &'static str,
    pub recipes_src_repo: &'static str,
    pub review_start: &'static str,
    pub review_running: &'static str,
    pub review_done: &'static str,
    pub review_total: &'static str,
    pub review_history: &'static str,
    pub fail_on_blocked: &'static str,
    pub fail_on_unknown_severity: &'static str,
}

/// `{name}` 形式のプレースホルダを順に埋める。
pub fn fill(tpl: &str, vars: &[(&str, &str)]) -> String {
    let mut out = tpl.to_string();
    for (k, v) in vars {
        out = out.replace(&format!("{{{k}}}"), v);
    }
    out
}

/// 規約ファイル（`conventions.rs`）の、読まなかった理由と案内。
pub struct ConventionsTexts {
    pub skip_stat: &'static str,
    pub skip_symlink: &'static str,
    pub skip_not_file: &'static str,
    pub skip_empty: &'static str,
    pub skip_read: &'static str,
    pub describe: &'static str,
    pub note: &'static str,
    pub names_sep: &'static str,
    pub unavailable: &'static str,
    pub unavailable_with: &'static str,
    pub unavailable_sep: &'static str,
}

/// 信頼の確認（`trust.rs`）の失敗と、使わなかったことの案内。
pub struct TrustTexts {
    pub read_store: &'static str,
    pub bad_store: &'static str,
    pub mkdir: &'static str,
    pub serialize: &'static str,
    pub write: &'static str,
    pub replace: &'static str,
    pub how: &'static str,
    pub conv_never: &'static str,
    pub conv_changed: &'static str,
    pub conv_unreadable: &'static str,
    pub what_recipes: &'static str,
    pub what_instructions: &'static str,
    pub what_both: &'static str,
    pub never: &'static str,
    pub changed: &'static str,
    pub unreadable: &'static str,
}

/// `mrcr trust`（`trust_cmd.rs`）の質問と出力。
pub struct TrustCmdTexts {
    pub changed_since: &'static str,
    pub not_yet: &'static str,
    pub ask_header: &'static str,
    pub ask_warn: &'static str,
    pub ask_prompt: &'static str,
    pub ask_conv_header: &'static str,
    pub ask_conv_warn: &'static str,
    pub ask_conv_prompt: &'static str,
    pub record_failed: &'static str,
    pub record_conv_failed: &'static str,
    pub hook_background: &'static str,
    pub hook_conv_blocked: &'static str,
    pub revoked: &'static str,
    pub no_record: &'static str,
    pub conv_status: &'static str,
    pub nothing: &'static str,
    pub approved: &'static str,
    pub conv_item: &'static str,
    pub no_tty: &'static str,
    pub yes_confirm: &'static str,
    pub yes_confirm_conv: &'static str,
    pub declined: &'static str,
    pub done: &'static str,
}

/// LLM プロバイダ（`provider.rs`・GUI の `provider.rs`）が返す、API 失敗の文と、画面に出す案内。
pub struct ProviderTexts {
    pub core_key_missing: &'static str,
    pub model_note: &'static str,
    pub core_request_failed: &'static str,
    pub core_read_failed: &'static str,
    pub core_json_failed: &'static str,
    pub core_api_error: &'static str,
    pub core_no_text: &'static str,
    pub key_unset: &'static str,
    pub hint_401: &'static str,
    pub hint_403: &'static str,
    pub hint_404: &'static str,
    pub hint_429: &'static str,
    pub hint_529: &'static str,
    pub api_error_http: &'static str,
    pub bad_response: &'static str,
    pub api_error: &'static str,
    pub truncated: &'static str,
    pub stopped_early: &'static str,
    pub no_body: &'static str,
    pub model_unknown: &'static str,
    pub label: &'static str,
    pub note: &'static str,
    pub body_unreadable: &'static str,
    pub connect_failed: &'static str,
    pub mock_label: &'static str,
    pub mock_note: &'static str,
}

/// 基準の文書（`spec.rs`）の失敗と表示名。
pub struct SpecTexts {
    pub empty: &'static str,
    pub too_long: &'static str,
    pub not_relative: &'static str,
    pub parent_dir: &'static str,
    pub resolve_repo: &'static str,
    pub file_not_found: &'static str,
    pub symlink_outside: &'static str,
    pub heading_not_found: &'static str,
    pub bad_ext: &'static str,
    pub read_failed: &'static str,
    pub too_many: &'static str,
    pub total_too_long: &'static str,
    pub breakdown_item: &'static str,
    pub breakdown_sep: &'static str,
    pub stdin_once: &'static str,
    pub stdin_read: &'static str,
    pub stdin_name: &'static str,
    /// 文字数の上限のエラーに足す、変え方（アプリ）
    pub hint_app: &'static str,
    /// 同じく、CLI・Git フック（変えられない）
    pub hint_cli: &'static str,
    pub folder_not_relative: &'static str,
    pub folder_parent_dir: &'static str,
    pub resolve_folder: &'static str,
    pub folder_symlink_outside: &'static str,
    pub folder_linked_dir: &'static str,
    pub folder_picked_outside: &'static str,
    pub ext_not_absolute: &'static str,
    pub folder_not_set: &'static str,
    pub ext_spec_failed: &'static str,
}

/// API キーの保管（GUI の `keychain.rs`）の失敗。
pub struct KeychainTexts {
    pub empty: &'static str,
    pub bad_length: &'static str,
    pub bad_chars: &'static str,
    pub bad_quote: &'static str,
    pub no_security: &'static str,
    pub bad_item: &'static str,
    pub bad_key_chars: &'static str,
    pub save_failed: &'static str,
    pub readback_failed: &'static str,
    pub no_stdin: &'static str,
    pub stdin_write: &'static str,
    pub save_io: &'static str,
    pub read_failed: &'static str,
    pub delete_failed: &'static str,
    pub unsupported: &'static str,
}

/// 登録リポジトリの履歴の集計・削除（GUI の `repodata.rs`）の失敗。
pub struct RepoDataTexts {
    pub read_history: &'static str,
    pub count: &'static str,
    pub begin_delete: &'static str,
    pub commit_delete: &'static str,
    pub delete_table: &'static str,
    pub delete_history: &'static str,
}

/// LLM 設定（`byok.rs`）の検査・読み書きの失敗。
pub struct ByokTexts {
    pub model_len: &'static str,
    pub model_chars: &'static str,
    pub tokens_range: &'static str,
    pub read_file: &'static str,
    pub bad_file: &'static str,
    pub in_file: &'static str,
    pub mkdir: &'static str,
    pub serialize: &'static str,
    pub write: &'static str,
    pub replace: &'static str,
}

/// 対応メモ・対応済みの印（`notes.rs`）の書き込みの失敗。
pub struct NotesTexts {
    pub no_such: &'static str,
    pub memo_too_long: &'static str,
    pub only_fix: &'static str,
    pub write_memo: &'static str,
    pub write_done: &'static str,
}

/// 関連コード（`related.rs`）の集め方の注意。見出し・節の文は、プロンプトの一部なので、ここに無い。
pub struct RelatedTexts {
    pub no_names: &'static str,
    pub search_failed: &'static str,
    pub partial: &'static str,
    pub not_looked_up: &'static str,
    pub version_unread: &'static str,
    pub version_mismatch: &'static str,
    pub version_timeout: &'static str,
    pub unreadable: &'static str,
    pub budget: &'static str,
    pub none_found: &'static str,
    pub git_spawn: &'static str,
    pub grep_timeout: &'static str,
}

/// パスごとの指示（`instructions.rs`）を使わなかった理由。
pub struct InstructionsTexts {
    pub symlink: &'static str,
    pub no_marker: &'static str,
    pub no_globs: &'static str,
    pub empty: &'static str,
    pub too_long: &'static str,
    pub unsupported_glob: &'static str,
}

/// データの置き場（`datadir.rs`・CLI の起動時）の注意。
pub struct DatadirTexts {
    pub both: &'static str,
    pub legacy_link: &'static str,
    pub moved_no_link: &'static str,
    pub move_failed: &'static str,
    pub no_base: &'static str,
    pub lock_unsupported: &'static str,
}

/// 使用量の表の行名・設計書未指定・二重起動の案内（小さな文をまとめた表）。
pub struct MiscTexts {
    pub total: &'static str,
    pub linter: &'static str,
    pub unknown_model: &'static str,
    pub no_spec: &'static str,
    pub lock_unsupported: &'static str,
    pub already_title: &'static str,
    pub already_message: &'static str,
    pub unsupported_shell: &'static str,
    pub xlsx_cut: &'static str,
    pub xlsx_fail: &'static str,
    pub report_entry: &'static str,
    pub report_halted: &'static str,
}

/// 差分を「送らない」ファイルの理由（`snapshot.rs`。スナップショットに保存され、画面に出る）。
pub struct ExcludeTexts {
    pub lockfile: &'static str,
    pub binary: &'static str,
    pub newline_name: &'static str,
    pub unreadable: &'static str,
    pub symlink: &'static str,
    pub empty: &'static str,
    pub file_too_big: &'static str,
    pub total_too_big: &'static str,
    /// 大きさの上限の理由に足す、変え方（アプリだけ）
    pub hint_file_app: &'static str,
    pub hint_total_app: &'static str,
    pub untracked_more_path: &'static str,
    pub untracked_more_reason: &'static str,
}

/// エージェントの報告の取り込み・許可の印（`agent_report.rs`）の失敗。
pub struct AgentReportTexts {
    pub save: &'static str,
    pub read: &'static str,
    pub consent_read: &'static str,
    pub consent_write: &'static str,
    pub consent_clear: &'static str,
    pub no_source: &'static str,
}

/// Git フック（`mrcr hook`・`crates/mrcr/src/hook_cmd.rs`）の出力と、`hooks.log` に残す文。
pub struct HookTexts {
    pub st_repo: &'static str,
    pub st_setting: &'static str,
    pub st_spec: &'static str,
    pub st_ext_spec: &'static str,
    pub st_hook: &'static str,
    pub hook_in: &'static str,
    pub hook_out: &'static str,
    pub st_cli_hook: &'static str,
    pub st_cli_found: &'static str,
    pub st_cli_on: &'static str,
    pub st_cli_none: &'static str,
    pub st_target_missing: &'static str,
    pub st_last: &'static str,
    pub st_last_none: &'static str,
    pub st_unreadable: &'static str,
    pub secs: &'static str,
    pub state_running: &'static str,
    pub state_done: &'static str,
    pub state_failed: &'static str,
    pub state_aborted: &'static str,
    pub log_unreadable_warn: &'static str,
    pub log_none: &'static str,
    pub commit_with: &'static str,
    pub commit_only: &'static str,
    pub commit_unknown: &'static str,
    pub findings_n: &'static str,
    pub item_sep: &'static str,
    pub step_failed: &'static str,
    pub step_running: &'static str,
    pub reason_last: &'static str,
    pub reason_unknown_code: &'static str,
    pub reason_unknown_signal: &'static str,
    pub result_unreadable: &'static str,
    pub sum_all_failed: &'static str,
    pub sum_some_failed: &'static str,
    pub sum_findings: &'static str,
    pub sum_clean: &'static str,
    pub warn_log: &'static str,
    pub unsupported_hook: &'static str,
    pub no_repo: &'static str,
    pub hook_off: &'static str,
    pub no_exe: &'static str,
    pub no_head: &'static str,
    pub skipped_rebase: &'static str,
    pub start: &'static str,
    pub step_start: &'static str,
    pub spawn_failed: &'static str,
    pub step_ok_say: &'static str,
    pub step_fail_say: &'static str,
    pub lost_notes: &'static str,
    pub end_say: &'static str,
}

/// リポジトリごとの設計書フォルダの設定の失敗（`spec_folder.rs` の `SpecFolderError`）の文。
pub struct SpecFolderTexts {
    pub read_store: &'static str,
    pub bad_store: &'static str,
    pub mkdir_data: &'static str,
    pub serialize_store: &'static str,
    pub write_store: &'static str,
    pub replace_store: &'static str,
    pub canon: &'static str,
    pub not_directory: &'static str,
    pub lock: &'static str,
    pub too_many: &'static str,
}

/// Git フックの設定・インストールの失敗（`hooks.rs` の `HookError`）の文。
pub struct HookErrTexts {
    pub read_config: &'static str,
    pub bad_config: &'static str,
    pub mkdir_data: &'static str,
    pub serialize_config: &'static str,
    pub write_config: &'static str,
    pub replace_config: &'static str,
    pub no_recipes: &'static str,
    pub bad_recipe_name: &'static str,
    pub bad_spec_path: &'static str,
    pub spec_colon: &'static str,
    pub too_many_specs: &'static str,
    pub spec_ext: &'static str,
    pub spec_not_file: &'static str,
    pub recipe_not_found: &'static str,
    pub recipe_needs_spec: &'static str,
    pub git_spawn: &'static str,
    pub git_failed: &'static str,
    pub canon_repo: &'static str,
    pub canon_git: &'static str,
    pub canon_hooks: &'static str,
    pub outside_git: &'static str,
    pub cli_newline: &'static str,
    pub mkdir_hooks: &'static str,
    pub read_hook: &'static str,
    pub not_shell: &'static str,
    pub write_hook: &'static str,
    pub perm_read: &'static str,
    pub perm_set: &'static str,
    pub remove_hook: &'static str,
    pub cli_not_found: &'static str,
    pub brief_dir: &'static str,
    pub brief_read: &'static str,
    pub rollback: &'static str,
    pub log_mkdir: &'static str,
    pub log_serialize: &'static str,
    pub log_open: &'static str,
    pub log_write: &'static str,
}

/// CLI の実行（`mrcr`・`crates/mrcr/src/main.rs`）が、端末へ出す文。`--lang` で選ぶ。
pub struct RunTexts {
    pub err_plain: &'static str,
    pub ai_check: &'static str,
    pub recipe_unknown: &'static str,
    pub path_not_found: &'static str,
    pub history_search_failed: &'static str,
    pub multiple_matches: &'static str,
    pub guidance_path: &'static str,
    pub repo_not_found: &'static str,
    pub base_file: &'static str,
    pub utf8: &'static str,
    pub target_repo: &'static str,
    pub no_prev: &'static str,
    pub label_no_prev: &'static str,
    pub since_last: &'static str,
    pub label_since_last: &'static str,
    pub last_base_missing: &'static str,
    pub guidance_range: &'static str,
    pub history_read_failed: &'static str,
    pub label_last_commit: &'static str,
    pub label_commit: &'static str,
    pub no_diff_println: &'static str,
    pub no_files: &'static str,
    pub diff_summary: &'static str,
    pub huge_diff: &'static str,
    pub notice: &'static str,
    pub file_all: &'static str,
    pub file_recipes: &'static str,
    pub untrusted_skip: &'static str,
    pub recipe_not_found: &'static str,
    pub conventions_skipped: &'static str,
    pub err_recipe: &'static str,
    pub no_recipes: &'static str,
    pub uncovered: &'static str,
    pub spec_both: &'static str,
    pub pasted: &'static str,
    pub need_spec: &'static str,
    pub llm_failed: &'static str,
    pub model_note: &'static str,
    pub save_failed: &'static str,
    pub parse_failed: &'static str,
    pub mkdir_failed: &'static str,
    pub gitignore_comment: &'static str,
    pub report_failed: &'static str,
}

/// GUI のコマンド（`app/src-tauri/src/lib.rs`）が、画面へ返すエラー・メッセージの文。アプリの言語の状態（`applang`）で選ぶ。
pub struct AppTexts {
    pub review_not_found: &'static str,
    pub review_not_found_long: &'static str,
    pub recipe_file_bad_name: &'static str,
    pub recipe_dir_open: &'static str,
    pub recipe_file_missing: &'static str,
    pub recipe_file_outside: &'static str,
    pub open_failed: &'static str,
    pub open_failed_code: &'static str,
    pub os_unsupported: &'static str,
    pub usage_unreadable: &'static str,
    pub save_path_absolute: &'static str,
    pub save_ext: &'static str,
    pub save_is_dir: &'static str,
    pub save_dir_missing: &'static str,
    pub unknown_format: &'static str,
    pub write_failed: &'static str,
    pub print_failed: &'static str,
    pub file_changed: &'static str,
    pub conventions_changed: &'static str,
    pub spec_ext: &'static str,
    pub spec_folder_dialog: &'static str,
    pub spec_folder_files_dialog: &'static str,
    pub spec_folder_files_filter: &'static str,
    pub file_read_failed: &'static str,
    pub spec_path_missing: &'static str,
    pub spec_read_failed: &'static str,
    pub paste_empty: &'static str,
    pub spec_kind_unknown: &'static str,
    pub paste_one_only: &'static str,
    pub tool_recipe_unrunnable: &'static str,
    pub file_mode_recipes: &'static str,
    pub bad_language: &'static str,
    pub recipe_untrusted: &'static str,
    pub recipe_not_found: &'static str,
    pub no_diff: &'static str,
    pub conventions_in_file_mode: &'static str,
    pub recipe_cannot_run: &'static str,
    pub need_spec: &'static str,
    pub provider_missing: &'static str,
    pub note_repo_override: &'static str,
    pub note_spec: &'static str,
    pub agent_empty: &'static str,
    pub agent_bad_id: &'static str,
    pub agent_bad_command: &'static str,
    pub agent_load_failed: &'static str,
    pub agent_not_registered: &'static str,
    pub agent_command_missing: &'static str,
    pub osascript_failed: &'static str,
    pub terminal_failed: &'static str,
    pub agent_launch_macos_only: &'static str,
    pub agent_started: &'static str,
    pub updater_unavailable: &'static str,
    pub update_check_failed: &'static str,
    pub no_update: &'static str,
    pub update_install_failed: &'static str,
    pub menu_lang_failed: &'static str,
}

/// LLM の返事の読み取り（`findings.rs`）のエラー文。記録に保存されるので、実行の言語で作る。
pub struct FindingsTexts {
    pub no_findings_array: &'static str,
    pub not_json: &'static str,
    pub no_json: &'static str,
}

/// 履歴（`store.rs`）のエラー文。`{cause}` などのプレースホルダは `fill` で埋める。
pub struct StoreTexts {
    pub write_history: &'static str,
    pub write_history_range: &'static str,
    pub write_history_no_date: &'static str,
    pub seq_too_big: &'static str,
    pub read_history: &'static str,
    pub record_unreadable: &'static str,
    pub review_unreadable: &'static str,
    pub read_history_record: &'static str,
    pub read_history_short: &'static str,
    pub count_triage: &'static str,
    pub delete_begin: &'static str,
    pub delete_table: &'static str,
    pub delete_handoff_mark: &'static str,
    pub delete_review: &'static str,
    pub delete_commit: &'static str,
}

/// データベース（`db.rs`）のエラー文。「何をしていたか」の言葉。原因（SQLite・OS の文）は、そのまま続ける。
pub struct DbTexts {
    pub create_dir: &'static str,
    pub open: &'static str,
    pub create_tables: &'static str,
    pub migrate_begin: &'static str,
    pub inspect_columns: &'static str,
    pub add_seq: &'static str,
    pub add_day: &'static str,
    pub fill_day: &'static str,
    pub read_review_seq: &'static str,
    pub drop_review_seq: &'static str,
    pub create_review_seq: &'static str,
    pub carry_review_seq: &'static str,
    pub migrate_commit: &'static str,
    pub assign_seq: &'static str,
    pub commit_seq: &'static str,
    pub import_begin: &'static str,
    pub import_triage: &'static str,
    pub import_commit: &'static str,
    pub write_meta: &'static str,
    pub newer_schema: &'static str,
}

/// 画面のスナップショット（`snapshot.rs`）のエラー文。`{cause}` などのプレースホルダは `fill` で埋める。
pub struct SnapshotTexts {
    pub git_spawn: &'static str,
    pub not_a_repo: &'static str,
    pub first_commit: &'static str,
    pub first_commit_git: &'static str,
    pub bad_base_spec: &'static str,
    pub base_not_found: &'static str,
    pub bad_rev: &'static str,
    pub rev_not_found: &'static str,
    pub no_commits_yet: &'static str,
    pub file_not_found: &'static str,
    pub not_a_file: &'static str,
    pub need_doc_file: &'static str,
    pub read_failed: &'static str,
    pub file_too_big: &'static str,
    pub git_exit: &'static str,
    pub frame_open_repo_at: &'static str,
    pub frame_open_repo: &'static str,
    pub frame_cli_error: &'static str,
    pub frame_cli_cwd: &'static str,
    pub frame_cli_path: &'static str,
    pub frame_cli_history: &'static str,
    pub frame_cli_last_review: &'static str,
    pub frame_cli_diff: &'static str,
}

/// 登録リポジトリ（`repos.rs`）のエラー文。`{e}` などのプレースホルダは `fill` で埋める。
pub struct ReposTexts {
    pub file_not_found: &'static str,
    pub need_doc_file: &'static str,
    pub first_commit_interrupted: &'static str,
    pub gitdir_stderr: &'static str,
    pub gitdir_empty: &'static str,
    pub gitdir_canon: &'static str,
    pub gitdir_spawn: &'static str,
    pub gitdir_interrupted: &'static str,
    pub read_registry: &'static str,
    pub update_registry: &'static str,
    pub save_registry: &'static str,
    pub registry_not_found: &'static str,
    pub read_history_paths: &'static str,
    pub path_empty: &'static str,
    pub not_changed: &'static str,
    pub verify_registry: &'static str,
    pub duplicate_path: &'static str,
    pub repoint_history: &'static str,
    pub update_registry_path: &'static str,
    pub commit_registry: &'static str,
    pub save_name: &'static str,
    pub restore_failed: &'static str,
    pub read_position: &'static str,
    pub reorder_failed: &'static str,
    pub delete_registry: &'static str,
    pub unlink_failed: &'static str,
    pub commit_delete: &'static str,
    pub read_import_mark: &'static str,
    pub import_failed: &'static str,
    pub write_import_mark: &'static str,
    pub write_first_commit: &'static str,
    pub unverified: &'static str,
    pub unlinked: &'static str,
    pub unregistered: &'static str,
}

pub struct Texts {
    pub lang: Lang,
    // ── メニュー ──
    pub menu_settings: &'static str,
    pub menu_update: &'static str,
    pub menu_services: &'static str,
    pub menu_hide_others: &'static str,
    pub menu_show_all: &'static str,
    pub menu_edit: &'static str,
    pub menu_undo: &'static str,
    pub menu_redo: &'static str,
    pub menu_cut: &'static str,
    pub menu_copy: &'static str,
    pub menu_paste: &'static str,
    pub menu_select_all: &'static str,
    pub menu_view: &'static str,
    pub menu_fullscreen: &'static str,
    pub menu_window: &'static str,
    pub menu_minimize: &'static str,
    pub menu_zoom: &'static str,
    pub menu_close_window: &'static str,
    pub macos_sys_menu_map: &'static [(&'static str, &'static str)],

    // ── 組み込み観点・プロンプト ──
    pub builtin_recipes: &'static [(&'static str, &'static str)],
    pub output_format: &'static str,
    pub diff_heading: &'static str,
    pub recipe_title_bugs: &'static str,
    pub recipe_title_errors: &'static str,
    pub recipe_title_security: &'static str,
    pub recipe_title_security_web: &'static str,
    pub recipe_title_security_desktop: &'static str,
    pub recipe_title_security_llm: &'static str,
    pub recipe_title_security_oauth: &'static str,
    pub recipe_title_security_auth: &'static str,
    pub recipe_title_performance: &'static str,
    pub recipe_title_tests: &'static str,
    pub recipe_title_consistency: &'static str,
    pub recipe_title_types: &'static str,
    pub recipe_title_comments: &'static str,
    pub recipe_title_simplify: &'static str,
    pub recipe_title_refactor: &'static str,
    pub recipe_title_tf_state: &'static str,
    pub recipe_title_tf_replace: &'static str,
    pub recipe_title_tf_repro: &'static str,
    pub recipe_title_tf_security: &'static str,
    pub recipe_title_tf_refs: &'static str,
    pub recipe_title_doc_core: &'static str,
    pub recipe_title_doc_claims: &'static str,
    pub recipe_title_doc_reality: &'static str,
    pub recipe_title_doc_steps: &'static str,
    pub recipe_title_builder_check: &'static str,
    pub recipe_title_spec: &'static str,
    pub recipe_title_conventions: &'static str,
    pub recipe_title_lint: &'static str,

    // ── 比較元（snapshot） ──
    pub base_uncommitted: &'static str,
    pub base_uncommitted_hint: &'static str,
    pub base_latest: &'static str,
    pub base_previous_alias: &'static str,
    pub base_root: &'static str,
    pub base_root_hint: &'static str,
    pub base_commit_hint: &'static str,
    pub base_last_review: &'static str,

    // ── レポート・Excel 共通ラベル ──
    pub list_sep: &'static str,
    pub state_fix: &'static str,
    pub state_wait: &'static str,
    pub state_dismiss: &'static str,
    pub state_new: &'static str,
    pub state_reverted_new: &'static str,
    pub state_reverted_new_lower: &'static str,
    pub fate_persists: &'static str,
    pub fate_gone: &'static str,
    pub fate_not_reraised: &'static str,
    pub fate_file_missing: &'static str,
    pub fate_unknown: &'static str,
    pub result_failed: &'static str,
    pub result_parse_err: &'static str,
    pub result_ok: &'static str,
    pub no_record: &'static str,
    pub unreported_lower: &'static str,
    pub unreported_cap: &'static str,
    pub tokens_failed_exec: &'static str,
    pub tokens_unreported_line: &'static str,
    pub all_repos: &'static str,
    pub period_selected: &'static str,
    pub period_all: &'static str,
    pub sum_repo: &'static str,
    pub sum_period: &'static str,
    pub sum_exported_at: &'static str,
    pub sum_exported_by: &'static str,
    pub sum_reviews: &'static str,
    pub sum_findings: &'static str,
    pub sum_notice: &'static str,
    pub sum_tokens: &'static str,
    pub report_title: &'static str,
    pub md_item_header: &'static str,
    pub no_reviews_in_period: &'static str,
    pub list_section_title: &'static str,
    pub md_list_header: &'static str,
    pub md_list_tokens_col: &'static str,
    pub html_list_header: &'static str,
    pub label_execution: &'static str,
    pub label_duration: &'static str,
    pub label_result: &'static str,
    pub label_failure_reason: &'static str,
    pub label_parse_err_reason: &'static str,
    pub label_range: &'static str,
    pub base_changes_suffix: &'static str,
    pub label_record: &'static str,
    pub label_run_note: &'static str,
    pub section_changes_from_prev: &'static str,
    pub no_title: &'static str,
    pub no_findings_detected: &'static str,
    pub unknown_place: &'static str,
    pub label_location: &'static str,
    pub label_evidence: &'static str,
    pub evidence_match_full: &'static str,
    pub evidence_mismatch_full: &'static str,
    pub label_detail: &'static str,
    pub label_triage_status: &'static str,
    pub done_suffix: &'static str,
    pub label_timeline: &'static str,
    pub label_last_triaged_at: &'static str,
    pub label_triage_memo: &'static str,
    pub label_carried_over: &'static str,
    pub label_subsequent_outcome: &'static str,
    pub label_agent_statement: &'static str,
    pub label_identifier: &'static str,
    pub ev_found_short: &'static str,
    pub ev_not_found_short: &'static str,
    pub ev_not_in_diff_xlsx: &'static str,
    pub no_snippet: &'static str,
    pub timeline_memo_added: &'static str,
    pub timeline_no_record: &'static str,

    // ── Excel シート名・列見出し ──
    pub xlsx_sheet_summary: &'static str,
    pub xlsx_summary_headers: &'static [(&'static str, f64)],
    pub xlsx_sheet_reviews: &'static str,
    pub xlsx_review_headers: &'static [(&'static str, f64)],
    pub xlsx_review_token_headers: &'static [(&'static str, f64)],
    pub xlsx_review_notes_header: (&'static str, f64),
    pub xlsx_sheet_findings: &'static str,
    pub xlsx_finding_headers_head: &'static [(&'static str, f64)],
    pub xlsx_finding_quotation_header: (&'static str, f64),
    pub xlsx_finding_headers_tail: &'static [(&'static str, f64)],
    pub xlsx_done_mark: &'static str,
    pub xlsx_source_carry: &'static str,
    pub xlsx_source_manual: &'static str,
    pub xlsx_sheet_history: &'static str,
    pub xlsx_history_headers: &'static [(&'static str, f64)],
    pub repos: ReposTexts,
    pub snapshot: SnapshotTexts,
    pub db: DbTexts,
    pub store: StoreTexts,
    pub findings: FindingsTexts,
    pub app: AppTexts,
    pub run: RunTexts,
    pub hook: HookTexts,
    pub agent_report: AgentReportTexts,
    pub misc: MiscTexts,
    pub exclude: ExcludeTexts,
    pub datadir: DatadirTexts,
    pub related: RelatedTexts,
    pub instr: InstructionsTexts,
    pub byok: ByokTexts,
    pub notes: NotesTexts,
    pub keychain: KeychainTexts,
    pub repodata: RepoDataTexts,
    pub spec: SpecTexts,
    pub provider: ProviderTexts,
    pub conv: ConventionsTexts,
    pub trust: TrustTexts,
    pub tcmd: TrustCmdTexts,
    pub hook_err: HookErrTexts,
    pub spec_folder: SpecFolderTexts,
    pub cli: CliTexts,
}

impl Texts {
    pub fn menu_about(&self, app_name: &str) -> String {
        match self.lang {
            Lang::Ja => format!("{app_name} について"),
            Lang::En => format!("About {app_name}"),
        }
    }

    pub fn menu_hide(&self, app_name: &str) -> String {
        match self.lang {
            Lang::Ja => format!("{app_name} を隠す"),
            Lang::En => format!("Hide {app_name}"),
        }
    }

    pub fn menu_quit(&self, app_name: &str) -> String {
        match self.lang {
            Lang::Ja => format!("{app_name} を終了"),
            Lang::En => format!("Quit {app_name}"),
        }
    }

    pub fn locked_notice(&self, ids: &[String]) -> String {
        let joined = ids.join(self.list_sep);
        match self.lang {
            Lang::Ja => format!(
                "このリポジトリには、自分の観点が {} 件あります（{joined}）。この版では、新しい観点（新しいボタン）は使えません。組み込みの観点と同じ名前のファイルで、文面を直すことはできます。",
                ids.len()
            ),
            Lang::En => format!(
                "This repository has {} custom review angle(s) ({joined}). Adding new review angles (new buttons) requires Pro. You can customize the wording of built-in angles by adding files with the same name.",
                ids.len()
            ),
        }
    }

    pub fn base_latest_hint(&self, short: &str, subject: &str) -> String {
        match self.lang {
            Lang::Ja => format!("{short} {subject}（最後のコミットと、コミットしていない変更）"),
            Lang::En => format!("{short} {subject} (Last commit and uncommitted changes)"),
        }
    }

    pub fn base_fork_label(&self, name: &str) -> String {
        match self.lang {
            Lang::Ja => format!("{name} との分岐点から"),
            Lang::En => format!("Fork point with {name}"),
        }
    }

    pub fn base_fork_hint(&self, what: &str, name: &str) -> String {
        match self.lang {
            Lang::Ja => format!("{what}（{name} から分かれたあとの変更すべて）"),
            Lang::En => format!("{what} (All changes since branching from {name})"),
        }
    }

    pub fn base_last_review_hint(&self, short: &str) -> String {
        match self.lang {
            Lang::Ja => format!("{short} から、いまの作業ツリーまで（前回のレビュー時に未コミットだった変更は、また出る）"),
            Lang::En => format!("From {short} to the current working tree (changes that were uncommitted at the last review appear again)"),
        }
    }

    pub fn base_from_commit(&self, short_hash: &str, subject: &str) -> String {
        match self.lang {
            Lang::Ja => format!("{short_hash} {subject} から"),
            Lang::En => format!("From {short_hash} {subject}"),
        }
    }

    pub fn fmt_secs(&self, ms: u64) -> String {
        match self.lang {
            Lang::Ja => {
                if ms < 1000 {
                    format!("{ms} ミリ秒")
                } else {
                    format!("{:.1} 秒", ms as f64 / 1000.0)
                }
            }
            Lang::En => {
                if ms < 1000 {
                    format!("{ms} ms")
                } else {
                    format!("{:.1} s", ms as f64 / 1000.0)
                }
            }
        }
    }

    pub fn state_label(&self, s: &str) -> &'static str {
        match s {
            "fix" => self.state_fix,
            "wait" => self.state_wait,
            "dismiss" => self.state_dismiss,
            _ => self.state_new,
        }
    }

    pub fn fate_label(&self, f: &str) -> &'static str {
        match f {
            "persists" => self.fate_persists,
            "gone" => self.fate_gone,
            "not_reraised" => self.fate_not_reraised,
            "file_missing" => self.fate_file_missing,
            _ => self.fate_unknown,
        }
    }

    pub fn recipe_title<'a>(&self, title: &'a str) -> &'a str {
        let Some((_, id)) = BUILTIN_TITLE_ALIASES.iter().find(|(alias, _)| *alias == title) else {
            return title;
        };
        match *id {
            "bugs" => self.recipe_title_bugs,
            "errors" => self.recipe_title_errors,
            "security" => self.recipe_title_security,
            "security-web" => self.recipe_title_security_web,
            "security-desktop" => self.recipe_title_security_desktop,
            "security-llm" => self.recipe_title_security_llm,
            "security-oauth" => self.recipe_title_security_oauth,
            "security-auth" => self.recipe_title_security_auth,
            "performance" => self.recipe_title_performance,
            "tests" => self.recipe_title_tests,
            "consistency" => self.recipe_title_consistency,
            "types" => self.recipe_title_types,
            "comments" => self.recipe_title_comments,
            "simplify" => self.recipe_title_simplify,
            "refactor" => self.recipe_title_refactor,
            "tf-state" => self.recipe_title_tf_state,
            "tf-replace" => self.recipe_title_tf_replace,
            "tf-repro" => self.recipe_title_tf_repro,
            "tf-security" => self.recipe_title_tf_security,
            "tf-refs" => self.recipe_title_tf_refs,
            "doc-core" => self.recipe_title_doc_core,
            "doc-claims" => self.recipe_title_doc_claims,
            "doc-reality" => self.recipe_title_doc_reality,
            "doc-steps" => self.recipe_title_doc_steps,
            "builder-check" => self.recipe_title_builder_check,
            "spec" => self.recipe_title_spec,
            "conventions" => self.recipe_title_conventions,
            "lint" => self.recipe_title_lint,
            _ => title,
        }
    }

    pub fn base_label<'a>(&self, label: &'a str) -> &'a str {
        let Some((_, key)) = BASE_LABEL_ALIASES.iter().find(|(alias, _)| *alias == label) else {
            return label;
        };
        match *key {
            "HEAD" => self.base_uncommitted,
            "HEAD~1" => self.base_previous_alias,
            ":root" => self.base_root,
            _ => label,
        }
    }

    pub fn timeline_event(&self, dt: &str, state_str: &str, is_carry: bool, head_short: Option<&str>) -> String {
        match self.lang {
            Lang::Ja => {
                let how = if is_carry { "前回のレビューから引き継ぎ" } else { "あなたの操作" };
                let head = head_short.map(|h| format!("・HEAD {h}")).unwrap_or_default();
                format!("{dt} — {state_str}（{how}{head}）")
            }
            Lang::En => {
                let how = if is_carry { "carried from previous review" } else { "manual action" };
                let head = head_short.map(|h| format!(", HEAD {h}")).unwrap_or_default();
                format!("{dt} — {state_str} ({how}{head})")
            }
        }
    }

    pub fn timeline_done(&self, dt: &str, head_short: Option<&str>) -> String {
        match self.lang {
            Lang::Ja => {
                let head = head_short.map(|h| format!("・HEAD {h}")).unwrap_or_default();
                format!("{dt} — 対応済みにした（あなたの操作{head}）")
            }
            Lang::En => {
                let head = head_short.map(|h| format!(", HEAD {h}")).unwrap_or_default();
                format!("{dt} — Marked as Done (manual action{head})")
            }
        }
    }

    pub fn agent_text(&self, is_did: bool, dt: &str, text: &str) -> String {
        match self.lang {
            Lang::Ja => {
                let label = if is_did { "対応した" } else { "対応しなかった" };
                format!("{label}（エージェントの申告・{dt}。実際に直ったかの確認ではありません）: {text}")
            }
            Lang::En => {
                let label = if is_did { "Resolved" } else { "Not resolved" };
                format!("{label} (agent statement at {dt}. Not verified as actual fix): {text}")
            }
        }
    }

    pub fn later_text(&self, dt: &str, fate_label: &str) -> String {
        match self.lang {
            Lang::Ja => format!("{dt} のレビューで「{fate_label}」"),
            Lang::En => format!("\"{fate_label}\" in review at {dt}"),
        }
    }

    pub fn period_selected_range(&self, first: &str, last: &str) -> String {
        match self.lang {
            Lang::Ja => format!("選んだレビュー（{first} 〜 {last}）"),
            Lang::En => format!("Selected reviews ({first} to {last})"),
        }
    }

    pub fn period_since(&self, since: &str) -> String {
        match self.lang {
            Lang::Ja => format!("{since} 以降"),
            Lang::En => format!("Since {since}"),
        }
    }

    pub fn period_until(&self, until: &str) -> String {
        match self.lang {
            Lang::Ja => format!("{until} まで"),
            Lang::En => format!("Until {until}"),
        }
    }

    pub fn period_between(&self, since: &str, until: &str) -> String {
        match self.lang {
            Lang::Ja => format!("{since} 〜 {until}"),
            Lang::En => format!("{since} to {until}"),
        }
    }

    pub fn tokens_pair(&self, input: &str, output: &str) -> String {
        match self.lang {
            Lang::Ja => format!("入力 {input}・出力 {output}"),
            Lang::En => format!("Input {input} · Output {output}"),
        }
    }

    pub fn tokens_reported_line(&self, pair: &str) -> String {
        match self.lang {
            Lang::Ja => format!("{pair}（提供元が報告した値）"),
            Lang::En => format!("{pair} (reported by provider)"),
        }
    }

    pub fn exported_at_val(&self, dt: &str, offset: &str) -> String {
        match self.lang {
            Lang::Ja => format!("{dt}（時差 {offset}）"),
            Lang::En => format!("{dt} (UTC{offset})"),
        }
    }

    pub fn reviews_count_val(&self, reviews: usize, failed: usize) -> String {
        match self.lang {
            Lang::Ja => format!("{reviews} 件{}", if failed > 0 { format!("（失敗 {failed} 件）") } else { String::new() }),
            Lang::En => format!("{reviews} review(s){}", if failed > 0 { format!(" ({failed} failed)") } else { String::new() }),
        }
    }

    pub fn findings_count_val(&self, findings: usize, fix: usize, done: usize, wait: usize, dismiss: usize, new: usize) -> String {
        match self.lang {
            Lang::Ja => format!("{findings} 件 — 対応 {fix}（うち対応済み {done}）・待ち {wait}・無視 {dismiss}・未仕分け {new}"),
            Lang::En => format!("{findings} finding(s) — Fix: {fix} (Done: {done}), Wait: {wait}, Dismiss: {dismiss}, New: {new}"),
        }
    }

    pub fn missing_ids_notice(&self, count: usize, ids_joined: &str) -> String {
        match self.lang {
            Lang::Ja => format!("選んだレビューのうち {count} 件は、履歴に見つかりませんでした（削除された可能性があります）: {ids_joined}"),
            Lang::En => format!("{count} selected review(s) were not found in history (may have been deleted): {ids_joined}"),
        }
    }

    pub fn unreadable_notice(&self, unreadable: usize) -> String {
        match self.lang {
            Lang::Ja => format!("壊れていて読めなかった記録が {unreadable} 件あり、この出力に含まれていません（データベースが壊れている可能性があります）"),
            Lang::En => format!("{unreadable} corrupted record(s) could not be read and are excluded from this export (database may be damaged)"),
        }
    }

    pub fn summary_tokens_val(&self, input: &str, output: &str, cache_read: Option<&str>, cache_write: Option<&str>, unreported: usize) -> String {
        match self.lang {
            Lang::Ja => {
                let mut s = format!("入力 {input}・出力 {output}");
                if let Some(cr) = cache_read {
                    s.push_str(&format!("・キャッシュ読み取り {cr}"));
                }
                if let Some(cw) = cache_write {
                    s.push_str(&format!("・キャッシュ書き込み {cw}"));
                }
                s.push_str("（提供元が報告した値だけ");
                if unreported > 0 {
                    s.push_str(&format!("。報告の無かったレビュー {unreported} 件は、含めていません"));
                }
                s.push('）');
                s
            }
            Lang::En => {
                let mut s = format!("Input {input} · Output {output}");
                if let Some(cr) = cache_read {
                    s.push_str(&format!(" · Cache Read {cr}"));
                }
                if let Some(cw) = cache_write {
                    s.push_str(&format!(" · Cache Write {cw}"));
                }
                s.push_str(" (reported values only");
                if unreported > 0 {
                    s.push_str(&format!("; {unreported} review(s) without token reports excluded"));
                }
                s.push(')');
                s
            }
        }
    }

    pub fn notice(&self, app_name: &str) -> String {
        match self.lang {
            Lang::Ja => format!("この記録は、{app_name} がレビューの実行時に記録した値と、あなたの操作（仕分け・対応メモ・対応済み）を、そのまま出力したものです。アプリが推測した内容には、「推定」と書いています。仕分けの時刻が残っていないものは、「記録なし」と書いています。"),
            Lang::En => format!("This record was generated from values recorded by {app_name} during review runs and your triage actions (classification, memos, and done marks). Items inferred by the app are marked as \"inferred\". Items without recorded triage timestamps are marked as \"no record\"."),
        }
    }

    pub fn record_tag_md(&self, head: &str, diff: &str, base: Option<&str>, tag: &str) -> String {
        match self.lang {
            Lang::Ja => format!(
                "HEAD {head} ・ 差分 {diff}{} ・ 識別子 {tag}",
                base.map(|b| format!(" ・ 比較元 {b}")).unwrap_or_default()
            ),
            Lang::En => format!(
                "HEAD {head} · Diff {diff}{} · Tag {tag}",
                base.map(|b| format!(" · Base {b}")).unwrap_or_default()
            ),
        }
    }

    pub fn record_tag_html(&self, head: &str, diff: &str, base: Option<&str>, tag: &str) -> String {
        match self.lang {
            Lang::Ja => format!(
                "HEAD <code>{head}</code> ・ 差分 <code>{diff}</code>{} ・ 識別子 <code>{tag}</code>",
                base.map(|b| format!(" ・ 比較元 <code>{b}</code>")).unwrap_or_default()
            ),
            Lang::En => format!(
                "HEAD <code>{head}</code> · Diff <code>{diff}</code>{} · Tag <code>{tag}</code>",
                base.map(|b| format!(" · Base <code>{b}</code>")).unwrap_or_default()
            ),
        }
    }

    pub fn files_sent_label(&self, count: usize) -> String {
        match self.lang {
            Lang::Ja => format!("送ったファイル（{count} 件）"),
            Lang::En => format!("Files sent ({count} file(s))"),
        }
    }

    pub fn files_excluded_label(&self, count: usize) -> String {
        match self.lang {
            Lang::Ja => format!("送らなかったもの（{count} 件）"),
            Lang::En => format!("Files excluded ({count} file(s))"),
        }
    }

    pub fn prev_state_label(&self, state_label: &str) -> String {
        match self.lang {
            Lang::Ja => format!("前回は「{state_label}」"),
            Lang::En => format!("previous: \"{state_label}\""),
        }
    }

    pub fn findings_heading(&self, count: usize) -> String {
        match self.lang {
            Lang::Ja => format!("指摘（{count} 件）"),
            Lang::En => format!("Findings ({count} finding(s))"),
        }
    }

    pub fn rule_inline_md(&self, code: &str) -> String {
        match self.lang {
            Lang::Ja => format!(" ・ 規則 {code}"),
            Lang::En => format!(" · Rule {code}"),
        }
    }

    pub fn rule_inline_html(&self, esc_rule: &str) -> String {
        match self.lang {
            Lang::Ja => format!(" ・ 規則 <code>{esc_rule}</code>"),
            Lang::En => format!(" · Rule <code>{esc_rule}</code>"),
        }
    }

    pub fn carried_over_md(&self, code_tag: &str) -> String {
        match self.lang {
            Lang::Ja => format!("前回のレビュー（{code_tag}）から、仕分けを引き継いだ"),
            Lang::En => format!("Carried over from previous review ({code_tag})"),
        }
    }

    pub fn carried_over_html(&self, esc_tag: &str) -> String {
        match self.lang {
            Lang::Ja => format!("前回のレビュー（<code>{esc_tag}</code>）から、仕分けを引き継いだ"),
            Lang::En => format!("Carried over from previous review (<code>{esc_tag}</code>)"),
        }
    }

    pub fn quotation_label_md(&self, status: &str) -> String {
        match self.lang {
            Lang::Ja => format!("引用（{status}）"),
            Lang::En => format!("Quotation ({status})"),
        }
    }

    pub fn quotation_label_html(&self, status: &str) -> String {
        match self.lang {
            Lang::Ja => format!("引用（{status}）"),
            Lang::En => format!("Quoted code ({status})"),
        }
    }

    pub fn prompt_sent_label(&self, chars: usize) -> String {
        match self.lang {
            Lang::Ja => format!("送った文章の全文（{chars} 文字）"),
            Lang::En => format!("Prompt sent to LLM ({chars} characters)"),
        }
    }

    pub fn xlsx_failed_note(&self, err: &str) -> String {
        match self.lang {
            Lang::Ja => format!("失敗: {err}"),
            Lang::En => format!("Failed: {err}"),
        }
    }

    pub fn xlsx_parse_err_note(&self, err: &str) -> String {
        match self.lang {
            Lang::Ja => format!("指摘を読めなかった: {err}"),
            Lang::En => format!("Parse error: {err}"),
        }
    }
}

pub const OUTPUT_FORMAT_JA: &str = r#"## 出力形式

次の JSON だけを返してください。前後に説明文やコードフェンスを付けないでください。

{"findings":[{"file":"差分に出ているファイルのパス","line":新しい側の行番号（不明なら null）,"severity":"high|medium|low","title":"件名","detail":"本文","evidence":"差分からそのまま引用した 1 行","spec_quote":"基準の文書からそのまま引用した 1 行またはフレーズ（基準文書を参照する観点のみ）"}]}

`title`（件名）と `detail`（本文）は、平易な日本語で、読む人が「つまり何？」と迷わないように書いてください。
- `title`: メールの件名のように、読むだけで中身が分かる 1 文にする。「何をすると・どうなる」を言い切る。30 字前後。
  - 良い例: 「空の配列を渡すと 0 で割ってしまい、落ちる」
  - 悪い例: 「境界値の扱い」「エラー処理の不備」（分類名だけで、中身が分からない）
- `detail`: 「どんなとき（入力や状況）」「どうなる（誤った結果）」「どう直す」の 3 点を、短い文で書く。1 文ごとに改行する（JSON の文字列の中では `\n`）。1 文は 40 字前後、全体で 3〜4 文まで。専門用語は、できるだけ使わない。
  - 変数名・関数名・型名・列名・内部の用語（`i64`、`findings_count` など）は、`title` に書かない。`detail` に書くときも、短い言い換えを添える。
  - 「ユーザーの画面や結果で、何が起きるか」を、必ず 1 文入れる（例: 「左の件数が、20 桁の数字になる」）。コードの中の話だけで終わらせない。
- 基準の文書を参照する観点（spec）のときは、基準の記述から一字一句違わずに抜き出した原文フレーズを `spec_quote` に必ず含めてください。

指摘が無ければ {"findings":[]} を返してください。"#;

pub const OUTPUT_FORMAT_EN: &str = r#"## Output Format

Return only the following JSON. Do not include any explanations or markdown code fences before or after.

{"findings":[{"file":"path of the file in the diff","line":line number on the new side (or null if unknown),"severity":"high|medium|low","title":"subject line","detail":"body","evidence":"an exact line quoted from the diff","spec_quote":"an exact line or phrase quoted from the specification (spec recipe only)"}]}

Write `title` and `detail` in plain language so the reader never has to ask "so what is this about?".
- `title`: Like an email subject, one sentence that tells the content on its own: what happens, under what action. About 12 words.
  - Good: "Passing an empty array divides by zero and crashes"
  - Bad: "Boundary handling", "Error handling issue" (a category name; the content is unclear)
- `detail`: Cover three points in short sentences: when (input or situation), what goes wrong (the wrong result), and how to fix it. Put each sentence on its own line (`\n` inside the JSON string). At most 3-4 sentences, about 20 words each. Avoid jargon where possible.
  - Never put variable, function, type or column names or internal terms (`i64`, `findings_count`, ...) in `title`. In `detail`, add a short plain-language gloss next to any you must use.
  - Always include one sentence on what the user sees or gets (e.g. "the count on the left becomes a 20-digit number"). Do not stop at what happens inside the code.
- When reviewing against a specification (spec recipe), include the exact quoted phrase from the specification in `spec_quote`.

If there are no findings, return {"findings":[]}."#;

pub static TEXTS_JA: Texts = Texts {
    lang: Lang::Ja,
    menu_settings: "設定…",
    menu_update: "アップデートを確認…",
    menu_services: "サービス",
    menu_hide_others: "ほかを隠す",
    menu_show_all: "すべてを表示",
    menu_edit: "編集",
    menu_undo: "取り消す",
    menu_redo: "やり直す",
    menu_cut: "切り取り",
    menu_copy: "コピー",
    menu_paste: "ペースト",
    menu_select_all: "すべてを選択",
    menu_view: "表示",
    menu_fullscreen: "フルスクリーンにする",
    menu_window: "ウインドウ",
    menu_minimize: "しまう",
    menu_zoom: "拡大/縮小",
    menu_close_window: "閉じる",
    macos_sys_menu_map: MACOS_SYS_MENU_JA,

    builtin_recipes: BUILTIN_JA,
    output_format: OUTPUT_FORMAT_JA,
    diff_heading: "## 差分",
    recipe_title_bugs: "潜在バグ",
    recipe_title_errors: "例外処理",
    recipe_title_security: "セキュリティ",
    recipe_title_security_web: "セキュリティ（Web）",
    recipe_title_security_desktop: "セキュリティ（デスクトップ）",
    recipe_title_security_llm: "セキュリティ（LLM アプリ）",
    recipe_title_security_oauth: "セキュリティ（OAuth・OIDC）",
    recipe_title_security_auth: "セキュリティ（パスワード認証への攻撃）",
    recipe_title_performance: "パフォーマンス",
    recipe_title_tests: "テストの抜け",
    recipe_title_consistency: "他ファイルとの不整合",
    recipe_title_types: "型の不変条件・カプセル化",
    recipe_title_comments: "コメントの正確さ",
    recipe_title_simplify: "読みにくさ・重複の整理",
    recipe_title_refactor: "リファクタリングの提案",
    recipe_title_tf_state: "状態・アドレス",
    recipe_title_tf_replace: "置換・破壊的変更",
    recipe_title_tf_repro: "再現性・バージョン",
    recipe_title_tf_security: "権限・公開・秘密",
    recipe_title_tf_refs: "参照の整合",
    recipe_title_doc_core: "文書の核",
    recipe_title_doc_claims: "根拠のない主張・数字",
    recipe_title_doc_reality: "実在性・最新性の要確認",
    recipe_title_doc_steps: "手順・前提・決定の抜け",
    recipe_title_builder_check: "計画前の未解決の質問",
    recipe_title_spec: "設計書・仕様書との一致",
    recipe_title_conventions: "規約への適合",
    recipe_title_lint: "リンター",

    base_uncommitted: "未コミットの変更",
    base_uncommitted_hint: "コミットしていない変更だけ",
    base_latest: "直近のコミット",
    base_previous_alias: "直前のコミット",
    base_root: "最初から（リポジトリ全体）",
    base_root_hint: "最初のコミットの内容も含めて、何も無い状態から、いままでの全部。大きいと、送る量の上限で切れる",
    base_commit_hint: "このコミット以降すべて（このコミットを含む）",
    base_last_review: "前回のレビューの続き",

    list_sep: "、",
    state_fix: "対応",
    state_wait: "待ち",
    state_dismiss: "無視",
    state_new: "未仕分け",
    state_reverted_new: "未仕分けに戻した",
    state_reverted_new_lower: "未仕分けに戻した",
    fate_persists: "継続（次のレビューでも指摘された）",
    fate_gone: "解消（引用した行が、ファイルから消えた。推定）",
    fate_not_reraised: "再指摘なし（次のレビューでは指摘されなかったが、引用した行は、まだある）",
    fate_file_missing: "ファイルが見つからない（削除・移動の可能性）",
    fate_unknown: "不明（引用が空などで、調べられなかった）",
    result_failed: "失敗",
    result_parse_err: "答えは返ったが、指摘を読めなかった",
    result_ok: "成功",
    no_record: "記録なし",
    unreported_lower: "報告なし",
    unreported_cap: "報告なし",
    tokens_failed_exec: "記録なし（失敗した実行）",
    tokens_unreported_line: "報告なし（提供元が、値を返しませんでした）",
    all_repos: "すべて",
    period_selected: "選んだレビュー",
    period_all: "すべて",
    sum_repo: "リポジトリ",
    sum_period: "期間",
    sum_exported_at: "出力日時",
    sum_exported_by: "出力したアプリ",
    sum_reviews: "レビュー",
    sum_findings: "指摘",
    sum_notice: "注意",
    sum_tokens: "トークン",
    report_title: "レビューの記録",
    md_item_header: "| 項目 | 内容 |\n| --- | --- |\n",
    no_reviews_in_period: "この期間に、記録されたレビューはありません。",
    list_section_title: "一覧",
    md_list_header: "| # | 日時 | 観点 | LLM | 比較元 | 結果 | 指摘 | 対応 | 待ち | 無視 | 未 | 済 |",
    md_list_tokens_col: " トークン |",
    html_list_header: "<h2>一覧</h2>\n<table class=\"rlist\"><thead><tr><th>#</th><th>日時</th><th>観点</th><th>LLM</th><th>比較元</th><th>結果</th><th>指摘</th><th>対応</th><th>待ち</th><th>無視</th><th>未</th><th>済</th>",
    label_execution: "実行",
    label_duration: "所要",
    label_result: "結果",
    label_failure_reason: "失敗の理由",
    label_parse_err_reason: "指摘を読めなかった理由",
    label_range: "比較元",
    base_changes_suffix: "（いまの作業ツリーまでの変更）",
    label_record: "記録",
    label_run_note: "実行メモ",
    section_changes_from_prev: "前回のレビューからの変化",
    no_title: "(見出しなし)",
    no_findings_detected: "指摘はありませんでした。",
    unknown_place: "(不明)",
    label_location: "場所",
    label_evidence: "根拠",
    evidence_match_full: "引用が、差分に実在する（文字列として一致。指摘が正しいことの確認ではない）",
    evidence_mismatch_full: "引用が、この差分に見つからない（根拠不一致）",
    label_detail: "理由",
    label_triage_status: "現在の扱い",
    done_suffix: "・対応済み",
    label_timeline: "経過",
    label_last_triaged_at: "最後に仕分けた時刻",
    label_triage_memo: "対応メモ",
    label_carried_over: "引き継ぎ",
    label_subsequent_outcome: "その後",
    label_agent_statement: "エージェントの申告",
    label_identifier: "識別子",
    ev_found_short: "差分に実在",
    ev_not_found_short: "差分に見つからない",
    ev_not_in_diff_xlsx: "根拠不一致",
    no_snippet: "(引用なし)",
    timeline_memo_added: "対応メモを書いた",
    timeline_no_record: "仕分けた時刻: 記録なし（この機能より前の記録）",

    xlsx_sheet_summary: "概要",
    xlsx_summary_headers: &[("項目", 22.0), ("内容", 100.0)],
    xlsx_sheet_reviews: "レビュー",
    xlsx_review_headers: &[
        ("#", 5.0),
        ("日時", 17.0),
        ("観点", 22.0),
        ("LLM", 24.0),
        ("モデル", 20.0),
        ("比較元", 30.0),
        ("結果", 18.0),
        ("所要時間（秒）", 12.0),
        ("指摘", 7.0),
        ("対応", 7.0),
        ("待ち", 7.0),
        ("無視", 7.0),
        ("未仕分け", 9.0),
        ("対応済み", 9.0),
        ("HEAD", 12.0),
        ("差分", 14.0),
        ("識別子", 34.0),
    ],
    xlsx_review_token_headers: &[("入力トークン", 13.0), ("出力トークン", 13.0), ("キャッシュ読み取り", 14.0), ("キャッシュ書き込み", 14.0)],
    xlsx_review_notes_header: ("実行メモ・失敗の理由", 60.0),
    xlsx_sheet_findings: "指摘",
    xlsx_finding_headers_head: &[
        ("レビュー#", 9.0),
        ("レビュー日時", 17.0),
        ("観点", 20.0),
        ("指摘#", 7.0),
        ("ファイル", 36.0),
        ("行", 7.0),
        ("重大度", 9.0),
        ("規則", 18.0),
        ("タイトル", 40.0),
        ("理由", 60.0),
    ],
    xlsx_finding_quotation_header: ("引用", 50.0),
    xlsx_finding_headers_tail: &[
        ("根拠", 12.0),
        ("現在の扱い", 11.0),
        ("対応済み", 10.0),
        ("最後に仕分けた日時", 17.0),
        ("仕分けの方法", 14.0),
        ("対応済みの日時", 17.0),
        ("対応済みの HEAD", 14.0),
        ("対応メモ", 50.0),
        ("その後（次のレビューでの変化）", 50.0),
        ("エージェントの申告（ログから。実際に直ったかの確認ではない）", 50.0),
        ("識別子", 38.0),
    ],
    xlsx_done_mark: "済",
    xlsx_source_carry: "前回から引き継ぎ",
    xlsx_source_manual: "あなたの操作",
    xlsx_sheet_history: "仕分けの履歴",
    xlsx_history_headers: &[
        ("レビュー#", 9.0),
        ("レビュー日時", 17.0),
        ("観点", 20.0),
        ("指摘#", 7.0),
        ("タイトル", 40.0),
        ("日時", 17.0),
        ("状態", 11.0),
        ("方法", 16.0),
        ("そのときの HEAD", 16.0),
    ],
    spec_folder: SpecFolderTexts {
        read_store: "設計書フォルダの設定を読めません（{path}）: {cause}",
        bad_store: "設計書フォルダの設定 {path} が正しくありません: {cause}",
        mkdir_data: "データの置き場を作れません（{path}）: {cause}",
        serialize_store: "設計書フォルダの設定を書き出せません: {cause}",
        write_store: "設計書フォルダの設定を書けません（{path}）: {cause}",
        replace_store: "設計書フォルダの設定を置き換えられません（{path}）: {cause}",
        canon: "設計書フォルダを確かめられません（{path}）: {cause}",
        not_directory: "設計書フォルダがフォルダではありません（{path}）",
        too_many: "設計書フォルダは、{max} 個まで登録できます（この上限は変えられません）。どれかの登録を外してから、足してください",
        lock: "設計書フォルダの設定のロックを取れません（{path}）: {cause}",
    },
    hook_err: HookErrTexts {
        read_config: "フックの設定を読めません（{path}）: {cause}",
        bad_config: "フックの設定 {path} が正しくありません: {cause}",
        mkdir_data: "データの置き場を作れません（{path}）: {cause}",
        serialize_config: "フックの設定を書き出せません: {cause}",
        write_config: "フックの設定を書けません（{path}）: {cause}",
        replace_config: "フックの設定を置き換えられません（{path}）: {cause}",
        no_recipes: "観点が 1 つも選ばれていません",
        bad_recipe_name: "観点の名前 `{name}` は使えません（英数字・ハイフン・下線だけ。{max} 文字まで）",
        bad_spec_path: "設計書のパスが正しくありません（空・長すぎる・改行を含む）",
        spec_colon: "設計書のパスに `:` は使えません（章の指定は、まだできません）",
        too_many_specs: "設計書が多すぎます（{n} 件）。上限は {max} 件です（変えられません）",
        spec_ext: "設計書は .md または .txt のファイルだけ指定できます",
        spec_not_file: "設計書がファイルではありません: {path}",
        recipe_not_found: "観点 `{id}` が見つかりません",
        recipe_needs_spec: "観点 `{id}` は設計書が要ります。リポジトリ内の設計書のパス（例: docs/spec.md）を指定してください",
        git_spawn: "git を起動できません: {cause}",
        git_failed: "git {args}: {stderr}",
        canon_repo: "リポジトリのパスを正規化できません（{top}）: {cause}",
        canon_git: ".git の場所を正規化できません: {cause}",
        canon_hooks: "フックの置き場を正規化できません: {cause}",
        outside_git: "フックの置き場が .git の外です（{path}）。core.hooksPath を使う仕組み（husky など）の管理下では、自動では書きません",
        cli_newline: "mrcr のパスに改行が含まれています。フックには書けません",
        mkdir_hooks: "フックの置き場を作れません（{path}）: {cause}",
        read_hook: "既存のフックを読めません（{path}）: {cause}",
        not_shell: "既存の {file} は、シェルスクリプトではないようです（1 行目: `{first}`）。壊さないよう、書きません",
        write_hook: "フックを書けません（{path}）: {cause}",
        perm_read: "フックの権限を読めません: {cause}",
        perm_set: "フックを実行できる権限にできません: {cause}",
        remove_hook: "フックを消せません（{path}）: {cause}",
        cli_not_found: "mrcr（CLI）が見つかりません。入れてから、もう一度 ON にしてください（例: brew install mr-tabata/tap/mrcr、または npm i -g @mr-tabata/mrcr）。npx で起動した mrcr は、実行ファイルが一時のキャッシュにあり、あとで消えるので、フックには使えません",
        brief_dir: "フックの置き場を調べられません: {cause}",
        brief_read: "フックのファイルを読めません: {cause}",
        rollback: "{save}（入れたフックを外せませんでした: {rollback}。`.git/hooks/post-commit` の `mrcr hook` の範囲を、手で消してください）",
        log_mkdir: "データの置き場を作れません: {cause}",
        log_serialize: "ログを書き出せません: {cause}",
        log_open: "ログを開けません（{path}）: {cause}",
        log_write: "ログを書けません: {cause}",
    },
    conv: ConventionsTexts {
        skip_stat: "調べられません（{cause}）",
        skip_symlink: "シンボリックリンクのため、読みません",
        skip_not_file: "ファイルではないため、読みません",
        skip_empty: "空のため、読みません",
        skip_read: "読めません（{cause}）",
        describe: "{name}（{n} 文字）",
        note: "規約ファイル {name} は、{why}",
        names_sep: "・",
        unavailable: "リポジトリの根に、読める規約ファイル（{files}）がありません",
        unavailable_with: "{base}（{skipped}）",
        unavailable_sep: "、",
    },
    trust: TrustTexts {
        read_store: "信頼の記録を読めません（{path}）: {cause}。このファイルの権限を確かめてください",
        bad_store: "信頼の記録 {path} が正しくありません: {cause}。直せないときは、このファイルを消すか、名前を変えてください（作り直されます。ただし、すべてのリポジトリで、確認がやり直しになります）",
        mkdir: "データの置き場を作れません（{path}）: {cause}",
        serialize: "信頼の記録を書き出せません: {cause}",
        write: "信頼の記録を書けません（{path}）: {cause}",
        replace: "信頼の記録を置き換えられません（{path}）: {cause}",
        how: "使ってよいか確認するには、`mrcr trust` を実行するか、Mac アプリで確認してください",
        conv_never: "規約ファイル（{names}）は、まだ確認していないため、送りません。{how}",
        conv_changed: "規約ファイル（{names}）は、確認したあとに内容が変わったため、確認が取り消されました。送りません。{how}",
        conv_unreadable: "規約ファイル（{names}）は、信頼の記録を読めないため、送りません: {cause}",
        what_recipes: "このリポジトリの観点（{dir}/ の {n} 件）",
        what_instructions: "このリポジトリのパスごとの指示（{dir}/ の {n} 件）",
        what_both: "このリポジトリの観点（{r} 件）とパスごとの指示（{i} 件）",
        never: "{what}は、まだ確認していないため使いませんでした（組み込みと同じ id の観点は、組み込みを使います。リポジトリにしかない観点は、飛ばします）。{how}",
        changed: "{what}は、確認したあとに内容が変わったため、確認が取り消されました。使いませんでした。{how}",
        unreadable: "{what}は、信頼の記録を読めないため使いませんでした: {cause}",
    },
    tcmd: TrustCmdTexts {
        changed_since: "確認したあとに、内容が変わりました。",
        not_yet: "まだ確認していません。",
        ask_header: "このリポジトリには、レビューの指示になるファイルがあります（{why}）:",
        ask_warn: "これらの内容は、LLM に送るプロンプトに入ります。内容を信頼できるときだけ、使ってください（信頼しない場合は、組み込みの観点だけで、レビューします）。",
        ask_prompt: "使ってよいですか？ [y/N] ",
        ask_conv_header: "観点 conventions は、リポジトリの規約ファイルを、全文、LLM に送ります（{why}）:",
        ask_conv_warn: "内容を信頼できるときだけ、使ってください（信頼しない場合は、この観点は走らせません）。",
        ask_conv_prompt: "送ってよいですか？ [y/N] ",
        record_failed: "エラー: 確認を記録できませんでした: {e}",
        record_conv_failed: "エラー: 規約ファイルの確認を記録できませんでした: {e}",
        hook_background: "フックは背景で動くので、確認が済むまでは、組み込みの観点だけで動きます（使わなかったことは、hooks.log に残ります）。",
        hook_conv_blocked: "注意: {why}（フックでは、確認が済むまで、観点 conventions は走りません。使わなかったことは、hooks.log に残ります）",
        revoked: "確認を取り消しました: {key}",
        no_record: "確認の記録はありません: {key}",
        conv_status: "規約ファイル（観点 conventions が送る）: {state}",
        nothing: "確認するファイルはありません（.mrcodereview/recipes/・.mrcodereview/instructions/ に .md が無く、規約ファイル（CLAUDE.md・AGENTS.md）も無い）: {key}",
        approved: "確認済みです（内容は、確認したときと同じです）: {key}",
        conv_item: "  - {d}（規約ファイル）",
        no_tty: "エラー: 端末ではないため、聞けません。内容を確かめたうえで、`mrcr trust --yes` を実行してください。対象:",
        yes_confirm: "--yes のため、確認します。対象:",
        yes_confirm_conv: "--yes のため、規約ファイルを確認します。対象:",
        declined: "使わないことにしたものがあります（そのぶんの確認は記録していません）",
        done: "確認しました: {key}",
    },
    provider: ProviderTexts {
        core_key_missing: "Anthropic API キーが設定されていません。",
        model_note: "モデル: {model}",
        core_request_failed: "API リクエスト失敗: {e}",
        core_read_failed: "応答の読み込み失敗: {e}",
        core_json_failed: "API 応答 JSON パース失敗: {e}",
        core_api_error: "API エラー",
        core_no_text: "応答にテキストが見つかりません",
        key_unset: "Anthropic API キーが未設定です。設定画面の「LLM プロバイダ」で、キーを保存してください",
        hint_401: "（キーが正しくないか、無効です）",
        hint_403: "（このキーには、使う権限がありません）",
        hint_404: "（モデル名が正しいか、設定で確かめてください）",
        hint_429: "（利用上限か、混み合っています。少し待つか、プランを確かめてください）",
        hint_529: "（API が混み合っています。少し待って、もう一度）",
        api_error_http: "Anthropic API のエラー（HTTP {code}）{hint}: {msg}",
        bad_response: "API の応答を読めませんでした: {e}",
        api_error: "Anthropic API のエラー: {msg}",
        truncated: "応答が最大出力トークン（{max}）で途切れました。設定の「最大出力トークン」を上げて、もう一度実行してください",
        stopped_early: "応答が途中で終わりました（stop_reason: {reason}）。結果が欠けている恐れがあるので、使いません。もう一度実行してください",
        no_body: "API の応答に、本文がありませんでした",
        model_unknown: "{model}（応答にモデル名なし）",
        label: "Anthropic API（自分のキー）",
        note: "自分の API キーで、Anthropic の API を直接呼ぶ（BYOK）。モデル: {model}。送るのは、「送った内容」タブのプロンプト全文（観点の文章・差分・関連コード）で、api.anthropic.com に送られる。キーは macOS キーチェーンにだけ保存し、履歴・ログ・記録には残さない。トークンは、API が返した実測値を記録する。",
        body_unreadable: "（エラーの本文を読めませんでした: {why}）",
        connect_failed: "API に接続できませんでした（{secs} 秒の待ち時間・ネットワークを確かめてください）: {t}",
        mock_label: "モック（偽の応答・外へ送らない）",
        mock_note: "画面の試験用。差分の最初の追加行を引用した指摘 1 件と、差分に無い行を引用した指摘 1 件（根拠不一致の見本）を返す。設計書（基準の文書）を渡したときは、各文書の最初の行を引用した指摘を 1 件ずつと、どの文書にも無い引用の指摘 1 件も返す。トークンは文字数からの偽の値。",
    },
    spec: SpecTexts {
        empty: "基準の文書が空です",
        too_long: "基準の文書の文字数（{n} 文字）が上限（{max} 文字）を超えています。対象の節（見出し）を絞り込むか、不要な記述を削ってください。",
        not_relative: "リポジトリからの相対パスを指定してください",
        parent_dir: "リポジトリの外を指すパス（..）は指定できません",
        resolve_repo: "リポジトリのパスを解決できません: {cause}",
        file_not_found: "指定されたファイルが見つかりません: {cause}",
        symlink_outside: "リポジトリ外へのシンボリックリンクは指定できません",
        heading_not_found: "指定された見出し「{title}」が見つかりません",
        bad_ext: "基準の文書は .md または .txt のみ対応しています",
        read_failed: "基準文書を読み込めません: {path}: {cause}",
        too_many: "基準の文書が多すぎます（{n} 件）。上限は {max} 件です（変えられません）。必要なものに絞ってください。",
        total_too_long: "基準の文書の合計の文字数（{total} 文字）が上限（{max} 文字）を超えています（{breakdown}）。対象の節（見出し）を絞り込むか、文書を減らしてください。",
        breakdown_item: "{name}: {n} 文字",
        breakdown_sep: "、",
        stdin_once: "標準入力（--spec -）は 1 回までです",
        stdin_read: "標準入力からの読み込みに失敗しました: {cause}",
        stdin_name: "標準入力の要件（{count}文字）",
        hint_app: "上限は、設定の「送る内容」→「設計書の文字数の上限」で変えられます。",
        hint_cli: "この上限は、CLI と Git フックでは変えられません。",
        folder_not_relative: "設計書フォルダからの相対パスを指定してください",
        folder_parent_dir: "設計書フォルダの外を指すパス（..）は指定できません",
        resolve_folder: "設計書フォルダを読めません: {cause}",
        folder_symlink_outside: "設計書フォルダの外へのシンボリックリンクは指定できません",
        folder_linked_dir: "設計書フォルダの中のフォルダへのシンボリックリンクを経由するパスは指定できません",
        folder_picked_outside: "登録した設計書フォルダの、どれの中にもないファイルです: {path}",
        ext_not_absolute: "設計書フォルダの設計書は、絶対パスで指定してください: {path}",
        folder_not_set: "設計書フォルダが設定されていません（アプリの設定の「リポジトリ」で、最大 3 個まで登録します）",
        ext_spec_failed: "--ext-spec の {n} 番目（{arg}）を読めません: {cause}",
    },
    keychain: KeychainTexts {
        empty: "キーが空です",
        bad_length: "キーの長さが合いません（20〜400 文字）。貼り付けの途中で切れていないか確かめてください",
        bad_chars: "キーに使えない文字（空白・改行・日本語など）が入っています",
        bad_quote: "キーに使えない文字（引用符・バックスラッシュ）が入っています",
        no_security: "キーチェーンを使えません（security を起動できない: {cause}）",
        bad_item: "キーチェーンの項目名に、使えない文字が入っています",
        bad_key_chars: "キーに使えない文字（空白・引用符・バックスラッシュ・改行など）が入っています",
        save_failed: "キーチェーンに保存できませんでした: {stderr}",
        readback_failed: "キーチェーンに保存できませんでした（保存したはずのキーを、読み戻せませんでした）",
        no_stdin: "キーチェーンを使えません（標準入力を開けない）",
        stdin_write: "キーチェーンに保存できませんでした（標準入力に書けない: {cause}）",
        save_io: "キーチェーンに保存できませんでした: {cause}",
        read_failed: "キーチェーンから読めませんでした: {stderr}",
        delete_failed: "キーチェーンから消せませんでした: {stderr}",
        unsupported: "API キーの保管は、いまは macOS のキーチェーンだけに対応しています",
    },
    repodata: RepoDataTexts {
        read_history: "履歴を読めません: {cause}",
        count: "件数を数えられません: {cause}",
        begin_delete: "削除を始められません: {cause}",
        commit_delete: "削除を確定できません: {cause}",
        delete_table: "{table} を消せません: {cause}",
        delete_history: "履歴を消せません: {cause}",
    },
    byok: ByokTexts {
        model_len: "モデル名は、1〜100 文字で書いてください",
        model_chars: "モデル名に使えない文字（空白・日本語・記号など）が入っています。英数字と - . _ : だけです",
        tokens_range: "最大出力トークンは、{lo}〜{hi} の範囲で指定してください（初期値: {default}）",
        read_file: "{path} を読めません: {cause}",
        bad_file: "{path} が正しくありません: {cause}",
        in_file: "{path}: {inner}",
        mkdir: "保存先を作れません: {cause}",
        serialize: "{cause}",
        write: "書けません: {cause}",
        replace: "保存できません: {cause}",
    },
    notes: NotesTexts {
        no_such: "指摘 {index} 番は無い（{n} 件）",
        memo_too_long: "メモが長すぎます（{max} 文字まで。この上限は変えられません。いまは {n} 文字）",
        only_fix: "「対応」にした指摘だけ、対応済みにできます（先に、仕分けを「対応」にしてください）",
        write_memo: "メモを書けない: {cause}",
        write_done: "対応済みの印を書けない: {cause}",
    },
    related: RelatedTexts {
        no_names: "関連コード: 差分から、調べる名前が見つかりませんでした",
        search_failed: "関連コード: 「{name}」を探せませんでした（{e}）",
        partial: "関連コード: 「{name}」は使用箇所が {total} か所あり、上限のため {shown} か所だけ送りました",
        version_unread: "関連コード: {file} は、差分と同じ版を読めなかったので、中身だけを変えた定義の使う側を調べていません（{e}）",
        version_mismatch: "内容が、差分と違います",
        version_timeout: "git cat-file が {secs} 秒で終わらなかった",
        not_looked_up: "関連コード: 定義を変えた名前のうち {n} 個は、調べる名前の数の上限（{max} 個）を超えたので、使用箇所を調べていません: {names}",
        unreadable: "関連コード: 「{name}」を使っているファイルを読めなかったので、前後を付けず、使っている行だけにしました: {files}",
        budget: "関連コード: 合計の上限（{max} バイト）に達したので、残りの使用箇所は送りませんでした",
        none_found: "関連コード: 差分に出ていない使用箇所は見つかりませんでした",
        git_spawn: "git を起動できません: {e}",
        grep_timeout: "git grep が {secs} 秒で終わらなかった",
    },
    instr: InstructionsTexts {
        symlink: "指示 `{id}` は使いませんでした（シンボリックリンクです。リンク先は読みません。通常のファイルにしてください）",
        no_marker: "指示 `{id}` は使いませんでした（先頭に `<!-- paths: ... -->` のマーカーがありません。全体に当てることはしません）",
        no_globs: "指示 `{id}` は使いませんでした（マーカーに glob がありません）",
        empty: "指示 `{id}` は使いませんでした（本文が空です）",
        too_long: "指示 `{id}` は使いませんでした（本文が {len} 文字で、上限の {max} 文字を超えています。この上限は変えられません。切り詰めはしません）",
        unsupported_glob: "指示 `{id}` の glob `{glob}` は対応しない記法です（{syntax}・`[abc]`・先頭の `!`・不正な `**`）。文字のまま照合するため、何にも当たりません。複数ほしいときは、カンマで glob を並べてください",
    },
    datadir: DatadirTexts {
        both: "データの置き場が 2 か所にあり、混ぜずに、新しい方（{new}）だけを使っています。以前の置き場（{old}）にある履歴・仕分けは、画面に出ません（消してはいません）。",
        legacy_link: "以前の置き場（{old}）がリンクなので、移さず、そちらを使っています。新しい置き場（{new}）にも中身がありますが、画面には出ません（消してはいません）。",
        moved_no_link: "データの置き場を新しい場所（{new}）へ移しました。ただし、以前の名前（{old}）に、新しい置き場へのリンクを残せませんでした（{why}）。旧版の mrcr や MrkCodeReview 1.x を起動すると、以前の名前に空のデータが作られ、履歴が 2 か所に割れます。",
        move_failed: "データの置き場を新しい場所（{new}）へ移せませんでした（{e}）。以前の置き場（{old}）を使い続けます。同じ Mac の `mrcr`（コマンド）とは、別のデータを見ている可能性があります。起動のたびに、移しをやり直します。",
        no_base: "警告: データの置き場の基準（HOME など）が取れないので、一時フォルダ（{dir}）を使います。履歴・仕分けは、再起動や掃除で消えます。残したいときは、MRCR_DATA_DIR で置き場を指定してください。",
        lock_unsupported: "データの置き場の移しを行いません: ロックを試せませんでした（{why}）。いまある置き場を、そのまま使います。",
    },
    exclude: ExcludeTexts {
        lockfile: "ロックファイル",
        binary: "バイナリ",
        newline_name: "ファイル名に改行を含む",
        unreadable: "読めない（{cause}）",
        symlink: "シンボリックリンク（辿らない）",
        empty: "空のファイル",
        file_too_big: "1 ファイルの上限を超えた（{bytes} バイト > {max}）",
        total_too_big: "合計の上限を超えた（上限 {max} バイト）",
        hint_file_app: "（設定の「1 ファイルの差分の上限」で変えられます）",
        hint_total_app: "（設定の「送る差分の合計の上限」で変えられます）",
        untracked_more_path: "（他の未追跡 {n} 件）",
        untracked_more_reason: "未追跡が多すぎる（先頭 {n} 件だけ取り込んだ）",
    },
    misc: MiscTexts {
        total: "合計",
        linter: "リンター（LLM を使わない）",
        unknown_model: "モデル不明",
        no_spec: "設計書（基準の文書）が指定されていません。ファイルを選択するか要件テキストを貼り付けてください。",
        lock_unsupported: "同時起動を防げませんでした（{reason}）。MrCodeReview を、同時に開かないでください。",
        already_title: "すでに起動しています",
        already_message: "もう一つの MrCodeReview が、動いています。そちらを使うか、終了してから、開いてください。",
        unsupported_shell: "未対応のシェルです: {other} (対応: bash, zsh, fish, powershell, elvish)",
        xlsx_cut: "…（長いので、ここで切りました）",
        xlsx_fail: "Excel のファイルを作れません: {e}",
        report_entry: "レビュー {id} の記録を読み取れません: {e}",
        report_halted: "レポートの元になる記録を読み取れませんでした。出力を止めました（{cause}）",
    },
    agent_report: AgentReportTexts {
        save: "報告を保存できません: {e}",
        read: "エージェントの報告を読み取れません: {e}",
        consent_read: "許可の印を読み取れません: {e}",
        consent_write: "許可の印を書けません: {e}",
        consent_clear: "許可の印を消せません: {e}",
        no_source: "会話の記録の置き場所を開けません（Claude Code: {cp}: {c}／agy: {ap}: {a}／Copilot CLI: {pp}: {p}）",
    },
    hook: HookTexts {
        st_repo: "リポジトリ: {repo}",
        st_setting: "設定: {state}（観点: {recipes}）",
        st_spec: "設計書: {sp}",
        st_ext_spec: "設計書（設計書フォルダ）: {sp}",
        st_hook: "フック: {state}",
        hook_in: "入っている",
        hook_out: "入っていない",
        st_cli_hook: "フックが呼ぶ mrcr: {h}",
        st_cli_found: "いま見つかる mrcr: {c}（`mrcr hook disable` のあと `mrcr hook enable` で入れ直すと、切り替わります）",
        st_cli_on: "ON にすると、フックが呼ぶ mrcr: {c}",
        st_cli_none: "mrcr: 見つかりません（ON にするには、先に入れてください）",
        st_target_missing: "注意: フックが呼ぶ mrcr が見つかりません（更新や削除で消えた可能性があります）。mrcr を入れ直してから、`mrcr hook enable` をもう一度実行してください",
        st_last: "直近の実行: {message}（終了コード {code}）。経過は `mrcr hook log`",
        st_last_none: "直近の実行: まだありません",
        st_unreadable: "注意: 実行ログに、読めない行が {n} 行あります（ほかのリポジトリの分を含みます）",
        secs: "{n} 秒",
        state_running: "実行中",
        state_done: "完了",
        state_failed: "失敗",
        state_aborted: "中断（終わりが記録されていません）",
        log_unreadable_warn: "警告: 実行ログに、読めない行が {n} 行あります（ほかのリポジトリの分を含みます）",
        log_none: "まだ実行されていません（{key}）",
        commit_with: "コミット {c}「{s}」",
        commit_only: "コミット {c}",
        commit_unknown: "（コミットの記録なし）",
        findings_n: "指摘 {n} 件",
        item_sep: "・",
        step_failed: "失敗",
        step_running: "実行中…",
        reason_last: "{l} ／ 最後の行: {last}",
        reason_unknown_code: "理由は不明です（標準エラーに何も出ていません。終了コード {c}）",
        reason_unknown_signal: "理由は不明です（シグナルで終了しました）",
        result_unreadable: "レビューの結果を読めませんでした",
        sum_all_failed: "レビューに失敗しました: {first}",
        sum_some_failed: "一部の観点が失敗しました（{failed}/{total}）: {first}。指摘は {findings} 件",
        sum_findings: "レビュー完了（指摘あり {n} 件）",
        sum_clean: "レビュー完了（指摘なし）",
        warn_log: "警告: 実行ログを書けません: {e}",
        unsupported_hook: "エラー: 未対応のフックです: {name}（対応: {list}）",
        no_repo: "リポジトリを特定できません: {e}",
        hook_off: "このリポジトリは、フックが OFF（または設定がありません）。何もしません",
        no_exe: "自分の実行ファイルを特定できません: {e}",
        no_head: "コミットを特定できません（HEAD が無い）",
        skipped_rebase: "rebase の途中のコミットなので、レビューしませんでした",
        start: "コミット {short}「{subject}」を、{total} 個の観点でレビューします",
        step_start: "[{i}/{t}] {recipe} を実行中…",
        spawn_failed: "レビューを起動できません: {e}",
        step_ok_say: "[{i}/{t}] {recipe}: 指摘 {count} 件（{secs}）",
        step_fail_say: "[{i}/{t}] {recipe}: 失敗（{secs}）{e}",
        lost_notes: "（リポジトリの観点・指示を使わなかった理由 {n} 件を、hooks.log に書けませんでした）",
        end_say: "{message}（{secs}）",
    },
    run: RunTexts {
        err_plain: "エラー: {e}",
        ai_check: "AI で確認します（外部の LLM（{model}）を呼びます。料金がかかります。送るのは、観点ファイルの本文です）",
        recipe_unknown: "エラー: 観点「{id}」が見つかりません。ある観点: {known}",
        path_not_found: "エラー: 指定されたパス ({path}) が見つかりません。",
        history_search_failed: "エラー: 履歴の検索に失敗しました: {cause}",
        multiple_matches: "エラー: リポジトリ名 '{name}' に該当する履歴が複数見つかりました:\n",
        guidance_path: "案内: パス（-C <絶対パス>）で明示的に指定してください。",
        repo_not_found: "エラー: リポジトリ '{path}' が見つかりません。過去のレビュー履歴にも存在しません。\n案内: 初めてレビューするリポジトリは、パス（例: -C /path/to/repo）で指定してください。",
        base_file: "ファイル直接指定",
        utf8: "エラー: リポジトリパスが有効な UTF-8 ではありません",
        target_repo: "対象リポジトリ: {name} ({path})",
        no_prev: "前回レビュー履歴なし → 未コミット差分を対象にします",
        label_no_prev: "未コミット差分（前回レビュー履歴なし）",
        since_last: "前回レビュー ({short}) 以降の差分を対象にします",
        label_since_last: "前回レビュー ({short}) 以降",
        last_base_missing: "エラー: 前回レビューの基準コミット ({short}) が現在のブランチ履歴に見つかりません（rebase やブランチ切替の可能性があります）。",
        guidance_range: "案内: 差分範囲を指定して実行してください（例: mrcr review -b main）",
        history_read_failed: "エラー: 履歴の読み込みに失敗しました: {cause}",
        label_last_commit: "直近のコミット",
        label_commit: "コミット {rev}",
        no_diff_println: "差分がありませんでした (対象範囲: {label})",
        no_files: "変更されているファイルがありません（差分 0 件）。レビューをスキップしました。",
        diff_summary: "差分: {files} files changed, +{added}, -{removed} (対象範囲: {label})",
        huge_diff: "警告: 差分が巨大です（計 {lines} 行）。LLM のトークン消費や実行時間が大きくなる可能性があります。",
        notice: "注意: {n}",
        file_all: "エラー: ファイル直接指定（.md / .txt）では全観点（--all）は指定できません。文書レビュー観点（{list}）のみ使用できます。",
        file_recipes: "エラー: ファイル直接指定（.md / .txt）では文書レビュー観点（{list}）のみ指定できます。'{id}' は指定できません。",
        untrusted_skip: "警告: 観点 '{id}' は、このリポジトリの観点で、確認が済んでいないため、飛ばしました（`mrcr trust` で確認できます）。",
        recipe_not_found: "エラー: 観点 '{id}' が見つかりません。`mrcr recipes` で一覧を確認してください。",
        conventions_skipped: "警告: 観点 '{id}' は、走らせませんでした: {why}",
        err_recipe: "エラー (観点: {id}): {e}",
        no_recipes: "エラー: 実行する観点が指定されていません。",
        uncovered: "警告: 今回の観点のうち [{list}] は前回未実施のため、前回のコミット以前の差分が含まれていない可能性があります。",
        spec_both: "エラー: --spec・--ext-spec と --spec-text は同時に指定できません。どちらか一方にしてください。",
        pasted: "貼り付けた要件（{count}文字）",
        need_spec: "エラー (観点: {id}): この観点には設計書（基準の文書）が必要です。--spec <PATH>・--ext-spec <PATH> または --spec-text <TEXT> を指定してください。",
        llm_failed: "エラー (観点: {id}): LLM の呼び出しに失敗しました: {e}",
        model_note: "モデル: {model}",
        save_failed: "警告: SQLite への履歴保存に失敗しました: {cause}",
        parse_failed: "エラー (観点: {id}): LLM の返事から指摘を読めませんでした: {e}",
        mkdir_failed: "エラー: 出力先ディレクトリの作成に失敗しました: {e}",
        gitignore_comment: "# コードレビューの書き出し。コミットしない\n*\n",
        report_failed: "エラー: レポートの書き出しに失敗しました ({path}): {e}",
    },
    app: AppTexts {
        review_not_found: "レビューが見つからない: {id}",
        review_not_found_long: "レビュー {id} が見つかりません",
        recipe_file_bad_name: "観点のファイル名が正しくありません: {file}",
        recipe_dir_open: "観点の置き場を開けません（{dir}）: {e}",
        recipe_file_missing: "観点のファイルが見つかりません（{file}）: {e}",
        recipe_file_outside: "観点の置き場の外のファイルは開けません: {file}",
        open_failed: "開けませんでした: {e}",
        open_failed_code: "開けませんでした（{program} の終了コード {code}）",
        os_unsupported: "この OS では、まだ対応していません",
        usage_unreadable: "トークン使用量の元になる記録を読み取れませんでした（{cause}）",
        save_path_absolute: "保存先は、絶対パスで指定してください: {path}",
        save_ext: "保存先の拡張子は .{ext} にしてください: {path}",
        save_is_dir: "保存先がフォルダです: {path}",
        save_dir_missing: "保存先のフォルダが見つかりません: {path}",
        unknown_format: "未知の形式: {other}（md か xlsx）",
        write_failed: "書き込めません: {path}: {e}",
        print_failed: "印刷を開けません: {e}",
        file_changed: "画面に出した内容から、ファイルが変わりました。もう一度、内容を確かめてください",
        conventions_changed: "画面に出した内容から、規約ファイルが変わりました。もう一度、内容を確かめてください",
        spec_ext: "基準の文書は .md または .txt のみ対応しています",
        spec_folder_dialog: "設計書フォルダを選択",
        spec_folder_files_dialog: "設計書フォルダから設計書を選択",
        spec_folder_files_filter: "設計書（.md / .markdown / .txt）",
        file_read_failed: "ファイルを読み込めません: {path}: {e}",
        spec_path_missing: "基準のファイルパスが指定されていません",
        spec_read_failed: "基準文書を読み込めません: {path}: {e}",
        paste_empty: "貼り付けた基準の文書が空です",
        spec_kind_unknown: "未知の基準文書指定種別です: {other}",
        paste_one_only: "貼り付けた基準の文書は、1 件までです",
        tool_recipe_unrunnable: "{title} は、LLM を使わない観点ですが、この版には実行できるものがありません",
        file_mode_recipes: "ファイル直接指定（.md / .txt）では文書レビュー観点（{list}）のみ実行できます。'{id}' は指定できません。",
        bad_language: "不正な言語設定: {code}（{list} のいずれか）",
        recipe_untrusted: "観点「{id}」は、このリポジトリの観点で、使ってよいか確認していないため、実行できません。設定の「Git フック」タブにある「このリポジトリのファイルを、レビューに使う」で確認してください",
        recipe_not_found: "レシピが見つからない: {id}",
        no_diff: "送る差分がありません（HEAD からの変更が無い、または全部が対象外）",
        conventions_in_file_mode: "ファイル直接指定（.md / .txt）では、観点 conventions は実行できません",
        recipe_cannot_run: "観点「{id}」は、実行できません: {why}",
        need_spec: "この観点には基準の文書（設計書・仕様書）が必要です。ファイルを選択するか、テキストを貼り付けてください。",
        provider_missing: "プロバイダが見つからない: {id}",
        note_repo_override: "このリポジトリの設定（{file}）で、次の項目を上書きしています: {keys}",
        note_spec: "基準の文書: {name}（{chars} 文字、ハッシュ: {hash}）",
        agent_empty: "エージェント定義が空です",
        agent_bad_id: "エージェントID `{id}` に不正な文字が含まれています",
        agent_bad_command: "コマンド名 `{command}` に不正な文字が含まれています（英数字・ハイフン・アンダースコア・ドットのみ使用可能）",
        agent_load_failed: "エージェント設定の読み込みに失敗しました: {e}",
        agent_not_registered: "エージェント `{id}` は登録されていません",
        agent_command_missing: "コマンド `{command}` が見つかりません。インストールされているか、PATH を確認してください",
        osascript_failed: "osascript の実行に失敗しました: {e}",
        terminal_failed: "Terminal.app の起動に失敗しました: {stderr}",
        agent_launch_macos_only: "エージェントの自動起動は現在 macOS（Terminal.app）のみ対応しています",
        agent_started: "{name} を起動しました",
        updater_unavailable: "更新の仕組みを使えません: {e}",
        update_check_failed: "更新を確認できませんでした: {e}",
        no_update: "更新はありません",
        update_install_failed: "更新を入れられませんでした: {e}",
        menu_lang_failed: "メニューの言語を設定できませんでした（{e}）",
    },
    findings: FindingsTexts {
        no_findings_array: "`findings` の配列が無い",
        not_json: "JSON として読めない: {cause}",
        no_json: "応答に JSON が見つからない",
    },
    store: StoreTexts {
        write_history: "履歴に書けない: {cause}",
        write_history_range: "履歴に書けない: 作成時刻が範囲外です（{created_at}）",
        write_history_no_date: "履歴に書けない: 作成時刻（{created}）から日付を決められません",
        seq_too_big: "連番が大きすぎます",
        read_history: "履歴を読み取れません: {cause}",
        record_unreadable: "レビューの記録を読めません（{id}）: {cause}",
        review_unreadable: "レビューを読み取れません（{id}）: {cause}",
        read_history_record: "履歴の記録を読めません: {cause}",
        read_history_short: "履歴を読めません: {cause}",
        count_triage: "仕分けを数えられません: {cause}",
        delete_begin: "削除を始められません: {cause}",
        delete_table: "{table} を消せません: {cause}",
        delete_handoff_mark: "渡した記録を消せません: {cause}",
        delete_review: "履歴を消せません: {cause}",
        delete_commit: "削除を確定できません: {cause}",
    },
    db: DbTexts {
        create_dir: "保存先を作れない",
        open: "データベースを開けない",
        create_tables: "表を作れない",
        migrate_begin: "移行を始められない",
        inspect_columns: "列を調べられない",
        add_seq: "seq 列を足せない",
        add_day: "day 列を足せない",
        fill_day: "day を振れない",
        read_review_seq: "review_seq を読めない",
        drop_review_seq: "古い review_seq を削除できない",
        create_review_seq: "review_seq を作れない",
        carry_review_seq: "review_seq を引き継げない",
        migrate_commit: "移行を確定できない",
        assign_seq: "連番を振れない",
        commit_seq: "連番を確定できない",
        import_begin: "取り込みを始められない",
        import_triage: "仕分けを取り込めない",
        import_commit: "取り込みを確定できない",
        write_meta: "meta を書けない",
        newer_schema: "新しい版のアプリが作ったデータベースです（スキーマ {version} > {supported}）。このアプリを更新してください",
    },
    snapshot: SnapshotTexts {
        git_spawn: "git を起動できません: {cause}",
        not_a_repo: "git のリポジトリではありません: {repo}",
        first_commit: "最初のコミットを調べられません: {cause}",
        first_commit_git: "最初のコミットを調べられません（git: {git}）: {cause}",
        bad_base_spec: "比較元 `{spec}` は使えません（コミット・ブランチ・タグの名前を、空白なしで入れてください）",
        base_not_found: "比較元 `{spec}` が見つかりません（ここに入れられるのは、いまの履歴にある、コミット・ブランチ・タグの名前です。コミットが 1 つしかないときは、1 つ前はありません。リポジトリ全体を見たいときは、一覧の「最初から（リポジトリ全体）」を選んでください）",
        bad_rev: "コミットの指定 `{rev}` は使えません（コミットのハッシュか、HEAD などの名前を、空白なしで入れてください）",
        rev_not_found: "コミット `{rev}` が見つかりません",
        no_commits_yet: "コミットがまだありません（HEAD が無い）",
        file_not_found: "ファイルが見つかりません ({path}): {cause}",
        not_a_file: "指定されたパスはファイルではありません: {path}",
        need_doc_file: "文書ファイル（.md または .txt）を指定してください: {path}",
        read_failed: "ファイルの読み込みに失敗しました: {cause}",
        file_too_big: "ファイルサイズ（{bytes} バイト）が上限（{max} バイト）を超えています",
        git_exit: "git {cmd} が失敗しました（終了コード {code}）: {stderr}",
        frame_open_repo_at: "リポジトリを開けません（{path}）: {cause}",
        frame_open_repo: "リポジトリを開けません: {cause}",
        frame_cli_error: "エラー: {cause}",
        frame_cli_cwd: "エラー: カレントディレクトリは Git リポジトリではありません: {cause}",
        frame_cli_path: "エラー: 指定されたパス ({path}) は有効な Git リポジトリではありません: {cause}",
        frame_cli_history: "エラー: 履歴のリポジトリ ({path}) を開けません: {cause}",
        frame_cli_last_review: "エラー: 前回レビューの検証に失敗しました: {cause}",
        frame_cli_diff: "エラー: 差分の取得に失敗しました: {cause}",
    },
    repos: ReposTexts {
        file_not_found: "ファイルが見つかりません ({path}): {e}",
        need_doc_file: "文書ファイル（.md または .txt）を指定してください",
        first_commit_interrupted: "最初のコミットの確認が中断しました",
        gitdir_stderr: "{path} の .git を調べられません: {stderr}",
        gitdir_empty: "{path} の .git を調べられません: git が空の答えを返しました",
        gitdir_canon: "{path} の .git を調べられません（{abs}）: {e}",
        gitdir_spawn: "{path} の .git を調べられません: git を起動できません: {e}",
        gitdir_interrupted: "`.git` の確認が中断しました",
        read_registry: "登録を読めません: {e}",
        update_registry: "登録を更新できません: {e}",
        save_registry: "登録を保存できません: {e}",
        registry_not_found: "登録が見つかりません（すでに消えた可能性があります）",
        read_history_paths: "履歴のパスを読めません: {e}",
        path_empty: "パスが空です",
        not_changed: "{e}（何も変えていません。もう一度試してください）",
        verify_registry: "登録を確かめられません: {e}",
        duplicate_path: "同じパスの登録がすでにあるので、付け替えられません: {root}",
        repoint_history: "履歴のパスを付け替えられません: {e}",
        update_registry_path: "登録のパスを更新できません: {e}",
        commit_registry: "登録を確定できません: {e}",
        save_name: "名前を保存できません: {e}",
        restore_failed: "復元できません: {e}",
        read_position: "位置を読めません: {e}",
        reorder_failed: "並べ替えできません: {e}",
        delete_registry: "登録を消せません: {e}",
        unlink_failed: "解除できません: {e}",
        commit_delete: "削除を確定できません: {e}",
        read_import_mark: "取り込みの印を読めません: {e}",
        import_failed: "取り込めません: {e}",
        write_import_mark: "取り込みの印を書けません: {e}",
        write_first_commit: "最初のコミットを書けません: {e}",
        unverified: "登録されているか確かめられませんでした（登録していない、という意味ではありません。もう一度試してください）: {e}",
        unlinked: "このリポジトリは、解除されています。設定の「リポジトリ」で復元してください: {repo}",
        unregistered: "このリポジトリは、登録されていません。先に「リポジトリを追加」で登録してください: {repo}",
    },
    cli: CliTexts {
        report_title: "MrCodeReview レポート",
        report_repo: "リポジトリ",
        report_base: "比較範囲",
        report_changed_files: "変更ファイル数",
        report_files: "{n} ファイル",
        report_timestamp: "実施日時",
        report_summary: "総合サマリー",
        report_no_findings: "✓ **全観点で指摘はありませんでした。**",
        report_total: "**合計指摘数**: {total} 件（根拠一致: {verified} 件、根拠不一致: {unverified} 件）",
        report_recipe_ok: "指摘はありませんでした (OK)",
        report_verified: "根拠あり",
        report_verified_removed: "根拠あり（引用は削除行・文脈行。追加行ではない）",
        report_unverified: "⚠️ 根拠不一致（ハルシネーションの可能性あり）",
        report_location: "場所",
        report_quote: "引用コード",
        report_detail: "詳細",
        recipes_heading: "利用可能なレビュー観点一覧:",
        recipes_col_title: "タイトル",
        recipes_col_source: "提供元",
        recipes_src_builtin: "組み込み",
        recipes_note_opt_in: "--all に含まれない。-r で指定",
        recipes_src_repo: "リポジトリ自作",
        review_start: "レビュー開始: {n} ファイルの変更 (比較元: {base})",
        review_running: "[{i}/{n}] レビュー中: {title} ({id}) ...",
        review_done: "✅ レビュー完了: {path}",
        review_total: "合計指摘数: {total} 件（根拠一致: {verified} 件、根拠不一致: {unverified} 件）",
        review_history: "履歴保存先: {path} (GUI アプリと共有)",
        fail_on_blocked: "しきい値以上の指摘が {n} 件（--fail-on {level}）",
        fail_on_unknown_severity: "警告: 重大度が high / medium / low 以外の指摘があります（{values}）。low として数えます",
    },
};

pub static TEXTS_EN: Texts = Texts {
    lang: Lang::En,
    menu_settings: "Settings…",
    menu_update: "Check for Updates…",
    menu_services: "Services",
    menu_hide_others: "Hide Others",
    menu_show_all: "Show All",
    menu_edit: "Edit",
    menu_undo: "Undo",
    menu_redo: "Redo",
    menu_cut: "Cut",
    menu_copy: "Copy",
    menu_paste: "Paste",
    menu_select_all: "Select All",
    menu_view: "View",
    menu_fullscreen: "Toggle Full Screen",
    menu_window: "Window",
    menu_minimize: "Minimize",
    menu_zoom: "Zoom",
    menu_close_window: "Close Window",
    macos_sys_menu_map: MACOS_SYS_MENU_EN,

    builtin_recipes: BUILTIN_EN,
    output_format: OUTPUT_FORMAT_EN,
    diff_heading: "## Diff",
    recipe_title_bugs: "Latent Bugs",
    recipe_title_errors: "Error Handling",
    recipe_title_security: "Security",
    recipe_title_security_web: "Security (Web)",
    recipe_title_security_desktop: "Security (Desktop)",
    recipe_title_security_llm: "Security (LLM Apps)",
    recipe_title_security_oauth: "Security (OAuth/OIDC)",
    recipe_title_security_auth: "Security (Password Attacks)",
    recipe_title_performance: "Performance",
    recipe_title_tests: "Missing Tests",
    recipe_title_consistency: "Cross-file Inconsistencies",
    recipe_title_types: "Type Invariants & Encapsulation",
    recipe_title_comments: "Comment Accuracy",
    recipe_title_simplify: "Readability & Duplication",
    recipe_title_refactor: "Refactoring Suggestions",
    recipe_title_tf_state: "State & Addresses",
    recipe_title_tf_replace: "Replacement & Destruction",
    recipe_title_tf_repro: "Reproducibility & Versions",
    recipe_title_tf_security: "Access, Exposure & Secrets",
    recipe_title_tf_refs: "Reference Consistency",
    recipe_title_doc_core: "Core & Necessity",
    recipe_title_doc_claims: "Unsupported Claims & Numbers",
    recipe_title_doc_reality: "Reality & Currency Check",
    recipe_title_doc_steps: "Gaps in Steps, Assumptions & Decisions",
    recipe_title_builder_check: "Open Questions Before Planning",
    recipe_title_spec: "Specification Compliance",
    recipe_title_conventions: "Conventions Compliance",
    recipe_title_lint: "Linters",

    base_uncommitted: "Uncommitted changes",
    base_uncommitted_hint: "Only uncommitted changes",
    base_latest: "Latest commit",
    base_previous_alias: "Latest commit",
    base_root: "Entire repository (from start)",
    base_root_hint: "From the initial commit to current state. If large, limits may truncate.",
    base_commit_hint: "All changes from this commit forward (including this commit)",
    base_last_review: "Since the last review",

    list_sep: ", ",
    state_fix: "Fix",
    state_wait: "Wait",
    state_dismiss: "Dismiss",
    state_new: "New",
    state_reverted_new: "Reverted to New",
    state_reverted_new_lower: "reverted to New",
    fate_persists: "Persisting (re-detected in subsequent review)",
    fate_gone: "Resolved (quoted line removed from file; inferred)",
    fate_not_reraised: "Not re-detected (quoted line remains in file)",
    fate_file_missing: "File missing (possibly deleted or moved)",
    fate_unknown: "Unknown (unable to check, e.g. empty evidence)",
    result_failed: "Failed",
    result_parse_err: "Responded, but failed to parse findings",
    result_ok: "Success",
    no_record: "No record",
    unreported_lower: "unreported",
    unreported_cap: "Unreported",
    tokens_failed_exec: "No record (failed execution)",
    tokens_unreported_line: "Unreported (provider returned no values)",
    all_repos: "All",
    period_selected: "Selected reviews",
    period_all: "All time",
    sum_repo: "Repository",
    sum_period: "Period",
    sum_exported_at: "Exported At",
    sum_exported_by: "Exported by",
    sum_reviews: "Reviews",
    sum_findings: "Findings",
    sum_notice: "Notice",
    sum_tokens: "Tokens",
    report_title: "Review Report",
    md_item_header: "| Item | Details |\n| --- | --- |\n",
    no_reviews_in_period: "No reviews were recorded in this period.",
    list_section_title: "Review List",
    md_list_header: "| # | Date/Time | Angle | LLM | Range | Result | Findings | Fix | Wait | Dismiss | New | Done |",
    md_list_tokens_col: " Tokens |",
    html_list_header: "<h2>Review List</h2>\n<table class=\"rlist\"><thead><tr><th>#</th><th>Date/Time</th><th>Angle</th><th>LLM</th><th>Range</th><th>Result</th><th>Findings</th><th>Fix</th><th>Wait</th><th>Dismiss</th><th>New</th><th>Done</th>",
    label_execution: "Execution",
    label_duration: "duration",
    label_result: "Result",
    label_failure_reason: "Failure reason",
    label_parse_err_reason: "Parse error reason",
    label_range: "Range",
    base_changes_suffix: " (changes up to current working tree)",
    label_record: "Record",
    label_run_note: "Run note",
    section_changes_from_prev: "Changes from previous review",
    no_title: "(No title)",
    no_findings_detected: "No findings detected.",
    unknown_place: "(Unknown)",
    label_location: "Location",
    label_evidence: "Evidence",
    evidence_match_full: "Quotation matches diff verbatim (exact text match; does not imply correctness)",
    evidence_mismatch_full: "Quotation not found in this diff (evidence mismatch)",
    label_detail: "Detail",
    label_triage_status: "Triage status",
    done_suffix: " · Done",
    label_timeline: "Timeline",
    label_last_triaged_at: "Last triaged at",
    label_triage_memo: "Triage memo",
    label_carried_over: "Carried over",
    label_subsequent_outcome: "Subsequent outcome",
    label_agent_statement: "Agent statement",
    label_identifier: "Identifier",
    ev_found_short: "Found in diff",
    ev_not_found_short: "Not in diff",
    ev_not_in_diff_xlsx: "Not in diff",
    no_snippet: "(No snippet)",
    timeline_memo_added: "Added/updated triage memo",
    timeline_no_record: "Triaged time: No record (prior to tracking)",

    xlsx_sheet_summary: "Summary",
    xlsx_summary_headers: &[("Item", 22.0), ("Details", 100.0)],
    xlsx_sheet_reviews: "Reviews",
    xlsx_review_headers: &[
        ("#", 5.0),
        ("Date/Time", 17.0),
        ("Angle", 22.0),
        ("LLM", 24.0),
        ("Model", 20.0),
        ("Range", 30.0),
        ("Result", 18.0),
        ("Duration (s)", 12.0),
        ("Findings", 8.0),
        ("Fix", 7.0),
        ("Wait", 7.0),
        ("Dismiss", 7.0),
        ("New", 7.0),
        ("Done", 7.0),
        ("HEAD", 12.0),
        ("Diff", 14.0),
        ("Tag", 34.0),
    ],
    xlsx_review_token_headers: &[("Input Tokens", 13.0), ("Output Tokens", 13.0), ("Cache Read", 14.0), ("Cache Write", 14.0)],
    xlsx_review_notes_header: ("Notes / Failure Reason", 60.0),
    xlsx_sheet_findings: "Findings",
    xlsx_finding_headers_head: &[
        ("Review #", 9.0),
        ("Review Date/Time", 17.0),
        ("Angle", 20.0),
        ("Finding #", 9.0),
        ("File", 36.0),
        ("Line", 7.0),
        ("Severity", 9.0),
        ("Rule", 18.0),
        ("Title", 40.0),
        ("Detail", 60.0),
    ],
    xlsx_finding_quotation_header: ("Quotation", 50.0),
    xlsx_finding_headers_tail: &[
        ("Evidence", 12.0),
        ("Triage Status", 11.0),
        ("Done", 8.0),
        ("Last Triaged", 17.0),
        ("Triage Method", 14.0),
        ("Done Date/Time", 17.0),
        ("Done HEAD", 14.0),
        ("Triage Memo", 50.0),
        ("Subsequent Outcome", 50.0),
        ("Agent Statement", 50.0),
        ("Tag", 38.0),
    ],
    xlsx_done_mark: "Done",
    xlsx_source_carry: "Carried over",
    xlsx_source_manual: "Manual action",
    xlsx_sheet_history: "Triage History",
    xlsx_history_headers: &[
        ("Review #", 9.0),
        ("Review Date/Time", 17.0),
        ("Angle", 20.0),
        ("Finding #", 9.0),
        ("Title", 40.0),
        ("Date/Time", 17.0),
        ("Status", 11.0),
        ("Method", 16.0),
        ("HEAD at time", 16.0),
    ],
    spec_folder: SpecFolderTexts {
        read_store: "Cannot read the design folder settings ({path}): {cause}",
        bad_store: "The design folder settings {path} are invalid: {cause}",
        mkdir_data: "Cannot create the data folder ({path}): {cause}",
        serialize_store: "Cannot write out the design folder settings: {cause}",
        write_store: "Cannot write the design folder settings ({path}): {cause}",
        replace_store: "Cannot replace the design folder settings ({path}): {cause}",
        canon: "Cannot check the design folder ({path}): {cause}",
        not_directory: "The design folder is not a folder ({path})",
        too_many: "You can register up to {max} design folders (this limit cannot be changed). Remove one first, then add this one",
        lock: "Cannot lock the design folder settings ({path}): {cause}",
    },
    hook_err: HookErrTexts {
        read_config: "Cannot read the hook settings ({path}): {cause}",
        bad_config: "The hook settings {path} are invalid: {cause}",
        mkdir_data: "Cannot create the data folder ({path}): {cause}",
        serialize_config: "Cannot serialize the hook settings: {cause}",
        write_config: "Cannot write the hook settings ({path}): {cause}",
        replace_config: "Cannot replace the hook settings ({path}): {cause}",
        no_recipes: "No aspects are selected",
        bad_recipe_name: "The aspect name `{name}` cannot be used (only letters, digits, hyphens and underscores; up to {max} characters)",
        bad_spec_path: "The design document path is invalid (empty, too long or containing a line break)",
        spec_colon: "`:` cannot be used in a design document path (specifying a section is not supported yet)",
        too_many_specs: "Too many design documents ({n}). The limit is {max} and cannot be changed",
        spec_ext: "Only .md or .txt files can be specified as design documents",
        spec_not_file: "The design document is not a file: {path}",
        recipe_not_found: "The aspect `{id}` was not found",
        recipe_needs_spec: "The aspect `{id}` needs a design document. Specify the path of a design document in the repository (for example docs/spec.md)",
        git_spawn: "Cannot start git: {cause}",
        git_failed: "git {args}: {stderr}",
        canon_repo: "Cannot normalize the repository path ({top}): {cause}",
        canon_git: "Cannot normalize the location of .git: {cause}",
        canon_hooks: "Cannot normalize the hooks folder: {cause}",
        outside_git: "The hooks folder is outside .git ({path}). Under a tool that uses core.hooksPath (such as husky), it is not written automatically",
        cli_newline: "The path of mrcr contains a line break. It cannot be written into the hook",
        mkdir_hooks: "Cannot create the hooks folder ({path}): {cause}",
        read_hook: "Cannot read the existing hook ({path}): {cause}",
        not_shell: "The existing {file} does not look like a shell script (first line: `{first}`). It is not written, so as not to break it",
        write_hook: "Cannot write the hook ({path}): {cause}",
        perm_read: "Cannot read the permissions of the hook: {cause}",
        perm_set: "Cannot make the hook executable: {cause}",
        remove_hook: "Cannot remove the hook ({path}): {cause}",
        cli_not_found: "mrcr (the CLI) was not found. Install it and turn the hook ON again (for example brew install mr-tabata/tap/mrcr, or npm i -g @mr-tabata/mrcr). An mrcr started with npx cannot be used for the hook, because its executable is in a temporary cache and will be removed later",
        brief_dir: "Cannot check the hooks folder: {cause}",
        brief_read: "Cannot read the hook file: {cause}",
        rollback: "{save} (the installed hook could not be removed: {rollback}. Remove the `mrcr hook` section of `.git/hooks/post-commit` by hand)",
        log_mkdir: "Cannot create the data folder: {cause}",
        log_serialize: "Cannot serialize the log: {cause}",
        log_open: "Cannot open the log ({path}): {cause}",
        log_write: "Cannot write the log: {cause}",
    },
    conv: ConventionsTexts {
        skip_stat: "cannot be checked ({cause})",
        skip_symlink: "is a symbolic link, so it is not read",
        skip_not_file: "is not a file, so it is not read",
        skip_empty: "is empty, so it is not read",
        skip_read: "cannot be read ({cause})",
        describe: "{name} ({n} characters)",
        note: "The convention file {name} {why}",
        names_sep: ", ",
        unavailable: "The repository root has no readable convention file ({files})",
        unavailable_with: "{base} ({skipped})",
        unavailable_sep: "; ",
    },
    trust: TrustTexts {
        read_store: "Cannot read the trust record ({path}): {cause}. Check the permissions of this file",
        bad_store: "The trust record {path} is invalid: {cause}. If you cannot fix it, delete the file or rename it (it will be recreated, but every repository will have to be approved again)",
        mkdir: "Cannot create the data folder ({path}): {cause}",
        serialize: "Cannot serialize the trust record: {cause}",
        write: "Cannot write the trust record ({path}): {cause}",
        replace: "Cannot replace the trust record ({path}): {cause}",
        how: "To approve it, run `mrcr trust` or approve it in the Mac app",
        conv_never: "The convention files ({names}) have not been approved yet, so they are not sent. {how}",
        conv_changed: "The convention files ({names}) changed after they were approved, so the approval was revoked. They are not sent. {how}",
        conv_unreadable: "The convention files ({names}) are not sent because the trust record cannot be read: {cause}",
        what_recipes: "The aspects of this repository ({n} in {dir}/)",
        what_instructions: "The per-path instructions of this repository ({n} in {dir}/)",
        what_both: "The aspects ({r}) and per-path instructions ({i}) of this repository",
        never: "{what} have not been approved yet, so they were not used (an aspect with the same id as a built-in one uses the built-in; aspects that exist only in the repository are skipped). {how}",
        changed: "{what} changed after they were approved, so the approval was revoked. They were not used. {how}",
        unreadable: "{what} were not used because the trust record cannot be read: {cause}",
    },
    tcmd: TrustCmdTexts {
        changed_since: "The content changed after it was approved.",
        not_yet: "It has not been approved yet.",
        ask_header: "This repository has files that become review instructions ({why}):",
        ask_warn: "Their contents go into the prompt sent to the LLM. Use them only if you trust them (if you do not, the review uses only the built-in aspects).",
        ask_prompt: "Use them? [y/N] ",
        ask_conv_header: "The aspect conventions sends the repository's convention files to the LLM in full ({why}):",
        ask_conv_warn: "Use them only if you trust them (if you do not, this aspect is not run).",
        ask_conv_prompt: "Send them? [y/N] ",
        record_failed: "Error: could not record the approval: {e}",
        record_conv_failed: "Error: could not record the approval of the convention files: {e}",
        hook_background: "The hook runs in the background, so until the approval is done it uses only the built-in aspects (what was not used is recorded in hooks.log).",
        hook_conv_blocked: "Note: {why} (in the hook, the aspect conventions does not run until it is approved. What was not used is recorded in hooks.log)",
        revoked: "Approval revoked: {key}",
        no_record: "There is no approval record: {key}",
        conv_status: "Convention files (sent by the aspect conventions): {state}",
        nothing: "There are no files to approve (no .md in .mrcodereview/recipes/ or .mrcodereview/instructions/, and no convention files (CLAUDE.md, AGENTS.md)): {key}",
        approved: "Already approved (the content is the same as when it was approved): {key}",
        conv_item: "  - {d} (convention file)",
        no_tty: "Error: this is not a terminal, so I cannot ask. After checking the content, run `mrcr trust --yes`. Targets:",
        yes_confirm: "Because of --yes, approving. Targets:",
        yes_confirm_conv: "Because of --yes, approving the convention files. Targets:",
        declined: "Some items were declined (their approval was not recorded)",
        done: "Approved: {key}",
    },
    provider: ProviderTexts {
        core_key_missing: "The Anthropic API key is not set.",
        model_note: "Model: {model}",
        core_request_failed: "API request failed: {e}",
        core_read_failed: "Failed to read the response: {e}",
        core_json_failed: "Failed to parse the API response JSON: {e}",
        core_api_error: "API error",
        core_no_text: "No text was found in the response",
        key_unset: "The Anthropic API key is not set. Save the key under \"LLM provider\" in the settings",
        hint_401: " (the key is wrong or invalid)",
        hint_403: " (this key has no permission to use it)",
        hint_404: " (check the model name in the settings)",
        hint_429: " (the usage limit was reached or the service is busy. Wait a moment or check your plan)",
        hint_529: " (the API is busy. Wait a moment and try again)",
        api_error_http: "Anthropic API error (HTTP {code}){hint}: {msg}",
        bad_response: "Could not read the API response: {e}",
        api_error: "Anthropic API error: {msg}",
        truncated: "The response was cut off at the maximum output tokens ({max}). Raise \"Maximum output tokens\" in the settings and run it again",
        stopped_early: "The response ended midway (stop_reason: {reason}). The result may be incomplete, so it is not used. Run it again",
        no_body: "The API response had no body",
        model_unknown: "{model} (no model name in the response)",
        label: "Anthropic API (your own key)",
        note: "Calls Anthropic's API directly with your own API key (BYOK). Model: {model}. What is sent is the full prompt shown in the \"Sent content\" tab (the aspect text, the diff and related code), and it goes to api.anthropic.com. The key is stored only in the macOS keychain and is not left in the history, logs or records. Tokens are recorded as the measured values the API returns.",
        body_unreadable: " (the body of the error could not be read: {why})",
        connect_failed: "Could not connect to the API (check the {secs} second timeout and the network): {t}",
        mock_label: "Mock (fake responses, nothing is sent out)",
        mock_note: "For testing the screen. Returns one finding that quotes the first added line of the diff and one that quotes a line that is not in the diff (a sample of an evidence mismatch). When reference documents (design documents) are given, it also returns one finding per document that quotes the document's first line, and one finding whose quote is in none of the documents. Tokens are fake values derived from the character count.",
    },
    spec: SpecTexts {
        empty: "The reference document is empty",
        too_long: "The reference document ({n} characters) exceeds the limit ({max} characters). Narrow it down to a section (heading) or remove unneeded text.",
        not_relative: "Specify a path relative to the repository",
        parent_dir: "A path that points outside the repository (..) cannot be specified",
        resolve_repo: "Cannot resolve the repository path: {cause}",
        file_not_found: "The specified file was not found: {cause}",
        symlink_outside: "A symbolic link to outside the repository cannot be specified",
        heading_not_found: "The specified heading \"{title}\" was not found",
        bad_ext: "Reference documents support only .md or .txt",
        read_failed: "Cannot read the reference document: {path}: {cause}",
        too_many: "Too many reference documents ({n}). The limit is {max} and cannot be changed. Narrow them down to what you need.",
        total_too_long: "The total number of characters in the reference documents ({total}) exceeds the limit ({max}) ({breakdown}). Narrow them down to sections (headings) or use fewer documents.",
        breakdown_item: "{name}: {n} characters",
        breakdown_sep: ", ",
        stdin_once: "Standard input (--spec -) can be used only once",
        stdin_read: "Failed to read from standard input: {cause}",
        stdin_name: "Requirements from standard input ({count} characters)",
        hint_app: "You can change the limit in Settings → Diff & Context → Max design document size.",
        hint_cli: "This limit cannot be changed for the CLI and Git hooks.",
        folder_not_relative: "Specify a path relative to the design folder",
        folder_parent_dir: "A path that points outside the design folder (..) cannot be specified",
        resolve_folder: "Cannot read the design folder: {cause}",
        folder_symlink_outside: "A symbolic link to outside the design folder cannot be specified",
        folder_linked_dir: "A path through a symbolic link to a folder cannot be specified",
        folder_picked_outside: "The file is not inside any registered design folder: {path}",
        ext_not_absolute: "Specify design-folder documents by absolute path: {path}",
        folder_not_set: "No design folder is set (register up to 3 in the app: Settings → Repositories)",
        ext_spec_failed: "Cannot read --ext-spec #{n} ({arg}): {cause}",
    },
    keychain: KeychainTexts {
        empty: "The key is empty",
        bad_length: "The key length is wrong (20 to 400 characters). Check that the paste was not cut off",
        bad_chars: "The key contains characters that cannot be used (spaces, line breaks, non-ASCII characters, etc.)",
        bad_quote: "The key contains characters that cannot be used (quotes, backslashes)",
        no_security: "Cannot use the keychain (cannot start security: {cause})",
        bad_item: "The keychain item name contains characters that cannot be used",
        bad_key_chars: "The key contains characters that cannot be used (spaces, quotes, backslashes, line breaks, etc.)",
        save_failed: "Could not save to the keychain: {stderr}",
        readback_failed: "Could not save to the keychain (the key that should have been saved could not be read back)",
        no_stdin: "Cannot use the keychain (cannot open standard input)",
        stdin_write: "Could not save to the keychain (cannot write to standard input: {cause})",
        save_io: "Could not save to the keychain: {cause}",
        read_failed: "Could not read from the keychain: {stderr}",
        delete_failed: "Could not delete from the keychain: {stderr}",
        unsupported: "Storing the API key is currently supported only in the macOS keychain",
    },
    repodata: RepoDataTexts {
        read_history: "Cannot read the history: {cause}",
        count: "Cannot count the records: {cause}",
        begin_delete: "Cannot start the deletion: {cause}",
        commit_delete: "Cannot commit the deletion: {cause}",
        delete_table: "Cannot delete from {table}: {cause}",
        delete_history: "Cannot delete the history: {cause}",
    },
    byok: ByokTexts {
        model_len: "The model name must be 1 to 100 characters",
        model_chars: "The model name contains characters that cannot be used (spaces, non-ASCII characters, symbols, etc.). Only letters, digits and - . _ : are allowed",
        tokens_range: "The maximum output tokens must be in the range {lo} to {hi} (default: {default})",
        read_file: "Cannot read {path}: {cause}",
        bad_file: "{path} is invalid: {cause}",
        in_file: "{path}: {inner}",
        mkdir: "Cannot create the destination: {cause}",
        serialize: "{cause}",
        write: "Cannot write: {cause}",
        replace: "Cannot save: {cause}",
    },
    notes: NotesTexts {
        no_such: "There is no finding #{index} ({n} findings)",
        memo_too_long: "The memo is too long (up to {max} characters, which cannot be changed; it is {n} now)",
        only_fix: "Only findings marked \"Fix\" can be marked as done (first set the triage to \"Fix\")",
        write_memo: "Cannot write the memo: {cause}",
        write_done: "Cannot write the done mark: {cause}",
    },
    related: RelatedTexts {
        no_names: "Related code: no names to look up were found in the diff",
        search_failed: "Related code: could not search for \"{name}\" ({e})",
        partial: "Related code: \"{name}\" has {total} usages, but only {shown} were sent because of the size limit",
        version_unread: "Related code: the version of {file} in the diff could not be read, so the users of definitions changed only inside were not looked up ({e})",
        version_mismatch: "the content differs from the diff",
        version_timeout: "git cat-file did not finish in {secs} seconds",
        not_looked_up: "Related code: {n} of the names whose definition changed were not looked up, because of the limit on names ({max}): {names}",
        unreadable: "Related code: files using \"{name}\" could not be read, so only the lines using it are included, without context: {files}",
        budget: "Related code: the total limit ({max} bytes) was reached, so the remaining usages were not sent",
        none_found: "Related code: no usages outside the diff were found",
        git_spawn: "Cannot start git: {e}",
        grep_timeout: "git grep did not finish in {secs} seconds",
    },
    instr: InstructionsTexts {
        symlink: "The instruction `{id}` was not used (it is a symbolic link; the link target is not read. Make it a regular file)",
        no_marker: "The instruction `{id}` was not used (it has no `<!-- paths: ... -->` marker at the top; it is not applied to everything)",
        no_globs: "The instruction `{id}` was not used (the marker has no glob)",
        empty: "The instruction `{id}` was not used (the body is empty)",
        too_long: "The instruction `{id}` was not used (the body is {len} characters, over the limit of {max}, which cannot be changed; it is not truncated)",
        unsupported_glob: "The glob `{glob}` of the instruction `{id}` uses unsupported syntax ({syntax}, `[abc]`, a leading `!`, an invalid `**`). It is matched literally, so it matches nothing. To specify several, list the globs separated by commas",
    },
    datadir: DatadirTexts {
        both: "The data folder exists in two places. They are not merged, and only the new one ({new}) is used. The history and triage in the old folder ({old}) will not be shown (they have not been deleted).",
        legacy_link: "The old data folder ({old}) is a link, so it was not moved and is used as it is. The new folder ({new}) also has contents, but they will not be shown (they have not been deleted).",
        moved_no_link: "The data folder was moved to the new location ({new}). However, a link to the new folder could not be left at the old name ({old}) ({why}). If you start an older mrcr or MrkCodeReview 1.x, empty data will be created at the old name and your history will be split into two places.",
        move_failed: "The data folder could not be moved to the new location ({new}) ({e}). The old folder ({old}) will keep being used. It may differ from the data seen by `mrcr` (the command) on this Mac. The move is retried at every start.",
        no_base: "Warning: the base for the data folder (such as HOME) could not be determined, so a temporary folder ({dir}) is used. History and triage will be lost on restart or cleanup. To keep them, set the folder with MRCR_DATA_DIR.",
        lock_unsupported: "The data folder will not be moved: the lock could not be tried ({why}). The current folder is used as it is.",
    },
    exclude: ExcludeTexts {
        lockfile: "Lockfile",
        binary: "Binary file",
        newline_name: "File name contains a newline",
        unreadable: "Could not read ({cause})",
        symlink: "Symbolic link (not followed)",
        empty: "Empty file",
        file_too_big: "Over the per-file limit ({bytes} bytes > {max})",
        total_too_big: "Over the total limit ({max} bytes)",
        hint_file_app: " (change it in Settings: Max file size in diff)",
        hint_total_app: " (change it in Settings: Max total diff size)",
        untracked_more_path: "(other untracked: {n})",
        untracked_more_reason: "Too many untracked files (only the first {n} were included)",
    },
    misc: MiscTexts {
        total: "Total",
        linter: "Linter (no LLM)",
        unknown_model: "Unknown model",
        no_spec: "No design document (reference document) was specified. Select a file or paste the requirements text.",
        lock_unsupported: "Could not prevent simultaneous launches ({reason}). Do not open MrCodeReview more than once at the same time.",
        already_title: "Already running",
        already_message: "Another MrCodeReview is running. Use that one, or quit it before opening this one.",
        unsupported_shell: "Unsupported shell: {other} (supported: bash, zsh, fish, powershell, elvish)",
        xlsx_cut: "… (cut here because it is too long)",
        xlsx_fail: "Cannot create the Excel file: {e}",
        report_entry: "Cannot read the record of review {id}: {e}",
        report_halted: "Could not read the records the report is built from. The output was stopped ({cause})",
    },
    agent_report: AgentReportTexts {
        save: "Cannot save the report: {e}",
        read: "Cannot read the agent reports: {e}",
        consent_read: "Cannot read the permission mark: {e}",
        consent_write: "Cannot write the permission mark: {e}",
        consent_clear: "Cannot remove the permission mark: {e}",
        no_source: "Cannot open the conversation log locations (Claude Code: {cp}: {c} / agy: {ap}: {a} / Copilot CLI: {pp}: {p})",
    },
    hook: HookTexts {
        st_repo: "Repository: {repo}",
        st_setting: "Setting: {state} (aspects: {recipes})",
        st_spec: "Design document: {sp}",
        st_ext_spec: "Design document (design folder): {sp}",
        st_hook: "Hook: {state}",
        hook_in: "installed",
        hook_out: "not installed",
        st_cli_hook: "mrcr the hook calls: {h}",
        st_cli_found: "mrcr found now: {c} (run `mrcr hook disable` and then `mrcr hook enable` to switch to it)",
        st_cli_on: "If you turn it ON, the hook will call this mrcr: {c}",
        st_cli_none: "mrcr: not found (install it first to turn the hook ON)",
        st_target_missing: "Note: the mrcr the hook calls was not found (it may have been removed by an update or a deletion). Reinstall mrcr, then run `mrcr hook enable` again",
        st_last: "Latest run: {message} (exit code {code}). See `mrcr hook log` for the progress",
        st_last_none: "Latest run: none yet",
        st_unreadable: "Note: the run log has {n} unreadable lines (including those of other repositories)",
        secs: "{n} s",
        state_running: "running",
        state_done: "done",
        state_failed: "failed",
        state_aborted: "aborted (no end was recorded)",
        log_unreadable_warn: "Warning: the run log has {n} unreadable lines (including those of other repositories)",
        log_none: "Nothing has run yet ({key})",
        commit_with: "Commit {c} \"{s}\"",
        commit_only: "Commit {c}",
        commit_unknown: "(no commit recorded)",
        findings_n: "{n} findings",
        item_sep: ", ",
        step_failed: "failed",
        step_running: "running…",
        reason_last: "{l} / last line: {last}",
        reason_unknown_code: "The reason is unknown (nothing was written to the standard error; exit code {c})",
        reason_unknown_signal: "The reason is unknown (it ended with a signal)",
        result_unreadable: "The review result could not be read",
        sum_all_failed: "The review failed: {first}",
        sum_some_failed: "Some aspects failed ({failed}/{total}): {first}. {findings} findings",
        sum_findings: "Review finished ({n} findings)",
        sum_clean: "Review finished (no findings)",
        warn_log: "Warning: could not write the run log: {e}",
        unsupported_hook: "Error: unsupported hook: {name} (supported: {list})",
        no_repo: "Could not identify the repository: {e}",
        hook_off: "The hook is OFF for this repository (or there is no setting). Doing nothing",
        no_exe: "Could not identify my own executable: {e}",
        no_head: "Could not identify the commit (there is no HEAD)",
        skipped_rebase: "Not reviewed: this commit was made in the middle of a rebase",
        start: "Reviewing commit {short} \"{subject}\" with {total} aspects",
        step_start: "[{i}/{t}] running {recipe}…",
        spawn_failed: "Could not start the review: {e}",
        step_ok_say: "[{i}/{t}] {recipe}: {count} findings ({secs})",
        step_fail_say: "[{i}/{t}] {recipe}: failed ({secs}) {e}",
        lost_notes: " ({n} reasons for not using the repository's aspects or instructions could not be written to hooks.log)",
        end_say: "{message} ({secs})",
    },
    run: RunTexts {
        err_plain: "Error: {e}",
        ai_check: "Checking with AI (this calls an external LLM ({model}) and costs money. What is sent is the body of the aspect files)",
        recipe_unknown: "Error: the aspect \"{id}\" was not found. Available aspects: {known}",
        path_not_found: "Error: the given path ({path}) was not found.",
        history_search_failed: "Error: failed to search the history: {cause}",
        multiple_matches: "Error: several repositories in the history match the name '{name}':\n",
        guidance_path: "Hint: specify it explicitly with a path (-C <absolute path>).",
        repo_not_found: "Error: the repository '{path}' was not found, and it is not in the review history either.\nHint: for a repository you are reviewing for the first time, give a path (for example -C /path/to/repo).",
        base_file: "File given directly",
        utf8: "Error: the repository path is not valid UTF-8",
        target_repo: "Target repository: {name} ({path})",
        no_prev: "No previous review in the history → using the uncommitted diff",
        label_no_prev: "Uncommitted diff (no previous review in the history)",
        since_last: "Using the diff since the previous review ({short})",
        label_since_last: "Since the previous review ({short})",
        last_base_missing: "Error: the base commit of the previous review ({short}) is not in the current branch history (possibly because of a rebase or a branch switch).",
        guidance_range: "Hint: run it with an explicit diff range (for example mrcr review -b main)",
        history_read_failed: "Error: failed to read the history: {cause}",
        label_last_commit: "Latest commit",
        label_commit: "Commit {rev}",
        no_diff_println: "There was no diff (range: {label})",
        no_files: "No files have changed (0 diffs). The review was skipped.",
        diff_summary: "Diff: {files} files changed, +{added}, -{removed} (range: {label})",
        huge_diff: "Warning: the diff is huge ({lines} lines in total). LLM token use and run time may become large.",
        notice: "Note: {n}",
        file_all: "Error: with a file given directly (.md / .txt), all aspects (--all) cannot be specified. Only the document review aspects ({list}) can be used.",
        file_recipes: "Error: with a file given directly (.md / .txt), only the document review aspects ({list}) can be specified. '{id}' cannot be specified.",
        untrusted_skip: "Warning: the aspect '{id}' belongs to this repository and has not been approved, so it was skipped (you can approve it with `mrcr trust`).",
        recipe_not_found: "Error: the aspect '{id}' was not found. Check the list with `mrcr recipes`.",
        conventions_skipped: "Warning: the aspect '{id}' was not run: {why}",
        err_recipe: "Error (aspect: {id}): {e}",
        no_recipes: "Error: no aspects to run were specified.",
        uncovered: "Warning: of this run's aspects, [{list}] were not run last time, so the diff may not include changes before the previous commit.",
        spec_both: "Error: --spec / --ext-spec and --spec-text cannot be specified together. Use only one of them.",
        pasted: "Pasted requirements ({count} characters)",
        need_spec: "Error (aspect: {id}): this aspect needs a design document (a reference document). Specify --spec <PATH>, --ext-spec <PATH> or --spec-text <TEXT>.",
        llm_failed: "Error (aspect: {id}): the LLM call failed: {e}",
        model_note: "Model: {model}",
        save_failed: "Warning: failed to save the history to SQLite: {cause}",
        parse_failed: "Error (aspect: {id}): the findings could not be read from the LLM's reply: {e}",
        mkdir_failed: "Error: failed to create the output directory: {e}",
        gitignore_comment: "# Code review output. Do not commit\n*\n",
        report_failed: "Error: failed to write the report ({path}): {e}",
    },
    app: AppTexts {
        review_not_found: "Review not found: {id}",
        review_not_found_long: "Review {id} was not found",
        recipe_file_bad_name: "The aspect file name is not valid: {file}",
        recipe_dir_open: "Cannot open the aspects folder ({dir}): {e}",
        recipe_file_missing: "The aspect file was not found ({file}): {e}",
        recipe_file_outside: "Files outside the aspects folder cannot be opened: {file}",
        open_failed: "Could not open it: {e}",
        open_failed_code: "Could not open it (exit code {code} from {program})",
        os_unsupported: "This OS is not supported yet",
        usage_unreadable: "Could not read the records behind the token usage ({cause})",
        save_path_absolute: "Specify the destination as an absolute path: {path}",
        save_ext: "The destination's extension must be .{ext}: {path}",
        save_is_dir: "The destination is a folder: {path}",
        save_dir_missing: "The destination folder was not found: {path}",
        unknown_format: "Unknown format: {other} (md or xlsx)",
        write_failed: "Cannot write: {path}: {e}",
        print_failed: "Cannot open the print dialog: {e}",
        file_changed: "The file has changed since it was shown. Please check the contents again",
        conventions_changed: "The conventions file has changed since it was shown. Please check the contents again",
        spec_ext: "Only .md or .txt files are supported as reference documents",
        spec_folder_dialog: "Choose the design folder",
        spec_folder_files_dialog: "Choose design documents from the design folder",
        spec_folder_files_filter: "Design documents (.md / .markdown / .txt)",
        file_read_failed: "Cannot read the file: {path}: {e}",
        spec_path_missing: "The reference file path is missing",
        spec_read_failed: "Cannot read the reference document: {path}: {e}",
        paste_empty: "The pasted reference document is empty",
        spec_kind_unknown: "Unknown reference document kind: {other}",
        paste_one_only: "Only one pasted reference document is allowed",
        tool_recipe_unrunnable: "{title} is an aspect that does not use an LLM, but this version has nothing that can run it",
        file_mode_recipes: "With a file given directly (.md / .txt), only the document review aspects ({list}) can run. '{id}' cannot be specified.",
        bad_language: "Invalid language setting: {code} (one of {list})",
        recipe_untrusted: "The aspect \"{id}\" belongs to this repository and has not been approved for use, so it cannot run. Approve it with \"Use this repository's files for reviews\" on the Git hook tab in Settings",
        recipe_not_found: "Aspect not found: {id}",
        no_diff: "There is no diff to send (no changes from HEAD, or everything is excluded)",
        conventions_in_file_mode: "The conventions aspect cannot run with a file given directly (.md / .txt)",
        recipe_cannot_run: "The aspect \"{id}\" cannot run: {why}",
        need_spec: "This aspect needs a reference document (design or specification). Choose a file or paste the text.",
        provider_missing: "Provider not found: {id}",
        note_repo_override: "These items are overridden by this repository's settings ({file}): {keys}",
        note_spec: "Reference document: {name} ({chars} characters, hash: {hash})",
        agent_empty: "The agent definition is empty",
        agent_bad_id: "The agent ID `{id}` contains invalid characters",
        agent_bad_command: "The command name `{command}` contains invalid characters (only letters, digits, hyphens, underscores and dots are allowed)",
        agent_load_failed: "Failed to load the agent settings: {e}",
        agent_not_registered: "The agent `{id}` is not registered",
        agent_command_missing: "The command `{command}` was not found. Check that it is installed and on your PATH",
        osascript_failed: "Failed to run osascript: {e}",
        terminal_failed: "Failed to start Terminal.app: {stderr}",
        agent_launch_macos_only: "Starting an agent automatically is currently supported only on macOS (Terminal.app)",
        agent_started: "Started {name}",
        updater_unavailable: "The updater is not available: {e}",
        update_check_failed: "Could not check for updates: {e}",
        no_update: "No update is available",
        update_install_failed: "Could not install the update: {e}",
        menu_lang_failed: "Could not set the menu language ({e})",
    },
    findings: FindingsTexts {
        no_findings_array: "The `findings` array is missing",
        not_json: "Cannot read it as JSON: {cause}",
        no_json: "No JSON was found in the response",
    },
    store: StoreTexts {
        write_history: "Cannot write to the history: {cause}",
        write_history_range: "Cannot write to the history: the creation time is out of range ({created_at})",
        write_history_no_date: "Cannot write to the history: the date cannot be worked out from the creation time ({created})",
        seq_too_big: "The sequence number is too large",
        read_history: "Cannot read the history: {cause}",
        record_unreadable: "Cannot read the review record ({id}): {cause}",
        review_unreadable: "Cannot read the review ({id}): {cause}",
        read_history_record: "Cannot read a history record: {cause}",
        read_history_short: "Cannot read the history: {cause}",
        count_triage: "Cannot count the triage states: {cause}",
        delete_begin: "Cannot start the deletion: {cause}",
        delete_table: "Cannot delete from {table}: {cause}",
        delete_handoff_mark: "Cannot delete the handoff record: {cause}",
        delete_review: "Cannot delete the history: {cause}",
        delete_commit: "Cannot commit the deletion: {cause}",
    },
    db: DbTexts {
        create_dir: "Cannot create the data folder",
        open: "Cannot open the database",
        create_tables: "Cannot create the tables",
        migrate_begin: "Cannot start the migration",
        inspect_columns: "Cannot inspect the columns",
        add_seq: "Cannot add the seq column",
        add_day: "Cannot add the day column",
        fill_day: "Cannot fill in day",
        read_review_seq: "Cannot read review_seq",
        drop_review_seq: "Cannot drop the old review_seq",
        create_review_seq: "Cannot create review_seq",
        carry_review_seq: "Cannot carry over review_seq",
        migrate_commit: "Cannot commit the migration",
        assign_seq: "Cannot assign sequence numbers",
        commit_seq: "Cannot commit sequence numbers",
        import_begin: "Cannot start the import",
        import_triage: "Cannot import the triage states",
        import_commit: "Cannot commit the import",
        write_meta: "Cannot write meta",
        newer_schema: "This database was created by a newer version of the app (schema {version} > {supported}). Please update this app",
    },
    snapshot: SnapshotTexts {
        git_spawn: "Cannot start git: {cause}",
        not_a_repo: "Not a git repository: {repo}",
        first_commit: "Cannot determine the first commit: {cause}",
        first_commit_git: "Cannot determine the first commit (git: {git}): {cause}",
        bad_base_spec: "The base `{spec}` cannot be used (enter a commit, branch or tag name, with no spaces)",
        base_not_found: "The base `{spec}` was not found (enter a commit, branch or tag name that exists in the current history. With only one commit, there is no previous one. To see the whole repository, choose \"From the start (whole repository)\" in the list)",
        bad_rev: "The commit `{rev}` cannot be used (enter a commit hash or a name such as HEAD, with no spaces)",
        rev_not_found: "Commit `{rev}` was not found",
        no_commits_yet: "There are no commits yet (no HEAD)",
        file_not_found: "File not found ({path}): {cause}",
        not_a_file: "The given path is not a file: {path}",
        need_doc_file: "Specify a document file (.md or .txt): {path}",
        read_failed: "Failed to read the file: {cause}",
        file_too_big: "The file size ({bytes} bytes) exceeds the limit ({max} bytes)",
        git_exit: "git {cmd} failed (exit code {code}): {stderr}",
        frame_open_repo_at: "Cannot open the repository ({path}): {cause}",
        frame_open_repo: "Cannot open the repository: {cause}",
        frame_cli_error: "Error: {cause}",
        frame_cli_cwd: "Error: the current directory is not a Git repository: {cause}",
        frame_cli_path: "Error: the given path ({path}) is not a valid Git repository: {cause}",
        frame_cli_history: "Error: cannot open the repository from the history ({path}): {cause}",
        frame_cli_last_review: "Error: failed to verify the previous review: {cause}",
        frame_cli_diff: "Error: failed to get the diff: {cause}",
    },
    repos: ReposTexts {
        file_not_found: "File not found ({path}): {e}",
        need_doc_file: "Specify a document file (.md or .txt)",
        first_commit_interrupted: "Checking the first commit was interrupted",
        gitdir_stderr: "Cannot inspect the .git of {path}: {stderr}",
        gitdir_empty: "Cannot inspect the .git of {path}: git returned an empty answer",
        gitdir_canon: "Cannot inspect the .git of {path} ({abs}): {e}",
        gitdir_spawn: "Cannot inspect the .git of {path}: cannot start git: {e}",
        gitdir_interrupted: "Checking `.git` was interrupted",
        read_registry: "Cannot read the registry: {e}",
        update_registry: "Cannot update the registry: {e}",
        save_registry: "Cannot save the registry: {e}",
        registry_not_found: "Registry entry not found (it may have been removed already)",
        read_history_paths: "Cannot read the history paths: {e}",
        path_empty: "The path is empty",
        not_changed: "{e} (nothing was changed; please try again)",
        verify_registry: "Cannot verify the registry: {e}",
        duplicate_path: "An entry with the same path already exists, so it cannot be moved: {root}",
        repoint_history: "Cannot repoint the history paths: {e}",
        update_registry_path: "Cannot update the registry path: {e}",
        commit_registry: "Cannot commit the registry change: {e}",
        save_name: "Cannot save the name: {e}",
        restore_failed: "Cannot restore: {e}",
        read_position: "Cannot read the position: {e}",
        reorder_failed: "Cannot reorder: {e}",
        delete_registry: "Cannot delete the registry entry: {e}",
        unlink_failed: "Cannot unlink: {e}",
        commit_delete: "Cannot commit the deletion: {e}",
        read_import_mark: "Cannot read the import mark: {e}",
        import_failed: "Cannot import: {e}",
        write_import_mark: "Cannot write the import mark: {e}",
        write_first_commit: "Cannot write the first commit: {e}",
        unverified: "Could not verify whether it is registered (this does not mean it is not registered; please try again): {e}",
        unlinked: "This repository has been unlinked. Restore it under Settings > Repositories: {repo}",
        unregistered: "This repository is not registered. Register it first with \"Add repository\": {repo}",
    },
    cli: CliTexts {
        report_title: "MrCodeReview Report",
        report_repo: "Repository",
        report_base: "Compared against",
        report_changed_files: "Changed files",
        report_files: "{n} file(s)",
        report_timestamp: "Run at (Unix time)",
        report_summary: "Summary",
        report_no_findings: "✓ **No findings in any aspect.**",
        report_total: "**Total findings**: {total} ({verified} verified, {unverified} unverified)",
        report_recipe_ok: "No findings (OK)",
        report_verified: "Verified",
        report_verified_removed: "Verified (quote is on a removed or context line, not an added line)",
        report_unverified: "⚠️ Unverified evidence (possible hallucination)",
        report_location: "Location",
        report_quote: "Quoted code",
        report_detail: "Details",
        recipes_heading: "Available review aspects:",
        recipes_col_title: "Title",
        recipes_col_source: "Source",
        recipes_src_builtin: "built-in",
        recipes_note_opt_in: "not in --all; select with -r",
        recipes_src_repo: "repository",
        review_start: "Review started: {n} file(s) changed (base: {base})",
        review_running: "[{i}/{n}] Reviewing: {title} ({id}) ...",
        review_done: "✅ Review complete: {path}",
        review_total: "Total findings: {total} ({verified} verified, {unverified} unverified)",
        review_history: "History saved to: {path} (shared with the GUI app)",
        fail_on_blocked: "{n} finding(s) at or above the threshold (--fail-on {level})",
        fail_on_unknown_severity: "Warning: findings with a severity other than high / medium / low ({values}); counted as low",
    },
};

#[cfg(test)]
mod builtin_recipe_tests {
    use super::*;
    use crate::recipe;

    #[test]
    fn both_languages_ship_the_same_builtin_ids_and_titles_map_across_languages() {
        let ja = recipe::list_with_lang(None, "ja");
        let en = recipe::list_with_lang(None, "en");
        let ids = |v: &[recipe::Recipe]| v.iter().map(|r| r.id.clone()).collect::<Vec<_>>();
        assert_eq!(ids(&ja), ids(&en), "日本語と英語で、組み込みの観点の id がそろっていない");
        assert!(ids(&ja).iter().any(|i| i == "doc-claims") && ids(&ja).iter().any(|i| i == "tf-state"));
        for (j, e) in ja.iter().zip(en.iter()) {
            // 観点ファイルの見出しと、タイトルの表（i18n）が、同じ言語の中で一致する
            assert_eq!(Lang::Ja.texts().recipe_title(&j.title), j.title, "日本語のタイトルが表と食い違う: {}", j.id);
            assert_eq!(Lang::En.texts().recipe_title(&e.title), e.title, "英語のタイトルが表と食い違う: {}", e.id);
            // 言語をまたいで、タイトルが対応する（履歴の表示を、言語を切り替えても読めるように）
            assert_eq!(Lang::En.texts().recipe_title(&j.title), e.title, "日本語のタイトルが、英語に変換できない: {}", j.id);
            assert_eq!(Lang::Ja.texts().recipe_title(&e.title), j.title, "英語のタイトルが、日本語に変換できない: {}", e.id);
        }
    }

    /// 出力形式の雛形が、日本語・英語の両方で、同じ形のまま、JSON として読めること。
    /// （片方だけ直した・雛形を壊した、という事故を拾う）
    #[test]
    fn output_format_templates_parse_and_carry_the_same_instructions() {
        for (name, fmt, newline_hint) in [("ja", OUTPUT_FORMAT_JA, "改行"), ("en", OUTPUT_FORMAT_EN, "own line")] {
            let line = fmt.lines().find(|l| l.starts_with("{\"findings\"")).unwrap_or_else(|| panic!("{name}: 雛形の行が無い"));
            // 行番号の欄だけは、説明文が JSON の値の位置に直に入っている。null に置き換えて読む
            let (head, rest) = line.split_once("\"line\":").unwrap_or_else(|| panic!("{name}: line の欄が無い"));
            let (_, tail) = rest.split_once(",\"severity\"").unwrap_or_else(|| panic!("{name}: severity の欄が無い"));
            let json = format!("{head}\"line\":null,\"severity\"{tail}");
            let found = crate::findings::parse(&json).unwrap_or_else(|e| panic!("{name}: 雛形が読めない: {}", e.message(Lang::Ja)));
            assert_eq!(found.len(), 1, "{name}");
            assert!(!found[0].title.is_empty() && !found[0].detail.is_empty() && !found[0].evidence.is_empty(), "{name}: 欄が欠けている");
            for key in ["`title`", "`detail`"] {
                assert!(fmt.contains(key), "{name}: {key} の書き方の指示が無い");
            }
            assert!(fmt.contains(newline_hint), "{name}: 1 文ごとの改行の指示が無い");
            let (ident_hint, effect_hint) = if name == "ja" { ("内部の用語", "ユーザーの画面や結果") } else { ("internal terms", "what the user sees") };
            assert!(fmt.contains(ident_hint) && fmt.contains(effect_hint), "{name}: 内部の用語を避ける・画面で起きることを書く、の指示が無い");
            assert!(fmt.contains("{\"findings\":[]}"), "{name}: 指摘が無いときの返し方が無い");
        }
    }

    // ── AppTexts（GUI のコマンドが画面へ返す文）の検査 ──

    fn placeholders(s: &str) -> Vec<String> {
        let mut v: Vec<String> = Vec::new();
        let mut rest = s;
        while let Some(i) = rest.find('{') {
            if let Some(j) = rest[i..].find('}') {
                v.push(rest[i + 1..i + j].to_string());
                rest = &rest[i + j + 1..];
            } else {
                break;
            }
        }
        v.sort();
        v.dedup();
        v
    }

    fn has_japanese_text(s: &str) -> bool {
        s.chars().any(|c| ('\u{3040}'..='\u{30ff}').contains(&c) || ('\u{4e00}'..='\u{9fff}').contains(&c))
    }

    #[test]
    fn app_texts_english_has_no_japanese_and_the_same_placeholders_as_japanese() {
        let (ja, en) = (&Lang::Ja.texts().app, &Lang::En.texts().app);
        let all: Vec<(&str, &str, &str)> = vec![
            ("review_not_found", ja.review_not_found, en.review_not_found),
            ("review_not_found_long", ja.review_not_found_long, en.review_not_found_long),
            ("recipe_file_bad_name", ja.recipe_file_bad_name, en.recipe_file_bad_name),
            ("recipe_dir_open", ja.recipe_dir_open, en.recipe_dir_open),
            ("recipe_file_missing", ja.recipe_file_missing, en.recipe_file_missing),
            ("recipe_file_outside", ja.recipe_file_outside, en.recipe_file_outside),
            ("open_failed", ja.open_failed, en.open_failed),
            ("open_failed_code", ja.open_failed_code, en.open_failed_code),
            ("os_unsupported", ja.os_unsupported, en.os_unsupported),
            ("usage_unreadable", ja.usage_unreadable, en.usage_unreadable),
            ("save_path_absolute", ja.save_path_absolute, en.save_path_absolute),
            ("save_ext", ja.save_ext, en.save_ext),
            ("save_is_dir", ja.save_is_dir, en.save_is_dir),
            ("save_dir_missing", ja.save_dir_missing, en.save_dir_missing),
            ("unknown_format", ja.unknown_format, en.unknown_format),
            ("write_failed", ja.write_failed, en.write_failed),
            ("print_failed", ja.print_failed, en.print_failed),
            ("file_changed", ja.file_changed, en.file_changed),
            ("conventions_changed", ja.conventions_changed, en.conventions_changed),
            ("spec_ext", ja.spec_ext, en.spec_ext),
            ("spec_folder_dialog", ja.spec_folder_dialog, en.spec_folder_dialog),
            ("spec_folder_files_dialog", ja.spec_folder_files_dialog, en.spec_folder_files_dialog),
            ("spec_folder_files_filter", ja.spec_folder_files_filter, en.spec_folder_files_filter),
            ("file_read_failed", ja.file_read_failed, en.file_read_failed),
            ("spec_path_missing", ja.spec_path_missing, en.spec_path_missing),
            ("spec_read_failed", ja.spec_read_failed, en.spec_read_failed),
            ("paste_empty", ja.paste_empty, en.paste_empty),
            ("spec_kind_unknown", ja.spec_kind_unknown, en.spec_kind_unknown),
            ("paste_one_only", ja.paste_one_only, en.paste_one_only),
            ("tool_recipe_unrunnable", ja.tool_recipe_unrunnable, en.tool_recipe_unrunnable),
            ("file_mode_recipes", ja.file_mode_recipes, en.file_mode_recipes),
            ("bad_language", ja.bad_language, en.bad_language),
            ("recipe_untrusted", ja.recipe_untrusted, en.recipe_untrusted),
            ("recipe_not_found", ja.recipe_not_found, en.recipe_not_found),
            ("no_diff", ja.no_diff, en.no_diff),
            ("conventions_in_file_mode", ja.conventions_in_file_mode, en.conventions_in_file_mode),
            ("recipe_cannot_run", ja.recipe_cannot_run, en.recipe_cannot_run),
            ("need_spec", ja.need_spec, en.need_spec),
            ("provider_missing", ja.provider_missing, en.provider_missing),
            ("note_repo_override", ja.note_repo_override, en.note_repo_override),
            ("note_spec", ja.note_spec, en.note_spec),
            ("agent_empty", ja.agent_empty, en.agent_empty),
            ("agent_bad_id", ja.agent_bad_id, en.agent_bad_id),
            ("agent_bad_command", ja.agent_bad_command, en.agent_bad_command),
            ("agent_load_failed", ja.agent_load_failed, en.agent_load_failed),
            ("agent_not_registered", ja.agent_not_registered, en.agent_not_registered),
            ("agent_command_missing", ja.agent_command_missing, en.agent_command_missing),
            ("osascript_failed", ja.osascript_failed, en.osascript_failed),
            ("terminal_failed", ja.terminal_failed, en.terminal_failed),
            ("agent_launch_macos_only", ja.agent_launch_macos_only, en.agent_launch_macos_only),
            ("agent_started", ja.agent_started, en.agent_started),
            ("updater_unavailable", ja.updater_unavailable, en.updater_unavailable),
            ("update_check_failed", ja.update_check_failed, en.update_check_failed),
            ("no_update", ja.no_update, en.no_update),
            ("update_install_failed", ja.update_install_failed, en.update_install_failed),
            ("menu_lang_failed", ja.menu_lang_failed, en.menu_lang_failed),
        ];
        assert_eq!(all.len(), 56);
        for (name, j, e) in all {
            assert!(!has_japanese_text(e), "{name}: 英語に日本語が混ざっています: {e}");
            assert!(has_japanese_text(j), "{name}: 日本語の文がありません: {j}");
            assert_eq!(placeholders(j), placeholders(e), "{name}: {{…}} の名前が、日本語と英語で違います");
            assert!(!e.trim().is_empty(), "{name}");
        }
    }

    #[test]
    fn run_texts_english_has_no_japanese_and_the_same_placeholders_as_japanese() {
        let (ja, en) = (&Lang::Ja.texts().run, &Lang::En.texts().run);
        let all: Vec<(&str, &str, &str)> = vec![
            ("err_plain", ja.err_plain, en.err_plain),
            ("ai_check", ja.ai_check, en.ai_check),
            ("recipe_unknown", ja.recipe_unknown, en.recipe_unknown),
            ("path_not_found", ja.path_not_found, en.path_not_found),
            ("history_search_failed", ja.history_search_failed, en.history_search_failed),
            ("multiple_matches", ja.multiple_matches, en.multiple_matches),
            ("guidance_path", ja.guidance_path, en.guidance_path),
            ("repo_not_found", ja.repo_not_found, en.repo_not_found),
            ("base_file", ja.base_file, en.base_file),
            ("utf8", ja.utf8, en.utf8),
            ("target_repo", ja.target_repo, en.target_repo),
            ("no_prev", ja.no_prev, en.no_prev),
            ("label_no_prev", ja.label_no_prev, en.label_no_prev),
            ("since_last", ja.since_last, en.since_last),
            ("label_since_last", ja.label_since_last, en.label_since_last),
            ("last_base_missing", ja.last_base_missing, en.last_base_missing),
            ("guidance_range", ja.guidance_range, en.guidance_range),
            ("history_read_failed", ja.history_read_failed, en.history_read_failed),
            ("label_last_commit", ja.label_last_commit, en.label_last_commit),
            ("label_commit", ja.label_commit, en.label_commit),
            ("no_diff_println", ja.no_diff_println, en.no_diff_println),
            ("no_files", ja.no_files, en.no_files),
            ("diff_summary", ja.diff_summary, en.diff_summary),
            ("huge_diff", ja.huge_diff, en.huge_diff),
            ("notice", ja.notice, en.notice),
            ("file_all", ja.file_all, en.file_all),
            ("file_recipes", ja.file_recipes, en.file_recipes),
            ("untrusted_skip", ja.untrusted_skip, en.untrusted_skip),
            ("recipe_not_found", ja.recipe_not_found, en.recipe_not_found),
            ("conventions_skipped", ja.conventions_skipped, en.conventions_skipped),
            ("err_recipe", ja.err_recipe, en.err_recipe),
            ("no_recipes", ja.no_recipes, en.no_recipes),
            ("uncovered", ja.uncovered, en.uncovered),
            ("spec_both", ja.spec_both, en.spec_both),
            ("pasted", ja.pasted, en.pasted),
            ("need_spec", ja.need_spec, en.need_spec),
            ("llm_failed", ja.llm_failed, en.llm_failed),
            ("model_note", ja.model_note, en.model_note),
            ("save_failed", ja.save_failed, en.save_failed),
            ("parse_failed", ja.parse_failed, en.parse_failed),
            ("mkdir_failed", ja.mkdir_failed, en.mkdir_failed),
            ("gitignore_comment", ja.gitignore_comment, en.gitignore_comment),
            ("report_failed", ja.report_failed, en.report_failed),
        ];
        assert_eq!(all.len(), 43);
        for (name, j, e) in all {
            assert!(!has_japanese_text(e), "{name}: 英語に日本語が混ざっています: {e}");
            assert!(has_japanese_text(j), "{name}: 日本語の文がありません: {j}");
            assert_eq!(placeholders(j), placeholders(e), "{name}: {{…}} の名前が、日本語と英語で違います");
            assert!(!e.trim().is_empty(), "{name}");
        }
    }

    #[test]
    fn hook_texts_english_has_no_japanese_and_the_same_placeholders_as_japanese() {
        let (ja, en) = (&Lang::Ja.texts().hook, &Lang::En.texts().hook);
        let all: Vec<(&str, &str, &str)> = vec![
            ("st_repo", ja.st_repo, en.st_repo),
            ("st_setting", ja.st_setting, en.st_setting),
            ("st_spec", ja.st_spec, en.st_spec),
            ("st_ext_spec", ja.st_ext_spec, en.st_ext_spec),
            ("st_hook", ja.st_hook, en.st_hook),
            ("hook_in", ja.hook_in, en.hook_in),
            ("hook_out", ja.hook_out, en.hook_out),
            ("st_cli_hook", ja.st_cli_hook, en.st_cli_hook),
            ("st_cli_found", ja.st_cli_found, en.st_cli_found),
            ("st_cli_on", ja.st_cli_on, en.st_cli_on),
            ("st_cli_none", ja.st_cli_none, en.st_cli_none),
            ("st_target_missing", ja.st_target_missing, en.st_target_missing),
            ("st_last", ja.st_last, en.st_last),
            ("st_last_none", ja.st_last_none, en.st_last_none),
            ("st_unreadable", ja.st_unreadable, en.st_unreadable),
            ("secs", ja.secs, en.secs),
            ("state_running", ja.state_running, en.state_running),
            ("state_done", ja.state_done, en.state_done),
            ("state_failed", ja.state_failed, en.state_failed),
            ("state_aborted", ja.state_aborted, en.state_aborted),
            ("log_unreadable_warn", ja.log_unreadable_warn, en.log_unreadable_warn),
            ("log_none", ja.log_none, en.log_none),
            ("commit_with", ja.commit_with, en.commit_with),
            ("commit_only", ja.commit_only, en.commit_only),
            ("commit_unknown", ja.commit_unknown, en.commit_unknown),
            ("findings_n", ja.findings_n, en.findings_n),
            ("step_failed", ja.step_failed, en.step_failed),
            ("step_running", ja.step_running, en.step_running),
            ("reason_last", ja.reason_last, en.reason_last),
            ("reason_unknown_code", ja.reason_unknown_code, en.reason_unknown_code),
            ("reason_unknown_signal", ja.reason_unknown_signal, en.reason_unknown_signal),
            ("result_unreadable", ja.result_unreadable, en.result_unreadable),
            ("sum_all_failed", ja.sum_all_failed, en.sum_all_failed),
            ("sum_some_failed", ja.sum_some_failed, en.sum_some_failed),
            ("sum_findings", ja.sum_findings, en.sum_findings),
            ("sum_clean", ja.sum_clean, en.sum_clean),
            ("warn_log", ja.warn_log, en.warn_log),
            ("unsupported_hook", ja.unsupported_hook, en.unsupported_hook),
            ("no_repo", ja.no_repo, en.no_repo),
            ("hook_off", ja.hook_off, en.hook_off),
            ("no_exe", ja.no_exe, en.no_exe),
            ("no_head", ja.no_head, en.no_head),
            ("skipped_rebase", ja.skipped_rebase, en.skipped_rebase),
            ("start", ja.start, en.start),
            ("step_start", ja.step_start, en.step_start),
            ("spawn_failed", ja.spawn_failed, en.spawn_failed),
            ("step_ok_say", ja.step_ok_say, en.step_ok_say),
            ("step_fail_say", ja.step_fail_say, en.step_fail_say),
            ("lost_notes", ja.lost_notes, en.lost_notes),
            ("end_say", ja.end_say, en.end_say),
        ];
        assert_eq!(all.len(), 50);
        for (name, j, e) in all {
            assert!(!has_japanese_text(e), "{name}: 英語に日本語が混ざっています: {e}");
            if name == "end_say" {
                assert_ne!(j, e, "{name}: 括弧が全角か半角かで、日本語と英語を分ける");
            } else {
                assert!(has_japanese_text(j), "{name}: 日本語の文がありません: {j}");
            }
            assert_eq!(placeholders(j), placeholders(e), "{name}: {{…}} の名前が、日本語と英語で違います");
        }
    }

    #[test]
    fn language_is_read_from_settings_json_and_auto_or_garbage_falls_back() {
        let d = std::env::temp_dir().join(format!("mrcr-lang-{}-{:?}", std::process::id(), std::thread::current().id()));
        std::fs::create_dir_all(&d).unwrap();
        let w = |body: &str| std::fs::write(d.join("settings.json"), body).unwrap();
        w(r#"{"language":"en","other":1}"#);
        assert_eq!(Lang::from_settings_dir(&d), Lang::En);
        w(r#"{"language":"ja"}"#);
        assert_eq!(Lang::from_settings_dir(&d), Lang::Ja);
        // auto・壊れた JSON・知らない値は、LANG か既定に落ちる（ここでは、どちらでも「落ちる」ことだけ確かめる）
        for body in [r#"{"language":"auto"}"#, "{ broken", r#"{"language":"xx"}"#, r#"{"language":3}"#] {
            w(body);
            let _ = Lang::from_settings_dir(&d);
        }
        let _ = std::fs::remove_dir_all(&d);
        assert_eq!(Lang::from_settings_dir(&d.join("none")), Lang::from_settings_dir(&d.join("none2")));
    }

    #[test]
    fn spec_folder_texts_english_has_no_japanese_and_the_same_placeholders_as_japanese() {
        let (ja, en) = (&Lang::Ja.texts().spec_folder, &Lang::En.texts().spec_folder);
        let all: Vec<(&str, &str, &str)> = vec![
            ("read_store", ja.read_store, en.read_store),
            ("bad_store", ja.bad_store, en.bad_store),
            ("mkdir_data", ja.mkdir_data, en.mkdir_data),
            ("serialize_store", ja.serialize_store, en.serialize_store),
            ("write_store", ja.write_store, en.write_store),
            ("replace_store", ja.replace_store, en.replace_store),
            ("canon", ja.canon, en.canon),
            ("not_directory", ja.not_directory, en.not_directory),
            ("lock", ja.lock, en.lock),
            ("too_many", ja.too_many, en.too_many),
        ];
        assert_eq!(all.len(), 10);
        for (name, j, e) in all {
            assert!(!has_japanese_text(e), "{name}: 英語に日本語が混ざっています: {e}");
            assert!(has_japanese_text(j), "{name}: 日本語の文がありません: {j}");
            assert_eq!(placeholders(j), placeholders(e), "{name}: {{…}} の名前が、日本語と英語で違います");
        }
    }

    #[test]
    fn hook_err_texts_english_has_no_japanese_and_the_same_placeholders_as_japanese() {
        let (ja, en) = (&Lang::Ja.texts().hook_err, &Lang::En.texts().hook_err);
        let all: Vec<(&str, &str, &str)> = vec![
            ("read_config", ja.read_config, en.read_config),
            ("bad_config", ja.bad_config, en.bad_config),
            ("mkdir_data", ja.mkdir_data, en.mkdir_data),
            ("serialize_config", ja.serialize_config, en.serialize_config),
            ("write_config", ja.write_config, en.write_config),
            ("replace_config", ja.replace_config, en.replace_config),
            ("no_recipes", ja.no_recipes, en.no_recipes),
            ("bad_recipe_name", ja.bad_recipe_name, en.bad_recipe_name),
            ("bad_spec_path", ja.bad_spec_path, en.bad_spec_path),
            ("spec_colon", ja.spec_colon, en.spec_colon),
            ("too_many_specs", ja.too_many_specs, en.too_many_specs),
            ("spec_ext", ja.spec_ext, en.spec_ext),
            ("spec_not_file", ja.spec_not_file, en.spec_not_file),
            ("recipe_not_found", ja.recipe_not_found, en.recipe_not_found),
            ("recipe_needs_spec", ja.recipe_needs_spec, en.recipe_needs_spec),
            ("git_spawn", ja.git_spawn, en.git_spawn),
            ("git_failed", ja.git_failed, en.git_failed),
            ("canon_repo", ja.canon_repo, en.canon_repo),
            ("canon_git", ja.canon_git, en.canon_git),
            ("canon_hooks", ja.canon_hooks, en.canon_hooks),
            ("outside_git", ja.outside_git, en.outside_git),
            ("cli_newline", ja.cli_newline, en.cli_newline),
            ("mkdir_hooks", ja.mkdir_hooks, en.mkdir_hooks),
            ("read_hook", ja.read_hook, en.read_hook),
            ("not_shell", ja.not_shell, en.not_shell),
            ("write_hook", ja.write_hook, en.write_hook),
            ("perm_read", ja.perm_read, en.perm_read),
            ("perm_set", ja.perm_set, en.perm_set),
            ("remove_hook", ja.remove_hook, en.remove_hook),
            ("cli_not_found", ja.cli_not_found, en.cli_not_found),
            ("brief_dir", ja.brief_dir, en.brief_dir),
            ("brief_read", ja.brief_read, en.brief_read),
            ("rollback", ja.rollback, en.rollback),
            ("log_mkdir", ja.log_mkdir, en.log_mkdir),
            ("log_serialize", ja.log_serialize, en.log_serialize),
            ("log_open", ja.log_open, en.log_open),
            ("log_write", ja.log_write, en.log_write),
        ];
        assert_eq!(all.len(), 37);
        for (name, j, e) in all {
            assert!(!has_japanese_text(e), "{name}: 英語に日本語が混ざっています: {e}");
            if name != "git_failed" {
                assert!(has_japanese_text(j), "{name}: 日本語の文がありません: {j}");
            }
            assert_eq!(placeholders(j), placeholders(e), "{name}: {{…}} の名前が、日本語と英語で違います");
        }
    }

    #[test]
    fn conv_texts_english_has_no_japanese_and_the_same_placeholders_as_japanese() {
        let (ja, en) = (&Lang::Ja.texts().conv, &Lang::En.texts().conv);
        let all: Vec<(&str, &str, &str)> = vec![
            ("skip_stat", ja.skip_stat, en.skip_stat),
            ("skip_symlink", ja.skip_symlink, en.skip_symlink),
            ("skip_not_file", ja.skip_not_file, en.skip_not_file),
            ("skip_empty", ja.skip_empty, en.skip_empty),
            ("skip_read", ja.skip_read, en.skip_read),
            ("describe", ja.describe, en.describe),
            ("note", ja.note, en.note),
            ("names_sep", ja.names_sep, en.names_sep),
            ("unavailable", ja.unavailable, en.unavailable),
            ("unavailable_with", ja.unavailable_with, en.unavailable_with),
            ("unavailable_sep", ja.unavailable_sep, en.unavailable_sep),
        ];
        assert_eq!(all.len(), 11);
        for (name, j, e) in all {
            assert!(!has_japanese_text(e), "{name}: 英語に日本語が混ざっています: {e}");
            assert_eq!(placeholders(j), placeholders(e), "{name}: {{…}} の名前が、日本語と英語で違います");
            if !["names_sep", "unavailable_sep", "unavailable_with"].contains(&name) {
                assert!(has_japanese_text(j), "{name}: 日本語の文がありません: {j}");
            }
        }
    }

    #[test]
    fn trust_texts_english_has_no_japanese_and_the_same_placeholders_as_japanese() {
        let (ja, en) = (&Lang::Ja.texts().trust, &Lang::En.texts().trust);
        let all: Vec<(&str, &str, &str)> = vec![
            ("read_store", ja.read_store, en.read_store),
            ("bad_store", ja.bad_store, en.bad_store),
            ("mkdir", ja.mkdir, en.mkdir),
            ("serialize", ja.serialize, en.serialize),
            ("write", ja.write, en.write),
            ("replace", ja.replace, en.replace),
            ("how", ja.how, en.how),
            ("conv_never", ja.conv_never, en.conv_never),
            ("conv_changed", ja.conv_changed, en.conv_changed),
            ("conv_unreadable", ja.conv_unreadable, en.conv_unreadable),
            ("what_recipes", ja.what_recipes, en.what_recipes),
            ("what_instructions", ja.what_instructions, en.what_instructions),
            ("what_both", ja.what_both, en.what_both),
            ("never", ja.never, en.never),
            ("changed", ja.changed, en.changed),
            ("unreadable", ja.unreadable, en.unreadable),
        ];
        assert_eq!(all.len(), 16);
        for (name, j, e) in all {
            assert!(!has_japanese_text(e), "{name}: 英語に日本語が混ざっています: {e}");
            assert_eq!(placeholders(j), placeholders(e), "{name}: {{…}} の名前が、日本語と英語で違います");
            if !["names_sep", "unavailable_sep", "unavailable_with"].contains(&name) {
                assert!(has_japanese_text(j), "{name}: 日本語の文がありません: {j}");
            }
        }
    }

    #[test]
    fn trust_cmd_texts_english_has_no_japanese_and_the_same_placeholders_as_japanese() {
        let (ja, en) = (&Lang::Ja.texts().tcmd, &Lang::En.texts().tcmd);
        let all: Vec<(&str, &str, &str)> = vec![
            ("changed_since", ja.changed_since, en.changed_since),
            ("not_yet", ja.not_yet, en.not_yet),
            ("ask_header", ja.ask_header, en.ask_header),
            ("ask_warn", ja.ask_warn, en.ask_warn),
            ("ask_prompt", ja.ask_prompt, en.ask_prompt),
            ("ask_conv_header", ja.ask_conv_header, en.ask_conv_header),
            ("ask_conv_warn", ja.ask_conv_warn, en.ask_conv_warn),
            ("ask_conv_prompt", ja.ask_conv_prompt, en.ask_conv_prompt),
            ("record_failed", ja.record_failed, en.record_failed),
            ("record_conv_failed", ja.record_conv_failed, en.record_conv_failed),
            ("hook_background", ja.hook_background, en.hook_background),
            ("hook_conv_blocked", ja.hook_conv_blocked, en.hook_conv_blocked),
            ("revoked", ja.revoked, en.revoked),
            ("no_record", ja.no_record, en.no_record),
            ("conv_status", ja.conv_status, en.conv_status),
            ("nothing", ja.nothing, en.nothing),
            ("approved", ja.approved, en.approved),
            ("conv_item", ja.conv_item, en.conv_item),
            ("no_tty", ja.no_tty, en.no_tty),
            ("yes_confirm", ja.yes_confirm, en.yes_confirm),
            ("yes_confirm_conv", ja.yes_confirm_conv, en.yes_confirm_conv),
            ("declined", ja.declined, en.declined),
            ("done", ja.done, en.done),
        ];
        assert_eq!(all.len(), 23);
        for (name, j, e) in all {
            assert!(!has_japanese_text(e), "{name}: 英語に日本語が混ざっています: {e}");
            assert_eq!(placeholders(j), placeholders(e), "{name}: {{…}} の名前が、日本語と英語で違います");
            if !["names_sep", "unavailable_sep", "unavailable_with"].contains(&name) {
                assert!(has_japanese_text(j), "{name}: 日本語の文がありません: {j}");
            }
        }
    }

    #[test]
    fn provider_texts_english_has_no_japanese_and_the_same_placeholders_as_japanese() {
        let (ja, en) = (&Lang::Ja.texts().provider, &Lang::En.texts().provider);
        let all: Vec<(&str, &str, &str)> = vec![
            ("core_key_missing", ja.core_key_missing, en.core_key_missing),
            ("model_note", ja.model_note, en.model_note),
            ("core_request_failed", ja.core_request_failed, en.core_request_failed),
            ("core_read_failed", ja.core_read_failed, en.core_read_failed),
            ("core_json_failed", ja.core_json_failed, en.core_json_failed),
            ("core_api_error", ja.core_api_error, en.core_api_error),
            ("core_no_text", ja.core_no_text, en.core_no_text),
            ("key_unset", ja.key_unset, en.key_unset),
            ("hint_401", ja.hint_401, en.hint_401),
            ("hint_403", ja.hint_403, en.hint_403),
            ("hint_404", ja.hint_404, en.hint_404),
            ("hint_429", ja.hint_429, en.hint_429),
            ("hint_529", ja.hint_529, en.hint_529),
            ("api_error_http", ja.api_error_http, en.api_error_http),
            ("bad_response", ja.bad_response, en.bad_response),
            ("api_error", ja.api_error, en.api_error),
            ("truncated", ja.truncated, en.truncated),
            ("stopped_early", ja.stopped_early, en.stopped_early),
            ("no_body", ja.no_body, en.no_body),
            ("model_unknown", ja.model_unknown, en.model_unknown),
            ("label", ja.label, en.label),
            ("note", ja.note, en.note),
            ("body_unreadable", ja.body_unreadable, en.body_unreadable),
            ("connect_failed", ja.connect_failed, en.connect_failed),
            ("mock_label", ja.mock_label, en.mock_label),
            ("mock_note", ja.mock_note, en.mock_note),
        ];
        assert_eq!(all.len(), 26);
        for (name, j, e) in all {
            assert!(!has_japanese_text(e), "{name}: 英語に日本語が混ざっています: {e}");
            assert!(has_japanese_text(j), "{name}: 日本語の文がありません: {j}");
            assert_eq!(placeholders(j), placeholders(e), "{name}: {{…}} の名前が、日本語と英語で違います");
        }
    }

    #[test]
    fn spec_texts_english_has_no_japanese_and_the_same_placeholders_as_japanese() {
        let (ja, en) = (&Lang::Ja.texts().spec, &Lang::En.texts().spec);
        let all: Vec<(&str, &str, &str)> = vec![
            ("empty", ja.empty, en.empty),
            ("too_long", ja.too_long, en.too_long),
            ("not_relative", ja.not_relative, en.not_relative),
            ("parent_dir", ja.parent_dir, en.parent_dir),
            ("resolve_repo", ja.resolve_repo, en.resolve_repo),
            ("file_not_found", ja.file_not_found, en.file_not_found),
            ("symlink_outside", ja.symlink_outside, en.symlink_outside),
            ("heading_not_found", ja.heading_not_found, en.heading_not_found),
            ("bad_ext", ja.bad_ext, en.bad_ext),
            ("read_failed", ja.read_failed, en.read_failed),
            ("too_many", ja.too_many, en.too_many),
            ("total_too_long", ja.total_too_long, en.total_too_long),
            ("breakdown_item", ja.breakdown_item, en.breakdown_item),
            ("breakdown_sep", ja.breakdown_sep, en.breakdown_sep),
            ("stdin_once", ja.stdin_once, en.stdin_once),
            ("stdin_read", ja.stdin_read, en.stdin_read),
            ("stdin_name", ja.stdin_name, en.stdin_name),
            ("hint_app", ja.hint_app, en.hint_app),
            ("hint_cli", ja.hint_cli, en.hint_cli),
            ("folder_not_relative", ja.folder_not_relative, en.folder_not_relative),
            ("folder_parent_dir", ja.folder_parent_dir, en.folder_parent_dir),
            ("resolve_folder", ja.resolve_folder, en.resolve_folder),
            ("folder_symlink_outside", ja.folder_symlink_outside, en.folder_symlink_outside),
            ("folder_linked_dir", ja.folder_linked_dir, en.folder_linked_dir),
            ("folder_picked_outside", ja.folder_picked_outside, en.folder_picked_outside),
            ("ext_not_absolute", ja.ext_not_absolute, en.ext_not_absolute),
            ("folder_not_set", ja.folder_not_set, en.folder_not_set),
            ("ext_spec_failed", ja.ext_spec_failed, en.ext_spec_failed),
        ];
        assert_eq!(all.len(), 28);
        for (name, j, e) in all {
            assert!(!has_japanese_text(e), "{name}: 英語に日本語が混ざっています: {e}");
            assert_eq!(placeholders(j), placeholders(e), "{name}: {{…}} の名前が、日本語と英語で違います");
            if name != "breakdown_sep" {
                assert!(has_japanese_text(j), "{name}: 日本語の文がありません: {j}");
            }
        }
    }

    #[test]
    fn keychain_texts_english_has_no_japanese_and_the_same_placeholders_as_japanese() {
        let (ja, en) = (&Lang::Ja.texts().keychain, &Lang::En.texts().keychain);
        let all: Vec<(&str, &str, &str)> = vec![
            ("empty", ja.empty, en.empty),
            ("bad_length", ja.bad_length, en.bad_length),
            ("bad_chars", ja.bad_chars, en.bad_chars),
            ("bad_quote", ja.bad_quote, en.bad_quote),
            ("no_security", ja.no_security, en.no_security),
            ("bad_item", ja.bad_item, en.bad_item),
            ("bad_key_chars", ja.bad_key_chars, en.bad_key_chars),
            ("save_failed", ja.save_failed, en.save_failed),
            ("readback_failed", ja.readback_failed, en.readback_failed),
            ("no_stdin", ja.no_stdin, en.no_stdin),
            ("stdin_write", ja.stdin_write, en.stdin_write),
            ("save_io", ja.save_io, en.save_io),
            ("read_failed", ja.read_failed, en.read_failed),
            ("delete_failed", ja.delete_failed, en.delete_failed),
            ("unsupported", ja.unsupported, en.unsupported),
        ];
        assert_eq!(all.len(), 15);
        for (name, j, e) in all {
            assert!(!has_japanese_text(e), "{name}: 英語に日本語が混ざっています: {e}");
            assert!(has_japanese_text(j), "{name}: 日本語の文がありません: {j}");
            assert_eq!(placeholders(j), placeholders(e), "{name}: {{…}} の名前が、日本語と英語で違います");
        }
    }

    #[test]
    fn repodata_texts_english_has_no_japanese_and_the_same_placeholders_as_japanese() {
        let (ja, en) = (&Lang::Ja.texts().repodata, &Lang::En.texts().repodata);
        let all: Vec<(&str, &str, &str)> = vec![
            ("read_history", ja.read_history, en.read_history),
            ("count", ja.count, en.count),
            ("begin_delete", ja.begin_delete, en.begin_delete),
            ("commit_delete", ja.commit_delete, en.commit_delete),
            ("delete_table", ja.delete_table, en.delete_table),
            ("delete_history", ja.delete_history, en.delete_history),
        ];
        assert_eq!(all.len(), 6);
        for (name, j, e) in all {
            assert!(!has_japanese_text(e), "{name}: 英語に日本語が混ざっています: {e}");
            assert!(has_japanese_text(j), "{name}: 日本語の文がありません: {j}");
            assert_eq!(placeholders(j), placeholders(e), "{name}: {{…}} の名前が、日本語と英語で違います");
        }
    }

    #[test]
    fn byok_texts_english_has_no_japanese_and_the_same_placeholders_as_japanese() {
        let (ja, en) = (&Lang::Ja.texts().byok, &Lang::En.texts().byok);
        let all: Vec<(&str, &str, &str)> = vec![
            ("model_len", ja.model_len, en.model_len),
            ("model_chars", ja.model_chars, en.model_chars),
            ("tokens_range", ja.tokens_range, en.tokens_range),
            ("read_file", ja.read_file, en.read_file),
            ("bad_file", ja.bad_file, en.bad_file),
            ("in_file", ja.in_file, en.in_file),
            ("mkdir", ja.mkdir, en.mkdir),
            ("serialize", ja.serialize, en.serialize),
            ("write", ja.write, en.write),
            ("replace", ja.replace, en.replace),
        ];
        assert_eq!(all.len(), 10);
        for (name, j, e) in all {
            assert!(!has_japanese_text(e), "{name}: 英語に日本語が混ざっています: {e}");
            assert_eq!(placeholders(j), placeholders(e), "{name}: {{…}} の名前が、日本語と英語で違います");
            if !["in_file", "serialize"].contains(&name) {
                assert!(has_japanese_text(j), "{name}: 日本語の文がありません: {j}");
            }
        }
    }

    #[test]
    fn notes_texts_english_has_no_japanese_and_the_same_placeholders_as_japanese() {
        let (ja, en) = (&Lang::Ja.texts().notes, &Lang::En.texts().notes);
        let all: Vec<(&str, &str, &str)> = vec![
            ("no_such", ja.no_such, en.no_such),
            ("memo_too_long", ja.memo_too_long, en.memo_too_long),
            ("only_fix", ja.only_fix, en.only_fix),
            ("write_memo", ja.write_memo, en.write_memo),
            ("write_done", ja.write_done, en.write_done),
        ];
        assert_eq!(all.len(), 5);
        for (name, j, e) in all {
            assert!(!has_japanese_text(e), "{name}: 英語に日本語が混ざっています: {e}");
            assert_eq!(placeholders(j), placeholders(e), "{name}: {{…}} の名前が、日本語と英語で違います");
            if !["in_file", "serialize"].contains(&name) {
                assert!(has_japanese_text(j), "{name}: 日本語の文がありません: {j}");
            }
        }
    }

    #[test]
    fn related_texts_english_has_no_japanese_and_the_same_placeholders_as_japanese() {
        let (ja, en) = (&Lang::Ja.texts().related, &Lang::En.texts().related);
        let all: Vec<(&str, &str, &str)> = vec![
            ("no_names", ja.no_names, en.no_names),
            ("search_failed", ja.search_failed, en.search_failed),
            ("partial", ja.partial, en.partial),
            ("not_looked_up", ja.not_looked_up, en.not_looked_up),
            ("version_unread", ja.version_unread, en.version_unread),
            ("version_mismatch", ja.version_mismatch, en.version_mismatch),
            ("version_timeout", ja.version_timeout, en.version_timeout),
            ("unreadable", ja.unreadable, en.unreadable),
            ("budget", ja.budget, en.budget),
            ("none_found", ja.none_found, en.none_found),
            ("git_spawn", ja.git_spawn, en.git_spawn),
            ("grep_timeout", ja.grep_timeout, en.grep_timeout),
        ];
        assert_eq!(all.len(), 12);
        for (name, j, e) in all {
            assert!(!has_japanese_text(e), "{name}: 英語に日本語が混ざっています: {e}");
            assert!(has_japanese_text(j), "{name}: 日本語の文がありません: {j}");
            assert_eq!(placeholders(j), placeholders(e), "{name}: {{…}} の名前が、日本語と英語で違います");
        }
    }

    #[test]
    fn instr_texts_english_has_no_japanese_and_the_same_placeholders_as_japanese() {
        let (ja, en) = (&Lang::Ja.texts().instr, &Lang::En.texts().instr);
        let all: Vec<(&str, &str, &str)> = vec![
            ("symlink", ja.symlink, en.symlink),
            ("no_marker", ja.no_marker, en.no_marker),
            ("no_globs", ja.no_globs, en.no_globs),
            ("empty", ja.empty, en.empty),
            ("too_long", ja.too_long, en.too_long),
            ("unsupported_glob", ja.unsupported_glob, en.unsupported_glob),
        ];
        assert_eq!(all.len(), 6);
        for (name, j, e) in all {
            assert!(!has_japanese_text(e), "{name}: 英語に日本語が混ざっています: {e}");
            assert!(has_japanese_text(j), "{name}: 日本語の文がありません: {j}");
            assert_eq!(placeholders(j), placeholders(e), "{name}: {{…}} の名前が、日本語と英語で違います");
        }
    }

    #[test]
    fn datadir_texts_english_has_no_japanese_and_the_same_placeholders_as_japanese() {
        let (ja, en) = (&Lang::Ja.texts().datadir, &Lang::En.texts().datadir);
        let all: Vec<(&str, &str, &str)> = vec![
            ("both", ja.both, en.both),
            ("legacy_link", ja.legacy_link, en.legacy_link),
            ("moved_no_link", ja.moved_no_link, en.moved_no_link),
            ("move_failed", ja.move_failed, en.move_failed),
            ("no_base", ja.no_base, en.no_base),
            ("lock_unsupported", ja.lock_unsupported, en.lock_unsupported),
        ];
        assert_eq!(all.len(), 6);
        for (name, j, e) in all {
            assert!(!has_japanese_text(e), "{name}: 英語に日本語が混ざっています: {e}");
            assert!(has_japanese_text(j), "{name}: 日本語の文がありません: {j}");
            assert_eq!(placeholders(j), placeholders(e), "{name}: {{…}} の名前が、日本語と英語で違います");
        }
    }

    #[test]
    fn exclude_texts_english_has_no_japanese_and_the_same_placeholders_as_japanese() {
        let (ja, en) = (&Lang::Ja.texts().exclude, &Lang::En.texts().exclude);
        let all: Vec<(&str, &str, &str)> = vec![
            ("lockfile", ja.lockfile, en.lockfile),
            ("binary", ja.binary, en.binary),
            ("newline_name", ja.newline_name, en.newline_name),
            ("unreadable", ja.unreadable, en.unreadable),
            ("symlink", ja.symlink, en.symlink),
            ("empty", ja.empty, en.empty),
            ("file_too_big", ja.file_too_big, en.file_too_big),
            ("total_too_big", ja.total_too_big, en.total_too_big),
            ("hint_file_app", ja.hint_file_app, en.hint_file_app),
            ("hint_total_app", ja.hint_total_app, en.hint_total_app),
            ("untracked_more_path", ja.untracked_more_path, en.untracked_more_path),
            ("untracked_more_reason", ja.untracked_more_reason, en.untracked_more_reason),
        ];
        assert_eq!(all.len(), 12);
        for (name, j, e) in all {
            assert!(!has_japanese_text(e), "{name}: 英語に日本語が混ざっています: {e}");
            assert!(has_japanese_text(j), "{name}: 日本語の文がありません: {j}");
            assert_eq!(placeholders(j), placeholders(e), "{name}: {{…}} の名前が、日本語と英語で違います");
        }
    }

    #[test]
    fn misc_texts_english_has_no_japanese_and_the_same_placeholders_as_japanese() {
        let (ja, en) = (&Lang::Ja.texts().misc, &Lang::En.texts().misc);
        let all: Vec<(&str, &str, &str)> = vec![
            ("total", ja.total, en.total),
            ("linter", ja.linter, en.linter),
            ("unknown_model", ja.unknown_model, en.unknown_model),
            ("no_spec", ja.no_spec, en.no_spec),
            ("lock_unsupported", ja.lock_unsupported, en.lock_unsupported),
            ("already_title", ja.already_title, en.already_title),
            ("already_message", ja.already_message, en.already_message),
            ("unsupported_shell", ja.unsupported_shell, en.unsupported_shell),
            ("xlsx_cut", ja.xlsx_cut, en.xlsx_cut),
            ("xlsx_fail", ja.xlsx_fail, en.xlsx_fail),
            ("report_entry", ja.report_entry, en.report_entry),
            ("report_halted", ja.report_halted, en.report_halted),
        ];
        assert_eq!(all.len(), 12);
        for (name, j, e) in all {
            assert!(!has_japanese_text(e), "{name}: 英語に日本語が混ざっています: {e}");
            assert!(has_japanese_text(j), "{name}: 日本語の文がありません: {j}");
            assert_eq!(placeholders(j), placeholders(e), "{name}: {{…}} の名前が、日本語と英語で違います");
        }
    }

    #[test]
    fn agent_report_texts_english_has_no_japanese_and_the_same_placeholders_as_japanese() {
        let (ja, en) = (&Lang::Ja.texts().agent_report, &Lang::En.texts().agent_report);
        let all: Vec<(&str, &str, &str)> = vec![
            ("save", ja.save, en.save),
            ("read", ja.read, en.read),
            ("consent_read", ja.consent_read, en.consent_read),
            ("consent_write", ja.consent_write, en.consent_write),
            ("consent_clear", ja.consent_clear, en.consent_clear),
            ("no_source", ja.no_source, en.no_source),
        ];
        assert_eq!(all.len(), 6);
        for (name, j, e) in all {
            assert!(!has_japanese_text(e), "{name}: 英語に日本語が混ざっています: {e}");
            assert!(has_japanese_text(j), "{name}: 日本語の文がありません: {j}");
            assert_eq!(placeholders(j), placeholders(e), "{name}: {{…}} の名前が、日本語と英語で違います");
        }
    }
}
