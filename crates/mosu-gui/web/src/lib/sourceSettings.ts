import type { GuiConfig } from '@/types/mosu';

const wechat = ['db_path', 'key_hex', 'passphrase', 'img_key_hex'] as const;
const qq = ['qqnt_db_path', 'qqnt_key'] as const;
export type SourceAction = 'wx' | 'qq' | 'rebuild';
export type SourceFields = Pick<GuiConfig, (typeof wechat)[number] | (typeof qq)[number]>;

export function sourceFields(config: SourceFields): SourceFields {
  const { db_path, key_hex, passphrase, img_key_hex, qqnt_db_path, qqnt_key } = config;
  return { db_path, key_hex, passphrase, img_key_hex, qqnt_db_path, qqnt_key };
}

// Compare what the form was initialized with, separately from the snapshot
// guarded by the backend lock during save. A QQ sync never submits WeChat fields.
export function sourcePatch(
  action: SourceAction,
  base: SourceFields,
  latest: SourceFields,
  form: SourceFields
): SourceFields {
  const fields = action === 'wx' ? wechat : action === 'qq' ? qq : [...wechat, ...qq];
  for (const field of fields) {
    if ((base[field] ?? null) !== (latest[field] ?? null)) {
      throw new Error('其他窗口已更新数据源配置。已暂停同步，请先核对或重新载入。');
    }
  }
  const patch: SourceFields = {};
  for (const field of fields) {
    if (field === 'passphrase') continue;
    const value = form[field]?.trim() || null;
    if (field === 'key_hex' && !base.key_hex && base.passphrase) {
      patch.passphrase = value;
    } else {
      patch[field] = value;
    }
  }
  return patch;
}
