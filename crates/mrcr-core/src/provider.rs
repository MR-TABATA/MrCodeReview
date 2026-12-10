use crate::byok;
use crate::i18n::{fill, Lang};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::time::Duration;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Usage {
    pub input_tokens: Option<u64>,
    pub output_tokens: Option<u64>,
    pub cache_read_tokens: Option<u64>,
    pub cache_write_tokens: Option<u64>,
}

#[derive(Debug, Clone)]
pub struct LlmResponse {
    pub text: String,
    pub model: String,
    pub usage: Usage,
    pub cost_usd: Option<f64>,
    pub raw: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProviderInfo {
    pub id: String,
    pub label: String,
    pub note: String,
}

pub trait Provider: Send + Sync {
    fn info(&self) -> ProviderInfo;
    fn run(&self, prompt: &str) -> Result<LlmResponse, String>;
}

pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(300);
pub const ANTHROPIC_ENDPOINT: &str = "https://api.anthropic.com/v1/messages";

pub struct AnthropicApi {
    pub model: String,
    pub max_tokens: u64,
    pub timeout: Duration,
    pub endpoint: String,
    pub api_key: Option<String>,
    /// エラー文・案内の言語（実行の言語）。
    pub lang: Lang,
}

impl AnthropicApi {
    pub fn new(cfg: byok::Config, timeout: Duration, api_key: Option<String>) -> Self {
        AnthropicApi {
            model: cfg.model,
            max_tokens: cfg.max_tokens,
            timeout,
            endpoint: ANTHROPIC_ENDPOINT.into(),
            api_key,
            lang: Lang::Ja,
        }
    }

    pub fn with_lang(mut self, lang: Lang) -> Self {
        self.lang = lang;
        self
    }

    fn key(&self) -> Result<String, String> {
        self.api_key
            .clone()
            .ok_or_else(|| self.lang.texts().provider.core_key_missing.to_string())
    }
}

impl Provider for AnthropicApi {
    fn info(&self) -> ProviderInfo {
        ProviderInfo {
            id: "anthropic-api".into(),
            label: "Anthropic API".into(),
            note: fill(self.lang.texts().provider.model_note, &[("model", &self.model)]),
        }
    }

    fn run(&self, prompt: &str) -> Result<LlmResponse, String> {
        let key = self.key()?;
        let body = serde_json::json!({
            "model": self.model,
            "max_tokens": self.max_tokens,
            "messages": [{ "role": "user", "content": prompt }]
        });

        let resp = ureq::post(&self.endpoint)
            .timeout(self.timeout)
            .set("x-api-key", &key)
            .set("anthropic-version", "2023-06-01")
            .set("content-type", "application/json")
            .send_json(&body)
            .map_err(|e| fill(self.lang.texts().provider.core_request_failed, &[("e", &e.to_string())]))?;

        let text = resp
            .into_string()
            .map_err(|e| fill(self.lang.texts().provider.core_read_failed, &[("e", &e.to_string())]))?;
        parse_anthropic(&text, self.max_tokens, self.lang)
    }
}

fn parse_anthropic(body: &str, _max_tokens: u64, lang: Lang) -> Result<LlmResponse, String> {
    let pt = &lang.texts().provider;
    let v: Value = serde_json::from_str(body).map_err(|e| fill(pt.core_json_failed, &[("e", &e.to_string())]))?;
    if v["type"] == "error" {
        let msg = v["error"]["message"].as_str().unwrap_or(pt.core_api_error);
        return Err(msg.to_string());
    }

    let text = v["content"]
        .as_array()
        .and_then(|arr| arr.iter().find(|c| c["type"] == "text"))
        .and_then(|c| c["text"].as_str())
        .ok_or_else(|| pt.core_no_text.to_string())?
        .to_string();

    let model = v["model"].as_str().unwrap_or("").to_string();
    let usage = Usage {
        input_tokens: v["usage"]["input_tokens"].as_u64(),
        output_tokens: v["usage"]["output_tokens"].as_u64(),
        cache_read_tokens: v["usage"]["cache_read_input_tokens"].as_u64(),
        cache_write_tokens: v["usage"]["cache_creation_input_tokens"].as_u64(),
    };

    Ok(LlmResponse {
        text,
        model,
        usage,
        cost_usd: None,
        raw: body.to_string(),
    })
}

pub struct Mock;

impl Provider for Mock {
    fn info(&self) -> ProviderInfo {
        ProviderInfo {
            id: "mock".into(),
            label: "Mock Provider".into(),
            note: "テスト用モック".into(),
        }
    }

    fn run(&self, _prompt: &str) -> Result<LlmResponse, String> {
        // 試験用: 環境変数で返事を差し替えられる（壊れた返事の試験のため）。`--mock` のときだけ使われる。
        // n 回目の呼び出しには `MRCR_MOCK_RESPONSE_<n>`（1 始まり）を優先し、無ければ `MRCR_MOCK_RESPONSE`
        static CALLS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let n = CALLS.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;
        // 失敗の試験: n 回目に `MRCR_MOCK_ERROR_<n>`、または毎回 `MRCR_MOCK_ERROR` があれば、その文面で失敗する
        if let Ok(e) = std::env::var(format!("MRCR_MOCK_ERROR_{n}")).or_else(|_| std::env::var("MRCR_MOCK_ERROR")) {
            return Err(e);
        }
        if let Ok(custom) = std::env::var(format!("MRCR_MOCK_RESPONSE_{n}")).or_else(|_| std::env::var("MRCR_MOCK_RESPONSE")) {
            return Ok(LlmResponse {
                text: custom,
                model: "mock-model".into(),
                usage: Usage {
                    input_tokens: Some(100),
                    output_tokens: Some(50),
                    cache_read_tokens: None,
                    cache_write_tokens: None,
                },
                cost_usd: None,
                raw: String::new(),
            });
        }
        let text = r#"{
            "findings": [
                {
                    "file": "DEVELOPING.md",
                    "line": 1,
                    "severity": "medium",
                    "title": "（モック）追加された行の確認",
                    "detail": "モックの応答です。引用は実際の差分にあります。",
                    "evidence": "- 名前が `MrkCodeReview-dev`（窓・メニュー。Pro 殻の `productName` の末尾に `-dev`）。キーチェーンの項目も別（`com.hitoshi.mrcodereview.dev`）で、配布版の API キーと混ざらない。"
                },
                {
                    "file": "DEVELOPING.md",
                    "line": 2,
                    "severity": "high",
                    "title": "（モック）根拠不一致の見本",
                    "detail": "モックの応答です。この引用は差分に存在しないので「根拠不一致」と出るはずです。",
                    "evidence": "eval(request.body.code)"
                }
            ]
        }"#;

        Ok(LlmResponse {
            text: text.into(),
            model: "mock-model".into(),
            usage: Usage {
                input_tokens: Some(100),
                output_tokens: Some(50),
                cache_read_tokens: None,
                cache_write_tokens: None,
            },
            cost_usd: None,
            raw: text.into(),
        })
    }
}
