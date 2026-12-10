# ADR 0001: Hybrid Focused Window Context for Post-Processing and Text Transform

- **Status:** Accepted
- **Date:** 2026-12-10
- **Platform Scope:** macOS first (with cross-platform stubs so Windows/Linux builds remain intact)

## Context

Handy users dictate and issue voice transform commands while focused on emails, chats, documents, terminals, and IDEs. Without context from the active window, LLM post-processing and Text Transform lack visibility into:

1. Proper nouns, technical identifiers, and phrasing near the cursor (dictation cleanup & continuity).
2. What is visible in the focused window when referencing on-screen items, replies, charts, or UI elements (similar to Gemini's "Share Window" context).

## Domain Terms

- **`WindowContextMode`**: User-configurable capture depth (`off`, `accessibility`, `ocr`, `vision`), defaulting to `off`.
- **`WindowContextSnapshot`**: Lightweight focus snapshot captured synchronously at shortcut press (`AppInfo`, `pid`, `CGWindowID`, and privacy decision).
- **`WindowContext`**: Captured context combining Tier 1 Accessibility fields (`window_title`, `document`, `surrounding_text`, bounded `ax_text`) and optional Tier 2 visual outputs (`ocr_text`, `WindowVisualContext` JPEG).

## Decisions

1. **Two-tier hybrid architecture (`WindowContextMode`):**
   - **Tier 1 (`accessibility`)**: Reads window title (`AXTitle`), document/URL (`AXDocument`), UTF-16-safe text around the cursor (`AXValue` + `AXSelectedTextRange`), and a budgeted breadth-first walk of visible AX elements (`80ms` / `300` nodes / `12` depth / `3000` chars) using the Accessibility permission Handy already requires.
   - **Tier 2 (`ocr` / `vision`)**: Uses a Swift bridge (`ScreenCaptureKit` `SCScreenshotManager.captureImage` + `Vision` `VNRecognizeTextRequest`) targeting only the focused window (`CGWindowID`), scaled to max `1280px` JPEG (75% quality). `CGPreflightScreenCaptureAccess()` is checked before invoking ScreenCaptureKit so dictation never triggers unexpected macOS TCC dialogs; when Screen Recording permission is absent, capture degrades cleanly to Tier 1.

2. **Asynchronous capture during speech (`PendingWindowContext`):**
   - `snapshot_focused_window` runs synchronously at `TranscribeAction::start` (before anything steals focus or triggers clipboard fallback).
   - AX traversal, ScreenCaptureKit screenshot, JPEG encoding, and Vision OCR run on a blocking worker thread concurrently while the user speaks, and are awaited after ASR finishes.

3. **Shared settings across Post-Processing and Text Transform:**
   - Settings (`window_context_mode`, `window_context_for_post_process`, `window_context_for_transform`, `window_context_excluded_apps`) live in `AppSettings` and are exposed via a shared `WindowContextSettings` panel in both settings tabs.
   - Prompts can embed `${window_title}`, `${surrounding_text}`, or `${window_context}` explicitly, or rely on automatic `<window_context>` attachment paired with an injection-resistant system guardrail.

4. **Multimodal LLM support and automatic Vision-to-OCR fallback:**
   - `llm_client` attaches JPEG screenshots in OpenAI Chat Completions (`image_url`) and Anthropic Messages (`image` base64 source) formats when `WindowContextMode::Vision` is active.
   - If the active provider is Apple Intelligence or a provider/model rejects images with HTTP `400`/`422`, Handy remembers the rejection per `(base_url, model)` for the session, extracts text from the captured JPEG via local Vision OCR, and retries text-only.

5. **Privacy and safety guardrails:**
   - Capture is skipped immediately when macOS Secure Input is active (`secure_input::is_enabled_now()`), when focus is inside `AXSecureTextField`, when Handy itself is frontmost, or when the frontmost app matches `window_context_excluded_apps` (seeded with common password managers).
   - Window context and screenshots are kept in memory only for the active LLM call and are never written to the transcription history database.

## Consequences

- Requires macOS 14.0+ for `SCScreenshotManager.captureImage` (weak-linked `ScreenCaptureKit`; compiled via Xcode/Swift bridge alongside the existing Apple Intelligence bridge).
- Users must grant Screen Recording permission in macOS System Settings only if they opt into `ocr` or `vision` modes; `accessibility` works with existing permissions.
- Future Windows/Linux support can implement `snapshot_focused_window` and `capture_window_context_from_snapshot` in `src-tauri/src/context.rs` without changing prompt, LLM, or UI contracts.
