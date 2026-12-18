import React, { useCallback, useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { getUsageStats } from "../api";
import type { UsageStats } from "../types";
import { Card } from "./Card";
import { formatMinutes, formatNumber } from "./format";

const REFRESH_MS = 30_000;

export const StatsRow: React.FC = () => {
  const { t } = useTranslation();
  const [stats, setStats] = useState<UsageStats | null>(null);

  const refresh = useCallback(async () => {
    const r = await getUsageStats();
    if (r.status === "ok") setStats(r.data);
  }, []);

  useEffect(() => {
    void refresh();
    const timer = window.setInterval(refresh, REFRESH_MS);
    const onVisible = () => {
      if (document.visibilityState === "visible") void refresh();
    };
    window.addEventListener("focus", refresh);
    document.addEventListener("visibilitychange", onVisible);
    return () => {
      window.clearInterval(timer);
      window.removeEventListener("focus", refresh);
      document.removeEventListener("visibilitychange", onVisible);
    };
  }, [refresh]);

  const saved = formatMinutes(stats?.minutesSaved ?? 0);
  const items: { key: string; value: string; unit?: string }[] = [
    { key: "wordsToday", value: stats ? formatNumber(stats.wordsToday) : "" },
    {
      key: "wordsWeek",
      value: stats ? formatNumber(stats.wordsThisWeek) : "",
    },
    { key: "avgWpm", value: stats ? formatNumber(stats.avgWpm) : "" },
    {
      key: "minutesSaved",
      value: stats ? saved.value : "",
      unit: stats ? t(`home.stats.unit.${saved.unit}`) : undefined,
    },
    {
      key: "streak",
      value: stats ? String(stats.streakDays) : "",
      unit: stats
        ? t("home.stats.unit.days", { count: stats.streakDays })
        : undefined,
    },
    { key: "dictations", value: stats ? formatNumber(stats.dictations) : "" },
  ];

  return (
    <Card title={t("home.stats.title")}>
      <dl className="grid grid-cols-2 sm:grid-cols-3 divide-line [&>div]:border-line">
        {items.map((item, i) => (
          <div
            key={item.key}
            className={`px-4 py-3 ${i % 3 !== 0 ? "sm:border-s" : ""} ${
              i >= 3 ? "sm:border-t" : ""
            } ${i >= 2 ? "max-sm:border-t" : ""} ${
              i % 2 === 1 ? "max-sm:border-s" : ""
            }`}
          >
            <dt className="text-xs text-ink-3">
              {t(`home.stats.${item.key}`)}
            </dt>
            <dd className="mt-1 flex items-baseline gap-1.5">
              <span className="text-2xl font-semibold tabular-nums">
                {stats ? item.value : t("home.stats.empty")}
              </span>
              {item.unit && (
                <span className="text-xs text-ink-3">{item.unit}</span>
              )}
            </dd>
          </div>
        ))}
      </dl>
    </Card>
  );
};
