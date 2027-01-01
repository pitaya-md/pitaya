package app.pitaya.core

import android.graphics.Canvas
import android.graphics.Paint
import android.graphics.Path
import android.graphics.RectF
import android.text.Layout
import android.text.Spanned

/** What is behind the text of a line, in pixels. Equal ones look the same. */
internal data class BoxLook(
  val left: Int,
  val beyond: Int,
  val above: Int,
  val below: Int,
  val background: Int?,
  /** From the top left one on, clockwise. */
  val corners: List<Float>,
  val border: BorderLook?,
  val barWidth: Float,
  val barColor: Int,
)

/** The widths go from the left side on, clockwise. */
internal data class BorderLook(val widths: List<Float>, val color: Int)

/** What is behind a stretch of text. */
internal data class MarkLook(
  val background: Int,
  val radius: Float,
  val outset: Float,
  val border: Int?,
)

private data class RoundedKey(val box: BoxLook, val width: Int, val height: Int)

/** A box with round corners, which is kept because the system takes long to make a path. */
private class Rounded(box: BoxLook, width: Int, height: Int) {
  private val corners = box.corners.flatMap { listOf(it, it) }.toFloatArray()

  val area = Path().apply {
    addRoundRect(RectF(0f, 0f, width.toFloat(), height.toFloat()), corners, Path.Direction.CW)
  }

  val bar = if (box.barWidth > 0) {
    Path().apply {
      addRect(0f, 0f, box.barWidth, height.toFloat(), Path.Direction.CW)
      op(area, Path.Op.INTERSECT)
    }
  } else {
    null
  }

  val border = box.border?.let { (widths, _) ->
    val (left, top, right, bottom) = widths
    val inner = FloatArray(corners.size) { maxOf(corners[it] - widths.max(), 0f) }
    Path(area).apply {
      addRoundRect(RectF(left, top, width - right, height - bottom), inner, Path.Direction.CCW)
      fillType = Path.FillType.EVEN_ODD
    }
  }
}

/**
 * Draws what is behind the text between two offsets, the buttons of code beside it, and the pictures
 * in it. The spans of the system for this are looked up in the whole note for each frame.
 */
internal class NoteBackdrop(private val sheet: NoteSheet) {
  private val paint = Paint(Paint.ANTI_ALIAS_FLAG)
  private val rounded = HashMap<RoundedKey, Rounded>()

  fun draw(canvas: Canvas, layout: Layout, text: Spanned, first: Int, last: Int) {
    for (span in text.getSpans(first, last, LineSpan::class.java)) {
      if (span.look.boxes.isEmpty() && span.look.codeLanguage == null) continue
      val start = text.getSpanStart(span)
      val top = layout.getLineTop(layout.getLineForOffset(start))
      val bottom = layout.getLineBottom(layout.getLineForOffset(text.getSpanEnd(span) - 1))
      for (box in span.look.boxes) draw(canvas, box, top, bottom)
      span.look.codeLanguage?.let {
        val middle = top + span.look.above + span.look.rowHeight / 2f
        sheet.copyButton(it).draw(canvas, sheet.textWidth.toFloat(), middle)
      }
    }
    drawMarks(canvas, layout, text, first, last)
    drawEmbeds(canvas, layout, text, first, last)
  }

  private fun draw(canvas: Canvas, box: BoxLook, top: Int, bottom: Int) {
    val (left, above) = box.left.toFloat() to (top + box.above).toFloat()
    val (width, height) = sheet.textWidth + box.beyond - box.left to bottom - box.below - top - box.above
    canvas.save()
    canvas.translate(left, above)
    if (box.corners.all { it == 0f }) {
      drawStraight(canvas, box, width.toFloat(), height.toFloat())
    } else {
      drawRounded(canvas, box, rounded.getOrPut(RoundedKey(box, width, height)) { Rounded(box, width, height) })
    }
    canvas.restore()
  }

  private fun drawStraight(canvas: Canvas, box: BoxLook, width: Float, height: Float) {
    box.background?.let { canvas.drawRect(0f, 0f, width, height, filled(it)) }
    if (box.barWidth > 0) canvas.drawRect(0f, 0f, box.barWidth, height, filled(box.barColor))
    val (widths, color) = box.border ?: return
    val (left, top, right, bottom) = widths
    filled(color)
    if (left > 0) canvas.drawRect(0f, 0f, left, height, paint)
    if (right > 0) canvas.drawRect(width - right, 0f, width, height, paint)
    if (top > 0) canvas.drawRect(left, 0f, width - right, top, paint)
    if (bottom > 0) canvas.drawRect(left, height - bottom, width - right, height, paint)
  }

