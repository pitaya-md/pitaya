package app.pitaya.core

import android.text.Selection
import android.text.SpanWatcher
import android.text.SpannableStringBuilder
import android.text.Spanned
import android.text.style.UpdateLayout

/**
 * The text in the view. The system tells the layout about every span that a letter pushes forward,
 * and the layout measures the line of each one again, which takes seconds in a long note. Here a
 * change of the text tells only about the cursor, because the looks just move with their text.
 */
internal class NoteEditable(source: Spanned) : SpannableStringBuilder(source) {
  private var isMovingSpans = false
  private var painted: IntRange? = null

  override fun replace(
    start: Int, end: Int, source: CharSequence, sourceStart: Int, sourceEnd: Int,
  ): SpannableStringBuilder {
    val before = cursor()
    telling(false) { super.replace(start, end, source, sourceStart, sourceEnd) }
    for ((old, new) in before.zip(cursor())) {
      val (what, from) = old
      val (_, to) = new
      if (from == to || to < 0) continue
      for (watcher in getSpans(minOf(from, to), minOf(maxOf(from, to), length), SpanWatcher::class.java)) {
        watcher.onSpanChanged(this, what, from, from, to, to)
      }
    }
    return this
  }

  /** Tells about many looks at once, because the layout measures their lines again for each one. */
  fun painting(change: () -> Unit) {
    painted = IntRange.EMPTY
    val changed = try {
      change()
      painted
    } finally {
      painted = null
    }
    if (changed == null || changed.isEmpty()) return
    for (watcher in getSpans(changed.first, changed.last, SpanWatcher::class.java)) {
      watcher.onSpanAdded(this, Looks, changed.first, changed.last)
    }
  }

  override fun setSpan(what: Any, start: Int, end: Int, flags: Int) {
    notePlace(what)
    telling(painted == null) { super.setSpan(what, start, end, flags) }
    notePlace(what)
  }

  override fun removeSpan(what: Any) {
    notePlace(what)
    telling(painted == null) { super.removeSpan(what) }
  }

  private fun notePlace(what: Any) {
    val known = painted ?: return
    val start = getSpanStart(what)
    if (start < 0) return
    val end = getSpanEnd(what)
    painted = if (known.isEmpty()) start..end else minOf(known.first, start)..maxOf(known.last, end)
  }

  @Suppress("UNCHECKED_CAST")
  override fun <T> getSpans(start: Int, end: Int, type: Class<T>?): Array<T> =
    if (isMovingSpans && type == SpanWatcher::class.java) NOBODY as Array<T>
    else super.getSpans(start, end, type)

  private fun cursor() = listOf(Selection.SELECTION_START, Selection.SELECTION_END)
    .map { it to getSpanStart(it) }

  private inline fun telling(isTold: Boolean, change: () -> Unit) {
    val before = isMovingSpans
    isMovingSpans = !isTold
    try {
      change()
    } finally {
      isMovingSpans = before
    }
  }

  private object Looks : UpdateLayout

  private companion object {
    val NOBODY = emptyArray<SpanWatcher>()
  }
}
