package app.pitaya.core

import android.annotation.SuppressLint
import android.content.Context
import android.graphics.Rect
import android.net.Uri
import android.os.Build
import android.view.MotionEvent
import android.view.View
import android.view.ViewGroup
import android.view.ViewGroup.LayoutParams.MATCH_PARENT
import android.view.ViewGroup.LayoutParams.WRAP_CONTENT
import android.widget.ScrollView
import androidx.core.view.doOnNextLayout
import app.pitaya.core.rust.CommunityTheme
import app.pitaya.core.rust.NoteLink
import app.pitaya.core.rust.NoteLook
import app.pitaya.core.rust.OpenVault
import app.pitaya.core.rust.SuggestionChoice
import app.pitaya.core.rust.TypedStart
import app.pitaya.core.rust.WritingContext
import com.facebook.react.uimanager.events.NativeGestureUtil
import expo.modules.kotlin.AppContext
import expo.modules.kotlin.Promise
import expo.modules.kotlin.functions.Queues
import expo.modules.kotlin.modules.Module
import expo.modules.kotlin.modules.ModuleDefinition
import expo.modules.kotlin.records.Field
import expo.modules.kotlin.records.Record
import expo.modules.kotlin.sharedobjects.SharedObject
import expo.modules.kotlin.viewevent.EventDispatcher
import expo.modules.kotlin.views.ExpoView
import kotlin.math.abs
import kotlin.math.roundToInt
import kotlinx.coroutines.launch

/** What stays free below the cursor. */
private const val CURSOR_MARGIN = 8

/** How far a finger scrolls before the keyboard goes away. */
private const val DISMISS_DISTANCE = 24

class NoteTheme : Record {
  @Field val appearance = "{}"
  @Field val manifest: String? = null
  @Field val stylesheet: String? = null
  @Field val isDark = false
  @Field val isSource = false
  @Field val callouts = "[]"
}

class NoteShortcut : Record {
  @Field val command = ""
  @Field val key = ""
  @Field val withAlt = false
  @Field val withShift = false
}

class NoteFieldModule : Module() {
  private fun vaultAt(location: String): OpenVault {
    val core = appContext.registry.getModule<PitayaCoreModule>()
      ?: throw IllegalStateException("The core is not there")
    return core.openVaults.at(location)
  }

