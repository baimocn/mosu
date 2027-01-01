//! Resolve one role at a time. A binding owns its URL, secret, protocol and
//! model limits together. Never borrow credentials from a different provider.
use mosu_agent::{ApiProtocol, DetectedModel, infer_model_limits};
use mosu_desktop_core::backend::{AgentLlmRuntimeOptions, GuiConfig, GuiLlmConfig};
use serde::Serialize;

pub(crate) const ROLES: [&str; 6] = [
    "model",
    "write_model",
    "reply_model",
    "analytics_model",
    "bot_model",
    "clone_model",
];

pub(crate) struct Route {
    pub base_url: String,
    pub api_key: String,
    pub protocol: ApiProtocol,
    pub model: String,
    provider: String,
    meta: Option<DetectedModel>,
}

fn nonempty(s: Option<&str>) -> Option<&str> {
    s.map(str::trim).filter(|s| !s.is_empty())
}

fn resolve(c: &GuiLlmConfig, role: &str) -> Result<Route, String> {
    let (raw, parent) = match role {
        "model" => (&c.model, None),
        "write_model" => (&c.write_model, Some("model")),
        "reply_model" => (&c.reply_model, Some("write_model")),
        "analytics_model" => (&c.analytics_model, Some("write_model")),
        "bot_model" => (&c.bot_model, Some("model")),
        "clone_model" => (&c.clone_model, Some("bot_model")),
        _ => return Err("未知模型用途".into()),
    };
    let binding = |field: &str| nonempty(c.role_providers.get(field).map(String::as_str));
    let explicit = binding(role);
    let legacy_writer = role == "write_model"
        && explicit.is_none()
        && (nonempty(c.write_base_url.as_deref()).is_some()
            || nonempty(c.write_api_key.as_deref()).is_some());
    let name = nonempty(raw.as_deref());
    if name.is_none()
        && explicit.is_none()
        && !legacy_writer
        && let Some(parent) = parent
    {
        return resolve(c, parent);
    }
    let model = match name {
        Some(id) => id.to_owned(),
        None if parent.is_some() => resolve(c, parent.unwrap_or("model"))?.model,
        None => nonempty(c.write_model.as_deref())
            .ok_or("请先在模型设置中选择管家模型")?
            .to_owned(),
    };
    let selected = explicit
        .or_else(|| binding("model"))
        .or_else(|| nonempty(c.active_provider_id.as_deref()));
    let main;
    let (base, key, protocol, provider, models) = if legacy_writer {
        main = resolve(c, "model")?;
        let url = nonempty(c.write_base_url.as_deref()).unwrap_or(&main.base_url);
        let key = nonempty(c.write_api_key.as_deref()).or_else(|| {
            (url.trim_end_matches('/') == main.base_url).then_some(main.api_key.as_str())
        });
        (
            url,
            key.unwrap_or_default(),
            main.protocol,
            "独立成文服务",
            &[][..],
        )
    } else if !c.providers.is_empty() || explicit.is_some() {
        let p = match selected {
            Some(id) => c.providers.iter().find(|p| p.id == id),
            None => c.providers.iter().find(|p| p.enabled),
        }
        .ok_or("绑定的服务商不存在，请重新分配模型")?;
        if !p.enabled {
            return Err(format!("服务商「{}」已停用，请重新分配模型", p.name));
        }
        (
            p.base_url.as_str(),
            p.api_key.as_str(),
            p.protocol,
            p.name.as_str(),
            p.models.as_slice(),
        )
    } else {
        (
            c.base_url.as_deref().unwrap_or_default(),
            c.api_key.as_deref().unwrap_or_default(),
            c.protocol,
            "默认服务",
            c.detected_models.as_slice(),
        )
    };
    let url =
        url::Url::parse(base.trim()).map_err(|_| format!("请检查「{provider}」的服务地址"))?;
    if !matches!(url.scheme(), "https" | "http")
        || url.host().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return Err(format!(
            "「{provider}」需要不含密钥和查询参数的 HTTP(S) 服务地址"
        ));
    }
    if key.trim().is_empty() {
        return Err(format!("请填写「{provider}」的 API Key"));
    }
    let meta = models.iter().find(|m| m.id == model).cloned();
    Ok(Route {
        base_url: base.trim().trim_end_matches('/').to_owned(),
        api_key: key.trim().to_owned(),
        protocol,
        model,
        provider: provider.to_owned(),
        meta,
    })
}

