import React from "react";
import { useTranslation } from "react-i18next";
import { Card } from "./Card";

const ROWS = ["hold", "double", "real", "cancel", "clipboard"] as const;

export const CheatSheet: React.FC = () => {
  const { t } = useTranslation();
  return (
    <Card title={t("home.howTo.title")}>
      <ul className="divide-y divide-line">
        {ROWS.map((r) => (
          <li
            key={r}
            className="flex items-baseline justify-between gap-4 px-4 py-2 text-sm"
          >
            <span className="text-ink-2">{t(`home.howTo.${r}.action`)}</span>
            <kbd className="shrink-0 rounded-md border border-line-strong bg-wash px-2 py-0.5 font-sans text-xs font-medium">
              {t(`home.howTo.${r}.keys`)}
            </kbd>
          </li>
        ))}
      </ul>
    </Card>
  );
};
