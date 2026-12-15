use crate::settings::WindowContextMode;
use serde::{Deserialize, Serialize};
use specta::Type;
use tauri::AppHandle;

/// Metadata describing a desktop application for context-aware transforms.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, Type)]
pub struct AppInfo {
    pub name: String,
    pub bundle_id: String,
}

/// Captured visual screenshot of the currently focused window.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WindowVisualContext {
    pub jpeg_base64: String,
    pub mime_type: String,
    pub width: u32,
    pub height: u32,
}

/// Context captured from the user's currently focused desktop window.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WindowContext {
    pub app: Option<AppInfo>,
    pub window_title: Option<String>,
    /// Locally identified conversation title, separate from body and sidebar text.
    pub chat_header: Option<String>,
    pub header_source: String,
    pub document: Option<String>,
    pub surrounding_text: Option<String>,
    pub selected_text: Option<String>,
    pub reply_capture_truncated: bool,
    pub sidebar_filtered: bool,
    pub ax_text: Option<String>,
    pub ocr_text: Option<String>,
    pub screenshot: Option<WindowVisualContext>,
    /// Same-frame local image, never included in prompts unless explicitly promoted.
    pub pending_reply_image: Option<WindowVisualContext>,
    pub skipped_for_privacy: bool,
}

/// Fast, synchronous snapshot taken at shortcut press so background workers can
/// extract AX tree text, screenshots, or OCR while the user is speaking.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WindowContextSnapshot {
    pub app: Option<AppInfo>,
    pub pid: Option<i32>,
    pub window_id: Option<u32>,
    pub is_reply: bool,
    pub title: Option<String>,
    pub document: Option<String>,
    pub skipped_for_privacy: bool,
}

/// Options controlling how much context is captured from the focused window.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WindowContextCaptureOptions {
    pub mode: WindowContextMode,
    pub excluded_apps: Vec<String>,
    pub prefer_ocr_over_vision: bool,
    /// Permit retaining an extra JPEG alongside Smart Reply OCR.
    pub auto_reply_vision: bool,
}

impl WindowContext {
    /// Returns true if any window-specific text metadata or body text was captured.
    pub fn has_text_details(&self) -> bool {
        self.window_title.is_some()
            || self.document.is_some()
            || self.surrounding_text.is_some()
            || self.selected_text.is_some()
            || self.ax_text.is_some()
            || self.ocr_text.is_some()
    }

    /// Returns true if usable text or visual context is present and privacy checks passed.
    pub fn has_context(&self) -> bool {
        !self.skipped_for_privacy
            && (self.has_text_details()
                || self.screenshot.is_some()
                || self.pending_reply_image.is_some())
    }

    /// Formats non-empty text context fields for injection into an LLM prompt.
    pub fn format_for_prompt(&self) -> Option<String> {
        if self.skipped_for_privacy {
            return None;
        }
        if !self.has_text_details() && self.screenshot.is_none() {
            return None;
        }

        let mut parts: Vec<String> = Vec::new();

        if let Some(app) = &self.app {
            let name = app.name.trim();
            let bundle = app.bundle_id.trim();
            if !name.is_empty() {
                if !bundle.is_empty() && bundle != name {
                    parts.push(format!("Application: {name} ({bundle})"));
                } else {
                    parts.push(format!("Application: {name}"));
                }
            } else if !bundle.is_empty() {
                parts.push(format!("Application: {bundle}"));
            }
        }

        if let Some(title) = self.window_title.as_deref().map(str::trim) {
            if !title.is_empty() {
                parts.push(format!("Window title: {title}"));
            }
        }

        if let Some(doc) = self.document.as_deref().map(str::trim) {
            if !doc.is_empty() {
                parts.push(format!("Document / URL: {doc}"));
            }
        }

        if let Some(surrounding) = self.surrounding_text.as_deref().map(str::trim) {
            if !surrounding.is_empty() {
                parts.push(format!("Text around cursor:\n{surrounding}"));
            }
        }

        let ax_trimmed = self
            .ax_text
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let ocr_trimmed = self
            .ocr_text
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty());

        match (ax_trimmed, ocr_trimmed) {
            (Some(ax), Some(ocr)) if ax == ocr => {
                parts.push(format!(
                    "Visible window text:\n{}",
                    truncate_chars(ax, 4000)
                ));
            }
            (Some(ax), Some(ocr)) => {
                parts.push(format!(
                    "Visible window text (Accessibility):\n{}",
                    truncate_chars(ax, 2500)
                ));
                parts.push(format!(
                    "Visible window text (OCR):\n{}",
                    truncate_chars(ocr, 2500)
                ));
            }
            (Some(ax), None) => {
                parts.push(format!(
                    "Visible window text:\n{}",
                    truncate_chars(ax, 4000)
                ));
            }
            (None, Some(ocr)) => {
                parts.push(format!(
                    "Visible window text (OCR):\n{}",
                    truncate_chars(ocr, 4000)
                ));
            }
            (None, None) => {}
        }

        if parts.is_empty() {
            None
        } else {
            Some(parts.join("\n\n"))
        }
    }
}

// Chat windows put the newest messages at the bottom. Bound text in Unicode
// scalars like the regular formatter, but retain the tail before every cutoff.
fn recent_text(text: &str, limit: usize, truncated: &mut bool) -> String {
    match text.char_indices().rev().nth(limit) {
        Some((idx, ch)) => {
            *truncated = true;
            format!("…{}", &text[idx + ch.len_utf8()..])
        }
        None => text.to_owned(),
    }
}

fn reply_parts(window: &WindowContext) -> (Option<String>, bool) {
    if window.skipped_for_privacy {
        return (None, false);
    }
    let mut truncated = window.reply_capture_truncated;
    let mut parts = Vec::new();
    let mut add = |label: &str, body: Option<&str>, limit| {
        if let Some(text) = body.map(str::trim).filter(|s| !s.is_empty()) {
            parts.push(format!(
                "{label}:\n{}",
                recent_text(text, limit, &mut truncated)
            ));
        }
    };
    add(
        "Application",
        window.app.as_ref().map(|a| a.name.as_str()),
        120,
    );
    add("Window title", window.window_title.as_deref(), 300);
    // Do not reintroduce sidebar text via the unstructured AX tree when
    // geometry has allowed us to isolate the conversation in local OCR.
    let ocr = window
        .ocr_text
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let ax = window.ax_text.as_deref().map(str::trim);
    if !window.sidebar_filtered && ax != ocr {
        add(
            "Visible window text (Accessibility)",
            ax,
            if ocr.is_some() { 1800 } else { 4000 },
        );
    }
    add("Visible conversation (OCR)", ocr, 4000);
    add(
        "Selected message to reply to (priority)",
        window.selected_text.as_deref(),
        2000,
    );
    ((!parts.is_empty()).then(|| parts.join("\n\n")), truncated)
}

/// Exact text supplied as window context for a Smart Reply request.
pub fn format_reply_context(window: &WindowContext) -> Option<String> {
    reply_parts(window).0
}

/// Whether a capture or prompt budget omitted part of the window text.
pub fn reply_truncated(window: &WindowContext) -> bool {
    reply_parts(window).1
}

// In reply mode the Swift bridge returns bounded, geometrically filtered
// observations as JSON so truncation and sidebar removal remain explicit.
#[cfg(any(target_os = "macos", test))]
#[derive(Deserialize)]
struct ReplyOcr {
    chat_header: Option<String>,
    text: String,
    sidebar_filtered: bool,
    truncated: bool,
}

