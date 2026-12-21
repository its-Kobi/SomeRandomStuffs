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

Provider settings and connection testing are functional. The prompt-driven task panel uses Windows DXGI-backed continuous capture, sampled frame diffing, JPEG downscaling, streaming vision providers, and an opt-in native Windows input backend for mouse, keyboard and text events. The task loop and opt-in native Windows mouse/keyboard backend passed Release build, Clippy and tests in [CI run 50824990885](https://github.com/its-Kobi/SomeRandomStuffs/actions/runs/50824990885). The separate transparent, topmost, click-through Bloom/status viewport passed Windows CI in [run 50820701649](https://github.com/its-Kobi/SomeRandomStuffs/actions/runs/50820701649); manual desktop behavior remains untested. Real input is opt-in per task and resets on completion, but actions are not individually confirmed. Exact-title window focus and a small built-in-app launch allowlist are available; voice, per-action confirmation, screenshot crops, and packaging remain incomplete. See [docs/PROGRESS.md](docs/PROGRESS.md). Platform interfaces remain behind traits so non-Windows backends can be added later.
