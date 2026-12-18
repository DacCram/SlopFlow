//! FROZEN SHARED CONTRACTS (v1).
//!
//! Every type in this file is part of the interface between SlopFlow modules, the Windows
//! platform layer (`slopflow-win`), the Tauri glue (`src-tauri/src/slopflow/`) and the
//! frontend (`src/slopflow/types.ts`, which mirrors these as TypeScript types).
//!
//! Rules (see AGENTS.md "Frozen contracts"):
//! * Do not rename, remove or change the meaning of a field/variant without lead approval.
//! * Adding a new optional field with `#[serde(default)]` is allowed but must be mirrored in
//!   `src/slopflow/types.ts` and in `crates/slopflow-core/tests/contract_fixtures.rs`.
//! * JSON is camelCase on the wire; enums are `{"kind": "..."}`-tagged when they carry data.

use serde::{Deserialize, Serialize};

/// Contract version. Bump on any breaking change; the frontend checks it at startup.
pub const CONTRACT_VERSION: u32 = 1;

// ---------------------------------------------------------------------------------------------
// Time
// ---------------------------------------------------------------------------------------------

/// Monotonic milliseconds. All state machines take time as an input (never read a clock
/// themselves) so they are deterministic and unit-testable.
pub type Millis = u64;

/// Injected clock for components that need "now" (supervisors, stores).
pub trait Clock: Send + Sync {
    fn now_ms(&self) -> Millis;
}

// ---------------------------------------------------------------------------------------------
// Devices & audio
// ---------------------------------------------------------------------------------------------

/// Which kind of microphone is in use. Drives the audio preset.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum MicProfile {
    /// Apple AirPods Pro (or any Bluetooth headset) over the Hands-Free (HFP) profile:
    /// 16 kHz mSBC or 8 kHz CVSD, onboard beamforming/NS, cold-open SCO handshake delay.
    #[default]
    AirPodsHfp,
    /// Wideband wired USB headset (e.g. Plantronics Blackwire 3220).
    WiredUsbWideband,
    /// Anything else (laptop array mic, webcam, ...).
    Generic,
}

/// How the AirPods HFP capture stream is managed between dictations.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    tag = "kind"
)]
pub enum AirPodsHoldMode {
    /// Open on first press, keep warm for `idle_grace_ms` after the last release, then close
    /// so the headset returns to A2DP stereo. Default.
    SmartSessionHold { idle_grace_ms: u32 },
    /// Close the stream right after every dictation (best media quality). The overlay shows
    /// "Connecting AirPods mic…" until real (non-zero) PCM frames arrive.
    InstantRelease,
    /// Keep the AirPods mic open while SlopFlow runs: every press starts instantly, but the
    /// headset stays in Hands-Free (mono, narrowband) for music too.
    AlwaysOpen,
}

impl Default for AirPodsHoldMode {
    fn default() -> Self {
        AirPodsHoldMode::SmartSessionHold {
            idle_grace_ms: 180_000,
        }
    }
}

/// Identity of a WASAPI capture endpoint. `endpoint_id` is the stable
/// `IMMDevice::GetId` string; friendly names change on Bluetooth reconnects, ids do not
/// (but HFP endpoints can be re-created when the headset is re-paired, so we also keep
/// `container_id` to re-find "the same physical headset").
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct EndpointIdentity {
    pub endpoint_id: String,
    pub friendly_name: String,
    /// `PKEY_Device_ContainerId` as a braced GUID string, if available.
    #[serde(default)]
    pub container_id: Option<String>,
    /// True if the endpoint enumerates under the Bluetooth bus (BTHENUM / BTHHFENUM).
    #[serde(default)]
    pub is_bluetooth: bool,
    /// True if it is the Hands-Free (HFP) capture endpoint ("Headset"/"Hands-Free AG Audio").
    #[serde(default)]
    pub is_hands_free: bool,
    /// Device format sample rate reported by WASAPI (8000 = CVSD narrowband, 16000 = mSBC).
    #[serde(default)]
    pub native_sample_rate: Option<u32>,
}