#[cfg(any(target_os = "macos", test))]
fn reply_ocr(raw: &str) -> Option<ReplyOcr> {
    serde_json::from_str::<ReplyOcr>(raw)
        .ok()
        .filter(|ocr| !ocr.text.trim().is_empty())
}

/// Captured desktop context at the moment a transform shortcut is triggered.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TransformContext {
    pub app: Option<AppInfo>,
    pub selected_text: Option<String>,
    pub pid: Option<i32>,
    pub window: Option<WindowContext>,
}

/// Returns true if `app` matches any non-empty exclusion rule (case-insensitive
/// exact or substring match against bundle identifier or app name).
pub fn is_app_excluded(excluded: &[String], app: Option<&AppInfo>) -> bool {
    let Some(app) = app else {
        return false;
    };
    let bundle_lower = app.bundle_id.trim().to_lowercase();
    let name_lower = app.name.trim().to_lowercase();
    if bundle_lower.is_empty() && name_lower.is_empty() {
        return false;
    }

    excluded.iter().any(|entry| {
        let needle = entry.trim().to_lowercase();
        !needle.is_empty()
            && ((!bundle_lower.is_empty()
                && (bundle_lower == needle || bundle_lower.contains(&needle)))
                || (!name_lower.is_empty()
                    && (name_lower == needle || name_lower.contains(&needle))))
    })
}

fn truncate_chars(text: &str, max_chars: usize) -> String {
    if max_chars == 0 {
        return String::new();
    }
    let mut chars = text.chars();
    let collected: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        format!("{collected}…")
    } else {
        collected
    }
}

fn utf16_offset_to_byte_index(text: &str, utf16_offset: usize) -> usize {
    let mut current_utf16 = 0usize;
    for (byte_idx, ch) in text.char_indices() {
        if current_utf16 >= utf16_offset {
            return byte_idx;
        }
        current_utf16 += ch.len_utf16();
    }
    text.len()
}

/// Extracts bounded text before and after a UTF-16 `CFRange` cursor/selection.
pub fn extract_surrounding_text(
    full_text: &str,
    utf16_loc: usize,
    utf16_len: usize,
    max_before_chars: usize,
    max_after_chars: usize,
) -> Option<String> {
    if full_text.trim().is_empty() {
        return None;
    }

    let start_byte = utf16_offset_to_byte_index(full_text, utf16_loc);
    let end_byte = utf16_offset_to_byte_index(full_text, utf16_loc.saturating_add(utf16_len));
    let (start_byte, end_byte) = if start_byte <= end_byte {
        (start_byte, end_byte)
    } else {
        (end_byte, start_byte)
    };

    let before_slice = &full_text[..start_byte];
    let selected_slice = &full_text[start_byte..end_byte];
    let after_slice = &full_text[end_byte..];

    let before_start_byte = before_slice
        .char_indices()
        .rev()
        .nth(max_before_chars.saturating_sub(1))
        .map(|(idx, _)| idx)
        .unwrap_or(0);
    let before = if max_before_chars == 0 {
        ""
    } else {
        &before_slice[before_start_byte..]
    };

    let after_end_byte = after_slice
        .char_indices()
        .nth(max_after_chars)
        .map(|(idx, _)| idx)
        .unwrap_or(after_slice.len());
    let after = if max_after_chars == 0 {
        ""
    } else {
        &after_slice[..after_end_byte]
    };

    let has_after = !after.trim().is_empty();
    let combined = if has_after {
        format!("{before}{selected_slice}<cursor/>{after}")
    } else {
        format!("{before}{selected_slice}")
    };

    if combined.trim().is_empty() {
        None
    } else {
        Some(combined)
    }
}

/// Returns metadata and PID for the currently active foreground application.
pub fn get_frontmost_app() -> Option<(AppInfo, i32)> {
    #[cfg(target_os = "macos")]
    {
        macos::get_frontmost_app()
    }
    #[cfg(not(target_os = "macos"))]
    {
        None
    }
}

/// Lists user-facing running applications (regular activation policy),
/// excluding Handy itself, deduplicated by bundle identifier and sorted by name.
pub fn list_running_applications() -> Vec<AppInfo> {
    #[cfg(target_os = "macos")]
    {
        macos::list_running_applications()
    }
    #[cfg(not(target_os = "macos"))]
    {
        Vec::new()
    }
}

/// Checks whether Screen Recording permission is currently granted (macOS only).
pub fn check_screen_recording_permission() -> bool {
    #[cfg(target_os = "macos")]
    {
        macos::check_screen_recording_permission()
    }
    #[cfg(not(target_os = "macos"))]
    {
        false
    }
}

/// Requests macOS Screen Recording permission (shows system prompt if undecided).
pub fn request_screen_recording_permission() -> bool {
    #[cfg(target_os = "macos")]
    {
        macos::request_screen_recording_permission()
    }
    #[cfg(not(target_os = "macos"))]
    {
        false
    }
}

/// Opens macOS System Settings directly at Privacy & Security > Screen Recording.
pub fn open_screen_recording_privacy_settings() -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("open")
            .arg("x-apple.systempreferences:com.apple.preference.security?Privacy_ScreenCapture")
            .spawn()
            .map_err(|e| format!("Failed to open macOS Screen Recording settings: {e}"))?;
        Ok(())
    }
    #[cfg(not(target_os = "macos"))]
    {
        Err("Screen Recording settings are only supported on macOS".to_string())
    }
}

/// Captures lightweight focus metadata synchronously at shortcut press.
pub fn snapshot_focused_window(excluded_apps: &[String]) -> WindowContextSnapshot {
    #[cfg(target_os = "macos")]
    {
        macos::snapshot_focused_window(excluded_apps, false)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = excluded_apps;
        WindowContextSnapshot::default()
    }
}

/// Include navigation metadata for replies so a tab or conversation switch
/// can invalidate a pending paste even when the native window ID stays fixed.
pub(crate) fn snapshot_reply_target(excluded_apps: &[String]) -> WindowContextSnapshot {
    #[cfg(target_os = "macos")]
    {
        macos::snapshot_focused_window(excluded_apps, true)
    }
    #[cfg(not(target_os = "macos"))]
    {
        snapshot_focused_window(excluded_apps)
    }
}

/// Captures only the frontmost application's PID and focused window ID without
/// walking AX text or running privacy exclusions (used for visual window glow).
pub fn snapshot_focused_window_target() -> Option<(i32, Option<u32>)> {
    #[cfg(target_os = "macos")]
    {
        macos::snapshot_focused_window_target()
    }
    #[cfg(not(target_os = "macos"))]
    {
        None
    }
}

/// Captures full Tier 1 (Accessibility) and optional Tier 2 (OCR / Screenshot)
/// window context from a previously taken snapshot.
pub fn capture_window_context_from_snapshot(
    snapshot: WindowContextSnapshot,
    options: &WindowContextCaptureOptions,
) -> WindowContext {
    #[cfg(target_os = "macos")]
    {
        macos::capture_window_context_from_snapshot(snapshot, options)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = options;
        WindowContext {
            app: snapshot.app,
            skipped_for_privacy: snapshot.skipped_for_privacy,
            ..Default::default()
        }
    }
}

/// Runs local Vision OCR on a base64-encoded JPEG (used as fallback when a
/// Vision LLM rejects image attachments).
pub fn ocr_jpeg_base64(jpeg_base64: &str) -> Option<String> {
    #[cfg(target_os = "macos")]
    {
        macos::ocr_jpeg_base64(jpeg_base64, false)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = jpeg_base64;
        None
    }
}

