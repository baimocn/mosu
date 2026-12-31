import { RoleInfo } from '@/components/ModelRoutes';
import { useEffect, useRef, useState } from 'react';
import {
  Bell,
  Bot,
  Check,
  ExternalLink,
  Pause,
  Play,
  Plus,
  RefreshCw,
  Send,
  Shield,
  Sparkles,
  Trash2,
} from 'lucide-react';
import type {
  AgentWeChatStatusPayload,
  NotebookLoadResult,
  Repeat,
  Session,
  SourceKind,
} from '@/types/mosu';
import { api } from '@/lib/ipc';
import { formatDateTime } from '@/lib/format';
import { Button, Card, Input, PillBadge, SessionCombobox, SubTabs } from '@/components/ui';

export function CompanionView({
  initialSubTab = 'sandbox',
  sessions,
  notebook,
  demoMode,
  onNotebookUpdated,
  onOpenReminderWindow,
  onToast,
}: {
  initialSubTab?: 'sandbox' | 'channels' | 'reminders';
  sessions: Session[];
  notebook: NotebookLoadResult;
  demoMode: boolean;
  onNotebookUpdated: (nb: NotebookLoadResult) => void;
  onOpenReminderWindow: () => void;
  onToast: (msg: string) => void;
}) {
  const [subTab, setSubTab] = useState<'sandbox' | 'channels' | 'reminders'>(initialSubTab);

  useEffect(() => {
    setSubTab(initialSubTab);
  }, [initialSubTab]);

  return (
    <div className="section-view flex h-full flex-col overflow-hidden bg-[var(--bg-canvas)]">
      <div className="section-navigation">
        <SubTabs
          value={subTab}
          onChange={setSubTab}
          tabs={[
            { id: 'sandbox', label: '分身演练' },
            { id: 'channels', label: '微信通道' },
            {
              id: 'reminders',
              label: '桌面提醒',
              badge: notebook.book.reminders.length || undefined,
            },
          ]}
        />
        <Button variant="secondary" size="xs" onClick={onOpenReminderWindow}>
          <ExternalLink className="h-3.5 w-3.5" />
          <span className="hidden sm:inline">打开</span>置顶窗
        </Button>
      </div>

      <div className="flex-1 overflow-y-auto px-6 py-5">
        {subTab === 'sandbox' && (
          <BotSandboxSubView sessions={sessions} demoMode={demoMode} onToast={onToast} />
        )}
        {subTab === 'channels' &&
          (demoMode ? (
            <p className="py-6 text-center">脱敏期间已隐藏通道信息。</p>
          ) : (
            <ChannelsSubView onToast={onToast} />
          ))}
        {subTab === 'reminders' && (
          <div className="mx-auto max-w-2xl">
            <ReminderPanel
              notebook={notebook}
              onNotebookUpdated={onNotebookUpdated}
              onToast={onToast}
            />
          </div>
        )}
      </div>
    </div>
  );
}

