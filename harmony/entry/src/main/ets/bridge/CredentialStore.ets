import { asset } from '@kit.AssetStoreKit';
import { util } from '@kit.ArkTS';

/** HarmonyOS Asset Store Kit 自动凭据存储；目标 SDK 的枚举名需在 DevEco 中确认 */
function encode(text: string): Uint8Array {
  return new util.TextEncoder().encodeInto(text);
}

function decode(bytes: Uint8Array): string {
  return util.TextDecoder.create('utf-8').decodeToString(bytes);
}

function aliasOf(user: string): string {
  return `topsap:${user}`;
}

export async function savePassword(user: string, password: string): Promise<void> {
  const query: asset.AssetMap = new Map();
  query.set(asset.Tag.ALIAS, encode(aliasOf(user)));
  const attrs: asset.AssetMap = new Map();
  attrs.set(asset.Tag.ALIAS, encode(aliasOf(user)));
  attrs.set(asset.Tag.SECRET, encode(password));
  attrs.set(asset.Tag.ACCESSIBILITY, asset.Accessibility.DEVICE_FIRST_UNLOCKED);
  try {
    await asset.add(attrs);
  } catch (_error) {
    await asset.remove(query);
    await asset.add(attrs);
  }
}

export async function loadPassword(user: string): Promise<string | null> {
  const query: asset.AssetMap = new Map();
  query.set(asset.Tag.ALIAS, encode(aliasOf(user)));
  try {
    const results = await asset.query(query);
    if (results.length === 0) {
      return null;
    }
    const secret = results[0].get(asset.Tag.SECRET) as Uint8Array | undefined;
    return secret ? decode(secret) : null;
  } catch (_error) {
    return null;
  }
}

export async function hasPassword(user: string): Promise<boolean> {
  const value = await loadPassword(user);
  return value !== null;
}

export async function deletePassword(user: string): Promise<void> {
  const query: asset.AssetMap = new Map();
  query.set(asset.Tag.ALIAS, encode(aliasOf(user)));
  try {
    await asset.remove(query);
  } catch (_error) {
    // 不存在时忽略
  }
}
