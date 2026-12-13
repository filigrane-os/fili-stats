// The tiles of a page, as many on a line as the width allows
import QtQuick
import Fili.UI

Grid {
    id: row
    // [{ label, value, note }]
    property var tiles: []
    readonly property int fit: Math.max(2, Math.min(tiles.length, Math.floor((width + FiliTheme.space4) / (118 + FiliTheme.space4))))
    columns: fit
    columnSpacing: FiliTheme.space4
    rowSpacing: FiliTheme.space4
    Repeater {
        model: row.tiles
        StatTile {
            required property var modelData
            width: (row.width - (row.fit - 1) * row.columnSpacing) / row.fit
            label: modelData.label
            value: modelData.value
            note: modelData.note || ""
        }
    }
}
