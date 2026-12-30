"""Ask Strata for its models, fetch one, or serve one.

Strata's own `strata launch` knows which models there are, what each needs and
how to run it on this PC, but it leaves its server behind in the background.
This uses the same code up to there and then runs the server in this process, so
that it ends when the launcher ends it.

Model Launcher writes this file; changes to it are lost.
"""

import argparse
import contextlib
import json
import os
import sys
from pathlib import Path


def settle(models, home):
    """Keep to these folders, away from an installation of Strata's own app."""
    places = {
        "STRATA_INSTALL_DIR": models,
        "STRATA_DATA_DIR": models,
        "STRATA_COMPONENTS_DIR": Path.cwd() / "components",
        "STRATA_RUNTIME_DIR": home / "run",
        "STRATA_PROFILE_DIR": home / "profiles",
        "STRATA_LAUNCH_PRESET_DIR": home / "presets",
        "STRATA_DOCUMENTS_DIR": home / "documents",
        "LOCALAPPDATA": home / "local",
        "APPDATA": home / "roaming",
    }
    for name, path in places.items():
        path.mkdir(parents=True, exist_ok=True)
        os.environ[name] = str(path)
    sys.path.insert(0, str(Path.cwd()))


def expected(catalog, row, models):
    """The files that the model is made of, once it is here."""
    try:
        setup = catalog.strata.setup_module()
        files = catalog.mcp.expected_files(setup, row.family, row.model, models / "models", True)
        return [str(file["path"]) for file in files]
    except Exception:  # noqa: BLE001 - only used to clean up after a download
        return []


def rows(catalog, models):
    for row in catalog.rows():
        if row.custom or not (row.offered or row.installed):
            continue
        yield {
            "file": f"strata-{row.id}.json",
            "family": row.family_title,
            "name": row.model,
            "about": row.about,
            "download_gb": row.download_gb,
            "vram_gb": row.need_vram_gb,
            "ram_gb": row.need_ram_gb,
            "verdict": row.verdict,
            "files": expected(catalog, row, models),
        }


def choice(catalog, file):
    """What `strata launch` calls the model whose settings are in `file`."""
    for row in catalog.rows():
        if file.name == f"strata-{row.id}.json":
            return ["--family", row.family, "--model", row.model]
    sys.exit(f"error: this version of Strata does not know {file.stem}")


def runner(catalog, options, say):
    """What `strata launch` makes of `options`."""
    from strata_cli.launch import cmd
    from strata_cli.launch.runner import Event, LaunchError, Runner

    parser = argparse.ArgumentParser(prog="strata launch", allow_abbrev=False)
    cmd.add_parsers(parser.add_subparsers())
    # Else it makes a folder beside this one.
    place = ["--data-dir", os.environ["STRATA_DATA_DIR"]]
    given = parser.parse_args(["launch", *place, *options, "--no-tui", "--yes"])
    chosen, _ = cmd.settings_from_args(given, catalog)
    chosen, notes = cmd.apply_defaults(chosen, catalog)
    for note in notes:
        if note.level == "error":
            raise LaunchError(note.line())
        say(Event("plan", note.line()))
    chosen.name = chosen.name or f"{chosen.family} {chosen.model}"
    return Runner(chosen, catalog=catalog, assume_yes=True, emit=say)


def main():
    parser = argparse.ArgumentParser(allow_abbrev=False)
    parser.add_argument("action", choices=["list", "fetch", "serve"])
    parser.add_argument("--models", type=Path, help="the folder to list for")
    parser.add_argument("--file", type=Path, help="the settings of a model")
    parser.add_argument("--home", type=Path, required=True)
    parser.add_argument("--model-id")
    parser.add_argument("--host")
    parser.add_argument("--port")
    # What is left is for `strata launch`.
    given, options = parser.parse_known_args()
    models = given.models or given.file.parent
    settle(models, given.home)

    from strata_cli.launch.catalog import Catalog
    from strata_cli.launch.runner import LaunchError

    catalog = Catalog()
    if given.action == "list":
        # What Strata says meanwhile must not get between.
        with contextlib.redirect_stdout(sys.stderr):
            found = list(rows(catalog, models))
        print(json.dumps(found))
        return

    def say(event):
        if given.action == "fetch":
            # That of the engine is about another download.
            percent = event.pct if event.stage == "model" else None
            print(json.dumps({"text": event.text, "percent": percent}), flush=True)
        else:
            print(f"[strata] {event.text}", flush=True)

    options = [*choice(catalog, given.file), *options]
    try:
        result = runner(catalog, options, say).run(start=False)
    except LaunchError as why:
        sys.exit(f"error: {why.text} {why.next}".rstrip())
    if result.engine_problem:
        sys.exit(f"error: {result.engine_problem}")
    if given.action == "fetch":
        return

    config = Path(result.config)
    settings = json.loads(config.read_text("utf-8"))
    settings["aliases"] = [given.model_id]
    config.write_text(json.dumps(settings, indent=1), "utf-8")
    # All it needs is there now.
    os.environ["STRATA_NO_ACQUIRE"] = "1"
    sys.argv = [
        "server.py",
        "--engine", "strata",
        "--config", str(config),
        "--host", given.host,
        "--port", given.port,
        "--no-api-key",
        "--any-model",
        "--offline",
    ]  # fmt: skip
    from serve import server

    sys.exit(server.main())


if __name__ == "__main__":
    main()