pub(crate) fn config() -> Result<GuiLlmConfig, String> {
    GuiConfig::load()?
        .llm
        .ok_or_else(|| "请先在系统设置中连接模型服务".into())
}

pub(crate) fn for_role(role: &str) -> Result<Route, String> {
    resolve(&config()?, role)
}

pub(crate) struct AgentRoutes {
    pub collect: Route,
    pub write: Route,
    pub runtime: AgentLlmRuntimeOptions,
}

impl Route {
    pub(crate) fn limits(&self) -> (usize, usize) {
        let (ctx, out) = infer_model_limits(&self.model);
        let meta = self.meta.as_ref();
        (
            meta.and_then(|m| m.context_window)
                .filter(|v| *v > 0)
                .unwrap_or(ctx),
            meta.and_then(|m| m.max_output_tokens)
                .filter(|v| *v > 0)
                .unwrap_or(out),
        )
    }
}

pub(crate) fn agent(c: &GuiLlmConfig) -> Result<AgentRoutes, String> {
    let collect = resolve(c, "model")?;
    let write = resolve(c, "write_model")?;
    if collect.model.eq_ignore_ascii_case(&write.model)
        && (collect.base_url != write.base_url
            || collect.api_key != write.api_key
            || collect.protocol != write.protocol)
    {
        return Err("独立成文需要不同模型。请选择其他模型，或让成文跟随取证。".into());
    }
    if collect.meta.as_ref().and_then(|m| m.supports_tool_calls) == Some(false) {
        return Err("取证模型不支持工具调用，请更换管家模型".into());
    }
    let (c_ctx, c_out) = collect.limits();
    let (w_ctx, w_out) = write.limits();
    let window = c
        .context_window
        .filter(|v| *v > 0)
        .unwrap_or(usize::MAX)
        .min(c_ctx)
        .min(w_ctx);
    if window < 8192 {
        return Err("管家需要至少 8192 tokens 的上下文，请更换模型或调高上限".into());
    }
    let output = (c.max_output_tokens.unwrap_or(65536) as usize)
        .min(65536)
        .min(c_out)
        .min(w_out)
        .min(window / 4);
    let effort =
        nonempty(c.reasoning_effort.as_deref()).filter(|v| !matches!(*v, "auto" | "off" | "none"));
    if let Some(value) = effort {
        for route in [&collect, &write] {
            if !matches!(
                route.protocol,
                ApiProtocol::OpenAiChat | ApiProtocol::OpenAiResponses
            ) || route.meta.as_ref().is_some_and(|m| {
                m.supports_reasoning == Some(false)
                    || (!m.reasoning_efforts.is_empty()
                        && !m.reasoning_efforts.iter().any(|e| e == value))
            }) {
                return Err(format!(
                    "{} 不支持此推理档位，请改用模型默认值",
                    route.model
                ));
            }
        }
    }
    let runtime = AgentLlmRuntimeOptions {
        write_protocol: Some(write.protocol),
        context_window_tokens: Some(window),
        max_output_tokens: Some(output as u32),
        reasoning_effort: effort.map(str::to_owned),
    };
    Ok(AgentRoutes {
        collect,
        write,
        runtime,
    })
}

#[derive(Serialize)]
pub struct RoutePreview {
    roles: Vec<RolePreview>,
    context: Option<usize>,
    output: Option<u32>,
    error: Option<String>,
}

#[derive(Serialize)]
struct RolePreview {
    role: String,
    provider: String,
    model: String,
    error: Option<String>,
}

