// The period in a few lists: the largest users of each resource and how they changed, then the hours of the day
import QtQuick
import Fili.Stats
import Fili.UI

Page {
    id: page
    required property var win
    readonly property var rows: (win.data_ ? win.data_.rows : []).filter(r => r.id[0] !== "o")
    TopList { width: parent.width; win: page.win; title: Fili.tr("Processor, in % of one core"); rows: page.rows; key: "cpu"; changeKey: "changeCpu" }
    TopList { width: parent.width; win: page.win; title: Fili.tr("Processor while not in use"); rows: page.rows; key: "bgPct"; changeKey: "" }
    TopList { width: parent.width; win: page.win; title: Fili.tr("Memory of their own"); unit: "mib"; rows: page.rows; key: "own"; changeKey: "changeOwn" }
    TopList { width: parent.width; win: page.win; title: Fili.tr("Network"); unit: "bytes"; rows: page.rows; key: "net"; changeKey: "changeNet" }
    Column {
        width: parent.width
        spacing: FiliTheme.space3
        Item {
            width: parent.width
            height: metric.height
            Text { anchors.verticalCenter: parent.verticalCenter; text: Fili.tr("Hours of the day"); font.family: FiliTheme.font; font.pixelSize: FiliTheme.size; font.weight: FiliTheme.weightAccent; color: FiliTheme.text }
            FiliSelect {
                id: metric
                property string chosen: "cpu"
                anchors.right: parent.right
                model: [{ label: Fili.tr("Processor"), value: "cpu" }, { label: Fili.tr("Memory used"), value: "own" }, { label: Fili.tr("Network"), value: "net" }]
                current: chosen
                onPicked: v => chosen = v
            }
        }
        HeatMap { width: parent.width; win: page.win; heat: page.win.data_ ? page.win.data_.heat : null; metric: metric.chosen }
    }
}
