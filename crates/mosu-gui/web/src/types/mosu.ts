export type SourceKind = 'wechat' | 'qqnt';
export type SessionKind = 'direct' | 'group' | 'official' | 'system';
export type MessageKind =
  | 'text'
  | 'image'
  | 'voice'
  | 'video'
  | 'file'
  | 'emoticon'
  | 'system'
  | 'quote'
  | 'forward'
  | 'unknown';
export type MediaKind = 'image' | 'voice' | 'video' | 'file' | 'emoticon' | 'thumbnail' | 'other';

export interface ArchiveFailure {
  reason:
    | 'missing_token'
    | 'expired'
    | 'access_denied'
    | 'unavailable'
    | 'rejected'
    | 'no_url'
    | 'blocked_url'
    | 'oversize'
    | 'rate_limited'
    | 'network'
    | 'service'
    | 'incomplete'
    | 'storage'
    | 'decode';
  http_status: number | null;
  attempts: number;
  last_attempt_ms: number;
  retry_at_ms: number | null;
}

export interface MediaRef {
  archive_failure?: ArchiveFailure | null;
  sns_media_id?: string | null;
  source_local_path?: string | null;
  cache_local_path?: string | null;
  kind: MediaKind;
  md5?: string | null;
  local_path?: string | null;
  size_bytes?: number | null;
  url?: string | null;
  thumb_url?: string | null;
  thumb_local_path?: string | null;
  enc_key?: string | null;
  enc_idx?: string | null;
  token?: string | null;
  width?: number | null;
  height?: number | null;
  duration_secs?: number | null;
}

export interface ChatMessage {
  id: string;
  session_id: string;
  source: SourceKind;
  kind: MessageKind;
  timestamp_ms: number;
  is_self: boolean;
  sender_id: string;
  sender_name: string;
  content: string;
  media?: MediaRef | null;
  raw_type: number;
}

export interface Session {
  id: string;
  source: SourceKind;
  kind: SessionKind;
  title: string;
  last_message_ts_ms?: number | null;
  last_message_preview?: string | null;
  message_count: number;
  unread_count: number;
  is_pinned: boolean;
  is_muted: boolean;
  avatar?: string | null;
}

export interface MomentComment {
  comment_id?: string | null;
  author_id: string;
  author_name?: string | null;
  reply_to_id?: string | null;
  reply_to_name?: string | null;
  content: string;
  timestamp_ms?: number | null;
}

export interface Moment {
  id: string;
  source: SourceKind;
  author_id: string;
  author_name: string;
  author_avatar?: string | null;
  timestamp_ms: number;
  content: string;
  location?: string | null;
  link_title?: string | null;
  link_url?: string | null;
  link_thumb?: string | null;
  content_style?: number | null;
  media?: MediaRef[];
  likes?: string[];
  comments?: MomentComment[];
}

export interface MomentPage {
  items: Moment[];
  offset: number;
  has_more: boolean;
  total?: number;
}

export interface MomentsArchiveReport {
  scanned_moments: number;
  archived_files: number;
  cached_files: number;
  linked_sources: number;
  already_archived: number;
  failed_files: number;
  media_root: string;
  updated_moments: number;
}

export interface MomentsVaultStats {
  total_moments: number;
  moments_with_media: number;
  total_media_items: number;
  archived_media_items: number;
  pending_media_items: number;
  auto_save_enabled: boolean;
  scheduled_items: number;
  waiting_items: number;
  preview_only_items: number;
  source_only_items: number;
  vault_dir: string;
  years: number[];
}

export interface LiveSyncStatus {
  enabled: boolean;
  interval_secs: number;
  state: 'watching' | 'syncing' | 'paused' | 'unconfigured' | 'error' | string;
  last_checked_at_ms?: number | null;
  last_sync_at_ms?: number | null;
  last_new_messages: number;
  last_new_moments: number;
  last_archived_media: number;
  last_error?: string | null;
  watcher_cycles: number;
}

