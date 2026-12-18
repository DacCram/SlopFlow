import React, { useCallback, useEffect, useState } from "react";
import { useTranslation } from "react-i18next";
import { commands, events } from "@/bindings";
import { Button } from "../../components/ui/Button";
import { Card } from "./Card";

export const LastDictation: React.FC = () => {
  const { t } = useTranslation();
  const [text, setText] = useState<string | null>(null);
  const [copied, setCopied] = useState(false);

  const load = useCallback(async () => {
    try {
      const r = await commands.getHistoryEntries(null, 1);
      if (r.status === "ok") {
        const e = r.data.entries[0];
        setText(e ? (e.post_processed_text ?? e.transcription_text) : "");
      }
    } catch {
      /* history not ready: keep the empty state */
    }
  }, []);

  useEffect(() => {
    void load();
    const unlisten = events.historyUpdatePayload.listen(() => void load());
    return () => {
      void unlisten.then((fn) => fn());
    };
  }, [load]);

  const copy = async () => {
    if (!text) return;
    try {
      await navigator.clipboard.writeText(text);
      setCopied(true);
      window.setTimeout(() => setCopied(false), 1500);
    } catch {
      setCopied(false);
    }
  };

  return (
    <Card
      title={t("home.last.title")}
      action={
        text ? (
          <Button variant="secondary" size="sm" onClick={() => void copy()}>
            {copied ? t("home.last.copied") : t("home.last.copy")}
          </Button>
        ) : undefined
      }
    >
      <div className="px-4 py-3">
        {text ? (
          <p className="text-sm leading-relaxed whitespace-pre-wrap max-h-40 overflow-y-auto">
            {text}
          </p>
        ) : (
          <p className="text-sm text-ink-3">{t("home.last.empty")}</p>
        )}
      </div>
    </Card>
  );
};
