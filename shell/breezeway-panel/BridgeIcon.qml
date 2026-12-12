import QtQuick

// Unmistakable Golden Gate suspension bridge silhouette for Breezeway.
// Crisp at 14..24px in the Omarchy bar on both light and dark themes.
Canvas {
  id: canvas
  property real size: 16
  property color iconColor: "#1f1f28"
  property color activeDotColor: "#388e3c"
  property bool active: false

  width: size
  height: size

  onIconColorChanged: requestPaint()
  onActiveDotColorChanged: requestPaint()
  onActiveChanged: requestPaint()
  onSizeChanged: requestPaint()

  onPaint: {
    var ctx = getContext("2d")
    ctx.reset()
    ctx.clearRect(0, 0, width, height)

    var s = width / 24.0
    ctx.lineCap = "round"
    ctx.lineJoin = "round"
    ctx.strokeStyle = iconColor

    // 1. Roadway deck
    ctx.lineWidth = Math.max(1.7, 2.0 * s)
    ctx.beginPath()
    ctx.moveTo(1.5 * s, 16.5 * s)
    ctx.lineTo(22.5 * s, 16.5 * s)
    ctx.stroke()

    // 2. Twin Golden Gate towers (with subtle lower piers)
    ctx.lineWidth = Math.max(1.8, 2.2 * s)
    ctx.beginPath()
    ctx.moveTo(6.5 * s, 4.5 * s)
    ctx.lineTo(6.5 * s, 20.0 * s)
    ctx.moveTo(17.5 * s, 4.5 * s)
    ctx.lineTo(17.5 * s, 20.0 * s)
    ctx.stroke()

    // 3. Signature downward catenary main cable + outer approach cables
    ctx.lineWidth = Math.max(1.4, 1.7 * s)
    ctx.beginPath()
    // Left approach cable
    ctx.moveTo(1.8 * s, 13.8 * s)
    ctx.quadraticCurveTo(4.5 * s, 11.8 * s, 6.5 * s, 5.5 * s)
    // Center main suspension catenary (curves DOWN toward deck)
    ctx.moveTo(6.5 * s, 5.5 * s)
    ctx.quadraticCurveTo(12.0 * s, 18.2 * s, 17.5 * s, 5.5 * s)
    // Right approach cable
    ctx.moveTo(17.5 * s, 5.5 * s)
    ctx.quadraticCurveTo(19.5 * s, 11.8 * s, 22.2 * s, 13.8 * s)
    ctx.stroke()

    // 4. Vertical suspender cables
    ctx.lineWidth = Math.max(1.0, 1.15 * s)
    ctx.beginPath()
    ctx.moveTo(9.5 * s, 10.6 * s)
    ctx.lineTo(9.5 * s, 16.5 * s)
    ctx.moveTo(12.0 * s, 12.2 * s)
    ctx.lineTo(12.0 * s, 16.5 * s)
    ctx.moveTo(14.5 * s, 10.6 * s)
    ctx.lineTo(14.5 * s, 16.5 * s)
    ctx.stroke()
  }
}
