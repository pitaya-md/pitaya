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
import app.pitaya.core.rust.NoteEmbed
import kotlin.math.ceil
import kotlin.math.roundToInt

/** A picture, or a card with a name for an embedded note and for a picture that cannot show. */
internal class EmbedLook(embed: NoteEmbed, private val sheet: NoteSheet) {
  val picture = embed.picture
  private val label = embed.label
  private val width = embed.width?.let { it.toInt() * sheet.density }
  private val height = embed.height?.let { it.toInt() * sheet.density }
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
  private val textWidth = ceil(paint.measureText(label)) + 1

  private val isCard
    get() = picture == null || sheet.pictures.isBroken(picture)

  fun width(room: Int) = area(room).width().roundToInt()

  /** What it takes of a row, or nothing when it fits into any row. */
  fun rowHeight(room: Int) = if (isCard) 0 else area(room).height().roundToInt() + 2 * gap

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
    val across = minOf(widest, room.toFloat())
    return RectF(0f, 0f, across, across / shape)
  }

  /** `bottom` is the end of the row, and `row` the height of one that has only text. */
  fun draw(canvas: Canvas, left: Float, bottom: Float, row: Int, room: Int) {
    val area = area(room)
    if (isCard) return drawCard(canvas, RectF(left, bottom - row, left + area.width(), bottom))
    area.offsetTo(left, bottom - gap - area.height())
    val bitmap = sheet.pictures.bitmap(picture!!) { ceil(area(room, it).width()).toInt() }
    canvas.drawRoundRect(area, radius, radius, bitmap?.let { filled(it, area) } ?: fill)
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
