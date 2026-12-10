use serde::{Deserialize, Serialize};
use std::path::Path;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    #[default]
    Llm,
    Tool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
pub struct Recipe {
    pub id: String,
    pub title: String,
    /// "builtin" | "repo"
    pub source: String,
    /// LLM レシピでは、送るプロンプトの本文。
    pub prompt: String,
    #[serde(default)]
    pub kind: Kind,
    /// 差分に出ていない関連コードも、プロンプトに添えるか。レシピに `<!-- related -->` と書くと有効。
    #[serde(default)]
    pub needs_related: bool,
    /// 基準文書（設計書・仕様書）をプロンプトに差し込むか。レシピに `<!-- spec -->` と書くと有効。
    #[serde(default)]
    pub needs_spec: bool,
    /// `--all`（全観点の一括実行）に含めないか。レシピに `<!-- opt-in -->` と書くと有効。
    /// `-r <id>` で名前を指定したときは、これまでどおり走る。
    #[serde(default)]
    pub opt_in: bool,
}

pub const RELATED_MARKER: &str = "<!-- related -->";
pub const SPEC_MARKER: &str = "<!-- spec -->";
pub const OPT_IN_MARKER: &str = "<!-- opt-in -->";

pub fn builtin_for(lang: &str) -> &'static [(&'static str, &'static str)] {
    crate::i18n::Lang::from_code(lang).unwrap_or_default().texts().builtin_recipes
}

/// 観点の本文から、タイトル（最初の `# ` の行）を取り出す。無い・空なら None（読み込み側は、id で代える）。
/// 読み込み（`parse`）と、観点の検査（`recipe_check`）で、同じ規則を使う。
pub fn title_of(text: &str) -> Option<String> {
    text.lines()
        .find_map(|l| l.strip_prefix("# "))
        .map(|t| t.trim().to_string())
        .filter(|t| !t.is_empty())
}

fn parse(id: &str, source: &str, text: &str) -> Recipe {
    let title = title_of(text).unwrap_or_else(|| id.to_string());
    Recipe {
        id: id.into(),
        title,
        source: source.into(),
        prompt: text.to_string(),
        kind: Kind::Llm,
        needs_related: text.contains(RELATED_MARKER),
        needs_spec: text.contains(SPEC_MARKER),
        opt_in: text.contains(OPT_IN_MARKER),
    }
}

/// 観点の id の長さの上限。ASCII だけを通すので、バイト数と文字数は同じ。
pub const RECIPE_ID_MAX_LEN: usize = 40;

/// 観点の id として使える形か。形だけを見る（その観点があるかは見ない）。
///
/// 英数字・`-`・`_` だけで、1〜`RECIPE_ID_MAX_LEN` 字。スクリプトやコマンドへ渡すので、厳しめにしてある。
/// Git フックの検査（`hooks::validate_recipes`）と、この関数を共有する。
///
/// 大文字（A-Z）は通る。ただし、リポジトリ側の観点は、ファイル名を小文字にして id にする（`repo_recipe_files`）ので、
/// ファイル名から来る id に大文字は現れない。`-r Bugs` のように大文字で指定した id は、規則を通っても、一致する観点が無い。
pub fn is_valid_recipe_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= RECIPE_ID_MAX_LEN && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

pub fn repo_recipe_files(repo: &Path) -> Vec<(String, String)> {
    let dir = repo.join(".mrcodereview").join("recipes");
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
        // シンボリックリンクは読まない（リンク先がリポジトリの外の秘密でも、確認のハッシュとプロンプトに入れないため）。
        // 確認の対象にも、観点にもならない（`recipes check` が、理由を出す）
        if std::fs::symlink_metadata(&p).map(|m| m.file_type().is_symlink()).unwrap_or(true) {
            continue;
        }
        if let Ok(content) = std::fs::read_to_string(&p) {
            out.push((id, content));
        }
    }
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

