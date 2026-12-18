import React, { useCallback, useEffect, useState } from "react";
import { Button } from "../../components/ui/Button";
import { SettingsGroup } from "../../components/ui/SettingsGroup";
import { trainPromote, trainRollback, trainStatus } from "../api";
import { TRAINING } from "../copy";
import type { AdapterRecord, TrainStatus } from "../types";

const pct = (v: number) => `${(v * 100).toFixed(1)}%`;

const AdapterRow: React.FC<{
  rec: AdapterRecord;
  busy: boolean;
  onPromote: (id: string) => void;
}> = ({ rec, busy, onPromote }) => {
  const approved = rec.decision.kind === "promote";
  const canPromote =
    approved && (rec.status === "candidate" || rec.status === "retired");
  const detail =
    rec.decision.kind === "promote"
      ? rec.decision.summary
      : rec.decision.reasons.join("; ");
  return (
    <div className="flex flex-col gap-1 px-4 py-2 text-xs border-t border-line first:border-t-0">
      <div className="flex items-center justify-between gap-2">
        <span className="font-medium">
          {`${rec.id} (${TRAINING.status[rec.status]})`}
        </span>
        {canPromote && (
          <Button
            size="sm"
            variant="secondary"
            disabled={busy}
            onClick={() => onPromote(rec.id)}
          >
            {TRAINING.promote}
          </Button>
        )}
      </div>
      <span className="text-ink-3">
        {`${TRAINING.wer} ${pct(rec.activeMetricsAtTrain.wer)} -> ${pct(rec.holdoutMetrics.wer)}, ${TRAINING.hallucination} ${pct(rec.holdoutMetrics.hallucinationRate)}, ${TRAINING.samples} ${rec.holdoutMetrics.samples}`}
      </span>
      <span className="text-ink-3">{detail}</span>
    </div>
  );
};

/** Personal cleanup model: adapters trained on this PC, promotion and one-click rollback. */
export const TrainingGroup: React.FC = () => {
  const [status, setStatus] = useState<TrainStatus | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const apply = useCallback(
    async (
      run: () => Promise<
        | { status: "ok"; data: TrainStatus }
        | { status: "unavailable" }
        | { status: "error"; error: string }
      >,
    ) => {
      setBusy(true);
      const r = await run();
      setBusy(false);
      if (r.status === "ok") {
        setStatus(r.data);
        setError(null);
      } else if (r.status === "error") {
        setError(r.error);
      }
    },
    [],
  );

  useEffect(() => {
    void apply(trainStatus);
  }, [apply]);

  if (!status) return null;
  const adapters = [...status.registry.adapters].reverse();
  const active = adapters.find((a) => a.status === "active");

  return (
    <SettingsGroup title={TRAINING.group}>
      <div className="flex flex-col gap-1 px-4 py-2 text-xs">
        <span>
          {active
            ? `${TRAINING.activeAdapter} ${active.id}`
            : TRAINING.stockModel}
        </span>
        {adapters.length === 0 && (
          <span className="text-ink-3">{TRAINING.none}</span>
        )}
        {!status.venvReady && (
          <span className="text-ink-3">{TRAINING.noVenv}</span>
        )}
        {active && (
          <div className="pt-1">
            <Button
              size="sm"
              variant="secondary"
              disabled={busy}
              onClick={() => void apply(trainRollback)}
            >
              {TRAINING.rollback}
            </Button>
          </div>
        )}
        {error && <span className="text-error">{error}</span>}
      </div>
      {adapters.map((rec) => (
        <AdapterRow
          key={rec.id}
          rec={rec}
          busy={busy}
          onPromote={(id) => void apply(() => trainPromote(id))}
        />
      ))}
    </SettingsGroup>
  );
};
