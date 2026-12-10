use crate::i18n::{fill, Lang};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub const FILE: &str = "byok.json";
pub const DEFAULT_MODEL: &str = "claude-sonnet-5-5";
pub const DEFAULT_MAX_TOKENS: u64 = 8192;
pub const MAX_TOKENS_RANGE: (u64, u64) = (256, 64_000);

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub model: String,
    pub max_tokens: u64,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            model: DEFAULT_MODEL.into(),
            max_tokens: DEFAULT_MAX_TOKENS,
        }
    }
}

/// LLM 設定の失敗。表示の言語は、画面に出す直前（`message`）で決める。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ByokError {
    ModelLen,
    ModelChars,
    TokensRange { lo: u64, hi: u64 },
    ReadFile { path: String, cause: String },
    BadFile { path: String, cause: String },
    /// 設定ファイルの中身の検査の失敗（ファイル名つき）
    InFile { path: String, inner: Box<ByokError> },
    Mkdir { cause: String },
    Serialize { cause: String },
    Write { cause: String },
    Replace { cause: String },
}

impl ByokError {
    pub fn message(&self, lang: Lang) -> String {
        let t = &lang.texts().byok;
        match self {
            ByokError::ModelLen => t.model_len.to_string(),
            ByokError::ModelChars => t.model_chars.to_string(),
            ByokError::TokensRange { lo, hi } => fill(t.tokens_range, &[("lo", &lo.to_string()), ("hi", &hi.to_string()), ("default", &DEFAULT_MAX_TOKENS.to_string())]),
            ByokError::ReadFile { path, cause } => fill(t.read_file, &[("path", path), ("cause", cause)]),
            ByokError::BadFile { path, cause } => fill(t.bad_file, &[("path", path), ("cause", cause)]),
            ByokError::InFile { path, inner } => fill(t.in_file, &[("path", path), ("inner", &inner.message(lang))]),
            ByokError::Mkdir { cause } => fill(t.mkdir, &[("cause", cause)]),
            ByokError::Serialize { cause } => fill(t.serialize, &[("cause", cause)]),
            ByokError::Write { cause } => fill(t.write, &[("cause", cause)]),
            ByokError::Replace { cause } => fill(t.replace, &[("cause", cause)]),
        }
    }

    /// 日本語で文にする。呼び出し元をまだ型にしていない所だけで使う（`grep into_ja`）。
    pub fn into_ja(self) -> String {
        self.message(Lang::Ja)
    }
}

pub fn path(dir: &Path) -> PathBuf {
    dir.join(FILE)
}

pub fn validate(c: &Config) -> Result<(), ByokError> {
    let m = c.model.as_str();
    if m.is_empty() || m.len() > 100 {
        return Err(ByokError::ModelLen);
    }
    if !m.chars().all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '-' | '.' | '_' | ':')) {
        return Err(ByokError::ModelChars);
    }
    let (lo, hi) = MAX_TOKENS_RANGE;
    if c.max_tokens < lo || c.max_tokens > hi {
        return Err(ByokError::TokensRange { lo, hi });
    }
    Ok(())
}

pub fn load(dir: &Path) -> Result<Config, ByokError> {
    let p = path(dir);
    let text = match std::fs::read_to_string(&p) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Config::default()),
        Err(e) => return Err(ByokError::ReadFile { path: p.display().to_string(), cause: e.to_string() }),
    };
    let c: Config = serde_json::from_str(&text).map_err(|e| ByokError::BadFile { path: p.display().to_string(), cause: e.to_string() })?;
    validate(&c).map_err(|e| ByokError::InFile { path: p.display().to_string(), inner: Box::new(e) })?;
    Ok(c)
}