pub fn list_with_lang(repo: Option<&Path>, lang: &str) -> Vec<Recipe> {
    let repo_recipes = repo.map(repo_recipe_files).unwrap_or_default();
    list_with_files(&repo_recipes, lang)
}

/// `list_with_lang` の、リポジトリ側のファイルを、呼び出し側が渡す版（`(id, 内容)`）。
/// 信頼の確認（`trust::Gate`）のあとの読み込みと、同じ内容から作るため。
pub fn list_with_files(repo_recipes: &[(String, String)], lang: &str) -> Vec<Recipe> {
    let t = crate::i18n::Lang::from_code(lang).unwrap_or_default().texts();

    let mut out = Vec::new();
    // 1. 組み込み観点（リポジトリ側の同名ファイルがあれば上書き）
    for &(id, default_text) in t.builtin_recipes {
        if let Some((_, custom_text)) = repo_recipes.iter().find(|(rid, _)| rid == id) {
            out.push(parse(id, "repo", custom_text));
        } else {
            out.push(parse(id, "builtin", default_text));
        }
    }

    // 2. リポジトリ側で新規追加されたカスタム観点
    for (id, text) in repo_recipes {
        if !t.builtin_recipes.iter().any(|(bid, _)| bid == id) {
            out.push(parse(id, "repo", text));
        }
    }

    out
}

/// レビューに使う観点の一覧。**確認が済んでいないリポジトリでは、リポジトリ側の観点を読まない**。
///
/// - 組み込みと同じ id の観点: 組み込みを使う
/// - リポジトリにしかない id の観点: 使わない。その id を、2 つ目（使わなかった観点の id）に返す（呼び出し側が、ログ・画面に出す）
pub fn list_gated(gate: &crate::trust::Gate, lang: &str) -> (Vec<Recipe>, Vec<String>) {
    if gate.allowed() {
        return (list_with_files(&gate.files.recipes, lang), Vec::new());
    }
    let list = list_with_files(&[], lang);
    let skipped = gate
        .files
        .recipes
        .iter()
        .filter(|(id, _)| !list.iter().any(|r| &r.id == id))
        .map(|(id, _)| id.clone())
        .collect();
    (list, skipped)
}

/// `--all`（全観点の一括実行）で走らせる観点。
///
/// - `conventions` は、選んだときだけ規約ファイルを送る観点なので、含めない。
/// - `<!-- opt-in -->` の印のある観点は、含めない（`-r <id>` で名前を指定したときだけ走る）。
pub fn for_all_run(list: Vec<Recipe>) -> Vec<Recipe> {
    list.into_iter().filter(|r| r.id != crate::conventions::RECIPE_ID && !r.opt_in).collect()
}

pub fn find_with_lang(repo: Option<&Path>, id: &str, lang: &str) -> Option<Recipe> {
    list_with_lang(repo, lang).into_iter().find(|r| r.id == id)
}

pub fn compose_with_lang_and_spec_checked(
    recipe: &Recipe,
    related_block: &str,
    spec_block: &str,
    diff_text: &str,
    lang: &str,
) -> Result<String, String> {
    compose_checked(recipe, related_block, spec_block, "", diff_text, lang)
}

/// `compose_with_lang_and_spec_checked` に、パスごとの指示（`instructions::block_for` の結果。無ければ空文字）を足す版。
pub fn compose_checked(
    recipe: &Recipe,
    related_block: &str,
    spec_block: &str,
    instructions_block: &str,
    diff_text: &str,
    lang: &str,
) -> Result<String, String> {
    if recipe.needs_spec && spec_block.trim().is_empty() {
        return Err(crate::i18n::Lang::from_code(lang).unwrap_or_default().texts().misc.no_spec.to_string());
    }
    Ok(compose_with_instructions(recipe, related_block, spec_block, instructions_block, diff_text, lang))
}

pub fn compose_with_lang_and_spec(
    recipe: &Recipe,
    related_block: &str,
    spec_block: &str,
    diff_text: &str,
    lang: &str,
) -> String {
    compose_with_instructions(recipe, related_block, spec_block, "", diff_text, lang)
}

