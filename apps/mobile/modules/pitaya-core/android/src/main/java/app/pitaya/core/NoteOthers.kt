package app.pitaya.core

import android.graphics.Canvas
import android.graphics.Color
import android.graphics.Paint
import android.graphics.Path
import android.text.Layout
import android.util.DisplayMetrics
import app.pitaya.core.rust.LivePerson

private const val SELECTION_ALPHA = 64
private const val CARET_WIDTH = 2f
private const val NAME_SIZE = 10f
private const val NAME_HEIGHT = 14f
private const val NAME_MARGIN = 4f
private const val NAME_RADIUS = 3f

/** Draws where the others are in a note, as on the desktop. */
internal class NoteOthers(private val metrics: DisplayMetrics) {
  private val fill = Paint(Paint.ANTI_ALIAS_FLAG)
  private val name = Paint(Paint.ANTI_ALIAS_FLAG).apply {
    color = Color.WHITE
    textSize = NAME_SIZE * metrics.scaledDensity
  }
  private val area = Path()

  fun drawSelection(canvas: Canvas, layout: Layout, person: LivePerson, length: Int) {
    val start = minOf(person.anchor, person.head).toInt()
    val end = minOf(maxOf(person.anchor, person.head).toInt(), length)
    if (start >= end) return
    fill.color = colorOf(person)
    fill.alpha = SELECTION_ALPHA
    layout.getSelectionPath(start, end, area)
    canvas.drawPath(area, fill)
  }

  /** The view may not have the place of the cursor yet, when its text ends at `length`. */
  fun drawCursor(canvas: Canvas, layout: Layout, person: LivePerson, length: Int) {
    val at = person.head.toInt()
    if (at > length) return
    val density = metrics.density
    val row = layout.getLineForOffset(at)
    val x = layout.getPrimaryHorizontal(at)
    val (top, bottom) = layout.getLineTop(row).toFloat() to layout.getLineBottom(row).toFloat()
    val half = CARET_WIDTH * density / 2
    fill.color = colorOf(person)
    canvas.drawRect(x - half, top, x + half, bottom, fill)
    if (!person.isNamed) return
    val width = name.measureText(person.name) + 2 * NAME_MARGIN * density
    val height = NAME_HEIGHT * metrics.scaledDensity
    val left = (x - half).coerceIn(0f, maxOf(0f, layout.width - width))
    val radius = NAME_RADIUS * density
    val labelTop = if (row == 0) bottom else top - height
    canvas.drawRoundRect(left, labelTop, left + width, labelTop + height, radius, radius, fill)
    val middle = labelTop + (height - name.ascent() - name.descent()) / 2
    canvas.drawText(person.name, left + NAME_MARGIN * density, middle, name)
  }

  private fun colorOf(person: LivePerson) = person.color.toInt() or Color.BLACK
}
