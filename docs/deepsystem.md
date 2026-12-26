# DeepSystem

On the Rust desktop, click **Search**, type `deep` and press Enter to
open DeepSystem. Ctrl+Shift+Space opens it directly. The menu uses the
same layout as Search, with a focused field above a separate glass card.
The gap between them passes clicks through to the desktop.

The session broker supplies the installed apps. The menu shows shortcuts
for Files, Terminal, Settings, Notes and Calculator when available. Choose
a tile to launch it. If none are available, the menu offers writing tools.
Type to see matching apps, an arithmetic preview or a suggested model.
Use the arrow keys to navigate, then press Enter to activate a choice.
Typing alone never runs a model or launches an application.

In the field, Enter submits and Shift+Enter adds a line break. The first
accepted request slides the field down over 280 ms and reveals a single
conversation. Reduced motion skips the slide. Follow-ups keep the field
at the bottom. Clear the conversation to return to Search.

The floating conversation is 388 × 460 logical pixels with standard window
corners and no title text. Both sizes follow live light and dark mode changes
without clearing the draft. They use the standard FinnOS controls at the top right for expand, minimize and close.
Click Expand or press Ctrl+E to
expand or restore the same window. The draft, model and messages stay in
place. The microphone next to the empty composer becomes Send as you type.

At 780 logical pixels wide, the reading view adds a collapsible sidebar.
Its title and search field follow the Rust Settings layout.
Cards are flat and show an outline on selection or keyboard focus.
Each card points to one question and answer in this conversation. Use
Ctrl+F to find text in either, then click a card or press Enter for the
newest match. Esc clears the active search. Scrolling over the sidebar
moves only the cards. **Latest** returns to the end of a long chat.
These previews stay in memory and disappear when you clear the conversation.

Open **Auto** to select a model. Click the magnifying glass in the field,
click **+** in a conversation or press Ctrl+K to open Tools. It includes
writing tools, a private workspace preview, models, voice settings,
personalization and the clear action. Esc stops active work, returns from
a panel or dismisses the idle search field.

Both the Rust workspace and the CMake wrapper build the same
`apps/deepsystem` client with Cargo. It uses the native Rust SDK for
fonts, tokens, window controls and live preferences. Its Wayland presenter
sets separate input and blur regions for the two surfaces. The older GTK
preview is excluded from the workspace. The standalone export pins its SDK.

## Setup and routing

No weights are included. Launching the application, opening a provider page
and editing a draft do not start a model. **Models and providers** supports two
configurations.

* Leave API base blank and enter one or more absolute GGUF paths separated by
  commas. Use paths without commas. Install a compatible `llama-server` with
  API key file support. The first generation starts a private child on IPv4
  loopback with an ephemeral key and a 4096-token context. One model stays warm
  until replaced, canceled, idle for two minutes or the client exits. Short
  edits and everyday requests ask the managed server for a low reasoning budget.
* Choose a preset or enter an OpenAI-compatible chat completions base. Include
  the provider's API path, such as `http://127.0.0.1:11434/v1`. Remote providers
  require HTTPS. Cleartext requires literal loopback IPs. The client disables
  redirects and proxies. Enter up to 64 comma-separated model IDs, or explicitly
  choose Discover to query the models endpoint and review the IDs before saving.
  An advertised model can be unsuitable for chat. A preset does not guarantee
  access, compatibility or availability.

Auto runs locally for each request. It first recognizes supported offline
actions. For generation it classifies everyday, coding, writing, reasoning and
long prompts, ranks the chosen provider's candidates using name and size hints,
follow-ups, observed first-text latency and failures, and breaks ties by provider
order. It makes no extra inference call. The draft displays the selected model
and reason. A manual selection stays pinned until Auto or configuration changes.
This is a heuristic. It cannot determine the quality or capacity of an unknown
model from its name alone. It never silently switches providers.

Settings use the existing user configuration under `FinnOS/DeepSystem.conf`.
Provider changes reset the conversation. Personal instructions, vocabulary,
model IDs, paths and endpoints persist. The API key remains in memory in this
process. Each standalone writing invocation has separate memory and cannot use
a key from an open window. Use a configured local provider for that workflow.
No conversation or microphone recording is saved by the client. A provider
may retain what you send.

## Actions and context

Try `24*7`, `15% of 240`, `open notes`, `/theme dark`, `/motion reduced`,
`/snapshot`, `/focus 12` or `show my workspace and calculate 15% of 240`.
The Calculator parser runs on device. In conversation, app launches, theme
changes and focus switches require clicking the proposed action. There is no general shell tool.

A preview requests window metadata and installed app names through the user's
stdio MCP process. Only explicit **Add to draft** with a local provider can
attach a preview. Titles can contain sensitive text. Review the draft before
sending. The client reuses the process and checks the target ID and label
again through [desktop events](desktop-events.md) before requesting focus.
It checks the resulting focus change. The assistant never requests a screenshot.

The client retains up to 100 turns in this window. Only successful conversational
pairs fit into subsequent requests. Offline actions, failed turns and unshared
previews stay out. History selection uses a character budget, not the model's
tokenizer. A provider can still reject oversized input. Streaming accepts SSE
and ordinary JSON, checks completion, and filters thinking tags. A local model
can request at most two distinct arithmetic checks. Writing treats the input as
text. Code fences and writing results never execute actions.

