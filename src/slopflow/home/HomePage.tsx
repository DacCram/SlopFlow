import React from "react";
import { useTranslation } from "react-i18next";
import { CheatSheet } from "./CheatSheet";
import { LastDictation } from "./LastDictation";
import { MicCard } from "./MicCard";
import { QualityCard } from "./QualityCard";
import { StatsRow } from "./StatsRow";

export const HomePage: React.FC = () => {
  const { t } = useTranslation();
  return (
    <div className="max-w-3xl w-full mx-auto space-y-6">
      <header className="px-4">
        <h1 className="text-xl font-semibold">{t("home.title")}</h1>
        <p className="text-sm text-ink-3 mt-1">{t("home.subtitle")}</p>
      </header>
      <StatsRow />
      <LastDictation />
      <div className="grid gap-6 md:grid-cols-2 items-start">
        <QualityCard />
        <CheatSheet />
      </div>
      <MicCard />
    </div>
  );
};
