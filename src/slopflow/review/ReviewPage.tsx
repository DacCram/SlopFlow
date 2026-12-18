import React, { useCallback, useEffect, useState } from "react";
import { Button } from "../../components/ui/Button";
import { Dialog } from "../../components/ui/Dialog";
import { Input } from "../../components/ui/Input";
import { SettingsGroup } from "../../components/ui/SettingsGroup";
import { Textarea } from "../../components/ui/Textarea";
import { ToggleSwitch } from "../../components/ui/ToggleSwitch";
import {
  approveConfusion,
  deleteConfusion,
  exportLearning,
  listConfusions,
  listDictations,
  purgeLearning,
  verifyDictation,
  type ApiResult,
} from "../api";
import { COPY, REVIEW } from "../copy";
import { useSlopFlowSettings } from "../profiles/useSlopFlowSettings";
import type { ConfusionPair, DictationRecord } from "../types";
import { TrainingGroup } from "./TrainingGroup";

const PAGE = 25;

const Calm: React.FC<{ text: string }> = ({ text }) => (
  <p className="px-4 py-3 text-xs text-ink-3">{text}</p>
);

const when = (ms: number) => new Date(ms).toLocaleString();

const DictationRow: React.FC<{
  rec: DictationRecord;
  onChanged: (r: DictationRecord) => void;
  onError: (e: string) => void;
}> = ({ rec, onChanged, onError }) => {
  const [editing, setEditing] = useState(false);
  const [draft, setDraft] = useState("");

  const save = async (text: string) => {
    const r = await verifyDictation(rec.id, text);
    if (r.status === "ok") {
      onChanged(r.data);
      setEditing(false);
    } else {
      onError(r.status === "error" ? r.error : COPY.saveError);
    }
  };

  const line = (label: string, value: string) => (
    <p className="text-sm">
      <span className="text-xs text-ink-3 mr-2">{label}</span>
      {value}
    </p>
  );

  return (
    <li className="px-4 py-3 space-y-1">
      <p className="text-xs text-ink-3">
        {rec.processName || REVIEW.unknownApp} {"\u00b7"} {when(rec.createdAt)}
      </p>
      {line(REVIEW.raw, rec.rawAsr)}
      {line(REVIEW.cleaned, rec.cleaned)}
      {line(REVIEW.pasted, rec.pasted)}
      {editing ? (
        <div className="space-y-2">
          <Textarea
            variant="compact"
            className="w-full"
            value={draft}
            onChange={(e) => setDraft(e.target.value)}
          />
          <div className="flex gap-2">
            <Button size="sm" onClick={() => save(draft)}>
              {REVIEW.save}
            </Button>
            <Button
              size="sm"
              variant="secondary"
              onClick={() => setEditing(false)}
            >
              {REVIEW.cancel}
            </Button>
          </div>
        </div>
      ) : (
        <div className="flex items-center gap-2">
          <p className="text-sm flex-1">
            <span className="text-xs text-ink-3 mr-2">{REVIEW.verified}</span>
            {rec.verified ?? (
              <span className="text-ink-3">{REVIEW.notVerified}</span>
            )}
          </p>
          {rec.verified == null && (
            <Button
              size="sm"
              variant="secondary"
              onClick={() => save(rec.pasted)}
            >
              {REVIEW.markVerified}
            </Button>
          )}
          <Button
            size="sm"
            variant="secondary"
            onClick={() => {
              setDraft(rec.verified ?? rec.pasted);
              setEditing(true);
            }}
          >
            {REVIEW.editVerified}
          </Button>
        </div>
      )}
    </li>
  );
};

type Confirm = { kind: "older"; days: number } | { kind: "all" } | null;

