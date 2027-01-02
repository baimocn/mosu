import { useEffect, useState } from 'react';
import { Sparkles, ArrowUpRight, ChevronDown } from 'lucide-react';
import { Button, Input } from '@/components/ui';
import { RoleInfo } from '@/components/ModelRoutes';
import { listen } from '@tauri-apps/api/event';
import type { DiaryTimer } from '@/types/mosu';
import { api } from '@/lib/ipc';
import { formatDateTime, sourceLabel } from '@/lib/format';
import type { DiaryDraft, SourceKind } from '@/types/mosu';

interface StudioProps {
  date: string;
  onChange: () => void;
  onInsert: (text: string) => void;
  onJump: (source: SourceKind, session: string, id: string) => void;
  onAbsorbDraft?: (draftId: number, date: string, text: string) => void;
  onToast: (msg: string) => void;
}

export function DiaryStudio({ date, onInsert, onJump, onAbsorbDraft, onToast, onChange }: StudioProps) {
  const [items, setItems] = useState<[number, DiaryDraft][]>([]);
  const [selected, select] = useState<number>();
  const [confirm, setConfirm] = useState<number>();
  const [style, setStyle] = useState('');
  const [agent, setAgent] = useState(false);
  const [working, setWorking] = useState(false);
  const [error, setError] = useState('');
  const [timer, setTimer] = useState<DiaryTimer>();
  const [hour, setHour] = useState(2);
  useEffect(() => {
    let alive = true;
    api
      .diaryTimer()
      .then((t) => {
        if (!alive || !t) return;
        setTimer(t);
        setStyle(t.style);
        setHour(t.hour);
      })
      .catch((e) => {
        if (alive) setError(String(e));
      });
    const off = listen('mosu:diary-updated', () => {
      if (!alive) return;
      refresh((n) => n + 1);
      onChange();
      api
        .diaryTimer()
        .then(setTimer)
        .catch((e) => setError(String(e)));
    });
    return () => {
      alive = false;
      void off.then((fn) => fn()).catch(() => {});
    };
  }, [onChange]);
  const [revision, refresh] = useState(0);
  const [id, draft] = items.find(([key]) => key === selected) ?? items[0] ?? [];
  useEffect(() => {
    let current = true;
    api
      .diaryDrafts(date)
      .then((rows) => {
        if (current) setItems(rows);
      })
      .catch((e) => {
        if (current) setError(String(e));
      });
    return () => {
      current = false;
    };
  }, [date, revision]);

  async function generate() {
    setWorking(true);
    setError('');
    try {
      const key = await api.generateDiary(date, style, agent);
      select(key);
      refresh((n) => n + 1);
      onChange();
      onToast(date + ' 草稿已保存，正文未变动');
    } catch (e) {
      setError(String(e));
    } finally {
      setWorking(false);
    }
  }
  return (
    <section className="diary-studio">
      <details>
        <summary className="flex cursor-pointer flex-wrap items-center gap-2 text-sm font-medium">
          <Sparkles className="h-4 w-4 text-[var(--accent-primary)]" />
          用当天素材写草稿
          <span className="text-xs font-normal text-[var(--text-secondary)]">
            {items.length ? items.length + ' 个版本' : '保留手写正文'}
          </span>
          <ChevronDown className="ml-auto h-4 w-4" />
        </summary>
        <div className="mt-3 space-y-3 text-xs text-[var(--text-secondary)]">
          <RoleInfo field="write_model" />
          <p>
            生成时会将当天筛选的聊天片段、发送者名称和摘录交给写作模型。使用云端服务时，这些内容会离开本机。
          </p>
          <Input
            aria-label="日记文风"
            value={style}
            maxLength={800}
            onChange={(e) => setStyle(e.target.value)}
            placeholder="文风偏好（可选），例如按时间写，单列未完成的事"
          />
          <div className="flex flex-wrap items-center justify-between gap-2">
            <label className="flex items-center gap-2">
              <input type="checkbox" checked={agent} onChange={(e) => setAgent(e.target.checked)} />
              加入当天我向管家提出的问题
            </label>
            <Button variant="secondary" disabled={working} onClick={() => void generate()}>
              {working ? '正在撰写…' : '发送素材并生成'}
            </Button>
          </div>
        </div>
      </details>
      {timer && (
        <details className="text-xs text-[var(--text-secondary)]">
          <summary className="cursor-pointer">
            自动整理 · {timer.enabled ? `每天 ${timer.hour}:00 后` : '关闭'} {timer.last}
          </summary>
          <div className="mt-2 space-y-2">
            <p>
              启用后，从启用当天开始，次日自动将前一天的聊天片段、发送者和摘录发给写作模型，使用上方文风，不含管家提问。应用重新打开后会补写。草稿保存在本机，不改正文。
            </p>
            <RoleInfo field="write_model" />
            <div className="flex flex-wrap items-center gap-2">
              <select
                aria-label="自动整理时间"
                className="diary-select"
                value={hour}
                onChange={(e) => setHour(Number(e.target.value))}
              >
                {Array.from({ length: 24 }, (_, h) => (
                  <option key={h} value={h}>
                    {h}:00
                  </option>
                ))}
              </select>
              <Button
                variant="secondary"
                size="xs"
                onClick={async () => {
                  try {
                    setTimer(await api.setDiaryTimer(true, hour, style));
                    onToast('已保存自动整理时间和文风');
                  } catch (e) {
                    setError(String(e));
                  }
                }}
              >
                {timer.enabled ? '更新时间和文风' : '同意并启用'}
              </Button>
              {timer.enabled && (
                <Button
                  variant="ghost"
                  size="xs"
                  onClick={async () => {
                    try {
                      setTimer(await api.setDiaryTimer(false, timer.hour, timer.style));
                    } catch (e) {
                      setError(String(e));
                    }
                  }}
                >
                  停止自动整理
                </Button>
              )}
            </div>
          </div>
        </details>
      )}
      {error && (
        <p role="alert" className="text-xs text-[var(--status-err)]">
          {error}
        </p>
      )}
      {draft && (
        <article className="space-y-3">
          <div className="flex flex-wrap items-center justify-between gap-2">
            <select
              aria-label="草稿版本"
              className="diary-select"
              value={id}
              onChange={(e) => {
                select(Number(e.target.value));
                setConfirm(undefined);
              }}
            >
              {items.map(([key, entry]) => (
                <option value={key} key={key}>
                  {entry.auto ? '自动' : '手动'}草稿 #{key} · {formatDateTime(entry.created)}
                </option>
              ))}
            </select>
            <span className="text-xs text-[var(--text-muted)]">请核对引用后再采用</span>
          </div>
          {draft.paragraphs.map((para, i) => (
            <div key={id + '-' + i} className="space-y-1">
              <p className="diary-prose">{para.text}</p>
              <details>
                <summary className="cursor-pointer text-xs text-[var(--accent-primary)]">
                  查看依据 · {para.refs.length}
                </summary>
                {para.refs.map((n, j) => {
                  const b = draft.basis[n - 1];
                  if (!b) return null;
                  return (
                    <div
                      key={j}
                      className="mt-2 space-y-1 break-all text-xs text-[var(--text-secondary)]"
                    >
                      <span>
                        {formatDateTime(b.at)} · {b.who} · {b.label}
                      </span>
                      <p>{b.text}</p>
                      {b.source && (
                        <Button
                          size="xs"
                          variant="ghost"
                          onClick={() => b.source && onJump(b.source, b.session, b.id)}
                        >
                          {sourceLabel(b.source)}原文 <ArrowUpRight className="h-3 w-3" />
                        </Button>
                      )}
                    </div>
                  );
                })}
              </details>
            </div>
          ))}
          <div className="flex flex-wrap gap-2">
            <Button
              variant="secondary"
              size="xs"
              onClick={() => onInsert(draft.paragraphs.map((p) => p.text).join('\n\n'))}
            >
              追加到编辑区
            </Button>
            {onAbsorbDraft && id !== undefined && (
              <Button
                variant="secondary"
                size="xs"
                onClick={() =>
                  onAbsorbDraft(id, date, draft.paragraphs.map((p) => p.text).join('\n\n'))
                }
              >
                吸收进 Mind Core
              </Button>
            )}
            <Button
              variant="ghost"
              size="xs"
              onClick={async () => {
                if (confirm !== id) {
                  setConfirm(id);
                  return;
                }
                try {
                  await api.discardDraft(date, id);
                  setConfirm(undefined);
                  refresh((n) => n + 1);
                  onChange();
                } catch (e) {
                  setError(String(e));
                }
              }}
            >
              {confirm === id ? '确认删除此草稿' : '删除草稿'}
            </Button>
          </div>
        </article>
      )}
    </section>
  );
}