export interface SourceFreshness {
  source: SourceKind;
  message_count: number;
  session_count: number;
  newest_message_ts_ms?: number | null;
  last_attempt_at_ms?: number | null;
  last_success_at_ms?: number | null;
  last_status: string;
  last_error?: string | null;
  last_messages_synced: number;
  last_sessions_synced: number;
  last_newest_msg_ms?: number | null;
  is_full_sync: boolean;
}

export interface OverviewStats {
  total_messages: number;
  my_messages: number;
  total_sessions: number;
  total_contacts: number;
  by_source: { wechat: number; qqnt: number };
  first_ts_ms?: number | null;
  last_ts_ms?: number | null;
}

export interface TimeDistribution {
  total: number;
  hourly: { hour: number; count: number }[];
  weekday: { weekday: number; count: number }[];
  monthly: { month: string; count: number }[];
}

export interface SessionRank {
  session_id: string;
  title: string;
  source: SourceKind;
  message_count: number;
  my_message_count: number;
  last_ts_ms?: number | null;
}

export interface KeywordCount {
  word: string;
  count: number;
}

export interface SentimentSummary {
  positive: number;
  neutral: number;
  negative: number;
  positive_rate: number;
  negative_rate: number;
  avg_score: number;
}

export interface UserProfile {
  total_messages: number;
  avg_message_length: number;
  emoji_rate: number;
  question_rate: number;
  night_owl_ratio: number;
  top_keywords: KeywordCount[];
}

export interface AnalyticsSnapshot {
  overview: OverviewStats;
  time_distribution: TimeDistribution;
  top_sessions: SessionRank[];
  top_keywords: KeywordCount[];
  sentiment_summary: SentimentSummary;
  user_profile?: UserProfile | null;
  sampled_messages: number;
}

export interface RunSummary {
  id: string;
  question: string;
  status: string;
  created_at_ms: number;
  elapsed_ms?: number;
}

export interface VerbatimQuote {
  message_id: string;
  session_id: string;
  source: SourceKind;
  sender_name: string;
  is_self: boolean;
  timestamp_ms: number;
  content: string;
}

export interface EvidenceItem {
  id: string;
  tool: string;
  summary: string;
  source: string;
  scope?: {
    target: string;
    time_range?: string | null;
    dimension: string;
    source_filter?: SourceKind | null;
  } | null;
  data: unknown;
  numbers: string[];
  verbatim_quotes: VerbatimQuote[];
}

export interface RunRecord {
  id: string;
  question: string;
  answer: string;
  status: string;
  created_at_ms: number;
  evidence: EvidenceItem[];
  steps?: {
    index: number;
    tool: string;
    arguments: unknown;
    ok: boolean;
    summary: string;
    elapsed_ms: number;
  }[];
  context_notices?: string[];
  error?: string | null;
}

export interface LoadedSnapshot {
  using_demo_fallback: boolean;
  report: AnalyticsSnapshot;
  sessions: Session[];
  all_messages: ChatMessage[];
  moments: MomentPage;
  run_summaries: RunSummary[];
  freshness: SourceFreshness[];
}

export interface GlobalUiState {
  theme: 'light' | 'dark';
  demo_mode: boolean;
  privacy_locked: boolean;
  using_demo_fallback: boolean;
  start_tab?: string | null;
  archive_error?: string | null;
  mosu_home: string;
  index_path: string;
  version: string;
  close_to_tray: boolean;
}

export interface Clip {
  source: SourceKind;
  session: string;
  id: string;
  at: number;
  who: string;
  body: string;
}

export type Repeat = 'Once' | 'Daily' | 'Yearly';

export interface Reminder {
  repeat: Repeat;
  when: number;
  title: string;
}

export interface Book {
  skills: Record<string, string>;
  notes: Record<string, string>;
  clips: Clip[];
  reminders: Reminder[];
  dock: boolean;
  night: boolean;
}

export interface NotebookLoadResult {
  book: Book;
  path: string;
  problem?: string | null;
}

