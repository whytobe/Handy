import AppKit
import CoreGraphics
import CoreImage
import Dispatch
import Foundation
import QuartzCore

private final class AudioLevelStore: @unchecked Sendable {
    static let shared = AudioLevelStore()
    private let lock = NSLock()
    private var targetLevel: Float = 0.0

    func set(_ value: Float) {
        let clamped = max(0.0, min(1.0, value))
        lock.lock()
        targetLevel = clamped
        lock.unlock()
    }

    func get() -> Float {
        lock.lock()
        let v = targetLevel
        lock.unlock()
        return v
    }

    func reset() {
        lock.lock()
        targetLevel = 0.0
        lock.unlock()
    }
}

private final class WindowGlowPanel: NSPanel {
    override var canBecomeKey: Bool { false }
    override var canBecomeMain: Bool { false }
}

private final class ConicRingLayer {
    let hostView: NSView
    let maskedContainer: CALayer
    let gradientLayer: CAGradientLayer
    let maskLayer: CAShapeLayer
    private let baseWidth: CGFloat
    private let baseOpacity: Float

    init(
        blurRadius: CGFloat?,
        lineWidth: CGFloat,
        opacity: Float,
        colors: [CGColor]
    ) {
        self.baseWidth = lineWidth
        self.baseOpacity = opacity

        let view = NSView(frame: .zero)
        view.wantsLayer = true
        view.autoresizingMask = [.width, .height]

        let rootLayer = view.layer ?? CALayer()
        rootLayer.masksToBounds = false
        rootLayer.opacity = opacity

        if let radius = blurRadius, let blur = CIFilter(name: "CIGaussianBlur") {
            blur.setDefaults()
            blur.setValue(radius, forKey: kCIInputRadiusKey)
            view.layerUsesCoreImageFilters = true
            rootLayer.filters = [blur]
        }

        view.layer = rootLayer

        let container = CALayer()
        container.masksToBounds = false

        let mask = CAShapeLayer()
        mask.fillColor = nil
        mask.strokeColor = NSColor.white.cgColor
        mask.lineWidth = lineWidth
        mask.lineJoin = .round
        mask.lineCap = .round

        let gradient = CAGradientLayer()
        gradient.type = .conic
        gradient.startPoint = CGPoint(x: 0.5, y: 0.5)
        gradient.endPoint = CGPoint(x: 0.5, y: 0.0)
        gradient.colors = colors
        gradient.locations = [0.0, 0.2, 0.4, 0.6, 0.8, 1.0]

        container.mask = mask
        container.addSublayer(gradient)
        rootLayer.addSublayer(container)

        self.hostView = view
        self.maskedContainer = container
        self.gradientLayer = gradient
        self.maskLayer = mask
    }

    func layout(bounds: CGRect, borderRect: CGRect, cornerRadius: CGFloat) {
        hostView.frame = bounds
        maskedContainer.frame = bounds
        maskLayer.frame = bounds

        let path = CGPath(
            roundedRect: borderRect,
            cornerWidth: cornerRadius,
            cornerHeight: cornerRadius,
            transform: nil
        )
        maskLayer.path = path

        let diameter = ceil(hypot(bounds.width, bounds.height))
        gradientLayer.bounds = CGRect(x: 0, y: 0, width: diameter, height: diameter)
        gradientLayer.position = CGPoint(x: bounds.midX, y: bounds.midY)
    }

    func startRotation(duration: CFTimeInterval) {
        let anim = CABasicAnimation(keyPath: "transform.rotation.z")
        anim.fromValue = 0.0
        anim.toValue = CGFloat.pi * 2.0
        anim.duration = duration
        anim.repeatCount = .infinity
        anim.isRemovedOnCompletion = false
        gradientLayer.removeAnimation(forKey: "glowRotation")
        gradientLayer.add(anim, forKey: "glowRotation")
    }

    func applyIntensity(widthDelta: CGFloat, opacityBoost: Float) {
        maskLayer.lineWidth = baseWidth + widthDelta
        hostView.layer?.opacity = min(1.0, baseOpacity + opacityBoost)
    }
}

private final class WindowGlowView: NSView {
    private let outerBloom: ConicRingLayer
    private let midHalo: ConicRingLayer
    private let crispRim: ConicRingLayer

    private var currentBorderRect: CGRect = .zero
    private var currentCornerRadius: CGFloat = 11.0
    private var isProcessingMode: Bool = false

