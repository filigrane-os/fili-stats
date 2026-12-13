// fili-panel stats (Sismographe): the last hour of the computer, one column a minute, then who used it and what looks
// wrong; a row opens the application on its page. Read once, when the panel opens (`fili-stats glance`).
import QtQuick
import QtQuick.Layouts
import Quickshell
import Quickshell.Io
import qs.bar
import qs.controls
import qs

ColumnLayout {
    id: view
    spacing: FiliTheme.space1
    property var report: null
    property bool failed: false
    readonly property var warnings: (report?.findings ?? []).filter(f => f.severity === "warning")

    function num(v, digits) { return Number(v).toLocaleString(Qt.locale(), "f", digits); }
    function pct(v) { return v === null ? "—" : num(v, v >= 10 ? 0 : 1) + " %"; }
    function mib(v) { return v === null ? "—" : v >= 1024 ? FiliI18n.tr("%1 GiB").replace("%1", num(v / 1024, 1)) : FiliI18n.tr("%1 MiB").replace("%1", num(v, 0)); }
    function last(points) { return (points ?? []).filter(v => v !== null).pop() ?? null; }
    // No measure in the hour (the computer just woke up): say so, never a zero
    readonly property bool measured: last(report?.cpu) !== null
    // The name the user knows; the program name when no launcher has it
    function label(name) { return (name && DesktopEntries.applications.values.length ? DesktopEntries.heuristicLookup(name)?.name : "") || name || FiliI18n.tr("The whole computer"); }
    function open(args) {
        FiliPanel.close();
        FiliTheme.run("fili-stats" + args);
    }
    function openApp(id) { open(id ? " --app '" + id.replace(/'/g, "") + "'" : " --page findings"); }

    Process {
        running: true
        command: ["fili-stats", "glance"]
        stdout: StdioCollector {
            onStreamFinished: {
                try {
                    view.report = JSON.parse(text);
                } catch (e) {
                    view.failed = true;
                }
            }
        }
    }

    // A title, the value of now, and the hour under them
    component Spark: ColumnLayout {
        id: spark
        property string title
        property string value
        property var points: []
        // What a full column stands for; 0 = the highest of the hour
        property real full: 0
        readonly property real highest: full > 0 ? full : Math.max(1, ...points.filter(v => v !== null))
        Layout.fillWidth: true
        Layout.leftMargin: FiliTheme.space2
        Layout.rightMargin: FiliTheme.space2
        Layout.bottomMargin: FiliTheme.space1
        spacing: FiliTheme.space1
        RowLayout {
            spacing: FiliTheme.space2
            Text { Layout.fillWidth: true; elide: Text.ElideRight; text: spark.title; color: FiliTheme.brume; font { family: FiliTheme.font; pixelSize: FiliTheme.sizeList } }
            Text { text: spark.value; color: FiliTheme.brume2; font { family: FiliTheme.mono; pixelSize: FiliTheme.sizeSmall } }
        }
        Item {
            id: plot
            Layout.fillWidth: true
            implicitHeight: 28
            Rectangle { anchors { left: parent.left; right: parent.right; bottom: parent.bottom } height: 1; color: FiliTheme.nuit4 }
            Repeater {
                model: spark.points
                Rectangle {
                    required property var modelData
                    required property int index
                    readonly property real step: plot.width / Math.max(1, spark.points.length)
                    visible: modelData !== null
                    x: Math.round(index * step)
                    width: Math.max(1, Math.round((index + 1) * step) - x - 1)
                    height: Math.max(1, Math.round(plot.height * Math.min(1, (modelData ?? 0) / spark.highest)))
                    y: plot.height - height
                    color: FiliTheme.voile
                }
            }
        }
    }
    component Note: Text {
        Layout.fillWidth: true
        Layout.leftMargin: FiliTheme.space2
        Layout.rightMargin: FiliTheme.space2
        wrapMode: Text.Wrap
        color: FiliTheme.ardoise
        font { family: FiliTheme.font; pixelSize: FiliTheme.sizeList }
    }

    PanelSection { text: FiliI18n.tr("LAST HOUR") }
    Note {
        visible: !view.measured
        text: view.report ? FiliI18n.tr("No measure in the last hour yet") : view.failed ? FiliI18n.tr("The measures could not be read") : FiliI18n.tr("Reading the measures…")
    }
    Spark { visible: view.measured; title: FiliI18n.tr("Processor"); points: view.report?.cpu ?? []; full: 100; value: view.pct(view.last(points)) }
    Spark { visible: view.measured; title: FiliI18n.tr("Memory"); points: view.report?.mem_mib ?? []; full: view.report?.mem_total_mib ?? 0; value: view.mib(view.last(points)) }
    Spark {
        visible: view.measured
        title: FiliI18n.tr("Network")
        points: view.report?.net ?? []
        value: "↓ " + view.mib((view.report?.rx ?? 0) / 1048576) + "  ↑ " + view.mib((view.report?.tx ?? 0) / 1048576)
    }

    PanelSection { visible: (view.report?.top ?? []).length > 0; text: FiliI18n.tr("PROCESSOR, % OF ONE CORE") }
    Repeater {
        model: view.report?.top ?? []
        PanelButton {
            required property var modelData
            objectName: "stats-app"
            label: view.label(modelData.name)
            detail: view.pct(modelData.cpu_pct)
            onClicked: view.openApp(modelData.kind + ":" + modelData.name)
        }
    }
    PanelSection { visible: view.warnings.length > 0; text: FiliI18n.tr("USES TOO MUCH") }
    Repeater {
        model: view.warnings.slice(0, 4)
        PanelButton {
            required property var modelData
            objectName: "stats-finding"
            glyph: ""
            tint: FiliTheme.sable
            label: view.label(modelData.name)
            onClicked: view.openApp(modelData.id)
        }
    }
    PanelButton {
        objectName: "stats-open"
        glyph: ""
        label: FiliI18n.tr("Open Sismographe")
        onClicked: view.open("")
    }
}
