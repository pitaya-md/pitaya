package app.pitaya.core

import android.annotation.SuppressLint
import android.content.ClipData
import android.content.ClipboardManager
import android.content.ContentResolver
import android.content.Context
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.Paint
import android.graphics.Path
import android.graphics.Rect
import android.graphics.drawable.GradientDrawable
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.os.MessageQueue
import android.text.Editable
import android.text.InputType
import android.text.Layout
import android.text.Spannable
import android.text.Spanned
import android.text.TextUtils
import android.text.TextWatcher
import android.util.Log
import android.util.TypedValue
import android.view.GestureDetector
import android.view.Gravity
import android.view.KeyEvent
import android.view.MotionEvent
import android.view.View
import android.view.inputmethod.BaseInputConnection
import android.view.inputmethod.EditorInfo
import android.view.inputmethod.InputConnection
import android.view.inputmethod.InputMethodManager
import android.widget.EditText
import androidx.core.view.inputmethod.EditorInfoCompat
import androidx.core.view.inputmethod.InputConnectionCompat
import androidx.core.view.inputmethod.InputContentInfoCompat
import app.pitaya.core.rust.LiveNote
import app.pitaya.core.rust.LiveNoteListener
import app.pitaya.core.rust.LivePerson
import app.pitaya.core.rust.NoteEdit
import app.pitaya.core.rust.NoteLineButton
import app.pitaya.core.rust.NoteLink
import app.pitaya.core.rust.NotePatch
import app.pitaya.core.rust.NotePlugins
import app.pitaya.core.rust.NoteRange
import app.pitaya.core.rust.NoteTap
import app.pitaya.core.rust.NoteText
import app.pitaya.core.rust.NoteUpdate
import app.pitaya.core.rust.OpenNote
import app.pitaya.core.rust.SavedNote
import app.pitaya.core.rust.SpanContent
import app.pitaya.core.rust.SuggestionChoice
import app.pitaya.core.rust.SvgPicture
import app.pitaya.core.rust.TypedStart
import app.pitaya.core.rust.WritingContext
import kotlin.math.abs
import kotlin.math.roundToInt

private const val MARGIN = 16
private const val MARGIN_ABOVE = 8
private const val MARGIN_BELOW = 24
private const val CARET_WIDTH = 2

private const val LINES = InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_FLAG_MULTI_LINE
private const val PROSE = LINES or InputType.TYPE_TEXT_FLAG_CAP_SENTENCES or
  InputType.TYPE_TEXT_FLAG_AUTO_CORRECT
private const val CODE = LINES or InputType.TYPE_TEXT_FLAG_NO_SUGGESTIONS

/** How far beyond a button a tap still counts for it. */
internal const val REACH = 8

/** Syntax that a selection reaches waits this long, so that the text stays still under the finger. */
private const val REVEAL_DELAY = 250L

/** The colors of long code come when the person stops typing for this long. */
private const val COLOR_DELAY = 300L

/** The rest of a long note comes when the person stops typing and scrolling for this long. */
private const val FILL_DELAY = 400L

/** How much of a long note the view takes at a time, which is more than a screen shows. */
private const val PART = 4_000

internal interface NoteTextViewListener {
  /** `isTyped` tells what the person here did from what others did. */
  fun onEdit(isTyped: Boolean)

  /** The app saves the note, and then calls [NoteTextView.noteIsSaved] with `number`. */
  fun onSaveWanted(number: UInt)

  /** Text of the person here went to the history of the note. */
  fun onTextSetAside()

  fun onTextUnkept(text: String)

  fun onShortcut(command: String)

  fun onWritingContext(context: WritingContext)

  fun onLink(link: NoteLink)

  fun onCopyCode(code: String)

  /** The one who hears this answers with [NotePictures.locate]. */
  fun onPictureWanted(name: String)

  fun onPicturePasted(picture: PastedPicture)

  /** Whether the person waits for a part of a long note that the view does not have yet. */
  fun onFilling(isWaiting: Boolean)

  /** `null` when suggestions cannot finish what the person types. */
  fun onTyped(typed: TypedStart?)

  /** A link leads to a place of this note, in pixels from the top of the view. */
  fun onPlace(top: Int)
}

internal class ReadNote(val text: NoteText, val cursor: Int, val saved: SavedNote?)

