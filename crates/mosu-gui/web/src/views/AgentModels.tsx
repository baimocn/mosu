import { useEffect, useMemo, useState } from 'react';
import { Settings2 } from 'lucide-react';
import type { GuiConfig, GlobalUiState } from '@/types/mosu';
import { api } from '@/lib/ipc';
import {
  bindModel,
  modelDraft,
  serializeModels,
  formatTokenBudget,
  REASONING_OPTIONS,
} from '@/lib/models';

type Preview = Awaited<ReturnType<typeof api.previewModelRoutes>>;
type Props = {
  config?: GuiConfig | null;
  demoMode: boolean;
  onConfigUpdated?: (config: GuiConfig, ui?: GlobalUiState) => void;
  onOpenModelSettings?: () => void;
  onToast: (message: string) => void;
};

export function useAgentModels({
  config,
  demoMode,
  onConfigUpdated,
  onOpenModelSettings,
  onToast,
}: Props) {
  const [preview, setPreview] = useState<Preview | null>(null);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState('');
  const draft = useMemo(() => modelDraft(config?.llm), [config?.llm]);
  const current = JSON.stringify([draft.role_providers.model, draft.model]);
  const choices = draft.providers
    .filter((p) => p.enabled)
    .flatMap((p) => {
      const ids = new Set(p.models.map((m) => m.id));
      if (p.id === draft.role_providers.model && draft.model) ids.add(draft.model);
      return [...ids].map((id) => ({
        key: JSON.stringify([p.id, id]),
        provider: p.id,
        id,
        label: p.name + ' · ' + id,
      }));
    });
  useEffect(() => {
    let live = true;
    setPreview(null);
    setError('');
    if (config?.llm && !demoMode)
      api
        .previewModelRoutes(config.llm)
        .then((p) => {
          if (live) setPreview(p);
        })
        .catch((e) => {
          if (live) setError(String(e));
        });
    return () => {
      live = false;
    };
  }, [config?.llm, demoMode]);
  const problem = !draft.model ? '先连接模型服务，再向管家提问。' : preview?.error || error;
  const save = async (change: { modelKey: string } | { effort: string }) => {
    if (saving || demoMode || !onConfigUpdated) return;
    setSaving(true);
    try {
      const fresh = await api.getConfig();
      if (JSON.stringify(fresh.llm ?? null) !== JSON.stringify(config?.llm ?? null)) {
        onConfigUpdated(fresh);
        throw new Error('模型配置已更新，请重新选择。');
      }
      const original = modelDraft(fresh.llm);
      let next = original;
      if ('modelKey' in change) {
        const item = choices.find((o) => o.key === change.modelKey);
        if (!item) return;
        next = bindModel(original, 'model', item.provider, item.id);
      } else next = { ...original, reasoning_effort: change.effort || null };
      // An effort change must not migrate or rewrite credentials.
      const llm =
        'effort' in change
          ? { ...fresh.llm, reasoning_effort: next.reasoning_effort }
          : serializeModels(next);
      const validation = await api.previewModelRoutes(llm);
      if (validation.error) throw new Error(validation.error);
      const ui = await api.saveConfig({ ...fresh, llm }, fresh);
      onConfigUpdated(await api.getConfig(), ui);
      onToast('管家设置已保存，下次提问生效');
    } catch (e) {
      onToast(String(e));
    } finally {
      setSaving(false);
    }
  };
  const effort = REASONING_OPTIONS.find((o) => o.value === draft.reasoning_effort);
  const controls = (
    <div className="agent-models">
      {choices.length > 0 && (
        <>
          <select
            aria-label="切换 IM 管家模型"
            title="取证模型，单独设置的成文模型保持不变"
            disabled={saving}
            value={current}
            onChange={(e) => void save({ modelKey: e.target.value })}
          >
            {!choices.some((o) => o.key === current) && (
              <option value={current} disabled>
                请选择取证模型
              </option>
            )}
            {choices.map((o) => (
              <option key={o.key} value={o.key}>
                {o.label}
              </option>
            ))}
          </select>
          <select
            aria-label="管家推理深度"
            disabled={saving}
            value={effort?.value || ''}
            onChange={(e) => void save({ effort: e.target.value })}
          >
            {REASONING_OPTIONS.map((o) => (
              <option value={o.value} key={o.value}>
                推理 · {o.value ? o.label.split(' ')[0] : '默认'}
              </option>
            ))}
          </select>
        </>
      )}
      {onOpenModelSettings && (
        <button type="button" onClick={onOpenModelSettings} title="模型设置" aria-label="模型设置">
          <Settings2 size={16} />
          {!draft.model && '连接模型'}
        </button>
      )}
    </div>
  );
  const writer = preview?.roles.find((r) => r.role === 'write_model');
  const info = preview?.context ? (
    <span className="break-all">
      上下文 {formatTokenBudget(preview.context)} · 输出 {formatTokenBudget(preview.output)}
      {writer && draft.write_model && writer.model !== draft.model
        ? ' · 成文 ' + writer.provider + ' / ' + writer.model
        : ''}
    </span>
  ) : null;
  return { controls, info, problem, blocked: !preview || !!problem || saving };
}
