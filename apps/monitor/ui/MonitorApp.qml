import QtQuick
import QtQuick.Layouts
import FinnUI 1.0
import FinnMonitor 1.0

// Monitor — Apple Activity Monitor-inspired system telemetry and process viewer.
// Quiet tonal hierarchy, single system accent, tabular figures, adaptive layout.
FinnApplicationWindow {
    id: win
    width: FinnLaunchWidth > 0 ? FinnLaunchWidth : 940
    height: FinnLaunchHeight > 0 ? FinnLaunchHeight : 600
    appTitle: qsTranslate("FinnOS", "Monitor")
    pageTitle: activeNavId === "overview" ? qsTranslate("FinnOS", "Overview") : qsTranslate("FinnOS", "Processes")
    activeNavId: "overview"
    mobileDetailOpen: true

    property int selectedPid: -1

    navItems: [
        { id: "overview", label: qsTranslate("FinnOS", "Overview"), icon: "activity", section: "monitor" },
        { id: "processes", label: qsTranslate("FinnOS", "Processes"), icon: "cpu", section: "monitor" }
    ]

    onSidebarSearchTextChanged: MonitorCtrl.filterText = sidebarSearchText

    Connections {
        target: MonitorCtrl
        function onToastRequested(msg, sev) { win.showToast(msg, sev) }
    }

    headerActions: [
        Text {
            text: qsTranslate("FinnOS", "%1 processes").arg(MonitorCtrl.processCount)
            color: FinnTheme.mute
            font.family: FinnTheme.fontMono
            font.pixelSize: 11
            height: 28
            verticalAlignment: Text.AlignVCenter
        },
        FinnIconButton {
            iconName: "refresh"
            buttonSize: 28
            iconSize: 14
            onClicked: MonitorCtrl.sampleNow()
        }
    ]

    // ── OVERVIEW ────────────────────────────────────────────────────────────
    Flickable {
        id: overview
        visible: win.activeNavId === "overview"
        anchors.fill: parent
        clip: true
        contentWidth: width
        contentHeight: overviewCol.implicitHeight + 8
        boundsBehavior: Flickable.StopAtBounds

        readonly property bool compact: width < 560

        ColumnLayout {
            id: overviewCol
            width: overview.width
            spacing: 14

            // Primary telemetry row: CPU Sparkline + Memory & System summary
            GridLayout {
                Layout.fillWidth: true
                columns: overview.compact ? 1 : 2
                columnSpacing: 12
                rowSpacing: 12

                // CPU Card
                FinnCard {
                    Layout.fillWidth: true
                    Layout.preferredWidth: overview.compact ? overview.width : overview.width * 0.56
                    Layout.preferredHeight: overview.compact ? 176 : 196
                    radius: FinnTheme.radiusMd

                    ColumnLayout {
                        anchors.fill: parent
                        anchors.margins: 16
                        spacing: 10

                        RowLayout {
                            Layout.fillWidth: true
                            spacing: 8

                            Column {
                                spacing: 2
                                Text {
                                    text: qsTranslate("FinnOS", "CPU")
                                    color: FinnTheme.mute
                                    font.family: FinnTheme.fontFamily
                                    font.pixelSize: 11
                                    font.weight: Font.Medium
                                }
                                Text {
                                    text: Math.round(MonitorCtrl.cpuPercent) + "%"
                                    color: FinnTheme.ink
                                    font.family: FinnTheme.fontMono
                                    font.pixelSize: 26
                                    font.weight: Font.DemiBold
                                }
                            }

                            Item { Layout.fillWidth: true }

                            Column {
                                Layout.alignment: Qt.AlignTop
                                spacing: 2
                                Text {
                                    anchors.right: parent.right
                                    text: qsTranslate("FinnOS", "Load")
                                    color: FinnTheme.mute
                                    font.family: FinnTheme.fontFamily
                                    font.pixelSize: 11
                                }
                                Text {
                                    anchors.right: parent.right
                                    text: MonitorCtrl.loadAverageText
                                    color: FinnTheme.dim
                                    font.family: FinnTheme.fontMono
                                    font.pixelSize: 12
                                }
                            }
                        }

                        Item {
                            Layout.fillWidth: true
                            Layout.fillHeight: true

                            // Subtle 50% reference hairline
                            Rectangle {
                                anchors.left: parent.left
                                anchors.right: parent.right
                                anchors.verticalCenter: parent.verticalCenter
                                height: 1
                                color: FinnTheme.hairSoft
                                opacity: 0.65
                            }

                            CpuSparkline {
                                anchors.fill: parent
                                samples: MonitorCtrl.cpuHistory
                                lineColor: FinnTheme.accent
                            }
                        }
                    }
                }

                // Memory & System Card
                FinnCard {
                    Layout.fillWidth: true
                    Layout.preferredWidth: overview.compact ? overview.width : overview.width * 0.44
                    Layout.preferredHeight: overview.compact ? 176 : 196
                    radius: FinnTheme.radiusMd

                    ColumnLayout {
                        anchors.fill: parent
                        anchors.margins: 16
                        spacing: 10

                        RowLayout {
                            Layout.fillWidth: true

                            Column {
                                spacing: 2
                                Text {
                                    text: qsTranslate("FinnOS", "Memory")
                                    color: FinnTheme.mute
                                    font.family: FinnTheme.fontFamily
                                    font.pixelSize: 11
                                    font.weight: Font.Medium
                                }
                                Row {
                                    spacing: 6
                                    Text {
                                        text: MonitorCtrl.memoryUsedText
                                        color: FinnTheme.ink
                                        font.family: FinnTheme.fontMono
                                        font.pixelSize: 22
                                        font.weight: Font.DemiBold
                                        anchors.baseline: totalMemLbl.baseline
                                    }
                                    Text {
                                        id: totalMemLbl
                                        text: "/ " + MonitorCtrl.memoryTotalText
                                        color: FinnTheme.mute
                                        font.family: FinnTheme.fontMono
                                        font.pixelSize: 12
                                    }
                                }
                            }

                            Item { Layout.fillWidth: true }

                            Text {
                                Layout.alignment: Qt.AlignTop
                                text: Math.round(MonitorCtrl.memoryPercent) + "%"
                                color: FinnTheme.dim
                                font.family: FinnTheme.fontMono
                                font.pixelSize: 13
                                font.weight: Font.Medium
                            }
                        }

                        // Quiet memory pressure bar
                        Rectangle {
                            Layout.fillWidth: true
                            Layout.preferredHeight: 6
                            radius: 3
                            color: FinnTheme.track

                            Rectangle {
                                height: parent.height
                                radius: 3
                                width: parent.width * Math.max(0.02, Math.min(1.0, MonitorCtrl.memoryPercent / 100.0))
                                color: MonitorCtrl.memoryPercent >= 90 ? FinnTheme.danger : FinnTheme.accent
                                Behavior on width {
                                    enabled: !FinnTheme.reducedMotion
                                    NumberAnimation { duration: 240; easing.type: Easing.OutCubic }
                                }
                            }
                        }

                        Item { Layout.fillHeight: true }

                        FinnDivider { Layout.fillWidth: true }

                        RowLayout {
                            Layout.fillWidth: true
                            Text {
                                text: qsTranslate("FinnOS", "Uptime")
                                color: FinnTheme.mute
                                font.family: FinnTheme.fontFamily
                                font.pixelSize: 12
                            }
                            Item { Layout.fillWidth: true }
                            Text {
                                text: MonitorCtrl.uptimeText
                                color: FinnTheme.ink
                                font.family: FinnTheme.fontMono
                                font.pixelSize: 12
                            }
                        }

                        RowLayout {
                            Layout.fillWidth: true
                            Text {
                                text: qsTranslate("FinnOS", "Processes")
                                color: FinnTheme.mute
                                font.family: FinnTheme.fontFamily
                                font.pixelSize: 12
                            }
                            Item { Layout.fillWidth: true }
                            Text {
                                text: MonitorCtrl.processCount + ""
                                color: FinnTheme.ink
                                font.family: FinnTheme.fontMono
                                font.pixelSize: 12
                            }
                        }
                    }
                }
            }

            // Top Active Processes
            FinnCard {
                Layout.fillWidth: true
                Layout.preferredHeight: Math.max(220, topProcCol.implicitHeight + 24)
                radius: FinnTheme.radiusMd

                ColumnLayout {
                    id: topProcCol
                    anchors.left: parent.left
                    anchors.right: parent.right
                    anchors.top: parent.top
                    anchors.margins: 14
                    spacing: 6

                    RowLayout {
                        Layout.fillWidth: true
                        spacing: 8

                        Text {
                            text: qsTranslate("FinnOS", "Top Processes")
                            color: FinnTheme.ink
                            font.family: FinnTheme.fontFamily
                            font.pixelSize: 13
                            font.weight: Font.DemiBold
                        }

                        Item { Layout.fillWidth: true }

                        FinnButton {
                            text: qsTranslate("FinnOS", "View All")
                            variant: "ghost"
                            implicitHeight: 24
                            onClicked: win.activeNavId = "processes"
                        }
                    }

                    RowLayout {
                        Layout.fillWidth: true
                        Layout.leftMargin: 6
                        Layout.rightMargin: 6
                        spacing: 10

                        Text {
                            Layout.fillWidth: true
                            text: qsTranslate("FinnOS", "Name")
                            color: FinnTheme.mute
                            font.family: FinnTheme.fontFamily
                            font.pixelSize: 11
                            font.weight: Font.Medium
                        }
                        Text {
                            visible: !overview.compact
                            Layout.preferredWidth: 64
                            text: "PID"
                            color: FinnTheme.mute
                            font.family: FinnTheme.fontFamily
                            font.pixelSize: 11
                            font.weight: Font.Medium
                            horizontalAlignment: Text.AlignRight
                        }
                        Text {
                            Layout.preferredWidth: 56
                            text: "CPU"
                            color: FinnTheme.mute
                            font.family: FinnTheme.fontFamily
                            font.pixelSize: 11
                            font.weight: Font.Medium
                            horizontalAlignment: Text.AlignRight
                        }
                        Text {
                            Layout.preferredWidth: 72
                            text: qsTranslate("FinnOS", "Memory")
                            color: FinnTheme.mute
                            font.family: FinnTheme.fontFamily
                            font.pixelSize: 11
                            font.weight: Font.Medium
                            horizontalAlignment: Text.AlignRight
                        }
                    }

                    FinnDivider { Layout.fillWidth: true }

                    Repeater {
                        model: MonitorCtrl.processes.slice(0, 8)
                        delegate: Item {
                            Layout.fillWidth: true
                            implicitHeight: 32

                            FinnSquircle {
                                anchors.fill: parent
                                radius: 6
                                color: topRowMa.containsMouse ? FinnTheme.surfaceHover : "transparent"
                                borderWidth: 0
                                specularRim: false
                            }

                            MouseArea {
                                id: topRowMa
                                anchors.fill: parent
                                hoverEnabled: true
                                acceptedButtons: Qt.NoButton
                            }

                            RowLayout {
                                anchors.fill: parent
                                anchors.leftMargin: 6
                                anchors.rightMargin: 6
                                spacing: 10

                                Text {
                                    Layout.fillWidth: true
                                    text: modelData.name
                                    color: FinnTheme.ink
                                    font.family: FinnTheme.fontFamily
                                    font.pixelSize: 13
                                    elide: Text.ElideRight
                                }
                                Text {
                                    visible: !overview.compact
                                    Layout.preferredWidth: 64
                                    text: modelData.pid
                                    color: FinnTheme.mute
                                    font.family: FinnTheme.fontMono
                                    font.pixelSize: 11
                                    horizontalAlignment: Text.AlignRight
                                }
                                Text {
                                    Layout.preferredWidth: 56
                                    text: modelData.cpuText
                                    color: FinnTheme.ink
                                    font.family: FinnTheme.fontMono
                                    font.pixelSize: 12
                                    font.weight: Font.Medium
                                    horizontalAlignment: Text.AlignRight
                                }
                                Text {
                                    Layout.preferredWidth: 72
                                    text: modelData.memText
                                    color: FinnTheme.dim
                                    font.family: FinnTheme.fontMono
                                    font.pixelSize: 12
                                    horizontalAlignment: Text.AlignRight
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    // ── PROCESSES ───────────────────────────────────────────────────────────
    FinnCard {
        id: procCard
        visible: win.activeNavId === "processes"
        anchors.fill: parent
        radius: FinnTheme.radiusMd

        readonly property bool compact: width < 520

        ColumnLayout {
            anchors.fill: parent
            anchors.margins: 12
            spacing: 6

            RowLayout {
                Layout.fillWidth: true
                Layout.leftMargin: 8
                Layout.rightMargin: 8
                Layout.preferredHeight: 24
                spacing: 10

                Text {
                    Layout.fillWidth: true
                    text: qsTranslate("FinnOS", "Process")
                    color: FinnTheme.mute
                    font.family: FinnTheme.fontFamily
                    font.pixelSize: 11
                    font.weight: Font.Medium
                    elide: Text.ElideRight
                }
                Text {
                    visible: !procCard.compact
                    Layout.preferredWidth: 64
                    text: "PID"
                    color: FinnTheme.mute
                    font.family: FinnTheme.fontFamily
                    font.pixelSize: 11
                    font.weight: Font.Medium
                    horizontalAlignment: Text.AlignRight
                }
                Text {
                    Layout.preferredWidth: 56
                    text: "CPU"
                    color: FinnTheme.mute
                    font.family: FinnTheme.fontFamily
                    font.pixelSize: 11
                    font.weight: Font.Medium
                    horizontalAlignment: Text.AlignRight
                }
                Text {
                    Layout.preferredWidth: 72
                    text: qsTranslate("FinnOS", "Memory")
                    color: FinnTheme.mute
                    font.family: FinnTheme.fontFamily
                    font.pixelSize: 11
                    font.weight: Font.Medium
                    horizontalAlignment: Text.AlignRight
                }
                Item { Layout.preferredWidth: 58 }
            }

            FinnDivider { Layout.fillWidth: true }

            ListView {
                id: procList
                Layout.fillWidth: true
                Layout.fillHeight: true
                visible: count > 0
                model: MonitorCtrl.processes
                clip: true
                boundsBehavior: Flickable.StopAtBounds
                spacing: 2

                delegate: Item {
                    id: procRow
                    width: procList.width
                    height: 36
                    readonly property bool isSelected: win.selectedPid === modelData.pid
                    readonly property bool showEnd: isSelected || rowMa.containsMouse || endMa.containsMouse || win.isMobile

                    FinnSquircle {
                        anchors.fill: parent
                        radius: 6
                        color: procRow.isSelected
                            ? FinnTheme.withAlpha(FinnTheme.accent, FinnTheme.dark ? 0.16 : 0.10)
                            : (rowMa.containsMouse ? FinnTheme.surfaceHover : "transparent")
                        borderWidth: 0
                        specularRim: false
                    }

                    MouseArea {
                        id: rowMa
                        anchors.fill: parent
                        hoverEnabled: true
                        onClicked: win.selectedPid = (win.selectedPid === modelData.pid ? -1 : modelData.pid)
                    }

                    RowLayout {
                        anchors.fill: parent
                        anchors.leftMargin: 8
                        anchors.rightMargin: 8
                        spacing: 10

                        Text {
                            Layout.fillWidth: true
                            text: modelData.name
                            color: FinnTheme.ink
                            font.family: FinnTheme.fontFamily
                            font.pixelSize: 13
                            font.weight: procRow.isSelected ? Font.Medium : Font.Normal
                            elide: Text.ElideRight
                        }
                        Text {
                            visible: !procCard.compact
                            Layout.preferredWidth: 64
                            text: modelData.pid
                            color: FinnTheme.mute
                            font.family: FinnTheme.fontMono
                            font.pixelSize: 11
                            horizontalAlignment: Text.AlignRight
                        }
                        Text {
                            Layout.preferredWidth: 56
                            text: modelData.cpuText
                            color: procRow.isSelected ? FinnTheme.accent : FinnTheme.ink
                            font.family: FinnTheme.fontMono
                            font.pixelSize: 12
                            font.weight: Font.Medium
                            horizontalAlignment: Text.AlignRight
                        }
                        Text {
                            Layout.preferredWidth: 72
                            text: modelData.memText
                            color: FinnTheme.dim
                            font.family: FinnTheme.fontMono
                            font.pixelSize: 12
                            horizontalAlignment: Text.AlignRight
                        }

                        Item {
                            Layout.preferredWidth: 58
                            Layout.preferredHeight: 24

                            FinnSquircle {
                                anchors.fill: parent
                                radius: FinnTheme.radiusSm
                                visible: procRow.showEnd
                                color: endMa.containsPress
                                    ? FinnTheme.withAlpha(FinnTheme.danger, 0.24)
                                    : (endMa.containsMouse ? FinnTheme.withAlpha(FinnTheme.danger, 0.14) : "transparent")
                                borderColor: endMa.containsMouse ? FinnTheme.withAlpha(FinnTheme.danger, 0.35) : FinnTheme.hairSoft
                                borderWidth: 0.6
                                specularRim: false

                                Text {
                                    anchors.centerIn: parent
                                    text: qsTranslate("FinnOS", "End")
                                    color: endMa.containsMouse ? FinnTheme.danger : FinnTheme.dim
                                    font.family: FinnTheme.fontFamily
                                    font.pixelSize: 11
                                    font.weight: Font.Medium
                                }

                                MouseArea {
                                    id: endMa
                                    anchors.fill: parent
                                    hoverEnabled: true
                                    cursorShape: Qt.PointingHandCursor
                                    onClicked: MonitorCtrl.terminatePid(modelData.pid)
                                }
                            }
                        }
                    }

                    Rectangle {
                        anchors.left: parent.left
                        anchors.right: parent.right
                        anchors.bottom: parent.bottom
                        anchors.leftMargin: 8
                        anchors.rightMargin: 8
                        height: 1
                        color: FinnTheme.hairSoft
                        opacity: 0.45
                        visible: !procRow.isSelected && !rowMa.containsMouse
                    }
                }
            }

            FinnEmptyState {
                Layout.fillWidth: true
                Layout.fillHeight: true
                visible: procList.count === 0
                iconName: "search-01"
                headline: qsTranslate("FinnOS", "No matching processes")
                description: qsTranslate("FinnOS", "Try a different filter.")
            }
        }
    }
}
