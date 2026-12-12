import QtQuick
import FinnUI 1.0

// Proxy settings for the session: one draft (off or manual), one Apply. The
// values go to environment.d, so they take effect at the next sign-in; the
// page says that instead of pretending a running app changes its proxy.
Column {
    id: root

    width: parent ? parent.width : 540
    spacing: 12

    property string mode: "none"
    property string httpText: ""
    property string httpsText: ""
    property string noProxyText: ""

    function syncFromController() {
        mode = SettingsCtrl.proxyMode === "manual" ? "manual" : "none"
        httpText = SettingsCtrl.proxyHttp
        httpsText = SettingsCtrl.proxyHttps
        noProxyText = SettingsCtrl.proxyNoProxy
        httpField.text = httpText
        httpsField.text = httpsText
        noProxyField.text = noProxyText
    }

    onVisibleChanged: {
        if (!visible) return
        SettingsCtrl.clearProxyMessage()
        syncFromController()
    }

    SettingsSection {
        title: qsTranslate("FinnOS", "Proxy")

        SettingsRow {
            title: qsTranslate("FinnOS", "Configuration")
            subtitle: qsTranslate("FinnOS", "Applies to new sessions.")
            showDivider: root.mode === "manual"

            Row {
                spacing: 6

                FinnButton {
                    text: qsTranslate("FinnOS", "Off")
                    checked: root.mode === "none"
                    implicitHeight: 26
                    onClicked: root.mode = "none"
                }
                FinnButton {
                    text: qsTranslate("FinnOS", "Manual")
                    checked: root.mode === "manual"
                    implicitHeight: 26
                    onClicked: root.mode = "manual"
                }
            }
        }

        SettingsRow {
            visible: root.mode === "manual"
            title: qsTranslate("FinnOS", "HTTP proxy")
            SettingsTextField {
                id: httpField
                placeholder: "http://proxy.example:8080"
                onTextChanged: root.httpText = text
            }
        }

        SettingsRow {
            visible: root.mode === "manual"
            title: qsTranslate("FinnOS", "HTTPS proxy")
            SettingsTextField {
                id: httpsField
                placeholder: "http://proxy.example:8080"
                onTextChanged: root.httpsText = text
            }
        }

        SettingsRow {
            visible: root.mode === "manual"
            title: qsTranslate("FinnOS", "Bypass for")
            showDivider: false
            SettingsTextField {
                id: noProxyField
                placeholder: "localhost, 127.0.0.1, .local"
                onTextChanged: root.noProxyText = text
            }
        }

        Item {
            width: parent.width
            height: 44

            FinnButton {
                anchors.right: parent.right
                anchors.rightMargin: 14
                anchors.verticalCenter: parent.verticalCenter
                text: SettingsCtrl.proxyBusy
                      ? qsTranslate("FinnOS", "Applying…")
                      : qsTranslate("FinnOS", "Apply")
                Accessible.name: qsTranslate("FinnOS", "Apply proxy")
                variant: "primary"
                implicitHeight: 26
                enabled: !SettingsCtrl.proxyBusy
                         && (root.mode === "none" || root.httpText.length > 0)
                onClicked: SettingsCtrl.setProxy(root.mode, root.httpText,
                                                 root.httpsText, root.noProxyText)
            }
        }
    }

    Text {
        width: parent.width
        visible: SettingsCtrl.proxyMessage.length > 0
        text: SettingsCtrl.proxyMessage
        wrapMode: Text.Wrap
        color: FinnTheme.dim
        font.family: FinnTheme.fontFamily
        font.pixelSize: 12
        lineHeight: 16
        lineHeightMode: Text.FixedHeight
    }
}
