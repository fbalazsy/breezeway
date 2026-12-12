import QtQuick

// Minimalist architectural breezeway icon: optically centered (5.5..18.5),
// sleek stroke weight matching Omarchy's native bar icons.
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

    // 1. Covered breezeway roof (y = 5.5, exact symmetry with bottom y = 18.5 -> center 12.0)
    ctx.lineWidth = Math.max(1.25, 1.45 * s)
    ctx.beginPath()
    ctx.moveTo(3.0 * s, 5.5 * s)
    ctx.lineTo(21.0 * s, 5.5 * s)
    ctx.stroke()

    // 2. Left & right sleek architectural pillars framing the open corridor
    ctx.lineWidth = Math.max(1.2, 1.35 * s)
    ctx.beginPath()
    ctx.moveTo(4.5 * s, 5.5 * s)
    ctx.lineTo(4.5 * s, 18.5 * s)
    ctx.lineTo(7.8 * s, 18.5 * s)
    ctx.lineTo(7.8 * s, 5.5 * s)

    ctx.moveTo(16.2 * s, 5.5 * s)
    ctx.lineTo(16.2 * s, 18.5 * s)
    ctx.lineTo(19.5 * s, 18.5 * s)
    ctx.lineTo(19.5 * s, 5.5 * s)
    ctx.stroke()

    // 3. Delicate breeze waves flowing through the open passage
    ctx.lineWidth = Math.max(1.0, 1.15 * s)
    ctx.beginPath()
    ctx.moveTo(9.8 * s, 10.6 * s)
    ctx.bezierCurveTo(11.2 * s, 9.5 * s, 12.8 * s, 11.7 * s, 14.2 * s, 10.6 * s)
    ctx.moveTo(9.8 * s, 14.4 * s)
    ctx.bezierCurveTo(11.2 * s, 13.3 * s, 12.8 * s, 15.5 * s, 14.2 * s, 14.4 * s)
    ctx.stroke()
  }
}
