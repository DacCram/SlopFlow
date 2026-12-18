import React, { useEffect, useState } from "react";
import { SettingsGroup } from "../components/ui/SettingsGroup";
import { COPY } from "./copy";
import { DiagnosticsPage } from "./DiagnosticsPage";
import { SettingsPage } from "./SettingsPage";
import { ProfilesPage } from "./profiles/ProfilesPage";
import { ReviewPage } from "./review/ReviewPage";
import { getSettings } from "./api";

type Tab = "settings" | "diagnostics" | "review" | "profiles";

export const Placeholder: React.FC<{ message?: string }> = ({ message }) => (
  <div className="rounded-lg border border-line px-4 py-6 text-center">
    <p className="text-sm font-medium">{COPY.unavailableTitle}</p>
    <p className="text-xs text-ink-3 mt-1">{message ?? COPY.unavailableBody}</p>
  </div>
);

export const SlopFlowPage: React.FC = () => {
  const [tab, setTab] = useState<Tab>("settings");
  const [available, setAvailable] = useState<boolean | null>(null);

  useEffect(() => {
    let alive = true;
    getSettings().then((r) => {
      if (alive) setAvailable(r.status !== "unavailable");
    });
    return () => {
      alive = false;
    };
  }, []);

  const tabs: [Tab, string][] = [
    ["settings", COPY.tabSettings],
    ["diagnostics", COPY.tabDiagnostics],
    ["review", COPY.tabReview],
    ["profiles", COPY.tabProfiles],
  ];

  return (
    <div className="max-w-3xl w-full mx-auto space-y-6">
      <SettingsGroup title={COPY.title}>
        <div className="flex gap-2 px-4 py-2">
          {tabs.map(([id, label]) => (
            <button
              key={id}
              type="button"
              onClick={() => setTab(id)}
              className={`px-3 py-1 rounded-lg text-sm font-medium cursor-pointer transition-colors ${
                tab === id ? "bg-logo-primary/80" : "hover:bg-line opacity-85"
              }`}
            >
              {label}
            </button>
          ))}
        </div>
      </SettingsGroup>
      {available === false && <Placeholder />}
      {tab === "settings" && <SettingsPage />}
      {tab === "diagnostics" && <DiagnosticsPage />}
      {tab === "review" && <ReviewPage />}
      {tab === "profiles" && <ProfilesPage />}
    </div>
  );
};
