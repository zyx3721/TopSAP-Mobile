/** 浏览器预览与纯前端测试使用的模拟桥接实现 */

import type {
  AppInfo,
  AppSettings,
  EngineEvent,
  EnginePhase,
  LoginForm,
  ProfileStore,
  SessionSummary,
  Stats,
} from "../types/engine";
import { EMPTY_STATS } from "../types/engine";

const listeners = new Set<(event: unknown) => void>();
let phase: EnginePhase = "idle";
let stats: Stats = { ...EMPTY_STATS };
let summary: SessionSummary | null = null;
let timer: ReturnType<typeof setInterval> | null = null;
let pendingTimers: ReturnType<typeof setTimeout>[] = [];
let settings: AppSettings = {
  gateway: "vpn.example.com",
  port: 8443,
  user: "demo",
  remember: false,
  auto_reconnect: true,
  auto_reconnect_max_attempts: 5,
  auto_connect_on_start: false,
  theme: "system",
  disabled_routes: [],
};
let profiles: ProfileStore = {
  active: "办公室",
  connections: [
    {
      name: "办公室",
      login_way: "pwd",
      connect_type: 1,
      connect_select: true,
      connect_timeout: 3,
      lines: ["vpn.example.com:8443", "vpn2.example.com:8443"],
    },
    {
      name: "备用线路",
      login_way: "pwd",
      connect_type: 2,
      connect_select: false,
      connect_timeout: 5,
      lines: ["vpn3.example.com:8443"],
    },
  ],
};
const passwords = new Map<string, string>();

function emit(event: EngineEvent) {
  for (const listener of listeners) listener(event);
}

function log(message: string) {
  emit({ kind: "log", line: `[演示] ${message}` });
}

function setPhase(next: EnginePhase, detail: string) {
  phase = next;
  const labels: Record<EnginePhase, string> = {
    idle: "未连接",
    probing: "正在探测网关",
    captcha_pending: "等待验证码",
    sms_pending: "等待动态验证码",
    authenticating: "正在登录",
    creating_tun: "正在准备系统 VPN",
    handshaking: "正在建立隧道",
    configuring: "正在配置网络",
    connected: "已连接",
    reconnecting: "正在重连",
    disconnecting: "正在断开",
    failed: "连接失败",
  };
  emit({ kind: "state", state: next, label: labels[next], detail, abnormal: false });
}

function stopStats() {
  if (timer) clearInterval(timer);
  timer = null;
}

function clearTimers() {
  for (const item of pendingTimers) clearTimeout(item);
  pendingTimers = [];
}

function startStats() {
  stopStats();
  const startedAt = Date.now();
  timer = setInterval(() => {
    stats = {
      ...stats,
      duration_secs: Math.floor((Date.now() - startedAt) / 1000),
      bytes_up: stats.bytes_up + Math.floor(400 + Math.random() * 5000),
      bytes_down: stats.bytes_down + Math.floor(1200 + Math.random() * 12000),
      packets_up: stats.packets_up + 2,
      packets_down: stats.packets_down + 2,
      packets_in: stats.packets_in + 2,
      packets_out: stats.packets_out + 2,
    };
    emit({ kind: "stats", stats });
  }, 1000);
}

function sleep(ms: number) {
  return new Promise<void>((resolve) => {
    const handle = setTimeout(resolve, ms);
    pendingTimers.push(handle);
  });
}

function demoSummary(form: LoginForm): SessionSummary {
  return {
    user: form.user,
    vip: "10.88.0.12",
    mask: "255.255.255.0",
    dns1: "10.88.0.1",
    dns2: "10.88.0.2",
    routes: 2,
    hosts: 0,
    acl: 1,
    tunnel_type: 0,
    gateway: form.gateway,
    port: form.port ?? 443,
    gateway_version: "demo-1.0",
    login_info: {
      current_ip: "203.0.113.10",
      current_time: String(Math.floor(Date.now() / 1000)),
      previous_ip: "203.0.113.9",
      previous_time: String(Math.floor(Date.now() / 1000) - 86400),
      failed_ip: "",
      failed_time: "",
    },
    resources: [
      {
        name: "内部 OA",
        url: "https://oa.intra.example.com/",
        group: "办公",
        module: "web",
      },
      {
        name: "GitLab",
        url: "https://git.intra.example.com/",
        group: "研发",
        module: "web",
      },
      {
        name: "数据中心",
        url: "https://ops.intra.example.com/",
        group: "运维",
        module: "web",
      },
    ],
  };
}

function asRecord(value: unknown): Record<string, unknown> {
  return value && typeof value === "object" ? (value as Record<string, unknown>) : {};
}

export function mockListen(handler: (event: unknown) => void): () => void {
  listeners.add(handler);
  handler({
    kind: "state",
    state: phase,
    label: phase === "connected" ? "已连接" : "未连接",
    detail: "",
    abnormal: false,
  } satisfies EngineEvent);
  return () => {
    listeners.delete(handler);
  };
}

