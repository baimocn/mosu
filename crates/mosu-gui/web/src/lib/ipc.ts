import { invoke } from '@tauri-apps/api/core';
import { listen, type UnlistenFn } from '@tauri-apps/api/event';
import { open as openDialog } from '@tauri-apps/plugin-dialog';
import type { PiTurnAccess } from './piAccess';
import type {
  AgentStreamUpdate,
  AgentWeChatStatusPayload,
  AnalyticsSnapshot,
  AttachmentEntry,
  AttachmentManifest,
  AttachmentQuery,
  BootstrapPayload,
  BotReply,
  CacheCleanupReport,
  CacheStorageStats,
  Clip,
  CloneProfileReport,
  Conversation,
  ConversationDetail,
  CopyExecutionReport,
  CopyPlanPreview,
  DetectedModel,
  DetachedWindowRequest,
  DiagnosticReport,
  DuoInteractionReport,
  ExportReport,
  GlobalUiState,
  GuiConfig,
  LiveSyncStatus,
  LocalSourceScan,
  McpInfoPayload,
  MediaGalleryItem,
  MediaRef,
  MessageKind,
  MomentPage,
  MomentsArchiveReport,
  MomentsVaultStats,
  NotebookLoadResult,
  PiApprovalEvent,
  PiArtifactEvent,
  RebuildReport,
  Repeat,
  RunRecord,
  RunSummary,
  Scope,
  SearchQuery,
  SearchResult,
  Session,
  SessionMessagePage,
  SourceFreshness,
  SourceKind,
  SourceSyncResult,
  SqlQueryResult,
  Turn,
} from '@/types/mosu';

/** Builds a local `mosu-media://` URL served directly by Tauri's async protocol handler. */
export function buildMediaUrl(source: SourceKind, media: MediaRef): string {
  const params = new URLSearchParams();
  params.set('source', source);
  params.set('kind', media.kind);
  if (media.md5) params.set('md5', media.md5);
  if (media.local_path) params.set('path', media.local_path);
  if (media.size_bytes) params.set('size', String(media.size_bytes));
  return `mosu-media://localhost/media?${params.toString()}`;
}

export function buildBuiltinEmojiUrl(name: string): string {
  return `mosu-media://localhost/builtin-emoji?name=${encodeURIComponent(name)}`;
}

export function buildMomentMediaUrl(relPath: string): string {
  return `mosu-media://localhost/moment-media?path=${encodeURIComponent(relPath)}`;
}

export function buildAvatarUrl(source: SourceKind, contactId: string): string {
  return `mosu-media://localhost/avatar?source=${encodeURIComponent(source)}&id=${encodeURIComponent(contactId)}`;
}

export function exportDirectory(config: GuiConfig, home: string): string {
  const separator = home.includes('\\') ? '\\' : '/';
  return config.export_dir ?? home.replace(/[\\/]+$/, '') + separator + 'exports';
}

export async function pickDirectory(
  title = '选择目录',
  defaultPath?: string
): Promise<string | null> {
  const res = await openDialog({ directory: true, multiple: false, title, defaultPath });
  return typeof res === 'string' ? res : null;
}

export async function pickFile(title = '选择文件'): Promise<string | null> {
  const res = await openDialog({ directory: false, multiple: false, title });
  return typeof res === 'string' ? res : null;
}

