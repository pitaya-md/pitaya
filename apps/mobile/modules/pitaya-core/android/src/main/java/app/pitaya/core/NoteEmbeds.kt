package app.pitaya.core

import android.graphics.Bitmap
import android.graphics.BitmapShader
import android.graphics.Canvas
import android.graphics.Matrix
import android.graphics.Paint
import android.graphics.RectF
import android.graphics.Shader
import android.text.TextPaint
import android.text.TextUtils
import android.util.Size
import app.pitaya.core.rust.EmbedContent
import app.pitaya.core.rust.NoteEmbed
import app.pitaya.core.rust.NoteFormula
import kotlin.math.ceil
import kotlin.math.roundToInt

/** Where an embed stands. `row` is the height of a row that has only text. */
internal class EmbedPlace(val left: Float, val baseline: Float, val bottom: Float, val row: Int, val room: Int)

/** What shows in place of a part of the source. */
internal sealed interface EmbedLook {
  /** Whether it stands in the middle of the page. */
  val isBlock get() = false

  /** Returns whether it shows this picture, whose size is another one now. */
  fun forget(picture: PictureKey) = false

  fun width(room: Int): Int

  /** What it takes of its row over the baseline, where the row of a text ends `drop` under it. */
  fun above(drop: Int, room: Int): Int

  fun below(room: Int): Int = 0

  fun draw(canvas: Canvas, place: EmbedPlace)
}

/** It moves under the finger when it is wider than the page. */
internal interface SidewaysLook : EmbedLook {
  fun isWider(room: Int): Boolean

  fun moveBy(distance: Float, room: Int)
}

/** A diagram does not become smaller than this to fit into the page, or nobody could read it. */
private const val LEAST_DIAGRAM = 0.7f

internal fun embedLook(embed: NoteEmbed, sheet: NoteSheet): EmbedLook = when (val content = embed.content) {
  is EmbedContent.Note -> PictureLook(embed.label, sheet)
  is EmbedContent.Picture -> {
    val key = PictureKey.Named(content.name)
    PictureLook(embed.label, sheet, key, content.width?.toInt(), content.height?.toInt())
  }
  is EmbedContent.Drawing -> PictureLook(embed.label, sheet, PictureKey.Drawing(content.source), isBlock = true)
  is EmbedContent.Diagram -> {
    val key = PictureKey.Diagram(content.picture)
    PictureLook(embed.label, sheet, key, width = key.size.width, isBlock = true)
  }
  is EmbedContent.Formula -> FormulaLook(content.formula, sheet)
  is EmbedContent.Table -> TableLook(content.table, sheet)
}

private class FormulaLook(private val formula: NoteFormula, private val sheet: NoteSheet) : EmbedLook {
  override val isBlock = formula.isBlock
  private val gap = if (formula.isBlock) sheet.page.pictureGap * sheet.scale else 0f
  private val shapes = formula.shapes.map { shape ->
    val paint = Paint(Paint.ANTI_ALIAS_FLAG).also { it.color = shape.color.toInt() }
    shape.stroke?.let {
      paint.style = Paint.Style.STROKE
      paint.strokeWidth = it * sheet.scale
    }
    outline(shape.steps, sheet.scale) to paint
  }

  /** What does not fit into the room becomes smaller. */
  private fun shrink(room: Int) = minOf(room / (formula.width * sheet.scale), 1f)

  override fun width(room: Int) = ceil(formula.width * sheet.scale * shrink(room)).toInt().coerceAtMost(room)

  override fun above(drop: Int, room: Int) = ceil(formula.ascent * sheet.scale * shrink(room) + gap).toInt()

  override fun below(room: Int) = ceil(formula.descent * sheet.scale * shrink(room) + gap).toInt()

  override fun draw(canvas: Canvas, place: EmbedPlace) {
    val beside = if (formula.isBlock) (place.room - width(place.room)) / 2f else 0f
    val shrink = shrink(place.room)
    canvas.save()
    canvas.translate(place.left + beside, place.baseline)
    canvas.scale(shrink, shrink)
    for ((path, paint) in shapes) canvas.drawPath(path, paint)
    canvas.restore()
  }
}

