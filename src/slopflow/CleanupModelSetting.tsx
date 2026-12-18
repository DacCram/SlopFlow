import React, { useCallback, useEffect, useState } from "react";
import { Button } from "../components/ui/Button";
import { SettingContainer } from "../components/ui/SettingContainer";
import { llmDownload, llmStatus, onLlmDownload, onModeChanged } from "./api";
import { COPY } from "./copy";
import type { LlmDownloadProgress, LlmStatus } from "./types";

const gb = (bytes: number) => `${(bytes / 1e9).toFixed(2)} GB`;

/**
 * Cleanup-LLM row for the Cleanup group: which model the current quality mode uses, whether
 * it (and the llama.cpp runtime) is installed, and a one-click verified download.
 */
export const CleanupModelSetting: React.FC = () => {
  const [status, setStatus] = useState<LlmStatus | null>(null);
  const [progress, setProgress] = useState<LlmDownloadProgress | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const refresh = useCallback(async () => {
    const r = await llmStatus();
    if (r.status === "ok") setStatus(r.data);
  }, []);

  useEffect(() => {
    void refresh();
    const unlisten = [
      onLlmDownload((p) => setProgress(p)),
      onModeChanged(() => void refresh()),
    ];
    return () => {
      unlisten.forEach((u) => void u.then((f) => f()));
    };
  }, [refresh]);

  if (!status) return null;
  const model = status.models.find((m) => m.id === status.planModelId);
  const missingBytes =
    (status.runtimeReady ? 0 : status.runtimeDownloadBytes) +
    (model && !model.ready ? model.sizeBytes : 0);

  const download = async () => {
    setBusy(true);
    setError(null);
    const r = await llmDownload(model?.id);
    setBusy(false);
    setProgress(null);
    if (r.status === "ok") setStatus(r.data);
    else setError(r.status === "error" ? r.error : COPY.downloadFailed);
  };

  let state: string;
  if (!model) state = COPY.cleanupModelNone;
  else if (status.runningModelId === model.id) state = COPY.cleanupModelLoaded;
  else if (missingBytes === 0) state = COPY.cleanupModelInstalled;
  else state = COPY.cleanupModelMissing;

  const pct =
    progress && progress.totalBytes > 0
      ? Math.floor((progress.receivedBytes / progress.totalBytes) * 100)
      : null;

  return (
    <SettingContainer
      title={COPY.cleanupModel}
      description={COPY.cleanupModelDesc}
      grouped
      layout="stacked"
    >
      <div className="flex flex-col gap-1 text-xs">
        {model && <span className="font-medium">{model.name}</span>}
        <span className="text-ink-3">{state}</span>
        {model?.license === "other" && (
          <span className="text-ink-3">{COPY.cleanupModelLicense}</span>
        )}
        {model && missingBytes > 0 && (
          <div className="flex items-center gap-2 pt-1">
            <Button
              size="sm"
              variant="secondary"
              disabled={busy || status.downloading}
              onClick={() => void download()}
            >
              {`${COPY.download} (${gb(missingBytes)})`}
            </Button>
            {busy && progress && (
              <span className="text-ink-3">
                {`${COPY.downloading} ${progress.item}${pct === null ? "" : `: ${pct}%`}`}
              </span>
            )}
          </div>
        )}
        {(error ?? status.lastError) && (
          <span className="text-error">{error ?? status.lastError}</span>
        )}
      </div>
    </SettingContainer>
  );
};
