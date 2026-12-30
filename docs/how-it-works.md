# How it works

The parts of the program, the ports, and the limits

[Back to README](../README.md) · [All docs](README.md)

Model Launcher is one Windows program in Rust. The window is [gpui](https://github.com/zed-industries/zed) with [GPUI Kit](https://github.com/longbridge/gpui-kit). It runs no model itself: it starts the servers of others, stands in front of them, and tells your apps where they are.

## The way of a request

```
 app on this PC ──► door :8081 ──┬──► engine :8083   preset with the shared name
                      ▲          ├──► engine :8084   preset with a model id of its own
 phone ──► gate :8082 ┘          └──► Ollama, LM Studio, another PC
        checks the key
```

- **The door** (`src/door.rs`) holds the public port, so the address stays the same whatever runs behind it. While one model runs, it passes the bytes through without looking into them. With several, with one on another server, or while *Watch requests* or the live window is on, it reads the `model` of each request to know where it goes, and gives each a connection of its own.
- When a request needs a model that is not loaded, the door holds it, asks the window's side to start the preset, and goes on once the engine answers. It also knows how long nobody has asked for a model, which is what stops idle servers and keeps the PC awake.
- While the live window is open, the door also hands a copy of each question and answer to `src/live.rs`, which takes the text out of the stream. When it is closed, nothing is copied.
- **The gate** (`src/gate.rs`) is for other devices. It checks the key in constant time, lets only `/v1/` through, drops headers that an engine could trust by mistake, and passes the rest to the door. It marks requests as coming from elsewhere, as Basalt lets local ones name files on the computer.
- An engine's port is the first free one from two above the public port.

## A server's life

`src/launch.rs` turns a preset into a command and checks beforehand what can go wrong: the engine, the model's file and its parts, the port. `src/server.rs` then has one of these states: stopped, starting, ready, asleep (Basalt has unloaded the model), stopping, or failed.

- All processes of a server run in one Windows job object, which ends them when the app ends in whatever way. So a crash never leaves a server that holds the video memory.
- To stop one, the app starts itself for a moment with `--interrupt`, which joins the server's console and presses Ctrl+C there. After 30 seconds it is ended by force.
- A server that was ready and then ended by itself is started again, but not if that happens again within ten minutes.
- For a server elsewhere, the app only asks every five seconds whether it is still there. Three misses in a row count as gone.
- strata-relic's engine only reads and writes token ids. `src/relic.py`, which is part of the program, prepares the model at the first start and then runs the server of Strata in front of the engine.
- Strata itself leaves its server in the background and keeps it there. `src/strata_run.py` uses the same code as `strata launch` up to the start, and then runs the server in its own process, so it ends with the app. `src/strata.rs` asks it for the list of models and lets it load one.

Presets that share a name take turns in one place, the main server. Each preset with a model id of its own has a server beside it (`src/view/servers.rs`).

## What a model takes

`src/family.rs` reads the start of a model's file: what kind it is, how long its context is, whether it sees images, has drafting layers, makes embeddings or is an adapter. That decides which settings a preset shows and what is passed on, as Basalt refuses to start with an option that its model does not know. ninfer files do not say, so their presets offer all choices.

`src/fit.rs` estimates whether a model runs on this PC, from its size, the card, the RAM, and whether the engine can keep parts in RAM.

What a file said is remembered by its size and time of change, but only once that change is two seconds old. Two versions written right after each other could otherwise be taken for the same.

## Files of others

- Settings of other apps are changed in place, with comments and order kept, and only in the entry named `local`. Files are replaced in one step, so a crash never leaves half of one, and the first change leaves a copy.
- Downloads go to a file of another name until their SHA-256 is right.
- Tokens and keys are only in Windows' Credential Manager, never in the settings, the log or a report.

## Limits

- Only the first NVIDIA card is looked at for memory and for what fits. Cards of others are used by llama.cpp, but not measured.
- Whether a model fits is an estimate. A new kind of model may need a newer engine.
- `.basalt` and `.gguf` models say what they accept, `.ninfer` models do not.
- Servers elsewhere are only reached over `http`, and other devices reach this one without encryption.
- The estimates of speed come from one test. They hold for this PC, with nothing else on the card.
- The installer and the app are not signed until [SignPath](development.md#signing) is set up.
- The window is in English only.
