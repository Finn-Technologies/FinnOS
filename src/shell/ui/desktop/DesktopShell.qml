import QtQuick
import FinnUI 1.0
import FinnShell 1.0

// Desktop Form-Factor Containment (Plasma-style + 1:1 Figma FinnOS - Abhi):
// - Centered 4-pill frosted glass bottom dock (713x44, y=height-59)
// - Full-screen Home, Spotlight Search (300x44 + 350x228),
//   Control Center (444x300), and Window Overview popovers.
Item {
    id: root
    anchors.fill: parent

    // Fixed right-edge anchor matching dock_rule.hpp so opening new apps expands
    // the dock strictly to the left without shifting Search/Home/Overview,
    // Hardware, or Date/Time pills.
    // Divide FinnTheme.scale by ShellCorona.outputScaleRatio (output_h / shell_h)
    // so wp_fractional_scale_v1 never double-scales the dock/popovers.
    readonly property real windowScale: Math.max(0.5, ShellCorona.outputScaleRatio)
    readonly property real effectiveScale: FinnTheme.scale / windowScale
    // Clamp dock and popover scales so they never overflow the display width or
    // height even at 250%-300% scale on smaller outputs, and animate smoothly.
    readonly property real dockMargin: 12 / windowScale
    readonly property real dockScaleLimit: Math.max(1, width - 2 * dockMargin) / Math.max(dockBaseTotalW, dock.width)
    property real animatedDockScale: Math.min(effectiveScale, dockScaleLimit)
    readonly property real uiScale: Math.min(animatedDockScale, dockScaleLimit)
    Behavior on animatedDockScale {
        enabled: !FinnTheme.reducedMotion
        NumberAnimation { duration: 240; easing.type: Easing.OutQuint }
    }
    readonly property real targetPopoverScale: Math.min(
        effectiveScale,
        Math.max(0.5 / windowScale, (width - 32 / windowScale) / 600.0),
        Math.max(0.5 / windowScale, (height - unifiedTaskbar.barHeight - 48 / windowScale) / 480.0))
    property real popoverScale: targetPopoverScale
    Behavior on popoverScale {
        enabled: !FinnTheme.reducedMotion
        NumberAnimation { duration: 240; easing.type: Easing.OutQuint }
    }
    readonly property real popoverGap: Math.round(15 * root.uiScale)
    readonly property int dockRightGroupW: 130 + 15 + (ShellCorona.batteryAvailable ? 164 : 130) + 15 + 154
    readonly property int dockBaseTotalW: 254 + 15 + dockRightGroupW
    readonly property real dockRightEdge: Math.min(width - dockMargin, Math.round(width / 2 + (dockRightGroupW - 65) * uiScale))

    // Click outside open popover to dismiss cleanly
    MouseArea {
        anchors.fill: parent
        enabled: ShellCorona.activePanel.length > 0 || dock.contextAppId.length > 0
        onClicked: {
            dock.closeContextMenu()
            desktopContextMenu.close()
            ShellCorona.closePanels()
        }
    }

    Connections {
        target: ShellCorona
        function onDesktopContextMenuRequested(cx, cy) {
            dock.closeContextMenu()
            desktopContextMenu.openAt(cx, cy, [
                { id: "files", label: qsTranslate("FinnOS", "Open Files"), icon: "folder" },
                { id: "terminal", label: qsTranslate("FinnOS", "Open Terminal"), icon: "terminal" },
                { separator: true },
                { id: "wallpaper", label: qsTranslate("FinnOS", "Change Wallpaper…"), icon: "image" },
                { id: "display", label: qsTranslate("FinnOS", "Display Settings…"), icon: "desktop" },
                { id: "settings", label: qsTranslate("FinnOS", "System Settings…"), icon: "cog" },
                { separator: true },
                { id: "lock", label: qsTranslate("FinnOS", "Lock Screen"), icon: "lock" }
            ])
        }
        function onPanelChanged() {
            if (ShellCorona.activePanel !== "dock-menu") dock.contextAppId = ""
            if (ShellCorona.activePanel !== "desktop-menu" && desktopContextMenu.opened) {
                desktopContextMenu.close()
            }
        }
    }

    FinnContextMenu {
        id: desktopContextMenu
        z: 45
        scaleFactor: root.popoverScale
        onTriggered: function(itemId) {
            ShellCorona.closePanels()
            if (itemId === "files") ShellCorona.launchApp("files")
            else if (itemId === "terminal") ShellCorona.launchApp("terminal")
            else if (itemId === "wallpaper") ShellCorona.openSettings("appearance")
            else if (itemId === "display") ShellCorona.openSettings("display")
            else if (itemId === "settings") ShellCorona.openSettings("")
            else if (itemId === "lock") ShellCorona.lockNow()
        }
        onClosed: {
            if (ShellCorona.activePanel === "desktop-menu") {
                ShellCorona.closePanels()
            }
        }
    }

    // macOS global menu bar: only present while a finn-darwin window is
    // focused (its height collapses to zero otherwise).
    MacOSMenuBar {
        scaleFactor: root.uiScale
    }

    // Keep the taskbar above Home so its button also dismisses the grid.
    HomeMenuPopover {
        id: homeMenu
        anchors.fill: parent
        outputScale: root.effectiveScale
        dockTop: unifiedTaskbar.y
        shown: ShellCorona.activePanel === "home"
        z: 20
    }

    // Spotlight Search Popover (Figma 4:226 / 5:16 + 5:2 centered, scaled)
    SpotlightPopover {
        id: spotlight
        anchors.horizontalCenter: parent.horizontalCenter
        readonly property int topClearance: ShellCorona.hasNotch ? Math.max(24, ShellCorona.notchHeight + 8) : 24
        y: Math.max(topClearance, Math.min(Math.round(parent.height * 0.30),
            Math.max(topClearance, unifiedTaskbar.y - root.popoverGap - height * root.popoverScale)))
        presentationScale: root.popoverScale
        transformOrigin: Item.Top
        shown: ShellCorona.activePanel === "search"
        z: 20
    }

    // Control Center Popover (Figma 11:19 / 11:216: 444x300 aligned right of dock, scaled)
    ControlCenterPopover {
        id: controlCenter
        x: Math.min(parent.width - 16, Math.max(16 + width * root.popoverScale, unifiedTaskbar.restRight)) - width
        anchors.bottom: unifiedTaskbar.top
        anchors.bottomMargin: root.popoverGap
        presentationScale: root.popoverScale
        transformOrigin: Item.BottomRight
        shown: ShellCorona.activePanel === "control"
        z: 20
    }

    // Notification Center Popover (380x440 aligned right of dock, scaled)
    NotificationCenterPopover {
        id: notificationCenter
        x: Math.min(parent.width - 16, Math.max(16 + width * root.popoverScale, unifiedTaskbar.restRight)) - width
        anchors.bottom: unifiedTaskbar.top
        anchors.bottomMargin: root.popoverGap
        presentationScale: root.popoverScale
        transformOrigin: Item.BottomRight
        shown: ShellCorona.activePanel === "notifications"
        z: 20
    }

    // Open Windows Overview Popover (scaled above taskbar)
    OverviewPopover {
        id: overview
        anchors.horizontalCenter: parent.horizontalCenter
        anchors.bottom: unifiedTaskbar.top
        anchors.bottomMargin: Math.round(12 * root.uiScale)
        presentationScale: root.popoverScale
        transformOrigin: Item.Bottom
        shown: ShellCorona.activePanel === "windows"
        z: 20
    }

    // Unified liquid taskbar surface: once the four pills stretch together and
    // kiss (dockProgress >= 0.32..0.42), this single glass capsule takes over
    // seamlessly at the exact pill-row bounds and expands smoothly to fill the
    // bottom edge of the display (and reverses cleanly when undocking).
    FinnGlassPanel {
        id: unifiedTaskbar
        readonly property real scaledW: dock.width * root.uiScale
        readonly property real restLeft: dock.x + (dock.width - scaledW) / 2.0
        readonly property real restRight: restLeft + scaledW
        readonly property real floatMargin: Math.round(15 * root.uiScale)
        readonly property real dockedBarHeight: ShellCorona.dockedBarHeight
        readonly property real floatingBarHeight: 44 * root.uiScale
        readonly property real barHeight: floatingBarHeight + (dockedBarHeight - floatingBarHeight) * dock.expandT
        readonly property real barBottom: (parent.height - floatMargin) + floatMargin * dock.expandT
        readonly property real barCenterY: barBottom - barHeight / 2.0
        x: restLeft * (1.0 - dock.expandT)
        width: Math.max(0, restRight + (parent.width - restRight) * dock.expandT - x)
        height: barHeight
        y: Math.max(0, barBottom - barHeight)
        radius: FinnTheme.radiusLg * root.uiScale * (1.0 - dock.expandT)
        shadow: false
        fillColor: dock.pillFill
        borderWidth: FinnTheme.highContrast ? 1 : 0
        specularRim: false
        backdropBlur: !ShellCorona.waylandSession
        z: 29
        visible: opacity > 0.01
        opacity: dock.fuseBlend
    }

    // Exact 4-Pill Glass Dock (Figma 4:58: 713x44 resting, expands strictly left).
    // Uses Item.Center transformOrigin so its visual center stays locked to
    // unifiedTaskbar.barCenterY at every scale and expandT (floating or docked).
    DesktopDock {
        id: dock
        glassTop: unifiedTaskbar.y
        scale: root.uiScale
        transformOrigin: Item.Center
        // The anchor and edge margin apply to the transformed row.
        x: Math.max(root.dockMargin, root.dockRightEdge - width * scale) - width * (1 - scale) / 2
        y: unifiedTaskbar.barCenterY - height / 2.0
        z: 30
    }
}