/// Per-utterance audio measurements (computed on the conditioned 16 kHz mono buffer unless
/// noted). dB values are dBFS.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct AudioStats {
    pub duration_ms: u32,
    /// RMS of the raw (pre-conditioning) speech frames.
    pub raw_speech_rms_dbfs: f32,
    /// RMS of speech frames after conditioning.
    pub speech_rms_dbfs: f32,
    pub peak_dbfs: f32,
    /// Estimated SNR: speech-frame energy vs. non-speech-frame energy.
    pub snr_db: f32,
    /// Fraction (0..1) of frames the VAD marked as speech.
    pub speech_ratio: f32,
    /// Gain applied by the loudness stage, in dB.
    pub applied_gain_db: f32,
    /// Rough syllable-rate proxy (energy-envelope peaks per second of speech).
    pub speech_rate_per_s: f32,
}

/// Live state shown by the overlay pill. The overlay never takes focus.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum OverlayState {
    Hidden,
    /// Stream opened, waiting for the first non-zero PCM frames (cold HFP/SCO handshake).
    ConnectingMic,
    /// Real audio is flowing; speak now.
    Listening,
    Transcribing,
    Cleaning,
    /// Result is held (focus changed / password field / elevated target); see toast.
    Withheld,
    Error,
}

// ---------------------------------------------------------------------------------------------
// Push-to-talk (Caps Lock)
// ---------------------------------------------------------------------------------------------

/// Modifier snapshot at the time of a key event.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Modifiers {
    pub shift: bool,
    pub ctrl: bool,
    pub alt: bool,
    pub win: bool,
}

/// Input to the push-to-talk state machine (`ptt::PttMachine`). Produced by the Windows
/// low-level keyboard hook, the watchdog timer and session/desktop notifications.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    tag = "kind"
)]
pub enum PttInput {
    /// The PTT key (default VK_CAPITAL) went down. OS auto-repeat produces repeated KeyDowns.
    KeyDown {
        t: Millis,
        mods: Modifiers,
        injected: bool,
    },
    KeyUp {
        t: Millis,
        mods: Modifiers,
        injected: bool,
    },
    /// Any other key went down while we may be holding (used to detect chords).
    OtherKeyDown { t: Millis, vk: u32 },
    /// Periodic watchdog sample (every ~100 ms while not idle). `physically_down` comes from
    /// `GetAsyncKeyState(VK_CAPITAL) & 0x8000`.
    WatchdogTick { t: Millis, physically_down: bool },
    /// Workstation locked / session switched / secure desktop (UAC) shown.
    SessionInterrupted { t: Millis },
    /// Foreground window changed while holding (informational; paste guard decides later).
    FocusChanged { t: Millis },
}

/// What the low-level hook must do with the physical event it just reported.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum HookVerdict {
    /// Return 1 from the hook: Windows never sees the key (no Caps Lock toggle, no LED).
    Swallow,
    /// `CallNextHookEx`: let the OS process it normally.
    PassThrough,
}

/// Why a dictation was cancelled without pasting anything.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CancelReason {
    /// Released before `min_hold_ms` (accidental tap). Silent: no toast, no error.
    ShortTap,
    /// Session lock / secure desktop while holding.
    SessionInterrupted,
    /// Another key was pressed while holding (user was typing a chord, not dictating).
    ChordDetected,
    /// Spoken "cancel" command or explicit user cancel.
    UserCancelled,
}

/// Side effects requested by the PTT machine. The glue executes them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    tag = "kind"
)]
pub enum PttAction {
    /// Start capturing (open or reuse the warm stream, snapshot pre-roll, capture context).
    StartDictation { t: Millis },
    /// Stop capturing and run transcription → cleanup → validated paste.
    StopAndTranscribe {
        t: Millis,
        held_ms: u32,
        synthesized_release: bool,
    },
    /// Stop capturing and discard. `silent` => no toast/sound.
    Cancel {
        t: Millis,
        reason: CancelReason,
        silent: bool,
    },
    /// Inject a real Caps Lock toggle (tagged so the hook passes it through).
    ToggleRealCapsLock,
}

