"""QLoRA training and hold-out generation. Heavy imports are lazy (inside functions)."""

from __future__ import annotations

import json
import time
from pathlib import Path

from .data import read_jsonl
from .manifest import (
    Manifest,
    check_safetensors_only,
    hash_model_dir,
)

HYPERPARAMS = {
    "quant": "nf4",
    "double_quant": True,
    "compute_dtype": "bfloat16",
    "r": 16,
    "lora_alpha": 32,
    "lora_dropout": 0.05,
    "target_modules": ["q_proj", "k_proj", "v_proj", "o_proj", "gate_proj", "up_proj", "down_proj"],
    "learning_rate": 2e-4,
    "lr_scheduler": "cosine",
    "epochs": 3,
    "max_seq_len": 1024,  # system prompt + 3 fixed shots are ~350 tokens
    "per_device_batch": 1,
    "grad_accum": 16,
    "gradient_checkpointing": True,
    "trust_remote_code": False,
}


def build_hyperparams(epochs: int | None = None, seed: int = 1) -> dict:
    hp = dict(HYPERPARAMS)
    if epochs is not None:
        hp["epochs"] = epochs
    hp["seed"] = seed
    return hp


def _bnb_config():
    import torch
    from transformers import BitsAndBytesConfig

    return BitsAndBytesConfig(
        load_in_4bit=True,
        bnb_4bit_quant_type="nf4",
        bnb_4bit_use_double_quant=True,
        bnb_4bit_compute_dtype=torch.bfloat16,
    )


def _tokenize(tok, messages: list[dict], max_len: int) -> dict:
    """Prompt (system+user+generation prompt) is masked; only the assistant text + EOS trains."""
    prompt_ids = tok.apply_chat_template(messages[:-1], add_generation_prompt=True, tokenize=True)
    if isinstance(prompt_ids, dict):
        prompt_ids = prompt_ids["input_ids"]
    answer_ids = tok(messages[-1]["content"], add_special_tokens=False)["input_ids"]
    if tok.eos_token_id is not None:
        answer_ids = answer_ids + [tok.eos_token_id]
    ids = (list(prompt_ids) + answer_ids)[:max_len]
    labels = ([-100] * len(prompt_ids) + answer_ids)[:max_len]
    return {"input_ids": ids, "attention_mask": [1] * len(ids), "labels": labels}