function BotSandboxSubView({
  sessions,
  demoMode,
  onToast,
}: {
  sessions: Session[];
  demoMode: boolean;
  onToast: (msg: string) => void;
}) {
  const [session, setSession] = useState<{ source: SourceKind; id: string } | null>(null);
  const [profileText, setProfileText] = useState('');
  const [useProfile, setUseProfile] = useState(true);
  const profileRequest = useRef(0);
  const practiceRequest = useRef(0);
  const [buildingProfile, setBuildingProfile] = useState(false);

  const [personaId, setPersonaId] = useState('mimic');
  const [input, setInput] = useState('');
  const [history, setHistory] = useState<{ role: string; content: string; check?: string }[]>([]);
  const [sending, setSending] = useState(false);

  const handleBuildProfile = async () => {
    if (!session) {
      onToast('请先选择一个联系人或群聊会话');
      return;
    }
    const id = ++profileRequest.current;
    setBuildingProfile(true);
    try {
      const report = await api.buildCloneProfile(session.id, session.source, null, null);
      if (id !== profileRequest.current) return;
      ++practiceRequest.current;
      setProfileText(report.profile);
      setHistory([]);
      onToast(`画像生成完成（采样 ${report.message_count} 条，分 ${report.chunk_count} 段）`);
    } catch (e) {
      onToast(String(e));
    } finally {
      setBuildingProfile(false);
    }
  };

  const handleSend = async () => {
    if (!input.trim() || sending || buildingProfile || demoMode) return;
    const q = input.trim();
    const id = ++practiceRequest.current;
    setSending(true);
    try {
      const reply = await api.chatBotSandbox(
        personaId,
        q,
        history.slice(-12).map((h) => ({ role: h.role, content: h.content })),
        useProfile && profileText.trim() ? profileText.slice(0, 4000) : null
      );
      if (id !== practiceRequest.current) return;
      setInput((current) => (current === input ? '' : current));
      setHistory((prev) => [
        ...prev,
        { role: 'user', content: q },
        {
          role: 'assistant',
          content: reply.reply,
          check: reply.passed
            ? `风格检查通过（第 ${reply.tries} 次）`
            : `风格提示：${(reply.violations ?? []).join('；') || '待调优'}`,
        },
      ]);
    } catch (e) {
      onToast(String(e));
    } finally {
      setSending(false);
    }
  };

  return (
    <div className="mx-auto grid max-w-6xl grid-cols-1 gap-5 lg:grid-cols-12">
      <Card className="space-y-4 p-5 lg:col-span-5">
        <div className="flex items-center gap-2">
          <Bot className="h-4 w-4 text-[var(--accent-primary)]" />
          <h3 className="font-serif-cjk text-base font-semibold">个人风格画像</h3>
        </div>
        <p className="text-xs text-[var(--text-muted)]">
          选择一个会话，让画像模型分析你的发言。生成后可以修改，再用于分身演练。
        </p>
        <RoleInfo field="clone_model" />
        <SessionCombobox
          sessions={sessions}
          value={session}
          onChange={(next) => {
            ++profileRequest.current;
            setSession(next);
          }}
          demoMode={demoMode}
          allowAll={false}
          placeholder="选择用于提炼风格的会话…"
        />
        <Button
          variant="primary"
          size="sm"
          disabled={!session || buildingProfile || sending || demoMode}
          onClick={() => void handleBuildProfile()}
        >
          <Sparkles className="h-3.5 w-3.5" />
          {buildingProfile ? '提炼风格画像中…' : '生成风格画像'}
        </Button>
        <textarea
          disabled={demoMode || buildingProfile}
          aria-label="我的风格画像"
          rows={8}
          value={demoMode ? '' : profileText}
          onChange={(e) => setProfileText(e.target.value)}
          placeholder="生成的风格画像会展示在此，你也可以手动微调…"
          className="w-full rounded-xl border border-[var(--divider)] bg-[var(--bg-input)] p-3 text-xs leading-relaxed text-[var(--text-primary)] focus:border-[var(--accent-primary)] focus:outline-none"
        />
        <label className="flex items-center gap-2 text-xs text-[var(--text-secondary)] cursor-pointer">
          <input
            type="checkbox"
            disabled={sending || buildingProfile}
            checked={useProfile}
            onChange={(e) => {
              ++practiceRequest.current;
              setUseProfile(e.target.checked);
              setHistory([]);
            }}
            className="accent-[var(--accent-action)]"
          />
          在演练中使用画像，切换时清空演练记录
        </label>
      </Card>

      <Card className="practice flex flex-col p-5 lg:col-span-7">
        <div className="flex items-center justify-between border-b border-[var(--divider)] pb-3">
          <div className="flex items-center gap-2">
            <h3 className="font-serif-cjk text-base font-semibold">分身演练</h3>
            <select
              disabled={sending}
              aria-label="分身风格"
              value={personaId}
              onChange={(e) => {
                setPersonaId(e.target.value);
                setHistory([]);
              }}
              className="h-7 rounded-md border border-[var(--divider)] bg-[var(--bg-input)] px-2 text-xs"
            >
              <option value="mimic">模仿者（像我说话）</option>
              <option value="listener">倾听者（简短接话）</option>
              <option value="comforter">安慰者（先接情绪）</option>
              <option value="analyst">分析者（先给结论）</option>
            </select>
          </div>
          <Button
            variant="ghost"
            size="xs"
            disabled={sending || !history.length}
            onClick={() => setHistory([])}
          >
            清空历史
          </Button>
        </div>

        <RoleInfo field="bot_model" />
        <div className="flex-1 space-y-3 overflow-y-auto py-4">
          {history.length === 0 && (
            <div className="py-12 text-center text-xs text-[var(--text-muted)]">
              <h4 className="text-base font-semibold text-[var(--text-primary)]">
                试试分身会怎么回复
              </h4>
              <p className="mt-2">输入一条模拟消息，只在这里预览回复。</p>
              <div className="mt-4 flex justify-center gap-2 flex-wrap">
                {['明天下午有空吗？', '刚才的文件收到了吗？'].map((q) => (
                  <Button key={q} onClick={() => setInput(q)}>
                    {q}
                  </Button>
                ))}
              </div>
            </div>
          )}
          {!demoMode &&
            history.map((m, idx) => (
              <div
                key={idx}
                className={`flex flex-col ${m.role === 'user' ? 'items-end' : 'items-start'}`}
              >
                <div
                  className="max-w-[80%] rounded-2xl px-3.5 py-2.5 text-sm"
                  style={{
                    backgroundColor:
                      m.role === 'user' ? 'var(--bubble-self)' : 'var(--bg-card-elevated)',
                  }}
                >
                  {m.content}
                </div>
                {m.check && (
                  <span className="mt-1 text-[10px] text-[var(--text-muted)]">{m.check}</span>
                )}
              </div>
            ))}
        </div>

        <div className="flex gap-2 border-t border-[var(--divider)] pt-3">
          <Input
            disabled={demoMode}
            value={demoMode ? '' : input}
            onChange={(e) => setInput(e.target.value)}
            onKeyDown={(e) => {
              if (
                !e.nativeEvent.isComposing &&
                e.nativeEvent.keyCode !== 229 &&
                e.key === 'Enter' &&
                !sending
              )
                void handleSend();
            }}
            aria-label="模拟消息"
            placeholder="模拟对方发来的消息…"
          />
          <Button
            variant="primary"
            size="sm"
            disabled={sending || buildingProfile || !input.trim() || demoMode}
            onClick={() => void handleSend()}
          >
            <Send className="h-3.5 w-3.5" />
            发送测试
          </Button>
        </div>
      </Card>
    </div>
  );
}

