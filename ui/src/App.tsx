import { useCallback, useEffect, useRef, useState } from "react";
import { useQuery, useQueryClient } from "@tanstack/react-query";
import {
  Languages,
  LayoutGrid,
  Moon,
  ScrollText,
  Settings2,
  Sun,
  Wifi,
} from "lucide-react";
import { toast, Toaster } from "sonner";

import { CaptchaDialog } from "./components/CaptchaDialog";
import { SmsDialog } from "./components/SmsDialog";
import { IconButton, Logo, StatusDot, cn } from "./components/ui";
import {
  submitCaptcha,
  submitSms,
  useConnect,
  useDisconnect,
} from "./hooks/useConnection";
import { useEngineEvents } from "./hooks/useEngineEvents";
import { api } from "./lib/api";
import { useI18n } from "./lib/i18n";
import { queryKeys } from "./lib/query";
import { applyTheme } from "./lib/theme";
import { ConnectPage } from "./pages/ConnectPage";
import { LogsPage } from "./pages/LogsPage";
import { SessionPage } from "./pages/SessionPage";
import { SettingsPage } from "./pages/SettingsPage";
import type {
  ConnectOptions,
  LoginForm,
  SessionSummary,
  ThemeMode,
} from "./types/engine";

type PageId = "connect" | "session" | "logs" | "settings";

function splitLine(line: string): { host: string; port: number } {
  const index = line.lastIndexOf(":");
  if (index <= 0) return { host: line, port: 443 };
  const host = line.slice(0, index).replace(/^\[|\]$/g, "");
  const port = Number(line.slice(index + 1));
  return { host, port: Number.isInteger(port) && port > 0 ? port : 443 };
}

