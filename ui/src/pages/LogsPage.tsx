import { ShieldAlert } from "lucide-react";

import { LogPanel } from "../components/LogPanel";
import { Card, CardHeader } from "../components/ui";
import { useI18n } from "../lib/i18n";

export function LogsPage({
  logs,
  onClear,
}: {
  logs: string[];
  onClear: () => void;
}) {
  const { t } = useI18n();

  return (
    <div className="flex flex-col gap-4">
      <LogPanel logs={logs} onClear={onClear} />
      <Card>
        <CardHeader title={t("TLS 风险提示")} />
        <div className="flex items-start gap-2 p-4 text-[11px] leading-relaxed text-warn">
          <ShieldAlert className="mt-0.5 h-4 w-4 shrink-0" />
          <p>
            {t(
              "为兼容网关，TLS 不校验服务端证书链且不发送 SNI，仅应在可信网络中使用。",
            )}
          </p>
        </div>
      </Card>
    </div>
  );
}
