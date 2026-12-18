//! Pinned cleanup-LLM runtime and models (DECISIONS D-10/D-11, BENCHMARKS §5).
//!
//! Everything SlopFlow downloads for the cleanup LLM is listed here with its official URL,
//! byte size and SHA-256, copied from the P0-B bench manifest (`scripts/bench/llm/manifest.json`).
//! A download that does not match is discarded. Model weights are GGUF only.

use crate::contracts::Accelerator;

/// llama.cpp build the flags below were verified against (`llama-server --help`).
pub const LLAMA_CPP_TAG: &str = "b13435";

/// One archive to download and unpack into the runtime folder.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Asset {
    pub name: &'static str,
    pub url: &'static str,
    pub size_bytes: u64,
    pub sha256: &'static str,
}

/// Which llama.cpp build to run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Runtime {
    /// Official CUDA 12.4 build + its CUDA runtime DLLs (NVIDIA GPUs; fastest in §5).
    Cuda,
    /// Official Vulkan build (any GPU; fallback).
    Vulkan,
}

impl Runtime {
    pub fn id(self) -> &'static str {
        match self {
            Runtime::Cuda => "cuda",
            Runtime::Vulkan => "vulkan",
        }
    }

    /// Runtime for a planned accelerator. CPU plans never start the LLM; Vulkan stays Vulkan.
    pub fn for_accelerator(acc: Accelerator) -> Option<Runtime> {
        match acc {
            Accelerator::Cuda => Some(Runtime::Cuda),
            Accelerator::Vulkan => Some(Runtime::Vulkan),
            Accelerator::Cpu => None,
        }
    }

    /// Folder name under `llm\bin\`.
    pub fn dir_name(self) -> String {
        format!("llama-{LLAMA_CPP_TAG}-{}", self.id())
    }

    pub fn assets(self) -> &'static [Asset] {
        match self {
            Runtime::Cuda => CUDA_ASSETS,
            Runtime::Vulkan => VULKAN_ASSETS,
        }
    }

    pub fn download_bytes(self) -> u64 {
        self.assets().iter().map(|a| a.size_bytes).sum()
    }
}

const CUDA_ASSETS: &[Asset] = &[
    Asset {
        name: "llama-b13435-bin-win-cuda-12.4-x64.zip",
        url: "https://github.com/ggml-org/llama.cpp/releases/download/b13435/llama-b13435-bin-win-cuda-12.4-x64.zip",
        size_bytes: 390_527_720,
        sha256: "e40bfae9707afcbc0fb2568e51aa475be055bee84f2c80c09da86b1fc11c59a5",
    },
    Asset {
        name: "cudart-llama-bin-win-cuda-12.4-x64.zip",
        url: "https://github.com/ggml-org/llama.cpp/releases/download/b13435/cudart-llama-bin-win-cuda-12.4-x64.zip",
        size_bytes: 391_443_627,
        sha256: "8c79a9b226de4b3cacfd1f83d24f962d0773be79f1e7b75c6af4ded7e32ae1d6",
    },
];

const VULKAN_ASSETS: &[Asset] = &[Asset {
    name: "llama-b13435-bin-win-vulkan-x64.zip",
    url: "https://github.com/ggml-org/llama.cpp/releases/download/b13435/llama-b13435-bin-win-vulkan-x64.zip",
    size_bytes: 30_929_806,
    sha256: "3944d9c22ea564b768eff65086dd701686912b9d4c4f88306dff6fe9c35fffc4",
}];

/// A downloadable cleanup model (GGUF).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LlmModel {
    /// Settings id (`quality.balancedCleanup` / `quality.maxCleanup`).
    pub id: &'static str,
    pub name: &'static str,
    pub file: &'static str,
    pub url: &'static str,
    pub size_bytes: u64,
    pub sha256: &'static str,
    /// SPDX id, or "other" when the model card has a custom licence (never bundled).
    pub license: &'static str,
    /// Measured loaded VRAM, MiB (BENCHMARKS §5, CUDA).
    pub vram_mb: u32,
}

pub const MODELS: &[LlmModel] = &[
    LlmModel {
        id: "s1-mini-q4km",
        name: "S1-mini Q4_K_M",
        file: "s1-mini-q4_k_m.gguf",
        url: "https://huggingface.co/superwhisper/s1-mini-GGUF/resolve/34add00a48a2e5d24e5a4ee5405a99620a3a240c/s1-mini-q4_k_m.gguf",
        size_bytes: 484_219_808,
        sha256: "3b41ebe2502cbd03e811d5d16b022f5ab551eda58d62597d152f89535003c634",
        license: "other",
        vram_mb: 950,
    },
    LlmModel {
        id: "qwen3-4b-2507-q4km",
        name: "Qwen3-4B-Instruct-2507 Q4_K_M",
        file: "Qwen3-4B-Instruct-2507-Q4_K_M.gguf",
        url: "https://huggingface.co/unsloth/Qwen3-4B-Instruct-2507-GGUF/resolve/a06e946bb6b655725eafa393f4a9745d460374c9/Qwen3-4B-Instruct-2507-Q4_K_M.gguf",
        size_bytes: 2_497_281_120,
        sha256: "3605803b982cb64aead44f6c1b2ae36e3acdb41d8e46c8a94c6533bc4c67e597",
        license: "apache-2.0",
        vram_mb: 3140,
    },
    LlmModel {
        id: "munrelscribe-nano-en-q4km",
        name: "MunrelScribe-Nano-en Q4_K_M",
        file: "MunrelScribe-Nano-en-Q4_K_M.gguf",
        url: "https://huggingface.co/flowcorp-ch/MunrelScribe-Nano-en/resolve/b8965a37b7d26f72412349aa76d257b1b13d03f3/MunrelScribe-Nano-en-Q4_K_M.gguf",
        size_bytes: 396_704_576,
        sha256: "02b3eb0b385d54a5c2fbe5c4a29c144fee9196972a22eef5d4659120147f49b5",
        license: "other",
        vram_mb: 965,
    },
    LlmModel {
        id: "ministral3-3b-formatter-q4km",
        name: "Ministral-3-3B-Parakeet-formatter Q4_K_M",
        file: "Ministral-3-3B-dictation-v4-Q4_K_M.gguf",
        url: "https://huggingface.co/justusraw/Ministral-3-3B-Parakeet-formatter/resolve/e4a41c7e9f0457f44eaf377c772cf84fe0cd7151/Ministral-3-3B-dictation-v4-Q4_K_M.gguf",
        size_bytes: 2_146_504_416,
        sha256: "dc9620df1f53e92e6113b69ac16f56b82ea735e736b74c9aaf31ea4c901dbfcd",
        license: "apache-2.0",
        vram_mb: 2680,
    },
];

