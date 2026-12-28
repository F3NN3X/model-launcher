"""Serve a Qwen4 model with strata-relic's engine.

strata-relic comes without a server: its engine reads and writes token ids. The
Strata release that it is made from has one, in `control`, which runs any engine
that its settings name. It wants the model in another layout, which is made here
at the first start and kept in `prepared` beside the model.

Model Launcher writes this file; changes to it are lost.
"""

import argparse
import json
import runpy
import shutil
import subprocess
import sys
from pathlib import Path

SPARE = 2 << 30


def fail(why):
    sys.exit(f"error: {why}")


def tool(control, name, *args):
    command = [sys.executable, str(control / "tools" / name), *map(str, args)]
    if subprocess.run(command, cwd=control).returncode != 0:
        fail(f"the model could not be prepared; {name} says why above")


def prepare(control, model):
    """The folder with the model as the engine wants it."""
    ready = model.parent / "prepared" / model.stem
    about = model.stat()
    source = {"bytes": about.st_size, "changed": about.st_mtime_ns}
    mark = ready / "source.json"
    if mark.is_file() and json.loads(mark.read_text("utf-8")) == source:
        return ready
    shutil.rmtree(ready, ignore_errors=True)
    ready.mkdir(parents=True)
    if shutil.disk_usage(ready).free < about.st_size + SPARE:
        needed = (about.st_size + SPARE) / (1 << 30)
        fail(f"the first start needs {needed:.0f} GB free beside the model")
    print("[launcher] preparing the model, only at its first start", flush=True)
    trunk = ready / "trunk40.gguf"
    tool(control, "qwen4_split_gguf.py", "--gguf", model, "--out", trunk)
    # As Strata's own setup does for these models.
    pack = ready / "pack"
    tool(control, "iq_pack.py", "--gguf", trunk, "--out", pack, "--compat-bf16")
    # Last, so that a folder without it is made again.
    mark.write_text(json.dumps(source), "utf-8")
    return ready


def settings(engine, ready, given, more):
    trunk = str(ready / "trunk40.gguf")
    args = [
        "--pack", str(ready / "pack"),
        "--native", trunk,
        "--native-dense-gguf", trunk,
        "--ple-gguf", str(given.table),
        "--ple-io", "direct",
        "--ple-ram-heads", "auto",
        "--expert-profile", str(engine / "data" / "neutral.bin"),
        "--expert-cache", "auto",
        "--max-context", str(given.max_context),
        "--kv", given.kv,
        "--kv-resident", str(min(given.max_context, 20480)),
        "--prefill", "auto",
        "--conversation-cache-mib", "0",
    ]  # fmt: skip
    if given.draft:
        args += [
            "--draft", "dflash2",
            "--draft-model", str(given.draft),
            "--draft-conf", "0.45",
            "--draft-tap", "block-input",
            "--draft-fallback", "none",
            "--spec", "8",
            "--mtp-draft-vocab", str(engine / "data" / "draft_vocab.bin"),
        ]  # fmt: skip
    return {
        "exe": str(engine / "strata.exe"),
        "cwd": str(engine),
        "args": [*args, "--resident-experts", *more],
        "tokenizer": str(ready / "pack" / "tokenizer"),
        "model_name": given.model_id,
        "arch": "qwen4exp",
        # Else the server drops the options above, as it only knows its own files.
        "drafting": "manual",
        "env": {
            "STRATA_COMPONENTS_DIR": str(engine),
            "STRATA_DF2_CONFIRM_COPY": "1",
            "STRATA_DF2_INDEXED_BOOKS": "1",
            "STRATA_PLE_BONUS_EARLY": "1",
            "STRATA_EXACT": "1",
        },
    }


def main():
    parser = argparse.ArgumentParser(allow_abbrev=False)
    parser.add_argument("--model", type=Path, required=True)
    parser.add_argument("--table", type=Path, required=True)
    parser.add_argument("--draft", type=Path)
    parser.add_argument("--model-id", required=True)
    parser.add_argument("--max-context", type=int, required=True)
    parser.add_argument("--kv", required=True)
    parser.add_argument("--host", required=True)
    parser.add_argument("--port", required=True)
    # What is left is for the engine itself.
    given, more = parser.parse_known_args()

    engine = Path.cwd()
    control = engine / "control"
    ready = prepare(control, given.model)
    config = ready / "server.json"
    text = json.dumps(settings(engine, ready, given, more), indent=2)
    config.write_text(text, "utf-8")

    sys.path.insert(0, str(control))
    sys.argv = [
        "server.py",
        "--engine", "strata",
        "--config", str(config),
        "--host", given.host,
        "--port", given.port,
        "--fit-max-tokens",
        "--no-api-key",
        "--any-model",
        "--offline",
    ]  # fmt: skip
    runpy.run_module("serve.server", run_name="__main__", alter_sys=True)


main()
