import { useEffect, useMemo, useState, useRef } from 'react';
import {
  ArrowRight,
  Check,
  Cloud,
  Eye,
  EyeOff,
  Plus,
  RefreshCw,
  Trash2,
  Undo2,
  SlidersHorizontal,
  Server,
} from 'lucide-react';
import { Button, Input } from '@/components/ui';
import { api } from '@/lib/ipc';
import {
  bindModel,
  modelDraft,
  serializeModels,
  PROVIDER_PRESETS,
  MODEL_ROLE_SLOTS,
  REASONING_OPTIONS,
  CONTEXT_PRESETS,
  OUTPUT_PRESETS,
  formatTokenBudget,
  recommendRolesFromCatalog,
  type ModelRoleField,
  type ModelDraft,
} from '@/lib/models';
import type { GuiConfig, GlobalUiState, LlmProviderProfile } from '@/types/mosu';
type Page = 'connect' | 'roles' | 'limits';
type Preview = Awaited<ReturnType<typeof api.previewModelRoutes>>;
const protocolNames: Record<string, string> = {
  open_ai_chat: 'OpenAI Chat',
  open_ai_responses: 'OpenAI Responses',
  anthropic_messages: 'Anthropic Messages',
  gemini_native: 'Gemini Native',
};
const labels = ['管家取证', '管家成文', '回复建议', '洞察摘要', '分身对话', '风格画像'];
const follow = ['', '取证', '成文', '成文', '取证', '分身对话'];
const titles = {
  connect: ['连接服务', '选择服务商，填入密钥后获取模型列表。也可以直接输入模型 ID。'],
  roles: ['模型分配', '指定每项任务使用的服务商和模型。留空的角色将沿用上游设置。'],
  limits: ['推理与用量', '只影响 IM 管家。取证与成文共用两者都支持的预算。'],
};

