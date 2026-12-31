import { sourceFields, sourcePatch, type SourceAction } from '@/lib/sourceSettings';
import { useCallback, useEffect, useState } from 'react';
import {
  AlertCircle,
  ArrowUpRight,
  CheckCircle2,
  Clock,
  Copy,
  Database,
  Download,
  ExternalLink,
  FolderArchive,
  FolderOpen,
  Play,
  RefreshCw,
  Save,
  Search,
  Sparkles,
  Terminal,
  Trash2,
} from 'lucide-react';
import type {
  AttachmentCategory,
  AttachmentDirection,
  AttachmentEntry,
  AttachmentManifest,
  AttachmentStatus,
  CacheStorageStats,
  DiagnosticReport,
  GuiConfig,
  McpInfoPayload,
  NotebookLoadResult,
  Session,
  SourceFreshness,
  SourceKind,
  SqlQueryResult,
} from '@/types/mosu';
import { api, pickDirectory, pickFile } from '@/lib/ipc';
import {
  formatBytes,
  formatCount,
  formatDateTime,
  parseDateEndMs,
  parseDateStartMs,
} from '@/lib/format';
import { maskContent, maskName, maskPath } from '@/lib/demo';
import {
  Button,
  Card,
  Input,
  PillBadge,
  SessionCombobox,
  SourceBadge,
  SubTabs,
} from '@/components/ui';
import { AttachmentCopyDialog } from '@/components/AttachmentCopyDialog';

export function DataView({
  initialSubTab = 'sync',
  initialExportSession,
  freshness,
  sessions,
  config,
  notebook,
  demoMode,
  defaultExportDir,
  onReloadSnapshot,
  onConfigUpdated,
  onNotebookUpdated,
  onJumpToMessage,
  onUseTemplateInAgent,
  onToast,
}: {
  initialSubTab?: 'sync' | 'attachments' | 'export' | 'mcp';
  initialExportSession?: { source: SourceKind; id: string; title: string } | null;
  freshness: SourceFreshness[];
  sessions: Session[];
  config: GuiConfig;
  notebook: NotebookLoadResult;
  demoMode: boolean;
  defaultExportDir: string;
  onReloadSnapshot: () => Promise<void>;
  onConfigUpdated: (cfg: GuiConfig) => void;
  onNotebookUpdated: (nb: NotebookLoadResult) => void;
  onJumpToMessage: (source: SourceKind, sessionId: string, messageId: string) => void;
  onUseTemplateInAgent: (name: string, body: string) => void;
  onToast: (msg: string) => void;
}) {
  const [subTab, setSubTab] = useState<'sync' | 'attachments' | 'export' | 'mcp'>(initialSubTab);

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
            { id: 'sync', label: '数据同步' },
            { id: 'attachments', label: '附件整理' },
            { id: 'export', label: '导出与查询' },
            {
              id: 'mcp',
              label: 'MCP 与模板',
              badge: Object.keys(notebook.book.skills).length || undefined,
            },
          ]}
        />
      </div>

      <div className="flex-1 overflow-y-auto px-6 py-5">
        {subTab === 'sync' && (
          <SyncSubView
            freshness={freshness}
            config={config}
            demoMode={demoMode}
            onReloadSnapshot={onReloadSnapshot}
            onConfigUpdated={onConfigUpdated}
            onToast={onToast}
          />
        )}
        {subTab === 'attachments' && (
          <AttachmentsSubView
            sessions={sessions}
            demoMode={demoMode}
            defaultExportDir={defaultExportDir}
            onJumpToMessage={onJumpToMessage}
            onToast={onToast}
          />
        )}
        {subTab === 'export' && (
          <ExportAndSqlSubView
            sessions={sessions}
            initialSession={initialExportSession}
            demoMode={demoMode}
            defaultExportDir={defaultExportDir}
            onToast={onToast}
          />
        )}
        {subTab === 'mcp' && (
          <McpAndTemplatesSubView
            notebook={notebook}
            onNotebookUpdated={onNotebookUpdated}
            onUseTemplateInAgent={onUseTemplateInAgent}
            onToast={onToast}
          />
        )}
      </div>
    </div>
  );
}

