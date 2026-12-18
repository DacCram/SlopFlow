import React, { useCallback, useEffect, useRef, useState } from "react";
import { Dropdown } from "../components/ui/Dropdown";
import { SettingContainer } from "../components/ui/SettingContainer";
import { SettingsGroup } from "../components/ui/SettingsGroup";
import { Slider } from "../components/ui/Slider";
import { ToggleSwitch } from "../components/ui/ToggleSwitch";
import {
  CLEANUP_LABEL,
  COPY,
  HOLD_INSTANT,
  HOLD_LABEL,
  HOLD_SMART,
  MIC_PROFILE_LABEL,
  QUALITY_LABEL,
} from "./copy";
import { getSettings, setSettings } from "./api";
import { CleanupModelSetting } from "./CleanupModelSetting";
import {
  CleanupLevelSchema,
  MicProfileSchema,
  QualityModeSchema,
  type SlopFlowSettings,
} from "./types";

const options = (labels: Record<string, string>) =>
  Object.entries(labels).map(([value, label]) => ({ value, label }));

export const SettingsPage: React.FC = () => {
  const [settings, setLocal] = useState<SlopFlowSettings | null>(null);
  const [error, setError] = useState<string | null>(null);
  const latest = useRef<SlopFlowSettings | null>(null);

  useEffect(() => {
    let alive = true;
    getSettings().then((r) => {
      if (!alive) return;
      if (r.status === "ok") {
        latest.current = r.data;
        setLocal(r.data);
      } else if (r.status === "error") {
        setError(r.error);
      }
    });
    return () => {
      alive = false;
    };
  }, []);

  // Optimistic update; roll back to the last saved copy if the backend refuses it.
  const update = useCallback(async (edit: (s: SlopFlowSettings) => void) => {
    const base = latest.current;
    if (!base) return;
    const next = structuredClone(base);
    edit(next);
    setLocal(next);
    const r = await setSettings(next);
    if (r.status === "ok") {
      latest.current = r.data;
      setLocal(r.data);
      setError(null);
    } else {
      setLocal(base);
      setError(r.status === "error" ? r.error : COPY.saveError);
    }
  }, []);

  if (!settings) {
    return error ? (
      <p className="text-xs text-ink-3 px-4">
        {COPY.loadError}: {error}
      </p>
    ) : null;
  }

  const hold = settings.mic.airpodsHold;
  const idleSeconds =
    hold.kind === HOLD_SMART ? Math.round(hold.idleGraceMs / 1000) : 20;

  return (
    <div className="space-y-6">
      {error && (
        <p className="text-xs text-ink-3 px-4">
          {COPY.saveError}: {error}
        </p>
      )}
      <SettingsGroup title={COPY.micGroup}>
        <SettingContainer
          title={COPY.micProfile}
          description={COPY.micProfileDesc}
          grouped
        >
          <Dropdown
            options={options(MIC_PROFILE_LABEL)}
            selectedValue={settings.mic.activeProfile}
            onSelect={(v) => {
              const p = MicProfileSchema.safeParse(v);
              if (p.success) update((s) => void (s.mic.activeProfile = p.data));
            }}
          />
        </SettingContainer>
        <SettingContainer
          title={COPY.holdMode}
          description={COPY.holdModeDesc}
          grouped
        >
          <Dropdown
            options={options(HOLD_LABEL)}
            selectedValue={hold.kind}
            onSelect={(v) =>
              update((s) => {
                s.mic.airpodsHold =
                  v === HOLD_SMART
                    ? { kind: HOLD_SMART, idleGraceMs: idleSeconds * 1000 }
                    : { kind: HOLD_INSTANT };
              })
            }
          />
        </SettingContainer>
        {hold.kind === HOLD_SMART && (
          <Slider
            label={COPY.idleGrace}
            description={COPY.idleGraceDesc}
            grouped
            min={5}
            max={60}
            step={1}
            value={idleSeconds}
            formatValue={(v) => `${v} s`}
            onChange={(v) =>
              update((s) => {
                s.mic.airpodsHold = {
                  kind: HOLD_SMART,
                  idleGraceMs: Math.round(v) * 1000,
                };
              })
            }
          />
        )}
        <ToggleSwitch
          label={COPY.readyChime}
          description={COPY.readyChimeDesc}
          grouped
          checked={settings.mic.readyChime}
          onChange={(v) => update((s) => void (s.mic.readyChime = v))}
        />
      </SettingsGroup>

      <SettingsGroup title={COPY.qualityGroup}>
        <SettingContainer
          title={COPY.qualityMode}
          description={COPY.qualityModeDesc}
          grouped
        >
          <Dropdown
            options={options(QUALITY_LABEL)}
            selectedValue={settings.quality.mode}
            onSelect={(v) => {
              const p = QualityModeSchema.safeParse(v);
              if (p.success) update((s) => void (s.quality.mode = p.data));
            }}
          />
        </SettingContainer>
        <Slider
          label={COPY.vramCap}
          description={COPY.vramCapDesc}
          grouped
          min={2000}
          max={8000}
          step={250}
          value={settings.quality.vramCapMb}
          formatValue={(v) => `${(v / 1000).toFixed(2)} GB`}
          onChange={(v) => update((s) => void (s.quality.vramCapMb = v))}
        />
        <ToggleSwitch
          label={COPY.autoGaming}
          description={COPY.autoGamingDesc}
          grouped
          checked={settings.quality.autoGaming}
          onChange={(v) => update((s) => void (s.quality.autoGaming = v))}
        />
      </SettingsGroup>

      <SettingsGroup title={COPY.cleanupGroup}>
        <SettingContainer
          title={COPY.cleanupLevel}
          description={COPY.cleanupLevelDesc}
          grouped
        >
          <Dropdown
            options={options(CLEANUP_LABEL)}
            selectedValue={settings.cleanup.level}
            onSelect={(v) => {
              const p = CleanupLevelSchema.safeParse(v);
              if (p.success) update((s) => void (s.cleanup.level = p.data));
            }}
          />
        </SettingContainer>
        <CleanupModelSetting />
        <ToggleSwitch
          label={COPY.spokenCommands}
          description={COPY.spokenCommandsDesc}
          grouped
          checked={settings.cleanup.spokenCommands}
          onChange={(v) => update((s) => void (s.cleanup.spokenCommands = v))}
        />
      </SettingsGroup>

      <SettingsGroup title={COPY.pasteGroup}>
        <ToggleSwitch
          label={COPY.restoreClipboard}
          description={COPY.restoreClipboardDesc}
          grouped
          checked={settings.paste.restoreClipboard}
          onChange={(v) => update((s) => void (s.paste.restoreClipboard = v))}
        />
        <ToggleSwitch
          label={COPY.excludeHistory}
          description={COPY.excludeHistoryDesc}
          grouped
          checked={settings.paste.excludeFromClipboardHistory}
          onChange={(v) =>
            update((s) => void (s.paste.excludeFromClipboardHistory = v))
          }
        />
        <ToggleSwitch
          label={COPY.verifyFocus}
          description={COPY.verifyFocusDesc}
          grouped
          checked={settings.paste.verifyFocus}
          onChange={(v) => update((s) => void (s.paste.verifyFocus = v))}
        />
      </SettingsGroup>
    </div>
  );
};
