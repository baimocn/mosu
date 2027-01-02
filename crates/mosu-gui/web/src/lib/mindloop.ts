import { invoke } from '@tauri-apps/api/core';
import { useCallback, useEffect, useState } from 'react';

export type MindLoopSubTab = 'today' | 'gigs' | 'mail' | 'mind';

export interface MindLoopProbeResult {
  online: boolean;
  endpoint: string;
  version?: string;
  privacy_ok?: boolean;
  mosu_dbs?: {
    index_db: boolean;
    diary_db: boolean;
    ai_db: boolean;
  };
  active_bots?: {
    global_enabled: boolean;
    xianyu_enabled: boolean;
    qq_enabled: boolean;
  };
  error?: string;
}

export interface MosuTelemetryDay {
  day: string;
  self_msg_count: number;
  peer_dm_count: number;
  group_msg_count: number;
  late_night_msgs: number;
  last_active_time: string;
  silent_streak_days: number;
  moments_count: number;
  computed_at: string;
}

export interface MosuTelemetryAlert {
  code: string;
  severity: 'warn' | 'info' | string;
  title: string;
  detail: string;
}

export interface MosuTelemetryResponse {
  ok: boolean;
  error?: string;
  days: MosuTelemetryDay[];
  alerts: MosuTelemetryAlert[];
  summary: {
    window_days: number;
    self_msg_total: number;
    group_msg_total?: number;
    late_night_total: number;
    moments_total?: number;
    current_silent_streak: number;
    computed_at?: string;
  };
}

export interface MosuInboxItem {
  source_key: string;
  source_kind: 'diary_draft' | 'memory_candidate' | 'chat_excerpt';
  title: string;
  date: string;
  content: string;
  preview: string;
  meta: Record<string, unknown>;
}

export interface MosuInboxResponse {
  ok: boolean;
  items: MosuInboxItem[];
  imported_count: number;
  errors: string[];
}

export interface MindLoopSummary {
  now: string;
  services: Record<string, string>;
  switches: {
    global_stopped: boolean;
    xianyu_stopped: boolean;
    qq_stopped: boolean;
  };
  latest_digest: {
    exists: boolean;
    filename: string;
    content: string;
    updated_at: string;
    recent_files: string[];
  };
  gaps: { id: number; topic: string; question: string; status: string; priority?: number }[];
  todos: { id: number; title: string; due_at?: string | null; status: string }[];
  ledger: {
    total_leads: number;
    blocked: number;
    active: number;
    done: number;
    paid_yuan: number;
    total_hours: number;
    hourly_yuan: number;
  };
  session_count: number;
  mind_core: Record<string, unknown>;
  privacy_audit: { ok: boolean; leaked_markers?: string[]; separate_files?: boolean };
  i23_reminder: {
    deadline: string;
    hours_left: number;
    sha256_ok: boolean;
    overall_ok: boolean;
  };
}

export interface MindLoopGigs {
  switches: {
    global_stopped: boolean;
    xianyu_stopped: boolean;
    qq_stopped: boolean;
  };
  ledger: MindLoopSummary['ledger'];
  sessions: {
    chat_id: string;
    buyer?: string;
    source?: string;
    status?: string;
    updated_at?: string;
    messages: { id: number; role: string; content: string; created_at: string }[];
  }[];
  leads: Record<string, unknown>[];
  catalog: {
    services?: {
      id: string;
      name: string;
      floor_yuan: number;
      typical_yuan?: string;
      notes?: string;
    }[];
  };
  qq_config: {
    private_mode?: string;
    group_passive_scan?: boolean;
    auto_reply_groups?: string[];
    webhook?: string;
  };
  work_rules: { id: number; category: string; rule_text: string; source: string; active?: number }[];
  work_deltas: {
    id: number;
    source: string;
    buyer_message: string;
    ai_reply: string;
    human_reply: string;
    distilled_rule: string;
    status: string;
    created_at: string;
  }[];
}

export interface DeliverablePptItem {
  name: string;
  stem: string;
  size_kb: number;
  updated_at: string;
  download_url: string;
  previews: string[];
}

export interface MailListItem {
  uid: string;
  subject: string;
  sender?: string;
  from?: string;
  date?: string;
  unseen?: boolean;
  reason?: string;
}

export interface SourceCitation {
  id: number;
  target_table: string;
  target_key: string;
  source_id: string | null;
  char_start: number | null;
  char_end: number | null;
  quote_text: string;
  provenance: 'user_verbatim' | 'objective_metric' | 'ai_inference' | string;
  note: string;
  created_at: string;
  source_title?: string | null;
  source_captured_at?: string | null;
  source_kind?: string | null;
}

export interface RawSourceMeta {
  source_id: string;
  source_kind: string;
  title: string;
  captured_at: string;
  sha256: string;
  byte_len: number;
  char_len: number;
  preview: string;
  origin_ref: string;
  metadata?: Record<string, unknown>;
  citation_count: number;
  created_at: string;
}

