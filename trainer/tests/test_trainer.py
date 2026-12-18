import json
import sys
from pathlib import Path

import pytest

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

from slopflow_trainer import cli, data, manifest  # noqa: E402


def row(i, raw="hello wrold how are you", ver="Hello world, how are you?", cat="chat", **kw):
    r = {"id": i, "rawAsr": raw, "verified": ver, "category": cat}
    r.update(kw)
    return r


def write_export(path, rows):
    path.write_text("\n".join(json.dumps(r) for r in rows) + "\n", encoding="utf-8")


def test_example_layout_and_category_line():
    ex = data.example_from_row(row(1))
    roles = [m["role"] for m in ex["messages"]]
    assert roles == ["system"] + ["user", "assistant"] * (len(data.DEFAULT_SHOTS) + 1)
    assert ex["messages"][-2]["content"] == "<transcript>\nhello wrold how are you\n</transcript>"
    assert ex["messages"][-1]["content"] == "Hello world, how are you?"
    assert ex["messages"][1]["content"].startswith("<transcript>\n")
    assert ex["messages"][0]["content"].endswith("The text will be pasted into a chat message.")


def test_other_category_has_no_suffix():
    ex = data.example_from_row(row(1, cat="other"))
    assert ex["messages"][0]["content"] == data.load_base_prompt()


def test_prompt_txt_has_runtime_key_phrases():
    p = data.load_base_prompt()
    assert p.startswith("You are a dictation cleanup editor.")
    assert "Output ONLY the cleaned text" in p
    assert p.endswith("output the cleaned question or instruction itself.")
    assert "\r" not in PROMPT_RAW()


def PROMPT_RAW():
    return data.PROMPT_PATH.read_bytes().decode("utf-8")


def test_filters_missing_rewrite_sensitive():
    assert data.example_from_row(row(1, ver=None)) is None
    assert data.example_from_row(row(2, ver="   ")) is None
    assert data.example_from_row(row(3, raw="")) is None
    assert data.example_from_row(row(4, raw="one two three four", ver="totally different sentence here now")) is None
    assert data.example_from_row(row(5, sensitive=True)) is None
    assert data.example_from_row(row(6, isSensitive=True)) is None
    assert data.example_from_row(row(7)) is not None


def test_split_is_deterministic_and_seed_dependent():
    ids = list(range(500))
    a = [data.is_holdout(i, 7, 0.18) for i in ids]
    assert a == [data.is_holdout(i, 7, 0.18) for i in ids]
    b = [data.is_holdout(i, 8, 0.18) for i in ids]
    assert a != b
    frac = sum(a) / len(a)
    assert 0.12 < frac < 0.24


def test_split_stable_when_rows_added():
    # a row's side never depends on other rows
    side = {i: data.is_holdout(i, 3, 0.2) for i in range(50)}
    for i in range(50, 120):
        data.is_holdout(i, 3, 0.2)
    assert side == {i: data.is_holdout(i, 3, 0.2) for i in range(50)}


def test_split_key_known_value():
    import hashlib

    d = hashlib.sha256(b"1:abc").digest()
    assert data.split_key("abc", 1) == int.from_bytes(d[:8], "big") / 2**64


def test_prepare_end_to_end(tmp_path):
    rows = [row(i, raw=f"note {i} wrold", ver=f"Note {i} world.") for i in range(100)]
    rows.append(row(1000, ver=None))
    rows.append(row(0, raw="dup", ver="Dup."))  # duplicate id dropped
    exp = tmp_path / "e.jsonl"
    write_export(exp, rows)
    out = tmp_path / "out"
    s = data.prepare(exp, out, 0.18, 5)
    assert s["train"] + s["holdout"] == s["kept"] == 100
    assert s["dropped"] == 2
    assert s["holdout"] > 0
    tr = data.read_jsonl(out / "train.jsonl")
    ho = data.read_jsonl(out / "holdout.jsonl")
    assert not ({e["id"] for e in tr} & {e["id"] for e in ho})
    assert all(not data.is_holdout(e["id"], 5, 0.18) for e in tr)
    s2 = data.prepare(exp, tmp_path / "out2", 0.18, 5)
    assert s2["dataHash"] == s["dataHash"]
    assert (tmp_path / "out2" / "train.jsonl").read_bytes() == (out / "train.jsonl").read_bytes()


