import { common, Want } from '@kit.AbilityKit';
import { webview } from '@kit.ArkWeb';
import { taskpool } from '@kit.ArkTS';
import topsap from 'libtopsap.so';
import { callCore } from './CoreWorker';
import {
  deletePassword,
  hasPassword,
  loadPassword,
  savePassword,
} from './CredentialStore';

function jsQuote(value: string): string {
  let out = '"';
  for (const ch of value) {
    if (ch === '\\') out += '\\\\';
    else if (ch === '"') out += '\\"';
    else if (ch === '\n') out += '\\n';
    else if (ch === '\r') out += '\\r';
    else if (ch === '\t') out += '\\t';
    else out += ch;
  }
  return `${out}"`;
}

/** ArkWeb 与 Rust 核心之间的桥接对象 */
export class TopSapBridge {
  private controller: webview.WebviewController | null = null;
  private context: common.UIAbilityContext | null = null;
  private dataDir: string = '';
  private started: boolean = false;
  private timer: number = -1;
  private currentUser: string = '';

  attach(context: common.UIAbilityContext, controller: webview.WebviewController, dataDir: string): void {
    this.context = context;
    this.controller = controller;
    this.dataDir = dataDir;
    topsap.init(dataDir);
    this.started = true;
    this.pollEvents();
  }

  detach(): void {
    this.started = false;
    if (this.timer >= 0) {
      clearTimeout(this.timer);
      this.timer = -1;
    }
    topsap.close();
  }

  invoke(id: string, command: string, argsJson: string): void {
    this.handleCommand(id, command, argsJson).catch((error: Error) => {
      this.reject(id, error.message || '原生调用失败');
    });
  }

  private async handleCommand(id: string, command: string, argsJson: string): Promise<void> {
    const args = JSON.parse(argsJson || '{}') as Record<string, Object>;
    if (command === 'load_password') {
      const value = await loadPassword(String(args.user || ''));
      this.resolve(id, value === null ? 'null' : jsQuote(value));
      return;
    }
    if (command === 'has_saved_password') {
      const exists = await hasPassword(String(args.user || ''));
      this.resolve(id, exists ? 'true' : 'false');
      return;
    }
    if (command === 'delete_password') {
      await deletePassword(String(args.user || ''));
      this.resolve(id, 'null');
      return;
    }
    if (command === 'open_url') {
      await this.openUrl(String(args.url || ''));
      this.resolve(id, 'null');
      return;
    }
    if (command === 'open_log_dir') {
      const dir = `${this.dataDir}/logs`;
      this.resolve(id, jsQuote(dir));
      return;
    }

    const form = command === 'connect' ? (args.form as Record<string, Object> | undefined) : undefined;
    const user = form ? String(form.user || '').trim() : '';
    const password = form ? String(form.password || '') : '';
    const remember = form ? Boolean(form.remember) : false;

    const raw = await taskpool.execute(callCore, command, argsJson) as string;
    const envelope = JSON.parse(raw) as Record<string, Object>;
    if (envelope.ok !== true) {
      this.reject(id, String(envelope.error || '核心调用失败'));
      return;
    }
    if (command === 'connect' && user.length > 0) {
      this.currentUser = user;
      if (remember && password.length > 0) await savePassword(user, password);
      else await deletePassword(user);
    } else if (command === 'change_password' && this.currentUser.length > 0) {
      await deletePassword(this.currentUser);
    } else if (command === 'change_password_for_login' || command === 'reset_password') {
      const target = String(args.user || '').trim();
      if (target.length > 0) await deletePassword(target);
    }
    const data = envelope.data === undefined ? null : envelope.data;
    this.resolve(id, JSON.stringify(data));
  }

  private pollEvents(): void {
    if (!this.started) return;
    const raw = topsap.pollEvent(0);
    if (raw) {
      this.handleEvent(raw);
    }
    this.timer = setTimeout(() => this.pollEvents(), 120);
  }

  private handleEvent(raw: string): void {
    let kind = '';
    try {
      const event = JSON.parse(raw) as Record<string, Object>;
      kind = String(event.kind || '');
    } catch (_error) {
      // 忽略格式异常的事件
    }
    if (kind === 'vpn_required') {
      // HarmonyOS 需通过 VPN ExtensionAbility 建立系统隧道后调用 attachVpn；详见 docs/ARCHITECTURE.md
    }
    this.controller?.runJavaScript(`window.__topsapEvent(${raw})`);
  }

  private async openUrl(url: string): Promise<void> {
    if (!this.context) throw new Error('上下文未初始化');
    if (!url.startsWith('http://') && !url.startsWith('https://')) {
      throw new Error('仅支持打开 HTTP/HTTPS 链接');
    }
    const want: Want = {
      action: 'ohos.want.action.viewData',
      uri: url,
    };
    await this.context.startAbility(want);
  }

  private resolve(id: string, payloadJson: string): void {
    this.controller?.runJavaScript(`window.__topsapResolve(${jsQuote(id)}, ${payloadJson})`);
  }

  private reject(id: string, message: string): void {
    this.controller?.runJavaScript(`window.__topsapReject(${jsQuote(id)}, ${jsQuote(message)})`);
  }
}
