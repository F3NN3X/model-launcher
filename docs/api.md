# API

The address for apps, how a model is picked, and the errors

[Back to README](../README.md) · [All docs](README.md)

Model Launcher has no API of its own. It passes requests on to the engine that runs the model, so what works, and how, is up to that engine: usually `/v1/chat/completions` and `/v1/completions` of the OpenAI API, `/v1/messages` of the Anthropic API, and `/v1/embeddings` for an embedding model on llama.cpp.

## Addresses

| Port | Who listens | For |
| --- | --- | --- |
| 8081 (*Port* in *Settings*) | Model Launcher, on `127.0.0.1` | Apps on this computer. No key |
| 8082 (one above) | Model Launcher, on the network | [Other devices](serving.md#other-devices), with a key. Only when switched on |
| 8083 and up (from two above) | The engines, on `127.0.0.1` | Not for apps, as they change |

The first is open while a server runs, or always with *Start the server when an app asks*.

## Examples

```powershell
# Which models there are
curl.exe http://127.0.0.1:8081/v1/models

# A question. Use the Model id from the Apps page
$body = @{
    model    = 'local-model'
    messages = @(@{ role = 'user'; content = 'Say hello' })
} | ConvertTo-Json -Depth 5
Invoke-RestMethod http://127.0.0.1:8081/v1/chat/completions -Method Post -ContentType 'application/json' -Body $body

# From another device
curl.exe http://ADDRESS:8082/v1/models -H "Authorization: Bearer KEY"
```

## Which model answers

The `model` in the body of a request picks one by its *Model id*. Without one, or with a name that nobody has, the request goes to the model with the name that presets share.

`GET /v1/models` lists the models that run, or all of them when they start on request. When several can be asked, or none is loaded, Model Launcher answers this itself:

```json
{
  "object": "list",
  "data": [
    {
      "id": "local-model",
      "object": "model",
      "owned_by": "local",
      "max_model_len": 262144,
      "context_length": 262144
    }
  ]
}
```

With one model that is loaded, the engine's own answer is passed on.

## Starting on request

A `POST` below `/v1/` for a model that is not loaded starts it, if that is switched on, and waits for up to 15 minutes. Other requests do not start a model and get a `503`.

A request from a web page of another site, or for another host name than this computer's, cannot start a model, nor use one on a [server you already have](engines.md#servers-you-already-have), whose key is only for your apps.

## Errors

These come from Model Launcher. Others are the engine's.

| Status | When |
| --- | --- |
| `400` | The request was not understood |
| `401` | From another device: the key is missing or wrong |
| `403` | A web page wants to start a model, or use one on another server |
| `404` | From another device: only addresses under `/v1/`, with `GET`, `POST` or `DELETE` |
| `502` | The server does not answer |
| `503` | The model is not loaded and may not start, or did not; or there are too many connections. The text says which |

The text is in `message`:

```json
{ "type": "error", "error": { "type": "launcher", "message": "The model is not loaded. A request for an answer starts it" } }
```

At most 256 connections are open at the same time from this computer, and 64 from other devices.
