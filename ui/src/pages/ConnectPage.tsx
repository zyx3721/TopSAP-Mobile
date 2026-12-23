import { useEffect, useRef, useState } from "react";
import { useQuery } from "@tanstack/react-query";
import {
  KeyRound,
  Loader2,
  Server,
  ShieldCheck,
  UserRound,
} from "lucide-react";
import { toast } from "sonner";

import { ChangePasswordDialog } from "../components/ChangePasswordDialog";
import { ExpiredPasswordDialog } from "../components/ExpiredPasswordDialog";
import { ForgotPasswordDialog } from "../components/ForgotPasswordDialog";
import { LinePickerDialog } from "../components/LinePickerDialog";
import { StatusHero } from "../components/StatusHero";
import {
  Button,
  Card,
  CardHeader,
  Field,
  Input,
  PasswordInput,
  Select,
  Switch,
} from "../components/ui";
import { isBusyPhase, type EngineView } from "../hooks/useEngineEvents";
import { api } from "../lib/api";
import { firstLine, isValidGateway, isValidPort } from "../lib/format";
import { useI18n } from "../lib/i18n";
import { queryKeys } from "../lib/query";
import type {
  ConnectOptions,
  ConnectionProfile,
  LineProbe,
  LoginForm,
  SessionSummary,
} from "../types/engine";

const EMPTY_FORM: LoginForm = {
  gateway: "",
  port: 443,
  user: "",
  password: "",
  remember: false,
};

function splitLine(line: string): { host: string; port: number } {
  const index = line.lastIndexOf(":");
  if (index <= 0) return { host: line, port: 443 };
  const host = line.slice(0, index).replace(/^\[|\]$/g, "");
  const port = Number(line.slice(index + 1));
  return { host, port: Number.isInteger(port) && port > 0 ? port : 443 };
}

function formFromProfile(profile: ConnectionProfile, base: LoginForm): LoginForm {
  const first = splitLine(profile.lines[0] ?? "");
  return {
    ...base,
    gateway: first.host,
    port: first.port,
    lines: profile.lines,
    connect_type: profile.connect_type,
    connect_timeout: profile.connect_timeout,
  };
}

