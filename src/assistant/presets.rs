//! The providers the assistant can call with a person's own key, and the
//! model lists they return (docs/requirements/usability.md, UX-43, UX-45).
//! Pure: the requests and replies are described here; sending them is
//! `provider` (desktop) and `web` (browser).

use serde_json::Value;

/// How a provider is spoken to.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Protocol {
    Anthropic,
    /// The OpenAI chat-completions protocol, which most others offer.
    OpenAi,
}

pub struct Preset {
    pub id: &'static str,
    pub name: &'static str,
    pub protocol: Protocol,
    /// The API root: chat is `{root}/chat/completions` (Anthropic:
    /// `{root}/messages`), models are `{root}/models`.
    pub root: &'static str,
    /// Where a person gets a key.
    pub key_page: &'static str,
    /// Used until the list has been fetched, and when it lacks the saved one.
    pub default_model: &'static str,
    /// One line on what the provider is good for.
    pub note: &'static str,
}

pub const PRESETS: &[Preset] = &[
    Preset {
        id: "anthropic",
        name: "Anthropic (Claude)",
        protocol: Protocol::Anthropic,
        root: "https://api.anthropic.com/v1",
        key_page: "https://console.anthropic.com/settings/keys",
        default_model: "claude-sonnet-5-5",
        note: crate::i18n::n_("Claude: the most careful with tools."),
    },
    Preset {
        id: "openai",
        name: "OpenAI",
        protocol: Protocol::OpenAi,
        root: "https://api.openai.com/v1",
        key_page: "https://platform.openai.com/api-keys",
        default_model: "gpt-5.4-mini",
        note: crate::i18n::n_("GPT models."),
    },
    Preset {
        id: "gemini",
        name: "Google Gemini",
        protocol: Protocol::OpenAi,
        root: "https://generativelanguage.googleapis.com/v1beta/openai",
        key_page: "https://aistudio.google.com/apikey",
        default_model: "gemini-2.5-flash",
        note: crate::i18n::n_("Fast and inexpensive; a free tier in Google AI Studio."),
    },
    Preset {
        id: "openrouter",
        name: "OpenRouter",
        protocol: Protocol::OpenAi,
        root: "https://openrouter.ai/api/v1",
        key_page: "https://openrouter.ai/keys",
        default_model: "openai/gpt-5.4-mini",
        note: crate::i18n::n_("One key for hundreds of models, many of them inexpensive."),
    },
    Preset {
        id: "deepseek",
        name: "DeepSeek",
        protocol: Protocol::OpenAi,
        root: "https://api.deepseek.com",
        key_page: "https://platform.deepseek.com/api_keys",
        default_model: "deepseek-chat",
        note: crate::i18n::n_("Very low prices. Servers in China."),
    },
    Preset {
        id: "qwen",
        name: "Qwen (Alibaba)",
        protocol: Protocol::OpenAi,
        root: "https://dashscope-intl.aliyuncs.com/compatible-mode/v1",
        key_page: "https://www.alibabacloud.com/help/en/model-studio/get-api-key",
        default_model: "qwen-plus",
        note: crate::i18n::n_("Alibaba's models, international endpoint."),
    },
    Preset {
        id: "moonshot",
        name: "Kimi (Moonshot)",
        protocol: Protocol::OpenAi,
        root: "https://api.moonshot.ai/v1",
        key_page: "https://platform.moonshot.ai/console/api-keys",
        default_model: "kimi-k2-turbo-preview",
        note: crate::i18n::n_("Kimi models, strong with tools."),
    },
    Preset {
        id: "zhipu",
        name: "GLM (Z.ai)",
        protocol: Protocol::OpenAi,
        root: "https://api.z.ai/api/paas/v4",
        key_page: "https://z.ai/manage-apikey/apikey-list",
        default_model: "glm-4.6",
        note: crate::i18n::n_("Zhipu's GLM models."),
    },
];

pub fn preset(id: &str) -> Option<&'static Preset> {
    PRESETS.iter().find(|p| p.id == id)
}