/// Escape hatch for genuinely toggling Caps Lock.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CapsEscape {
    /// Shift + Caps Lock passes through to Windows (default).
    ShiftCapsLock,
    /// Two taps within the window toggle real Caps Lock.
    DoubleTap,
    Both,
    None,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PttConfig {
    /// Virtual-key code of the PTT key. 0x14 = VK_CAPITAL.
    pub vk: u32,
    /// Releases shorter than this are silent cancels. Default 180.
    pub min_hold_ms: u32,
    pub escape: CapsEscape,
    /// Max gap between two taps for `DoubleTap`. Default 300.
    pub double_tap_window_ms: u32,
    /// Hard cap on a single hold; exceeded => synthesized release. Default 300_000 (5 min).
    pub max_hold_ms: u32,
    /// Consecutive watchdog ticks reporting "not physically down" before a synthesized
    /// release. Default 3 (~300 ms).
    pub watchdog_release_ticks: u8,
    /// Optional toggle-to-talk mode instead of hold.
    pub toggle_mode: bool,
    /// Two quick taps start a hands-free dictation that the next tap stops (and pastes).
    #[serde(default = "default_true")]
    pub double_tap_latch: bool,
}

impl Default for PttConfig {
    fn default() -> Self {
        PttConfig {
            vk: 0x14,
            min_hold_ms: 180,
            escape: CapsEscape::ShiftCapsLock,
            double_tap_window_ms: 300,
            max_hold_ms: 600_000,
            watchdog_release_ticks: 3,
            toggle_mode: false,
            double_tap_latch: true,
        }
    }
}

/// `dwExtraInfo` tag placed on input SlopFlow injects (real Caps Lock toggle, paste chords)
/// so our own hook recognises and passes it through. ASCII "SLPF".
pub const SLOPFLOW_INJECTED_TAG: usize = 0x534C_5046;

// ---------------------------------------------------------------------------------------------
// Context (captured at key-press)
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum AppCategory {
    Chat,
    Email,
    Docs,
    CodeEditor,
    Terminal,
    AiPrompt,
    Browser,
    #[default]
    Other,
}

/// Snapshot of the target at PTT press. Captured off the hook thread with a strict time
/// budget; every text field is optional because UIA can fail or time out.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct DictationContext {
    /// Foreground top-level window handle (as integer) at press time.
    pub hwnd: u64,
    /// Focused control handle if it has one (Win32 controls), else 0.
    #[serde(default)]
    pub focus_hwnd: u64,
    /// Lower-case executable name, e.g. "code.exe".
    pub process_name: String,
    pub process_id: u32,
    pub window_title: String,
    #[serde(default)]
    pub app_category: AppCategory,
    /// UIA ControlType name of the focused element, e.g. "Edit", "Document".
    #[serde(default)]
    pub focused_control_type: Option<String>,
    /// UIA IsPassword on the focused element. When true NOTHING is captured or learned.
    #[serde(default)]
    pub is_password: bool,
    /// Incognito/InPrivate/private window detected (title heuristics + process rules).
    #[serde(default)]
    pub is_private: bool,
    /// Target runs at a higher integrity level than us (UIPI will block synthetic input).
    #[serde(default)]
    pub is_elevated: bool,
    /// User excluded this app in settings.
    #[serde(default)]
    pub is_excluded: bool,
    #[serde(default)]
    pub selected_text: Option<String>,
    /// Up to ~400 chars before the caret.
    #[serde(default)]
    pub text_before_caret: Option<String>,
    /// Up to ~200 chars after the caret.
    #[serde(default)]
    pub text_after_caret: Option<String>,
    pub captured_at: Millis,
}

impl DictationContext {
    /// True if text/audio from this dictation must never be stored or used for learning.
    pub fn is_sensitive(&self) -> bool {
        self.is_password || self.is_private || self.is_excluded
    }
}

/// Lightweight foreground info sampled at paste time and by the gaming detector.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct ForegroundInfo {
    pub hwnd: u64,
    #[serde(default)]
    pub focus_hwnd: u64,
    pub process_name: String,
    pub process_id: u32,
    pub window_title: String,
    /// Window covers its whole monitor (exclusive fullscreen or borderless).
    #[serde(default)]
    pub is_fullscreen: bool,
    #[serde(default)]
    pub is_password_focus: bool,
    #[serde(default)]
    pub is_elevated: bool,
}