    override init(frame frameRect: NSRect) {
        // Apple Intelligence / Gemini multi-color palette looping seamlessly
        let colors: [CGColor] = [
            NSColor(srgbRed: 0.220, green: 0.741, blue: 0.973, alpha: 1.0).cgColor, // #38BDF8
            NSColor(srgbRed: 0.388, green: 0.400, blue: 0.945, alpha: 1.0).cgColor, // #6366F1
            NSColor(srgbRed: 0.659, green: 0.333, blue: 0.969, alpha: 1.0).cgColor, // #A855F7
            NSColor(srgbRed: 0.925, green: 0.282, blue: 0.600, alpha: 1.0).cgColor, // #EC4899
            NSColor(srgbRed: 0.984, green: 0.443, blue: 0.522, alpha: 1.0).cgColor, // #FB7185
            NSColor(srgbRed: 0.220, green: 0.741, blue: 0.973, alpha: 1.0).cgColor, // #38BDF8
        ]

        self.outerBloom = ConicRingLayer(
            blurRadius: 12.0,
            lineWidth: 10.0,
            opacity: 0.60,
            colors: colors
        )
        self.midHalo = ConicRingLayer(
            blurRadius: 4.5,
            lineWidth: 5.0,
            opacity: 0.78,
            colors: colors
        )
        self.crispRim = ConicRingLayer(
            blurRadius: nil,
            lineWidth: 2.2,
            opacity: 0.95,
            colors: colors
        )

        super.init(frame: frameRect)
        wantsLayer = true
        layer?.masksToBounds = false

        addSubview(outerBloom.hostView)
        addSubview(midHalo.hostView)
        addSubview(crispRim.hostView)
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) {
        fatalError("init(coder:) has not been implemented")
    }

    func updateGeometry(borderRect: CGRect, cornerRadius: CGFloat) {
        currentBorderRect = borderRect
        currentCornerRadius = cornerRadius

        CATransaction.begin()
        CATransaction.setDisableActions(true)
        outerBloom.layout(bounds: bounds, borderRect: borderRect, cornerRadius: cornerRadius)
        midHalo.layout(bounds: bounds, borderRect: borderRect, cornerRadius: cornerRadius)
        crispRim.layout(bounds: bounds, borderRect: borderRect, cornerRadius: cornerRadius)
        CATransaction.commit()
    }

    func startAnimations(processing: Bool) {
        isProcessingMode = processing
        let duration: CFTimeInterval = processing ? 2.0 : 3.4
        outerBloom.startRotation(duration: duration)
        midHalo.startRotation(duration: duration)
        crispRim.startRotation(duration: duration)
    }

    func updateMode(processing: Bool) {
        guard isProcessingMode != processing else { return }
        startAnimations(processing: processing)
    }

    func applyVisualLevel(_ level: Float) {
        let clamped = CGFloat(max(0.0, min(1.0, level)))
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        outerBloom.applyIntensity(widthDelta: clamped * 6.0, opacityBoost: Float(clamped) * 0.35)
        midHalo.applyIntensity(widthDelta: clamped * 2.5, opacityBoost: Float(clamped) * 0.20)
        crispRim.applyIntensity(widthDelta: clamped * 0.8, opacityBoost: Float(clamped) * 0.05)
        CATransaction.commit()
    }
}

private final class WindowGlowController {
    static let shared = WindowGlowController()

    private let glowSpread: CGFloat = 24.0
    private var panel: WindowGlowPanel?
    private var glowView: WindowGlowView?
    private var timer: Timer?

    private var targetPid: Int32 = 0
    private var targetWindowID: CGWindowID = 0
    private var lastWindowCocoaRect: CGRect = .zero
    private var isProcessing: Bool = false
    private var smoothedLevel: Float = 0.0
    private var generation: UInt64 = 0
    private var isVisible: Bool = false
    private var phaseStartTime: CFTimeInterval = CACurrentMediaTime()

    private init() {}

