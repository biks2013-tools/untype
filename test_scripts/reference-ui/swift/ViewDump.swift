import AppKit

/// `--dump-views <file>`: the NSView tree of every shown window at capture time, one line per
/// view. Frames are in window coordinates with a top-left origin, in points.
@MainActor
enum ViewDump {
    static func srgb(_ color: NSColor?) -> String {
        guard let c = color?.usingColorSpace(.sRGB) else { return "-" }
        return String(format: "srgb(%.4f,%.4f,%.4f,%.4f)", c.redComponent, c.greenComponent, c.blueComponent, c.alphaComponent)
    }

    static func rect(_ r: NSRect) -> String {
        String(format: "%g %g %g %g", r.origin.x, r.origin.y, r.size.width, r.size.height)
    }

    static func insets(_ i: NSEdgeInsets) -> String {
        String(format: "t%g l%g b%g r%g", i.top, i.left, i.bottom, i.right)
    }

    static func quote(_ s: String) -> String {
        "\"" + s.replacingOccurrences(of: "\n", with: "\\n") + "\""
    }

    static func describe(_ window: NSWindow, role: String, appearance: NSAppearance?) -> [String] {
        var lines: [String] = []
        let frame = window.frame
        let layout = window.contentLayoutRect
        let content = window.contentView?.frame ?? .zero
        var background = "-"
        (window.effectiveAppearance).performAsCurrentDrawingAppearance {
            background = srgb(window.backgroundColor)
        }
        lines.append("WINDOW \(window.windowNumber) role=\(role) class=\(type(of: window)) title=\(quote(window.title)) frame=[\(rect(frame))] contentView=[\(rect(content))] contentLayoutRect=[\(rect(layout))] titlebarHeight=\(frame.height - layout.height) styleMask=\(window.styleMask.rawValue) level=\(window.level.rawValue) collectionBehavior=\(window.collectionBehavior.rawValue) key=\(window.isKeyWindow) main=\(window.isMainWindow) opaque=\(window.isOpaque) hasShadow=\(window.hasShadow) backgroundColor=\(background) appearance=\(window.effectiveAppearance.name.rawValue) minSize=[\(window.contentMinSize.width) \(window.contentMinSize.height)] firstResponder=\(window.firstResponder.map { String(describing: type(of: $0)) } ?? "-")")
        // The frame view (title bar included) is the root, so that title-bar views are listed too.
        if let root = window.contentView?.superview ?? window.contentView {
            window.effectiveAppearance.performAsCurrentDrawingAppearance {
                walk(root, depth: 0, window: window, into: &lines)
            }
        }
        return lines
    }

