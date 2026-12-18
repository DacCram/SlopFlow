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
  title: "Dictation",
  tabSettings: "Settings",
  tabDiagnostics: "Diagnostics",
  tabReview: "History & Learning",
  tabProfiles: "App profiles",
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
  cleanupModel: "Cleanup model",
  cleanupModelDesc:
    "Runs on this PC (127.0.0.1 only) for Polished cleanup. Downloaded once from the official source and checked against a pinned SHA-256.",
  cleanupModelNone:
    "This mode uses no cleanup model (rules-based cleanup only).",
  cleanupModelInstalled: "Installed; loads on your next Polished dictation.",
  cleanupModelLoaded: "Loaded and ready.",
  cleanupModelMissing:
    "Not downloaded: Polished falls back to rules-based cleanup.",
  cleanupModelLicense:
    "Custom licence: fine for personal use; read the model card before sharing it.",
  download: "Download",
  downloading: "Downloading",
  downloadFailed: "Download failed",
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

// ---- History & Learning, App profiles (P2-C) ------------------------------------------------

export const REVIEW = {
  historyGroup: "Dictation history",
  historyEmpty: "No dictations stored yet.",
  loadMore: "Load more",
  raw: "Heard",
  cleaned: "Cleaned",
  pasted: "Pasted",
  verified: "Verified",
  notVerified: "Not verified yet",
  markVerified: "Mark verified",
  editVerified: "Edit verified text",
  save: "Save",
  cancel: "Cancel",
  unknownApp: "Unknown app",
  confusionGroup: "Learned corrections",
  confusionEmpty: "No learned corrections yet.",
  heardArrow: "heard",
  intendedArrow: "meant",
  approved: "Approved",
  approve: "Approve",
  unapprove: "Unapprove",
  delete: "Delete",
  seenTimes: "seen",
  globalScope: "all apps",
  learningGroup: "Learning",
  pauseLearning: "Pause learning",
  pauseLearningDesc:
    "While paused SlopFlow keeps working but does not learn from your edits.",
  dataGroup: "Your data",
  export: "Export",
  exportDesc: "Write your history and learned corrections to a file.",
  exportedTo: "Exported to",
  deleteOlder: "Delete history older than",
  days: "days",
  deleteOlderAction: "Delete older entries",
  deleteAll: "Delete everything",
  confirmTitle: "Delete history?",
  confirmOlder:
    "This permanently deletes dictations older than the chosen age.",
  confirmAll:
    "This permanently deletes all stored dictations and learned corrections.",
  confirmYes: "Delete",
  deletedCount: "Deleted",
  entries: "entries",
  close: "Close",
};

export const PROFILES = {
  builtinGroup: "Built-in profiles",
  userGroup: "Your profiles",
  userEmpty: "You have not added any profiles yet.",
  readOnly: "Built-in",
  add: "Add profile",
  edit: "Edit",
  delete: "Delete",
  save: "Save",
  cancel: "Cancel",
  name: "Name",
  category: "Category",
  processes: "Programs (exe names, comma separated)",
  titles: "Window title contains (comma separated)",
  cleanupLevel: "Cleanup level",
  inheritLevel: "Use the global setting",
  pasteMethod: "Paste method",
  defaultPaste: "Default for the app",
  literal: "Literal mode (do not restyle the text)",
  learning: "Learn from this app",
  contextCapture: "Read nearby text for context",
  trailingSpace: "Add a trailing space",
  needsMatcher: "Add at least one program or window title.",
  needsName: "Give the profile a name.",
  matches: "Matches",
  noMatchers: "Nothing",
  unavailableBuiltins: "The built-in list is not available yet.",
};

export const CATEGORY_LABEL: Record<string, string> = {
  chat: "Chat",
  email: "Email",
  docs: "Documents",
  codeEditor: "Code editor",
  terminal: "Terminal",
  aiPrompt: "AI prompt",
  browser: "Browser",
  other: "Other",
};

export const PASTE_METHOD_LABEL: Record<string, string> = {
  ctrlV: "Ctrl+V",
  ctrlShiftV: "Ctrl+Shift+V",
  shiftInsert: "Shift+Insert",
  uiaValue: "Set field value",
  unicodeTyping: "Type the text",
};

export const TRAINING = {
  group: "Personal cleanup model",
  activeAdapter: "Using your personal model",
  stockModel: "Using the stock cleanup model.",
  none: "No personal model trained yet. Training runs on this PC from verified dictations; see trainer/README.md.",
  noVenv:
    "The trainer environment is not set up on this PC yet (see trainer/README.md).",
  rollback: "Roll back to the previous model",
  promote: "Use this model",
  wer: "WER",
  hallucination: "hallucination",
  samples: "hold-out samples",
  status: {
    candidate: "candidate",
    active: "active",
    retired: "retired",
    rejected: "rejected by the gate",
  },
} as const;