export function ConnectPage({
  engine,
  session,
  everConnected,
  connecting,
  onConnect,
  onDisconnect,
  onOpenSession,
}: {
  engine: EngineView;
  session: SessionSummary | null;
  everConnected?: boolean;
  connecting: boolean;
  onConnect: (form: LoginForm, options?: ConnectOptions) => void;
  onDisconnect: () => void;
  onOpenSession?: () => void;
}) {
  const { t } = useI18n();
  const settingsQuery = useQuery({
    queryKey: queryKeys.settings,
    queryFn: api.loadSettings,
  });
  const connectionsQuery = useQuery({
    queryKey: queryKeys.connections,
    queryFn: api.listConnections,
  });

  const [form, setForm] = useState<LoginForm>(EMPTY_FORM);
  const [selectedProfile, setSelectedProfile] = useState("manual");
  const [forgotOpen, setForgotOpen] = useState(false);
  const [changePasswordOpen, setChangePasswordOpen] = useState(false);
  const [passwordAutoFilled, setPasswordAutoFilled] = useState(false);
  const [passwordAccount, setPasswordAccount] = useState<string | null>(null);
  const [expiredOpen, setExpiredOpen] = useState(false);
  const [probingLines, setProbingLines] = useState(false);
  const [lineProbes, setLineProbes] = useState<LineProbe[]>([]);
  const [linePickerOpen, setLinePickerOpen] = useState(false);
  const initialized = useRef(false);
  const appliedActive = useRef<string | null>(null);

  useEffect(() => {
    const store = connectionsQuery.data;
    if (!store) return;
    if (appliedActive.current === null) {
      appliedActive.current = store.active;
      return;
    }
    if (store.active === appliedActive.current) return;
    appliedActive.current = store.active;
    const active = store.connections.find((item) => item.name === store.active);
    if (!active) return;
    setSelectedProfile(active.name);
    setForm((prev) => formFromProfile(active, prev));
  }, [connectionsQuery.data]);

  useEffect(() => {
    if (engine.passwordChange) setExpiredOpen(true);
  }, [engine.passwordChange]);

  useEffect(() => {
    const reminder = engine.expiryReminder;
    if (!reminder) return;
    if (reminder.accountEnd > 0) {
      toast.warning(
        t("您的账号将于 {days} 天后到期，请联系管理员", { days: reminder.accountEnd }),
        { duration: 10000 },
      );
    }
    if (reminder.passwordRemind > 0) {
      toast.warning(
        t("您的密码将在 {days} 天后过期，请及时修改！", {
          days: reminder.passwordRemind,
        }),
        { duration: 10000 },
      );
    }
    engine.clearExpiryReminder?.();
  }, [engine.expiryReminder, engine.clearExpiryReminder, t]);

  useEffect(() => {
    const settings = settingsQuery.data;
    if (!settings || initialized.current) return;
    if (connectionsQuery.isLoading) return;
    initialized.current = true;

    const store = connectionsQuery.data;
    const active = store?.connections.find((item) => item.name === store.active);
    if (active) {
      setSelectedProfile(active.name);
      setForm(
        formFromProfile(active, {
          gateway: active.lines[0] ? splitLine(active.lines[0]).host : settings.gateway,
          port: active.lines[0] ? splitLine(active.lines[0]).port : settings.port || 443,
          user: settings.user,
          password: "",
          remember: settings.remember,
        }),
      );
    } else {
      setForm({
        gateway: settings.gateway,
        port: settings.port || 443,
        user: settings.user,
        password: "",
        remember: settings.remember,
      });
    }

    if (settings.remember && settings.user) {
      api
        .loadPassword(settings.user)
        .then((password) => {
          if (password) {
            setForm((prev) => ({ ...prev, password }));
            setPasswordAccount(settings.user);
          }
        })
        .catch(() => {
          // 读不到已保存密码时保持空值，由用户重新输入
        });
    }
  }, [settingsQuery.data, connectionsQuery.data, connectionsQuery.isLoading]);

  const profiles = connectionsQuery.data?.connections ?? [];
  const activeProfile = profiles.find((item) => item.name === selectedProfile);
  const isProfileMode = selectedProfile !== "manual" && Boolean(activeProfile);
  const modeLabels = [t("单线路"), t("多线路优选"), t("多线路备份")];

  const applyProfile = (name: string) => {
    setSelectedProfile(name);
    if (name === "manual") {
      setForm((prev) => ({ ...prev, lines: undefined, connect_type: 0 }));
      return;
    }
    const profile = profiles.find((item) => item.name === name);
    if (!profile) return;
    setForm((prev) => formFromProfile(profile, prev));
  };

  const update = (patch: Partial<LoginForm>) =>
    setForm((prev) => ({ ...prev, ...patch }));

  const updateUser = (user: string) => {
    const switched =
      passwordAutoFilled && passwordAccount !== null && user.trim() !== passwordAccount;
    if (switched) {
      setPasswordAutoFilled(false);
      setPasswordAccount(null);
      setForm((prev) => ({ ...prev, user, password: "" }));
      return;
    }
    setForm((prev) => ({ ...prev, user }));
  };

  const connected = engine.phase === "connected";
  const busy = isBusyPhase(engine.phase) || connecting || probingLines;
  const connectDisabled = busy || connected;

  const submit = async () => {
    if (!form.gateway.trim()) {
      toast.error(t("请填写网关地址"));
      return;
    }
    if (!isValidGateway(form.gateway)) {
      toast.error(t("网关地址格式不正确"), {
        description: t("只填写域名或 IPv4，例如 vpn.example.com"),
      });
      return;
    }
    if (!isValidPort(form.port ?? 0)) {
      toast.error(t("端口必须在 1-65535 之间"));
      return;
    }
    if (!form.user.trim()) {
      toast.error(t("请填写账号"));
      return;
    }
    if (!form.password) {
      toast.error(t("请填写密码"));
      return;
    }

    if (
      activeProfile &&
      activeProfile.connect_type === 1 &&
      !activeProfile.connect_select
    ) {
      setLinePickerOpen(true);
      setProbingLines(true);
      setLineProbes([]);
      try {
        const probes = await api.probeLines(
          activeProfile.lines,
          activeProfile.connect_timeout,
        );
        setLineProbes(probes);
      } catch (error) {
        toast.error(firstLine(String(error)), { duration: 5000 });
        setLinePickerOpen(false);
      } finally {
        setProbingLines(false);
      }
      return;
    }

    onConnect(
      { ...form, gateway: form.gateway.trim(), user: form.user.trim() },
      { passwordAutoFilled },
    );
  };

  return (
    <div className="flex w-full flex-col gap-4">
      <StatusHero
        phase={engine.phase}
        label={engine.label}
        detail={engine.detail}
        vip={engine.stats.vip}
        masked=""
        everConnected={everConnected}
        abnormalDisconnect={engine.abnormalDisconnect}
      />

      {connected ? (
        <Card>
          <CardHeader title={t("当前连接")} />
          <div className="space-y-4 p-4">
            <dl className="grid grid-cols-2 gap-3 text-xs">
              <div>
                <dt className="text-faint">{t("当前账号")}</dt>
                <dd className="mt-1 truncate font-medium text-text">
                  {session?.user || form.user || "—"}
                </dd>
              </div>
              <div>
                <dt className="text-faint">{t("虚拟 IP")}</dt>
                <dd className="mt-1 truncate font-mono text-text">
                  {engine.stats.vip || session?.vip || "—"}
                </dd>
              </div>
              <div className="col-span-2">
                <dt className="text-faint">{t("网关地址")}</dt>
                <dd className="mt-1 truncate font-mono text-text">
                  {session ? `${session.gateway}:${session.port}` : "—"}
                </dd>
              </div>
            </dl>
            <div className="flex flex-wrap gap-2">
              <Button
                variant="ghost"
                className="h-11 flex-1"
                onClick={() => setChangePasswordOpen(true)}
              >
                {t("修改密码")}
              </Button>
              <Button variant="primary" className="h-11 flex-1" onClick={onOpenSession}>
                <ShieldCheck className="h-4 w-4" />
                {t("查看会话详情")}
              </Button>
            </div>
            <Button variant="danger" className="h-11 w-full" onClick={onDisconnect}>
              {t("断开")}
            </Button>
          </div>
        </Card>
      ) : (
        <Card>
          <CardHeader
            title={t("网关登录")}
            description={t("账号密码通过 TLS 传输；验证码按网关要求弹出")}
          />
          <div className="space-y-4 p-4">
            <Field label={t("连接配置")} hint={t("选择已保存的配置可自动填充网关与线路")}>
              <Select
                value={selectedProfile}
                onChange={applyProfile}
                disabled={busy}
                ariaLabel={t("连接配置")}
                className="w-full"
                options={[
                  {
                    value: "manual",
                    label: t("手动输入"),
                    hint: t("自行填写网关地址与端口"),
                  },
                  ...profiles.map((profile) => ({
                    value: profile.name,
                    label: profile.name,
                    hint: `${profile.lines.length} ${t("条线路")} · ${
                      modeLabels[profile.connect_type] ?? t("未知模式")
                    }`,
                  })),
                ]}
              />
            </Field>

            {isProfileMode && activeProfile ? (
              <div className="space-y-2 rounded-xl border border-border bg-surface-2/40 px-3 py-3 text-xs">
                <div className="flex items-center justify-between gap-2">
                  <span className="text-faint">{t("线路")}</span>
                  <span className="text-text">
                    {activeProfile.lines.length} {t("条线路")}
                  </span>
                </div>
                <div className="flex items-center justify-between gap-2">
                  <span className="text-faint">{t("连接模式")}</span>
                  <span className="text-text">
                    {modeLabels[activeProfile.connect_type] ?? t("未知模式")}
                    {activeProfile.connect_type === 1 ? (
                      <span className="ml-1 text-faint">
                        · {activeProfile.connect_select ? t("自动选路") : t("手动选路")}
                      </span>
                    ) : null}
                  </span>
                </div>
                <div className="break-all font-mono text-[11px] leading-relaxed text-faint">
                  {activeProfile.lines.join(" · ")}
                </div>
              </div>
            ) : (
              <div className="grid grid-cols-[1fr_96px] gap-3">
                <Field label={t("网关地址")} hint={t("域名或 IPv4，例如 vpn.example.com")}>
                  <div className="relative">
                    <Server className="pointer-events-none absolute left-3 top-1/2 h-3.5 w-3.5 -translate-y-1/2 text-faint" />
                    <Input
                      value={form.gateway}
                      onChange={(event) => update({ gateway: event.target.value })}
                      placeholder="vpn.example.com"
                      autoComplete="off"
                      spellCheck={false}
                      className="pl-9"
                      disabled={busy}
                    />
                  </div>
                </Field>
                <Field label={t("端口")}>
                  <Input
                    type="number"
                    inputMode="numeric"
                    min={1}
                    max={65535}
                    value={form.port ?? 443}
                    onChange={(event) => update({ port: Number(event.target.value) })}
                    disabled={busy}
                  />
                </Field>
              </div>
            )}

            <Field label={t("账号")}>
              <div className="relative">
                <UserRound className="pointer-events-none absolute left-3 top-1/2 h-3.5 w-3.5 -translate-y-1/2 text-faint" />
                <Input
                  value={form.user}
                  onChange={(event) => updateUser(event.target.value)}
                  placeholder={t("登录账号")}
                  autoComplete="username"
                  autoCapitalize="none"
                  spellCheck={false}
                  className="pl-9"
                  disabled={busy}
                />
              </div>
            </Field>

            <Field label={t("密码")}>
              <div className="relative">
                <KeyRound className="pointer-events-none absolute left-3 top-1/2 h-3.5 w-3.5 -translate-y-1/2 text-faint" />
                <PasswordInput
                  value={form.password}
                  onChange={(event) => {
                    setPasswordAutoFilled(false);
                    update({ password: event.target.value });
                  }}
                  onKeyDown={(event) => {
                    if (event.key === "Enter") void submit();
                  }}
                  placeholder={t("登录密码")}
                  autoComplete="current-password"
                  className="pl-9"
                  disabled={busy}
                />
              </div>
            </Field>

            <div
              role="button"
              tabIndex={busy ? -1 : 0}
              aria-pressed={form.remember}
              onClick={() => {
                if (!busy) update({ remember: !form.remember });
              }}
              onKeyDown={(event) => {
                if (busy) return;
                if (event.key === "Enter" || event.key === " ") {
                  event.preventDefault();
                  update({ remember: !form.remember });
                }
              }}
              className="flex cursor-pointer items-center justify-between gap-3 rounded-xl border border-border bg-surface-2/40 px-3 py-3 transition hover:bg-hover"
            >
              <div>
                <div className="text-xs font-medium text-text">{t("记住密码")}</div>
                <div className="mt-0.5 text-[11px] text-faint">
                  {t("保存到系统安全存储（Keychain / Keystore / HUKS）")}
                </div>
              </div>
              <span onClick={(event) => event.stopPropagation()}>
                <Switch
                  checked={form.remember}
                  onChange={(next) => update({ remember: next })}
                  disabled={busy}
                  label={t("记住密码")}
                />
              </span>
            </div>

            <button
              type="button"
              onClick={() => setForgotOpen(true)}
              disabled={busy}
              className="text-xs font-medium text-accent hover:underline disabled:opacity-50"
            >
              {t("忘记密码？")}
            </button>

            <Button
              variant="primary"
              size="lg"
              onClick={() => void submit()}
              disabled={connectDisabled}
              className="w-full"
            >
              {busy ? <Loader2 className="h-4 w-4 animate-spin" /> : null}
              {busy ? t("处理中…") : t("连接")}
            </Button>
            {busy ? (
              <Button
                variant="ghost"
                size="lg"
                onClick={onDisconnect}
                className="w-full"
              >
                {t("取消连接")}
              </Button>
            ) : null}
          </div>
        </Card>
      )}

      <LinePickerDialog
        open={linePickerOpen}
        probes={lineProbes}
        loading={probingLines}
        onClose={() => setLinePickerOpen(false)}
        onPick={(probe) => {
          setLinePickerOpen(false);
          onConnect(
            {
              ...form,
              gateway: probe.host,
              port: probe.port,
              lines: [probe.line],
              connect_type: 0,
              user: form.user.trim(),
            },
            { passwordAutoFilled },
          );
        }}
      />

      <ExpiredPasswordDialog
        open={expiredOpen && engine.passwordChange !== null}
        host={engine.passwordChange?.host || form.gateway}
        port={engine.passwordChange?.port || form.port || 443}
        user={engine.passwordChange?.user || form.user}
        message={t(engine.passwordChange?.message || "需要修改密码后才能登录")}
        onClose={() => {
          setExpiredOpen(false);
          engine.clearPasswordChange?.();
        }}
        onSaved={(newPassword) => {
          const next = { ...form, password: newPassword };
          setForm(next);
          setPasswordAutoFilled(true);
          setPasswordAccount(next.user.trim());
          setExpiredOpen(false);
          engine.clearPasswordChange?.();
          onConnect(next);
        }}
      />

      <ChangePasswordDialog
        open={changePasswordOpen}
        onClose={() => setChangePasswordOpen(false)}
        onSaved={(newPassword) => {
          setForm((prev) => ({ ...prev, password: newPassword }));
          setPasswordAutoFilled(true);
          setPasswordAccount(form.user.trim());
        }}
      />

      <ForgotPasswordDialog
        open={forgotOpen}
        gateway={form.gateway}
        port={form.port ?? 443}
        defaultUser={form.user}
        onClose={() => setForgotOpen(false)}
        onReset={(user, newPassword) => {
          setForm((prev) => ({ ...prev, user, password: newPassword }));
          setPasswordAutoFilled(true);
          setPasswordAccount(user);
        }}
      />
    </div>
  );
}