pub fn save(dir: &Path, c: &Config) -> Result<(), ByokError> {
    validate(c)?;
    std::fs::create_dir_all(dir).map_err(|e| ByokError::Mkdir { cause: e.to_string() })?;
    let p = path(dir);
    let tmp = dir.join(format!("{FILE}.tmp"));
    let text = serde_json::to_string_pretty(c).map_err(|e| ByokError::Serialize { cause: e.to_string() })?;
    std::fs::write(&tmp, text + "\n").map_err(|e| ByokError::Write { cause: e.to_string() })?;
    std::fs::rename(&tmp, &p).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        ByokError::Replace { cause: e.to_string() }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("mrcr-byok-test-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn validate_model_name_rules() {
        // 正常な文字種
        assert!(validate(&Config { model: "claude-3-5-sonnet-20241022".into(), max_tokens: 8192 }).is_ok());
        assert!(validate(&Config { model: "model_with.dots:and-dashes".into(), max_tokens: 8192 }).is_ok());
        assert!(validate(&Config { model: "a".repeat(100), max_tokens: 8192 }).is_ok());

        // 不正な文字種・長さ
        assert!(validate(&Config { model: "".into(), max_tokens: 8192 }).is_err());
        assert!(validate(&Config { model: "a".repeat(101), max_tokens: 8192 }).is_err());
        assert!(validate(&Config { model: "claude sonnet".into(), max_tokens: 8192 }).is_err());
        assert!(validate(&Config { model: "クロード".into(), max_tokens: 8192 }).is_err());
        assert!(validate(&Config { model: "model/with/slashes".into(), max_tokens: 8192 }).is_err());
        assert!(validate(&Config { model: "model@home".into(), max_tokens: 8192 }).is_err());
    }

    #[test]
    fn validate_max_tokens_boundaries() {
        // 境界値の内側（Ok）
        assert!(validate(&Config { model: "valid-model".into(), max_tokens: 256 }).is_ok());
        assert!(validate(&Config { model: "valid-model".into(), max_tokens: 64_000 }).is_ok());

        // 境界値の外側（Err）
        assert!(validate(&Config { model: "valid-model".into(), max_tokens: 255 }).is_err());
        assert!(validate(&Config { model: "valid-model".into(), max_tokens: 64_001 }).is_err());
        assert!(validate(&Config { model: "valid-model".into(), max_tokens: 0 }).is_err());
    }

    #[test]
    fn load_fallback_on_missing_file() {
        let d = scratch("missing");
        let loaded = load(&d).unwrap();
        assert_eq!(loaded, Config::default());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn load_abnormal_handling_for_corrupt_and_invalid_json() {
        let d = scratch("corrupt");
        let p = path(&d);

        // 不正な構文の JSON
        std::fs::write(&p, "{ invalid json").unwrap();
        let err = load(&d).unwrap_err().into_ja();
        assert!(err.contains("byok.json"));

        // 未知のキーが含まれる JSON (deny_unknown_fields)
        std::fs::write(&p, r#"{"api_key": "sk-ant-test"}"#).unwrap();
        let err2 = load(&d).unwrap_err().into_ja();
        assert!(err2.contains("byok.json"));

        // 境界値外のバリデーション違反 JSON
        std::fs::write(&p, r#"{"model": "valid", "max_tokens": 10}"#).unwrap();
        let err3 = load(&d).unwrap_err().into_ja();
        assert!(err3.contains("最大出力トークン"));

        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn save_and_load_round_trip_with_atomic_file_handling() {
        let d = scratch("save-atomic");
        let cfg = Config {
            model: "claude-3-7-sonnet".into(),
            max_tokens: 4096,
        };

        // 正常保存
        save(&d, &cfg).unwrap();
        assert_eq!(load(&d).unwrap(), cfg);
        // 一時ファイルが残っていないこと
        assert!(!d.join(format!("{FILE}.tmp")).exists());

        // バリデーションエラー時は保存されず一時ファイルも残らない
        let invalid = Config {
            model: "invalid model with spaces".into(),
            max_tokens: 4096,
        };
        assert!(save(&d, &invalid).is_err());
        // 元の正常な設定が維持されていること
        assert_eq!(load(&d).unwrap(), cfg);
        assert!(!d.join(format!("{FILE}.tmp")).exists());

        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn save_fails_on_unwritable_path_without_leaving_tmp_file() {
        let d = scratch("unwritable");
        // ファイルと同名のパスを作ってディレクトリ作成・書き込みを失敗させる
        let file_as_dir = d.join("not_a_dir");
        std::fs::write(&file_as_dir, "blocking file").unwrap();

        let cfg = Config::default();
        let err = save(&file_as_dir, &cfg);
        assert!(err.is_err());
        assert!(!file_as_dir.join(format!("{FILE}.tmp")).exists());

        let _ = std::fs::remove_dir_all(&d);
    }
}

#[cfg(test)]
mod message_tests {
    use super::*;
    use crate::i18n::Lang;

    /// 全種類の見本。新しい種類を足すと、下の `every_variant_has_a_sample` がコンパイルできなくなり、ここへの追加を忘れない。
    fn samples() -> Vec<ByokError> {
        vec![
            ByokError::ModelLen,
            ByokError::ModelChars,
            ByokError::TokensRange { lo: 7, hi: 9 },
            ByokError::ReadFile { path: "<path>".to_string(), cause: "<cause>".to_string() },
            ByokError::BadFile { path: "<path>".to_string(), cause: "<cause>".to_string() },
            ByokError::InFile { path: "<path>".to_string(), inner: Box::new(ByokError::ModelLen) },
            ByokError::Mkdir { cause: "<cause>".to_string() },
            ByokError::Serialize { cause: "<cause>".to_string() },
            ByokError::Write { cause: "<cause>".to_string() },
            ByokError::Replace { cause: "<cause>".to_string() },
        ]
    }

    #[allow(dead_code)]
    fn every_variant_has_a_sample(e: &ByokError) {
        match e {
            ByokError::ModelLen => (),
            ByokError::ModelChars => (),
            ByokError::TokensRange { .. } => (),
            ByokError::ReadFile { .. } => (),
            ByokError::BadFile { .. } => (),
            ByokError::InFile { .. } => (),
            ByokError::Mkdir { .. } => (),
            ByokError::Serialize { .. } => (),
            ByokError::Write { .. } => (),
            ByokError::Replace { .. } => (),
        }
    }

    fn has_japanese(s: &str) -> bool {
        s.chars().any(|c| ('\u{3040}'..='\u{30ff}').contains(&c) || ('\u{4e00}'..='\u{9fff}').contains(&c))
    }

    #[test]
    fn samples_cover_every_variant_once() {
        assert_eq!(samples().len(), 10);
        let kinds: std::collections::HashSet<_> = samples().iter().map(std::mem::discriminant).collect();
        assert_eq!(kinds.len(), 10, "見本が、全種類を 1 つずつ含む");
    }

    #[test]
    fn every_error_in_english_has_no_japanese_or_leftover_braces_and_shows_its_values() {
        for e in samples() {
            let m = e.message(Lang::En);
            assert!(!has_japanese(&m), "{e:?}: 英語に日本語が混ざっています: {m}");
            assert!(!m.contains('{') && !m.contains('}'), "{e:?}: 埋め忘れ: {m}");
            assert!(!m.trim().is_empty(), "{e:?}");
        }
    }

    #[test]
    fn every_error_in_japanese_matches_the_pinned_text() {
        let expected: &[&str] = &[
        "モデル名は、1〜100 文字で書いてください",
        "モデル名に使えない文字（空白・日本語・記号など）が入っています。英数字と - . _ : だけです",
        "最大出力トークンは、7〜9 の範囲で指定してください（初期値: 8192）",
        "<path> を読めません: <cause>",
        "<path> が正しくありません: <cause>",
        "<path>: モデル名は、1〜100 文字で書いてください",
        "保存先を作れません: <cause>",
        "<cause>",
        "書けません: <cause>",
        "保存できません: <cause>",
        ];
        let got: Vec<String> = samples().iter().map(|e| e.message(Lang::Ja)).collect();
        assert_eq!(got.len(), expected.len());
        for (g, x) in got.iter().zip(expected) {
            assert_eq!(g, x);
            assert!(!g.contains('{') && !g.contains('}'), "埋め忘れ: {g}");
        }
    }

    #[test]
    fn values_given_to_an_error_appear_in_its_message_in_both_languages() {
        for e in samples() {
            for lang in [Lang::Ja, Lang::En] {
                let m = e.message(lang);
                for tag in m_tags(&format!("{e:?}")) {
                    assert!(m.contains(&tag), "{e:?} ({lang:?}): {tag} が文に無い: {m}");
                }
            }
        }
    }

    /// デバッグ表示から、見本が入れた値（`<name>` と数）を拾う。
    fn m_tags(dbg: &str) -> Vec<String> {
        let mut v = Vec::new();
        let mut rest = dbg;
        while let Some(i) = rest.find("\"<") {
            let after = &rest[i + 1..];
            if let Some(j) = after.find(">\"") {
                v.push(after[..=j].to_string());
                rest = &after[j + 2..];
            } else {
                break;
            }
        }
        v
    }
}
