import { useEffect, useState } from "react";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import {
  Info,
  Network,
  Palette,
  Pencil,
  Plus,
  RotateCcw,
  Server,
  Settings2,
  ShieldAlert,
  Star,
  Trash2,
} from "lucide-react";
import { toast } from "sonner";

import { ConfirmDialog } from "../components/ConfirmDialog";
import { ProfileDialog } from "../components/ProfileDialog";
import {
  Badge,
  Button,
  Card,
  CardHeader,
  EmptyState,
  IconButton,
  Input,
  Select,
  Spinner,
  Switch,
} from "../components/ui";
import { api } from "../lib/api";
import { autoConnectAvailability } from "../lib/autoConnect";
import { firstLine } from "../lib/format";
import { useI18n, type LanguageMode } from "../lib/i18n";
import { queryKeys } from "../lib/query";
import {
  ROUTE_DISABLED_LIMIT,
  disableRoutes,
  enableRoutes,
  isRouteEnabled,
  normalizeRouteKey,
  routeKey,
  setRouteEnabled,
} from "../lib/routePolicy";
import { applyTheme } from "../lib/theme";
import type {
  AppSettings,
  ConnectionProfile,
  RouteRule,
  ThemeMode,
} from "../types/engine";

const MODE_TONE = ["neutral", "accent", "warn"] as const;

