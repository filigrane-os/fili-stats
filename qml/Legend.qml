// Whose colour is whose, for every chart of a page. A name opens the page of the application.
import QtQuick
import Fili.UI

Flow {
    id: legend
    // [{ label, color, id }]
    property var entries: []
    signal opened(string id)
    spacing: FiliTheme.space3
    Repeater {
        model: legend.entries
        Item {
            id: entry
            required property var modelData
            readonly property bool link: (modelData.id || "") !== ""
            width: name.x + name.width
            height: 20
            activeFocusOnTab: link
            Keys.onReturnPressed: if (link) legend.opened(modelData.id)
            FocusRing { target: entry }
            Rectangle { id: dot; width: 10; height: 10; radius: 2; anchors.verticalCenter: parent.verticalCenter; color: entry.modelData.color === "other" ? FiliTheme.alpha(FiliTheme.text, 0.25) : entry.modelData.color }
            Text {
                id: name
                anchors { left: dot.right; leftMargin: 6; verticalCenter: parent.verticalCenter }
                width: Math.min(implicitWidth, 180)
                elide: Text.ElideRight
                textFormat: Text.PlainText
                text: entry.modelData.label
                font.family: FiliTheme.font
                font.pixelSize: FiliTheme.sizeSmall
                font.underline: over.containsMouse && entry.link
                color: FiliTheme.text
            }
            MouseArea { id: over; anchors.fill: parent; enabled: entry.link; hoverEnabled: true; onClicked: legend.opened(entry.modelData.id) }
            Accessible.role: link ? Accessible.Button : Accessible.StaticText
            Accessible.name: modelData.label
        }
    }
}
