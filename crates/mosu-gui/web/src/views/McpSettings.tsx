import { useEffect, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { Button, Card } from '@/components/ui';

type Server = { id: string; name: string; executable: string; args: string[]; tools: unknown[] };
export function McpSettings({
  visible,
  blocked,
  onToast,
}: {
  visible: boolean;
  blocked: boolean;
  onToast: (s: string) => void;
}) {
  const [servers, setServers] = useState<Server[]>([]);
  const [name, setName] = useState('');
  const [executable, setExecutable] = useState('');
  const [args, setArgs] = useState('[]');
  const [busy, setBusy] = useState(false);
  useEffect(() => {
    if (!visible) return;
    let active = true;
    invoke<Server[]>('list_pi_mcp')
      .then((v) => {
        if (active) setServers(v);
      })
      .catch((e) => {
        if (active) onToast(String(e));
      });
    return () => {
      active = false;
    };
  }, [visible, onToast]);
  async function add() {
    let parsed: unknown;
    try {
      parsed = JSON.parse(args);
    } catch {
      onToast('参数应为 JSON 字符串数组');
      return;
    }
    if (!Array.isArray(parsed) || !parsed.every((v) => typeof v === 'string')) {
      onToast('参数应为 JSON 字符串数组');
      return;
    }
    setBusy(true);
    try {
      setServers(await invoke('add_pi_mcp', { name, executable, args: parsed }));
      setName('');
      setExecutable('');
      setArgs('[]');
    } catch (e) {
      onToast(String(e));
    } finally {
      setBusy(false);
    }
  }
  async function remove(id: string) {
    setBusy(true);
    try {
      setServers(await invoke('remove_pi_mcp', { id }));
    } catch (e) {
      onToast(String(e));
    } finally {
      setBusy(false);
    }
  }
  return (
    <Card className="space-y-4 p-5">
      <h3 className="font-semibold">MCP 工具服务</h3>
      <p className="text-sm text-[var(--text-muted)]">
        连接本机 stdio 服务。连接时会启动程序，调用每个工具前都需要确认。请勿在参数中填写密钥。
      </p>
      {servers.map((s) => (
        <div
          key={s.id}
          className="flex items-center justify-between gap-3 rounded border border-[var(--border)] p-3"
        >
          <div className="min-w-0">
            <div className="font-medium">
              {s.name} · {s.tools.length} 个工具
            </div>
            <div className="break-all text-xs text-[var(--text-muted)]">{s.executable}</div>
          </div>
          <Button size="sm" variant="secondary" disabled={busy} onClick={() => void remove(s.id)}>
            移除
          </Button>
        </div>
      ))}
      <div className="grid gap-2">
        <input
          className="rounded border border-[var(--border)] p-2"
          placeholder="服务名称"
          value={name}
          onChange={(e) => setName(e.target.value)}
        />
        <input
          className="rounded border border-[var(--border)] p-2"
          placeholder="可执行文件的绝对路径"
          value={executable}
          onChange={(e) => setExecutable(e.target.value)}
        />
        <input
          className="rounded border border-[var(--border)] p-2"
          aria-label="启动参数 JSON 数组"
          value={args}
          onChange={(e) => setArgs(e.target.value)}
        />
        <Button
          size="sm"
          disabled={blocked || busy || !name.trim() || !executable.trim()}
          onClick={() => void add()}
        >
          连接并添加
        </Button>
      </div>
    </Card>
  );
}