export interface DetectedModel {
  id: string;
  family?: string | null;
  display_name?: string;
  owned_by?: string | null;
  description?: string | null;
  context_window?: number | null;
  max_output_tokens?: number | null;
  supports_vision?: boolean | null;
  supports_tool_calls?: boolean | null;
  supports_reasoning?: boolean | null;
  reasoning_efforts?: string[];
  default_reasoning_effort?: string | null;
  credits?: string | null;
}

export interface LlmProviderProfile {
  id: string;
  name: string;
  preset?: string | null;
  base_url: string;
  api_key: string;
  protocol: string;
  enabled: boolean;
  models: DetectedModel[];
}

export interface GuiLlmConfig {
  base_url?: string | null;
  api_key?: string | null;
  model?: string | null;
  write_base_url?: string | null;
  write_api_key?: string | null;
  write_model?: string | null;
  protocol?: string;
  bot_model?: string | null;
  reply_model?: string | null;
  analytics_model?: string | null;
  clone_model?: string | null;
  detected_models?: DetectedModel[];
  providers?: LlmProviderProfile[];
  active_provider_id?: string | null;
  role_providers?: Record<string, string>;
  context_window?: number | null;
  max_output_tokens?: number | null;
  reasoning_effort?: string | null;
  [key: string]: unknown;
}

export interface GuiOneBotConfig {
  ws_url: string;
  access_token: string;
  self_id: string;
}

export interface GuiConfig {
  export_dir?: string | null;
  db_path?: string | null;
  key_hex?: string | null;
  passphrase?: string | null;
  img_key_hex?: string | null;
  qqnt_db_path?: string | null;
  qqnt_key?: string | null;
  index_path?: string | null;
  llm?: GuiLlmConfig | null;
  onebot?: GuiOneBotConfig | null;
  dispatch_token?: string | null;
  close_to_tray: boolean;
  tray_hint_shown: boolean;
  auto_sync_enabled?: boolean;
  auto_sync_interval_secs?: number;
  moments_download_media?: boolean;
  [key: string]: unknown;
}

export interface BootstrapPayload {
  ui: GlobalUiState;
  snapshot: LoadedSnapshot;
  notebook: NotebookLoadResult;
  config: GuiConfig;
}

export interface SessionMessagePage {
  session_id: string;
  source: SourceKind;
  messages: ChatMessage[];
  total: number;
  kind: 'latest' | 'older' | 'context';
}

export interface SearchHit {
  message: ChatMessage;
  snippet?: string | null;
  score?: number | null;
}

export interface SearchResult {
  total: number;
  hits: SearchHit[];
  limit: number;
  offset: number;
  truncated: boolean;
}

export interface SearchQuery {
  keyword: string;
  source?: SourceKind | null;
  session_id?: string | null;
  start_ts_ms?: number | null;
  end_ts_ms?: number | null;
  kinds: MessageKind[];
  limit: number;
  offset: number;
}

export interface Scope {
  source?: string | null;
  session_id?: string | null;
  start_at_ms?: number | null;
  end_at_ms?: number | null;
  time_zone?: string | null;
  restrictions?: string[];
}

export interface Conversation {
  id: string;
  title: string;
  draft: string;
  scope: Scope;
  created_at_ms: number;
  updated_at_ms: number;
  archived_at_ms?: number | null;
  pinned_at_ms?: number | null;
}

export type PiApprovalKind = 'grant' | 'write' | 'edit' | 'shell' | 'mcp' | 'personal';

export interface PiApprovalRequest {
  request_id: string;
  conversation_id: string;
  kind: PiApprovalKind;
  title: string;
  summary: string;
  path?: string | null;
  old_text?: string | null;
  new_text?: string | null;
  command?: string | null;
  risk: 'low' | 'medium' | 'high' | string;
  created_at_ms: number;
}

export type PiApprovalEvent =
  | { status: 'pending'; request: PiApprovalRequest }
  | { status: 'resolved'; request_id: string; conversation_id: string; approved: boolean };

export interface PiArtifactEvent {
  id: string;
  conversation_id: string;
  path: string;
  title: string;
  kind: string;
  status: string;
  old_text?: string | null;
  content: string;
  updated_at_ms: number;
}

