import { ShieldOff } from "lucide-react";

import { BasicInfoCard } from "../components/BasicInfoCard";
import { LoginInfoCard } from "../components/LoginInfoCard";
import { ResourceListCard } from "../components/ResourceListCard";
import { TrafficChartCard } from "../components/TrafficChartCard";
import { Card, EmptyState } from "../components/ui";
import { useI18n } from "../lib/i18n";
import type { SessionSummary, Stats } from "../types/engine";

export function SessionPage({
  session,
  stats,
  detail,
}: {
  session: SessionSummary | null;
  stats: Stats;
  detail: string;
}) {
  const { t } = useI18n();

  if (!session) {
    return (
      <Card>
        <EmptyState
          icon={<ShieldOff className="h-7 w-7" />}
          title={t("尚未连接")}
          description={t("连接网关后可在此查看资源和会话信息")}
        />
      </Card>
    );
  }

  return (
    <div className="flex flex-col gap-4">
      <ResourceListCard resources={session.resources} />
      <TrafficChartCard stats={stats} />
      <BasicInfoCard session={session} stats={stats} detail={detail} />
      <LoginInfoCard session={session} />
    </div>
  );
}
