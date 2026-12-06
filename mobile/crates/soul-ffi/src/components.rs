//! soul-ffi 这一层自己的组件（TLS、回调派发线程、异步运行时），和 soul-core 的组件表一起由 `info()` 报出。
//! 规则同 `soul_core::components`：槽位名用登记表的常量，实现名从真函数取。

use soul_core::components::{slot, Component};

use crate::dispatch::Dispatcher;

pub fn ffi_components() -> Vec<Component> {
    use std::any::type_name_of_val as name;
    vec![
        Component::new(slot::TLS, name(&soul_llm::tls_selftest), soul_llm::TLS_STACK),
        Component::new(slot::UI_DISPATCH, name(&Dispatcher::start), "fifo/1"),
        Component::new(slot::ASYNC_RUNTIME, name(&tokio::runtime::Builder::new_multi_thread), "tokio-1"),
        Component::new(slot::LLM_CLIENT, name(&soul_llm::LlmClient::chat), "openai-compatible/1"),
        Component::new(slot::SSE_PARSER, name(&soul_llm::sse::SseDecoder::push), "1"),
        Component::new(slot::PROVIDER_PRESETS, name(&soul_llm::presets::resolve_provider_preset), "providers.mjs@2.1.0"),
        Component::new(slot::MODEL_PROBE, name(&soul_llm::probe::probe_models), "1"),
        Component::new(slot::KEY_VAULT, name(&crate::providers::Vault::reveal_slot), "keystore/1"),
    ]
}

/// 引擎报出的全部组件：soul-core 的在前，本层的在后。
pub fn all_components() -> Vec<Component> {
    let mut all = soul_core::components::components();
    all.extend(ffi_components());
    all
}
