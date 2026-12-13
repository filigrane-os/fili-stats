// What the rules of the collector noticed over the last week, whatever the period on screen
import QtQuick
import Fili.Stats
import Fili.UI

Page {
    id: page
    required property var win
    Text {
        width: parent.width
        wrapMode: Text.Wrap
        text: !page.win.findingsRead ? Fili.tr("Reading the measures…")
            : page.win.findings.length === 0 ? Fili.tr("Nothing unusual in the last 7 days.")
            : Fili.tr("What stood out in the last 7 days. The most serious comes first.")
        font.family: FiliTheme.font
        font.pixelSize: FiliTheme.size
        color: FiliTheme.textSecondary
    }
    Column {
        width: parent.width
        Repeater {
            model: page.win.findings
            FindingRow { required property var modelData; width: parent.width; win: page.win; finding: modelData }
        }
    }
}