export function SettingsPage() {
  const { t, languageMode, setLanguageMode } = useI18n();
  const queryClient = useQueryClient();
  const settingsQuery = useQuery({
    queryKey: queryKeys.settings,
    queryFn: api.loadSettings,
  });
  const infoQuery = useQuery({ queryKey: queryKeys.appInfo, queryFn: api.appInfo });
  const connectionsQuery = useQuery({
    queryKey: queryKeys.connections,
    queryFn: api.listConnections,
  });
  const routePolicyQuery = useQuery({
    queryKey: queryKeys.routePolicy,
    queryFn: api.routePolicy,
  });

  const [draft, setDraft] = useState<AppSettings | null>(null);
  const [reconnectInput, setReconnectInput] = useState("5");
  const [routeInput, setRouteInput] = useState("");
  const [profileOpen, setProfileOpen] = useState(false);
  const [editingProfile, setEditingProfile] = useState<ConnectionProfile | null>(null);
  const [confirmState, setConfirmState] = useState<{ kind: "delete"; name: string } | null>(
    null,
  );

  useEffect(() => {
    if (settingsQuery.data && !draft) setDraft(settingsQuery.data);
  }, [settingsQuery.data, draft]);

  useEffect(() => {
    const value = draft?.auto_reconnect_max_attempts ?? 5;
    setReconnectInput(String(value === 0 ? 5 : value));
  }, [draft?.auto_reconnect_max_attempts]);

  const savedPasswordQuery = useQuery({
    queryKey: ["saved-password", draft?.user ?? ""],
    queryFn: () => api.hasSavedPassword(draft?.user ?? ""),
    enabled: Boolean(draft?.user?.trim()),
  });

  const saveConnection = useMutation({
    mutationFn: (profile: ConnectionProfile) => api.saveConnection(profile),
    onSuccess: () => {
      void queryClient.invalidateQueries({ queryKey: queryKeys.connections });
      setProfileOpen(false);
      toast.success(t("连接配置已保存"));
    },
    onError: (error) => toast.error(firstLine(String(error))),
  });

  const deleteConnection = useMutation({
    mutationFn: (name: string) => api.deleteConnection(name),
    onSuccess: () => {
      void queryClient.invalidateQueries({ queryKey: queryKeys.connections });
      toast.success(t("连接配置已删除"));
    },
    onError: (error) => toast.error(firstLine(String(error))),
  });

  const setActiveConnection = useMutation({
    mutationFn: (name: string) => api.setActiveConnection(name),
    onSuccess: (_data, name) => {
      void queryClient.invalidateQueries({ queryKey: queryKeys.connections });
      toast.success(t("已将「{name}」设为默认连接", { name }));
    },
    onError: (error) => toast.error(firstLine(String(error))),
  });

  const update = (patch: Partial<AppSettings>, onSaved?: () => void) => {
    if (!draft) return;
    const next = { ...draft, ...patch };
    setDraft(next);
    queryClient.setQueryData(queryKeys.settings, next);
    void api
      .saveSettings(next)
      .then(() => onSaved?.())
      .catch((error) => {
        toast.error(`${t("保存失败")}：${firstLine(String(error))}`, { duration: 5000 });
        setDraft(settingsQuery.data ?? null);
        void queryClient.invalidateQueries({ queryKey: queryKeys.settings });
      });
  };

  const unlimitedReconnect = (draft?.auto_reconnect_max_attempts ?? 5) === 0;
  const autoConnect = autoConnectAvailability({
    profileCount: connectionsQuery.data?.connections.length ?? 0,
    user: draft?.user ?? "",
    hasPassword: savedPasswordQuery.data === true,
  });
  const autoConnectHint =
    autoConnect.reason === "profiles"
      ? t("需先在「连接管理」保存一个连接配置")
      : autoConnect.reason === "account"
        ? t("需在登录页填写账号并成功连接一次")
        : autoConnect.reason === "password"
          ? t("需勾选「记住密码」并成功连接一次，以保存密码")
          : t("启动软件后使用默认配置与已保存密码自动连接");

  const routeRules = routePolicyQuery.data?.routes ?? [];
  const disabledRoutes = draft?.disabled_routes ?? [];
  const routeEnabledCount = routeRules.filter((rule) =>
    isRouteEnabled(disabledRoutes, rule.dest, rule.prefix),
  ).length;
  const routeDisabledCount = routeRules.length - routeEnabledCount;
  const extraDisabledRoutes = disabledRoutes.filter(
    (key) => !routeRules.some((rule) => routeKey(rule.dest, rule.prefix) === key),
  );
  const routeSourceHint = !routePolicyQuery.data
    ? ""
    : routePolicyQuery.data.online
      ? t("当前会话由网关下发的路由")
      : t("上次登录缓存的网关路由");

  const toggleRouteEnabled = (rule: RouteRule, next: boolean) => {
    if (!draft) return;
    update({
      disabled_routes: setRouteEnabled(disabledRoutes, rule.dest, rule.prefix, next),
    });
  };

  const addRouteExclusion = () => {
    if (!draft) return;
    const key = normalizeRouteKey(routeInput);
    if (!key) {
      toast.error(t("请输入合法的网段，例如 10.0.0.0/8 或 10.0.0.0 255.0.0.0"));
      return;
    }
    if (disabledRoutes.includes(key)) {
      toast.info(t("该网段已在排除列表中"));
      return;
    }
    if (disabledRoutes.length >= ROUTE_DISABLED_LIMIT) {
      toast.error(t("排除网段不能超过 {count} 条", { count: ROUTE_DISABLED_LIMIT }));
      return;
    }
    setRouteInput("");
    update({ disabled_routes: [...disabledRoutes, key] });
  };

  const removeRouteExclusion = (key: string) => {
    if (!draft) return;
    update({ disabled_routes: disabledRoutes.filter((item) => item !== key) });
  };

  const setRoutesEnabled = (enabled: boolean) => {
    if (!draft) return;
    if (enabled) {
      update({ disabled_routes: enableRoutes(disabledRoutes, routeRules) });
      return;
    }
    const result = disableRoutes(disabledRoutes, routeRules);
    if (result.truncated) {
      toast.info(
        t("排除网段不能超过 {count} 条，已保留前 {count} 条", {
          count: ROUTE_DISABLED_LIMIT,
        }),
      );
    }
    update({ disabled_routes: result.entries });
  };

  const commitReconnectAttempts = () => {
    if (!draft) return;
    const parsed = Number.parseInt(reconnectInput, 10);
    const next = Number.isFinite(parsed) ? Math.min(999, Math.max(1, parsed)) : 5;
    setReconnectInput(String(next));
    if (next !== draft.auto_reconnect_max_attempts) {
      update({ auto_reconnect_max_attempts: next });
    }
  };

  const changeTheme = (theme: ThemeMode) => {
    update({ theme });
    applyTheme(theme);
  };

  const changeLanguage = (next: LanguageMode) => {
    setLanguageMode(next);
  };

  const info = infoQuery.data;
  const connections = connectionsQuery.data?.connections ?? [];
  const modeLabel = (type: number) =>
    t(["单线路", "多线路优选", "多线路备份"][type] ?? "未知模式");

  return (
    <div className="flex flex-col gap-4">
      {!draft ? (
        <Card>
          <div className="flex h-40 items-center justify-center text-muted">
            <Spinner className="h-5 w-5" />
          </div>
        </Card>
      ) : (
        <>
          <Card>
            <CardHeader
              title={t("连接管理")}
              description={t("保存多个网关配置，支持多线路优选与备份")}
              actions={
                <Button
                  size="sm"
                  variant="primary"
                  onClick={() => {
                    setEditingProfile(null);
                    setProfileOpen(true);
                  }}
                >
                  <Plus className="h-3.5 w-3.5" />
                  {t("新增")}
                </Button>
              }
            />
            <div className="space-y-2 p-4">
              {connections.length === 0 ? (
                <EmptyState
                  icon={<Server className="h-6 w-6" />}
                  title={t("暂无连接配置")}
                  description={t("点击「新增」保存第一个网关配置")}
                />
              ) : (
                connections.map((profile) => {
                  const active = connectionsQuery.data?.active === profile.name;
                  return (
                    <div
                      key={profile.name}
                      className="flex items-start gap-2 rounded-xl border border-border bg-surface-2/40 px-3 py-2.5"
                    >
                      <div className="min-w-0 flex-1">
                        <div className="flex flex-wrap items-center gap-1.5">
                          <span className="text-sm font-medium text-text">{profile.name}</span>
                          <Badge tone={MODE_TONE[profile.connect_type] ?? "neutral"}>
                            {modeLabel(profile.connect_type)}
                          </Badge>
                          {active ? <Badge tone="ok">{t("默认")}</Badge> : null}
                        </div>
                        <div className="mt-1 truncate font-mono text-[11px] text-faint">
                          {profile.lines.join(" · ")}
                        </div>
                      </div>
                      <div className="flex shrink-0 items-center">
                        {active ? (
                          <span
                            title={t("默认连接")}
                            className="flex h-8 w-8 items-center justify-center text-warn"
                          >
                            <Star className="h-4 w-4 fill-current" />
                          </span>
                        ) : (
                          <IconButton
                            label={t("设为默认")}
                            onClick={() => setActiveConnection.mutate(profile.name)}
                          >
                            <Star className="h-4 w-4" />
                          </IconButton>
                        )}
                        <IconButton
                          label={t("编辑")}
                          onClick={() => {
                            setEditingProfile(profile);
                            setProfileOpen(true);
                          }}
                        >
                          <Pencil className="h-4 w-4" />
                        </IconButton>
                        <IconButton
                          label={t("删除")}
                          onClick={() => setConfirmState({ kind: "delete", name: profile.name })}
                        >
                          <Trash2 className="h-4 w-4" />
                        </IconButton>
                      </div>
                    </div>
                  );
                })
              )}
            </div>
          </Card>

          <Card>
            <CardHeader
              title={t("通用")}
              description={t("应用行为与连接偏好")}
              actions={<Settings2 className="h-4 w-4 text-faint" />}
            />
            <div className="divide-y divide-border">
              <SettingRow
                title={t("断线自动重连")}
                description={t("隧道异常断开后按指数退避重试；主动断开不触发")}
                control={
                  <Switch
                    checked={draft.auto_reconnect}
                    onChange={(next) => update({ auto_reconnect: next })}
                    label={t("断线自动重连")}
                  />
                }
              />
              <SettingRow
                title={t("重连次数")}
                description={
                  unlimitedReconnect
                    ? t("不限次数：按指数退避持续重试，最长间隔 60 秒，可随时手动断开")
                    : t("按指数退避重试，间隔 2/4/8/16/32/60 秒（含 ±20% 抖动）")
                }
                control={
                  <div className="flex items-center gap-2">
                    <Input
                      type="number"
                      inputMode="numeric"
                      min={1}
                      max={999}
                      value={unlimitedReconnect ? "" : reconnectInput}
                      placeholder={unlimitedReconnect ? t("不限") : "5"}
                      aria-label={t("重连次数")}
                      disabled={!draft.auto_reconnect || unlimitedReconnect}
                      onChange={(event) => setReconnectInput(event.target.value)}
                      onBlur={commitReconnectAttempts}
                      onKeyDown={(event) => {
                        if (event.key === "Enter") commitReconnectAttempts();
                      }}
                      className="w-16"
                    />
                    <span className="whitespace-nowrap text-[11px] text-faint">{t("次")}</span>
                    <Switch
                      checked={unlimitedReconnect}
                      onChange={(next) =>
                        update({
                          auto_reconnect_max_attempts: next
                            ? 0
                            : Math.max(1, draft.auto_reconnect_max_attempts || 5),
                        })
                      }
                      disabled={!draft.auto_reconnect}
                      label={t("无限次")}
                    />
                    <span className="whitespace-nowrap text-[11px] text-faint">
                      {t("无限次")}
                    </span>
                  </div>
                }
              />
              <SettingRow
                title={t("启动时自动连接")}
                description={autoConnectHint}
                control={
                  <Switch
                    checked={draft.auto_connect_on_start}
                    onChange={(next) => update({ auto_connect_on_start: next })}
                    disabled={!autoConnect.available}
                    label={t("启动时自动连接")}
                  />
                }
              />
            </div>
          </Card>

          <Card>
            <CardHeader
              title={t("路由生效范围")}
              description={t(
                "取消勾选的网段不会写入系统 VPN 路由；修改对下一次连接生效。",
              )}
              actions={<Network className="h-4 w-4 text-faint" />}
            />
            <div className="space-y-3 p-4">
              <div className="flex flex-wrap items-center gap-2">
                <Badge tone={routeEnabledCount === routeRules.length ? "ok" : "warn"}>
                  {t("已启用 {enabled} / {total} 条", {
                    enabled: routeEnabledCount,
                    total: routeRules.length,
                  })}
                </Badge>
                {routeSourceHint ? (
                  <span className="text-[11px] text-faint">{routeSourceHint}</span>
                ) : null}
                <div className="ml-auto flex gap-2">
                  <Button
                    size="sm"
                    onClick={() => setRoutesEnabled(true)}
                    disabled={routeRules.length === 0 || routeDisabledCount === 0}
                  >
                    {t("全部启用")}
                  </Button>
                  <Button
                    size="sm"
                    onClick={() => setRoutesEnabled(false)}
                    disabled={routeRules.length === 0 || routeDisabledCount === routeRules.length}
                  >
                    {t("全部关闭")}
                  </Button>
                </div>
              </div>

              {routePolicyQuery.isLoading ? (
                <div className="flex h-24 items-center justify-center text-muted">
                  <Spinner className="h-5 w-5" />
                </div>
              ) : routeRules.length === 0 ? (
                <EmptyState
                  icon={<Network className="h-6 w-6" />}
                  title={t("暂无网关下发的路由")}
                  description={t("连接一次网关后，这里会列出需要走隧道的全部网段")}
                />
              ) : (
                <div className="max-h-64 space-y-1.5 overflow-y-auto pr-0.5">
                  {routeRules.map((rule) => {
                    const key = routeKey(rule.dest, rule.prefix);
                    const enabled = isRouteEnabled(disabledRoutes, rule.dest, rule.prefix);
                    return (
                      <div
                        key={key}
                        className={`flex items-center gap-2 rounded-xl border px-3 py-2 ${
                          enabled
                            ? "border-border bg-surface-2/40"
                            : "border-warn/30 bg-warn-soft/40"
                        }`}
                      >
                        <span className="min-w-0 flex-1 truncate font-mono text-xs text-text">
                          {key}
                        </span>
                        <Badge tone={enabled ? "ok" : "warn"}>
                          {enabled ? t("生效") : t("不生效")}
                        </Badge>
                        <Switch
                          checked={enabled}
                          onChange={(next) => toggleRouteEnabled(rule, next)}
                          label={t("{route} 写入系统路由表", { route: key })}
                        />
                      </div>
                    );
                  })}
                </div>
              )}

              <div className="border-t border-border pt-3">
                <div className="mb-2 text-xs font-medium text-text">{t("手动排除网段")}</div>
                <div className="flex items-center gap-2">
                  <Input
                    value={routeInput}
                    onChange={(event) => setRouteInput(event.target.value)}
                    onKeyDown={(event) => {
                      if (event.key === "Enter") addRouteExclusion();
                    }}
                    placeholder={t("10.0.0.0/8 或 10.0.0.0 255.0.0.0")}
                    className="min-w-0 flex-1 font-mono text-xs"
                  />
                  <Button size="sm" onClick={addRouteExclusion}>
                    <Plus className="h-3.5 w-3.5" />
                    {t("添加")}
                  </Button>
                </div>
                {extraDisabledRoutes.length === 0 ? (
                  <p className="mt-2 text-[11px] text-faint">
                    {t("暂无额外排除的网段")}
                  </p>
                ) : (
                  <div className="mt-2 space-y-1.5">
                    {extraDisabledRoutes.map((key) => (
                      <div
                        key={key}
                        className="flex items-center gap-2 rounded-xl border border-border bg-surface-2/40 px-3 py-2"
                      >
                        <span className="min-w-0 flex-1 truncate font-mono text-xs text-text">
                          {key}
                        </span>
                        <Badge tone="warn">{t("不生效")}</Badge>
                        <IconButton
                          label={t("恢复生效")}
                          onClick={() => removeRouteExclusion(key)}
                        >
                          <RotateCcw className="h-4 w-4" />
                        </IconButton>
                      </div>
                    ))}
                  </div>
                )}
              </div>
            </div>
          </Card>

          <Card>
            <CardHeader
              title={t("外观")}
              description={t("深浅色主题与界面语言")}
              actions={<Palette className="h-4 w-4 text-faint" />}
            />
            <div className="divide-y divide-border">
              <SettingRow
                title={t("主题")}
                description={t("深浅色跟随或固定")}
                control={
                  <Select<ThemeMode>
                    value={draft.theme}
                    onChange={changeTheme}
                    ariaLabel={t("主题")}
                    options={[
                      { value: "system", label: t("跟随系统") },
                      { value: "dark", label: t("深色") },
                      { value: "light", label: t("浅色") },
                    ]}
                    className="w-32"
                  />
                }
              />
              <SettingRow
                title={t("语言")}
                description={t("界面显示语言；跟随系统时按系统语言解析")}
                control={
                  <Select<LanguageMode>
                    value={languageMode}
                    onChange={changeLanguage}
                    ariaLabel={t("语言")}
                    options={[
                      { value: "system", label: t("跟随系统") },
                      { value: "zh", label: "中文" },
                      { value: "en", label: "English" },
                    ]}
                    className="w-32"
                  />
                }
              />
            </div>
          </Card>

          <Card>
            <CardHeader
              title={t("关于")}
              description={t("版本与安全说明")}
              actions={<Info className="h-4 w-4 text-faint" />}
            />
            <div className="space-y-4 p-4">
              <dl className="grid grid-cols-2 gap-3">
                <InfoItem label={t("版本")} value={info ? `v${info.version}` : "—"} />
                <InfoItem
                  label={t("平台")}
                  value={info ? `${info.platform}/${info.arch}` : "—"}
                />
              </dl>
              <div className="flex items-start gap-2 rounded-xl border border-warn/25 bg-warn-soft px-3 py-2.5">
                <ShieldAlert className="mt-0.5 h-4 w-4 shrink-0 text-warn" />
                <p className="text-[11px] leading-relaxed text-warn">
                  {t(
                    "为兼容网关，TLS 不校验服务端证书链且不发送 SNI，仅应在可信网络中使用。",
                  )}
                </p>
              </div>
              <div className="border-t border-border pt-3">
                <p className="text-[11px] leading-relaxed text-faint">
                  {t("本客户端为非官方开源客户端，与天融信官方产品无关")}
                </p>
                <p className="mt-1 text-[11px] leading-relaxed text-muted">
                  {t("由 Jerion 提供并维护 · MIT License")}
                </p>
              </div>
            </div>
          </Card>
        </>
      )}

      <ConfirmDialog
        open={confirmState !== null}
        title={t("删除连接配置")}
        description={
          confirmState
            ? t("确定删除连接「{name}」？", { name: confirmState.name })
            : ""
        }
        confirmLabel={t("删除")}
        busy={deleteConnection.isPending}
        onClose={() => setConfirmState(null)}
        onConfirm={() => {
          if (confirmState) deleteConnection.mutate(confirmState.name);
          setConfirmState(null);
        }}
      />

      <ProfileDialog
        open={profileOpen}
        initial={editingProfile}
        onClose={() => setProfileOpen(false)}
        onSubmit={(profile) => saveConnection.mutate(profile)}
      />
    </div>
  );
}

function SettingRow({
  title,
  description,
  control,
}: {
  title: string;
  description: string;
  control: React.ReactNode;
}) {
  return (
    <div className="flex items-center justify-between gap-3 px-4 py-3.5">
      <div className="min-w-0">
        <div className="text-sm font-medium text-text">{title}</div>
        <div className="mt-0.5 text-[11px] leading-relaxed text-faint">{description}</div>
      </div>
      <div className="shrink-0">{control}</div>
    </div>
  );
}

function InfoItem({ label, value }: { label: string; value: string }) {
  return (
    <div>
      <dt className="text-[11px] text-faint">{label}</dt>
      <dd className="mt-0.5 break-words font-mono text-xs text-muted">{value}</dd>
    </div>
  );
}
