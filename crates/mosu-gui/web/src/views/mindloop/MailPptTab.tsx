import { useEffect, useState } from 'react';
import { ExternalLink, Mail, Presentation, Send, Sparkles } from 'lucide-react';
import { Button, Card, Input, PillBadge, SubTabs, Textarea } from '@/components/ui';
import {
  mindloopApi,
  type DeliverablePptItem,
  type MailListItem,
} from '@/lib/mindloop';

export function MailPptTab({
  onOpenLightbox,
  onToast,
}: {
  onOpenLightbox: (url: string, title?: string, meta?: string) => void;
  onToast: (msg: string) => void;
}) {
  const [mailMode, setMailMode] = useState<'important' | 'all' | 'unseen'>('important');
  const [mails, setMails] = useState<MailListItem[]>([]);
  const [mailError, setMailError] = useState('');
  const [selectedMail, setSelectedMail] = useState<{
    subject?: string;
    sender?: string;
    date?: string;
    body?: string;
  } | null>(null);
  const [sendTo, setSendTo] = useState('');
  const [sendSubject, setSendSubject] = useState('');
  const [sendBody, setSendBody] = useState('');
  const [sendAttachment, setSendAttachment] = useState('');

  const [ppts, setPpts] = useState<DeliverablePptItem[]>([]);
  const [previewUrls, setPreviewUrls] = useState<Record<string, string>>({});
  const [topic, setTopic] = useState('');
  const [theme, setTheme] = useState<'eco' | 'tech' | 'business'>('eco');
  const [busy, setBusy] = useState(false);

  async function loadMails(mode = mailMode) {
    setMailError('');
    try {
      const res = await mindloopApi.listMail(mode, 15);
      if (!res.ok) {
        setMailError(res.error || '邮箱读取失败');
        setMails([]);
      } else {
        setMails(res.items ?? res.messages ?? []);
      }
    } catch (e) {
      setMailError(String(e));
    }
  }

  async function loadPpts() {
    try {
      const res = await mindloopApi.listPpts();
      setPpts(res.items ?? []);
      const urlsToLoad = (res.items ?? [])
        .flatMap((item) => item.previews.slice(0, 2))
        .slice(0, 8);
      for (const rel of urlsToLoad) {
        if (previewUrls[rel]) continue;
        try {
          const dataUrl = await mindloopApi.deliverableDataUrl(rel);
          setPreviewUrls((prev) => ({ ...prev, [rel]: dataUrl }));
        } catch {
          // Ignore single slide fetch failures
        }
      }
    } catch (e) {
      onToast(`读取 PPT 列表失败：${String(e)}`);
    }
  }

  useEffect(() => {
    void loadMails(mailMode);
  }, [mailMode]);

  useEffect(() => {
    void loadPpts();
  }, []);

  async function handleReadMail(uid: string) {
    try {
      const res = await mindloopApi.readMail(uid);
      if (!res.ok || !res.message) {
        onToast(res.error || '无法读取正文');
        return;
      }
      setSelectedMail({
        subject: res.message.subject,
        sender: res.message.sender || res.message.from,
        date: res.message.date,
        body: res.message.body || res.message.text || '',
      });
    } catch (e) {
      onToast(String(e));
    }
  }

  async function handleTidy() {
    setBusy(true);
    try {
      const res = await mindloopApi.tidyMail(60);
      onToast(`已完成保洁归档：扫描 ${res.scanned ?? 0} 封，归档 ${res.archived ?? 0} 封`);
      await loadMails(mailMode);
    } catch (e) {
      onToast(String(e));
    } finally {
      setBusy(false);
    }
  }

  async function handleSendMail() {
    if (!sendTo.trim() || !sendSubject.trim()) return;
    setBusy(true);
    try {
      await mindloopApi.sendMail({
        to: sendTo.trim(),
        subject: sendSubject.trim(),
        body: sendBody,
        attachments: sendAttachment ? [sendAttachment] : undefined,
      });
      setSendSubject('');
      setSendBody('');
      onToast('邮件已发送');
    } catch (e) {
      onToast(String(e));
    } finally {
      setBusy(false);
    }
  }

  async function handleBuildPpt() {
    if (!topic.trim()) return;
    setBusy(true);
    try {
      const res = await mindloopApi.buildPpt({
        topic: topic.trim(),
        theme,
        use_llm: true,
        render_preview: true,
      });
      setTopic('');
      onToast(`已生成可编辑 PPT：${res.ppt.name}`);
      await loadPpts();
    } catch (e) {
      onToast(String(e));
    } finally {
      setBusy(false);
    }
  }

  return (
    <div className="grid grid-cols-1 gap-4 xl:grid-cols-12">
      {/* Left: QQ Mail */}
      <div className="flex flex-col gap-4 xl:col-span-6">
        <Card className="p-5">
          <div className="mb-3 flex flex-wrap items-center justify-between gap-2">
            <div className="flex items-center gap-2">
              <Mail className="h-4 w-4 text-[var(--accent-primary)]" />
              <h3 className="font-serif-cjk text-base font-semibold text-[var(--text-primary)]">
                QQ 邮箱
              </h3>
            </div>
            <div className="flex items-center gap-2">
              <SubTabs
                value={mailMode}
                onChange={setMailMode}
                tabs={[
                  { id: 'important', label: '重要' },
                  { id: 'unseen', label: '未读' },
                  { id: 'all', label: '全部' },
                ]}
              />
              <Button variant="secondary" size="xs" disabled={busy} onClick={() => void handleTidy()}>
                一键保洁
              </Button>
            </div>
          </div>

          {mailError && (
            <p className="mb-2 text-xs text-[var(--status-err)]">{mailError}</p>
          )}

          <div className="flex max-h-64 flex-col gap-2 overflow-y-auto pr-1">
            {mails.length === 0 ? (
              <p className="text-xs text-[var(--text-muted)]">当前筛选下暂无邮件。</p>
            ) : (
              mails.map((m) => (
                <button
                  key={m.uid}
                  type="button"
                  onClick={() => void handleReadMail(m.uid)}
                  className="flex flex-col items-start rounded-lg border border-[var(--divider-subtle)] bg-[var(--bg-input)] px-3 py-2 text-left transition-colors hover:bg-[var(--surface-hover)] cursor-pointer"
                >
                  <div className="flex w-full items-center justify-between gap-2">
                    <span className="truncate text-[13px] font-medium text-[var(--text-primary)]">
                      {m.subject || '(无主题)'}
                    </span>
                    {m.unseen && <PillBadge tone="seal">未读</PillBadge>}
                  </div>
                  <div className="mt-0.5 text-xs text-[var(--text-muted)]">
                    {m.sender || m.from || '未知发件人'} · {m.date || ''}
                  </div>
                </button>
              ))
            )}
          </div>

          {selectedMail && (
            <div className="mt-3 rounded-lg border border-[var(--divider)] bg-[var(--bg-card-elevated)] p-3 text-xs">
              <div className="font-medium text-[var(--text-primary)]">{selectedMail.subject}</div>
              <div className="mt-0.5 text-[var(--text-muted)]">
                {selectedMail.sender} · {selectedMail.date}
              </div>
              <pre className="mt-2 max-h-40 overflow-y-auto whitespace-pre-wrap font-sans text-[var(--text-secondary)]">
                {selectedMail.body}
              </pre>
            </div>
          )}
        </Card>

        <Card className="p-5">
          <h3 className="mb-3 font-serif-cjk text-base font-semibold text-[var(--text-primary)]">
            发信（可选挂载 .pptx 附件）
          </h3>
          <div className="flex flex-col gap-2">
            <Input
              value={sendTo}
              onChange={(e) => setSendTo(e.target.value)}
              placeholder="收件人邮箱"
            />
            <Input
              value={sendSubject}
              onChange={(e) => setSendSubject(e.target.value)}
              placeholder="邮件主题"
            />
            <select
              aria-label="选择附件 PPT"
              value={sendAttachment}
              onChange={(e) => setSendAttachment(e.target.value)}
              className="h-8 rounded-lg border border-[var(--divider)] bg-[var(--bg-input)] px-2.5 text-xs text-[var(--text-primary)] focus:border-[var(--accent-primary)] focus:outline-none"
            >
              <option value="">不附加 PPT</option>
              {ppts.map((p) => (
                <option key={p.name} value={p.name}>
                  {p.name} ({p.size_kb} KB)
                </option>
              ))}
            </select>
            <Textarea
              rows={3}
              value={sendBody}
              onChange={(e) => setSendBody(e.target.value)}
              placeholder="正文内容…"
            />
            <div className="flex justify-end">
              <Button variant="secondary" size="sm" disabled={busy || !sendTo.trim() || !sendSubject.trim()} onClick={() => void handleSendMail()}>
                <Send className="h-3.5 w-3.5" />
                发送邮件
              </Button>
            </div>
          </div>
        </Card>
      </div>

      {/* Right: PPT Forge */}
      <div className="flex flex-col gap-4 xl:col-span-6">
        <Card className="p-5">
          <div className="mb-3 flex items-center gap-2">
            <Presentation className="h-4 w-4 text-[var(--accent-primary)]" />
            <h3 className="font-serif-cjk text-base font-semibold text-[var(--text-primary)]">
              原生可编辑 PPT 工坊
            </h3>
          </div>
          <div className="flex flex-col gap-2">
            <Input
              value={topic}
              onChange={(e) => setTopic(e.target.value)}
              placeholder="输入汇报 / 方案主题…"
            />
            <div className="flex flex-wrap items-center justify-between gap-2">
              <SubTabs
                value={theme}
                onChange={setTheme}
                tabs={[
                  { id: 'eco', label: '生态绿' },
                  { id: 'tech', label: '科技青' },
                  { id: 'business', label: '商务灰' },
                ]}
              />
              <Button variant="primary" size="sm" disabled={busy || !topic.trim()} onClick={() => void handleBuildPpt()}>
                <Sparkles className="h-3.5 w-3.5" />
                生成 PPT
              </Button>
            </div>
          </div>
        </Card>

        <Card className="p-5">
          <h3 className="mb-3 font-serif-cjk text-base font-semibold text-[var(--text-primary)]">
            已生成交付物与预览
          </h3>
          <div className="flex max-h-96 flex-col gap-3 overflow-y-auto pr-1">
            {ppts.length === 0 ? (
              <p className="text-xs text-[var(--text-muted)]">暂无可编辑 PPT 交付物。</p>
            ) : (
              ppts.map((p) => (
                <div
                  key={p.name}
                  className="rounded-lg border border-[var(--divider-subtle)] bg-[var(--bg-input)] p-3"
                >
                  <div className="flex items-center justify-between gap-2">
                    <div className="min-w-0">
                      <div className="truncate text-[13px] font-medium text-[var(--text-primary)]">
                        {p.name}
                      </div>
                      <div className="text-xs text-[var(--text-muted)] tabular-nums-strict">
                        {p.size_kb} KB · {p.updated_at}
                      </div>
                    </div>
                    <Button
                      variant="secondary"
                      size="xs"
                      onClick={() => void mindloopApi.openDeliverable(p.download_url).catch((e) => onToast(String(e)))}
                    >
                      <ExternalLink className="h-3.5 w-3.5" />
                      打开
                    </Button>
                  </div>
                  {p.previews.length > 0 && (
                    <div className="mt-2 grid grid-cols-2 gap-2">
                      {p.previews.slice(0, 2).map((rel, idx) => {
                        const dataUrl = previewUrls[rel];
                        return dataUrl ? (
                          <button
                            key={rel}
                            type="button"
                            onClick={() => onOpenLightbox(dataUrl, `${p.name} · 第 ${idx + 1} 页`, `${p.size_kb} KB`)}
                            className="overflow-hidden rounded-md border border-[var(--divider)] cursor-pointer hover:opacity-90"
                          >
                            <img src={dataUrl} alt={`${p.name} 预览 ${idx + 1}`} className="w-full object-cover" />
                          </button>
                        ) : (
                          <div
                            key={rel}
                            className="flex h-20 items-center justify-center rounded-md border border-[var(--divider-subtle)] bg-[var(--bg-card-elevated)] text-xs text-[var(--text-muted)]"
                          >
                            加载预览…
                          </div>
                        );
                      })}
                    </div>
                  )}
                </div>
              ))
            )}
          </div>
        </Card>
      </div>
    </div>
  );
}