/** A picture, or a card with a name for an embedded note and for a picture that cannot show. */
private class PictureLook(
  private val label: String,
  private val sheet: NoteSheet,
  private val picture: PictureKey? = null,
  width: Int? = null,
  height: Int? = null,
  override val isBlock: Boolean = false,
) : SidewaysLook {
  private val width = width?.let { it * sheet.density }
  private val height = height?.let { it * sheet.density }
  private val card = sheet.page.card
  private val radius = card.radius * sheet.scale
  private val padding = card.padding * sheet.scale
  private val gap = (sheet.page.pictureGap * sheet.scale).roundToInt()
  private val fill = Paint(Paint.ANTI_ALIAS_FLAG).also { it.color = card.background.toInt() }
  private val paint = TextPaint(Paint.ANTI_ALIAS_FLAG).also {
    val plain = sheet.text(0u)
    it.textSize = plain.size
    it.typeface = plain.typeface
    it.color = card.text.toInt()
  }
  private val leastWidth =
    if (picture is PictureKey.Diagram) picture.size.width * sheet.density * LEAST_DIAGRAM else 0f

  /** How much of its left side is beyond the page. */
  private var hidden = 0f
  private val textWidth = ceil(paint.measureText(label)) + 1

  private val isCard
    get() = picture == null || sheet.pictures.isBroken(picture)

  override fun forget(picture: PictureKey) = picture == this.picture

  override fun width(room: Int) = minOf(area(room).width().roundToInt(), room)

  override fun isWider(room: Int) = leastWidth > room

  override fun moveBy(distance: Float, room: Int) {
    hidden = (hidden + distance).coerceIn(0f, maxOf(leastWidth - room, 0f))
  }

  override fun above(drop: Int, room: Int) =
    if (isCard) 0 else area(room).height().roundToInt() + 2 * gap - drop

  private fun area(room: Int): RectF {
    if (isCard) return RectF(0f, 0f, minOf(textWidth + 2 * padding, room.toFloat()), 0f)
    return area(room, sheet.pictures.size(picture!!))
  }

  private fun area(room: Int, size: Size?): RectF {
    val highest = sheet.page.maxPictureHeight * sheet.density
    val shape = if (size == null) 1f else size.width.toFloat() / size.height
    val widest = when {
      width == null && size == null -> highest / 2
      width == null -> minOf(size!!.width * sheet.density, highest * shape)
      height == null -> width
      else -> minOf(width, height * shape)
    }
    val across = maxOf(minOf(widest, room.toFloat()), leastWidth)
    return RectF(0f, 0f, across, across / shape)
  }

  override fun draw(canvas: Canvas, place: EmbedPlace) {
    val (left, bottom, room) = Triple(place.left, place.bottom, place.room)
    val area = area(room)
    if (isCard) return drawCard(canvas, RectF(left, bottom - place.row, left + area.width(), bottom))
    val beside = if (isBlock) maxOf(room - area.width(), 0f) / 2 else 0f
    area.offsetTo(left + beside - hidden, bottom - gap - area.height())
    val bitmap = sheet.pictures.bitmap(picture!!) { ceil(area(room, it).width()).toInt() }
    canvas.save()
    canvas.clipRect(left, area.top, left + room, area.bottom)
    canvas.drawRoundRect(area, radius, radius, bitmap?.let { filled(it, area) } ?: fill)
    canvas.restore()
  }

  private fun drawCard(canvas: Canvas, area: RectF) {
    canvas.drawRoundRect(area, radius, radius, fill)
    val shown = TextUtils.ellipsize(label, paint, area.width() - 2 * padding, TextUtils.TruncateAt.END)
    val baseline = area.centerY() - (paint.ascent() + paint.descent()) / 2
    canvas.drawText(shown, 0, shown.length, area.left + padding, baseline, paint)
  }

  private fun filled(bitmap: Bitmap, area: RectF) = Paint(Paint.ANTI_ALIAS_FLAG or Paint.FILTER_BITMAP_FLAG).also {
    it.shader = BitmapShader(bitmap, Shader.TileMode.CLAMP, Shader.TileMode.CLAMP).apply {
      setLocalMatrix(Matrix().apply {
        setScale(area.width() / bitmap.width, area.height() / bitmap.height)
        postTranslate(area.left, area.top)
      })
    }
  }
}