def test_prepare_rejects_bad_holdout(tmp_path):
    exp = tmp_path / "e.jsonl"
    write_export(exp, [row(1)])
    with pytest.raises(ValueError):
        data.prepare(exp, tmp_path / "o", 0.0, 1)


def test_manifest_round_trip(tmp_path):
    m = manifest.Manifest(
        base_model="qwen",
        base_path="C:/m/qwen",
        base_files_sha256={"a.safetensors": "00"},
        data_hash="ff",
        hyperparams={"r": 16},
        metrics={"train_loss": 0.5},
    )
    m.write(tmp_path)
    back = manifest.Manifest.read(tmp_path)
    assert back == m
    assert "\r" not in (tmp_path / manifest.MANIFEST_NAME).read_text(encoding="utf-8")


def test_refuses_pickle_weights(tmp_path):
    (tmp_path / "model.safetensors").write_bytes(b"x")
    (tmp_path / "pytorch_model.bin").write_bytes(b"x")
    with pytest.raises(manifest.UnsafeWeightsError):
        manifest.check_safetensors_only(tmp_path)


def test_requires_safetensors(tmp_path):
    with pytest.raises(manifest.UnsafeWeightsError):
        manifest.check_safetensors_only(tmp_path)
    (tmp_path / "m.safetensors").write_bytes(b"x")
    assert len(manifest.check_safetensors_only(tmp_path)) == 1


def test_hash_model_dir(tmp_path):
    (tmp_path / "m.safetensors").write_bytes(b"abc")
    (tmp_path / "config.json").write_text("{}")
    (tmp_path / "notes.txt").write_text("x")
    h = manifest.hash_model_dir(tmp_path)
    assert set(h) == {"m.safetensors", "config.json"}
    import hashlib

    assert h["m.safetensors"] == hashlib.sha256(b"abc").hexdigest()


def test_hyperparams_fixed_contract():
    from slopflow_trainer import train

    hp = train.build_hyperparams()
    assert (hp["r"], hp["lora_alpha"], hp["lora_dropout"]) == (16, 32, 0.05)
    assert hp["trust_remote_code"] is False
    assert hp["max_seq_len"] == 1024
    assert train.build_hyperparams(2)["epochs"] == 2


def test_cli_parsing():
    p = cli.build_parser()
    a = p.parse_args(["prepare", "--export", "e.jsonl", "--out", "o"])
    assert a.holdout == 0.18 and a.seed == 1
    a = p.parse_args(["train", "--data", "d", "--base", "b", "--out", "o", "--epochs", "2"])
    assert a.epochs == 2
    a = p.parse_args(["eval", "--data", "d", "--adapter", "a", "--out", "o.jsonl"])
    assert a.base is None
    a = p.parse_args(["export", "--adapter", "a", "--out", "m.gguf", "--llama-cpp", "L"])
    assert a.outtype == "f16"
    with pytest.raises(SystemExit):
        p.parse_args(["train", "--data", "d"])


def test_cli_prepare_runs(tmp_path, capsys):
    exp = tmp_path / "e.jsonl"
    write_export(exp, [row(i) for i in range(40)])
    assert cli.main(["prepare", "--export", str(exp), "--out", str(tmp_path / "o")]) == 0
    assert json.loads(capsys.readouterr().out)["kept"] == 40


def test_export_requires_converter(tmp_path):
    from slopflow_trainer import export

    with pytest.raises(FileNotFoundError):
        export.converter_path(tmp_path)
    (tmp_path / "convert_hf_to_gguf.py").write_text("")
    argv = export.converter_argv(export.converter_path(tmp_path), Path("m"), Path("o.gguf"))
    assert "--outfile" in argv and argv[-1] == "f16"
