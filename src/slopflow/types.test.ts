// Standalone assert check (same convention as the other tests in this repo). Run with:
//   bun test src/slopflow     (or: bun src/slopflow/types.test.ts)
// Fixtures are JSON shaped exactly like serde output of the Rust contracts.
import assert from "node:assert/strict";
import { isMissingCommand } from "./api";
import {
  AirPodsHoldModeSchema,
  ConfusionPairSchema,
  DictationRecordSchema,
  ExportResultSchema,
  PurgeResultSchema,
  AppProfileSchema,
  DiagnosticsSchema,
  LevelMeterSchema,
  ModeWarningSchema,
  PasteDecisionSchema,
  PasteReportSchema,
  SlopFlowSettingsSchema,
  WithheldEventSchema,
} from "./types";

const preset = (hp: number, th: number, pre: number) => ({
  conditioning: {
    enabled: true,
    dcRemoval: true,
    highpassHz: hp,
    targetSpeechRmsDbfs: -20,
    maxGainDb: 24,
    compressorThresholdDbfs: -18,
    compressorRatio: 3,
    limiterCeilingDbfs: -1,
    silenceFloorDbfs: -62,
    extraDenoise: false,
  },
  vad: {
    threshold: th,
    negThreshold: 0.15,
    prePadMs: 320,
    hangoverMs: 550,
    minSpeechMs: 90,
    minUtteranceRmsDbfs: -60,
  },
  prerollMs: pre,
});

const settingsJson = {
  contractVersion: 1,
  ptt: {
    vk: 20,
    minHoldMs: 180,
    escape: "shiftCapsLock",
    doubleTapWindowMs: 300,
    maxHoldMs: 300000,
    watchdogReleaseTicks: 3,
    toggleMode: false,
    doubleTapLatch: true,
  },
  mic: {
    activeProfile: "airPodsHfp",
    airpodsEndpoint: null,
    wiredEndpoint: {
      endpointId: "{0.0.1}.{abc}",
      friendlyName: "Plantronics Blackwire 3220",
      containerId: null,
      isBluetooth: false,
      isHandsFree: false,
      nativeSampleRate: 48000,
    },
    airpodsHold: { kind: "smartSessionHold", idleGraceMs: 20000 },
    readyChime: false,
    airpodsPreset: preset(75, 0.25, 450),
    wiredPreset: preset(80, 0.3, 400),
    genericPreset: preset(75, 0.3, 400),
    preferWiredForDictation: false,
    restoreOutputDevice: true,
    skipVirtualMics: true,
  },
  quality: {
    mode: "balanced",
    balancedAsr: "parakeet-unified-en-0.6b",
    balancedCleanup: "s1-mini-q4km",
    maxAsr: "cohere-transcribe-2.0",
    maxCleanup: null,
    gamingAsr: "parakeet-unified-en-0.6b",
    vramCapMb: 6000,
    autoGaming: true,
    gamingVramPressurePct: 85,
    llmIdleUnloadS: 600,
    speculativeDecoding: true,
    livePreview: true,
    maxRefineAsr: "cohere-transcribe-2.0",
    balancedRefineAsr: null,
  },
  cleanup: {
    level: "polished",
    llmTimeoutMs: 1200,
    maxLengthDriftPct: 40,
    snippets: [{ trigger: "sig", expansion: "Best regards" }],
    spokenCommands: true,
  },
  context: {
    enabled: true,
    captureNearbyText: true,
    excludedProcesses: ["keepass.exe"],
    captureBudgetMs: 150,
  },
  learning: {
    enabled: true,
    paused: false,
    storeAudio: true,
    audioCapMb: 5120,
    observeEdits: true,
    observeWindowS: 20,
    fewShotK: 10,
    glossaryK: 40,
    dictionary: ["Slopcards"],
  },
  paste: {
    restoreClipboard: true,
    excludeFromClipboardHistory: true,
    verifyFocus: true,
    pasteIntoNewFocus: true,
  },
  profiles: [
    {
      id: "terminal",
      name: "Terminal",
      processNames: ["wt.exe"],
      titleContains: [],
      category: "terminal",
      cleanupLevel: null,
      literal: true,
      qualityOverride: null,
      pasteMethod: "ctrlShiftV",
      learning: true,
      contextCapture: true,
      trailingSpace: false,
      builtin: true,
    },
  ],
  historyRetentionDays: 90,
};

