import React, { useEffect, useState } from "react";
import { SettingsGroup } from "../components/ui/SettingsGroup";
import { COPY, QUALITY_LABEL, STAGE_LABELS } from "./copy";
import { getDiagnostics } from "./api";
import { LevelMeterBar } from "./LevelMeterBar";
import { RawVsConditioned } from "./RawVsConditioned";
import type { Diagnostics } from "./types";

const POLL_MS = 2000;

const Row: React.FC<{ label: string; value: React.ReactNode }> = ({
  label,
  value,
}) => (
  <div className="flex justify-between gap-4 px-4 py-2 text-sm">
    <span className="text-ink-3">{label}</span>
    <span className="font-medium text-end break-all">{value}</span>
  </div>
);

const yn = (b: boolean) => (b ? COPY.yes : COPY.no);
const mb = (v: number | null | undefined) =>
  v == null ? COPY.unknown : `${(v / 1024).toFixed(1)} GB`;
const ms = (v: number | null | undefined) =>
  v == null ? COPY.unknown : `${Math.round(v)} ms`;
const db = (v: number) => `${v.toFixed(1)} dB`;

export const DiagnosticsPage: React.FC = () => {
  const [diag, setDiag] = useState<Diagnostics | null>(null);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    let alive = true;
    const tick = async () => {
      const r = await getDiagnostics();
      if (!alive) return;
      if (r.status === "ok") {
        setDiag(r.data);
        setError(null);
      } else if (r.status === "error") {
        setError(r.error);
      }
    };
    tick();
    const id = setInterval(tick, POLL_MS);
    return () => {
      alive = false;
      clearInterval(id);
    };
  }, []);

  return (
    <div className="space-y-6">
      <LevelMeterBar />
      <RawVsConditioned />
      {error && (
        <p className="text-xs text-ink-3 px-4">
          {COPY.loadError}: {error}
        </p>
      )}
      {diag && (
        <>
          <SettingsGroup title={COPY.diagModels}>
            <Row label={COPY.qualityMode} value={QUALITY_LABEL[diag.mode]} />
            <Row
              label={COPY.diagAsrModel}
              value={diag.plan?.asrModelId ?? COPY.none}
            />
            <Row
              label={COPY.diagCleanupModel}
              value={diag.plan?.cleanupModelId ?? COPY.none}
            />
            <Row
              label={COPY.diagAccelerator}
              value={(
                diag.asrAccelerator ??
                diag.plan?.asrAccelerator ??
                COPY.unknown
              ).toUpperCase()}
            />
            <Row
              label={COPY.diagLlm}
              value={diag.llmRunning ? COPY.running : COPY.stopped}
            />
          </SettingsGroup>

          <SettingsGroup title={COPY.diagResources}>
            <Row label={COPY.diagRam} value={mb(diag.ramUsedMb)} />
            <Row
              label={COPY.diagVram}
              value={
                diag.vram
                  ? `${mb(diag.vram.usedMb)} / ${mb(diag.vram.totalMb)}`
                  : COPY.unknown
              }
            />
            <Row
              label={COPY.diagVramBudget}
              value={`${mb(diag.vram?.processUsageMb)} (${mb(diag.plan?.estVramMb)} planned)`}
            />
          </SettingsGroup>

          <SettingsGroup title={COPY.diagMic}>
            <Row
              label={COPY.diagHfp}
              value={diag.mic.hfpActive ? COPY.active : COPY.inactive}
            />
            <Row label={COPY.diagStream} value={yn(diag.mic.streamOpen)} />
            <Row label={COPY.diagReady} value={ms(diag.mic.lastReadyMs)} />
            <Row label={COPY.diagHold} value={ms(diag.mic.holdRemainingMs)} />
            <Row
              label={COPY.diagHook}
              value={diag.hookActive ? COPY.active : COPY.inactive}
            />
          </SettingsGroup>

          {diag.lastStats && (
            <SettingsGroup title={COPY.diagAudio}>
              <Row label={COPY.diagSnr} value={db(diag.lastStats.snrDb)} />
              <Row
                label={COPY.diagSpeechLevel}
                value={`${db(diag.lastStats.rawSpeechRmsDbfs)} to ${db(diag.lastStats.speechRmsDbfs)}`}
              />
              <Row label={COPY.diagPeak} value={db(diag.lastStats.peakDbfs)} />
              <Row
                label={COPY.diagGain}
                value={db(diag.lastStats.appliedGainDb)}
              />
            </SettingsGroup>
          )}

          {diag.lastLatency && (
            <SettingsGroup title={COPY.diagLatency}>
              {STAGE_LABELS.map(([key, label]) => (
                <Row
                  key={key}
                  label={label}
                  value={ms(
                    (diag.lastLatency as unknown as Record<string, number>)[
                      key
                    ],
                  )}
                />
              ))}
            </SettingsGroup>
          )}

          {diag.warnings && diag.warnings.length > 0 && (
            <SettingsGroup title={COPY.diagWarnings}>
              {diag.warnings.map((w, i) => (
                <Row
                  key={i}
                  label={w.kind}
                  value={
                    w.kind === "insufficientVram"
                      ? `${w.neededMb} MB needed, ${w.availableMb} MB free`
                      : w.kind === "autoGaming"
                        ? w.reason
                        : w.detail
                  }
                />
              ))}
            </SettingsGroup>
          )}
        </>
      )}
    </div>
  );
};
