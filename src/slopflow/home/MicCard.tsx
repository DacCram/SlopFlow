import React, { useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { Radio } from "../../components/ui/Radio";
import { commands } from "@/bindings";
import { getSettings, setSettings } from "../api";
import type { SlopFlowSettings } from "../types";
import { Card } from "./Card";

type MicChoice = "ready" | "alwaysOpen" | "wired";

const GRACE_MS = 180_000;
const CHOICES: MicChoice[] = ["ready", "alwaysOpen", "wired"];

function currentChoice(s: SlopFlowSettings): MicChoice | null {
  if (s.mic.preferWiredForDictation) return "wired";
  if (s.mic.airpodsHold.kind === "alwaysOpen") return "alwaysOpen";
  if (s.mic.airpodsHold.kind === "smartSessionHold") return "ready";
  return null;
}

function apply(s: SlopFlowSettings, c: MicChoice): SlopFlowSettings {
  const hold = { kind: "smartSessionHold" as const, idleGraceMs: GRACE_MS };
  const mic =
    c === "alwaysOpen"
      ? {
          ...s.mic,
          airpodsHold: { kind: "alwaysOpen" as const },
          preferWiredForDictation: false,
        }
      : {
          ...s.mic,
          airpodsHold: hold,
          preferWiredForDictation: c === "wired",
        };
  return { ...s, mic };
}

export const MicCard: React.FC = () => {
  const { t } = useTranslation();
  const [settings, setLocal] = useState<SlopFlowSettings | null>(null);
  const [failed, setFailed] = useState(false);

  useEffect(() => {
    let alive = true;
    void getSettings().then((r) => {
      if (alive && r.status === "ok") setLocal(r.data);
    });
    return () => {
      alive = false;
    };
  }, []);

  const choose = async (c: MicChoice) => {
    if (!settings) return;
    setFailed(false);
    const r = await setSettings(apply(settings, c));
    if (r.status === "ok") {
      setLocal(r.data);
      // Drop any device picked in Handy's (hidden) microphone menu so SlopFlow's
      // chooser applies: AirPods, or the Blackwire when "wired" is chosen.
      await commands.setSelectedMicrophone("default");
    } else setFailed(true);
  };

  const selected = settings ? currentChoice(settings) : null;

  return (
    <Card title={t("home.mic.title")}>
      <div
        role="radiogroup"
        aria-label={t("home.mic.title")}
        className="divide-y divide-line"
      >
        {CHOICES.map((c) => (
          <button
            key={c}
            type="button"
            role="radio"
            aria-checked={selected === c}
            disabled={!settings}
            onClick={() => void choose(c)}
            className={`flex w-full items-start gap-3 px-4 py-3 text-start cursor-pointer transition-colors focus:outline-none focus-visible:ring-1 focus-visible:ring-inset focus-visible:ring-logo-primary disabled:cursor-default ${
              selected === c ? "bg-logo-primary/15" : "hover:bg-wash"
            }`}
          >
            <Radio checked={selected === c} className="mt-0.5" />
            <span className="min-w-0">
              <span className="block text-sm font-medium">
                {t(`home.mic.options.${c}.label`)}
              </span>
              <span className="block text-xs text-ink-3 mt-0.5">
                {t(`home.mic.options.${c}.tradeoff`)}
              </span>
            </span>
          </button>
        ))}
      </div>
      {failed && (
        <p role="alert" className="px-4 pb-3 text-xs text-error">
          {t("home.mic.error")}
        </p>
      )}
    </Card>
  );
};