    func show(pid: Int32, preferredWindowID: UInt32, processing: Bool) {
        generation &+= 1
        targetPid = pid
        targetWindowID = CGWindowID(preferredWindowID)
        isProcessing = processing
        phaseStartTime = CACurrentMediaTime()
        if !isVisible {
            smoothedLevel = 0.0
        }

        ensurePanel()
        guard let panel = panel, let glowView = glowView else { return }

        guard let target = resolveWindowBounds() else {
            hide()
            return
        }

        targetWindowID = target.windowID
        applyPanelBounds(for: target.cocoaRect)

        if !isVisible {
            panel.alphaValue = 0.0
            panel.orderFrontRegardless()
            glowView.startAnimations(processing: processing)
            isVisible = true

            NSAnimationContext.runAnimationGroup { ctx in
                ctx.duration = 0.18
                ctx.timingFunction = CAMediaTimingFunction(name: .easeOut)
                panel.animator().alphaValue = 1.0
            }
        } else {
            panel.orderFrontRegardless()
            glowView.updateMode(processing: processing)
        }

        startTimer()
    }

    func setProcessing() {
        guard isVisible else { return }
        isProcessing = true
        phaseStartTime = CACurrentMediaTime()
        glowView?.updateMode(processing: true)
    }

    func hide() {
        generation &+= 1
        let expectedGen = generation
        stopTimer()
        AudioLevelStore.shared.reset()
        smoothedLevel = 0.0

        guard let panel = panel, isVisible else {
            isVisible = false
            return
        }
        isVisible = false

        NSAnimationContext.runAnimationGroup(
            { ctx in
                ctx.duration = 0.22
                ctx.timingFunction = CAMediaTimingFunction(name: .easeIn)
                panel.animator().alphaValue = 0.0
            },
            completionHandler: { [weak self] in
                DispatchQueue.main.async {
                    guard let self = self, self.generation == expectedGen, !self.isVisible else {
                        return
                    }
                    self.panel?.orderOut(nil)
                }
            }
        )
    }

    private func ensurePanel() {
        if panel != nil { return }

        let newPanel = WindowGlowPanel(
            contentRect: NSRect(x: 0, y: 0, width: 200, height: 200),
            styleMask: [.borderless, .nonactivatingPanel],
            backing: .buffered,
            defer: false
        )
        newPanel.isFloatingPanel = true
        newPanel.becomesKeyOnlyIfNeeded = false
        newPanel.level = .floating
        newPanel.backgroundColor = .clear
        newPanel.isOpaque = false
        newPanel.hasShadow = false
        newPanel.ignoresMouseEvents = true
        newPanel.sharingType = .none
        newPanel.hidesOnDeactivate = false
        newPanel.collectionBehavior = [
            .canJoinAllSpaces,
            .fullScreenAuxiliary,
            .transient,
            .ignoresCycle,
            .stationary,
        ]

        let contentView = WindowGlowView(frame: NSRect(x: 0, y: 0, width: 200, height: 200))
        newPanel.contentView = contentView

        self.panel = newPanel
        self.glowView = contentView
    }

    private func startTimer() {
        if timer != nil { return }
        let t = Timer(timeInterval: 1.0 / 30.0, repeats: true) { [weak self] _ in
            self?.tick()
        }
        RunLoop.main.add(t, forMode: .common)
        timer = t
    }

    private func stopTimer() {
        timer?.invalidate()
        timer = nil
    }

    private func tick() {
        guard isVisible, let glowView = glowView else { return }

        if let resolved = resolveWindowBounds() {
            targetWindowID = resolved.windowID
            if !rectsAlmostEqual(resolved.cocoaRect, lastWindowCocoaRect) {
                applyPanelBounds(for: resolved.cocoaRect)
            }
        }

        if isProcessing {
            let elapsed = CACurrentMediaTime() - phaseStartTime
            let wave = Float(0.5 + 0.5 * sin(elapsed * 4.2))
            glowView.applyVisualLevel(0.28 + 0.52 * wave)
        } else {
            let target = AudioLevelStore.shared.get()
            smoothedLevel = smoothedLevel * 0.72 + target * 0.28
            glowView.applyVisualLevel(smoothedLevel)
        }
    }

    private func rectsAlmostEqual(_ a: CGRect, _ b: CGRect) -> Bool {
        return abs(a.origin.x - b.origin.x) < 0.5
            && abs(a.origin.y - b.origin.y) < 0.5
            && abs(a.size.width - b.size.width) < 0.5
            && abs(a.size.height - b.size.height) < 0.5
    }