export async function mockInvoke<T>(command: string, rawArgs?: Record<string, unknown>): Promise<T> {
  const args = asRecord(rawArgs);
  let result: unknown = null;

  switch (command) {
    case "app_info":
      result = {
        version: "0.1.0",
        platform: "android",
        arch: "arm64",
        elevated: false,
      } satisfies AppInfo;
      break;

    case "connect": {
      const form = asRecord(args.form) as unknown as LoginForm;
      clearTimers();
      setPhase("probing", "正在探测网关");
      log("演示模式：开始连接");
      await sleep(180);
      setPhase("authenticating", "正在登录");
      await sleep(220);
      setPhase("creating_tun", "正在准备系统 VPN");
      await sleep(180);
      setPhase("handshaking", "正在建立隧道");
      await sleep(220);
      setPhase("configuring", "正在配置网络");
      await sleep(160);
      summary = demoSummary(form);
      stats = { ...EMPTY_STATS, vip: summary.vip, routes: summary.routes };
      setPhase("connected", "");
      startStats();
      settings = {
        ...settings,
        gateway: form.gateway,
        port: form.port ?? 443,
        user: form.user,
        remember: Boolean(form.remember),
      };
      if (form.remember) passwords.set(form.user, form.password);
      else passwords.delete(form.user);
      result = summary;
      break;
    }

    case "disconnect":
      clearTimers();
      stopStats();
      setPhase("disconnecting", "正在断开");
      await sleep(120);
      summary = null;
      stats = { ...EMPTY_STATS };
      setPhase("idle", "");
      result = null;
      break;

    case "engine_snapshot":
      result = stats;
      break;

    case "session_summary":
      result = summary;
      break;

    case "submit_captcha":
    case "submit_sms":
    case "submit_route_conflict":
      result = true;
      break;

    case "resend_sms":
      result = 60;
      break;

    case "fetch_captcha":
      result = { png_base64: "DEMO", cookie: "demo-cookie" };
      break;

    case "forget_password":
      result = { target: "demo@example.com", need_sms: true, cookie: "demo-cookie" };
      break;

    case "reset_password":
      result = { target: "demo@example.com", need_sms: false, cookie: "demo-cookie" };
      break;

    case "change_password":
      result = null;
      break;

    case "change_password_for_login":
      result = null;
      break;

    case "probe_lines": {
      const lines = Array.isArray(args.lines) ? (args.lines as string[]) : [];
      result = lines.map((line, index) => {
        const [host, port] = line.split(":");
        return {
          line,
          host: host ?? "",
          port: Number(port ?? 443),
          latency_ms: 28 + index * 37,
          ok: true,
        };
      });
      break;
    }

    case "list_connections":
      result = profiles;
      break;

    case "save_connection": {
      const profile = asRecord(args.profile) as unknown as ProfileStore["connections"][number];
      const index = profiles.connections.findIndex((item) => item.name === profile.name);
      if (index >= 0) profiles.connections[index] = profile;
      else profiles.connections.push(profile);
      if (!profiles.active) profiles.active = profile.name;
      result = profile;
      break;
    }

    case "delete_connection": {
      const name = String(args.name ?? "");
      profiles = {
        ...profiles,
        connections: profiles.connections.filter((item) => item.name !== name),
      };
      if (profiles.active === name) profiles.active = profiles.connections[0]?.name ?? "";
      result = null;
      break;
    }

    case "set_active_connection": {
      profiles = { ...profiles, active: String(args.name ?? "") };
      result = null;
      break;
    }

    case "clear_connections":
      profiles = { active: "", connections: [] };
      result = null;
      break;

    case "load_settings":
      result = settings;
      break;

    case "save_settings": {
      const next = asRecord(args.settings) as unknown as AppSettings;
      settings = { ...settings, ...next };
      result = null;
      break;
    }

    case "route_policy":
      result = {
        routes: [
          { dest: "10.88.0.0", mask: "255.255.255.0", prefix: 24, enabled: true },
          { dest: "192.168.50.0", mask: "255.255.255.0", prefix: 24, enabled: true },
        ],
        online: phase === "connected",
        source: summary ? "session" : "cache",
      };
      break;

    case "load_password":
      result = passwords.get(String(args.user ?? "")) ?? null;
      break;

    case "has_saved_password":
      result = passwords.has(String(args.user ?? ""));
      break;

    case "delete_password":
      passwords.delete(String(args.user ?? ""));
      result = null;
      break;

    case "open_url":
      log(`打开资源 ${String(args.url ?? "")}`);
      result = null;
      break;

    case "open_log_dir":
      result = "/demo/logs";
      break;

    default:
      throw new Error(`演示模式不支持命令：${command}`);
  }

  return result as T;
}