export const api = {
  bootstrap: () => invoke<BootstrapPayload>('bootstrap_app'),
  reloadSnapshot: () => invoke<BootstrapPayload>('reload_snapshot'),
  getGlobalUiState: () => invoke<GlobalUiState>('get_global_ui_state'),
  setThemeMode: (theme: 'light' | 'dark') => invoke<GlobalUiState>('set_theme_mode', { theme }),
  setDemoMode: (enabled: boolean) => invoke<GlobalUiState>('set_demo_mode', { enabled }),
  togglePrivacyLock: (locked?: boolean) =>
    invoke<GlobalUiState>('toggle_privacy_lock', { locked: locked ?? null }),
  openDetachedWindow: (request: DetachedWindowRequest) =>
    invoke<string>('open_detached_window', { request }),
  openExternalUrl: (url: string) => invoke<void>('open_external_url', { url }),
  inspectDroppedPath: (path: string) =>
    invoke<'file' | 'directory'>('inspect_dropped_path', { path }),
  quitApp: () => invoke<void>('quit_app'),

  // Chat & search
  loadSessionMessages: (
    sessionId: string,
    source: SourceKind,
    offset: number,
    limit: number,
    kind: 'latest' | 'older' | 'context'
  ) =>
    invoke<SessionMessagePage>('load_session_messages', {
      sessionId,
      source,
      offset,
      limit,
      kind,
    }),
  loadMessageContext: (
    sessionId: string,
    source: SourceKind,
    messageId: string,
    before = 60,
    after = 60
  ) =>
    invoke<SessionMessagePage>('load_message_context', {
      sessionId,
      source,
      messageId,
      before,
      after,
    }),
  loadSessionDate: (
    sessionId: string,
    source: SourceKind,
    startTsMs: number,
    endTsMs: number,
    limit = 200
  ) =>
    invoke<SessionMessagePage>('load_session_date', {
      sessionId,
      source,
      startTsMs,
      endTsMs,
      limit,
    }),
  searchMessages: (query: SearchQuery) => invoke<SearchResult>('search_messages', { query }),
  suggestReplies: (
    sessionId: string,
    source: SourceKind,
    selectedMessageId: string | null,
    style: string
  ) =>
    invoke<string[]>('suggest_replies', {
      sessionId,
      source,
      selectedMessageId,
      style,
    }),
  openMediaExternal: (source: SourceKind, media: MediaRef, fileNameHint: string) =>
    invoke<string>('open_media_external', { source, media, fileNameHint }),
  executeReadonlySql: (sql: string) => invoke<SqlQueryResult>('execute_readonly_sql', { sql }),

  // IM Butler
  listAgentConversations: () => invoke<Conversation[]>('list_agent_conversations'),
  createAgentConversation: (title?: string, scope?: Scope, draft?: string) =>
    invoke<Conversation>('create_agent_conversation', {
      title: title ?? null,
      scope: scope ?? null,
      draft: draft ?? null,
    }),
  getAgentConversationDetail: (conversationId: string) =>
    invoke<ConversationDetail>('get_agent_conversation_detail', { conversationId }),
  updateAgentDraft: (conversationId: string, draft: string) =>
    invoke<void>('update_agent_draft', { conversationId, draft }),
  updateAgentScope: (conversationId: string, scope: Scope) =>
    invoke<void>('update_agent_scope', { conversationId, scope }),
  renameAgentConversation: (conversationId: string, title: string) =>
    invoke<void>('rename_agent_conversation', { conversationId, title }),
  setAgentConversationArchived: (conversationId: string, archived: boolean) =>
    invoke<Conversation>('set_agent_conversation_archived', { conversationId, archived }),
  setAgentConversationPinned: (conversationId: string, pinned: boolean) =>
    invoke<Conversation>('set_agent_conversation_pinned', { conversationId, pinned }),
  deleteAgentConversation: (conversationId: string) =>
    invoke<void>('delete_agent_conversation', { conversationId }),
  resolvePiApproval: (requestId: string, approved: boolean) =>
    invoke<boolean>('resolve_pi_approval', { requestId, approved }),
  sendAgentTurn: (
    conversationId: string,
    question: string,
    scope: Scope,
    scopeChanged: boolean,
    workspace?: string,
    access?: PiTurnAccess
  ) =>
    invoke<Turn>('send_agent_turn', {
      conversationId,
      question,
      scope,
      scopeChanged,
      workspace,
      access,
    }),
  retryAgentTurn: (
    conversationId: string,
    turnId: string,
    previousGeneration: number,
    scope: Scope,
    resume: boolean,
    workspace?: string,
    access?: PiTurnAccess
  ) =>
    invoke<Turn>('retry_agent_turn', {
      conversationId,
      turnId,
      previousGeneration,
      scope,
      resume,
      workspace,
      access,
    }),
  stopAgentTurn: (conversationId: string) => invoke<boolean>('stop_agent_turn', { conversationId }),
  loadAgentRunRecord: (runId: string) => invoke<RunRecord>('load_agent_run_record', { runId }),
  listAgentLegacyRuns: (limit = 30) => invoke<RunSummary[]>('list_agent_legacy_runs', { limit }),
  exportAgentRunMarkdown: (runId: string) => invoke<string>('export_agent_run_markdown', { runId }),
  executeAgentAction: (
    channel: 'i_link_we_chat' | 'one_bot_qq',
    target: string,
    text: string,
    mediaPath: string | null,
    mediaKind: 'text_only' | 'image' | 'file'
  ) =>
    invoke<string>('execute_agent_action', {
      channel,
      target,
      text,
      mediaPath,
      mediaKind,
    }),

  // Attachments
  queryAttachments: (sessions: Session[], query: AttachmentQuery) =>
    invoke<AttachmentManifest>('query_attachments', { sessions, query }),
  previewAttachmentCopy: (entries: AttachmentEntry[], targetDir: string) =>
    invoke<CopyPlanPreview>('preview_attachment_copy', { entries, targetDir }),
  executeAttachmentCopy: (entries: AttachmentEntry[], targetDir: string) =>
    invoke<CopyExecutionReport>('execute_attachment_copy', { entries, targetDir }),

  // Analytics & Moments
  computeAnalytics: (
    source: SourceKind | null,
    sessionId: string | null,
    startTsMs: number | null,
    endTsMs: number | null,
    kinds: MessageKind[]
  ) =>
    invoke<AnalyticsSnapshot>('compute_analytics', {
      source,
      sessionId,
      startTsMs,
      endTsMs,
      kinds,
    }),
  summarizeAnalytics: (snapshot: AnalyticsSnapshot, scopeLabel: string) =>
    invoke<string>('summarize_analytics', { snapshot, scopeLabel }),
  exportAnnualReport: (year: string, snapshot: AnalyticsSnapshot, outDir?: string) =>
    invoke<string>('export_annual_report', { year, snapshot, outDir: outDir ?? null }),
  loadMomentsPage: (offset: number) => invoke<MomentPage>('load_moments_page', { offset }),
  queryMoments: (opts: {
    author?: string | null;
    keyword?: string | null;
    year?: number | null;
    mediaOnly?: boolean;
    pendingOnly?: boolean;
    limit?: number;
    offset: number;
  }) =>
    invoke<MomentPage>('query_moments', {
      pendingOnly: opts.pendingOnly ?? false,
      author: opts.author ?? null,
      keyword: opts.keyword ?? null,
      year: opts.year ?? null,
      mediaOnly: opts.mediaOnly ?? false,
      limit: opts.limit ?? 60,
      offset: opts.offset,
    }),
  openMomentsVault: () => invoke<void>('open_moments_vault'),
  getMomentsVaultStats: () => invoke<MomentsVaultStats>('get_moments_vault_stats'),
  archiveMomentsMedia: (allowRemote?: boolean, maxMoments?: number) =>
    invoke<MomentsArchiveReport>('archive_moments_media', {
      allowRemote: allowRemote ?? null,
      maxMoments: maxMoments ?? null,
    }),
  exportMomentsHtmlAlbum: (opts: {
    author?: string | null;
    keyword?: string | null;
    year?: number | null;
    mediaOnly?: boolean;
  }) =>
    invoke<string>('export_moments_html_album', {
      author: opts.author ?? null,
      keyword: opts.keyword ?? null,
      year: opts.year ?? null,
      mediaOnly: opts.mediaOnly ?? false,
    }),
  exportMomentsMarkdown: (markdown: string) =>
    invoke<string>('export_moments_markdown', { markdown }),

  // Live background WAL sync
  getLiveSyncStatus: () => invoke<LiveSyncStatus>('get_live_sync_status'),
  triggerLiveSyncNow: () => invoke<LiveSyncStatus>('trigger_live_sync_now'),

  // Notebook / Diary / Clips / Templates / Reminders
  getNotebook: () => invoke<NotebookLoadResult>('get_notebook'),
  diaryDrafts: (date: string) =>
    invoke<[number, import('@/types/mosu').DiaryDraft][]>('diary_drafts', { date }),
  generateDiary: (date: string, style: string, includeAgent: boolean) =>
    invoke<number>('generate_diary', { date, style, includeAgent }),
  discardDraft: (date: string, id: number) => invoke<void>('discard_draft', { date, id }),
  diaryTimer: () => invoke<import('@/types/mosu').DiaryTimer>('diary_timer'),
  setDiaryTimer: (enabled: boolean, hour: number, style: string) =>
    invoke<import('@/types/mosu').DiaryTimer>('configure_diary_timer', { enabled, hour, style }),
  diaryMemories: () => invoke<[number, import('@/types/mosu').DiaryMemory][]>('diary_memories'),
  approveMemory: (item: import('@/types/mosu').DiaryMemory) =>
    invoke<void>('approve_memory', { item }),
  forgetMemory: (id: number) => invoke<void>('forget_memory', { id }),
  diaryPeriod: (date: string, unit: string) =>
    invoke<import('@/types/mosu').DiaryPeriod>('diary_period', { date, unit }),
  generateReview: (date: string, unit: string) => invoke<number>('generate_review', { date, unit }),
  diaryDates: () => invoke<string[]>('diary_dates'),
  diaryDay: (date: string, offset: number) =>
    invoke<import('@/types/mosu').DiaryDay>('diary_day', { date, offset }),
  appendDiaryNote: (date: string, body: string) =>
    invoke<NotebookLoadResult>('append_diary_note', { date, body }),
  saveDiaryNote: (date: string, body: string, expected: string) =>
    invoke<NotebookLoadResult>('save_diary_note', { date, body, expected }),
  deleteDiaryNote: (date: string) => invoke<NotebookLoadResult>('delete_diary_note', { date }),
  exportDiarySvg: (date: string, note: string) =>
    invoke<string>('export_diary_svg', { date, note }),
  exportDiaryMarkdown: (date: string, note: string) =>
    invoke<string>('export_diary_markdown', { date, note }),
  addClip: (clip: Clip) => invoke<NotebookLoadResult>('add_clip', { clip }),
  removeClip: (source: SourceKind, session: string, id: string) =>
    invoke<NotebookLoadResult>('remove_clip', { source, session, id }),
  saveSkillTemplate: (name: string, body: string) =>
    invoke<NotebookLoadResult>('save_skill_template', { name, body }),
  deleteSkillTemplate: (name: string) =>
    invoke<NotebookLoadResult>('delete_skill_template', { name }),
  addReminder: (title: string, whenTsSecs: number, repeat: Repeat) =>
    invoke<NotebookLoadResult>('add_reminder', { title, whenTsSecs, repeat }),
  completeReminder: (index: number) => invoke<NotebookLoadResult>('complete_reminder', { index }),
  deleteReminder: (index: number) => invoke<NotebookLoadResult>('delete_reminder', { index }),

  // Companion / Bot / Channels
  buildCloneProfile: (
    sessionId: string,
    source: SourceKind,
    startTsMs: number | null,
    endTsMs: number | null
  ) =>
    invoke<CloneProfileReport>('build_clone_profile', {
      sessionId,
      source,
      startTsMs,
      endTsMs,
    }),
  chatBotSandbox: (
    personaId: string,
    query: string,
    history: { role: string; content: string }[],
    profile: string | null
  ) => invoke<BotReply>('chat_bot_sandbox', { personaId, query, history, profile }),
  getAgentWeChatStatus: () => invoke<AgentWeChatStatusPayload>('get_agent_wechat_status'),
  setAgentWeChatPaused: (paused: boolean) =>
    invoke<AgentWeChatStatusPayload>('set_agent_wechat_paused', { paused }),

  // Data Center & Export
  getSourceFreshness: () => invoke<SourceFreshness[]>('get_source_freshness'),
  scanLocalSources: () => invoke<LocalSourceScan>('scan_local_sources'),
  inspectQqntDb: (dbPath: string, keyText: string) =>
    invoke<string>('inspect_qqnt_db', { dbPath, keyText }),
  syncWechatSource: (dataDir: string, dbKey: string, imgKeyHex: string) =>
    invoke<SourceSyncResult>('sync_wechat_source', { dataDir, dbKey, imgKeyHex }),
  syncQqntSource: (dbPath: string, keyText: string) =>
    invoke<SourceSyncResult>('sync_qqnt_source', { dbPath, keyText }),
  rebuildIndex: (
    wechatDataDir: string,
    wechatKey: string,
    wechatImgKey: string,
    qqntDbPath: string,
    qqntKey: string
  ) =>
    invoke<RebuildReport>('rebuild_index', {
      wechatDataDir,
      wechatKey,
      wechatImgKey,
      qqntDbPath,
      qqntKey,
    }),
  runChatExport: (
    query: SearchQuery,
    name: string,
    format: 'html' | 'json' | 'csv' | 'txt',
    outDir: string | null,
    incremental: boolean,
    anonymize: boolean
  ) =>
    invoke<ExportReport>('run_chat_export', {
      query,
      name,
      format,
      outDir,
      incremental,
      anonymize,
    }),

  // Settings & MCP
  previewModelRoutes: (llm: import('@/types/mosu').GuiLlmConfig) =>
    invoke<{
      roles: { role: string; provider: string; model: string; error?: string | null }[];
      context: number | null;
      output: number | null;
      error: string | null;
    }>('preview_model_routes', { llm }),
  getConfig: () => invoke<GuiConfig>('get_config'),
  saveConfig: (config: GuiConfig, expected: GuiConfig) =>
    invoke<GlobalUiState>('save_config', { config, expected }),
  detectLlmModels: (baseUrl: string, apiKey: string, protocol: string) =>
    invoke<DetectedModel[]>('detect_llm_models', { baseUrl, apiKey, protocol }),
  getMcpInfo: () => invoke<McpInfoPayload>('get_mcp_info'),

  // Diagnostics, Cache, Media Gallery & Duo Report
  getCacheStorageStats: () => invoke<CacheStorageStats>('get_cache_storage_stats'),
  cleanupStaleCaches: (includeAvatars = false) =>
    invoke<CacheCleanupReport>('cleanup_stale_caches', { includeAvatars }),
  runSystemDiagnostics: () => invoke<DiagnosticReport>('run_system_diagnostics'),
  wechatStickerCached: (md5: string, refresh = false) =>
    invoke<boolean>('wechat_sticker_cached', { md5, refresh }),
  loadSessionMediaGallery: (source: SourceKind, sessionId: string, limit = 240) =>
    invoke<MediaGalleryItem[]>('load_session_media_gallery', { source, sessionId, limit }),
  computeDuoReport: (source: SourceKind, sessionId: string, sessionTitle: string) =>
    invoke<DuoInteractionReport>('compute_duo_report', { source, sessionId, sessionTitle }),
  exportDuoReportHtml: (report: DuoInteractionReport, outDir?: string | null) =>
    invoke<string>('export_duo_report_html', { report, outDir: outDir ?? null }),
};

