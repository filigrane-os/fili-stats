// A table of measures: a click on a column sorts it (largest first, again: smallest first), Enter or a click opens the line.
// The columns that do not fit leave from the right; the numbers they held are in the page of the application.
import QtQuick
import Fili.Stats
import Fili.UI

FocusScope {
    id: table
    required property var win
    property var rows: []
    // [{ key, label, unit }], the name column comes on its own
    property var columns: []
    property string nameLabel: Fili.tr("Name")
    property string sortKey: "cpu"
    property bool descending: true
    property string emptyText
    // The rows of a page that scrolls as a whole: the table takes its full height
    property bool flat: false
    property bool links: true
    signal opened(string id)

    readonly property int columnWidth: 104
    readonly property var shown: columns.slice(0, Math.max(1, Math.floor((width - 170) / columnWidth)))
    readonly property var sorted: {
        const k = sortKey, d = descending ? -1 : 1;
        const text = k === "label";
        return rows.slice().sort((a, b) => text ? -d * a.label.localeCompare(b.label) : d * ((a[k] || 0) - (b[k] || 0)));
    }
    implicitHeight: head.height + sorted.length * FiliTheme.rowHeight
    function sortBy(key) {
        if (sortKey === key)
            descending = !descending;
        else {
            sortKey = key;
            descending = true;
        }
    }
    function step(n) { if (list.count > 0) list.currentIndex = Math.max(0, Math.min(list.count - 1, list.currentIndex + n)); }
    function openCurrent() { if (links && list.currentIndex >= 0 && list.currentIndex < sorted.length) opened(sorted[list.currentIndex].id); }

    component HeadCell: Item {
        id: cell
        property string key
        property string label
        property bool number: true
        readonly property bool current: table.sortKey === key
        height: head.height
        activeFocusOnTab: !table.flat
        Keys.onReturnPressed: table.sortBy(key)
        Keys.onSpacePressed: table.sortBy(key)
        FocusRing { target: cell }
        Text {
            anchors { left: cell.number ? undefined : parent.left; leftMargin: FiliTheme.space3; right: cell.number ? parent.right : undefined; rightMargin: FiliTheme.space3; verticalCenter: parent.verticalCenter }
            width: Math.min(implicitWidth, parent.width - FiliTheme.space3)
            elide: Text.ElideRight
            text: cell.label + (cell.current && !table.flat ? (table.descending ? " ↓" : " ↑") : "")
            font.family: FiliTheme.font
            font.pixelSize: FiliTheme.sizeSmall
            font.weight: cell.current && !table.flat ? FiliTheme.weightAccent : Font.Normal
            color: cell.current && !table.flat ? FiliTheme.text : FiliTheme.textSecondary
        }
        MouseArea { anchors.fill: parent; enabled: !table.flat; onClicked: table.sortBy(cell.key) }
        Accessible.role: Accessible.ColumnHeader
        Accessible.name: label
    }

    Item {
        id: head
        width: parent.width
        height: 28
        HeadCell { key: "label"; label: table.nameLabel; number: false; width: parent.width - table.shown.length * table.columnWidth }
        Row {
            anchors.right: parent.right
            Repeater {
                model: table.shown
                HeadCell { required property var modelData; key: modelData.key; label: modelData.label; width: table.columnWidth }
            }
        }
        Rectangle { anchors.bottom: parent.bottom; width: parent.width; height: FiliTheme.borderWidth; color: FiliTheme.divider }
    }
    ListView {
        id: list
        anchors { top: head.bottom; bottom: parent.bottom; left: parent.left; right: parent.right }
        clip: true
        focus: true
        activeFocusOnTab: true
        interactive: !table.flat
        boundsBehavior: Flickable.StopAtBounds
        // By index: new measures move the numbers, not the list nor the line in hand
        model: table.sorted.length
        currentIndex: -1
        Keys.onReturnPressed: table.openCurrent()
        KineticScroll { enabled: !table.flat }
        delegate: Rectangle {
            id: row
            required property int index
            readonly property var entry: table.sorted[index] || ({})
            width: list.width
            height: FiliTheme.rowHeight
            color: ListView.isCurrentItem && list.activeFocus ? FiliTheme.selection : over.containsMouse && table.links ? FiliTheme.hoverFill : "transparent"
            Text {
                anchors { left: parent.left; leftMargin: FiliTheme.space3; right: cells.left; rightMargin: FiliTheme.space2; verticalCenter: parent.verticalCenter }
                elide: Text.ElideRight
                textFormat: Text.PlainText
                text: row.entry.label || ""
                font.family: FiliTheme.font
                font.pixelSize: FiliTheme.size
                color: FiliTheme.text
            }
            Row {
                id: cells
                anchors { right: parent.right; verticalCenter: parent.verticalCenter }
                Repeater {
                    model: table.shown
                    Text {
                        required property var modelData
                        readonly property var amount: row.entry[modelData.key]
                        width: table.columnWidth
                        rightPadding: FiliTheme.space3
                        horizontalAlignment: Text.AlignRight
                        elide: Text.ElideRight
                        text: table.win.fmt.value(amount, modelData.unit)
                        font.family: FiliTheme.mono
                        font.pixelSize: FiliTheme.sizeSmall
                        color: amount > 0 ? FiliTheme.text : FiliTheme.textSecondary
                    }
                }
            }
            MouseArea { id: over; anchors.fill: parent; enabled: table.links; hoverEnabled: true; onClicked: { list.currentIndex = row.index; list.forceActiveFocus(); table.opened(row.entry.id); } }
            Accessible.role: Accessible.Row
            Accessible.name: row.entry.label || ""
        }
    }
    FiliScrollBar { flick: list; visible: !table.flat; anchors { top: list.top; bottom: list.bottom; right: list.right } }
    FiliEmptyState { anchors.fill: list; visible: table.rows.length === 0 && table.emptyText !== ""; markWidth: 0; text: table.emptyText }
}
