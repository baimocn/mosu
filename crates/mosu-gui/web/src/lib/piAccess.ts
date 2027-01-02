export type PiAccess = 'read_only' | 'ask' | 'edit';
export type PiTurnTier = 'plan' | 'confirm' | 'autonomous' | 'full';
export type PiTurnAccess = { mode: PiAccess; shell: boolean; tier?: PiTurnTier };
export type PiWorkspace = { id: string; path: string; access: PiAccess; shell: boolean };
export type PiWorkspaceRegistry = { workspaces: PiWorkspace[]; default_id: string | null };

export const piAccessLabels: Record<PiAccess, string> = {
  read_only: '只读',
  ask: '修改前确认',
  edit: '直接修改',
};

export const piTierOrder: PiTurnTier[] = ['plan', 'confirm', 'autonomous', 'full'];

export const piTierMeta: Record<
  PiTurnTier,
  { label: string; description: string; shortLabel: string; mode: PiAccess }
> = {
  plan: {
    label: '计划模式',
    shortLabel: '计划',
    description: '编辑前先出计划，只读不写入。',
    mode: 'read_only',
  },
  confirm: {
    label: '变更前确认',
    shortLabel: '变更前确认',
    description: '改文件前先问我，并展示变更预览。',
    mode: 'ask',
  },
  autonomous: {
    label: '自主模式',
    shortLabel: '自主',
    description: '目录内文件可直接改，高风险操作再问。',
    mode: 'edit',
  },
  full: {
    label: '完全访问',
    shortLabel: '完全访问',
    description: '减少确认次数；命令仍逐次确认。',
    mode: 'edit',
  },
};

export function pathWithin(path: string, root: string) {
  const normalize = (p: string) => p.replace(/\\/g, '/').replace(/\/+$/, '') || '/';
  const target = normalize(path);
  const base = normalize(root);
  return target === base || target.startsWith(base === '/' ? '/' : base + '/');
}

// Display the same most specific saved grant that the native host checks.
// The host canonicalizes paths and remains the authority for access decisions.
export function workspaceForPath(path: string | undefined, registry: PiWorkspaceRegistry | null) {
  if (!path || !registry) return undefined;
  return registry.workspaces
    .filter((w) => pathWithin(path, w.path))
    .sort((a, b) => b.path.length - a.path.length)[0];
}

export function derivePiTier(access: PiTurnAccess): PiTurnTier {
  if (access.tier === 'plan' || access.mode === 'read_only') return 'plan';
  if (access.tier === 'confirm' || access.mode === 'ask') return 'confirm';
  if (access.tier === 'full') return 'full';
  return 'autonomous';
}

export function turnAccessForTier(
  tier: PiTurnTier,
  currentShell: boolean
): PiTurnAccess {
  if (tier === 'plan') return { mode: 'read_only', shell: false, tier: 'plan' };
  if (tier === 'confirm') return { mode: 'ask', shell: currentShell, tier: 'confirm' };
  if (tier === 'autonomous') return { mode: 'edit', shell: currentShell, tier: 'autonomous' };
  return { mode: 'edit', shell: true, tier: 'full' };
}

export function tierAllowedByCap(
  tier: PiTurnTier,
  savedAccess: PiAccess | undefined,
  file: boolean
): boolean {
  if (file) return tier === 'plan';
  if (savedAccess === 'read_only') return tier === 'plan';
  if (savedAccess === 'ask') return tier === 'plan' || tier === 'confirm';
  return true;
}

export function effectivePiAccess(
  requested: PiTurnAccess,
  saved: PiWorkspace | undefined,
  file: boolean
): PiTurnAccess {
  const requestedTier = derivePiTier(requested);
  if (file) return { mode: 'read_only', shell: false, tier: 'plan' };
  const mode: PiAccess =
    requestedTier === 'plan' || saved?.access === 'read_only'
      ? 'read_only'
      : saved?.access === 'ask' && requested.mode === 'edit'
        ? 'ask'
        : requested.mode;
  let tier: PiTurnTier;
  if (mode === 'read_only') tier = 'plan';
  else if (mode === 'ask') tier = 'confirm';
  else tier = requestedTier === 'full' ? 'full' : 'autonomous';
  const shell = mode !== 'read_only' && requested.shell && (!saved || saved.shell);
  return { mode, shell, tier };
}
