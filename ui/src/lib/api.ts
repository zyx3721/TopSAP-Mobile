import { invoke, listen } from "../bridge";
import type {
  AppInfo,
  AppSettings,
  CaptchaDto,
  ConnectionProfile,
  EngineEvent,
  ForgetPasswordResult,
  LineProbe,
  LoginForm,
  ProfileStore,
  RoutePolicySnapshot,
  SessionSummary,
  Stats,
} from "../types/engine";

const call = <T>(cmd: string, args?: Record<string, unknown>): Promise<T> =>
  invoke<T>(cmd, args);

/** 前端唯一的能力边界：组件禁止直接调用原生桥 */
export const api = {
  appInfo: () => call<AppInfo>("app_info"),
  openUrl: (url: string) => call<void>("open_url", { url }),

  connect: (form: LoginForm) => call<SessionSummary>("connect", { form }),
  disconnect: () => call<void>("disconnect"),
  snapshot: () => call<Stats>("engine_snapshot"),
  sessionSummary: () => call<SessionSummary | null>("session_summary"),
  submitCaptcha: (code: string) => call<boolean>("submit_captcha", { code }),
  submitSms: (code: string) => call<boolean>("submit_sms", { code }),
  submitRouteConflict: (accept: boolean) =>
    call<boolean>("submit_route_conflict", { accept }),
  resendSms: () => call<number>("resend_sms"),
  changePassword: (oldPassword: string, newPassword: string) =>
    call<void>("change_password", { oldPassword, newPassword }),
  changePasswordForLogin: (
    gateway: string,
    port: number,
    user: string,
    oldPassword: string,
    newPassword: string,
  ) =>
    call<void>("change_password_for_login", {
      gateway,
      port,
      user,
      oldPassword,
      newPassword,
    }),
  fetchCaptcha: (gateway: string, port: number) =>
    call<CaptchaDto>("fetch_captcha", { gateway, port }),
  probeLines: (lines: string[], timeout: number) =>
    call<LineProbe[]>("probe_lines", { lines, timeout }),
  forgetPassword: (gateway: string, port: number, user: string, code: string, cookie: string) =>
    call<ForgetPasswordResult>("forget_password", { gateway, port, user, code, cookie }),
  resetPassword: (
    gateway: string,
    port: number,
    user: string,
    sms: string,
    newPassword: string,
    cookie: string,
  ) =>
    call<ForgetPasswordResult>("reset_password", {
      gateway,
      port,
      user,
      sms,
      newPassword,
      cookie,
    }),

  listConnections: () => call<ProfileStore>("list_connections"),
  saveConnection: (profile: ConnectionProfile) =>
    call<ConnectionProfile>("save_connection", { profile }),
  deleteConnection: (name: string) => call<void>("delete_connection", { name }),
  setActiveConnection: (name: string) => call<void>("set_active_connection", { name }),
  clearConnections: () => call<void>("clear_connections"),

  loadSettings: () => call<AppSettings>("load_settings"),
  saveSettings: (settings: AppSettings) => call<void>("save_settings", { settings }),
  routePolicy: () => call<RoutePolicySnapshot>("route_policy"),
  loadPassword: (user: string) => call<string | null>("load_password", { user }),
  hasSavedPassword: (user: string) => call<boolean>("has_saved_password", { user }),
  deletePassword: (user: string) => call<void>("delete_password", { user }),

  openLogDir: () => call<string>("open_log_dir"),

  onEngineEvent: (handler: (event: EngineEvent) => void): Promise<() => void> => {
    const unsubscribe = listen((event) => handler(event as EngineEvent));
    return Promise.resolve(unsubscribe);
  },
};
