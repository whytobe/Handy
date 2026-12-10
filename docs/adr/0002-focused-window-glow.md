# ADR 0002: Animated Focused Window Glow During Dictation and Processing

- **Status:** Accepted
- **Date:** 2026-12-10
- **Platform Scope:** macOS first (with cross-platform no-op stubs so Windows/Linux builds remain intact)

## Context

When Handy is triggered via a global shortcut, users want clear visual feedback showing both that Handy is actively listening/processing and _which_ desktop window is the target (for Focused Window Context capture and paste output), similar to Apple Intelligence or Gemini's active window indicator.

## Domain Terms

- **`WindowGlowMode`**: User-configurable activation policy (`always`, `window_context_only`, `off`), defaulting to `always`.
- **`WindowGlowPanel`**: A native macOS non-activating overlay `NSPanel` that renders an animated multi-color perimeter glow around the focused window without stealing focus, intercepting clicks, or appearing in ScreenCaptureKit captures.

## Decisions

1. **Trigger policy (`WindowGlowMode`):**
   - `always` (default): Show the glow around the focused window whenever Handy is dictating, running Speech-to-Text/post-processing, or executing an instant selection transform.
   - `window_context_only`: Show the glow only when Focused Window Context is enabled for the active flow (post-processing or transform with `window_context_mode != off` and the corresponding toggle enabled).
   - `off`: Disable the glow completely; switching to `off` immediately hides any active glow.

2. **Native macOS `NSPanel` + Core Animation rendering:**
   - Implemented in `src-tauri/swift/window_glow.swift` (`window_glow_bridge.h`) and compiled as a static Swift library (`libwindow_glow.a`) in `src-tauri/build.rs`.
   - Uses a transparent, borderless, non-activating `NSPanel` with `ignoresMouseEvents = true`, `canBecomeKey = false`, `canBecomeMain = false`, `level = .floating` (below Handy's `PanelLevel::Status` recording pill), and `collectionBehavior = [.canJoinAllSpaces, .fullScreenAuxiliary, .stationary, .ignoresCycle]`.
   - Sets `sharingType = .none` so macOS window capture (`SCScreenshotManager.captureImage`) and screen sharing exclude the glow overlay automatically.

3. **Layered conic gradient, audio reactivity, and state transitions:**
   - Renders three stacked rotating `CAGradientLayer` (`.conic`) rings masked to a rounded-rectangle perimeter stroke (`CAShapeLayer`) around the target window bounds: an outer diffused halo (`CIGaussianBlur`), a mid-width glow, and a crisp inner edge.
   - While recording, microphone levels passed from `overlay::emit_levels` flow through a lock-protected `AudioLevelStore` into the main-thread 30 Hz display/tracking timer to modulate ring thickness and glow opacity.
   - When speech stops (`TranscribeAction::stop`) or during an instant selection transform, `window_glow_set_processing(true)` accelerates the conic rotation and shifts to a smooth pulsing opacity while ASR/LLM runs.
   - When the flow finishes, is cancelled (`utils::cancel_current_operation`), or raises an error (`overlay::show_overlay_notice`), `window_glow::hide()` fades the panel out cleanly.

4. **Focused window tracking:**
   - Target PID and optional `CGWindowID` are snapshotted via `context::snapshot_focused_window_target()` at flow start, independent of Window Context privacy/exclusion rules so `WindowGlowMode::Always` works even in excluded apps or when Window Context is off.
   - Tracks window bounds via `CGWindowListCopyWindowInfo` (converting Quartz top-left coordinates to Cocoa bottom-left coordinates) and detects fullscreen apps or fallback screen borders when window bounds are unavailable.

5. **Settings placement:**
   - Configured via `AppSettings.window_glow_mode` (`change_window_glow_mode_setting` Tauri command) and exposed through a shared `WindowGlowSelector` component under both Advanced Overlay settings and Window Context settings (macOS only).

## Consequences

- Requires no new Cargo or npm dependencies and incurs zero Screen Recording TCC prompts (window bounds use `CGWindowListCopyWindowInfo`, and `sharingType = .none` keeps ScreenCaptureKit captures clean).
- Works even when the Handy floating pill overlay is hidden (`overlay_position = "none"`), because audio level updates feed `window_glow::update_audio_level` before the overlay visibility check.
- Future Windows/Linux implementations can replace the no-op stubs in `src-tauri/src/window_glow.rs` without changing action lifecycles or settings contracts.
