# DeepSystem

A single, opt-in assistant for FinnOS. The default executable uses the native Rust SDK.
Open the search menu and choose an installed app or quick action. Type a
request and press Enter. The field slides to the bottom
and stays there as the conversation grows. Open Auto to pick a model or let
DeepSystem choose within the configured provider. Press Ctrl+K for writing
tools, workspace preview, personal instructions, models and speech settings.

Use the standard FinnOS window controls at the top right. Ctrl+E also
expands or restores the floating chat.
Use Ctrl+F in the wide view to search questions and replies. The sidebar
cards jump within this conversation. Expand and restore keep your draft.

Press Ctrl+D to start or finish a voice prompt. Review the transcript before
sending. The executable also accepts `--voice`. On the Rust desktop with
shortcut support, Ctrl+Shift+Space opens text and Ctrl+Alt+Space opens voice.

From the repository root, run `cargo test --locked` and `cargo build --locked --release`.
The FinnOS Wayland executable is `target/release/finn-deepsystem`. No model weights
ship here. No server starts until a request requires it. To test offline without
a model, try `24*7`. For a managed model, install `llama-server` and enter an
absolute GGUF path in Models. You can also configure a compatible HTTP loopback
or HTTPS chat completions service. API keys last for this process only.

See [the user and developer guide](docs/deepsystem.md) and
[the desktop event protocol](docs/desktop-events.md).

The component exporter snapshots the Calculator expression parser, Wayland
presenter and shared paths from the integration checkout. The SDK dependencies
use an exact Git revision. The separate GTK preview is outside this workspace.
