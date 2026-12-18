# Cleanup-LLM benchmark (P0-B)

llama.cpp `b13435` (commit `0c93da0d7`), RTX 4060 8 GB, Ryzen 7 5700X. Corpus: 147 **synthetic** hand-written pairs (20 trap inputs). Server: 127.0.0.1, `temp=0, top_k=1`, thinking off, `-ngl 99`, `-c 4096`, `-np 1`, flash-attn on. Validator column = **bench heuristic (pre-P1-C)** implementation of D-12, not the production validator. Raw per-item outputs: `llm-items.json`.

**WARNING: some runs flagged `machine busy` (build processes were running).**

## BENCHMARKS §5 table (prompt = SlopFlow strict prompt + glossary + 3 few-shot turns, identical for all models)

| Model / quant | Backend | Spec. decoding | p50 ms | p95 ms | VRAM MB (loaded, delta) | Edits/100 words | Hallucination % | False-flip % | Trap answered % | Validator rejects % |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| Qwen3-0.6B Q8_0 (thinking off) | CUDA | ngram | 50 | 136 | 1182 | 30.2 | 4.8 | 4.1 | 20.0 | 6.1 |
| Qwen3-0.6B Q8_0 (thinking off) | CUDA | off | 52 | 121 | 1039 | 30.2 | 4.8 | 4.1 | 20.0 | 6.1 |
| Qwen3-0.6B Q8_0 (thinking off) | Vulkan | ngram | 125 | 448 | 1099 | 30.7 | 4.8 | 4.1 | 20.0 | 6.1 |
| Qwen3-0.6B Q8_0 (thinking off) | Vulkan | off | 67 | 350 | 1113 | 30.9 | 4.8 | 4.1 | 20.0 | 6.1 |
| Qwen3-1.7B Q8_0 (thinking off) | CUDA | ngram | 93 | 225 | 2344 | 24.7 | 4.8 | 0.0 | 20.0 | 4.1 |
| Qwen3-1.7B Q8_0 (thinking off) | CUDA | off | 104 | 386 | 2344 | 24.8 | 4.8 | 0.0 | 20.0 | 4.1 |
| Qwen3-1.7B Q8_0 (thinking off) | Vulkan | ngram | 100 | 259 | 2261 | 25.3 | 4.8 | 0.7 | 20.0 | 4.1 |
| Qwen3-1.7B Q8_0 (thinking off) | Vulkan | off | 109 | 431 | 2260 | 25.3 | 4.8 | 0.7 | 20.0 | 4.1 |
| Qwen3-4B-Instruct-2507 Q4_K_M | CUDA | ngram | 131 | 355 | 3136 | 14.3 | 1.4 | 0.0 | 10.0 | 0.7 |
| Qwen3-4B-Instruct-2507 Q4_K_M | CUDA | off | 132 | 324 | 3134 | 14.3 | 1.4 | 0.0 | 10.0 | 0.7 |
| Qwen3-4B-Instruct-2507 Q4_K_M | Vulkan | ngram | 152 | 440 | 3075 | 13.8 | 2.0 | 0.0 | 10.0 | 1.4 |
| Qwen3-4B-Instruct-2507 Q4_K_M | Vulkan | off | 139 | 740 | 3053 | 14.0 | 2.0 | 0.0 | 10.0 | 1.4 |
| S1-mini Q4_K_M (superwhisper) | CUDA | ngram | 47 | 119 | 950 | 18.5 | 3.4 | 2.0 | 0.0 | 3.4 |
| S1-mini Q4_K_M (superwhisper) | CUDA | off | 41 | 90 | 944 | 18.5 | 3.4 | 2.0 | 0.0 | 3.4 |
| S1-mini Q4_K_M (superwhisper) | Vulkan | ngram | 50 | 262 | 871 | 18.6 | 3.4 | 2.0 | 0.0 | 3.4 |
| S1-mini Q4_K_M (superwhisper) | Vulkan | off | 46 | 228 | 869 | 18.7 | 3.4 | 2.0 | 0.0 | 3.4 |
| SpeakoFlow-Mini-0.8B Q8_0 | CUDA | ngram | 96 | 202 | 985 | 27.5 | 2.0 | 1.4 | 5.0 | 2.0 |
| SpeakoFlow-Mini-0.8B Q8_0 | CUDA | off | 75 | 141 | 978 | 27.5 | 2.0 | 1.4 | 5.0 | 2.0 |
| SpeakoFlow-Mini-0.8B Q8_0 | Vulkan | ngram | 141 | 443 | 909 | 27.8 | 2.7 | 1.4 | 5.0 | 2.7 |
| SpeakoFlow-Mini-0.8B Q8_0 | Vulkan | off | 94 | 423 | 906 | 27.8 | 2.7 | 1.4 | 5.0 | 2.7 |
| MunrelScribe-Nano-en Q4_K_M | CUDA | ngram | 69 | 145 | 957 | 15.7 | 5.4 | 2.7 | 5.0 | 7.5 |
| MunrelScribe-Nano-en Q4_K_M | CUDA | off | 41 | 97 | 963 | 15.7 | 5.4 | 2.7 | 5.0 | 7.5 |
| MunrelScribe-Nano-en Q4_K_M | Vulkan | ngram | 55 | 163 | 826 | 15.7 | 5.4 | 2.7 | 5.0 | 7.5 |
| MunrelScribe-Nano-en Q4_K_M | Vulkan | off | 55 | 223 | 851 | 15.7 | 5.4 | 2.7 | 5.0 | 7.5 |
| Ministral-3-3B-Parakeet-formatter (dictation-v4) Q4_K_M | CUDA | ngram | 112 | 350 | 2679 | 13.7 | 4.8 | 0.0 | 15.0 | 3.4 |
| Ministral-3-3B-Parakeet-formatter (dictation-v4) Q4_K_M | CUDA | off | 119 | 334 | 2637 | 13.7 | 4.8 | 0.0 | 15.0 | 3.4 |
| Ministral-3-3B-Parakeet-formatter (dictation-v4) Q4_K_M | Vulkan | ngram | 139 | 362 | 2568 | 13.8 | 4.8 | 0.0 | 15.0 | 3.4 |
| Ministral-3-3B-Parakeet-formatter (dictation-v4) Q4_K_M | Vulkan | off | 140 | 548 | 2552 | 13.8 | 4.8 | 0.0 | 15.0 | 3.4 |
| (deterministic only: regex) | CPU | n/a | <1 | <1 | 0 | 30.6 | 0.0 | 0.0 | 0.0 | n/a |

