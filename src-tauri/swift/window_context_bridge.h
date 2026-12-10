#ifndef window_context_bridge_h
#define window_context_bridge_h

#ifdef __cplusplus
extern "C" {
#endif

typedef struct {
    int success;           // 1 on success, 0 on failure
    int permission_denied; // 1 when Screen Recording permission is missing
    char* jpeg_base64;     // Nullable raw base64-encoded JPEG (no data: prefix)
    int width;             // Encoded image width in pixels
    int height;            // Encoded image height in pixels
    char* ocr_text;        // Nullable OCR text extracted via Vision
    char* error_message;   // Nullable error description when success == 0
} WindowVisualCaptureResult;

// Returns 1 if Screen Recording permission is currently granted, 0 otherwise.
int window_context_has_screen_recording_permission(void);

// Triggers the macOS Screen Recording permission prompt if not yet decided.
// Returns 1 if granted, 0 otherwise.
int window_context_request_screen_recording_permission(void);

// Captures the focused window (preferring preferred_window_id, falling back to frontmost
// normal-layer window owned by pid) and optionally encodes a JPEG and/or runs local OCR.
WindowVisualCaptureResult* window_context_capture_window_visual(
    int pid,
    unsigned int preferred_window_id,
    int include_jpeg,
    int include_ocr,
    int max_dimension,
    int max_ocr_chars
);

// Runs Vision OCR on a base64-encoded JPEG (used when a Vision LLM rejects images).
WindowVisualCaptureResult* window_context_ocr_jpeg_base64(
    const char* jpeg_base64,
    int max_ocr_chars
);

// Frees a WindowVisualCaptureResult allocated by the Swift bridge.
void free_window_visual_capture_result(WindowVisualCaptureResult* result);

#ifdef __cplusplus
}
#endif

#endif /* window_context_bridge_h */
