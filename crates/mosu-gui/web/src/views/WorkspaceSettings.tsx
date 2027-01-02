import { useEffect, useState } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { pickDirectory } from '@/lib/ipc';
import { Button, Card } from '@/components/ui';

type Access = 'read_only' | 'ask' | 'edit';
type Workspace = { id: string; path: string; access: Access; shell: boolean };
type Registry = { workspaces: Workspace[]; default_id: string | null };

export function WorkspaceSettings({
  visible,
  blocked,
  onToast,
}: {
  visible: boolean;
  blocked: boolean;
  onToast: (message: string) => void;
}) {
  const [data, setData] = useState<Registry | null>(null);
  const [busy, setBusy] = useState(false);
  useEffect(() => {
    if (!visible) return;
    let active = true;
    invoke<Registry>('list_pi_workspaces')
      .then((r) => {
        if (active) setData(r);
      })
      .catch((e) => {
        if (active) onToast(String(e));
      });
    return () => {
      active = false;
    };
  }, [visible, onToast]);
  async function run(action: () => Promise<Registry>) {
    if (busy) return;
    setBusy(true);
    try {
      setData(await action());
    } catch (e) {
      onToast(String(e));
    } finally {
      setBusy(false);
    }
  }
  async function add() {
    await run(async () => {
      const path = await pickDirectory('添加管家工作空间');
      return path
        ? invoke<Registry>('add_pi_workspace', { path })
        : invoke<Registry>('list_pi_workspaces');
    });
  }
  return (
    <Card className="space-y-4 p-5">
      <div className="flex flex-wrap items-center justify-between gap-3">
        <div>
          <h3 className="font-semibold">管家工作空间</h3>
          <p className="text-sm text-[var(--text-muted)]">
            设置可长期访问的目录及其操作权限。目录内容可发送给已配置的模型。
          </p>
        </div>
        <Button size="sm" disabled={blocked || busy} onClick={() => void add()}>
          添加目录
        </Button>
      </div>
      {data?.workspaces.length === 0 && (
        <p className="text-sm text-[var(--text-muted)]">
          尚未添加工作空间。临时访问仍可在对话中授权。
        </p>
      )}
      {data && (
        <label className="flex items-center gap-3 text-sm">
          默认工作空间
          <select
            className="rounded border border-[var(--border)] p-2"
            disabled={blocked || busy}
            value={data.default_id ?? ''}
            onChange={(e) => {
              const id = e.target.value || null;
              void run(() => invoke('default_pi_workspace', { id }));
            }}
          >
            <option value="">无</option>
            {data.workspaces.map((w) => (
              <option key={w.id} value={w.id}>
                {w.path}
              </option>
            ))}
          </select>
        </label>
      )}
      {data?.workspaces.map((w) => (
        <div key={w.id} className="space-y-3 rounded-lg border border-[var(--border)] p-4">
          <div className="break-all font-medium">{w.path}</div>
          <div className="flex flex-wrap items-center gap-3 text-sm">
            <label>
              文件权限{' '}
              <select
                className="rounded border border-[var(--border)] p-2"
                disabled={blocked || busy}
                value={w.access}
                onChange={(e) => {
                  const access = e.target.value as Access;
                  void run(() =>
                    invoke('update_pi_workspace', {
                      id: w.id,
                      access,
                      shell: access === 'read_only' ? false : w.shell,
                    })
                  );
                }}
              >
                <option value="read_only">只读</option>
                <option value="ask">修改前确认</option>
                <option value="edit">允许直接修改</option>
              </select>
            </label>
            <label className="flex items-center gap-2">
              <input
                type="checkbox"
                checked={w.shell}
                disabled={blocked || busy || w.access === 'read_only'}
                onChange={(e) => {
                  const shell = e.target.checked;
                  void run(() =>
                    invoke('update_pi_workspace', { id: w.id, access: w.access, shell })
                  );
                }}
              />
              启用命令，每次确认
            </label>
            <Button
              size="sm"
              variant="secondary"
              disabled={busy}
              onClick={() => void run(() => invoke('remove_pi_workspace', { id: w.id }))}
            >
              移除授权
            </Button>
          </div>
        </div>
      ))}
    </Card>
  );
}
