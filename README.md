# SkyBive

SkyBive is an open-source, bring-your-own-keys desktop assistant workspace, built Rust-first with Windows as the first target. The workspace establishes application/platform crate boundaries, and includes a native settings UI with provider configuration, secure credentials and a connection test.

## Build and run

Install a current stable Rust toolchain, then from this repository root:

```sh
cargo run --release -p skybive-app
```

Build all workspace crates with `cargo build --release`; run static checks with `cargo clippy --workspace --all-targets -- -D warnings`.

## Provider setup

In the app's Settings, choose a provider, provide the model and API key, then use **Test connection**. API keys are written only to the operating system credential vault (via `keyring`); settings on disk contain provider/model metadata only. The current connection probe uses each provider's low-cost models endpoint (or a minimal authenticated model request where model listing is not supported).

## Current scope

Provider settings and connection testing are functional. The task panel now contains a prompt-driven screen observe/plan/act loop with Windows DXGI-backed capture, sampled frame diffing, JPEG downscaling, and a recording-only input backend; this deliverable is pending its required CI verification. OpenAI-compatible, Anthropic, and Gemini adapters support image-bearing requests, tool calls, and streaming. Real computer input, overlay, voice, and confirmation controls remain planned; see [docs/PROGRESS.md](docs/PROGRESS.md). Platform interfaces remain behind traits so non-Windows backends can be added later.
