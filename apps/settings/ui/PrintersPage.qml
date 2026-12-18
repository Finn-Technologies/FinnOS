import QtQuick
import FinnUI 1.0

Column {
    id: page
    spacing: 16
    property bool connecting: false
    property bool waiting: false
    property int cancelId: -1
    property string forgetting: ""

    onVisibleChanged: if (visible) PrintCtrl.refresh(true)
    Component.onCompleted: if (visible) PrintCtrl.refresh(true)

    Timer {
        interval: 5000
        repeat: true
        running: page.visible && page.cancelId < 0
                 && !page.connecting && !PrintCtrl.refreshing && !PrintCtrl.printerError
        onTriggered: PrintCtrl.refreshJobs()
    }
    Connections {
        target: PrintCtrl
        function onPrintersChanged() {
            page.forgetting = ""
            page.cancelId = -1
        }
        function onDeviceChanged() {
            if (!page.waiting || PrintCtrl.refreshing) return
            page.waiting = false
            if (!PrintCtrl.printerError) {
                page.connecting = false
                queue.text = ""
                uri.text = ""
            }
        }
    }

    SettingsSection {
        title: qsTranslate("FinnOS", "Available printers")
        Repeater {
            model: PrintCtrl.printers
            delegate: SettingsRow {
                required property var modelData
                required property int index
                iconName: "printer"
                title: modelData.label
                subtitle: [modelData.isDefault ? qsTranslate("FinnOS", "Default") : "",
                           modelData.state, modelData.location].filter(Boolean).join("  ·  ")
                FinnButton {
                    visible: !modelData.isDefault && modelData.configured && !modelData.saved
                    enabled: !PrintCtrl.refreshing
                    text: qsTranslate("FinnOS", "Set as default")
                    onClicked: PrintCtrl.setDefaultPrinter(index)
                }
                FinnButton {
                    visible: modelData.saved
                    enabled: !PrintCtrl.refreshing
                    text: page.forgetting === modelData.name ? qsTranslate("FinnOS", "Keep")
                                                            : qsTranslate("FinnOS", "Forget…")
                    onClicked: page.forgetting = page.forgetting === modelData.name ? "" : modelData.name
                }
                FinnButton {
                    visible: page.forgetting === modelData.name
                    text: qsTranslate("FinnOS", "Forget")
                    variant: "danger"
                    enabled: !PrintCtrl.refreshing
                    onClicked: {
                        PrintCtrl.forget(index)
                        page.forgetting = ""
                    }
                }
            }
        }
        SettingsRow {
            visible: !PrintCtrl.printers.length && !PrintCtrl.printerError
            iconName: "printer"
            title: PrintCtrl.refreshing ? qsTranslate("FinnOS", "Searching…") : qsTranslate("FinnOS", "No printers found")
            subtitle: qsTranslate("FinnOS", "Check the USB cable or join the printer’s network.")
        }
        SettingsRow {
            title: qsTranslate("FinnOS", "Connect by address")
            subtitle: qsTranslate("FinnOS", "Remember an IPP printer for your account.")
            showDivider: false
            FinnButton {
                text: page.connecting ? qsTranslate("FinnOS", "Cancel") : qsTranslate("FinnOS", "Connect…")
                enabled: !PrintCtrl.refreshing
                onClicked: page.connecting = !page.connecting
            }
        }
    }

    SettingsSection {
        visible: page.connecting
        title: qsTranslate("FinnOS", "IPP printer")
        SettingsRow {
            title: qsTranslate("FinnOS", "Name")
            SettingsTextField {
                id: queue
                width: Math.min(280, page.width * 0.58)
                placeholder: qsTranslate("FinnOS", "Printer name")
                enabled: !page.waiting
            }
        }
        SettingsRow {
            title: qsTranslate("FinnOS", "Address")
            SettingsTextField {
                id: uri
                width: Math.min(280, page.width * 0.58)
                placeholder: "ipps://printer.local/ipp/print"
                enabled: !page.waiting
            }
        }
        SettingsRow {
            showDivider: false
            FinnButton {
                variant: "primary"
                text: qsTranslate("FinnOS", "Connect")
                enabled: !PrintCtrl.refreshing && queue.text.trim().length > 0 && uri.text.trim().length > 0
                onClicked: {
                    page.waiting = true
                    PrintCtrl.connectByAddress(queue.text, uri.text)
                }
            }
        }
    }

    Text {
        width: parent.width
        visible: text.length > 0
        text: PrintCtrl.printerError
        color: FinnTheme.danger
        font.family: FinnTheme.fontFamily
        font.pixelSize: 13
        textFormat: Text.PlainText
        wrapMode: Text.Wrap
    }

    SettingsSection {
        title: qsTranslate("FinnOS", "Your print jobs")
        Repeater {
            model: PrintCtrl.jobs
            delegate: SettingsRow {
                required property var modelData
                required property int index
                iconName: "file-text"
                title: modelData.title || qsTranslate("FinnOS", "Job %1").arg(modelData.id)
                subtitle: [modelData.printer, modelData.state].filter(Boolean).join("  ·  ")
                showDivider: index + 1 < PrintCtrl.jobs.length
                FinnButton {
                    text: page.cancelId === modelData.id ? qsTranslate("FinnOS", "Keep") : qsTranslate("FinnOS", "Cancel")
                    enabled: !PrintCtrl.refreshing
                    onClicked: page.cancelId = page.cancelId === modelData.id ? -1 : modelData.id
                }
                FinnButton {
                    visible: page.cancelId === modelData.id
                    text: qsTranslate("FinnOS", "Cancel job")
                    variant: "danger"
                    enabled: !PrintCtrl.refreshing
                    onClicked: {
                        PrintCtrl.cancel(modelData.id)
                        page.cancelId = -1
                    }
                }
            }
        }
        SettingsRow {
            visible: !PrintCtrl.jobs.length
            showDivider: false
            title: PrintCtrl.refreshing ? qsTranslate("FinnOS", "Checking jobs…")
                   : !PrintCtrl.queueAvailable ? qsTranslate("FinnOS", "Queue unavailable")
                   : qsTranslate("FinnOS", "No active jobs")
        }
    }
}