/// The API root of an OpenAI-compatible server the person typed: no
/// trailing slash, and `/v1` added when only a host was given.
pub fn api_root(url: &str) -> String {
    let u = url.trim().trim_end_matches('/');
    let after_scheme = u.split_once("://").map_or(u, |(_, r)| r);
    if after_scheme.contains('/') {
        u.to_string()
    } else {
        format!("{u}/v1")
    }
}

/// The provider id of a server on this computer, which the browser may
/// call too (its policy allows 127.0.0.1 and localhost).
pub const LOCAL: &str = "localhost";

/// Servers people run on their own computer: name and usual port.
pub const LOCAL_SERVERS: &[(&str, u16)] =
    &[("Ollama", 11434), ("LM Studio", 1234), ("llama.cpp", 8080)];

/// The API root of the local server at `port`.
pub fn local_root(port: u16) -> String {
    format!("http://127.0.0.1:{port}/v1")
}

/// The port in a saved server address, if it is one on this computer.
pub fn local_port(url: &str) -> Option<u16> {
    let rest = url.trim().strip_prefix("http://")?;
    let (host, tail) = rest.split_once(':')?;
    if host != "127.0.0.1" && host != "localhost" {
        return None;
    }
    tail.split('/').next()?.parse().ok()
}

/// A model a provider offers.
#[derive(Clone, Debug, PartialEq)]
pub struct ModelInfo {
    pub id: String,
    /// Larger is newer (for ordering).
    pub created: i64,
}

