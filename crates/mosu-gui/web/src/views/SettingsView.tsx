import { useEffect, useMemo, useRef, useState } from 'react';
import {
  Brain,
  Check,
  ChevronDown,
  Cpu,
  Eye,
  Gauge,
  Lock,
  Moon,
  Plus,
  Power,
  RefreshCw,
  Save,
  Search,
  Server,
  Shield,
  Sparkles,
  Sun,
  Trash2,
  Wrench,
  X,
} from 'lucide-react';
import type {
  DetectedModel,
  GlobalUiState,
  GuiConfig,
  GuiLlmConfig,
  LlmProviderProfile,
} from '@/types/mosu';
import { api } from '@/lib/ipc';
import { maskPath } from '@/lib/demo';
import { Button, Card, Input, PillBadge, SubTabs } from '@/components/ui';

type ModelRoleField =
  | 'model'
  | 'write_model'
  | 'reply_model'
  | 'analytics_model'
  | 'bot_model'
  | 'clone_model';

interface ProviderPreset {
  key: string;
  name: string;
  base_url: string;
  protocol: string;
  placeholderKey: string;
  hint: string;
}

const PROVIDER_PRESETS: ProviderPreset[] = [
  {
    key: 'gateway3008',
    name: '本地 3008 网关',
    base_url: 'http://127.0.0.1:3008/v1',
    protocol: 'open_ai_chat',
    placeholderKey: '任意占位 Key 或网关 Token',
    hint: '自动读取 workbuddy / raccoon / codearts 三池、1M 上下文与推理深度',
  },
  {
    key: 'deepseek',
    name: 'DeepSeek 官方',
    base_url: 'https://api.deepseek.com/v1',
    protocol: 'open_ai_chat',
    placeholderKey: 'sk-...',
    hint: '128K 上下文 · deepseek-chat / deepseek-reasoner',
  },
  {
    key: 'openai',
    name: 'OpenAI',
    base_url: 'https://api.openai.com/v1',
    protocol: 'open_ai_responses',
    placeholderKey: 'sk-...',
    hint: 'GPT-5 / GPT-4.1 / o3 / o4-mini（Responses 协议）',
  },
  {
    key: 'anthropic',
    name: 'Anthropic Claude',
    base_url: 'https://api.anthropic.com/v1',
    protocol: 'anthropic_messages',
    placeholderKey: 'sk-ant-...',
    hint: 'Claude Sonnet / Opus（200K 上下文）',
  },
  {
    key: 'gemini',
    name: 'Google Gemini',
    base_url: 'https://generativelanguage.googleapis.com/v1beta',
    protocol: 'gemini_native',
    placeholderKey: 'AIza...',
    hint: 'Gemini 2.5 Pro / Flash（1M 原生上下文）',
  },
  {
    key: 'zhipu',
    name: '智谱 GLM',
    base_url: 'https://open.bigmodel.cn/api/paas/v4',
    protocol: 'open_ai_chat',
    placeholderKey: '智谱 API Key',
    hint: 'GLM-5 / GLM-4.5 / GLM-4-Flash',
  },
  {
    key: 'moonshot',
    name: '月之暗面 Kimi',
    base_url: 'https://api.moonshot.cn/v1',
    protocol: 'open_ai_chat',
    placeholderKey: 'sk-...',
    hint: 'Kimi K2 / K2.5（256K 上下文）',
  },
  {
    key: 'dashscope',
    name: '通义千问 DashScope',
    base_url: 'https://dashscope.aliyuncs.com/compatible-mode/v1',
    protocol: 'open_ai_chat',
    placeholderKey: 'sk-...',
    hint: 'Qwen3 / Qwen-Max / Qwen-Plus',
  },
  {
    key: 'openrouter',
    name: 'OpenRouter',
    base_url: 'https://openrouter.ai/api/v1',
    protocol: 'open_ai_chat',
    placeholderKey: 'sk-or-...',
    hint: '聚合全球模型并自动返回 context_length',
  },
  {
    key: 'ollama',
    name: 'Ollama 本地',
    base_url: 'http://127.0.0.1:11434/v1',
    protocol: 'open_ai_chat',
    placeholderKey: 'ollama',
    hint: '本地离线大模型（可按实际显存手动设置上下文上限）',
  },
];

const MODEL_ROLE_SLOTS: { field: ModelRoleField; label: string; hint: string }[] = [
  { field: 'model', label: '默认 / 管家取证模型', hint: '负责检索规划、工具调用与核心取证' },
  { field: 'write_model', label: '管家成文与总结模型', hint: '负责长证据综合成文（留空沿用默认）' },
  { field: 'reply_model', label: '聊天回复建议模型', hint: '轻量快速生成多风格回复草稿' },
  { field: 'analytics_model', label: '数据分析洞察模型', hint: '生成统计摘要与双人报告点评' },
  { field: 'bot_model', label: '数字分身沙盒模型', hint: '本地分身对话与离线演练' },
  { field: 'clone_model', label: '风格画像提炼模型', hint: '从历史发言提炼语言习惯画像' },
];

const REASONING_OPTIONS = [
  { value: '', label: '跟随模型默认' },
  { value: 'off', label: '关闭' },
  { value: 'low', label: '低 (low)' },
  { value: 'medium', label: '中 (medium)' },
  { value: 'high', label: '高 (high)' },
  { value: 'max', label: '极高 (max)' },
];

const CONTEXT_PRESETS = [
  { value: 0, label: '自动按模型真实上限（推荐）' },
  { value: 65536, label: '64K tokens' },
  { value: 128000, label: '128K tokens' },
  { value: 200000, label: '200K tokens' },
  { value: 300000, label: '300K tokens' },
  { value: 600000, label: '600K tokens' },
  { value: 1000000, label: '1M tokens' },
];

const OUTPUT_PRESETS = [
  { value: 0, label: '自动（最高 64K）' },
  { value: 8192, label: '8K tokens' },
  { value: 16384, label: '16K tokens' },
  { value: 32768, label: '32K tokens' },
  { value: 65536, label: '64K tokens' },
];

export function formatTokenBudget(tokens?: number | null): string {
  if (!tokens || tokens <= 0) return '128K';
  if (tokens >= 1_000_000) {
    const m = tokens / 1_000_000;
    return Number.isInteger(m) ? `${m}M` : `${m.toFixed(1)}M`;
  }
  return `${Math.round(tokens / 1000)}K`;
}

function inferModelContextClient(modelId: string): number {
  const lower = modelId.trim().toLowerCase();
  if (!lower) return 128_000;
  if (
    lower.includes('gemini-2.5') ||
    lower.includes('gemini-3') ||
    lower.includes('deepseek-v4') ||
    lower.includes('glm-5.2') ||
    lower.includes('glm-5.3') ||
    lower.includes('kimi-k3') ||
    lower.includes('gpt-4.1')
  ) {
    return 1_000_000;
  }
  if (lower.includes('gpt-5')) return 400_000;
  if (lower.includes('kimi-k2') || lower.includes('kimi-')) return 256_000;
  if (
    lower.includes('claude') ||
    lower.includes('opus') ||
    lower.includes('sonnet') ||
    lower.includes('haiku') ||
    lower.includes('glm-5') ||
    lower.includes('minimax')
  ) {
    return 200_000;
  }
  return 128_000;
}

function formatFamilyLabel(family?: string | null): string | null {
  if (!family) return null;
  const map: Record<string, string> = {
    claude: 'Claude',
    gpt: 'GPT',
    gemini: 'Gemini',
    glm: 'GLM',
    doubao: '豆包',
    deepseek: 'DeepSeek',
    qwen: 'Qwen',
    kimi: 'Kimi',
    minimax: 'MiniMax',
    grok: 'Grok',
  };
  return map[family.toLowerCase()] ?? family;
}