export interface Turn {
  id: string;
  conversation_id: string;
  generation: number;
  user_text: string;
  assistant_text: string;
  reasoning_text?: string;
  status: string;
  run_id?: string | null;
  error?: string | null;
  context_notices?: string[];
  created_at_ms: number;
  updated_at_ms: number;
}

export interface TaskStep {
  index: number;
  title: string;
  status: string;
  run_id?: string | null;
  summary?: string | null;
  error?: string | null;
}

export interface TaskRecord {
  id: string;
  conversation_id: string;
  turn_id: string;
  goal: string;
  status: string;
  steps: TaskStep[];
  delivery?: string | null;
  error?: string | null;
}

export interface ConversationDetail {
  conversation: Conversation;
  turns: Turn[];
  tasks: TaskRecord[];
}

export interface AgentStreamUpdate {
  conversation_id: string;
  turn_id: string;
  generation: number;
  event:
    | { kind: 'text_delta'; payload: string }
    | { kind: 'reasoning_delta'; payload: string }
    | { kind: 'progress'; payload: string }
    | { kind: 'task_progress'; payload: TaskRecord }
    | { kind: 'completed'; payload: { Ok?: RunRecord; Err?: string } };
}

export type AttachmentCategory = 'file' | 'image' | 'video' | 'link' | 'uncertain';
export type AttachmentStatus = 'verified' | 'pending_download' | 'link' | 'uncertain';
export type AttachmentDirection = 'all' | 'self_only' | 'other_only';

export interface AttachmentQuery {
  source?: SourceKind | null;
  session_id?: string | null;
  start_ts_ms?: number | null;
  end_ts_ms?: number | null;
  direction?: AttachmentDirection;
  category?: AttachmentCategory | null;
  status?: AttachmentStatus | null;
  keyword?: string | null;
  limit?: number;
}

export interface AttachmentEntry {
  entry_id: string;
  source: SourceKind;
  session_id: string;
  session_title: string;
  message_id: string;
  timestamp_ms: number;
  sender_name: string;
  is_self: boolean;
  category: AttachmentCategory;
  status: AttachmentStatus;
  name: string;
  size_bytes?: number | null;
  md5?: string | null;
  url?: string | null;
  local_path?: string | null;
  candidate_paths: string[];
  disambiguated_filename: string;
  content_preview: string;
  status_reason?: string | null;
}

export interface AttachmentManifest {
  summary: {
    total: number;
    verified: number;
    pending_download: number;
    links: number;
    uncertain: number;
  };
  items: AttachmentEntry[];
}

export interface CopyPlanItem {
  entry_id: string;
  source_name: string;
  status: AttachmentStatus;
  will_copy: boolean;
  source_path?: string | null;
  target_path?: string | null;
  skip_reason?: string | null;
}

export interface CopyPlanPreview {
  target_dir: string;
  total_selected: number;
  copyable_count: number;
  skipped_count: number;
  items: CopyPlanItem[];
}

export interface CopyExecutionReport {
  target_dir: string;
  copied_count: number;
  skipped_existing_count: number;
  skipped_unavailable_count: number;
  errors: string[];
  copied_paths: string[];
}

export interface SqlQueryResult {
  columns: string[];
  rows: unknown[][];
  row_count: number;
  elapsed_ms: number;
  truncated: boolean;
}

export interface CloneProfileReport {
  profile: string;
  message_count: number;
  chunk_count: number;
}

export interface BotReply {
  reply: string;
  tries: number;
  passed: boolean;
  violations: string[];
  retrieved_count: number;
}

export interface AgentWeChatStatusPayload {
  configured: boolean;
  dir: string;
  status?: {
    running: boolean;
    paused: boolean;
    sending: boolean;
    updated_at: number;
    direct_count: number;
    group_count: number;
    accepted: number;
    declined: number;
    previews: number;
    skipped: number;
  } | null;
  message?: string | null;
}

export interface LocalSourceScan {
  wechat_dirs: string[];
  qqnt_dbs: string[];
}

