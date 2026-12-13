// The hours of the day, one line per day: when the computer works the most. One hue, from nothing to the busiest hour.
import QtQuick
import Fili.Stats
import Fili.UI

Item {
    id: map
    required property var win
    // { day0, cells: [{ day, hour, cpu, own, net }] }
    property var heat: null
    property string metric: "cpu"
    readonly property string unit: metric === "cpu" ? "pct" : metric === "own" ? "mib" : "bytes"
    readonly property var cells: heat ? heat.cells : []
    readonly property int days: cells.length > 0 ? Math.max(...cells.map(c => c.day)) + 1 : 0
    readonly property real highest: Math.max(1e-9, ...cells.map(c => c[metric]))
    readonly property real cell: (width - 64) / 24
    readonly property int line: days > 10 ? 16 : 22
    property var over: null
    implicitHeight: days * line + 20 + 22
    function dayName(d) { return new Date((heat.day0 + d) * 86400000).toLocaleDateString(Qt.locale(), "ddd d MMM"); }

    Repeater {
        model: map.days
        Text { required property int index; y: index * map.line; height: map.line; width: 60; elide: Text.ElideRight; verticalAlignment: Text.AlignVCenter; text: map.dayName(index); font.family: FiliTheme.font; font.pixelSize: FiliTheme.sizeLabel; color: FiliTheme.textSecondary }
    }
    Repeater {
        model: map.cells
        Rectangle {
            required property var modelData
            readonly property bool current: map.over === modelData
            x: 64 + modelData.hour * map.cell
            y: modelData.day * map.line
            width: map.cell - 2
            height: map.line - 2
            radius: 2
            color: FiliTheme.alpha(map.win.palette_[0], 0.1 + 0.9 * modelData[map.metric] / map.highest)
            border { width: current ? 1 : 0; color: FiliTheme.text }
            MouseArea { anchors.fill: parent; hoverEnabled: true; onEntered: map.over = parent.modelData; onExited: if (map.over === parent.modelData) map.over = null }
        }
    }
    Repeater {
        model: [0, 6, 12, 18]
        Text { required property int modelData; x: 64 + modelData * map.cell; y: map.days * map.line + 2; text: String(modelData).padStart(2, "0") + ":00"; font.family: FiliTheme.mono; font.pixelSize: FiliTheme.sizeLabel; color: FiliTheme.textSecondary }
    }
    Text {
        y: map.days * map.line + 20
        x: 64
        width: parent.width - 64
        elide: Text.ElideRight
        text: map.over ? map.dayName(map.over.day) + ", " + String(map.over.hour).padStart(2, "0") + ":00 · " + map.win.fmt.value(map.over[map.metric], map.unit)
            : Fili.tr("The darkest hour: %1").replace("%1", map.win.fmt.value(map.highest, map.unit))
        font.family: FiliTheme.font
        font.pixelSize: FiliTheme.sizeSmall
        color: FiliTheme.textSecondary
    }
}
