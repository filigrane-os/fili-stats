// A measure over time: stacked bands (the share of each application) or lines, with the holes where the computer slept.
// The curves are painted once for each new set of data; the crosshair and the values under the pointer are ordinary items above,
// so that moving the pointer repaints nothing. `hover` is the step under the pointer, shared by the charts of a page.
import QtQuick
import Fili.Stats
import Fili.UI

Item {
    id: chart
    required property var win
    property string title
    property string unit: "pct"
    // [{ label, color, values: [number or null] }], the first one at the bottom of the stack
    property var series: []
    property bool stacked: true
    // A strip of one series: its title on the left, no axis
    property bool compact: false
    property real atLeast: 0 // smallest top of the scale
    property real from: 0
    property real step: 1
    property var marks: []
    property int hover: -1
    signal hovered(int index)

    readonly property var fmt: win.fmt
    readonly property int count: series.length > 0 ? series[0].values.length : 0
    readonly property var sums: {
        const out = [];
        for (let i = 0; i < count; i++) {
            const v = series.map(s => s.values[i]);
            out.push(v[0] === null ? null : stacked ? v.reduce((a, b) => a + b, 0) : Math.max(...v));
        }
        return out;
    }
    readonly property real highest: Math.max(0, ...sums.filter(v => v !== null))
    readonly property real scaleTop: Math.max(atLeast, fmt.ceiling(highest * 1.02, unit))
    readonly property bool dated: step * count > 2 * 86400
    // Round hours (or midnights) with room for their labels
    readonly property var ticks: {
        const out = [], span = step * count;
        if (span <= 0 || plot.width <= 0)
            return out;
        const fit = Math.max(2, Math.floor(plot.width / 70));
        const every = [600, 900, 1800, 3600, 7200, 10800, 14400, 21600, 43200, 86400, 172800, 345600, 604800].find(s => span / s <= fit) || 1209600;
        // Local midnight: the hours of the axis are those of the clock
        const start = new Date(from * 1000);
        start.setHours(0, 0, 0, 0);
        for (let t = start.getTime() / 1000; t < from + span; t += every)
            if (t >= from)
                out.push({ t: t, x: (t - from) / span });
        return out;
    }
    implicitHeight: compact ? 34 : 176
    z: area.containsMouse ? 2 : 0

    function color(c) { return c === "other" ? FiliTheme.alpha(FiliTheme.text, 0.25) : c; }

    Text {
        id: heading
        anchors { left: parent.left; verticalCenter: chart.compact ? plot.verticalCenter : undefined }
        width: chart.compact ? 150 : implicitWidth
        elide: Text.ElideRight
        text: chart.title
        font.family: FiliTheme.font
        font.pixelSize: chart.compact ? FiliTheme.sizeSmall : FiliTheme.size
        font.weight: chart.compact ? Font.Normal : FiliTheme.weightAccent
        color: chart.compact ? FiliTheme.textSecondary : FiliTheme.text
    }
    Text {
        visible: !chart.compact && chart.hover >= 0 && chart.hover < chart.count && chart.stacked && !area.containsMouse
        anchors { right: parent.right; baseline: heading.baseline }
        text: visible ? chart.fmt.value(chart.sums[chart.hover], chart.unit) : ""
        font.family: FiliTheme.mono
        font.pixelSize: FiliTheme.sizeSmall
        color: FiliTheme.text
    }

    Item {
        id: plot
        anchors { left: parent.left; leftMargin: chart.compact ? 158 : 0; right: parent.right; rightMargin: chart.compact ? 0 : 64; top: chart.compact ? parent.top : heading.bottom; topMargin: chart.compact ? 4 : FiliTheme.space2; bottom: parent.bottom; bottomMargin: chart.compact ? 4 : 20 }
        Repeater {
            model: chart.compact ? [0] : [0, 0.5, 1]
            Item {
                id: line
                required property real modelData
                y: Math.round((1 - modelData) * plot.height)
                width: plot.width
                Rectangle { width: parent.width; height: 1; color: FiliTheme.alpha(FiliTheme.text, line.modelData === 0 ? 0.25 : 0.08) }
                Text {
                    visible: !chart.compact
                    anchors { left: parent.right; leftMargin: FiliTheme.space2; verticalCenter: parent.top }
                    text: line.modelData === 0 ? "0" : chart.fmt.axis(chart.scaleTop * line.modelData, chart.unit)
                    font.family: FiliTheme.mono
                    font.pixelSize: FiliTheme.sizeLabel
                    color: FiliTheme.textSecondary
                }
            }
        }
        Repeater {
            model: chart.compact ? [] : chart.ticks
            Text {
                required property var modelData
                x: Math.max(0, Math.min(plot.width - width, modelData.x * plot.width - width / 2))
                y: plot.height + 4
                text: chart.dated ? chart.fmt.day(modelData.t) : chart.fmt.clock(modelData.t)
                font.family: FiliTheme.mono
                font.pixelSize: FiliTheme.sizeLabel
                color: FiliTheme.textSecondary
            }
        }
        Canvas {
            id: canvas
            anchors.fill: parent
            readonly property var key: [chart.series, chart.scaleTop, FiliTheme.light, FiliTheme.background, FiliTheme.text]
            onKeyChanged: requestPaint()
            onPaint: {
                const c = getContext("2d");
                c.reset();
                const n = chart.count, w = width / Math.max(1, n), h = height, k = h / chart.scaleTop;
                // Stretches without a hole
                const runs = [];
                for (let i = 0; i < n; i++) {
                    if (chart.sums[i] === null)
                        continue;
                    if (runs.length === 0 || runs[runs.length - 1].end !== i - 1)
                        runs.push({ start: i, end: i });
                    else
                        runs[runs.length - 1].end = i;
                }
                for (const r of runs) {
                    const xs = [], low = [];
                    xs.push(r.start * w);
                    for (let i = r.start; i <= r.end; i++)
                        xs.push((i + 0.5) * w);
                    xs.push((r.end + 1) * w);
                    const at = j => Math.max(r.start, Math.min(r.end, r.start + j - 1));
                    for (let j = 0; j < xs.length; j++)
                        low.push(0);
                    for (const s of chart.series) {
                        const high = xs.map((x, j) => (chart.stacked ? low[j] : 0) + s.values[at(j)]);
                        const line = () => { c.beginPath(); xs.forEach((x, j) => j === 0 ? c.moveTo(x, h - high[j] * k) : c.lineTo(x, h - high[j] * k)); };
                        if (chart.stacked) {
                            line();
                            for (let j = xs.length - 1; j >= 0; j--)
                                c.lineTo(xs[j], h - low[j] * k);
                            c.closePath();
                            c.fillStyle = chart.color(s.color);
                            c.fill();
                            // The gap between two bands
                            if (chart.series.length > 1) {
                                line();
                                c.strokeStyle = FiliTheme.background;
                                c.lineWidth = 1;
                                c.stroke();
                            }
                            for (let j = 0; j < xs.length; j++)
                                low[j] = high[j];
                        } else {
                            line();
                            c.strokeStyle = chart.color(s.color);
                            c.lineWidth = 1.5;
                            c.lineJoin = "round";
                            c.stroke();
                        }
                    }
                }
            }
        }
        // A new version of an application
        Repeater {
            model: chart.marks
            Rectangle {
                required property var modelData
                x: Math.round((modelData.t - chart.from) / (chart.step * chart.count) * plot.width)
                width: 1
                height: plot.height
                color: FiliTheme.alpha(FiliTheme.text, 0.45)
                Rectangle { anchors { horizontalCenter: parent.horizontalCenter; verticalCenter: parent.top } width: 7; height: 7; rotation: 45; antialiasing: true; color: FiliTheme.text }
            }
        }
        Rectangle {
            visible: chart.hover >= 0 && chart.hover < chart.count
            x: Math.round((chart.hover + 0.5) / Math.max(1, chart.count) * plot.width)
            width: 1
            height: plot.height
            color: FiliTheme.alpha(FiliTheme.text, 0.6)
        }
        MouseArea {
            id: area
            anchors.fill: parent
            hoverEnabled: true
            acceptedButtons: Qt.NoButton
            onPositionChanged: m => chart.hovered(Math.max(0, Math.min(chart.count - 1, Math.floor(m.x / width * chart.count))))
            onExited: chart.hovered(-1)
        }
        // What the crosshair crosses, the largest first
        Rectangle {
            id: card
            readonly property bool after: chart.hover < chart.count / 2
            readonly property var lines: {
                if (!area.containsMouse || chart.hover < 0 || chart.hover >= chart.count || chart.sums[chart.hover] === null)
                    return [];
                const v = chart.series.map(s => ({ label: s.label, color: s.color, value: s.values[chart.hover] })).filter(s => s.value > 0 || !chart.stacked);
                return chart.stacked ? v.sort((a, b) => b.value - a.value) : v;
            }
            readonly property var versions: area.containsMouse ? chart.marks.filter(m => Math.floor((m.t - chart.from) / chart.step) === chart.hover) : []
            visible: area.containsMouse && chart.hover >= 0
            x: after ? Math.min(plot.width - width, (chart.hover + 0.5) / Math.max(1, chart.count) * plot.width + 10) : Math.max(0, (chart.hover + 0.5) / Math.max(1, chart.count) * plot.width - width - 10)
            y: chart.compact ? -height - 2 : 0
            width: 250
            height: body.height + 2 * FiliTheme.space2
            radius: FiliTheme.radiusControl
            color: FiliTheme.surface
            border { width: FiliTheme.borderWidth; color: FiliTheme.border }
            Column {
                id: body
                x: FiliTheme.space2
                y: FiliTheme.space2
                width: parent.width - 2 * FiliTheme.space2
                spacing: 2
                Item {
                    width: parent.width
                    height: when.height
                    Text { id: when; text: chart.hover >= 0 ? chart.fmt.moment(chart.from + chart.hover * chart.step, chart.step) : ""; font.family: FiliTheme.font; font.pixelSize: FiliTheme.sizeSmall; color: FiliTheme.textSecondary }
                    Text {
                        anchors.right: parent.right
                        text: chart.hover < 0 || chart.hover >= chart.count ? "" : chart.sums[chart.hover] === null ? Fili.tr("Not measured") : chart.stacked ? chart.fmt.value(chart.sums[chart.hover], chart.unit) : ""
                        font.family: FiliTheme.mono
                        font.pixelSize: FiliTheme.sizeSmall
                        font.weight: FiliTheme.weightAccent
                        color: FiliTheme.text
                    }
                }
                Repeater {
                    model: chart.series.length > 1 ? card.lines : chart.compact ? card.lines : []
                    Item {
                        id: entry
                        required property var modelData
                        width: body.width
                        height: 17
                        Rectangle { id: dot; width: 8; height: 8; radius: 2; anchors.verticalCenter: parent.verticalCenter; color: chart.color(entry.modelData.color) }
                        Text { anchors { left: dot.right; leftMargin: FiliTheme.space2; right: amount.left; rightMargin: FiliTheme.space2; verticalCenter: parent.verticalCenter } elide: Text.ElideRight; textFormat: Text.PlainText; text: entry.modelData.label; font.family: FiliTheme.font; font.pixelSize: FiliTheme.sizeSmall; color: FiliTheme.textSecondary }
                        Text { id: amount; anchors { right: parent.right; verticalCenter: parent.verticalCenter } text: chart.fmt.value(entry.modelData.value, chart.unit); font.family: FiliTheme.mono; font.pixelSize: FiliTheme.sizeSmall; color: FiliTheme.text }
                    }
                }
                Repeater {
                    model: card.versions
                    Text {
                        required property var modelData
                        width: body.width
                        elide: Text.ElideRight
                        textFormat: Text.PlainText
                        text: modelData.label + " " + modelData.from + " → " + modelData.to
                        font.family: FiliTheme.font
                        font.pixelSize: FiliTheme.sizeSmall
                        color: FiliTheme.text
                    }
                }
            }
        }
    }
    Accessible.role: Accessible.Chart
    Accessible.name: title
}
