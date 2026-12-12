import QtQuick

// Minimalist architectural breezeway icon: two structures/devices connected by
// a covered passage with an open breeze line flowing through the corridor.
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

    // 1. Covered breezeway roof spanning both structures
    ctx.lineWidth = Math.max(1.8, 2.2 * s)
    ctx.beginPath()
    ctx.moveTo(2.0 * s, 6.0 * s)
    ctx.lineTo(22.0 * s, 6.0 * s)
    ctx.stroke()

    // 2. Left structure (desktop) & right structure (phone) framing the open passage
    ctx.lineWidth = Math.max(1.7, 2.0 * s)
    ctx.beginPath()
    // Left wall + inner column
    ctx.moveTo(3.5 * s, 6.0 * s)
    ctx.lineTo(3.5 * s, 19.0 * s)
    ctx.lineTo(7.5 * s, 19.0 * s)
    ctx.lineTo(7.5 * s, 6.0 * s)
    // Right inner column + outer wall
    ctx.moveTo(16.5 * s, 6.0 * s)
    ctx.lineTo(16.5 * s, 19.0 * s)
    ctx.lineTo(20.5 * s, 19.0 * s)
    ctx.lineTo(20.5 * s, 6.0 * s)
    ctx.stroke()

    // 3. Airy breeze strokes flowing through the covered passage
    ctx.lineWidth = Math.max(1.3, 1.6 * s)
    ctx.beginPath()
    // Upper breeze wave with soft curl
    ctx.moveTo(9.2 * s, 11.2 * s)
    ctx.bezierCurveTo(11.0 * s, 9.8 * s, 13.0 * s, 12.4 * s, 14.8 * s, 11.0 * s)
    // Lower breeze wave
    ctx.moveTo(9.2 * s, 15.2 * s)
    ctx.bezierCurveTo(11.0 * s, 13.8 * s, 13.0 * s, 16.4 * s, 14.8 * s, 15.0 * s)
    ctx.stroke()
  }
}
