import React, { useEffect, useState } from "react";
import { SettingsGroup } from "../components/ui/SettingsGroup";
import { COPY } from "./copy";
import { onLevel } from "./api";
import type { LevelMeter } from "./types";

const FLOOR_DB = -60;

/** Map dBFS (-60..0) to 0..100 percent. */
export const dbToPercent = (db: number): number =>
  Math.max(0, Math.min(100, ((db - FLOOR_DB) / -FLOOR_DB) * 100));

export const LevelMeterBar: React.FC = () => {
  const [level, setLevel] = useState<LevelMeter | null>(null);

  useEffect(() => {
    let unlisten: (() => void) | undefined;
    let alive = true;
    onLevel((m) => setLevel(m))
      .then((u) => {
        if (alive) unlisten = u;
        else u();
      })
      .catch(() => {
        // Not running inside Tauri (or events unavailable): stay idle.
      });
    return () => {
      alive = false;
      unlisten?.();
    };
  }, []);

  return (
    <SettingsGroup title={COPY.lvlGroup} description={COPY.lvlHint}>
      <div className="px-4 py-3 space-y-2">
        <div className="h-3 w-full rounded bg-line overflow-hidden relative">
          <div
            className={`h-full transition-[width] duration-75 ${
              level?.speech ? "bg-logo-primary" : "bg-ink-3"
            }`}
            style={{ width: `${level ? dbToPercent(level.rmsDbfs) : 0}%` }}
          />
          {level && (
            <div
              className="absolute top-0 h-full w-0.5 bg-text"
              style={{ left: `${dbToPercent(level.peakDbfs)}%` }}
            />
          )}
        </div>
        <p className="text-xs text-ink-3">
          {level
            ? `${level.rmsDbfs.toFixed(0)} dBFS, SNR ${level.snrDb.toFixed(0)} dB`
            : COPY.lvlIdle}
        </p>
      </div>
    </SettingsGroup>
  );
};
