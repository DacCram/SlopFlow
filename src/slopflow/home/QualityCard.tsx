import React, { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import {
  getDiagnostics,
  getSettings,
  onModeChanged,
  setQualityMode,
} from "../api";
import type { ModePlan, QualityMode } from "../types";
import { Card } from "./Card";
import { modelName } from "./format";

const MODES: QualityMode[] = ["maxQuality", "balanced", "gaming"];

export const QualityCard: React.FC = () => {
  const { t } = useTranslation();
  const [mode, setMode] = useState<QualityMode | null>(null);
  const [plan, setPlan] = useState<ModePlan | null>(null);
  const [failed, setFailed] = useState(false);

  useEffect(() => {
    let alive = true;
    void getSettings().then((r) => {
      if (alive && r.status === "ok") setMode(r.data.quality.mode);
    });
    void getDiagnostics().then((r) => {
      if (alive && r.status === "ok" && r.data.plan) setPlan(r.data.plan);
    });
    const unlisten = onModeChanged((p) => {
      setPlan(p);
      setMode(p.mode);
    });
    return () => {
      alive = false;
      void unlisten.then((fn) => fn());
    };
  }, []);

  const choose = async (next: QualityMode) => {
    const previous = mode;
    setMode(next);
    setFailed(false);
    const r = await setQualityMode(next);
    if (r.status === "ok") {
      setPlan(r.data);
      setMode(r.data.mode);
    } else {
      setMode(previous);
      setFailed(true);
    }
  };

  return (
    <Card title={t("home.quality.title")}>
      <div className="p-4 space-y-3">
        <div
          role="radiogroup"
          aria-label={t("home.quality.title")}
          className="grid grid-cols-3 gap-1 p-1 rounded-lg bg-wash"
        >
          {MODES.map((m) => (
            <button
              key={m}
              type="button"
              role="radio"
              aria-checked={mode === m}
              onClick={() => void choose(m)}
              className={`px-3 py-1.5 rounded-md text-sm font-medium cursor-pointer transition-colors focus:outline-none focus-visible:ring-1 focus-visible:ring-logo-primary ${
                mode === m
                  ? "bg-background-ui text-white"
                  : "text-ink-2 hover:bg-line"
              }`}
            >
              {t(`home.quality.modes.${m}.label`)}
            </button>
          ))}
        </div>
        {mode && (
          <p className="text-sm text-ink-2">
            {t(`home.quality.modes.${mode}.description`)}
          </p>
        )}
        {plan && (
          <p className="text-sm">
            {[
              t("home.quality.live", { model: modelName(plan.asrModelId) }),
              plan.refineModelId
                ? t("home.quality.final", {
                    model: modelName(plan.refineModelId),
                  })
                : null,
              plan.cleanupModelId
                ? t("home.quality.polish", {
                    model: modelName(plan.cleanupModelId),
                  })
                : null,
            ]
              .filter(Boolean)
              .join(t("home.quality.separator"))}
          </p>
        )}
        {failed && (
          <p role="alert" className="text-xs text-error">
            {t("home.quality.error")}
          </p>
        )}
      </div>
    </Card>
  );
};
