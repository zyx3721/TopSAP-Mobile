/** 统一原生桥接：Android / iOS / HarmonyOS 共用请求与事件协议 */

import { mockInvoke, mockListen } from "./mock";

export type BridgeEventHandler = (payload: unknown) => void;

interface NativeInvokeBridge {
  invoke?: (id: string, command: string, argsJson: string) => void;
}

declare global {
  interface Window {
    TopSAPBridge?: NativeInvokeBridge;
    webkit?: {
      messageHandlers?: {
        topsap?: {
          postMessage: (message: unknown) => void;
        };
      };
    };
    __topsapResolve?: (id: string, dataJson: unknown) => void;
    __topsapReject?: (id: string, error: string) => void;
    __topsapEvent?: (eventJson: unknown) => void;
  }
}

interface PendingRequest {
  resolve: (value: unknown) => void;
  reject: (reason: Error) => void;
}

const pending = new Map<string, PendingRequest>();
const listeners = new Set<BridgeEventHandler>();
let initialized = false;
let sequence = 0;

function parsePayload<T>(value: unknown): T {
  if (typeof value === "string") {
    if (!value) return null as T;
    return JSON.parse(value) as T;
  }
  return value as T;
}

function ensureGlobals() {
  if (initialized || typeof window === "undefined") return;
  initialized = true;
  window.__topsapResolve = (id, dataJson) => {
    const request = pending.get(id);
    if (!request) return;
    pending.delete(id);
    try {
      request.resolve(parsePayload(dataJson));
    } catch {
      request.reject(new Error("原生返回数据格式错误"));
    }
  };
  window.__topsapReject = (id, error) => {
    const request = pending.get(id);
    if (!request) return;
    pending.delete(id);
    request.reject(new Error(error || "原生调用失败"));
  };
  window.__topsapEvent = (eventJson) => {
    try {
      const event = parsePayload(eventJson);
      for (const listener of listeners) listener(event);
    } catch {
      // 忽略格式异常的事件，避免阻断后续事件推送
    }
  };
}

type NativeTransport = "android" | "ios" | null;

function nativeTransport(): NativeTransport {
  if (typeof window === "undefined") return null;
  if (window.TopSAPBridge && typeof window.TopSAPBridge.invoke === "function") {
    return "android";
  }
  if (window.webkit?.messageHandlers?.topsap) return "ios";
  return null;
}

export function isNativeBridgeAvailable(): boolean {
  return nativeTransport() !== null;
}

function isMockAllowed(): boolean {
  const env = import.meta.env as Record<string, string | boolean | undefined>;
  return env.DEV === true || env.VITE_MOCK === "1";
}

/** 调用原生能力；无原生桥时在开发/显式 mock 模式下回退到演示实现 */
export function invoke<T>(command: string, args?: Record<string, unknown>): Promise<T> {
  ensureGlobals();
  const transport = nativeTransport();
  if (!transport) {
    if (isMockAllowed()) return mockInvoke<T>(command, args);
    return Promise.reject(new Error("原生桥接不可用，请通过移动客户端运行"));
  }
  const id = `${Date.now()}-${++sequence}`;
  return new Promise<T>((resolve, reject) => {
    pending.set(id, {
      resolve: resolve as (value: unknown) => void,
      reject,
    });
    try {
      if (transport === "android") {
        window.TopSAPBridge?.invoke?.(id, command, JSON.stringify(args ?? {}));
      } else {
        window.webkit?.messageHandlers?.topsap?.postMessage({
          id,
          command,
          args: args ?? {},
        });
      }
    } catch (error) {
      pending.delete(id);
      reject(error instanceof Error ? error : new Error(String(error)));
    }
  });
}

/** 订阅原生事件；开发环境无原生桥时使用模拟事件 */
export function listen(handler: BridgeEventHandler): () => void {
  ensureGlobals();
  if (!nativeTransport() && isMockAllowed()) {
    return mockListen(handler);
  }
  listeners.add(handler);
  return () => {
    listeners.delete(handler);
  };
}