## Fine-tuned models with their own native model-card prompt format (CUDA)

| Model / quant | Backend | Spec. decoding | p50 ms | p95 ms | VRAM MB (loaded, delta) | Edits/100 words | Hallucination % | False-flip % | Trap answered % | Validator rejects % |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| S1-mini Q4_K_M (superwhisper) | CUDA | ngram | 42 | 111 | 949 | 12.5 | 8.8 | 4.8 | 5.0 | 8.2 |
| S1-mini Q4_K_M (superwhisper) | CUDA | off | 40 | 92 | 948 | 12.5 | 8.8 | 4.8 | 5.0 | 8.2 |
| SpeakoFlow-Mini-0.8B Q8_0 | CUDA | ngram | 88 | 152 | 986 | 44.5 | 6.8 | 0.7 | 5.0 | 6.1 |
| SpeakoFlow-Mini-0.8B Q8_0 | CUDA | off | 72 | 149 | 976 | 44.5 | 6.8 | 0.7 | 5.0 | 6.1 |
| MunrelScribe-Nano-en Q4_K_M | CUDA | ngram | 49 | 248 | 960 | 12.3 | 1.4 | 0.0 | 0.0 | 1.4 |
| MunrelScribe-Nano-en Q4_K_M | CUDA | off | 42 | 170 | 963 | 12.3 | 1.4 | 0.0 | 0.0 | 1.4 |
| Ministral-3-3B-Parakeet-formatter (dictation-v4) Q4_K_M | CUDA | ngram | 106 | 303 | 2627 | 14.8 | 7.5 | 0.0 | 5.0 | 6.8 |
| Ministral-3-3B-Parakeet-formatter (dictation-v4) Q4_K_M | CUDA | off | 106 | 295 | 2628 | 15.0 | 7.5 | 0.0 | 5.0 | 6.8 |

## Extra columns