/** Shows the source of a note with the look that the core gives it, and tells the core each change. */
@SuppressLint("ViewConstructor")
internal class NoteTextView(context: Context, private val listener: NoteTextViewListener) :
  EditText(context, null, 0, R.style.PitayaNoteText) {
  private var note: OpenNote? = null
  private var sheet: NoteSheet? = null
  private var backdrop: NoteBackdrop? = null

  /** Where the backdrop was drawn, in pixels from the top of this view. */
  private var painted = IntRange.EMPTY

  val pictures = NotePictures(object : NotePictures.Listener {
    override fun onPictureWanted(name: String) = listener.onPictureWanted(name)

    override fun onPictureRead(key: PictureKey) = measureAgain(key)

    override fun onPictureReady() = invalidate()
  })

  private val diagrams = NoteDiagrams(::showDiagram)

  /** Whether the text or the cursor changes because the core said so. */
  private var isFollowing = false

  /** Without it a tap on a task does nothing, also while nobody writes. */
  var mayChange = false

  var shortcuts = emptyList<NoteShortcut>()
  private var pending: NoteUpdate? = null
  private var revealed: IntRange? = null
  private val reveal = Runnable { paintRevealed() }
  private val color = Runnable { paintColors() }
  private var writingContext: WritingContext? = null
  private var typed: TypedStart? = null
  private var wantsKeyboard = false

  /** Whether the system looks for the place under a finger, which needs a text that stays still. */
  private var isTouching = false
  private var hasMovedCursor = false

  /** How much of the end of the note the view does not have yet. The core always has all of it. */
  private var missing = 0
  private val filling = MessageQueue.IdleHandler { showMore() }
  private val fillAgain = Runnable { fill() }

  /** What waits for a part of the note, and how much of the note it needs. */
  private var waiting: Pair<Int, () -> Unit>? = null

  private val taps = GestureDetector(context, object : GestureDetector.SimpleOnGestureListener() {
    override fun onSingleTapUp(event: MotionEvent) = tap(event.x, event.y)

    override fun onScroll(from: MotionEvent?, to: MotionEvent, across: Float, down: Float) =
      moveSideways(from ?: to, across, down)
  }).apply { setOnDoubleTapListener(null) }

  /** The table or diagram that the finger moves, and its room. */
  private var sideways: Pair<SidewaysLook, Int>? = null

  private var live: LiveNote? = null
  private var plugins: NotePlugins? = null
  private val pluginTurn = Runnable { paintPlugins() }
  private var people = emptyList<LivePerson>()
  private val others = NoteOthers(resources.displayMetrics)
  private val turns = Handler(Looper.getMainLooper())
  private val nextTurn = Runnable { takeTurn() }

  /** Whether the text changes under a person who may be reading elsewhere in it. */
  private var isStill = false

  private var query = ""
  private var matches = emptyList<NoteRange>()
  private var match = -1

  init {
    background = null
    gravity = Gravity.TOP or Gravity.START
    includeFontPadding = false
    isSaveEnabled = false
    inputType = PROSE
    imeOptions = EditorInfo.IME_FLAG_NO_FULLSCREEN or EditorInfo.IME_FLAG_NO_EXTRACT_UI
    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) {
      importantForAutofill = IMPORTANT_FOR_AUTOFILL_NO
    }
    setEditableFactory(object : Editable.Factory() {
      override fun newEditable(source: CharSequence) =
        source as? Editable ?: super.newEditable(source)
    })
    addTextChangedListener(Follower())
  }

  /** The spelling of the whole note would be checked each time it takes the focus. */
  override fun isSuggestionsEnabled() = false

  fun setSheet(next: NoteSheet) {
    sheet = next
    backdrop = NoteBackdrop(next)
    val plain = next.text(0u)
    setTextSize(TypedValue.COMPLEX_UNIT_PX, plain.size)
    setTextColor(plain.color)
    typeface = plain.typeface
    highlightColor = next.page.selection.toInt()
    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
      textCursorDrawable = GradientDrawable().apply {
        setSize((CARET_WIDTH * next.density).roundToInt(), 0)
        setColor(next.page.caret.toInt())
      }
    }
    setMargins()
    val note = note ?: return
    note.setLook(next.look)
    diagrams.clear()
    val (start, end) = selectionStart to selectionEnd
    show(note, next, text.length)
    following { setSelection(start, end) }
  }

  fun open(source: String) {
    val sheet = sheet ?: return
    close()
    val note = OpenNote(source, sheet.look)
    this.note = note
    show(note, sheet, PART)
    followCursor()
  }

  /** With a `version`, closes only when the note is still that one. Returns whether it is closed. */
  fun close(version: UInt? = null): Boolean {
    if (version != null) {
      takeTurn(isLast = true)
      if (note?.text()?.let { it.version != version } == true) return false
    }
    stopSharing()
    stopPlugins()
    removeCallbacks(reveal)
    removeCallbacks(color)
    note?.destroy()
    note = null
    pending = null
    revealed = null
    missing = 0
    if (typed != null) listener.onTyped(null)
    typed = null
    pictures.clear()
    diagrams.clear()
    stopWaiting()
    stopFilling()
    search("", null)
    return true
  }

  /** Others can write in the note from now on. */
  fun share(share: (OpenNote, LiveNoteListener) -> LiveNote) {
    val note = note ?: return
    stopSharing()
    live = share(note, object : LiveNoteListener {
      override fun wake() {
        turns.post(nextTurn)
      }
    })
    takeTurn()
  }

  private fun stopSharing() {
    turns.removeCallbacks(nextTurn)
    live?.run {
      stopSharing()
      destroy()
    }
    live = null
    people = emptyList()
  }

  /** Plugins change how the note looks from now on. */
  fun showPlugins(show: (OpenNote, LiveNoteListener) -> NotePlugins) {
    val note = note ?: return
    stopPlugins()
    plugins = show(note, object : LiveNoteListener {
      override fun wake() {
        turns.post(pluginTurn)
      }
    })
  }

  private fun stopPlugins() {
    turns.removeCallbacks(pluginTurn)
    plugins?.run {
      stop()
      destroy()
    }
    plugins = null
  }

  private fun paintPlugins() {
    val patches = plugins?.take() ?: return
    if (patches.isEmpty()) return
    keepingPlace { following { for (patch in patches) paint(patch, text) } }
  }

  fun noteIsSaved(number: UInt) {
    live?.noteIsSaved(number)
    takeTurn()
  }

  /** Not inside of what the keyboard does, which expects to find its own text after it. */
  private fun turnSoon() {
    if (live == null) return
    turns.removeCallbacks(nextTurn)
    turns.post(nextTurn)
  }

  /** `isLast` says that what the others wrote waits no longer for a pause. */
  fun takeTurn(isLast: Boolean = false) {
    turns.removeCallbacks(nextTurn)
    // A change outside of the word that the keyboard has open leaves that word as it is.
    val turn = live?.turn(isComposing = false, isLast) ?: return
    turn.updates.forEach(::followOthers)
    if (turn.people != people) {
      people = turn.people
      invalidate()
    }
    turn.wait?.let { turns.postDelayed(nextTurn, it.toLong()) }
    if (turn.updates.isNotEmpty()) listener.onEdit(isTyped = false)
    turn.savesFor?.let(listener::onSaveWanted)
    if (turn.hasSetTextAside) listener.onTextSetAside()
    turn.unkeptTexts.forEach(listener::onTextUnkept)
  }

  private fun followOthers(update: NoteUpdate) {
    isStill = true
    val composing = BaseInputConnection.getComposingSpanStart(text)..
      BaseInputConnection.getComposingSpanEnd(text)
    val isInWord = composing.first >= 0 && update.edits.any {
      it.start.toInt() < composing.last && (it.start + it.length).toInt() > composing.first
    }
    keepingPlace(placeAfter = { placeAfter(update, it) }) {
      if (isInWord) takeOver(update) else follow(update)
    }
  }

  private fun placeAfter(update: NoteUpdate, offset: Int): Int {
    var place = offset
    for (edit in update.edits) {
      val end = (edit.start + edit.length).toInt()
      if (end <= offset) place += edit.text.length - edit.length.toInt()
      else if (edit.start.toInt() < offset) place -= offset - edit.start.toInt()
    }
    return place.coerceIn(0, text.length)
  }

  /** The system would scroll to the cursor after each change of the text. */
  override fun bringPointIntoView(offset: Int) = !isStill && super.bringPointIntoView(offset)

  override fun onPreDraw(): Boolean {
    val isReady = super.onPreDraw()
    isStill = false
    return isReady
  }

  /** The note as the core has it, which the app writes into the file. */
  fun read(): ReadNote? {
    takeTurn()
    val note = note ?: return null
    return ReadNote(note.text(), maxOf(selectionStart, 0), live?.isBeingSaved())
  }

  /** Returns the new version, or `null` when somebody typed after `version`. */
  fun reload(source: String, version: UInt): UInt? {
    val note = note ?: return null
    val update = try {
      note.reload(source, version) ?: return null
    } catch (error: Exception) {
      takeOver(restart(note, selection(), error))
      throw error
    }
    if (update.edits.isEmpty()) follow(update) else takeOver(update)
    live?.hasFile()
    turnSoon()
    return update.version
  }

  fun run(command: String) {
    write { it.run(command) }
  }

  /** Folds or opens lines, by default those of the cursor. */
  fun fold(command: String, at: NoteRange = selection()) {
    follow(note?.fold(command, at) ?: return)
    invalidate()
  }

  fun copied(command: String): String? = note?.copied(command, selection())

  fun insert(text: String, replaces: Boolean) {
    write { it.insert(text, replaces) }
  }

  /** Puts a suggestion in the place of what the person typed. */
  fun choose(choice: SuggestionChoice) {
    write { it.choose(choice) }
  }

  fun startWriting() {
    wantsKeyboard = true
    requestFocus()
    if (keyboard()?.isActive(this) == true) showKeyboard()
  }

  /** The system refuses the keyboard of a view that it did not connect yet, as after a menu closes. */
  override fun onCreateInputConnection(info: EditorInfo): InputConnection? {
    if (wantsKeyboard) post(::showKeyboard)
    val connection = super.onCreateInputConnection(info) ?: return null
    EditorInfoCompat.setContentMimeTypes(info, PICTURE_TYPES)
    return InputConnectionCompat.createWrapper(connection, info) { content, flags, _ ->
      takePicture(content, flags)
    }
  }

  /** The keyboard lends a picture only until it is given back. */
  private fun takePicture(content: InputContentInfoCompat, flags: Int): Boolean {
    val type = PastedPicture.typeOf(content.description) ?: return false
    val isLent = flags and InputConnectionCompat.INPUT_CONTENT_GRANT_READ_URI_PERMISSION != 0
    if (isLent) content.requestPermission()
    listener.onPicturePasted(PastedPicture(content.contentUri, type, content::releasePermission))
    return true
  }

  private fun textOf(item: ClipData.Item): CharSequence? {
    // A path could be a private file of this app, which would be read into the note.
    val isReadable = item.uri == null || item.uri.scheme == ContentResolver.SCHEME_CONTENT
    return if (isReadable) item.coerceToText(context) else item.text
  }

  private fun paste(): Boolean {
    val clip = context.getSystemService(ClipboardManager::class.java)?.primaryClip ?: return false
    val picture = PastedPicture.of(clip, context.contentResolver)
    if (picture != null) {
      listener.onPicturePasted(picture)
      return true
    }
    val items = (0 until clip.itemCount).map(clip::getItemAt)
    // The looks of copied text belong to the note that it comes from.
    val pasted = items.mapNotNull(::textOf).joinToString("\n")
    write { it.paste(pasted) }
    return true
  }

  private fun showKeyboard() {
    wantsKeyboard = false
    keyboard()?.showSoftInput(this, 0)
  }

  fun stopWriting() {
    wantsKeyboard = false
    keyboard()?.hideSoftInputFromWindow(windowToken, 0)
    clearFocus()
  }

  /** Goes to the first match after the cursor, or `steps` matches further. */
  fun search(wanted: String, steps: Int?): Pair<Int, Int> {
    if (wanted != query || steps == null) {
      query = wanted
      findAgain()
      val next = matches.indexOfFirst { it.start.toInt() >= selectionStart }
      match = if (matches.isEmpty()) -1 else maxOf(next, 0)
    } else if (matches.isNotEmpty()) {
      match = (match + steps).mod(matches.size)
    }
    val found = matches.getOrNull(match)
    note?.showFound(found)?.let(::follow)
    if (found != null) whenShown(found.start.toInt()) { showRow(found.start.toInt()) }
    invalidate()
    return match + 1 to matches.size
  }

  /** Scrolls also when the focus is elsewhere, unlike `bringPointIntoView`. */
  private fun showRow(at: Int) {
    val layout = layout ?: return
    val row = layout.getLineForOffset(at)
    val (top, bottom) = layout.getLineTop(row) to layout.getLineBottom(row)
    val area = Rect(0, top, width, bottom).apply { offset(0, totalPaddingTop) }
    requestRectangleOnScreen(area, false)
  }

  /** Gives where a line of the note begins, in pixels from the top of this view. */
  fun whenLineIsShown(number: Int, show: (top: Int) -> Unit) {
    val source = note?.text()?.text ?: return
    var start = 0
    repeat(number) {
      val next = source.indexOf('\n', start)
      if (next >= 0) start = next + 1
    }
    whenTopIsKnown(start, show)
  }

  fun putCursor(offset: Int, done: () -> Unit) = whenShown(offset) {
    setSelection(minOf(offset, text.length))
    done()
  }

  private fun whenTopIsKnown(offset: Int, show: (top: Int) -> Unit) {
    reveal(offset)
    whenShown(offset) { layout?.let { show(it.getLineTop(it.getLineForOffset(offset))) } }
  }

  /** Opens what hides a place of the note. */
  private fun reveal(offset: Int) {
    follow(note?.reveal(offset.toUInt()) ?: return)
  }

  /** Waits until the view has the text at `offset` and what the screen shows after it. */
  private fun whenShown(offset: Int, act: () -> Unit) {
    val needed = offset + PART
    if (missing == 0 || needed <= text.length) return act()
    if (waiting == null) listener.onFilling(true)
    waiting = needed to act
    fill()
  }

  fun stopWaiting() {
    if (waiting == null) return
    waiting = null
    listener.onFilling(false)
  }

  private fun actOnWaiting() {
    val (needed, act) = waiting ?: return
    if (missing > 0 && needed > text.length) return
    stopWaiting()
    act()
  }

  private fun setMargins() {
    val sheet = sheet ?: return
    val side = (MARGIN * sheet.density).roundToInt()
    val widest = (sheet.page.maxTextWidth * sheet.density).roundToInt()
    val sides = maxOf(side, (width - widest) / 2)
    val below = (MARGIN_BELOW * sheet.density).roundToInt()
    setPadding(sides, (MARGIN_ABOVE * sheet.density).roundToInt(), sides, below)
    sheet.textWidth = width - 2 * sides
  }

  override fun onSizeChanged(width: Int, height: Int, oldWidth: Int, oldHeight: Int) {
    super.onSizeChanged(width, height, oldWidth, oldHeight)
    if (width != oldWidth) setMargins()
  }

  /**
   * The system measures all of a text before it shows any of it, which takes seconds in a long note.
   * So the view gets the start of the note, and the rest whenever the system has nothing to do.
   */
  private fun show(note: OpenNote, sheet: NoteSheet, length: Int) {
    val start = nextPart(note, sheet, 0, length)
    following { setText(NoteEditable(start), BufferType.EDITABLE) }
    fill()
  }

  private fun fill() {
    stopFilling()
    if (missing > 0) Looper.myQueue().addIdleHandler(filling)
  }

  private fun stopFilling() {
    removeCallbacks(fillAgain)
    Looper.myQueue().removeIdleHandler(filling)
  }

  /** Each part takes the time of some frames, so a person who types or scrolls goes first. */
  private fun fillLater() {
    if (missing == 0 || waiting != null) return
    stopFilling()
    postDelayed(fillAgain, FILL_DELAY)
  }

  /** Returns whether there is more to do. */
  private fun showMore(): Boolean {
    val (note, sheet) = (note ?: return false) to (sheet ?: return false)
    if (isLayoutRequested) return true
    actOnWaiting()
    if (missing == 0) return false
    val (start, end) = selectionStart to selectionEnd
    following {
      text.append(nextPart(note, sheet, text.length, PART))
      // A cursor at the end goes along with what comes after it.
      if (start >= 0 && end != selectionEnd) setSelection(start, end)
    }
    return true
  }

  private fun nextPart(note: OpenNote, sheet: NoteSheet, start: Int, length: Int): PaintedText {
    val part = note.part(NoteRange(start.toUInt(), length.toUInt()))
    missing = part.missing.toInt()
    val painted = PaintedText(part.text)
    eachLook(part.patch, painted, start, sheet) { look, from, to ->
      painted.add(look, from - start, to - start, Spanned.SPAN_EXCLUSIVE_EXCLUSIVE)
    }
    return painted
  }

  private inline fun following(change: () -> Unit) {
    val before = isFollowing
    isFollowing = true
    try {
      change()
    } finally {
      isFollowing = before
    }
  }

  private fun write(change: (OpenNote) -> NoteUpdate?) {
    val note = note ?: return
    if (!isFocused) requestFocus()
    val update = try {
      change(note) ?: return
    } catch (error: Exception) {
      restart(note, selection(), error)
    }
    takeOver(update)
    listener.onEdit(isTyped = true)
    turnSoon()
  }

  /** The text on the screen wins when the core refuses a change. */
  private fun restart(note: OpenNote, cursor: NoteRange, error: Exception): NoteUpdate {
    Log.e("PitayaNote", "The note starts again from the screen", error)
    // A keyboard can leave half of a character, which Rust does not take.
    val shown = text.toString().toByteArray().decodeToString()
    return note.restart(shown + note.text().text.takeLast(missing), cursor)
  }

  private fun selection(): NoteRange {
    val (start, end) = minOf(selectionStart, selectionEnd) to maxOf(selectionStart, selectionEnd)
    return NoteRange(maxOf(start, 0).toUInt(), (end - start).toUInt())
  }

  /** Shows a change that no keyboard made, so the one that is open has to read the text again. */
  private fun takeOver(update: NoteUpdate) {
    BaseInputConnection.removeComposingSpans(text)
    follow(update)
    if (isFocused) keyboard()?.restartInput(this)
  }

  private fun follow(update: NoteUpdate) {
    val text = text
    following {
      beginBatchEdit()
      val shown = text.length
      for (edit in update.edits.asReversed()) {
        val start = edit.start.toInt()
        if (start > shown) continue
        text.replace(start, minOf(start + edit.length.toInt(), shown), edit.text)
      }
      if (missing > 0) missing = (note?.length()?.toInt() ?: 0) - text.length
      for (patch in update.patches) paint(patch, text)
      val cursor = update.cursor
      if (cursor != null) {
        val end = (cursor.start + cursor.length).toInt()
        setSelection(minOf(cursor.start.toInt(), text.length), minOf(end, text.length))
      }
      endBatchEdit()
    }
    removeCallbacks(color)
    postDelayed(color, COLOR_DELAY)
    if (query.isNotEmpty()) findAgain()
    reportContext()
  }

  /** Gives the looks of `text`, which begins at `origin` in the note. */
  private inline fun eachLook(
    patch: NotePatch, text: CharSequence, origin: Int, sheet: NoteSheet,
    take: (look: NoteSpan, start: Int, end: Int) -> Unit,
  ) {
    val lines = patch.lines.iterator()
    var line = if (lines.hasNext()) lines.next() else null
    var at = patch.start.toInt()
    val last = origin + text.length
    for (span in patch.spans) {
      val from = maxOf(at, origin)
      at += span.length.toInt()
      val to = minOf(at, last)
      if (from >= to) continue
      while (line != null && (line.start + line.length).toInt() <= from) {
        line = if (lines.hasNext()) lines.next() else null
      }
      val isInside = line != null && line.start.toInt() <= from
      val look = sheet.span(span, if (isInside) line!!.style else 0u)
      if (look != null) take(look, from, to)
    }
    eachLine(patch, text, origin) { style, from, to -> take(LineSpan(sheet.line(style)), from, to) }
  }

  /** Each line has a span of its own, because the layout measures all that one of them covers again. */
  private inline fun eachLine(
    patch: NotePatch, text: CharSequence, origin: Int,
    take: (style: UInt, start: Int, end: Int) -> Unit,
  ) {
    val end = minOf((patch.start + patch.length).toInt(), origin + text.length)
    var start = maxOf(patch.start.toInt(), origin)
    var index = 0
    while (start < end) {
      val line = TextUtils.indexOf(text, '\n', start - origin, end - origin)
      val next = if (line < 0) end else origin + line + 1
      while (patch.lines.getOrNull(index)?.let { (it.start + it.length).toInt() <= start } == true) {
        index++
      }
      val style = patch.lines.getOrNull(index)?.takeIf { it.start.toInt() <= start }?.style ?: 0u
      take(style, start, next)
      start = next
    }
  }

  /**
   * Changes only what looks different. The text counts all of the next spans again for each one that it
   * takes or loses, so they move where they can, go from the last one and come from the first one.
   */
  private fun paint(patch: NotePatch, text: Spannable) {
    val sheet = sheet ?: return
    changingHeights { (text as NoteEditable).painting { paint(patch, text, sheet) } }
  }

  private fun paint(patch: NotePatch, text: Spannable, sheet: NoteSheet) {
    val start = patch.start.toInt()
    val end = minOf(start + patch.length.toInt(), text.length)
    val wanted = HashMap<Pair<Int, Int>, MutableList<NoteSpan>>()
    eachLook(patch, text, 0, sheet) { look, from, to ->
      wanted.getOrPut(from to to, ::mutableListOf).add(look)
    }
    val spare = HashMap<NoteSpan, MutableList<NoteSpan>>()
    for (old in text.getSpans(start, end, NoteSpan::class.java)) {
      val (from, to) = text.getSpanStart(old) to text.getSpanEnd(old)
      if (wanted[from to to]?.remove(old) == true) continue
      spare.getOrPut(old, ::mutableListOf).add(old)
      if (from < start) set(text, copyOf(old), from, start)
      if (to > end) set(text, copyOf(old), end, to)
    }
    val placed = wanted.flatMap { (range, looks) ->
      looks.map { (spare[it]?.removeLastOrNull() ?: it) to range }
    }
    spare.values.flatten().sortedByDescending(text::getSpanStart).forEach(text::removeSpan)
    for ((look, range) in placed.sortedBy { it.second.first }) set(text, look, range.first, range.second)
  }

  /**
   * The system keeps drawn blocks of the text, and moves the ones after a change only when the number of
   * rows is another one. To set the shadow makes it draw them again.
   */
  private inline fun changingHeights(change: () -> Unit) {
    val before = layout?.height
    change()
    if (layout?.height != before) setShadowLayer(0f, 0f, 0f, Color.TRANSPARENT)
  }

  /** A text can hold each object only once. */
  private fun copyOf(span: NoteSpan): NoteSpan = when (span) {
    is TextSpan -> span.copy()
    is ElementSpan -> span.copy()
    is LineSpan -> span.copy()
  }

  private fun set(text: Spannable, span: NoteSpan, start: Int, end: Int) {
    if (start < end) text.setSpan(span, start, end, Spanned.SPAN_EXCLUSIVE_EXCLUSIVE)
  }

  override fun onSelectionChanged(start: Int, end: Int) {
    super.onSelectionChanged(start, end)
    if (isTouching) hasMovedCursor = true
    else if (!isFollowing && pending == null) followCursor()
  }

  override fun onFocusChanged(isFocused: Boolean, direction: Int, previous: Rect?) {
    super.onFocusChanged(isFocused, direction, previous)
    if (isTouching) hasMovedCursor = true else followCursor()
  }

  private fun followCursor() {
    val note = note ?: return
    val (start, end) = minOf(selectionStart, selectionEnd) to maxOf(selectionStart, selectionEnd)
    val isWriting = isFocused && start >= 0
    val cursor = if (isWriting) NoteRange(start.toUInt(), (end - start).toUInt()) else null
    val patches = note.select(cursor)
    reportContext()
    turnSoon()
    removeCallbacks(reveal)
    if (isWriting && start < end) {
      for (patch in patches) reveal(patch.start.toInt()..(patch.start + patch.length).toInt())
      postDelayed(reveal, REVEAL_DELAY)
      return
    }
    following { for (patch in patches) paint(patch, text) }
    paintRevealed()
  }

  private fun reveal(part: IntRange) {
    val before = revealed
    revealed = if (before == null) part else {
      minOf(before.first, part.first)..maxOf(before.last, part.last)
    }
  }

  private fun paintRevealed() {
    val part = revealed ?: return
    val note = note ?: return
    revealed = null
    val start = minOf(part.first, text.length)
    val length = minOf(part.last, text.length) - start
    following { paint(note.paint(NoteRange(start.toUInt(), length.toUInt())), text) }
  }

  private fun paintColors() {
    val patch = note?.color() ?: return
    following { paint(patch, text) }
  }

  private fun reportContext() {
    val note = note ?: return
    val typed = note.typed()
    if (typed != this.typed) {
      this.typed = typed
      listener.onTyped(typed)
    }
    val wantedInput = if (note.isWritingCode()) CODE else PROSE
    if (wantedInput != inputType) {
      setRawInputType(wantedInput)
      if (isFocused) keyboard()?.restartInput(this)
    }
    val context = note.writingContext()
    if (context == writingContext) return
    writingContext = context
    listener.onWritingContext(context)
  }

  private fun findAgain() {
    matches = if (query.isEmpty()) emptyList() else note?.find(query).orEmpty()
    match = minOf(match, matches.size - 1)
  }

  override fun onDraw(canvas: Canvas) {
    // After a change of the theme of the system there may be no layout until `super` makes one.
    val isReady = layout != null
    drawBackdrop(canvas)
    super.onDraw(canvas)
    drawOthers(canvas)
    if (!isReady) invalidate()
  }

  private fun drawOthers(canvas: Canvas) {
    val layout = layout ?: return
    if (people.isEmpty()) return
    canvas.save()
    canvas.clipRect(visibleArea().apply { inset(0, -height()) })
    canvas.translate(totalPaddingLeft.toFloat(), totalPaddingTop.toFloat())
    for (person in people) others.drawCursor(canvas, layout, person, length())
    canvas.restore()
  }

  /** What scrolls this view, with the rest of the note screen in it. */
  private fun screen() = parent?.parent as? View

  /** The system records all of this view, and not only what the screen shows of it. */
  private fun visibleArea(): Rect {
    val screen = screen() ?: return Rect(0, 0, width, height)
    return Rect(0, 0, width, screen.height).apply { offset(0, screen.scrollY - top) }
  }

  /** The system moves what this view drew before, which has nothing far from the screen. */
  fun onScreenMoved() {
    val shown = visibleArea()
    if (shown.top < painted.first || shown.bottom > painted.last) invalidate()
    val isNearEnd = shown.bottom + shown.height() > height
    if (!isNearEnd) fillLater()
  }

  private fun measureAgain(picture: PictureKey) = keepingPlace {
    changingHeights {
      for (span in text.getSpans(0, text.length, ElementSpan::class.java)) {
        if (span.embed?.forget(picture) != true) continue
        set(text, span, text.getSpanStart(span), text.getSpanEnd(span))
      }
    }
  }

  private fun showDiagram(source: String, picture: SvgPicture?) {
    val patches = note?.showDiagram(source, picture) ?: return
    if (patches.isEmpty()) return
    keepingPlace { following { for (patch in patches) paint(patch, text) } }
  }

  /** A place stays where the screen shows it when something above it turns out higher or lower. */
  private inline fun keepingPlace(
    place: Int? = firstShown(), placeAfter: (Int) -> Int = { it }, change: () -> Unit,
  ) {
    val before = place?.let(::topOf)
    change()
    if (place != null && before != null) screen()?.scrollBy(0, topOf(placeAfter(place)) - before)
    invalidate()
  }

  /** Nothing of the text is above the screen while the screen shows what stands above the text. */
  private fun firstShown(): Int? {
    val shownFrom = visibleArea().top
    return layout?.takeIf { shownFrom > 0 }
      ?.run { getLineStart(getLineForVertical(shownFrom - totalPaddingTop)) }
  }

  private fun topOf(offset: Int) = layout?.run { getLineTop(getLineForOffset(offset)) } ?: 0

  private fun drawBackdrop(canvas: Canvas) {
    val page = sheet?.page ?: return
    val layout = layout ?: return
    val shown = visibleArea().apply { inset(0, -height()) }
    painted = shown.top..shown.bottom
    val first = layout.getLineStart(layout.getLineForVertical(shown.top - totalPaddingTop))
    val last = layout.getLineEnd(layout.getLineForVertical(shown.bottom - totalPaddingTop))
    canvas.save()
    canvas.clipRect(shown)
    canvas.translate(totalPaddingLeft.toFloat(), totalPaddingTop.toFloat())
    backdrop?.draw(canvas, layout, text, first, last)
    for (person in people) others.drawSelection(canvas, layout, person, length())
    val (area, paint) = Path() to Paint()
    matches.forEachIndexed { index, found ->
      val start = found.start.toInt()
      val end = start + found.length.toInt()
      if (end < first || start > last || end > length()) return@forEachIndexed
      paint.color = (if (index == match) page.selectedSearchMatch else page.searchMatch).toInt()
      layout.getSelectionPath(start, end, area)
      canvas.drawPath(area, paint)
    }
    canvas.restore()
    val (note, look) = (note ?: return) to (sheet?.look ?: return)
    diagrams.want(note.undrawnDiagrams(NoteRange(first.toUInt(), (last - first).toUInt())), look)
  }

  override fun onTextContextMenuItem(id: Int): Boolean {
    if (id == android.R.id.selectAll && missing > 0) {
      whenShown(text.length + missing) { super.onTextContextMenuItem(id) }
      return true
    }
    return when (id) {
      android.R.id.paste, android.R.id.pasteAsPlainText -> paste()
      else -> super.onTextContextMenuItem(id)
    }
  }

  override fun onKeyShortcut(key: Int, event: KeyEvent): Boolean {
    val name = if (key == KeyEvent.KEYCODE_ENTER) "enter" else event.getUnicodeChar(0).toChar().lowercase()
    val shortcut = shortcuts.find {
      it.key == name && it.withAlt == event.isAltPressed && it.withShift == event.isShiftPressed
    }
    when {
      shortcut != null -> listener.onShortcut(shortcut.command)
      key == KeyEvent.KEYCODE_Y -> run("mobile.redo")
      key != KeyEvent.KEYCODE_Z -> return super.onKeyShortcut(key, event)
      else -> run(if (event.isShiftPressed) "mobile.redo" else "mobile.undo")
    }
    return true
  }

  @SuppressLint("ClickableViewAccessibility")
  override fun onTouchEvent(event: MotionEvent): Boolean {
    if (event.actionMasked == MotionEvent.ACTION_DOWN) sideways = null
    if (sideways != null) {
      taps.onTouchEvent(event)
      return true
    }
    if (!taps.onTouchEvent(event)) return touch(event)
    // The system saw the finger go down, and would put the cursor there.
    val cancel = MotionEvent.obtain(event).apply { action = MotionEvent.ACTION_CANCEL }
    super.onTouchEvent(cancel)
    cancel.recycle()
    return true
  }

  private fun touch(event: MotionEvent): Boolean {
    isTouching = true
    val isHandled = try {
      super.onTouchEvent(event)
    } finally {
      isTouching = false
    }
    if (hasMovedCursor) {
      hasMovedCursor = false
      keepingPlace(maxOf(selectionEnd, 0)) { followCursor() }
    }
    tellKeyboard()
    return isHandled
  }

  private fun moveSideways(from: MotionEvent, across: Float, down: Float): Boolean {
    if (sideways == null) {
      val layout = layout?.takeIf { abs(across) > abs(down) } ?: return false
      val row = layout.getLineForVertical((from.y - totalPaddingTop).toInt())
      val element = elementAt(layout, text, row, from.x - totalPaddingLeft, 0f) ?: return false
      val wide = (element.embed as? SidewaysLook)?.takeIf { it.isWider(element.room) } ?: return false
      sideways = wide to element.room
      parent?.requestDisallowInterceptTouchEvent(true)
    }
    val (wide, room) = sideways ?: return false
    wide.moveBy(across, room)
    invalidate()
    return true
  }

  /** Returns whether the tap did something else than move the cursor. */
  private fun tap(x: Float, y: Float): Boolean {
    val (note, layout) = (note ?: return false) to (layout ?: return false)
    val (across, down) = x - totalPaddingLeft to (y - totalPaddingTop).toInt()
    if (down !in 0 until layout.height) return false
    val row = layout.getLineForVertical(down)
    val start = layout.getLineStart(row)
    when (buttonAt(across, start)) {
      is NoteLineButton.Copy -> {
        listener.onCopyCode(note.code(start.toUInt()) ?: return false)
        return true
      }
      is NoteLineButton.Unfold -> {
        fold("editor.unfold-current", NoteRange(start.toUInt(), 0u))
        return true
      }
      null -> Unit
    }
    val table = tableAt(layout, across, down)
    val reach = REACH * resources.displayMetrics.density
    val character = table?.let { (table, place, start) -> start + table.characterAt(place, across, down.toFloat()) }
      ?: characterAt(layout, text, row, across, reach)
    val answer = try {
      note.tap(character.toUInt(), mayChange)
    } catch (error: Exception) {
      NoteTap.Update(restart(note, selection(), error))
    }
    when (answer) {
      is NoteTap.Update -> {
        takeOver(answer.update)
        if (answer.update.edits.isNotEmpty()) listener.onEdit(isTyped = true)
        turnSoon()
      }
      is NoteTap.Place -> whenTopIsKnown(answer.start.toInt(), listener::onPlace)
      is NoteTap.Link -> listener.onLink(answer.link)
      null -> {
        val element = elementAt(layout, text, row, across, reach)?.takeIf { it.embed != null }
        if (!isFocusable || element == null) return false
        // The system looks for the place again after the source shows, which has another height.
        keepingPlace(text.getSpanStart(element)) {
          setSelection(if (table != null) character else note.placeInSource(character.toUInt()).toInt())
          startWriting()
        }
      }
    }
    return true
  }

  private fun buttonAt(across: Float, start: Int): NoteLineButton? {
    val sheet = sheet ?: return null
    val line = text.getSpans(start, start, LineSpan::class.java).find { text.getSpanStart(it) == start }
    val button = line?.look?.button ?: return null
    val reach = sheet.button(button).width + REACH * sheet.density
    return button.takeIf { across >= sheet.textWidth - reach }
  }

  /** A table under a finger, and where it stands. */
  private fun tableAt(layout: Layout, across: Float, down: Int): Triple<TableLook, EmbedPlace, Int>? {
    val reach = REACH * resources.displayMetrics.density
    val element = elementAt(layout, text, layout.getLineForVertical(down), across, reach) ?: return null
    val table = element.embed as? TableLook ?: return null
    return Triple(table, placeOf(element, layout, text), text.getSpanStart(element))
  }

  /** The system tells it with the next frame, and a key before that would change the text at the old place. */
  private fun tellKeyboard() {
    val start = BaseInputConnection.getComposingSpanStart(text)
    val end = BaseInputConnection.getComposingSpanEnd(text)
    keyboard()?.updateSelection(this, selectionStart, selectionEnd, start, end)
  }

  private fun keyboard() = context.getSystemService(InputMethodManager::class.java)

  private inner class Follower : TextWatcher {
    override fun beforeTextChanged(text: CharSequence, start: Int, count: Int, after: Int) = Unit

    override fun onTextChanged(text: CharSequence, start: Int, before: Int, count: Int) {
      if (isFollowing) return
      val note = note ?: return
      stopWaiting()
      fillLater()
      val typed = NoteEdit(
        start.toUInt(),
        before.toUInt(),
        TextUtils.substring(text, start, start + count),
      )
      revealed?.let { reveal(start..start + count); reveal(it.first..it.last + count) }
      // A key of a real keyboard breaks the line without telling the input method, which has a word open.
      if (typed.text == "\n") BaseInputConnection.removeComposingSpans(text as Spannable)
      val isComposing = BaseInputConnection.getComposingSpanStart(text as Spannable) >= 0
      pending = try {
        note.edit(typed, isComposing)
      } catch (error: Exception) {
        restart(note, NoteRange((start + count).toUInt(), 0u), error)
      }
    }

    override fun afterTextChanged(text: Editable) {
      val update = pending ?: return
      pending = null
      follow(update)
      paintRevealed()
      listener.onEdit(isTyped = true)
      turnSoon()
    }
  }
}
