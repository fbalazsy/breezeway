// Minimal Omarchy-shell QML status pill for Breezeway.
// Polls `breezeway status` on demand or timer; follows active Omarchy palette.
import QtQuick
import QtQuick.Layouts

Item {
    id: root
    implicitWidth: row.implicitWidth + 16
    implicitHeight: 28

    property string peerName: "phone"
    property int batteryPercent: -1
    property bool connected: false
    property string resumeTitle: ""

    signal openMirrorRequested()
    signal resumeRequested()

    Rectangle {
        anchors.fill: parent
        radius: 6
        color: root.connected ? "#22ffffff" : "#11ffffff"
        border.width: 1
        border.color: "#33ffffff"

        RowLayout {
            id: row
            anchors.centerIn: parent
            spacing: 6

            Rectangle {
                width: 7
                height: 7
                radius: 4
                color: root.connected ? "#7aa2f7" : "#565f89"
            }

            Text {
                text: root.batteryPercent >= 0
                    ? root.peerName + " · " + root.batteryPercent + "%"
                    : root.peerName
                color: "#c0caf5"
                font.pixelSize: 12
                font.family: "monospace"
            }

            Text {
                visible: root.resumeTitle.length > 0
                text: "↗ " + root.resumeTitle
                color: "#9ece6a"
                font.pixelSize: 12
                font.family: "monospace"
            }
        }

        MouseArea {
            anchors.fill: parent
            onClicked: root.resumeTitle.length > 0
                ? root.resumeRequested()
                : root.openMirrorRequested()
        }
    }
}
