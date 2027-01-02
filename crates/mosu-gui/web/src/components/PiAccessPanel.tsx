import { useEffect, useRef, useState, type KeyboardEvent as ReactKeyboardEvent } from 'react';
import {
  Check,
  ChevronDown,
  FileText,
  FolderOpen,
  Hand,
  Lightbulb,
  ShieldAlert,
  ShieldCheck,
  X,
} from 'lucide-react';
import {
  derivePiTier,
  piTierMeta,
  piTierOrder,
  tierAllowedByCap,
  turnAccessForTier,
  type PiAccess,
  type PiTurnAccess,
  type PiTurnTier,
  type PiWorkspaceRegistry,
} from '@/lib/piAccess';

function TierIcon({ tier, size = 15 }: { tier: PiTurnTier; size?: number }) {
  if (tier === 'plan') return <Lightbulb size={size} aria-hidden="true" />;
  if (tier === 'confirm') return <Hand size={size} aria-hidden="true" />;
  if (tier === 'autonomous') return <ShieldCheck size={size} aria-hidden="true" />;
  return <ShieldAlert size={size} aria-hidden="true" />;
}

export function PiAccessPanel({
  path,
  file,
  access,
  registry,
  savedAccess,
  savedShell,
  disabled,
  onPick,
  onSelect,
  onClear,
  onAccess,
  onRequestFullAccess,
  open: controlledOpen,
  onOpenChange,
}: {
  path?: string;
  file: boolean;
  access: PiTurnAccess;
  registry: PiWorkspaceRegistry | null;
  savedAccess?: PiAccess;
  savedShell?: boolean;
  disabled: boolean;
  onPick: (directory: boolean) => void;
  onSelect: (path: string) => void;
  onClear: () => void;
  onAccess: (access: PiTurnAccess) => void;
  onRequestFullAccess?: () => void;
  open?: boolean;
  onOpenChange?: (open: boolean) => void;
}) {
  const [internalOpen, setInternalOpen] = useState(false);
  const open = controlledOpen ?? internalOpen;
  const setOpen = (next: boolean) => {
    if (controlledOpen === undefined) setInternalOpen(next);
    onOpenChange?.(next);
  };
  const box = useRef<HTMLDivElement>(null);
  const trigger = useRef<HTMLButtonElement>(null);
  const listRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    if (disabled) setOpen(false);
  }, [disabled]);

  useEffect(() => {
    if (!open) return;
    const pointer = (e: PointerEvent) => {
      if (!box.current?.contains(e.target as Node)) setOpen(false);
    };
    const key = (e: KeyboardEvent) => {
      if (e.key === 'Escape') {
        setOpen(false);
        trigger.current?.focus();
      }
    };
    document.addEventListener('pointerdown', pointer);
    document.addEventListener('keydown', key);
    return () => {
      document.removeEventListener('pointerdown', pointer);
      document.removeEventListener('keydown', key);
    };
  }, [open]);

  const activeTier = derivePiTier(access);
  const activeMeta = piTierMeta[activeTier];
  const name = path?.split(/[\\/]/).filter(Boolean).at(-1) || path;

  const chooseTier = (tier: PiTurnTier) => {
    if (!tierAllowedByCap(tier, savedAccess, file)) return;
    if (tier === 'full' && activeTier !== 'full' && onRequestFullAccess) {
      setOpen(false);
      onRequestFullAccess();
      return;
    }
    onAccess(turnAccessForTier(tier, tier === 'plan' ? false : access.shell));
  };

  const handleListKeyDown = (event: ReactKeyboardEvent<HTMLDivElement>) => {
    if (!['ArrowDown', 'ArrowUp', 'Home', 'End'].includes(event.key)) return;
    const buttons = Array.from(
      listRef.current?.querySelectorAll<HTMLButtonElement>('button[role="menuitemradio"]:not(:disabled)') ?? []
    );
    if (!buttons.length) return;
    event.preventDefault();
    event.stopPropagation();
    const cur = buttons.indexOf(document.activeElement as HTMLButtonElement);
    let next = 0;
    if (event.key === 'End') next = buttons.length - 1;
    else if (event.key === 'Home' || cur < 0) next = 0;
    else if (event.key === 'ArrowDown') next = (cur + 1) % buttons.length;
    else next = (cur - 1 + buttons.length) % buttons.length;
    buttons[next].focus();
  };

  return (
    <div className="pi-access" ref={box}>
      <button
        ref={trigger}
        type="button"
        className="pi-access-trigger"
        data-tier={activeTier}
        disabled={disabled}
        aria-expanded={open}
        aria-controls="pi-access-panel"
        aria-label={`切换任务模式，当前${activeMeta.label}${path ? `，${name}` : ''}`}
        onClick={() => setOpen(!open)}
      >
        <TierIcon tier={activeTier} size={15} />
        <span>{path ? `${activeMeta.shortLabel} · ${name}` : activeMeta.shortLabel}</span>
        <ChevronDown size={14} aria-hidden="true" />
      </button>
      {open && (
        <div
          id="pi-access-panel"
          role="dialog"
          aria-label="当前会话权限与任务模式"
          className="pi-access-panel"
        >
          <div className="pi-panel-heading">
            <div>
              <strong>任务模式</strong>
              <p>按当前会话保存，工作空间上限始终生效</p>
            </div>
            <button
              type="button"
              aria-label="关闭权限面板"
              onClick={() => {
                setOpen(false);
                trigger.current?.focus();
              }}
            >
              <X size={16} />
            </button>
          </div>

          <div className="pi-panel-section">
            <div className="pi-panel-label" id="pi-mode-label">
              执行权限
            </div>
            <div
              ref={listRef}
              className="pi-tier-menu"
              role="menu"
              aria-labelledby="pi-mode-label"
              onKeyDown={handleListKeyDown}
            >
              {piTierOrder.map((tier, index) => {
                const meta = piTierMeta[tier];
                const allowed = tierAllowedByCap(tier, savedAccess, file);
                const selected = activeTier === tier;
                return (
                  <div key={tier} className="pi-tier-entry">
                    <button
                      type="button"
                      role="menuitemradio"
                      aria-checked={selected}
                      data-tier={tier}
                      disabled={!allowed}
                      className={`pi-tier-option${selected ? ' is-selected' : ''}`}
                      onClick={() => chooseTier(tier)}
                    >
                      <span className="pi-tier-icon" aria-hidden="true">
                        <TierIcon tier={tier} size={16} />
                      </span>
                      <span className="pi-tier-copy">
                        <strong>{meta.label}</strong>
                        <small>{meta.description}</small>
                      </span>
                      <span className="pi-tier-check" aria-hidden="true">
                        {selected && <Check size={15} />}
                      </span>
                    </button>
                    {index === 0 && <div className="pi-tier-divider" role="separator" />}
                  </div>
                );
              })}
            </div>
            {savedAccess && (
              <p className="pi-panel-note">权限上限可在「系统设置 → 管家工作空间」调整。</p>
            )}
          </div>

          <div className="pi-panel-section">
            <div className="pi-panel-label">访问范围</div>
            {path && (
              <div className="pi-selected-path" title={path}>
                {file ? <FileText size={16} /> : <FolderOpen size={16} />}
                <span>{path}</span>
                <button type="button" aria-label="移除所选资源" onClick={onClear}>
                  <X size={14} />
                </button>
              </div>
            )}
            <div className="pi-pick-actions">
              <button type="button" onClick={() => onPick(false)}>
                <FileText size={15} />
                选择文件
              </button>
              <button type="button" onClick={() => onPick(true)}>
                <FolderOpen size={15} />
                选择目录
              </button>
            </div>
            {!!registry?.workspaces.some((w) => w.path !== path) && (
              <div className="pi-saved-list" aria-label="已保存工作空间">
                <div className="pi-panel-label">已保存的工作空间</div>
                {registry.workspaces
                  .filter((w) => w.path !== path)
                  .map((w) => (
                    <button
                      type="button"
                      key={w.id}
                      title={w.path}
                      onClick={() => onSelect(w.path)}
                    >
                      <FolderOpen size={15} />
                      <span>{w.path}</span>
                      {path === w.path && <Check size={15} />}
                    </button>
                  ))}
              </div>
            )}
          </div>

          <label className="pi-shell-option">
            <input
              type="checkbox"
              checked={access.shell}
              disabled={!path || file || activeTier === 'plan' || savedShell === false}
              onChange={(e) => onAccess({ ...access, shell: e.target.checked })}
            />
            <span>
              <strong>允许请求执行命令</strong>
              <small>每次执行前仍需确认；命令可访问目录外及网络。</small>
            </span>
          </label>
        </div>
      )}
    </div>
  );
}
