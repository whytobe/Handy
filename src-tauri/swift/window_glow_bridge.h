#ifndef window_glow_bridge_h
#define window_glow_bridge_h

#ifdef __cplusplus
extern "C" {
#endif

// Shows or updates the animated glow border around the focused window
// (preferring preferred_window_id, falling back to frontmost normal-layer window owned by pid).
// is_processing: 0 = recording (voice-reactive), 1 = transcribing/processing (shimmer pulse).
void window_glow_show(int pid, unsigned int preferred_window_id, int is_processing);

// Transitions an active glow from recording into the processing shimmer state.
void window_glow_set_processing(void);

// Feeds normalized microphone amplitude (0.0 .. 1.0) for voice-reactive bloom.
void window_glow_set_audio_level(float level);

// Fades out and hides the glow overlay panel.
void window_glow_hide(void);

#ifdef __cplusplus
}
#endif

#endif /* window_glow_bridge_h */
