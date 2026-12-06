import QtQuick
import FinnUI 1.0
import FinnShell 1.0

// Desktop Form-Factor Containment (Plasma-style + 1:1 Figma FinnOS - Abhi):
// - Centered 4-pill frosted glass bottom dock (713x44, y=height-59)
// - Home Menu (585x460), Spotlight Search (300x44 + 350x228),
//   Control Center (444x300), and Window Overview popovers.
Item {
    id: root
    anchors.fill: parent

    // Fixed right-edge anchor matching dock_rule.hpp so opening new apps expands
    // the dock strictly to the left without shifting Search/Home/Overview,
    // Hardware, or Date/Time pills.
    readonly property real uiScale: FinnTheme.scale
    readonly property int dockRightGroupW: 130 + 15 + (ShellCorona.batteryAvailable ? 164 : 130) + 15 + 154
    readonly property int dockBaseTotalW: 254 + 15 + dockRightGroupW
    readonly property int dockRightEdge: Math.round((width + dockBaseTotalW) / 2)

    // Click outside open popover to dismiss cleanly
    MouseArea {
        anchors.fill: parent
        enabled: ShellCorona.activePanel.length > 0 || dock.contextAppId.length > 0
        onClicked: {
            dock.closeContextMenu()
            ShellCorona.closePanels()
        }
    }

    // Home Menu Popover (Figma 4:24 / 4:60: 585x460, 15px above dock)
    HomeMenuPopover {
        id: homeMenu
        anchors.horizontalCenter: parent.horizontalCenter
        anchors.bottom: dock.top
        anchors.bottomMargin: 15
        shown: ShellCorona.activePanel === "home"
        z: 20
    }

    // Spotlight Search Popover (Figma 4:226 / 5:16 + 5:2 centered)
    SpotlightPopover {
        id: spotlight
        anchors.horizontalCenter: parent.horizontalCenter
        y: Math.max(96, Math.round(parent.height * 0.28))
        shown: ShellCorona.activePanel === "search"
        z: 20
    }

    // Control Center Popover (Figma 11:19 / 11:216: 444x300 aligned right of dock, 15px gap above dock)
    ControlCenterPopover {
        id: controlCenter
        x: Math.min(parent.width - width - 16, Math.max(16, dock.x + dock.width - width))
        anchors.bottom: dock.top
        anchors.bottomMargin: 15
        shown: ShellCorona.activePanel === "control"
        z: 20
    }

    // Notification Center Popover (380x440 aligned right of dock, 15px gap above dock)
    NotificationCenterPopover {
        id: notificationCenter
        x: Math.min(parent.width - width - 16, Math.max(16, dock.x + dock.width - width))
        anchors.bottom: dock.top
        anchors.bottomMargin: 15
        shown: ShellCorona.activePanel === "notifications"
        z: 20
    }

    // Open Windows Overview Popover
    OverviewPopover {
        id: overview
        anchors.horizontalCenter: parent.horizontalCenter
        anchors.bottom: dock.top
        anchors.bottomMargin: 12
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
        readonly property real barBottom: (parent.height - 15) + 15 * dock.expandT
        x: restLeft * (1.0 - dock.expandT)
        width: Math.max(0, restRight + (parent.width - restRight) * dock.expandT - x)
        height: Math.round((44 + 8 * dock.expandT) * root.uiScale)
        y: Math.max(0, barBottom - height)
        radius: FinnTheme.radiusLg * root.uiScale * (1.0 - dock.expandT)
        shadow: false
        borderWidth: 0.75 - 0.25 * dock.expandT
        backdropBlur: !ShellCorona.waylandSession
        z: 29
        visible: opacity > 0.01
        opacity: dock.fuseBlend
    }

    // Exact 4-Pill Glass Dock (Figma 4:58: 713x44 resting, expands strictly left).
    // Driven by the single dock.expandT curve so items stay vertically centered
    // inside the morphing glass bar with zero drift.
    DesktopDock {
        id: dock
        scale: uiScale
        transformOrigin: Item.BottomCenter
        x: Math.max(12, root.dockRightEdge - width)
        y: (parent.height - height - 15) + 11 * expandT
        z: 30
        Behavior on scale {
            enabled: !FinnTheme.reducedMotion
            NumberAnimation { duration: 260; easing.type: Easing.OutQuint }
        }
    }
}
