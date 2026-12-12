import QtQuick

// Minimalist architectural breezeway icon: optically centered (3.5..20.5),
// matched to Omarchy's native bar icon height and sleek stroke weight.
Canvas {
  id: canvas
  property real size: 18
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

    // 1. Covered breezeway roof (y = 3.5, bottom = 20.5 -> exact center 12.0)
    ctx.lineWidth = Math.max(1.3, 1.55 * s)
    ctx.beginPath()
    ctx.moveTo(1.8 * s, 3.5 * s)
    ctx.lineTo(22.2 * s, 3.5 * s)
    ctx.stroke()

    // 2. Left & right sleek architectural pillars framing the open corridor
    ctx.lineWidth = Math.max(1.25, 1.45 * s)
    ctx.beginPath()
    ctx.moveTo(3.5 * s, 3.5 * s)
    ctx.lineTo(3.5 * s, 20.5 * s)
    ctx.lineTo(7.4 * s, 20.5 * s)
    ctx.lineTo(7.4 * s, 3.5 * s)

    ctx.moveTo(16.6 * s, 3.5 * s)
    ctx.lineTo(16.6 * s, 20.5 * s)
    ctx.lineTo(20.5 * s, 20.5 * s)
    ctx.lineTo(20.5 * s, 3.5 * s)
    ctx.stroke()

    // 3. Delicate breeze waves flowing through the open passage
    ctx.lineWidth = Math.max(1.05, 1.2 * s)
    ctx.beginPath()
    ctx.moveTo(9.4 * s, 10.2 * s)
    ctx.bezierCurveTo(11.1 * s, 8.8 * s, 12.9 * s, 11.6 * s, 14.6 * s, 10.2 * s)
    ctx.moveTo(9.4 * s, 15.0 * s)
    ctx.bezierCurveTo(11.1 * s, 13.6 * s, 12.9 * s, 16.4 * s, 14.6 * s, 15.0 * s)
    ctx.stroke()
  }
}
