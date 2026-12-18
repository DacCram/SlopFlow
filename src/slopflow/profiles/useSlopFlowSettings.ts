import { useCallback, useEffect, useRef, useState } from "react";
import { COPY } from "../copy";
import { getSettings, setSettings } from "../api";
import type { SlopFlowSettings } from "../types";

/** Load SlopFlow settings and save edits optimistically (rolled back if the backend refuses). */
export function useSlopFlowSettings() {
  const [settings, setLocal] = useState<SlopFlowSettings | null>(null);
  const [unavailable, setUnavailable] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const latest = useRef<SlopFlowSettings | null>(null);

  useEffect(() => {
    let alive = true;
    getSettings().then((r) => {
      if (!alive) return;
      if (r.status === "ok") {
        latest.current = r.data;
        setLocal(r.data);
      } else if (r.status === "unavailable") {
        setUnavailable(true);
      } else {
        setError(r.error);
      }
    });
    return () => {
      alive = false;
    };
  }, []);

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

  return { settings, unavailable, error, update };
}
