// English UI copy for the SlopFlow pages. Kept as literals here (not in the locale files) so
// the pages stay self-contained; the lint rule only flags literal JSX text.

import type {
  CleanupLevel,
  MicProfile,
  QualityMode,
  WithholdReason,
} from "./types";

export const COPY = {
  navLabel: "SlopFlow",
  title: "SlopFlow",
  tabSettings: "Settings",
  tabDiagnostics: "Diagnostics",
  unavailableTitle: "Waiting for the SlopFlow backend",
  unavailableBody:
    "The SlopFlow engine is not connected in this build yet. Everything here will come alive once it is; nothing is wrong.",
  loading: "Loading...",
  loadError: "Could not load SlopFlow data",
  retry: "Retry",
  saveError: "Could not save",

  micGroup: "Microphone",
  micProfile: "Mic profile",
  micProfileDesc: "Picks the audio conditioning and voice-detection preset.",
  holdMode: "AirPods hold mode",
  holdModeDesc:
    "Smart Session Hold keeps the Bluetooth mic open briefly between dictations so the next one starts instantly. On-demand releases it right away.",
  idleGrace: "Idle grace",
  idleGraceDesc: "How long the AirPods mic stays open after a dictation.",
  readyChime: "Mic-ready chime",
  readyChimeDesc:
    "A subtle chime when the AirPods mic starts delivering audio.",

  qualityGroup: "Quality and GPU",
  qualityMode: "Quality mode",
  qualityModeDesc:
    "Balanced stays small, Max Quality uses a bigger model, Gaming runs on the CPU and leaves the GPU alone.",
  vramCap: "VRAM cap",
  vramCapDesc: "Hard limit on the GPU memory SlopFlow may keep resident.",
  autoGaming: "Auto Gaming mode",
  autoGamingDesc: "Switch to Gaming automatically when GPU memory is tight.",

  cleanupGroup: "Cleanup",
  cleanupLevel: "Cleanup level",
  cleanupLevelDesc:
    "Raw pastes the transcript as is, Light fixes punctuation and fillers, Polished also tidies phrasing.",
  spokenCommands: "Spoken commands",
  spokenCommandsDesc: "Understand phrases like new line or period.",

  pasteGroup: "Paste",
  restoreClipboard: "Restore clipboard",
  restoreClipboardDesc: "Put back what was on the clipboard after pasting.",
  excludeHistory: "Keep dictations out of Win+V history",
  excludeHistoryDesc:
    "Marks the temporary clipboard text so it never reaches clipboard history or the cloud clipboard.",
  verifyFocus: "Verify focus before pasting",
  verifyFocusDesc:
    "If you switched windows while dictating, hold the text back instead of pasting it into the wrong place.",

  diagModels: "Models",
  diagBackend: "ASR backend",
  diagAsrModel: "ASR model",
  diagCleanupModel: "Cleanup model",
  diagAccelerator: "Accelerator",
  diagLlm: "Cleanup LLM",
  diagResources: "Resources",
  diagRam: "RAM used",
  diagVram: "VRAM",
  diagVramBudget: "SlopFlow VRAM",
  diagMic: "Microphone",
  diagHfp: "Hands-free (HFP) active",
  diagReady: "Last mic ready",
  diagHold: "Hold remaining",
  diagStream: "Stream open",
  diagHook: "Caps Lock hook",
  diagAudio: "Last dictation audio",
  diagSnr: "SNR",
  diagSpeechLevel: "Speech level",
  diagPeak: "Peak",
  diagGain: "Applied gain",
  diagLatency: "Per-stage latency",
  diagWarnings: "Warnings",
  lvlGroup: "Live input",
  lvlHint: "Updates while the microphone is capturing.",
  lvlIdle: "No signal yet",
  testGroup: "Raw vs Conditioned",
  testBody:
    "Records a few seconds, then lets you hear the raw capture and the conditioned audio SlopFlow sends to the recognizer.",
  testRecord: "Record test",
  testRecording: "Recording...",
  testRaw: "Raw",
  testConditioned: "Conditioned",
  testPlaying: "Playing...",
  yes: "Yes",
  no: "No",
  active: "Active",
  inactive: "Inactive",
  running: "Running",
  stopped: "Stopped",
  none: "None",
  unknown: "Unknown",
} as const;

export const MIC_PROFILE_LABEL: Record<MicProfile, string> = {
  airPodsHfp: "AirPods (Hands-Free)",
  wiredUsbWideband: "Wired USB wideband (Plantronics Blackwire 3220)",
  generic: "Generic microphone",
};

export const QUALITY_LABEL: Record<QualityMode, string> = {
  balanced: "Balanced (up to 3.0 GB VRAM)",
  maxQuality: "Max Quality (4.5 to 6.0 GB VRAM)",
  gaming: "Gaming (CPU only)",
};

export const CLEANUP_LABEL: Record<CleanupLevel, string> = {
  raw: "Raw",
  light: "Light",
  polished: "Polished",
};

export const HOLD_SMART = "smartSessionHold";
export const HOLD_INSTANT = "instantRelease";
export const HOLD_LABEL: Record<string, string> = {
  [HOLD_SMART]: "Smart Session Hold",
  [HOLD_INSTANT]: "On-demand (release immediately)",
};

export const WITHHOLD_LABEL: Record<WithholdReason, string> = {
  focusChanged: "Focus moved to another window",
  passwordField: "Password or private field",
  elevatedTarget: "Target window is elevated",
  noTarget: "No window to paste into",
  emptyText: "Nothing to paste",
};

export const STAGE_LABELS: [string, string][] = [
  ["captureMs", "Capture"],
  ["conditioningMs", "Conditioning"],
  ["asrMs", "Recognition"],
  ["cleanupMs", "Cleanup"],
  ["pasteMs", "Paste"],
  ["releaseToPasteMs", "Release to paste"],
];