// settings: round trip is lossless (camelCase keys, nested tagged enum, nulls kept)
{
  const parsed = SlopFlowSettingsSchema.parse(settingsJson);
  assert.deepEqual(JSON.parse(JSON.stringify(parsed)), settingsJson);
  assert.equal(parsed.mic.airpodsHold.kind, "smartSessionHold");
  assert.equal(parsed.quality.vramCapMb, 6000);
}

// settings: unknown future fields survive (forward compatibility)
{
  const parsed = SlopFlowSettingsSchema.parse({
    ...settingsJson,
    futureField: { a: 1 },
  }) as Record<string, unknown>;
  assert.deepEqual(parsed.futureField, { a: 1 });
}

// settings: snake_case or wrong enum casing is rejected
assert.equal(
  SlopFlowSettingsSchema.safeParse({
    ...settingsJson,
    quality: { ...settingsJson.quality, mode: "max_quality" },
  }).success,
  false,
);
assert.equal(
  SlopFlowSettingsSchema.safeParse({ ...settingsJson, vram_cap: 1 }).success,
  true, // unknown keys are tolerated, but required camelCase keys must exist
);
assert.equal(
  SlopFlowSettingsSchema.safeParse({
    ...settingsJson,
    historyRetentionDays: undefined,
  }).success,
  false,
);

// tagged enums
assert.deepEqual(AirPodsHoldModeSchema.parse({ kind: "instantRelease" }), {
  kind: "instantRelease",
});
assert.deepEqual(
  AirPodsHoldModeSchema.parse({ kind: "smartSessionHold", idleGraceMs: 20000 }),
  { kind: "smartSessionHold", idleGraceMs: 20000 },
);
assert.equal(
  AirPodsHoldModeSchema.safeParse({ kind: "smartSessionHold" }).success,
  false,
);
assert.equal(
  AirPodsHoldModeSchema.safeParse({ kind: "smart_session_hold" }).success,
  false,
);

// paste decisions / reports
assert.deepEqual(
  PasteDecisionSchema.parse({ kind: "paste", method: "ctrlShiftV" }),
  { kind: "paste", method: "ctrlShiftV" },
);
assert.deepEqual(
  PasteDecisionSchema.parse({ kind: "withhold", reason: "elevatedTarget" }),
  { kind: "withhold", reason: "elevatedTarget" },
);
assert.equal(
  PasteDecisionSchema.safeParse({ kind: "withhold", reason: "nope" }).success,
  false,
);
{
  const report = {
    decision: { kind: "withhold", reason: "focusChanged" },
    succeeded: false,
    clipboardRestored: false,
    detail: null,
  };
  assert.deepEqual(PasteReportSchema.parse(report), report);
  // `detail` has #[serde(default)]: absent is fine too
  const { detail: _d, ...noDetail } = report;
  assert.equal(PasteReportSchema.safeParse(noDetail).success, true);
}
assert.deepEqual(
  WithheldEventSchema.parse({ text: "hello", reason: "passwordField" }),
  { text: "hello", reason: "passwordField" },
);

// mode warnings (tagged, camelCase fields)
assert.deepEqual(
  ModeWarningSchema.parse({
    kind: "insufficientVram",
    requested: "maxQuality",
    neededMb: 4500,
    availableMb: 3000,
  }),
  {
    kind: "insufficientVram",
    requested: "maxQuality",
    neededMb: 4500,
    availableMb: 3000,
  },
);

// level meter event
assert.deepEqual(
  LevelMeterSchema.parse({
    rmsDbfs: -30.5,
    peakDbfs: -12,
    snrDb: 18,
    speech: true,
  }),
  { rmsDbfs: -30.5, peakDbfs: -12, snrDb: 18, speech: true },
);