export default function App() {
  const { t, lang, toggleLang } = useI18n();
  const queryClient = useQueryClient();
  const engine = useEngineEvents();
  const [page, setPage] = useState<PageId>("connect");
  const [summary, setSummary] = useState<SessionSummary | null>(null);
  const [everConnected, setEverConnected] = useState(false);
  const [resolvedTheme, setResolvedTheme] = useState<"dark" | "light">("dark");
  const autoTried = useRef(false);

  const connect = useConnect();
  const disconnect = useDisconnect();

  const infoQuery = useQuery({ queryKey: queryKeys.appInfo, queryFn: api.appInfo });
  const settingsQuery = useQuery({
    queryKey: queryKeys.settings,
    queryFn: api.loadSettings,
  });
  const connectionsQuery = useQuery({
    queryKey: queryKeys.connections,
    queryFn: api.listConnections,
  });

  const themeMode: ThemeMode = settingsQuery.data?.theme ?? "system";

  useEffect(() => {
    const media = window.matchMedia("(prefers-color-scheme: light)");
    const cleanup = applyTheme(themeMode);
    const resolve = () => {
      setResolvedTheme(
        themeMode === "system" ? (media.matches ? "light" : "dark") : themeMode,
      );
    };
    resolve();
    media.addEventListener("change", resolve);
    return () => {
      cleanup();
      media.removeEventListener("change", resolve);
    };
  }, [themeMode]);

  useEffect(() => {
    if (engine.phase === "idle" || engine.phase === "failed") setSummary(null);
  }, [engine.phase]);

  useEffect(() => {
    if (engine.phase === "connected") setEverConnected(true);
  }, [engine.phase]);

  useEffect(() => {
    if (engine.phase !== "connected" || summary) return;
    let cancelled = false;
    api
      .sessionSummary()
      .then((data) => {
        if (!cancelled && data) setSummary(data);
      })
      .catch(() => {});
    return () => {
      cancelled = true;
    };
  }, [engine.phase, summary]);

  const handleConnect = useCallback(
    (form: LoginForm, options?: ConnectOptions) => {
      setPage("connect");
      connect.mutate(
        { form, ...options },
        {
          onSuccess: (nextSummary) => {
            if (nextSummary.routes > 0) setSummary(nextSummary);
          },
        },
      );
    },
    [connect],
  );

  useEffect(() => {
    if (autoTried.current) return;
    const settings = settingsQuery.data;
    const store = connectionsQuery.data;
    if (!settings || !store || connectionsQuery.isLoading) return;
    autoTried.current = true;
    if (!settings.auto_connect_on_start || !settings.user.trim() || !settings.remember) {
      return;
    }
    const active =
      store.connections.find((item) => item.name === store.active) ??
      store.connections[0];
    if (!active) return;
    const first = splitLine(active.lines[0] ?? settings.gateway);
    api
      .loadPassword(settings.user)
      .then((password) => {
        if (!password) return;
        handleConnect(
          {
            gateway: first.host,
            port: first.port,
            user: settings.user,
            password,
            remember: true,
            lines: active.lines,
            connect_type: active.connect_type,
            connect_timeout: active.connect_timeout,
          },
          { passwordAutoFilled: true },
        );
      })
      .catch(() => {});
  }, [
    settingsQuery.data,
    connectionsQuery.data,
    connectionsQuery.isLoading,
    handleConnect,
  ]);

  const toggleTheme = useCallback(() => {
    const current = settingsQuery.data;
    if (!current) return;
    const next: ThemeMode = resolvedTheme === "dark" ? "light" : "dark";
    const updated = { ...current, theme: next };
    queryClient.setQueryData(queryKeys.settings, updated);
    applyTheme(next);
    void api.saveSettings(updated).catch(() => {
      toast.error(t("保存主题偏好失败"));
    });
  }, [resolvedTheme, settingsQuery.data, queryClient, t]);

  const handleDisconnect = useCallback(() => {
    disconnect.mutate(undefined, { onSuccess: () => setSummary(null) });
  }, [disconnect]);

  const version = infoQuery.data ? `v${infoQuery.data.version}` : "";
  const statusLabel =
    engine.phase === "connected" ? t("已连接") : t(engine.label);

  const tabs: Array<{ id: PageId; label: string; icon: typeof Wifi }> = [
    { id: "connect", label: t("连接"), icon: Wifi },
    { id: "session", label: t("会话"), icon: LayoutGrid },
    { id: "logs", label: t("日志"), icon: ScrollText },
    { id: "settings", label: t("设置"), icon: Settings2 },
  ];

  return (
    <div className="flex min-h-dvh flex-col bg-bg text-text">
      <header
        className="sticky top-0 z-30 border-b border-border bg-surface/85 backdrop-blur-xl"
        style={{ paddingTop: "env(safe-area-inset-top)" }}
      >
        <div className="mx-auto flex w-full max-w-2xl items-center gap-2 px-4 py-3">
          <Logo className="h-8 w-8 shrink-0" />
          <div className="min-w-0 flex-1">
            <div className="flex items-center gap-1.5">
              <span className="truncate text-sm font-semibold">TopSAP</span>
              <StatusDot
                phase={engine.phase}
                everConnected={everConnected}
                abnormalDisconnect={engine.abnormalDisconnect}
              />
              <span className="truncate text-[11px] text-muted">{statusLabel}</span>
            </div>
            <div className="truncate font-mono text-[10px] text-faint">
              {engine.stats.vip
                ? `${t("虚拟 IP：")}${engine.stats.vip}`
                : version
                  ? `${t("版本")} ${version}`
                  : "Mobile"}
            </div>
          </div>
          <IconButton
            label={resolvedTheme === "dark" ? t("切换到浅色主题") : t("切换到深色主题")}
            onClick={toggleTheme}
          >
            {resolvedTheme === "dark" ? (
              <Sun className="h-4 w-4" />
            ) : (
              <Moon className="h-4 w-4" />
            )}
          </IconButton>
          <IconButton
            label={lang === "zh" ? t("切换到英文") : t("切换到中文")}
            onClick={toggleLang}
          >
            <Languages className="h-4 w-4" />
          </IconButton>
        </div>
      </header>

      <main
        className="mx-auto flex w-full max-w-2xl flex-1 flex-col gap-4 px-4 pt-4"
        style={{ paddingBottom: "calc(6.25rem + env(safe-area-inset-bottom))" }}
      >
        {page === "connect" ? (
          <ConnectPage
            engine={engine}
            session={summary}
            everConnected={everConnected}
            connecting={connect.isPending}
            onConnect={handleConnect}
            onDisconnect={handleDisconnect}
            onOpenSession={() => setPage("session")}
          />
        ) : null}
        {page === "session" ? (
          <SessionPage
            session={summary}
            stats={engine.stats}
            detail={engine.detail}
          />
        ) : null}
        {page === "logs" ? <LogsPage logs={engine.logs} onClear={engine.clearLogs} /> : null}
        {page === "settings" ? <SettingsPage /> : null}
      </main>

      <nav
        className="fixed inset-x-0 bottom-0 z-40 border-t border-border bg-surface/92 backdrop-blur-xl"
        style={{ paddingBottom: "env(safe-area-inset-bottom)" }}
      >
        <div className="mx-auto flex w-full max-w-2xl items-stretch justify-around gap-1 px-2 py-1.5">
          {tabs.map((item) => {
            const Icon = item.icon;
            const active = page === item.id;
            return (
              <button
                key={item.id}
                type="button"
                aria-current={active ? "page" : undefined}
                onClick={() => setPage(item.id)}
                className={cn(
                  "flex min-h-12 flex-1 flex-col items-center justify-center gap-0.5 rounded-xl px-2 py-1 text-[10px] font-medium transition",
                  active
                    ? "bg-accent-soft text-accent"
                    : "text-muted hover:bg-hover hover:text-text",
                )}
              >
                <Icon className="h-4 w-4" />
                <span>{item.label}</span>
              </button>
            );
          })}
        </div>
      </nav>

      <CaptchaDialog
        png={engine.captcha}
        onSubmit={async (code) => {
          const accepted = await submitCaptcha(code);
          if (accepted) engine.clearCaptcha();
        }}
        onCancel={() => {
          engine.clearCaptcha();
          handleDisconnect();
        }}
      />

      <SmsDialog
        open={Boolean(engine.smsChallenge)}
        challenge={engine.smsChallenge?.challenge ?? false}
        message={engine.smsChallenge?.message}
        onSubmit={async (code) => {
          const accepted = await submitSms(code);
          if (accepted) engine.clearSms();
          return accepted;
        }}
        onResend={() => api.resendSms()}
        onCancel={() => {
          engine.clearSms();
          handleDisconnect();
        }}
      />

      <Toaster
        theme={resolvedTheme}
        position="top-center"
        richColors
        closeButton
        toastOptions={{ duration: 5000 }}
      />
    </div>
  );
}