// Only return display fields. No calls to model endpoints and no secrets.
#[tauri::command]
pub fn preview_model_routes(llm: GuiLlmConfig) -> RoutePreview {
    let roles = ROLES
        .iter()
        .map(|&role| {
            let (provider, model, error) = match resolve(&llm, role) {
                Ok(r) => (r.provider, r.model, None),
                Err(e) => (String::new(), String::new(), Some(e)),
            };
            RolePreview {
                role: role.into(),
                provider,
                model,
                error,
            }
        })
        .collect();
    let (context, output, error) = match agent(&llm) {
        Ok(r) => (
            r.runtime.context_window_tokens,
            r.runtime.max_output_tokens,
            None,
        ),
        Err(e) => (None, None, Some(e)),
    };
    RoutePreview {
        roles,
        context,
        output,
        error,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    fn sample() -> GuiLlmConfig {
        let mut value = json!({"providers":[],"role_providers":{},"active_provider_id":"0"});
        for (idx, role) in ROLES.iter().enumerate() {
            let model = if idx == 1 { "editor" } else { "shared" };
            value["providers"].as_array_mut().unwrap().push(json!({
      "id":idx.to_string(),"name":format!("p{idx}"),"base_url":format!("http://localhost:{}/v1",9000+idx),
      "api_key":format!("synthetic-key-{idx}"),"protocol":ApiProtocol::ALL[idx%4],
      "models":[{"id":model,"context_window":65536/(idx+1),"max_output_tokens":8192/(idx+1)}]
     }));
            value[*role] = model.into();
            value["role_providers"][*role] = idx.to_string().into();
        }
        serde_json::from_value(value).unwrap()
    }
    #[test]
    fn routes_use_their_own_provider_credentials_and_metadata() {
        let cfg = sample();
        for (idx, role) in ROLES.iter().enumerate() {
            let r = resolve(&cfg, role).unwrap();
            assert_eq!(r.api_key, format!("synthetic-key-{idx}"));
            assert_eq!(r.protocol, ApiProtocol::ALL[idx % 4]);
            assert_eq!(r.base_url, format!("http://localhost:{}/v1", 9000 + idx));
            assert_eq!(r.limits().0, 65536 / (idx + 1));
        }
        let preview = preview_model_routes(cfg);
        assert_eq!(preview.context, Some(32768));
        assert_eq!(preview.output, Some(4096));
        let public = serde_json::to_string(&preview).unwrap();
        assert!(!public.contains("synthetic-key") && !public.contains("localhost"));
    }
    #[test]
    fn disabled_or_missing_provider_fails_only_its_consumers() {
        let mut cfg = sample();
        cfg.providers[2].enabled = false;
        assert!(resolve(&cfg, "reply_model").is_err());
        assert!(agent(&cfg).is_ok());
        cfg.providers.pop();
        assert!(resolve(&cfg, "clone_model").is_err());
        cfg.providers[1].api_key.clear();
        assert!(agent(&cfg).is_err());
        assert!(resolve(&cfg, "analytics_model").is_ok());
    }
    #[test]
    fn fallback_chain_and_legacy_writer_keep_credentials_separate() {
        let mut cfg:GuiLlmConfig=serde_json::from_value(json!({"base_url":"https://example.com/v1","api_key":"first","model":"a","write_model":"b","write_base_url":"https://writer.example/v1"})).unwrap();
        assert!(agent(&cfg).is_err());
        cfg.write_api_key = Some("second".into());
        assert_eq!(agent(&cfg).unwrap().write.api_key, "second");
        assert_eq!(resolve(&cfg, "clone_model").unwrap().api_key, "first");
        assert_eq!(resolve(&cfg, "reply_model").unwrap().api_key, "second");
        cfg.write_model = Some("a".into());
        assert!(agent(&cfg).is_err());
    }
    #[test]
    fn independent_writer_key_inherits_only_the_primary_address() {
        let mut cfg: GuiLlmConfig = serde_json::from_value(json!({
           "model":"collect", "base_url":"http://localhost:9/v1/",
           "api_key":"one","write_model":"edit","write_api_key":"two"
        }))
        .unwrap();
        let routes = agent(&cfg).unwrap();
        assert_eq!(routes.write.base_url, routes.collect.base_url);
        assert_eq!(routes.write.api_key, "two");
        assert_eq!(routes.collect.api_key, "one");
        cfg.write_base_url = Some("http://localhost:10/v1".into());
        cfg.write_api_key = None;
        assert!(agent(&cfg).is_err());
    }

    #[test]
    fn budget_and_protocol_limits_match_the_preview() {
        let mut cfg = sample();
        cfg.context_window = Some(8192);
        cfg.max_output_tokens = Some(65536);
        cfg.reasoning_effort = Some("high".into());
        assert_eq!(agent(&cfg).unwrap().runtime.max_output_tokens, Some(2048));
        cfg.providers[1].protocol = ApiProtocol::GeminiNative;
        assert!(agent(&cfg).is_err());
        cfg.reasoning_effort = None;
        cfg.providers[0].models[0].supports_tool_calls = Some(false);
        assert!(agent(&cfg).is_err());
    }
}
