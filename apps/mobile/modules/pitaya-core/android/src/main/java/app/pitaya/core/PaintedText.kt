package app.pitaya.core

import android.text.Spanned
import java.util.IdentityHashMap

/**
 * A text and its looks, to copy into the text of a view at once. The spannable texts of the system
 * go through all their spans for each new one, and for each one that begins before the last, which
 * takes seconds in a long note.
 */
internal class PaintedText(private val text: String) : Spanned, CharSequence by text {
  private class Place(val start: Int, val end: Int, val flags: Int)

  private val spans = mutableListOf<Any>()
  private val places = IdentityHashMap<Any, Place>()

  fun add(span: Any, start: Int, end: Int, flags: Int) {
    spans.add(span)
    places[span] = Place(start, end, flags)
  }

  @Suppress("UNCHECKED_CAST")
  override fun <T> getSpans(start: Int, end: Int, type: Class<T>): Array<T> {
    val found = spans.filter { type.isInstance(it) && isIn(places[it], start, end) }
      .sortedBy { getSpanStart(it) }
    val array = java.lang.reflect.Array.newInstance(type, found.size) as Array<Any?>
    return found.toTypedArray<Any?>().copyInto(array) as Array<T>
  }

  private fun isIn(place: Place?, start: Int, end: Int) =
    place != null && place.start <= end && place.end >= start

  override fun getSpanStart(span: Any) = places[span]?.start ?: -1

  override fun getSpanEnd(span: Any) = places[span]?.end ?: -1

  override fun getSpanFlags(span: Any) = places[span]?.flags ?: 0

  override fun nextSpanTransition(start: Int, limit: Int, type: Class<*>): Int =
    spans.filter(type::isInstance).mapNotNull(places::get).flatMap { listOf(it.start, it.end) }
      .filter { it in start + 1..<limit }.minOrNull() ?: limit

  override fun toString() = text
}