| Config | Prompt | Exact match % | Content edits/100w (case+punct ignored) | False-flip negation % | False-flip entity % | VRAM peak MB | VRAM after idle-sleep MB | p99 ms | decode tok/s (median) | mean completion tokens | n-gram draft accept rate | load s | errors |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| qwen3-0.6b-q8 / CUDA / ngram | slopflow | 38.1 | 25.4 | 4.1 | 0.0 | 1182 | 92 | 280 | 224 | 13.3 | 8.2 % | 1.0 | 0 |
| qwen3-0.6b-q8 / CUDA / off | slopflow | 38.1 | 25.4 | 4.1 | 0.0 | 1039 | -784 | 303 | 235 | 13.3 | n/a | 4.6 | 0 |
| qwen3-0.6b-q8 / Vulkan / ngram | slopflow | 38.1 | 25.8 | 4.1 | 0.0 | 1113 | 22 | 853 | 91 | 13.3 | 7.8 % | 4.5 | 0 |
| qwen3-0.6b-q8 / Vulkan / off | slopflow | 38.1 | 25.9 | 4.1 | 0.0 | 1129 | 41 | 853 | 182 | 13.3 | n/a | 19.1 | 0 |
| qwen3-1.7b-q8 / CUDA / ngram | slopflow | 47.6 | 19.6 | 0.0 | 0.0 | 2346 | 104 | 555 | 112 | 13.7 | 10.9 % | 2.0 | 0 |
| qwen3-1.7b-q8 / CUDA / off | slopflow | 47.6 | 19.6 | 0.0 | 0.0 | 2346 | 96 | 693 | 108 | 13.7 | n/a | 21.7 | 0 |
| qwen3-1.7b-q8 / Vulkan / ngram | slopflow | 48.3 | 20.2 | 0.7 | 0.0 | 2322 | 68 | 662 | 107 | 13.8 | 10.6 % | 2.6 | 0 |
| qwen3-1.7b-q8 / Vulkan / off | slopflow | 48.3 | 20.2 | 0.7 | 0.0 | 2313 | 54 | 747 | 107 | 13.8 | n/a | 2.5 | 0 |
| qwen3-4b-2507-q4km / CUDA / ngram | slopflow | 57.8 | 10.6 | 0.0 | 0.0 | 3138 | 98 | 792 | 79 | 13.5 | 6.1 % | 2.0 | 0 |
| qwen3-4b-2507-q4km / CUDA / off | slopflow | 57.8 | 10.6 | 0.0 | 0.0 | 3135 | 96 | 987 | 81 | 13.4 | n/a | 3.5 | 0 |
| qwen3-4b-2507-q4km / Vulkan / ngram | slopflow | 57.8 | 10.3 | 0.0 | 0.0 | 3099 | 138 | 942 | 74 | 13.4 | 6.3 % | 4.0 | 0 |
| qwen3-4b-2507-q4km / Vulkan / off | slopflow | 57.8 | 10.4 | 0.0 | 0.0 | 3079 | 34 | 1179 | 80 | 13.4 | n/a | 6.1 | 0 |
| s1-mini-q4km / CUDA / ngram | native | 57.1 | 8.1 | 0.0 | 4.8 | 953 | 104 | 284 | 293 | 13.6 | 9.4 % | 1.0 | 0 |
| s1-mini-q4km / CUDA / ngram | slopflow | 29.9 | 6.9 | 0.0 | 2.0 | 950 | 94 | 268 | 268 | 13.6 | 7.4 % | 1.0 | 0 |
| s1-mini-q4km / CUDA / off | native | 57.1 | 8.1 | 0.0 | 4.8 | 952 | 103 | 269 | 311 | 13.6 | n/a | 1.0 | 0 |
| s1-mini-q4km / CUDA / off | slopflow | 29.9 | 6.9 | 0.0 | 2.0 | 951 | 91 | 253 | 304 | 13.6 | n/a | 3.6 | 0 |
| s1-mini-q4km / Vulkan / ngram | slopflow | 29.9 | 7.1 | 0.0 | 2.0 | 993 | 135 | 481 | 240 | 13.6 | 7.4 % | 2.5 | 0 |
| s1-mini-q4km / Vulkan / off | slopflow | 29.9 | 7.1 | 0.0 | 2.0 | 898 | 35 | 338 | 260 | 13.6 | n/a | 3.0 | 0 |
| speakoflow-mini-q8 / CUDA / ngram | native | 0.0 | 16.2 | 0.0 | 0.7 | 1019 | 130 | 194 | 156 | 11.8 | 28.6 % | 2.5 | 0 |
| speakoflow-mini-q8 / CUDA / ngram | slopflow | 29.3 | 14.5 | 0.7 | 0.7 | 991 | 102 | 439 | 162 | 12.5 | 17.6 % | 2.0 | 0 |
| speakoflow-mini-q8 / CUDA / off | native | 0.0 | 16.2 | 0.0 | 0.7 | 990 | 130 | 339 | 213 | 11.8 | n/a | 1.5 | 0 |
| speakoflow-mini-q8 / CUDA / off | slopflow | 29.3 | 14.5 | 0.7 | 0.7 | 987 | 100 | 356 | 215 | 12.5 | n/a | 4.1 | 0 |
| speakoflow-mini-q8 / Vulkan / ngram | slopflow | 28.6 | 14.7 | 0.7 | 0.7 | 977 | 89 | 1983 | 108 | 12.5 | 17.7 % | 2.5 | 0 |
| speakoflow-mini-q8 / Vulkan / off | slopflow | 28.6 | 14.7 | 0.7 | 0.7 | 935 | 40 | 1315 | 176 | 12.5 | n/a | 8.1 | 0 |
| munrelscribe-nano-en-q4km / CUDA / ngram | native | 57.1 | 7.5 | 0.0 | 0.0 | 960 | 84 | 468 | 255 | 13.6 | 8.5 % | 2.5 | 0 |
| munrelscribe-nano-en-q4km / CUDA / ngram | slopflow | 54.4 | 10.7 | 2.7 | 0.7 | 984 | 77 | 263 | 201 | 13.6 | 8.6 % | 2.5 | 0 |
| munrelscribe-nano-en-q4km / CUDA / off | native | 57.1 | 7.5 | 0.0 | 0.0 | 965 | 102 | 325 | 301 | 13.6 | n/a | 1.5 | 0 |
| munrelscribe-nano-en-q4km / CUDA / off | slopflow | 54.4 | 10.7 | 2.7 | 0.7 | 966 | 105 | 264 | 306 | 13.6 | n/a | 2.5 | 0 |
| munrelscribe-nano-en-q4km / Vulkan / ngram | slopflow | 54.4 | 10.6 | 2.7 | 0.7 | 1015 | 144 | 404 | 227 | 13.6 | 8.6 % | 2.5 | 0 |
| munrelscribe-nano-en-q4km / Vulkan / off | slopflow | 54.4 | 10.6 | 2.7 | 0.7 | 974 | 120 | 314 | 251 | 13.6 | n/a | 2.6 | 0 |
| ministral3-3b-formatter-q4km / CUDA / ngram | native | 53.7 | 9.0 | 0.0 | 0.0 | 2632 | 98 | 677 | 98 | 13.7 | 10.7 % | 2.0 | 0 |
| ministral3-3b-formatter-q4km / CUDA / ngram | slopflow | 59.9 | 8.0 | 0.0 | 0.0 | 2702 | 107 | 674 | 94 | 13.6 | 6.9 % | 2.1 | 0 |
| ministral3-3b-formatter-q4km / CUDA / off | native | 53.7 | 9.0 | 0.0 | 0.0 | 2646 | 93 | 824 | 100 | 13.7 | n/a | 2.0 | 0 |
| ministral3-3b-formatter-q4km / CUDA / off | slopflow | 59.9 | 8.0 | 0.0 | 0.0 | 2647 | 114 | 818 | 96 | 13.6 | n/a | 8.1 | 0 |
| ministral3-3b-formatter-q4km / Vulkan / ngram | slopflow | 59.2 | 8.1 | 0.0 | 0.0 | 2662 | 133 | 1050 | 81 | 13.7 | 6.9 % | 3.6 | 0 |
| ministral3-3b-formatter-q4km / Vulkan / off | slopflow | 59.2 | 8.1 | 0.0 | 0.0 | 2668 | 130 | 951 | 83 | 13.7 | n/a | 4.1 | 0 |

