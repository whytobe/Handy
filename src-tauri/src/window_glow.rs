use crate::settings::WindowGlowMode;
use std::sync::atomic::{AtomicBool, Ordering};

static GLOW_ACTIVE: AtomicBool = AtomicBool::new(false);

/// Decides whether the focused window glow should appear for the current action.
pub fn should_show_window_glow(mode: WindowGlowMode, uses_window_context: bool) -> bool {
    match mode {
        WindowGlowMode::Off => false,
        WindowGlowMode::WindowContextOnly => uses_window_context,
        WindowGlowMode::Always => true,
    }
}

pub fn is_active() -> bool {
    GLOW_ACTIVE.load(Ordering::Relaxed)
}

/// Computes a smooth normalized microphone level (0.0 ..= 1.0) from FFT buckets.
pub fn normalized_audio_level(levels: &[f32]) -> f32 {
    if levels.is_empty() {
        return 0.0;
    }
    let mut sum = 0.0f32;
    let mut peak = 0.0f32;
    let mut count = 0usize;
    for &v in levels {
        if v.is_finite() {
            let clamped = v.clamp(0.0, 1.0);
            sum += clamped;
            if clamped > peak {
                peak = clamped;
            }
            count += 1;
        }
    }
    if count == 0 {
        return 0.0;
    }
    let mean = sum / count as f32;
    (mean * 0.45 + peak * 0.55).clamp(0.0, 1.0)
}

pub fn show_recording(pid: i32, window_id: Option<u32>) {
    #[cfg(target_os = "macos")]
    {
        GLOW_ACTIVE.store(true, Ordering::Relaxed);
        unsafe {
            macos::window_glow_show(pid, window_id.unwrap_or(0), 0);
        }
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (pid, window_id);
    }
}

pub fn show_processing(pid: i32, window_id: Option<u32>) {
    #[cfg(target_os = "macos")]
    {
        GLOW_ACTIVE.store(true, Ordering::Relaxed);
        unsafe {
            macos::window_glow_show(pid, window_id.unwrap_or(0), 1);
        }
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = (pid, window_id);
    }
}

pub fn set_processing() {
    #[cfg(target_os = "macos")]
    {
        if is_active() {
            unsafe {
                macos::window_glow_set_processing();
            }
        }
    }
}

pub fn update_audio_level(levels: &[f32]) {
    #[cfg(target_os = "macos")]
    {
        if is_active() {
            let level = normalized_audio_level(levels);
            unsafe {
                macos::window_glow_set_audio_level(level);
            }
        }
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = levels;
    }
}

pub fn hide() {
    #[cfg(target_os = "macos")]
    {
        GLOW_ACTIVE.store(false, Ordering::Relaxed);
        unsafe {
            macos::window_glow_hide();
        }
    }
    #[cfg(not(target_os = "macos"))]
    {
        GLOW_ACTIVE.store(false, Ordering::Relaxed);
    }
}

#[cfg(target_os = "macos")]
mod macos {
    use std::os::raw::{c_float, c_int, c_uint};

    extern "C" {
        pub(super) fn window_glow_show(
            pid: c_int,
            preferred_window_id: c_uint,
            is_processing: c_int,
        );
        pub(super) fn window_glow_set_processing();
        pub(super) fn window_glow_set_audio_level(level: c_float);
        pub(super) fn window_glow_hide();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn should_show_window_glow_honors_mode_and_context_usage() {
        assert!(!should_show_window_glow(WindowGlowMode::Off, false));
        assert!(!should_show_window_glow(WindowGlowMode::Off, true));

        assert!(!should_show_window_glow(
            WindowGlowMode::WindowContextOnly,
            false
        ));
        assert!(should_show_window_glow(
            WindowGlowMode::WindowContextOnly,
            true
        ));

        assert!(should_show_window_glow(WindowGlowMode::Always, false));
        assert!(should_show_window_glow(WindowGlowMode::Always, true));
    }

    #[test]
    fn normalized_audio_level_clamps_and_handles_edge_inputs() {
        assert_eq!(normalized_audio_level(&[]), 0.0);
        assert_eq!(normalized_audio_level(&[f32::NAN, f32::INFINITY]), 0.0);
        assert_eq!(normalized_audio_level(&[-1.0, 0.0]), 0.0);
        assert_eq!(normalized_audio_level(&[2.5, 1.0]), 1.0);

        let mixed = normalized_audio_level(&[0.2, 0.4, 0.6]);
        // mean = 0.4, peak = 0.6 => 0.4*0.45 + 0.6*0.55 = 0.18 + 0.33 = 0.51
        assert!((mixed - 0.51).abs() < 1e-5, "expected ~0.51, got {mixed}");
    }
}
