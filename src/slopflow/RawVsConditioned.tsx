import React, { useState } from "react";
import { convertFileSrc } from "@tauri-apps/api/core";
import { Button } from "../components/ui/Button";
import { SettingsGroup } from "../components/ui/SettingsGroup";
import { COPY } from "./copy";
import { recordTest } from "./api";
import type { RecordTestResult } from "./types";

export const RawVsConditioned: React.FC = () => {
  const [busy, setBusy] = useState(false);
  const [result, setResult] = useState<RecordTestResult | null>(null);
  const [note, setNote] = useState<string | null>(null);
  const [playing, setPlaying] = useState<string | null>(null);

  const record = async () => {
    setBusy(true);
    setNote(null);
    const r = await recordTest();
    setBusy(false);
    if (r.status === "ok") setResult(r.data);
    else setNote(r.status === "unavailable" ? COPY.unavailableBody : r.error);
  };

  const play = (kind: string, path: string) => {
    const audio = new Audio(convertFileSrc(path, "asset"));
    setPlaying(kind);
    audio.onended = () => setPlaying(null);
    audio.onerror = () => setPlaying(null);
    audio.play().catch(() => setPlaying(null));
  };

  return (
    <SettingsGroup title={COPY.testGroup} description={COPY.testBody}>
      <div className="px-4 py-3 flex flex-wrap items-center gap-2">
        <Button size="sm" onClick={record} disabled={busy}>
          {busy ? COPY.testRecording : COPY.testRecord}
        </Button>
        {result && (
          <>
            <Button
              size="sm"
              variant="secondary"
              disabled={playing !== null}
              onClick={() => play("raw", result.rawWavPath)}
            >
              {playing === "raw" ? COPY.testPlaying : COPY.testRaw}
            </Button>
            <Button
              size="sm"
              variant="secondary"
              disabled={playing !== null}
              onClick={() => play("cond", result.conditionedWavPath)}
            >
              {playing === "cond" ? COPY.testPlaying : COPY.testConditioned}
            </Button>
          </>
        )}
        {note && <p className="text-xs text-ink-3 w-full">{note}</p>}
      </div>
    </SettingsGroup>
  );
};
