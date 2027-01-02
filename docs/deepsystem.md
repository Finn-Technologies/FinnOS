# DeepSystem and CoreAI

Open **DeepSystem** from the app launcher. On an existing installation, install
the new binary and add `deepsystem` on its own line in
`/var/lib/finn/installed` if missing. Fresh installations include the launcher.
No weights ship in the image. Nothing starts at login.

## Choose a model

For local chat, install a recent llama.cpp build with `llama-server` on the
session PATH. Choose a trusted GGUF file and leave the API endpoint blank.
Recommendations identify repositories. They do not download files or override
the selected GGUF. Check the actual file size and runtime memory requirements.

1. [Golden Inkling 2 Mini](https://huggingface.co/Da7em/Golden-Inkling-2-Mini-8GB-GGUF) is the default recommendation.
2. [Golden Qwen4 35B A3B](https://huggingface.co/Da7em/Golden-Qwen4-35B-A3B-8GB-GGUF)
3. [LiquidAI LFM3 Omni 2B](https://huggingface.co/LiquidAI/LFM3-Omni-2B) requires a compatible runtime. Use its chat endpoint for the original non-GGUF weights. DeepSystem supports text only.

CoreAI runs one authenticated loopback worker with a private temporary key,
a 4096-token context, no busy polling and a two-minute idle timeout. Stop
terminates the local worker. Long inputs may exceed the context window.
The worker must report its listening address on startup.

For an OpenAI-compatible provider, enter its HTTPS base including any API
version path, the provider's model ID and a key if required. For a local
service HTTP is accepted on 127.0.0.1 and ::1. DeepSystem appends
`/chat/completions`. The provider receives your prompt, name, personality and
recent conversation on submission. Only use API access allowed by your plan.
Changing the endpoint clears chat and the in-memory key. Keys and messages
are never written to preferences. Profile and model preferences are stored
locally when saved. There is no account sign-in.

Provider presets include [OpenCode Zen](https://opencode.ai/docs/zen/),
[OpenCode Go](https://opencode.ai/docs/go/), [NVIDIA NIM](https://docs.api.nvidia.com/nim/reference/llm-apis),
[Command Code](https://commandcode.ai/docs/provider) and
[AI API (aiapi.network)](https://docs.aiapi.network/quickstart). Choose a model that supports
chat completions and an account with provider API access.

## Chat history

Type `/calc 24*7` for arithmetic or `/open notes` for a launch card. Both
work offline without a model. Local commands and workspace previews stay
visible in the chat, and you can still ask about an earlier reply.

The chat follows a reply as it arrives. Scroll up to keep your place while
reading an earlier line. Choose **Latest** or scroll back to the bottom to
follow the reply again.

CoreAI and API providers receive the current message and the most recent
complete exchanges that fit within 10,000 characters combined. DeepSystem
skips local commands, their results, workspace previews and unanswered prompts.
To share a preview, add it to your draft and send the message. **Clear**
starts a new conversation. Switching models starts a new conversation
when you send your next message.

## FinnOS integration

- In Search, type `?` followed by a question and choose **Ask DeepSystem**.
- Press **Ctrl+Shift+Space** in a native FinnUI app to open a draft. Notes
  and Viewer can include the current non-sensitive text selection. Notes
  also provides **Ask DeepSystem** on its selection menu. Nothing is sent
  until you submit the draft.
- Turquoise is the intelligence accent, used for the DeepSystem mark and the
  writing bubble; primary actions use the normal FinnOS accent blue.
- Right-click on selected text in an editable field, Notes, Terminal, Viewer,
  the DeepSystem input or a browser text field. Editable text gets one
  highlighted **Deep System** entry that opens the compact glass writing bubble:
  **Describe your change**, **Proofread**, **Rewrite** (Friendly, Professional,
  Concise), **Summary**, **Key Points**, **Table**, **List**, **Translate** and
  **Ask DeepSystem**. Copy and Replace act on the full result; Replace applies
  inline only while the source selection is unchanged, otherwise the result is
  copied with a notice. Long results scroll inside a bounded area with a fade.
  Password fields never show these entries, and nothing runs on empty text.
- Read-only text (web page content, PDF, terminal, chat answers) has **Ask
  DeepSystem** and **Summarize** directly in the context menu; both open the
  same bubble in its read-only layout and can carry the text and answer into
  the DeepSystem app.
- In Notes a selection is used when present, otherwise the whole note. The
  **Writing tools** toolbar bar always acts on the whole note and runs the
  chosen action directly in the bubble.
- **Settings → DeepSystem** opens your profile, local models or provider setup.
- `/theme dark`, `/theme light`, `/motion reduced` and `/motion full`
  offer preference changes. Only clicking the named button applies a change.
- `/open notes` and model suggestions can open an allowlisted first-party
  app after a click. Only a fixed ID goes to finn-session, never a command
  or a file argument.
- The workspace button and `/snapshot` request a text-only `system_snapshot`
  from finn-mcp over stdio. The preview includes display dimensions, workspace,
  up to 32 windows and 24 installed app names. Window titles may be sensitive.
  Focus buttons address compositor window IDs. **Add to draft** copies the
  visible text into the composer. Review it before sending to a provider.
  Snapshot rows are otherwise excluded from chat history sent to models.
  DeepSystem never requests screenshots, synthetic typing or pointer clicks.

## Host verification

With Qt 6 Widgets, Test, Network and CMake installed, run

```sh
cmake -S tests/deepsystem -B build/deepsystem-tests
cmake --build build/deepsystem-tests
ctest --test-dir build/deepsystem-tests --output-on-failure
```

The loopback provider tests inspect the exact messages sent after local actions,
failed requests and model changes. When Qt Quick Test and `qmltestrunner` are
available, CTest also checks streaming, follow-ups, resizing and clearing the
chat offscreen. To exercise local inference and measure throughput, supply a
compatible GGUF and put `llama-server` on the PATH.

```sh
FINN_TEST_GGUF=/path/to/chat.gguf ctest --test-dir build/deepsystem-tests --output-on-failure
python3 bench/coreai.py /path/to/chat.gguf
```

The benchmark compares worker settings using one warm-up and five 64-token
generations per configuration, with the same model and context. It measures
decode throughput and startup, excludes UI latency and does not measure power.
