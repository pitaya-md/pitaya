package app.pitaya.core

import android.graphics.Canvas
import android.graphics.Paint
import android.graphics.Path
import android.text.Layout
import android.text.Spanned
import android.text.TextPaint
import android.text.style.LeadingMarginSpan
import android.text.style.LineHeightSpan
import android.text.style.MetricAffectingSpan
import android.text.style.ReplacementSpan
import android.text.style.UpdateLayout
import app.pitaya.core.rust.NoteCheckbox
import app.pitaya.core.rust.SpanContent
import kotlin.math.roundToInt

/** What the core said about a stretch of the text. Equal ones look the same. */
internal sealed interface NoteSpan

internal data class TextSpan(val look: TextLook) : MetricAffectingSpan(), NoteSpan {
  override fun updateMeasureState(paint: TextPaint) {
    paint.textSize = look.size
    paint.typeface = look.typeface
    paint.baselineShift -= look.rise
  }

  override fun updateDrawState(paint: TextPaint) {
    updateMeasureState(paint)
    paint.color = look.color
    paint.isUnderlineText = look.isUnderlined
    paint.isStrikeThruText = look.isStruck
  }
}

/** Something in place of the source, or nothing for syntax that is hidden. */
internal data class ElementSpan(
  val content: SpanContent,
  val line: LineLook,
  val sheet: NoteSheet,
  /** The room for text of the cell of a table, or of the page. */
  private val column: Int? = null,
) : ReplacementSpan(), NoteSpan {
  val embed
    get() = sheet.embed(content)

  /** For an embed. */
  val room
    get() = (column ?: sheet.textWidth) - maxOf(line.indent, line.firstIndent)

  val width
    get() = when (content) {
      is SpanContent.Embed -> sheet.embed(content.number).width(room)
      is SpanContent.Bullet, is SpanContent.Checkbox -> line.indent - line.firstIndent
      is SpanContent.CalloutTitle -> sheet.title(content.number).width.roundToInt()
      is SpanContent.Added -> sheet.added(content.number).width.roundToInt()
      else -> 0
    }

  override fun getSize(
    paint: Paint, text: CharSequence, start: Int, end: Int, metrics: Paint.FontMetricsInt?,
  ) = width

  override fun draw(
    canvas: Canvas, text: CharSequence, start: Int, end: Int, x: Float, top: Int, y: Int,
    bottom: Int, paint: Paint,
  ) {
    val middle = y + (paint.ascent() + paint.descent()) / 2
    val page = sheet.page
    when (val content = content) {
      is SpanContent.Bullet -> {
        val radius = page.bulletSize * sheet.scale / 2
        canvas.drawCircle(x + radius, middle, radius, filled(page.bullet))
      }
      is SpanContent.Checkbox -> {
        val size = page.checkboxSize * sheet.scale
        canvas.save()
        canvas.translate(x, middle - size / 2)
        drawCheckbox(canvas, if (content.isChecked) page.done else page.toDo, size, content.isChecked)
        canvas.restore()
      }
      is SpanContent.CalloutTitle -> sheet.title(content.number).draw(canvas, x, middle, y.toFloat())
      is SpanContent.Added -> sheet.added(content.number).draw(canvas, x, y.toFloat())
      is SpanContent.Rule -> {
        val half = maxOf(page.ruleWidth * sheet.density, 1f) / 2
        canvas.drawRect(x, middle - half, x + sheet.textWidth, middle + half, filled(page.rule))
      }
      else -> Unit
    }
  }

  private fun drawCheckbox(canvas: Canvas, look: NoteCheckbox, size: Float, isChecked: Boolean) {
    val radius = look.radius * sheet.scale
    canvas.drawRoundRect(0f, 0f, size, size, radius, radius, filled(look.fill))
    val border = look.borderWidth * sheet.scale
    if (border > 0) {
      val inside = border / 2
      val corner = maxOf(radius - inside, 0f)
      val line = lined(look.border, border)
      canvas.drawRoundRect(inside, inside, size - inside, size - inside, corner, corner, line)
    }
    if (!isChecked) return
    val mark = Path().apply {
      moveTo(size * 0.28f, size * 0.52f)
      lineTo(size * 0.44f, size * 0.68f)
      lineTo(size * 0.73f, size * 0.35f)
    }
    canvas.drawPath(mark, lined(look.mark, size / 10))
  }

  private fun filled(color: UInt) = Paint(Paint.ANTI_ALIAS_FLAG).also { it.color = color.toInt() }

  private fun lined(color: UInt, width: Float) = filled(color).also {
    it.style = Paint.Style.STROKE
    it.strokeWidth = width
    it.strokeCap = Paint.Cap.ROUND
    it.strokeJoin = Paint.Join.ROUND
  }
}

/** The rows of whole lines. */
internal data class LineSpan(val look: LineLook) :
  LineHeightSpan, LeadingMarginSpan, UpdateLayout, NoteSpan {
  /** From the baseline to the end of a row, as the first row of the line found it. */
  private var drop = 0

  /** The system gives to the next rows the metrics that this left in the first one. */
  override fun chooseHeight(
    text: CharSequence, start: Int, end: Int, top: Int, height: Int, metrics: Paint.FontMetricsInt,
  ) {
    val isFirst = start == 0 || text[start - 1] == '\n'
    if (isFirst) drop = (look.rowHeight + metrics.descent + metrics.ascent) / 2
    metrics.descent = drop
    metrics.ascent = drop - look.rowHeight
    if (look.hasEmbeds) makeRoom(text, start, end, metrics)
    if (isFirst) metrics.ascent -= look.above
    if (end == text.length || text[end - 1] == '\n') metrics.descent += look.below
    metrics.top = metrics.ascent
    metrics.bottom = metrics.descent
  }

  private fun makeRoom(text: CharSequence, start: Int, end: Int, metrics: Paint.FontMetricsInt) {
    for (span in (text as Spanned).getSpans(start, end, ElementSpan::class.java)) {
      val embed = span.embed ?: continue
      metrics.descent = maxOf(metrics.descent, embed.below(span.room))
      metrics.ascent = minOf(metrics.ascent, -embed.above(drop, span.room))
    }
  }

  override fun getLeadingMargin(first: Boolean) = if (first) look.firstIndent else look.indent

  override fun drawLeadingMargin(
    canvas: Canvas, paint: Paint, x: Int, direction: Int, top: Int, baseline: Int, bottom: Int,
    text: CharSequence, start: Int, end: Int, first: Boolean, layout: Layout?,
  ) = Unit
}
