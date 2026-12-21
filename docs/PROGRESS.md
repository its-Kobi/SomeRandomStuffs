# SkyBive progress

## Finished
- Deliverables 1–2: six-crate workspace, release build configuration, native provider settings UI, OS credential-vault integration, connection checks for six provider families, and OpenAI-compatible chat request/response with image and function-tool payloads.
- Windows CI verified the release workspace build, strict Clippy, tests, and exe upload in run [50811071073](https://github.com/its-Kobi/SomeRandomStuffs/actions/runs/50811071073).
- Repository hygiene, initial build/run documentation, and Bloom SVG asset.

## Partial
- Provider connection checks cover all configured built-ins. Completion currently speaks OpenAI-compatible chat; Anthropic/Gemini generation adapters, streaming, and tool execution are not yet wired into an agent loop.
- Settings UI is functional for provider/model/key selection; credential behavior has not been exercised interactively on a Windows desktop.

## Next
1. Deliverable 3: screen capture/frame diff, downscale/encoding, and the observe-decide-act text loop.
2. Add the animated overlay and platform-backed input.
3. Add speech, streaming/action batching, then safety controls and packaging.
