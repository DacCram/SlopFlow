// Hand-mirrored TypeScript types + zod schemas for the frozen SlopFlow contracts
// (crates/slopflow-core/src/contracts.rs and settings.rs). Wire format is exactly what
// serde emits: camelCase fields, plain enums as camelCase strings, data enums tagged
// `{ "kind": "...", ...camelCase fields }`, `Option<T>` as `null` (or absent when the Rust
// field has `#[serde(default)]`).
//
// Keep in step with CONTRACT_VERSION; the UI checks it against diagnostics at runtime.

import { z } from "zod";

export const CONTRACT_VERSION = 1;

/** Optional on the wire: Rust `Option<T>` serialises as null; `#[serde(default)]` may omit it. */
const opt = <T extends z.ZodTypeAny>(s: T) => s.nullish();

// ---- enums ----------------------------------------------------------------------------------

export const MicProfileSchema = z.enum([
  "airPodsHfp",
  "wiredUsbWideband",
  "generic",
]);
export type MicProfile = z.infer<typeof MicProfileSchema>;

export const AirPodsHoldModeSchema = z.discriminatedUnion("kind", [
  z.object({
    kind: z.literal("smartSessionHold"),
    idleGraceMs: z.number().int(),
  }),
  z.object({ kind: z.literal("instantRelease") }),
  z.object({ kind: z.literal("alwaysOpen") }),
]);
export type AirPodsHoldMode = z.infer<typeof AirPodsHoldModeSchema>;

export const QualityModeSchema = z.enum(["balanced", "maxQuality", "gaming"]);
export type QualityMode = z.infer<typeof QualityModeSchema>;

export const AcceleratorSchema = z.enum(["cuda", "vulkan", "cpu"]);
export type Accelerator = z.infer<typeof AcceleratorSchema>;

export const VramSourceSchema = z.enum(["nvml", "dxgi", "unknown"]);

export const CleanupLevelSchema = z.enum(["raw", "light", "polished"]);
export type CleanupLevel = z.infer<typeof CleanupLevelSchema>;

export const AppCategorySchema = z.enum([
  "chat",
  "email",
  "docs",
  "codeEditor",
  "terminal",
  "aiPrompt",
  "browser",
  "other",
]);
export type AppCategory = z.infer<typeof AppCategorySchema>;

export const PasteMethodSchema = z.enum([
  "ctrlV",
  "ctrlShiftV",
  "shiftInsert",
  "uiaValue",
  "unicodeTyping",
]);
export type PasteMethod = z.infer<typeof PasteMethodSchema>;

export const WithholdReasonSchema = z.enum([
  "focusChanged",
  "passwordField",
  "elevatedTarget",
  "noTarget",
  "emptyText",
]);
export type WithholdReason = z.infer<typeof WithholdReasonSchema>;

export const OverlayStateSchema = z.enum([
  "hidden",
  "connectingMic",
  "listening",
  "transcribing",
  "cleaning",
  "withheld",
  "error",
]);
export type OverlayState = z.infer<typeof OverlayStateSchema>;

export const CapsEscapeSchema = z.enum([
  "shiftCapsLock",
  "doubleTap",
  "both",
  "none",
]);

// ---- paste ----------------------------------------------------------------------------------

export const PasteDecisionSchema = z.discriminatedUnion("kind", [
  z.object({ kind: z.literal("paste"), method: PasteMethodSchema }),
  z.object({ kind: z.literal("withhold"), reason: WithholdReasonSchema }),
]);
export type PasteDecision = z.infer<typeof PasteDecisionSchema>;

export const PasteReportSchema = z.object({
  decision: PasteDecisionSchema,
  succeeded: z.boolean(),
  clipboardRestored: z.boolean(),
  detail: opt(z.string()),
});
export type PasteReport = z.infer<typeof PasteReportSchema>;

/** Payload of the `slopflow://withheld` event. */
export const WithheldEventSchema = z.object({
  text: z.string(),
  reason: WithholdReasonSchema,
});
export type WithheldEvent = z.infer<typeof WithheldEventSchema>;

// ---- audio / diagnostics --------------------------------------------------------------------

export const EndpointIdentitySchema = z.object({
  endpointId: z.string(),
  friendlyName: z.string(),
  containerId: opt(z.string()),
  isBluetooth: z.boolean().optional(),
  isHandsFree: z.boolean().optional(),
  nativeSampleRate: opt(z.number()),
});
export type EndpointIdentity = z.infer<typeof EndpointIdentitySchema>;

export const AudioStatsSchema = z.object({
  durationMs: z.number(),
  rawSpeechRmsDbfs: z.number(),
  speechRmsDbfs: z.number(),
  peakDbfs: z.number(),
  snrDb: z.number(),
  speechRatio: z.number(),
  appliedGainDb: z.number(),
  speechRatePerS: z.number(),
});
export type AudioStats = z.infer<typeof AudioStatsSchema>;

