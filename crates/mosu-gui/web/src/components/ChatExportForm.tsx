import { useState } from 'react';
import { Download, FolderOpen } from 'lucide-react';
import type { ExportReport, Session, SourceKind } from '@/types/mosu';
import { api, pickDirectory } from '@/lib/ipc';
import { maskName, maskPath } from '@/lib/demo';
import { parseDateEndMs, parseDateStartMs } from '@/lib/format';
import { Button, Input, SessionCombobox, SourceBadge } from './ui';

const formats = ['html', 'json', 'csv', 'txt'] as const;

export function ChatExportForm({
  sessions,
  fixedSession,
  defaultExportDir,
  demoMode,
}: {
  sessions: Session[];
  fixedSession?: Session;
  defaultExportDir: string;
  demoMode: boolean;
}) {
  const [selected, setSelected] = useState<{ source: SourceKind; id: string } | null>(null);
  const session = fixedSession ?? selected;
  const [format, setFormat] = useState<(typeof formats)[number]>('html');
  const [start, setStart] = useState('');
  const [end, setEnd] = useState('');
  const [override, setOverride] = useState<string | null>(null);
  const directory = override ?? defaultExportDir;
  const [incremental, setIncremental] = useState(true);
  const [anonymize, setAnonymize] = useState(false);
  const [busy, setBusy] = useState<'picking' | 'exporting' | null>(null);
  const [report, setReport] = useState<ExportReport | null>(null);
  const [error, setError] = useState('');
  const invalidDates = Boolean(start && end && start > end);

  async function chooseDirectory() {
    setBusy('picking');
    setError('');
    try {
      const picked = await pickDirectory('选择本次导出目录', directory || defaultExportDir);
      if (picked) setOverride(picked);
    } catch (e) {
      setError('无法打开目录选择器，请手动输入完整路径。' + (demoMode ? '' : String(e)));
    } finally {
      setBusy(null);
    }
  }

  async function runExport() {
    if (busy || invalidDates || !directory.trim()) return;
    setBusy('exporting');
    setError('');
    setReport(null);
    try {
      const name = session
        ? fixedSession?.title ||
          sessions.find((s) => s.source === session.source && s.id === session.id)?.title ||
          session.id
        : 'all-chats';
      const result = await api.runChatExport(
        {
          keyword: '',
          source: session?.source ?? null,
          session_id: session?.id ?? null,
          start_ts_ms: parseDateStartMs(start),
          end_ts_ms: parseDateEndMs(end),
          kinds: [],
          limit: 5000,
          offset: 0,
        },
        name,
        format,
        directory,
        incremental,
        anonymize || demoMode
      );
      setReport(result);
    } catch (e) {
      setError(demoMode ? '导出失败，请检查目录是否可写。' : String(e));
    } finally {
      setBusy(null);
    }
  }

  return (
    <div className="chat-export space-y-4 text-xs">
      <fieldset className="min-w-0 space-y-4" disabled={!!busy}>
        {fixedSession ? (
          <div className="flex items-center gap-2">
            <SourceBadge source={fixedSession.source} />
            <strong className="truncate text-sm">{maskName(fixedSession.title, demoMode)}</strong>
            <span className="shrink-0 text-[var(--text-muted)]">仅此会话</span>
          </div>
        ) : (
          <div className="space-y-1.5">
            <p>导出范围</p>
            <SessionCombobox
              sessions={sessions}
              value={selected}
              onChange={setSelected}
              demoMode={demoMode}
            />
          </div>
        )}
        <div className="grid grid-cols-1 gap-3 md:grid-cols-2">
          <div className="min-w-0 space-y-1.5">
            <p>文件格式</p>
            <div className="flex gap-1">
              {formats.map((item) => (
                <Button
                  key={item}
                  className="min-w-0 flex-1 px-1"
                  aria-pressed={item === format}
                  variant={item === format ? 'primary' : 'secondary'}
                  onClick={() => setFormat(item)}
                >
                  {item.toUpperCase()}
                </Button>
              ))}
            </div>
          </div>
          <div className="min-w-0 space-y-1.5">
            <p>日期区间（可选）</p>
            <div className="flex items-center gap-1">
              <Input type="date" aria-label="开始日期" className="min-w-0 flex-1 px-1" value={start} onChange={(e) => setStart(e.target.value)} />
              <span>至</span>
              <Input type="date" aria-label="结束日期" className="min-w-0 flex-1 px-1" value={end} onChange={(e) => setEnd(e.target.value)} />
            </div>
            {invalidDates && <p role="alert">结束日期不能早于开始日期。</p>}
          </div>
        </div>
        <div className="space-y-1.5">
          <p>导出目录</p>
          <div className="flex items-center gap-2">
            <Input
              aria-label="导出目录"
              className="min-w-0 flex-1 font-mono-code text-xs"
              placeholder="输入完整路径或选择目录"
              value={maskPath(directory, demoMode)}
              readOnly={demoMode}
              onChange={(e) => setOverride(e.target.value)}
            />
            <Button onClick={chooseDirectory}>
              <FolderOpen size={15} />选择目录
            </Button>
          </div>
          <div className="flex flex-wrap items-center gap-x-3 text-[var(--text-muted)]">
            {override !== null && (
              <Button variant="ghost" size="xs" onClick={() => setOverride(null)}>使用默认目录</Button>
            )}
            <span>{demoMode ? '脱敏模式下隐藏路径。' : ''}可在「设置 → 存储与关于」修改默认目录。</span>
          </div>
        </div>
        <div className="flex flex-wrap gap-x-4 gap-y-2">
          <label className="flex cursor-pointer items-center gap-1.5">
            <input type="checkbox" className="accent-[var(--accent-action)]" checked={incremental} onChange={(e) => setIncremental(e.target.checked)} />
            增量导出（跳过已导出消息）
          </label>
          <label className="flex cursor-pointer items-center gap-1.5">
            <input type="checkbox" className="accent-[var(--accent-action)]" checked={anonymize || demoMode} disabled={demoMode} onChange={(e) => setAnonymize(e.target.checked)} />
            导出文件自动脱敏
          </label>
        </div>
      </fieldset>
      {error && <p role="alert" className="break-all text-[var(--text-primary)]">{error}</p>}
      {report && (
        <p role="status" className="select-text break-all rounded-lg bg-[var(--surface-selected)] p-3">
          上次导出完成，共写入 {report.exported_count} 条消息
          <span className="mt-1 block font-mono-code">{maskPath(report.out_path, demoMode)}</span>
        </p>
      )}
      <div className="flex justify-end">
        <Button variant="primary" disabled={!!busy || !directory.trim() || invalidDates} onClick={runExport}>
          <Download size={15} />{busy === 'exporting' ? '正在导出…' : '导出 ' + format.toUpperCase()}
        </Button>
      </div>
    </div>
  );
}