function ChannelsSubView({ onToast }: { onToast: (msg: string) => void }) {
  const [info, setInfo] = useState<AgentWeChatStatusPayload | null>(null);
  const [loading, setLoading] = useState(false);

  const load = async () => {
    setLoading(true);
    try {
      setInfo(await api.getAgentWeChatStatus());
    } catch (e) {
      onToast(String(e));
    } finally {
      setLoading(false);
    }
  };

  useEffect(() => {
    void load();
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, []);

  return (
    <div className="mx-auto max-w-3xl space-y-4">
      <Card className="p-5 space-y-4">
        <div className="flex items-center justify-between">
          <div className="flex items-center gap-2">
            <Shield className="h-4 w-4 text-[var(--accent-primary)]" />
            <h3 className="font-serif-cjk text-base font-semibold">个人微信独立通道状态</h3>
          </div>
          <Button variant="secondary" size="xs" disabled={loading} onClick={() => void load()}>
            <RefreshCw className="h-3.5 w-3.5" />
            刷新状态
          </Button>
        </div>
        <p className="text-xs leading-relaxed text-[var(--text-muted)]">
          此页只显示通道状态和暂停控制。实际发送需要在命令行启用服务并设置白名单。
        </p>

        {info && (
          <div className="space-y-3 rounded-xl bg-[var(--bg-card-elevated)] p-4 text-xs">
            <div className="flex items-center justify-between">
              <span className="text-[var(--text-muted)]">状态目录</span>
              <span className="font-mono-code break-all text-xs">{info.dir}</span>
            </div>
            {info.status ? (
              <>
                <div className="flex flex-wrap gap-2">
                  <PillBadge tone={info.status.running ? 'ok' : 'neutral'}>
                    {info.status.running ? '运行中' : '未运行'}
                  </PillBadge>
                  <PillBadge tone={info.status.paused ? 'warn' : 'ok'}>
                    {info.status.paused ? '已暂停' : '允许处理'}
                  </PillBadge>
                  <PillBadge tone={info.status.sending ? 'warn' : 'neutral'}>
                    {info.status.sending ? '实发已开启' : '仅预演/关闭实发'}
                  </PillBadge>
                </div>
                <div className="grid grid-cols-4 gap-2 pt-1">
                  <div className="rounded-lg bg-[var(--bg-card)] p-2.5">
                    <div className="text-[var(--text-muted)]">已接受</div>
                    <div className="mt-0.5 text-base font-semibold">{info.status.accepted}</div>
                  </div>
                  <div className="rounded-lg bg-[var(--bg-card)] p-2.5">
                    <div className="text-[var(--text-muted)]">预演数</div>
                    <div className="mt-0.5 text-base font-semibold">{info.status.previews}</div>
                  </div>
                  <div className="rounded-lg bg-[var(--bg-card)] p-2.5">
                    <div className="text-[var(--text-muted)]">已跳过</div>
                    <div className="mt-0.5 text-base font-semibold">{info.status.skipped}</div>
                  </div>
                  <div className="rounded-lg bg-[var(--bg-card)] p-2.5">
                    <div className="text-[var(--text-muted)]">已拒绝</div>
                    <div className="mt-0.5 text-base font-semibold">{info.status.declined}</div>
                  </div>
                </div>
                <div className="pt-2">
                  <Button
                    variant={info.status.paused ? 'primary' : 'secondary'}
                    size="xs"
                    onClick={async () => {
                      try {
                        const updated = await api.setAgentWeChatPaused(!info.status!.paused);
                        setInfo(updated);
                        onToast(
                          updated.status?.paused ? '已暂停个人微信通道' : '已恢复个人微信通道'
                        );
                      } catch (e) {
                        onToast(String(e));
                      }
                    }}
                  >
                    {info.status.paused ? (
                      <>
                        <Play className="h-3.5 w-3.5" />
                        恢复处理
                      </>
                    ) : (
                      <>
                        <Pause className="h-3.5 w-3.5" />
                        立即暂停
                      </>
                    )}
                  </Button>
                </div>
              </>
            ) : (
              <div className="text-[var(--text-secondary)]">
                {info.message || '尚未初始化个人微信通道配置。'}
              </div>
            )}
          </div>
        )}
      </Card>
    </div>
  );
}

export function ReminderPanel({
  notebook,
  onNotebookUpdated,
  onToast,
  compact = false,
}: {
  notebook: NotebookLoadResult;
  onNotebookUpdated: (nb: NotebookLoadResult) => void;
  onToast: (msg: string) => void;
  compact?: boolean;
}) {
  const [title, setTitle] = useState('');
  const [whenInput, setWhenInput] = useState(() => {
    const d = new Date(Date.now() + 30 * 60_000);
    const pad = (n: number) => String(n).padStart(2, '0');
    return `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}T${pad(
      d.getHours()
    )}:${pad(d.getMinutes())}`;
  });
  const [repeat, setRepeat] = useState<Repeat>('Once');

  const nowSecs = Math.floor(Date.now() / 1000);
  const dueCount = notebook.book.reminders.filter((r) => r.when <= nowSecs).length;

  const handleAdd = async () => {
    if (!title.trim()) return;
    const ms = new Date(whenInput).getTime();
    if (Number.isNaN(ms)) {
      onToast('请选择有效的提醒时间');
      return;
    }
    try {
      const next = await api.addReminder(title.trim(), Math.floor(ms / 1000), repeat);
      onNotebookUpdated(next);
      setTitle('');
      onToast('已添加桌面提醒');
    } catch (e) {
      onToast(String(e));
    }
  };

  return (
    <div
      className={
        compact ? 'reminder-compact flex h-full flex-col gap-3 p-3 overflow-auto' : 'space-y-4'
      }
    >
      <div className="flex items-center gap-4 rounded-2xl bg-[var(--bg-hero)] p-4 text-[var(--text-on-hero)]">
        <img src="/nap.svg" alt="桌面小憩" className="h-14 w-16 shrink-0 object-contain" />
        <div>
          <h3 className="font-serif-cjk text-lg font-semibold">桌面小憩</h3>
          <div className="mt-0.5 text-xs text-[var(--text-on-rail-muted)]">
            {notebook.book.reminders.length} 项待办 · {dueCount} 项已到期
          </div>
        </div>
      </div>

      <Card className="space-y-2.5 p-3.5">
        <Input
          value={title}
          onChange={(e) => setTitle(e.target.value)}
          onKeyDown={(e) => {
            if (!e.nativeEvent.isComposing && e.nativeEvent.keyCode !== 229 && e.key === 'Enter')
              void handleAdd();
          }}
          placeholder="提醒我做什么…"
        />
        <div className="flex gap-2">
          <Input
            aria-label="提醒时间"
            type="datetime-local"
            value={whenInput}
            onChange={(e) => setWhenInput(e.target.value)}
            className="flex-1 text-xs"
          />
          <Button variant="primary" size="sm" onClick={() => void handleAdd()}>
            <Plus className="h-3.5 w-3.5" />
            添加
          </Button>
        </div>
        <div className="flex items-center gap-1.5">
          {(
            [
              ['Once', '一次'],
              ['Daily', '每天'],
              ['Yearly', '每年'],
            ] as const
          ).map(([val, label]) => (
            <button
              key={val}
              type="button"
              onClick={() => setRepeat(val)}
              className={`rounded-md px-2.5 py-1 text-xs cursor-pointer ${
                repeat === val
                  ? 'bg-[var(--surface-selected)] font-medium text-[var(--accent-primary)]'
                  : 'text-[var(--text-secondary)] hover:bg-[var(--surface-hover)]'
              }`}
            >
              {label}
            </button>
          ))}
        </div>
      </Card>

      <div className="flex-1 space-y-2 overflow-y-auto">
        {notebook.book.reminders.map((rem, idx) => {
          const isDue = rem.when <= nowSecs;
          return (
            <Card
              key={`${rem.when}:${rem.title}:${idx}`}
              className="flex items-center justify-between gap-2 p-3"
            >
              <div className="min-w-0">
                <div className="flex items-center gap-1.5">
                  <Bell
                    className={`h-3.5 w-3.5 shrink-0 ${
                      isDue ? 'text-[var(--status-warn)]' : 'text-[var(--text-muted)]'
                    }`}
                  />
                  <span className="truncate text-xs font-medium text-[var(--text-primary)]">
                    {rem.title}
                  </span>
                </div>
                <div className="mt-0.5 flex items-center gap-2 font-mono-code text-[11px] text-[var(--text-muted)]">
                  <span>{formatDateTime(rem.when * 1000)}</span>
                  <span>
                    {rem.repeat === 'Daily' ? '每天' : rem.repeat === 'Yearly' ? '每年' : '一次'}
                  </span>
                  {isDue && <PillBadge tone="warn">已到期</PillBadge>}
                </div>
              </div>
              <div className="flex shrink-0 items-center gap-1">
                <Button
                  variant="secondary"
                  size="xs"
                  title="完成（重复提醒将自动顺延）"
                  onClick={async () => {
                    const next = await api.completeReminder(idx);
                    onNotebookUpdated(next);
                  }}
                >
                  <Check className="h-3.5 w-3.5" />
                </Button>
                <Button
                  variant="ghost"
                  size="xs"
                  onClick={async () => {
                    const next = await api.deleteReminder(idx);
                    onNotebookUpdated(next);
                  }}
                >
                  <Trash2 className="h-3.5 w-3.5" />
                </Button>
              </div>
            </Card>
          );
        })}
        {notebook.book.reminders.length === 0 && (
          <div className="py-6 text-center text-xs text-[var(--text-muted)]">
            本地时间 · 托盘常驻时提醒持续生效
          </div>
        )}
      </div>
    </div>
  );
}