export const StageLatencySchema = z.object({
  captureMs: z.number(),
  conditioningMs: z.number(),
  asrMs: z.number(),
  cleanupMs: z.number(),
  pasteMs: z.number(),
  releaseToPasteMs: z.number(),
  micReadyMs: opt(z.number()),
});
export type StageLatency = z.infer<typeof StageLatencySchema>;

export const VramSnapshotSchema = z.object({
  totalMb: opt(z.number()),
  usedMb: opt(z.number()),
  freeMb: opt(z.number()),
  processBudgetMb: opt(z.number()),
  processUsageMb: opt(z.number()),
  source: VramSourceSchema,
  at: z.number(),
});
export type VramSnapshot = z.infer<typeof VramSnapshotSchema>;

export const ModePlanSchema = z.object({
  mode: QualityModeSchema,
  asrModelId: z.string(),
  asrAccelerator: AcceleratorSchema,
  cleanupModelId: opt(z.string()),
  cleanupAccelerator: AcceleratorSchema,
  speculativeDecoding: z.boolean(),
  selectiveSecondPass: z.boolean(),
  estVramMb: z.number(),
  refineModelId: opt(z.string()),
});
export type ModePlan = z.infer<typeof ModePlanSchema>;

export const ModeWarningSchema = z.discriminatedUnion("kind", [
  z.object({
    kind: z.literal("insufficientVram"),
    requested: QualityModeSchema,
    neededMb: z.number(),
    availableMb: z.number(),
  }),
  z.object({ kind: z.literal("autoGaming"), reason: z.string() }),
  z.object({ kind: z.literal("gpuFaultFallback"), detail: z.string() }),
]);
export type ModeWarning = z.infer<typeof ModeWarningSchema>;

export const MicStatusSchema = z.object({
  profile: MicProfileSchema,
  endpoint: opt(EndpointIdentitySchema),
  streamOpen: z.boolean(),
  hfpActive: z.boolean(),
  lastReadyMs: opt(z.number()),
  holdRemainingMs: opt(z.number()),
});
export type MicStatus = z.infer<typeof MicStatusSchema>;

export const DiagnosticsSchema = z.object({
  contractVersion: z.number().int(),
  mode: QualityModeSchema,
  plan: opt(ModePlanSchema),
  warnings: z.array(ModeWarningSchema).optional(),
  vram: opt(VramSnapshotSchema),
  ramUsedMb: opt(z.number()),
  mic: MicStatusSchema,
  lastStats: opt(AudioStatsSchema),
  lastLatency: opt(StageLatencySchema),
  llmRunning: z.boolean(),
  asrAccelerator: opt(AcceleratorSchema),
  hookActive: z.boolean(),
});
export type Diagnostics = z.infer<typeof DiagnosticsSchema>;

/** Payload of `slopflow://level`. */
export const LevelMeterSchema = z.object({
  rmsDbfs: z.number(),
  peakDbfs: z.number(),
  snrDb: z.number(),
  speech: z.boolean(),
});
export type LevelMeter = z.infer<typeof LevelMeterSchema>;

/**
 * Result of `slopflow_record_test` (PROPOSED, not in the frozen contracts): a short test
 * recording saved twice so the UI can A/B it. Paths are absolute; the UI plays them through
 * the asset protocol (`convertFileSrc(path, "asset")`).
 */
export const RecordTestResultSchema = z.object({
  rawWavPath: z.string(),
  conditionedWavPath: z.string(),
  stats: opt(AudioStatsSchema),
});
export type RecordTestResult = z.infer<typeof RecordTestResultSchema>;

// ---- settings -------------------------------------------------------------------------------

export const ConditioningConfigSchema = z
  .object({
    enabled: z.boolean(),
    dcRemoval: z.boolean(),
    highpassHz: z.number(),
    targetSpeechRmsDbfs: z.number(),
    maxGainDb: z.number(),
    compressorThresholdDbfs: z.number(),
    compressorRatio: z.number(),
    limiterCeilingDbfs: z.number(),
    silenceFloorDbfs: z.number(),
    extraDenoise: z.boolean(),
  })
  .passthrough();

export const VadParamsSchema = z
  .object({
    threshold: z.number(),
    negThreshold: z.number(),
    prePadMs: z.number(),
    hangoverMs: z.number(),
    minSpeechMs: z.number(),
    minUtteranceRmsDbfs: z.number(),
  })
  .passthrough();

export const AudioPresetSchema = z
  .object({
    conditioning: ConditioningConfigSchema,
    vad: VadParamsSchema,
    prerollMs: z.number(),
  })
  .passthrough();

