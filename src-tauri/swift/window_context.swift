import CoreGraphics
import Dispatch
import Foundation
import ImageIO
import UniformTypeIdentifiers
import Vision
#if canImport(ScreenCaptureKit)
import ScreenCaptureKit
#endif

private typealias VisualResultPointer = UnsafeMutablePointer<WindowVisualCaptureResult>

private func duplicateCString(_ text: String) -> UnsafeMutablePointer<CChar>? {
    return text.withCString { basePointer in
        guard let duplicated = strdup(basePointer) else {
            return nil
        }
        return duplicated
    }
}

private func makeResult() -> VisualResultPointer {
    let ptr = VisualResultPointer.allocate(capacity: 1)
    ptr.initialize(
        to: WindowVisualCaptureResult(
            success: 0,
            permission_denied: 0,
            jpeg_base64: nil,
            width: 0,
            height: 0,
            ocr_text: nil,
            error_message: nil
        )
    )
    return ptr
}

private func truncateUnicodeScalars(_ text: String, maxChars: Int) -> String {
    guard maxChars > 0 else { return text }
    if text.unicodeScalars.count <= maxChars {
        return text
    }
    return String(text.unicodeScalars.prefix(maxChars))
}

// Keep the network image small even when the same frame feeds high-resolution OCR.
private func scaledForJPEG(_ image: CGImage, limit: Int) -> CGImage? {
    let longest = max(image.width, image.height)
    guard longest > limit else { return image }
    let ratio = CGFloat(limit) / CGFloat(longest)
    let width = max(1, Int((CGFloat(image.width) * ratio).rounded()))
    let height = max(1, Int((CGFloat(image.height) * ratio).rounded()))
    guard let context = CGContext(data: nil, width: width, height: height, bitsPerComponent: 8,
                                  bytesPerRow: 0, space: CGColorSpaceCreateDeviceRGB(),
                                  bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue) else { return nil }
    context.interpolationQuality = .high
    context.draw(image, in: CGRect(x: 0, y: 0, width: width, height: height))
    return context.makeImage()
}

private func encodeJPEG(_ image: CGImage, quality: CGFloat = 0.75) -> String? {
    let mutableData = NSMutableData()
    guard let destination = CGImageDestinationCreateWithData(
        mutableData,
        UTType.jpeg.identifier as CFString,
        1,
        nil
    ) else {
        return nil
    }
    let options: [CFString: Any] = [
        kCGImageDestinationLossyCompressionQuality: quality
    ]
    CGImageDestinationAddImage(destination, image, options as CFDictionary)
    guard CGImageDestinationFinalize(destination) else {
        return nil
    }
    return (mutableData as Data).base64EncodedString()
}

// A zero OCR budget selects the Smart Reply format on this internal bridge.
// Vision coordinates have a bottom-left origin. Keep the latest visible lines
// and report any cutoff to the inspector instead of silently taking a prefix.
private struct ReplyOCR: Encodable {
    let chat_header: String?
    let text: String
    let sidebar_filtered: Bool
    let truncated: Bool
}

private struct OCRLine {
    let text: String
    let box: CGRect
}

private func conversationLines(_ lines: [OCRLine]) -> [OCRLine] {
    // Look for a clear vertical gutter, plus repeated rows on each side.
    // Single-column windows and short, ambiguous chats retain all lines.
    guard lines.count >= 8 else { return lines }
    for step in 18...40 {
        let x = CGFloat(step) / 100
        let left = lines.filter { $0.box.maxX < x - 0.006 }
        let right = lines.filter { $0.box.minX > x + 0.006 }
        guard left.count + right.count == lines.count, left.count >= 4, right.count >= 4,
              left.filter({ $0.box.minX < 0.14 }).count >= 3,
              right.contains(where: { $0.box.maxX > 0.58 }) else { continue }
        // Stacked messages on opposite sides alone do not imply a sidebar.
        let overlaps = left.filter { item in
            right.contains { abs($0.box.midY - item.box.midY) <= max(item.box.height, $0.box.height) }
        }
        if overlaps.count >= 3, let top = overlaps.first, let bottom = overlaps.last,
           top.box.midY - bottom.box.midY > 0.22 {
            return right
        }
    }
    return lines
}

