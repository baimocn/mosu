import type { ArchiveFailure } from '../types/mosu';

const labels: Record<ArchiveFailure['reason'], string> = {
  missing_token: '微信未提供播放凭据',
  expired: '微信链接已过期',
  access_denied: '微信拒绝访问',
  unavailable: '微信暂未返回文件',
  rejected: '微信未接受下载请求',
  no_url: '缺少原文件链接',
  blocked_url: '不支持此媒体地址',
  oversize: '文件超过保存上限',
  rate_limited: '请求过于频繁',
  network: '网络连接失败',
  service: '微信服务暂时不可用',
  incomplete: '文件传输不完整',
  storage: '无法写入本地目录',
  decode: '暂时无法读取文件',
};

export function describeArchiveFailure(f: ArchiveFailure, enabled: boolean, now = Date.now()) {
  const text = labels[f.reason] ?? '尚未保存';
  const reason = f.http_status ? `${text} (HTTP ${f.http_status})` : text;
  const scheduled = enabled && f.retry_at_ms !== null;
  let next = '等待微信同步新链接';
  if (!enabled) next = '自动保存已暂停';
  else if (f.retry_at_ms !== null) {
    const time = new Date(f.retry_at_ms).toLocaleString('zh-CN', {
      month: 'numeric', day: 'numeric', hour: '2-digit', minute: '2-digit', hour12: false,
    });
    next = f.retry_at_ms <= now ? '等待重试' : `预计 ${time} 重试`;
  } else if (f.reason === 'oversize') next = '请在微信中另存';
  else if (f.reason === 'blocked_url') next = '请在微信中查看';
  return { reason, next, scheduled };
}
