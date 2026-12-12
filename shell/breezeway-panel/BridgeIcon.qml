import QtQuick

// Crisp, theme-reactive architectural bridge icon for Breezeway.
// Uses `iconColor` for all structural strokes so it stays razor-sharp on
// both light and dark Omarchy themes.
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

    // 1. Main suspension arch
    ctx.lineWidth = Math.max(1.5, 1.8 * s)
    ctx.beginPath()
    ctx.moveTo(5.5 * s, 16.5 * s)
    ctx.bezierCurveTo(6.2 * s, 9.0 * s, 17.8 * s, 9.0 * s, 18.5 * s, 16.5 * s)
    ctx.stroke()

    // 2. Outer cables & center hanger
    ctx.lineWidth = Math.max(1.2, 1.4 * s)
    ctx.beginPath()
    ctx.moveTo(2.0 * s, 14.5 * s)
    ctx.lineTo(5.5 * s, 8.2 * s)
    ctx.moveTo(22.0 * s, 14.5 * s)
    ctx.lineTo(18.5 * s, 8.2 * s)
    ctx.moveTo(12.0 * s, 11.0 * s)
    ctx.lineTo(12.0 * s, 16.5 * s)
    ctx.stroke()

    // 3. Twin bridge pylons + roadway deck
    ctx.lineWidth = Math.max(1.8, 2.2 * s)
    ctx.beginPath()
    ctx.moveTo(2.0 * s, 16.5 * s)
    ctx.lineTo(22.0 * s, 16.5 * s)
    ctx.moveTo(5.5 * s, 6.2 * s)
    ctx.lineTo(5.5 * s, 19.2 * s)
    ctx.moveTo(18.5 * s, 6.2 * s)
    ctx.lineTo(18.5 * s, 19.2 * s)
    ctx.stroke()

    // 4. Subtle live dot at crown when a peer is connected
    if (active) {
      ctx.fillStyle = activeDotColor
      ctx.beginPath()
      ctx.arc(12.0 * s, 5.2 * s, 2.0 * s, 0, Math.PI * 2)
      ctx.fill()
    }
  }
}