export interface SourceSyncResult {
  source_label: string;
  stats: {
    contacts_upserted: number;
    sessions_upserted: number;
    messages_upserted: number;
    moments_upserted: number;
  };
  index_path: string;
}

export interface RebuildReport {
  index_path: string;
  backup_path?: string | null;
  messages: number;
  sessions: number;
  contacts: number;
  xml_leaks: number;
  empty_senders: number;
}

export interface ExportReport {
  format: string;
  out_path: string;
  exported_count: number;
  last_ts_ms?: number | null;
}

export interface McpInfoPayload {
  config_snippet: string;
  mosu_home: string;
  tools: { name: string; description: string }[];
}

export interface DetachedWindowRequest {
  kind: 'chat' | 'agent' | 'media' | 'reminder' | 'settings' | 'data';
  title?: string;
  source?: SourceKind;
  session_id?: string;
  message_id?: string;
  conversation_id?: string;
  media_url?: string;
  media_meta?: string;
}

export type PrimaryWorkspace =
  | 'home'
  | 'chat'
  | 'agent'
  | 'insights'
  | 'companion'
  | 'outer'
  | 'data'
  | 'settings';

export interface CacheBucketStat {
  id: string;
  label: string;
  path: string;
  bytes: number;
  file_count: number;
  cleanable: boolean;
  description: string;
}

export interface CacheStorageStats {
  total_bytes: number;
  cleanable_bytes: number;
  buckets: CacheBucketStat[];
}

export interface CacheCleanupReport {
  removed_files: number;
  reclaimed_bytes: number;
  summary: string;
}

export interface DiagnosticItem {
  id: string;
  title: string;
  status: 'ok' | 'warn' | 'err';
  detail: string;
  action_hint?: string | null;
  nav_target?: string | null;
}

export interface DiagnosticReport {
  checked_at_ms: number;
  ok_count: number;
  warn_count: number;
  err_count: number;
  items: DiagnosticItem[];
}

export interface MediaGalleryItem {
  message_id: string;
  session_id: string;
  source: SourceKind;
  kind: MediaKind;
  timestamp_ms: number;
  sender_name: string;
  is_self: boolean;
  md5?: string | null;
  local_path?: string | null;
  caption?: string | null;
}

export interface DuoMonthlyPoint {
  month: string;
  my_count: number;
  peer_count: number;
}

export interface DuoInteractionReport {
  source: SourceKind;
  session_id: string;
  title: string;
  total_messages: number;
  my_messages: number;
  peer_messages: number;
  my_chars: number;
  peer_chars: number;
  my_initiations: number;
  peer_initiations: number;
  my_avg_reply_secs?: number | null;
  peer_avg_reply_secs?: number | null;
  late_night_messages: number;
  active_days: number;
  peak_day?: string | null;
  peak_day_count: number;
  first_message_ts_ms?: number | null;
  last_message_ts_ms?: number | null;
  top_keywords: [string, number][];
  monthly: DuoMonthlyPoint[];
  kind_breakdown: [string, number][];
}

export type DiaryEvidence = Omit<ChatMessage, 'sender_id' | 'raw_type' | 'media'>;
export interface DiaryDay {
  date: string;
  total: number;
  wechat: number;
  qqnt: number;
  sessions: number;
  sent: number;
  messages: DiaryEvidence[];
  events: DiaryEvent[];
}

export interface DiaryEvent {
  label: string;
  evidence: DiaryEvidence;
}

export interface DiaryBasis {
  at: number;
  label: string;
  who: string;
  text: string;
  source: SourceKind | null;
  session: string;
  id: string;
}
export interface DiaryDraft {
  date: string;
  auto: boolean;
  created: number;
  paragraphs: { text: string; refs: number[] }[];
  basis: DiaryBasis[];
}
export interface DiaryTimer {
  enabled: boolean;
  since: string;
  style: string;
  hour: number;
  last: string;
}
export interface DiaryMemory {
  date: string;
  at: number;
  source: SourceKind;
  session: string;
  message: string;
  category: string;
  text: string;
}
export interface DiaryPeriod {
  key: string;
  start: string;
  end: string;
  dates: string[];
  shortened: number;
}
