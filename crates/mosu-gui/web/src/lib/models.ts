import type { DetectedModel, GuiLlmConfig, LlmProviderProfile } from '@/types/mosu';
export type ModelRoleField =
  'model' | 'write_model' | 'reply_model' | 'analytics_model' | 'bot_model' | 'clone_model';

export interface ProviderPreset {
  key: string;
  name: string;
  base_url: string;
  protocol: string;
  placeholderKey: string;
}

export const PROVIDER_PRESETS: ProviderPreset[] = [
  {
    key: 'gateway3008',
    name: '本地 3008 网关',
    base_url: 'http://127.0.0.1:3008/v1',
    protocol: 'open_ai_chat',
    placeholderKey: '任意占位 Key 或网关 Token',
  },
  {
    key: 'deepseek',
    name: 'DeepSeek 官方',
    base_url: 'https://api.deepseek.com/v1',
    protocol: 'open_ai_chat',
    placeholderKey: 'sk-...',
  },
  {
    key: 'openai',
    name: 'OpenAI',
    base_url: 'https://api.openai.com/v1',
    protocol: 'open_ai_responses',
    placeholderKey: 'sk-...',
  },
  {
    key: 'anthropic',
    name: 'Anthropic Claude',
    base_url: 'https://api.anthropic.com/v1',
    protocol: 'anthropic_messages',
    placeholderKey: 'sk-ant-...',
  },
  {
    key: 'gemini',
    name: 'Google Gemini',
    base_url: 'https://generativelanguage.googleapis.com/v1beta',
    protocol: 'gemini_native',
    placeholderKey: 'AIza...',
  },
  {
    key: 'zhipu',
    name: '智谱 GLM',
    base_url: 'https://open.bigmodel.cn/api/paas/v4',
    protocol: 'open_ai_chat',
    placeholderKey: '智谱 API Key',
  },
  {
    key: 'moonshot',
    name: '月之暗面 Kimi',
    base_url: 'https://api.moonshot.cn/v1',
    protocol: 'open_ai_chat',
    placeholderKey: 'sk-...',
  },
  {
    key: 'dashscope',
    name: '通义千问 DashScope',
    base_url: 'https://dashscope.aliyuncs.com/compatible-mode/v1',
    protocol: 'open_ai_chat',
    placeholderKey: 'sk-...',
  },
  {
    key: 'openrouter',
    name: 'OpenRouter',
    base_url: 'https://openrouter.ai/api/v1',
    protocol: 'open_ai_chat',
    placeholderKey: 'sk-or-...',
  },
  {
    key: 'ollama',
    name: 'Ollama 本地',
    base_url: 'http://127.0.0.1:11434/v1',
    protocol: 'open_ai_chat',
    placeholderKey: 'ollama',
  },
];

export const MODEL_ROLE_SLOTS: { field: ModelRoleField; label: string; hint: string }[] = [
  { field: 'model', label: '默认 / 管家取证模型', hint: '负责检索规划、工具调用与核心取证' },
  { field: 'write_model', label: '管家成文与总结模型', hint: '负责长证据综合成文（留空沿用默认）' },
  { field: 'reply_model', label: '聊天回复建议模型', hint: '轻量快速生成多风格回复草稿' },
  { field: 'analytics_model', label: '数据分析洞察模型', hint: '生成统计摘要与双人报告点评' },
  { field: 'bot_model', label: '数字分身沙盒模型', hint: '本地分身对话与离线演练' },
  { field: 'clone_model', label: '风格画像提炼模型', hint: '从历史发言提炼语言习惯画像' },
];

export const REASONING_OPTIONS = [
  { value: '', label: '跟随模型默认' },
  { value: 'low', label: '低 (low)' },
  { value: 'medium', label: '中 (medium)' },
  { value: 'high', label: '高 (high)' },
  { value: 'xhigh', label: '超高 (xhigh)' },
  { value: 'max', label: '最高 (max)' },
];

export const CONTEXT_PRESETS = [
  { value: 0, label: '自动适配' },
  { value: 65536, label: '64K tokens' },
  { value: 128000, label: '128K tokens' },
  { value: 200000, label: '200K tokens' },
  { value: 300000, label: '300K tokens' },
  { value: 600000, label: '600K tokens' },
  { value: 1000000, label: '1M tokens' },
];

export const OUTPUT_PRESETS = [
  { value: 0, label: '自动适配' },
  { value: 8192, label: '8K tokens' },
  { value: 16384, label: '16K tokens' },
  { value: 32768, label: '32K tokens' },
  { value: 65536, label: '64K tokens' },
];

export function formatTokenBudget(tokens?: number | null): string {
  if (!tokens || tokens <= 0) return '未识别';
  if (tokens >= 1_000_000) {
    const m = tokens / 1_000_000;
    return Number.isInteger(m) ? `${m}M` : `${m.toFixed(1)}M`;
  }
  return `${Math.round(tokens / 1000)}K`;
}

export interface CatalogOption {
  providerId: string;
  providerName: string;
  model: DetectedModel;
}