    static func walk(_ view: NSView, depth: Int, window: NSWindow, into lines: inout [String]) {
        let inWindow = view.convert(view.bounds, to: nil)
        let top = window.frame.height - inWindow.maxY
        var line = String(repeating: "  ", count: depth)
        line += "\(depth) \(type(of: view)) [\(String(format: "%g %g %g %g", inWindow.minX, top, inWindow.width, inWindow.height))] hidden=\(view.isHidden)"
        if view.alphaValue != 1 { line += " alpha=\(view.alphaValue)" }
        if let tip = view.toolTip { line += " toolTip=\(quote(tip))" }
        if let layer = view.layer, layer.cornerRadius != 0 { line += " layerCornerRadius=\(layer.cornerRadius)" }
        if let control = view as? NSControl {
            line += " controlSize=\(control.controlSize.rawValue) font=\(control.font.map { "\($0.fontName) \($0.pointSize)" } ?? "-") enabled=\(control.isEnabled) alignmentRectInsets=[\(insets(control.alignmentRectInsets))] cell=\(control.cell.map { String(describing: type(of: $0)) } ?? "-") intrinsic=[\(control.intrinsicContentSize.width) \(control.intrinsicContentSize.height)] fitting=[\(control.fittingSize.width) \(control.fittingSize.height)]"
        }
        if let button = view as? NSButton {
            line += " bezelStyle=\(button.bezelStyle.rawValue) bordered=\(button.isBordered) state=\(button.state.rawValue) title=\(quote(button.title)) keyEquivalent=\(quote(button.keyEquivalent)) bezelColor=\(srgb(button.bezelColor)) contentTintColor=\(srgb(button.contentTintColor)) imagePosition=\(button.imagePosition.rawValue) hasImage=\(button.image != nil)"
            if let cell = button.cell as? NSButtonCell { line += " showsBorderOnlyWhileMouseInside=\(cell.showsBorderOnlyWhileMouseInside)" }
        }
        if let popup = view as? NSPopUpButton {
            line += " pullsDown=\(popup.pullsDown) selected=\(popup.indexOfSelectedItem) items=[\(popup.itemTitles.map(quote).joined(separator: ","))] arrowPosition=\((popup.cell as? NSPopUpButtonCell)?.arrowPosition.rawValue ?? 999)"
        }
        if let field = view as? NSTextField {
            line += " string=\(quote(field.stringValue)) bezelStyle=\(field.bezelStyle.rawValue) bordered=\(field.isBordered) bezeled=\(field.isBezeled) drawsBackground=\(field.drawsBackground) backgroundColor=\(srgb(field.backgroundColor)) textColor=\(srgb(field.textColor)) alignment=\(field.alignment.rawValue) placeholder=\(quote(field.placeholderString ?? field.placeholderAttributedString?.string ?? "")) editable=\(field.isEditable) selectable=\(field.isSelectable) secure=\(field is NSSecureTextField) lineBreak=\(field.lineBreakMode.rawValue) maxLines=\(field.maximumNumberOfLines) focusRingType=\(field.focusRingType.rawValue)"
        }
        if let toggle = view as? NSSwitch {
            line += " state=\(toggle.state.rawValue)"
        }
        if let stepper = view as? NSStepper {
            line += " min=\(stepper.minValue) max=\(stepper.maxValue) increment=\(stepper.increment) value=\(stepper.doubleValue) wraps=\(stepper.valueWraps) autorepeat=\(stepper.autorepeat)"
        }
        if let segmented = view as? NSSegmentedControl {
            let labels = (0..<segmented.segmentCount).map { quote(segmented.label(forSegment: $0) ?? "") + ":" + String(format: "%g", segmented.width(forSegment: $0)) }
            line += " segmentStyle=\(segmented.segmentStyle.rawValue) selected=\(segmented.selectedSegment) segments=[\(labels.joined(separator: ","))] distribution=\(segmented.segmentDistribution.rawValue)"
        }
        if let progress = view as? NSProgressIndicator {
            line += " style=\(progress.style.rawValue) indeterminate=\(progress.isIndeterminate) controlSize=\(progress.controlSize.rawValue) value=\(progress.doubleValue) min=\(progress.minValue) max=\(progress.maxValue)"
        }
        if let scroll = view as? NSScrollView {
            line += " contentOrigin=[\(scroll.contentView.bounds.origin.x) \(scroll.contentView.bounds.origin.y)] clip=[\(scroll.contentView.bounds.width) \(scroll.contentView.bounds.height)] document=[\(scroll.documentView?.frame.width ?? 0) \(scroll.documentView?.frame.height ?? 0)] scrollerStyle=\(scroll.scrollerStyle.rawValue) hasVertical=\(scroll.hasVerticalScroller) hasHorizontal=\(scroll.hasHorizontalScroller) autohides=\(scroll.autohidesScrollers) drawsBackground=\(scroll.drawsBackground) contentInsets=[\(insets(scroll.contentInsets))] elasticity=\(scroll.verticalScrollElasticity.rawValue)"
        }
        if let scroller = view as? NSScroller {
            line += " scrollerStyle=\(scroller.scrollerStyle.rawValue) knobProportion=\(scroller.knobProportion) value=\(scroller.doubleValue)"
        }
        if let text = view as? NSTextView {
            line += " font=\(text.font.map { "\($0.fontName) \($0.pointSize)" } ?? "-") editable=\(text.isEditable) selectable=\(text.isSelectable) drawsBackground=\(text.drawsBackground) backgroundColor=\(srgb(text.backgroundColor)) textColor=\(srgb(text.textColor)) inset=[\(text.textContainerInset.width) \(text.textContainerInset.height)] linePadding=\(text.textContainer?.lineFragmentPadding ?? -1) length=\(text.string.count) richText=\(text.isRichText)"
        }
        if let effect = view as? NSVisualEffectView {
            line += " material=\(effect.material.rawValue) blending=\(effect.blendingMode.rawValue) state=\(effect.state.rawValue) emphasized=\(effect.isEmphasized)"
        }
        if let box = view as? NSBox {
            line += " boxType=\(box.boxType.rawValue) fill=\(srgb(box.fillColor)) border=\(srgb(box.borderColor)) cornerRadius=\(box.cornerRadius)"
        }
        if let table = view as? NSTableView {
            line += " rows=\(table.numberOfRows) rowHeight=\(table.rowHeight) style=\(table.style.rawValue) effectiveStyle=\(table.effectiveStyle.rawValue) selectedRow=\(table.selectedRow) intercell=[\(table.intercellSpacing.width) \(table.intercellSpacing.height)] backgroundColor=\(srgb(table.backgroundColor)) selectionHighlight=\(table.selectionHighlightStyle.rawValue)"
        }
        lines.append(line)
        for sub in view.subviews {
            walk(sub, depth: depth + 1, window: window, into: &lines)
        }
    }
}
