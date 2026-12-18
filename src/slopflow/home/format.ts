/** Friendly names for the model ids the backend reports; unknown ids pass through. */
const NAMES: [RegExp, string][] = [
  [/parakeet/i, "Parakeet"],
  [/cohere/i, "Cohere 2.0"],
  [/qwen3-4b/i, "Qwen3 4B"],
  [/qwen3-1\.7b/i, "Qwen3 1.7B"],
  [/s1-mini/i, "S1 Mini"],
  [/whisper/i, "Whisper"],
];

export function modelName(id: string): string {
  return NAMES.find(([re]) => re.test(id))?.[1] ?? id;
}

export function formatNumber(n: number): string {
  return new Intl.NumberFormat("en-US").format(Math.round(n));
}

/** Minutes as "42 min" or "3.4 h". */
export function formatMinutes(mins: number): {
  value: string;
  unit: "min" | "h";
} {
  if (mins >= 120) return { value: (mins / 60).toFixed(1), unit: "h" };
  return { value: String(Math.round(mins)), unit: "min" };
}