The [V3 study](https://github.com/Finn-Technologies/DeepSystem/tree/1e2ab221e12fd9be55979c2869e83c897a72fcc6)
informed the short task-specific instructions, language matching, grounding,
typed action checks and mixed workspace/calculation tests. Its historical scores
do not measure this build.

## Writing and voice

| Shortcut | Where it works | Action |
| --- | --- | --- |
| Ctrl+Shift+Space | Rust desktop | Open the DeepSystem menu. |
| Ctrl+Alt+Space | Rust desktop | Open a voice prompt or voice setup if no speech model is selected. |
| Ctrl+E | Conversation | Expand the window or restore its previous size. |
| Ctrl+F | Wide conversation | Show the sidebar and focus its search field. |
| Ctrl+D | DeepSystem prompt or conversation | Start recording or finish and transcribe. |

The Rust compositor sends two fixed intents through `finn_shortcuts_v1`
to a listener in the signed-in user's session. The session broker resolves
the installed DeepSystem command. Start `finn-session-rs` with
`WAYLAND_DISPLAY` or `FINN_WAYLAND_SOCK` pointing to the active compositor.
The shortcut path is verified on the Rust virtual seat. Physical keyboard
support depends on the compositor's input backend. Once a conversation
is open, either shortcut brings its window back. The voice shortcut
starts or finishes recording in chat. If settings are open, both
shortcuts preserve the edits there. Editor dictation windows stay separate.

Launch `finn-deepsystem --voice` directly for a voice prompt. During
recording a level meter replaces the text. Finish with Ctrl+D or the
checkmark, review the draft, then press Enter to send.

`--open chat`, `--open models`, `--open providers`, `--open profile` and
`--open voice` select a screen. `--draft-stdin --action rewrite` stages a
selection for review. `--quick --action proofread` reads stdin and immediately
runs a one-shot edit. It returns plain text on stdout or fails on stderr.
Custom instructions use `FINN_DEEPSYSTEM_INSTRUCTION`. The selection limit
is 8,000 characters.

Voice typing requires PipeWire's `pw-record`, `whisper-cli` and a user-selected
local Whisper model. Set a vocabulary such as `Neovim, finn os=FinnOS`.
Plain terms are Whisper prompt hints passed as process arguments. Keep them
non-sensitive. Mappings apply locally to whole phrases after recognition.
Ctrl+D starts or finishes recording, and Esc discards it. Capture is mono
16 kHz PCM for up to 90 seconds. Dictation is transcribed on finish and placed
into a draft. It is never automatically submitted to a chat model.

For editor integration, `--dictate` opens a separate review window and
returns approved text on stdout. The caller handles insertion. There is
no system-wide editor insertion shortcut, always-on microphone, wake word
or speech synthesis.

## Host verification

From the FinnOS integration root, run

```sh
cargo test --locked --manifest-path rust/Cargo.toml -p finn-deepsystem -p finn-session-client
cargo clippy --locked --manifest-path rust/Cargo.toml -p finn-deepsystem --all-targets --no-deps -- -D warnings
cargo build --release --locked --manifest-path rust/Cargo.toml -p finn-deepsystem
python3 tests/deepsystem/check_writing.py rust/target/release/finn-deepsystem
cargo test --release --locked --manifest-path rust/Cargo.toml -p finn-deepsystem decisions_per_second -- --ignored --nocapture
```

Set `FINN_TEST_GGUF` to an existing model to exercise two real requests and
worker reuse. The routing microbenchmark excludes generation and networking.
Use `--render preview.png` for the default 300 × 44 field and 350 × 228 menu
separated by 15 logical pixels. A transparent 388 × 287 backing surface keeps
the center aligned when expanding into the 388 × 460 conversation. Add
`--width 350` for a narrow layout or `--dark` to inspect the dark theme. For sample chat previews, set
`FINN_CHAT_PREVIEW_DIR` to an existing absolute directory and run the
`resize_find_and_restore_one_conversation` Rust test. The sample text
lives only in the test fixture.

On a Linux guest with the FinnOS Rust toolchain, run as an unprivileged user

```sh
cargo build --locked --manifest-path rust/Cargo.toml -p finn-deepsystem -p finn-comp-rs -p finn-session-client -p finn-tools-rs -p finn-shell-rs --bin finn-comp-rs --bin finn-deepsystem --bin finn-session-rs --bin finn-shell-rs --bin finn-mcp
python3 tests/deepsystem/check_desktop.py rust/target/debug rust/target/debug/finn-deepsystem build/deepsystem-search --shell rust/target/debug/finn-shell-rs
```

The check starts a private display, session broker and isolated configuration.
It exercises the Rust shell Search button, the two shortcuts, click-through,
app launching with test targets, live desktop events, two conversation turns,
expansion, filtering, returning to the same window, voice prompts and
dictation review. Screenshots are for visual inspection.
Synthetic audio and a stub recognizer cover the recording flow. Microphone
quality, speech recognition accuracy, hardware scanout and authenticated
cloud services require separate checks.
