// Thin wrappers over the frozen SlopFlow IPC names (AGENTS.md "IPC command/event names").
// The backend commands are not wired yet: a missing command resolves to
// `{ status: "unavailable" }` so pages render a calm placeholder instead of failing.

import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { z } from "zod";
import {
  AppProfileSchema,
  ConfusionPairSchema,
  DiagnosticsSchema,
  DictationRecordSchema,
  ExportResultSchema,
  PurgeResultSchema,
  EndpointIdentitySchema,
  LevelMeterSchema,
  LlmDownloadProgressSchema,
  LlmStatusSchema,
  ModePlanSchema,
  RecordTestResultSchema,
  SlopFlowSettingsSchema,
  TrainStatusSchema,
  UsageStatsSchema,
  WithheldEventSchema,
  type AppProfile,
  type ConfusionPair,
  type Diagnostics,
  type DictationRecord,
  type ExportResult,
  type PurgeResult,
  type EndpointIdentity,
  type LevelMeter,
  type LlmDownloadProgress,
  type LlmStatus,
  type MicProfile,
  type ModePlan,
  type QualityMode,
  type RecordTestResult,
  type SlopFlowSettings,
  type TrainStatus,
  type UsageStats,
  type WithheldEvent,
} from "./types";

export type ApiResult<T> =
  | { status: "ok"; data: T }
  | { status: "unavailable" }
  | { status: "error"; error: string };

export const COMMANDS = {
  getSettings: "slopflow_get_settings",
  setSettings: "slopflow_set_settings",
  getDiagnostics: "slopflow_get_diagnostics",
  listMics: "slopflow_list_mics",
  setMicProfile: "slopflow_set_mic_profile",
  setQualityMode: "slopflow_set_quality_mode",
  llmStatus: "slopflow_llm_status",
  llmDownload: "slopflow_llm_download",
  trainStatus: "slopflow_train_status",
  trainPromote: "slopflow_train_promote",
  trainRollback: "slopflow_train_rollback",
  recordTest: "slopflow_record_test",
  usageStats: "slopflow_get_usage_stats",
  learningListDictations: "slopflow_learning_list_dictations",
  learningVerify: "slopflow_learning_verify",
  learningListConfusions: "slopflow_learning_list_confusions",
  learningApproveConfusion: "slopflow_learning_approve_confusion",
  learningDeleteConfusion: "slopflow_learning_delete_confusion",
  learningPurge: "slopflow_learning_purge",
  learningExport: "slopflow_learning_export",
  builtinProfiles: "slopflow_builtin_profiles",
} as const;

export const EVENTS = {
  overlayState: "slopflow://overlay-state",
  level: "slopflow://level",
  modeChanged: "slopflow://mode-changed",
  withheld: "slopflow://withheld",
  llmDownload: "slopflow://llm-download",
} as const;

/** Does a rejected `invoke` mean "this command is not registered (yet)"? */
export function isMissingCommand(err: unknown): boolean {
  const msg = typeof err === "string" ? err : String((err as Error)?.message);
  return /command .*not found|unknown command|not registered/i.test(msg);
}

async function call<T>(
  cmd: string,
  schema: z.ZodType<T, z.ZodTypeDef, unknown>,
  args?: Record<string, unknown>,
): Promise<ApiResult<T>> {
  try {
    const raw = await invoke<unknown>(cmd, args);
    const parsed = schema.safeParse(raw);
    if (!parsed.success) {
      return { status: "error", error: parsed.error.message };
    }
    return { status: "ok", data: parsed.data };
  } catch (err) {
    if (isMissingCommand(err)) return { status: "unavailable" };
    return {
      status: "error",
      error: typeof err === "string" ? err : String((err as Error)?.message),
    };
  }
}

/** `slopflow_get_settings() -> SlopFlowSettings` */
export const getSettings = () =>
  call<SlopFlowSettings>(COMMANDS.getSettings, SlopFlowSettingsSchema);

/** `slopflow_set_settings({ settings }) -> SlopFlowSettings` (the stored, normalised copy) */
export const setSettings = (settings: SlopFlowSettings) =>
  call<SlopFlowSettings>(COMMANDS.setSettings, SlopFlowSettingsSchema, {
    settings,
  });

/** `slopflow_get_diagnostics() -> Diagnostics` */
export const getDiagnostics = () =>
  call<Diagnostics>(COMMANDS.getDiagnostics, DiagnosticsSchema);

/** `slopflow_list_mics() -> EndpointIdentity[]` */
export const listMics = () =>
  call<EndpointIdentity[]>(COMMANDS.listMics, EndpointIdentitySchema.array());

/** `slopflow_set_mic_profile({ profile }) -> SlopFlowSettings` */
export const setMicProfile = (profile: MicProfile) =>
  call<SlopFlowSettings>(COMMANDS.setMicProfile, SlopFlowSettingsSchema, {
    profile,
  });

/** `slopflow_set_quality_mode({ mode }) -> ModePlan` */
export const setQualityMode = (mode: QualityMode) =>
  call<ModePlan>(COMMANDS.setQualityMode, ModePlanSchema, { mode });

