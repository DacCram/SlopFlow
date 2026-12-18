import React, { useEffect, useState } from "react";
import { Button } from "../../components/ui/Button";
import { Dropdown } from "../../components/ui/Dropdown";
import { Input } from "../../components/ui/Input";
import { SettingsGroup } from "../../components/ui/SettingsGroup";
import { getBuiltinProfiles } from "../api";
import {
  CATEGORY_LABEL,
  CLEANUP_LABEL,
  COPY,
  PASTE_METHOD_LABEL,
  PROFILES,
} from "../copy";
import {
  AppCategorySchema,
  CleanupLevelSchema,
  PasteMethodSchema,
  type AppProfile,
} from "../types";
import { useSlopFlowSettings } from "./useSlopFlowSettings";

const INHERIT = "inherit";
const DEFAULT_PASTE = "default";

const options = (labels: Record<string, string>) =>
  Object.entries(labels).map(([value, label]) => ({ value, label }));

const splitList = (s: string) =>
  s
    .split(",")
    .map((x) => x.trim())
    .filter((x) => x.length > 0);

const newProfile = (): AppProfile => ({
  id: `user-${Date.now().toString(36)}`,
  name: "",
  processNames: [],
  titleContains: [],
  category: "other",
  cleanupLevel: null,
  literal: false,
  qualityOverride: null,
  pasteMethod: null,
  learning: true,
  contextCapture: true,
  trailingSpace: false,
  builtin: false,
});

const summary = (p: AppProfile) => {
  const parts = [...(p.processNames ?? []), ...(p.titleContains ?? [])];
  return parts.length > 0 ? parts.join(", ") : PROFILES.noMatchers;
};

const Check: React.FC<{
  label: string;
  checked: boolean;
  onChange: (v: boolean) => void;
}> = ({ label, checked, onChange }) => (
  <label className="flex items-center gap-2 text-sm cursor-pointer">
    <input
      type="checkbox"
      checked={checked}
      onChange={(e) => onChange(e.target.checked)}
    />
    {label}
  </label>
);

const Field: React.FC<{ label: string; children: React.ReactNode }> = ({
  label,
  children,
}) => (
  <div className="space-y-1">
    <p className="text-xs text-ink-3">{label}</p>
    {children}
  </div>
);

const Editor: React.FC<{
  initial: AppProfile;
  onSave: (p: AppProfile) => void;
  onCancel: () => void;
}> = ({ initial, onSave, onCancel }) => {
  const [p, setP] = useState<AppProfile>(initial);
  const [procs, setProcs] = useState((initial.processNames ?? []).join(", "));
  const [titles, setTitles] = useState(
    (initial.titleContains ?? []).join(", "),
  );
  const [problem, setProblem] = useState<string | null>(null);

  const submit = () => {
    const processNames = splitList(procs).map((x) => x.toLowerCase());
    const titleContains = splitList(titles);
    if (p.name.trim() === "") return setProblem(PROFILES.needsName);
    if (processNames.length === 0 && titleContains.length === 0)
      return setProblem(PROFILES.needsMatcher);
    onSave({ ...p, name: p.name.trim(), processNames, titleContains });
  };

  return (
    <div className="px-4 py-3 space-y-3">
      <Field label={PROFILES.name}>
        <Input
          className="w-full"
          value={p.name}
          onChange={(e) => setP({ ...p, name: e.target.value })}
        />
      </Field>
      <Field label={PROFILES.processes}>
        <Input
          className="w-full"
          value={procs}
          onChange={(e) => setProcs(e.target.value)}
        />
      </Field>
      <Field label={PROFILES.titles}>
        <Input
          className="w-full"
          value={titles}
          onChange={(e) => setTitles(e.target.value)}
        />
      </Field>
      <div className="flex flex-wrap gap-4">
        <Field label={PROFILES.category}>
          <Dropdown
            options={options(CATEGORY_LABEL)}
            selectedValue={p.category}
            onSelect={(v) => {
              const c = AppCategorySchema.safeParse(v);
              if (c.success) setP({ ...p, category: c.data });
            }}
          />
        </Field>
        <Field label={PROFILES.cleanupLevel}>
          <Dropdown
            options={[
              { value: INHERIT, label: PROFILES.inheritLevel },
              ...options(CLEANUP_LABEL),
            ]}
            selectedValue={p.cleanupLevel ?? INHERIT}
            onSelect={(v) => {
              const c = CleanupLevelSchema.safeParse(v);
              setP({ ...p, cleanupLevel: c.success ? c.data : null });
            }}
          />
        </Field>
        <Field label={PROFILES.pasteMethod}>
          <Dropdown
            options={[
              { value: DEFAULT_PASTE, label: PROFILES.defaultPaste },
              ...options(PASTE_METHOD_LABEL),
            ]}
            selectedValue={p.pasteMethod ?? DEFAULT_PASTE}
            onSelect={(v) => {
              const m = PasteMethodSchema.safeParse(v);
              setP({ ...p, pasteMethod: m.success ? m.data : null });
            }}
          />
        </Field>
      </div>
      <div className="space-y-1">
        <Check
          label={PROFILES.literal}
          checked={p.literal ?? false}
          onChange={(v) => setP({ ...p, literal: v })}
        />
        <Check
          label={PROFILES.learning}
          checked={p.learning ?? true}
          onChange={(v) => setP({ ...p, learning: v })}
        />
        <Check
          label={PROFILES.contextCapture}
          checked={p.contextCapture ?? true}
          onChange={(v) => setP({ ...p, contextCapture: v })}
        />
        <Check
          label={PROFILES.trailingSpace}
          checked={p.trailingSpace ?? false}
          onChange={(v) => setP({ ...p, trailingSpace: v })}
        />
      </div>
      {problem && <p className="text-xs text-error">{problem}</p>}
      <div className="flex gap-2">
        <Button size="sm" onClick={submit}>
          {PROFILES.save}
        </Button>
        <Button size="sm" variant="secondary" onClick={onCancel}>
          {PROFILES.cancel}
        </Button>
      </div>
    </div>
  );
};

