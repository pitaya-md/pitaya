package app.pitaya.core

import android.content.Context
import android.graphics.Typeface
import android.os.Build
import app.pitaya.core.rust.NoteLineStyle
import app.pitaya.core.rust.NoteLook
import app.pitaya.core.rust.NoteTextStyle
import kotlin.math.roundToInt

private const val BOLD = 600

/** The styles of a look in the pixels of this screen, with the font size of the system. */
internal class NoteSheet(val look: NoteLook, context: Context) {
  val density = context.resources.displayMetrics.density
  val scale = density * context.resources.configuration.fontScale
  val page = look.page()

  /** The room for text between both margins. */
  var textWidth = 0

  private val texts = mutableListOf<TextLook>()
  private val lines = mutableListOf<LineLook>()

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

  private fun textLook(style: NoteTextStyle) = TextLook(
    size = style.size * scale,
    typeface = typeface(style),
    color = style.color.toInt(),
    background = style.background?.toInt(),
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
  )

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
  val background: Int?,
  val rise: Int,
  val isUnderlined: Boolean,
  val isStruck: Boolean,
)

/** `firstIndent` is for the first row of a line, and `indent` for the others. */
internal data class LineLook(
  val rowHeight: Int,
  val above: Int,
  val below: Int,
  val firstIndent: Int,
  val indent: Int,
)
