# Troubleshooting

What to do when something does not work

[Back to README](../README.md) · [All docs](README.md)

## The server does not start

The bar says why, and *Show log* opens what the engine wrote. The last lines are usually the ones that matter.

| It says | What to do |
| --- | --- |
| The port is already used by … | Stop that program, or change *Port* in *Settings* |
| … was not found at … | Install the engine on *Engines*, or check the folder of your own copy |
| Basalt's Python environment is missing | Run `uv sync` in its folder, or let the app install Basalt |
| unknown argument, or another complaint about an option | Press *Recommended settings*, and empty *Extra options* |
| Out of memory | *Use settings that fit*, or a smaller KV cache, a shorter context, or fewer *Requests at once* |
| cuBLAS or another DLL is missing | Press *Check* beside *Check this PC* on *Engines* |
| This model does not chat | It is for [code search](serving.md#code-search). Give the preset a *Model id* of its own |

If it worked before an update of the engine, go back to the version before on *Engines*.

## An app does not find the model

1. See on the *Apps* page whether the app is found, switched on and up to date. Press *Update now*.
2. Restart the app. OpenCode, for one, reads its settings only when it starts.
3. Look whether the model is served: `curl http://127.0.0.1:8081/v1/models`
4. If you set the app up by hand, compare the address and the model id with the *Apps* page.

## An app is slow or fails

Switch on *Watch requests* under *Activity*, *Requests*, and use the model in the app.

| You see | It means |
| --- | --- |
| Very many tokens read | The app sends a lot of text. The first word of the answer waits until it is read |
| An error about the context | The conversation is longer than the preset's *Context* |
| *Cut off* | The answer came to the limit that the app or the context gave |
| Nothing at all | The app does not reach this address |
| 503 and "is not running" | Start the preset, or switch on [Starting on request](serving.md#starting-on-request) |

[API](api.md#errors) lists the errors that come from Model Launcher itself.

## A model answers badly

- **It calls tools wrongly or repeats itself**: run the [coding test](presets.md#coding). Then try the newest *Chat template* from its page (llama.cpp), or a KV cache that is less compressed.
- **It gets worse in very long sessions**: use a KV cache that is less compressed.
- **It ignores images**: *Vision* has to be on, and a `.gguf` model needs an [image reader](models.md#draft-models-and-image-readers).

## Writing is slower than it was

- Close games and other programs that use the card.
- If the bar shows the video memory as full, a part of the model may run from RAM. Use a shorter context or a smaller KV cache.
- Run the [speed test](presets.md#speed), or let *Fastest settings* find better ones.

## Other devices cannot connect

- Both have to be in the same network, and Windows has to allow the app in private networks.
- The port is one above the server's, and the key has to be given. A `401` means that it is missing or wrong.

## A download fails

- `401` or `403`: the model [needs a token](models.md#models-that-need-a-token), or its makers have not given you access yet.
- Too many requests: Hugging Face allows 500 in five minutes. Wait a little, then *Resume*.
- "The file arrived damaged": load it again.

## Changes are not saved

`config.toml` could not be read, and is left as it is. The window says which line is wrong. Correct it, or rename the file to start with the defaults, then start the app again.

## Reporting a problem

*Copy report* in *Help* and *Settings* takes the versions, your card, the preset and the end of the log. Keys, tokens and your user name are taken out, but look it over before you post it in an [issue](https://github.com/F3NN3X/model-launcher/issues).
