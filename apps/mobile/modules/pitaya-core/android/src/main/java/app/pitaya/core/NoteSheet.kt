package app.pitaya.core

import android.content.Context
import android.graphics.Canvas
import android.graphics.Paint
import android.graphics.Path
import android.graphics.Typeface
import android.os.Build
import android.text.TextPaint
import app.pitaya.core.rust.IconStep
import app.pitaya.core.rust.NoteAddedText
import app.pitaya.core.rust.NoteBox
import app.pitaya.core.rust.NoteCalloutTitle
import app.pitaya.core.rust.NoteIcon
import app.pitaya.core.rust.NoteLineButton
import app.pitaya.core.rust.NoteLineStyle
import app.pitaya.core.rust.NoteLook
import app.pitaya.core.rust.NoteTextStyle
import app.pitaya.core.rust.SpanContent
import kotlin.math.roundToInt

private const val BOLD = 600

internal fun outline(steps: List<IconStep>, size: Float) = Path().apply {
  for (step in steps) when (step) {
    is IconStep.Move -> moveTo(step.x * size, step.y * size)
    is IconStep.Line -> lineTo(step.x * size, step.y * size)
    is IconStep.Curve -> cubicTo(
      step.x1 * size, step.y1 * size, step.x2 * size, step.y2 * size, step.x * size, step.y * size,
    )
    is IconStep.Close -> close()
  }
}

/** The styles of a look in the pixels of this screen, with the font size of the system. */
internal class NoteSheet(val look: NoteLook, val pictures: NotePictures, context: Context) {
  val density = context.resources.displayMetrics.density
  val scale = density * context.resources.configuration.fontScale
  val page = look.page()

  /** The room for text between both margins. */
  var textWidth = 0

  private val texts = mutableListOf<TextLook>()
  private val lines = mutableListOf<LineLook>()
  private val titles = mutableListOf<TitleLook>()
  private val added = mutableListOf<AddedLook>()
  private val embeds = mutableListOf<EmbedLook>()
  private val buttons = mutableMapOf<NoteLineButton, ButtonLook>()

  fun text(number: UInt): TextLook {
    if (number.toInt() >= texts.size) {
      look.textStyles(texts.size.toUInt()).mapTo(texts) { textLook(it) }
    }
    return texts[number.toInt()]
  }

  fun line(number: UInt): LineLook {
    if (number.toInt() >= lines.size) {
      look.lineStyles(lines.size.toUInt()).mapTo(lines) { lineLook(it) }
    }
    return lines[number.toInt()]
  }

  fun title(number: UInt): TitleLook {
    if (number.toInt() >= titles.size) {
      look.calloutTitles(titles.size.toUInt()).mapTo(titles) { titleLook(it) }
    }
    return titles[number.toInt()]
  }

  fun added(number: UInt): AddedLook {
    if (number.toInt() >= added.size) {
      look.addedTexts(added.size.toUInt()).mapTo(added) { addedLook(it) }
    }
    return added[number.toInt()]
  }

  fun embed(number: UInt): EmbedLook {
    if (number.toInt() >= embeds.size) {
      look.embeds(embeds.size.toUInt()).mapTo(embeds) { embedLook(it, this) }
    }
    return embeds[number.toInt()]
  }

  fun embed(content: SpanContent) = (content as? SpanContent.Embed)?.let { embed(it.number) }

  /** `null` for plain text, which the view itself shows. `line` is the style of its line. */
  fun span(span: app.pitaya.core.rust.NoteSpan, line: UInt, column: Int? = null): NoteSpan? {
    if (span.content !is SpanContent.Text) return ElementSpan(span.content, line(line), this, column)
    return text(span.style).takeIf { it != text(0u) }?.let(::TextSpan)
  }

  fun button(button: NoteLineButton): ButtonLook = buttons.getOrPut(button) {
    val color = page.copyColor.toInt()
    val (icon, label) = when (button) {
      is NoteLineButton.Copy -> page.copy to button.language
      is NoteLineButton.Unfold -> page.unfold to ""
    }
    ButtonLook(iconLook(icon, page.copySize * scale, color), label, page.copyLabelSize * scale, color)
  }

  private fun textLook(style: NoteTextStyle) = TextLook(
    size = style.size * scale,
    typeface = typeface(style),
    color = style.color.toInt(),
    mark = style.background?.let {
      MarkLook(it.toInt(), style.cornerRadius * scale, style.outset * scale, style.border?.toInt())
    },
    rise = (style.rise * scale).roundToInt(),
    isUnderlined = style.underline != null,
    isStruck = style.strikethrough != null,
  )

  private fun lineLook(style: NoteLineStyle) = LineLook(
    rowHeight = (style.rowHeight * scale).roundToInt(),
    above = (style.spaceAbove * scale).roundToInt(),
    below = (style.spaceBelow * scale).roundToInt(),
    firstIndent = (style.firstIndent * scale).roundToInt(),
    indent = (style.indent * scale).roundToInt(),
    boxes = style.boxes.map(::boxLook),
    button = style.button,
    hasEmbeds = style.hasEmbeds,
  )

  private fun boxLook(box: NoteBox) = BoxLook(
    left = (box.left * scale).roundToInt(),
    beyond = (box.beyond * scale).roundToInt(),
    above = (box.above * scale).roundToInt(),
    below = (box.below * scale).roundToInt(),
    background = box.background?.toInt(),
    corners = box.corners.run { listOf(topLeft, topRight, bottomRight, bottomLeft) }.map { it * scale },
    border = box.border?.run {
      BorderLook(listOf(left, top, right, bottom).map(::stroke), color.toInt())
    },
    barWidth = stroke(box.bar?.width ?: 0f),
    barColor = box.bar?.color?.toInt() ?: 0,
  )