/// A request for the model list.
#[derive(Clone, Debug, PartialEq)]
pub struct ListRequest {
    pub url: String,
    pub headers: Vec<(&'static str, String)>,
}

pub fn list_request(protocol: Protocol, root: &str, key: &str) -> ListRequest {
    let root = root.trim_end_matches('/');
    match protocol {
        Protocol::Anthropic => ListRequest {
            url: format!("{root}/models?limit=100"),
            headers: vec![
                ("x-api-key", key.to_string()),
                ("anthropic-version", "2023-06-01".into()),
                // Anthropic asks for this to allow calls from a page.
                ("anthropic-dangerous-direct-browser-access", "true".into()),
            ],
        },
        Protocol::OpenAi => ListRequest {
            url: format!("{root}/models"),
            headers: if key.is_empty() {
                Vec::new()
            } else {
                vec![("Authorization", format!("Bearer {key}"))]
            },
        },
    }
}

/// Kinds of model that cannot hold a conversation with tools.
const NOT_CHAT: &[&str] = &[
    "embed",
    "whisper",
    "tts",
    "dall-e",
    "moderation",
    "davinci",
    "babbage",
    "audio",
    "realtime",
    "transcribe",
    "diarize",
    "image",
    "imagen",
    "veo",
    "rerank",
    "guard",
    "aqa",
    "learnlm",
    "codex",
    "instruct",
    "search",
    "deep-research",
    "computer-use",
    "live",
];

/// The chat models of a list reply, newest first.
pub fn parse_models(protocol: Protocol, reply: &Value) -> Vec<ModelInfo> {
    let items = reply["data"].as_array().cloned().unwrap_or_default();
    let n = items.len() as i64;
    let mut out: Vec<ModelInfo> = Vec::new();
    for (i, m) in items.iter().enumerate() {
        let Some(id) = m["id"].as_str() else { continue };
        let id = id.strip_prefix("models/").unwrap_or(id);
        let lower = id.to_ascii_lowercase();
        if NOT_CHAT.iter().any(|w| lower.contains(w)) {
            continue;
        }
        // OpenRouter says what each model supports.
        if let Some(p) = m["supported_parameters"].as_array()
            && !p.iter().any(|x| x == "tools")
        {
            continue;
        }
        let created = match protocol {
            // Anthropic lists the newest first.
            Protocol::Anthropic => n - i as i64,
            Protocol::OpenAi => m["created"].as_i64().unwrap_or(0),
        };
        if out.iter().all(|o| o.id != id) {
            out.push(ModelInfo {
                id: id.to_string(),
                created,
            });
        }
    }
    // Newest first; without dates, the higher name first (gemini-2.5 before 2.0).
    out.sort_by(|a, b| b.created.cmp(&a.created).then_with(|| b.id.cmp(&a.id)));
    out
}

/// The model to use: the saved one if the list has it, else the
/// provider's default if listed, else the first.
pub fn pick(saved: &str, default: &str, list: &[ModelInfo]) -> String {
    let has = |m: &str| !m.is_empty() && list.iter().any(|x| x.id == m);
    if has(saved) {
        saved.to_string()
    } else if has(default) {
        default.to_string()
    } else {
        list.first().map_or(saved.to_string(), |m| m.id.clone())
    }
}

/// The provider's own words in an error reply, if it sent JSON with a
/// message (the text may be cut short, so it is read leniently).
fn provider_message(error: &str) -> Option<String> {
    let at = error.find("\"message\"")?;
    let rest = error[at + 9..].trim_start().strip_prefix(':')?.trim_start();
    let rest = rest.strip_prefix('"')?;
    let mut out = String::new();
    let mut chars = rest.chars();
    while let Some(c) = chars.next() {
        match c {
            '"' => break,
            '\\' => out.push(chars.next().unwrap_or(' ')),
            c => out.push(c),
        }
    }
    (!out.is_empty()).then_some(out)
}

/// AS-85: [`explain`] for the browser, which has no custom endpoint:
/// a local server it cannot reach is most often one that does not allow
/// this page, so the hint the settings give is said here too.
pub fn explain_web(error: &str, local: bool) -> String {
    let e = error.to_ascii_lowercase();
    if !(e.contains("cannot reach") || e.contains("failed to fetch")) {
        explain(error)
    } else if local {
        crate::i18n::en_args(
            "Cannot reach the server on this computer: is it running, and does it allow requests from this page? (Ollama: set OLLAMA_ORIGINS to this site's address; LM Studio: turn on CORS in its server settings.) {network_en}",
            &[("network_en", &LOCAL_NETWORK)],
        )
    } else {
        crate::i18n::en_args("Cannot reach the provider: check the connection.", &[])
    }
}

/// AS-85: the browser itself must let the page reach this computer.
pub const LOCAL_NETWORK: &str = crate::i18n::n_(
    "The browser must also allow this page to reach this computer's local network: in Chrome or Edge, choose Allow when it asks to let the site access devices on your local network, or turn on \"Local network access\" for this site (the icon left of the address, then Site settings).",
);

/// Is `root` a server on this computer?
pub fn is_local_root(root: &str) -> bool {
    let r = root.to_ascii_lowercase();
    ["//localhost", "//127.", "//[::1]"]
        .iter()
        .any(|h| r.contains(h))
}

/// What went wrong with a request, for the person (UX-45): plain words,
/// with the provider's own message after them.
pub fn explain(error: &str) -> String {
    use crate::i18n::en_args;
    let e = error.to_ascii_lowercase();
    let said = provider_message(error)
        .map(|m| format!(" ({m})"))
        .unwrap_or_default();
    if e.starts_with("401") || e.starts_with("403") || e.contains("invalid api key") {
        en_args(
            "The provider did not accept this key. Check it was copied whole.{said}",
            &[("said", &said)],
        )
    } else if e.contains("credit") || e.contains("billing") || e.contains("quota") {
        en_args(
            "The account has no credit left, or has hit its limit.{said}",
            &[("said", &said)],
        )
    } else if e.starts_with("429") {
        en_args(
            "The provider says too many requests right now. Wait a moment and try again.{said}",
            &[("said", &said)],
        )
    } else if e.starts_with("404") {
        en_args(
            "The provider does not know this model. Choose another.{said}",
            &[("said", &said)],
        )
    } else if e.contains("cannot reach") || e.contains("failed to fetch") {
        en_args(
            "Cannot reach the provider: check the connection (or the address, for a custom endpoint).",
            &[],
        )
    } else if e.contains("repeat limit")
        || e.contains("prediction aborted")
        || e.contains("context length")
        || e.contains("context window")
        || e.contains("maximum context")
        || e.contains("too many tokens")
    {
        // UX-71: the model itself gave up (it looped, or the
        // conversation outgrew it).
        let detail = provider_message(error)
            .unwrap_or_else(|| error.trim_start_matches("model: ").trim().to_string());
        en_args(
            "The assistant got stuck. Try asking for one thing at a time, or start a new conversation (the bin icon). ({detail})",
            &[("detail", &detail)],
        )
    } else if !said.is_empty() {
        said.trim()
            .trim_matches(|c| c == '(' || c == ')')
            .to_string()
    } else {
        error.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// AS-85: in the browser, an unreachable local server gets the
    /// CORS hint; nothing names a custom endpoint.
    #[test]
    fn the_web_says_how_to_allow_this_page() {
        let e = "cannot reach http://localhost:11434/v1/chat/completions: Failed to fetch";
        let local = explain_web(e, true);
        assert!(
            local.contains("OLLAMA_ORIGINS") && local.contains("LM Studio"),
            "{local}"
        );
        // Chrome's Local Network Access check is named, with the way out.
        assert!(
            local.contains("local network") && local.contains("Site settings"),
            "{local}"
        );
        let remote = explain_web(e, false);
        assert!(!remote.contains("custom endpoint"), "{remote}");
        assert_eq!(
            explain_web("429: slow down", true),
            explain("429: slow down")
        );
        assert!(is_local_root("http://localhost:11434"));
        assert!(is_local_root("http://127.0.0.1:1234/v1"));
        assert!(!is_local_root("https://api.deepseek.com"));
    }
    use serde_json::json;

    #[test]
    fn every_preset_is_well_formed_and_unique() {
        let mut ids: Vec<_> = PRESETS.iter().map(|p| p.id).collect();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), PRESETS.len());
        for p in PRESETS {
            assert!(
                p.root.starts_with("https://") && !p.root.ends_with('/'),
                "{}",
                p.id
            );
            assert!(p.key_page.starts_with("https://"), "{}", p.id);
            assert!(!p.name.is_empty() && !p.note.is_empty());
        }
    }