/// Recover recent conversation text after an image is rejected by a model.
pub fn ocr_reply_jpeg_base64(jpeg_base64: &str) -> Option<String> {
    #[cfg(target_os = "macos")]
    {
        macos::ocr_jpeg_base64(jpeg_base64, true)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = jpeg_base64;
        None
    }
}

/// Captures the foreground app and (when requested) currently selected text.
pub fn capture_transform_context(
    app: &AppHandle,
    capture_selection: bool,
    allow_clipboard_fallback: bool,
) -> TransformContext {
    let frontmost = get_frontmost_app();
    let (app_info, pid) = match frontmost {
        Some((info, pid)) => (Some(info), Some(pid)),
        None => (None, None),
    };

    if !capture_selection {
        return TransformContext {
            app: app_info,
            selected_text: None,
            pid,
            window: None,
        };
    }

    #[cfg(target_os = "macos")]
    let selected_text = macos::capture_selected_text(app, pid, allow_clipboard_fallback);

    #[cfg(not(target_os = "macos"))]
    let selected_text = {
        let _ = (app, allow_clipboard_fallback);
        log::debug!("Selected text capture is currently only supported on macOS");
        None
    };

    log::debug!(
        "Transform context captured: app={:?} ({:?}), selected_chars={:?}, pid={:?}",
        app_info.as_ref().map(|a| a.name.as_str()),
        app_info.as_ref().map(|a| a.bundle_id.as_str()),
        selected_text.as_ref().map(|s| s.chars().count()),
        pid
    );

    TransformContext {
        app: app_info,
        selected_text,
        pid,
        window: None,
    }
}

#[cfg(target_os = "macos")]
mod macos {
    use super::{
        extract_surrounding_text, is_app_excluded, truncate_chars, AppInfo, WindowContext,
        WindowContextCaptureOptions, WindowContextSnapshot, WindowVisualContext,
    };
    use crate::settings::WindowContextMode;
    use log::{debug, warn};
    use objc2::rc::autoreleasepool;
    use objc2_app_kit::{NSApplicationActivationPolicy, NSRunningApplication, NSWorkspace};
    use std::collections::{HashSet, VecDeque};
    use std::ffi::{c_void, CStr, CString};
    use std::os::raw::{c_char, c_int, c_uint};
    use std::time::{Duration, Instant};
    use tauri::AppHandle;

    type CFTypeRef = *const c_void;
    type AXUIElementRef = *const c_void;
    type AXError = i32;

    const K_AX_ERROR_SUCCESS: AXError = 0;
    const K_AX_VALUE_TYPE_CF_RANGE: u32 = 4;
    const K_CF_STRING_ENCODING_UTF8: u32 = 0x0800_0100;
    const AX_IPC_TIMEOUT_SECS: f32 = 0.05;
    const AX_WALK_BUDGET: Duration = Duration::from_millis(80);
    const AX_MAX_NODES: usize = 300;
    const AX_MAX_DEPTH: usize = 12;
    const AX_MAX_TEXT_CHARS: usize = 3000;
    const AX_MAX_NODE_TEXT_CHARS: usize = 1000;
    const SURROUNDING_BEFORE_CHARS: usize = 800;
    const SURROUNDING_AFTER_CHARS: usize = 400;
    const VISUAL_MAX_DIMENSION: i32 = 1280;
    const VISUAL_MAX_OCR_CHARS: i32 = 4000;

    #[repr(C)]
    #[derive(Clone, Copy, Debug, Default)]
    struct CFRange {
        location: isize,
        length: isize,
    }

    #[repr(C)]
    struct WindowVisualCaptureResult {
        success: c_int,
        permission_denied: c_int,
        jpeg_base64: *mut c_char,
        width: c_int,
        height: c_int,
        ocr_text: *mut c_char,
        error_message: *mut c_char,
    }

    extern "C" {
        fn window_context_has_screen_recording_permission() -> c_int;
        fn window_context_request_screen_recording_permission() -> c_int;
        fn window_context_capture_window_visual(
            pid: c_int,
            preferred_window_id: c_uint,
            include_jpeg: c_int,
            include_ocr: c_int,
            max_dimension: c_int,
            max_ocr_chars: c_int,
        ) -> *mut WindowVisualCaptureResult;
        fn window_context_ocr_jpeg_base64(
            jpeg_base64: *const c_char,
            max_ocr_chars: c_int,
        ) -> *mut WindowVisualCaptureResult;
        fn free_window_visual_capture_result(result: *mut WindowVisualCaptureResult);
    }

    struct VisualResultGuard(*mut WindowVisualCaptureResult);

