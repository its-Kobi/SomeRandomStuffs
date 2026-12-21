# SkyBive progress

## Finished
- Deliverables 1–2: six-crate workspace, release build configuration, native provider settings UI, OS credential-vault integration, connection checks for six provider families, and OpenAI-compatible chat request/response with image and function-tool payloads.
- Deliverable 3: continuous bounded screen capture pump, sampled frame diffing, JPEG downscale, prompt-driven observe-decide-act loop, normalized action schema/validation, OpenAI-compatible + Anthropic + Gemini vision/tool requests and SSE streams, recording-only input, and animated task panel with Stop.
- Windows CI verified Release build, strict Clippy, workspace tests, and exe upload in run [50818240238](https://github.com/its-Kobi/SomeRandomStuffs/actions/runs/50818240238).
- Repository hygiene, initial build/run documentation, and Bloom SVG asset.

## Partial
- Capture currently observes only the primary display. A native Windows `SendInput` backend maps normalized coordinates to the primary monitor and supports pointer movement, clicks, drags, scrolling, Unicode text and common shortcuts. It is opt-in per session; the first CI attempt exposed and fixed a native symbol-link issue, and the follow-up passed build, Clippy and tests in run [50822104426](https://github.com/its-Kobi/SomeRandomStuffs/actions/runs/50822104426). Tool availability, bounded scrolling, cancellable waits, and DPI-aware mapping passed build, strict Clippy, and tests in run [50824990885](https://github.com/its-Kobi/SomeRandomStuffs/actions/runs/50824990885). The provider URL routing correction passed CI in run [50827072983](https://github.com/its-Kobi/SomeRandomStuffs/actions/runs/50827072983). The exact-title focus and whitelisted app-launch additions are pending verification. Consent is now task-scoped and resets at task end; the UI avoids echoing typed text into its action history. Windows startup now requests per-monitor-v2 DPI awareness so capture and input operate in physical-pixel space. Focusing a visible window by exact title and launching a small whitelist of Windows built-in apps are now supported. Screenshot crops, per-action approval, and UI Automation are not implemented. Unsupported actions fail explicitly.
- The separate transparent, always-on-top, mouse-pass-through Bloom/status viewport passes Windows CI in run [50820701649](https://github.com/its-Kobi/SomeRandomStuffs/actions/runs/50820701649). Hands-on desktop behavior is untested, and the custom cursor is not yet linked to model targets. Voice, interruption hotkey, action-history persistence, and safety confirmations are pending.
- Settings UI is functional for provider/model/key selection; credential behavior has not been exercised interactively on a Windows desktop.

## Next
1. Deliverable 4: separate transparent topmost overlay with the Bloom, cursor, label and status pill.
2. Deliverable 5: real Windows input backend and multi-monitor coordinate mapping.
3. Deliverables 6–9: voice, model routing/action batching, safety, and packaging.