/// `compose_with_lang_and_spec` に、パスごとの指示（`instructions::render` の結果。無ければ空文字）を足す。
///
/// 足す位置は、観点の本文（設計書を含む）のあと、出力形式の前。指示を足しても、観点の数と LLM の呼び出し回数は変わらない。
pub fn compose_with_instructions(
    recipe: &Recipe,
    related_block: &str,
    spec_block: &str,
    instructions_block: &str,
    diff_text: &str,
    lang: &str,
) -> String {
    let t = crate::i18n::Lang::from_code(lang).unwrap_or_default().texts();
    let related = if related_block.is_empty() {
        String::new()
    } else {
        format!("{related_block}\n")
    };
    let fmt = t.output_format;
    let diff_title = t.diff_heading;

    // `<!-- opt-in -->` は、`--all` の絞り込み用の印。LLM には見せない。
    let prompt = recipe.prompt.replace(OPT_IN_MARKER, "");
    let base_prompt = if !spec_block.is_empty() && prompt.contains(SPEC_MARKER) {
        prompt.replace(SPEC_MARKER, spec_block)
    } else if !spec_block.is_empty() {
        format!("{}\n\n{spec_block}", prompt.trim_end())
    } else {
        prompt.replace(SPEC_MARKER, "").trim_end().to_string()
    };
    let instructions = if instructions_block.trim().is_empty() {
        String::new()
    } else {
        format!("{}\n\n", instructions_block.trim_end())
    };

    format!(
        "{base_prompt}\n\n{instructions}{}\n\n{}{diff_title}\n\n```diff\n{}```\n",
        fmt, related, diff_text
    )
}

