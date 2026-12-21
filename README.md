# SkyBive

SkyBive is an open-source, bring-your-own-keys desktop assistant workspace, built Rust-first with Windows as the first target. It captures your screen, asks a vision-capable model what to do next, and can drive the mouse and keyboard — only with your per-task consent and, by default, per-action approval.

## Download

Prebuilt Windows x64 archives are attached to [GitHub Releases](https://github.com/its-Kobi/SomeRandomStuffs/releases/latest). Releases are built, linted, tested and packaged by GitHub Actions on `windows-latest`; unzip `SkyBive-<tag>-windows-x64.zip`, verify it against `SHA256SUMS.txt`, and run `skybive-app.exe`.

## Build and run

Install a current stable Rust toolchain, then from this repository root:

```sh
cargo run --release -p skybive-app
```

Build all workspace crates with `cargo build --release`; run static checks with `cargo clippy --workspace --all-targets -- -D warnings`, and tests with `cargo test --workspace`.

## Provider setup

In the app's **Provider settings**, choose a provider for each model role, provide the model and API key, then use **Test connection**. Provider, model and base-URL changes save automatically to `settings.toml` after a short pause (and are flushed on tab/role switches, before tests, and on exit), and a new API key is saved to the OS vault when you leave the key field, press Enter, or click **Save key**. API keys are written only to the Windows Credential Manager (via `keyring` with the `windows-native` backend); settings on disk contain provider/model metadata only. **Test connection** checks the key read back from the vault, so a successful test means the key is persisted. The current connection probe uses each provider's low-cost models endpoint (or a minimal authenticated model request where model listing is not supported).

Roles:

- **Planner** — plans and executes desktop tasks through tool calls (use a vision-capable model).
- **Vision** — reserved for future model routing.
- **Speech to text** — transcribes microphone recordings through an OpenAI-compatible `/audio/transcriptions` endpoint.
- **Text to speech** — speaks final replies aloud when enabled, through an OpenAI-compatible `/audio/speech` endpoint.

## Current scope

- Settings and connection tests for six provider families (OpenAI, Anthropic, Google Gemini, OpenRouter, DeepSeek, custom OpenAI-compatible), with keys stored in the OS credential vault.
- Prompt-driven task panel: Windows screen capture pump, sampled frame diffing, JPEG downscaling, streaming OpenAI-compatible/Anthropic/Gemini vision and tool requests, and an observe-plan-act loop with Stop.
- Opt-in native Windows input: pointer move/click/drag/scroll, Unicode text, shortcuts, exact-title window focus, and a small built-in-app launch allowlist. Consent is per task and resets when the task ends.
- Per-action confirmation: enabled by default. Every proposed action is shown in the task panel and waits for **Approve** or **Deny**; denied actions are reported back to the planner without touching the desktop.
- Screenshot crops: the planner can call `screenshot_crop` with a normalized rectangle; the crop is captured locally and attached to the next observation instead of being sent to the input backend.
- Voice: record from the default microphone, transcribe into the prompt with the Speech to text role, and optionally have the final reply spoken through the Text to speech role. Requires a configured key for the matching role.
- Separate transparent, topmost, click-through Bloom/status viewport.
- CI and release automation: `.github/workflows/ci.yml` builds, lints and tests every push; `.github/workflows/release.yml` publishes tagged Windows releases containing the executable, docs, licenses and SHA-256 checksums.

Hands-on desktop behavior (real microphone and speakers, overlay transparency, live provider keys) is not exercised by CI. Unsupported actions (for example `AskUser`) fail explicitly. See [docs/PROGRESS.md](docs/PROGRESS.md). Platform interfaces remain behind traits so non-Windows backends can be added later.

## License

Licensed under either of Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE)) or the MIT license ([LICENSE-MIT](LICENSE-MIT)) at your option.
