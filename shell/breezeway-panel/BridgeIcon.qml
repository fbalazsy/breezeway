import QtQuick

// Crisp, theme-reactive architectural bridge icon for Breezeway.
// Scales cleanly at any bar icon size (12..28px) and DPI.
Canvas {
  id: canvas
  property real size: 18
  property color iconColor: "#c0caf5"
  property color accentColor: "#7aa2f7"
  property bool active: false

  width: size
  height: size

  onIconColorChanged: requestPaint()
  onAccentColorChanged: requestPaint()
  onActiveChanged: requestPaint()
  onSizeChanged: requestPaint()

  onPaint: {
    var ctx = getContext("2d")
    ctx.reset()
    ctx.clearRect(0, 0, width, height)

    var s = width / 24.0
    ctx.lineCap = "round"
    ctx.lineJoin = "round"

    // 1. Graceful main arch (suspension span)
    ctx.strokeStyle = active ? accentColor : iconColor
    ctx.lineWidth = Math.max(1.4, 1.8 * s)
    ctx.beginPath()
    ctx.moveTo(5.5 * s, 16.5 * s)
    ctx.bezierCurveTo(6.2 * s, 9.2 * s, 17.8 * s, 9.2 * s, 18.5 * s, 16.5 * s)
    ctx.stroke()

    // 2. Outer approach cables
    ctx.lineWidth = Math.max(1.1, 1.3 * s)
    ctx.beginPath()
    ctx.moveTo(2.0 * s, 15.0 * s)
    ctx.lineTo(5.5 * s, 8.2 * s)
    ctx.moveTo(22.0 * s, 15.0 * s)
    ctx.lineTo(18.5 * s, 8.2 * s)
    ctx.stroke()

    // 3. Center vertical hanger
    ctx.lineWidth = Math.max(1.0, 1.2 * s)
    ctx.beginPath()
    ctx.moveTo(12.0 * s, 11.2 * s)
    ctx.lineTo(12.0 * s, 16.5 * s)
    ctx.stroke()

    // 4. Twin bridge towers + roadway deck
    ctx.strokeStyle = iconColor
    ctx.lineWidth = Math.max(1.6, 2.0 * s)
    ctx.beginPath()
    // Deck
    ctx.moveTo(2.0 * s, 16.5 * s)
    ctx.lineTo(22.0 * s, 16.5 * s)
    // Left pylon
    ctx.moveTo(5.5 * s, 6.2 * s)
    ctx.lineTo(5.5 * s, 19.2 * s)
    // Right pylon
    ctx.moveTo(18.5 * s, 6.2 * s)
    ctx.lineTo(18.5 * s, 19.2 * s)
    ctx.stroke()

    // 5. Subtle live connection dot above the arch crown when a peer is connected
    if (active) {
      ctx.fillStyle = "#9ece6a"
      ctx.beginPath()
      ctx.arc(12.0 * s, 5.2 * s, 1.7 * s, 0, Math.PI * 2)
      ctx.fill()
    }
  }
}