// Only inspect the title bar of the active pane. A fixed height in window
// points keeps the first message out even on very tall, downscaled captures.
private func chatHeader(_ conversation: [OCRLine], sidebarFiltered: Bool, height: CGFloat) -> String? {
    guard height >= 160 else { return nil }
    func memberCount(_ text: String) -> Bool {
        text.range(of: #"(?i)^(?:[0-9,]+ members?\b|สมาชิก [0-9,]+)"#, options: .regularExpression) != nil
    }
    let titles = conversation.filter { line in
        let y = (1 - line.box.midY) * height
        guard (9...35).contains(y), line.box.minX < 0.75,
              line.text.count <= 120, line.text.rangeOfCharacter(from: .letters) != nil,
              !line.text.contains("://"), !line.text.contains("\n"), !memberCount(line.text),
              !["chats", "search", "telegram", "line", "slack", "online"].contains(line.text.lowercased())
        else { return false }
        if sidebarFiltered { return true }
        // A short conversation may lack a clear gutter. Require a group
        // count in the title (LINE) or on the next aligned row (Telegram).
        guard line.box.minX >= 0.24 else { return false }
        if line.text.range(of: #"\([0-9,]+\)$"#, options: .regularExpression) != nil { return true }
        return conversation.contains { status in
            let delta = (line.box.midY - status.box.midY) * height
            return (8...22).contains(delta) && abs(status.box.minX - line.box.minX) < 0.02
                && memberCount(status.text)
        }
    }
    return titles.count == 1 ? titles.first?.text : nil
}

private func replyOCRPayload(_ lines: [OCRLine], windowHeight: CGFloat?) -> String? {
    let sorted = lines.sorted {
        if $0.box.midY == $1.box.midY { return $0.box.minX < $1.box.minX }
        return $0.box.midY > $1.box.midY
    }
    let conversation = conversationLines(sorted)
    let text = conversation.map { $0.text }.joined(separator: "\n")
    guard !text.isEmpty else { return nil }
    let limit = 8000
    let header = windowHeight.flatMap {
        chatHeader(conversation, sidebarFiltered: conversation.count != lines.count, height: $0)
    }
    let result = ReplyOCR(chat_header: header, text: String(text.unicodeScalars.suffix(limit)),
                          sidebar_filtered: conversation.count != lines.count,
                          truncated: text.unicodeScalars.count > limit)
    guard let data = try? JSONEncoder().encode(result) else { return nil }
    return String(data: data, encoding: .utf8)
}

private func recognizeText(in image: CGImage, maxChars: Int, windowHeight: CGFloat? = nil) -> String? {
    let request = VNRecognizeTextRequest()
    request.recognitionLevel = .accurate
    request.usesLanguageCorrection = true
    if #available(macOS 13.0, *) {
        request.automaticallyDetectsLanguage = true
    }

    let handler = VNImageRequestHandler(cgImage: image, options: [:])
    do {
        try handler.perform([request])
    } catch {
        return nil
    }

    guard let observations = request.results, !observations.isEmpty else {
        return nil
    }

    let lines = observations.compactMap { observation -> OCRLine? in
        guard let candidate = observation.topCandidates(1).first?.string else {
            return nil
        }
        let trimmed = candidate.trimmingCharacters(in: .whitespacesAndNewlines)
        return trimmed.isEmpty ? nil : OCRLine(text: trimmed, box: observation.boundingBox)
    }

    if maxChars == 0 { return replyOCRPayload(lines, windowHeight: windowHeight) }
    let joined = lines.map { $0.text }.joined(separator: "\n").trimmingCharacters(in: .whitespacesAndNewlines)
    guard !joined.isEmpty else {
        return nil
    }
    return truncateUnicodeScalars(joined, maxChars: maxChars)
}

private func displayScaleForRect(_ rect: CGRect) -> CGFloat {
    var displayID: CGDirectDisplayID = CGMainDisplayID()
    var count: UInt32 = 0
    if CGGetDisplaysWithRect(rect, 1, &displayID, &count) != .success || count == 0 {
        displayID = CGMainDisplayID()
    }
    if let mode = CGDisplayCopyDisplayMode(displayID), mode.width > 0 {
        let scale = CGFloat(mode.pixelWidth) / CGFloat(mode.width)
        if scale >= 1.0 && scale <= 4.0 {
            return scale
        }
    }
    return 2.0
}

private func frontmostWindowIDForPid(_ pid: Int32) -> CGWindowID? {
    guard let infoList = CGWindowListCopyWindowInfo(
        [.optionOnScreenOnly, .excludeDesktopElements],
        kCGNullWindowID
    ) as? [[String: Any]] else {
        return nil
    }

    for info in infoList {
        guard let ownerPid = info[kCGWindowOwnerPID as String] as? Int32,
              ownerPid == pid,
              let layer = info[kCGWindowLayer as String] as? Int,
              layer == 0,
              let windowNum = info[kCGWindowNumber as String] as? UInt32
        else {
            continue
        }

        if let boundsDict = info[kCGWindowBounds as String] as? NSDictionary,
           let bounds = CGRect(dictionaryRepresentation: boundsDict)
        {
            if bounds.width < 50 || bounds.height < 50 {
                continue
            }
        }
        return CGWindowID(windowNum)
    }

    return nil
}

@_cdecl("window_context_has_screen_recording_permission")
public func windowContextHasScreenRecordingPermission() -> Int32 {
    return CGPreflightScreenCaptureAccess() ? 1 : 0
}

@_cdecl("window_context_request_screen_recording_permission")
public func windowContextRequestScreenRecordingPermission() -> Int32 {
    return CGRequestScreenCaptureAccess() ? 1 : 0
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
    let resultPtr = makeResult()

    guard CGPreflightScreenCaptureAccess() else {
        resultPtr.pointee.permission_denied = 1
        resultPtr.pointee.error_message = duplicateCString("Screen Recording permission is not granted.")
        return resultPtr
    }

    #if canImport(ScreenCaptureKit)
    guard #available(macOS 14.0, *) else {
        resultPtr.pointee.error_message = duplicateCString("ScreenCaptureKit screenshots require macOS 14.0 or newer.")
        return resultPtr
    }

    let wantJpeg = includeJpeg != 0
    let wantOcr = includeOcr != 0
    let clampedMaxDim = max(256, Int(maxDimension))
    let clampedMaxOcr = maxOcrChars == 0 ? 0 : max(256, Int(maxOcrChars))

    // The zero OCR budget is reserved for Smart Reply. Never upscale a smaller window.
    let replyOCR = wantOcr && clampedMaxOcr == 0
    let captureLimit = replyOCR ? 2560 : clampedMaxDim

    final class ResultBox: @unchecked Sendable {
        private let lock = NSLock()
        private var jpegBase64: String?
        private var width: Int32 = 0
        private var height: Int32 = 0
        private var ocrText: String?
        private var errorMessage: String?
        private var succeeded = false

        func setSuccess(jpeg: String?, width: Int32, height: Int32, ocr: String?) {
            lock.lock()
            self.jpegBase64 = jpeg
            self.width = width
            self.height = height
            self.ocrText = ocr
            self.succeeded = true
            lock.unlock()
        }

        func setError(_ message: String) {
            lock.lock()
            self.errorMessage = message
            self.succeeded = false
            lock.unlock()
        }

        func snapshot() -> (succeeded: Bool, jpeg: String?, width: Int32, height: Int32, ocr: String?, error: String?) {
            lock.lock()
            defer { lock.unlock() }
            return (succeeded, jpegBase64, width, height, ocrText, errorMessage)
        }
    }

    let box = ResultBox()
    let semaphore = DispatchSemaphore(value: 0)

    Task.detached(priority: .userInitiated) {
        defer { semaphore.signal() }
        do {
            let content = try await SCShareableContent.excludingDesktopWindows(
                false,
                onScreenWindowsOnly: true
            )

            var targetWindow: SCWindow?
            if preferredWindowID != 0 {
                targetWindow = content.windows.first {
                    $0.windowID == CGWindowID(preferredWindowID) && $0.owningApplication?.processID == pid
                }
                if targetWindow == nil && clampedMaxOcr == 0 {
                    box.setError("Reply window is no longer available.")
                    return
                }
            }
            if targetWindow == nil, let zOrderID = frontmostWindowIDForPid(pid) {
                targetWindow = content.windows.first { $0.windowID == zOrderID }
            }
            if targetWindow == nil {
                targetWindow = content.windows.first { window in
                    window.owningApplication?.processID == pid
                        && window.windowLayer == 0
                        && window.frame.width >= 50
                        && window.frame.height >= 50
                }
            }

            guard let window = targetWindow else {
                box.setError("No captureable on-screen window found for foreground app.")
                return
            }

            let filter = SCContentFilter(desktopIndependentWindow: window)
            let config = SCStreamConfiguration()
            let scale = displayScaleForRect(window.frame)
            var pixelWidth = max(1.0, window.frame.width * scale)
            var pixelHeight = max(1.0, window.frame.height * scale)
            let longestSide = max(pixelWidth, pixelHeight)
            if longestSide > CGFloat(captureLimit) {
                let ratio = CGFloat(captureLimit) / longestSide
                pixelWidth *= ratio
                pixelHeight *= ratio
            }

            let targetWidth = max(1, Int(pixelWidth.rounded()))
            let targetHeight = max(1, Int(pixelHeight.rounded()))
            config.width = targetWidth
            config.height = targetHeight
            config.showsCursor = false
            config.scalesToFit = true

            let cgImage = try await SCScreenshotManager.captureImage(
                contentFilter: filter,
                configuration: config
            )

            let jpegImage = wantJpeg ? scaledForJPEG(cgImage, limit: clampedMaxDim) : nil
            let encodedJpeg = jpegImage.flatMap { encodeJPEG($0) }
            if wantJpeg && encodedJpeg == nil && !replyOCR {
                box.setError("Failed to encode captured window as JPEG.")
                return
            }

            let width = Int32(jpegImage?.width ?? cgImage.width)
            let height = Int32(jpegImage?.height ?? cgImage.height)
            // Preserve an available JPEG on OCR timeout and keep local OCR usable
            // even if the optional fallback image could not be encoded.
            if replyOCR && encodedJpeg != nil {
                box.setSuccess(jpeg: encodedJpeg, width: width, height: height, ocr: nil)
            }
            let text = wantOcr
                ? recognizeText(in: cgImage, maxChars: clampedMaxOcr, windowHeight: window.frame.height)
                : nil
            box.setSuccess(jpeg: encodedJpeg, width: width, height: height, ocr: text)
        } catch {
            box.setError(error.localizedDescription)
        }
    }

    let waitResult = semaphore.wait(timeout: .now() + .milliseconds(1500))
    let snap = box.snapshot()
    if waitResult == .timedOut && !snap.succeeded {
        resultPtr.pointee.error_message = duplicateCString("Timed out capturing focused window.")
        return resultPtr
    }

    if snap.succeeded {
        resultPtr.pointee.success = 1
        resultPtr.pointee.width = snap.width
        resultPtr.pointee.height = snap.height
        if let jpeg = snap.jpeg {
            resultPtr.pointee.jpeg_base64 = duplicateCString(jpeg)
        }
        if let ocr = snap.ocr {
            resultPtr.pointee.ocr_text = duplicateCString(ocr)
        }
    } else {
        resultPtr.pointee.error_message = duplicateCString(snap.error ?? "Window capture failed.")
    }
    return resultPtr
    #else
    resultPtr.pointee.error_message = duplicateCString("ScreenCaptureKit framework is not available in this SDK.")
    return resultPtr
    #endif
}