export const PttConfigSchema = z
  .object({
    vk: z.number().int(),
    minHoldMs: z.number(),
    escape: CapsEscapeSchema,
    doubleTapWindowMs: z.number(),
    maxHoldMs: z.number(),
    watchdogReleaseTicks: z.number(),
    toggleMode: z.boolean(),
    doubleTapLatch: z.boolean().default(true),
  })
  .passthrough();

export const MicSettingsSchema = z
  .object({
    activeProfile: MicProfileSchema,
    airpodsEndpoint: opt(EndpointIdentitySchema),
    wiredEndpoint: opt(EndpointIdentitySchema),
    airpodsHold: AirPodsHoldModeSchema,
    readyChime: z.boolean(),
    airpodsPreset: AudioPresetSchema,
    wiredPreset: AudioPresetSchema,
    genericPreset: AudioPresetSchema,
    preferWiredForDictation: z.boolean().default(false),
    restoreOutputDevice: z.boolean().default(true),
    skipVirtualMics: z.boolean().default(true),
  })
  .passthrough();

export const QualitySettingsSchema = z
  .object({
    mode: QualityModeSchema,
    balancedAsr: z.string(),
    balancedCleanup: opt(z.string()),
    maxAsr: z.string(),
    maxCleanup: opt(z.string()),
    gamingAsr: z.string(),
    vramCapMb: z.number().int(),
    autoGaming: z.boolean(),
    gamingVramPressurePct: z.number().int(),
    llmIdleUnloadS: z.number().int(),
    speculativeDecoding: z.boolean(),
    livePreview: z.boolean().default(true),
    maxRefineAsr: opt(z.string()),
    balancedRefineAsr: opt(z.string()),
  })
  .passthrough();

export const SnippetSchema = z.object({
  trigger: z.string(),
  expansion: z.string(),
});

export const CleanupSettingsSchema = z
  .object({
    level: CleanupLevelSchema,
    llmTimeoutMs: z.number().int(),
    maxLengthDriftPct: z.number().int(),
    snippets: z.array(SnippetSchema),
    spokenCommands: z.boolean(),
  })
  .passthrough();

export const ContextSettingsSchema = z
  .object({
    enabled: z.boolean(),
    captureNearbyText: z.boolean(),
    excludedProcesses: z.array(z.string()),
    captureBudgetMs: z.number().int(),
  })
  .passthrough();

export const LearningSettingsSchema = z
  .object({
    enabled: z.boolean(),
    paused: z.boolean(),
    storeAudio: z.boolean(),
    audioCapMb: z.number().int(),
    observeEdits: z.boolean(),
    observeWindowS: z.number().int(),
    fewShotK: z.number().int(),
    glossaryK: z.number().int(),
    dictionary: z.array(z.string()),
  })
  .passthrough();

export const PasteSettingsSchema = z
  .object({
    restoreClipboard: z.boolean(),
    excludeFromClipboardHistory: z.boolean(),
    verifyFocus: z.boolean(),
    pasteIntoNewFocus: z.boolean().default(true),
  })
  .passthrough();

export const AppProfileSchema = z
  .object({
    id: z.string(),
    name: z.string(),
    processNames: z.array(z.string()).optional(),
    titleContains: z.array(z.string()).optional(),
    category: AppCategorySchema,
    cleanupLevel: opt(CleanupLevelSchema),
    literal: z.boolean().optional(),
    qualityOverride: opt(QualityModeSchema),
    pasteMethod: opt(PasteMethodSchema),
    learning: z.boolean().optional(),
    contextCapture: z.boolean().optional(),
    trailingSpace: z.boolean().optional(),
    builtin: z.boolean().optional(),
  })
  .passthrough();

export const SlopFlowSettingsSchema = z
  .object({
    contractVersion: z.number().int(),
    ptt: PttConfigSchema,
    mic: MicSettingsSchema,
    quality: QualitySettingsSchema,
    cleanup: CleanupSettingsSchema,
    context: ContextSettingsSchema,
    learning: LearningSettingsSchema,
    paste: PasteSettingsSchema,
    profiles: z.array(AppProfileSchema),
    historyRetentionDays: z.number().int(),
  })
  .passthrough();
export type SlopFlowSettings = z.infer<typeof SlopFlowSettingsSchema>;

// ---- learning / review (P2-C) ---------------------------------------------------------------

/** `DictationRecord` (contracts.rs): one stored dictation row. */
export const DictationRecordSchema = z.object({
  id: z.number().int(),
  createdAt: z.number(),
  mic: MicProfileSchema,
  stats: AudioStatsSchema,
  rawAsr: z.string(),
  cleaned: z.string(),
  pasted: z.string(),
  verified: opt(z.string()),
  processName: z.string(),
  windowTitle: z.string(),
  category: AppCategorySchema,
  rawWav: opt(z.string()),
  conditionedWav: opt(z.string()),
  asrModelId: z.string(),
  cleanupModelId: opt(z.string()),
  mode: QualityModeSchema,
  latency: StageLatencySchema,
});
export type DictationRecord = z.infer<typeof DictationRecordSchema>;

