//! 原生应用的装配点。服务在这里建立联系，扩展之间不互相引用。
uniffi::setup_scaffolding!();
mod extensions {
    include!("../../../../.native/modules.rs");
}
use extensions::{calculator, clipboard, search};
#[path = "../../../ai/contracts.rs"]
mod ai;
#[path = "../../../launcher/rust/mod.rs"]
mod launcher;
#[path = "../../../platform/macos/rust/mod.rs"]
mod platform;
#[path = "../../../runtime/mod.rs"]
mod runtime;
use calculator::Calculator;
use clipboard::ClipboardStore;
use extensions::currency::CurrencyBook;
use launcher::{Category, Entry, Hit, SearchBatch, Ticket};
#[cfg(not(feature = "fixtures"))]
use runtime::http;
use runtime::storage;
#[cfg(feature = "fixtures")]
#[path = "fixtures.rs"]
mod http;
use search::FileIndex;
use std::sync::Arc;

#[derive(uniffi::Object)]
pub struct Engine {
    files: Arc<FileIndex>,
    clips: Arc<ClipboardStore>,
    math: Arc<Calculator>,
    rates: Arc<CurrencyBook>,
    tools: Vec<Entry>,
    session: launcher::Session,
}

#[uniffi::export]
impl Engine {
    #[uniffi::constructor]
    pub fn new(
        files: Arc<FileIndex>,
        clips: Arc<ClipboardStore>,
        math: Arc<Calculator>,
        rates: Arc<CurrencyBook>,
        tools: Vec<Entry>,
    ) -> Self {
        Self {
            files,
            clips,
            math,
            rates,
            tools,
            session: launcher::Session::default(),
        }
    }

    pub fn clear_cache(&self) {
        self.session.clear();
    }

    pub fn query(&self, input: String, ticket: Arc<Ticket>, english: bool) -> SearchBatch {
        if ticket.cancelled() {
            return SearchBatch::default();
        }
        if let Some(tool) = input.strip_prefix('/') {
            return launcher::tools(&self.tools, &tool.trim().to_lowercase(), None).into();
        }
        let text = input.trim();
        if text.is_empty() {
            return self.files.apps("").into();
        }
        let mut batch = self.rates.search(text, false, english);
        // 汇率有独立有效期，挂起的请求只允许消费一次，不放进会话。
        let rates = std::mem::take(&mut batch.hits);
        let local = rates.is_empty() && batch.pending.is_none();
        let query = || self.global(text, &ticket, english, rates);
        batch.hits = if local {
            self.session.get_or_query(
                text,
                &ticket,
                || {
                    (
                        self.files.revision.read(),
                        self.clips.revision.read(),
                        english,
                    )
                },
                query,
            )
        } else {
            query()
        };
        if ticket.cancelled() {
            return SearchBatch::default();
        }
        batch
    }
}

impl Engine {
    fn global(&self, text: &str, ticket: &Ticket, english: bool, rates: Vec<Hit>) -> Vec<Hit> {
        let q = text.to_lowercase();
        let mut hits = self.files.apps(&q);
        let answers = self
            .math
            .answer(text)
            .into_iter()
            .map(|h| (0, h))
            .chain(
                extensions::base64::global(text, english)
                    .into_iter()
                    .chain(rates)
                    .map(|h| (1000, h)),
            )
            .map(|(boost, h)| (boost + launcher::score_fields(&h.title, &h.detail, &q), h))
            .collect();
        hits.extend(launcher::tools(&self.tools, &q, Some(answers)));
        if q.encode_utf16().count() >= 2 {
            hits.extend(self.files.files(&q, ticket))
        }
        if !ticket.cancelled() {
            hits.extend(self.clips.matches(&q, english));
        }
        hits
    }
}