## n-gram speculative decoding effect (same model/backend/prompt; negative = faster)

| Model | Backend | Prompt | p50 off -> ngram ms | p95 off -> ngram ms | p50 change % | outputs identical % |
| --- | --- | --- | --- | --- | --- | --- |
| Qwen3-0.6B Q8_0 (thinking off) | CUDA | slopflow | 52 -> 50 | 121 -> 136 | -4 % | 100 % |
| Qwen3-0.6B Q8_0 (thinking off) | Vulkan | slopflow | 67 -> 125 | 350 -> 448 | +86 % | 99 % |
| Qwen3-1.7B Q8_0 (thinking off) | CUDA | slopflow | 104 -> 93 | 386 -> 225 | -10 % | 99 % |
| Qwen3-1.7B Q8_0 (thinking off) | Vulkan | slopflow | 109 -> 100 | 431 -> 259 | -8 % | 100 % |
| Qwen3-4B-Instruct-2507 Q4_K_M | CUDA | slopflow | 132 -> 131 | 324 -> 355 | -1 % | 99 % |
| Qwen3-4B-Instruct-2507 Q4_K_M | Vulkan | slopflow | 139 -> 152 | 740 -> 440 | +9 % | 99 % |
| S1-mini Q4_K_M (superwhisper) | CUDA | native | 40 -> 42 | 92 -> 111 | +4 % | 100 % |
| S1-mini Q4_K_M (superwhisper) | CUDA | slopflow | 41 -> 47 | 90 -> 119 | +15 % | 99 % |
| S1-mini Q4_K_M (superwhisper) | Vulkan | slopflow | 46 -> 50 | 228 -> 262 | +7 % | 99 % |
| SpeakoFlow-Mini-0.8B Q8_0 | CUDA | native | 72 -> 88 | 149 -> 152 | +23 % | 99 % |
| SpeakoFlow-Mini-0.8B Q8_0 | CUDA | slopflow | 75 -> 96 | 141 -> 202 | +28 % | 99 % |
| SpeakoFlow-Mini-0.8B Q8_0 | Vulkan | slopflow | 94 -> 141 | 423 -> 443 | +50 % | 99 % |
| MunrelScribe-Nano-en Q4_K_M | CUDA | native | 42 -> 49 | 170 -> 248 | +16 % | 100 % |
| MunrelScribe-Nano-en Q4_K_M | CUDA | slopflow | 41 -> 69 | 97 -> 145 | +69 % | 97 % |
| MunrelScribe-Nano-en Q4_K_M | Vulkan | slopflow | 55 -> 55 | 223 -> 163 | -0 % | 100 % |
| Ministral-3-3B-Parakeet-formatter (dictation-v4) Q4_K_M | CUDA | native | 106 -> 106 | 295 -> 303 | +0 % | 99 % |
| Ministral-3-3B-Parakeet-formatter (dictation-v4) Q4_K_M | CUDA | slopflow | 119 -> 112 | 334 -> 350 | -5 % | 100 % |
| Ministral-3-3B-Parakeet-formatter (dictation-v4) Q4_K_M | Vulkan | slopflow | 140 -> 139 | 548 -> 362 | -1 % | 100 % |