function SyncSubView({
  freshness,
  config,
  demoMode,
  onReloadSnapshot,
  onConfigUpdated,
  onToast,
}: {
  freshness: SourceFreshness[];
  config: GuiConfig;
  demoMode: boolean;
  onReloadSnapshot: () => Promise<void>;
  onConfigUpdated: (cfg: GuiConfig) => void;
  onToast: (msg: string) => void;
}) {
  const [base, setBase] = useState(() => sourceFields(config));
  const [sourceWarning, warn] = useState('');
  const [wxDir, setWxDir] = useState(config.db_path || '');
  const [wxKey, setWxKey] = useState(config.key_hex || config.passphrase || '');
  const [wxImgKey, setWxImgKey] = useState(config.img_key_hex || '');
  const [qqPath, setQqPath] = useState(config.qqnt_db_path || '');
  const [qqKey, setQqKey] = useState(config.qqnt_key || '');
  const [qqInspect, setQqInspect] = useState<string | null>(null);
  const [busy, setBusy] = useState<'wx' | 'qq' | 'rebuild' | null>(null);
  const [diag, setDiag] = useState<DiagnosticReport | null>(null);
  const [runningDiag, setRunningDiag] = useState(false);
  const [cacheStats, setCacheStats] = useState<CacheStorageStats | null>(null);
  const [cleaningCache, setCleaningCache] = useState(false);

  const loadCacheStats = useCallback(() => {
    api
      .getCacheStorageStats()
      .then((st) => setCacheStats(st))
      .catch(() => {});
  }, []);

  useEffect(() => {
    loadCacheStats();
  }, [loadCacheStats]);

  async function restorePaths() {
    try {
      const current = await api.getConfig();
      setBase(sourceFields(current));
      setWxDir(current.db_path || '');
      setWxKey(current.key_hex || current.passphrase || '');
      setWxImgKey(current.img_key_hex || '');
      setQqPath(current.qqnt_db_path || '');
      setQqKey(current.qqnt_key || '');
      setQqInspect(null);
      onConfigUpdated(current);
      warn('');
    } catch (e) {
      warn(String(e));
    }
  }
  const persistPaths = async (action: SourceAction) => {
    try {
      const fresh = await api.getConfig();
      const patch = sourcePatch(action, base, fresh, {
        db_path: wxDir,
        key_hex: wxKey,
        img_key_hex: wxImgKey,
        qqnt_db_path: qqPath,
        qqnt_key: qqKey,
      });
      await api.saveConfig({ ...fresh, ...patch }, fresh);
      setBase((prev) => ({ ...prev, ...patch }));
      onConfigUpdated(await api.getConfig());
      warn('');
    } catch (e) {
      warn(String(e));
      throw e;
    }
  };

  return (
    <div className="sync-workspace mx-auto max-w-5xl space-y-5">
      {/* Per-platform freshness cards */}
      <div className="sync-summary grid grid-cols-1 gap-4 md:grid-cols-2">
        {freshness.map((f) => (
          <Card key={f.source} className="p-4 space-y-2.5">
            <div className="flex items-center justify-between">
              <div className="flex items-center gap-2">
                <SourceBadge source={f.source} />
                <span className="text-sm font-semibold">
                  {f.source === 'wechat' ? '微信消息' : 'QQ 消息'}
                </span>
              </div>
              <PillBadge
                tone={
                  f.last_status === 'ok'
                    ? 'ok'
                    : f.last_status === 'failed'
                      ? 'err'
                      : f.last_status === 'demo'
                        ? 'warn'
                        : 'neutral'
                }
              >
                {f.last_status === 'ok' ? (
                  <CheckCircle2 className="h-3 w-3" />
                ) : f.last_status === 'failed' ? (
                  <AlertCircle className="h-3 w-3" />
                ) : (
                  <Clock className="h-3 w-3" />
                )}
                {f.last_status === 'ok'
                  ? '同步成功'
                  : f.last_status === 'failed'
                    ? '最近失败'
                    : f.last_status === 'demo'
                      ? '演示数据'
                      : f.last_status === 'never'
                        ? '未同步'
                        : '已存在旧索引'}
              </PillBadge>
            </div>
            <div className="grid grid-cols-2 gap-2 text-xs">
              <div className="rounded-lg bg-[var(--bg-card-elevated)] p-2.5">
                <div className="text-[var(--text-muted)]">最后成功同步</div>
                <div className="font-mono-code mt-0.5 font-medium">
                  {f.last_success_at_ms ? formatDateTime(f.last_success_at_ms) : '—'}
                </div>
              </div>
              <div className="rounded-lg bg-[var(--bg-card-elevated)] p-2.5">
                <div className="text-[var(--text-muted)]">最新消息时间</div>
                <div className="font-mono-code mt-0.5 font-medium">
                  {f.newest_message_ts_ms ? formatDateTime(f.newest_message_ts_ms) : '—'}
                </div>
              </div>
            </div>
            <div className="text-[11px] text-[var(--text-muted)]">
              消息 {formatCount(f.message_count)} 条 · 会话 {formatCount(f.session_count)} 个
              {f.last_messages_synced > 0 &&
                ` · 上次写入 ${formatCount(f.last_messages_synced)} 条`}
            </div>
            {f.last_error && (
              <div className="rounded-lg bg-[var(--status-err)]/10 px-2.5 py-1.5 text-xs text-[var(--status-err)]">
                {demoMode ? '上次同步失败，关闭脱敏后可查看原因。' : f.last_error}
              </div>
            )}
          </Card>
        ))}
      </div>

      {/* Scan helper */}
      <div className="flex flex-wrap items-center justify-between gap-2">
        <p className="text-xs text-[var(--text-muted)]">同步会读取所选数据源，并更新本地索引。</p>
        <div className="flex gap-2">
          <Button
            variant="secondary"
            size="xs"
            onClick={async () => {
              try {
                const scan = await api.scanLocalSources();
                if (scan.wechat_dirs[0] && !wxDir) setWxDir(scan.wechat_dirs[0]);
                if (scan.qqnt_dbs[0] && !qqPath) setQqPath(scan.qqnt_dbs[0]);
                onToast(
                  `扫描完成：发现 ${scan.wechat_dirs.length} 个微信目录、${scan.qqnt_dbs.length} 个 QQ NT 库`
                );
              } catch (e) {
                onToast(String(e));
              }
            }}
            disabled={demoMode}
          >
            <Search className="h-3.5 w-3.5" />
            查找本机数据源
          </Button>
          <Button variant="secondary" size="xs" onClick={() => void onReloadSnapshot()}>
            <RefreshCw className="h-3.5 w-3.5" />
            重新加载索引
          </Button>
        </div>
      </div>

      {sourceWarning && !demoMode && (
        <div className="flex flex-wrap items-center gap-3" role="alert">
          <span className="text-[var(--status-err)]">{sourceWarning}</span>
          <Button disabled={!!busy} onClick={() => void restorePaths()}>
            放弃两端修改并载入最新配置
          </Button>
        </div>
      )}
      {/* WeChat & QQ Forms */}
      <div className="grid grid-cols-1 gap-4 lg:grid-cols-2">
        <Card className="space-y-3 p-5">
          <div className="flex items-center gap-2">
            <SourceBadge source="wechat" />
            <h3 className="font-serif-cjk text-base font-semibold">连接微信</h3>
          </div>
          <div className="space-y-2 text-xs">
            <label className="block font-medium text-[var(--text-secondary)]">数据目录</label>
            <div className="flex gap-2">
              <Input
                value={demoMode ? maskPath(wxDir, true) : wxDir}
                disabled={demoMode}
                onChange={(e) => setWxDir(e.target.value)}
                placeholder="指向 wxid_xxx 或 db_storage 目录"
                className="font-mono-code text-xs"
              />
              <Button
                variant="secondary"
                size="xs"
                disabled={demoMode}
                onClick={async () => {
                  const p = await pickDirectory('选择微信数据目录');
                  if (p) setWxDir(p);
                }}
              >
                <FolderOpen className="h-3.5 w-3.5" />
              </Button>
            </div>
            <label className="block font-medium text-[var(--text-secondary)]">
              数据库密钥 (Hex / Passphrase，明文库可留空)
            </label>
            <Input
              type="password"
              value={wxKey}
              disabled={demoMode}
              onChange={(e) => setWxKey(e.target.value)}
              placeholder="64 位 hex 或留空"
            />
            <label className="block font-medium text-[var(--text-secondary)]">
              图片 AES 密钥 (可选，用于 V2 .dat 图片解密)
            </label>
            <Input
              type="password"
              value={wxImgKey}
              disabled={demoMode}
              onChange={(e) => setWxImgKey(e.target.value)}
              placeholder="32 位 hex（可选）"
            />
          </div>
          <Button
            variant="primary"
            size="sm"
            disabled={busy !== null || demoMode}
            onClick={async () => {
              setBusy('wx');
              try {
                await persistPaths('wx');
                const res = await api.syncWechatSource(wxDir, wxKey, wxImgKey);
                await onReloadSnapshot();
                onToast(`微信同步完成：写入 ${formatCount(res.stats.messages_upserted)} 条消息`);
              } catch (e) {
                await onReloadSnapshot();
                onToast(String(e));
              } finally {
                setBusy(null);
              }
            }}
          >
            <Database className="h-3.5 w-3.5" />
            {busy === 'wx' ? '正在增量同步微信…' : '增量同步微信'}
          </Button>
        </Card>

        <Card className="space-y-3 p-5">
          <div className="flex items-center gap-2">
            <SourceBadge source="qqnt" />
            <h3 className="font-serif-cjk text-base font-semibold">连接 QQ</h3>
          </div>
          <div className="space-y-2 text-xs">
            <label className="block font-medium text-[var(--text-secondary)]">
              nt_msg.db 文件路径
            </label>
            <div className="flex gap-2">
              <Input
                value={demoMode ? maskPath(qqPath, true) : qqPath}
                disabled={demoMode}
                onChange={(e) => setQqPath(e.target.value)}
                placeholder="指向 nt_msg.db 文件"
                className="font-mono-code text-xs"
              />
              <Button
                variant="secondary"
                size="xs"
                disabled={demoMode}
                onClick={async () => {
                  const p = await pickFile('选择 QQ NT nt_msg.db');
                  if (p) setQqPath(p);
                }}
              >
                <FolderOpen className="h-3.5 w-3.5" />
              </Button>
            </div>
            <label className="block font-medium text-[var(--text-secondary)]">
              QQ NT 解密密钥 (明文库可留空)
            </label>
            <Input
              type="password"
              value={qqKey}
              disabled={demoMode}
              onChange={(e) => setQqKey(e.target.value)}
              placeholder="明文口令或 64 位 hex"
            />
          </div>
          {qqInspect && (
            <div className="rounded-lg bg-[var(--bg-card-elevated)] p-2.5 font-mono-code text-[11px] text-[var(--text-secondary)]">
              {qqInspect}
            </div>
          )}
          <div className="flex gap-2">
            <Button
              variant="secondary"
              size="sm"
              disabled={busy !== null || demoMode}
              onClick={async () => {
                try {
                  setQqInspect(await api.inspectQqntDb(qqPath, qqKey));
                } catch (e) {
                  setQqInspect(String(e));
                }
              }}
            >
              检测库头与密钥
            </Button>
            <Button
              variant="primary"
              size="sm"
              disabled={busy !== null || demoMode}
              onClick={async () => {
                setBusy('qq');
                try {
                  await persistPaths('qq');
                  const res = await api.syncQqntSource(qqPath, qqKey);
                  await onReloadSnapshot();
                  onToast(
                    `QQ NT 同步完成：写入 ${formatCount(res.stats.messages_upserted)} 条消息`
                  );
                } catch (e) {
                  await onReloadSnapshot();
                  onToast(String(e));
                } finally {
                  setBusy(null);
                }
              }}
            >
              <Database className="h-3.5 w-3.5" />
              {busy === 'qq' ? '正在增量同步 QQ NT…' : '增量同步 QQ NT'}
            </Button>
          </div>
        </Card>
      </div>

      {/* Full Safe Rebuild */}
      <Card className="flex flex-wrap items-center justify-between gap-3 p-4">
        <div>
          <div className="text-sm font-medium text-[var(--text-primary)]">
            全量校验重建索引（创建临时库 → 校验 → 备份旧库 `index.db.bak` → 替换）
          </div>
          <div className="mt-0.5 text-xs text-[var(--text-muted)]">
            补录较早历史消息或修复旧解析结果时使用；重建前请确认上方已配置齐所有需要保留的平台。
          </div>
        </div>
        <Button
          variant="secondary"
          size="sm"
          disabled={busy !== null || demoMode}
          onClick={async () => {
            setBusy('rebuild');
            try {
              await persistPaths('rebuild');
              const rep = await api.rebuildIndex(wxDir, wxKey, wxImgKey, qqPath, qqKey);
              await onReloadSnapshot();
              loadCacheStats();
              onToast(
                `全量重建完成：${formatCount(rep.messages)} 条消息、${formatCount(
                  rep.sessions
                )} 个会话`
              );
            } catch (e) {
              onToast(String(e));
            } finally {
              setBusy(null);
            }
          }}
        >
          {busy === 'rebuild' ? '正在安全重建…' : '执行安全全量重建'}
        </Button>
      </Card>

      {/* One-Click Full-Pipeline Health Diagnostics */}
      <Card className="p-4 space-y-3">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <div>
            <div className="text-sm font-semibold text-[var(--text-primary)]">
              一键全链路环境与数据源体检
            </div>
            <div className="mt-0.5 text-xs text-[var(--text-muted)]">
              只读核验本地索引、微信 WAL 密钥、图片 V2 密钥、QQ NT 增量基座、朋友圈永久库与 AI
              网关连通性。
            </div>
          </div>
          <Button
            variant="primary"
            size="sm"
            disabled={runningDiag}
            onClick={async () => {
              setRunningDiag(true);
              try {
                const rep = await api.runSystemDiagnostics();
                setDiag(rep);
                onToast(
                  `体检完成：${rep.ok_count} 项正常 · ${rep.warn_count} 项提醒 · ${rep.err_count} 项异常`
                );
              } catch (e) {
                onToast(`体检失败：${String(e)}`);
              } finally {
                setRunningDiag(false);
              }
            }}
          >
            <RefreshCw className={`h-3.5 w-3.5 ${runningDiag ? 'animate-spin' : ''}`} />
            {runningDiag ? '正在逐项检测…' : '运行一键体检'}
          </Button>
        </div>

        {diag && (
          <div className="space-y-2 border-t border-[var(--divider)] pt-3">
            <div className="flex flex-wrap items-center gap-2 text-xs">
              <PillBadge tone="ok">正常 {diag.ok_count}</PillBadge>
              {diag.warn_count > 0 && <PillBadge tone="warn">提醒 {diag.warn_count}</PillBadge>}
              {diag.err_count > 0 && <PillBadge tone="err">异常 {diag.err_count}</PillBadge>}
              <span className="ml-auto font-mono-code text-[11px] text-[var(--text-muted)]">
                检测于 {formatDateTime(diag.checked_at_ms)}
              </span>
            </div>
            <div className="grid grid-cols-1 gap-2 md:grid-cols-2">
              {diag.items.map((item) => (
                <div
                  key={item.id}
                  className="rounded-xl border border-[var(--divider)] bg-[var(--bg-card-elevated)]/55 p-3 text-xs space-y-1"
                >
                  <div className="flex items-center justify-between gap-2">
                    <span className="font-medium text-[var(--text-primary)]">{item.title}</span>
                    <PillBadge
                      tone={item.status === 'ok' ? 'ok' : item.status === 'err' ? 'err' : 'warn'}
                    >
                      {item.status === 'ok' ? '正常' : item.status === 'err' ? '异常' : '待完善'}
                    </PillBadge>
                  </div>
                  <div className="text-[var(--text-secondary)]">{item.detail}</div>
                  {item.action_hint && (
                    <div className="text-[11px] text-[var(--accent-primary)]">
                      建议：{item.action_hint}
                    </div>
                  )}
                </div>
              ))}
            </div>
          </div>
        )}
      </Card>

      {/* Local Cache Storage Visibility & Safe Cleanup */}
      <Card className="p-4 space-y-3">
        <div className="flex flex-wrap items-center justify-between gap-2">
          <div>
            <div className="text-sm font-semibold text-[var(--text-primary)]">
              本地缓存与媒体空间管理
            </div>
            <div className="mt-0.5 text-xs text-[var(--text-muted)]">
              {cacheStats
                ? `合计占用 ${formatBytes(cacheStats.total_bytes)} · 其中可安全清理的过期/重建缓存 ${formatBytes(cacheStats.cleanable_bytes)}（绝不删除本地索引与朋友圈永久库）`
                : '正在统计本地缓存占用…'}
            </div>
          </div>
          <div className="flex items-center gap-2">
            <Button variant="ghost" size="xs" onClick={loadCacheStats}>
              <RefreshCw className="h-3.5 w-3.5" />
              刷新
            </Button>
            <Button
              variant="secondary"
              size="sm"
              disabled={cleaningCache}
              onClick={async () => {
                setCleaningCache(true);
                try {
                  const rep = await api.cleanupStaleCaches(false);
                  loadCacheStats();
                  onToast(rep.summary);
                } catch (e) {
                  onToast(`清理失败：${String(e)}`);
                } finally {
                  setCleaningCache(false);
                }
              }}
            >
              <Trash2 className="h-3.5 w-3.5" />
              {cleaningCache ? '清理中…' : '清理过期快照与临时文件'}
            </Button>
          </div>
        </div>
        {cacheStats && (
          <div className="grid grid-cols-1 gap-2 md:grid-cols-2">
            {cacheStats.buckets.map((b) => (
              <div
                key={b.id}
                className="rounded-xl border border-[var(--divider)] bg-[var(--bg-card-elevated)]/45 p-3 text-xs space-y-1"
              >
                <div className="flex items-center justify-between gap-2">
                  <span className="font-medium text-[var(--text-primary)]">{b.label}</span>
                  <span className="font-mono-code font-semibold text-[var(--text-primary)]">
                    {formatBytes(b.bytes)}
                  </span>
                </div>
                <div className="flex items-center justify-between text-[11px] text-[var(--text-muted)]">
                  <span className="truncate max-w-[230px]" title={b.path}>
                    {b.path}
                  </span>
                  <span className="shrink-0">{b.file_count} 个文件</span>
                </div>
                <div className="text-[11px] text-[var(--text-muted)]">{b.description}</div>
              </div>
            ))}
          </div>
        )}
      </Card>
    </div>
  );
}

