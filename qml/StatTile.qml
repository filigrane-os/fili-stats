// A number of the period and its change since the period before. Tiles sit in a row without boxes: the numbers do the grouping.
import QtQuick
import Fili.UI

Column {
    id: tile
    property string label
    property string value
    property string note
    spacing: 2
    Text { width: parent.width; elide: Text.ElideRight; text: tile.label; font.family: FiliTheme.font; font.pixelSize: FiliTheme.sizeSmall; color: FiliTheme.textSecondary }
    Text { width: parent.width; elide: Text.ElideRight; text: tile.value; font.family: FiliTheme.font; font.pixelSize: 20; font.weight: FiliTheme.weightAccent; color: FiliTheme.text }
    Text { width: parent.width; elide: Text.ElideRight; text: tile.note; font.family: FiliTheme.font; font.pixelSize: FiliTheme.sizeLabel; color: FiliTheme.textSecondary }
}