// ---------------------------------------------------------------------------------------------
// Quality modes & VRAM
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum QualityMode {
    #[default]
    Balanced,
    MaxQuality,
    /// Low-VRAM: CPU ASR + deterministic cleanup only.
    Gaming,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Accelerator {
    Cuda,
    Vulkan,
    Cpu,
}

/// GPU memory snapshot in MiB. Any field may be unknown on a given probe.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct VramSnapshot {
    pub total_mb: Option<u32>,
    /// System-wide used (NVML) if available.
    pub used_mb: Option<u32>,
    pub free_mb: Option<u32>,
    /// DXGI local-memory budget for our process (QueryVideoMemoryInfo), if available.
    pub process_budget_mb: Option<u32>,
    /// Our own process usage (DXGI CurrentUsage), if available.
    pub process_usage_mb: Option<u32>,
    pub source: VramSource,
    pub at: Millis,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum VramSource {
    Nvml,
    Dxgi,
    #[default]
    Unknown,
}

/// Concrete model + backend plan for a mode (resolved by `modes::resolve`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModePlan {
    pub mode: QualityMode,
    pub asr_model_id: String,
    pub asr_accelerator: Accelerator,
    /// None => deterministic cleanup only.
    pub cleanup_model_id: Option<String>,
    pub cleanup_accelerator: Accelerator,
    pub speculative_decoding: bool,
    /// Re-run a low-confidence / very quiet utterance through a second pass.
    pub selective_second_pass: bool,
    /// Estimated resident VRAM for this plan, MiB.
    pub est_vram_mb: u32,
    /// Second ASR pass over the whole recording after release (more accurate than the live
    /// model); `None` = the live model's text is final.
    #[serde(default)]
    pub refine_model_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    tag = "kind"
)]
pub enum ModeWarning {
    /// Requested MaxQuality but free VRAM / cap was insufficient; fell back.
    InsufficientVram {
        requested: QualityMode,
        needed_mb: u32,
        available_mb: u32,
    },
    /// Gaming state entered automatically (fullscreen GPU app or VRAM pressure).
    AutoGaming { reason: String },
    /// GPU backend failed (driver reset / OOM); running on CPU until restart/recovery.
    GpuFaultFallback { detail: String },
}

// ---------------------------------------------------------------------------------------------
// Cleanup
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub enum CleanupLevel {
    /// ASR text verbatim (only spoken commands + trailing-space policy applied).
    Raw,
    /// Deterministic rules only (fillers, stutters, self-corrections, spoken punctuation).
    Light,
    /// Specialist LLM + deterministic post-pass + validator. Default.
    #[default]
    Polished,
}

/// A learned or seeded correction used as a few-shot example for the cleanup model.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CorrectionExample {
    pub heard: String,
    pub intended: String,
    /// Retrieval score (0..1) — informational.
    #[serde(default)]
    pub score: f32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CleanupRequest {
    pub raw_text: String,
    pub level: CleanupLevel,
    pub category: AppCategory,
    /// Literal mode (terminals/code): never restyle, only fix clear mis-hearings + commands.
    pub literal: bool,
    #[serde(default)]
    pub few_shots: Vec<CorrectionExample>,
    /// Dictionary / context terms that should be spelled exactly like this.
    #[serde(default)]
    pub glossary: Vec<String>,
    #[serde(default)]
    pub text_before_caret: Option<String>,
}