  private fun drawRounded(canvas: Canvas, box: BoxLook, shape: Rounded) {
    box.background?.let { canvas.drawPath(shape.area, filled(it)) }
    shape.bar?.let { canvas.drawPath(it, filled(box.barColor)) }
    shape.border?.let { canvas.drawPath(it, filled(box.border!!.color)) }
  }

  private fun filled(color: Int) = paint.also { it.color = color }

  /** Not in the spans themselves, because the system draws those of the whole note. */
  private fun drawEmbeds(canvas: Canvas, layout: Layout, text: Spanned, first: Int, last: Int) {
    for (span in text.getSpans(first, last, ElementSpan::class.java)) {
      span.embed?.draw(canvas, placeOf(span, layout, text))
    }
  }

  private fun drawMarks(canvas: Canvas, layout: Layout, text: Spanned, first: Int, last: Int) {
    val spans = text.getSpans(first, last, TextSpan::class.java).filter { it.look.mark != null }
    var start = -1
    var end = -1
    var look: TextLook? = null
    for (span in spans.sortedBy(text::getSpanStart)) {
      val (from, to) = text.getSpanStart(span) to text.getSpanEnd(span)
      if (from == end && span.look.mark == look?.mark) {
        end = to
        continue
      }
      look?.let { drawMark(canvas, layout, it, start, end) }
      start = from
      end = to
      look = span.look
    }
    look?.let { drawMark(canvas, layout, it, start, end) }
  }

  private fun drawMark(canvas: Canvas, layout: Layout, look: TextLook, start: Int, end: Int) {
    val mark = look.mark ?: return
    for (row in layout.getLineForOffset(start)..layout.getLineForOffset(end)) {
      val from = maxOf(start, layout.getLineStart(row))
      val to = minOf(end, layout.getLineVisibleEnd(row))
      if (from >= to) continue
      val left = layout.getPrimaryHorizontal(from)
      val right = if (to < layout.getLineEnd(row)) layout.getPrimaryHorizontal(to) else layout.getLineRight(row)
      val baseline = layout.getLineBaseline(row) - look.rise
      val area = RectF(
        minOf(left, right) - mark.outset,
        baseline + look.metrics.ascent,
        maxOf(left, right) + mark.outset,
        baseline + look.metrics.descent,
      )
      paint.color = mark.background
      canvas.drawRoundRect(area, mark.radius, mark.radius, paint)
      mark.border?.let {
        val width = maxOf(sheet.density, 1f)
        area.inset(width / 2, width / 2)
        paint.color = it
        paint.style = Paint.Style.STROKE
        paint.strokeWidth = width
        canvas.drawRoundRect(area, mark.radius, mark.radius, paint)
        paint.style = Paint.Style.FILL
      }
    }
  }
}

internal fun placeOf(embed: ElementSpan, layout: Layout, text: Spanned): EmbedPlace {
  val start = text.getSpanStart(embed)
  val row = layout.getLineForOffset(start)
  val end = layout.getLineEnd(row)
  val isLast = end == text.length || text[end - 1] == '\n'
  return EmbedPlace(
    left = layout.getPrimaryHorizontal(start),
    baseline = layout.getLineBaseline(row).toFloat(),
    bottom = (layout.getLineBottom(row) - if (isLast) embed.line.below else 0).toFloat(),
    row = embed.line.rowHeight,
    room = embed.room,
  )
}

/** The character of a row under a finger, or the end of the row beside its text. */
internal fun characterAt(layout: Layout, text: Spanned, row: Int, across: Float, reach: Float): Int {
  val (start, end) = layout.getLineStart(row) to layout.getLineEnd(row)
  elementAt(layout, text, row, across, reach)?.let { return text.getSpanStart(it) }
  if (across > layout.getLineRight(row)) return if (end > start && text[end - 1] == '\n') end - 1 else end
  val at = layout.getOffsetForHorizontal(row, across)
  val isPast = at > start && layout.getPrimaryHorizontal(at) > across
  return if (isPast) Character.offsetByCodePoints(text, at, -1) else at
}

internal fun elementAt(layout: Layout, text: Spanned, row: Int, across: Float, reach: Float): ElementSpan? {
  val elements = text.getSpans(layout.getLineStart(row), layout.getLineEnd(row), ElementSpan::class.java)
  return elements.find { element ->
    val left = layout.getPrimaryHorizontal(text.getSpanStart(element))
    element.embed?.isBlock == true || element.width > 0 && across in left - reach..left + element.width + reach
  }
}