/** `slopflow_llm_status() -> LlmStatus` */
export const llmStatus = () =>
  call<LlmStatus>(COMMANDS.llmStatus, LlmStatusSchema);

/**
 * `slopflow_llm_download({ modelId }) -> LlmStatus`: fetches and verifies the llama.cpp runtime
 * and a cleanup model (the current plan's when `modelId` is omitted).
 */
export const llmDownload = (modelId?: string) =>
  call<LlmStatus>(COMMANDS.llmDownload, LlmStatusSchema, {
    modelId: modelId ?? null,
  });

/** `slopflow_train_status() -> TrainStatus` (personal cleanup-model adapters). */
export const trainStatus = () =>
  call<TrainStatus>(COMMANDS.trainStatus, TrainStatusSchema);

/** `slopflow_train_promote({ id }) -> TrainStatus` */
export const trainPromote = (id: string) =>
  call<TrainStatus>(COMMANDS.trainPromote, TrainStatusSchema, { id });

/** `slopflow_train_rollback() -> TrainStatus` */
export const trainRollback = () =>
  call<TrainStatus>(COMMANDS.trainRollback, TrainStatusSchema);

/**
 * `slopflow_record_test({ seconds }) -> RecordTestResult`
 * Records `seconds` (default 4) from the active mic and returns absolute paths of the raw and
 * the conditioned WAV so the UI can play them back to back. PROPOSED shape, see types.ts.
 */
export const recordTest = (seconds = 4) =>
  call<RecordTestResult>(COMMANDS.recordTest, RecordTestResultSchema, {
    seconds,
  });

/** `slopflow_get_usage_stats() -> UsageStats` (totals from Handy's history). */
export const getUsageStats = () =>
  call<UsageStats>(COMMANDS.usageStats, UsageStatsSchema);

async function subscribe<T>(
  event: string,
  schema: z.ZodType<T, z.ZodTypeDef, unknown>,
  handler: (payload: T) => void,
): Promise<UnlistenFn> {
  return listen<unknown>(event, (e) => {
    const parsed = schema.safeParse(e.payload);
    if (parsed.success) handler(parsed.data);
  });
}

/** `slopflow://level` (LevelMeter), emitted while capturing. */
export const onLevel = (handler: (m: LevelMeter) => void) =>
  subscribe(EVENTS.level, LevelMeterSchema, handler);

/** `slopflow://mode-changed` (ModePlan). */
export const onModeChanged = (handler: (p: ModePlan) => void) =>
  subscribe(EVENTS.modeChanged, ModePlanSchema, handler);

/** `slopflow://withheld` ({ text, reason }). */
export const onWithheld = (handler: (w: WithheldEvent) => void) =>
  subscribe(EVENTS.withheld, WithheldEventSchema, handler);

/** `slopflow://llm-download` progress while `llmDownload` runs. */
export const onLlmDownload = (handler: (p: LlmDownloadProgress) => void) =>
  subscribe(EVENTS.llmDownload, LlmDownloadProgressSchema, handler);

// ---- learning / review / profiles (P2-C). Backend not wired yet: expect "unavailable". ----

const VoidSchema = z.unknown();

/** `slopflow_learning_list_dictations({ limit, offset }) -> DictationRecord[]` (newest first) */
export const listDictations = (limit: number, offset: number) =>
  call<DictationRecord[]>(
    COMMANDS.learningListDictations,
    DictationRecordSchema.array(),
    { limit, offset },
  );

/** `slopflow_learning_verify({ id, text }) -> DictationRecord` (sets the verified text) */
export const verifyDictation = (id: number, text: string) =>
  call<DictationRecord>(COMMANDS.learningVerify, DictationRecordSchema, {
    id,
    text,
  });

/** `slopflow_learning_list_confusions() -> ConfusionPair[]` */
export const listConfusions = () =>
  call<ConfusionPair[]>(
    COMMANDS.learningListConfusions,
    ConfusionPairSchema.array(),
  );

/** `slopflow_learning_approve_confusion({ id, approved }) -> void` */
export const approveConfusion = (id: number, approved: boolean) =>
  call<unknown>(COMMANDS.learningApproveConfusion, VoidSchema, {
    id,
    approved,
  });

/** `slopflow_learning_delete_confusion({ id }) -> void` */
export const deleteConfusion = (id: number) =>
  call<unknown>(COMMANDS.learningDeleteConfusion, VoidSchema, { id });

/** `slopflow_learning_purge({ olderThanDays }) -> { deleted }` (null = everything) */
export const purgeLearning = (olderThanDays: number | null) =>
  call<PurgeResult>(COMMANDS.learningPurge, PurgeResultSchema, {
    olderThanDays,
  });

/** `slopflow_learning_export() -> { path }` */
export const exportLearning = () =>
  call<ExportResult>(COMMANDS.learningExport, ExportResultSchema);

/** `slopflow_builtin_profiles() -> AppProfile[]` (core::profiles::builtin_profiles) */
export const getBuiltinProfiles = () =>
  call<AppProfile[]>(COMMANDS.builtinProfiles, AppProfileSchema.array());
