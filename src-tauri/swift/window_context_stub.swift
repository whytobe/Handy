import Foundation

private typealias VisualResultPointer = UnsafeMutablePointer<WindowVisualCaptureResult>

private func duplicateCString(_ text: String) -> UnsafeMutablePointer<CChar>? {
    return text.withCString { basePointer in
        guard let duplicated = strdup(basePointer) else {
            return nil
        }
        return duplicated
    }
}

private func makeErrorResult(_ message: String) -> VisualResultPointer {
    let ptr = VisualResultPointer.allocate(capacity: 1)
    ptr.initialize(
        to: WindowVisualCaptureResult(
            success: 0,
            permission_denied: 0,
            jpeg_base64: nil,
            width: 0,
            height: 0,
            ocr_text: nil,
            error_message: duplicateCString(message)
        )
    )
    return ptr
}

@_cdecl("window_context_has_screen_recording_permission")
public func windowContextHasScreenRecordingPermission() -> Int32 {
    return 0
}

@_cdecl("window_context_request_screen_recording_permission")
public func windowContextRequestScreenRecordingPermission() -> Int32 {
    return 0
}

@_cdecl("window_context_capture_window_visual")
public func windowContextCaptureWindowVisual(
    _ pid: Int32,
    _ preferredWindowID: UInt32,
    _ includeJpeg: Int32,
    _ includeOcr: Int32,
    _ maxDimension: Int32,
    _ maxOcrChars: Int32
) -> UnsafeMutablePointer<WindowVisualCaptureResult> {
    return makeErrorResult("ScreenCaptureKit SDK is not available in this build.")
}

@_cdecl("window_context_ocr_jpeg_base64")
public func windowContextOcrJpegBase64(
    _ jpegBase64: UnsafePointer<CChar>,
    _ maxOcrChars: Int32
) -> UnsafeMutablePointer<WindowVisualCaptureResult> {
    return makeErrorResult("Vision OCR SDK is not available in this build.")
}

@_cdecl("free_window_visual_capture_result")
public func freeWindowVisualCaptureResult(_ result: UnsafeMutablePointer<WindowVisualCaptureResult>?) {
    guard let result = result else { return }

    if let jpeg = result.pointee.jpeg_base64 {
        free(UnsafeMutablePointer(mutating: jpeg))
    }
    if let ocr = result.pointee.ocr_text {
        free(UnsafeMutablePointer(mutating: ocr))
    }
    if let err = result.pointee.error_message {
        free(UnsafeMutablePointer(mutating: err))
    }

    result.deallocate()
}