export const ProfilesPage: React.FC = () => {
  const { settings, update, error } = useSlopFlowSettings();
  const [builtins, setBuiltins] = useState<AppProfile[] | null>(null);
  const [editing, setEditing] = useState<AppProfile | null>(null);

  useEffect(() => {
    let alive = true;
    getBuiltinProfiles().then((r) => {
      if (alive && r.status === "ok") setBuiltins(r.data);
    });
    return () => {
      alive = false;
    };
  }, []);

  const save = (p: AppProfile) => {
    setEditing(null);
    update((s) => {
      const i = s.profiles.findIndex((x) => x.id === p.id);
      if (i >= 0) s.profiles[i] = p;
      else s.profiles.push(p);
    });
  };

  const remove = (id: string) =>
    update((s) => {
      s.profiles = s.profiles.filter((x) => x.id !== id);
    });

  const row = (p: AppProfile, actions?: React.ReactNode) => (
    <li key={p.id} className="px-4 py-2 flex items-center gap-3">
      <div className="flex-1 min-w-0">
        <p className="text-sm font-medium">
          {p.name}{" "}
          <span className="text-xs text-ink-3">
            {CATEGORY_LABEL[p.category] ?? p.category}
          </span>
        </p>
        <p className="text-xs text-ink-3 truncate">
          {PROFILES.matches}: {summary(p)}
        </p>
      </div>
      {actions}
    </li>
  );

  return (
    <div className="space-y-6">
      {error && (
        <p className="text-xs text-ink-3 px-4">
          {COPY.saveError}: {error}
        </p>
      )}

      <SettingsGroup title={PROFILES.userGroup}>
        {editing ? (
          <Editor
            initial={editing}
            onSave={save}
            onCancel={() => setEditing(null)}
          />
        ) : (
          <>
            {settings && settings.profiles.length === 0 && (
              <p className="px-4 py-3 text-xs text-ink-3">
                {PROFILES.userEmpty}
              </p>
            )}
            {settings && settings.profiles.length > 0 && (
              <ul className="divide-y divide-line">
                {settings.profiles.map((p) =>
                  row(
                    p,
                    <>
                      <Button
                        size="sm"
                        variant="secondary"
                        onClick={() => setEditing(p)}
                      >
                        {PROFILES.edit}
                      </Button>
                      <Button
                        size="sm"
                        variant="danger-ghost"
                        onClick={() => remove(p.id)}
                      >
                        {PROFILES.delete}
                      </Button>
                    </>,
                  ),
                )}
              </ul>
            )}
            {settings && (
              <div className="px-4 py-2">
                <Button
                  size="sm"
                  variant="secondary"
                  onClick={() => setEditing(newProfile())}
                >
                  {PROFILES.add}
                </Button>
              </div>
            )}
          </>
        )}
      </SettingsGroup>

      <SettingsGroup title={PROFILES.builtinGroup}>
        {builtins === null && (
          <p className="px-4 py-3 text-xs text-ink-3">
            {PROFILES.unavailableBuiltins}
          </p>
        )}
        {builtins && (
          <ul className="divide-y divide-line">
            {builtins.map((p) =>
              row(
                p,
                <span className="text-xs text-ink-3">{PROFILES.readOnly}</span>,
              ),
            )}
          </ul>
        )}
      </SettingsGroup>
    </div>
  );
};