// diagnostics: minimal (all #[serde(default)] optionals absent) and full
{
  const minimal = {
    contractVersion: 1,
    mode: "balanced",
    mic: {
      profile: "airPodsHfp",
      streamOpen: false,
      hfpActive: false,
    },
    llmRunning: false,
    hookActive: true,
  };
  const d = DiagnosticsSchema.parse(minimal);
  assert.equal(d.hookActive, true);
  assert.equal(d.plan, undefined);

  const full = {
    ...minimal,
    mode: "maxQuality",
    plan: {
      mode: "maxQuality",
      asrModelId: "cohere-transcribe-2.0",
      asrAccelerator: "cuda",
      cleanupModelId: null,
      cleanupAccelerator: "cpu",
      speculativeDecoding: true,
      selectiveSecondPass: false,
      estVramMb: 4800,
    },
    warnings: [{ kind: "autoGaming", reason: "VRAM pressure" }],
    vram: {
      totalMb: 8192,
      usedMb: 5000,
      freeMb: 3192,
      processBudgetMb: null,
      processUsageMb: 4100,
      source: "nvml",
      at: 123456,
    },
    ramUsedMb: 2048,
    mic: {
      profile: "airPodsHfp",
      endpoint: null,
      streamOpen: true,
      hfpActive: true,
      lastReadyMs: 640,
      holdRemainingMs: 15000,
    },
    lastStats: {
      durationMs: 4200,
      rawSpeechRmsDbfs: -38,
      speechRmsDbfs: -20,
      peakDbfs: -3,
      snrDb: 21.5,
      speechRatio: 0.7,
      appliedGainDb: 18,
      speechRatePerS: 2.9,
    },
    lastLatency: {
      captureMs: 4200,
      conditioningMs: 12,
      asrMs: 310,
      cleanupMs: 420,
      pasteMs: 35,
      releaseToPasteMs: 780,
      micReadyMs: null,
    },
    llmRunning: true,
    asrAccelerator: "cuda",
  };
  const parsed = DiagnosticsSchema.parse(full);
  assert.equal(parsed.plan?.asrAccelerator, "cuda");
  assert.equal(parsed.vram?.source, "nvml");
  assert.equal(parsed.lastLatency?.releaseToPasteMs, 780);
  assert.equal(parsed.warnings?.[0].kind, "autoGaming");
}

{
  const stats = {
    durationMs: 4200,
    rawSpeechRmsDbfs: -38,
    speechRmsDbfs: -20,
    peakDbfs: -3,
    snrDb: 21.5,
    speechRatio: 0.7,
    appliedGainDb: 18,
    speechRatePerS: 2.9,
  };
  const rec = DictationRecordSchema.parse({
    id: 7,
    createdAt: 1700000000000,
    mic: "airPodsHfp",
    stats,
    rawAsr: "um hello",
    cleaned: "Hello",
    pasted: "Hello ",
    verified: null,
    processName: "code.exe",
    windowTitle: "x",
    category: "codeEditor",
    rawWav: null,
    asrModelId: "m",
    cleanupModelId: null,
    mode: "balanced",
    latency: {
      captureMs: 1,
      conditioningMs: 1,
      asrMs: 1,
      cleanupMs: 1,
      pasteMs: 1,
      releaseToPasteMs: 5,
      micReadyMs: null,
    },
  });
  assert.equal(rec.category, "codeEditor");
  assert.equal(rec.verified, null);
  assert.throws(() => DictationRecordSchema.parse({ ...rec, mode: "turbo" }));

  const pair = ConfusionPairSchema.parse({
    id: 1,
    heard: "slop cards",
    intended: "Slopcards",
    phoneticSignature: "SLPKRTS",
    appScope: null,
    confidence: 0.9,
    count: 3,
    lastSeen: 1700000000000,
    approved: false,
  });
  assert.equal(pair.approved, false);
  assert.throws(() => ConfusionPairSchema.parse({ ...pair, count: "3" }));

  assert.equal(PurgeResultSchema.parse({ deleted: 4 }).deleted, 4);
  assert.throws(() => PurgeResultSchema.parse({}));
  assert.equal(
    ExportResultSchema.parse({ path: "C:\\x.json" }).path,
    "C:\\x.json",
  );

  // builtin profile as serde emits it (all defaulted fields present)
  const prof = AppProfileSchema.parse({
    id: "builtin-chat",
    name: "Chat",
    processNames: ["discord.exe"],
    titleContains: [],
    category: "chat",
    cleanupLevel: null,
    literal: false,
    qualityOverride: null,
    pasteMethod: null,
    learning: true,
    contextCapture: true,
    trailingSpace: true,
    builtin: true,
  });
  assert.equal(prof.builtin, true);
  assert.throws(() => AppProfileSchema.parse({ ...prof, category: "game" }));
}

// missing-command detection (Tauri v2 rejection strings)
assert.equal(isMissingCommand("Command slopflow_get_settings not found"), true);
assert.equal(isMissingCommand(new Error("unknown command x")), true);
assert.equal(isMissingCommand("disk full"), false);

console.log("slopflow types: all assertions passed");