  private fun stroke(width: Float) = if (width > 0) maxOf(width * density, 1f) else 0f

  private fun titleLook(title: NoteCalloutTitle): TitleLook {
    val size = title.iconSize * scale
    val color = title.color.toInt()
    return TitleLook(
      icon = iconLook(title.icon, size, color),
      fold = title.fold?.let { iconLook(it, size, color) },
      gap = title.gap * scale,
      label = title.label,
      labelLook = text(title.labelStyle),
    )
  }

  private fun addedLook(text: NoteAddedText) = AddedLook(text.runs.map { it.text to text(it.style) })

  private fun iconLook(icon: NoteIcon, size: Float, color: Int) =
    IconLook(outline(icon.steps, size), size, icon.strokeWidth * size, color)

  private fun typeface(style: NoteTextStyle): Typeface {
    val family = style.families.firstNotNullOfOrNull(::installed) ?: Typeface.DEFAULT
    val weight = style.weight.roundToInt().coerceIn(1, 1000)
    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.P) {
      return Typeface.create(family, weight, style.isItalic)
    }
    val bold = if (weight >= BOLD) Typeface.BOLD else Typeface.NORMAL
    return Typeface.create(family, bold or if (style.isItalic) Typeface.ITALIC else Typeface.NORMAL)
  }

  /** The system answers with its default font for a name that it does not know. */
  private fun installed(name: String): Typeface? = when (name.lowercase()) {
    "system-ui", "ui-sans-serif", "sans-serif" -> Typeface.SANS_SERIF
    "ui-monospace", "monospace" -> Typeface.MONOSPACE
    "ui-serif", "serif" -> Typeface.SERIF
    else -> Typeface.create(name, Typeface.NORMAL).takeIf { it != Typeface.DEFAULT }
  }
}

internal data class TextLook(
  val size: Float,
  val typeface: Typeface,
  val color: Int,
  val mark: MarkLook?,
  val rise: Int,
  val isUnderlined: Boolean,
  val isStruck: Boolean,
) {
  val metrics: Paint.FontMetrics by lazy {
    Paint().also { it.textSize = size; it.typeface = typeface }.fontMetrics
  }
}

internal class IconLook(private val outline: Path, val size: Float, width: Float, color: Int) {
  private val paint = Paint(Paint.ANTI_ALIAS_FLAG).also {
    it.color = color
    it.style = Paint.Style.STROKE
    it.strokeWidth = width
    it.strokeCap = Paint.Cap.ROUND
    it.strokeJoin = Paint.Join.ROUND
  }

  fun draw(canvas: Canvas, x: Float, middle: Float) {
    canvas.save()
    canvas.translate(x, middle - size / 2)
    canvas.drawPath(outline, paint)
    canvas.restore()
  }
}

/** The icon of a callout, whether it is folded, and its name when it has no title. */
internal class TitleLook(
  private val icon: IconLook,
  private val fold: IconLook?,
  private val gap: Float,
  private val label: String?,
  labelLook: TextLook,
) {
  private val paint = Paint(Paint.ANTI_ALIAS_FLAG).also {
    it.textSize = labelLook.size
    it.typeface = labelLook.typeface
    it.color = labelLook.color
  }
  private val labelStart = icon.size + gap + if (fold == null) 0f else fold.size + gap

  val width = labelStart + if (label == null) 0f else paint.measureText(label) + gap

  fun draw(canvas: Canvas, x: Float, middle: Float, baseline: Float) {
    icon.draw(canvas, x, middle)
    fold?.draw(canvas, x + icon.size + gap, middle)
    if (label != null) canvas.drawText(label, x + labelStart, baseline, paint)
  }
}

/** The text of a plugin, in one row. */
internal class AddedLook(runs: List<Pair<String, TextLook>>) {
  private val runs = runs.map { (text, look) ->
    Triple(text, look, TextPaint(Paint.ANTI_ALIAS_FLAG).also { TextSpan(look).updateDrawState(it) })
  }

  val width = this.runs.sumOf { (text, _, paint) -> paint.measureText(text).toDouble() }.toFloat()

  fun draw(canvas: Canvas, x: Float, baseline: Float) {
    var start = x
    for ((text, look, paint) in runs) {
      val end = start + paint.measureText(text)
      look.mark?.let { mark ->
        val ground = Paint(Paint.ANTI_ALIAS_FLAG).also { it.color = mark.background }
        val (top, bottom) = baseline + look.metrics.ascent to baseline + look.metrics.descent
        canvas.drawRoundRect(start, top, end, bottom, mark.radius, mark.radius, ground)
      }
      canvas.drawText(text, start, baseline - look.rise, paint)
      start = end
    }
  }
}

/** A button at the end of a line, after its label. */
internal class ButtonLook(private val icon: IconLook, private val label: String, size: Float, color: Int) {
  private val paint = Paint(Paint.ANTI_ALIAS_FLAG).also {
    it.textSize = size
    it.color = color
  }
  private val gap = if (label.isEmpty()) 0f else icon.size / 2

  val width = paint.measureText(label) + gap + icon.size

  fun draw(canvas: Canvas, end: Float, middle: Float) {
    icon.draw(canvas, end - icon.size, middle)
    val baseline = middle - (paint.ascent() + paint.descent()) / 2
    canvas.drawText(label, end - width, baseline, paint)
  }
}

/** `firstIndent` is for the first row of a line, and `indent` for the others. */
internal data class LineLook(
  val rowHeight: Int,
  val above: Int,
  val below: Int,
  val firstIndent: Int,
  val indent: Int,
  /** From the outermost one on. */
  val boxes: List<BoxLook>,
  val button: NoteLineButton?,
  /** Whether a row is as high as the highest embed in it. */
  val hasEmbeds: Boolean,
)
