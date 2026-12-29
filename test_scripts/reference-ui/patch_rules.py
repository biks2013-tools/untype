# Rules of patch.py. See README.md, "Patches".

# (file, or "*" for every file of UntypeMac; regex; replacement; minimum number of matches)
REGEX = [
    # The machine's answers are replaced by fixed values (ReferenceHooks), so that a capture
    # does not depend on what this Mac has granted and nothing can raise a permission prompt.
    ("*", r"\bCGPreflightScreenCaptureAccess\(\)", "ReferenceHooks.screenRecordingGranted", 3),
    ("*", r"\bCGRequestScreenCaptureAccess\(\)", "false", 2),
    ("*", r"\bAXIsProcessTrusted\(\)", "ReferenceHooks.accessibilityTrusted", 3),
    ("*", r"\bAXIsProcessTrustedWithOptions\(options\)", "ReferenceHooks.accessibilityTrusted", 1),
    ("*", r"\bAVCaptureDevice\.authorizationStatus\(for: \.audio\)", "ReferenceHooks.microphone", 1),
    # No event taps, no child processes, whatever a scene does.
    ("*", r"\bCGEvent\.tapCreate\(", "ReferenceHooks.tapCreate(", 2),
    ("*", r"\bProcess\(\)", "ReferenceHooks.forbiddenProcess()", 6),
    # Window frames are not remembered: every capture starts from the size in the code.
    ("*", r"\b(\w+)\.setFrameUsingName\(([^)]*)\)", r"false", 6),
    ("*", r"^\s*\w+\.setFrameAutosaveName\([^)]*\)\s*$", "", 6),
    # The clock of the animated views (overlay traces and timers, caret wave) can be frozen by a
    # scene, so that a capture is one known frame (ReferenceHooks.frozenUptime / frozenDate).
    ("NativeUntypeUILauncher.swift", r"\bProcessInfo\.processInfo\.systemUptime\b", "ReferenceHooks.uptime()", 6),
    ("NativeUntypeUILauncher.swift", r"\bcontext\.date\b", "ReferenceHooks.date(context.date)", 2),
    ("CaretIndicator.swift", r"\bcontext\.date\b", "ReferenceHooks.date(context.date)", 1),
]

# In UntypeCore only `private(set)` is removed (patch.py), so that a scene can set the published
# state of VideoConversation and VideoChannelsModel.

# (file, exact text, replacement): must match exactly once.
EXACT = [
    # The version the sidebar and the About line show: the process has no bundle, so the app's
    # own text would be "not an app bundle". Fixed to the released build the port copies.
    ("UntypeAppVersion.swift", "UntypeAppVersion(infoDictionary: Bundle.main.infoDictionary)",
     'UntypeAppVersion(version: "0.1.0", build: "112")'),
    # Initial values of view state that only a click sets in the app: a scene opens the sheet,
    # the popover or the tab through ReferenceHooks instead (no keyboard or mouse event).
    ("UntypeSettingsWindow.swift", "    @State var showCredentialsEditor = false",
     '    @State var showCredentialsEditor = ReferenceHooks.flag("settings.showCredentialsEditor")'),
    ("UntypeSettingsWindow.swift", "    @State var showOnboarding = false",
     '    @State var showOnboarding = ReferenceHooks.flag("settings.showOnboarding")'),
    ("NativeUntypeUILauncher.swift", "    @State var showCredentials = false",
     '    @State var showCredentials = ReferenceHooks.flag("onboarding.showCredentials")'),
    ("NativeUntypeUILauncher.swift", "    @State var revealSecrets = false",
     '    @State var revealSecrets = ReferenceHooks.flag("credentials.revealSecrets")'),
    ("UntypeMenuBarPanel.swift", "    @State var selectedTab: Tab = .controls",
     '    @State var selectedTab: Tab = ReferenceHooks.flag("menubar.operators") ? .operators : .controls'),
    ("UntypePromptSettingsView.swift", "    @State var selection = PromptFileStore.descriptors[0].name",
     '    @State var selection = ReferenceHooks.value("prompts.selection", PromptFileStore.descriptors[0].name)'),
    ("MeetingAssistant.swift", "    @State var showsModel = false",
     '    @State var showsModel = ReferenceHooks.flag("assistant.showsModel")'),
    ("MeetingAssistant.swift", '    @State var draft = ""',
     '    @State var draft = ReferenceHooks.value("assistant.draft", "")'),
    ("VideoDigestWindow.swift", "    @State var channelsLibrary: LibraryFolder?",
     '    @State var channelsLibrary: LibraryFolder? = ReferenceHooks.values["digest.channelsLibrary"].map { LibraryFolder(url: URL(fileURLWithPath: $0)) }'),
]
