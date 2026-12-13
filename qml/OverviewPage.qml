// The whole computer over the period: the numbers, then who used the processor, the memory and the network, then what programs
// waited for. One legend and one crosshair for all the charts.
import QtQuick
import Fili.Stats
import Fili.UI

Page {
    id: page
    required property var win
    readonly property var data_: win.data_
    readonly property var fmt: win.fmt
    property int hover: -1
    readonly property var legend: names(data_)
    function names(d) { return d ? d.legend.map(l => ({ id: l.id, label: l.label, color: win.palette_[l.slot] })).concat([{ id: "", label: Fili.tr("Other"), color: "other" }]) : []; }

    // From the data itself, not from `legend`: the two would be a step apart when new data arrives
    function series(metric) { const l = names(data_); return data_ ? data_.series[metric].map((v, i) => ({ label: l[i].label, color: l[i].color, values: v })) : []; }
    function change(now, before) { const c = fmt.change([now, before]); return c === "" ? "" : Fili.tr("%1 since the period before").replace("%1", c); }
    readonly property var tiles: {
        if (!data_)
            return [];
        const d = data_, b = d.before, out = [
            { label: Fili.tr("Processor"), value: fmt.pct(d.busy), note: b ? change(d.busy, b.busy) : "" },
            { label: Fili.tr("Memory used"), value: fmt.mib(d.mem), note: b ? change(d.mem, b.mem) : "" },
            { label: Fili.tr("Network"), value: fmt.bytes(d.net), note: b ? change(d.net, b.net) : "" }
        ];
        if (d.power !== null)
            out.push({ label: Fili.tr("On battery"), value: fmt.num(d.power, 1) + " W" });
        if (d.temp !== null)
            out.push({ label: Fili.tr("Temperature"), value: fmt.num(d.temp, 0) + " °C" });
        out.push({ label: Fili.tr("Measured"), value: fmt.span(d.awake), note: Fili.tr("of %1").replace("%1", fmt.span(d.to - d.from)) });
        return out;
    }

    StatRow { width: parent.width; tiles: page.tiles }
    Legend { width: parent.width; entries: page.legend; onOpened: id => page.win.openApp(id) }
    component Chart: TimeChart {
        width: parent.width
        win: page.win
        from: page.data_ ? page.data_.from : 0
        step: page.data_ ? page.data_.step : 1
        hover: page.hover
        onHovered: i => page.hover = i
    }
    Chart { title: Fili.tr("Processor, in % of one core"); unit: "pct"; series: page.series("cpu"); marks: page.data_ ? page.data_.marks : [] }
    Chart { title: Fili.tr("Memory of their own"); unit: "mib"; series: page.series("own") }
    Chart { title: Fili.tr("Network"); unit: "rate"; series: page.series("net") }
    Column {
        width: parent.width
        spacing: FiliTheme.space1
        Text { text: Fili.tr("Time programs spent waiting"); font.family: FiliTheme.font; font.pixelSize: FiliTheme.size; font.weight: FiliTheme.weightAccent; color: FiliTheme.text }
        Repeater {
            model: [{ key: "cpu", label: Fili.tr("For the processor") }, { key: "mem", label: Fili.tr("For memory") }, { key: "io", label: Fili.tr("For the disk") }]
            Chart {
                required property var modelData
                compact: true
                atLeast: 20
                title: modelData.label
                unit: "pct"
                series: page.data_ ? [{ label: modelData.label, color: FiliTheme.textSecondary, values: page.data_.waited[modelData.key] }] : []
            }
        }
    }
}
