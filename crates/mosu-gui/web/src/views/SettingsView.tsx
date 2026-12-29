import { useEffect, useState } from 'react';
import {
  Cpu,
  Lock,
  Moon,
  Power,
  RefreshCw,
  Save,
  Shield,
  Sun,
} from 'lucide-react';
import type { GlobalUiState, GuiConfig, GuiLlmConfig } from '@/types/mosu';
import { api } from '@/lib/ipc';
import { maskPath } from '@/lib/demo';
import { Button, Card, Input, PillBadge, SubTabs } from '@/components/ui';

export function SettingsView({
  ui,
  config,
  onConfigUpdated,
  onThemeChange,
  onDemoChange,
  onToggleLock,
  onToast,
}: {
  ui: GlobalUiState;
  config: GuiConfig;
  onConfigUpdated: (cfg: GuiConfig, nextUi?: GlobalUiState) => void;
  onThemeChange: (theme: 'light' | 'dark') => void;
  onDemoChange: (enabled: boolean) => void;
  onToggleLock: () => void;
  onToast: (msg: string) => void;
}) {
  const [subTab, setSubTab] = useState<'models' | 'appearance' | 'storage'>('models');
  const [llm, setLlm] = useState<GuiLlmConfig>(() => ({
    base_url: config.llm?.base_url ?? '',
    api_key: config.llm?.api_key ?? '',
    model: config.llm?.model ?? '',
    write_model: config.llm?.write_model ?? '',
    bot_model: config.llm?.bot_model ?? '',
    reply_model: config.llm?.reply_model ?? '',
    analytics_model: config.llm?.analytics_model ?? '',
    clone_model: config.llm?.clone_model ?? '',
    protocol: config.llm?.protocol ?? 'open_ai_chat',
    detected_models: config.llm?.detected_models ?? [],
  }));
  const [closeToTray, setCloseToTray] = useState(config.close_to_tray ?? true);
  const [autoSyncEnabled, setAutoSyncEnabled] = useState(config.auto_sync_enabled ?? true);
  const [autoSyncInterval, setAutoSyncInterval] = useState(config.auto_sync_interval_secs ?? 8);
  const [momentsDownloadMedia, setMomentsDownloadMedia] = useState(
    config.moments_download_media ?? true
  );
  const [detecting, setDetecting] = useState(false);
  const [saving, setSaving] = useState(false);

  useEffect(() => {
    setLlm({
      base_url: config.llm?.base_url ?? '',
      api_key: config.llm?.api_key ?? '',
      model: config.llm?.model ?? '',
      write_model: config.llm?.write_model ?? '',
      bot_model: config.llm?.bot_model ?? '',
      reply_model: config.llm?.reply_model ?? '',
      analytics_model: config.llm?.analytics_model ?? '',
      clone_model: config.llm?.clone_model ?? '',
      protocol: config.llm?.protocol ?? 'open_ai_chat',
      detected_models: config.llm?.detected_models ?? [],
    });
    setCloseToTray(config.close_to_tray ?? true);
    setAutoSyncEnabled(config.auto_sync_enabled ?? true);
    setAutoSyncInterval(config.auto_sync_interval_secs ?? 8);
    setMomentsDownloadMedia(config.moments_download_media ?? true);
  }, [config]);

  const handleSave = async (overrides?: {
    closeToTray?: boolean;
    autoSyncEnabled?: boolean;
    autoSyncInterval?: number;
    momentsDownloadMedia?: boolean;
  }) => {
    setSaving(true);
    try {
      const nextCfg: GuiConfig = {
        ...config,
        close_to_tray: overrides?.closeToTray ?? closeToTray,
        auto_sync_enabled: overrides?.autoSyncEnabled ?? autoSyncEnabled,
        auto_sync_interval_secs: overrides?.autoSyncInterval ?? autoSyncInterval,
        moments_download_media: overrides?.momentsDownloadMedia ?? momentsDownloadMedia,
        llm: {
          ...config.llm,
          ...llm,
        },
      };
      const nextUi = await api.saveConfig(nextCfg);
      onConfigUpdated(nextCfg, nextUi);
      onToast('配置已保存到 config.json');
    } catch (e) {
      onToast(String(e));
    } finally {
      setSaving(false);
    }
  };

  const detectedIds = (llm.detected_models ?? []).map((m) => m.id);

  return (
    <div className="flex h-full flex-col overflow-hidden bg-[var(--bg-canvas)]">
      <div className="flex shrink-0 items-center justify-between border-b border-[var(--divider)] bg-[var(--bg-card)] px-6 py-2.5">
        <SubTabs
          value={subTab}
          onChange={setSubTab}
          tabs={[
            { id: 'models', label: '模型接入与任务分配' },
            { id: 'appearance', label: '外观、托盘与隐私' },
            { id: 'storage', label: '存储路径与关于' },
          ]}
        />
      </div>

      <div className="flex-1 overflow-y-auto px-6 py-5">
        <div className="mx-auto max-w-4xl space-y-5">
          {subTab === 'models' && (
            <>
              <Card className="space-y-4 p-5">
                <div className="flex items-center justify-between">
                  <div className="flex items-center gap-2">
                    <Cpu className="h-4 w-4 text-[var(--accent-primary)]" />
                    <h3 className="font-serif-cjk text-base font-semibold">模型服务端点</h3>
                  </div>
                  <Button
                    variant="secondary"
                    size="xs"
                    disabled={detecting || ui.demo_mode}
                    onClick={async () => {
                      setDetecting(true);
                      try {
                        const models = await api.detectLlmModels(
                          llm.base_url || '',
                          llm.api_key || '',
                          llm.protocol || 'open_ai_chat'
                        );
                        setLlm((prev) => ({ ...prev, detected_models: models }));
                        onToast(`探测成功，共发现 ${models.length} 个可用模型`);
                      } catch (e) {
                        onToast(String(e));
                      } finally {
                        setDetecting(false);
                      }
                    }}
                  >
                    <RefreshCw className="h-3.5 w-3.5" />
                    {detecting ? '探测中…' : '检测端点与可用模型'}
                  </Button>
                </div>

                <div className="grid grid-cols-1 gap-3 md:grid-cols-2 text-xs">
                  <div className="space-y-1">
                    <label className="font-medium text-[var(--text-secondary)]">API Base URL</label>
                    <Input
                      value={ui.demo_mode ? '<脱敏端点地址>' : llm.base_url || ''}
                      disabled={ui.demo_mode}
                      onChange={(e) => setLlm((p) => ({ ...p, base_url: e.target.value }))}
                      placeholder="https://api.openai.com/v1 或 http://127.0.0.1:3008/v1"
                    />
                  </div>
                  <div className="space-y-1">
                    <label className="font-medium text-[var(--text-secondary)]">协议类型</label>
                    <select
                      value={llm.protocol || 'open_ai_chat'}
                      disabled={ui.demo_mode}
                      onChange={(e) => setLlm((p) => ({ ...p, protocol: e.target.value }))}
                      className="h-8 w-full rounded-lg border border-[var(--divider)] bg-[var(--bg-input)] px-2.5 text-xs"
                    >
                      <option value="open_ai_chat">OpenAI Chat Completions</option>
                      <option value="open_ai_responses">OpenAI Responses</option>
                      <option value="anthropic_messages">Anthropic Messages</option>
                      <option value="gemini_native">Gemini Native</option>
                    </select>
                  </div>
                  <div className="space-y-1 md:col-span-2">
                    <label className="font-medium text-[var(--text-secondary)]">API Key</label>
                    <Input
                      type="password"
                      value={ui.demo_mode ? '' : llm.api_key || ''}
                      disabled={ui.demo_mode}
                      onChange={(e) => setLlm((p) => ({ ...p, api_key: e.target.value }))}
                      placeholder={ui.demo_mode ? '<演示脱敏模式已隐藏 API Key>' : 'sk-...'}
                    />
                  </div>
                </div>
              </Card>

              <Card className="space-y-4 p-5">
                <h3 className="font-serif-cjk text-base font-semibold">按角色分配模型</h3>
                <datalist id="mosu-detected-models">
                  {detectedIds.map((id) => (
                    <option key={id} value={id} />
                  ))}
                </datalist>
                <div className="grid grid-cols-1 gap-3 md:grid-cols-2 text-xs">
                  {(
                    [
                      ['model', '默认 / 管家取证模型'],
                      ['write_model', '管家成文与总结模型'],
                      ['reply_model', '聊天回复建议模型'],
                      ['analytics_model', '数据分析洞察模型'],
                      ['bot_model', '数字分身沙盒模型'],
                      ['clone_model', '风格画像提炼模型'],
                    ] as const
                  ).map(([field, label]) => (
                    <div key={field} className="space-y-1">
                      <label className="font-medium text-[var(--text-secondary)]">{label}</label>
                      <Input
                        list="mosu-detected-models"
                        value={(llm[field] as string) || ''}
                        disabled={ui.demo_mode}
                        onChange={(e) => setLlm((p) => ({ ...p, [field]: e.target.value }))}
                        placeholder="留空则沿用默认模型"
                      />
                    </div>
                  ))}
                </div>
                <div className="flex justify-end pt-1">
                  <Button
                    variant="primary"
                    size="sm"
                    disabled={saving || ui.demo_mode}
                    onClick={() => void handleSave()}
                  >
                    <Save className="h-3.5 w-3.5" />
                    {saving ? '保存中…' : '保存模型配置'}
                  </Button>
                </div>
              </Card>
            </>
          )}

          {subTab === 'appearance' && (
            <>
              <Card className="space-y-4 p-5">
                <h3 className="font-serif-cjk text-base font-semibold">主题与脱敏</h3>
                <div className="flex flex-wrap items-center justify-between gap-3">
                  <div>
                    <div className="text-sm font-medium">界面外观（全窗口毫秒同步）</div>
                    <div className="text-xs text-[var(--text-muted)]">
                      浅色为暖灰绿纸面，深色为低饱和墨绿档案模式
                    </div>
                  </div>
                  <div className="flex gap-2">
                    <Button
                      variant={ui.theme === 'light' ? 'primary' : 'secondary'}
                      size="sm"
                      onClick={() => onThemeChange('light')}
                    >
                      <Sun className="h-3.5 w-3.5" />
                      浅色纸面
                    </Button>
                    <Button
                      variant={ui.theme === 'dark' ? 'primary' : 'secondary'}
                      size="sm"
                      onClick={() => onThemeChange('dark')}
                    >
                      <Moon className="h-3.5 w-3.5" />
                      深色墨绿
                    </Button>
                  </div>
                </div>

                <div className="flex flex-wrap items-center justify-between gap-3 border-t border-[var(--divider)] pt-4">
                  <div>
                    <div className="text-sm font-medium">演示脱敏显示</div>
                    <div className="text-xs text-[var(--text-muted)]">
                      共享屏幕前隐藏姓名、正文、本地路径，并硬拦截本地媒体加载与外发 AI 请求
                    </div>
                  </div>
                  <Button
                    variant={ui.demo_mode ? 'primary' : 'secondary'}
                    size="sm"
                    onClick={() => onDemoChange(!ui.demo_mode)}
                  >
                    <Shield className="h-3.5 w-3.5" />
                    {ui.demo_mode ? '脱敏已开启' : '脱敏已关闭'}
                  </Button>
                </div>
              </Card>

              <Card className="space-y-4 p-5">
                <h3 className="font-serif-cjk text-base font-semibold">系统托盘与快捷键</h3>
                <div className="flex flex-wrap items-center justify-between gap-3">
                  <div>
                    <div className="text-sm font-medium">点击主窗关闭按钮（×）时最小化到系统托盘</div>
                    <div className="text-xs text-[var(--text-muted)]">
                      开启后主窗关闭会驻留后台托盘并保持置顶提醒窗运行；右键托盘图标可随时彻底退出
                    </div>
                  </div>
                  <Button
                    variant={closeToTray ? 'primary' : 'secondary'}
                    size="sm"
                    onClick={() => {
                      const next = !closeToTray;
                      setCloseToTray(next);
                      void handleSave({ closeToTray: next });
                    }}
                  >
                    {closeToTray ? '已开启：最小化到托盘' : '已关闭：直接退出应用'}
                  </Button>
                </div>

                <div className="flex flex-wrap items-center justify-between gap-3 border-t border-[var(--divider)] pt-4">
                  <div>
                    <div className="text-sm font-medium">微信 WAL 后台准实时增量同步</div>
                    <div className="text-xs text-[var(--text-muted)]">
                      严格只读监听微信 .db 与 -wal 日志变化，自动增量解密合帧并无感刷新聊天与朋友圈
                    </div>
                  </div>
                  <div className="flex items-center gap-2">
                    <select
                      value={autoSyncInterval}
                      disabled={!autoSyncEnabled}
                      onChange={(e) => {
                        const sec = Number(e.target.value);
                        setAutoSyncInterval(sec);
                        void handleSave({ autoSyncInterval: sec });
                      }}
                      className="h-8 rounded-lg border border-[var(--divider)] bg-[var(--bg-input)] px-2 text-xs"
                    >
                      <option value={3}>每 3 秒检查</option>
                      <option value={5}>每 5 秒检查</option>
                      <option value={8}>每 8 秒检查</option>
                      <option value={15}>每 15 秒检查</option>
                      <option value={30}>每 30 秒检查</option>
                      <option value={60}>每 60 秒检查</option>
                    </select>
                    <Button
                      variant={autoSyncEnabled ? 'primary' : 'secondary'}
                      size="sm"
                      onClick={() => {
                        const next = !autoSyncEnabled;
                        setAutoSyncEnabled(next);
                        void handleSave({ autoSyncEnabled: next });
                      }}
                    >
                      {autoSyncEnabled ? '已开启实时同步' : '已暂停自动同步'}
                    </Button>
                  </div>
                </div>

                <div className="flex flex-wrap items-center justify-between gap-3 border-t border-[var(--divider)] pt-4">
                  <div>
                    <div className="text-sm font-medium">朋友圈图影自动下载并永久留存到本地仓</div>
                    <div className="text-xs text-[var(--text-muted)]">
                      优先从本机微信缓存解码；未命中时在 CDN 令牌有效期内自动解密落盘到 ~/.mosu/moments_media/，防止日后过期或好友删动态丢失
                    </div>
                  </div>
                  <Button
                    variant={momentsDownloadMedia ? 'primary' : 'secondary'}
                    size="sm"
                    onClick={() => {
                      const next = !momentsDownloadMedia;
                      setMomentsDownloadMedia(next);
                      void handleSave({ momentsDownloadMedia: next });
                    }}
                  >
                    {momentsDownloadMedia ? '已开启永久留存' : '仅使用本地缓存'}
                  </Button>
                </div>

                <div className="flex flex-wrap items-center justify-between gap-3 border-t border-[var(--divider)] pt-4">
                  <div className="flex flex-wrap items-center gap-3 text-xs text-[var(--text-secondary)]">
                    <PillBadge tone="neutral">Ctrl+K 命令面板</PillBadge>
                    <PillBadge tone="neutral">Ctrl+F 全局/会内检索</PillBadge>
                    <PillBadge tone="neutral">Ctrl+L 全窗口隐私遮挡</PillBadge>
                  </div>
                  <Button variant="secondary" size="sm" onClick={onToggleLock}>
                    <Lock className="h-3.5 w-3.5" />
                    立即遮挡全部窗口
                  </Button>
                </div>
              </Card>
            </>
          )}

          {subTab === 'storage' && (
            <Card className="space-y-4 p-5 text-xs">
              <h3 className="font-serif-cjk text-base font-semibold">本地数据与关于</h3>
              <div className="space-y-2 rounded-xl bg-[var(--bg-card-elevated)] p-4">
                <div className="flex justify-between gap-4">
                  <span className="text-[var(--text-muted)]">版本号</span>
                  <span className="font-mono-code font-medium">v{ui.version} (Tauri 2)</span>
                </div>
                <div className="flex justify-between gap-4">
                  <span className="text-[var(--text-muted)]">MOSU_HOME 目录</span>
                  <span className="font-mono-code break-all">
                    {maskPath(ui.mosu_home, ui.demo_mode)}
                  </span>
                </div>
                <div className="flex justify-between gap-4">
                  <span className="text-[var(--text-muted)]">当前索引文件</span>
                  <span className="font-mono-code break-all">
                    {maskPath(ui.index_path, ui.demo_mode)}
                  </span>
                </div>
              </div>
              <p className="leading-relaxed text-[var(--text-muted)]">
                墨溯 Mosu 坚持本地优先、原始聊天库严格只读、不注入第三方客户端、默认不启用自动回复。所有聊天索引、管家对话与个人笔记均存放在你的本机目录中。
              </p>
              <div className="pt-2">
                <Button variant="danger" size="sm" onClick={() => void api.quitApp()}>
                  <Power className="h-3.5 w-3.5" />
                  彻底退出墨溯 Mosu
                </Button>
              </div>
            </Card>
          )}
        </div>
      </div>
    </div>
  );
}
