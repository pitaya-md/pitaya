package app.pitaya.core

import android.graphics.Canvas
import android.graphics.Paint
import android.text.Layout
import android.text.SpannableString
import android.text.Spanned
import android.text.StaticLayout
import android.text.TextPaint
import app.pitaya.core.rust.CellAlignment
import app.pitaya.core.rust.NoteCell
import app.pitaya.core.rust.NoteTable
import app.pitaya.core.rust.tableColumns
import kotlin.math.ceil
import kotlin.math.roundToInt

/** A table, which moves sideways under the finger when it is wider than the page. */
internal class TableLook(private val table: NoteTable, private val sheet: NoteSheet) : SidewaysLook {
  private class Row(val top: Int, val bottom: Int, val cells: List<StaticLayout>)

  private class Laid(val room: Int, val columns: List<Int>, val rows: List<Row>) {
    val width = columns.sum()
    val height = rows.lastOrNull()?.bottom ?: 0
  }

  private val look = sheet.page.table
  private val left = (look.paddingLeft * sheet.scale).roundToInt()
  private val right = (look.paddingRight * sheet.scale).roundToInt()
  private val top = (look.paddingTop * sheet.scale).roundToInt()
  private val bottom = (look.paddingBottom * sheet.scale).roundToInt()
  private val gap = (sheet.page.pictureGap * sheet.scale).roundToInt()
  private val backdrop = NoteBackdrop(sheet)
  private val fill = Paint()
  private val paint = TextPaint(Paint.ANTI_ALIAS_FLAG).also {
    val plain = sheet.text(0u)
    it.textSize = plain.size
    it.typeface = plain.typeface
    it.color = plain.color
  }
  private var laid: Laid? = null
  private var hidden = 0f

  override fun width(room: Int) = minOf(laid(room).width, room)

  override fun above(drop: Int, room: Int) = laid(room).height + 2 * gap - drop

  override fun forget(picture: PictureKey): Boolean {
    val hasIt = table.rows.any { row -> row.cells.any { cell -> embeds(cell).any { it.forget(picture) } } }
    if (hasIt) laid = null
    return hasIt
  }

  private fun embeds(cell: NoteCell) = cell.spans.mapNotNull { sheet.embed(it.content) }

  override fun isWider(room: Int) = laid(room).width > room

  override fun moveBy(distance: Float, room: Int) {
    hidden = (hidden + distance).coerceIn(0f, maxOf(laid(room).width - room, 0).toFloat())
  }

  private fun laid(room: Int): Laid =
    laid?.takeIf { it.room == room } ?: layOut(room).also {
      laid = it
      moveBy(0f, room)
    }

  private fun layOut(room: Int): Laid {
    val wanted = FloatArray(table.columns.size) { look.minColumn * sheet.scale }
    for (row in table.rows) row.cells.forEachIndexed { column, cell ->
      val width = ceil(Layout.getDesiredWidth(painted(cell, sheet.textWidth), paint)) + left + right
      wanted[column] = maxOf(wanted[column], width)
    }
    val columns = tableColumns(wanted.asList(), look.shrunkColumn * sheet.scale, room.toFloat()).map { it.toInt() }
    var at = 0
    val rows = table.rows.map { row ->
      val cells = row.cells.mapIndexed { column, cell -> layOut(cell, column, columns[column] - left - right) }
      val least = row.cells.maxOfOrNull { sheet.line(it.line).rowHeight } ?: sheet.line(0u).rowHeight
      val height = maxOf(cells.maxOfOrNull { it.height } ?: 0, least)
      Row(at, at + top + height + bottom, cells).also { at = it.bottom }
    }
    return Laid(room, columns, rows)
  }

  private fun layOut(cell: NoteCell, column: Int, width: Int): StaticLayout {
    val text = painted(cell, width)
    return StaticLayout.Builder.obtain(text, 0, text.length, paint, maxOf(width, 1))
      .setIncludePad(false)
      .setAlignment(
        when (table.columns[column]) {
          CellAlignment.START -> Layout.Alignment.ALIGN_NORMAL
          CellAlignment.CENTER -> Layout.Alignment.ALIGN_CENTER
          CellAlignment.END -> Layout.Alignment.ALIGN_OPPOSITE
        },
      )
      .build()
  }

  private fun painted(cell: NoteCell, width: Int) = SpannableString(cell.text).apply {
    var at = 0
    for (span in cell.spans) {
      val end = at + span.length.toInt()
      sheet.span(span, cell.line, width)?.let { setSpan(it, at, end, Spanned.SPAN_EXCLUSIVE_EXCLUSIVE) }
      at = end
    }
    setSpan(LineSpan(sheet.line(cell.line)), 0, length, Spanned.SPAN_EXCLUSIVE_EXCLUSIVE)
  }

  private fun topAt(place: EmbedPlace, laid: Laid) = place.bottom - gap - laid.height

  override fun draw(canvas: Canvas, place: EmbedPlace) {
    val laid = laid(place.room)
    val wide = minOf(laid.width, place.room).toFloat()
    canvas.save()
    canvas.translate(place.left, topAt(place, laid))
    canvas.clipRect(0f, 0f, wide, laid.height.toFloat())
    val shown = canvas.clipBounds
    laid.rows.forEachIndexed { index, row ->
      if (row.bottom < shown.top || row.top > shown.bottom) return@forEachIndexed
      drawBehind(canvas, row, wide, index, laid.rows.lastIndex)
      canvas.save()
      canvas.translate(left - hidden, (row.top + top).toFloat())
      row.cells.forEachIndexed { column, cell ->
        backdrop.draw(canvas, cell, cell.text as Spanned, 0, cell.text.length)
        cell.draw(canvas)
        canvas.translate(laid.columns[column].toFloat(), 0f)
      }
      canvas.restore()
    }
    canvas.restore()
  }

  private fun drawBehind(canvas: Canvas, row: Row, width: Float, index: Int, last: Int) {
    val background = if (index == 0) look.header else look.row
    if (background != null) {
      fill.color = background.toInt()
      canvas.drawRect(0f, row.top.toFloat(), width, row.bottom.toFloat(), fill)
    }
    if (index == last) return
    fill.color = look.separator.toInt()
    val line = maxOf(look.separatorWidth * sheet.density, 1f)
    canvas.drawRect(0f, row.bottom - line, width, row.bottom.toFloat(), fill)
  }

  /** The character of the source under a finger, counted from where the table starts. */
  fun characterAt(place: EmbedPlace, x: Float, y: Float): Int {
    val laid = laid(place.room)
    val down = (y - topAt(place, laid)).toInt()
    val index = laid.rows.indexOfFirst { down < it.bottom }.takeIf { it >= 0 } ?: laid.rows.lastIndex
    val row = laid.rows[index]
    var across = x - place.left + hidden
    var column = 0
    while (column < row.cells.lastIndex && across >= laid.columns[column]) across -= laid.columns[column++]
    val cell = table.rows[index].cells.getOrNull(column) ?: return 0
    val layout = row.cells[column]
    val line = layout.getLineForVertical(down - row.top - top)
    val reach = REACH * sheet.density
    return cell.start.toInt() + characterAt(layout, layout.text as Spanned, line, across - left, reach)
  }
}
