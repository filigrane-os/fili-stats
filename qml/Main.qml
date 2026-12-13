// Window of Sismographe (fili-stats): what each application and service of this computer uses over time.
// Sidebar (overview, applications, services, network, findings, reports), one period for every page, the page of an application
// over any of them: the anatomy of every fili-* window (app-window.md of the filigrane-ui skill).
// The window measures nothing: it reads the files of the collector (`fili-stats run`) through src/view.rs.
// Shortcuts: Ctrl+1…6 pages, Alt+1…4 period, Ctrl+F search, Ctrl+R read again, Escape back, Ctrl+B sidebar, Ctrl+W close.
import QtQuick
import QtQuick.Controls.Basic
import Fili.Stats
import Fili.UI

ApplicationWindow {
    id: win
    // The kit reads the theme through the application's object. Evaluated first: the tokens must be right from the first binding
    readonly property bool kitReady: { FiliHost.backend = Fili; return true; }
    FontLoader { source: "qrc:/qt/qml/Fili/Stats/fonts/Jost-Variable.ttf" }
    FontLoader { source: "qrc:/qt/qml/Fili/Stats/fonts/JetBrainsMono-Variable.ttf" }
    FontLoader { source: "qrc:/qt/qml/Fili/Stats/fonts/FiliIcons.ttf" }
    width: 1040
    height: 760
    minimumWidth: 640
    minimumHeight: 420
    visible: true
    color: FiliTheme.background
    title: "Sismographe"

    Stats { id: stats }
    Format { id: format }
    FiliSidebarState { id: sideState; windowWidth: win.width }

    // ---- State ---------------------------------------------------------------------------------------------------
    readonly property var fmt: format
    readonly property var data_: JSON.parse(stats.data)
    readonly property bool findingsRead: stats.findings !== "null"
    readonly property var findings: JSON.parse(stats.findings) || []
    readonly property var app: JSON.parse(stats.app)
    readonly property var versions: JSON.parse(stats.versions)
    readonly property var collector: JSON.parse(stats.collector)
    // The colours of the charts, checked for colour blindness side by side in this order, on the background of each mode
    readonly property var palette_: FiliTheme.light ? ["#3a78bd", "#d9713c", "#2ba38b", "#cf9420", "#d4709b", "#3f8440", "#6d57b8"]
                                                    : ["#4f8fd0", "#cf7040", "#35a08a", "#b98d2c", "#cb6391", "#4f9c4c", "#8f7dd6"]
    readonly property var pages: [
        { id: "overview", label: Fili.tr("Overview"), icon: "bar-chart" },
        { id: "applications", label: Fili.tr("Applications"), icon: "grid" },
        { id: "services", label: Fili.tr("Services"), icon: "server" },
        { id: "network", label: Fili.tr("Network"), icon: "swap" },
        { id: "findings", label: Fili.tr("Findings"), icon: "bell" },
        { id: "reports", label: Fili.tr("Reports"), icon: "file-text" }
    ]
    readonly property var periods: [
        { label: Fili.tr("Last hour"), value: "hour" }, { label: Fili.tr("Last 24 hours"), value: "day" },
        { label: Fili.tr("Last 7 days"), value: "week" }, { label: Fili.tr("Last 30 days"), value: "month" }
    ]
    property string page: "overview"
    property string period: "day"
    property string appId: ""
    property string query: ""
    readonly property string heading: appId !== "" ? (app ? app.label : "") : pages.find(p => p.id === page).label
    readonly property bool tabled: appId === "" && ["applications", "services", "network"].includes(page)
    readonly property var rows: {
        if (!data_)
            return [];
        const kinds = page === "applications" ? "atc" : page === "services" ? "sku" : "atcskuo", q = query.trim().toLowerCase();
        return data_.rows.filter(r => kinds.includes(r.id[0]) && (page !== "network" || r.net > 0) && (q === "" || r.label.toLowerCase().includes(q) || r.program.toLowerCase().includes(q)))
                         .map(r => Object.assign({}, r, { label: label(r), disk: r.rd + r.wr }));
    }
    readonly property var usageColumns: [
        { key: "cpu", label: Fili.tr("Processor"), unit: "pct" }, { key: "bgPct", label: Fili.tr("Background"), unit: "pct" },
        { key: "own", label: Fili.tr("Memory"), unit: "mib" }, { key: "net", label: Fili.tr("Network"), unit: "bytes" },
        { key: "disk", label: Fili.tr("Disk"), unit: "bytes" }, { key: "peak", label: Fili.tr("Memory at most"), unit: "mib" }, { key: "wake", label: Fili.tr("Wakeups/s"), unit: "num" }
    ]
    readonly property var netColumns: [{ key: "net", label: Fili.tr("Total"), unit: "bytes" }, { key: "rx", label: Fili.tr("Received"), unit: "bytes" }, { key: "tx", label: Fili.tr("Sent"), unit: "bytes" }]
    property bool showHeader: Fili.header()
    property bool showFooter: Fili.footer()
    property bool windowButtons: Fili.windowButtons()
    // The app waits for the user (attentionText says why): header and footer take the accent colour when the setting is on
    property bool attentionOn: Fili.attention()
    property string attentionText: ""
    readonly property bool attending: attentionOn && attentionText !== ""
    readonly property color onAccent: (0.299 * FiliTheme.accentColor.r + 0.587 * FiliTheme.accentColor.g + 0.114 * FiliTheme.accentColor.b) > 0.55 ? "#14181f" : "#ffffff"
    readonly property color tintHover: FiliTheme.alpha(onAccent, 0.2)
    readonly property bool stopped: collector !== null && !collector.running
    readonly property bool footerShown: showFooter || stopped || attending

    function label(r) { return r.program === "other-traffic" ? Fili.tr("Traffic of no known program") : r.label; }
    function load(all) { stats.load(period, all); }
    function setPage(p) {
        openApp("");
        if (page === p)
            return;
        page = p;
        query = "";
    }
    function setPeriod(p) { if (period !== p) { period = p; load(false); } }
    function openApp(id) {
        if (id.startsWith("o:") || appId === id)
            return;
        appId = id;
        stats.openApp(id);
        appPage.toTop();
    }
    function summary() {
        const p = periods.find(p => p.value === period).label;
        return appId !== "" && app ? app.program + " · " + p : tabled ? p + " · " + (rows.length === 1 ? Fili.tr("1 line") : Fili.tr("%1 lines").replace("%1", rows.length)) : p;
    }
    function footerText() {
        if (!collector)
            return Fili.tr("Reading the measures…");
        if (stopped)
            return Fili.tr("Nothing is being measured: the collector does not run.");
        const days = collector.days === 1 ? Fili.tr("1 day") : Fili.tr("%1 days").replace("%1", collector.days);
        return Fili.tr("The collector uses %1 of one core and %2 · %3 kept, %4").replace("%1", fmt.pct(collector.cpu)).replace("%2", fmt.mib(collector.rss / 1024)).replace("%3", days).replace("%4", fmt.bytes(collector.bytes));
    }
    function startCollector() { stats.startCollector(); again.restart(); }
    function quit() { Qt.quit(); }
    function attend(text) { attentionText = text || Fili.tr("Needs your attention"); alert(0); }
    function showTip(owner, text) { tooltip.show(owner, { text: text }); }
    function hideTip(owner) { tooltip.hide(owner); }
    function publishContext() { stats.publishContext(JSON.stringify({ page: appId !== "" ? "application" : page, period: period, app: app ? { id: app.id, name: app.label, program: app.program } : null })); }

    onActiveChanged: if (active) attentionText = ""
    onPageChanged: Qt.callLater(publishContext)
    onPeriodChanged: Qt.callLater(publishContext)
    onAppChanged: Qt.callLater(publishContext)
    Component.onCompleted: {
        // `--page NAME`, `--period NAME`, `--app KIND:PROGRAM`: what the window opens on
        const args = Qt.application.arguments, value = n => { const i = args.indexOf(n); return i >= 0 && i + 1 < args.length ? args[i + 1] : ""; };
        if (pages.some(p => p.id === value("--page")))
            page = value("--page");
        if (periods.some(p => p.value === value("--period")))
            period = value("--period");
        load(true);
        if (value("--app") !== "") {
            if (value("--page") === "")
                page = value("--app").startsWith("s:") ? "services" : "applications";
            openApp(value("--app"));
        }
    }
    // Often for the last hour, rarely for a month, and hardly ever behind other windows
    Timer {
        interval: !win.active ? 300000 : win.period === "hour" ? 10000 : win.period === "day" ? 60000 : 300000
        running: true
        repeat: true
        onTriggered: win.load(win.period !== "hour")
    }
    Timer { id: again; interval: 1500; onTriggered: win.load(false) }
    // `fili-stats --shot FILE [MILLISECONDS]`: draws the window into a PNG and quits (documentation, tests without a screen)
    Timer {
        readonly property var args: Qt.application.arguments
        readonly property int at: args.indexOf("--shot")
        interval: at >= 0 && at + 2 < args.length && Number(args[at + 2]) > 0 ? Number(args[at + 2]) : 2500
        running: at >= 0 && at + 1 < args.length
        onTriggered: scene.grabToImage(r => { r.saveToFile(args[at + 1]); Qt.exit(0); })
    }
    Connections {
        target: Fili
        function onThemeChanged() {
            win.showHeader = Fili.header();
            win.showFooter = Fili.footer();
            win.attentionOn = Fili.attention();
        }
    }

    // ---- Commands: the menu of the fili-bar and the assistant (fili-stats ctl) ----------------------------------------
    readonly property var actions: ({
        "about": { on: () => true, run: () => about.show() },
        "overview": { on: () => true, run: () => win.setPage("overview") },
        "applications": { on: () => true, run: () => win.setPage("applications") },
        "services": { on: () => true, run: () => win.setPage("services") },
        "network": { on: () => true, run: () => win.setPage("network") },
        "findings": { on: () => true, run: () => win.setPage("findings") },
        "reports": { on: () => true, run: () => win.setPage("reports") },
        "hour": { on: () => true, run: () => win.setPeriod("hour") },
        "day": { on: () => true, run: () => win.setPeriod("day") },
        "week": { on: () => true, run: () => win.setPeriod("week") },
        "month": { on: () => true, run: () => win.setPeriod("month") },
        "refresh": { on: () => !stats.loading, run: () => win.load(true) },
        "search": { on: () => win.showHeader, run: () => { if (!win.tabled) win.setPage("applications"); search.focusField(); } },
        "back": { on: () => win.appId !== "", run: () => win.openApp("") },
        "start-collector": { on: () => win.stopped, run: () => win.startCollector() },
        "toggle-sidebar": { on: () => true, run: () => sideState.toggle() },
        "toggle-header": { on: () => true, run: () => win.showHeader = !win.showHeader },
        "toggle-footer": { on: () => true, run: () => win.showFooter = !win.showFooter },
        "attention": { on: () => true, run: () => win.attend("") },
        "attention-clear": { on: () => win.attentionText !== "", run: () => win.attentionText = "" },
        "debug": { on: () => true, run: () => debug.open = !debug.open },
        "toggle-window-buttons": { on: () => true, run: () => { win.windowButtons = !win.windowButtons; Fili.setWindowButtons(win.windowButtons); } },
        "window-actions": { on: () => win.windowButtons, run: () => windowPanel.visible ? windowPanel.close() : windowPanel.open() },
        "close": { on: () => true, run: () => win.quit() }
    })
    function runAction(name) {
        const a = actions[name];
        if (!a)
            return { ok: false, error: "unknown action: " + name + " (fili-stats ctl actions lists them)" };
        if (!a.on())
            return { ok: false, error: "action disabled now: " + name };
        a.run();
        return { ok: true };
    }
    Connections {
        target: Fili
        function onCommand(id, verb, arg) {
            let answer;
            if (verb === "action")
                answer = win.runAction(arg.split(" ")[0]);
            else if (verb === "actions")
                answer = { ok: true, actions: Object.keys(win.actions).map(n => ({ name: n, enabled: win.actions[n].on() })) };
            else if (verb === "state")
                answer = { ok: true, page: win.page, period: win.period, app: win.appId, loading: stats.loading, collector: win.collector, findings: win.findings.length };
            else
                answer = { ok: false, error: "unknown command: " + verb };
            Fili.reply(id, JSON.stringify(answer));
        }
    }

    // ---- Shortcuts -----------------------------------------------------------------------------------------------
    Shortcut { sequence: "Ctrl+W"; onActivated: win.quit() }
    Shortcut { sequence: "Ctrl+Q"; onActivated: win.quit() }
    Shortcut { sequence: "Ctrl+1"; onActivated: win.runAction("overview") }
    Shortcut { sequence: "Ctrl+2"; onActivated: win.runAction("applications") }
    Shortcut { sequence: "Ctrl+3"; onActivated: win.runAction("services") }
    Shortcut { sequence: "Ctrl+4"; onActivated: win.runAction("network") }
    Shortcut { sequence: "Ctrl+5"; onActivated: win.runAction("findings") }
    Shortcut { sequence: "Ctrl+6"; onActivated: win.runAction("reports") }
    Shortcut { sequence: "Alt+1"; onActivated: win.runAction("hour") }
    Shortcut { sequence: "Alt+2"; onActivated: win.runAction("day") }
    Shortcut { sequence: "Alt+3"; onActivated: win.runAction("week") }
    Shortcut { sequence: "Alt+4"; onActivated: win.runAction("month") }
    Shortcut { sequence: "Ctrl+R"; onActivated: win.runAction("refresh") }
    Shortcut { sequence: "F5"; onActivated: win.runAction("refresh") }
    Shortcut { sequence: "Ctrl+F"; onActivated: win.runAction("search") }
    Shortcut { sequence: "Escape"; enabled: !about.visible && !windowPanel.visible; onActivated: { if (search.hasFocus) { win.query = ""; search.blurField(); } else win.runAction("back"); } }
    Shortcut { sequence: "Alt+Left"; onActivated: win.runAction("back") }
    Shortcut { sequence: "Ctrl+B"; enabled: !search.hasFocus; onActivated: win.runAction("toggle-sidebar") }
    Shortcut { sequence: "Ctrl+Shift+L"; onActivated: win.runAction("debug") }
    Shortcut { sequence: "Ctrl+Shift+W"; enabled: win.windowButtons; onActivated: win.runAction("window-actions") }

    // Everything that is drawn sits in one item, so that a picture of the window can be taken (--shot)
    Item {
        id: scene
        anchors.fill: parent
        Rectangle { anchors.fill: parent; color: FiliTheme.background; z: -1 }

        // ---- Header ---------------------------------------------------------------------------------------------------
        Rectangle {
            id: toolbar
            width: parent.width
            height: win.showHeader ? FiliTheme.toolbarHeight : 0
            visible: win.showHeader
            color: win.attending ? FiliTheme.accentColor : FiliTheme.background
            MouseArea { anchors.fill: parent; z: -1; enabled: win.attending; onClicked: win.attentionText = "" }
            Rectangle { anchors.bottom: parent.bottom; width: parent.width; height: FiliTheme.borderWidth; color: FiliTheme.divider }
            FiliSidebarToggle {
                id: sidebarButton
                side: sideState
                accented: win.attending
                ink: win.onAccent
                anchors { left: parent.left; leftMargin: FiliTheme.space3; verticalCenter: parent.verticalCenter }
            }
            FiliIconButton {
                id: backButton
                visible: win.appId !== ""
                anchors { left: sidebarButton.right; leftMargin: FiliTheme.space1; verticalCenter: parent.verticalCenter }
                name: "chevron-left"
                tip: Fili.tr("Back")
                hint: "Esc"
                ink: win.attending ? win.onAccent : FiliTheme.text
                onClicked: win.runAction("back")
            }
            Column {
                anchors { left: backButton.visible ? backButton.right : sidebarButton.right; leftMargin: FiliTheme.space3; right: search.visible ? search.left : periodSelect.left; rightMargin: FiliTheme.space3; verticalCenter: parent.verticalCenter }
                Text {
                    width: parent.width
                    elide: Text.ElideRight
                    textFormat: Text.PlainText
                    text: win.heading
                    font.family: FiliTheme.font
                    font.pixelSize: FiliTheme.sizeList
                    font.weight: FiliTheme.weightAccent
                    color: win.attending ? win.onAccent : FiliTheme.text
                }
                Text {
                    width: parent.width
                    elide: Text.ElideRight
                    text: win.summary()
                    font.family: FiliTheme.mono
                    font.pixelSize: FiliTheme.sizeSmall
                    color: win.attending ? win.onAccent : FiliTheme.textSecondary
                }
            }
            Rectangle {
                id: closeButton
                visible: win.windowButtons
                anchors { right: parent.right; rightMargin: (toolbar.height - height) / 2; verticalCenter: parent.verticalCenter }
                width: 28
                height: 24
                radius: FiliTheme.radiusControl
                color: closeArea.pressed ? FiliTheme.danger : closeArea.containsMouse ? FiliTheme.alpha(FiliTheme.danger, 0.75) : "transparent"
                WindowGlyph { anchors.centerIn: parent; kind: "close"; width: 16; height: 16; color: closeArea.containsMouse ? "#ffffff" : win.attending ? win.onAccent : FiliTheme.text }
                MouseArea { id: closeArea; anchors.fill: parent; hoverEnabled: true; onClicked: win.quit() }
                Accessible.role: Accessible.Button
                Accessible.name: Fili.tr("Close window")
            }
            FiliWindowButton {
                id: windowButton
                visible: win.windowButtons
                panel: windowPanel
                anchors { right: closeButton.left; rightMargin: FiliTheme.space1; verticalCenter: parent.verticalCenter }
                ink: win.attending ? win.onAccent : FiliTheme.text
                hoverColor: win.attending ? win.tintHover : FiliTheme.hoverFill
            }
            FiliLiaButton {
                id: liaButton
                visible: Fili.liaAvailable()
                anchors { right: windowButton.visible ? windowButton.left : parent.right; rightMargin: windowButton.visible ? FiliTheme.space1 : FiliTheme.margin; verticalCenter: parent.verticalCenter }
                ink: win.attending ? win.onAccent : FiliTheme.text
            }
            FiliIconButton {
                id: refreshButton
                anchors { right: liaButton.visible ? liaButton.left : windowButton.visible ? windowButton.left : parent.right; rightMargin: liaButton.visible || windowButton.visible ? FiliTheme.space3 : FiliTheme.margin; verticalCenter: parent.verticalCenter }
                name: "refresh"
                tip: Fili.tr("Read the measures again")
                hint: "Ctrl+R"
                ink: win.attending ? win.onAccent : FiliTheme.text
                onClicked: win.runAction("refresh")
            }
            FiliSelect {
                id: periodSelect
                anchors { right: refreshButton.left; rightMargin: FiliTheme.space2; verticalCenter: parent.verticalCenter }
                width: 150
                model: win.periods
                current: win.period
                onPicked: v => win.setPeriod(v)
            }
            FiliTextField {
                id: search
                visible: win.tabled
                anchors { right: periodSelect.left; rightMargin: FiliTheme.space2; verticalCenter: parent.verticalCenter }
                width: Math.min(200, toolbar.width * 0.2)
                search: true
                clearable: true
                placeholder: Fili.tr("Search")
                text: win.query
                onTextEdited: win.query = text
                onCleared: win.query = ""
                onAccepted: table.openCurrent()
            }
        }

        // ---- Sidebar --------------------------------------------------------------------------------------------------
        component PageRow: FiliSidebarRow {
            required property string pageId
            readonly property var entry: win.pages.find(p => p.id === pageId)
            width: parent.width
            label: entry.label
            iconName: entry.icon
            selected: win.page === pageId
            onClicked: win.setPage(pageId)
        }
        FiliSidebar {
            id: side
            anchors { top: toolbar.bottom; bottom: debug.top; left: parent.left }
            folded: sideState.folded
            PageRow { pageId: "overview" }
            FiliSidebarSection {
                id: useSection
                width: parent.width
                title: Fili.tr("Use")
                PageRow { pageId: "applications" }
                PageRow { pageId: "services" }
                PageRow { pageId: "network" }
            }
            FiliSidebarSection {
                id: analysisSection
                width: parent.width
                title: Fili.tr("Analysis")
                PageRow { pageId: "findings"; count: win.findings.length > 0 ? String(win.findings.length) : "" }
                PageRow { pageId: "reports" }
            }
        }

        // ---- Pages ----------------------------------------------------------------------------------------------------
        Item {
            id: pane
            anchors { top: toolbar.bottom; bottom: debug.top; left: side.right; right: parent.right }
            readonly property bool ready: win.data_ !== null && win.data_.rows.length > 0
            OverviewPage { anchors.fill: parent; win: win; visible: pane.ready && win.appId === "" && win.page === "overview" }
            FindingsPage { anchors.fill: parent; win: win; visible: pane.ready && win.appId === "" && win.page === "findings" }
            ReportsPage { anchors.fill: parent; win: win; visible: pane.ready && win.appId === "" && win.page === "reports" }
            AppPage { id: appPage; anchors.fill: parent; win: win; visible: pane.ready && win.appId !== "" }
            Item {
                anchors.fill: parent
                visible: pane.ready && win.tabled
                TimeChart {
                    id: netChart
                    readonly property int wide: win.data_ ? win.data_.series.rx.length : 0
                    visible: win.page === "network"
                    anchors { top: parent.top; topMargin: FiliTheme.margin; left: parent.left; leftMargin: FiliTheme.margin; right: parent.right; rightMargin: FiliTheme.margin }
                    height: visible ? implicitHeight : 0
                    win: win
                    title: Fili.tr("Received and sent")
                    unit: "rate"
                    from: win.data_ ? win.data_.from : 0
                    step: win.data_ ? win.data_.step : 1
                    series: win.data_ ? ["rx", "tx"].map((k, n) => ({ label: n === 0 ? Fili.tr("Received") : Fili.tr("Sent"), color: win.palette_[n], values: win.data_.series[k][0].map((v, i) => v === null ? null : win.data_.series[k].reduce((a, s) => a + s[i], 0)) })) : []
                    onHovered: i => hover = i
                }
                Legend { id: netLegend; visible: netChart.visible; height: visible ? implicitHeight : 0; anchors { top: netChart.bottom; topMargin: FiliTheme.space1; left: netChart.left; right: netChart.right } entries: netChart.series }
                UsageTable {
                    id: table
                    anchors { top: netChart.visible ? netLegend.bottom : parent.top; topMargin: netChart.visible ? FiliTheme.space3 : 0; bottom: parent.bottom; left: parent.left; right: parent.right }
                    win: win
                    rows: win.rows
                    columns: win.page === "network" ? win.netColumns : win.usageColumns
                    sortKey: win.page === "network" ? "net" : "cpu"
                    emptyText: win.query !== "" ? Fili.tr("Nothing matches this search") : Fili.tr("Nothing measured in this period")
                    onOpened: id => win.openApp(id)
                }
            }
            FiliEmptyState {
                anchors.fill: parent
                visible: !pane.ready
                text: win.data_ === null ? Fili.tr("Reading the measures…") : win.stopped ? Fili.tr("Nothing is being measured: the collector does not run.") : Fili.tr("Nothing measured in this period")
            }
        }

        FiliDebugPanel {
            id: debug
            anchors { bottom: statusbar.top; left: parent.left; right: parent.right }
        }

        // ---- Footer ---------------------------------------------------------------------------------------------------
        Rectangle {
            id: statusbar
            anchors.bottom: parent.bottom
            width: parent.width
            height: win.footerShown ? FiliTheme.statusHeight : 0
            visible: win.footerShown
            color: win.attending ? FiliTheme.accentColor : FiliTheme.backgroundDeep
            Rectangle { width: parent.width; height: FiliTheme.borderWidth; color: FiliTheme.divider }
            MouseArea { anchors.fill: parent; enabled: win.attending; onClicked: win.attentionText = "" }
            Text {
                anchors { left: parent.left; leftMargin: FiliTheme.margin; right: startButton.visible ? startButton.left : parent.right; rightMargin: FiliTheme.space3; verticalCenter: parent.verticalCenter }
                elide: Text.ElideRight
                text: win.attending ? win.attentionText : win.footerText()
                font.family: FiliTheme.font
                font.pixelSize: FiliTheme.sizeSmall
                font.weight: win.attending || win.stopped ? FiliTheme.weightAccent : Font.Normal
                color: win.attending ? win.onAccent : win.stopped ? FiliTheme.warning : FiliTheme.textSecondary
            }
            FiliButton {
                id: startButton
                visible: win.stopped && !win.attending
                anchors { right: parent.right; rightMargin: FiliTheme.space3; verticalCenter: parent.verticalCenter; verticalCenterOffset: 1 }
                label: Fili.tr("Start Measuring")
                onClicked: win.runAction("start-collector")
            }
        }

        FiliWindowPanel {
            id: windowPanel
            anchorRight: width - (toolbar.height - closeButton.height) / 2
            anchorTop: toolbar.height + 1
        }
        FiliAboutCard {
            id: about
            appName: "Sismographe"
            tagline: Fili.tr("What the applications of this computer use")
            iconSource: "qrc:/qt/qml/Fili/Stats/icons/fili-stats.svg"
        }
        FiliTooltip { id: tooltip }
    }
}
