// The largest users of one measure, as bars on a common scale
import QtQuick
import Fili.UI

Column {
    id: tops
    required property var win
    property string title
    property string unit: "pct"
    property var rows: []
    property string key: "cpu"
    property string changeKey
    readonly property var largest: rows.filter(r => r[key] > 0).sort((a, b) => b[key] - a[key]).slice(0, 8)
    spacing: 2
    Text { text: tops.title; bottomPadding: FiliTheme.space1; font.family: FiliTheme.font; font.pixelSize: FiliTheme.size; font.weight: FiliTheme.weightAccent; color: FiliTheme.text }
    Repeater {
        model: tops.largest
        Item {
            id: line
            required property var modelData
            width: tops.width
            height: 24
            activeFocusOnTab: true
            Keys.onReturnPressed: tops.win.openApp(modelData.id)
            FocusRing { target: line }
            Rectangle { anchors.fill: parent; radius: FiliTheme.radiusControl; color: over.containsMouse ? FiliTheme.hoverFill : "transparent" }
            Text { id: name; width: Math.min(180, tops.width * 0.28); anchors.verticalCenter: parent.verticalCenter; elide: Text.ElideRight; textFormat: Text.PlainText; text: line.modelData.label; font.family: FiliTheme.font; font.pixelSize: FiliTheme.size; color: FiliTheme.text }
            Rectangle {
                anchors { left: name.right; leftMargin: FiliTheme.space2; verticalCenter: parent.verticalCenter }
                width: Math.max(2, (amount.x - x - FiliTheme.space2) * line.modelData[tops.key] / tops.largest[0][tops.key])
                height: 10
                topRightRadius: 3
                bottomRightRadius: 3
                color: tops.win.palette_[0]
            }
            Text { id: amount; x: tops.width - 200; width: 90; anchors.verticalCenter: parent.verticalCenter; horizontalAlignment: Text.AlignRight; text: tops.win.fmt.value(line.modelData[tops.key], tops.unit); font.family: FiliTheme.mono; font.pixelSize: FiliTheme.sizeSmall; color: FiliTheme.text }
            Text { x: tops.width - 106; width: 102; anchors.verticalCenter: parent.verticalCenter; horizontalAlignment: Text.AlignRight; elide: Text.ElideRight; text: tops.win.fmt.change(line.modelData[tops.changeKey]); font.family: FiliTheme.font; font.pixelSize: FiliTheme.sizeSmall; color: FiliTheme.textSecondary }
            MouseArea { id: over; anchors.fill: parent; hoverEnabled: true; onClicked: tops.win.openApp(line.modelData.id) }
            Accessible.role: Accessible.Button
            Accessible.name: modelData.label
        }
    }
}