export function onUiStateChanged(cb: (ui: GlobalUiState) => void): Promise<UnlistenFn> {
  return listen<GlobalUiState>('mosu:state-changed', (ev) => cb(ev.payload));
}

export function onConfigChanged(cb: () => void): Promise<UnlistenFn> {
  return listen('mosu:config-changed', cb);
}

export function onNotebookChanged(cb: (nb: NotebookLoadResult) => void): Promise<UnlistenFn> {
  return listen<NotebookLoadResult>('mosu:notebook-changed', (ev) => cb(ev.payload));
}

export function onAgentStream(cb: (update: AgentStreamUpdate) => void): Promise<UnlistenFn> {
  return listen<AgentStreamUpdate>('mosu:agent-stream', (ev) => cb(ev.payload));
}

export function onWindowNavigate(cb: (req: DetachedWindowRequest) => void): Promise<UnlistenFn> {
  return listen<DetachedWindowRequest>('mosu:window-navigate', (ev) => cb(ev.payload));
}

export function onTrayMinimized(
  cb: (payload: { first_time: boolean }) => void
): Promise<UnlistenFn> {
  return listen<{ first_time: boolean }>('mosu:tray-minimized', (ev) => cb(ev.payload));
}

export function onMomentsArchived(cb: () => void): Promise<UnlistenFn> {
  return listen<MomentsArchiveReport>('mosu:moments-archived', () => cb());
}

