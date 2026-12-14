// Something the rules of the collector noticed: who, what, since when
import QtQuick
import Fili.Stats
import Fili.UI

Rectangle {
    id: row
    required property var win
    property var finding: ({})
    property bool named: true
    readonly property bool link: named && (finding.id || "") !== ""
    function sentence() {
        const said = (finding.args || []).reduce((t, a, i) => t.split("%" + (i + 1)).join(a), Fili.tr(finding.text || ""));
        return finding.client ? said + " (" + Fili.tr("main client: %1").replace("%1", finding.client) + ")" : said;
    }
    implicitHeight: body.height + 2 * FiliTheme.space2
    radius: FiliTheme.radiusControl
    color: link && over.containsMouse ? FiliTheme.hoverFill : "transparent"
    activeFocusOnTab: link
    Keys.onReturnPressed: if (link) win.openApp(finding.id)
    FocusRing { target: row }
    FiliIcon { id: mark; x: row.named ? FiliTheme.space3 : 0; y: FiliTheme.space2 + 1; name: row.finding.warning ? "triangle" : "info"; color: row.finding.warning ? FiliTheme.warning : FiliTheme.textSecondary }
    Column {
        id: body
        anchors { left: mark.right; leftMargin: FiliTheme.space2; right: parent.right; rightMargin: FiliTheme.space3; top: parent.top; topMargin: FiliTheme.space2 }
        spacing: 2
        Text {
            visible: row.named
            width: parent.width
            elide: Text.ElideRight
            textFormat: Text.PlainText
            text: row.finding.label || Fili.tr("The whole computer")
            font.family: FiliTheme.font
            font.pixelSize: FiliTheme.size
            font.weight: FiliTheme.weightAccent
            color: FiliTheme.text
        }
        Text { width: parent.width; wrapMode: Text.Wrap; textFormat: Text.PlainText; text: row.sentence(); font.family: FiliTheme.font; font.pixelSize: FiliTheme.size; color: FiliTheme.text }
        Text {
            width: parent.width
            elide: Text.ElideRight
            text: (row.finding.warning ? Fili.tr("Too much") : Fili.tr("Worth a look")) + (row.finding.since ? " · " + Fili.tr("since %1").replace("%1", row.win.fmt.day(row.finding.since) + " " + row.win.fmt.clock(row.finding.since)) : "")
            font.family: FiliTheme.font
            font.pixelSize: FiliTheme.sizeSmall
            color: FiliTheme.textSecondary
        }
    }
    MouseArea { id: over; anchors.fill: parent; enabled: row.link; hoverEnabled: true; onClicked: row.win.openApp(row.finding.id) }
}
