mod ai_translate;
mod lang_utils;
mod youdao;

use crate::runtime::work::{Reporter, WorkTask};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};

/// 凭据不出现在显示模型、日志或持久化的翻译请求中。
#[derive(uniffi::Enum)]
pub enum TranslationSource {
    Youdao {
        app_key: String,
        app_secret: String,
    },
    Model {
        endpoint: String,
        api_key: String,
        model: String,
        prompt: String,
    },
}

async fn translate(
    text: String,
    target: String,
    source: TranslationSource,
    report: &Reporter,
) -> Result<(), String> {
    if text.trim().is_empty() {
        return Err("文本不能为空".into());
    }
    let output = match source {
        TranslationSource::Youdao {
            app_key,
            app_secret,
        } => {
            #[cfg(feature = "fixtures")]
            let url = &crate::http::fixture_url("youdao")?;
            #[cfg(not(feature = "fixtures"))]
            let url = "https://openapi.youdao.com/api";
            youdao::request(text, app_key, app_secret, Some(target), url)
                .await?
                .1
        }
        TranslationSource::Model {
            endpoint,
            api_key,
            model,
            prompt,
        } => {
            let mut response = String::new();
            let mut last = None::<Instant>;
            ai_translate::stream(
                text,
                endpoint,
                api_key,
                model,
                Some(target),
                Some(prompt),
                |chunk| {
                    response.push_str(chunk);
                    if last.is_none_or(|time| time.elapsed() >= Duration::from_millis(16)) {
                        report.progress(None, &response);
                        last = Some(Instant::now());
                    }
                },
            )
            .await?;
            ai_translate::clean_translation(&response)
        }
    };
    if output.is_empty() {
        return Err("翻译返回为空".into());
    }
    report.progress(Some(1.), output);
    Ok(())
}

#[uniffi::export]
pub fn start_translation(text: String, target: String, source: TranslationSource) -> Arc<WorkTask> {
    WorkTask::start(move |report| async move {
        tokio::select! {
            biased;
            _=report.cancel.cancelled()=>Err("已取消".into()),
            result=translate(text,target,source,&report)=>result
        }
    })
}

fn speech_lang(text: &str) -> &'static str {
    let mut han = false;
    for c in text.chars() {
        match c as u32 {
            0x3040..=0x30ff => return "ja",
            0xac00..=0xd7af => return "ko",
            0x0400..=0x04ff => return "ru",
            0x0600..=0x06ff => return "ar",
            0x0e00..=0x0e7f => return "th",
            0x0900..=0x097f => return "hi",
            0x1e00..=0x1eff => return "vi",
            0x4e00..=0x9fff | 0x3400..=0x4dbf | 0xf900..=0xfaff => han = true,
            _ => {}
        }
    }
    if han {
        "zh"
    } else {
        "en"
    }
}

#[uniffi::export]
pub fn speak_translation(text: String) -> Arc<WorkTask> {
    WorkTask::start(move |report| async move {
        let lang = speech_lang(&text).to_owned();
        tokio::select! {
            biased;
            _=report.cancel.cancelled()=>Err("已取消".into()),
            result=say(text,lang)=>result
        }
    })
}

#[cfg(not(feature = "fixtures"))]
async fn say(text: String, lang: String) -> Result<(), String> {
    crate::platform::speech::speak_text(text, lang).await
}
#[cfg(feature = "fixtures")]
async fn say(_: String, _: String) -> Result<(), String> {
    tokio::time::sleep(Duration::from_millis(220)).await;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::runtime::work::WorkState;
    #[test]
    fn script_detection_prioritizes_kana_over_han() {
        for (value, expected) in [
            ("中国", "zh"),
            ("日本語です", "ja"),
            ("한국", "ko"),
            ("سلام", "ar"),
            ("Привет", "ru"),
            ("ภาษาไทย", "th"),
            ("भाषा", "hi"),
            ("Tiếng", "vi"),
            ("bonjour", "en"),
        ] {
            assert_eq!(speech_lang(value), expected);
        }
    }
    #[test]
    fn resolves_direction_and_prompt() {
        use lang_utils::*;
        assert_eq!(smart_target_lang("Hello", "ja"), "zh");
        assert_eq!(smart_target_lang("今天", "zh"), "en");
        assert_eq!(smart_target_lang("你好", "ja"), "ja");
        assert_eq!(
            render_prompt("{fromLang} → {toLang}\n{text}", "A", "英文", "中文"),
            "英文 → 中文\nA"
        );
    }
    #[tokio::test]
    async fn fails_inline_without_a_configured_key_or_input() {
        for (text, key) in [("", "test"), ("no key", "")] {
            let task = start_translation(
                text.into(),
                "en".into(),
                TranslationSource::Model {
                    endpoint: "https://example.org/v1".into(),
                    api_key: key.into(),
                    model: "m".into(),
                    prompt: String::new(),
                },
            );
            let event = task.next().await.unwrap();
            assert_eq!(event.state, WorkState::Failed);
            assert!(!event.detail.is_empty());
            assert!(task.next().await.is_none());
        }
    }
}
