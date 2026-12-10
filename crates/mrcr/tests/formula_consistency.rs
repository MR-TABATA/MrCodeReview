//! Homebrew の formula（`homebrew/mrcr.rb`）と README の版が、食い違っていないかを確かめる（ネットワークは使わない）。
//!
//! 配布物の sha256 が実物と合うかは、ネットワークが要るので、`scripts/verify-formula.sh`（公開後・formula を変えたとき）が見る。
//! ここで見るのは、書き間違いで、利用者が `brew install` や `npx` で入れられなくなる食い違い:
//! - formula の `version`・url・`test do` の版が、同じ版を指している
//! - sha256 が 64 桁の 16 進である（切れた・余計な文字が入った、を見つける）
//! - README（英・日）の `@mr-tabata/mrcr@<版>` が、formula の版と一致する
//! - formula の版が、`crates/mrcr` の Cargo の版より新しくない（まだ出していない版を指さない）
//!
//! formula は、版を上げて公開した「あと」に更新する流れなので、Cargo の版との完全一致は求めない。

use std::path::PathBuf;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn read(rel: &str) -> String {
    std::fs::read_to_string(root().join(rel)).unwrap_or_else(|e| panic!("{rel} を読めません: {e}"))
}

/// `key "値"`（Cargo.toml の `key = "値"` も可）の形の行から、最初の値を取る（行頭の空白は許す）。
fn quoted(src: &str, key: &str) -> Option<String> {
    src.lines().find_map(|l| {
        let l = l.trim_start();
        let rest = l.strip_prefix(key)?.trim_start();
        let rest = rest.strip_prefix('=').map_or(rest, str::trim_start);
        let rest = rest.strip_prefix('"')?;
        Some(rest[..rest.find('"')?].to_string())
    })
}

fn parse_ver(v: &str) -> Option<(u64, u64, u64)> {
    let mut it = v.split('.');
    let t = (it.next()?.parse().ok()?, it.next()?.parse().ok()?, it.next()?.parse().ok()?);
    it.next().is_none().then_some(t)
}

/// 食い違いの一覧（空なら、問題なし）。
fn problems(formula: &str, readmes: &[(&str, &str)], cargo_version: &str) -> Vec<String> {
    let mut out = Vec::new();
    let Some(version) = quoted(formula, "version") else {
        return vec!["formula に version の行が見つかりません".into()];
    };
    let Some(parsed) = parse_ver(&version) else {
        return vec![format!("formula の version「{version}」が、数字 3 つの形（例: 2.6.0）ではありません")];
    };

    match quoted(formula, "url") {
        None => out.push("formula に url の行が見つかりません".into()),
        Some(url) => {
            let want = format!("/download/v{version}/mrcr-{version}-macos.zip");
            if !url.ends_with(&want) {
                out.push(format!("formula の url「{url}」が、version「{version}」の配布物（…{want}）を指していません"));
            }
        }
    }

    match quoted(formula, "sha256") {
        None => out.push("formula に sha256 の行が見つかりません".into()),
        Some(sha) => {
            if sha.len() != 64 || !sha.chars().all(|c| matches!(c, '0'..='9' | 'a'..='f')) {
                out.push(format!("formula の sha256「{sha}」が、64 桁の 16 進（小文字）ではありません"));
            }
        }
    }

    let test_line = format!("assert_match \"mrcr {version}\"");
    if !formula.contains(&test_line) {
        out.push(format!("formula の test do に「{test_line}」がありません（版が version と違う可能性）"));
    }

    for (name, text) in readmes {
        let marker = "@mr-tabata/mrcr@";
        let mut found = 0;
        for (i, _) in text.match_indices(marker) {
            found += 1;
            let ver: String = text[i + marker.len()..].chars().take_while(|c| c.is_ascii_digit() || *c == '.').collect();
            let ver = ver.trim_end_matches('.').to_string();
            if ver != version {
                out.push(format!("{name} の「{marker}{ver}」が、formula の版 {version} と違います"));
            }
        }
        if found == 0 {
            out.push(format!("{name} に「{marker}<版>」が 1 つもありません（この検査が何も見ていない）"));
        }
    }

    match parse_ver(cargo_version) {
        None => out.push(format!("crates/mrcr/Cargo.toml の版「{cargo_version}」を読めません")),
        Some(c) if parsed > c => out.push(format!("formula の版 {version} が、Cargo の版 {cargo_version} より新しい（まだ出していない版を指しています）")),
        Some(_) => {}
    }
    out
}

