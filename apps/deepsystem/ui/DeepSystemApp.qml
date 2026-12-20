import QtQuick
import FinnUI 1.0

// FinnIntelligence — Native Qt 6 / FinnUI Adaptive AI Workspace.
// Adapts automatically across Desktop (250px glass sidebar), Tablet (64px rail),
// Mobile (56dp bottom navigation bar), and TV (10-foot overscan-safe layout).
FinnApplicationWindow {
    id: win
    width: FinnLaunchWidth > 0 ? FinnLaunchWidth : 960
    height: FinnLaunchHeight > 0 ? FinnLaunchHeight : 640
    appTitle: "FinnIntelligence"
    accentColor: FinnTheme.intelligence
    pageTitle: {
        if (activeNavId === "chat") return "Chat"
        if (activeNavId === "profile") return "Profile"
        if (activeNavId === "providers") return "Providers"
        if (activeNavId === "models") return "Models"
        return "FinnIntelligence"
    }
    showSidebarSearch: false
    showSidebarSectionDividers: true
    sidebarWidthOverride: Math.min(244, Math.max(196, logicalWidth - 560))
    activeNavId: "chat"
    mobileDetailOpen: true

    navItems: [
        { id: "chat",      label: "Chat",      icon: "deepsystem", section: "workspace", accentColor: FinnTheme.intelligence },
        { id: "profile",   label: "Profile",   icon: "user",      section: "settings", sectionLabel: "Settings", accentColor: FinnTheme.intelligence },
        { id: "providers", label: "Providers", icon: "globe",     section: "settings", accentColor: FinnTheme.intelligence },
        { id: "models",    label: "Models",    icon: "cpu",       section: "settings", accentColor: FinnTheme.intelligence }
    ]

    // Local draft properties prevent per-keystroke endpoint mutations from
    // clearing chat history or wiping the in-memory API key before saving.
    property string draftName: ""
    property string draftPersonality: ""
    property string draftAvatar: ""
    property string draftEndpoint: ""
    property string draftModel: ""
    property string draftApiKey: ""
    property string draftModelPath: ""
    readonly property bool hasUnsavedChanges:
        draftName !== agent.name || draftPersonality !== agent.personality
        || draftAvatar !== agent.avatar || draftEndpoint.trim() !== agent.endpoint
        || draftModel !== agent.model || draftApiKey !== agent.apiKey
        || draftModelPath !== agent.modelPath

    // A key is scoped to the endpoint for which it was entered.
    onDraftEndpointChanged: draftApiKey = ""

    function syncDraftsFromAgent() {
        draftName = agent.name
        draftPersonality = agent.personality
        draftAvatar = agent.avatar
        draftEndpoint = agent.endpoint
        draftModel = agent.model
        draftApiKey = agent.apiKey
        draftModelPath = agent.modelPath
    }

    function commitAndSave() {
        // Apply endpoint before apiKey because Agent::setEndpoint clears apiKey when the base changes.
        agent.endpoint = draftEndpoint.trim()
        agent.apiKey = draftEndpoint.trim() ? draftApiKey : ""
        agent.name = draftName
        agent.personality = draftPersonality
        agent.avatar = draftAvatar
        agent.model = draftModel
        agent.modelPath = draftModelPath
        agent.save()
        syncDraftsFromAgent()
        if (agent.status) win.showToast(agent.status, "error")
    }

    function pickLocalModel() {
        var before = agent.modelPath
        var previousEndpoint = agent.endpoint
        agent.chooseModel()
        if ((agent.modelPath !== before || agent.endpoint !== previousEndpoint) && agent.modelPath.length > 0) {
            // Preserve any pending profile edits while persisting the chosen GGUF path
            draftModelPath = agent.modelPath
            draftEndpoint = agent.endpoint
            agent.save()
            if (agent.status) win.showToast(agent.status, "error")
            else win.selectNav("chat")
        }
    }

    readonly property bool hasInitialAction: typeof InitialAction !== "undefined" && String(InitialAction).length > 0

    Component.onCompleted: {
        syncDraftsFromAgent()
        if (hasInitialAction) {
            Qt.callLater(function() {
                const instruction = typeof InitialInstruction !== "undefined" ? String(InitialInstruction || "") : ""
                if (String(InitialAction) === "custom" && instruction.length > 0)
                    agent.change(instruction, String(InitialDraft || ""))
                else
                    agent.act(String(InitialAction), String(InitialDraft || ""))
                chatView.focusComposer()
            })
        } else if (["models", "providers", "profile"].indexOf(FinnLaunchOpenPanel) >= 0)
            selectNav(FinnLaunchOpenPanel)
        else Qt.callLater(chatView.focusComposer)
    }

    onNavSelected: (id) => {
        if (id === "chat") {
            Qt.callLater(chatView.focusComposer)
        }
    }

    Shortcut {
        sequences: [StandardKey.Save]
        onActivated: {
            if (win.activeNavId !== "chat" || win.hasUnsavedChanges) {
                win.commitAndSave()
            }
        }
    }

    Shortcut {
        sequence: "Escape"
        enabled: agent.busy
        onActivated: agent.stop()
    }

    headerActions: [
        FinnIconButton {
            visible: win.activeNavId === "chat"
            enabled: !agent.busy
            iconName: "view-open-windows"
            tooltipText: "Workspace snapshot"
            Accessible.name: tooltipText
            onClicked: agent.snapshot()
        },
        FinnButton {
            visible: win.activeNavId === "chat" && agent.messages && agent.messages.length > 0
            text: "Clear"
            iconName: "trash"
            variant: "secondary"
            tvMode: win.isTv
            onClicked: {
                agent.clear()

            }
        },
        FinnButton {
            visible: win.activeNavId !== "chat" && win.hasUnsavedChanges
            text: "Cancel"
            variant: "ghost"
            onClicked: { providerPage.custom = false; win.syncDraftsFromAgent() }
        },
        FinnButton {
            visible: win.activeNavId !== "chat" && win.hasUnsavedChanges
            text: "Save"
            variant: win.hasUnsavedChanges ? "primary" : "secondary"
            tvMode: win.isTv
            onClicked: win.commitAndSave()
        }
    ]

    // ---- Adaptive Page Host ----
    Item {
        anchors.fill: parent

        ChatView {
            id: chatView
            anchors.fill: parent
            visible: win.activeNavId === "chat"
            hostWindow: win
            agentName: agent.name
            agentAvatar: agent.avatar
            endpoint: agent.endpoint
            modelPath: agent.modelPath
            statusText: agent.status
            busy: agent.busy
            messages: agent.messages
            isMobile: win.isMobile
            isTv: win.isTv

            onFocusRequested: (id) => agent.focusWindow(id)
            onSendRequested: (text) => agent.send(text)
            onStopRequested: agent.stop()
            onLaunchRequested: (appId) => agent.launch(appId)
            onOpenSettingsRequested: (sectionId) => {
                if (sectionId === "providers" && !win.draftEndpoint)
                    providerPage.custom = true
                win.selectNav(sectionId)
            }
            onCopyToastRequested: (msg) => win.showToast(msg, "info")
        }

        ProfilePage {
            anchors.fill: parent
            visible: win.activeNavId === "profile"
            hostWindow: win
            draftName: win.draftName
            draftPersonality: win.draftPersonality
            draftAvatar: win.draftAvatar
            isMobile: win.isMobile
            isTv: win.isTv

            onNameEdited: (val) => win.draftName = val
            onPersonalityEdited: (val) => win.draftPersonality = val
            onAvatarEdited: (val) => win.draftAvatar = val
            onSaveRequested: win.commitAndSave()
        }

        ProvidersPage {
            id: providerPage
            anchors.fill: parent
            visible: win.activeNavId === "providers"
            hostWindow: win
            draftEndpoint: win.draftEndpoint
            draftModel: win.draftModel
            draftApiKey: win.draftApiKey
            draftModelPath: win.draftModelPath
            isMobile: win.isMobile
            isTv: win.isTv

            onEndpointEdited: (val) => {
                if (!win.draftEndpoint && val && agent.recommendations.indexOf(win.draftModel) >= 0)
                    win.draftModel = ""
                win.draftEndpoint = val
            }
            onModelEdited: (val) => win.draftModel = val
            onApiKeyEdited: (val) => win.draftApiKey = val
            onChooseModelRequested: win.pickLocalModel()
            onOpenModelsRequested: win.selectNav("models")
            onSaveRequested: win.commitAndSave()
        }

        ModelsPage {
            anchors.fill: parent
            visible: win.activeNavId === "models"
            draftModelPath: win.draftModelPath
            recommendations: agent.recommendations
            isMobile: win.isMobile
            isTv: win.isTv

            onModelPathEdited: (val) => win.draftModelPath = val
            onChooseModelRequested: win.pickLocalModel()
            onCopyToastRequested: (msg) => win.showToast(msg, "info")
        }
    }
}
