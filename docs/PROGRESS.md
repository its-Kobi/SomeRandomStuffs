# SkyBive progress

## Finished
- Workspace skeleton with the six requested crates and a runnable application entry point.
- Repository hygiene, initial build/run documentation, and Bloom SVG asset.
- Provider abstraction, provider configuration UI, OS credential-vault integration, and connection testing.

## Partial
- Provider connection checks are implemented; model streaming, vision and tool-call execution are not yet wired into an agent loop.
- Settings UI is functional for provider/model/key selection; credential handling has not yet been exercised on Windows in this environment.

## Next
1. Capture/display frames and build the observe-decide-act loop.
2. Add the animated overlay and platform-backed input.
3. Add speech, streaming/action batching, then safety controls and packaging.
