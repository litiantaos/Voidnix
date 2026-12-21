use crate::runtime::llm::{self, LlmMessage};

use super::lang_utils::{
    build_system_prompt, detect_source_lang_name, lang_code_to_name, render_prompt,
    resolve_template, smart_target_lang, DEFAULT_TRANSLATE_PROMPT,
};

/// 翻译关闭思考：DeepSeek V4 / GLM 等混合推理模型默认思考（deepseek-flash 实测
/// 默认 effort=high），思考阶段不产出可见文本——首字延迟 +0.2~1.7s、长文成倍。
/// 翻译是确定性的语码转换，思考几乎不改善译文（实测长短句质量持平），同类浏览器
/// 翻译扩展（read-frog 等）也默认关思考。不认该字段的服务端由 llm 客户端
/// 400/422 降级重试兜底。
fn no_thinking_body() -> serde_json::Value {
    serde_json::json!({ "thinking": { "type": "disabled" } })
}

static PREAMBLE_PATTERNS: &[&str] = &[
    "here is the translation",
    "here's the translation",
    "the translation is",
    "translated text",
    "translation result",
    "translation:",
    "以下是翻译",
    "翻译结果",
    "翻译如下",
    "翻译：",
    "翻译:",
];

pub fn clean_translation(raw: &str) -> String {
    let mut s = raw.trim();
    if let Some(body) = s.strip_prefix("```").and_then(|t| t.strip_suffix("```")) {
        let inner = match body.split_once('\n') {
            Some((lang, text))
                if lang
                    .trim()
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'+') =>
            {
                text
            }
            _ => body,
        };
        s = inner.trim();
    }
    for (open, close) in [('"', '"'), ('“', '”'), ('「', '」'), ('『', '』')] {
        if let Some(body) = s.strip_prefix(open).and_then(|t| t.strip_suffix(close)) {
            s = body.trim();
        }
    }
    for pat in PREAMBLE_PATTERNS {
        if s.get(..pat.len())
            .is_some_and(|head| head.eq_ignore_ascii_case(pat))
        {
            let rest = s[pat.len()..]
                .trim_start_matches(|c: char| c.is_whitespace() || matches!(c, ':' | '：'));
            if !rest.is_empty() {
                s = rest;
            }
            break;
        }
    }
    s.to_string()
}

struct PrepareResult {
    safe_endpoint: String,
    system_content: String,
    rendered: String,
}

fn prepare_ai_translate(
    text: &str,
    endpoint: &str,
    api_key: &str,
    model: &str,
    target_lang: Option<&str>,
    prompt: Option<&String>,
) -> Result<PrepareResult, String> {
    if text.trim().is_empty() {
        return Err("文本不能为空".to_string());
    }

    let safe_endpoint = llm::validate_ai_request(endpoint, model, api_key)?;

    let to_lang_code = smart_target_lang(text, target_lang.unwrap_or("zh"));
    let from_lang_name = detect_source_lang_name(text);
    let to_lang_name = lang_code_to_name(&to_lang_code);

    let template = resolve_template(prompt, DEFAULT_TRANSLATE_PROMPT);
    let rendered = render_prompt(template, text, from_lang_name, to_lang_name);
    let system_content = build_system_prompt(&to_lang_code);

    Ok(PrepareResult {
        safe_endpoint,
        system_content,
        rendered,
    })
}

pub(super) async fn stream(
    text: String,
    endpoint: String,
    api_key: String,
    model: String,
    target_lang: Option<String>,
    prompt: Option<String>,
    mut emit: impl FnMut(&str) + Send,
) -> Result<(), String> {
    let p = prepare_ai_translate(
        &text,
        &endpoint,
        &api_key,
        &model,
        target_lang.as_deref(),
        prompt.as_ref(),
    )?;

    let messages = vec![
        LlmMessage::system(p.system_content),
        LlmMessage::user(p.rendered),
    ];

    let extra = no_thinking_body();
    llm::stream_chat_request(
        llm::StreamConfig {
            endpoint: &p.safe_endpoint,
            api_key: &api_key,
            model: &model,
            messages: &messages,
            tools: None,
            tool_choice: None,
            extra_body: Some(&extra),
        },
        |delta| {
            if let Some(content) = delta.content.as_ref().filter(|s| !s.is_empty()) {
                emit(content);
            }
            std::future::ready(())
        },
    )
    .await?;

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn handles_quote_pairs_and_short_fences_on_character_boundaries() {
        for (input, output) in [
            ("「翻译：你好」", "你好"),
            ("『初めまして』", "初めまして"),
            ("“Hello”", "Hello"),
            ("「」", ""),
            ("「", "「"),
            ("```", "```"),
            ("```text\n你好\n```", "你好"),
            ("```hello world```", "hello world"),
            ("Here's the translation: test", "test"),
            ("你好🦉", "你好🦉"),
        ] {
            assert_eq!(clean_translation(input), output);
        }
    }
}
