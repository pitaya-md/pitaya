package app.pitaya.core

import android.annotation.SuppressLint
import android.content.Context
import android.graphics.Rect
import android.net.Uri
import android.os.Build
import android.view.MotionEvent
import android.view.ViewGroup.LayoutParams.MATCH_PARENT
import android.view.ViewGroup.LayoutParams.WRAP_CONTENT
import android.widget.ScrollView
import androidx.core.view.doOnNextLayout
import app.pitaya.core.rust.CommunityTheme
import app.pitaya.core.rust.NoteLink
import app.pitaya.core.rust.NoteLook
import app.pitaya.core.rust.SuggestionChoice
import app.pitaya.core.rust.TypedStart
import app.pitaya.core.rust.WritingContext
import expo.modules.kotlin.AppContext
import expo.modules.kotlin.modules.Module
import expo.modules.kotlin.modules.ModuleDefinition
import expo.modules.kotlin.records.Field
import expo.modules.kotlin.records.Record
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
}

class NoteShortcut : Record {
  @Field val command = ""
  @Field val key = ""
  @Field val withAlt = false
  @Field val withShift = false
}

class NoteFieldModule : Module() {
  override fun definition() = ModuleDefinition {
    Name("PitayaNoteField")

    View(NoteField::class) {
      Events("onEdit", "onWritingContext", "onLink", "onCopyCode", "onPictureWanted", "onPicturePasted", "onTyped", "onSaveWanted", "onTextSetAside", "onTextUnkept", "onShortcut", "onFilling")

      Prop("noteTheme") { view: NoteField, theme: NoteTheme -> view.setTheme(theme) }

      Prop("isWritable") { view: NoteField, isWritable: Boolean -> view.setWritable(isWritable) }

      Prop("mayChange") { view: NoteField, mayChange: Boolean -> view.text.mayChange = mayChange }

      Prop("shortcuts") { view: NoteField, shortcuts: List<NoteShortcut> -> view.text.shortcuts = shortcuts }

      Prop("coveredBelow") { view: NoteField, height: Float -> view.setCoveredBelow(height) }

      OnViewDestroys { view: NoteField -> view.text.close() }

      AsyncFunction("open") { view: NoteField, name: String, source: String ->
        view.open(name, source)
      }

      AsyncFunction("share") { view: NoteField, vault: String, path: String, id: String, name: String ->
        val core = appContext.registry.getModule<PitayaCoreModule>()
          ?: throw IllegalStateException("The core is not there")
        val open = core.openVaults.at(vault)
        view.text.share { note, listener -> open.shareNote(path, note, id, name, listener) }
      }

      AsyncFunction("close") { view: NoteField, version: Int? -> view.text.close(version?.toUInt()) }

      AsyncFunction("read") { view: NoteField ->
        view.text.read()?.let { read ->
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
      }

      AsyncFunction("catchUp") { view: NoteField -> view.text.takeTurn(isLast = true) }

      AsyncFunction("noteIsSaved") { view: NoteField, number: Int ->
        view.text.noteIsSaved(number.toUInt())
      }

      AsyncFunction("reload") { view: NoteField, source: String, version: Int ->
        view.text.reload(source, version.toUInt())?.toLong()
      }

      AsyncFunction("run") { view: NoteField, command: String -> view.text.run(command) }

      AsyncFunction("fold") { view: NoteField, command: String -> view.text.fold(command) }

      AsyncFunction("copied") { view: NoteField, command: String -> view.text.copied(command) }

      AsyncFunction("insert") { view: NoteField, text: String -> view.text.insert(text) }

      AsyncFunction("choose") { view: NoteField, text: String?, command: String? ->
        view.text.choose(text?.let(SuggestionChoice::Text) ?: SuggestionChoice.Command(command.orEmpty()))
      }

      AsyncFunction("startWriting") { view: NoteField -> view.startWriting() }

      AsyncFunction("stopWriting") { view: NoteField -> view.text.stopWriting() }

      AsyncFunction("showPicture") { view: NoteField, name: String, location: String? ->
        view.text.pictures.locate(name, location)
      }

      AsyncFunction("wantMissingPictures") { view: NoteField -> view.text.pictures.wantMissing() }

      AsyncFunction("showLine") { view: NoteField, number: Int -> view.showLine(number) }

      AsyncFunction("find") { view: NoteField, query: String, steps: Int? ->
        val (current, total) = view.text.search(query, steps)
        mapOf("current" to current, "total" to total)
      }
    }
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
  private val onSaveWanted by EventDispatcher<Map<String, Long>>()
  private val onTextSetAside by EventDispatcher<Map<String, String>>()
  private val onTextUnkept by EventDispatcher<Map<String, String>>()
  private val onFilling by EventDispatcher<Map<String, Boolean>>()
  private val onShortcut by EventDispatcher<Map<String, String>>()
  internal val text = NoteTextView(context, this)
  private val scroll = NoteScroll(context)

  /** What the app calls the open note. */
  private var name = ""

  /** Whether the person asked to write before the text could take the focus. */
  private var wantsToWrite = false

  override val shouldUseAndroidLayout = true

  init {
    scroll.addView(text, MATCH_PARENT, WRAP_CONTENT)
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
    val look = NoteLook(theme.appearance, community, theme.isDark, theme.isSource)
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

  fun open(name: String, source: String) {
    this.name = name
    text.open(source)
    scroll.scrollTo(0, 0)
  }

  fun showLine(number: Int) = text.whenLineIsShown(number, ::onPlace)

  override fun onPlace(top: Int) = scroll.smoothScrollTo(0, top)

  override fun onEdit(isTyped: Boolean) = onEdit(mapOf("isTyped" to isTyped))

  override fun onSaveWanted(number: UInt) = onSaveWanted(mapOf("number" to number.toLong()))

  override fun onTextSetAside() = onTextSetAside(mapOf("note" to name))

  override fun onTextUnkept(text: String) = onTextUnkept(mapOf("note" to name, "text" to text))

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

    override fun onScrollChanged(x: Int, y: Int, oldX: Int, oldY: Int) {
      super.onScrollChanged(x, y, oldX, oldY)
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
