// Sismographe (fili-stats): in the drawer as long as nothing uses too much (tray = "idle" in module.toml). Click = the
// panel of the last hour, right click = menu. State: `fili-stats findings --json`, read at the start then every hour;
// the measures themselves are only read when the panel opens.
import QtQuick
import Quickshell.Io
import qs
import qs.bar

BarModule {
    id: stats
    panel: "stats"
    panelSource: Qt.resolvedUrl("StatsPanel.qml")
    anchorItem: item
    // Findings worth an incident; the others are only listed by the application
    property int warnings: 0

    Process {
        id: read
        command: ["fili-stats", "findings", "--json"]
        stdout: StdioCollector {
            onStreamFinished: {
                try {
                    stats.warnings = JSON.parse(text).findings.filter(f => f.severity === "warning").length;
                } catch (e) {
                }
            }
        }
    }
    Timer {
        running: true
        repeat: true
        triggeredOnStart: true
        interval: 3600000
        onTriggered: read.running = true
    }

    BarRow {
        BarScript {
            id: item
            panelNeedsVisible: true
            objectName: "stats"
            title: "Sismographe"
            colors: ({ idle: FiliTheme.barMuted, "": FiliTheme.barWarn })
            value: ({
                text: "" + (stats.warnings > 0 ? " " + stats.warnings : ""),
                "class": stats.warnings > 0 ? "" : "idle",
                tooltip: {
                    title: "Sismographe",
                    text: stats.warnings === 0 ? FiliI18n.tr("Nothing uses too much")
                        : stats.warnings === 1 ? FiliI18n.tr("1 thing uses too much")
                        : FiliI18n.tr("%1 things use too much").replace("%1", stats.warnings),
                    hint: FiliI18n.tr("click: the last hour · right click: menu")
                }
            })
            hover.onLeftClicked: stats.togglePanel(hover)
            hover.onRightClicked: stats.contextMenu([{ glyph: "", text: FiliI18n.tr("Open Sismographe"), cmd: "fili-stats", app: true },
                                                     { glyph: "", text: FiliI18n.tr("Open the findings"), cmd: "fili-stats --page findings", app: true }], item)
        }
    }
}
