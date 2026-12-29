const ALIASES = [
  '林清禾',
  '陈明远',
  '周砚',
  '沈青',
  '陆知行',
  '苏安然',
  '顾怀瑾',
  '许景行',
  '程锦书',
  '白墨竹',
];

function fnv1a(input: string): number {
  let hash = 2166136261;
  for (let i = 0; i < input.length; i++) {
    hash ^= input.charCodeAt(i);
    hash = Math.imul(hash, 16777619);
  }
  return hash >>> 0;
}

export function maskName(name: string, enabled: boolean): string {
  if (!enabled || !name.trim() || name === '我') return name;
  const h = fnv1a(name);
  const alias = ALIASES[h % ALIASES.length];
  return `${alias} #${String(h % 97).padStart(2, '0')}`;
}

export function maskContent(text: string, enabled: boolean): string {
  if (!enabled || !text) return text;
  let out = '';
  let kept = 0;
  for (const ch of text) {
    if (ch === '\n' || ch === '\r' || ch === ' ') {
      out += ch;
      continue;
    }
    if (kept < 2) {
      out += ch;
      kept++;
    } else if (/[\u4e00-\u9fff]/.test(ch)) {
      out += '▪';
    } else if (/[0-9]/.test(ch)) {
      out += '•';
    } else if (/[a-zA-Z]/.test(ch)) {
      out += '•';
    } else {
      out += ch;
    }
  }
  return out;
}

export function maskPath(path: string, enabled: boolean): string {
  if (!enabled || !path) return path;
  return '<本地脱敏路径>';
}