export interface RawSourceDetail extends RawSourceMeta {
  raw_text: string;
  recomputed_sha256: string;
  integrity_ok: boolean;
  citations: SourceCitation[];
}

export interface SelfDeltaItem {
  id: number;
  topic: string;
  ai_view: string;
  user_correction: string;
  distilled_rule: string;
  status: string;
  created_at: string;
}

export interface MindLoopMindPayload {
  snapshot: {
    chapters: {
      code: string;
      title: string;
      timespan: string;
      domain_focus: string;
      summary: string;
      mental_model_v: string;
      turning_point: string;
      status: string;
    }[];
    entities: {
      entity_key: string;
      alias: string;
      domain: string;
      circle: string;
      chapter_code: string;
      traits: string;
      relationship_status: string;
      boundary_note: string;
      key_memory: string;
    }[];
    beliefs: {
      id: number;
      belief_key: string;
      domain: string;
      version: number;
      statement: string;
      evidence: string;
      is_current: number;
      created_at: string;
    }[];
    guards?: {
      code: string;
      title: string;
      domain: string;
      old_assumption: string;
      new_principle: string;
      guard_action: string;
      hit_count: number;
    }[];
    detour_rules?: {
      code: string;
      title: string;
      domain: string;
      old_assumption: string;
      new_principle: string;
      guard_action: string;
      hit_count: number;
    }[];
    daily_slices?: {
      id: number;
      day: string;
      energy_level: number;
      mood_tag: string;
      say_do_gap: string;
      note: string;
      late_night_flag: number;
    }[];
    reflections?: {
      id: number;
      domain: string;
      raw_text: string;
      created_at: string;
    }[];
    self_deltas?: SelfDeltaItem[];
    pending_self_deltas?: number;
    raw_sources_count?: number;
    raw_sources?: RawSourceMeta[];
    citations?: Record<string, SourceCitation[]>;
  };
  public_work: Record<string, unknown>;
  status: Record<string, unknown>;
  privacy_audit: { ok: boolean; leaked_markers?: string[]; separate_files?: boolean };
}

function isTauriRuntime(): boolean {
  return typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window;
}