    #[test]
    fn the_sites_policy_lets_the_page_call_every_provider() {
        // The browser can only call hosts the Content-Security-Policy names
        // (docs/requirements/site.md, W-8); a new preset must be added there.
        let policy = include_str!("../../deploy/headers-policy.json");
        let connect = policy
            .split("connect-src")
            .nth(1)
            .and_then(|r| r.split(';').next())
            .expect("a connect-src");
        for p in PRESETS {
            let host = p.root.split('/').nth(2).unwrap();
            assert!(
                connect.contains(&format!("https://{host}")),
                "{} ({host})",
                p.id
            );
        }
        assert!(
            connect.contains("http://127.0.0.1"),
            "local servers (UX-43)"
        );
    }

    #[test]
    fn local_servers_are_addressed_by_port_on_this_computer_only() {
        assert_eq!(local_root(1234), "http://127.0.0.1:1234/v1");
        assert_eq!(local_port("http://127.0.0.1:11434"), Some(11434));
        assert_eq!(local_port("http://localhost:8080/v1"), Some(8080));
        assert_eq!(local_port("http://192.168.1.5:8080"), None);
        assert_eq!(local_port("https://evil.example:1234"), None);
        assert_eq!(local_port("http://127.0.0.1"), None);
    }

    #[test]
    fn an_api_root_gets_v1_only_when_it_has_no_path() {
        assert_eq!(
            api_root("http://localhost:8080"),
            "http://localhost:8080/v1"
        );
        assert_eq!(
            api_root(" http://localhost:8080/ "),
            "http://localhost:8080/v1"
        );
        assert_eq!(
            api_root("https://x.example/api/v2/"),
            "https://x.example/api/v2"
        );
    }

    #[test]
    fn requests_carry_the_key_only_in_the_providers_header() {
        let a = list_request(Protocol::Anthropic, "https://api.anthropic.com/v1/", "K");
        assert_eq!(a.url, "https://api.anthropic.com/v1/models?limit=100");
        assert!(a.headers.contains(&("x-api-key", "K".into())));
        let o = list_request(Protocol::OpenAi, "https://api.openai.com/v1", "K");
        assert_eq!(o.url, "https://api.openai.com/v1/models");
        assert_eq!(o.headers, vec![("Authorization", "Bearer K".to_string())]);
        assert!(
            list_request(Protocol::OpenAi, "http://h/v1", "")
                .headers
                .is_empty()
        );
    }

