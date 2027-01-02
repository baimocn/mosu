import { useEffect, useState } from 'react';
import ReactMarkdown from 'react-markdown';
import remarkGfm from 'remark-gfm';
import {
  Activity,
  AlertTriangle,
  CheckCircle2,
  Clock,
  RefreshCw,
  Send,
  ShieldCheck,
} from 'lucide-react';
import { Button, Card, Input, PillBadge, RollingMetric, Textarea } from '@/components/ui';
import {
  mindloopApi,
  type MindLoopSummary,
  type MosuTelemetryResponse,
} from '@/lib/mindloop';

export function TodayTab({ onToast }: { onToast: (msg: string) => void }) {
  const [summary, setSummary] = useState<MindLoopSummary | null>(null);
  const [telemetry, setTelemetry] = useState<MosuTelemetryResponse | null>(null);
  const [loading, setLoading] = useState(true);
  const [note, setNote] = useState('');
  const [noteDomain, setNoteDomain] = useState<'behavior' | 'career' | 'social' | 'intimacy'>('behavior');
  const [guardHits, setGuardHits] = useState<{ code: string; title: string; guard_action: string }[]>([]);
  const [todoInput, setTodoInput] = useState('');
  const [gapTopic, setGapTopic] = useState('');
  const [gapQuestion, setGapQuestion] = useState('');
  const [busy, setBusy] = useState(false);

  async function loadAll() {
    setLoading(true);
    try {
      const [s, t] = await Promise.all([
        mindloopApi.getSummary(),
        mindloopApi.getTelemetry(14).catch(() => null),
      ]);
      setSummary(s);
      setTelemetry(t);
    } catch (e) {
      onToast(`加载今日中枢失败：${String(e)}`);
    } finally {
      setLoading(false);
    }
  }

  useEffect(() => {
    void loadAll();
  }, []);

  async function submitReflection() {
    const clean = note.trim();
    if (!clean) return;
    setBusy(true);
    try {
      const res = await mindloopApi.reflect(clean, noteDomain);
      setGuardHits(res.triggered_guards ?? []);
      setNote('');
      onToast(
        res.triggered_guards && res.triggered_guards.length > 0
          ? `已记下碎碎念，并亮起 ${res.triggered_guards.length} 条弯路守卫`
          : '已记下碎碎念（仅写入 mind_private_self.db）'
      );
      await loadAll();
    } catch (e) {
      onToast(String(e));
    } finally {
      setBusy(false);
    }
  }

  async function handleAddTodo() {
    const title = todoInput.trim();
    if (!title) return;
    try {
      await mindloopApi.addTodo(title);
      setTodoInput('');
      onToast('已添加待办');
      await loadAll();
    } catch (e) {
      onToast(String(e));
    }
  }

  async function handleDoneTodo(id: number) {
    try {
      await mindloopApi.doneTodo(id);
      onToast('待办已完成');
      await loadAll();
    } catch (e) {
      onToast(String(e));
    }
  }

  async function handleAddGap() {
    if (!gapTopic.trim() || !gapQuestion.trim()) return;
    try {
      await mindloopApi.addGap(gapTopic.trim(), gapQuestion.trim());
      setGapTopic('');
      setGapQuestion('');
      onToast('已记录研究缺口');
      await loadAll();
    } catch (e) {
      onToast(String(e));
    }
  }

  async function handleDigest() {
    setBusy(true);
    try {
      await mindloopApi.runDigest(true);
      onToast('已生成最新简报');
      await loadAll();
    } catch (e) {
      onToast(String(e));
    } finally {
      setBusy(false);
    }
  }

  if (loading && !summary) {
    return (
      <div role="status" className="p-6 text-sm text-[var(--text-muted)]">
        正在载入外脑今日中枢…
      </div>
    );
  }

  const activeDaemons = summary
    ? Object.values(summary.services).filter((v) => v === 'active').length
    : 0;
  const totalDaemons = summary ? Object.keys(summary.services).length : 0;

  return (
    <div className="flex flex-col gap-4">
      {/* Behavioral Telemetry Alert Banner */}
      {telemetry?.alerts && telemetry.alerts.length > 0 && (
        <div className="flex flex-col gap-2">
          {telemetry.alerts.map((alert) => (
            <div
              key={alert.code}
              className="flex items-start gap-2.5 rounded-xl border border-[var(--divider)] bg-[var(--bg-card-elevated)] px-4 py-3 text-xs"
            >
              <AlertTriangle className="mt-0.5 h-4 w-4 shrink-0 text-[var(--accent-seal)]" />
              <div className="min-w-0 flex-1">
                <div className="font-medium text-[var(--text-primary)]">
                  {alert.code} · {alert.title}
                </div>
                <p className="mt-0.5 text-[var(--text-secondary)]">{alert.detail}</p>
              </div>
            </div>
          ))}
        </div>
      )}

      {/* 4 KPI Strip */}
      <div className="grid grid-cols-2 gap-3 lg:grid-cols-4">
        <Card className="p-4">
          <div className="flex items-center justify-between text-xs text-[var(--text-muted)]">
            <span>在线守护进程</span>
            <Activity className="h-3.5 w-3.5 text-[var(--accent-primary)]" />
          </div>
          <div className="mt-2 font-serif-cjk text-2xl font-semibold text-[var(--text-primary)]">
            <RollingMetric value={activeDaemons} />
            <span className="ml-1 text-sm font-normal text-[var(--text-muted)]">/ {totalDaemons}</span>
          </div>
        </Card>

        <Card className="p-4">
          <div className="flex items-center justify-between text-xs text-[var(--text-muted)]">
            <span>待办与研究缺口</span>
            <Clock className="h-3.5 w-3.5 text-[var(--accent-primary)]" />
          </div>
          <div className="mt-2 font-serif-cjk text-2xl font-semibold text-[var(--text-primary)]">
            <RollingMetric value={summary?.todos.length ?? 0} />
            <span className="ml-1.5 text-sm font-normal text-[var(--text-muted)]">
              待办 · {summary?.gaps.length ?? 0} 缺口
            </span>
          </div>
        </Card>

        <Card className="p-4">
          <div className="flex items-center justify-between text-xs text-[var(--text-muted)]">
            <span>接单实收</span>
            <CheckCircle2 className="h-3.5 w-3.5 text-[var(--status-ok)]" />
          </div>
          <div className="mt-2 font-serif-cjk text-2xl font-semibold text-[var(--text-primary)]">
            <span className="mr-0.5 text-base font-normal">¥</span>
            <RollingMetric value={Math.round(summary?.ledger.paid_yuan ?? 0)} />
          </div>
        </Card>

        <Card className="p-4">
          <div className="flex items-center justify-between text-xs text-[var(--text-muted)]">
            <span>隐私双库隔离</span>
            <ShieldCheck className="h-3.5 w-3.5 text-[var(--status-ok)]" />
          </div>
          <div className="mt-2 flex items-center gap-2">
            <PillBadge tone={summary?.privacy_audit.ok ? 'ok' : 'err'}>
              {summary?.privacy_audit.ok ? '已物理隔离' : '需核查'}
            </PillBadge>
            <span className="text-xs text-[var(--text-muted)] tabular-nums-strict">0600</span>
          </div>
        </Card>
      </div>

      {/* Asymmetric 2-Column Main Area */}
      <div className="grid grid-cols-1 gap-4 xl:grid-cols-12">
        {/* Left: Digest + Quick Reflection */}
        <div className="flex flex-col gap-4 xl:col-span-7">
          <Card className="p-5">
            <div className="mb-3 flex flex-wrap items-center justify-between gap-2">
              <div>
                <h3 className="font-serif-cjk text-base font-semibold text-[var(--text-primary)]">
                  最新一屏简报
                </h3>
                <p className="text-xs text-[var(--text-muted)]">
                  {summary?.latest_digest.exists
                    ? `${summary.latest_digest.filename} · ${summary.latest_digest.updated_at}`
                    : '尚未生成简报'}
                </p>
              </div>
              <Button variant="secondary" size="xs" disabled={busy} onClick={() => void handleDigest()}>
                <RefreshCw className="h-3.5 w-3.5" />
                重刷简报
              </Button>
            </div>
            <div className="max-h-80 overflow-y-auto pr-1 text-[13px] leading-relaxed text-[var(--text-secondary)]">
              {summary?.latest_digest.exists ? (
                <div className="prose-mosu max-w-[68ch]">
                  <ReactMarkdown remarkPlugins={[remarkGfm]}>
                    {summary.latest_digest.content}
                  </ReactMarkdown>
                </div>
              ) : (
                <p className="text-[var(--text-muted)]">点击右上角可立即生成今日情报摘要。</p>
              )}
            </div>
          </Card>

          <Card className="p-5">
            <div className="mb-3 flex flex-wrap items-center justify-between gap-2">
              <h3 className="font-serif-cjk text-base font-semibold text-[var(--text-primary)]">
                随时碎碎念
              </h3>
              <div className="flex items-center gap-1">
                {(
                  [
                    ['behavior', '行为'],
                    ['career', '事业'],
                    ['social', '人际'],
                    ['intimacy', '亲密'],
                  ] as const
                ).map(([id, label]) => (
                  <button
                    key={id}
                    type="button"
                    onClick={() => setNoteDomain(id)}
                    className={`rounded-md px-2 py-1 text-xs cursor-pointer transition-colors ${
                      noteDomain === id
                        ? 'bg-[var(--surface-selected)] font-medium text-[var(--accent-primary)]'
                        : 'text-[var(--text-muted)] hover:bg-[var(--surface-hover)] hover:text-[var(--text-primary)]'
                    }`}
                  >
                    {label}
                  </button>
                ))}
              </div>
            </div>
            <Textarea
              rows={3}
              value={note}
              onChange={(e) => setNote(e.target.value)}
              placeholder="记下此刻的想法、纠结或复盘；自动匹配弯路守卫，仅写入私有库…"
            />
            <div className="mt-3 flex items-center justify-between gap-2">
              <span className="text-xs text-[var(--text-muted)]">
                物理隔离 · 永不流入闲鱼 / QQ 对外提示词
              </span>
              <Button variant="primary" size="sm" disabled={busy || !note.trim()} onClick={() => void submitReflection()}>
                <Send className="h-3.5 w-3.5" />
                记入私有库
              </Button>
            </div>
            {guardHits.length > 0 && (
              <div className="mt-3 flex flex-col gap-2 rounded-lg border border-[var(--divider)] bg-[var(--bg-card-elevated)] p-3 text-xs">
                {guardHits.map((g) => (
                  <div key={g.code}>
                    <span className="font-medium text-[var(--accent-seal)]">
                      {g.code} · {g.title}
                    </span>
                    <p className="mt-0.5 text-[var(--text-secondary)]">{g.guard_action}</p>
                  </div>
                ))}
              </div>
            )}
          </Card>
        </div>

        {/* Right: Todos + Gaps + i23 countdown */}
        <div className="flex flex-col gap-4 xl:col-span-5">
          {summary?.i23_reminder && (
            <Card variant="recessed" className="p-4">
              <div className="flex items-center justify-between gap-2">
                <div>
                  <div className="text-xs font-medium text-[var(--text-secondary)]">
                    i23 冻结基线 · D+7 盲评节点
                  </div>
                  <div className="mt-1 text-xs text-[var(--text-muted)] tabular-nums-strict">
                    截止 {summary.i23_reminder.deadline} · 剩余 {summary.i23_reminder.hours_left} 小时
                  </div>
                </div>
                <PillBadge tone={summary.i23_reminder.sha256_ok ? 'ok' : 'warn'}>
                  {summary.i23_reminder.sha256_ok ? '哈希完好' : '待核验'}
                </PillBadge>
              </div>
            </Card>
          )}

          <Card className="p-5">
            <h3 className="mb-3 font-serif-cjk text-base font-semibold text-[var(--text-primary)]">
              今日待办
            </h3>
            <div className="mb-3 flex gap-2">
              <Input
                value={todoInput}
                onChange={(e) => setTodoInput(e.target.value)}
                onKeyDown={(e) => e.key === 'Enter' && void handleAddTodo()}
                placeholder="新增一项可执行待办…"
              />
              <Button variant="secondary" size="sm" onClick={() => void handleAddTodo()}>
                添加
              </Button>
            </div>
            <div className="flex flex-col gap-2">
              {(summary?.todos ?? []).length === 0 ? (
                <p className="text-xs text-[var(--text-muted)]">暂无未完成待办。</p>
              ) : (
                summary?.todos.map((t) => (
                  <div
                    key={t.id}
                    className="flex items-center justify-between gap-2 rounded-lg border border-[var(--divider-subtle)] bg-[var(--bg-input)] px-3 py-2 text-[13px]"
                  >
                    <span className="min-w-0 flex-1 truncate text-[var(--text-primary)]">
                      {t.title}
                    </span>
                    <Button variant="ghost" size="xs" onClick={() => void handleDoneTodo(t.id)}>
                      完成
                    </Button>
                  </div>
                ))
              )}
            </div>
          </Card>

          <Card className="p-5">
            <h3 className="mb-3 font-serif-cjk text-base font-semibold text-[var(--text-primary)]">
              研究缺口
            </h3>
            <div className="mb-3 flex flex-col gap-2">
              <Input
                value={gapTopic}
                onChange={(e) => setGapTopic(e.target.value)}
                placeholder="缺口主题（如：SQLite 并发锁）"
              />
              <div className="flex gap-2">
                <Input
                  value={gapQuestion}
                  onChange={(e) => setGapQuestion(e.target.value)}
                  onKeyDown={(e) => e.key === 'Enter' && void handleAddGap()}
                  placeholder="需要查证的问题…"
                />
                <Button variant="secondary" size="sm" onClick={() => void handleAddGap()}>
                  记录
                </Button>
              </div>
            </div>
            <div className="flex flex-col gap-2">
              {(summary?.gaps ?? []).length === 0 ? (
                <p className="text-xs text-[var(--text-muted)]">暂无未解决研究缺口。</p>
              ) : (
                summary?.gaps.map((g) => (
                  <div
                    key={g.id}
                    className="rounded-lg border border-[var(--divider-subtle)] bg-[var(--bg-input)] px-3 py-2 text-xs"
                  >
                    <div className="font-medium text-[var(--text-primary)]">{g.topic}</div>
                    <div className="mt-0.5 text-[var(--text-secondary)]">{g.question}</div>
                  </div>
                ))
              )}
            </div>
          </Card>
        </div>
      </div>
    </div>
  );
}