export function onFreshnessChanged(cb: () => void): Promise<UnlistenFn> {
  return listen('mosu:freshness-changed', () => cb());
}

export function onLiveSyncStatus(cb: (status: LiveSyncStatus) => void): Promise<UnlistenFn> {
  return listen<LiveSyncStatus>('mosu:live-sync-status', (ev) => cb(ev.payload));
}

export interface LightweightSyncUpdate {
  sessions: Session[];
  freshness: SourceFreshness[];
  moments?: MomentPage | null;
}

export function onSessionsUpdated(
  cb: (update: LightweightSyncUpdate) => void
): Promise<UnlistenFn> {
  return listen<LightweightSyncUpdate>('mosu:sessions-updated', (ev) => cb(ev.payload));
}

export interface BootstrapStageEvent {
  stage: 'opening' | 'sessions' | 'analytics' | 'ready' | string;
  label: string;
  progress: number;
}

export function onBootstrapStage(cb: (ev: BootstrapStageEvent) => void): Promise<UnlistenFn> {
  return listen<BootstrapStageEvent>('mosu:bootstrap-stage', (ev) => cb(ev.payload));
}

export function onIndexReloaded(cb: (ui: GlobalUiState) => void): Promise<UnlistenFn> {
  return listen<GlobalUiState>('mosu:index-reloaded', (ev) => cb(ev.payload));
}

export function onPiApproval(cb: (ev: PiApprovalEvent) => void): Promise<UnlistenFn> {
  return listen<PiApprovalEvent>('mosu:pi-approval', (ev) => cb(ev.payload));
}

export function onPiArtifact(cb: (ev: PiArtifactEvent) => void): Promise<UnlistenFn> {
  return listen<PiArtifactEvent>('mosu:pi-artifact', (ev) => cb(ev.payload));
}
