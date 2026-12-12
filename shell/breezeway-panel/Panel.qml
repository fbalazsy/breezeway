import QtQuick
import QtQuick.Controls
import QtQuick.Layouts
import Quickshell
import Quickshell.Io
import qs.Commons
import qs.Commons as Commons
import qs.Ui

Panel {
  id: root
  moduleName: "breezeway"
  ipcTarget: "breezeway"
  manageIpc: false

  property bool daemonRunning: false
  property var peers: []
  property var activePeer: null
  property string lastActionMsg: ""
  property bool refreshing: false
  property bool centredOnBar: false

  readonly property color foreground: bar ? bar.foreground : Commons.Color.foreground
  readonly property color accent: Commons.Color.accent
  readonly property color dim: Qt.darker(foreground, 1.55)
  readonly property string fontFamily: bar ? bar.fontFamily : Style.font.family
  readonly property real iconSize: Math.max(10, Math.min(24, Number(setting("iconSize", 18))))
  readonly property bool hasConnectedPeer: activePeer !== null && activePeer.connected === true
  readonly property color barIconColor: hasConnectedPeer
    ? barForeground
    : (daemonRunning ? Qt.darker(barForeground, 1.25) : Qt.darker(barForeground, 1.7))

  implicitWidth: button.implicitWidth
  implicitHeight: button.implicitHeight

  function pickActivePeer(list) {
    if (!list || list.length === 0) return null
    for (var i = 0; i < list.length; i++) {
      if (list[i].connected && list[i].info && list[i].info.role === "phone") return list[i]
    }
    for (var j = 0; j < list.length; j++) {
      if (list[j].connected) return list[j]
    }
    for (var k = 0; k < list.length; k++) {
      if (list[k].online) return list[k]
    }
    return list[0]
  }

  function refresh() {
    if (statusProc.running) return
    refreshing = true
    statusBuf = ""
    statusProc.running = true
  }

  function runAction(args, label) {
    lastActionMsg = label + "…"
    Quickshell.execDetached(["/usr/local/bin/breezeway"].concat(args))
    actionClearTimer.restart()
  }

  function toggleDaemon() {
    var verb = daemonRunning ? "stop" : "start"
    lastActionMsg = (daemonRunning ? "Stopping" : "Starting") + " breezeway.service…"
    Quickshell.execDetached(["systemctl", "--user", verb, "breezeway.service"])
    delayedRefresh.restart()
  }

  function takeScreenshot() {
    if (!activePeer) return
    var peer = activePeer.hostname
    var ts = Math.floor(Date.now() / 1000)
    var out = "/tmp/breezeway-" + peer.toLowerCase() + "-" + ts + ".png"
    lastActionMsg = "Capturing " + peer + "…"
    Quickshell.execDetached([
      "bash", "-lc",
      "/usr/local/bin/breezeway shot '" + peer + "' '" + out + "' && notify-send -a Breezeway 'Screenshot saved' '" + out + "'"
    ])
    actionClearTimer.restart()
  }

  function togglePanel() {
    if (root.opened) root.close()
    else {
      root.open()
      refresh()
    }
  }

  property string statusBuf: ""

  Process {
    id: statusProc
    command: ["/usr/local/bin/breezeway", "status", "--json"]
    stdout: SplitParser {
      splitMarker: ""
      onRead: function(chunk) { root.statusBuf += chunk }
    }
    onExited: function(code) {
      root.refreshing = false
      if (code === 0 && root.statusBuf.trim().length > 0) {
        try {
          var doc = JSON.parse(root.statusBuf)
          root.daemonRunning = !!doc.daemon_running
          root.peers = doc.peers || []
          root.activePeer = root.pickActivePeer(root.peers)
        } catch (e) {}
      }
    }
  }

  Timer {
    interval: 15000
    running: true
    repeat: true
    onTriggered: root.refresh()
  }

  Timer {
    id: delayedRefresh
    interval: 900
    repeat: false
    onTriggered: root.refresh()
  }

  Timer {
    id: actionClearTimer
    interval: 3500
    repeat: false
    onTriggered: root.lastActionMsg = ""
  }

  Component.onCompleted: refresh()

  IpcHandler {
    target: root.ipcTarget
    function toggle(): void { root.togglePanel() }
    function open(): void { root.open(); root.refresh() }
    function close(): void { root.close() }
    function refresh(): string { root.refresh(); return "ok" }
  }

  BarIconButton {
    id: button
    anchors.fill: parent
    bar: root.bar
    iconComponent: Component { Item {} }

    Row {
      anchors.centerIn: parent
      spacing: Style.space(4)

      Text {
        text: root.hasConnectedPeer ? "󰄜" : "󰄝"
        color: root.barIconColor
        font.family: root.fontFamily
        font.pixelSize: Style.space(root.iconSize)
        anchors.verticalCenter: parent.verticalCenter
      }

      Text {
        visible: root.hasConnectedPeer && root.activePeer && root.activePeer.info && root.activePeer.info.battery_percent !== null
        text: (root.activePeer && root.activePeer.info && root.activePeer.info.battery_percent !== null)
          ? (root.activePeer.info.battery_percent + "%")
          : ""
        color: root.barForeground
        font.family: root.fontFamily
        font.pixelSize: Style.space(11)
        anchors.verticalCenter: parent.verticalCenter
      }
    }

    onPressed: function(buttonCode) {
      if (buttonCode === Qt.RightButton) root.refresh()
      else root.togglePanel()
    }
  }

  KeyboardPanel {
    id: panel
    anchorItem: button
    owner: root
    bar: root.bar
    open: root.opened
    centerOnBar: root.centredOnBar
    contentWidth: panel.fittedContentWidth(Style.space(350))
    contentHeight: panel.fittedContentHeight(column.implicitHeight, Style.space(540))

    Column {
      id: column
      width: parent.width
      spacing: Style.space(10)

      // Header row
      RowLayout {
        width: parent.width
        spacing: Style.space(8)

        Text {
          text: "󰄜"
          color: root.hasConnectedPeer ? root.accent : root.dim
          font.family: root.fontFamily
          font.pixelSize: Style.space(18)
        }

        Column {
          Layout.fillWidth: true
          spacing: Style.space(1)

          Text {
            text: "Breezeway"
            color: root.foreground
            font.family: root.fontFamily
            font.pixelSize: Style.space(14)
            font.bold: true
          }

          Text {
            text: root.daemonRunning ? "Varlink active · 0 open ports" : "Daemon stopped"
            color: root.dim
            font.family: root.fontFamily
            font.pixelSize: Style.space(11)
          }
        }

        // Refresh button
        Rectangle {
          width: Style.space(28)
          height: Style.space(28)
          radius: Style.space(6)
          color: refreshMa.containsMouse ? Qt.rgba(1, 1, 1, 0.12) : "transparent"

          Text {
            anchors.centerIn: parent
            text: "󰑐"
            color: root.refreshing ? root.accent : root.foreground
            font.family: root.fontFamily
            font.pixelSize: Style.space(14)
          }

          MouseArea {
            id: refreshMa
            anchors.fill: parent
            hoverEnabled: true
            onClicked: root.refresh()
          }
        }

        // Daemon toggle pill
        Rectangle {
          width: Style.space(48)
          height: Style.space(24)
          radius: Style.space(12)
          color: root.daemonRunning ? root.accent : Qt.rgba(1, 1, 1, 0.12)

          Text {
            anchors.centerIn: parent
            text: root.daemonRunning ? "ON" : "OFF"
            color: root.daemonRunning ? Commons.Color.background : root.foreground
            font.family: root.fontFamily
            font.pixelSize: Style.space(10)
            font.bold: true
          }

          MouseArea {
            anchors.fill: parent
            onClicked: root.toggleDaemon()
          }
        }
      }

      PanelSeparator { foreground: root.foreground }

      // Active peer live stats card
      Rectangle {
        visible: root.activePeer !== null
        width: parent.width
        height: activeCol.implicitHeight + Style.space(16)
        radius: Style.space(8)
        color: Qt.rgba(1, 1, 1, 0.05)
        border.width: 1
        border.color: root.hasConnectedPeer ? Qt.rgba(root.accent.r, root.accent.g, root.accent.b, 0.45) : Qt.rgba(1, 1, 1, 0.1)

        Column {
          id: activeCol
          anchors.left: parent.left
          anchors.right: parent.right
          anchors.top: parent.top
          anchors.margins: Style.space(8)
          spacing: Style.space(6)

          RowLayout {
            width: parent.width
            spacing: Style.space(6)

            Rectangle {
              width: Style.space(8)
              height: Style.space(8)
              radius: Style.space(4)
              color: root.hasConnectedPeer ? "#9ece6a" : "#e0af68"
            }

            Text {
              Layout.fillWidth: true
              text: root.activePeer ? root.activePeer.hostname : ""
              color: root.foreground
              font.family: root.fontFamily
              font.pixelSize: Style.space(13)
              font.bold: true
            }

            Text {
              text: (root.activePeer && root.activePeer.via === "usb-adb") ? "USB" : "Tailscale"
              color: root.accent
              font.family: root.fontFamily
              font.pixelSize: Style.space(10)
            }
          }

          // Live stats strip: Battery | RTT | Role
          RowLayout {
            width: parent.width
            spacing: Style.space(12)

            Text {
              text: {
                if (!root.activePeer || !root.activePeer.info) return "󰁹 —"
                var b = root.activePeer.info.battery_percent
                var ch = root.activePeer.info.charging ? " ⚡" : ""
                return b !== null ? ("󰁹 " + b + "%" + ch) : "󰚥 AC"
              }
              color: root.foreground
              font.family: root.fontFamily
              font.pixelSize: Style.space(12)
            }

            Text {
              text: (root.activePeer && root.activePeer.latency_ms !== null)
                ? ("󰓅 " + root.activePeer.latency_ms + " ms")
                : "󰓅 —"
              color: root.foreground
              font.family: root.fontFamily
              font.pixelSize: Style.space(12)
            }

            Text {
              Layout.fillWidth: true
              horizontalAlignment: Text.AlignRight
              text: (root.activePeer && root.activePeer.info) ? root.activePeer.info.role : (root.activePeer ? root.activePeer.os : "")
              color: root.dim
              font.family: root.fontFamily
              font.pixelSize: Style.space(11)
            }
          }

          // Capabilities line
          Text {
            visible: root.activePeer && root.activePeer.info && root.activePeer.info.capabilities
            width: parent.width
            elide: Text.ElideRight
            text: (root.activePeer && root.activePeer.info && root.activePeer.info.capabilities)
              ? root.activePeer.info.capabilities.join(" · ")
              : ""
            color: root.dim
            font.family: root.fontFamily
            font.pixelSize: Style.space(10)
          }

          // Resume activity button if present
          Rectangle {
            visible: root.activePeer && root.activePeer.info && root.activePeer.info.activity !== null
            width: parent.width
            height: Style.space(28)
            radius: Style.space(6)
            color: Qt.rgba(root.accent.r, root.accent.g, root.accent.b, 0.2)

            Text {
              anchors.verticalCenter: parent.verticalCenter
              anchors.left: parent.left
              anchors.right: parent.right
              anchors.margins: Style.space(8)
              elide: Text.ElideRight
              text: (root.activePeer && root.activePeer.info && root.activePeer.info.activity)
                ? ("↗ Resume: " + root.activePeer.info.activity.title)
                : ""
              color: root.foreground
              font.family: root.fontFamily
              font.pixelSize: Style.space(11)
            }

            MouseArea {
              anchors.fill: parent
              onClicked: {
                root.runAction(["resume", root.activePeer.hostname], "Resuming")
                root.close()
              }
            }
          }
        }
      }

      // Quick Controls Grid (2x2)
      GridLayout {
        visible: root.hasConnectedPeer
        width: parent.width
        columns: 2
        columnSpacing: Style.space(6)
        rowSpacing: Style.space(6)

        Repeater {
          model: [
            { icon: "󰅌", label: "Push Clip", action: "clip" },
            { icon: "󰄀", label: "Screenshot", action: "shot" },
            { icon: "󰂚", label: "Ping Phone", action: "notify" },
            { icon: "󰍹", label: "Phone Screen", action: "mirror" }
          ]

          Rectangle {
            required property var modelData
            Layout.fillWidth: true
            height: Style.space(34)
            radius: Style.space(6)
            color: actMa.containsMouse ? Qt.rgba(1, 1, 1, 0.14) : Qt.rgba(1, 1, 1, 0.06)
            border.width: 1
            border.color: Qt.rgba(1, 1, 1, 0.08)

            Row {
              anchors.centerIn: parent
              spacing: Style.space(6)

              Text {
                text: modelData.icon
                color: root.accent
                font.family: root.fontFamily
                font.pixelSize: Style.space(14)
              }

              Text {
                text: modelData.label
                color: root.foreground
                font.family: root.fontFamily
                font.pixelSize: Style.space(11)
              }
            }

            MouseArea {
              id: actMa
              anchors.fill: parent
              hoverEnabled: true
              onClicked: {
                var p = root.activePeer.hostname
                if (modelData.action === "clip") root.runAction(["clip", "push", p], "Pushing clipboard")
                else if (modelData.action === "shot") root.takeScreenshot()
                else if (modelData.action === "notify") root.runAction(["notify", p, "Breezeway", "Ping from morpheus"], "Pinging " + p)
                else if (modelData.action === "mirror") { root.runAction(["mirror", p, "on"], "Opening mirror"); root.close() }
              }
            }
          }
        }
      }

      // Feedback banner
      Text {
        visible: root.lastActionMsg.length > 0
        width: parent.width
        text: root.lastActionMsg
        color: root.accent
        font.family: root.fontFamily
        font.pixelSize: Style.space(11)
      }

      PanelSeparator { foreground: root.foreground }

      // All discovered peers
      Column {
        width: parent.width
        spacing: Style.space(4)

        Text {
          text: "DEVICES (" + root.peers.length + ")"
          color: root.dim
          font.family: root.fontFamily
          font.pixelSize: Style.space(10)
          font.bold: true
        }

        Repeater {
          model: root.peers

          RowLayout {
            required property var modelData
            width: parent.width
            spacing: Style.space(8)

            Rectangle {
              width: Style.space(6)
              height: Style.space(6)
              radius: Style.space(3)
              color: modelData.connected ? "#9ece6a" : (modelData.online ? "#7aa2f7" : root.dim)
            }

            Text {
              Layout.fillWidth: true
              elide: Text.ElideRight
              text: modelData.hostname
              color: modelData.online ? root.foreground : root.dim
              font.family: root.fontFamily
              font.pixelSize: Style.space(12)
            }

            Text {
              text: modelData.connected && modelData.latency_ms !== null
                ? (modelData.latency_ms + " ms")
                : (modelData.online ? modelData.via : "offline")
              color: root.dim
              font.family: root.fontFamily
              font.pixelSize: Style.space(11)
            }
          }
        }
      }
    }
  }
}
