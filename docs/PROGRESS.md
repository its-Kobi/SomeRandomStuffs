# SkyBive progress

## Finished
- Deliverables 1–2: six-crate workspace, release build configuration, native provider settings UI, OS credential-vault integration, connection checks for six provider families, and OpenAI-compatible chat request/response with image and function-tool payloads.
- Deliverable 3: continuous bounded screen capture pump, sampled frame diffing, JPEG downscale, prompt-driven observe-decide-act loop, normalized action schema/validation, OpenAI-compatible + Anthropic + Gemini vision/tool requests and SSE streams, recording-only input, and animated task panel with Stop.
- Deliverable 4: separate truly transparent, topmost, mouse-pass-through Bloom/status viewport. The root viewport requests an alpha-capable GL config and `App::clear_color` returns `[0, 0, 0, 0]`, while every main-window panel paints its own opaque background.
- Credential persistence fix (v0.1.3): `keyring` is now built with the `windows-native` feature, so API keys are stored in Windows Credential Manager instead of keyring's in-memory mock store (which silently discarded keys on exit and left the app reporting a missing Planner key on the next launch). Connection tests run against the key read back from the vault, and vault read/write failures now show their real error instead of being masked as an unconfigured key.
- Task start feedback (v0.1.2): the task tab now shows an always-visible status banner directly under the prompt and **Start task** button, places the required mouse/keyboard consent checkbox and per-action approval toggle right beside the run controls with a clear hint, shows gate errors inline (missing prompt, consent not granted, missing Planner key/model/URL), reorders Activity above Voice, and scrolls to the approval card as soon as a proposed action needs Approve/Deny.
- Settings persistence (v0.1.1): provider, model and base-URL edits are written to `settings.toml` automatically after a short debounce and flushed on tab/role switches, before tests/tasks/voice jobs, and on close. A new API key is saved to the OS vault when the field loses focus, on Enter, or via the explicit save button; the header shows auto-save status. The UI was rebuilt with a themed header, role tabs with key indicators, cards and a scrollable layout.
- Deliverable 5: native Windows `SendInput` backend with pointer movement, clicks, drags, bounded wheel scrolling, Unicode text, common shortcuts, task-scoped consent, per-monitor-v2 DPI awareness, exact-title window focus, and a small built-in-app launch allowlist.
- Screenshot crops: `screenshot_crop` is advertised as a tool, crops the current frame locally with normalized bounds clamping, and attaches the crop to the next provider request (OpenAI-compatible, Anthropic, and Gemini image payloads).
- Per-action confirmation: `AgentLoop` consults an `ActionApprover` before every non-`Done` action; the app's **Ask me to approve each action before it runs** toggle (on by default) shows Approve/Deny in the task panel, reports denials back to the planner, and stays cancellable with Stop.
- Voice: `skybive-audio` provides default-microphone capture (cpal), mono 16-bit PCM WAV encoding, and asynchronous WAV playback on Windows. The task panel can record and transcribe into the prompt with the Speech to text role and speak the final reply with the Text to speech role (OpenAI or custom OpenAI-compatible `/audio/transcriptions` and `/audio/speech`).
- Deliverable 9: release automation in `.github/workflows/release.yml` builds, lints and tests on `windows-latest`, packages `SkyBive-<tag>-windows-x64.zip` with the executable, docs, Bloom asset and MIT/Apache-2.0 license files, writes `SHA256SUMS.txt`, and publishes a GitHub Release for `v*` tags (or manual dispatch).

## Partial
- Capture currently observes only the primary display; multi-monitor capture and coordinate mapping beyond the primary monitor are not implemented.
- Voice uses OpenAI-compatible speech endpoints only and has no interruption hotkey or streaming speech; microphone and speaker behavior is compiled and unit-tested but not exercised interactively in CI.
- The Vision and Planner roles still share the planner's provider in the task loop; dedicated model routing is not wired.
- Settings credential storage and the floating overlay are covered by CI builds only; they have not been exercised interactively on a Windows desktop.
- `AskUser` remains unsupported and is not advertised to the model. Action-history persistence is not implemented.

## Next
1. Route planner and vision steps through separate profiles, and refine action batching.
2. Multi-monitor capture and per-monitor coordinate mapping.
3. Interruption hotkey, persisted action history, and optional installer/code signing.
4. UI Automation actions and broader app allowlists.