    #[test]
    fn lists_keep_chat_models_newest_first() {
        let r = json!({"data": [
            {"id": "text-embedding-3-small", "created": 5},
            {"id": "gpt-4o", "created": 100},
            {"id": "whisper-1", "created": 200},
            {"id": "gpt-5", "created": 300},
            {"id": "gpt-4o", "created": 100},
            {"id": "gpt-image-1", "created": 400},
        ]});
        let ids: Vec<_> = parse_models(Protocol::OpenAi, &r)
            .into_iter()
            .map(|m| m.id)
            .collect();
        assert_eq!(ids, ["gpt-5", "gpt-4o"]);
    }

    #[test]
    fn anthropic_order_is_kept_and_gemini_prefixes_dropped() {
        let a = json!({"data": [{"id": "claude-b"}, {"id": "claude-a"}]});
        let ids: Vec<_> = parse_models(Protocol::Anthropic, &a)
            .into_iter()
            .map(|m| m.id)
            .collect();
        assert_eq!(ids, ["claude-b", "claude-a"]);
        let g = json!({"data": [{"id": "models/gemini-2.0-flash"}, {"id": "models/gemini-2.5-pro"}, {"id": "models/text-embedding-004"}]});
        let ids: Vec<_> = parse_models(Protocol::OpenAi, &g)
            .into_iter()
            .map(|m| m.id)
            .collect();
        assert_eq!(ids, ["gemini-2.5-pro", "gemini-2.0-flash"]);
    }

    #[test]
    fn openrouter_models_without_tools_are_left_out() {
        let r = json!({"data": [
            {"id": "a/with", "created": 2, "supported_parameters": ["tools", "temperature"]},
            {"id": "b/without", "created": 3, "supported_parameters": ["temperature"]},
        ]});
        let l = parse_models(Protocol::OpenAi, &r);
        assert_eq!(l.len(), 1);
        assert_eq!(l[0].id, "a/with");
    }

    #[test]
    fn the_saved_model_wins_then_the_default_then_the_first() {
        let l = vec![
            ModelInfo {
                id: "new".into(),
                created: 2,
            },
            ModelInfo {
                id: "dflt".into(),
                created: 1,
            },
        ];
        assert_eq!(pick("dflt", "new", &l), "dflt");
        assert_eq!(pick("gone", "dflt", &l), "dflt");
        assert_eq!(pick("gone", "none", &l), "new");
        assert_eq!(pick("keep", "x", &[]), "keep");
    }

    #[test]
    fn failures_are_explained() {
        assert!(explain("401: bad").contains("did not accept"));
        assert!(explain("cannot reach https://x: dns").contains("connection"));
        assert_eq!(explain("odd"), "odd");
        // UX-71: the model's own failure, in words.
        let stuck = explain("model: prediction aborted, token repeat limit reached");
        assert!(
            stuck.starts_with("The assistant got stuck. Try asking for one thing at a time"),
            "{stuck}"
        );
        assert!(
            stuck.ends_with("(prediction aborted, token repeat limit reached)"),
            "{stuck}"
        );
        assert!(
            explain(
                r#"400: {"error":{"message":"This model's maximum context length is 8192 tokens"}}"#
            )
            .starts_with("The assistant got stuck")
        );
        let e = explain(
            r#"401: {"type":"error","error":{"type":"authentication_error","message":"invalid x-api-key"}}"#,
        );
        assert!(
            e.contains("did not accept") && e.ends_with("(invalid x-api-key)"),
            "{e}"
        );
        let c = explain(r#"400: {"error":{"message":"Your credit balance is too low."}}"#);
        assert!(c.starts_with("The account has no credit"), "{c}");
        assert!(explain(r#"500: {"error":{"message":"overloaded"}}"#) == "overloaded");
        // A reply cut short still gives its message.
        assert!(
            explain(r#"404: {"error":{"message":"no such model: x"#).contains("no such model: x")
        );
    }
}