/// Why an LLM candidate was rejected by the constrained-edit validator.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    tag = "kind"
)]
pub enum ValidationFailure {
    InventedNumber { token: String },
    InventedProperNoun { token: String },
    FlippedNegation { detail: String },
    RepetitionLoop,
    PromptLeak,
    ChatbotReply,
    LengthDrift { ratio_pct: u32 },
    Empty,
    Timeout,
    BackendError { detail: String },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CleanupOutcome {
    /// Final text to paste.
    pub text: String,
    /// Deterministic-only text (always computed; used as fallback).
    pub deterministic_text: String,
    pub used_llm: bool,
    /// Present when the LLM candidate was rejected and we fell back.
    #[serde(default)]
    pub rejected: Vec<ValidationFailure>,
    pub llm_ms: u32,
    pub total_ms: u32,
}

/// Minimal LLM call used by the cleanup engine. Implemented by `llm::server` (loopback
/// llama-server) and by test fakes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LlmRequest {
    pub system: String,
    /// Alternating user/assistant few-shot turns, then the final user turn.
    pub turns: Vec<(String, String)>,
    pub user: String,
    pub max_tokens: u32,
    pub temperature: f32,
    pub timeout_ms: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LlmResponse {
    pub text: String,
    pub prompt_tokens: u32,
    pub completion_tokens: u32,
    pub elapsed_ms: u32,
}

#[derive(Debug, thiserror::Error, Clone, PartialEq, Eq)]
pub enum LlmError {
    #[error("llm backend not running")]
    NotRunning,
    #[error("llm request timed out")]
    Timeout,
    #[error("llm backend error: {0}")]
    Backend(String),
}

pub trait LlmBackend: Send + Sync {
    fn complete(&self, req: &LlmRequest) -> Result<LlmResponse, LlmError>;
}

// ---------------------------------------------------------------------------------------------
// Paste
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PasteMethod {
    CtrlV,
    CtrlShiftV,
    ShiftInsert,
    /// UIA ValuePattern.SetValue / TextPattern insertion (no clipboard).
    UiaValue,
    /// SendInput KEYEVENTF_UNICODE typing (no clipboard; slow for long text).
    UnicodeTyping,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    tag = "kind"
)]
pub enum PasteDecision {
    Paste {
        method: PasteMethod,
    },
    /// Do not paste. Surface the text in a toast/tray action instead.
    Withhold {
        reason: WithholdReason,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum WithholdReason {
    FocusChanged,
    PasswordField,
    /// Target is elevated and we are not (UIPI blocks SendInput).
    ElevatedTarget,
    NoTarget,
    EmptyText,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PasteReport {
    pub decision: PasteDecision,
    pub succeeded: bool,
    pub clipboard_restored: bool,
    #[serde(default)]
    pub detail: Option<String>,
}

// ---------------------------------------------------------------------------------------------
// Learning
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum EditKind {
    /// ASR mishearing (phonetically close substitution, dropped quiet ending, merged
    /// syllables, misheard custom noun). Feeds the confusion store.
    Misrecognition,
    /// Ordinary rewording; never learned as a confusion.
    StylisticRewrite,
    Ambiguous,
}

/// One learned mapping in the personal mumble confusion store.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConfusionPair {
    pub id: i64,
    pub heard: String,
    pub intended: String,
    pub phonetic_signature: String,
    /// None = global; else lower-case process name.
    #[serde(default)]
    pub app_scope: Option<String>,
    pub confidence: f32,
    pub count: u32,
    pub last_seen: Millis,
    /// User approved (or seeded). Unapproved pairs are still used once count >= 2.
    pub approved: bool,
}

/// One stored dictation (the training-data flywheel row).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DictationRecord {
    pub id: i64,
    pub created_at: Millis,
    pub mic: MicProfile,
    pub stats: AudioStats,
    pub raw_asr: String,
    pub cleaned: String,
    pub pasted: String,
    /// Verified final text (observed post-paste edit or manual approval in History).
    #[serde(default)]
    pub verified: Option<String>,
    pub process_name: String,
    pub window_title: String,
    pub category: AppCategory,
    /// Relative paths under the clips dir, if audio retention is on.
    #[serde(default)]
    pub raw_wav: Option<String>,
    #[serde(default)]
    pub conditioned_wav: Option<String>,
    pub asr_model_id: String,
    #[serde(default)]
    pub cleanup_model_id: Option<String>,
    pub mode: QualityMode,
    /// Stage timings, ms.
    pub latency: StageLatency,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct StageLatency {
    /// Key release → capture stopped & samples finalized.
    pub capture_ms: u32,
    pub conditioning_ms: u32,
    pub asr_ms: u32,
    pub cleanup_ms: u32,
    pub paste_ms: u32,
    /// Key release → paste done.
    pub release_to_paste_ms: u32,
    /// Press → first non-zero PCM frame (HFP handshake), if measured.
    #[serde(default)]
    pub mic_ready_ms: Option<u32>,
}

// ---------------------------------------------------------------------------------------------
// Evaluation / training gate
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct EvalMetrics {
    pub samples: u32,
    /// Word error rate vs verified text, 0..1.
    pub wer: f32,
    /// Word-level edits a user would need per 100 output words.
    pub edits_per_100_words: f32,
    /// Fraction of samples needing zero edits.
    pub zero_edit_rate: f32,
    /// Fraction of samples with invented content (tokens in output not supported by raw ASR or reference).
    pub hallucination_rate: f32,
    /// Fraction of raw-ASR words that were correct but the candidate changed to wrong.
    pub false_flip_rate: f32,
    /// Fraction of reference glossary/entity terms present in output.
    pub entity_recall: f32,
    pub latency_p50_ms: f32,
    pub latency_p95_ms: f32,
    pub latency_p99_ms: f32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    tag = "kind"
)]
pub enum GateDecision {
    Promote { summary: String },
    Reject { reasons: Vec<String> },
}

// ---------------------------------------------------------------------------------------------
// Audio processing parameters (settings <-> audio module)
// ---------------------------------------------------------------------------------------------

/// Deterministic pre-ASR conditioning chain for quiet/mumbled speech, applied to the
/// 16 kHz mono buffer: DC removal -> high-pass -> speech-gated loudness normalization with
/// soft compression -> peak limiter. Heavy denoising is OFF by default (AirPods already
/// beamform + suppress; double-filtering erases quiet consonants).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConditioningConfig {
    pub enabled: bool,
    pub dc_removal: bool,
    /// Butterworth high-pass corner, Hz (70–80 recommended).
    pub highpass_hz: f32,
    /// Target RMS of speech frames, dBFS.
    pub target_speech_rms_dbfs: f32,
    /// Never boost more than this, dB.
    pub max_gain_db: f32,
    /// Soft-knee compressor threshold (post-gain), dBFS.
    pub compressor_threshold_dbfs: f32,
    pub compressor_ratio: f32,
    /// True-peak-ish sample ceiling, dBFS.
    pub limiter_ceiling_dbfs: f32,
    /// Frames below this RMS are treated as silence and not boosted (keeps BT hiss down).
    pub silence_floor_dbfs: f32,
    /// Optional extra spectral denoise (A/B in benchmarks). Default false.
    pub extra_denoise: bool,
}

