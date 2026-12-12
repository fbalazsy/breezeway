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
  property string selectedHost: ""
  property var activePeer: null
  property string lastActionMsg: ""
  property bool refreshing: false
  property bool centredOnBar: false

  readonly property color foreground: bar ? bar.foreground : Commons.Color.foreground
  readonly property color accent: Commons.Color.accent
  readonly property color dim: Qt.darker(foreground, 1.55)
  readonly property string fontFamily: bar ? bar.fontFamily : Style.font.family
  readonly property real iconSize: Math.max(12, Math.min(24, Number(setting("iconSize", 18))))
  readonly property int connectedCount: {
    var c = 0
    for (var i = 0; i < peers.length; i++) if (peers[i].connected) c++
    return c
  }
  readonly property var primaryPhone: {
    for (var i = 0; i < peers.length; i++) {
      if (peers[i].connected && peers[i].info && peers[i].info.role === "phone") return peers[i]
    }
    return null
  }
  readonly property bool hasConnectedPeer: connectedCount > 0
  readonly property color barIconColor: hasConnectedPeer
    ? barForeground
    : (daemonRunning ? Qt.darker(barForeground, 1.25) : Qt.darker(barForeground, 1.7))

  implicitWidth: button.implicitWidth
  implicitHeight: button.implicitHeight

  function resolveActivePeer(list) {
    if (!list || list.length === 0) return null
    if (selectedHost.length > 0) {
      for (var s = 0; s < list.length; s++) {
        if (list[s].hostname === selectedHost) return list[s]
      }
    }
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

  function selectPeer(host) {
    selectedHost = host
    activePeer = resolveActivePeer(peers)
  }

  function refresh() {
    if (statusProc.running) return
    refreshing = true
    statusBuf = ""
    statusProc.running = true
  }

  function runAction(args, label) {
    lastActionMsg = label + "…"
    Quickshell.execDetached(["breezeway"].concat(args))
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
    var home = Quickshell.env("HOME") || "/tmp"
    var out = home + "/Pictures/breezeway-" + peer.toLowerCase() + "-" + ts + ".png"
    lastActionMsg = "Saving screenshot → " + out
    Quickshell.execDetached(["breezeway", "shot", peer, out])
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
    command: ["breezeway", "status", "--json"]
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
          var list = doc.peers || []
          list.sort(function(a, b) {
            var sa = (a.connected ? 2 : 0) + (a.online ? 1 : 0)
            var sb = (b.connected ? 2 : 0) + (b.online ? 1 : 0)
            if (sb !== sa) return sb - sa
            return String(a.hostname).localeCompare(String(b.hostname))
          })
          root.peers = list
          root.activePeer = root.resolveActivePeer(list)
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

    BridgeIcon {
      x: Math.round((button.width - width) / 2)
      y: Math.round((button.height - height) / 2)
      size: Style.bar.iconSize > 0 ? Math.round(Style.bar.iconSize) : Style.space(root.iconSize)
      iconColor: root.barIconColor
      activeDotColor: root.accent
      active: root.hasConnectedPeer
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
    contentWidth: panel.fittedContentWidth(Style.space(360))
    contentHeight: panel.fittedContentHeight(column.implicitHeight, Style.space(560))

    Column {
      id: column
      width: parent.width
      spacing: Style.space(10)

      // Header row with bridge icon
      RowLayout {
        width: parent.width
        spacing: Style.space(8)

        BridgeIcon {
          Layout.alignment: Qt.AlignVCenter
          size: Style.space(20)
          iconColor: root.foreground
          activeDotColor: root.accent
          active: root.hasConnectedPeer
        }

        Column {
          Layout.fillWidth: true
          Layout.alignment: Qt.AlignVCenter
          spacing: Style.space(1)

          Text {
            text: "Breezeway"
            color: root.foreground
            font.family: root.fontFamily
            font.pixelSize: Style.space(14)
            font.bold: true
            verticalAlignment: Text.AlignVCenter
          }

          Text {
            width: parent.width
            elide: Text.ElideRight
            text: root.daemonRunning
              ? (root.connectedCount + " connected · Varlink")
              : "Daemon stopped"
            color: root.dim
            font.family: root.fontFamily
            font.pixelSize: Style.space(11)
            verticalAlignment: Text.AlignVCenter
          }
        }

        Rectangle {
          Layout.alignment: Qt.AlignVCenter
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
            verticalAlignment: Text.AlignVCenter
          }

          MouseArea {
            id: refreshMa
            anchors.fill: parent
            hoverEnabled: true
            onClicked: root.refresh()
          }
        }

        Rectangle {
          Layout.alignment: Qt.AlignVCenter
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
            verticalAlignment: Text.AlignVCenter
          }

          MouseArea {
            anchors.fill: parent
            onClicked: root.toggleDaemon()
          }
        }
      }

      PanelSeparator { foreground: root.foreground }

      // Selected peer live stats card
      Rectangle {
        visible: root.activePeer !== null
        width: parent.width
        height: activeCol.implicitHeight + Style.space(16)
        radius: Style.space(8)
        color: Qt.rgba(1, 1, 1, 0.05)
        border.width: 1
        border.color: (root.activePeer && root.activePeer.connected)
          ? Qt.rgba(root.accent.r, root.accent.g, root.accent.b, 0.45)
          : Qt.rgba(1, 1, 1, 0.1)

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
              Layout.alignment: Qt.AlignVCenter
              width: Style.space(8)
              height: Style.space(8)
              radius: Style.space(4)
              color: (root.activePeer && root.activePeer.connected) ? "#9ece6a" : "#e0af68"
            }

            Text {
              Layout.fillWidth: true
              Layout.alignment: Qt.AlignVCenter
              text: root.activePeer ? root.activePeer.hostname : ""
              color: root.foreground
              font.family: root.fontFamily
              font.pixelSize: Style.space(13)
              font.bold: true
              verticalAlignment: Text.AlignVCenter
            }

            Text {
              Layout.alignment: Qt.AlignVCenter
              text: {
                if (!root.activePeer) return ""
                if (root.activePeer.via === "usb-adb") {
                  return String(root.activePeer.address || "").indexOf("wifi:") === 0 ? "Wi-Fi" : "USB"
                }
                return "Tailscale"
              }
              color: root.accent
              font.family: root.fontFamily
              font.pixelSize: Style.space(10)
              verticalAlignment: Text.AlignVCenter
            }
          }

          // Live stats strip: Power | RTT | Role
          RowLayout {
            width: parent.width
            spacing: Style.space(14)

            Row {
              Layout.alignment: Qt.AlignVCenter
              spacing: Style.space(5)

              Text {
                anchors.verticalCenter: parent.verticalCenter
                text: (root.activePeer && root.activePeer.info && root.activePeer.info.charging) ? "󰂄" : "󰁹"
                color: root.foreground
                font.family: root.fontFamily
                font.pixelSize: Style.space(13)
                verticalAlignment: Text.AlignVCenter
              }

              Text {
                anchors.verticalCenter: parent.verticalCenter
                text: {
                  if (!root.activePeer || !root.activePeer.info) return "—"
                  var b = root.activePeer.info.battery_percent
                  return b !== null ? (b + "%") : "AC"
                }
                color: root.foreground
                font.family: root.fontFamily
                font.pixelSize: Style.space(12)
                verticalAlignment: Text.AlignVCenter
              }
            }

            Row {
              Layout.alignment: Qt.AlignVCenter
              spacing: Style.space(5)

              Text {
                anchors.verticalCenter: parent.verticalCenter
                text: "󰓅"
                color: root.foreground
                font.family: root.fontFamily
                font.pixelSize: Style.space(13)
                verticalAlignment: Text.AlignVCenter
              }

              Text {
                anchors.verticalCenter: parent.verticalCenter
                text: (root.activePeer && root.activePeer.latency_ms !== null)
                  ? (root.activePeer.latency_ms + " ms")
                  : "—"
                color: root.foreground
                font.family: root.fontFamily
                font.pixelSize: Style.space(12)
                verticalAlignment: Text.AlignVCenter
              }
            }

            Text {
              Layout.fillWidth: true
              Layout.alignment: Qt.AlignVCenter
              horizontalAlignment: Text.AlignRight
              text: (root.activePeer && root.activePeer.info)
                ? root.activePeer.info.role
                : (root.activePeer ? root.activePeer.os : "")
              color: root.dim
              font.family: root.fontFamily
              font.pixelSize: Style.space(11)
              verticalAlignment: Text.AlignVCenter
            }
          }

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

      // Quick Controls Grid (2x2) for the selected connected peer
      GridLayout {
        visible: root.activePeer !== null && root.activePeer.connected === true
        width: parent.width
        columns: 2
        columnSpacing: Style.space(6)
        rowSpacing: Style.space(6)

        Repeater {
          model: [
            { icon: "󰅌", label: "Push Clip", action: "clip" },
            { icon: "󰄀", label: "Screenshot", action: "shot" },
            { icon: "󰂚", label: "Ping Device", action: "notify" },
            { icon: "󰍹", label: "Screen Mirror", action: "mirror" }
          ]

          Rectangle {
            required property var modelData
            Layout.fillWidth: true
            height: Style.space(34)
            radius: Style.space(6)
            color: actMa.containsMouse ? Qt.rgba(1, 1, 1, 0.14) : Qt.rgba(1, 1, 1, 0.06)
            border.width: 1
            border.color: Qt.rgba(1, 1, 1, 0.08)

            RowLayout {
              anchors.fill: parent
              anchors.leftMargin: Style.space(12)
              anchors.rightMargin: Style.space(10)
              spacing: Style.space(8)

              Item {
                Layout.alignment: Qt.AlignVCenter
                width: Style.space(16)
                height: Style.space(16)

                Text {
                  anchors.centerIn: parent
                  text: modelData.icon
                  color: root.accent
                  font.family: root.fontFamily
                  font.pixelSize: Style.space(14)
                  horizontalAlignment: Text.AlignHCenter
                  verticalAlignment: Text.AlignVCenter
                }
              }

              Text {
                Layout.fillWidth: true
                Layout.alignment: Qt.AlignVCenter
                text: modelData.label
                color: root.foreground
                font.family: root.fontFamily
                font.pixelSize: Style.space(12)
                elide: Text.ElideRight
                verticalAlignment: Text.AlignVCenter
              }
            }

            MouseArea {
              id: actMa
              anchors.fill: parent
              hoverEnabled: true
              onClicked: {
                var p = root.activePeer.hostname
                if (modelData.action === "clip") root.runAction(["clip", "push", p], "Pushing clipboard to " + p)
                else if (modelData.action === "shot") root.takeScreenshot()
                else if (modelData.action === "notify") root.runAction(["notify", p, "Breezeway", "Ping from desktop"], "Pinging " + p)
                else if (modelData.action === "mirror") { root.runAction(["mirror", p, "on"], "Opening mirror"); root.close() }
              }
            }
          }
        }
      }

      Text {
        visible: root.lastActionMsg.length > 0
        width: parent.width
        elide: Text.ElideMiddle
        text: root.lastActionMsg
        color: root.accent
        font.family: root.fontFamily
        font.pixelSize: Style.space(11)
      }

      PanelSeparator { foreground: root.foreground }

      // Clickable peer switcher list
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

          Rectangle {
            required property var modelData
            readonly property bool isSelected: root.activePeer !== null && root.activePeer.hostname === modelData.hostname
            width: parent.width
            height: Style.space(28)
            radius: Style.space(6)
            color: isSelected
              ? Qt.rgba(root.accent.r, root.accent.g, root.accent.b, 0.16)
              : (peerMa.containsMouse ? Qt.rgba(1, 1, 1, 0.08) : "transparent")

            RowLayout {
              anchors.fill: parent
              anchors.leftMargin: Style.space(8)
              anchors.rightMargin: Style.space(8)
              spacing: Style.space(8)

              Rectangle {
                Layout.alignment: Qt.AlignVCenter
                width: Style.space(7)
                height: Style.space(7)
                radius: Style.space(4)
                color: modelData.connected ? "#9ece6a" : (modelData.online ? "#7aa2f7" : root.dim)
              }

              Text {
                Layout.fillWidth: true
                Layout.alignment: Qt.AlignVCenter
                elide: Text.ElideRight
                text: modelData.hostname
                color: modelData.online ? root.foreground : root.dim
                font.family: root.fontFamily
                font.pixelSize: Style.space(12)
                font.bold: isSelected
                verticalAlignment: Text.AlignVCenter
              }

              Text {
                Layout.alignment: Qt.AlignVCenter
                text: {
                  if (modelData.connected && modelData.info) {
                    var pwr = modelData.info.battery_percent !== null ? (modelData.info.battery_percent + "% · ") : ""
                    var rtt = modelData.latency_ms !== null ? (modelData.latency_ms + " ms") : "ready"
                    return pwr + rtt
                  }
                  return modelData.online ? modelData.via : "offline"
                }
                color: modelData.connected ? root.accent : root.dim
                font.family: root.fontFamily
                font.pixelSize: Style.space(11)
                verticalAlignment: Text.AlignVCenter
              }
            }

            MouseArea {
              id: peerMa
              anchors.fill: parent
              hoverEnabled: true
              onClicked: root.selectPeer(modelData.hostname)
            }
          }
        }
      }
    }
  }
}
