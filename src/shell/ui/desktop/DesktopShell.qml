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

    // Click outside open popover to dismiss cleanly
    MouseArea {
        anchors.fill: parent
        enabled: ShellCorona.activePanel.length > 0
        onClicked: ShellCorona.closePanels()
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

    // Unified taskbar surface: while the dock is docked, this single glass
    // panel spans the display edge to edge, behind the dock items (whose own
    // pill backgrounds fade out in that state). Its height is the pill row
    // plus 4px of breathing room above and below, and it slides down with the
    // row, so the items are always inside the glass and its bottom edge lands
    // flush on the display edge.
    FinnGlassPanel {
        id: unifiedTaskbar
        anchors.left: parent.left
        anchors.right: parent.right
        y: dock.y - dock.dockInset
        height: dock.height + 2 * dock.dockInset
        radius: 0
        shadow: false
        borderWidth: 0.5
        backdropBlur: !ShellCorona.waylandSession
        z: 29
        visible: opacity > 0.01
        opacity: dock.unifyProgress
    }

    // Exact 4-Pill Glass Dock (Figma 4:58: 713x44 at bottom-center, 15px margin).
    // Docked, it slides down to a 4px tuck-in inside the unified bar so its
    // bottom edge meets the display.
    DesktopDock {
        id: dock
        anchors.horizontalCenter: parent.horizontalCenter
        y: parent.height - height - (unified ? dockInset : 15)
        z: 30

        Behavior on y {
            enabled: !FinnTheme.reducedMotion
            NumberAnimation { duration: 180; easing.type: Easing.OutCubic }
        }
    }
}