    impl Drop for VisualResultGuard {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe { free_window_visual_capture_result(self.0) };
            }
        }
    }

    #[link(name = "ApplicationServices", kind = "framework")]
    extern "C" {
        fn AXIsProcessTrusted() -> u8;
        fn AXUIElementCreateSystemWide() -> AXUIElementRef;
        fn AXUIElementCreateApplication(pid: i32) -> AXUIElementRef;
        fn AXUIElementGetPid(element: AXUIElementRef, pid: *mut i32) -> AXError;
        fn AXUIElementSetMessagingTimeout(
            element: AXUIElementRef,
            timeout_in_seconds: f32,
        ) -> AXError;
        fn AXUIElementCopyAttributeValue(
            element: AXUIElementRef,
            attribute: CFTypeRef,
            value: *mut CFTypeRef,
        ) -> AXError;
        fn AXUIElementCopyParameterizedAttributeValue(
            element: AXUIElementRef,
            parameterized_attribute: CFTypeRef,
            parameter: CFTypeRef,
            result: *mut CFTypeRef,
        ) -> AXError;
        fn AXUIElementSetAttributeValue(
            element: AXUIElementRef,
            attribute: CFTypeRef,
            value: CFTypeRef,
        ) -> AXError;
        fn AXValueGetValue(value: CFTypeRef, value_type: u32, value_ptr: *mut c_void) -> u8;
    }

    #[link(name = "CoreFoundation", kind = "framework")]
    extern "C" {
        static kCFBooleanTrue: CFTypeRef;
        fn CFRetain(cf: CFTypeRef) -> CFTypeRef;
        fn CFRelease(cf: CFTypeRef);
        fn CFGetTypeID(cf: CFTypeRef) -> usize;
        fn CFStringGetTypeID() -> usize;
        fn CFArrayGetTypeID() -> usize;
        fn CFArrayGetCount(the_array: CFTypeRef) -> isize;
        fn CFArrayGetValueAtIndex(the_array: CFTypeRef, idx: isize) -> CFTypeRef;
        fn CFStringCreateWithCString(
            alloc: CFTypeRef,
            c_str: *const i8,
            encoding: u32,
        ) -> CFTypeRef;
        fn CFStringGetLength(the_string: CFTypeRef) -> isize;
        fn CFStringGetMaximumSizeForEncoding(length: isize, encoding: u32) -> isize;
        fn CFStringGetCStringPtr(the_string: CFTypeRef, encoding: u32) -> *const i8;
        fn CFStringGetCString(
            the_string: CFTypeRef,
            buffer: *mut u8,
            buffer_size: isize,
            encoding: u32,
        ) -> u8;
        fn CFStringCreateWithSubstring(
            alloc: CFTypeRef,
            str_ref: CFTypeRef,
            range: CFRange,
        ) -> CFTypeRef;
    }

    /// RAII wrapper for CoreFoundation / Accessibility retained references.
    struct CfGuard(CFTypeRef);

    impl CfGuard {
        fn is_null(&self) -> bool {
            self.0.is_null()
        }
    }

    impl Drop for CfGuard {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe { CFRelease(self.0) };
            }
        }
    }

    fn make_cf_string(s: &str) -> Option<CfGuard> {
        let c_str = CString::new(s).ok()?;
        let cf = unsafe {
            CFStringCreateWithCString(std::ptr::null(), c_str.as_ptr(), K_CF_STRING_ENCODING_UTF8)
        };
        if cf.is_null() {
            None
        } else {
            Some(CfGuard(cf))
        }
    }

    unsafe fn cf_string_to_rust(cf: CFTypeRef) -> Option<String> {
        if cf.is_null() || CFGetTypeID(cf) != CFStringGetTypeID() {
            return None;
        }
        let fast = CFStringGetCStringPtr(cf, K_CF_STRING_ENCODING_UTF8);
        if !fast.is_null() {
            return Some(CStr::from_ptr(fast).to_string_lossy().into_owned());
        }

        let len = CFStringGetLength(cf);
        let max_size = CFStringGetMaximumSizeForEncoding(len, K_CF_STRING_ENCODING_UTF8);
        if max_size < 0 {
            return None;
        }
        let buf_len = (max_size as usize).saturating_add(1);
        let mut buf = vec![0u8; buf_len];
        if CFStringGetCString(
            cf,
            buf.as_mut_ptr(),
            buf_len as isize,
            K_CF_STRING_ENCODING_UTF8,
        ) != 0
        {
            let nul_pos = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
            Some(String::from_utf8_lossy(&buf[..nul_pos]).into_owned())
        } else {
            None
        }
    }

    unsafe fn c_ptr_to_non_empty_string(ptr: *const c_char) -> Option<String> {
        if ptr.is_null() {
            return None;
        }
        let s = CStr::from_ptr(ptr).to_string_lossy().into_owned();
        if s.trim().is_empty() {
            None
        } else {
            Some(s)
        }
    }

    fn set_ax_timeout(element: AXUIElementRef) {
        if !element.is_null() {
            let _ = unsafe { AXUIElementSetMessagingTimeout(element, AX_IPC_TIMEOUT_SECS) };
        }
    }

    fn copy_ax_attribute(element: AXUIElementRef, attr_name: &str) -> Option<CfGuard> {
        let attr = make_cf_string(attr_name)?;
        let mut value: CFTypeRef = std::ptr::null();
        let err = unsafe { AXUIElementCopyAttributeValue(element, attr.0, &mut value) };
        if err == K_AX_ERROR_SUCCESS && !value.is_null() {
            Some(CfGuard(value))
        } else {
            None
        }
    }

    fn copy_ax_parameterized_attribute(
        element: AXUIElementRef,
        attr_name: &str,
        parameter: CFTypeRef,
    ) -> Option<CfGuard> {
        let attr = make_cf_string(attr_name)?;
        let mut value: CFTypeRef = std::ptr::null();
        let err = unsafe {
            AXUIElementCopyParameterizedAttributeValue(element, attr.0, parameter, &mut value)
        };
        if err == K_AX_ERROR_SUCCESS && !value.is_null() {
            Some(CfGuard(value))
        } else {
            None
        }
    }

    fn copy_ax_string(element: AXUIElementRef, attr_name: &str) -> Option<String> {
        let val = copy_ax_attribute(element, attr_name)?;
        unsafe { cf_string_to_rust(val.0) }
    }

    fn ax_window_id(window_el: AXUIElementRef) -> Option<u32> {
        if window_el.is_null() {
            return None;
        }
        type AxGetWindowFn = unsafe extern "C" fn(AXUIElementRef, *mut u32) -> AXError;
        let sym = unsafe { libc::dlsym(libc::RTLD_DEFAULT, c"_AXUIElementGetWindow".as_ptr()) };
        if sym.is_null() {
            return None;
        }
        let get_window: AxGetWindowFn = unsafe { std::mem::transmute(sym) };
        let mut win_id: u32 = 0;
        let err = unsafe { get_window(window_el, &mut win_id) };
        if err == K_AX_ERROR_SUCCESS && win_id != 0 {
            Some(win_id)
        } else {
            None
        }
    }

    fn is_secure_ax_element(element: AXUIElementRef) -> bool {
        let role = copy_ax_string(element, "AXRole").unwrap_or_default();
        if role == "AXSecureTextField" {
            return true;
        }
        let subrole = copy_ax_string(element, "AXSubrole").unwrap_or_default();
        subrole == "AXSecureTextField"
    }

    fn read_selected_text_marker_range(focused: AXUIElementRef) -> Option<String> {
        let marker_range = copy_ax_attribute(focused, "AXSelectedTextMarkerRange")?;
        let str_cf =
            copy_ax_parameterized_attribute(focused, "AXStringForTextMarkerRange", marker_range.0)?;
        let text = unsafe { cf_string_to_rust(str_cf.0) }?;
        if text.trim().is_empty() {
            None
        } else {
            Some(text)
        }
    }

    fn read_selected_text_from_element(focused: AXUIElementRef) -> Option<String> {
        if let Some(selected) = copy_ax_string(focused, "AXSelectedText") {
            if !selected.trim().is_empty() {
                return Some(selected);
            }
        }

        // Tier 1a2: WebKit, Safari, Chromium, and Electron text areas often expose
        // AXSelectedTextMarkerRange + AXStringForTextMarkerRange instead of AXSelectedText.
        if let Some(selected) = read_selected_text_marker_range(focused) {
            return Some(selected);
        }

        // Tier 1b: some native views expose AXSelectedTextRange + AXValue
        // without implementing AXSelectedText directly.
        let range_val = copy_ax_attribute(focused, "AXSelectedTextRange")?;
        let mut range = CFRange::default();
        let ok = unsafe {
            AXValueGetValue(
                range_val.0,
                K_AX_VALUE_TYPE_CF_RANGE,
                (&mut range as *mut CFRange).cast::<c_void>(),
            )
        };
        if ok == 0 || range.location < 0 || range.length <= 0 {
            return None;
        }

        let full_val = copy_ax_attribute(focused, "AXValue")?;
        unsafe {
            if CFGetTypeID(full_val.0) != CFStringGetTypeID() {
                return None;
            }
            let total_len = CFStringGetLength(full_val.0);
            let end = range.location.checked_add(range.length)?;
            if end > total_len {
                return None;
            }
            let substr = CfGuard(CFStringCreateWithSubstring(
                std::ptr::null(),
                full_val.0,
                range,
            ));
            if substr.is_null() {
                return None;
            }
            cf_string_to_rust(substr.0).filter(|s| !s.trim().is_empty())
        }
    }

    fn read_surrounding_text_from_element(focused: AXUIElementRef) -> Option<String> {
        if is_secure_ax_element(focused) {
            return None;
        }
        set_ax_timeout(focused);
        let full_text = copy_ax_string(focused, "AXValue")?;
        if full_text.trim().is_empty() {
            return None;
        }

        if let Some(range_val) = copy_ax_attribute(focused, "AXSelectedTextRange") {
            let mut range = CFRange::default();
            let ok = unsafe {
                AXValueGetValue(
                    range_val.0,
                    K_AX_VALUE_TYPE_CF_RANGE,
                    (&mut range as *mut CFRange).cast::<c_void>(),
                )
            };
            if ok != 0 && range.location >= 0 && range.length >= 0 {
                return extract_surrounding_text(
                    &full_text,
                    range.location as usize,
                    range.length as usize,
                    SURROUNDING_BEFORE_CHARS,
                    SURROUNDING_AFTER_CHARS,
                );
            }
        }

        let utf16_end = full_text.encode_utf16().count();
        extract_surrounding_text(&full_text, utf16_end, 0, SURROUNDING_BEFORE_CHARS, 0)
    }

    fn copy_ax_children(element: AXUIElementRef) -> Vec<CfGuard> {
        let attr_val = copy_ax_attribute(element, "AXVisibleChildren")
            .filter(|arr| unsafe {
                CFGetTypeID(arr.0) == CFArrayGetTypeID() && CFArrayGetCount(arr.0) > 0
            })
            .or_else(|| copy_ax_attribute(element, "AXChildren"));

        let Some(arr) = attr_val else {
            return Vec::new();
        };

        unsafe {
            if CFGetTypeID(arr.0) != CFArrayGetTypeID() {
                return Vec::new();
            }
            let count = CFArrayGetCount(arr.0);
            let mut out = Vec::with_capacity(count.clamp(0, 64) as usize);
            for i in 0..count {
                let raw = CFArrayGetValueAtIndex(arr.0, i);
                if !raw.is_null() {
                    // CFArrayGetValueAtIndex follows CoreFoundation's Get rule;
                    // retain before wrapping in CfGuard.
                    let retained = CFRetain(raw);
                    if !retained.is_null() {
                        out.push(CfGuard(retained));
                    }
                }
            }
            out
        }
    }

    fn extract_node_text(
        element: AXUIElementRef,
        reply: bool,
        truncated: &mut bool,
    ) -> Option<String> {
        for attr in ["AXValue", "AXTitle", "AXDescription"] {
            if let Some(raw) = copy_ax_string(element, attr) {
                let trimmed = raw.trim();
                if !trimmed.is_empty() {
                    return Some(if reply {
                        super::recent_text(trimmed, AX_MAX_NODE_TEXT_CHARS, truncated)
                    } else {
                        truncate_chars(trimmed, AX_MAX_NODE_TEXT_CHARS)
                    });
                }
            }
        }
        None
    }

    // AX positions use global screen points with a top-left origin.
    fn ax_position(element: AXUIElementRef) -> Option<[f64; 2]> {
        let value = copy_ax_attribute(element, "AXPosition")?;
        let mut point = [0.0_f64; 2];
        const K_AX_VALUE_TYPE_CG_POINT: u32 = 1;
        let ok = unsafe {
            AXValueGetValue(value.0, K_AX_VALUE_TYPE_CG_POINT, point.as_mut_ptr().cast())
        };
        (ok != 0).then_some(point)
    }

    fn collect_ax_window_text(
        window_el: AXUIElementRef,
        reply: bool,
        ctx: &mut WindowContext,
    ) -> Option<String> {
        let truncated = &mut ctx.reply_capture_truncated;
        let origin = if reply { ax_position(window_el) } else { None };
        let mut headers = HashSet::new();
        let deadline = Instant::now() + AX_WALK_BUDGET;
        let mut queue: VecDeque<(CfGuard, usize, bool)> = VecDeque::new();
        // Visit later siblings first for chats so bounded walks reach recent messages.
        let children = |element| {
            let mut nodes = copy_ax_children(element);
            if reply {
                nodes.reverse();
            }
            nodes
        };
        for child in children(window_el) {
            queue.push_back((child, 1, false));
        }

        let mut visited = 0usize;
        let mut char_count = 0usize;
        let mut snippets: Vec<String> = Vec::new();
        let mut seen: HashSet<String> = HashSet::new();

        while let Some((node, depth, toolbar)) = queue.pop_front() {
            if visited >= AX_MAX_NODES
                || char_count >= AX_MAX_TEXT_CHARS
                || Instant::now() >= deadline
            {
                *truncated |= reply;
                break;
            }
            visited += 1;
            set_ax_timeout(node.0);

            let role = copy_ax_string(node.0, "AXRole").unwrap_or_default();
            if role == "AXMenuBar" || role == "AXSecureTextField" {
                continue;
            }
            if copy_ax_string(node.0, "AXSubrole").as_deref() == Some("AXSecureTextField") {
                continue;
            }

            if let Some(text) = extract_node_text(node.0, reply, truncated) {
                // Avoid selected rows and arbitrary static text in scroll views.
                if let Some([left, top]) = origin {
                    if (role == "AXHeading" || (toolbar && role == "AXStaticText"))
                        && !text.contains(['\r', '\n'])
                        && text.chars().count() <= 120
                        && ax_position(node.0).is_some_and(|[x, y]| {
                            x - left >= 180.0 && (0.0..=35.0).contains(&(y - top))
                        })
                    {
                        headers.insert(text.clone());
                    }
                }
                if seen.insert(text.clone()) {
                    let len = text.chars().count();
                    let remaining = AX_MAX_TEXT_CHARS.saturating_sub(char_count);
                    if remaining == 0 {
                        break;
                    }
                    let pushed = if len > remaining {
                        if reply {
                            super::recent_text(&text, remaining, truncated)
                        } else {
                            truncate_chars(&text, remaining)
                        }
                    } else {
                        text
                    };
                    char_count += pushed.chars().count() + 1;
                    snippets.push(pushed);
                }
            }

            if depth < AX_MAX_DEPTH && char_count < AX_MAX_TEXT_CHARS {
                for child in children(node.0) {
                    queue.push_back((child, depth + 1, toolbar || role == "AXToolbar"));
                }
            }
        }

        if reply {
            snippets.reverse();
            if headers.len() == 1 {
                ctx.chat_header = headers.into_iter().next();
                ctx.header_source = "ax".into();
            }
        }
        if snippets.is_empty() {
            None
        } else {
            Some(snippets.join("\n"))
        }
    }

    fn focused_element_for_pid(pid: Option<i32>) -> Option<CfGuard> {
        let system = CfGuard(unsafe { AXUIElementCreateSystemWide() });
        if !system.is_null() {
            set_ax_timeout(system.0);
            if let Some(focused) = copy_ax_attribute(system.0, "AXFocusedUIElement") {
                return Some(focused);
            }
        }
        if let Some(pid) = pid {
            let app_el = CfGuard(unsafe { AXUIElementCreateApplication(pid) });
            if !app_el.is_null() {
                set_ax_timeout(app_el.0);
                return copy_ax_attribute(app_el.0, "AXFocusedUIElement");
            }
        }
        None
    }

    fn focused_window_for_pid(pid: i32) -> Option<CfGuard> {
        let app_el = CfGuard(unsafe { AXUIElementCreateApplication(pid) });
        if app_el.is_null() {
            return None;
        }
        set_ax_timeout(app_el.0);
        let win = copy_ax_attribute(app_el.0, "AXFocusedWindow")
            .or_else(|| copy_ax_attribute(app_el.0, "AXMainWindow"));
        if let Some(ref w) = win {
            set_ax_timeout(w.0);
        }
        win
    }

    fn enable_manual_accessibility(pid: i32) {
        let app_el = CfGuard(unsafe { AXUIElementCreateApplication(pid) });
        if !app_el.is_null() {
            set_ax_timeout(app_el.0);
            for attr_name in ["AXManualAccessibility", "AXEnhancedUserInterface"] {
                if let Some(attr) = make_cf_string(attr_name) {
                    let _ =
                        unsafe { AXUIElementSetAttributeValue(app_el.0, attr.0, kCFBooleanTrue) };
                }
            }
            std::thread::sleep(Duration::from_millis(15));
        }
    }

    fn capture_selected_text_via_ax(pid: Option<i32>) -> Option<String> {
        if unsafe { AXIsProcessTrusted() } == 0 {
            debug!("Accessibility not trusted; skipping AX selected text capture");
            return None;
        }

        if let Some(focused) = focused_element_for_pid(pid) {
            if let Some(text) = read_selected_text_from_element(focused.0) {
                return Some(text);
            }
        }

        // Electron / Chromium apps often keep their accessibility tree dormant
        // until AXManualAccessibility / AXEnhancedUserInterface is enabled.
        if let Some(pid) = pid {
            enable_manual_accessibility(pid);
            let app_el = CfGuard(unsafe { AXUIElementCreateApplication(pid) });
            if !app_el.is_null() {
                if let Some(focused) = copy_ax_attribute(app_el.0, "AXFocusedUIElement")
                    .or_else(|| focused_element_for_pid(Some(pid)))
                {
                    if let Some(text) = read_selected_text_from_element(focused.0) {
                        return Some(text);
                    }
                }
            }
        }

        None
    }

    pub(super) fn capture_selected_text(
        app: &AppHandle,
        pid: Option<i32>,
        allow_clipboard_fallback: bool,
    ) -> Option<String> {
        if let Some(text) = capture_selected_text_via_ax(pid) {
            debug!(
                "Captured selected text via macOS Accessibility ({} chars)",
                text.len()
            );
            return Some(text);
        }

        if allow_clipboard_fallback {
            if let Some(text) = crate::clipboard::copy_selection_via_clipboard(app) {
                debug!(
                    "Captured selected text via Cmd+C clipboard fallback ({} chars)",
                    text.len()
                );
                return Some(text);
            }
        }

        None
    }

    pub(super) fn check_screen_recording_permission() -> bool {
        unsafe { window_context_has_screen_recording_permission() == 1 }
    }

    pub(super) fn request_screen_recording_permission() -> bool {
        unsafe { window_context_request_screen_recording_permission() == 1 }
    }

    pub(super) fn snapshot_focused_window_target() -> Option<(i32, Option<u32>)> {
        let (_, pid) = get_frontmost_app()?;
        let mut window_id = None;
        if unsafe { AXIsProcessTrusted() } != 0 {
            if let Some(win_el) = focused_window_for_pid(pid) {
                window_id = ax_window_id(win_el.0);
            }
        }
        Some((pid, window_id))
    }

    pub(super) fn snapshot_focused_window(
        excluded_apps: &[String],
        include_navigation: bool,
    ) -> WindowContextSnapshot {
        if crate::secure_input::is_enabled_now() {
            debug!("Secure input active; skipping focused window snapshot");
            return WindowContextSnapshot {
                skipped_for_privacy: true,
                ..Default::default()
            };
        }

        let Some((app_info, pid)) = get_frontmost_app() else {
            return WindowContextSnapshot::default();
        };

        if pid == std::process::id() as i32 || is_app_excluded(excluded_apps, Some(&app_info)) {
            debug!(
                "Focused app '{}' ({}) is excluded or self; skipping window context",
                app_info.name, app_info.bundle_id
            );
            return WindowContextSnapshot {
                app: Some(app_info),
                pid: Some(pid),
                skipped_for_privacy: true,
                ..Default::default()
            };
        }

        let mut window_id = None;
        let mut title = None;
        let mut document = None;
        if unsafe { AXIsProcessTrusted() } != 0 {
            if let Some(focused) = focused_element_for_pid(Some(pid)) {
                if is_secure_ax_element(focused.0) {
                    debug!("Focused element is AXSecureTextField; skipping window context");
                    return WindowContextSnapshot {
                        app: Some(app_info),
                        pid: Some(pid),
                        skipped_for_privacy: true,
                        ..Default::default()
                    };
                }
            }
            if let Some(win_el) = focused_window_for_pid(pid) {
                window_id = ax_window_id(win_el.0);
                if include_navigation {
                    title = copy_ax_string(win_el.0, "AXTitle");
                    document = copy_ax_string(win_el.0, "AXDocument");
                }
            }
        }

        WindowContextSnapshot {
            app: Some(app_info),
            pid: Some(pid),
            window_id,
            is_reply: include_navigation,
            title,
            document,
            skipped_for_privacy: false,
        }
    }

    fn capture_ax_context_for_pid(pid: i32, ctx: &mut WindowContext, reply: bool) -> bool {
        // A background worker can observe a different app's system-wide AX
        // focus. Do not read its selection into the original conversation.
        let unsafe_focus = |focused| {
            let mut owner = 0;
            (reply
                && (unsafe { AXUIElementGetPid(focused, &mut owner) } != K_AX_ERROR_SUCCESS
                    || owner != pid))
                || is_secure_ax_element(focused)
        };
        if unsafe { AXIsProcessTrusted() } == 0 {
            debug!("Accessibility not trusted; skipping AX window context");
            return false;
        }

        if let Some(focused) = focused_element_for_pid(Some(pid)) {
            if unsafe_focus(focused.0) {
                ctx.skipped_for_privacy = true;
                return true;
            }
            if reply {
                ctx.selected_text = read_selected_text_from_element(focused.0)
                    .map(|text| super::recent_text(&text, 4000, &mut ctx.reply_capture_truncated));
            }
            ctx.surrounding_text = read_surrounding_text_from_element(focused.0);
        }

        if let Some(win_el) = focused_window_for_pid(pid) {
            ctx.window_title = copy_ax_string(win_el.0, "AXTitle")
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty());
            ctx.document = copy_ax_string(win_el.0, "AXDocument")
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty());
            ctx.ax_text = collect_ax_window_text(win_el.0, reply, ctx);
        }

        // Electron / Chromium apps often keep their accessibility tree dormant
        // until AXManualAccessibility / AXEnhancedUserInterface is enabled.
        if ctx.surrounding_text.is_none() && ctx.ax_text.is_none() && ctx.selected_text.is_none() {
            enable_manual_accessibility(pid);
            if let Some(focused) = focused_element_for_pid(Some(pid)) {
                if unsafe_focus(focused.0) {
                    ctx.surrounding_text = None;
                    ctx.window_title = None;
                    ctx.document = None;
                    ctx.ax_text = None;
                    ctx.skipped_for_privacy = true;
                    return true;
                }
                if reply {
                    ctx.selected_text = read_selected_text_from_element(focused.0).map(|text| {
                        super::recent_text(&text, 4000, &mut ctx.reply_capture_truncated)
                    });
                }
                ctx.surrounding_text = read_surrounding_text_from_element(focused.0);
            }
            if let Some(win_el) = focused_window_for_pid(pid) {
                if ctx.window_title.is_none() {
                    ctx.window_title = copy_ax_string(win_el.0, "AXTitle")
                        .map(|s| s.trim().to_string())
                        .filter(|s| !s.is_empty());
                }
                if ctx.document.is_none() {
                    ctx.document = copy_ax_string(win_el.0, "AXDocument")
                        .map(|s| s.trim().to_string())
                        .filter(|s| !s.is_empty());
                }
                ctx.ax_text = collect_ax_window_text(win_el.0, reply, ctx);
            }
        }

        false
    }

    pub(super) fn capture_window_context_from_snapshot(
        snapshot: WindowContextSnapshot,
        options: &WindowContextCaptureOptions,
    ) -> WindowContext {
        if options.mode == WindowContextMode::Off {
            return WindowContext {
                app: snapshot.app,
                ..Default::default()
            };
        }

        if snapshot.skipped_for_privacy
            || crate::secure_input::is_enabled_now()
            || is_app_excluded(&options.excluded_apps, snapshot.app.as_ref())
        {
            return WindowContext {
                app: snapshot.app,
                skipped_for_privacy: true,
                ..Default::default()
            };
        }

        let mut ctx = WindowContext {
            app: snapshot.app,
            ..Default::default()
        };

        let Some(pid) = snapshot.pid else {
            return ctx;
        };

        if capture_ax_context_for_pid(pid, &mut ctx, snapshot.is_reply) || ctx.skipped_for_privacy {
            return ctx;
        }

        let (include_jpeg, include_ocr) = match options.mode {
            WindowContextMode::Off | WindowContextMode::Accessibility => (false, false),
            WindowContextMode::Ocr => (false, true),
            WindowContextMode::Vision => {
                if options.prefer_ocr_over_vision {
                    (false, true)
                } else {
                    (true, false)
                }
            }
        };

        let retain_reply_image = snapshot.is_reply
            && options.mode == WindowContextMode::Ocr
            && options.auto_reply_vision
            && !options.prefer_ocr_over_vision;
        if include_jpeg || include_ocr {
            let ptr = unsafe {
                window_context_capture_window_visual(
                    pid,
                    snapshot.window_id.unwrap_or(0),
                    c_int::from(include_jpeg || retain_reply_image),
                    c_int::from(
                        include_ocr
                            || (snapshot.is_reply && include_jpeg && ctx.chat_header.is_none()),
                    ),
                    VISUAL_MAX_DIMENSION,
                    if snapshot.is_reply {
                        0
                    } else {
                        VISUAL_MAX_OCR_CHARS
                    },
                )
            };
            let guard = VisualResultGuard(ptr);
            if !guard.0.is_null() {
                let res = unsafe { &*guard.0 };
                if res.success == 1 {
                    let text = unsafe { c_ptr_to_non_empty_string(res.ocr_text) };
                    if snapshot.is_reply {
                        if let Some(ocr) = text.as_deref().and_then(super::reply_ocr) {
                            if ctx.chat_header.is_none() && ocr.chat_header.is_some() {
                                ctx.chat_header = ocr.chat_header;
                                ctx.header_source = "ocr".into();
                            }
                            if include_ocr {
                                ctx.sidebar_filtered = ocr.sidebar_filtered;
                                ctx.reply_capture_truncated |= ocr.truncated;
                                ctx.ocr_text = Some(ocr.text);
                            }
                        }
                    } else {
                        ctx.ocr_text = text;
                    }
                    if let Some(jpeg_base64) = unsafe { c_ptr_to_non_empty_string(res.jpeg_base64) }
                    {
                        let image = WindowVisualContext {
                            jpeg_base64,
                            mime_type: "image/jpeg".to_string(),
                            width: res.width.max(0) as u32,
                            height: res.height.max(0) as u32,
                        };
                        if include_jpeg {
                            ctx.screenshot = Some(image);
                        } else if retain_reply_image {
                            ctx.pending_reply_image = Some(image);
                        }
                    }
                } else if res.permission_denied == 1 {
                    debug!(
                        "Screen Recording permission missing; keeping Tier 1 Accessibility context only"
                    );
                } else if let Some(err) = unsafe { c_ptr_to_non_empty_string(res.error_message) } {
                    warn!("Focused window visual capture failed: {}", err);
                }
            }
        }

        debug!(
            "Window context captured: mode={:?}, title={}, surrounding_chars={}, ax_chars={}, ocr_chars={}, screenshot={}",
            options.mode,
            ctx.window_title.is_some(),
            ctx.surrounding_text.as_ref().map_or(0, |s| s.chars().count()),
            ctx.ax_text.as_ref().map_or(0, |s| s.chars().count()),
            ctx.ocr_text.as_ref().map_or(0, |s| s.chars().count()),
            ctx.screenshot.is_some()
        );

        ctx
    }

    pub(super) fn ocr_jpeg_base64(jpeg_base64: &str, reply: bool) -> Option<String> {
        let c_str = CString::new(jpeg_base64).ok()?;
        let ptr = unsafe {
            window_context_ocr_jpeg_base64(
                c_str.as_ptr(),
                if reply { 0 } else { VISUAL_MAX_OCR_CHARS },
            )
        };
        let guard = VisualResultGuard(ptr);
        if guard.0.is_null() {
            return None;
        }
        let res = unsafe { &*guard.0 };
        if res.success == 1 {
            let text = unsafe { c_ptr_to_non_empty_string(res.ocr_text) }?;
            if reply {
                super::reply_ocr(&text).map(|ocr| super::recent_text(&ocr.text, 4000, &mut false))
            } else {
                Some(text)
            }
        } else {
            if let Some(err) = unsafe { c_ptr_to_non_empty_string(res.error_message) } {
                warn!("Window JPEG OCR fallback failed: {}", err);
            }
            None
        }
    }

    fn running_app_to_info(app: &NSRunningApplication) -> Option<AppInfo> {
        let name = app
            .localizedName()
            .map(|s| s.to_string())
            .unwrap_or_default()
            .trim()
            .to_string();
        let bundle_id = app
            .bundleIdentifier()
            .map(|s| s.to_string())
            .unwrap_or_default()
            .trim()
            .to_string();
        if name.is_empty() && bundle_id.is_empty() {
            return None;
        }
        Some(AppInfo {
            name: if name.is_empty() {
                bundle_id.clone()
            } else {
                name
            },
            bundle_id,
        })
    }

    pub(super) fn get_frontmost_app() -> Option<(AppInfo, i32)> {
        autoreleasepool(|_| {
            let workspace = NSWorkspace::sharedWorkspace();
            let front = workspace.frontmostApplication()?;
            let pid = front.processIdentifier();
            let info = running_app_to_info(&front)?;
            Some((info, pid))
        })
    }

    pub(super) fn list_running_applications() -> Vec<AppInfo> {
        autoreleasepool(|_| {
            let current_pid = std::process::id() as i32;
            let workspace = NSWorkspace::sharedWorkspace();
            let apps = workspace.runningApplications();
            let mut seen_bundles = HashSet::new();
            let mut result = Vec::new();

            for app in apps.iter() {
                if app.activationPolicy() != NSApplicationActivationPolicy::Regular {
                    continue;
                }
                if app.processIdentifier() == current_pid {
                    continue;
                }
                let Some(info) = running_app_to_info(&app) else {
                    continue;
                };
                let dedup_key = if info.bundle_id.is_empty() {
                    info.name.to_lowercase()
                } else {
                    info.bundle_id.to_lowercase()
                };
                if seen_bundles.insert(dedup_key) {
                    result.push(info);
                }
            }

            result.sort_by_key(|a| a.name.to_lowercase());
            result
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn smart_reply_retains_recent_unicode_text_and_prioritizes_selection() {
        let window = WindowContext {
            ax_text: Some(format!("oldest{}latest AX", "a".repeat(3000))),
            ocr_text: Some(format!("oldest{}latest OCR", "คำถาม".repeat(1000))),
            selected_text: Some("Could you check this?".into()),
            ..Default::default()
        };
        let prompt = format_reply_context(&window).unwrap();
        assert!(!prompt.contains("oldest"));
        assert!(prompt.contains("latest AX"));
        assert!(prompt.contains("latest OCR"));
        assert!(prompt.ends_with("Could you check this?"));
        assert!(reply_truncated(&window));
        // Existing transform and post-processing prompts retain their prefix.
        assert!(window.format_for_prompt().unwrap().contains("oldest"));
    }

    #[test]
    fn pending_reply_image_survives_capture_without_entering_prompts() {
        let mut window = WindowContext {
            pending_reply_image: Some(WindowVisualContext {
                jpeg_base64: "private-frame".into(),
                ..Default::default()
            }),
            ..Default::default()
        };
        assert!(window.has_context());
        assert!(window.screenshot.is_none());
        assert!(window.format_for_prompt().is_none());
        assert!(format_reply_context(&window).is_none());
        window.skipped_for_privacy = true;
        assert!(!window.has_context());
    }

    #[test]
    fn smart_reply_ocr_header_is_separate_from_message_keywords() {
        let ocr = reply_ocr(r#"{"text":"IntelHouse","chat_header":"CabGo (12)","sidebar_filtered":true,"truncated":false}"#).unwrap();
        assert_eq!(ocr.chat_header.as_deref(), Some("CabGo (12)"));
        let no_title =
            reply_ocr(r#"{"text":"IntelHouse","sidebar_filtered":false,"truncated":false}"#)
                .unwrap();
        assert!(no_title.chat_header.is_none());
    }

    #[test]
    fn smart_reply_acknowledges_capture_limits_and_never_readds_a_filtered_sidebar() {
        let ocr =
            reply_ocr(r#"{"text":"Active conversation","sidebar_filtered":true,"truncated":true}"#)
                .unwrap();
        let mut window = WindowContext {
            ax_text: Some("Other private conversations".into()),
            ocr_text: Some(ocr.text),
            sidebar_filtered: ocr.sidebar_filtered,
            reply_capture_truncated: ocr.truncated,
            ..Default::default()
        };
        let prompt = format_reply_context(&window).unwrap();
        assert!(prompt.contains("Active conversation"));
        assert!(!prompt.contains("Other private"));
        assert!(reply_truncated(&window));
        window.skipped_for_privacy = true;
        assert!(format_reply_context(&window).is_none());
        assert!(!reply_truncated(&window));
        assert!(reply_ocr("not a payload").is_none());
    }

    #[test]
    fn smart_reply_selection_only_is_valid_and_duplicate_sources_are_collapsed() {
        let mut window = WindowContext {
            selected_text: Some("What time?".into()),
            ..Default::default()
        };
        assert!(window.has_context());
        assert!(format_reply_context(&window)
            .unwrap()
            .contains("What time?"));
        window.ax_text = Some("Repeated".into());
        window.ocr_text = window.ax_text.clone();
        assert_eq!(
            format_reply_context(&window)
                .unwrap()
                .matches("Repeated")
                .count(),
            1
        );
        assert!(!reply_truncated(&window));
    }

    #[test]
    fn app_exclusion_matches_bundle_id_or_name_case_insensitively() {
        let excluded = vec![
            "com.1password.1password".to_string(),
            "Bitwarden".to_string(),
            "   ".to_string(),
        ];

        let one_password = AppInfo {
            name: "1Password".to_string(),
            bundle_id: "COM.1PASSWORD.1PASSWORD".to_string(),
        };
        assert!(is_app_excluded(&excluded, Some(&one_password)));

        let bitwarden = AppInfo {
            name: "Bitwarden Desktop".to_string(),
            bundle_id: "com.bitwarden.desktop".to_string(),
        };
        assert!(is_app_excluded(&excluded, Some(&bitwarden)));

        let slack = AppInfo {
            name: "Slack".to_string(),
            bundle_id: "com.tinyspeck.slackmacgap".to_string(),
        };
        assert!(!is_app_excluded(&excluded, Some(&slack)));
        assert!(!is_app_excluded(&excluded, None));
    }

    #[test]
    fn extract_surrounding_text_handles_ascii_thai_and_emoji_utf16_offsets() {
        // End of ASCII text (no trailing text -> no <cursor/> marker)
        assert_eq!(
            extract_surrounding_text("Hello world", 11, 0, 5, 5).as_deref(),
            Some("world")
        );

        // Mid-text with Thai + surrogate-pair emoji (😀 is 2 UTF-16 code units!)
        let text = "สวัสดี 😀ครับ วันนี้";
        // UTF-16 offset right after "สวัสดี 😀" (6 Thai chars + 1 space + 2 UTF-16 for 😀 = 9)
        let utf16_after_emoji = "สวัสดี 😀".encode_utf16().count();
        assert_eq!(utf16_after_emoji, 9);
        assert_eq!(
            extract_surrounding_text(text, utf16_after_emoji, 0, 20, 20).as_deref(),
            Some("สวัสดี 😀<cursor/>ครับ วันนี้")
        );

        // Out-of-bounds UTF-16 offset clamps safely without panicking
        assert_eq!(
            extract_surrounding_text("สวัสดี", 999, 10, 10, 10).as_deref(),
            Some("สวัสดี")
        );

        // Blank text returns None
        assert_eq!(extract_surrounding_text("   \n\t ", 1, 0, 10, 10), None);
    }

    #[test]
    fn window_context_format_for_prompt_respects_privacy_and_formats_fields() {
        let skipped = WindowContext {
            app: Some(AppInfo {
                name: "1Password".to_string(),
                bundle_id: "com.1password.1password".to_string(),
            }),
            window_title: Some("Vault".to_string()),
            skipped_for_privacy: true,
            ..Default::default()
        };
        assert!(!skipped.has_context());
        assert_eq!(skipped.format_for_prompt(), None);

        // App-only without any window text or screenshot yields None
        let app_only = WindowContext {
            app: Some(AppInfo {
                name: "Finder".to_string(),
                bundle_id: "com.apple.finder".to_string(),
            }),
            ..Default::default()
        };
        assert!(!app_only.has_context());
        assert_eq!(app_only.format_for_prompt(), None);

        let full = WindowContext {
            app: Some(AppInfo {
                name: "Cursor".to_string(),
                bundle_id: "com.todesktop.230313mzl4w4u92".to_string(),
            }),
            window_title: Some("context.rs — Handy".to_string()),
            document: Some("file:///Users/dev/context.rs".to_string()),
            surrounding_text: Some("fn main() {<cursor/>}".to_string()),
            ax_text: Some("Explorer\ncontext.rs".to_string()),
            ocr_text: Some("fn main() {}".to_string()),
            ..Default::default()
        };
        assert!(full.has_context());
        let formatted = full.format_for_prompt().unwrap();
        assert!(formatted.contains("Application: Cursor (com.todesktop.230313mzl4w4u92)"));
        assert!(formatted.contains("Window title: context.rs — Handy"));
        assert!(formatted.contains("Document / URL: file:///Users/dev/context.rs"));
        assert!(formatted.contains("Text around cursor:\nfn main() {<cursor/>}"));
        assert!(formatted.contains("Visible window text (Accessibility):\nExplorer\ncontext.rs"));
        assert!(formatted.contains("Visible window text (OCR):\nfn main() {}"));
    }
}