/// Ids written by builds before D-10 was measured, mapped to their measured replacements.
const ALIASES: &[(&str, &str)] = &[
    ("qwen3-0.6b-cleanup", "s1-mini-q4km"),
    ("qwen3-1.7b-cleanup", "s1-mini-q4km"),
    (
        "ministral-3-3b-parakeet-formatter",
        "ministral3-3b-formatter-q4km",
    ),
];

/// Look up a cleanup model by settings id (aliases included).
pub fn model(id: &str) -> Option<&'static LlmModel> {
    let id = ALIASES
        .iter()
        .find(|(old, _)| *old == id)
        .map(|(_, new)| *new)
        .unwrap_or(id);
    MODELS.iter().find(|m| m.id == id)
}

/// `llama-server` flags for dictation cleanup, verified against the pinned build's `--help`:
/// one slot, flash attention, Jinja chat template with thinking/reasoning off, greedy decoding,
/// no web UI. The API key goes through the `LLAMA_API_KEY` environment variable, never argv.
pub fn server_args() -> Vec<String> {
    [
        "-np",
        "1",
        "-fa",
        "on",
        "--jinja",
        "-rea",
        "off",
        "--reasoning-budget",
        "0",
        "--chat-template-kwargs",
        r#"{"enable_thinking":false}"#,
        "--temp",
        "0",
        "--top-k",
        "1",
        "--no-webui",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect()
}

/// `--spec-type ngram-simple` settings from the Ministral model card (BENCHMARKS §5: no gain at
/// dictation length, so only used when the user turns speculative decoding on).
pub fn spec_args() -> Vec<String> {
    [
        "--spec-type",
        "ngram-simple",
        "--spec-ngram-simple-size-n",
        "4",
        "--spec-ngram-simple-size-m",
        "32",
        "--spec-ngram-simple-min-hits",
        "1",
    ]
    .iter()
    .map(|s| s.to_string())
    .collect()
}

/// Context size for the cleanup prompt (system + glossary + few-shots + caret context + take).
pub const CONTEXT_TOKENS: u32 = 4096;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_download_is_pinned_and_official() {
        for m in MODELS {
            assert_eq!(m.sha256.len(), 64, "{}", m.id);
            assert!(m.url.starts_with("https://huggingface.co/"), "{}", m.id);
            assert!(m.url.ends_with(m.file), "{}", m.id);
            assert!(m.file.ends_with(".gguf"), "{}", m.id);
            // A pinned revision, never `main`.
            assert!(!m.url.contains("/resolve/main/"), "{}", m.id);
        }
        for r in [Runtime::Cuda, Runtime::Vulkan] {
            for a in r.assets() {
                assert_eq!(a.sha256.len(), 64, "{}", a.name);
                assert!(a.url.starts_with(
                    "https://github.com/ggml-org/llama.cpp/releases/download/b13435/"
                ));
                assert!(a.url.ends_with(a.name));
            }
        }
    }

    #[test]
    fn measured_defaults_exist_and_old_ids_resolve() {
        let q = crate::settings::QualitySettings::default();
        assert_eq!(
            model(q.balanced_cleanup.as_deref().unwrap()).unwrap().id,
            "s1-mini-q4km"
        );
        assert_eq!(
            model(q.max_cleanup.as_deref().unwrap()).unwrap().id,
            "qwen3-4b-2507-q4km"
        );
        assert_eq!(model("qwen3-0.6b-cleanup").unwrap().id, "s1-mini-q4km");
        assert_eq!(
            model("ministral-3-3b-parakeet-formatter").unwrap().id,
            "ministral3-3b-formatter-q4km"
        );
        assert!(model("nope").is_none());
    }

    #[test]
    fn server_args_never_carry_the_key_or_a_public_host() {
        let a = server_args();
        assert!(!a.iter().any(|x| x == "--api-key" || x == "--host"));
        assert!(a.windows(2).any(|w| w[0] == "-rea" && w[1] == "off"));
        assert!(spec_args().contains(&"ngram-simple".to_string()));
    }

    #[test]
    fn runtime_mapping() {
        assert_eq!(
            Runtime::for_accelerator(Accelerator::Cuda),
            Some(Runtime::Cuda)
        );
        assert_eq!(
            Runtime::for_accelerator(Accelerator::Vulkan),
            Some(Runtime::Vulkan)
        );
        assert_eq!(Runtime::for_accelerator(Accelerator::Cpu), None);
        assert_eq!(Runtime::Cuda.dir_name(), "llama-b13435-cuda");
        assert_eq!(Runtime::Cuda.download_bytes(), 390_527_720 + 391_443_627);
    }
}