pub fn compose_with_lang(recipe: &Recipe, related_block: &str, diff_text: &str, lang: &str) -> String {
    compose_with_lang_and_spec(recipe, related_block, "", diff_text, lang)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn valid_recipe_ids_are_ascii_alphanumerics_hyphen_and_underscore_up_to_40() {
        for ok in ["bugs", "tf-state", "my_recipe", "a", "A1", "x-_9", &"x".repeat(40)] {
            assert!(is_valid_recipe_id(ok), "{ok:?}");
        }
    }

    #[test]
    fn invalid_recipe_ids_are_rejected() {
        for bad in ["", "a b", " bugs", "bugs ", "a;b", "$(x)", "a/b", "a\\b", "a.b", "a:b", "日本語", "ｂｕｇｓ", "a\nb", &"x".repeat(41)] {
            assert!(!is_valid_recipe_id(bad), "{bad:?}");
        }
    }

    #[test]
    fn uppercase_passes_the_rule_but_matches_no_recipe_because_ids_are_lowercase() {
        // 規則は、フックの検査と同じ（大文字を通す）。読み込み側が小文字にするので、大文字の id は、観点に一致しない
        assert!(is_valid_recipe_id("Bugs"));
        assert!(find_with_lang(None, "Bugs", "ja").is_none());
        assert!(find_with_lang(None, "bugs", "ja").is_some());
    }

    #[test]
    fn every_builtin_recipe_id_is_a_valid_id_in_both_languages() {
        for lang in ["ja", "en"] {
            for r in list_with_lang(None, lang) {
                assert!(is_valid_recipe_id(&r.id), "{lang}: {}", r.id);
                assert_eq!(r.id, r.id.to_lowercase(), "組み込みの id は小文字: {lang}: {}", r.id);
            }
        }
    }

    #[test]
    fn the_opt_in_marker_sets_the_flag_and_nothing_else() {
        let r = parse("web", "repo", "# Web\n本文\n<!-- opt-in -->\n");
        assert!(r.opt_in);
        assert!(!r.needs_spec);
        assert!(!r.needs_related);
        assert!(!parse("web", "repo", "# Web\n本文\n").opt_in);
        // 完全一致だけを見る（綴りの違いは、観点の検査が警告する）
        assert!(!parse("web", "repo", "# Web\n<!--opt-in-->\n").opt_in);
        assert!(!parse("web", "repo", "# Web\n<!-- OPT-IN -->\n").opt_in);
    }

    #[test]
    fn the_opt_in_marker_is_not_shown_to_the_model() {
        let r = parse("web", "repo", "# Web\n本文\n<!-- opt-in -->\nフッター");
        for spec in ["", "## 設計書\n認証仕様"] {
            let composed = compose_with_lang_and_spec(&r, "", spec, "diff_content", "ja");
            assert!(!composed.contains("opt-in"), "spec={spec:?}");
            assert!(composed.contains("本文"));
            assert!(composed.contains("diff_content"));
        }
    }

    #[test]
    fn the_opt_in_marker_next_to_other_markers_leaves_them_working_and_never_reaches_the_model() {
        let spec = "## 設計書\n認証仕様";
        let cases = [
            // 印が、`<!-- spec -->` の直後（同じ行）にある
            "# 基準\n前置き\n<!-- spec --><!-- opt-in -->\nフッター",
            // 印が、`<!-- spec -->` の直前にある
            "# 基準\n前置き\n<!-- opt-in --><!-- spec -->\nフッター",
            // `<!-- related -->` と同じ行にある（空白あり）
            "# 基準\n<!-- related --> <!-- opt-in -->\n前置き\n<!-- spec -->\nフッター",
            // 本文の途中（印が文の間にある）
            "# 基準\n前置き<!-- opt-in -->つづき\n<!-- spec -->\nフッター",
        ];
        for text in cases {
            let r = parse("x", "builtin", text);
            assert!(r.opt_in && r.needs_spec, "{text:?}");
            // 設計書あり: 差し込み位置に入り、印は残らない
            let with = compose_with_lang_and_spec(&r, "", spec, "diff_content", "ja");
            assert!(!with.contains("opt-in"), "{text:?}: {with}");
            assert_eq!(with.matches("認証仕様").count(), 1, "{text:?}");
            assert!(!with.contains("<!-- spec -->"), "{text:?}");
            assert!(with.contains("前置き") && with.contains("フッター") && with.contains("diff_content"), "{text:?}");
            // 設計書なし: spec の印も opt-in の印も残らない
            let without = compose_with_lang_and_spec(&r, "", "", "diff_content", "ja");
            assert!(!without.contains("opt-in") && !without.contains("<!-- spec -->"), "{text:?}: {without}");
        }
    }

    #[test]
    fn the_opt_in_marker_written_more_than_once_never_reaches_the_model() {
        // 同じ印が 2 回以上ある本文（別の行・同じ行・設計書の印をはさむ）。1 件だけ消す実装に変わると、ここで落ちる
        let cases = [
            "# 基準\n<!-- opt-in -->\n前置き\n<!-- opt-in -->\n<!-- spec -->\nフッター",
            "# 基準\n前置き<!-- opt-in --><!-- opt-in -->つづき\n<!-- spec -->\nフッター",
            "# 基準\n<!-- opt-in --> 前置き <!-- spec --> <!-- opt-in -->\nフッター\n<!-- opt-in -->",
        ];
        for text in cases {
            let r = parse("x", "builtin", text);
            assert!(r.opt_in, "{text:?}");
            for spec in ["", "## 設計書\n認証仕様"] {
                let composed = compose_with_lang_and_spec(&r, "", spec, "diff_content", "ja");
                assert!(!composed.contains("opt-in"), "{text:?} spec={spec:?}: {composed}");
                assert!(composed.contains("フッター") && composed.contains("diff_content"), "{text:?}");
            }
        }
    }

    #[test]
    fn the_all_run_leaves_out_opt_in_recipes_and_conventions_but_keeps_the_rest() {
        let plain = parse("bugs", "builtin", "# バグ\n本文");
        let opt = parse("web", "repo", "# Web\n<!-- opt-in -->\n本文");
        let conv = parse(crate::conventions::RECIPE_ID, "builtin", "# 規約\n本文");
        let ids: Vec<String> = for_all_run(vec![plain, opt, conv]).into_iter().map(|r| r.id).collect();
        assert_eq!(ids, vec!["bugs".to_string()]);
    }

    #[test]
    fn only_the_targeted_security_recipes_are_opt_in_among_the_builtins() {
        // 既存の組み込み観点の動きを変えない（要件 4）。組み込みに opt-in を足すときは、この一覧を意図して直す。
        let expected = ["security-web", "security-desktop", "security-llm", "security-oauth", "security-auth"];
        for lang in ["ja", "en"] {
            let mut got: Vec<String> = list_with_lang(None, lang).into_iter().filter(|r| r.opt_in).map(|r| r.id).collect();
            got.sort();
            let mut want: Vec<String> = expected.iter().map(|s| s.to_string()).collect();
            want.sort();
            assert_eq!(got, want, "{lang}");
        }
    }

    #[test]
    fn the_all_run_skips_every_targeted_security_recipe_but_keeps_security() {
        for lang in ["ja", "en"] {
            let ids: Vec<String> = for_all_run(list_with_lang(None, lang)).into_iter().map(|r| r.id).collect();
            assert!(ids.contains(&"security".to_string()), "{lang}");
            assert!(!ids.iter().any(|i| i.starts_with("security-")), "{lang}: {ids:?}");
        }
    }

    #[test]
    fn an_opt_in_recipe_can_still_be_found_by_name() {
        let list = list_with_files(&[("web".into(), "# Web\n<!-- opt-in -->\n本文".into())], "ja");
        assert!(list.iter().any(|r| r.id == "web" && r.opt_in));
        assert!(!for_all_run(list).iter().any(|r| r.id == "web"));
    }

    #[test]
    fn parses_recipe_with_spec_marker() {
        let r = parse("spec", "builtin", "# 基準との一致\n本文\n<!-- spec -->\n");
        assert_eq!(r.id, "spec");
        assert!(r.needs_spec);
        assert!(!r.needs_related);
    }

    #[test]
    fn composes_with_spec_block_replacing_marker() {
        let r = parse("spec", "builtin", "# 基準\n本文\n<!-- spec -->\nフッター");
        let composed = compose_with_lang_and_spec(&r, "", "## 設計書\n認証仕様", "diff_content", "ja");
        assert!(composed.contains("## 設計書\n認証仕様"));
        assert!(!composed.contains("<!-- spec -->"));
        assert!(composed.contains("diff_content"));
    }

    #[test]
    fn composes_without_marker_puts_spec_before_diff() {
        // マーカーが無いレシピに設計書を渡した場合
        let r = parse("general", "builtin", "# 一般レビュー\n本文");
        let composed = compose_with_lang_and_spec(&r, "", "## 付加設計書\n仕様", "+code", "ja");
        assert!(composed.contains("## 付加設計書\n仕様"));
        // 設計書が差分見出し（## 差分）より前に配置されていること
        let spec_pos = composed.find("## 付加設計書\n仕様").unwrap();
        let diff_pos = composed.find("## 差分").unwrap();
        assert!(spec_pos < diff_pos);
    }

    #[test]
    fn composes_with_marker_and_empty_spec_removes_marker() {
        // マーカーがあり設計書が空の場合、マーカーが除去されること
        let r = parse("spec", "builtin", "# 基準\n本文\n<!-- spec -->\nフッター");
        let composed = compose_with_lang_and_spec(&r, "", "", "diff_content", "ja");
        assert!(!composed.contains("<!-- spec -->"));
        assert!(composed.contains("フッター"));
    }

    #[test]
    fn compose_checked_rejects_empty_spec_when_needed() {
        // 設計書が必要なレシピで設計書が空なら Err
        let r = parse("spec", "builtin", "# 基準\n本文\n<!-- spec -->\n");
        let err = compose_with_lang_and_spec_checked(&r, "", "", "diff", "ja").unwrap_err();
        assert!(err.contains("設計書"));

        // 空白のみでも Err
        let err_space = compose_with_lang_and_spec_checked(&r, "", "   \n\t  ", "diff", "ja").unwrap_err();
        assert!(err_space.contains("設計書"));

        // 設計書があれば Ok
        let ok = compose_with_lang_and_spec_checked(&r, "", "## 仕様", "diff", "ja").unwrap();
        assert!(ok.contains("## 仕様"));
    }

    #[test]
    fn builtin_recipes_include_spec() {
        let recipes = list_with_lang(None, "ja");
        let spec = recipes.iter().find(|r| r.id == "spec");
        assert!(spec.is_some());
        assert!(spec.unwrap().needs_spec);
    }

    #[test]
    fn instructions_go_after_the_body_and_spec_and_before_the_output_format() {
        let r = parse("bugs", "builtin", "# バグ\n本文\n");
        let block = "## パスごとの指示 `sql`（対象: a.sql）\n\n破壊的変更を見る\n";
        let composed = compose_with_instructions(&r, "", "## 設計書\n仕様", block, "diff_content", "ja");
        let body = composed.find("本文").unwrap();
        let spec = composed.find("## 設計書").unwrap();
        let ins = composed.find("## パスごとの指示").unwrap();
        let fmt = composed.find(crate::i18n::Lang::Ja.texts().output_format).unwrap();
        let diff = composed.find("## 差分").unwrap();
        assert!(body < spec && spec < ins && ins < fmt && fmt < diff);
    }

    #[test]
    fn no_instructions_leaves_the_prompt_exactly_as_before() {
        let r = parse("bugs", "builtin", "# バグ\n本文\n");
        let before = compose_with_lang_and_spec(&r, "関連\n", "", "diff", "ja");
        assert_eq!(compose_with_instructions(&r, "関連\n", "", "", "diff", "ja"), before);
        assert_eq!(compose_with_instructions(&r, "関連\n", "", "  \n", "diff", "ja"), before, "空白だけの指示は足さない");
    }

    #[test]
    fn instructions_do_not_change_the_number_of_prompts() {
        // 指示は、いまのプロンプトの文字列に足すだけ。観点ごとに 1 つのプロンプトを返す形は変わらない。
        let r = parse("bugs", "builtin", "# バグ\n本文\n");
        let with = compose_with_instructions(&r, "", "", "## 指示\n\nx\n", "d", "ja");
        let without = compose_with_instructions(&r, "", "", "", "d", "ja");
        assert_eq!(with.matches("## 差分").count(), without.matches("## 差分").count());
        assert!(with.len() > without.len());
    }

    #[test]
    fn list_gated_uses_the_repo_recipes_only_when_allowed() {
        use crate::trust::{Gate, RepoFiles, State};
        let files = RepoFiles {
            recipes: vec![("bugs".into(), "# 上書きした bugs\n".into()), ("mine".into(), "# 自分の観点\n".into())],
            instructions: Vec::new(),
        };
        let gate = |state: State| {
            let mut g = Gate::open(Path::new("/nonexistent-data"), "/r", Path::new("/nonexistent-repo"));
            g.files = files.clone();
            g.state = state;
            g
        };
        let (open, skipped) = list_gated(&gate(State::Trusted), "ja");
        assert!(skipped.is_empty());
        assert_eq!(open.iter().find(|r| r.id == "bugs").unwrap().source, "repo");
        assert!(open.iter().any(|r| r.id == "mine"));

        for st in [State::NeverConfirmed, State::Changed, State::Unreadable(crate::trust::TrustError::Serialize { cause: "x".into() })] {
            let (closed, skipped) = list_gated(&gate(st), "ja");
            assert_eq!(closed.iter().find(|r| r.id == "bugs").unwrap().source, "builtin", "組み込みと同じ id は、組み込みを使う");
            assert!(!closed.iter().any(|r| r.id == "mine"), "リポジトリにしかない id は、使わない");
            assert_eq!(skipped, vec!["mine".to_string()], "使わなかった id を返す");
        }
    }
}