@_cdecl("window_context_ocr_jpeg_base64")
public func windowContextOcrJpegBase64(
    _ jpegBase64: UnsafePointer<CChar>,
    _ maxOcrChars: Int32
) -> UnsafeMutablePointer<WindowVisualCaptureResult> {
    let resultPtr = makeResult()
    let base64String = String(cString: jpegBase64)
    let clampedMaxOcr = maxOcrChars == 0 ? 0 : max(256, Int(maxOcrChars))

    guard let imageData = Data(base64Encoded: base64String) else {
        resultPtr.pointee.error_message = duplicateCString("Invalid base64 image payload.")
        return resultPtr
    }

    guard let source = CGImageSourceCreateWithData(imageData as CFData, nil),
          let cgImage = CGImageSourceCreateImageAtIndex(source, 0, nil)
    else {
        resultPtr.pointee.error_message = duplicateCString("Failed to decode JPEG image for OCR.")
        return resultPtr
    }

    resultPtr.pointee.success = 1
    resultPtr.pointee.width = Int32(cgImage.width)
    resultPtr.pointee.height = Int32(cgImage.height)
    if let ocrText = recognizeText(in: cgImage, maxChars: clampedMaxOcr) {
        resultPtr.pointee.ocr_text = duplicateCString(ocrText)
    }
    return resultPtr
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
