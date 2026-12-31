import { createContext, useContext, useEffect, useState, type ReactNode } from 'react';
import { api } from '@/lib/ipc';
import type { GuiLlmConfig } from '@/types/mosu';
import type { ModelRoleField } from '@/lib/models';

type RouteStatus = {
  preview: Awaited<ReturnType<typeof api.previewModelRoutes>> | null;
  error: string;
  hidden: boolean;
};
const empty: RouteStatus = { preview: null, error: '', hidden: false };
const Routes = createContext<RouteStatus>(empty);

// Share the backend's sanitized resolution, never unsaved settings or credentials.
export function ModelRoutes({
  llm,
  hidden,
  children,
}: {
  llm?: GuiLlmConfig | null;
  hidden: boolean;
  children: ReactNode;
}) {
  const [status, setStatus] = useState<RouteStatus>(empty);
  useEffect(() => {
    let current = true;
    setStatus(empty);
    if (llm && !hidden) {
      api
        .previewModelRoutes(llm)
        .then((preview) => {
          if (current) setStatus({ ...empty, preview });
        })
        .catch((e) => {
          if (current) setStatus({ ...empty, error: String(e) });
        });
    }
    return () => {
      current = false;
    };
  }, [llm, hidden]);
  const visible = hidden
    ? { ...empty, hidden: true }
    : !llm
      ? { ...empty, error: '请先在设置中连接模型服务' }
      : status;
  return <Routes.Provider value={visible}>{children}</Routes.Provider>;
}

export function useModelRoutes() {
  return useContext(Routes);
}

export function RoleInfo({ field }: { field: ModelRoleField }) {
  const { preview, error, hidden } = useModelRoutes();
  if (hidden) return null;
  const role = preview?.roles.find((r) => r.role === field);
  const issue = error || role?.error;
  if (!issue && !role) return null;
  return (
    <p className="role-info" data-role={field} data-problem={!!issue}>
      {issue || [role?.provider, role?.model].join(' · ')}
    </p>
  );
}