/** Heuristic smart assignment prioritizing large-context flagship for collect/write and fast/low-cost for auxiliary roles. */
export function recommendRolesFromCatalog(options: CatalogOption[]): {
  roles: Partial<Record<ModelRoleField, string>>;
  roleProviders: Record<string, string>;
} {
  if (options.length === 0) return { roles: {}, roleProviders: {} };
  const findByPatterns = (patterns: RegExp[]): CatalogOption | undefined => {
    for (const re of patterns) {
      const hit = options.find((o) => re.test(o.model.id));
      if (hit) return hit;
    }
    return undefined;
  };

  const flagship =
    findByPatterns([
      /deepseek-v4-pro|glm-5\.3(?!-flash)|claude.*(sonnet|opus)/i,
      /gpt-5|gemini.*(2\.5-pro|pro)|kimi-k3/i,
      /deepseek-(r1|reasoner|v4|v3|chat)|glm-5/i,
    ]) ?? options[0];

  const fast =
    findByPatterns([
      /deepseek-v4\.1-flash|glm-5\.3-flash|gemini.*flash/i,
      /flash|mini|haiku|nano|lite|air|turbo/i,
    ]) ?? flagship;

  return {
    roles: {
      model: flagship.model.id,
      write_model: flagship.model.id,
      reply_model: fast.model.id,
      analytics_model: fast.model.id,
      bot_model: fast.model.id,
      clone_model: flagship.model.id,
    },
    roleProviders: {
      model: flagship.providerId,
      write_model: flagship.providerId,
      reply_model: fast.providerId,
      analytics_model: fast.providerId,
      bot_model: fast.providerId,
      clone_model: flagship.providerId,
    },
  };
}

export type ModelDraft = GuiLlmConfig & {
  providers: LlmProviderProfile[];
  role_providers: Record<string, string>;
  active_provider_id: string;
};
export function modelDraft(raw?: GuiLlmConfig | null): ModelDraft {
  const providers = (raw?.providers ?? []).map((p) => ({
    ...p,
    models: p.models ?? [],
    api_key: p.api_key ?? '',
  }));
  const roles = { ...raw?.role_providers };
  if (!providers.length) {
    const legacy = raw?.base_url?.trim();
    providers.push({
      id: 'default',
      name: legacy && !legacy.includes(':3008') ? '默认服务' : '本地网关',
      base_url: legacy || PROVIDER_PRESETS[0].base_url,
      api_key: raw?.api_key ?? '',
      enabled: true,
      protocol: raw?.protocol || 'open_ai_chat',
      models: raw?.detected_models ?? [],
    });
  }
  const primary =
    roles.model ||
    raw?.active_provider_id ||
    providers.find((p) => p.enabled)?.id ||
    providers[0].id;
  roles.model = primary;
  // Older settings allowed a role to have a model but no provider ID.
  // Freeze that role's original endpoint before a primary endpoint change.
  const main = providers.find((p) => p.id === primary);
  if (!roles.write_model && (raw?.write_base_url?.trim() || raw?.write_api_key?.trim())) {
    const address = raw.write_base_url?.trim() || main?.base_url || '';
    let id = 'writer';
    while (providers.some((p) => p.id === id)) id += '-legacy';
    const same = address.replace(/\/+$/, '') === main?.base_url.trim().replace(/\/+$/, '');
    providers.push({
      id,
      name: '成文服务',
      base_url: address,
      api_key: raw.write_api_key?.trim() || (same ? (main?.api_key ?? '') : ''),
      protocol: main?.protocol || raw.protocol || 'open_ai_chat',
      enabled: true,
      models: [],
    });
    roles.write_model = id;
  }
  for (const { field } of MODEL_ROLE_SLOTS.slice(1)) {
    if (raw?.[field]?.trim() && !roles[field]) roles[field] = primary;
  }
  return {
    ...raw,
    model: raw?.model || raw?.write_model,
    providers,
    role_providers: roles,
    active_provider_id: primary,
  };
}

// Keep single-endpoint readers aligned without tying the default to the currently edited tab.
export function serializeModels(d: ModelDraft): GuiLlmConfig {
  const providers = d.providers.map((p) => ({
    ...p,
    base_url: p.base_url.trim(),
    api_key: p.api_key.trim(),
    name: p.name.trim(),
  }));
  const main = providers.find((p) => p.id === d.role_providers.model);
  const writer = providers.find((p) => p.id === d.role_providers.write_model && p.id !== main?.id);
  const modelIds = Object.fromEntries(
    MODEL_ROLE_SLOTS.map(({ field }) => [field, d[field]?.trim() || null])
  );
  return {
    ...d,
    ...modelIds,
    ...('baseUrl' in d ? { baseUrl: main?.base_url } : {}),
    ...('apiKey' in d ? { apiKey: main?.api_key } : {}),
    providers,
    active_provider_id: main?.id,
    base_url: main?.base_url,
    api_key: main?.api_key,
    protocol: main?.protocol,
    detected_models: main?.models ?? [],
    write_base_url: writer?.base_url ?? null,
    write_api_key: writer?.api_key ?? null,
  };
}
export function bindModel(
  d: ModelDraft,
  field: ModelRoleField,
  provider: string,
  id: string
): ModelDraft {
  const roles = { ...d.role_providers };
  if (provider) roles[field] = provider;
  else delete roles[field];
  return {
    ...d,
    role_providers: roles,
    [field]: id || null,
    ...(field === 'model' ? { active_provider_id: provider } : {}),
  };
}