export const ReviewPage: React.FC = () => {
  const { settings, update, error: settingsError } = useSlopFlowSettings();
  const [records, setRecords] = useState<DictationRecord[]>([]);
  const [hasMore, setHasMore] = useState(false);
  const [historyState, setHistoryState] = useState<
    "loading" | "ok" | "unavailable" | "error"
  >("loading");
  const [confusions, setConfusions] = useState<ConfusionPair[]>([]);
  const [confusionState, setConfusionState] = useState<
    "loading" | "ok" | "unavailable" | "error"
  >("loading");
  const [message, setMessage] = useState<string | null>(null);
  const [days, setDays] = useState("30");
  const [confirm, setConfirm] = useState<Confirm>(null);

  const loadPage = useCallback(async (offset: number) => {
    const r = await listDictations(PAGE, offset);
    if (r.status === "ok") {
      setRecords((prev) => (offset === 0 ? r.data : [...prev, ...r.data]));
      setHasMore(r.data.length === PAGE);
      setHistoryState("ok");
    } else {
      setHistoryState(r.status === "unavailable" ? "unavailable" : "error");
    }
  }, []);

  const loadConfusions = useCallback(async () => {
    const r = await listConfusions();
    if (r.status === "ok") {
      setConfusions(r.data);
      setConfusionState("ok");
    } else {
      setConfusionState(r.status === "unavailable" ? "unavailable" : "error");
    }
  }, []);

  useEffect(() => {
    loadPage(0);
    loadConfusions();
  }, [loadPage, loadConfusions]);

  const report = (r: ApiResult<unknown>) => {
    if (r.status === "error") setMessage(r.error);
    else if (r.status === "unavailable") setMessage(COPY.unavailableBody);
  };

  const onApprove = async (c: ConfusionPair) => {
    const r = await approveConfusion(c.id, !c.approved);
    report(r);
    if (r.status === "ok") {
      setConfusions((prev) =>
        prev.map((x) => (x.id === c.id ? { ...x, approved: !c.approved } : x)),
      );
    }
  };

  const onDelete = async (c: ConfusionPair) => {
    const r = await deleteConfusion(c.id);
    report(r);
    if (r.status === "ok") {
      setConfusions((prev) => prev.filter((x) => x.id !== c.id));
    }
  };

  const onExport = async () => {
    const r = await exportLearning();
    if (r.status === "ok") setMessage(`${REVIEW.exportedTo} ${r.data.path}`);
    else report(r);
  };

  const runPurge = async () => {
    const c = confirm;
    setConfirm(null);
    if (!c) return;
    const r = await purgeLearning(c.kind === "all" ? null : c.days);
    if (r.status === "ok") {
      setMessage(`${REVIEW.deletedCount} ${r.data.deleted} ${REVIEW.entries}`);
      loadPage(0);
      loadConfusions();
    } else {
      report(r);
    }
  };

  const daysNum = Math.max(1, Math.floor(Number(days)) || 0);

  return (
    <div className="space-y-6">
      {(message || settingsError) && (
        <p className="text-xs text-ink-3 px-4">
          {message ?? `${COPY.saveError}: ${settingsError}`}
        </p>
      )}

      <SettingsGroup title={REVIEW.learningGroup}>
        {settings && (
          <ToggleSwitch
            label={REVIEW.pauseLearning}
            description={REVIEW.pauseLearningDesc}
            grouped
            checked={settings.learning.paused}
            onChange={(v) => update((s) => void (s.learning.paused = v))}
          />
        )}
      </SettingsGroup>

      <SettingsGroup title={REVIEW.historyGroup}>
        {historyState === "unavailable" && <Calm text={COPY.unavailableBody} />}
        {historyState === "error" && <Calm text={COPY.loadError} />}
        {historyState === "ok" && records.length === 0 && (
          <Calm text={REVIEW.historyEmpty} />
        )}
        {records.length > 0 && (
          <ul className="divide-y divide-line">
            {records.map((rec) => (
              <DictationRow
                key={rec.id}
                rec={rec}
                onError={setMessage}
                onChanged={(n) =>
                  setRecords((prev) => prev.map((x) => (x.id === n.id ? n : x)))
                }
              />
            ))}
          </ul>
        )}
        {hasMore && (
          <div className="px-4 py-2">
            <Button
              size="sm"
              variant="secondary"
              onClick={() => loadPage(records.length)}
            >
              {REVIEW.loadMore}
            </Button>
          </div>
        )}
      </SettingsGroup>

      <SettingsGroup title={REVIEW.confusionGroup}>
        {confusionState === "unavailable" && (
          <Calm text={COPY.unavailableBody} />
        )}
        {confusionState === "error" && <Calm text={COPY.loadError} />}
        {confusionState === "ok" && confusions.length === 0 && (
          <Calm text={REVIEW.confusionEmpty} />
        )}
        {confusions.length > 0 && (
          <ul className="divide-y divide-line">
            {confusions.map((c) => (
              <li key={c.id} className="px-4 py-2 flex items-center gap-3">
                <div className="flex-1 text-sm">
                  <span className="text-xs text-ink-3 mr-1">
                    {REVIEW.heardArrow}
                  </span>
                  {c.heard}
                  <span className="text-xs text-ink-3 mx-2">
                    {REVIEW.intendedArrow}
                  </span>
                  {c.intended}
                  <span className="block text-xs text-ink-3">
                    {`${REVIEW.seenTimes} ${c.count} \u00b7 ${c.appScope ?? REVIEW.globalScope}`}
                  </span>
                </div>
                <ToggleSwitch
                  label={REVIEW.approved}
                  description={c.approved ? REVIEW.unapprove : REVIEW.approve}
                  checked={c.approved}
                  onChange={() => onApprove(c)}
                />
                <Button
                  size="sm"
                  variant="danger-ghost"
                  onClick={() => onDelete(c)}
                >
                  {REVIEW.delete}
                </Button>
              </li>
            ))}
          </ul>
        )}
      </SettingsGroup>

      <TrainingGroup />

      <SettingsGroup title={REVIEW.dataGroup}>
        <div className="px-4 py-3 space-y-3">
          <div className="flex items-center gap-3">
            <p className="text-xs text-ink-3 flex-1">{REVIEW.exportDesc}</p>
            <Button size="sm" variant="secondary" onClick={onExport}>
              {REVIEW.export}
            </Button>
          </div>
          <div className="flex items-center gap-2">
            <span className="text-sm">{REVIEW.deleteOlder}</span>
            <Input
              variant="compact"
              type="number"
              min={1}
              className="w-20"
              value={days}
              onChange={(e) => setDays(e.target.value)}
            />
            <span className="text-sm flex-1">{REVIEW.days}</span>
            <Button
              size="sm"
              variant="danger-ghost"
              onClick={() => setConfirm({ kind: "older", days: daysNum })}
            >
              {REVIEW.deleteOlderAction}
            </Button>
          </div>
          <div className="flex justify-end">
            <Button
              size="sm"
              variant="danger-ghost"
              onClick={() => setConfirm({ kind: "all" })}
            >
              {REVIEW.deleteAll}
            </Button>
          </div>
        </div>
      </SettingsGroup>

      <Dialog
        open={confirm !== null}
        onOpenChange={(o) => {
          if (!o) setConfirm(null);
        }}
        title={REVIEW.confirmTitle}
        description={
          confirm?.kind === "all" ? REVIEW.confirmAll : REVIEW.confirmOlder
        }
        closeLabel={REVIEW.close}
        footer={
          <div className="flex justify-end gap-2">
            <Button variant="secondary" onClick={() => setConfirm(null)}>
              {REVIEW.cancel}
            </Button>
            <Button variant="danger" onClick={runPurge}>
              {REVIEW.confirmYes}
            </Button>
          </div>
        }
      >
        <p className="text-sm">
          {confirm?.kind === "older"
            ? `${REVIEW.deleteOlder} ${confirm.days} ${REVIEW.days}`
            : REVIEW.deleteAll}
        </p>
      </Dialog>
    </div>
  );
};