export function ModelSettings({
  visible,
  page,
  onPage,
  config,
  demo,
  onUpdated,
  onToast,
}: {
  visible: boolean;
  page: Page;
  onPage: (page: Page) => void;
  config: GuiConfig;
  demo: boolean;
  onUpdated: (config: GuiConfig, ui?: GlobalUiState) => void;
  onToast: (text: string) => void;
}) {
  const baseline = useMemo(() => modelDraft(config.llm), [config.llm]);
  const [edit, setEdit] = useState<ModelDraft | null>(null);
  const original = useRef<string>('');
  const draft = edit ?? baseline;
  const [selected, select] = useState('');
  const [adding, add] = useState(false);
  const [removing, remove] = useState(false);
  const [expose, setExpose] = useState(false);
  const [filter, search] = useState('');
  const [busy, setBusy] = useState<'probe' | 'save' | null>(null);
  const [error, fail] = useState('');
  const [feedback, report] = useState('');
  const [preview, setPreview] = useState<Preview | null>(null);
  const [slot, setSlot] = useState<ModelRoleField>('model');
  const active =
    draft.providers.find((p) => p.id === selected) ??
    draft.providers.find((p) => p.id === draft.active_provider_id) ??
    draft.providers[0];
  const payload = useMemo(() => serializeModels(draft), [draft]);
  const reset = () => {
    fail('');
    report('');
    setExpose(false);
    remove(false);
    search('');
    add(false);
  };
  useEffect(() => {
    reset();
  }, [page, active.id, demo]);
  useEffect(() => {
    if (!visible) setExpose(false);
    setPreview(null);
    if (demo || !visible) return;
    let stale = false;
    const id = setTimeout(() => {
      api
        .previewModelRoutes(payload)
        .then((p) => {
          if (!stale) setPreview(p);
        })
        .catch((e) => {
          if (!stale) fail(String(e));
        });
    }, 150);
    return () => {
      stale = true;
      clearTimeout(id);
    };
  }, [payload, demo, visible]);
  const update = (next: ModelDraft) => {
    if (!edit) original.current = JSON.stringify(config.llm ?? null);
    fail('');
    report('');
    setEdit(next);
  };
  const patch = (fields: Partial<LlmProviderProfile>) => {
    if (fields.base_url !== undefined && active.api_key) {
      // Never forward an existing key when editing the endpoint to another origin.
      try {
        if (new URL(fields.base_url).origin !== new URL(active.base_url).origin)
          fields.api_key = '';
      } catch {
        fields.api_key = '';
      }
      if (fields.api_key === '') setExpose(false);
    }
    const resetList = ['base_url', 'api_key', 'protocol'].some((k) => k in fields);
    update({
      ...draft,
      providers: draft.providers.map((p) =>
        p.id === active.id ? { ...p, ...(resetList ? { models: [] } : {}), ...fields } : p
      ),
    });
  };
  const append = (key: string) => {
    const preset = PROVIDER_PRESETS.find((o) => o.key === key);
    const id = crypto.randomUUID();
    update({
      ...draft,
      providers: [
        ...draft.providers,
        {
          id,
          name: preset?.name ?? '自定义服务',
          preset: preset?.key,
          base_url: preset?.base_url ?? '',
          api_key: '',
          protocol: preset?.protocol ?? 'open_ai_chat',
          enabled: true,
          models: [],
        },
      ],
    });
    select(id);
  };
  async function probe() {
    fail('');
    report('');
    setBusy('probe');
    try {
      const url = new URL(active.base_url.trim());
      if (
        !['https:', 'http:'].includes(url.protocol) ||
        url.search ||
        url.hash ||
        url.username ||
        url.password
      ) {
        throw new Error('请使用不含密钥和查询参数的 HTTP(S) 服务地址');
      }
      const list = await api.detectLlmModels(
        active.base_url.trim(),
        active.api_key.trim(),
        active.protocol
      );
      if (!list.length) throw new Error('服务未返回模型。请检查协议，或手动分配模型 ID。');
      patch({ models: list });
      search('');
      report('已获取 ' + list.length + ' 个模型，选择用途后保存生效。');
    } catch (e) {
      fail(String(e).split(active.api_key.trim()).join('•••'));
    } finally {
      setBusy(null);
    }
  }
  const problem =
    draft.model || draft.write_model
      ? preview?.error || preview?.roles.find((r) => r.error)?.error
      : null;
  async function save() {
    if (!edit || busy || demo) return;
    setBusy('save');
    fail('');
    try {
      const fresh = await api.getConfig();
      if (JSON.stringify(fresh.llm ?? null) !== original.current) {
        onUpdated(fresh);
        throw new Error('其他窗口已更新模型设置。请撤销当前草稿以载入新配置。');
      }
      const verified = await api.previewModelRoutes(payload);
      const empty = MODEL_ROLE_SLOTS.findIndex(
        ({ field }) => draft.role_providers[field] && !draft[field]?.trim()
      );
      if (empty >= 0 && (empty > 0 || draft.write_model || draft.model))
        throw new Error('请填写' + labels[empty] + '模型，或重新选择该用途的服务商。');
      const why = verified.error || verified.roles.find((r) => r.error)?.error;
      if (why && MODEL_ROLE_SLOTS.some(({ field }) => draft[field]?.trim())) throw new Error(why);
      if (draft.providers.some((p) => !p.name.trim())) throw new Error('服务商名称不能为空');
      const next = { ...fresh, llm: payload };
      const ui = await api.saveConfig(next, fresh);
      const saved = await api.getConfig();
      setEdit(null);
      reset();
      onUpdated(saved, ui);
      onToast('模型设置已保存，下次请求生效');
    } catch (e) {
      fail(String(e));
    } finally {
      setBusy(null);
    }
  }
  const catalog = draft.providers
    .filter((p) => p.enabled)
    .flatMap((p) => p.models.map((model) => ({ model, providerName: p.name, providerId: p.id })));
  const matched = active.models.filter((m) =>
    [m.id, m.owned_by, m.display_name].join(' ').toLowerCase().includes(filter.trim().toLowerCase())
  );
  const used = MODEL_ROLE_SLOTS.filter(({ field }) => draft.role_providers[field] === active.id);
  const choose = (id: string) => {
    update(bindModel(draft, slot, active.id, id));
    report(
      '已选为' + labels[MODEL_ROLE_SLOTS.findIndex((r) => r.field === slot)] + '模型，保存后生效。'
    );
  };
  return (
    <div className="model-settings">
      <div key={page} className="min-h-0 flex-1 overflow-auto">
        <div className="pref-body">
          <div>
            <h2>{titles[page][0]}</h2>
            <p className="mt-1">
              {demo ? '脱敏已开启，服务信息已隐藏。关闭脱敏后可编辑。' : titles[page][1]}
            </p>
          </div>
          {demo ? (
            <div className="pref-panel flex items-center gap-3">
              <Server size={20} />
              模型服务设置已隐藏
            </div>
          ) : (
            <fieldset disabled={!!busy} className="grid min-w-0 gap-4">
              {page === 'connect' && (
                <>
                  <div className="flex flex-wrap gap-2">
                    {draft.providers.map((p) => (
                      <button
                        key={p.id}
                        type="button"
                        className="provider"
                        aria-pressed={active.id === p.id}
                        onClick={() => select(p.id)}
                      >
                        <span
                          className={
                            'connection-dot ' + (p.enabled && p.models.length ? 'known' : '')
                          }
                        />
                        {p.name || '未命名'}
                        {!p.enabled ? ' · 停用' : ''}
                      </button>
                    ))}
                    <Button onClick={() => add(!adding)} aria-expanded={adding}>
                      <Plus size={16} />
                      添加服务
                    </Button>
                  </div>
                  {adding && (
                    <div className="pref-panel flex flex-wrap gap-2">
                      {[...PROVIDER_PRESETS, { name: '自定义地址', key: 'custom' }].map((p) => (
                        <Button key={p.key} onClick={() => append(p.key)}>
                          {p.name}
                        </Button>
                      ))}
                    </div>
                  )}
                  <div className="pref-panel grid gap-4">
                    <div className="flex flex-wrap items-center justify-between gap-2">
                      <h3>
                        <Cloud size={18} />
                        连接信息
                      </h3>
                      <div className="flex items-center gap-3">
                        <label className="flex items-center gap-2">
                          <input
                            type="checkbox"
                            checked={active.enabled}
                            onChange={(e) => patch({ enabled: e.target.checked })}
                          />
                          启用服务
                        </label>
                        {draft.providers.length > 1 && (
                          <Button
                            variant="ghost"
                            aria-label="移除服务"
                            onClick={() => remove(!removing)}
                          >
                            <Trash2 size={16} />
                          </Button>
                        )}
                      </div>
                    </div>
                    {removing && (
                      <div className="flex flex-wrap gap-2 items-center text-[var(--status-err)]">
                        {used.length
                          ? '请先在模型分配中移走绑定的角色。'
                          : '保存后将移除此服务及其密钥。'}
                        <Button
                          disabled={!!used.length}
                          onClick={() => {
                            update({
                              ...draft,
                              providers: draft.providers.filter((p) => p.id !== active.id),
                            });
                            select('');
                          }}
                        >
                          确认移除
                        </Button>
                        <Button onClick={() => remove(false)}>取消</Button>
                      </div>
                    )}
                    <div className="pref-grid">
                      <label>
                        服务名称
                        <Input
                          value={active.name}
                          onChange={(e) => patch({ name: e.target.value })}
                        />
                      </label>
                      <label>
                        接口协议
                        <select
                          value={active.protocol}
                          onChange={(e) => patch({ protocol: e.target.value })}
                        >
                          {Object.entries(protocolNames).map(([id, name]) => (
                            <option key={id} value={id}>
                              {name}
                            </option>
                          ))}
                        </select>
                      </label>
                      <label>
                        服务地址
                        <Input
                          spellCheck={false}
                          placeholder="https://…/v1"
                          value={active.base_url}
                          onChange={(e) => patch({ base_url: e.target.value })}
                        />
                      </label>
                      <label>
                        API Key
                        <span className="relative">
                          <Input
                            type={expose ? 'text' : 'password'}
                            className="pr-12"
                            value={active.api_key}
                            onChange={(e) => patch({ api_key: e.target.value })}
                            autoComplete="off"
                            spellCheck={false}
                            placeholder="输入访问密钥"
                          />
                          <button
                            type="button"
                            aria-label={expose ? '隐藏密钥' : '显示密钥'}
                            className="absolute top-0 right-0 h-full px-3"
                            onClick={() => setExpose((v) => !v)}
                          >
                            {expose ? <EyeOff size={16} /> : <Eye size={16} />}
                          </button>
                        </span>
                      </label>
                    </div>
                    <div className="flex items-center justify-between gap-3 flex-wrap">
                      <p>仅请求模型列表，不发送聊天内容。</p>
                      <Button
                        disabled={
                          !active.enabled || !active.base_url.trim() || !active.api_key.trim()
                        }
                        onClick={probe}
                      >
                        <RefreshCw size={14} className={busy === 'probe' ? 'animate-spin' : ''} />
                        {busy === 'probe' ? '正在获取…' : '获取模型列表'}
                      </Button>
                    </div>
                  </div>
                  <div className="pref-panel grid gap-4">
                    <div className="flex items-center justify-between flex-wrap gap-2">
                      <h3>
                        可选模型 <small>{active.models.length}</small>
                      </h3>
                      <Button variant="ghost" onClick={() => onPage('roles')}>
                        全部用途 <ArrowRight size={16} />
                      </Button>
                    </div>
                    <div className="pref-grid">
                      <label>
                        分配给
                        <select
                          value={slot}
                          onChange={(e) => setSlot(e.target.value as ModelRoleField)}
                        >
                          {MODEL_ROLE_SLOTS.map(({ field }, i) => (
                            <option key={field} value={field}>
                              {labels[i]}
                            </option>
                          ))}
                        </select>
                      </label>
                      <label>
                        搜索或输入模型 ID
                        <span className="flex gap-2">
                          <Input
                            value={filter}
                            onChange={(e) => search(e.target.value)}
                            placeholder="模型名称、ID 或来源"
                          />
                          <Button
                            onClick={() => choose(filter.trim())}
                            disabled={!active.enabled || !filter.trim()}
                          >
                            使用
                          </Button>
                        </span>
                      </label>
                    </div>
                    {matched.length > 0 ? (
                      <div className="model-list">
                        {matched.map((m) => (
                          <button
                            type="button"
                            key={m.id}
                            disabled={!active.enabled}
                            aria-pressed={
                              draft[slot] === m.id && draft.role_providers[slot] === active.id
                            }
                            onClick={() => choose(m.id)}
                          >
                            <span className="min-w-0 break-all">
                              {m.id}
                              {m.owned_by && <small className="ml-2">{m.owned_by}</small>}
                            </span>
                            <span className="flex items-center gap-3 shrink-0">
                              <small>
                                {m.context_window ? formatTokenBudget(m.context_window) : ''}
                              </small>
                              {draft[slot] === m.id && draft.role_providers[slot] === active.id ? (
                                <Check size={16} />
                              ) : (
                                <Plus size={16} />
                              )}
                            </span>
                          </button>
                        ))}
                      </div>
                    ) : (
                      <p>
                        {filter
                          ? '未找到匹配项。确认 ID 正确后可以直接使用。'
                          : '尚未获取列表。手动填写模型 ID 也能完成配置。'}
                      </p>
                    )}
                  </div>
                </>
              )}
              {page === 'roles' && (
                <>
                  <div className="flex flex-wrap gap-2">
                    <Button
                      disabled={!catalog.length}
                      onClick={() => {
                        const rec = recommendRolesFromCatalog(catalog);
                        update({ ...draft, ...rec.roles, role_providers: rec.roleProviders });
                      }}
                    >
                      推荐分配
                    </Button>
                    <Button
                      disabled={!draft.model}
                      onClick={() => {
                        let next = draft;
                        for (const { field } of MODEL_ROLE_SLOTS.slice(1))
                          next = bindModel(next, field, '', '');
                        update(next);
                      }}
                    >
                      全部跟随取证
                    </Button>
                  </div>
                  <div className="pref-panel">
                    {MODEL_ROLE_SLOTS.map(({ field, hint }, i) => {
                      const bound =
                        draft.role_providers[field] ??
                        (draft[field] ? draft.role_providers.model : '');
                      const provider = draft.providers.find((p) => p.id === bound);
                      const role = preview?.roles.find((r) => r.role === field);
                      return (
                        <div className="role-line" key={field}>
                          <div>
                            <strong>{labels[i]}</strong>
                            <p>{hint}</p>
                          </div>
                          <select
                            aria-label={labels[i] + '服务商'}
                            value={bound}
                            onChange={(e) => update(bindModel(draft, field, e.target.value, ''))}
                          >
                            {i > 0 && <option value="">跟随{follow[i]}</option>}
                            {bound && !provider && <option value={bound}>服务已移除</option>}
                            {draft.providers.map((p) => (
                              <option key={p.id} disabled={!p.enabled} value={p.id}>
                                {p.name}
                                {p.enabled ? '' : '（停用）'}
                              </option>
                            ))}
                          </select>
                          <div className="min-w-0">
                            {bound ? (
                              <div className="flex gap-1">
                                <Input
                                  aria-label={labels[i] + '模型'}
                                  value={draft[field] ?? ''}
                                  placeholder="输入模型 ID"
                                  onChange={(e) =>
                                    update(bindModel(draft, field, bound, e.target.value))
                                  }
                                />
                                {!!provider?.models.length && (
                                  <select
                                    className="picker"
                                    aria-label={labels[i] + '可选模型'}
                                    value=""
                                    onChange={(e) =>
                                      update(bindModel(draft, field, bound, e.target.value))
                                    }
                                  >
                                    <option value="" disabled>
                                      选择
                                    </option>
                                    {provider.models.map((m) => (
                                      <option key={m.id} value={m.id}>
                                        {m.id}
                                      </option>
                                    ))}
                                  </select>
                                )}
                              </div>
                            ) : (
                              <span className="text-[var(--text-muted)] break-all">
                                {role?.model ? role.provider + ' · ' + role.model : '—'}
                              </span>
                            )}
                            {role?.error && (
                              <small className="block text-[var(--status-err)]">{role.error}</small>
                            )}
                          </div>
                        </div>
                      );
                    })}
                  </div>
                  <p>
                    成文使用不同模型时，管家会在取得证据后单独生成答案。切换取证模型不会覆盖独立分配。
                  </p>
                </>
              )}
              {page === 'limits' && (
                <>
                  <div className="pref-panel grid gap-4">
                    <h3>
                      <SlidersHorizontal size={18} />
                      请求预算
                    </h3>
                    <div className="pref-grid">
                      {(['context_window', 'max_output_tokens'] as const).map((f, i) => {
                        const presets = i ? OUTPUT_PRESETS : CONTEXT_PRESETS;
                        const value = draft[f] ?? 0;
                        return (
                          <label key={f}>
                            {i ? '单次输出上限' : '上下文窗口'}
                            <select
                              value={value}
                              onChange={(e) =>
                                update({ ...draft, [f]: Number(e.target.value) || null })
                              }
                            >
                              {!presets.some((p) => p.value === value) && (
                                <option value={value}>{value}</option>
                              )}
                              {presets.map((p) => (
                                <option value={p.value} key={p.value}>
                                  {p.label}
                                </option>
                              ))}
                            </select>
                          </label>
                        );
                      })}
                    </div>
                    <label className="grid gap-2">
                      推理深度
                      <select
                        value={
                          REASONING_OPTIONS.some((o) => o.value === draft.reasoning_effort)
                            ? (draft.reasoning_effort ?? '')
                            : ''
                        }
                        onChange={(e) =>
                          update({ ...draft, reasoning_effort: e.target.value || null })
                        }
                      >
                        {REASONING_OPTIONS.map((o) => (
                          <option key={o.value} value={o.value}>
                            {o.label}
                          </option>
                        ))}
                      </select>
                    </label>
                    <p>
                      推理档位适用于支持此参数的 OpenAI Chat 和 Responses 接口。默认值由模型决定。
                    </p>
                  </div>
                  <div className="pref-panel grid gap-3">
                    <h3>本次配置预计生效</h3>
                    {preview?.context && (
                      <div className="flex gap-8 flex-wrap">
                        <div>
                          上下文
                          <strong className="block text-2xl">
                            {preview.context.toLocaleString()}
                          </strong>
                        </div>
                        <div>
                          最大输出
                          <strong className="block text-2xl">
                            {preview.output?.toLocaleString()}
                          </strong>
                        </div>
                      </div>
                    )}
                    <p>
                      单位为 token。未返回能力信息时按模型名称估算。输出预算最多占窗口的四分之一。
                    </p>
                  </div>
                </>
              )}
            </fieldset>
          )}
        </div>
      </div>
      {!demo && (
        <footer className="pref-footer">
          <div
            role="status"
            className={
              error || problem ? 'text-[var(--status-err)]' : 'text-[var(--text-secondary)]'
            }
          >
            {error ||
              problem ||
              feedback ||
              (edit
                ? '有未保存的更改'
                : preview?.roles[0]?.model
                  ? '管家取证 · ' + preview.roles[0].provider + ' / ' + preview.roles[0].model
                  : '填写服务信息以开始')}
          </div>
          <div className="flex gap-2 shrink-0">
            {edit && (
              <Button
                disabled={!!busy}
                variant="ghost"
                onClick={() => {
                  setEdit(null);
                  select('');
                  reset();
                }}
              >
                <Undo2 size={14} />
                撤销
              </Button>
            )}
            <Button variant="primary" size="md" disabled={!edit || !!busy} onClick={save}>
              {busy === 'save' ? '保存中…' : '保存设置'}
            </Button>
          </div>
        </footer>
      )}
    </div>
  );
}