  override fun definition() = ModuleDefinition {
    Name("PitayaNoteField")

    Class(FieldNote::class) {
      Constructor { FieldNote(appContext) }

      AsyncFunction("isShown") { note: FieldNote, promise: Promise ->
        note.whenShown { promise.resolve() }
      }.runOnQueue(Queues.MAIN)

      AsyncFunction("open") { note: FieldNote, name: String, source: String ->
        note.field().open(name, source)
      }.runOnQueue(Queues.MAIN)

      AsyncFunction("rename") { note: FieldNote, name: String ->
        note.field().name = name
      }.runOnQueue(Queues.MAIN)

      AsyncFunction("share") { note: FieldNote, location: String, path: String, id: String, name: String ->
        val vault = vaultAt(location)
        note.field().text.share { open, listener -> vault.shareNote(path, open, id, name, listener) }
      }.runOnQueue(Queues.MAIN)

      AsyncFunction("showPlugins") { note: FieldNote, location: String, path: String ->
        val vault = vaultAt(location)
        note.field().text.showPlugins { open, listener -> vault.showPlugins(path, open, listener) }
      }.runOnQueue(Queues.MAIN)

      AsyncFunction("close") { note: FieldNote, version: Int? ->
        note.field().text.close(version?.toUInt())
      }.runOnQueue(Queues.MAIN)

      AsyncFunction("read") { note: FieldNote ->
        note.field().text.read()?.let { read ->
          mapOf(
            "text" to read.text.front + read.text.text,
            "start" to read.text.front.length,
            "version" to read.text.version.toLong(),
            "typedVersion" to read.text.typedVersion.toLong(),
            "cursor" to read.cursor,
            "mayWrite" to (read.saved?.mayWrite ?: true),
            "leavesStamps" to (read.saved?.leavesStamps ?: false),
          )
        }
      }.runOnQueue(Queues.MAIN)

      AsyncFunction("catchUp") { note: FieldNote ->
        note.field().text.takeTurn(isLast = true)
      }.runOnQueue(Queues.MAIN)

      AsyncFunction("noteIsSaved") { note: FieldNote, number: Int ->
        note.field().text.noteIsSaved(number.toUInt())
      }.runOnQueue(Queues.MAIN)

      AsyncFunction("reload") { note: FieldNote, source: String, version: Int ->
        note.field().text.reload(source, version.toUInt())?.toLong()
      }.runOnQueue(Queues.MAIN)
    }

    View(NoteField::class) {
      Events("onEdit", "onWritingContext", "onLink", "onCopyCode", "onPictureWanted", "onPicturePasted", "onTyped", "onShortcut", "onFilling", "onScrolled")

      GroupView<NoteField> {
        AddChildView<View> { view, child, index -> view.content.addView(child, index + 1) }
        GetChildCount { view -> view.content.childCount - 1 }
        GetChildViewAt<View> { view, index -> view.content.getChildAt(index + 1) }
        RemoveChildViewAt { view, index -> view.content.removeViewAt(index + 1) }
      }

      Prop("note") { view: NoteField, note: FieldNote -> view.note = note }

      Prop("noteTheme") { view: NoteField, theme: NoteTheme -> view.setTheme(theme) }

      Prop("isWritable") { view: NoteField, isWritable: Boolean -> view.setWritable(isWritable) }

      Prop("mayChange") { view: NoteField, mayChange: Boolean -> view.text.mayChange = mayChange }

      Prop("shortcuts") { view: NoteField, shortcuts: List<NoteShortcut> -> view.text.shortcuts = shortcuts }

      Prop("coveredBelow") { view: NoteField, height: Float -> view.setCoveredBelow(height) }

      Prop("spaceAbove") { view: NoteField, height: Float -> view.setSpaceAbove(height) }

      OnViewDidUpdateProps { view: NoteField -> view.note?.showIn(view) }

      AsyncFunction("run") { view: NoteField, command: String -> view.text.run(command) }

      AsyncFunction("fold") { view: NoteField, command: String -> view.text.fold(command) }

      AsyncFunction("copied") { view: NoteField, command: String -> view.text.copied(command) }

      AsyncFunction("insert") { view: NoteField, text: String, replaces: Boolean ->
        view.text.insert(text, replaces)
      }

      AsyncFunction("choose") { view: NoteField, text: String?, command: String? ->
        view.text.choose(text?.let(SuggestionChoice::Text) ?: SuggestionChoice.Command(command.orEmpty()))
      }

      AsyncFunction("startWriting") { view: NoteField -> view.startWriting() }

      AsyncFunction("stopWriting") { view: NoteField -> view.text.stopWriting() }

      AsyncFunction("showPicture") { view: NoteField, name: String, location: String? ->
        view.text.pictures.locate(name, location)
      }

      AsyncFunction("wantMissingPictures") { view: NoteField -> view.text.pictures.wantMissing() }

      AsyncFunction("showTop") { view: NoteField -> view.showTop() }

      AsyncFunction("showLine") { view: NoteField, number: Int -> view.showLine(number) }

      AsyncFunction("putCursor") { view: NoteField, offset: Int, promise: Promise ->
        view.text.putCursor(offset) { promise.resolve() }
      }

      AsyncFunction("find") { view: NoteField, query: String, steps: Int? ->
        val (current, total) = view.text.search(query, steps)
        mapOf("current" to current, "total" to total)
      }
    }
  }
}

/**
 * The note that a field shows. The field goes away with its screen, and the app still has to take the
 * last letters from it.
 */
class FieldNote(appContext: AppContext) : SharedObject(appContext) {
  private var field: NoteField? = null
  private var onShown = {}

  override val releasesAfterPendingViewUpdates = true

  fun field() = field ?: throw IllegalStateException("The note has no field")

  fun showIn(field: NoteField) {
    if (this.field === field) return
    this.field = field
    onShown()
    onShown = {}
  }

  fun whenShown(answer: () -> Unit) {
    if (field == null) onShown = answer else answer()
  }

  override fun sharedObjectDidRelease() {
    val field = field ?: return
    field.post { field.text.close() }
  }
}

/** The text of a note below what the app shows above it, as one thing that scrolls. */
@SuppressLint("ViewConstructor")
internal class NoteContent(context: Context, private val text: View) : ViewGroup(context) {
  var spaceAbove = 0
    set(space) {
      field = space
      requestLayout()
    }

  init {
    addView(text)
  }

  override fun onMeasure(width: Int, height: Int) {
    val mode = MeasureSpec.getMode(height)
    val room = maxOf(MeasureSpec.getSize(height) - spaceAbove, 0)
    text.measure(width, MeasureSpec.makeMeasureSpec(room, mode))
    setMeasuredDimension(MeasureSpec.getSize(width), text.measuredHeight + spaceAbove)
  }

