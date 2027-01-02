import { useEffect, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { Button, Card } from '@/components/ui';
type Job = {
  id: string;
  question: string;
  interval_secs: number;
  enabled: boolean;
  next_at: number;
  running: boolean;
  results: { at: number; status: string; text: string }[];
};
export function ScheduledJobs({
  visible,
  blocked,
  onToast,
}: {
  visible: boolean;
  blocked: boolean;
  onToast: (s: string) => void;
}) {
  const [jobs, setJobs] = useState<Job[]>([]);
  const [busy, setBusy] = useState(false);
  useEffect(() => {
    if (blocked) {
      setJobs([]);
      return;
    }
    if (!visible) return;
    let active = true;
    const load = () =>
      invoke<Job[]>('list_pi_jobs')
        .then((r) => {
          if (active) setJobs(r);
        })
        .catch((e) => {
          if (active) onToast(String(e));
        });
    void load();
    const timer = window.setInterval(() => void load(), 15000);
    return () => {
      active = false;
      window.clearInterval(timer);
    };
  }, [visible, blocked, onToast]);
  async function modify(id: string, action: string) {
    setBusy(true);
    try {
      setJobs(await invoke('modify_pi_job', { id, action }));
    } catch (e) {
      onToast(String(e));
    } finally {
      setBusy(false);
    }
  }
  return (
    <Card className="space-y-4 p-5">
      <h3 className="font-semibold">定时任务</h3>
      <p className="text-sm text-[var(--text-muted)]">
        在 IM 管家输入问题后点击定时。任务在 Mosu 运行期间按保存的会话范围执行只读取证。
      </p>
      {!jobs.length && <p className="text-sm text-[var(--text-muted)]">尚无定时任务。</p>}
      {jobs.map((j) => (
        <div key={j.id} className="space-y-3 rounded border border-[var(--border)] p-3">
          <div className="whitespace-pre-wrap break-words font-medium">{j.question}</div>
          <div className="text-xs text-[var(--text-muted)]">
            {j.running
              ? '运行中'
              : j.enabled
                ? '下次 ' + new Date(j.next_at).toLocaleString()
                : '已暂停'}{' '}
            · 每 {j.interval_secs / 3600} 小时
          </div>
          <div className="flex flex-wrap gap-2">
            <Button
              size="sm"
              variant="secondary"
              disabled={busy || blocked || !j.enabled || j.running}
              onClick={() => void modify(j.id, 'run')}
            >
              立即运行
            </Button>
            <Button
              size="sm"
              variant="secondary"
              disabled={busy || (!j.enabled && blocked)}
              onClick={() => void modify(j.id, j.enabled ? 'pause' : 'resume')}
            >
              {j.enabled ? '暂停' : '恢复'}
            </Button>
            <Button
              size="sm"
              variant="secondary"
              disabled={busy}
              onClick={() => void modify(j.id, 'delete')}
            >
              删除
            </Button>
          </div>
          {j.results.map((r, i) => (
            <details key={i} className="text-sm">
              <summary className="cursor-pointer">
                {new Date(r.at).toLocaleString()} ·{' '}
                {r.status === 'completed' ? '完成' : r.status === 'interrupted' ? '中断' : '失败'}
              </summary>
              <div className="mt-2 whitespace-pre-wrap break-words">{r.text}</div>
            </details>
          ))}
        </div>
      ))}
    </Card>
  );
}
