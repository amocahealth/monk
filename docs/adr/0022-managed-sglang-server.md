# 0022. Monk starts and stops an SGLang server the user installed

- Status: Accepted
- Date: 2026-12-09

## Context

[ADR 0021](0021-agent-providers-and-keychain.md) lets the agent use a model
server on this machine through an Anthropic-compatible `POST /v1/messages`.
LM Studio and Ollama run as their own apps. Users with a Linux GPU asked for
SGLang, a fast serving engine for open models. SGLang is a Python package with
CUDA or ROCm kernels and has no app of its own: someone has to run
`python -m sglang.launch_server`, wait for the model to load, and stop it
again. Since February 2026 it also serves `/v1/messages`, so the agent can use
it without OpenAI-format code.

Three ways to bring it in were weighed: bundle Python and SGLang in Monk's
packages (gigabytes of CUDA wheels per GPU vendor, and a Python stack Monk
would have to patch), run its Docker image (a daemon and GPU runtime to set
up first), or start the user's own install. SGLang supports Linux with NVIDIA
or AMD GPUs; macOS and Windows have no supported path.

## Decision

- `[agent] provider = "sglang"` is a third model server. The agent sends it
  the same common Messages API fields as a `local` server, with no
  credentials; a Claude key is never sent. `[agent] model` is what SGLang
  loads: a Hugging Face repository or a folder.
- Monk manages the user's install; it installs nothing. `[sglang] python`
  names the interpreter that has SGLang (`python3` by default, or a
  virtual environment's `bin/python`). **Check install** imports `sglang` and
  asks `nvidia-smi` or `rocm-smi` for the GPU.
- Monk runs `python -m sglang.launch_server --model-path <model> --host
  127.0.0.1 --port <port>` with the `[sglang]` options, on this machine only:
  an SGLang `base_url` must be loopback, `allow_remote` does not apply. If
  something already answers at the address, Monk starts nothing.
- Tool calls come back as `tool_use` blocks only when SGLang has a
  `--tool-call-parser`. Unless `[sglang] tool_call_parser` names one, Monk
  picks it from the model's name (Qwen, Llama, DeepSeek, Mistral, GLM and
  others) and warns when it knows none.
- The server is ready when `GET /v1/models` answers 200. Until then the
  settings page shows it loading, with the seconds spent and the last log
  lines; if it exits, its last lines say why.
- No orphans. The server is started through a small `sh` wrapper under
  `setsid`, so it leads its own process group with all its worker
  processes. Stop sends SIGTERM to the group, waits up to ten seconds, then
  SIGKILL. The wrapper also watches a pipe from Monk: when Monk exits, however
  it exits, the pipe closes and the wrapper stops the group.
- Each app window owns at most one server, started from the AI settings
  page, or with the window when `[sglang] autostart = true`, and stopped with
  the window. `monk` CLI commands do not start it; they use one that runs.
- Linux only. On macOS and Windows the SGLang choice is disabled and says to
  use LM Studio or Ollama.

## Consequences

- Linux GPU users get SGLang's speed without leaving Monk, and their notes
  stay on the machine.
- Users install SGLang, its CUDA or ROCm stack and the model's disk space
  themselves, and the first start downloads the model through SGLang.
- Tool use is only as good as the model and its parser; the wrong parser gives
  answers without tool calls. A parser that SGLang does not know makes it
  exit at start, and the page shows its error.
- Monk depends on `sglang.launch_server`'s command-line flags and on
  `/v1/models` as the readiness signal. Both are SGLang's public interface,
  and any other flag goes in `[sglang] extra_args`.
- Running it is tested with a fake server that forks; a live check needs a
  GPU machine.