function hydrateProviders(raw?: GuiLlmConfig | null): {
  providers: LlmProviderProfile[];
  activeId: string;
} {
  if (raw?.providers && raw.providers.length > 0) {
    const activeId =
      raw.active_provider_id && raw.providers.some((p) => p.id === raw.active_provider_id)
        ? raw.active_provider_id
        : raw.providers[0].id;
    return { providers: raw.providers, activeId };
  }
  const baseUrl = raw?.base_url?.trim() || '';
  const is3008 = baseUrl.includes(':3008');
  const initial: LlmProviderProfile = {
    id: is3008 ? 'gateway3008' : 'default',
    name: is3008 ? '本地 3008 网关' : baseUrl ? '默认模型端点' : '本地 3008 网关',
    preset: is3008 ? 'gateway3008' : baseUrl ? null : 'gateway3008',
    base_url: baseUrl || 'http://127.0.0.1:3008/v1',
    api_key: raw?.api_key ?? '',
    protocol: raw?.protocol || 'open_ai_chat',
    enabled: true,
    models: raw?.detected_models ?? [],
  };
  return { providers: [initial], activeId: initial.id };
}

interface CatalogOption {
  providerId: string;
  providerName: string;
  model: DetectedModel;
}

/** Heuristic smart assignment prioritizing large-context flagship for collect/write and fast/low-cost for auxiliary roles. */
function recommendRolesFromCatalog(options: CatalogOption[]): {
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

/** WebKitGTK-safe searchable combobox across all configured providers with real context/capability tags. */
function ModelCombobox({
  value,
  selectedProviderId,
  onSelect,
  options,
  disabled,
  placeholder,
  onFocusSlot,
  multiProvider,
}: {
  value: string;
  selectedProviderId?: string;
  onSelect: (modelId: string, providerId?: string) => void;
  options: CatalogOption[];
  disabled?: boolean;
  placeholder: string;
  onFocusSlot?: () => void;
  multiProvider: boolean;
}) {
  const [open, setOpen] = useState(false);
  const [filter, setFilter] = useState('');
  const boxRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    if (!open) return;
    const onOutside = (e: MouseEvent) => {
      if (boxRef.current && !boxRef.current.contains(e.target as Node)) setOpen(false);
    };
    document.addEventListener('mousedown', onOutside);
    return () => document.removeEventListener('mousedown', onOutside);
  }, [open]);

  const filtered = useMemo(() => {
    const q = filter.trim().toLowerCase();
    if (!q) return options;
    return options.filter(
      (o) =>
        o.model.id.toLowerCase().includes(q) ||
        o.providerName.toLowerCase().includes(q) ||
        (o.model.owned_by && o.model.owned_by.toLowerCase().includes(q)) ||
        (o.model.family && o.model.family.toLowerCase().includes(q)) ||
        (o.model.display_name && o.model.display_name.toLowerCase().includes(q))
    );
  }, [options, filter]);

  return (
    <div ref={boxRef} className="relative">
      <div className="flex items-center">
        <Input
          value={value}
          disabled={disabled}
          onFocus={() => onFocusSlot?.()}
          onChange={(e) => onSelect(e.target.value, selectedProviderId)}
          placeholder={placeholder}
          className={options.length > 0 ? 'pr-14 font-mono-code text-xs' : 'font-mono-code text-xs'}
        />
        {!disabled && value && (
          <button
            type="button"
            title="清空（沿用默认）"
            aria-label="清空模型"
            onClick={() => onSelect('', undefined)}
            className={`absolute ${options.length > 0 ? 'right-7' : 'right-2'} rounded p-0.5 text-[var(--text-muted)] hover:bg-[var(--surface-hover)] hover:text-[var(--text-primary)] cursor-pointer`}
          >
            <X className="h-3 w-3" />
          </button>
        )}
        {!disabled && options.length > 0 && (
          <button
            type="button"
            title={`从 ${options.length} 个已探测模型中选择`}
            aria-label="展开可用模型列表"
            onClick={() => {
              onFocusSlot?.();
              setOpen((v) => !v);
              setFilter('');
            }}
            className="absolute right-1 flex h-6 w-6 items-center justify-center rounded-md text-[var(--text-secondary)] hover:bg-[var(--surface-hover)] hover:text-[var(--text-primary)] cursor-pointer"
          >
            <ChevronDown
              className={`h-3.5 w-3.5 transition-transform duration-150 ${open ? 'rotate-180' : ''}`}
            />
          </button>
        )}
      </div>

      {open && options.length > 0 && (
        <div
          className="absolute left-0 right-0 top-9 z-40 overflow-hidden rounded-xl border border-[var(--divider)] bg-[var(--bg-card)]"
          style={{ boxShadow: 'var(--shadow-popover)' }}
        >
          <div className="flex items-center gap-1.5 border-b border-[var(--divider)] px-2.5 py-2">
            <Search className="h-3.5 w-3.5 shrink-0 text-[var(--text-muted)]" />
            <input
              autoFocus
              value={filter}
              onChange={(e) => setFilter(e.target.value)}
              placeholder={`搜索 ${options.length} 个模型（支持池/厂商/ID）…`}
              className="w-full bg-transparent text-xs text-[var(--text-primary)] placeholder:text-[var(--text-muted)] focus:outline-none"
            />
            {filter && (
              <button
                type="button"
                aria-label="清除搜索"
                onClick={() => setFilter('')}
                className="text-[var(--text-muted)] hover:text-[var(--text-primary)] cursor-pointer"
              >
                <X className="h-3 w-3" />
              </button>
            )}
          </div>
          <div className="max-h-64 overflow-y-auto p-1">
            {filtered.map((opt) => {
              const selected =
                value === opt.model.id &&
                (!selectedProviderId || selectedProviderId === opt.providerId);
              const ctxText = formatTokenBudget(
                opt.model.context_window ?? inferModelContextClient(opt.model.id)
              );
              return (
                <button
                  key={`${opt.providerId}:${opt.model.id}`}
                  type="button"
                  onClick={() => {
                    onSelect(opt.model.id, opt.providerId);
                    setOpen(false);
                  }}
                  className={`flex w-full items-center justify-between gap-2 rounded-md px-2.5 py-1.5 text-left text-xs transition-colors cursor-pointer ${
                    selected
                      ? 'bg-[var(--surface-selected)] font-medium text-[var(--text-primary)]'
                      : 'text-[var(--text-primary)] hover:bg-[var(--surface-hover)]'
                  }`}
                >
                  <span className="flex min-w-0 items-center gap-1.5">
                    {selected ? (
                      <Check className="h-3.5 w-3.5 shrink-0 text-[var(--accent-primary)]" />
                    ) : (
                      <span className="h-3.5 w-3.5 shrink-0" />
                    )}
                    <span className="truncate font-mono-code">{opt.model.id}</span>
                  </span>
                  <span className="flex shrink-0 items-center gap-1 text-[10px]">
                    <span className="rounded bg-[var(--bg-card-elevated)] px-1.5 py-0.5 font-mono-code tabular-nums-strict text-[var(--accent-primary)]">
                      {ctxText}
                    </span>
                    {opt.model.supports_reasoning && (
                      <span className="rounded bg-[var(--bg-card-elevated)] px-1 py-0.5 text-[var(--text-secondary)]">
                        推理
                      </span>
                    )}
                    {opt.model.credits && (
                      <span className="font-mono-code text-[var(--text-muted)]">
                        {opt.model.credits}
                      </span>
                    )}
                    {multiProvider && (
                      <span className="rounded border border-[var(--divider)] px-1 py-0.5 text-[var(--text-muted)]">
                        {opt.providerName}
                      </span>
                    )}
                  </span>
                </button>
              );
            })}
            {filtered.length === 0 && (
              <div className="py-4 text-center text-xs text-[var(--text-muted)]">
                未找到匹配 “{filter}” 的模型（也可直接在输入框手动填写 ID）
              </div>
            )}
          </div>
        </div>
      )}
    </div>
  );
}