  /** React Native places its views itself. */
  override fun onLayout(hasChanged: Boolean, left: Int, top: Int, right: Int, bottom: Int) {
    text.layout(0, spaceAbove, right - left, bottom - top)
  }
}

/** The text of a note, which scrolls in the room that the screen gives it. */
@SuppressLint("ViewConstructor")
class NoteField(context: Context, appContext: AppContext) :
  ExpoView(context, appContext), NoteTextViewListener {
  private val onEdit by EventDispatcher<Map<String, Boolean>>()
  private val onWritingContext by EventDispatcher<Map<String, String>>()
  private val onLink by EventDispatcher<Map<String, Any>>()
  private val onCopyCode by EventDispatcher<Map<String, String>>()
  private val onPictureWanted by EventDispatcher<Map<String, String>>()
  private val onPicturePasted by EventDispatcher<Map<String, String>>()
  private val onTyped by EventDispatcher<Map<String, String>>()
  private val onFilling by EventDispatcher<Map<String, Boolean>>()
  private val onShortcut by EventDispatcher<Map<String, String>>()
  private val onScrolled by EventDispatcher<Map<String, Float>>()
  internal val text = NoteTextView(context, this)
  internal val content = NoteContent(context, text)
  private val scroll = NoteScroll(context)

  internal var note: FieldNote? = null

  /** What the app calls the open note. */
  internal var name = ""

  /** Whether the person asked to write before the text could take the focus. */
  private var wantsToWrite = false

  override val shouldUseAndroidLayout = true

  init {
    scroll.addView(content, MATCH_PARENT, WRAP_CONTENT)
    addView(scroll, MATCH_PARENT, MATCH_PARENT)
    keepFreeFocus()
    setWritable(false)
  }

  /**
   * The system gives a focus that nobody has to the first view that takes one. Without this the
   * text would take it, and the keyboard of a field that is about to open.
   */
  private fun keepFreeFocus() {
    isFocusable = true
    isFocusableInTouchMode = true
    descendantFocusability = FOCUS_BEFORE_DESCENDANTS
    importantForAccessibility = IMPORTANT_FOR_ACCESSIBILITY_NO
    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.O) defaultFocusHighlightEnabled = false
  }

  fun setTheme(theme: NoteTheme) {
    val (manifest, stylesheet) = theme.manifest to theme.stylesheet
    val community = if (manifest == null || stylesheet == null) null else {
      CommunityTheme(manifest, stylesheet)
    }
    val look = NoteLook(theme.appearance, community, theme.isDark, theme.isSource, theme.callouts)
    val sheet = NoteSheet(look, text.pictures, context)
    setBackgroundColor(sheet.page.background.toInt())
    text.setSheet(sheet)
  }

  /** Without it the text takes neither the focus nor the keyboard. */
  fun setWritable(isWritable: Boolean) {
    if (!isWritable && text.isFocused) text.stopWriting()
    text.isFocusable = isWritable
    text.isFocusableInTouchMode = isWritable
    if (isWritable && wantsToWrite) startWriting()
  }

  fun startWriting() {
    wantsToWrite = !text.isFocusable
    if (!wantsToWrite) text.startWriting()
  }

  fun setCoveredBelow(height: Float) {
    val covered = (height * resources.displayMetrics.density).roundToInt()
    val isMore = covered > scroll.paddingBottom
    // The text measures the whole note again when its own padding changes.
    scroll.setPadding(0, 0, 0, covered)
    if (isMore && text.isFocused) {
      scroll.doOnNextLayout { text.bringPointIntoView(text.selectionEnd) }
    }
  }

  /** The text stays where it is once what stands above it scrolled away. */
  fun setSpaceAbove(height: Float) {
    val space = (height * resources.displayMetrics.density).roundToInt()
    val added = space - content.spaceAbove
    if (added == 0) return
    val isAway = scroll.scrollY > content.spaceAbove
    content.spaceAbove = space
    if (isAway) scroll.doOnNextLayout { scroll.scrollBy(0, added) }
  }

  fun showTop() = scroll.scrollTo(0, 0)

  fun open(name: String, source: String) {
    this.name = name
    text.open(source)
    scroll.scrollTo(0, 0)
  }

  fun showLine(number: Int) = text.whenLineIsShown(number, ::onPlace)

  override fun onPlace(top: Int) = scroll.smoothScrollTo(0, text.top + top)

  override fun onEdit(isTyped: Boolean) = onEdit(mapOf("isTyped" to isTyped))

  override fun onSaveWanted(number: UInt) = tell("saveWanted", mapOf("number" to number.toLong()))

  override fun onTextSetAside() = tell("textSetAside", mapOf("note" to name))

  override fun onTextUnkept(text: String) = tell("textUnkept", mapOf("note" to name, "text" to text))

  private fun tell(event: String, fields: Map<String, Any>) {
    note?.emit(event, fields)
  }

  override fun onFilling(isWaiting: Boolean) = onFilling(mapOf("isWaiting" to isWaiting))

  override fun onShortcut(command: String) = onShortcut(mapOf("command" to command))

  override fun onWritingContext(context: WritingContext) =
    onWritingContext(mapOf("context" to context.name.lowercase()))

  override fun onLink(link: NoteLink) = onLink(
    when (link) {
      is NoteLink.Web -> mapOf("kind" to "web", "address" to link.address)
      is NoteLink.App -> mapOf("kind" to "app", "address" to link.address)
      is NoteLink.Refused -> mapOf("kind" to "refused")
      is NoteLink.Tag -> mapOf("kind" to "tag", "tag" to link.tag)
      is NoteLink.File -> mapOf("kind" to "file", "link" to link.target, "isWiki" to link.isWiki)
    },
  )

  override fun onCopyCode(code: String) = onCopyCode(mapOf("code" to code))

  override fun onTyped(typed: TypedStart?) = onTyped(
    when (typed) {
      null -> emptyMap()
      is TypedStart.Command -> mapOf("kind" to "command", "query" to typed.query)
      is TypedStart.Link -> mapOf("kind" to "link", "query" to typed.target)
      is TypedStart.Tag -> mapOf("kind" to "tag", "query" to typed.query)
    },
  )

  override fun onPicturePasted(picture: PastedPicture) {
    val note = name
    appContext.backgroundCoroutineScope.launch {
      val file = picture.save(context) ?: return@launch
      val fields = mapOf(
        "note" to note,
        "location" to Uri.fromFile(file).toString(),
        "mimeType" to picture.mimeType,
      )
      post { onPicturePasted(fields) }
    }
  }

  override fun onPictureWanted(name: String) = onPictureWanted(mapOf("name" to name))

  /** A drag that scrolls puts the keyboard away, as in the other lists of the app. */
  private inner class NoteScroll(context: Context) : ScrollView(context) {
    private var start: Int? = null

    init {
      isFillViewport = true
      clipToPadding = false
    }

    override fun dispatchTouchEvent(event: MotionEvent): Boolean {
      when (event.actionMasked) {
        MotionEvent.ACTION_DOWN -> {
          start = scrollY
          text.stopWaiting()
        }
        MotionEvent.ACTION_UP, MotionEvent.ACTION_CANCEL -> start = null
      }
      return super.dispatchTouchEvent(event)
    }

    /** The app would take the end of a scroll for a tap on what stands above the text. */
    override fun onInterceptTouchEvent(event: MotionEvent): Boolean {
      val isTaken = super.onInterceptTouchEvent(event)
      if (isTaken) NativeGestureUtil.notifyNativeGestureStarted(this, event)
      return isTaken
    }

    override fun onScrollChanged(x: Int, y: Int, oldX: Int, oldY: Int) {
      super.onScrollChanged(x, y, oldX, oldY)
      onScrolled(mapOf("offset" to y / resources.displayMetrics.density))
      text.onScreenMoved()
      val from = start ?: return
      if (!text.isFocused || text.hasSelection()) return
      if (abs(y - from) < DISMISS_DISTANCE * resources.displayMetrics.density) return
      start = null
      text.stopWriting()
    }

    /** The system forgets the padding, which something else covers. */
    override fun computeScrollDeltaToGetChildRectOnScreen(rect: Rect): Int {
      val margin = (CURSOR_MARGIN * resources.displayMetrics.density).roundToInt()
      val above = rect.top - scrollY
      val below = rect.bottom + margin - (scrollY + height - paddingBottom)
      // A text that takes the focus asks for all of itself, which is on the screen already.
      val isOnScreen = above < height - paddingBottom && rect.bottom > scrollY
      if (rect.height() >= text.height && isOnScreen) return 0
      return if (above < 0) above else below.coerceIn(0, above)
    }

    /** The system would show the middle of the text, which is the view with the focus. */
    override fun onSizeChanged(width: Int, height: Int, oldWidth: Int, oldHeight: Int) {
      text.onScreenMoved()
      if (height < oldHeight && text.isFocused) {
        post { text.bringPointIntoView(text.selectionEnd) }
      }
    }
  }
}