impl Default for ConditioningConfig {
    fn default() -> Self {
        ConditioningConfig {
            enabled: true,
            dc_removal: true,
            highpass_hz: 75.0,
            target_speech_rms_dbfs: -20.0,
            max_gain_db: 24.0,
            compressor_threshold_dbfs: -18.0,
            compressor_ratio: 3.0,
            limiter_ceiling_dbfs: -1.0,
            silence_floor_dbfs: -62.0,
            extra_denoise: false,
        }
    }
}

/// VAD gating tuned for quiet/mumbled speech (applied to per-frame Silero probabilities).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct VadParams {
    /// Speech-start probability threshold (test range 0.15–0.35).
    pub threshold: f32,
    /// Speech-continue threshold (hysteresis), <= threshold.
    pub neg_threshold: f32,
    /// Audio kept before the first speech frame, ms (250–400).
    pub pre_pad_ms: u32,
    /// Audio kept after the last speech frame, ms (450–650) so trailed-off words survive.
    pub hangover_ms: u32,
    /// Speech runs shorter than this are ignored (clicks), ms.
    pub min_speech_ms: u32,
    /// If the whole utterance has no frame above this RMS it is rejected as silence/static
    /// (prevents "Thank you." hallucinations on dead Bluetooth audio).
    pub min_utterance_rms_dbfs: f32,
}

impl Default for VadParams {
    fn default() -> Self {
        VadParams {
            threshold: 0.25,
            neg_threshold: 0.15,
            pre_pad_ms: 320,
            hangover_ms: 550,
            min_speech_ms: 90,
            min_utterance_rms_dbfs: -60.0,
        }
    }
}

/// Per-device audio preset.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AudioPreset {
    pub conditioning: ConditioningConfig,
    pub vad: VadParams,
    /// Pre-roll kept while the stream is warm, ms (350–500).
    pub preroll_ms: u32,
}