    private func applyPanelBounds(for cocoaRect: CGRect) {
        guard let panel = panel, let glowView = glowView else { return }
        lastWindowCocoaRect = cocoaRect

        let fullscreenScreen = bestScreen(for: cocoaRect).flatMap { screen -> NSScreen? in
            let matchesWidth = abs(cocoaRect.width - screen.frame.width) <= 4.0
            let matchesHeight = abs(cocoaRect.height - screen.frame.height) <= 4.0
            return (matchesWidth && matchesHeight) ? screen : nil
        }

        let panelFrame: NSRect
        let borderRect: CGRect
        let cornerRadius: CGFloat

        if let screen = fullscreenScreen {
            panelFrame = screen.frame
            let viewBounds = CGRect(origin: .zero, size: panelFrame.size)
            borderRect = viewBounds.insetBy(dx: 1.5, dy: 1.5)
            cornerRadius = 0.0
        } else {
            panelFrame = cocoaRect.insetBy(dx: -glowSpread, dy: -glowSpread)
            let viewBounds = CGRect(origin: .zero, size: panelFrame.size)
            borderRect = viewBounds.insetBy(dx: glowSpread, dy: glowSpread)
            cornerRadius = 11.0
        }

        panel.setFrame(panelFrame, display: true)
        glowView.frame = CGRect(origin: .zero, size: panelFrame.size)
        glowView.updateGeometry(borderRect: borderRect, cornerRadius: cornerRadius)
    }

    private func bestScreen(for cocoaRect: CGRect) -> NSScreen? {
        var best: NSScreen?
        var bestArea: CGFloat = 0.0
        for screen in NSScreen.screens {
            let intersection = screen.frame.intersection(cocoaRect)
            if !intersection.isNull {
                let area = intersection.width * intersection.height
                if area > bestArea {
                    bestArea = area
                    best = screen
                }
            }
        }
        return best ?? NSScreen.screens.first
    }

    private func quartzToCocoa(_ cgRect: CGRect) -> CGRect {
        let primaryHeight = NSScreen.screens.first?.frame.height ?? 0.0
        let cocoaY = primaryHeight - cgRect.origin.y - cgRect.size.height
        return CGRect(
            x: cgRect.origin.x,
            y: cocoaY,
            width: cgRect.size.width,
            height: cgRect.size.height
        )
    }

    private func resolveWindowBounds() -> (windowID: CGWindowID, cocoaRect: CGRect)? {
        if targetWindowID != 0 {
            if let infoList = CGWindowListCopyWindowInfo(
                [.optionIncludingWindow],
                targetWindowID
            ) as? [[String: Any]],
                let info = infoList.first,
                let rect = extractValidWindowRect(info)
            {
                return (targetWindowID, quartzToCocoa(rect))
            }
        }

        guard targetPid > 0,
              let infoList = CGWindowListCopyWindowInfo(
                  [.optionOnScreenOnly, .excludeDesktopElements],
                  kCGNullWindowID
              ) as? [[String: Any]]
        else {
            return nil
        }

        for info in infoList {
            guard let ownerPid = info[kCGWindowOwnerPID as String] as? Int32,
                  ownerPid == targetPid,
                  let layer = info[kCGWindowLayer as String] as? Int,
                  layer == 0,
                  let windowNum = info[kCGWindowNumber as String] as? UInt32,
                  let rect = extractValidWindowRect(info)
            else {
                continue
            }
            return (CGWindowID(windowNum), quartzToCocoa(rect))
        }

        return nil
    }

    private func extractValidWindowRect(_ info: [String: Any]) -> CGRect? {
        if let onscreen = info[kCGWindowIsOnscreen as String] as? Bool, !onscreen {
            return nil
        }
        guard let boundsDict = info[kCGWindowBounds as String] as? NSDictionary,
              let rect = CGRect(dictionaryRepresentation: boundsDict),
              rect.width >= 50.0,
              rect.height >= 50.0
        else {
            return nil
        }
        return rect
    }
}

@_cdecl("window_glow_show")
public func windowGlowShow(
    _ pid: Int32,
    _ preferredWindowID: UInt32,
    _ isProcessing: Int32
) {
    let processing = isProcessing != 0
    DispatchQueue.main.async {
        WindowGlowController.shared.show(
            pid: pid,
            preferredWindowID: preferredWindowID,
            processing: processing
        )
    }
}

@_cdecl("window_glow_set_processing")
public func windowGlowSetProcessing() {
    DispatchQueue.main.async {
        WindowGlowController.shared.setProcessing()
    }
}

@_cdecl("window_glow_set_audio_level")
public func windowGlowSetAudioLevel(_ level: Float) {
    AudioLevelStore.shared.set(level)
}

@_cdecl("window_glow_hide")
public func windowGlowHide() {
    DispatchQueue.main.async {
        WindowGlowController.shared.hide()
    }
}