function AttachmentsSubView({
  sessions,
  demoMode,
  defaultExportDir,
  onJumpToMessage,
  onToast,
}: {
  sessions: Session[];
  demoMode: boolean;
  defaultExportDir: string;
  onJumpToMessage: (source: SourceKind, sessionId: string, messageId: string) => void;
  onToast: (msg: string) => void;
}) {
  const [source, setSource] = useState<SourceKind | null>(null);
  const [session, setSession] = useState<{ source: SourceKind; id: string } | null>(null);
  const [direction, setDirection] = useState<AttachmentDirection>('all');
  const [category, setCategory] = useState<AttachmentCategory | 'all'>('all');
  const [statusFilter, setStatusFilter] = useState<AttachmentStatus | 'all'>('all');
  const [startDate, setStartDate] = useState('');
  const [endDate, setEndDate] = useState('');
  const [keyword, setKeyword] = useState('');

  const [manifest, setManifest] = useState<AttachmentManifest | null>(null);
  const [loading, setLoading] = useState(false);
  const [selectedIds, setSelectedIds] = useState<Set<string>>(new Set());
  const [copyOpen, setCopyOpen] = useState(false);

  const runQuery = useCallback(async () => {
    setLoading(true);
    try {
      const res = await api.queryAttachments(sessions, {
        source: session ? session.source : source,
        session_id: session ? session.id : null,
        start_ts_ms: parseDateStartMs(startDate),
        end_ts_ms: parseDateEndMs(endDate),
        direction,
        category: category === 'all' ? null : category,
        status: statusFilter === 'all' ? null : statusFilter,
        keyword: keyword.trim() || null,
        limit: 400,
      });
      setManifest(res);
      setSelectedIds(
        new Set(res.items.filter((i) => i.status === 'verified').map((i) => i.entry_id))
      );
    } catch (e) {
      onToast(String(e));
    } finally {
      setLoading(false);
    }
  }, [
    sessions,
    source,
    session,
    startDate,
    endDate,
    direction,
    category,
    statusFilter,
    keyword,
    onToast,
  ]);

  useEffect(() => {
    void runQuery();
  }, [runQuery]);

  const selectedEntries: AttachmentEntry[] =
    manifest?.items.filter((i) => selectedIds.has(i.entry_id)) ?? [];

  return (
    <div className="mx-auto max-w-6xl space-y-4">
      <Card className="space-y-3 p-4">
        <div className="flex flex-wrap items-center gap-2">
          <select
            value={source ?? 'all'}
            onChange={(e) => {
              const v = e.target.value === 'all' ? null : (e.target.value as SourceKind);
              setSource(v);
              if (v && session && session.source !== v) setSession(null);
            }}
            className="h-8 rounded-lg border border-[var(--divider)] bg-[var(--bg-input)] px-2 text-xs"
          >
            <option value="all">全部平台</option>
            <option value="wechat">微信 WeChat</option>
            <option value="qqnt">QQ NT</option>
          </select>
          <SessionCombobox
            sessions={sessions}
            value={session}
            onChange={(next) => {
              setSession(next);
              if (next) setSource(next.source);
            }}
            demoMode={demoMode}
            sourceFilter={source}
          />
          <select
            value={direction}
            onChange={(e) => setDirection(e.target.value as AttachmentDirection)}
            className="h-8 rounded-lg border border-[var(--divider)] bg-[var(--bg-input)] px-2 text-xs"
          >
            <option value="all">全部方向</option>
            <option value="self_only">仅本人发出</option>
            <option value="other_only">仅对方发出</option>
          </select>
          <select
            value={category}
            onChange={(e) => setCategory(e.target.value as AttachmentCategory | 'all')}
            className="h-8 rounded-lg border border-[var(--divider)] bg-[var(--bg-input)] px-2 text-xs"
          >
            <option value="all">全部类型</option>
            <option value="file">文件 / 课件</option>
            <option value="image">图片</option>
            <option value="video">视频</option>
            <option value="link">链接</option>
          </select>
          <select
            value={statusFilter}
            onChange={(e) => setStatusFilter(e.target.value as AttachmentStatus | 'all')}
            className="h-8 rounded-lg border border-[var(--divider)] bg-[var(--bg-input)] px-2 text-xs"
          >
            <option value="all">全部状态</option>
            <option value="verified">已核对本地文件</option>
            <option value="pending_download">待下载</option>
            <option value="link">网页链接</option>
            <option value="uncertain">不确定 / 同名冲突</option>
          </select>
          <Input
            type="date"
            value={startDate}
            onChange={(e) => setStartDate(e.target.value)}
            className="w-[130px] text-xs"
          />
          <Input
            type="date"
            value={endDate}
            onChange={(e) => setEndDate(e.target.value)}
            className="w-[130px] text-xs"
          />
          <Input
            value={keyword}
            onChange={(e) => setKeyword(e.target.value)}
            placeholder="文件名或关键词…"
            className="w-44 text-xs"
          />
          <Button variant="secondary" size="sm" disabled={loading} onClick={() => void runQuery()}>
            <RefreshCw className="h-3.5 w-3.5" />
            刷新清单
          </Button>
        </div>

        {manifest && (
          <div className="flex flex-wrap items-center justify-between gap-2 border-t border-[var(--divider)] pt-3">
            <div className="flex flex-wrap items-center gap-2 text-xs">
              <PillBadge tone="neutral">总计 {manifest.summary.total}</PillBadge>
              <PillBadge tone="ok">已核对 {manifest.summary.verified}</PillBadge>
              <PillBadge tone="neutral">待下载 {manifest.summary.pending_download}</PillBadge>
              <PillBadge tone="qq">链接 {manifest.summary.links}</PillBadge>
              <PillBadge tone="warn">不确定 {manifest.summary.uncertain}</PillBadge>
            </div>
            <div className="flex items-center gap-2">
              <Button
                variant="ghost"
                size="xs"
                onClick={() =>
                  setSelectedIds(
                    new Set(
                      manifest.items.filter((i) => i.status === 'verified').map((i) => i.entry_id)
                    )
                  )
                }
              >
                全选已核对
              </Button>
              <Button
                variant="primary"
                size="sm"
                disabled={selectedEntries.length === 0 || demoMode}
                onClick={() => setCopyOpen(true)}
              >
                <FolderArchive className="h-3.5 w-3.5" />
                预览并整理复制 ({selectedEntries.length})
              </Button>
            </div>
          </div>
        )}
      </Card>

      <Card className="overflow-hidden">
        <div className="divide-y divide-[var(--divider)]">
          {loading && !manifest && (
            <div className="py-12 text-center text-xs text-[var(--text-muted)]">
              正在扫描并核对本地附件…
            </div>
          )}
          {manifest && manifest.items.length === 0 && (
            <div className="py-12 text-center text-xs text-[var(--text-muted)]">
              当前筛选范围内没有匹配的文件、图片、视频或链接
            </div>
          )}
          {manifest?.items.map((item) => {
            const checked = selectedIds.has(item.entry_id);
            return (
              <div
                key={item.entry_id}
                className="flex items-start gap-3 px-4 py-3 text-xs hover:bg-[var(--surface-hover)]/50"
              >
                <input
                  type="checkbox"
                  checked={checked}
                  onChange={() => {
                    setSelectedIds((prev) => {
                      const next = new Set(prev);
                      if (next.has(item.entry_id)) next.delete(item.entry_id);
                      else next.add(item.entry_id);
                      return next;
                    });
                  }}
                  className="mt-1 h-4 w-4 accent-[var(--accent-action)] cursor-pointer"
                />
                <div className="min-w-0 flex-1 space-y-1">
                  <div className="flex flex-wrap items-center gap-2">
                    <SourceBadge source={item.source} compact />
                    <span className="font-medium text-[var(--text-primary)]">
                      {maskContent(item.name, demoMode)}
                    </span>
                    <PillBadge
                      tone={
                        item.status === 'verified'
                          ? 'ok'
                          : item.status === 'link'
                            ? 'qq'
                            : item.status === 'uncertain'
                              ? 'warn'
                              : 'neutral'
                      }
                    >
                      {item.status === 'verified'
                        ? '已核对文件'
                        : item.status === 'link'
                          ? '链接'
                          : item.status === 'uncertain'
                            ? '不确定'
                            : '待下载'}
                    </PillBadge>
                    {item.size_bytes != null && (
                      <span className="font-mono-code text-[11px] text-[var(--text-muted)]">
                        {formatBytes(item.size_bytes)}
                      </span>
                    )}
                  </div>
                  <div className="flex flex-wrap items-center gap-2 text-[11px] text-[var(--text-muted)]">
                    <span>{maskName(item.session_title, demoMode)}</span>
                    <span>·</span>
                    <span>{item.is_self ? '我发出' : maskName(item.sender_name, demoMode)}</span>
                    <span>·</span>
                    <span className="font-mono-code">{formatDateTime(item.timestamp_ms)}</span>
                    {item.disambiguated_filename !== item.name && (
                      <span className="font-mono-code text-[var(--accent-primary)]">
                        → 消歧名：{item.disambiguated_filename}
                      </span>
                    )}
                  </div>
                  {item.status_reason && (
                    <div className="text-[11px] text-[var(--status-warn)]">
                      {item.status_reason}
                    </div>
                  )}
                </div>
                <div className="flex shrink-0 items-center gap-1.5">
                  {item.url && !demoMode && (
                    <a
                      href={item.url}
                      target="_blank"
                      rel="noreferrer"
                      className="inline-flex h-7 items-center gap-1 rounded-md border border-[var(--divider)] px-2 text-[11px] text-[var(--accent-primary)] hover:bg-[var(--surface-hover)]"
                    >
                      <ExternalLink className="h-3 w-3" />
                      链接
                    </a>
                  )}
                  <Button
                    variant="secondary"
                    size="xs"
                    onClick={() => onJumpToMessage(item.source, item.session_id, item.message_id)}
                  >
                    回原消息
                    <ArrowUpRight className="h-3 w-3" />
                  </Button>
                </div>
              </div>
            );
          })}
        </div>
      </Card>

      <AttachmentCopyDialog
        open={copyOpen}
        onClose={() => setCopyOpen(false)}
        entries={selectedEntries}
        defaultDir={defaultExportDir}
        onCopied={(r) =>
          onToast(
            `附件整理完成：复制 ${r.copied_count} 个，已存在跳过 ${r.skipped_existing_count} 个`
          )
        }
      />
    </div>
  );
}

