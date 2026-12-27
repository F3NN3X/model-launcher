# Serving

Several models at once, starting on request, code search and other devices

[Back to README](../README.md) · [All docs](README.md)

Apps reach every model at one address, `http://127.0.0.1:8081/v1` unless you change the port in *Settings*. For the details of requests and errors see [API](api.md).

## Several models at once

Presets share one name, the *Model id* on the *Apps* page, which is `local-model` at first. Starting one takes the place of the other, so apps need no change when you switch models.

A preset with a *Model id* of its own, under *More settings*, runs beside them instead.

- All are at the same address. The `model` in a request picks one, and a name that nobody has gets the model with the shared name.
- The list of models at `/v1/models` has those that run, or all of them when they start on request.
- [Apps](apps.md) that are kept up to date get an entry for each.
- The bar shows the preset you look at, and the others under *Also running*, each with a button to stop it.
- They share the memory of the card. *Start server* asks first when the others leave too little.

## Starting on request

With *Start the server when an app asks* in *Settings*, *Server*, the server need not run all the time. A request starts the preset with the name it asks for; of those that share one, the preset that ran last. *Stop it when nobody asks* ends it again, after 15 minutes unless you change that, and frees the memory.

- The first request waits while the model loads. That can take a minute or more for a large model. An app with a short time limit may give up; the next request then finds it running.
- Only requests that need the model start it. The list of models is answered without, and web pages cannot start it.
- When the card has no room for another model, the one not used for longest is stopped. One that is answering is waited for.
- After *Stop* by hand it stays off until you start it.
- Model Launcher has to run, which it also does in the tray. With *Start with Windows* it is always there.

## Code search

Some apps find code by its meaning, with a small model that turns text into numbers, an embedding model. llama.cpp runs those too.

1. Install llama.cpp on *Engines*.
2. In *Get models*, choose llama.cpp, *More filters* and *Makes code searchable*, for example Qwen3 Embedding 0.6B.
3. Create a preset and start it, beside the model you chat with.

The app sees from the file what kind of model it is. The preset gets the *Model id* `local-embed`, so that it runs beside the others. Continue is set up to use it. Other apps ask for `local-embed` at `/v1/embeddings`. Apps that only chat are not told of it.

## Other devices

The engines only listen on this computer and ask for no key. *Let other devices use the model* in *Settings*, *Server* opens a second port, one above the server's, for phones and computers in your network.

- They need the key shown there, as `Authorization: Bearer …` or `x-api-key`. It is kept in Windows' Credential Manager. *New key* shuts out all that have the old one.
- *QR code* shows the address and the key for a phone to scan. Whoever sees it can use the model.
- Only the addresses under `/v1/` are passed on, not the engine's page or controls. Requests cannot name files on this computer.
- If Windows asks whether to allow the app, private networks are enough.
- The connection is **not encrypted**. Use it at home, not in networks you do not trust, and do not open the port to the internet.