fn cargo_version() -> String {
    quoted(&read("crates/mrcr/Cargo.toml"), "version").expect("crates/mrcr/Cargo.toml に version がありません")
}

#[test]
fn formula_and_readmes_agree_on_the_version() {
    let formula = read("homebrew/mrcr.rb");
    let en = read("README.md");
    let ja = read("README.ja.md");
    let p = problems(&formula, &[("README.md", &en), ("README.ja.md", &ja)], &cargo_version());
    assert!(p.is_empty(), "formula と README の食い違い:\n- {}", p.join("\n- "));
}

#[cfg(test)]
mod catches {
    use super::*;

    const OK: &str = r##"
  url "https://github.com/MR-TABATA/MrCodeReview/releases/download/v2.6.0/mrcr-2.6.0-macos.zip"
  sha256 "4781f55c16929b3e0243bbcb935873eb24d52cf29bf724a650b9fed95b1b2bd2"
  version "2.6.0"
    assert_match "mrcr 2.6.0", shell_output("#{bin}/mrcr --version")
"##;
    const README: &str = "npx @mr-tabata/mrcr@2.6.0 --help\n\"@mr-tabata/mrcr@2.6.0\"";

    fn p(formula: &str, readme: &str, cargo: &str) -> Vec<String> {
        problems(formula, &[("README.md", readme)], cargo)
    }

    #[test]
    fn a_consistent_set_passes() {
        assert!(p(OK, README, "2.6.0").is_empty());
        assert!(p(OK, README, "2.7.0").is_empty(), "formula が Cargo より古いのは、公開後に formula を更新する流れなので、問題ではない");
    }

    #[test]
    fn a_readme_left_on_the_old_version_is_caught() {
        let r = README.replace("2.6.0", "2.5.0");
        let v = p(OK, &r, "2.6.0");
        assert_eq!(v.len(), 2, "{v:?}");
        assert!(v[0].contains("README.md") && v[0].contains("2.5.0"));
    }

    #[test]
    fn a_version_changed_without_the_url_or_the_test_is_caught() {
        let f = OK.replace("version \"2.6.0\"", "version \"2.7.0\"");
        let v = p(&f, &README.replace("2.6.0", "2.7.0"), "2.7.0");
        assert!(v.iter().any(|m| m.contains("url")), "{v:?}");
        assert!(v.iter().any(|m| m.contains("test do")), "{v:?}");
    }

    #[test]
    fn a_mangled_sha256_is_caught() {
        let cut = OK.replace("2bd2\"", "2bd\"");
        assert!(p(&cut, README, "2.6.0").iter().any(|m| m.contains("sha256")));
        let upper = OK.replace("4781f55c", "4781F55C");
        assert!(p(&upper, README, "2.6.0").iter().any(|m| m.contains("sha256")));
    }

    #[test]
    fn a_formula_ahead_of_cargo_is_caught() {
        let f = OK.replace("2.6.0", "2.60.0");
        assert!(p(&f, &README.replace("2.6.0", "2.60.0"), "2.6.0").iter().any(|m| m.contains("まだ出していない")));
    }

    #[test]
    fn a_readme_with_no_version_at_all_is_caught() {
        assert!(p(OK, "no npx line here", "2.6.0").iter().any(|m| m.contains("1 つもありません")));
    }
}
