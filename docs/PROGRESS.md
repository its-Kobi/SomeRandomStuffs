# SkyBive progress

## Finished
- Deliverables 1–2: six-crate workspace, release build configuration, native provider settings UI, OS credential-vault integration, connection checks for six provider families, and OpenAI-compatible chat request/response with image and function-tool payloads.
- Windows CI verified the release workspace build, strict Clippy, tests, and exe upload in run [50811071073](https://github.com/its-Kobi/SomeRandomStuffs/actions/runs/50811071073).
- Repository hygiene, initial build/run documentation, and Bloom SVG asset.

## Partial
- Anthropic and Gemini generation adapters, image payloads, tool-call mapping, and SSE text streaming have been added in the same unverified deliverable 3 change.
- The native task panel now has an animated Bloom badge, a prompt box, streamed response text, a visible Stop control, and a status/action list. Deliverable 3 is still unverified; its previous CI attempt failed during Build and the remote log archive was unreadable.
- Screen capture uses xcap's Windows desktop-capture backend through a 10 Hz bounded pump that coalesces changed frames; only the primary display is currently observed.
- Input execution remains recording-only through `StubInput`; actions do not operate the real computer. Screenshot crop, user-confirmation handling, platform DPI coordinate mapping, and UI Automation remain unimplemented.
- Settings UI is functional for provider/model/key selection; credential behavior has not been exercised interactively on a Windows desktop.

## Next
1. Verify deliverable 3 in CI; fix failures before marking it complete.
2. Add the animated overlay and real platform-backed input.
3. Add speech, safety controls, packaging, and finish provider routing/action batching.