function ExportAndSqlSubView({
  sessions,
  initialSession,
  demoMode,
  defaultExportDir,
  onToast,
}: {
  sessions: Session[];
  initialSession?: { source: SourceKind; id: string; title: string } | null;
  demoMode: boolean;
  defaultExportDir: string;
  onToast: (msg: string) => void;
}) {
  const [session, setSession] = useState<{ source: SourceKind; id: string } | null>(
    initialSession ? { source: initialSession.source, id: initialSession.id } : null
  );
  const [format, setFormat] = useState<'html' | 'json' | 'csv' | 'txt'>('html');
  const [startDate, setStartDate] = useState('');
  const [endDate, setEndDate] = useState('');
  const [outDir, setOutDir] = useState(defaultExportDir);
  const [incremental, setIncremental] = useState(true);
  const [anonymize, setAnonymize] = useState(demoMode);
  const [exporting, setExporting] = useState(false);

  // Read-only SQL Sandbox
  const [sql, setSql] = useState(
    'SELECT source, COUNT(*) AS messages, MAX(timestamp_ms) AS newest_ms FROM unified_messages GROUP BY source'
  );
  const [sqlRes, setSqlRes] = useState<SqlQueryResult | null>(null);
  const [sqlErr, setSqlErr] = useState<string | null>(null);
  const [runningSql, setRunningSql] = useState(false);

  return (
    <div className="mx-auto max-w-5xl space-y-5">
      <Card className="space-y-4 p-5">
        <div className="flex items-center gap-2">
          <Download className="h-4 w-4 text-[var(--accent-primary)]" />
          <h3 className="font-serif-cjk text-base font-semibold">聊天记录导出中心</h3>
        </div>
        <div className="grid grid-cols-1 gap-3 md:grid-cols-2">
          <div className="space-y-1.5 text-xs">
            <label className="font-medium text-[var(--text-secondary)]">导出范围</label>
            <SessionCombobox
              sessions={sessions}
              value={session}
              onChange={setSession}
              demoMode={demoMode}
            />
          </div>
          <div className="space-y-1.5 text-xs">
            <label className="font-medium text-[var(--text-secondary)]">文件格式</label>
            <div className="flex gap-1.5">
              {(['html', 'json', 'csv', 'txt'] as const).map((fmt) => (
                <button
                  key={fmt}
                  type="button"
                  onClick={() => setFormat(fmt)}
                  className={`flex-1 rounded-lg border py-1.5 text-xs font-medium uppercase cursor-pointer ${
                    format === fmt
                      ? 'border-[var(--accent-primary)] bg-[var(--surface-selected)] text-[var(--text-primary)]'
                      : 'border-[var(--divider)] text-[var(--text-secondary)]'
                  }`}
                >
                  {fmt}
                </button>
              ))}
            </div>
          </div>
          <div className="space-y-1.5 text-xs">
            <label className="font-medium text-[var(--text-secondary)]">日期区间（可选）</label>
            <div className="flex items-center gap-2">
              <Input type="date" value={startDate} onChange={(e) => setStartDate(e.target.value)} />
              <span className="text-[var(--text-muted)]">至</span>
              <Input type="date" value={endDate} onChange={(e) => setEndDate(e.target.value)} />
            </div>
          </div>
          <div className="space-y-1.5 text-xs">
            <label className="font-medium text-[var(--text-secondary)]">导出目录</label>
            <div className="flex gap-2">
              <Input
                value={demoMode ? maskPath(outDir, true) : outDir}
                disabled={demoMode}
                onChange={(e) => setOutDir(e.target.value)}
                className="font-mono-code text-xs"
              />
              <Button
                variant="secondary"
                size="xs"
                disabled={demoMode}
                onClick={async () => {
                  const p = await pickDirectory('选择导出目录');
                  if (p) setOutDir(p);
                }}
              >
                <FolderOpen className="h-3.5 w-3.5" />
              </Button>
            </div>
          </div>
        </div>
        <div className="flex flex-wrap items-center justify-between gap-3 pt-1">
          <div className="flex items-center gap-4 text-xs text-[var(--text-secondary)]">
            <label className="flex items-center gap-1.5 cursor-pointer">
              <input
                type="checkbox"
                checked={incremental}
                onChange={(e) => setIncremental(e.target.checked)}
                className="accent-[var(--accent-action)]"
              />
              增量导出（自动跳过上次已导出消息）
            </label>
            <label className="flex items-center gap-1.5 cursor-pointer">
              <input
                type="checkbox"
                checked={anonymize || demoMode}
                disabled={demoMode}
                onChange={(e) => setAnonymize(e.target.checked)}
                className="accent-[var(--accent-action)]"
              />
              导出文件自动脱敏
            </label>
          </div>
          <Button
            variant="primary"
            size="sm"
            disabled={exporting}
            onClick={async () => {
              setExporting(true);
              try {
                const name = session
                  ? sessions.find((s) => s.id === session.id && s.source === session.source)
                      ?.title || session.id
                  : 'all-chats';
                const rep = await api.runChatExport(
                  {
                    keyword: '',
                    source: session?.source ?? null,
                    session_id: session?.id ?? null,
                    start_ts_ms: parseDateStartMs(startDate),
                    end_ts_ms: parseDateEndMs(endDate),
                    kinds: [],
                    limit: 5000,
                    offset: 0,
                  },
                  name,
                  format,
                  outDir,
                  incremental,
                  anonymize || demoMode
                );
                onToast(`导出完成：${rep.exported_count} 条消息写入 ${rep.out_path || outDir}`);
              } catch (e) {
                onToast(String(e));
              } finally {
                setExporting(false);
              }
            }}
          >
            {exporting ? '正在导出…' : `导出 ${format.toUpperCase()}`}
          </Button>
        </div>
      </Card>

      {/* Hardware-enforced Read-Only SQL Sandbox */}
      <Card className="space-y-3 p-5">
        <div className="flex items-center justify-between">
          <div className="flex items-center gap-2">
            <Terminal className="h-4 w-4 text-[var(--accent-primary)]" />
            <h3 className="font-serif-cjk text-base font-semibold">只读 SQL 沙盒</h3>
            <PillBadge tone="ok">SQLite Authorizer 硬件拦截写入</PillBadge>
          </div>
          <Button
            variant="primary"
            size="xs"
            disabled={runningSql}
            onClick={async () => {
              setRunningSql(true);
              setSqlErr(null);
              try {
                setSqlRes(await api.executeReadonlySql(sql));
              } catch (e) {
                setSqlErr(String(e));
              } finally {
                setRunningSql(false);
              }
            }}
          >
            <Play className="h-3.5 w-3.5" />
            执行 SELECT
          </Button>
        </div>
        <textarea
          rows={3}
          value={sql}
          onChange={(e) => setSql(e.target.value)}
          className="font-mono-code w-full rounded-lg border border-[var(--divider)] bg-[var(--bg-input)] p-3 text-xs focus:border-[var(--accent-primary)] focus:outline-none"
        />
        {sqlErr && (
          <div className="rounded-lg bg-[var(--status-err)]/10 p-2.5 text-xs text-[var(--status-err)]">
            {sqlErr}
          </div>
        )}
        {sqlRes && (
          <div className="space-y-2">
            <div className="text-[11px] text-[var(--text-muted)]">
              返回 {sqlRes.row_count} 行 · 耗时 {sqlRes.elapsed_ms} ms
              {sqlRes.truncated ? '（结果已截断）' : ''}
            </div>
            <div className="max-h-72 overflow-auto rounded-lg border border-[var(--divider)]">
              <table className="w-full border-collapse text-left text-xs">
                <thead className="bg-[var(--bg-card-elevated)]">
                  <tr>
                    {sqlRes.columns.map((c) => (
                      <th
                        key={c}
                        className="border-b border-[var(--divider)] px-3 py-2 font-mono-code"
                      >
                        {c}
                      </th>
                    ))}
                  </tr>
                </thead>
                <tbody className="divide-y divide-[var(--divider)]">
                  {sqlRes.rows.map((row, rIdx) => (
                    <tr key={rIdx}>
                      {row.map((cell, cIdx) => (
                        <td key={cIdx} className="px-3 py-1.5 font-mono-code text-[11px]">
                          {cell == null ? 'NULL' : maskContent(String(cell), demoMode)}
                        </td>
                      ))}
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          </div>
        )}
      </Card>
    </div>
  );
}

function McpAndTemplatesSubView({
  notebook,
  onNotebookUpdated,
  onUseTemplateInAgent,
  onToast,
}: {
  notebook: NotebookLoadResult;
  onNotebookUpdated: (nb: NotebookLoadResult) => void;
  onUseTemplateInAgent: (name: string, body: string) => void;
  onToast: (msg: string) => void;
}) {
  const [mcpInfo, setMcpInfo] = useState<McpInfoPayload | null>(null);
  const [tplName, setTplName] = useState('');
  const [tplBody, setTplBody] = useState('');

  useEffect(() => {
    api
      .getMcpInfo()
      .then(setMcpInfo)
      .catch(() => {});
  }, []);

  const skillEntries = Object.entries(notebook.book.skills);

  return (
    <div className="mx-auto grid max-w-6xl grid-cols-1 gap-5 lg:grid-cols-12">
      <Card className="space-y-4 p-5 lg:col-span-6">
        <div className="flex items-center justify-between">
          <h3 className="font-serif-cjk text-base font-semibold">只读 MCP Stdio 服务配置</h3>
          {mcpInfo && (
            <Button
              variant="secondary"
              size="xs"
              onClick={async () => {
                await navigator.clipboard.writeText(mcpInfo.config_snippet);
                onToast('已复制 MCP 配置 JSON');
              }}
            >
              <Copy className="h-3.5 w-3.5" />
              复制配置
            </Button>
          )}
        </div>
        <pre className="font-mono-code overflow-x-auto rounded-lg border border-[var(--divider)] bg-[var(--bg-card-elevated)] p-3 text-[11px] leading-relaxed">
          {mcpInfo?.config_snippet || '加载中…'}
        </pre>
        <div className="space-y-2">
          <div className="text-xs font-medium text-[var(--text-secondary)]">
            已暴露的只读工具 ({mcpInfo?.tools.length ?? 0})
          </div>
          <div className="max-h-72 space-y-1.5 overflow-y-auto">
            {mcpInfo?.tools.map((tool) => (
              <div
                key={tool.name}
                className="rounded-lg border border-[var(--divider)] bg-[var(--bg-card-elevated)]/40 px-3 py-2 text-xs"
              >
                <div className="font-mono-code font-medium text-[var(--accent-primary)]">
                  {tool.name}
                </div>
                <div className="mt-0.5 text-[11px] text-[var(--text-muted)]">
                  {tool.description}
                </div>
              </div>
            ))}
          </div>
        </div>
      </Card>

      <Card className="space-y-4 p-5 lg:col-span-6">
        <h3 className="font-serif-cjk text-base font-semibold">可复用提示词模板库（不执行脚本）</h3>
        <div className="space-y-2">
          <Input
            value={tplName}
            onChange={(e) => setTplName(e.target.value)}
            placeholder="模板名称（例如：周会事项提取）"
          />
          <textarea
            rows={5}
            value={tplBody}
            onChange={(e) => setTplBody(e.target.value)}
            placeholder="粘贴或编写 Markdown 提问模板，点击下方可一键填入新管家草稿…"
            className="w-full rounded-lg border border-[var(--divider)] bg-[var(--bg-input)] p-2.5 text-xs focus:border-[var(--accent-primary)] focus:outline-none"
          />
          <div className="flex gap-2">
            <Button
              variant="primary"
              size="xs"
              disabled={!tplName.trim() || !tplBody.trim()}
              onClick={async () => {
                try {
                  const next = await api.saveSkillTemplate(tplName.trim(), tplBody);
                  onNotebookUpdated(next);
                  onToast(`已保存模板「${tplName.trim()}」`);
                } catch (e) {
                  onToast(String(e));
                }
              }}
            >
              <Save className="h-3.5 w-3.5" />
              保存模板
            </Button>
            <Button
              variant="secondary"
              size="xs"
              disabled={!tplBody.trim()}
              onClick={() => onUseTemplateInAgent(tplName.trim() || '模板提问', tplBody)}
            >
              <Sparkles className="h-3.5 w-3.5 text-[var(--accent-primary)]" />
              填入新管家草稿
            </Button>
          </div>
        </div>

        <div className="space-y-2 border-t border-[var(--divider)] pt-3">
          {skillEntries.map(([name, body]) => (
            <div
              key={name}
              className="flex items-center justify-between gap-2 rounded-lg border border-[var(--divider)] px-3 py-2 text-xs"
            >
              <button
                type="button"
                onClick={() => {
                  setTplName(name);
                  setTplBody(body);
                }}
                className="min-w-0 flex-1 text-left cursor-pointer"
              >
                <div className="font-medium text-[var(--text-primary)]">{name}</div>
                <div className="truncate text-[11px] text-[var(--text-muted)]">{body}</div>
              </button>
              <div className="flex shrink-0 items-center gap-1">
                <Button
                  variant="secondary"
                  size="xs"
                  onClick={() => onUseTemplateInAgent(name, body)}
                >
                  使用
                </Button>
                <Button
                  variant="ghost"
                  size="xs"
                  onClick={async () => {
                    const next = await api.deleteSkillTemplate(name);
                    onNotebookUpdated(next);
                  }}
                >
                  <Trash2 className="h-3.5 w-3.5" />
                </Button>
              </div>
            </div>
          ))}
          {skillEntries.length === 0 && (
            <div className="py-4 text-center text-xs text-[var(--text-muted)]">
              暂无已保存的提示词模板
            </div>
          )}
        </div>
      </Card>
    </div>
  );
}