export const mindloopApi = {
  probe: async (): Promise<MindLoopProbeResult> => {
    if (!isTauriRuntime()) {
      return { online: false, endpoint: '', error: 'non-tauri' };
    }
    return invoke<MindLoopProbeResult>('mindloop_probe');
  },
  request: <T>(method: 'GET' | 'POST', path: string, body?: Record<string, unknown>) =>
    invoke<T>('mindloop_request', { method, path, body: body ?? null }),
  getSummary: () => mindloopApi.request<MindLoopSummary>('GET', '/api/cockpit/summary'),
  getTelemetry: (days = 14) =>
    mindloopApi.request<MosuTelemetryResponse>('GET', `/api/cockpit/mosu/telemetry?days=${days}`),
  getInbox: (limit = 20) =>
    mindloopApi.request<MosuInboxResponse>('GET', `/api/cockpit/mosu/inbox?limit=${limit}`),
  absorb: (payload: {
    source_key: string;
    target_kind: 'reflection' | 'belief' | 'todo' | 'gap' | 'dismissed';
    content?: string;
    domain?: string;
    title?: string;
    belief_key?: string;
    evidence?: string;
    source_kind?: string;
  }) =>
    mindloopApi.request<{ ok: boolean; already_imported?: boolean }>('POST', '/api/cockpit/mosu/absorb', payload),
  getGigs: () => mindloopApi.request<MindLoopGigs>('GET', '/api/cockpit/gigs'),
  toggleBot: (target: 'xianyu' | 'qq' | 'global', stopped: boolean) =>
    mindloopApi.request<{ ok: boolean }>('POST', '/api/cockpit/gigs/toggle', { target, stopped }),
  saveCatalog: (services: { id: string; floor_yuan: number }[]) =>
    mindloopApi.request<{ ok: boolean; changed: number }>('POST', '/api/cockpit/gigs/catalog', { services }),
  toggleWorkRule: (id: number, active: boolean) =>
    mindloopApi.request<{ ok: boolean }>('POST', '/api/cockpit/gigs/rule-toggle', { id, active }),
  listMail: (mode: 'important' | 'all' | 'unseen', limit = 15) =>
    mindloopApi.request<{ ok: boolean; items?: MailListItem[]; messages?: MailListItem[]; error?: string }>(
      'GET',
      `/api/cockpit/mail?mode=${mode}&limit=${limit}`
    ),
  readMail: (uid: string) =>
    mindloopApi.request<{ ok: boolean; message?: { subject?: string; sender?: string; from?: string; date?: string; body?: string; text?: string }; error?: string }>(
      'GET',
      `/api/cockpit/mail/read?uid=${encodeURIComponent(uid)}`
    ),
  tidyMail: (limit = 60) =>
    mindloopApi.request<{ ok: boolean; archived?: number; scanned?: number }>('POST', '/api/cockpit/mail/tidy', { limit }),
  sendMail: (payload: { to: string; subject: string; body: string; attachments?: string[] }) =>
    mindloopApi.request<{ ok: boolean }>('POST', '/api/cockpit/mail/send', payload),
  listPpts: () => mindloopApi.request<{ items: DeliverablePptItem[] }>('GET', '/api/cockpit/ppts'),
  buildPpt: (payload: { topic: string; theme: 'eco' | 'tech' | 'business'; use_llm?: boolean; render_preview?: boolean }) =>
    mindloopApi.request<{ ok: boolean; ppt: DeliverablePptItem }>('POST', '/api/cockpit/ppt/build', payload),
  getMind: (domain = 'all', query = '', includeHistory = false) => {
    const qs = new URLSearchParams({
      domain,
      query,
      history: includeHistory ? '1' : '0',
    });
    return mindloopApi.request<MindLoopMindPayload>('GET', `/api/cockpit/mind?${qs.toString()}`);
  },
  reflect: (text: string, domain = 'behavior') =>
    mindloopApi.request<{ ok: boolean; late_night?: boolean; triggered_guards?: { code: string; title: string; guard_action: string }[] }>(
      'POST',
      '/api/cockpit/mind/reflect',
      { text, domain }
    ),
  logSlice: (payload: { energy_level: number; mood_tag: string; say_do_gap: string; note: string }) =>
    mindloopApi.request<{ ok: boolean }>('POST', '/api/cockpit/mind/slice', payload),
  evolveBelief: (payload: { belief_key: string; domain: string; statement: string; evidence: string }) =>
    mindloopApi.request<{ ok: boolean }>('POST', '/api/cockpit/mind/belief', payload),
  sleepConsolidate: (use_llm = true) =>
    mindloopApi.request<{ ok: boolean }>('POST', '/api/cockpit/mind/sleep', { use_llm }),
  listSources: (query = '', kind = 'all', limit = 50) => {
    const qs = new URLSearchParams({ query, kind, limit: String(limit) });
    return mindloopApi.request<{ ok: boolean; items: RawSourceMeta[] }>(
      'GET',
      `/api/cockpit/mind/sources?${qs.toString()}`
    );
  },
  getSource: (sourceId: string) =>
    mindloopApi.request<{ ok: boolean; source: RawSourceDetail }>(
      'GET',
      `/api/cockpit/mind/source?id=${encodeURIComponent(sourceId)}`
    ),
  archiveSource: (payload: {
    raw_text: string;
    source_kind?: string;
    title?: string;
    origin_ref?: string;
  }) =>
    mindloopApi.request<{ ok: boolean; already_existed: boolean; source: RawSourceMeta }>(
      'POST',
      '/api/cockpit/mind/sources',
      payload
    ),
  submitDelta: (payload: {
    topic: string;
    ai_view: string;
    user_correction: string;
    target_table?: string;
    target_key?: string;
  }) =>
    mindloopApi.request<{ ok: boolean; source_id: string; delta: SelfDeltaItem }>(
      'POST',
      '/api/cockpit/mind/delta',
      payload
    ),
  listDeltas: (limit = 30) =>
    mindloopApi.request<{ ok: boolean; items: SelfDeltaItem[] }>(
      'GET',
      `/api/cockpit/mind/deltas?limit=${limit}`
    ),
  addTodo: (title: string, due_at?: string) =>
    mindloopApi.request<{ ok: boolean }>('POST', '/api/cockpit/ops/todo', { action: 'add', title, due_at }),
  doneTodo: (id: number) =>
    mindloopApi.request<{ ok: boolean }>('POST', '/api/cockpit/ops/todo', { action: 'done', id }),
  addGap: (topic: string, question: string) =>
    mindloopApi.request<{ ok: boolean }>('POST', '/api/cockpit/ops/gap', { topic, question }),
  runDigest: (use_llm = true) =>
    mindloopApi.request<{ ok: boolean }>('POST', '/api/cockpit/ops/digest', { send: false, use_llm }),
  deliverableDataUrl: (relPath: string) =>
    invoke<string>('mindloop_deliverable_data_url', { relPath }),
  openDeliverable: (relPath: string) =>
    invoke<void>('mindloop_open_deliverable', { relPath }),
};

export function useMindLoopProbe() {
  const [status, setStatus] = useState<MindLoopProbeResult>({
    online: false,
    endpoint: '',
  });
  const [checking, setChecking] = useState(false);

  const refresh = useCallback(async () => {
    setChecking(true);
    try {
      const res = await mindloopApi.probe();
      setStatus(res);
      return res;
    } catch (err) {
      const fallback: MindLoopProbeResult = {
        online: false,
        endpoint: '',
        error: String(err),
      };
      setStatus(fallback);
      return fallback;
    } finally {
      setChecking(false);
    }
  }, []);

  useEffect(() => {
    void refresh();
  }, [refresh]);

  return { status, checking, refresh };
}