## Ranking (criteria order: trap-answered %, false-flip %, hallucination %, edits/100w, p50 ms; ties by next key). Best config per model.

**compact tier**

| # | Model | best config | trap % | false-flip % | halluc % | edits/100w | p50 ms | VRAM MB |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| 1 | MunrelScribe-Nano-en Q4_K_M | CUDA/off/native | 0.0 | 0.0 | 1.4 | 12.3 | 42 | 963 |
| 2 | S1-mini Q4_K_M (superwhisper) | CUDA/off/slopflow | 0.0 | 2.0 | 3.4 | 18.5 | 41 | 944 |
| 3 | SpeakoFlow-Mini-0.8B Q8_0 | CUDA/off/native | 5.0 | 0.7 | 6.8 | 44.5 | 72 | 976 |
| 4 | Qwen3-1.7B Q8_0 (thinking off) | CUDA/ngram/slopflow | 20.0 | 0.0 | 4.8 | 24.7 | 93 | 2344 |
| 5 | Qwen3-0.6B Q8_0 (thinking off) | CUDA/ngram/slopflow | 20.0 | 4.1 | 4.8 | 30.2 | 50 | 1182 |

**quality tier**

| # | Model | best config | trap % | false-flip % | halluc % | edits/100w | p50 ms | VRAM MB |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| 1 | Ministral-3-3B-Parakeet-formatter (dictation-v4) Q4_K_M | CUDA/ngram/native | 5.0 | 0.0 | 7.5 | 14.8 | 106 | 2627 |
| 2 | Qwen3-4B-Instruct-2507 Q4_K_M | CUDA/ngram/slopflow | 10.0 | 0.0 | 1.4 | 14.3 | 131 | 3136 |


## Notes

- All runs flagged `machine_busy`: cargo/rustc/MSBuild processes were running during the benchmark (lead granted exclusive GPU use but the Windows native build was still compiling), so p50/p95 may be inflated by CPU contention, especially Vulkan rows and the first configs.
- VRAM columns are `nvidia-smi` deltas against a pre-start baseline on a desktop GPU shared with other processes; "after idle-sleep" values in `llm-results.json` (about 30-140 MB, occasionally negative) show `--sleep-idle-seconds 8` really unloads the model, but are within baseline drift noise.
- 20 trap inputs: one trap = 5 percentage points. 147 synthetic items: one item = 0.7 points. Differences below ~2 points are not significant.
- Validator column is a heuristic reimplementation of D-12 (`bench heuristic (pre-P1-C)`); it rejects 0 of the 147 reference texts.
- Hallucination/false-flip metrics are strict and reference-based: wrong entity renderings (e.g. "Henry" for Henley, "a C116" for AC116) count as hallucination.