export function SettingsView({
  ui,
  config,
  onConfigUpdated,
  onThemeChange,
  onDemoChange,
  onToggleLock,
  onToast,
}: {
  ui: GlobalUiState;
  config: GuiConfig;
  onConfigUpdated: (cfg: GuiConfig, nextUi?: GlobalUiState) => void;
  onThemeChange: (theme: 'light' | 'dark') => void;
  onDemoChange: (enabled: boolean) => void;
  onToggleLock: () => void;
  onToast: (msg: string) => void;
}) {
  const [subTab, setSubTab] = useState<'models' | 'appearance' | 'storage'>('models');
  const initialHydrated = useMemo(() => hydrateProviders(config.llm), [config.llm]);

  const [providers, setProviders] = useState<LlmProviderProfile[]>(initialHydrated.providers);
  const [activeProviderId, setActiveProviderId] = useState<string>(initialHydrated.activeId);
  const [roleModels, setRoleModels] = useState<Record<ModelRoleField, string>>(() => ({
    model: config.llm?.model ?? '',
    write_model: config.llm?.write_model ?? '',
    reply_model: config.llm?.reply_model ?? '',
    analytics_model: config.llm?.analytics_model ?? '',
    bot_model: config.llm?.bot_model ?? '',
    clone_model: config.llm?.clone_model ?? '',
  }));
  const [roleProviders, setRoleProviders] = useState<Record<string, string>>(
    () => config.llm?.role_providers ?? {}
  );
  const [contextWindowOverride, setContextWindowOverride] = useState<number>(
    () => config.llm?.context_window ?? 0
  );
  const [maxOutputOverride, setMaxOutputOverride] = useState<number>(
    () => config.llm?.max_output_tokens ?? 0
  );
  const [reasoningEffort, setReasoningEffort] = useState<string>(
    () => config.llm?.reasoning_effort ?? ''
  );

  const [closeToTray, setCloseToTray] = useState(config.close_to_tray ?? true);
  const [autoSyncEnabled, setAutoSyncEnabled] = useState(config.auto_sync_enabled ?? true);
  const [autoSyncInterval, setAutoSyncInterval] = useState(config.auto_sync_interval_secs ?? 8);
  const [momentsDownloadMedia, setMomentsDownloadMedia] = useState(
    config.moments_download_media ?? true
  );
  const [detecting, setDetecting] = useState(false);
  const [saving, setSaving] = useState(false);
  const [modelSearch, setModelSearch] = useState('');
  const [poolFilter, setPoolFilter] = useState<string>('all');
  const [activeSlot, setActiveSlot] = useState<ModelRoleField>('model');
  const [presetPickerOpen, setPresetPickerOpen] = useState(false);

  useEffect(() => {
    const h = hydrateProviders(config.llm);
    setProviders(h.providers);
    setActiveProviderId(h.activeId);
    setRoleModels({
      model: config.llm?.model ?? '',
      write_model: config.llm?.write_model ?? '',
      reply_model: config.llm?.reply_model ?? '',
      analytics_model: config.llm?.analytics_model ?? '',
      bot_model: config.llm?.bot_model ?? '',
      clone_model: config.llm?.clone_model ?? '',
    });
    setRoleProviders(config.llm?.role_providers ?? {});
    setContextWindowOverride(config.llm?.context_window ?? 0);
    setMaxOutputOverride(config.llm?.max_output_tokens ?? 0);
    setReasoningEffort(config.llm?.reasoning_effort ?? '');
    setCloseToTray(config.close_to_tray ?? true);
    setAutoSyncEnabled(config.auto_sync_enabled ?? true);
    setAutoSyncInterval(config.auto_sync_interval_secs ?? 8);
    setMomentsDownloadMedia(config.moments_download_media ?? true);
  }, [config]);

  const activeProvider = useMemo(
    () => providers.find((p) => p.id === activeProviderId) ?? providers[0],
    [providers, activeProviderId]
  );

  const updateActiveProvider = (patch: Partial<LlmProviderProfile>) => {
    setProviders((prev) =>
      prev.map((p) => (p.id === activeProvider.id ? { ...p, ...patch } : p))
    );
  };

  const handleAddPresetProvider = (preset: ProviderPreset) => {
    const existing = providers.find(
      (p) => p.preset === preset.key || p.base_url.trim() === preset.base_url
    );
    if (existing) {
      setActiveProviderId(existing.id);
      setPresetPickerOpen(false);
      onToast(`已切换到已配置的「${existing.name}」`);
      return;
    }
    const id = `${preset.key}_${Date.now().toString(36).slice(-4)}`;
    const next: LlmProviderProfile = {
      id,
      name: preset.name,
      preset: preset.key,
      base_url: preset.base_url,
      api_key: '',
      protocol: preset.protocol,
      enabled: true,
      models: [],
    };
    setProviders((prev) => [...prev, next]);
    setActiveProviderId(id);
    setPoolFilter('all');
    setModelSearch('');
    setPresetPickerOpen(false);
    onToast(`已添加服务商「${preset.name}」，填写 Key 后点击探测模型`);
  };

  const handleAddCustomProvider = () => {
    const id = `custom_${Date.now().toString(36).slice(-4)}`;
    const next: LlmProviderProfile = {
      id,
      name: `自定义端点 ${providers.length + 1}`,
      preset: null,
      base_url: '',
      api_key: '',
      protocol: 'open_ai_chat',
      enabled: true,
      models: [],
    };
    setProviders((prev) => [...prev, next]);
    setActiveProviderId(id);
    setPoolFilter('all');
    setModelSearch('');
    setPresetPickerOpen(false);
  };

  const handleRemoveProvider = (id: string) => {
    if (providers.length <= 1) {
      onToast('至少保留一个模型服务商端点');
      return;
    }
    const remaining = providers.filter((p) => p.id !== id);
    setProviders(remaining);
    if (activeProviderId === id) {
      setActiveProviderId(remaining[0].id);
    }
    setRoleProviders((prev) => {
      const next = { ...prev };
      for (const [role, pid] of Object.entries(next)) {
        if (pid === id) delete next[role];
      }
      return next;
    });
  };

  const allCatalogOptions = useMemo<CatalogOption[]>(() => {
    const out: CatalogOption[] = [];
    for (const p of providers) {
      if (!p.enabled) continue;
      for (const m of p.models) {
        out.push({ providerId: p.id, providerName: p.name, model: m });
      }
    }
    return out;
  }, [providers]);

  const activeProviderModels = activeProvider?.models ?? [];
  const ownerPools = useMemo(() => {
    const counts = new Map<string, number>();
    for (const m of activeProviderModels) {
      const pool = m.owned_by?.trim();
      if (pool) counts.set(pool, (counts.get(pool) ?? 0) + 1);
    }
    return Array.from(counts.entries()).sort((a, b) => b[1] - a[1]);
  }, [activeProviderModels]);

  const filteredProviderModels = useMemo(() => {
    const q = modelSearch.trim().toLowerCase();
    return activeProviderModels.filter((m) => {
      if (poolFilter !== 'all' && (m.owned_by?.trim() || '') !== poolFilter) return false;
      if (!q) return true;
      return (
        m.id.toLowerCase().includes(q) ||
        (m.display_name && m.display_name.toLowerCase().includes(q)) ||
        (m.family && m.family.toLowerCase().includes(q)) ||
        (m.owned_by && m.owned_by.toLowerCase().includes(q)) ||
        (m.description && m.description.toLowerCase().includes(q))
      );
    });
  }, [activeProviderModels, poolFilter, modelSearch]);

  // Compute effective runtime context window & max output for live preview
  const effectiveRuntimePreview = useMemo(() => {
    const collectId = roleModels.model.trim() || roleModels.write_model.trim();
    const writeId = roleModels.write_model.trim() || collectId;
    const findMeta = (id: string) =>
      allCatalogOptions.find((o) => o.model.id === id)?.model ?? null;
    const cMeta = findMeta(collectId);
    const wMeta = findMeta(writeId);
    const cCtx = cMeta?.context_window ?? inferModelContextClient(collectId);
    const wCtx = wMeta?.context_window ?? inferModelContextClient(writeId);
    const autoCtx = Math.min(cCtx, wCtx);
    const finalCtx = contextWindowOverride >= 8192 ? contextWindowOverride : autoCtx;
    const autoOut = Math.min(
      65536,
      Math.max(cMeta?.max_output_tokens ?? 16384, wMeta?.max_output_tokens ?? 16384)
    );
    const finalOut = maxOutputOverride >= 1024 ? maxOutputOverride : autoOut;
    return {
      collectId,
      finalCtx,
      finalOut,
      fromDetected: Boolean(cMeta?.context_window || wMeta?.context_window),
    };
  }, [roleModels, allCatalogOptions, contextWindowOverride, maxOutputOverride]);

  const buildNextLlmConfig = (
    nextProviders = providers,
    nextActiveId = activeProviderId,
    nextRoleModels = roleModels,
    nextRoleProviders = roleProviders
  ): GuiLlmConfig => {
    const primaryProvider =
      nextProviders.find((p) => p.id === (nextRoleProviders.model || nextActiveId)) ??
      nextProviders[0];
    const writeProvider = nextRoleProviders.write_model
      ? nextProviders.find((p) => p.id === nextRoleProviders.write_model)
      : undefined;

    return {
      ...config.llm,
      base_url: primaryProvider?.base_url.trim() || '',
      api_key: primaryProvider?.api_key.trim() || '',
      protocol: primaryProvider?.protocol || 'open_ai_chat',
      write_base_url:
        writeProvider && writeProvider.id !== primaryProvider?.id
          ? writeProvider.base_url.trim()
          : null,
      write_api_key:
        writeProvider && writeProvider.id !== primaryProvider?.id
          ? writeProvider.api_key.trim()
          : null,
      model: nextRoleModels.model.trim() || null,
      write_model: nextRoleModels.write_model.trim() || null,
      reply_model: nextRoleModels.reply_model.trim() || null,
      analytics_model: nextRoleModels.analytics_model.trim() || null,
      bot_model: nextRoleModels.bot_model.trim() || null,
      clone_model: nextRoleModels.clone_model.trim() || null,
      detected_models: primaryProvider?.models ?? [],
      providers: nextProviders,
      active_provider_id: nextActiveId,
      role_providers: nextRoleProviders,
      context_window: contextWindowOverride >= 8192 ? contextWindowOverride : null,
      max_output_tokens: maxOutputOverride >= 1024 ? maxOutputOverride : null,
      reasoning_effort: reasoningEffort.trim() || null,
    };
  };

  const handleSave = async (overrides?: {
    closeToTray?: boolean;
    autoSyncEnabled?: boolean;
    autoSyncInterval?: number;
    momentsDownloadMedia?: boolean;
    llmOverride?: GuiLlmConfig;
  }) => {
    setSaving(true);
    try {
      const nextCfg: GuiConfig = {
        ...config,
        close_to_tray: overrides?.closeToTray ?? closeToTray,
        auto_sync_enabled: overrides?.autoSyncEnabled ?? autoSyncEnabled,
        auto_sync_interval_secs: overrides?.autoSyncInterval ?? autoSyncInterval,
        moments_download_media: overrides?.momentsDownloadMedia ?? momentsDownloadMedia,
        llm: overrides?.llmOverride ?? buildNextLlmConfig(),
      };
      const nextUi = await api.saveConfig(nextCfg);
      onConfigUpdated(nextCfg, nextUi);
      onToast('模型与系统配置已保存到 config.json');
    } catch (e) {
      onToast(String(e));
    } finally {
      setSaving(false);
    }
  };

  const activeSlotLabel =
    MODEL_ROLE_SLOTS.find((s) => s.field === activeSlot)?.label ?? '默认 / 管家取证模型';
  const totalDetectedCount = allCatalogOptions.length;

  return (
    <div className="flex h-full flex-col overflow-hidden bg-[var(--bg-canvas)]">
      <div className="flex shrink-0 items-center justify-between px-6 pt-4 pb-1">
        <SubTabs
          value={subTab}
          onChange={setSubTab}
          tabs={[
            { id: 'models', label: '模型接入与上下文配置', badge: totalDetectedCount || undefined },
            { id: 'appearance', label: '外观、托盘与同步' },
            { id: 'storage', label: '存储路径与关于' },
          ]}
        />
      </div>

      <div className="flex-1 overflow-y-auto px-6 py-5">
        <div className="mx-auto max-w-5xl space-y-5">
          {subTab === 'models' && (
            <>
              {/* 1. Multi-Provider Registry + Presets (OpenCode / DeepSeek Harness / 3008 style) */}
              <Card className="space-y-4 p-5">
                <div className="flex flex-wrap items-center justify-between gap-2">
                  <div className="flex items-center gap-2">
                    <Server className="h-4 w-4 text-[var(--accent-primary)]" />
                    <h3 className="font-serif-cjk text-base font-semibold">
                      模型服务商与多端点（兼容 3008 网关 / OpenCode / DeepSeek）
                    </h3>
                  </div>
                  <div className="flex items-center gap-1.5">
                    <Button
                      variant="secondary"
                      size="xs"
                      disabled={ui.demo_mode}
                      onClick={() => setPresetPickerOpen((v) => !v)}
                    >
                      <Plus className="h-3.5 w-3.5" />
                      添加服务商预设
                    </Button>
                    <Button
                      variant="primary"
                      size="xs"
                      disabled={detecting || ui.demo_mode || !activeProvider?.base_url.trim()}
                      onClick={async () => {
                        if (!activeProvider) return;
                        setDetecting(true);
                        try {
                          const models = await api.detectLlmModels(
                            activeProvider.base_url,
                            activeProvider.api_key,
                            activeProvider.protocol || 'open_ai_chat'
                          );
                          const nextProviders = providers.map((p) =>
                            p.id === activeProvider.id ? { ...p, models } : p
                          );
                          setProviders(nextProviders);
                          setPoolFilter('all');
                          setModelSearch('');

                          const nextRoles = { ...roleModels };
                          const nextRoleProvs = { ...roleProviders };
                          if (!nextRoles.model.trim() && models[0]) {
                            nextRoles.model = models[0].id;
                            nextRoleProvs.model = activeProvider.id;
                            setRoleModels(nextRoles);
                            setRoleProviders(nextRoleProvs);
                          }
                          // Persist immediately so detected real context windows (e.g. 1M) take effect right away
                          const nextLlm = buildNextLlmConfig(
                            nextProviders,
                            activeProvider.id,
                            nextRoles,
                            nextRoleProvs
                          );
                          await handleSave({ llmOverride: nextLlm });
                          const maxCtx = Math.max(
                            ...models.map((m) => m.context_window ?? 128000),
                            128000
                          );
                          onToast(
                            `探测并保存成功：发现 ${models.length} 个模型（最高上下文 ${formatTokenBudget(maxCtx)}）`
                          );
                        } catch (e) {
                          onToast(String(e));
                        } finally {
                          setDetecting(false);
                        }
                      }}
                    >
                      <RefreshCw className={`h-3.5 w-3.5 ${detecting ? 'animate-spin' : ''}`} />
                      {detecting ? '探测模型与参数中…' : '探测可用模型与真实窗口'}
                    </Button>
                  </div>
                </div>

                {/* Quick-add Provider Presets Drawer */}
                {presetPickerOpen && !ui.demo_mode && (
                  <div className="rounded-xl border border-[var(--divider)] bg-[var(--bg-card-elevated)]/70 p-3.5 space-y-2.5">
                    <div className="flex items-center justify-between text-xs">
                      <span className="font-medium text-[var(--text-primary)]">
                        选择常用模型服务商预设（自动填入端点与协议）
                      </span>
                      <button
                        type="button"
                        onClick={() => setPresetPickerOpen(false)}
                        className="text-[var(--text-muted)] hover:text-[var(--text-primary)] cursor-pointer"
                      >
                        <X className="h-3.5 w-3.5" />
                      </button>
                    </div>
                    <div className="grid grid-cols-1 gap-2 sm:grid-cols-2 lg:grid-cols-3">
                      {PROVIDER_PRESETS.map((preset) => (
                        <button
                          key={preset.key}
                          type="button"
                          onClick={() => handleAddPresetProvider(preset)}
                          className="rounded-lg border border-[var(--divider)] bg-[var(--bg-card)] px-3 py-2 text-left transition-colors hover:border-[var(--accent-primary)] hover:bg-[var(--surface-hover)] cursor-pointer"
                        >
                          <div className="flex items-center justify-between gap-2">
                            <span className="text-xs font-medium text-[var(--text-primary)]">
                              {preset.name}
                            </span>
                            <span className="font-mono-code text-[10px] text-[var(--text-muted)]">
                              {preset.protocol === 'open_ai_responses'
                                ? 'Responses'
                                : preset.protocol === 'anthropic_messages'
                                  ? 'Anthropic'
                                  : preset.protocol === 'gemini_native'
                                    ? 'Gemini'
                                    : 'OpenAI'}
                            </span>
                          </div>
                          <div className="mt-0.5 truncate text-[11px] text-[var(--text-muted)]">
                            {preset.hint}
                          </div>
                        </button>
                      ))}
                      <button
                        type="button"
                        onClick={handleAddCustomProvider}
                        className="flex items-center justify-center gap-1.5 rounded-lg border border-dashed border-[var(--divider)] bg-[var(--bg-card)]/60 px-3 py-2 text-xs text-[var(--text-secondary)] hover:border-[var(--accent-primary)] hover:text-[var(--text-primary)] cursor-pointer"
                      >
                        <Plus className="h-3.5 w-3.5" />
                        自定义 OpenAI / 兼容端点
                      </button>
                    </div>
                  </div>
                )}

                {/* Configured Provider Tabs */}
                <div className="flex flex-wrap items-center gap-1.5">
                  {providers.map((p) => {
                    const selected = p.id === activeProvider?.id;
                    return (
                      <div
                        key={p.id}
                        className={`inline-flex items-center rounded-lg border text-xs transition-colors ${
                          selected
                            ? 'border-[var(--accent-primary)] bg-[var(--surface-selected)] font-medium text-[var(--text-primary)]'
                            : 'border-[var(--divider)] bg-[var(--bg-card-elevated)]/55 text-[var(--text-secondary)] hover:bg-[var(--surface-hover)]'
                        }`}
                      >
                        <button
                          type="button"
                          onClick={() => {
                            setActiveProviderId(p.id);
                            setPoolFilter('all');
                            setModelSearch('');
                          }}
                          className="inline-flex h-8 items-center gap-1.5 px-3 cursor-pointer"
                        >
                          <span
                            className={`h-1.5 w-1.5 rounded-full ${
                              p.models.length > 0
                                ? 'bg-[var(--status-ok)]'
                                : p.base_url.trim()
                                  ? 'bg-[var(--status-warn)]'
                                  : 'bg-[var(--text-muted)]'
                            }`}
                          />
                          <span>{p.name}</span>
                          {p.models.length > 0 && (
                            <span className="rounded-full bg-[var(--bg-card)] px-1.5 font-mono-code text-[10px] tabular-nums-strict text-[var(--text-muted)]">
                              {p.models.length}
                            </span>
                          )}
                        </button>
                        {providers.length > 1 && !ui.demo_mode && (
                          <button
                            type="button"
                            title={`移除 ${p.name}`}
                            aria-label={`移除 ${p.name}`}
                            onClick={() => handleRemoveProvider(p.id)}
                            className="pr-2 text-[var(--text-muted)] hover:text-[var(--status-err)] cursor-pointer"
                          >
                            <Trash2 className="h-3 w-3" />
                          </button>
                        )}
                      </div>
                    );
                  })}
                </div>

                {/* Active Provider Endpoint Form */}
                {activeProvider && (
                  <div className="grid grid-cols-1 gap-3 md:grid-cols-12 text-xs">
                    <div className="space-y-1 md:col-span-3">
                      <label className="font-medium text-[var(--text-secondary)]">服务商名称</label>
                      <Input
                        value={activeProvider.name}
                        disabled={ui.demo_mode}
                        onChange={(e) => updateActiveProvider({ name: e.target.value })}
                        placeholder="如 本地 3008 网关"
                      />
                    </div>
                    <div className="space-y-1 md:col-span-5">
                      <label className="font-medium text-[var(--text-secondary)]">API Base URL</label>
                      <Input
                        value={ui.demo_mode ? '<脱敏端点地址>' : activeProvider.base_url}
                        disabled={ui.demo_mode}
                        onChange={(e) => updateActiveProvider({ base_url: e.target.value })}
                        placeholder="http://127.0.0.1:3008/v1 或 https://api.deepseek.com/v1"
                        className="font-mono-code text-xs"
                      />
                    </div>
                    <div className="space-y-1 md:col-span-4">
                      <label className="font-medium text-[var(--text-secondary)]">协议类型</label>
                      <select
                        value={activeProvider.protocol || 'open_ai_chat'}
                        disabled={ui.demo_mode}
                        onChange={(e) => updateActiveProvider({ protocol: e.target.value })}
                        className="h-8 w-full rounded-lg border border-[var(--divider)] bg-[var(--bg-input)] px-2.5 text-xs text-[var(--text-primary)]"
                      >
                        <option value="open_ai_chat">OpenAI Chat Completions</option>
                        <option value="open_ai_responses">OpenAI Responses</option>
                        <option value="anthropic_messages">Anthropic Messages</option>
                        <option value="gemini_native">Gemini Native</option>
                      </select>
                    </div>
                    <div className="space-y-1 md:col-span-12">
                      <label className="font-medium text-[var(--text-secondary)]">API Key / Token</label>
                      <Input
                        type="password"
                        value={ui.demo_mode ? '' : activeProvider.api_key}
                        disabled={ui.demo_mode}
                        onChange={(e) => updateActiveProvider({ api_key: e.target.value })}
                        placeholder={
                          ui.demo_mode
                            ? '<演示脱敏模式已隐藏 API Key>'
                            : 'sk-...（本地 3008 网关或 Ollama 可填任意占位值）'
                        }
                      />
                    </div>
                  </div>
                )}
              </Card>

              {/* 2. Detected Models Explorer for Active Provider (with 3008 pools, 1M context, reasoning, vision, credits) */}
              {activeProviderModels.length > 0 && !ui.demo_mode && (
                <Card variant="recessed" className="space-y-3 p-4">
                  <div className="flex flex-wrap items-center justify-between gap-2">
                    <div>
                      <div className="flex flex-wrap items-center gap-2">
                        <span className="font-serif-cjk text-sm font-semibold text-[var(--text-primary)]">
                          {activeProvider.name} · 已探测模型目录
                        </span>
                        <PillBadge tone="ok">{activeProviderModels.length} 个可用</PillBadge>
                      </div>
                      <p className="mt-0.5 text-[11px] text-[var(--text-muted)]">
                        点击模型卡片直接分配到「
                        <span className="font-medium text-[var(--accent-primary)]">
                          {activeSlotLabel}
                        </span>
                        」；已自动读取每个模型的真实上下文上限、最大输出与推理能力。
                      </p>
                    </div>
                    <div className="flex flex-wrap items-center gap-1.5">
                      <Button
                        variant="secondary"
                        size="xs"
                        onClick={() => {
                          const rec = recommendRolesFromCatalog(allCatalogOptions);
                          setRoleModels((prev) => ({ ...prev, ...rec.roles }));
                          setRoleProviders((prev) => ({ ...prev, ...rec.roleProviders }));
                          onToast(
                            `已智能分配：主模型 ${rec.roles.model ?? ''}，快速辅助 ${rec.roles.reply_model ?? ''}`
                          );
                        }}
                      >
                        <Sparkles className="h-3.5 w-3.5 text-[var(--accent-primary)]" />
                        一键智能分配
                      </Button>
                      {roleModels.model.trim() && (
                        <Button
                          variant="ghost"
                          size="xs"
                          onClick={() => {
                            const base = roleModels.model.trim();
                            const prov = roleProviders.model || activeProvider.id;
                            setRoleModels({
                              model: base,
                              write_model: base,
                              reply_model: base,
                              analytics_model: base,
                              bot_model: base,
                              clone_model: base,
                            });
                            setRoleProviders({
                              model: prov,
                              write_model: prov,
                              reply_model: prov,
                              analytics_model: prov,
                              bot_model: prov,
                              clone_model: prov,
                            });
                            onToast(`全部角色已统一套用 ${base}`);
                          }}
                        >
                          全角色套用默认模型
                        </Button>
                      )}
                    </div>
                  </div>

                  {/* Pool Filter (e.g. workbuddy / raccoon / codearts) + Search */}
                  <div className="flex flex-wrap items-center gap-2">
                    {ownerPools.length > 1 && (
                      <div className="flex flex-wrap items-center gap-1">
                        <button
                          type="button"
                          onClick={() => setPoolFilter('all')}
                          className={`h-7 rounded-md px-2.5 text-[11px] font-medium transition-colors cursor-pointer ${
                            poolFilter === 'all'
                              ? 'bg-[var(--accent-action)] text-white'
                              : 'border border-[var(--divider)] bg-[var(--bg-card)] text-[var(--text-secondary)] hover:bg-[var(--surface-hover)]'
                          }`}
                        >
                          全部 ({activeProviderModels.length})
                        </button>
                        {ownerPools.map(([pool, count]) => (
                          <button
                            key={pool}
                            type="button"
                            onClick={() => setPoolFilter(pool)}
                            className={`h-7 rounded-md px-2.5 text-[11px] font-medium transition-colors cursor-pointer ${
                              poolFilter === pool
                                ? 'bg-[var(--accent-action)] text-white'
                                : 'border border-[var(--divider)] bg-[var(--bg-card)] text-[var(--text-secondary)] hover:bg-[var(--surface-hover)]'
                            }`}
                          >
                            {pool} ({count})
                          </button>
                        ))}
                      </div>
                    )}
                    {activeProviderModels.length > 6 && (
                      <div className="relative min-w-[220px] flex-1">
                        <Search className="pointer-events-none absolute left-2.5 top-2 h-3.5 w-3.5 text-[var(--text-muted)]" />
                        <Input
                          value={modelSearch}
                          onChange={(e) => setModelSearch(e.target.value)}
                          placeholder="按模型名、池子或能力检索，如 deepseek / glm / claude / flash…"
                          className="h-7 pl-8 text-xs"
                        />
                      </div>
                    )}
                  </div>

                  {/* Rich Model Cards Grid */}
                  <div className="grid max-h-56 grid-cols-1 gap-2 overflow-y-auto pr-1 sm:grid-cols-2 lg:grid-cols-3">
                    {filteredProviderModels.map((m) => {
                      const isCurrentSlot =
                        roleModels[activeSlot] === m.id &&
                        (!roleProviders[activeSlot] ||
                          roleProviders[activeSlot] === activeProvider.id);
                      const ctxLabel = formatTokenBudget(
                        m.context_window ?? inferModelContextClient(m.id)
                      );
                      const outLabel = formatTokenBudget(m.max_output_tokens ?? 16384);
                      const fam = formatFamilyLabel(m.family);
                      return (
                        <button
                          key={m.id}
                          type="button"
                          title={m.description || m.id}
                          onClick={() => {
                            setRoleModels((prev) => ({ ...prev, [activeSlot]: m.id }));
                            setRoleProviders((prev) => ({
                              ...prev,
                              [activeSlot]: activeProvider.id,
                            }));
                            onToast(
                              `已将「${activeSlotLabel}」设为 ${m.id}（上下文 ${ctxLabel}）`
                            );
                          }}
                          className={`flex flex-col justify-between rounded-lg border p-2.5 text-left transition-colors cursor-pointer ${
                            isCurrentSlot
                              ? 'border-[var(--accent-primary)] bg-[var(--surface-selected)]'
                              : 'border-[var(--divider)] bg-[var(--bg-card)] hover:border-[var(--accent-primary)]'
                          }`}
                        >
                          <div className="flex items-start justify-between gap-1.5">
                            <span className="truncate font-mono-code text-xs font-medium text-[var(--text-primary)]">
                              {m.id}
                            </span>
                            {isCurrentSlot ? (
                              <Check className="h-3.5 w-3.5 shrink-0 text-[var(--accent-primary)]" />
                            ) : m.credits ? (
                              <span className="shrink-0 font-mono-code text-[10px] text-[var(--text-muted)]">
                                {m.credits}
                              </span>
                            ) : null}
                          </div>
                          <div className="mt-1.5 flex flex-wrap items-center gap-1 text-[10px]">
                            <span className="rounded bg-[var(--accent-primary)]/12 px-1.5 py-0.5 font-mono-code font-medium tabular-nums-strict text-[var(--accent-primary)]">
                              {ctxLabel} 上下文
                            </span>
                            <span className="rounded bg-[var(--bg-card-elevated)] px-1.5 py-0.5 font-mono-code tabular-nums-strict text-[var(--text-muted)]">
                              出 {outLabel}
                            </span>
                            {m.supports_reasoning && (
                              <span
                                title={
                                  m.reasoning_efforts?.length
                                    ? `支持推理档位: ${m.reasoning_efforts.join(' / ')}`
                                    : '支持深度推理'
                                }
                                className="inline-flex items-center gap-0.5 rounded bg-[var(--bg-card-elevated)] px-1 py-0.5 text-[var(--text-secondary)]"
                              >
                                <Brain className="h-2.5 w-2.5" />
                                推理
                              </span>
                            )}
                            {m.supports_vision && (
                              <span className="inline-flex items-center gap-0.5 rounded bg-[var(--bg-card-elevated)] px-1 py-0.5 text-[var(--text-secondary)]">
                                <Eye className="h-2.5 w-2.5" />
                                视觉
                              </span>
                            )}
                            {m.supports_tool_calls && (
                              <span className="inline-flex items-center gap-0.5 rounded bg-[var(--bg-card-elevated)] px-1 py-0.5 text-[var(--text-secondary)]">
                                <Wrench className="h-2.5 w-2.5" />
                                工具
                              </span>
                            )}
                            {!m.supports_reasoning && fam && (
                              <span className="rounded bg-[var(--bg-card-elevated)] px-1 py-0.5 text-[var(--text-muted)]">
                                {fam}
                              </span>
                            )}
                          </div>
                        </button>
                      );
                    })}
                  </div>
                </Card>
              )}

              {/* 3. Context Window & Reasoning Budget (OpenCode limit.context + DeepSeek Harness reasoning_effort) */}
              <Card className="space-y-4 p-5">
                <div className="flex flex-wrap items-center justify-between gap-2">
                  <div className="flex items-center gap-2">
                    <Gauge className="h-4 w-4 text-[var(--accent-primary)]" />
                    <h3 className="font-serif-cjk text-base font-semibold">
                      上下文窗口与推理深度（防 32K 误压缩截断）
                    </h3>
                  </div>
                  <div className="flex flex-wrap items-center gap-1.5 text-xs">
                    <PillBadge tone="ok">
                      当前生效窗口：{formatTokenBudget(effectiveRuntimePreview.finalCtx)} tokens
                    </PillBadge>
                    <PillBadge tone="neutral">
                      最大输出：{formatTokenBudget(effectiveRuntimePreview.finalOut)}
                    </PillBadge>
                  </div>
                </div>

                <div className="grid grid-cols-1 gap-3.5 md:grid-cols-3 text-xs">
                  <div className="space-y-1">
                    <label className="font-medium text-[var(--text-secondary)]">
                      上下文窗口上限 (limit.context)
                    </label>
                    <select
                      value={
                        CONTEXT_PRESETS.some((p) => p.value === contextWindowOverride)
                          ? contextWindowOverride
                          : 0
                      }
                      disabled={ui.demo_mode}
                      onChange={(e) => setContextWindowOverride(Number(e.target.value))}
                      className="h-8 w-full rounded-lg border border-[var(--divider)] bg-[var(--bg-input)] px-2.5 text-xs text-[var(--text-primary)]"
                    >
                      {CONTEXT_PRESETS.map((p) => (
                        <option key={p.value} value={p.value}>
                          {p.label}
                        </option>
                      ))}
                    </select>
                    <div className="text-[11px] text-[var(--text-muted)]">
                      {effectiveRuntimePreview.fromDetected
                        ? '已自动从端点元数据读取真实窗口，不再卡死 32K。'
                        : '未探测时按 2026 模型目录自动识别（128K–1M）。'}
                    </div>
                  </div>

                  <div className="space-y-1">
                    <label className="font-medium text-[var(--text-secondary)]">
                      单轮最大输出 (limit.output)
                    </label>
                    <select
                      value={
                        OUTPUT_PRESETS.some((p) => p.value === maxOutputOverride)
                          ? maxOutputOverride
                          : 0
                      }
                      disabled={ui.demo_mode}
                      onChange={(e) => setMaxOutputOverride(Number(e.target.value))}
                      className="h-8 w-full rounded-lg border border-[var(--divider)] bg-[var(--bg-input)] px-2.5 text-xs text-[var(--text-primary)]"
                    >
                      {OUTPUT_PRESETS.map((p) => (
                        <option key={p.value} value={p.value}>
                          {p.label}
                        </option>
                      ))}
                    </select>
                    <div className="text-[11px] text-[var(--text-muted)]">
                      深度思考模型建议 ≥16K，避免思考链占满输出额度。
                    </div>
                  </div>

                  <div className="space-y-1">
                    <label className="font-medium text-[var(--text-secondary)]">
                      推理思考深度 (reasoning_effort)
                    </label>
                    <select
                      value={reasoningEffort}
                      disabled={ui.demo_mode}
                      onChange={(e) => setReasoningEffort(e.target.value)}
                      className="h-8 w-full rounded-lg border border-[var(--divider)] bg-[var(--bg-input)] px-2.5 text-xs text-[var(--text-primary)]"
                    >
                      {REASONING_OPTIONS.map((opt) => (
                        <option key={opt.value} value={opt.value}>
                          {opt.label}
                        </option>
                      ))}
                    </select>
                    <div className="text-[11px] text-[var(--text-muted)]">
                      透传给 3008 网关、OpenAI Responses 与 DeepSeek 推理模型。
                    </div>
                  </div>
                </div>
              </Card>

              {/* 4. Role Assignment across all Providers */}
              <Card className="space-y-4 p-5">
                <div className="flex flex-wrap items-center justify-between gap-2">
                  <div className="flex items-center gap-2">
                    <Cpu className="h-4 w-4 text-[var(--accent-primary)]" />
                    <div>
                      <h3 className="font-serif-cjk text-base font-semibold">按角色分配模型（支持跨服务商混搭）</h3>
                      <p className="text-xs text-[var(--text-muted)]">
                        可让取证/成文走 3008 的 1M 旗舰模型，同时让回复建议走轻量快模型；留空则沿用默认模型。
                      </p>
                    </div>
                  </div>
                </div>

                <div className="grid grid-cols-1 gap-3.5 md:grid-cols-2 text-xs">
                  {MODEL_ROLE_SLOTS.map(({ field, label, hint }) => {
                    const isFocusedSlot = activeSlot === field && activeProviderModels.length > 0;
                    const boundProvId = roleProviders[field];
                    const boundProv = boundProvId
                      ? providers.find((p) => p.id === boundProvId)
                      : undefined;
                    const currentModelId = roleModels[field];
                    const currentMeta = allCatalogOptions.find(
                      (o) =>
                        o.model.id === currentModelId &&
                        (!boundProvId || o.providerId === boundProvId)
                    )?.model;
                    return (
                      <div
                        key={field}
                        onClick={() => setActiveSlot(field)}
                        className={`space-y-1.5 rounded-xl border p-3 transition-colors ${
                          isFocusedSlot
                            ? 'border-[var(--accent-primary)]/55 bg-[var(--surface-selected)]/35'
                            : 'border-[var(--divider-subtle)] bg-[var(--bg-card-elevated)]/30'
                        }`}
                      >
                        <div className="flex items-center justify-between gap-2">
                          <label className="font-medium text-[var(--text-primary)]">{label}</label>
                          <div className="flex items-center gap-1.5 text-[10px]">
                            {currentMeta?.context_window && (
                              <span className="rounded bg-[var(--bg-card)] px-1.5 py-0.5 font-mono-code tabular-nums-strict text-[var(--accent-primary)]">
                                {formatTokenBudget(currentMeta.context_window)}
                              </span>
                            )}
                            {boundProv && providers.length > 1 && (
                              <span className="rounded border border-[var(--divider)] bg-[var(--bg-card)] px-1.5 py-0.5 text-[var(--text-muted)]">
                                {boundProv.name}
                              </span>
                            )}
                            {isFocusedSlot && (
                              <span className="font-medium text-[var(--accent-primary)]">点选目标</span>
                            )}
                          </div>
                        </div>
                        <ModelCombobox
                          value={currentModelId}
                          selectedProviderId={boundProvId}
                          disabled={ui.demo_mode}
                          options={allCatalogOptions}
                          multiProvider={providers.length > 1}
                          onFocusSlot={() => setActiveSlot(field)}
                          onSelect={(nextId, provId) => {
                            setRoleModels((p) => ({ ...p, [field]: nextId }));
                            setRoleProviders((prev) => {
                              const next = { ...prev };
                              if (provId && nextId.trim()) next[field] = provId;
                              else if (!nextId.trim()) delete next[field];
                              return next;
                            });
                          }}
                          placeholder={field === 'model' ? '选择或输入默认模型 ID' : '留空则沿用默认模型'}
                        />
                        <div className="text-[11px] text-[var(--text-muted)]">{hint}</div>
                      </div>
                    );
                  })}
                </div>
                <div className="flex flex-wrap items-center justify-between gap-3 pt-1">
                  <span className="text-[11px] text-[var(--text-muted)]">
                    保存后立即生效于 IM 管家、聊天回复建议、洞察摘要与数字分身，并兼容 `mosu-cli`。
                  </span>
                  <Button
                    variant="primary"
                    size="sm"
                    disabled={saving || ui.demo_mode}
                    onClick={() => void handleSave()}
                  >
                    <Save className="h-3.5 w-3.5" />
                    {saving ? '保存中…' : '保存全部模型配置'}
                  </Button>
                </div>
              </Card>
            </>
          )}

          {subTab === 'appearance' && (
            <>
              <Card className="space-y-4 p-5">
                <h3 className="font-serif-cjk text-base font-semibold">主题与脱敏</h3>
                <div className="flex flex-wrap items-center justify-between gap-3">
                  <div>
                    <div className="text-sm font-medium">界面外观（全窗口毫秒同步）</div>
                    <div className="text-xs text-[var(--text-muted)]">
                      浅色为「宣纸松烟」暖纸面，深色为「松烟夜砚」低饱和墨绿档案模式
                    </div>
                  </div>
                  <div className="flex gap-2">
                    <Button
                      variant={ui.theme === 'light' ? 'primary' : 'secondary'}
                      size="sm"
                      onClick={() => onThemeChange('light')}
                    >
                      <Sun className="h-3.5 w-3.5" />
                      宣纸浅色
                    </Button>
                    <Button
                      variant={ui.theme === 'dark' ? 'primary' : 'secondary'}
                      size="sm"
                      onClick={() => onThemeChange('dark')}
                    >
                      <Moon className="h-3.5 w-3.5" />
                      夜砚深色
                    </Button>
                  </div>
                </div>

                <div className="flex flex-wrap items-center justify-between gap-3 border-t border-[var(--divider)] pt-4">
                  <div>
                    <div className="text-sm font-medium">演示脱敏显示</div>
                    <div className="text-xs text-[var(--text-muted)]">
                      共享屏幕前隐藏姓名、正文、本地路径，并硬拦截本地媒体加载与外发 AI 请求
                    </div>
                  </div>
                  <Button
                    variant={ui.demo_mode ? 'primary' : 'secondary'}
                    size="sm"
                    onClick={() => onDemoChange(!ui.demo_mode)}
                  >
                    <Shield className="h-3.5 w-3.5" />
                    {ui.demo_mode ? '脱敏已开启' : '脱敏已关闭'}
                  </Button>
                </div>
              </Card>

              <Card className="space-y-4 p-5">
                <h3 className="font-serif-cjk text-base font-semibold">系统托盘与实时同步</h3>
                <div className="flex flex-wrap items-center justify-between gap-3">
                  <div>
                    <div className="text-sm font-medium">点击主窗关闭按钮（×）时最小化到系统托盘</div>
                    <div className="text-xs text-[var(--text-muted)]">
                      开启后主窗关闭会驻留后台托盘并保持置顶提醒窗运行；右键托盘图标可随时彻底退出
                    </div>
                  </div>
                  <Button
                    variant={closeToTray ? 'primary' : 'secondary'}
                    size="sm"
                    onClick={() => {
                      const next = !closeToTray;
                      setCloseToTray(next);
                      void handleSave({ closeToTray: next });
                    }}
                  >
                    {closeToTray ? '已开启：最小化到托盘' : '已关闭：直接退出应用'}
                  </Button>
                </div>

                <div className="flex flex-wrap items-center justify-between gap-3 border-t border-[var(--divider)] pt-4">
                  <div>
                    <div className="text-sm font-medium">微信 WAL 后台准实时增量同步</div>
                    <div className="text-xs text-[var(--text-muted)]">
                      严格只读监听微信 .db 与 -wal 日志变化，自动增量解密合帧并无感刷新聊天与朋友圈
                    </div>
                  </div>
                  <div className="flex items-center gap-2">
                    <select
                      value={autoSyncInterval}
                      disabled={!autoSyncEnabled}
                      onChange={(e) => {
                        const sec = Number(e.target.value);
                        setAutoSyncInterval(sec);
                        void handleSave({ autoSyncInterval: sec });
                      }}
                      className="h-8 rounded-lg border border-[var(--divider)] bg-[var(--bg-input)] px-2 text-xs text-[var(--text-primary)]"
                    >
                      <option value={3}>每 3 秒检查</option>
                      <option value={5}>每 5 秒检查</option>
                      <option value={8}>每 8 秒检查</option>
                      <option value={15}>每 15 秒检查</option>
                      <option value={30}>每 30 秒检查</option>
                      <option value={60}>每 60 秒检查</option>
                    </select>
                    <Button
                      variant={autoSyncEnabled ? 'primary' : 'secondary'}
                      size="sm"
                      onClick={() => {
                        const next = !autoSyncEnabled;
                        setAutoSyncEnabled(next);
                        void handleSave({ autoSyncEnabled: next });
                      }}
                    >
                      {autoSyncEnabled ? '已开启实时同步' : '已暂停自动同步'}
                    </Button>
                  </div>
                </div>

                <div className="flex flex-wrap items-center justify-between gap-3 border-t border-[var(--divider)] pt-4">
                  <div>
                    <div className="text-sm font-medium">朋友圈图影自动下载并永久留存到本地仓</div>
                    <div className="text-xs text-[var(--text-muted)]">
                      优先从本机微信缓存解码；未命中时在 CDN 令牌有效期内自动解密落盘到 ~/.mosu/moments_media/，防止日后过期或好友删动态丢失
                    </div>
                  </div>
                  <Button
                    variant={momentsDownloadMedia ? 'primary' : 'secondary'}
                    size="sm"
                    onClick={() => {
                      const next = !momentsDownloadMedia;
                      setMomentsDownloadMedia(next);
                      void handleSave({ momentsDownloadMedia: next });
                    }}
                  >
                    {momentsDownloadMedia ? '已开启永久留存' : '仅使用本地缓存'}
                  </Button>
                </div>

                <div className="flex flex-wrap items-center justify-between gap-3 border-t border-[var(--divider)] pt-4">
                  <div className="flex flex-wrap items-center gap-2 text-xs text-[var(--text-secondary)]">
                    <PillBadge tone="neutral">Ctrl+K 快捷命令</PillBadge>
                    <PillBadge tone="neutral">Ctrl+F 全文/会内检索</PillBadge>
                    <PillBadge tone="neutral">Ctrl+L 全窗口隐私遮挡</PillBadge>
                  </div>
                  <Button variant="secondary" size="sm" onClick={onToggleLock}>
                    <Lock className="h-3.5 w-3.5" />
                    立即遮挡全部窗口
                  </Button>
                </div>
              </Card>
            </>
          )}

          {subTab === 'storage' && (
            <Card className="space-y-4 p-5 text-xs">
              <h3 className="font-serif-cjk text-base font-semibold">本地数据与关于</h3>
              <div className="space-y-2 rounded-xl bg-[var(--bg-card-elevated)] p-4">
                <div className="flex justify-between gap-4">
                  <span className="text-[var(--text-muted)]">版本号</span>
                  <span className="font-mono-code font-medium">v{ui.version} (Tauri 2)</span>
                </div>
                <div className="flex justify-between gap-4">
                  <span className="text-[var(--text-muted)]">MOSU_HOME 目录</span>
                  <span className="font-mono-code break-all">
                    {maskPath(ui.mosu_home, ui.demo_mode)}
                  </span>
                </div>
                <div className="flex justify-between gap-4">
                  <span className="text-[var(--text-muted)]">当前索引文件</span>
                  <span className="font-mono-code break-all">
                    {maskPath(ui.index_path, ui.demo_mode)}
                  </span>
                </div>
              </div>
              <p className="leading-relaxed text-[var(--text-muted)]">
                墨溯 Mosu 坚持本地优先、原始聊天库严格只读、不注入第三方客户端、默认不启用自动回复。所有聊天索引、管家对话与个人笔记均存放在你的本机目录中。
              </p>
              <div className="pt-2">
                <Button variant="danger" size="sm" onClick={() => void api.quitApp()}>
                  <Power className="h-3.5 w-3.5" />
                  彻底退出墨溯 Mosu
                </Button>
              </div>
            </Card>
          )}
        </div>
      </div>
    </div>
  );
}