/** `ConfusionPair` (contracts.rs). */
export const ConfusionPairSchema = z.object({
  id: z.number().int(),
  heard: z.string(),
  intended: z.string(),
  phoneticSignature: z.string(),
  appScope: opt(z.string()),
  confidence: z.number(),
  count: z.number().int(),
  lastSeen: z.number(),
  approved: z.boolean(),
});
export type ConfusionPair = z.infer<typeof ConfusionPairSchema>;

/** Result of `slopflow_learning_purge` (PROPOSED, not in the frozen contracts). */
export const PurgeResultSchema = z.object({ deleted: z.number().int() });
export type PurgeResult = z.infer<typeof PurgeResultSchema>;

/** Result of `slopflow_learning_export` (PROPOSED): absolute path of the written file. */
export const ExportResultSchema = z.object({ path: z.string() });
export type ExportResult = z.infer<typeof ExportResultSchema>;

export type AppProfile = z.infer<typeof AppProfileSchema>;

/** `slopflow_llm_status` (src-tauri `slopflow::llm::LlmModelStatus`). */
export const LlmModelStatusSchema = z.object({
  id: z.string(),
  name: z.string(),
  sizeBytes: z.number(),
  license: z.string(),
  vramMb: z.number(),
  ready: z.boolean(),
});
export type LlmModelStatus = z.infer<typeof LlmModelStatusSchema>;

/** `slopflow_llm_status` / `slopflow_llm_download` result (`slopflow::llm::LlmStatus`). */
export const LlmStatusSchema = z.object({
  runtime: z.enum(["cuda", "vulkan"]),
  runtimeReady: z.boolean(),
  runtimeDownloadBytes: z.number(),
  planModelId: opt(z.string()),
  models: z.array(LlmModelStatusSchema),
  running: z.boolean(),
  runningModelId: opt(z.string()),
  downloading: z.boolean(),
  lastError: opt(z.string()),
});
export type LlmStatus = z.infer<typeof LlmStatusSchema>;

/** `slopflow://llm-download` event payload (`slopflow::llm::DownloadProgress`). */
export const LlmDownloadProgressSchema = z.object({
  item: z.string(),
  receivedBytes: z.number(),
  totalBytes: z.number(),
  done: z.boolean(),
  error: opt(z.string()),
});
export type LlmDownloadProgress = z.infer<typeof LlmDownloadProgressSchema>;

/** `EvalMetrics` (contracts.rs). */
export const EvalMetricsSchema = z.object({
  samples: z.number(),
  wer: z.number(),
  editsPer100Words: z.number(),
  zeroEditRate: z.number(),
  hallucinationRate: z.number(),
  falseFlipRate: z.number(),
  entityRecall: z.number(),
  latencyP50Ms: z.number(),
  latencyP95Ms: z.number(),
  latencyP99Ms: z.number(),
});
export type EvalMetrics = z.infer<typeof EvalMetricsSchema>;

/** `GateDecision` (contracts.rs). */
export const GateDecisionSchema = z.discriminatedUnion("kind", [
  z.object({ kind: z.literal("promote"), summary: z.string() }),
  z.object({ kind: z.literal("reject"), reasons: z.array(z.string()) }),
]);
export type GateDecision = z.infer<typeof GateDecisionSchema>;

/** `training::AdapterRecord` (slopflow-core). */
export const AdapterRecordSchema = z.object({
  id: z.string(),
  createdAt: z.number(),
  baseModel: z.string(),
  ggufPath: z.string(),
  manifestPath: z.string(),
  holdoutMetrics: EvalMetricsSchema,
  activeMetricsAtTrain: EvalMetricsSchema,
  decision: GateDecisionSchema,
  status: z.enum(["candidate", "active", "retired", "rejected"]),
});
export type AdapterRecord = z.infer<typeof AdapterRecordSchema>;

/** `slopflow_train_status` / `_promote` / `_rollback` result (`slopflow::training::TrainStatus`). */
export const TrainStatusSchema = z.object({
  trainerDir: opt(z.string()),
  venvReady: z.boolean(),
  registry: z.object({
    version: z.number(),
    adapters: z.array(AdapterRecordSchema),
    history: z.array(z.string()),
  }),
});
export type TrainStatus = z.infer<typeof TrainStatusSchema>;

export const UsageStatsSchema = z.object({
  dictations: z.number().int(),
  words: z.number().int(),
  wordsToday: z.number().int(),
  wordsThisWeek: z.number().int(),
  avgWpm: z.number(),
  minutesSaved: z.number(),
  streakDays: z.number().int(),
});
export type UsageStats = z.infer<typeof UsageStatsSchema>;
