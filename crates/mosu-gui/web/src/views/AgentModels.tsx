import { useModelRoutes } from '@/components/ModelRoutes';
import { useEffect, useMemo, useRef, useState } from 'react';
import { ChevronDown, Cpu, Settings2, X } from 'lucide-react';
import type { GuiConfig, GlobalUiState } from '@/types/mosu';
import { api } from '@/lib/ipc';
import {
  bindModel,
  modelDraft,
  serializeModels,
  formatTokenBudget,
  REASONING_OPTIONS,
} from '@/lib/models';

type Props = {
  config?: GuiConfig | null;
  demoMode: boolean;
  onConfigUpdated?: (config: GuiConfig, ui?: GlobalUiState) => void;
  onOpenModelSettings?: () => void;
  onToast: (message: string) => void;
  menuOpen?: boolean;
  onMenuOpenChange?: (open: boolean) => void;
};

export function useAgentModels({
  config,
  demoMode,
  onConfigUpdated,
  onOpenModelSettings,
  onToast,
  menuOpen: controlledMenuOpen,
  onMenuOpenChange,
}: Props) {
  const { preview, error } = useModelRoutes();
  const [saving, setSaving] = useState(false);
  const [internalMenuOpen, setInternalMenuOpen] = useState(false);
  const menuOpen = controlledMenuOpen ?? internalMenuOpen;
  const menuBox = useRef<HTMLDivElement>(null);
  const menuTrigger = useRef<HTMLButtonElement>(null);
  const closeMenu = () => {
    if (controlledMenuOpen === undefined) setInternalMenuOpen(false);
    onMenuOpenChange?.(false);
  };
  useEffect(() => {
    if (!menuOpen) return;
    const pointer = (event: PointerEvent) => {
      if (!menuBox.current?.contains(event.target as Node)) closeMenu();
    };
    const key = (event: KeyboardEvent) => {
      if (event.key === 'Escape') {
        closeMenu();
        menuTrigger.current?.focus();
      }
    };
    document.addEventListener('pointerdown', pointer);
    document.addEventListener('keydown', key);
    return () => {
      document.removeEventListener('pointerdown', pointer);
      document.removeEventListener('keydown', key);
    };
  }, [menuOpen, controlledMenuOpen, onMenuOpenChange]);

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
  const activeProvider = draft.providers.find((p) => p.id === draft.role_providers.model);
  const providerName = activeProvider?.name || draft.role_providers.model || '模型';
  const modelName = draft.model || '未选择';
  const writer = preview?.roles.find((r) => r.role === 'write_model');
  const budget = preview?.context ? (
    <div className="agent-model-budget">
      <span>上下文 {formatTokenBudget(preview.context)}</span>
      <span>输出 {formatTokenBudget(preview.output)}</span>
      {writer && draft.write_model && writer.model !== draft.model && (
        <small>
          成文 {writer.provider} / {writer.model}
        </small>
      )}
    </div>
  ) : (
    <p className="agent-model-empty">模型连接后显示上下文与输出预算。</p>
  );
  const controls = (
    <div className="agent-model-menu" ref={menuBox}>
      <button
        ref={menuTrigger}
        type="button"
        className="agent-model-trigger"
        aria-label={`模型与预算，当前 ${providerName} ${modelName}`}
        aria-haspopup="dialog"
        aria-expanded={menuOpen}
        title={`${providerName} · ${modelName}`}
        onClick={() => {
          const next = !menuOpen;
          if (controlledMenuOpen === undefined) setInternalMenuOpen(next);
          onMenuOpenChange?.(next);
        }}
      >
        <Cpu size={15} />
        <span className="agent-model-trigger-copy">
          <strong>{providerName}</strong>
          <small>{modelName}</small>
        </span>
        <ChevronDown size={14} />
      </button>
      {menuOpen && (
        <div className="agent-model-panel" role="dialog" aria-label="模型与预算">
          <div className="agent-model-panel-head">
            <div>
              <strong>模型与预算</strong>
              <small>仅影响之后的提问</small>
            </div>
            <button
              type="button"
              aria-label="关闭模型菜单"
              onClick={() => {
                closeMenu();
                menuTrigger.current?.focus();
              }}
            >
              <X size={15} />
            </button>
          </div>
          {choices.length > 0 ? (
            <>
              <label className="agent-model-field">
                <span>模型</span>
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
              </label>
              <label className="agent-model-field">
                <span>推理深度</span>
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
              </label>
            </>
          ) : (
            <p className="agent-model-empty">尚未连接可用模型，请先在模型设置中完成配置。</p>
          )}
          {budget}
          {onOpenModelSettings && (
            <button
              type="button"
              className="agent-model-settings"
              onClick={() => {
                closeMenu();
                onOpenModelSettings?.();
              }}
            >
              <Settings2 size={15} />
              打开模型设置
            </button>
          )}
        </div>
      )}
    </div>
  );
  return { controls, problem, blocked: !preview || !!problem || saving };
}