def run_train(data_dir: Path, base: Path, out: Path, epochs: int | None = None, seed: int = 1) -> Manifest:
    base, out, data_dir = Path(base), Path(out), Path(data_dir)
    check_safetensors_only(base)
    train_rows = read_jsonl(data_dir / "train.jsonl")
    hold_rows = read_jsonl(data_dir / "holdout.jsonl")
    if not train_rows:
        raise RuntimeError("train.jsonl is empty; nothing to train on")
    data_meta = json.loads((data_dir / "data_manifest.json").read_text(encoding="utf-8"))
    hp = build_hyperparams(epochs, seed)
    out.mkdir(parents=True, exist_ok=True)

    import torch
    from peft import LoraConfig, get_peft_model, prepare_model_for_kbit_training
    from transformers import (
        AutoModelForCausalLM,
        AutoTokenizer,
        DataCollatorForSeq2Seq,
        Trainer,
        TrainingArguments,
    )

    tok = AutoTokenizer.from_pretrained(str(base), trust_remote_code=False)
    if tok.pad_token is None:
        tok.pad_token = tok.eos_token
    model = AutoModelForCausalLM.from_pretrained(
        str(base),
        quantization_config=_bnb_config(),
        device_map={"": 0},
        trust_remote_code=False,
        use_safetensors=True,
        torch_dtype=torch.bfloat16,
    )
    model = prepare_model_for_kbit_training(model, use_gradient_checkpointing=hp["gradient_checkpointing"])
    model = get_peft_model(
        model,
        LoraConfig(
            r=hp["r"],
            lora_alpha=hp["lora_alpha"],
            lora_dropout=hp["lora_dropout"],
            target_modules=hp["target_modules"],
            task_type="CAUSAL_LM",
        ),
    )

    class _DS(torch.utils.data.Dataset):
        def __init__(self, rows):
            self.items = [_tokenize(tok, r["messages"], hp["max_seq_len"]) for r in rows]

        def __len__(self):
            return len(self.items)

        def __getitem__(self, i):
            return self.items[i]

    args = TrainingArguments(
        output_dir=str(out / "_runs"),
        num_train_epochs=hp["epochs"],
        per_device_train_batch_size=hp["per_device_batch"],
        gradient_accumulation_steps=hp["grad_accum"],
        learning_rate=hp["learning_rate"],
        lr_scheduler_type=hp["lr_scheduler"],
        warmup_ratio=0.03,
        bf16=True,
        gradient_checkpointing=hp["gradient_checkpointing"],
        optim="paged_adamw_8bit",
        logging_steps=5,
        save_strategy="no",
        report_to=[],  # no telemetry
        seed=seed,
    )
    trainer = Trainer(
        model=model,
        args=args,
        train_dataset=_DS(train_rows),
        data_collator=DataCollatorForSeq2Seq(tok, padding=True, label_pad_token_id=-100),
    )
    result = trainer.train()
    metrics = {"train_loss": float(result.training_loss), "train_examples": len(train_rows)}
    if hold_rows:
        model.eval()
        ev = Trainer(
            model=model,
            args=args,
            eval_dataset=_DS(hold_rows),
            data_collator=DataCollatorForSeq2Seq(tok, padding=True, label_pad_token_id=-100),
        ).evaluate()
        metrics["holdout_loss"] = float(ev["eval_loss"])
    if torch.cuda.is_available():
        metrics["peak_vram_gb"] = round(torch.cuda.max_memory_allocated() / 1e9, 3)
    model.save_pretrained(str(out), safe_serialization=True)
    tok.save_pretrained(str(out))
    manifest = Manifest(
        base_model=base.name,
        base_path=str(base),
        base_files_sha256=hash_model_dir(base),
        data_hash=data_meta["dataHash"],
        hyperparams=hp,
        metrics=metrics,
    )
    manifest.write(out)
    return manifest


def run_eval(data_dir: Path, adapter: Path, out_path: Path, base: Path | None = None) -> int:
    """Greedy-generate hold-out outputs. Writes JSONL {rawAsr, candidate, reference, glossary, latencyMs}.

    The gate/metrics are computed in Rust (`core::eval`); nothing is scored here.
    """
    adapter = Path(adapter)
    manifest = Manifest.read(adapter)
    base = Path(base) if base else Path(manifest.base_path)
    check_safetensors_only(base)
    rows = read_jsonl(Path(data_dir) / "holdout.jsonl")

    import torch
    from peft import PeftModel
    from transformers import AutoModelForCausalLM, AutoTokenizer

    tok = AutoTokenizer.from_pretrained(str(base), trust_remote_code=False)
    model = AutoModelForCausalLM.from_pretrained(
        str(base),
        quantization_config=_bnb_config(),
        device_map={"": 0},
        trust_remote_code=False,
        use_safetensors=True,
        torch_dtype=torch.bfloat16,
    )
    model = PeftModel.from_pretrained(model, str(adapter))
    model.eval()
    out_path = Path(out_path)
    out_path.parent.mkdir(parents=True, exist_ok=True)
    with open(out_path, "w", encoding="utf-8", newline="\n") as f:
        for r in rows:
            prompt = tok.apply_chat_template(r["messages"][:-1], add_generation_prompt=True, return_tensors="pt")
            if not torch.is_tensor(prompt):
                prompt = prompt["input_ids"]
            prompt = prompt.to(model.device)
            t0 = time.perf_counter()
            with torch.no_grad():
                gen = model.generate(
                    prompt,
                    max_new_tokens=min(1024, 2 * len(r["rawAsr"].split()) + 48),
                    do_sample=False,
                    pad_token_id=tok.pad_token_id or tok.eos_token_id,
                )
            ms = (time.perf_counter() - t0) * 1000.0
            cand = tok.decode(gen[0, prompt.shape[1] :], skip_special_tokens=True).strip()
            f.write(
                json.dumps(
                    {
                        "rawAsr": r["rawAsr"],
                        "candidate": cand,
                        "reference": r["reference"],
                        "glossary": r.get("glossary", []),
                        "latencyMs": ms,
                    },
                    ensure_ascii=False,
                )
                + "\n"
            )
    return len(rows)
