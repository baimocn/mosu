import { useEffect, useState } from 'react';
import { FolderOpen, Lock, Moon, Power, Shield, Sun } from 'lucide-react';
import type { GlobalUiState, GuiConfig } from '@/types/mosu';
import { api, exportDirectory, pickDirectory } from '@/lib/ipc';
import { maskPath } from '@/lib/demo';
import { Button, Card, PillBadge } from '@/components/ui';
import { ModelSettings } from './ModelSettings';
import { WorkspaceSettings } from './WorkspaceSettings';
import { McpSettings } from './McpSettings';
import { ScheduledJobs } from './ScheduledJobs';
import { Server, SlidersHorizontal, Cpu, Palette, Info } from 'lucide-react';
const sections = [
  ['connect', '连接服务', Server],
  ['roles', '模型分配', Cpu],
  ['limits', '推理与用量', SlidersHorizontal],
  ['appearance', '外观与同步', Palette],
  ['workspace', '管家工作空间', Shield],
  ['storage', '存储与关于', Info],
] as const;
type Section = (typeof sections)[number][0];
export function SettingsView({
  ui,
  config,
  visible,
  showModels,
  onConfigUpdated,
  onThemeChange,
  onDemoChange,
  onToggleLock,
  onToast,
}: {
  visible: boolean;
  showModels?: number;
  ui: GlobalUiState;
  config: GuiConfig;
  onConfigUpdated: (cfg: GuiConfig, nextUi?: GlobalUiState) => void;
  onThemeChange: (theme: 'light' | 'dark') => void;
  onDemoChange: (enabled: boolean) => void;
  onToggleLock: () => void;
  onToast: (msg: string) => void;
}) {
  const [subTab, setSubTab] = useState<Section>('connect');
  useEffect(() => {
    if (showModels) setSubTab('connect');
  }, [showModels]);
  const closeToTray = config.close_to_tray;
  const autoSyncEnabled = config.auto_sync_enabled ?? true;
  const autoSyncInterval = config.auto_sync_interval_secs ?? 8;
  const momentsDownloadMedia = config.moments_download_media ?? true;
  const [choosingDirectory, setChoosingDirectory] = useState(false);
  const defaultDirectory = exportDirectory(config, ui.mosu_home);
  async function handleSave(patch: Partial<GuiConfig>) {
    try {
      const fresh = await api.getConfig();
      if ('export_dir' in patch && fresh.export_dir !== config.export_dir) {
        onConfigUpdated(fresh);
        onToast('其他窗口已修改导出目录，请核对后重试。');
        return;
      }
      const next = { ...fresh, ...patch };
      const state = await api.saveConfig(next, fresh);
      onConfigUpdated(await api.getConfig(), state);
      onToast('设置已保存');
    } catch (e) {
      onToast(String(e));
    }
  }
  async function chooseDirectory() {
    setChoosingDirectory(true);
    try {
      const next = await pickDirectory('选择默认导出目录', defaultDirectory);
      if (next && next !== defaultDirectory) await handleSave({ export_dir: next });
    } catch (e) {
      onToast('无法打开目录选择器，' + String(e));
    } finally {
      setChoosingDirectory(false);
    }
  }
  const modelPane = subTab !== 'appearance' && subTab !== 'storage' && subTab !== 'workspace';
  return (
    <div className="preferences">
      <nav aria-label="设置分类" className="pref-nav">
        {sections.map(([key, name, Icon]) => (
          <button
            type="button"
            key={key}
            aria-current={key === subTab ? 'page' : undefined}
            onClick={() => setSubTab(key)}
          >
            <Icon size={16} />
            {name}
          </button>
        ))}
      </nav>
      <div className="min-h-0 min-w-0 flex-1" hidden={!modelPane}>
        <ModelSettings
          visible={visible && modelPane}
          page={modelPane ? subTab : 'connect'}
          onPage={setSubTab}
          config={config}
          demo={ui.demo_mode}
          onUpdated={onConfigUpdated}
          onToast={onToast}
        />
      </div>
      {!modelPane && (
        <div className="flex-1 min-w-0 overflow-auto p-5">
          <div className="max-w-4xl mx-auto space-y-5">
            {subTab === 'workspace' && (
              <>
                <WorkspaceSettings
                  visible={visible}
                  blocked={ui.privacy_locked || ui.demo_mode}
                  onToast={onToast}
                />
                <McpSettings
                  visible={visible}
                  blocked={ui.privacy_locked || ui.demo_mode}
                  onToast={onToast}
                />
                <ScheduledJobs
                  visible={visible}
                  blocked={ui.privacy_locked || ui.demo_mode}
                  onToast={onToast}
                />
              </>
            )}
            {subTab === 'appearance' && (
              <>
                <Card className="space-y-4 p-5">
                  <h3 className="font-serif-cjk text-base font-semibold">主题与脱敏</h3>
                  <div className="flex flex-wrap items-center justify-between gap-3">
                    <div>
                      <div className="text-sm font-medium">界面外观</div>
                      <div className="text-xs text-[var(--text-muted)]">
                        浅色为「宣纸松烟」暖纸面，深色为「松烟夜砚」低饱和墨绿档案模式
                      </div>
                    </div>
                    <div className="flex gap-2">
                      <Button
                        variant={ui.theme === 'light' ? 'primary' : 'secondary'}
                        size="sm"
                        onClick={() => onThemeChange('light')}
                      >
                        <Sun className="h-3.5 w-3.5" />
                        宣纸浅色
                      </Button>
                      <Button
                        variant={ui.theme === 'dark' ? 'primary' : 'secondary'}
                        size="sm"
                        onClick={() => onThemeChange('dark')}
                      >
                        <Moon className="h-3.5 w-3.5" />
                        夜砚深色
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
                  <h3 className="font-serif-cjk text-base font-semibold">系统托盘与实时同步</h3>
                  <div className="flex flex-wrap items-center justify-between gap-3">
                    <div>
                      <div className="text-sm font-medium">
                        点击主窗关闭按钮（×）时最小化到系统托盘
                      </div>
                      <div className="text-xs text-[var(--text-muted)]">
                        开启后主窗关闭会驻留后台托盘并保持置顶提醒窗运行；右键托盘图标可随时彻底退出
                      </div>
                    </div>
                    <Button
                      variant={closeToTray ? 'primary' : 'secondary'}
                      size="sm"
                      onClick={() => {
                        const next = !closeToTray;
                        void handleSave({ close_to_tray: next });
                      }}
                    >
                      {closeToTray ? '已开启：最小化到托盘' : '已关闭：直接退出应用'}
                    </Button>
                  </div>

                  <div className="flex flex-wrap items-center justify-between gap-3 border-t border-[var(--divider)] pt-4">
                    <div>
                      <div className="text-sm font-medium">微信 WAL 后台准实时增量同步</div>
                      <div className="text-xs text-[var(--text-muted)]">
                        严格只读监听微信 .db 与 -wal
                        日志变化，自动增量解密合帧并无感刷新聊天与朋友圈
                      </div>
                    </div>
                    <div className="flex items-center gap-2">
                      <select
                        value={autoSyncInterval}
                        disabled={!autoSyncEnabled}
                        onChange={(e) => {
                          const sec = Number(e.target.value);
                          void handleSave({ auto_sync_interval_secs: sec });
                        }}
                        className="h-8 rounded-lg border border-[var(--divider)] bg-[var(--bg-input)] px-2 text-xs text-[var(--text-primary)]"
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
                          void handleSave({ auto_sync_enabled: next });
                        }}
                      >
                        {autoSyncEnabled ? '已开启实时同步' : '已暂停自动同步'}
                      </Button>
                    </div>
                  </div>

                  <div className="flex flex-wrap items-center justify-between gap-3 border-t border-[var(--divider)] pt-4">
                    <div>
                      <div className="text-sm font-medium">自动保存朋友圈图片和视频</div>
                      <div className="text-xs text-[var(--text-muted)]">
                        运行期间备份微信朋友圈缓存，并在同步后下载可用媒体。未同步或已过期的内容可能无法补存。
                      </div>
                    </div>
                    <Button
                      variant={momentsDownloadMedia ? 'primary' : 'secondary'}
                      size="sm"
                      onClick={() => {
                        const next = !momentsDownloadMedia;
                        void handleSave({ moments_download_media: next });
                      }}
                    >
                      {momentsDownloadMedia ? '已开启自动保存' : '已关闭自动保存'}
                    </Button>
                  </div>

                  <div className="flex flex-wrap items-center justify-between gap-3 border-t border-[var(--divider)] pt-4">
                    <div className="flex flex-wrap items-center gap-2 text-xs text-[var(--text-secondary)]">
                      <PillBadge tone="neutral">Ctrl+K 快捷命令</PillBadge>
                      <PillBadge tone="neutral">Ctrl+F 全文/会内检索</PillBadge>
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
                <section className="space-y-2 border-b border-[var(--divider)] pb-4">
                  <h4 className="text-sm font-medium">默认导出目录</h4>
                  <p className="break-all font-mono-code">
                    {maskPath(defaultDirectory, ui.demo_mode)}
                  </p>
                  <p className="text-[var(--text-muted)]">
                    聊天记录、管家运行记录、报告、日记和朋友圈将默认导出到这里。导出聊天时可临时更换目录。
                  </p>
                  <div className="flex flex-wrap gap-2">
                    <Button disabled={choosingDirectory} onClick={chooseDirectory}>
                      <FolderOpen size={15} />
                      选择目录
                    </Button>
                    {config.export_dir && (
                      <Button
                        variant="ghost"
                        disabled={choosingDirectory}
                        onClick={() => void handleSave({ export_dir: null })}
                      >
                        恢复默认目录
                      </Button>
                    )}
                  </div>
                </section>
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
                  墨溯 Mosu
                  坚持本地优先、原始聊天库严格只读、不注入第三方客户端、默认不启用自动回复。所有聊天索引、管家对话与个人笔记均存放在你的本机目录中。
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
      )}
    </div>
  );
}