impl AudioPreset {
    /// Defaults for a profile. AirPods: gentle chain, no extra denoise, low VAD threshold.
    /// Wired wideband: slightly higher HPF + threshold (cleaner, hotter signal).
    pub fn default_for(profile: MicProfile) -> Self {
        match profile {
            MicProfile::AirPodsHfp => AudioPreset {
                conditioning: ConditioningConfig::default(),
                vad: VadParams::default(),
                preroll_ms: 450,
            },
            MicProfile::WiredUsbWideband => AudioPreset {
                conditioning: ConditioningConfig {
                    highpass_hz: 80.0,
                    max_gain_db: 18.0,
                    ..Default::default()
                },
                vad: VadParams {
                    threshold: 0.3,
                    neg_threshold: 0.2,
                    pre_pad_ms: 280,
                    hangover_ms: 500,
                    ..Default::default()
                },
                preroll_ms: 400,
            },
            MicProfile::Generic => AudioPreset {
                conditioning: ConditioningConfig::default(),
                vad: VadParams {
                    threshold: 0.3,
                    neg_threshold: 0.2,
                    ..Default::default()
                },
                preroll_ms: 400,
            },
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Per-app profiles & snippets
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppProfile {
    pub id: String,
    pub name: String,
    /// Lower-case exe names, e.g. ["discord.exe"]. Empty + empty titles = never matches.
    #[serde(default)]
    pub process_names: Vec<String>,
    /// Case-insensitive substrings of the window title (e.g. "Google Docs").
    #[serde(default)]
    pub title_contains: Vec<String>,
    pub category: AppCategory,
    #[serde(default)]
    pub cleanup_level: Option<CleanupLevel>,
    /// Literal/conservative cleanup (terminals, code).
    #[serde(default)]
    pub literal: bool,
    #[serde(default)]
    pub quality_override: Option<QualityMode>,
    #[serde(default)]
    pub paste_method: Option<PasteMethod>,
    #[serde(default = "default_true")]
    pub learning: bool,
    #[serde(default = "default_true")]
    pub context_capture: bool,
    #[serde(default)]
    pub trailing_space: bool,
    /// User-defined profiles win over built-ins with equal match specificity.
    #[serde(default)]
    pub builtin: bool,
}

fn default_true() -> bool {
    true
}

/// Spoken snippet: saying `trigger` as a whole utterance (or "snippet <trigger>") inserts
/// `expansion` verbatim.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Snippet {
    pub trigger: String,
    pub expansion: String,
}

// ---------------------------------------------------------------------------------------------
// Probes implemented by the platform layer
// ---------------------------------------------------------------------------------------------

pub trait VramProbe: Send + Sync {
    fn snapshot(&self, now: Millis) -> VramSnapshot;
}

pub trait ForegroundProbe: Send + Sync {
    fn foreground(&self) -> Option<ForegroundInfo>;
}

// ---------------------------------------------------------------------------------------------
// Diagnostics (IPC: slopflow_get_diagnostics)
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct MicStatus {
    pub profile: MicProfile,
    #[serde(default)]
    pub endpoint: Option<EndpointIdentity>,
    pub stream_open: bool,
    /// The HFP capture path is active (headset left A2DP).
    pub hfp_active: bool,
    /// Last measured press -> first non-zero PCM latency.
    #[serde(default)]
    pub last_ready_ms: Option<u32>,
    /// Remaining warm-hold time, if a Smart Session Hold timer is running.
    #[serde(default)]
    pub hold_remaining_ms: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct Diagnostics {
    pub contract_version: u32,
    pub mode: QualityMode,
    #[serde(default)]
    pub plan: Option<ModePlan>,
    #[serde(default)]
    pub warnings: Vec<ModeWarning>,
    #[serde(default)]
    pub vram: Option<VramSnapshot>,
    #[serde(default)]
    pub ram_used_mb: Option<u32>,
    pub mic: MicStatus,
    #[serde(default)]
    pub last_stats: Option<AudioStats>,
    #[serde(default)]
    pub last_latency: Option<StageLatency>,
    pub llm_running: bool,
    #[serde(default)]
    pub asr_accelerator: Option<Accelerator>,
    /// Caps Lock hook installed and healthy.
    pub hook_active: bool,
}

/// Live input meter event payload (`slopflow://level`), ~20 Hz while the stream is open.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct LevelMeter {
    pub rms_dbfs: f32,
    pub peak_dbfs: f32,
    pub snr_db: f32,
    pub speech: bool,
}

/// Dictation totals for the home page (from Handy's history).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct UsageStats {
    pub dictations: u32,
    pub words: u64,
    pub words_today: u32,
    pub words_this_week: u32,
    /// Words per minute of speaking time, over recordings that have a duration.
    pub avg_wpm: f32,
    /// Typing at 40 wpm minus speaking time, minutes.
    pub minutes_saved: f32,
    /// Consecutive days (ending today) with at least one dictation.
    pub streak_days: u32,
}
