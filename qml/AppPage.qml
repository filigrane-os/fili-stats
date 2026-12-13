// One application or service over the period: its numbers, its curves, what the rules say about it and how its versions compare.
import QtQuick
import Fili.Stats
import Fili.UI

Page {
    id: page
    required property var win
    readonly property var app: win.app
    readonly property var row: app ? app.row : null
    readonly property var data_: win.data_
    readonly property var fmt: win.fmt
    readonly property var found: app ? win.findings.filter(f => f.id === app.id) : []
    property int hover: -1
    readonly property color first: win.palette_[0]
    readonly property color second: win.palette_[1]

    function pair(a, la, b, lb) { return app && app.series ? [{ label: la, color: String(first), values: app.series[a] }, { label: lb, color: String(second), values: app.series[b] }] : []; }
    function delta(c) { const t = fmt.change(c); return t === "" ? "" : Fili.tr("%1 since the period before").replace("%1", t); }
    readonly property var tiles: {
        if (!row)
            return [];
        const r = row, out = [
            { label: Fili.tr("Processor"), value: fmt.pct(r.cpu), note: delta(r.changeCpu) || Fili.tr("of one core") },
            { label: Fili.tr("In the background"), value: fmt.pct(r.bgPct), note: Fili.tr("while not in use") },
            { label: Fili.tr("Memory"), value: fmt.mib(r.own), note: delta(r.changeOwn) || Fili.tr("at most %1").replace("%1", fmt.mib(r.peak)) },
            { label: Fili.tr("Network"), value: fmt.bytes(r.net), note: delta(r.changeNet) },
            { label: Fili.tr("Disk"), value: fmt.bytes(r.rd + r.wr), note: Fili.tr("%1 written").replace("%1", fmt.bytes(r.wr)) },
            { label: Fili.tr("Wakes the processor"), value: Fili.tr("%1/s").replace("%1", fmt.auto(r.wake)) },
            { label: Fili.tr("Running"), value: fmt.span(r.alive), note: r.focus >= 60 ? Fili.tr("%1 in use").replace("%1", fmt.span(r.focus)) : "" }
        ];
        if (r.gpu >= 1)
            out.push({ label: Fili.tr("Graphics"), value: fmt.span(r.gpu) });
        return out;
    }

    Text {
        visible: page.app !== null && page.row === null
        width: parent.width
        wrapMode: Text.Wrap
        text: Fili.tr("It did not run during this period.")
        font.family: FiliTheme.font
        font.pixelSize: FiliTheme.size
        color: FiliTheme.textSecondary
    }
    StatRow { width: parent.width; visible: page.row !== null; tiles: page.tiles }
    Column {
        visible: page.found.length > 0
        width: parent.width
        Repeater {
            model: page.found
            FindingRow { required property var modelData; width: parent.width; win: page.win; finding: modelData; named: false }
        }
    }
    component Chart: Column {
        id: block
        property alias title: chart.title
        property alias unit: chart.unit
        property alias series: chart.series
        visible: page.row !== null
        width: parent.width
        spacing: FiliTheme.space1
        TimeChart {
            id: chart
            width: parent.width
            win: page.win
            from: page.data_ ? page.data_.from : 0
            step: page.data_ ? page.data_.step : 1
            hover: page.hover
            onHovered: i => page.hover = i
        }
        Legend { visible: chart.series.length > 1; width: parent.width; entries: chart.series }
    }
    Chart { title: Fili.tr("Processor, in % of one core"); unit: "pct"; series: page.pair("use", Fili.tr("In use"), "bg", Fili.tr("In the background")) }
    Chart { title: Fili.tr("Memory of its own"); unit: "mib"; series: page.app && page.app.series ? [{ label: Fili.tr("Memory"), color: String(page.first), values: page.app.series.own }] : [] }
    Chart { title: Fili.tr("Network"); unit: "rate"; series: page.pair("rx", Fili.tr("Received"), "tx", Fili.tr("Sent")) }
    Chart { title: Fili.tr("Disk"); unit: "rate"; series: page.pair("rd", Fili.tr("Read"), "wr", Fili.tr("Written")) }
    Column {
        width: parent.width
        spacing: FiliTheme.space2
        visible: page.win.versions !== null && page.win.versions.length > 0
        Text { text: Fili.tr("Versions of the last 30 days"); font.family: FiliTheme.font; font.pixelSize: FiliTheme.size; font.weight: FiliTheme.weightAccent; color: FiliTheme.text }
        UsageTable {
            width: parent.width
            height: implicitHeight
            win: page.win
            flat: true
            links: false
            nameLabel: Fili.tr("Version")
            sortKey: "order"
            rows: (page.win.versions || []).map((v, i) => Object.assign({ id: "", label: v.version, order: -i, secs: v.hours * 3600, rate: v.net * 1048576 }, v))
            columns: [{ key: "bg", label: Fili.tr("Background"), unit: "pct" }, { key: "use", label: Fili.tr("In use"), unit: "pct" }, { key: "own", label: Fili.tr("Memory"), unit: "mib" }, { key: "peak", label: Fili.tr("At most"), unit: "mib" }, { key: "rate", label: Fili.tr("Network per h"), unit: "bytes" }, { key: "secs", label: Fili.tr("Measured"), unit: "span" }]
        }
    }
}
